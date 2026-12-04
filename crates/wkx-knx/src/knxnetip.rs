use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout, timeout_at};

use crate::error::KnxError;
use crate::types::IndividualAddress;

/// Standard KNXnet/IP multicast discovery address (224.0.23.12:3671).
pub const MULTICAST_DISCOVERY_ADDR: SocketAddrV4 =
    SocketAddrV4::new(Ipv4Addr::new(224, 0, 23, 12), 3671);

pub const KNXNETIP_HEADER_SIZE: u8 = 0x06;
pub const KNXNETIP_PROTOCOL_VERSION: u8 = 0x10;

pub const SERVICE_SEARCH_REQUEST: u16 = 0x0201;
pub const SERVICE_SEARCH_RESPONSE: u16 = 0x0202;
pub const SERVICE_CONNECT_REQUEST: u16 = 0x0205;
pub const SERVICE_CONNECT_RESPONSE: u16 = 0x0206;
pub const SERVICE_CONNECTIONSTATE_REQUEST: u16 = 0x0207;
pub const SERVICE_CONNECTIONSTATE_RESPONSE: u16 = 0x0208;
pub const SERVICE_DISCONNECT_REQUEST: u16 = 0x0209;
pub const SERVICE_DISCONNECT_RESPONSE: u16 = 0x020A;
pub const SERVICE_TUNNELING_REQUEST: u16 = 0x0420;
pub const SERVICE_TUNNELING_ACK: u16 = 0x0421;

const HOST_PROTOCOL_IPV4_UDP: u8 = 0x01;
const HPAI_SIZE: usize = 8;

const DIB_DEVICE_INFO: u8 = 0x01;
const DIB_SUPP_SVC_FAMILIES: u8 = 0x02;

const SVC_FAMILY_TUNNELING: u8 = 0x04;
const SVC_FAMILY_SECURITY: u8 = 0x09;

const CONNECTION_TYPE_TUNNEL: u8 = 0x04;
const TUNNEL_LAYER_LINKLAYER: u8 = 0x02;

/// KNXnet/IP Host Protocol Address Information (HPAI) for IPv4 UDP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hpai {
    pub addr: SocketAddrV4,
}

impl Hpai {
    pub fn new(addr: SocketAddrV4) -> Self {
        Self { addr }
    }

    pub fn encode(&self) -> [u8; HPAI_SIZE] {
        let octets = self.addr.ip().octets();
        let port = self.addr.port().to_be_bytes();
        [
            HPAI_SIZE as u8,
            HOST_PROTOCOL_IPV4_UDP,
            octets[0],
            octets[1],
            octets[2],
            octets[3],
            port[0],
            port[1],
        ]
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KnxError> {
        if bytes.len() < HPAI_SIZE {
            return Err(KnxError::InvalidFrame("HPAI shorter than 8 bytes"));
        }
        if bytes[0] != HPAI_SIZE as u8 {
            return Err(KnxError::InvalidFrame("unexpected HPAI length"));
        }
        if bytes[1] != HOST_PROTOCOL_IPV4_UDP {
            return Err(KnxError::InvalidFrame("unsupported HPAI host protocol"));
        }
        let ip = Ipv4Addr::new(bytes[2], bytes[3], bytes[4], bytes[5]);
        let port = u16::from_be_bytes([bytes[6], bytes[7]]);
        Ok(Self {
            addr: SocketAddrV4::new(ip, port),
        })
    }
}

/// Gateway information returned by KNXnet/IP `SEARCH_RESPONSE`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredGateway {
    pub endpoint: String,
    pub friendly_name: String,
    pub individual_address: IndividualAddress,
    pub knx_medium: u8,
    pub serial_number: String,
    pub mac_address: String,
    pub supports_tunneling: bool,
    pub supports_security: bool,
}

/// Result of a read-only KNXnet/IP plain tunneling connection probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelingCheckResult {
    pub endpoint: String,
    pub channel_id: u8,
    pub assigned_individual_address: IndividualAddress,
    pub connection_state_ok: bool,
    pub disconnected_cleanly: bool,
}

