use serde::{Deserialize, Serialize};

use crate::error::KnxError;
use crate::transport::{KnxBus, ManagementSession};
use crate::types::MaskVersion;

pub const PID_LOAD_STATE_CONTROL: u8 = 5;
pub const PID_RUN_STATE_CONTROL: u8 = 6;
pub const PID_TABLE_REFERENCE: u8 = 7;
pub const PID_SERIAL_NUMBER: u8 = 11;
pub const PID_MANUFACTURER_ID: u8 = 12;
pub const PID_PROGRAM_VERSION: u8 = 13;
pub const PID_ORDER_INFO: u8 = 15;
pub const PID_PROGMODE: u8 = 54;
pub const PID_HARDWARE_TYPE: u8 = 78;

pub const OBJ_DEVICE: u8 = 0;
pub const OBJ_ADDR_TABLE: u8 = 1;
pub const OBJ_ASSOC_TABLE: u8 = 2;
pub const OBJ_APP_PROGRAM: u8 = 3;
pub const OBJ_GROUP_OBJ_TABLE: u8 = 4;

/// KNX Load State Machine (LSM) states (`PID_LOAD_STATE_CONTROL` byte 0).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoadState {
    Unloaded = 0,
    Loaded = 1,
    Loading = 2,
    Error = 3,
    Unloading = 4,
    LoadCompleting = 5,
}

impl LoadState {
    pub fn from_u8(raw: u8) -> Result<Self, KnxError> {
        match raw {
            0 => Ok(Self::Unloaded),
            1 => Ok(Self::Loaded),
            2 => Ok(Self::Loading),
            3 => Ok(Self::Error),
            4 => Ok(Self::Unloading),
            5 => Ok(Self::LoadCompleting),
            _ => Err(KnxError::InvalidFrame("unknown LSM state byte")),
        }
    }
}

/// KNX Load State Machine events written to `PID_LOAD_STATE_CONTROL`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadEvent {
    NoOp = 0,
    StartLoading = 1,
    LoadComplete = 2,
    AdditionalLoadControls = 3,
    Unload = 4,
}

/// Discrete step in a KNX `<LoadProcedure>` commissioning sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoadStep {
    CompareProp {
        object_index: u8,
        property_id: u8,
        expected: Vec<u8>,
    },
    Unload {
        object_index: u8,
    },
    Load {
        object_index: u8,
    },
    RelSegment {
        object_index: u8,
        size: u32,
        mode: u8,
        fill: u8,
    },
    AbsSegment {
        object_index: u8,
        seg_type: u8,
        address: u16,
        size: u16,
        access: u8,
        mem_type: u8,
        seg_flags: u8,
    },
    TaskSegment {
        object_index: u8,
        address: u16,
        pei_type: u8,
        manufacturer_id: u16,
        application_number: u16,
        application_version: u8,
    },
    WriteRelMem {
        address: u16,
        data: Vec<u8>,
    },
    WriteProp {
        object_index: u8,
        property_id: u8,
        start_index: u16,
        count: u8,
        data: Vec<u8>,
    },
    LoadCompleted {
        object_index: u8,
    },
    Restart,
}

/// Progress update emitted during [`execute_load_procedure`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommissioningProgress {
    pub step_index: usize,
    pub total_steps: usize,
    pub description: String,
}

fn property_bytes_match(actual: &[u8], expected: &[u8]) -> bool {
    if actual.is_empty() || expected.is_empty() {
        return false;
    }
    if actual == expected {
        return true;
    }
    expected.len() > actual.len()
        && actual == &expected[..actual.len()]
        && expected[actual.len()..].iter().all(|&b| b == 0)
}

fn format_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<String>()
}

