use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::net::{SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::net::UdpSocket;
use tokio::sync::Mutex;

use crate::cemi::{CemiDestination, CemiFrame, CemiMessageCode};
use crate::error::KnxError;
use crate::knxnetip::{
    Hpai, KnxNetIpHeader, SERVICE_CONNECT_REQUEST, SERVICE_CONNECT_RESPONSE,
    SERVICE_CONNECTIONSTATE_REQUEST, SERVICE_CONNECTIONSTATE_RESPONSE, SERVICE_DISCONNECT_REQUEST,
    SERVICE_DISCONNECT_RESPONSE, SERVICE_SEARCH_REQUEST, SERVICE_SEARCH_RESPONSE,
    SERVICE_TUNNELING_ACK, SERVICE_TUNNELING_REQUEST, decode_tunneling_request,
    encode_tunneling_ack, encode_tunneling_request,
};
use crate::lsm::{
    OBJ_APP_PROGRAM, OBJ_DEVICE, PID_HARDWARE_TYPE, PID_LOAD_STATE_CONTROL, PID_MANUFACTURER_ID,
    PID_ORDER_INFO, PID_PROGMODE, PID_PROGRAM_VERSION, PID_RUN_STATE_CONTROL, PID_SERIAL_NUMBER,
    PID_TABLE_REFERENCE,
};
use crate::mgmt::{Apdu, Tpci, decode_npdu, encode_npdu};
use crate::types::{GroupAddress, IndividualAddress, MaskVersion};

const DEFAULT_MEMORY_SIZE: usize = 65_536;
const TUNNEL_CONNECTION_TYPE: u8 = 0x04;
const DIB_DEVICE_INFO: u8 = 0x01;
const DIB_SUPP_SVC_FAMILIES: u8 = 0x02;
const KNX_MEDIUM_TP1: u8 = 0x02;

/// Persistent state image of an emulated KNX device, loadable from and saveable to
/// human-readable hex-dump (`.hex`) or raw binary (`.bin`) files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulatedDeviceState {
    pub name: String,
    pub individual_address: IndividualAddress,
    pub mask_version: MaskVersion,
    pub manufacturer_id: u16,
    pub program_version: [u8; 5],
    pub serial_number: [u8; 6],
    pub hardware_type: [u8; 6],
    pub order_info: [u8; 10],
    pub programming_mode: bool,
    pub properties: BTreeMap<(u8, u8), Vec<u8>>,
    pub memory: Vec<u8>,
}

impl Default for EmulatedDeviceState {
    fn default() -> Self {
        Self {
            name: "Emulated KNX Device".to_string(),
            individual_address: IndividualAddress::new(1, 1, 1)
                .unwrap_or(IndividualAddress::from_be_bytes([0x11, 0x01])),
            mask_version: MaskVersion::new(0x07B0),
            manufacturer_id: 0x0083,
            program_version: [0x00, 0x83, 0x01, 0x55, 0x40],
            serial_number: [0x00, 0x83, 0x00, 0x00, 0x00, 0x01],
            hardware_type: [0x00, 0x83, 0x01, 0x55, 0x40, 0x00],
            order_info: *b"SCN-EMU-01",
            programming_mode: false,
            properties: BTreeMap::new(),
            memory: vec![0u8; DEFAULT_MEMORY_SIZE],
        }
    }
}

impl EmulatedDeviceState {
    /// Parses a `.hex` (hex dump + `# key=value` headers) or `.bin` (raw memory image) file.
    pub fn load_from_file(path: &Path) -> Result<Self, KnxError> {
        let is_bin = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bin"));

        if is_bin {
            let mut memory = std::fs::read(path)?;
            if memory.len() < DEFAULT_MEMORY_SIZE {
                memory.resize(DEFAULT_MEMORY_SIZE, 0);
            }
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Emulated KNX Device")
                .to_string();
            return Ok(Self {
                name,
                memory,
                ..Self::default()
            });
        }

        let content = std::fs::read_to_string(path)?;
        Self::from_hex_dump(&content)
    }

    /// Parses a hex-dump string with optional `# key=value` metadata headers and `# prop obj:pid=HEX`.
    pub fn from_hex_dump(text: &str) -> Result<Self, KnxError> {
        let mut state = Self::default();
        let mut cursor = 0usize;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                let meta = comment.trim();
                if let Some(prop_spec) = meta.strip_prefix("prop ") {
                    if let Some((obj_pid, hex_val)) = prop_spec.trim().split_once('=')
                        && let Some((obj_s, pid_s)) = obj_pid.trim().split_once(':')
                    {
                        let obj: u8 = obj_s.trim().parse().map_err(|_| {
                            KnxError::InvalidAddress(format!("invalid object index '{obj_s}'"))
                        })?;
                        let pid: u8 = pid_s.trim().parse().map_err(|_| {
                            KnxError::InvalidAddress(format!("invalid property id '{pid_s}'"))
                        })?;
                        let bytes = decode_hex_flexible(hex_val)?;
                        state.properties.insert((obj, pid), bytes);
                    }
                    continue;
                }
                if let Some((key, val)) = meta.split_once('=') {
                    apply_metadata_header(&mut state, key.trim(), val.trim())?;
                }
                continue;
            }

