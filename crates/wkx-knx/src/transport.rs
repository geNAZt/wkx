use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use tokio::sync::broadcast;
use tokio::time::{Instant, timeout_at};

use crate::cemi::{CemiDestination, CemiFrame, CemiMessageCode};
use crate::error::KnxError;
use crate::mgmt::{Apdu, Tpci, decode_npdu, encode_npdu};
use crate::types::{GroupAddress, IndividualAddress, MaskVersion};

const MAX_MEMORY_CHUNK: usize = 12;
const MAX_PROPERTY_ELEMENTS: u16 = 15;
const MAX_PROPERTY_START_INDEX: u16 = 0x0FFF;
const MAX_STD_PROPERTY_PAYLOAD: usize = 10;
const MAX_TRANSPORT_RETRIES: usize = 3;
const POST_CONNECT_DELAY: Duration = Duration::from_millis(30);

/// Transport abstraction over a KNX bus interface (live `TunnelingClient` or mock bus).
pub trait KnxBus: Send + Sync {
    /// Returns the Individual Address assigned to this bus interface.
    fn assigned_address(&self) -> IndividualAddress;

    /// Sends a cEMI `L_Data.req` frame onto the bus.
    fn send_cemi(
        &self,
        frame: CemiFrame,
    ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>>;

    /// Subscribes to incoming cEMI frames from the bus.
    fn subscribe(&self) -> broadcast::Receiver<CemiFrame>;
}

/// Connection-oriented KNX Transport Layer (`T_Connect` / `T_Data_Connected`) management session.
pub struct ManagementSession<'a, B: KnxBus> {
    bus: &'a B,
    rx: broadcast::Receiver<CemiFrame>,
    target: IndividualAddress,
    tx_seq: u8,
    rx_seq: u8,
    timeout: Duration,
    connected: bool,
}

impl<'a, B: KnxBus> ManagementSession<'a, B> {
    /// Opens a transport-layer connection (`T_Connect`) to `target`.
    pub async fn connect(
        bus: &'a B,
        target: IndividualAddress,
        wait_timeout: Duration,
    ) -> Result<Self, KnxError> {
        let rx = bus.subscribe();
        send_t_connect(bus, target).await?;

        Ok(Self {
            bus,
            rx,
            target,
            tx_seq: 0,
            rx_seq: 0,
            timeout: wait_timeout,
            connected: true,
        })
    }

    /// Reads the target device's Descriptor Type 0 (`MaskVersion`).
    pub async fn read_device_descriptor(&mut self) -> Result<MaskVersion, KnxError> {
        let resp = self
            .send_and_expect(Apdu::DeviceDescriptorRead { descriptor_type: 0 })
            .await?;

        match resp {
            Some(Apdu::DeviceDescriptorResponse {
                descriptor_type: 0,
                data,
            }) => {
                if data.len() < 2 {
                    return Err(KnxError::InvalidFrame(
                        "DeviceDescriptorResponse shorter than 2 bytes",
                    ));
                }
                Ok(MaskVersion::from_be_bytes([data[0], data[1]]))
            }
            _ => Err(KnxError::InvalidFrame(
                "unexpected APDU in response to DeviceDescriptorRead",
            )),
        }
    }

    /// Reads a property value from an interface object.
    pub async fn read_property(
        &mut self,
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
    ) -> Result<Vec<u8>, KnxError> {
        let resp = self
            .send_and_expect(Apdu::PropertyValueRead {
                object_index,
                property_id,
                count,
                start_index,
            })
            .await?;

        match resp {
            Some(Apdu::PropertyValueResponse {
                object_index: resp_obj,
                property_id: resp_pid,
                count: resp_count,
                data,
                ..
            }) if resp_obj == object_index && resp_pid == property_id => {
                if resp_count == 0 {
                    return Err(KnxError::GatewayStatus {
                        service: "A_PropertyValue_Read",
                        status: 0x00,
                    });
                }
                Ok(data)
            }
            _ => Err(KnxError::InvalidFrame(
                "unexpected APDU in response to PropertyValueRead",
            )),
        }
    }

    /// Writes a property value and verifies the returned `A_PropertyValue_Response`.
    pub async fn write_property(
        &mut self,
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
        data: Vec<u8>,
    ) -> Result<Vec<u8>, KnxError> {
        let resp = self
            .send_and_expect(Apdu::PropertyValueWrite {
                object_index,
                property_id,
                count,
                start_index,
                data,
            })
            .await?;

        match resp {
            Some(Apdu::PropertyValueResponse {
                object_index: resp_obj,
                property_id: resp_pid,
                count: resp_count,
                data,
                ..
            }) if resp_obj == object_index && resp_pid == property_id => {
                if resp_count == 0 {
                    return Err(KnxError::GatewayStatus {
                        service: "A_PropertyValue_Write",
                        status: 0x00,
                    });
                }
                Ok(data)
            }
            _ => Err(KnxError::InvalidFrame(
                "unexpected APDU in response to PropertyValueWrite",
            )),
        }
    }