/// Decoded KNXnet/IP header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnxNetIpHeader {
    pub service_type: u16,
    pub total_length: u16,
}

impl KnxNetIpHeader {
    pub fn encode(service_type: u16, body_len: usize) -> Result<[u8; 6], KnxError> {
        let total = u16::try_from(6usize + body_len)
            .map_err(|_| KnxError::InvalidFrame("KNXnet/IP packet exceeds 65535 bytes"))?;
        let svc = service_type.to_be_bytes();
        let len = total.to_be_bytes();
        Ok([
            KNXNETIP_HEADER_SIZE,
            KNXNETIP_PROTOCOL_VERSION,
            svc[0],
            svc[1],
            len[0],
            len[1],
        ])
    }

    pub fn decode(packet: &[u8]) -> Result<(Self, &[u8]), KnxError> {
        if packet.len() < 6 {
            return Err(KnxError::InvalidFrame(
                "packet shorter than 6-byte KNXnet/IP header",
            ));
        }
        if packet[0] != KNXNETIP_HEADER_SIZE || packet[1] != KNXNETIP_PROTOCOL_VERSION {
            return Err(KnxError::InvalidFrame("invalid KNXnet/IP header version"));
        }
        let service_type = u16::from_be_bytes([packet[2], packet[3]]);
        let total_length = u16::from_be_bytes([packet[4], packet[5]]);
        let total_usize = usize::from(total_length);
        if total_usize < 6 || total_usize > packet.len() {
            return Err(KnxError::InvalidFrame(
                "KNXnet/IP total_length inconsistent with packet length",
            ));
        }
        Ok((
            Self {
                service_type,
                total_length,
            },
            &packet[6..total_usize],
        ))
    }
}

/// Encodes a KNXnet/IP `SEARCH_REQUEST` frame (14 bytes).
pub fn encode_search_request(discovery_endpoint: SocketAddrV4) -> Result<Vec<u8>, KnxError> {
    let hpai = Hpai::new(discovery_endpoint).encode();
    let header = KnxNetIpHeader::encode(SERVICE_SEARCH_REQUEST, hpai.len())?;
    let mut buf = Vec::with_capacity(header.len() + hpai.len());
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&hpai);
    Ok(buf)
}