            if let Some((addr_part, bytes_part)) = line.split_once(':') {
                let clean_addr = addr_part
                    .trim()
                    .strip_prefix("0x")
                    .or_else(|| addr_part.trim().strip_prefix("0X"))
                    .unwrap_or(addr_part.trim());
                let addr = usize::from_str_radix(clean_addr, 16).map_err(|_| {
                    KnxError::InvalidAddress(format!("invalid hex dump address '{addr_part}'"))
                })?;
                let bytes = decode_hex_flexible(bytes_part)?;
                if addr + bytes.len() > state.memory.len() {
                    state.memory.resize(addr + bytes.len(), 0);
                }
                state.memory[addr..addr + bytes.len()].copy_from_slice(&bytes);
                cursor = addr + bytes.len();
            } else {
                let bytes = decode_hex_flexible(line)?;
                if cursor + bytes.len() > state.memory.len() {
                    state.memory.resize(cursor + bytes.len(), 0);
                }
                state.memory[cursor..cursor + bytes.len()].copy_from_slice(&bytes);
                cursor += bytes.len();
            }
        }

        if state.memory.len() < DEFAULT_MEMORY_SIZE {
            state.memory.resize(DEFAULT_MEMORY_SIZE, 0);
        }
        Ok(state)
    }

    /// Formats metadata, properties, and non-zero 16-byte memory blocks as a canonical hex dump.
    pub fn to_hex_dump(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(&mut out, "# name={}", self.name);
        let _ = writeln!(&mut out, "# pa={}", self.individual_address);
        let _ = writeln!(&mut out, "# mask={}", self.mask_version);
        let _ = writeln!(&mut out, "# manufacturer={:04X}", self.manufacturer_id);
        let _ = writeln!(
            &mut out,
            "# program_version={}",
            encode_hex_upper(&self.program_version)
        );
        let _ = writeln!(
            &mut out,
            "# serial={}",
            encode_hex_upper(&self.serial_number)
        );
        let _ = writeln!(
            &mut out,
            "# hardware_type={}",
            encode_hex_upper(&self.hardware_type)
        );
        let _ = writeln!(
            &mut out,
            "# order_info={}",
            encode_hex_upper(&self.order_info)
        );
        let _ = writeln!(&mut out, "# programming_mode={}", self.programming_mode);

        for ((obj, pid), val) in &self.properties {
            let _ = writeln!(&mut out, "# prop {obj}:{pid}={}", encode_hex_upper(val));
        }

        let mut wrote_any = false;
        for (chunk_idx, chunk) in self.memory.chunks(16).enumerate() {
            if chunk.iter().any(|&b| b != 0) {
                wrote_any = true;
                let addr = chunk_idx * 16;
                let _ = write!(&mut out, "{addr:04X}:");
                for b in chunk {
                    let _ = write!(&mut out, " {b:02X}");
                }
                out.push('\n');
            }
        }
        if !wrote_any {
            out.push_str("0000: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00\n");
        }
        out
    }

    /// Atomically persists the state to `.bin` or `.hex` via a temporary sibling file.
    pub fn save_to_file(&self, path: &Path) -> Result<(), KnxError> {
        let is_bin = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bin"));
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let tmp_name = format!(
            ".{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("wkx-emu-state")
        );
        let tmp_path = path.with_file_name(tmp_name);

        if is_bin {
            std::fs::write(&tmp_path, &self.memory)?;
        } else {
            std::fs::write(&tmp_path, self.to_hex_dump())?;
        }
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

/// Stateful KNX device responding to Transport Layer (`T_Connect`..`T_Disconnect`),
/// Device Descriptor, Memory Read/Write, Property Read/Write, LSM, and Individual Address frames.
#[derive(Debug, Clone)]
pub struct EmulatedDevice {
    pub state: EmulatedDeviceState,
    state_path: Option<PathBuf>,
    readonly: bool,
    dirty: bool,
    connected_peer: Option<IndividualAddress>,
    tx_seq: u8,
}

impl EmulatedDevice {
    /// Creates an in-memory emulated device without backing file persistence.
    pub fn in_memory(state: EmulatedDeviceState) -> Self {
        Self {
            state,
            state_path: None,
            readonly: false,
            dirty: false,
            connected_peer: None,
            tx_seq: 0,
        }
    }

    /// Loads an emulated device from a `.hex` or `.bin` state file.
    pub fn from_file(path: PathBuf, readonly: bool) -> Result<Self, KnxError> {
        let state = EmulatedDeviceState::load_from_file(&path)?;
        Ok(Self {
            state,
            state_path: Some(path),
            readonly,
            dirty: false,
            connected_peer: None,
            tx_seq: 0,
        })
    }

    /// Flushes modified state back to the backing file unless opened with `readonly`.
    pub fn flush_if_dirty(&mut self) -> Result<(), KnxError> {
        if self.dirty
            && !self.readonly
            && let Some(path) = self.state_path.as_deref()
        {
            self.state.save_to_file(path)?;
            self.dirty = false;
        }
        Ok(())
    }

    /// Processes a single incoming `L_Data` cEMI frame and returns any `L_Data.ind` response frames.
    pub fn handle_cemi(&mut self, frame: &CemiFrame) -> Result<Vec<CemiFrame>, KnxError> {
        match frame.destination {
            CemiDestination::Group(ga) if ga.raw() == 0 => self.handle_broadcast(frame),
            CemiDestination::Group(_) => Ok(Vec::new()),
            CemiDestination::Individual(dst) if dst == self.state.individual_address => {
                self.handle_individual(frame)
            }
            CemiDestination::Individual(_) => Ok(Vec::new()),
        }
    }

    fn handle_broadcast(&mut self, frame: &CemiFrame) -> Result<Vec<CemiFrame>, KnxError> {
        let Ok((tpci, maybe_apdu)) = decode_npdu(&frame.npdu) else {
            return Ok(Vec::new());
        };
        if tpci != Tpci::UnnumberedData {
            return Ok(Vec::new());
        }
        match maybe_apdu {
            Some(Apdu::IndividualAddressRead) if self.state.programming_mode => {
                let npdu =
                    encode_npdu(Tpci::UnnumberedData, Some(&Apdu::IndividualAddressResponse))?;
                Ok(vec![l_data_ind(
                    self.state.individual_address,
                    CemiDestination::Group(GroupAddress::from_be_bytes([0, 0])),
                    npdu,
                )])
            }
            Some(Apdu::IndividualAddressWrite(new_pa)) if self.state.programming_mode => {
                tracing::info!(
                    old_pa = %self.state.individual_address,
                    new_pa = %new_pa,
                    "emulated device updated IndividualAddress"
                );
                self.state.individual_address = new_pa;
                self.dirty = true;
                Ok(Vec::new())
            }
            _ => Ok(Vec::new()),
        }
    }

    fn handle_individual(&mut self, frame: &CemiFrame) -> Result<Vec<CemiFrame>, KnxError> {
        let Ok((tpci, maybe_apdu)) = decode_npdu(&frame.npdu) else {
            return Ok(Vec::new());
        };

        let mut replies = Vec::new();
        match tpci {
            Tpci::Connect => {
                self.connected_peer = Some(frame.source);
                self.tx_seq = 0;
                tracing::debug!(
                    device = %self.state.individual_address,
                    peer = %frame.source,
                    "emulated T_Connect"
                );
            }
            Tpci::Disconnect => {
                self.connected_peer = None;
                self.tx_seq = 0;
            }
            Tpci::Ack(_) | Tpci::Nak(_) => {}
            Tpci::NumberedData(seq) => {
                let ack_npdu = encode_npdu(Tpci::Ack(seq), None)?;
                replies.push(l_data_ind(
                    self.state.individual_address,
                    CemiDestination::Individual(frame.source),
                    ack_npdu,
                ));
                if let Some(apdu) = maybe_apdu
                    && let Some(resp_apdu) = self.handle_mgmt_apdu(apdu)?
                {
                    let resp_seq = self.tx_seq;
                    self.tx_seq = (self.tx_seq + 1) & 0x0F;
                    let resp_npdu = encode_npdu(Tpci::NumberedData(resp_seq), Some(&resp_apdu))?;
                    replies.push(l_data_ind(
                        self.state.individual_address,
                        CemiDestination::Individual(frame.source),
                        resp_npdu,
                    ));
                }
            }
            Tpci::UnnumberedData => {
                if let Some(apdu) = maybe_apdu
                    && let Some(resp_apdu) = self.handle_mgmt_apdu(apdu)?
                {
                    let resp_npdu = encode_npdu(Tpci::UnnumberedData, Some(&resp_apdu))?;
                    replies.push(l_data_ind(
                        self.state.individual_address,
                        CemiDestination::Individual(frame.source),
                        resp_npdu,
                    ));
                }
            }
        }

        Ok(replies)
    }

    fn handle_mgmt_apdu(&mut self, apdu: Apdu) -> Result<Option<Apdu>, KnxError> {
        match apdu {
            Apdu::DeviceDescriptorRead { descriptor_type } => {
                Ok(Some(Apdu::DeviceDescriptorResponse {
                    descriptor_type,
                    data: self.state.mask_version.to_be_bytes().to_vec(),
                }))
            }
            Apdu::MemoryRead { count, address } => {
                let start = usize::from(address);
                let len = usize::from(count);
                let end = start + len;
                if end > self.state.memory.len() {
                    self.state.memory.resize(end, 0);
                }
                let data = self.state.memory[start..end].to_vec();
                Ok(Some(Apdu::MemoryResponse {
                    count,
                    address,
                    data,
                }))
            }
            Apdu::MemoryWrite {
                count,
                address,
                data,
            } => {
                let start = usize::from(address);
                let len = usize::from(count).min(data.len());
                let end = start + len;
                if end > self.state.memory.len() {
                    self.state.memory.resize(end, 0);
                }
                self.state.memory[start..end].copy_from_slice(&data[..len]);
                self.dirty = true;
                Ok(None)
            }
            Apdu::PropertyValueRead {
                object_index,
                property_id,
                count,
                start_index,
            } => {
                let value = self.read_property(object_index, property_id);
                let resp_count = if value.is_empty() { 0 } else { count.max(1) };
                Ok(Some(Apdu::PropertyValueResponse {
                    object_index,
                    property_id,
                    count: resp_count,
                    start_index,
                    data: value,
                }))
            }
            Apdu::PropertyValueWrite {
                object_index,
                property_id,
                start_index,
                data,
                ..
            } => {
                let stored = self.write_property(object_index, property_id, &data);
                Ok(Some(Apdu::PropertyValueResponse {
                    object_index,
                    property_id,
                    count: 1,
                    start_index,
                    data: stored,
                }))
            }
            Apdu::FunctionPropertyCommand {
                object_index,
                property_id,
                ..
            }
            | Apdu::FunctionPropertyStateRead {
                object_index,
                property_id,
                ..
            } => Ok(Some(Apdu::FunctionPropertyStateResponse {
                object_index,
                property_id,
                return_code: 0x00,
                data: Vec::new(),
            })),
            Apdu::Restart => {
                self.connected_peer = None;
                self.tx_seq = 0;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn read_property(&self, object_index: u8, property_id: u8) -> Vec<u8> {
        if let Some(custom) = self.state.properties.get(&(object_index, property_id)) {
            return custom.clone();
        }
        match (object_index, property_id) {
            (OBJ_DEVICE, PID_SERIAL_NUMBER) => self.state.serial_number.to_vec(),
            (OBJ_DEVICE, PID_MANUFACTURER_ID) => self.state.manufacturer_id.to_be_bytes().to_vec(),
            (OBJ_DEVICE, PID_ORDER_INFO) => self.state.order_info.to_vec(),
            (OBJ_DEVICE, PID_PROGMODE) => vec![u8::from(self.state.programming_mode)],
            (OBJ_DEVICE, PID_HARDWARE_TYPE) => self.state.hardware_type.to_vec(),
            (OBJ_DEVICE | OBJ_APP_PROGRAM, PID_PROGRAM_VERSION) => {
                self.state.program_version.to_vec()
            }
            (obj, PID_LOAD_STATE_CONTROL) if (1..=4).contains(&obj) => vec![1],
            (OBJ_APP_PROGRAM, PID_RUN_STATE_CONTROL) => vec![1],
            (_, PID_TABLE_REFERENCE) => vec![0x40, 0x00],
            _ => vec![0x00],
        }
    }

    fn write_property(&mut self, object_index: u8, property_id: u8, data: &[u8]) -> Vec<u8> {
        let value = if property_id == PID_LOAD_STATE_CONTROL && !data.is_empty() {
            let next_state = match data[0] {
                1 => 2, // StartLoading -> Loading
                2 => 1, // LoadComplete -> Loaded
                3 => 2, // AdditionalLoadControls -> Loading
                4 => 0, // Unload -> Unloaded
                other => other,
            };
            vec![next_state]
        } else {
            data.to_vec()
        };

        if object_index == OBJ_DEVICE && property_id == PID_PROGMODE && !data.is_empty() {
            self.state.programming_mode = (data[0] & 0x01) != 0;
        }

        self.state
            .properties
            .insert((object_index, property_id), value.clone());
        self.dirty = true;
        value
    }
}

struct TunnelChannel {
    channel_id: u8,
    peer_addr: SocketAddr,
    assigned_pa: IndividualAddress,
    srv_seq: u8,
}

struct GatewayState {
    friendly_name: String,
    gateway_pa: IndividualAddress,
    next_channel: u8,
    channels: HashMap<u8, TunnelChannel>,
    devices: Vec<EmulatedDevice>,
}

/// Asynchronous UDP KNXnet/IP Tunneling + Discovery server routing frames across emulated devices.
pub struct MockKnxGateway {
    socket: Arc<UdpSocket>,
    local_v4: SocketAddrV4,
    state: Arc<Mutex<GatewayState>>,
    tx_lock: Arc<Mutex<()>>,
}

impl MockKnxGateway {
    /// Binds a mock KNXnet/IP gateway UDP socket on `addr` hosting `devices`.
    pub async fn bind(
        addr: SocketAddrV4,
        friendly_name: impl Into<String>,
        devices: Vec<EmulatedDevice>,
    ) -> Result<Self, KnxError> {
        let socket = UdpSocket::bind(addr).await?;
        let local_v4 = match socket.local_addr()? {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => {
                return Err(KnxError::InvalidAddress(
                    "MockKnxGateway requires IPv4 socket".to_string(),
                ));
            }
        };
        let state = GatewayState {
            friendly_name: friendly_name.into(),
            gateway_pa: IndividualAddress::new(15, 15, 0)?,
            next_channel: 1,
            channels: HashMap::new(),
            devices,
        };
        Ok(Self {
            socket: Arc::new(socket),
            local_v4,
            state: Arc::new(Mutex::new(state)),
            tx_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn local_addr(&self) -> SocketAddrV4 {
        self.local_v4
    }

    /// Runs the UDP packet handling loop indefinitely until an unrecoverable socket error occurs.
    pub async fn run(self) -> Result<(), KnxError> {
        let mut buf = [0u8; 2048];
        loop {
            let (len, peer) = self.socket.recv_from(&mut buf).await?;
            let packet = &buf[..len];
            if let Err(err) = self.handle_packet(packet, peer).await {
                tracing::debug!(peer = %peer, error = %err, "ignored malformed KNXnet/IP packet");
            }
        }
    }

    /// Spawns the gateway loop onto the current Tokio runtime and returns its join handle.
    pub fn spawn(self) -> tokio::task::JoinHandle<Result<(), KnxError>> {
        tokio::spawn(async move { self.run().await })
    }

    async fn handle_packet(&self, packet: &[u8], peer: SocketAddr) -> Result<(), KnxError> {
        let (header, body) = KnxNetIpHeader::decode(packet)?;
        match header.service_type {
            SERVICE_SEARCH_REQUEST => {
                let target = if body.len() >= 8 {
                    let hpai = Hpai::decode(body)?;
                    resolve_reply_addr(hpai.addr, peer)
                } else {
                    peer
                };
                let resp = {
                    let guard = self.state.lock().await;
                    encode_search_response(self.local_v4, guard.gateway_pa, &guard.friendly_name)?
                };
                self.socket.send_to(&resp, target).await?;
            }
            SERVICE_CONNECT_REQUEST => {
                if body.len() < 16 {
                    return Err(KnxError::InvalidFrame("CONNECT_REQUEST body too short"));
                }
                let ctrl_hpai = Hpai::decode(&body[..8])?;
                let data_hpai = Hpai::decode(&body[8..16])?;
                let ctrl_target = resolve_reply_addr(ctrl_hpai.addr, peer);
                let data_target = resolve_reply_addr(data_hpai.addr, peer);

                let (channel_id, assigned_pa) = {
                    let mut guard = self.state.lock().await;
                    let ch = guard.next_channel.max(1);
                    guard.next_channel = ch.wrapping_add(1).max(1);
                    let host = 240u8.saturating_add(ch % 15);
                    let assigned_pa = IndividualAddress::new(15, 15, host)?;
                    guard.channels.insert(
                        ch,
                        TunnelChannel {
                            channel_id: ch,
                            peer_addr: data_target,
                            assigned_pa,
                            srv_seq: 0,
                        },
                    );
                    (ch, assigned_pa)
                };

                tracing::info!(channel_id, assigned_pa = %assigned_pa, peer = %data_target, "mock tunnel connected");
                let resp = encode_connect_response(channel_id, 0x00, self.local_v4, assigned_pa)?;
                self.socket.send_to(&resp, ctrl_target).await?;
            }
            SERVICE_CONNECTIONSTATE_REQUEST => {
                if body.len() < 2 {
                    return Err(KnxError::InvalidFrame(
                        "CONNECTIONSTATE_REQUEST body too short",
                    ));
                }
                let channel_id = body[0];
                let target = if body.len() >= 10 {
                    resolve_reply_addr(Hpai::decode(&body[2..10])?.addr, peer)
                } else {
                    peer
                };
                let status = {
                    let guard = self.state.lock().await;
                    if guard.channels.contains_key(&channel_id) {
                        0x00
                    } else {
                        0x21
                    }
                };
                let resp =
                    encode_status_response(SERVICE_CONNECTIONSTATE_RESPONSE, channel_id, status)?;
                self.socket.send_to(&resp, target).await?;
            }
            SERVICE_DISCONNECT_REQUEST => {
                if body.len() < 2 {
                    return Err(KnxError::InvalidFrame("DISCONNECT_REQUEST body too short"));
                }
                let channel_id = body[0];
                let target = if body.len() >= 10 {
                    resolve_reply_addr(Hpai::decode(&body[2..10])?.addr, peer)
                } else {
                    peer
                };
                {
                    let mut guard = self.state.lock().await;
                    guard.channels.remove(&channel_id);
                }
                tracing::info!(channel_id, "mock tunnel disconnected");
                let resp = encode_status_response(SERVICE_DISCONNECT_RESPONSE, channel_id, 0x00)?;
                self.socket.send_to(&resp, target).await?;
            }
            SERVICE_TUNNELING_REQUEST => {
                let (channel_id, client_seq, cemi_bytes) = decode_tunneling_request(packet)?;
                let ack = encode_tunneling_ack(channel_id, client_seq, 0x00)?;
                self.socket.send_to(&ack, peer).await?;

                let mut frame = CemiFrame::decode(&cemi_bytes)?;
                let (peer_addr, assigned_pa, outbound_indications) = {
                    let mut guard = self.state.lock().await;
                    let Some(ch) = guard.channels.get(&channel_id) else {
                        return Ok(());
                    };
                    let peer_addr = ch.peer_addr;
                    let assigned_pa = ch.assigned_pa;
                    if frame.source.raw() == 0 {
                        frame.source = assigned_pa;
                    }

                    let mut replies = Vec::new();
                    for dev in &mut guard.devices {
                        let dev_replies = dev.handle_cemi(&frame)?;
                        replies.extend(dev_replies);
                        dev.flush_if_dirty()?;
                    }
                    (peer_addr, assigned_pa, replies)
                };

                // Send L_Data.con back on the originating channel if client sent L_Data.req
                if frame.message_code == CemiMessageCode::LDataReq {
                    let con_frame = CemiFrame {
                        message_code: CemiMessageCode::LDataCon,
                        ctrl1: frame.ctrl1 & !0x01,
                        ctrl2: frame.ctrl2,
                        source: assigned_pa,
                        destination: frame.destination,
                        npdu: frame.npdu.clone(),
                    };
                    self.send_tunnel_frame(channel_id, peer_addr, &con_frame)
                        .await?;

                    // Forward group telegrams to any other active channels
                    if matches!(frame.destination, CemiDestination::Group(_)) {
                        let other_targets: Vec<(u8, SocketAddr)> = {
                            let guard = self.state.lock().await;
                            guard
                                .channels
                                .values()
                                .filter(|c| c.channel_id != channel_id)
                                .map(|c| (c.channel_id, c.peer_addr))
                                .collect()
                        };
                        let ind_frame = l_data_ind(frame.source, frame.destination, frame.npdu);
                        for (other_ch, other_addr) in other_targets {
                            let _ = self
                                .send_tunnel_frame(other_ch, other_addr, &ind_frame)
                                .await;
                        }
                    }
                }

                for ind in outbound_indications {
                    self.send_tunnel_frame(channel_id, peer_addr, &ind).await?;
                }
            }
            SERVICE_TUNNELING_ACK => {}
            _ => {}
        }
        Ok(())
    }

    async fn send_tunnel_frame(
        &self,
        channel_id: u8,
        target: SocketAddr,
        frame: &CemiFrame,
    ) -> Result<(), KnxError> {
        let _tx_guard = self.tx_lock.lock().await;
        let srv_seq = {
            let mut guard = self.state.lock().await;
            let Some(ch) = guard.channels.get_mut(&channel_id) else {
                return Ok(());
            };
            let seq = ch.srv_seq;
            ch.srv_seq = ch.srv_seq.wrapping_add(1);
            seq
        };
        let bytes = frame.encode()?;
        let pkt = encode_tunneling_request(channel_id, srv_seq, &bytes)?;
        self.socket.send_to(&pkt, target).await?;
        Ok(())
    }
}

fn l_data_ind(source: IndividualAddress, destination: CemiDestination, npdu: Vec<u8>) -> CemiFrame {
    let ctrl2 = match destination {
        CemiDestination::Group(_) => 0xE0,
        CemiDestination::Individual(_) => 0x60,
    };
    CemiFrame {
        message_code: CemiMessageCode::LDataInd,
        ctrl1: 0xBC,
        ctrl2,
        source,
        destination,
        npdu,
    }
}

fn resolve_reply_addr(hpai: SocketAddrV4, udp_peer: SocketAddr) -> SocketAddr {
    let ip = if hpai.ip().is_unspecified() {
        udp_peer.ip()
    } else {
        std::net::IpAddr::V4(*hpai.ip())
    };
    let port = if hpai.port() == 0 {
        udp_peer.port()
    } else {
        hpai.port()
    };
    SocketAddr::new(ip, port)
}

fn encode_search_response(
    control_endpoint: SocketAddrV4,
    gateway_pa: IndividualAddress,
    friendly_name: &str,
) -> Result<Vec<u8>, KnxError> {
    let hpai = Hpai::new(control_endpoint).encode();

    let mut dib_dev = [0u8; 54];
    dib_dev[0] = 54;
    dib_dev[1] = DIB_DEVICE_INFO;
    dib_dev[2] = KNX_MEDIUM_TP1;
    dib_dev[3] = 0x00;
    let pa = gateway_pa.to_be_bytes();
    dib_dev[4] = pa[0];
    dib_dev[5] = pa[1];
    dib_dev[8..14].copy_from_slice(&[0x00, 0x00, 0x57, 0x4B, 0x58, 0x01]);
    dib_dev[14..18].copy_from_slice(&[224, 0, 23, 12]);
    dib_dev[18..24].copy_from_slice(&[0x02, 0x57, 0x4B, 0x58, 0x00, 0x01]);
    let name_bytes = friendly_name.as_bytes();
    let copy_len = name_bytes.len().min(30);
    dib_dev[24..24 + copy_len].copy_from_slice(&name_bytes[..copy_len]);

    let dib_svc = [6u8, DIB_SUPP_SVC_FAMILIES, 0x02, 0x01, 0x04, 0x01];
    let body_len = hpai.len() + dib_dev.len() + dib_svc.len();
    let header = KnxNetIpHeader::encode(SERVICE_SEARCH_RESPONSE, body_len)?;

    let mut buf = Vec::with_capacity(header.len() + body_len);
    buf.extend_from_slice(&header);
    buf.extend_from_slice(&hpai);
    buf.extend_from_slice(&dib_dev);
    buf.extend_from_slice(&dib_svc);
    Ok(buf)
}

fn encode_connect_response(
    channel_id: u8,
    status: u8,
    data_endpoint: SocketAddrV4,
    assigned_pa: IndividualAddress,
) -> Result<Vec<u8>, KnxError> {
    let hpai = Hpai::new(data_endpoint).encode();
    let pa = assigned_pa.to_be_bytes();
    let crd = [0x04u8, TUNNEL_CONNECTION_TYPE, pa[0], pa[1]];
    let body_len = 2 + hpai.len() + crd.len();
    let header = KnxNetIpHeader::encode(SERVICE_CONNECT_RESPONSE, body_len)?;

    let mut buf = Vec::with_capacity(header.len() + body_len);
    buf.extend_from_slice(&header);
    buf.push(channel_id);
    buf.push(status);
    buf.extend_from_slice(&hpai);
    buf.extend_from_slice(&crd);
    Ok(buf)
}

fn encode_status_response(service: u16, channel_id: u8, status: u8) -> Result<Vec<u8>, KnxError> {
    let header = KnxNetIpHeader::encode(service, 2)?;
    let mut buf = Vec::with_capacity(8);
    buf.extend_from_slice(&header);
    buf.push(channel_id);
    buf.push(status);
    Ok(buf)
}

fn apply_metadata_header(
    state: &mut EmulatedDeviceState,
    key: &str,
    val: &str,
) -> Result<(), KnxError> {
    match key {
        "name" => state.name = val.to_string(),
        "pa" => state.individual_address = val.parse()?,
        "mask" => state.mask_version = val.parse()?,
        "manufacturer" => {
            let clean = val
                .strip_prefix("0x")
                .or_else(|| val.strip_prefix("0X"))
                .unwrap_or(val);
            state.manufacturer_id = u16::from_str_radix(clean, 16).map_err(|_| {
                KnxError::InvalidAddress(format!("invalid manufacturer hex '{val}'"))
            })?;
        }
        "program_version" => {
            let bytes = decode_hex_flexible(val)?;
            state.program_version = copy_fixed::<5>(&bytes)?;
        }
        "serial" => {
            let bytes = decode_hex_flexible(val)?;
            state.serial_number = copy_fixed::<6>(&bytes)?;
        }
        "hardware_type" => {
            let bytes = decode_hex_flexible(val)?;
            state.hardware_type = copy_fixed::<6>(&bytes)?;
        }
        "order_info" => {
            let bytes = decode_hex_flexible(val)?;
            state.order_info = copy_fixed::<10>(&bytes)?;
        }
        "programming_mode" => {
            state.programming_mode = matches!(val, "1" | "true" | "TRUE" | "True");
        }
        _ => {}
    }
    Ok(())
}

fn copy_fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], KnxError> {
    if bytes.len() != N {
        return Err(KnxError::InvalidFrame("unexpected fixed hex field length"));
    }
    let mut out = [0u8; N];
    out.copy_from_slice(bytes);
    Ok(out)
}

fn decode_hex_flexible(input: &str) -> Result<Vec<u8>, KnxError> {
    let clean: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if !clean.len().is_multiple_of(2) {
        return Err(KnxError::InvalidFrame("odd number of hex digits"));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.as_bytes().chunks_exact(2) {
        let hex_pair =
            std::str::from_utf8(pair).map_err(|_| KnxError::InvalidFrame("non-utf8 hex token"))?;
        let byte = u8::from_str_radix(hex_pair, 16)
            .map_err(|_| KnxError::InvalidFrame("invalid hex digit"))?;
        out.push(byte);
    }
    Ok(out)
}

fn encode_hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::time::Duration;

    use super::*;
    use crate::knxnetip::{decode_search_response, encode_search_request};
    use crate::lsm::{LoadStep, OBJ_ADDR_TABLE, OBJ_ASSOC_TABLE, execute_load_procedure};
    use crate::transport::ManagementSession;
    use crate::tunnel::TunnelingClient;

    fn temp_hex_path(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("wkx-emu-{label}-{nanos}.hex"))
    }

    #[test]
    fn hex_dump_round_trip_preserves_metadata_properties_and_memory() {
        let mut original = EmulatedDeviceState {
            name: "MDT DALI Gateway".to_string(),
            individual_address: "1.2.34".parse().expect("PA"),
            mask_version: MaskVersion::new(0x07B0),
            manufacturer_id: 0x0083,
            programming_mode: true,
            ..Default::default()
        };
        original.properties.insert((3, 5), vec![0x01]);
        original.memory[0x4000..0x4004].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let dump = original.to_hex_dump();
        let parsed = EmulatedDeviceState::from_hex_dump(&dump).expect("parse hex dump");

        assert_eq!(parsed.name, original.name);
        assert_eq!(parsed.individual_address, original.individual_address);
        assert_eq!(parsed.mask_version, original.mask_version);
        assert_eq!(parsed.manufacturer_id, original.manufacturer_id);
        assert_eq!(parsed.programming_mode, original.programming_mode);
        assert_eq!(parsed.properties.get(&(3, 5)), Some(&vec![0x01]));
        assert_eq!(&parsed.memory[0x4000..0x4004], &[0xDE, 0xAD, 0xBE, 0xEF]);
    }

    #[tokio::test]
    async fn mock_gateway_supports_discovery_read_write_verify_and_persistence() {
        let path = temp_hex_path("gateway");
        let state = EmulatedDeviceState {
            name: "SCN-DA641.04 Emu".to_string(),
            individual_address: "1.1.77".parse().expect("PA"),
            manufacturer_id: 0x0083,
            ..Default::default()
        };
        state.save_to_file(&path).expect("save initial state");

        let dev = EmulatedDevice::from_file(path.clone(), false).expect("load device");
        let gw = MockKnxGateway::bind(
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            "wkx Test Mock GW",
            vec![dev],
        )
        .await
        .expect("bind gateway");
        let gw_addr = gw.local_addr();
        let handle = gw.spawn();

        // 1. Verify SEARCH_REQUEST / SEARCH_RESPONSE discovery works against gateway
        let probe = UdpSocket::bind("127.0.0.1:0").await.expect("bind probe");
        let probe_addr = match probe.local_addr().expect("probe addr") {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => panic!("expected v4"),
        };
        let search_req = encode_search_request(probe_addr).expect("encode search");
        probe
            .send_to(&search_req, SocketAddr::V4(gw_addr))
            .await
            .expect("send search");
        let mut buf = [0u8; 512];
        let (n, _) = tokio::time::timeout(Duration::from_secs(2), probe.recv_from(&mut buf))
            .await
            .expect("search timeout")
            .expect("recv search");
        let discovered = decode_search_response(&buf[..n]).expect("decode search");
        assert_eq!(discovered.friendly_name, "wkx Test Mock GW");
        assert!(discovered.supports_tunneling);

        // 2. Connect TunnelingClient + ManagementSession
        let target: IndividualAddress = "1.1.77".parse().expect("target PA");
        let client = TunnelingClient::connect(SocketAddr::V4(gw_addr), Duration::from_secs(2))
            .await
            .expect("connect tunnel");
        let mut mgmt = ManagementSession::connect(&client, target, Duration::from_secs(2))
            .await
            .expect("connect mgmt");

        let mask = mgmt.read_device_descriptor().await.expect("read mask");
        assert_eq!(mask, MaskVersion::new(0x07B0));

        let mfr = mgmt
            .read_property(OBJ_DEVICE, PID_MANUFACTURER_ID, 1, 1)
            .await
            .expect("read manufacturer");
        assert_eq!(mfr, vec![0x00, 0x83]);

        // 3. Verified memory write + read back
        let payload = b"HELLO_WKX_EMU_1234";
        mgmt.write_memory_verified(0x4100, payload)
            .await
            .expect("write verified");
        let read_back = mgmt
            .read_memory(0x4100, payload.len())
            .await
            .expect("read memory");
        assert_eq!(read_back, payload);

        // 4. Execute full LoadProcedure (CompareProp + Unload + Load + RelSegment + WriteRelMem + LoadCompleted)
        let steps = vec![
            LoadStep::CompareProp {
                object_index: OBJ_DEVICE,
                property_id: PID_MANUFACTURER_ID,
                expected: vec![0x00, 0x83],
            },
            LoadStep::Unload {
                object_index: OBJ_ADDR_TABLE,
            },
            LoadStep::Load {
                object_index: OBJ_ADDR_TABLE,
            },
            LoadStep::RelSegment {
                object_index: OBJ_ADDR_TABLE,
                size: 8,
                mode: 1,
                fill: 0,
            },
            LoadStep::WriteRelMem {
                address: 0x4200,
                data: vec![0x01, 0x11, 0x77, 0x00],
            },
            LoadStep::LoadCompleted {
                object_index: OBJ_ADDR_TABLE,
            },
            LoadStep::LoadCompleted {
                object_index: OBJ_ASSOC_TABLE,
            },
        ];
        execute_load_procedure(&mut mgmt, MaskVersion::new(0x07B0), &steps, |_| {})
            .await
            .expect("execute load procedure");

        mgmt.disconnect().await.expect("disconnect mgmt");
        client.disconnect().await.expect("disconnect tunnel");
        handle.abort();

        // 5. Verify .hex state file persisted both memory writes on disk
        let reloaded = EmulatedDeviceState::load_from_file(&path).expect("reload persisted state");
        assert_eq!(&reloaded.memory[0x4100..0x4100 + payload.len()], payload);
        assert_eq!(&reloaded.memory[0x4200..0x4204], &[0x01, 0x11, 0x77, 0x00]);
        let _ = std::fs::remove_file(&path);
    }
}