    /// Reads `total_count` elements of a property using KNX-spec chunked `A_PropertyValue_Read` requests.
    ///
    /// KNX encodes element count in 4 bits (`<= 15`) and `start_index` in 12 bits (`<= 4095`),
    /// and standard KNX frames allow at most 15 APDU bytes (`<= 10` property payload bytes).
    pub async fn read_property_chunked(
        &mut self,
        object_index: u8,
        property_id: u8,
        total_count: u16,
        start_index: u16,
        element_size: Option<usize>,
    ) -> Result<Vec<u8>, KnxError> {
        validate_property_range(total_count, start_index)?;
        let max_elems = max_property_elems_per_chunk(element_size);
        let mut out = Vec::new();
        let mut offset = 0u16;

        while offset < total_count {
            let chunk_count = (total_count - offset).min(max_elems);
            let count_u8 = u8::try_from(chunk_count)
                .map_err(|_| KnxError::InvalidFrame("property chunk count overflow"))?;
            let data = self
                .read_property(object_index, property_id, count_u8, start_index + offset)
                .await?;
            out.extend_from_slice(&data);
            offset += chunk_count;
        }

        Ok(out)
    }

    /// Writes `total_count` elements of a property using KNX-spec chunked `A_PropertyValue_Write` requests.
    pub async fn write_property_chunked(
        &mut self,
        object_index: u8,
        property_id: u8,
        total_count: u16,
        start_index: u16,
        data: &[u8],
    ) -> Result<Vec<u8>, KnxError> {
        validate_property_range(total_count, start_index)?;
        if total_count == 1 {
            return self
                .write_property(object_index, property_id, 1, start_index, data.to_vec())
                .await;
        }

        let total_usize = usize::from(total_count);
        if !data.len().is_multiple_of(total_usize) {
            return Err(KnxError::InvalidFrame(
                "property write data length not divisible by count",
            ));
        }

        let elem_size = data.len() / total_usize;
        let max_elems = max_property_elems_per_chunk(Some(elem_size));
        let mut out = Vec::new();
        let mut offset = 0u16;

        while offset < total_count {
            let chunk_count = (total_count - offset).min(max_elems);
            let count_u8 = u8::try_from(chunk_count)
                .map_err(|_| KnxError::InvalidFrame("property chunk count overflow"))?;
            let byte_start = usize::from(offset) * elem_size;
            let byte_end = (usize::from(offset) + usize::from(chunk_count)) * elem_size;
            let resp = self
                .write_property(
                    object_index,
                    property_id,
                    count_u8,
                    start_index + offset,
                    data[byte_start..byte_end].to_vec(),
                )
                .await?;
            out.extend_from_slice(&resp);
            offset += chunk_count;
        }

        Ok(out)
    }

    /// Reads `len` bytes starting at `address` using chunked `A_Memory_Read` requests.
    pub async fn read_memory(&mut self, address: u16, len: usize) -> Result<Vec<u8>, KnxError> {
        self.read_memory_with_progress(address, len, |_, _| {})
            .await
    }

    /// Reads `len` bytes starting at `address`, reporting `(bytes_done, total_bytes)` after each chunk.
    pub async fn read_memory_with_progress<F>(
        &mut self,
        address: u16,
        len: usize,
        mut on_progress: F,
    ) -> Result<Vec<u8>, KnxError>
    where
        F: FnMut(usize, usize),
    {
        let mut out = Vec::with_capacity(len);
        let mut offset = 0usize;

        while offset < len {
            let chunk_len = (len - offset).min(MAX_MEMORY_CHUNK);
            let chunk_addr = address
                .checked_add(
                    u16::try_from(offset)
                        .map_err(|_| KnxError::InvalidFrame("memory address offset overflow"))?,
                )
                .ok_or(KnxError::InvalidFrame("memory address overflow"))?;
            let count = u8::try_from(chunk_len)
                .map_err(|_| KnxError::InvalidFrame("memory chunk count overflow"))?;

            let resp = self
                .send_and_expect(Apdu::MemoryRead {
                    count,
                    address: chunk_addr,
                })
                .await?;

            match resp {
                Some(Apdu::MemoryResponse {
                    address: resp_addr,
                    data,
                    ..
                }) if resp_addr == chunk_addr && data.len() == chunk_len => {
                    out.extend_from_slice(&data);
                }
                _ => {
                    return Err(KnxError::InvalidFrame(
                        "unexpected or mismatched A_Memory_Response",
                    ));
                }
            }

            offset += chunk_len;
            on_progress(offset, len);
        }

        Ok(out)
    }