/// Decodes a KNXnet/IP `SEARCH_RESPONSE` frame into [`DiscoveredGateway`].
pub fn decode_search_response(packet: &[u8]) -> Result<DiscoveredGateway, KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_SEARCH_RESPONSE {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_SEARCH_RESPONSE,
            actual: header.service_type,
        });
    }

    let control_hpai = Hpai::decode(body)?;
    let mut offset = HPAI_SIZE;

    let mut friendly_name = String::new();
    let mut individual_address = IndividualAddress::from_be_bytes([0, 0]);
    let mut knx_medium = 0u8;
    let mut serial_number = String::new();
    let mut mac_address = String::new();
    let mut supports_tunneling = false;
    let mut supports_security = false;
    let mut saw_device_info = false;

    while offset < body.len() {
        if offset + 2 > body.len() {
            return Err(KnxError::InvalidFrame("truncated DIB header"));
        }
        let dib_len = usize::from(body[offset]);
        let dib_type = body[offset + 1];
        if dib_len < 2 || offset + dib_len > body.len() {
            return Err(KnxError::InvalidFrame("invalid DIB length"));
        }
        let dib = &body[offset..offset + dib_len];

        match dib_type {
            DIB_DEVICE_INFO => {
                if dib.len() < 54 {
                    return Err(KnxError::InvalidFrame(
                        "DIB_DEVICE_INFO shorter than 54 bytes",
                    ));
                }
                saw_device_info = true;
                knx_medium = dib[2];
                individual_address = IndividualAddress::from_be_bytes([dib[4], dib[5]]);
                serial_number = format!(
                    "{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
                    dib[8], dib[9], dib[10], dib[11], dib[12], dib[13]
                );
                mac_address = format!(
                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    dib[18], dib[19], dib[20], dib[21], dib[22], dib[23]
                );
                let name_bytes = &dib[24..54];
                let end = name_bytes
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(name_bytes.len());
                friendly_name = String::from_utf8_lossy(&name_bytes[..end])
                    .trim()
                    .to_string();
            }
            DIB_SUPP_SVC_FAMILIES => {
                for pair in dib[2..].chunks_exact(2) {
                    match pair[0] {
                        SVC_FAMILY_TUNNELING => supports_tunneling = true,
                        SVC_FAMILY_SECURITY => supports_security = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }

        offset += dib_len;
    }

    if !saw_device_info {
        return Err(KnxError::InvalidFrame(
            "SEARCH_RESPONSE missing DIB_DEVICE_INFO",
        ));
    }

    Ok(DiscoveredGateway {
        endpoint: control_hpai.addr.to_string(),
        friendly_name,
        individual_address,
        knx_medium,
        serial_number,
        mac_address,
        supports_tunneling,
        supports_security,
    })
}

/// Encodes a KNXnet/IP `CONNECT_REQUEST` for LinkLayer Tunneling (26 bytes).
pub fn encode_connect_request(
    control_endpoint: SocketAddrV4,
    data_endpoint: SocketAddrV4,
) -> Result<Vec<u8>, KnxError> {
    let ctrl = Hpai::new(control_endpoint).encode();
    let data = Hpai::new(data_endpoint).encode();
    let cri = [0x04u8, CONNECTION_TYPE_TUNNEL, TUNNEL_LAYER_LINKLAYER, 0x00];
    let body_len = ctrl.len() + data.len() + cri.len();
    let header = KnxNetIpHeader::encode(SERVICE_CONNECT_REQUEST, body_len)?;

    let mut buf = Vec::with_capacity(header.len() + body_len);
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&ctrl);
    buf.extend_from_slice(&data);
    buf.extend_from_slice(&cri);
    Ok(buf)
}

/// Decoded `CONNECT_RESPONSE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectResponse {
    pub channel_id: u8,
    pub status: u8,
    pub data_endpoint: Option<Hpai>,
    pub assigned_individual_address: Option<IndividualAddress>,
}

/// Decodes a KNXnet/IP `CONNECT_RESPONSE`.
pub fn decode_connect_response(packet: &[u8]) -> Result<ConnectResponse, KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_CONNECT_RESPONSE {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_CONNECT_RESPONSE,
            actual: header.service_type,
        });
    }
    if body.len() < 2 {
        return Err(KnxError::InvalidFrame("CONNECT_RESPONSE body too short"));
    }

    let channel_id = body[0];
    let status = body[1];
    if status != 0x00 {
        return Ok(ConnectResponse {
            channel_id,
            status,
            data_endpoint: None,
            assigned_individual_address: None,
        });
    }

    if body.len() < 2 + HPAI_SIZE + 4 {
        return Err(KnxError::InvalidFrame(
            "CONNECT_RESPONSE missing data endpoint or CRD",
        ));
    }

    let data_endpoint = Hpai::decode(&body[2..2 + HPAI_SIZE])?;
    let crd = &body[2 + HPAI_SIZE..];
    if usize::from(crd[0]) > crd.len() || crd[0] < 4 || crd[1] != CONNECTION_TYPE_TUNNEL {
        return Err(KnxError::InvalidFrame("invalid tunneling CRD"));
    }
    let assigned = IndividualAddress::from_be_bytes([crd[2], crd[3]]);

    Ok(ConnectResponse {
        channel_id,
        status,
        data_endpoint: Some(data_endpoint),
        assigned_individual_address: Some(assigned),
    })
}

/// Encodes a KNXnet/IP `CONNECTIONSTATE_REQUEST` (16 bytes).
pub fn encode_connectionstate_request(
    channel_id: u8,
    control_endpoint: SocketAddrV4,
) -> Result<Vec<u8>, KnxError> {
    let hpai = Hpai::new(control_endpoint).encode();
    let header = KnxNetIpHeader::encode(SERVICE_CONNECTIONSTATE_REQUEST, 2 + hpai.len())?;
    let mut buf = Vec::with_capacity(header.len() + 2 + hpai.len());
    buf.extend_from_slice(&header);
    buf.push(channel_id);
    buf.push(0x00);
    buf.extend_from_slice(&hpai);
    Ok(buf)
}