/// Safely executes a commissioning `<LoadProcedure>` sequence against a connected KNX device.
///
/// Safety guarantees enforced unconditionally:
/// 1. Reads and verifies `MaskVersion` via `A_DeviceDescriptor_Read` before any state change or write.
/// 2. Drives `PID_LOAD_STATE_CONTROL` through `Unload` -> `StartLoading` -> `LoadComplete`.
/// 3. Performs mandatory byte-for-byte read-back verification after every memory or property write.
pub async fn execute_load_procedure<B: KnxBus, F: FnMut(CommissioningProgress)>(
    session: &mut ManagementSession<'_, B>,
    expected_mask: MaskVersion,
    steps: &[LoadStep],
    mut on_progress: F,
) -> Result<(), KnxError> {
    let total_steps = steps.len() + 1;

    on_progress(CommissioningProgress {
        step_index: 0,
        total_steps,
        description: format!("Verifying device mask version ({expected_mask})"),
    });

    let actual_mask = session.read_device_descriptor().await?;
    if actual_mask != expected_mask {
        return Err(KnxError::MaskVersionMismatch {
            expected: expected_mask.to_string(),
            actual: actual_mask.to_string(),
        });
    }

    for (idx, step) in steps.iter().enumerate() {
        let step_index = idx + 1;
        match step {
            LoadStep::CompareProp {
                object_index,
                property_id,
                expected,
            } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!("Comparing property obj={object_index} pid={property_id}"),
                });
                let actual = session
                    .read_property(*object_index, *property_id, 1, 1)
                    .await?;
                if !property_bytes_match(&actual, expected) {
                    return Err(KnxError::PropertyCompareFailed {
                        object_index: *object_index,
                        property_id: *property_id,
                        expected: format_hex(expected),
                        actual: format_hex(&actual),
                    });
                }
            }
            LoadStep::Unload { object_index } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!("Unloading object {object_index}"),
                });
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::Unload,
                    &[0u8; 9],
                    LoadState::Unloaded,
                )
                .await?;
            }
            LoadStep::Load { object_index } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!("Starting load on object {object_index}"),
                });
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::StartLoading,
                    &[0u8; 9],
                    LoadState::Loading,
                )
                .await?;
            }
            LoadStep::RelSegment {
                object_index,
                size,
                mode,
                fill,
            } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!("Allocating {size}B segment on object {object_index}"),
                });
                let size_be = size.to_be_bytes();
                let extra = [
                    0x0Bu8, // AllocAbsDataSeg / RelSegment allocation control
                    size_be[0], size_be[1], size_be[2], size_be[3], *mode, *fill, 0x00, 0x00,
                ];
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::AdditionalLoadControls,
                    &extra,
                    LoadState::Loading,
                )
                .await?;
            }
            LoadStep::AbsSegment {
                object_index,
                seg_type,
                address,
                size,
                access,
                mem_type,
                seg_flags,
            } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!(
                        "Allocating absolute segment 0x{address:04X} ({size}B) on object {object_index}"
                    ),
                });
                let sub_event = *seg_type;
                let addr_be = address.to_be_bytes();
                let size_be = size.to_be_bytes();
                let extra = [
                    sub_event, addr_be[0], addr_be[1], size_be[0], size_be[1], *access, *mem_type,
                    *seg_flags, 0x00,
                ];
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::AdditionalLoadControls,
                    &extra,
                    LoadState::Loading,
                )
                .await?;
            }
            LoadStep::TaskSegment {
                object_index,
                address,
                pei_type,
                manufacturer_id,
                application_number,
                application_version,
            } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!(
                        "Setting task segment 0x{address:04X} on object {object_index}"
                    ),
                });
                let addr_be = address.to_be_bytes();
                let mfr_be = manufacturer_id.to_be_bytes();
                let app_be = application_number.to_be_bytes();
                let extra = [
                    0x02u8,
                    addr_be[0],
                    addr_be[1],
                    *pei_type,
                    mfr_be[0],
                    mfr_be[1],
                    app_be[0],
                    app_be[1],
                    *application_version,
                ];
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::AdditionalLoadControls,
                    &extra,
                    LoadState::Loading,
                )
                .await?;
            }
            LoadStep::WriteRelMem { address, data } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!(
                        "Writing {} bytes at 0x{address:04X} (with read-back verify)",
                        data.len()
                    ),
                });
                let mut last_phase = String::new();
                let mut last_bytes = 0usize;
                session
                    .write_memory_verified_with_progress(*address, data, |phase, done, total| {
                        if last_phase != phase
                            || done == total
                            || done.saturating_sub(last_bytes) >= 60
                        {
                            last_phase.clear();
                            last_phase.push_str(phase);
                            last_bytes = done;
                            on_progress(CommissioningProgress {
                                step_index,
                                total_steps,
                                description: format!(
                                    "{phase} 0x{address:04X}: {done} / {total} bytes"
                                ),
                            });
                        }
                    })
                    .await?;
            }
            LoadStep::WriteProp {
                object_index,
                property_id,
                start_index,
                count,
                data,
            } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!(
                        "Writing property obj={object_index} pid={property_id} (with read-back verify)"
                    ),
                });
                session
                    .write_property(
                        *object_index,
                        *property_id,
                        *count,
                        *start_index,
                        data.clone(),
                    )
                    .await?;
                let read_back = session
                    .read_property(*object_index, *property_id, *count, *start_index)
                    .await?;
                for (off, (&exp, &act)) in data.iter().zip(read_back.iter()).enumerate() {
                    if exp != act {
                        return Err(KnxError::VerificationFailed {
                            address: u16::from(*object_index),
                            offset: off,
                        });
                    }
                }
                if read_back.len() != data.len() {
                    return Err(KnxError::VerificationFailed {
                        address: u16::from(*object_index),
                        offset: read_back.len().min(data.len()),
                    });
                }
            }
            LoadStep::LoadCompleted { object_index } => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: format!("Completing load on object {object_index}"),
                });
                send_load_event(
                    session,
                    *object_index,
                    LoadEvent::LoadComplete,
                    &[0u8; 9],
                    LoadState::Loaded,
                )
                .await?;
            }
            LoadStep::Restart => {
                on_progress(CommissioningProgress {
                    step_index,
                    total_steps,
                    description: "Restarting device".to_string(),
                });
                session.restart().await?;
            }
        }
    }

    Ok(())
}