    /// Writes `data` starting at `address` via `A_Memory_Write`, then reads back and verifies
    /// byte-for-byte integrity before returning `Ok(())`.
    pub async fn write_memory_verified(
        &mut self,
        address: u16,
        data: &[u8],
    ) -> Result<(), KnxError> {
        self.write_memory_verified_with_progress(address, data, |_, _, _| {})
            .await
    }

    /// Writes and read-back verifies `data`, reporting `(phase, bytes_done, total_bytes)` after each chunk.
    pub async fn write_memory_verified_with_progress<F>(
        &mut self,
        address: u16,
        data: &[u8],
        mut on_progress: F,
    ) -> Result<(), KnxError>
    where
        F: FnMut(&str, usize, usize),
    {
        let mut offset = 0usize;

        while offset < data.len() {
            let chunk_len = (data.len() - offset).min(MAX_MEMORY_CHUNK);
            let chunk_addr = address
                .checked_add(
                    u16::try_from(offset)
                        .map_err(|_| KnxError::InvalidFrame("memory address offset overflow"))?,
                )
                .ok_or(KnxError::InvalidFrame("memory address overflow"))?;
            let count = u8::try_from(chunk_len)
                .map_err(|_| KnxError::InvalidFrame("memory chunk count overflow"))?;

            self.send_numbered_ack_only(Apdu::MemoryWrite {
                count,
                address: chunk_addr,
                data: data[offset..offset + chunk_len].to_vec(),
            })
            .await?;

            offset += chunk_len;
            on_progress("Writing", offset, data.len());
        }

        // Mandatory read-back verification per KNX safety rules
        let read_back = self
            .read_memory_with_progress(address, data.len(), |done, total| {
                on_progress("Verifying", done, total);
            })
            .await?;
        for (idx, (&expected, &actual)) in data.iter().zip(read_back.iter()).enumerate() {
            if expected != actual {
                return Err(KnxError::VerificationFailed {
                    address,
                    offset: idx,
                });
            }
        }

        Ok(())
    }

    /// Sends `A_Restart` to the target device.
    ///
    /// Many KNX devices reset immediately upon receiving `A_Restart` without transmitting a
    /// `T_ACK`, so this waits only for bus transmission (`send_cemi` / `L_Data.con`) and marks
    /// the transport session disconnected.
    pub async fn restart(&mut self) -> Result<(), KnxError> {
        if !self.connected {
            return Err(KnxError::Disconnected);
        }
        let seq = self.tx_seq;
        let npdu = encode_npdu(Tpci::NumberedData(seq), Some(&Apdu::Restart))?;
        let frame = CemiFrame::l_data_req(
            self.bus.assigned_address(),
            CemiDestination::Individual(self.target),
            npdu,
        );
        tracing::info!(target = %self.target, tpci_seq = seq, "KNX A_Restart");
        self.bus.send_cemi(frame).await?;
        self.tx_seq = (self.tx_seq + 1) & 0x0F;
        self.connected = false;
        Ok(())
    }

    /// Invokes a KNX function property (`A_FunctionPropertyCommand`) and returns `(return_code, data)`.
    pub async fn invoke_function_property(
        &mut self,
        object_index: u8,
        property_id: u8,
        data: Vec<u8>,
    ) -> Result<(u8, Vec<u8>), KnxError> {
        let resp = self
            .send_and_expect(Apdu::FunctionPropertyCommand {
                object_index,
                property_id,
                data,
            })
            .await?;

        match resp {
            Some(Apdu::FunctionPropertyStateResponse {
                object_index: resp_obj,
                property_id: resp_pid,
                return_code,
                data,
            }) if resp_obj == object_index && resp_pid == property_id => Ok((return_code, data)),
            _ => Err(KnxError::InvalidFrame(
                "unexpected or mismatched A_FunctionPropertyState_Response",
            )),
        }
    }

    /// Disconnects the transport-layer session (`T_Disconnect`).
    pub async fn disconnect(&mut self) -> Result<(), KnxError> {
        if !self.connected {
            return Ok(());
        }
        tracing::info!(target = %self.target, "KNX T_Disconnect");
        self.connected = false;
        let npdu = encode_npdu(Tpci::Disconnect, None)?;
        let frame = CemiFrame::l_data_req_system(
            self.bus.assigned_address(),
            CemiDestination::Individual(self.target),
            npdu,
        );
        self.bus.send_cemi(frame).await
    }

    async fn send_numbered_ack_only(&mut self, apdu: Apdu) -> Result<(), KnxError> {
        self.send_numbered_inner(apdu, false).await?;
        Ok(())
    }

    async fn send_and_expect(&mut self, apdu: Apdu) -> Result<Option<Apdu>, KnxError> {
        self.send_numbered_inner(apdu, true).await
    }

