use std::future::Future;
use std::net::{SocketAddr, SocketAddrV4};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::{Mutex, broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, timeout, timeout_at};

use crate::cemi::{CemiFrame, CemiMessageCode};
use crate::error::KnxError;
use crate::knxnetip::{
    KnxNetIpHeader, SERVICE_CONNECTIONSTATE_RESPONSE, SERVICE_DISCONNECT_REQUEST,
    SERVICE_TUNNELING_ACK, SERVICE_TUNNELING_REQUEST, decode_connect_response,
    decode_connectionstate_response, decode_disconnect_response, decode_tunneling_ack,
    decode_tunneling_request, encode_connect_request, encode_connectionstate_request,
    encode_disconnect_request, encode_tunneling_ack, encode_tunneling_request,
};
use crate::transport::KnxBus;
use crate::types::IndividualAddress;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const TUNNEL_ACK_TIMEOUT: Duration = Duration::from_secs(1);
const L_DATA_CON_TIMEOUT: Duration = Duration::from_millis(1500);
const L_DATA_CON_RETRY_DELAY: Duration = Duration::from_millis(80);
const MAX_L_DATA_CON_ATTEMPTS: usize = 2;

struct PendingAck {
    seq: u8,
    tx: oneshot::Sender<u8>,
}

/// Live async KNXnet/IP UDP Tunneling client with automatic ACK and heartbeat handling.
pub struct TunnelingClient {
    socket: Arc<UdpSocket>,
    local_v4: SocketAddrV4,
    channel_id: u8,
    assigned_address: IndividualAddress,
    tx_seq: AtomicU8,
    send_lock: Mutex<()>,
    pending_ack: Arc<Mutex<Option<PendingAck>>>,
    bus_tx: broadcast::Sender<CemiFrame>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task_handle: Option<JoinHandle<()>>,
}

impl TunnelingClient {
    /// Connects to a KNXnet/IP Tunneling gateway over UDP and starts the background RX/heartbeat loop.
    pub async fn connect(endpoint: SocketAddr, wait_timeout: Duration) -> Result<Self, KnxError> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.connect(endpoint).await?;

        let local_v4 = match socket.local_addr()? {
            SocketAddr::V4(addr) => addr,
            SocketAddr::V6(_) => {
                return Err(KnxError::InvalidAddress(
                    "KNXnet/IP tunneling requires IPv4".to_string(),
                ));
            }
        };

        let connect_req = encode_connect_request(local_v4, local_v4)?;
        socket.send(&connect_req).await?;

        let mut buf = [0u8; 1024];
        let len = timeout(wait_timeout, socket.recv(&mut buf))
            .await
            .map_err(|_| KnxError::Timeout)??;
        let resp = decode_connect_response(&buf[..len])?;
        if resp.status != 0x00 {
            return Err(KnxError::GatewayStatus {
                service: "CONNECT_RESPONSE",
                status: resp.status,
            });
        }

        let channel_id = resp.channel_id;
        let assigned_address = resp
            .assigned_individual_address
            .ok_or(KnxError::InvalidFrame("missing assigned PA in CRD"))?;

        tracing::info!(
            endpoint = %endpoint,
            channel_id,
            assigned_pa = %assigned_address,
            "KNXnet/IP tunnel connected"
        );

        let socket = Arc::new(socket);
        let pending_ack = Arc::new(Mutex::new(None));
        let (bus_tx, _) = broadcast::channel(256);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();

        let task_handle = tokio::spawn(run_tunnel_loop(
            Arc::clone(&socket),
            local_v4,
            channel_id,
            Arc::clone(&pending_ack),
            bus_tx.clone(),
            shutdown_rx,
        ));