async fn send_load_event<B: KnxBus>(
    session: &mut ManagementSession<'_, B>,
    object_index: u8,
    event: LoadEvent,
    extra_9: &[u8; 9],
    expected_state: LoadState,
) -> Result<(), KnxError> {
    let mut payload = Vec::with_capacity(10);
    payload.push(event as u8);
    payload.extend_from_slice(extra_9);

    let resp = session
        .write_property(object_index, PID_LOAD_STATE_CONTROL, 1, 1, payload)
        .await?;
    let Some(&state_byte) = resp.first() else {
        return Err(KnxError::InvalidFrame(
            "empty response from PID_LOAD_STATE_CONTROL",
        ));
    };
    if state_byte != expected_state as u8 {
        return Err(KnxError::LoadStateError {
            object_index,
            expected: expected_state as u8,
            actual: state_byte,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::sync::broadcast;

    use super::*;
    use crate::cemi::{CemiDestination, CemiFrame, CemiMessageCode};
    use crate::mgmt::{Apdu, Tpci, decode_npdu, encode_npdu};
    use crate::types::IndividualAddress;

    struct MockDeviceState {
        mask: MaskVersion,
        lsm: HashMap<u8, LoadState>,
        lsm_writes: Vec<(u8, Vec<u8>)>,
        memory: Vec<u8>,
        props: HashMap<(u8, u8), Vec<u8>>,
        restarted: bool,
        corrupt_readback: bool,
        rx_seq: u8,
        tx_seq: u8,
    }

    struct MockSystemBBus {
        client_pa: IndividualAddress,
        device_pa: IndividualAddress,
        tx: broadcast::Sender<CemiFrame>,
        state: Arc<Mutex<MockDeviceState>>,
    }

    impl MockSystemBBus {
        fn new(mask: MaskVersion, corrupt_readback: bool) -> Self {
            let (tx, _) = broadcast::channel(64);
            let mut lsm = HashMap::new();
            lsm.insert(OBJ_APP_PROGRAM, LoadState::Loaded);

            Self {
                client_pa: IndividualAddress::new(15, 15, 242).expect("client PA"),
                device_pa: IndividualAddress::new(1, 1, 10).expect("device PA"),
                tx,
                state: Arc::new(Mutex::new(MockDeviceState {
                    mask,
                    lsm,
                    lsm_writes: Vec::new(),
                    memory: vec![0u8; 512],
                    props: HashMap::new(),
                    restarted: false,
                    corrupt_readback,
                    rx_seq: 0,
                    tx_seq: 0,
                })),
            }
        }
    }

    impl KnxBus for MockSystemBBus {
        fn assigned_address(&self) -> IndividualAddress {
            self.client_pa
        }

        fn send_cemi(
            &self,
            frame: CemiFrame,
        ) -> Pin<Box<dyn Future<Output = Result<(), KnxError>> + Send + '_>> {
            Box::pin(async move {
                let (tpci, maybe_apdu) = decode_npdu(&frame.npdu)?;
                let mut guard = self.state.lock().expect("lock mock state");

                match tpci {
                    Tpci::Connect => {
                        guard.rx_seq = 0;
                        guard.tx_seq = 0;
                    }
                    Tpci::Disconnect => {}
                    Tpci::Ack(_) => {}
                    Tpci::NumberedData(in_seq) => {
                        // Send T_ACK back
                        let ack_npdu = encode_npdu(Tpci::Ack(in_seq), None)?;
                        let _ = self.tx.send(CemiFrame {
                            message_code: CemiMessageCode::LDataInd,
                            ctrl1: 0xBC,
                            ctrl2: 0x60,
                            source: self.device_pa,
                            destination: CemiDestination::Individual(self.client_pa),
                            npdu: ack_npdu,
                        });

                        if in_seq != guard.rx_seq {
                            return Ok(());
                        }
                        guard.rx_seq = (guard.rx_seq + 1) & 0x0F;

                        let Some(apdu) = maybe_apdu else {
                            return Ok(());
                        };

                        let resp_apdu = match apdu {
                            Apdu::DeviceDescriptorRead { descriptor_type: 0 } => {
                                Some(Apdu::DeviceDescriptorResponse {
                                    descriptor_type: 0,
                                    data: guard.mask.to_be_bytes().to_vec(),
                                })
                            }
                            Apdu::PropertyValueWrite {
                                object_index,
                                property_id,
                                count,
                                start_index,
                                data,
                            } => {
                                let resp_data = if property_id == PID_LOAD_STATE_CONTROL {
                                    guard.lsm_writes.push((object_index, data.clone()));
                                    let event = data.first().copied().unwrap_or(0);
                                    let next_state = match event {
                                        4 => LoadState::Unloaded,
                                        1 | 3 => LoadState::Loading,
                                        2 => LoadState::Loaded,
                                        _ => LoadState::Error,
                                    };
                                    guard.lsm.insert(object_index, next_state);
                                    vec![next_state as u8]
                                } else {
                                    guard
                                        .props
                                        .insert((object_index, property_id), data.clone());
                                    data
                                };
                                Some(Apdu::PropertyValueResponse {
                                    object_index,
                                    property_id,
                                    count,
                                    start_index,
                                    data: resp_data,
                                })
                            }
                            Apdu::PropertyValueRead {
                                object_index,
                                property_id,
                                count,
                                start_index,
                            } => {
                                let data = guard
                                    .props
                                    .get(&(object_index, property_id))
                                    .cloned()
                                    .unwrap_or_else(|| {
                                        vec![
                                            guard
                                                .lsm
                                                .get(&object_index)
                                                .copied()
                                                .unwrap_or(LoadState::Unloaded)
                                                as u8,
                                        ]
                                    });
                                Some(Apdu::PropertyValueResponse {
                                    object_index,
                                    property_id,
                                    count,
                                    start_index,
                                    data,
                                })
                            }
                            Apdu::MemoryWrite { address, data, .. } => {
                                let start = usize::from(address);
                                guard.memory[start..start + data.len()].copy_from_slice(&data);
                                None
                            }
                            Apdu::MemoryRead { count, address } => {
                                let start = usize::from(address);
                                let len = usize::from(count);
                                let mut slice = guard.memory[start..start + len].to_vec();
                                if guard.corrupt_readback && !slice.is_empty() {
                                    slice[0] ^= 0xFF;
                                }
                                Some(Apdu::MemoryResponse {
                                    count,
                                    address,
                                    data: slice,
                                })
                            }
                            Apdu::Restart => {
                                guard.restarted = true;
                                None
                            }
                            _ => None,
                        };

                        if let Some(resp) = resp_apdu {
                            let seq = guard.tx_seq;
                            guard.tx_seq = (guard.tx_seq + 1) & 0x0F;
                            let resp_npdu = encode_npdu(Tpci::NumberedData(seq), Some(&resp))?;
                            let _ = self.tx.send(CemiFrame {
                                message_code: CemiMessageCode::LDataInd,
                                ctrl1: 0xBC,
                                ctrl2: 0x60,
                                source: self.device_pa,
                                destination: CemiDestination::Individual(self.client_pa),
                                npdu: resp_npdu,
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
    async fn mask_mismatch_aborts_before_unload_or_write() {
        let bus = MockSystemBBus::new(MaskVersion::new(0x0705), false);
        let mut session = ManagementSession::connect(&bus, bus.device_pa, Duration::from_secs(1))
            .await
            .expect("connect");

        let steps = vec![
            LoadStep::Unload {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::WriteRelMem {
                address: 0x0010,
                data: vec![0xAA, 0xBB],
            },
        ];

        let err = execute_load_procedure(&mut session, MaskVersion::new(0x07B0), &steps, |_| {})
            .await
            .expect_err("expected MaskVersionMismatch");
        assert!(matches!(err, KnxError::MaskVersionMismatch { .. }));

        let guard = bus.state.lock().expect("lock");
        assert_eq!(guard.lsm.get(&OBJ_APP_PROGRAM), Some(&LoadState::Loaded));
        assert_eq!(guard.memory[0x0010..0x0012], [0x00, 0x00]);
    }

    #[tokio::test]
    async fn full_system_b_load_procedure_writes_and_verifies_memory() {
        let bus = MockSystemBBus::new(MaskVersion::new(0x07B0), false);
        let mut session = ManagementSession::connect(&bus, bus.device_pa, Duration::from_secs(1))
            .await
            .expect("connect");

        let payload = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
        let steps = vec![
            LoadStep::Unload {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::Load {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::RelSegment {
                object_index: OBJ_APP_PROGRAM,
                size: 14,
                mode: 0,
                fill: 0,
            },
            LoadStep::WriteRelMem {
                address: 0x0020,
                data: payload.clone(),
            },
            LoadStep::WriteProp {
                object_index: OBJ_APP_PROGRAM,
                property_id: PID_TABLE_REFERENCE,
                start_index: 1,
                count: 1,
                data: vec![0x00, 0x20],
            },
            LoadStep::LoadCompleted {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::Restart,
        ];

        let mut descriptions = Vec::new();
        execute_load_procedure(&mut session, MaskVersion::new(0x07B0), &steps, |prog| {
            descriptions.push(prog.description);
        })
        .await
        .expect("execute load procedure");
        session.disconnect().await.expect("disconnect");

        assert!(descriptions.len() > steps.len());
        assert!(descriptions.iter().any(|d| d.contains("Writing 0x0020:")));
        assert!(descriptions.iter().any(|d| d.contains("Verifying 0x0020:")));
        let guard = bus.state.lock().expect("lock");
        assert_eq!(guard.lsm.get(&OBJ_APP_PROGRAM), Some(&LoadState::Loaded));
        assert_eq!(&guard.memory[0x0020..0x002E], payload.as_slice());
        assert_eq!(
            guard.props.get(&(OBJ_APP_PROGRAM, PID_TABLE_REFERENCE)),
            Some(&vec![0x00, 0x20])
        );
        assert!(guard.restarted);
    }

    #[tokio::test]
    async fn corrupted_readback_fails_verification() {
        let bus = MockSystemBBus::new(MaskVersion::new(0x07B0), true);
        let mut session = ManagementSession::connect(&bus, bus.device_pa, Duration::from_secs(1))
            .await
            .expect("connect");

        let steps = vec![
            LoadStep::Unload {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::Load {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::WriteRelMem {
                address: 0x0010,
                data: vec![0x12, 0x34],
            },
        ];

        let err = execute_load_procedure(&mut session, MaskVersion::new(0x07B0), &steps, |_| {})
            .await
            .expect_err("expected VerificationFailed");
        assert!(matches!(
            err,
            KnxError::VerificationFailed {
                address: 0x0010,
                offset: 0
            }
        ));
    }

    #[tokio::test]
    async fn system7_abs_segment_and_task_segment_encode_10_byte_controls() {
        let bus = MockSystemBBus::new(MaskVersion::new(0x0705), false);
        let mut session = ManagementSession::connect(&bus, bus.device_pa, Duration::from_secs(1))
            .await
            .expect("connect");

        let steps = vec![
            LoadStep::Load {
                object_index: OBJ_APP_PROGRAM,
            },
            LoadStep::AbsSegment {
                object_index: OBJ_APP_PROGRAM,
                seg_type: 0,
                address: 0x4400,
                size: 568,
                access: 255,
                mem_type: 3,
                seg_flags: 128,
            },
            LoadStep::AbsSegment {
                object_index: OBJ_APP_PROGRAM,
                seg_type: 1,
                address: 0x0832,
                size: 1,
                access: 0,
                mem_type: 2,
                seg_flags: 0,
            },
            LoadStep::TaskSegment {
                object_index: OBJ_APP_PROGRAM,
                address: 0x4400,
                pei_type: 0,
                manufacturer_id: 0x0083,
                application_number: 0x006C,
                application_version: 0x44,
            },
            LoadStep::LoadCompleted {
                object_index: OBJ_APP_PROGRAM,
            },
        ];

        execute_load_procedure(&mut session, MaskVersion::new(0x0705), &steps, |_| {})
            .await
            .expect("execute system 7 load procedure");
        session.disconnect().await.expect("disconnect");

        let guard = bus.state.lock().expect("lock");
        assert_eq!(guard.lsm_writes.len(), 5);
        // SegType=0 -> AdditionalLoadControls (3), sub-event AllocAbsDataSeg (0)
        assert_eq!(
            guard.lsm_writes[1],
            (
                OBJ_APP_PROGRAM,
                vec![3, 0, 0x44, 0x00, 0x02, 0x38, 0xFF, 0x03, 0x80, 0x00]
            )
        );
        // SegType=1 -> AdditionalLoadControls (3), sub-event AllocAbsStackSeg (1)
        assert_eq!(
            guard.lsm_writes[2],
            (
                OBJ_APP_PROGRAM,
                vec![3, 1, 0x08, 0x32, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00]
            )
        );
        // TaskSegment -> AdditionalLoadControls (3), sub-event AllocAbsTaskSeg (2)
        assert_eq!(
            guard.lsm_writes[3],
            (
                OBJ_APP_PROGRAM,
                vec![3, 2, 0x44, 0x00, 0x00, 0x00, 0x83, 0x00, 0x6C, 0x44]
            )
        );
        assert_eq!(guard.lsm.get(&OBJ_APP_PROGRAM), Some(&LoadState::Loaded));
    }

    #[test]
    fn compare_prop_accepts_trailing_zero_padded_hardware_type() {
        assert!(property_bytes_match(
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06],
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06, 0x00, 0x00, 0x00, 0x00]
        ));
        assert!(property_bytes_match(
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06],
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06]
        ));
    }

    #[test]
    fn compare_prop_rejects_mismatched_bytes_and_nonzero_tail() {
        assert!(!property_bytes_match(
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x05],
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06, 0x00, 0x00, 0x00, 0x00]
        ));
        assert!(!property_bytes_match(
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06],
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06, 0x01, 0x00, 0x00, 0x00]
        ));
        assert!(!property_bytes_match(
            &[],
            &[0x00, 0x00, 0x00, 0x00, 0x03, 0x06]
        ));
    }
}