/// Decodes a KNXnet/IP `CONNECTIONSTATE_RESPONSE`, returning `(channel_id, status)`.
pub fn decode_connectionstate_response(packet: &[u8]) -> Result<(u8, u8), KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_CONNECTIONSTATE_RESPONSE {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_CONNECTIONSTATE_RESPONSE,
            actual: header.service_type,
        });
    }
    if body.len() < 2 {
        return Err(KnxError::InvalidFrame(
            "CONNECTIONSTATE_RESPONSE body too short",
        ));
    }
    Ok((body[0], body[1]))
}

/// Encodes a KNXnet/IP `DISCONNECT_REQUEST` (16 bytes).
pub fn encode_disconnect_request(
    channel_id: u8,
    control_endpoint: SocketAddrV4,
) -> Result<Vec<u8>, KnxError> {
    let hpai = Hpai::new(control_endpoint).encode();
    let header = KnxNetIpHeader::encode(SERVICE_DISCONNECT_REQUEST, 2 + hpai.len())?;
    let mut buf = Vec::with_capacity(header.len() + 2 + hpai.len());
    buf.extend_from_slice(&header);
    buf.push(channel_id);
    buf.push(0x00);
    buf.extend_from_slice(&hpai);
    Ok(buf)
}

/// Decodes a KNXnet/IP `DISCONNECT_RESPONSE`, returning `(channel_id, status)`.
pub fn decode_disconnect_response(packet: &[u8]) -> Result<(u8, u8), KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_DISCONNECT_RESPONSE {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_DISCONNECT_RESPONSE,
            actual: header.service_type,
        });
    }
    if body.len() < 2 {
        return Err(KnxError::InvalidFrame("DISCONNECT_RESPONSE body too short"));
    }
    Ok((body[0], body[1]))
}

/// Encodes a KNXnet/IP `TUNNELING_REQUEST` wrapping a cEMI frame.
pub fn encode_tunneling_request(
    channel_id: u8,
    seq_counter: u8,
    cemi: &[u8],
) -> Result<Vec<u8>, KnxError> {
    let conn_header = [0x04u8, channel_id, seq_counter, 0x00];
    let header = KnxNetIpHeader::encode(SERVICE_TUNNELING_REQUEST, conn_header.len() + cemi.len())?;
    let mut buf = Vec::with_capacity(header.len() + conn_header.len() + cemi.len());
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&conn_header);
    buf.extend_from_slice(cemi);
    Ok(buf)
}

/// Decodes a KNXnet/IP `TUNNELING_REQUEST`, returning `(channel_id, seq_counter, cemi_bytes)`.
pub fn decode_tunneling_request(packet: &[u8]) -> Result<(u8, u8, Vec<u8>), KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_TUNNELING_REQUEST {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_TUNNELING_REQUEST,
            actual: header.service_type,
        });
    }
    if body.len() < 4 || body[0] != 0x04 {
        return Err(KnxError::InvalidFrame(
            "invalid TUNNELING_REQUEST connection header",
        ));
    }
    Ok((body[1], body[2], body[4..].to_vec()))
}

/// Encodes a KNXnet/IP `TUNNELING_ACK` (10 bytes).
pub fn encode_tunneling_ack(
    channel_id: u8,
    seq_counter: u8,
    status: u8,
) -> Result<Vec<u8>, KnxError> {
    let conn_header = [0x04u8, channel_id, seq_counter, status];
    let header = KnxNetIpHeader::encode(SERVICE_TUNNELING_ACK, conn_header.len())?;
    let mut buf = Vec::with_capacity(header.len() + conn_header.len());
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&conn_header);
    Ok(buf)
}