        Ok(Self {
            socket,
            local_v4,
            channel_id,
            assigned_address,
            tx_seq: AtomicU8::new(0),
            send_lock: Mutex::new(()),
            pending_ack,
            bus_tx,
            shutdown_tx: Some(shutdown_tx),
            task_handle: Some(task_handle),
        })
    }

    /// Returns the KNXnet/IP channel ID assigned by the gateway.
    pub fn channel_id(&self) -> u8 {
        self.channel_id
    }

    /// Cleanly stops the background task and sends `DISCONNECT_REQUEST`.
    pub async fn disconnect(mut self) -> Result<(), KnxError> {
        tracing::info!(
            channel_id = self.channel_id,
            "KNXnet/IP tunnel disconnecting"
        );
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.task_handle.take() {
            let _ = handle.await;
        }

        let disc_req = encode_disconnect_request(self.channel_id, self.local_v4)?;
        self.socket.send(&disc_req).await?;

        let mut buf = [0u8; 512];
        if let Ok(Ok(len)) = timeout(Duration::from_secs(1), self.socket.recv(&mut buf)).await {
            let _ = decode_disconnect_response(&buf[..len]);
        }
        Ok(())
    }
}

impl KnxBus for TunnelingClient {
    fn assigned_address(&self) -> IndividualAddress {
        self.assigned_address
    }

    fn send_cemi(
        &self,
        frame: CemiFrame,
    ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>> {
        Box::pin(async move {
            let _guard = self.send_lock.lock().await;
            let expect_con = frame.message_code == CemiMessageCode::LDataReq;
            let cemi_bytes = frame.encode()?;

            'bus_retry: for bus_attempt in 0..MAX_L_DATA_CON_ATTEMPTS {
                let seq = self.tx_seq.fetch_add(1, Ordering::Relaxed);
                let pkt = encode_tunneling_request(self.channel_id, seq, &cemi_bytes)?;
                let mut con_rx = self.bus_tx.subscribe();

                for attempt in 0..2 {
                    let (ack_tx, ack_rx) = oneshot::channel();
                    {
                        let mut pending = self.pending_ack.lock().await;
                        *pending = Some(PendingAck { seq, tx: ack_tx });
                    }

                    tracing::debug!(
                        dir = "TX",
                        channel_id = self.channel_id,
                        tunnel_seq = seq,
                        bus_attempt = bus_attempt + 1,
                        attempt = attempt + 1,
                        mc = ?frame.message_code,
                        src = %frame.source,
                        dst = ?frame.destination,
                        npdu = %hex_bytes(&frame.npdu),
                        "KNX tunnel frame"
                    );
                    self.socket.send(&pkt).await?;

                    match timeout(TUNNEL_ACK_TIMEOUT, ack_rx).await {
                        Ok(Ok(status)) => {
                            tracing::debug!(
                                dir = "RX",
                                channel_id = self.channel_id,
                                tunnel_seq = seq,
                                status,
                                "KNX TUNNELING_ACK"
                            );
                            if status != 0x00 {
                                return Err(KnxError::GatewayStatus {
                                    service: "TUNNELING_ACK",
                                    status,
                                });
                            }
                            if !expect_con {
                                return Ok(());
                            }
                            let con_deadline = Instant::now() + L_DATA_CON_TIMEOUT;
                            loop {
                                match timeout_at(con_deadline, con_rx.recv()).await {
                                    Ok(Ok(rx_frame))
                                        if rx_frame.message_code == CemiMessageCode::LDataCon =>
                                    {
                                        let confirm_err = (rx_frame.ctrl1 & 0x01) != 0;
                                        tracing::debug!(
                                            dir = "RX",
                                            channel_id = self.channel_id,
                                            ctrl1 = %format!("0x{:02X}", rx_frame.ctrl1),
                                            err = confirm_err,
                                            src = %rx_frame.source,
                                            dst = ?rx_frame.destination,
                                            "KNX L_Data.con"
                                        );
                                        if !confirm_err {
                                            return Ok(());
                                        }
                                        tracing::warn!(
                                            channel_id = self.channel_id,
                                            tunnel_seq = seq,
                                            bus_attempt = bus_attempt + 1,
                                            ctrl1 = %format!("0x{:02X}", rx_frame.ctrl1),
                                            dst = ?rx_frame.destination,
                                            "KNX L_Data.con negative confirm (TP1 NACK/busy)"
                                        );
                                        if bus_attempt + 1 < MAX_L_DATA_CON_ATTEMPTS {
                                            tokio::time::sleep(L_DATA_CON_RETRY_DELAY).await;
                                            continue 'bus_retry;
                                        }
                                        return Ok(());
                                    }
                                    Ok(Ok(_)) => continue,
                                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                                    Ok(Err(broadcast::error::RecvError::Closed)) => {
                                        return Err(KnxError::Disconnected);
                                    }
                                    Err(_) => {
                                        tracing::debug!(
                                            channel_id = self.channel_id,
                                            "timed out waiting for L_Data.con; continuing"
                                        );
                                        return Ok(());
                                    }
                                }
                            }
                        }
                        Ok(Err(_)) => return Err(KnxError::Disconnected),
                        Err(_) if attempt == 0 => {
                            tracing::warn!(
                                channel_id = self.channel_id,
                                tunnel_seq = seq,
                                attempt = attempt + 1,
                                "KNX TUNNELING_ACK timeout"
                            );
                            continue;
                        }
                        Err(_) => {
                            tracing::warn!(
                                channel_id = self.channel_id,
                                tunnel_seq = seq,
                                attempt = attempt + 1,
                                "KNX TUNNELING_ACK timeout"
                            );
                            let mut pending = self.pending_ack.lock().await;
                            *pending = None;
                            return Err(KnxError::Timeout);
                        }
                    }
                }
            }

            Err(KnxError::Timeout)
        })
    }