    async fn send_numbered_inner(
        &mut self,
        apdu: Apdu,
        expect_apdu: bool,
    ) -> Result<Option<Apdu>, KnxError> {
        if !self.connected {
            return Err(KnxError::Disconnected);
        }

        let seq = self.tx_seq;
        let npdu = encode_npdu(Tpci::NumberedData(seq), Some(&apdu))?;

        let mut attempt = 0usize;
        let mut got_ack = false;
        let mut received_apdu: Option<Apdu> = None;

        'retry: loop {
            attempt += 1;
            let frame = CemiFrame::l_data_req_system(
                self.bus.assigned_address(),
                CemiDestination::Individual(self.target),
                npdu.clone(),
            );
            tracing::debug!(
                dir = "TX",
                target = %self.target,
                tpci_seq = seq,
                attempt,
                expect_apdu,
                apdu = ?apdu,
                "KNX mgmt request"
            );
            self.bus.send_cemi(frame).await?;

            let deadline = Instant::now() + self.timeout;
            loop {
                let frame = match timeout_at(deadline, self.rx.recv()).await {
                    Ok(Ok(frame)) => frame,
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                    Ok(Err(broadcast::error::RecvError::Closed)) => {
                        tracing::warn!(target = %self.target, "KNX bus receiver closed");
                        return Err(KnxError::Disconnected);
                    }
                    Err(_) => {
                        tracing::warn!(
                            target = %self.target,
                            tpci_seq = seq,
                            attempt,
                            got_ack,
                            "KNX mgmt timeout"
                        );
                        if !got_ack && attempt < MAX_TRANSPORT_RETRIES {
                            if seq == 0 {
                                tracing::info!(
                                    target = %self.target,
                                    attempt,
                                    "re-sending KNX T_Connect before retry"
                                );
                                send_t_connect(self.bus, self.target).await?;
                            }
                            continue 'retry;
                        }
                        return Err(KnxError::Timeout);
                    }
                };

                if frame.message_code != CemiMessageCode::LDataInd || frame.source != self.target {
                    continue;
                }
                if let CemiDestination::Individual(dst) = frame.destination
                    && dst != self.bus.assigned_address()
                {
                    continue;
                }

                let Ok((tpci, maybe_apdu)) = decode_npdu(&frame.npdu) else {
                    continue;
                };

                match tpci {
                    Tpci::Disconnect => {
                        if seq == 0 && !got_ack && attempt < MAX_TRANSPORT_RETRIES {
                            tracing::warn!(
                                target = %self.target,
                                attempt,
                                "device sent T_Disconnect on seq=0; re-sending T_Connect"
                            );
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            send_t_connect(self.bus, self.target).await?;
                            continue 'retry;
                        }
                        tracing::warn!(target = %self.target, "device sent T_Disconnect");
                        self.connected = false;
                        return Err(KnxError::Disconnected);
                    }
                    Tpci::Ack(ack_seq) if ack_seq == seq => {
                        tracing::debug!(
                            dir = "RX",
                            target = %self.target,
                            tpci_seq = ack_seq,
                            "KNX T_ACK"
                        );
                        got_ack = true;
                        if !expect_apdu || received_apdu.is_some() {
                            break 'retry;
                        }
                    }
                    Tpci::Nak(nak_seq) if nak_seq == seq => {
                        tracing::warn!(
                            dir = "RX",
                            target = %self.target,
                            tpci_seq = nak_seq,
                            attempt,
                            "KNX T_NAK"
                        );
                        if attempt < MAX_TRANSPORT_RETRIES {
                            continue 'retry;
                        }
                        return Err(KnxError::TransportNak);
                    }
                    Tpci::NumberedData(in_seq) => {
                        tracing::debug!(
                            dir = "RX",
                            target = %self.target,
                            tpci_seq = in_seq,
                            expected_rx_seq = self.rx_seq,
                            apdu = ?maybe_apdu,
                            "KNX mgmt indication"
                        );
                        // Send T_ACK back immediately
                        let ack_npdu = encode_npdu(Tpci::Ack(in_seq), None)?;
                        let ack_frame = CemiFrame::l_data_req_system(
                            self.bus.assigned_address(),
                            CemiDestination::Individual(self.target),
                            ack_npdu,
                        );
                        self.bus.send_cemi(ack_frame).await?;

                        if in_seq == self.rx_seq {
                            self.rx_seq = (self.rx_seq + 1) & 0x0F;
                            if expect_apdu {
                                received_apdu = maybe_apdu;
                                if got_ack || received_apdu.is_some() {
                                    break 'retry;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        self.tx_seq = (self.tx_seq + 1) & 0x0F;
        Ok(received_apdu)
    }
}

async fn send_t_connect<B: KnxBus>(bus: &B, target: IndividualAddress) -> Result<(), KnxError> {
    let npdu = encode_npdu(Tpci::Connect, None)?;
    let frame = CemiFrame::l_data_req_system(
        bus.assigned_address(),
        CemiDestination::Individual(target),
        npdu,
    );
    tracing::info!(target = %target, "KNX T_Connect");
    bus.send_cemi(frame).await?;
    tokio::time::sleep(POST_CONNECT_DELAY).await;
    Ok(())
}

/// Broadcasts `A_IndividualAddress_Read` and collects responses from devices in programming mode.
pub async fn read_programming_mode_devices<B: KnxBus>(
    bus: &B,
    wait_timeout: Duration,
) -> Result<Vec<IndividualAddress>, KnxError> {
    let mut rx = bus.subscribe();
    let broadcast_ga = GroupAddress::from_be_bytes([0x00, 0x00]);
    let npdu = encode_npdu(Tpci::UnnumberedData, Some(&Apdu::IndividualAddressRead))?;
    let req = CemiFrame::l_data_req(
        bus.assigned_address(),
        CemiDestination::Group(broadcast_ga),
        npdu,
    );
    bus.send_cemi(req).await?;

    let deadline = Instant::now() + wait_timeout;
    let mut found = Vec::new();

    loop {
        match timeout_at(deadline, rx.recv()).await {
            Ok(Ok(frame)) => {
                if frame.message_code == CemiMessageCode::LDataInd
                    && let Ok((_, Some(Apdu::IndividualAddressResponse))) = decode_npdu(&frame.npdu)
                    && !found.contains(&frame.source)
                {
                    found.push(frame.source);
                }
            }
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(broadcast::error::RecvError::Closed)) => break,
            Err(_) => break,
        }
    }

    Ok(found)
}

/// Broadcasts `A_IndividualAddress_Write` to assign an Individual Address to a device in programming mode.
pub async fn write_individual_address<B: KnxBus>(
    bus: &B,
    new_pa: IndividualAddress,
) -> Result<(), KnxError> {
    let broadcast_ga = GroupAddress::from_be_bytes([0x00, 0x00]);
    let npdu = encode_npdu(
        Tpci::UnnumberedData,
        Some(&Apdu::IndividualAddressWrite(new_pa)),
    )?;
    let req = CemiFrame::l_data_req(
        bus.assigned_address(),
        CemiDestination::Group(broadcast_ga),
        npdu,
    );
    bus.send_cemi(req).await
}

/// Polls the bus at `poll_interval` up to `max_wait` until a single device is in programming mode.
///
/// Returns `KnxError::MultipleProgrammingDevices` if more than one device responds simultaneously,
/// or `KnxError::Timeout` if no device enters programming mode within `max_wait`.
pub async fn wait_for_programming_mode_device<B: KnxBus, F>(
    bus: &B,
    poll_interval: Duration,
    max_wait: Duration,
    mut on_poll: F,
) -> Result<IndividualAddress, KnxError>
where
    F: FnMut(usize, usize),
{
    let poll_ms = poll_interval.as_millis().max(1);
    let max_polls = usize::try_from(max_wait.as_millis().div_ceil(poll_ms))
        .unwrap_or(usize::MAX)
        .max(1);

    for poll in 1..=max_polls {
        on_poll(poll, max_polls);
        let found = read_programming_mode_devices(bus, poll_interval).await?;
        match found.as_slice() {
            [] => continue,
            [single] => return Ok(*single),
            many => {
                let list = many
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(KnxError::MultipleProgrammingDevices(list));
            }
        }
    }

    Err(KnxError::Timeout)
}

fn validate_property_range(total_count: u16, start_index: u16) -> Result<(), KnxError> {
    if total_count == 0 {
        return Err(KnxError::InvalidFrame("property count must be >= 1"));
    }
    let end_index = u32::from(start_index)
        .checked_add(u32::from(total_count) - 1)
        .ok_or(KnxError::InvalidFrame("property index overflow"))?;
    if end_index > u32::from(MAX_PROPERTY_START_INDEX) {
        return Err(KnxError::InvalidFrame(
            "property count (>15) or start_index (>4095) out of range",
        ));
    }
    Ok(())
}

fn max_property_elems_per_chunk(element_size: Option<usize>) -> u16 {
    let max = match element_size {
        Some(sz) if sz > 0 => {
            (MAX_STD_PROPERTY_PAYLOAD / sz).clamp(1, usize::from(MAX_PROPERTY_ELEMENTS))
        }
        _ => usize::from(MAX_PROPERTY_ELEMENTS),
    };
    u16::try_from(max).unwrap_or(MAX_PROPERTY_ELEMENTS)
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    struct MockProgrammingBus {
        host: IndividualAddress,
        tx: broadcast::Sender<CemiFrame>,
        polls_before_response: usize,
        response_pas: Vec<IndividualAddress>,
        poll_count: Arc<AtomicUsize>,
    }

    impl MockProgrammingBus {
        fn new(polls_before_response: usize, response_pas: Vec<IndividualAddress>) -> Self {
            let (tx, _) = broadcast::channel(32);
            Self {
                host: IndividualAddress::new(1, 1, 250).unwrap(),
                tx,
                polls_before_response,
                response_pas,
                poll_count: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl KnxBus for MockProgrammingBus {
        fn assigned_address(&self) -> IndividualAddress {
            self.host
        }

        fn send_cemi(
            &self,
            frame: CemiFrame,
        ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>> {
            Box::pin(async move {
                if let Ok((_, Some(Apdu::IndividualAddressRead))) = decode_npdu(&frame.npdu) {
                    let poll = self.poll_count.fetch_add(1, Ordering::SeqCst) + 1;
                    if poll >= self.polls_before_response {
                        let broadcast_ga = GroupAddress::from_be_bytes([0x00, 0x00]);
                        let npdu = encode_npdu(
                            Tpci::UnnumberedData,
                            Some(&Apdu::IndividualAddressResponse),
                        )?;
                        for &pa in &self.response_pas {
                            let _ = self.tx.send(CemiFrame {
                                message_code: CemiMessageCode::LDataInd,
                                ctrl1: 0xBC,
                                ctrl2: 0xE0,
                                source: pa,
                                destination: CemiDestination::Group(broadcast_ga),
                                npdu: npdu.clone(),
                            });
                        }
                    }
                }
                Ok(())
            })
        }

        fn subscribe(&self) -> broadcast::Receiver<CemiFrame> {
            self.tx.subscribe()
        }
    }

    #[tokio::test]
    async fn wait_for_programming_mode_detects_device_on_second_poll() {
        let target = IndividualAddress::new(1, 2, 10).unwrap();
        let bus = MockProgrammingBus::new(2, vec![target]);
        let mut seen_polls = Vec::new();

        let found = wait_for_programming_mode_device(
            &bus,
            Duration::from_millis(15),
            Duration::from_millis(150),
            |poll, max| seen_polls.push((poll, max)),
        )
        .await
        .unwrap();

        assert_eq!(found, target);
        assert_eq!(seen_polls, vec![(1, 10), (2, 10)]);
    }

    #[tokio::test]
    async fn wait_for_programming_mode_rejects_multiple_devices() {
        let bus = MockProgrammingBus::new(
            1,
            vec![
                IndividualAddress::new(1, 2, 10).unwrap(),
                IndividualAddress::new(1, 2, 11).unwrap(),
            ],
        );

        let err = wait_for_programming_mode_device(
            &bus,
            Duration::from_millis(15),
            Duration::from_millis(60),
            |_, _| {},
        )
        .await
        .unwrap_err();

        match err {
            KnxError::MultipleProgrammingDevices(list) => {
                assert!(list.contains("1.2.10"));
                assert!(list.contains("1.2.11"));
            }
            other => panic!("expected MultipleProgrammingDevices, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn wait_for_programming_mode_times_out_when_no_device_responds() {
        let bus = MockProgrammingBus::new(99, vec![IndividualAddress::new(1, 2, 10).unwrap()]);
        let mut polls = 0usize;

        let err = wait_for_programming_mode_device(
            &bus,
            Duration::from_millis(10),
            Duration::from_millis(30),
            |_, _| polls += 1,
        )
        .await
        .unwrap_err();

        assert!(matches!(err, KnxError::Timeout));
        assert_eq!(polls, 3);
    }

    #[derive(Clone)]
    struct PropertyCall {
        kind: &'static str,
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
        data: Vec<u8>,
    }

    struct MockPropertyBus {
        host: IndividualAddress,
        tx: broadcast::Sender<CemiFrame>,
        calls: std::sync::Mutex<Vec<PropertyCall>>,
    }

    impl MockPropertyBus {
        fn new() -> Self {
            let (tx, _) = broadcast::channel(64);
            Self {
                host: IndividualAddress::new(1, 1, 250).unwrap(),
                tx,
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl KnxBus for MockPropertyBus {
        fn assigned_address(&self) -> IndividualAddress {
            self.host
        }

        fn send_cemi(
            &self,
            frame: CemiFrame,
        ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>> {
            Box::pin(async move {
                let (tpci, maybe_apdu) = decode_npdu(&frame.npdu)?;
                if let Tpci::NumberedData(seq) = tpci {
                    let ack = CemiFrame::l_data_req(
                        frame.source,
                        CemiDestination::Individual(frame.source),
                        encode_npdu(Tpci::Ack(seq), None)?,
                    );
                    let _ = self.tx.send(CemiFrame {
                        message_code: CemiMessageCode::LDataInd,
                        ctrl1: ack.ctrl1,
                        ctrl2: ack.ctrl2,
                        source: IndividualAddress::new(1, 1, 77).unwrap(),
                        destination: CemiDestination::Individual(self.host),
                        npdu: ack.npdu,
                    });

                    let mut resp_apdu = None;
                    match maybe_apdu {
                        Some(Apdu::PropertyValueWrite {
                            object_index,
                            property_id,
                            count,
                            start_index,
                            data,
                        }) => {
                            self.calls.lock().unwrap().push(PropertyCall {
                                kind: "write",
                                object_index,
                                property_id,
                                count,
                                start_index,
                                data: data.clone(),
                            });
                            resp_apdu = Some(Apdu::PropertyValueResponse {
                                object_index,
                                property_id,
                                count,
                                start_index,
                                data,
                            });
                        }
                        Some(Apdu::PropertyValueRead {
                            object_index,
                            property_id,
                            count,
                            start_index,
                        }) => {
                            self.calls.lock().unwrap().push(PropertyCall {
                                kind: "read",
                                object_index,
                                property_id,
                                count,
                                start_index,
                                data: Vec::new(),
                            });
                            let data: Vec<u8> = (0..count)
                                .map(|i| u8::try_from((u16::from(i) + start_index) & 0xFF).unwrap())
                                .collect();
                            resp_apdu = Some(Apdu::PropertyValueResponse {
                                object_index,
                                property_id,
                                count,
                                start_index,
                                data,
                            });
                        }
                        Some(Apdu::FunctionPropertyCommand {
                            object_index,
                            property_id,
                            data,
                        }) => {
                            self.calls.lock().unwrap().push(PropertyCall {
                                kind: "function",
                                object_index,
                                property_id,
                                count: 1,
                                start_index: 0,
                                data: data.clone(),
                            });
                            let mut resp_data = data;
                            resp_data.push(0x99);
                            resp_apdu = Some(Apdu::FunctionPropertyStateResponse {
                                object_index,
                                property_id,
                                return_code: 0x00,
                                data: resp_data,
                            });
                        }
                        _ => {}
                    }

                    if let Some(apdu) = resp_apdu {
                        let npdu = encode_npdu(Tpci::NumberedData(seq), Some(&apdu))?;
                        let _ = self.tx.send(CemiFrame {
                            message_code: CemiMessageCode::LDataInd,
                            ctrl1: 0xBC,
                            ctrl2: 0x60,
                            source: IndividualAddress::new(1, 1, 77).unwrap(),
                            destination: CemiDestination::Individual(self.host),
                            npdu,
                        });
                    }
                }
                Ok(())
            })
        }

        fn subscribe(&self) -> broadcast::Receiver<CemiFrame> {
            self.tx.subscribe()
        }
    }

    #[tokio::test]
    async fn chunked_property_write_and_read_split_counts_above_15() {
        let bus = MockPropertyBus::new();
        let target = IndividualAddress::new(1, 1, 77).unwrap();
        let mut session = ManagementSession::connect(&bus, target, Duration::from_secs(1))
            .await
            .unwrap();

        // Generic01 (1 byte/elem), count = 16 -> 10 + 6 elements within standard APDU limit
        let g1_data: Vec<u8> = (1..=16).collect();
        let g1_resp = session
            .write_property_chunked(6, 212, 16, 1, &g1_data)
            .await
            .unwrap();
        assert_eq!(g1_resp, g1_data);

        // Generic08 (8 bytes/elem), count = 16 -> 16 chunks of 1 element
        let g8_data = vec![0xAB; 16 * 8];
        let g8_resp = session
            .write_property_chunked(6, 214, 16, 1, &g8_data)
            .await
            .unwrap();
        assert_eq!(g8_resp.len(), 16 * 8);

        // Read 16 elements of Generic01 -> 10 + 6 elements
        let read_g1 = session
            .read_property_chunked(6, 212, 16, 1, Some(1))
            .await
            .unwrap();
        assert_eq!(read_g1, (1..=16).collect::<Vec<u8>>());

        // Reject out-of-range end index > 4095
        let err = session
            .read_property_chunked(6, 212, 16, 4090, Some(1))
            .await
            .unwrap_err();
        assert!(matches!(err, KnxError::InvalidFrame(_)));

        let recorded = bus.calls.lock().unwrap().clone();
        assert_eq!(recorded[0].kind, "write");
        assert_eq!(recorded[0].object_index, 6);
        assert_eq!(
            (
                recorded[0].count,
                recorded[0].start_index,
                recorded[0].data.len()
            ),
            (10, 1, 10)
        );
        assert_eq!(
            (
                recorded[1].count,
                recorded[1].start_index,
                recorded[1].data.len()
            ),
            (6, 11, 6)
        );
        assert_eq!(
            recorded
                .iter()
                .filter(|c| c.kind == "write" && c.property_id == 214)
                .count(),
            16
        );
        assert_eq!(
            recorded
                .iter()
                .filter(|c| c.kind == "read")
                .map(|c| (c.count, c.start_index))
                .collect::<Vec<_>>(),
            vec![(10, 1), (6, 11)]
        );
    }

    #[tokio::test]
    async fn invoke_function_property_round_trip() {
        let bus = MockPropertyBus::new();
        let target = IndividualAddress::new(1, 1, 77).unwrap();
        let mut session = ManagementSession::connect(&bus, target, Duration::from_secs(1))
            .await
            .unwrap();

        let (rc, data) = session
            .invoke_function_property(4, 99, vec![0x11, 0x22])
            .await
            .unwrap();
        assert_eq!(rc, 0x00);
        assert_eq!(data, vec![0x11, 0x22, 0x99]);
    }

    struct RetryReconnectBus {
        host: IndividualAddress,
        target: IndividualAddress,
        tx: broadcast::Sender<CemiFrame>,
        sent_tpcis: std::sync::Mutex<Vec<(u8, Tpci)>>,
        connected: std::sync::atomic::AtomicBool,
        drop_first_connect: std::sync::atomic::AtomicBool,
    }

    impl RetryReconnectBus {
        fn new(target: IndividualAddress) -> Self {
            let (tx, _) = broadcast::channel(32);
            Self {
                host: IndividualAddress::new(15, 15, 242).unwrap(),
                target,
                tx,
                sent_tpcis: std::sync::Mutex::new(Vec::new()),
                connected: std::sync::atomic::AtomicBool::new(false),
                drop_first_connect: std::sync::atomic::AtomicBool::new(true),
            }
        }
    }

    impl KnxBus for RetryReconnectBus {
        fn assigned_address(&self) -> IndividualAddress {
            self.host
        }

        fn send_cemi(
            &self,
            frame: CemiFrame,
        ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>> {
            Box::pin(async move {
                let (tpci, maybe_apdu) = decode_npdu(&frame.npdu)?;
                self.sent_tpcis.lock().unwrap().push((frame.ctrl1, tpci));
                match tpci {
                    Tpci::Connect => {
                        // Simulate first T_Connect getting dropped on the bus.
                        if self
                            .drop_first_connect
                            .swap(false, std::sync::atomic::Ordering::SeqCst)
                        {
                            self.connected
                                .store(false, std::sync::atomic::Ordering::SeqCst);
                        } else {
                            self.connected
                                .store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                    Tpci::NumberedData(seq)
                        if self.connected.load(std::sync::atomic::Ordering::SeqCst) =>
                    {
                        if let Some(Apdu::DeviceDescriptorRead { descriptor_type: 0 }) = maybe_apdu
                        {
                            let ack = encode_npdu(Tpci::Ack(seq), None)?;
                            let _ = self.tx.send(CemiFrame {
                                message_code: CemiMessageCode::LDataInd,
                                ctrl1: 0xB0,
                                ctrl2: 0x60,
                                source: self.target,
                                destination: CemiDestination::Individual(self.host),
                                npdu: ack,
                            });
                            let resp = encode_npdu(
                                Tpci::NumberedData(0),
                                Some(&Apdu::DeviceDescriptorResponse {
                                    descriptor_type: 0,
                                    data: vec![0x07, 0x05],
                                }),
                            )?;
                            let _ = self.tx.send(CemiFrame {
                                message_code: CemiMessageCode::LDataInd,
                                ctrl1: 0xB0,
                                ctrl2: 0x60,
                                source: self.target,
                                destination: CemiDestination::Individual(self.host),
                                npdu: resp,
                            });
                        }
                    }
                    _ => {}
                }
                Ok(())
            })
        }

        fn subscribe(&self) -> broadcast::Receiver<CemiFrame> {
            self.tx.subscribe()
        }
    }

    #[tokio::test]
    async fn resends_t_connect_before_retrying_seq0() {
        let target = IndividualAddress::new(1, 9, 10).unwrap();
        let bus = RetryReconnectBus::new(target);
        let mut session = ManagementSession::connect(&bus, target, Duration::from_millis(80))
            .await
            .unwrap();

        let mask = session.read_device_descriptor().await.unwrap();
        assert_eq!(mask, MaskVersion::from_be_bytes([0x07, 0x05]));

        let sent = bus.sent_tpcis.lock().unwrap().clone();
        assert_eq!(
            sent,
            vec![
                (0xB0, Tpci::Connect),
                (0xB0, Tpci::NumberedData(0)),
                (0xB0, Tpci::Connect),
                (0xB0, Tpci::NumberedData(0)),
                (0xB0, Tpci::Ack(0)),
            ]
        );
    }
}