/// Decodes a KNXnet/IP `TUNNELING_ACK`, returning `(channel_id, seq_counter, status)`.
pub fn decode_tunneling_ack(packet: &[u8]) -> Result<(u8, u8, u8), KnxError> {
    let (header, body) = KnxNetIpHeader::decode(packet)?;
    if header.service_type != SERVICE_TUNNELING_ACK {
        return Err(KnxError::UnexpectedService {
            expected: SERVICE_TUNNELING_ACK,
            actual: header.service_type,
        });
    }
    if body.len() < 4 || body[0] != 0x04 {
        return Err(KnxError::InvalidFrame(
            "invalid TUNNELING_ACK connection header",
        ));
    }
    Ok((body[1], body[2], body[3]))
}

async fn determine_outbound_ipv4(target: SocketAddrV4) -> Ipv4Addr {
    let Ok(probe) = UdpSocket::bind("0.0.0.0:0").await else {
        return Ipv4Addr::UNSPECIFIED;
    };
    if probe.connect(SocketAddr::V4(target)).await.is_err() {
        return Ipv4Addr::UNSPECIFIED;
    }
    match probe.local_addr() {
        Ok(SocketAddr::V4(addr)) => *addr.ip(),
        _ => Ipv4Addr::UNSPECIFIED,
    }
}

/// Discovers KNXnet/IP gateways on the local network using multicast `SEARCH_REQUEST`.
pub async fn discover_gateways(wait_timeout: Duration) -> Result<Vec<DiscoveredGateway>, KnxError> {
    let local_ip = determine_outbound_ipv4(MULTICAST_DISCOVERY_ADDR).await;
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    let local_port = socket.local_addr()?.port();

    let search_req = encode_search_request(SocketAddrV4::new(local_ip, local_port))?;
    socket
        .send_to(&search_req, SocketAddr::V4(MULTICAST_DISCOVERY_ADDR))
        .await?;

    let deadline = Instant::now() + wait_timeout;
    let mut buf = [0u8; 2048];
    let mut gateways = Vec::new();
    let mut seen_endpoints = HashSet::new();

    loop {
        match timeout_at(deadline, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, src))) => match decode_search_response(&buf[..len]) {
                Ok(mut gw) => {
                    if gw.endpoint == "0.0.0.0:0" {
                        gw.endpoint = src.to_string();
                    }
                    if seen_endpoints.insert(gw.endpoint.clone()) {
                        gateways.push(gw);
                    }
                }
                Err(err) => {
                    tracing::debug!(source = %src, error = %err, "ignoring non-search-response packet during discovery");
                }
            },
            Ok(Err(err)) => return Err(KnxError::Io(err)),
            Err(_) => break,
        }
    }

    Ok(gateways)
}