    fn subscribe(&self) -> broadcast::Receiver<CemiFrame> {
        self.bus_tx.subscribe()
    }
}

async fn run_tunnel_loop(
    socket: Arc<UdpSocket>,
    local_v4: SocketAddrV4,
    channel_id: u8,
    pending_ack: Arc<Mutex<Option<PendingAck>>>,
    bus_tx: broadcast::Sender<CemiFrame>,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    let mut buf = [0u8; 2048];
    let mut heartbeat = interval(HEARTBEAT_INTERVAL);
    // Skip immediate first tick
    heartbeat.tick().await;

    loop {
        tokio::select! {
            _ = &mut shutdown_rx => {
                break;
            }
            _ = heartbeat.tick() => {
                if let Ok(req) = encode_connectionstate_request(channel_id, local_v4) {
                    if let Err(err) = socket.send(&req).await {
                        tracing::warn!(error = %err, "failed sending KNXnet/IP heartbeat");
                    } else {
                        tracing::debug!(channel_id, "KNXnet/IP heartbeat sent");
                    }
                }
            }
            recv_res = socket.recv(&mut buf) => {
                let Ok(len) = recv_res else {
                    break;
                };
                let packet = &buf[..len];
                let Ok((header, _)) = KnxNetIpHeader::decode(packet) else {
                    continue;
                };

                match header.service_type {
                    SERVICE_TUNNELING_REQUEST => {
                        if let Ok((ch, seq, cemi_bytes)) = decode_tunneling_request(packet) {
                            if let Ok(ack) = encode_tunneling_ack(ch, seq, 0x00) {
                                let _ = socket.send(&ack).await;
                            }
                            if let Ok(frame) = CemiFrame::decode(&cemi_bytes) {
                                tracing::debug!(
                                    dir = "RX",
                                    channel_id = ch,
                                    tunnel_seq = seq,
                                    mc = ?frame.message_code,
                                    ctrl1 = %format!("0x{:02X}", frame.ctrl1),
                                    src = %frame.source,
                                    dst = ?frame.destination,
                                    npdu = %hex_bytes(&frame.npdu),
                                    "KNX tunnel frame"
                                );
                                let _ = bus_tx.send(frame);
                            }
                        }
                    }
                    SERVICE_TUNNELING_ACK => {
                        if let Ok((ch, seq, status)) = decode_tunneling_ack(packet)
                            && ch == channel_id
                        {
                            let mut guard = pending_ack.lock().await;
                            if guard.as_ref().is_some_and(|p| p.seq == seq)
                                && let Some(pending) = guard.take()
                            {
                                let _ = pending.tx.send(status);
                            }
                        }
                    }
                    SERVICE_CONNECTIONSTATE_RESPONSE => {
                        if let Ok((_, status)) = decode_connectionstate_response(packet) {
                            if status != 0x00 {
                                tracing::warn!(channel_id, status = status, "KNXnet/IP heartbeat returned non-zero status");
                            } else {
                                tracing::debug!(channel_id, status, "KNXnet/IP heartbeat response");
                            }
                        }
                    }
                    SERVICE_DISCONNECT_REQUEST => {
                        tracing::warn!(channel_id = channel_id, "gateway initiated KNXnet/IP disconnect");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}