/// Executes a read-only KNXnet/IP plain tunneling handshake (`CONNECT` -> `CONNECTIONSTATE` -> `DISCONNECT`).
pub async fn test_tunneling_connection(
    endpoint: SocketAddr,
    wait_timeout: Duration,
) -> Result<TunnelingCheckResult, KnxError> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect(endpoint).await?;

    let local_v4 = match socket.local_addr()? {
        SocketAddr::V4(addr) => addr,
        SocketAddr::V6(_) => {
            return Err(KnxError::InvalidAddress(
                "KNXnet/IP plain tunneling probe requires IPv4".to_string(),
            ));
        }
    };

    let connect_req = encode_connect_request(local_v4, local_v4)?;
    socket.send(&connect_req).await?;

    let mut buf = [0u8; 1024];
    let len = timeout(wait_timeout, socket.recv(&mut buf))
        .await
        .map_err(|_| KnxError::Timeout)??;

    let connect_resp = decode_connect_response(&buf[..len])?;
    if connect_resp.status != 0x00 {
        return Err(KnxError::GatewayStatus {
            service: "CONNECT_RESPONSE",
            status: connect_resp.status,
        });
    }

    let channel_id = connect_resp.channel_id;
    let assigned_individual_address = connect_resp
        .assigned_individual_address
        .ok_or(KnxError::InvalidFrame("missing assigned PA in CRD"))?;

    // Check CONNECTIONSTATE_REQUEST, then always attempt DISCONNECT_REQUEST.
    let conn_state_ok = match encode_connectionstate_request(channel_id, local_v4) {
        Ok(req) => {
            if socket.send(&req).await.is_ok() {
                match timeout(wait_timeout, socket.recv(&mut buf)).await {
                    Ok(Ok(n)) => match decode_connectionstate_response(&buf[..n]) {
                        Ok((resp_ch, status)) => resp_ch == channel_id && status == 0x00,
                        Err(_) => false,
                    },
                    _ => false,
                }
            } else {
                false
            }
        }
        Err(_) => false,
    };

    let disconnected_cleanly = match encode_disconnect_request(channel_id, local_v4) {
        Ok(disc_req) => {
            if socket.send(&disc_req).await.is_ok() {
                match timeout(wait_timeout, socket.recv(&mut buf)).await {
                    Ok(Ok(n)) => match decode_disconnect_response(&buf[..n]) {
                        Ok((resp_ch, status)) => resp_ch == channel_id && status == 0x00,
                        Err(_) => false,
                    },
                    _ => false,
                }
            } else {
                false
            }
        }
        Err(_) => false,
    };

    Ok(TunnelingCheckResult {
        endpoint: endpoint.to_string(),
        channel_id,
        assigned_individual_address,
        connection_state_ok: conn_state_ok,
        disconnected_cleanly,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hpai_round_trip() {
        let hpai = Hpai::new(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 50), 3671));
        let encoded = hpai.encode();
        assert_eq!(encoded, [0x08, 0x01, 192, 168, 1, 50, 0x0E, 0x57]);
        let decoded = Hpai::decode(&encoded).expect("decode HPAI");
        assert_eq!(decoded, hpai);
    }

    #[test]
    fn search_request_encoding() {
        let pkt = encode_search_request(SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 5), 45000))
            .expect("encode search request");
        assert_eq!(
            pkt,
            [
                0x06, 0x10, 0x02, 0x01, 0x00, 0x0E, 0x08, 0x01, 10, 0, 0, 5, 0xAF, 0xC8,
            ]
        );
    }

    #[test]
    fn search_response_decoding() {
        // Construct a realistic SEARCH_RESPONSE with HPAI + DIB_DEVICE_INFO (54B) + DIB_SUPP_SVC_FAMILIES (8B)
        let mut body = Vec::new();
        // Control HPAI: 192.168.1.10:3671
        body.extend_from_slice(&[0x08, 0x01, 192, 168, 1, 10, 0x0E, 0x57]);

        // DIB_DEVICE_INFO (54 bytes)
        let mut dev_info = [0u8; 54];
        dev_info[0] = 54;
        dev_info[1] = DIB_DEVICE_INFO;
        dev_info[2] = 0x02; // TP1
        dev_info[3] = 0x00;
        dev_info[4] = 0x11; // PA 1.1.0
        dev_info[5] = 0x00;
        dev_info[8..14].copy_from_slice(&[0x00, 0x83, 0x12, 0x34, 0x56, 0x78]);
        dev_info[18..24].copy_from_slice(&[0xCC, 0x1B, 0xE0, 0x01, 0x02, 0x03]);
        let name = b"MDT KNX IP Interface";
        dev_info[24..24 + name.len()].copy_from_slice(name);
        body.extend_from_slice(&dev_info);

        // DIB_SUPP_SVC_FAMILIES: Core(0x02 v1), DeviceMgmt(0x03 v1), Tunneling(0x04 v1)
        body.extend_from_slice(&[
            0x08,
            DIB_SUPP_SVC_FAMILIES,
            0x02,
            0x01,
            0x03,
            0x01,
            0x04,
            0x01,
        ]);

        let header = KnxNetIpHeader::encode(SERVICE_SEARCH_RESPONSE, body.len()).expect("header");
        let mut packet = Vec::from(header);
        packet.extend_from_slice(&body);

        let gw = decode_search_response(&packet).expect("decode search response");
        assert_eq!(gw.endpoint, "192.168.1.10:3671");
        assert_eq!(gw.friendly_name, "MDT KNX IP Interface");
        assert_eq!(gw.individual_address.to_string(), "1.1.0");
        assert_eq!(gw.knx_medium, 0x02);
        assert_eq!(gw.serial_number, "008312345678");
        assert_eq!(gw.mac_address, "CC:1B:E0:01:02:03");
        assert!(gw.supports_tunneling);
        assert!(!gw.supports_security);
    }

    #[test]
    fn connect_request_and_response_round_trip() {
        let local = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 50000);
        let req = encode_connect_request(local, local).expect("encode connect request");
        assert_eq!(req.len(), 26);
        assert_eq!(&req[0..6], &[0x06, 0x10, 0x02, 0x05, 0x00, 0x1A]);
        assert_eq!(&req[22..26], &[0x04, 0x04, 0x02, 0x00]);

        // Simulated CONNECT_RESPONSE: channel 7, status 0x00, data HPAI, CRD with PA 1.1.240 (0x11F0)
        let resp_bytes = [
            0x06, 0x10, 0x02, 0x06, 0x00, 0x14, // header (20 bytes)
            0x07, 0x00, // channel 7, status OK
            0x08, 0x01, 192, 168, 1, 10, 0x0E, 0x57, // data HPAI
            0x04, 0x04, 0x11, 0xF0, // CRD: Tunneling, PA 1.1.240
        ];
        let resp = decode_connect_response(&resp_bytes).expect("decode connect response");
        assert_eq!(resp.channel_id, 7);
        assert_eq!(resp.status, 0x00);
        assert_eq!(
            resp.assigned_individual_address
                .expect("assigned PA")
                .to_string(),
            "1.1.240"
        );
    }

    #[test]
    fn connectionstate_and_disconnect_round_trip() {
        let local = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 50000);
        let cs_req = encode_connectionstate_request(7, local).expect("encode connectionstate req");
        assert_eq!(cs_req.len(), 16);
        assert_eq!(
            &cs_req[0..8],
            &[0x06, 0x10, 0x02, 0x07, 0x00, 0x10, 0x07, 0x00]
        );

        let cs_resp = [0x06, 0x10, 0x02, 0x08, 0x00, 0x08, 0x07, 0x00];
        assert_eq!(
            decode_connectionstate_response(&cs_resp).expect("decode cs resp"),
            (7, 0x00)
        );

        let disc_req = encode_disconnect_request(7, local).expect("encode disconnect req");
        assert_eq!(disc_req.len(), 16);
        assert_eq!(
            &disc_req[0..8],
            &[0x06, 0x10, 0x02, 0x09, 0x00, 0x10, 0x07, 0x00]
        );

        let disc_resp = [0x06, 0x10, 0x02, 0x0A, 0x00, 0x08, 0x07, 0x00];
        assert_eq!(
            decode_disconnect_response(&disc_resp).expect("decode disc resp"),
            (7, 0x00)
        );
    }

    #[test]
    fn tunneling_request_and_ack_round_trip() {
        let cemi = [
            0x11, 0x00, 0xBC, 0xE0, 0x00, 0x00, 0x08, 0x01, 0x01, 0x00, 0x81,
        ];
        let req = encode_tunneling_request(17, 3, &cemi).expect("encode tunneling req");
        assert_eq!(
            &req[0..10],
            &[0x06, 0x10, 0x04, 0x20, 0x00, 0x15, 0x04, 17, 3, 0x00]
        );
        let (ch, seq, decoded_cemi) = decode_tunneling_request(&req).expect("decode tunneling req");
        assert_eq!(ch, 17);
        assert_eq!(seq, 3);
        assert_eq!(decoded_cemi, cemi);

        let ack = encode_tunneling_ack(17, 3, 0x00).expect("encode tunneling ack");
        assert_eq!(ack, [0x06, 0x10, 0x04, 0x21, 0x00, 0x0A, 0x04, 17, 3, 0x00]);
        assert_eq!(
            decode_tunneling_ack(&ack).expect("decode tunneling ack"),
            (17, 3, 0x00)
        );
    }
}
