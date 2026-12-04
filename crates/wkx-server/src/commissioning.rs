use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use tokio::sync::{Mutex, mpsc};
use wkx_catalog::ApplicationProgramRecord;
use wkx_compiler::{CompiledMemoryImage, compile_memory_image, evaluate_dynamic};
use wkx_db::{CommissioningJobRecord, DeviceRecord};
use wkx_knx::{
    CommissioningProgress, IndividualAddress, KnxError, LoadStep, ManagementSession,
    OBJ_ADDR_TABLE, OBJ_APP_PROGRAM, OBJ_ASSOC_TABLE, OBJ_DEVICE, OBJ_GROUP_OBJ_TABLE,
    PID_PROGMODE, TunnelingClient, execute_load_procedure, wait_for_programming_mode_device,
    write_individual_address,
};

use crate::AppState;
use crate::ws::WsEvent;

/// Selects and builds safe commissioning `LoadStep` sequences according to the application's `MaskVersion`.
pub fn build_commissioning_steps(
    app: &ApplicationProgramRecord,
    image: &CompiledMemoryImage,
    mode: &str,
    pa: IndividualAddress,
    previous_image: Option<&CompiledMemoryImage>,
) -> Result<Vec<LoadStep>, String> {
    match app.mask_version.raw() {
        0x07B0 => Ok(build_system_b_steps(image, mode)),
        0x0701 | 0x0705 => {
            let xml = app.raw_load_procedures_xml.as_deref().ok_or_else(|| {
                format!(
                    "System 7 device ({}) is missing <LoadProcedures> XML; refusing to flash",
                    app.mask_version
                )
            })?;
            build_system_7_steps(xml, image, mode, pa, app, previous_image)
        }
        _ => Err(format!(
            "unsupported mask version {} for automated commissioning; refusing to flash",
            app.mask_version
        )),
    }
}

/// Extracts fallback absolute memory addresses by `LsmIdx` from System 7 `<LoadProcedures>` XML.
pub fn system7_table_addresses(
    raw_load_procedures_xml: &str,
) -> std::collections::HashMap<u8, u16> {
    let mut out = std::collections::HashMap::new();
    let mut reader = Reader::from_reader(Cursor::new(raw_load_procedures_xml.as_bytes()));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_procedure = false;

    loop {
        buf.clear();
        let Ok(ev) = reader.read_event_into(&mut buf) else {
            break;
        };
        match ev {
            Event::Start(e) if e.local_name().as_ref() == b"LoadProcedure" => {
                in_procedure = true;
            }
            Event::Start(e) | Event::Empty(e)
                if in_procedure && e.local_name().as_ref() == b"LdCtrlAbsSegment" =>
            {
                let seg_type = parse_u8_attr(&e, b"SegType", Some(0)).unwrap_or(0);
                let mem_type = parse_u8_attr(&e, b"MemType", Some(0)).unwrap_or(0);
                if seg_type == 0
                    && mem_type != 2
                    && let Ok(lsm_idx) = parse_u8_attr(&e, b"LsmIdx", None)
                    && let Ok(addr) = parse_u16_attr(&e, b"Address", None)
                {
                    out.entry(lsm_idx).or_insert(addr);
                }
            }
            Event::End(e) if e.local_name().as_ref() == b"LoadProcedure" => break,
            Event::Eof => break,
            _ => {}
        }
    }

    out
}

fn xml_attr(e: &BytesStart<'_>, name: &[u8]) -> Result<Option<String>, String> {
    for attr in e.attributes() {
        let attr =
            attr.map_err(|err| format!("invalid XML attribute in <LoadProcedures>: {err}"))?;
        if attr.key.local_name().as_ref() == name {
            let val = attr
                .unescape_value()
                .map_err(|err| format!("invalid XML attribute value in <LoadProcedures>: {err}"))?;
            return Ok(Some(val.into_owned()));
        }
    }
    Ok(None)
}

fn parse_u8_attr(e: &BytesStart<'_>, name: &[u8], default: Option<u8>) -> Result<u8, String> {
    match xml_attr(e, name)? {
        Some(raw) => raw.trim().parse::<u8>().map_err(|err| {
            format!(
                "invalid integer '{}' for attribute '{}': {err}",
                raw,
                String::from_utf8_lossy(name)
            )
        }),
        None => default.ok_or_else(|| {
            format!(
                "missing attribute '{}' in <LoadProcedure>",
                String::from_utf8_lossy(name)
            )
        }),
    }
}

fn parse_u16_attr(e: &BytesStart<'_>, name: &[u8], default: Option<u16>) -> Result<u16, String> {
    match xml_attr(e, name)? {
        Some(raw) => raw.trim().parse::<u16>().map_err(|err| {
            format!(
                "invalid integer '{}' for attribute '{}': {err}",
                raw,
                String::from_utf8_lossy(name)
            )
        }),
        None => default.ok_or_else(|| {
            format!(
                "missing attribute '{}' in <LoadProcedure>",
                String::from_utf8_lossy(name)
            )
        }),
    }
}

pub(crate) fn decode_hex_bytes(hex_str: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = hex_str.chars().filter(|c| !c.is_whitespace()).collect();
    if !cleaned.len().is_multiple_of(2) {
        return Err(format!("invalid hex InlineData length: '{hex_str}'"));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for idx in (0..cleaned.len()).step_by(2) {
        let byte = u8::from_str_radix(&cleaned[idx..idx + 2], 16)
            .map_err(|err| format!("invalid hex InlineData '{hex_str}': {err}"))?;
        out.push(byte);
    }
    Ok(out)
}

fn parse_manufacturer_id(mfr_id: &str) -> u16 {
    let hex = mfr_id.trim().strip_prefix("M-").unwrap_or(mfr_id.trim());
    u16::from_str_radix(hex, 16).unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
struct System7Targets {
    addr_table: bool,
    assoc_table: bool,
    app_program: bool,
}

impl System7Targets {
    fn from_images(
        mode: &str,
        image: &CompiledMemoryImage,
        previous_image: Option<&CompiledMemoryImage>,
    ) -> Self {
        if !mode.eq_ignore_ascii_case("partial") {
            return Self {
                addr_table: true,
                assoc_table: true,
                app_program: true,
            };
        }

        let Some(prev) = previous_image else {
            return Self {
                addr_table: true,
                assoc_table: true,
                app_program: true,
            };
        };

        let addr_table = prev.address_table.sha256 != image.address_table.sha256;
        let assoc_table = prev.association_table.sha256 != image.association_table.sha256;
        let mut app_program = prev.segments.len() != image.segments.len()
            || prev
                .segments
                .iter()
                .zip(&image.segments)
                .any(|(a, b)| a.sha256 != b.sha256);

        if !addr_table && !assoc_table && !app_program {
            app_program = true;
        }

        Self {
            addr_table,
            assoc_table,
            app_program,
        }
    }

    fn includes(self, object_index: u8) -> bool {
        match object_index {
            OBJ_ADDR_TABLE => self.addr_table,
            OBJ_ASSOC_TABLE => self.assoc_table,
            OBJ_APP_PROGRAM => self.app_program,
            _ => self.addr_table && self.assoc_table && self.app_program,
        }
    }
}

/// Parses a System 7 (`0701`/`0705`) `<LoadProcedures>` XML fragment into `LoadStep` commands.
pub fn build_system_7_steps(
    raw_load_procedures_xml: &str,
    image: &CompiledMemoryImage,
    mode: &str,
    pa: IndividualAddress,
    app: &ApplicationProgramRecord,
    previous_image: Option<&CompiledMemoryImage>,
) -> Result<Vec<LoadStep>, String> {
    let targets = System7Targets::from_images(mode, image, previous_image);
    let mut reader = Reader::from_reader(Cursor::new(raw_load_procedures_xml.as_bytes()));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_procedure = false;
    let mut steps = Vec::new();

    loop {
        buf.clear();
        match reader
            .read_event_into(&mut buf)
            .map_err(|err| format!("failed to parse <LoadProcedures> XML: {err}"))?
        {
            Event::Start(e) => match e.local_name().as_ref() {
                b"LoadProcedure" => {
                    in_procedure = true;
                }
                tag if in_procedure => {
                    handle_sys7_ldctrl(tag, &e, image, targets, pa, app, &mut steps)?;
                }
                _ => {}
            },
            Event::Empty(e) if in_procedure => {
                handle_sys7_ldctrl(
                    e.local_name().as_ref(),
                    &e,
                    image,
                    targets,
                    pa,
                    app,
                    &mut steps,
                )?;
            }
            Event::End(e) if e.local_name().as_ref() == b"LoadProcedure" => {
                break;
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if steps.is_empty() {
        return Err("no executable steps found in <LoadProcedures> XML".to_string());
    }
    Ok(steps)
}

fn build_system_7_address_table(
    pa: IndividualAddress,
    image: &CompiledMemoryImage,
    max_size: u16,
) -> Result<Vec<u8>, String> {
    let ga_bytes = image.address_table.data.get(2..).unwrap_or(&[]);
    let ga_pairs: Vec<[u8; 2]> = ga_bytes.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
    let entry_count = u8::try_from(1 + ga_pairs.len())
        .map_err(|_| "System 7 address table exceeds 255 entries".to_string())?;
    let mut out = Vec::with_capacity(3 + ga_pairs.len() * 2);
    out.push(entry_count);
    out.extend_from_slice(&pa.to_be_bytes());
    for ga in ga_pairs {
        out.extend_from_slice(&ga);
    }
    if out.len() > usize::from(max_size) {
        return Err(format!(
            "System 7 address table ({} bytes) exceeds segment size ({max_size} bytes)",
            out.len()
        ));
    }
    Ok(out)
}

fn build_system_7_association_table(
    image: &CompiledMemoryImage,
    max_size: u16,
) -> Result<Vec<u8>, String> {
    let entry_bytes = image.association_table.data.get(2..).unwrap_or(&[]);
    let entries: Vec<[u8; 4]> = entry_bytes
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    let entry_count = u8::try_from(entries.len())
        .map_err(|_| "System 7 association table exceeds 255 entries".to_string())?;
    let mut out = Vec::with_capacity(1 + entries.len() * 2);
    out.push(entry_count);
    for chunk in entries {
        let tsap = u16::from_be_bytes([chunk[0], chunk[1]]);
        let asap = u16::from_be_bytes([chunk[2], chunk[3]]);
        let tsap_u8 = u8::try_from(tsap)
            .map_err(|_| format!("System 7 association TSAP {tsap} exceeds 255"))?;
        let asap_u8 = u8::try_from(asap)
            .map_err(|_| format!("System 7 association ASAP {asap} exceeds 255"))?;
        out.push(tsap_u8);
        out.push(asap_u8);
    }
    if out.len() > usize::from(max_size) {
        return Err(format!(
            "System 7 association table ({} bytes) exceeds segment size ({max_size} bytes)",
            out.len()
        ));
    }
    Ok(out)
}

fn handle_sys7_ldctrl(
    tag: &[u8],
    e: &BytesStart<'_>,
    image: &CompiledMemoryImage,
    targets: System7Targets,
    pa: IndividualAddress,
    app: &ApplicationProgramRecord,
    steps: &mut Vec<LoadStep>,
) -> Result<(), String> {
    match tag {
        b"LdCtrlCompareProp" => {
            let object_index = parse_u8_attr(e, b"ObjIdx", Some(0))?;
            let property_id = parse_u8_attr(e, b"PropId", None)?;
            let inline = xml_attr(e, b"InlineData")?.unwrap_or_default();
            let expected = decode_hex_bytes(&inline)?;
            if !expected.is_empty() {
                steps.push(LoadStep::CompareProp {
                    object_index,
                    property_id,
                    expected,
                });
            }
        }
        b"LdCtrlUnload" => {
            let object_index = parse_u8_attr(e, b"LsmIdx", None)?;
            if targets.includes(object_index) {
                steps.push(LoadStep::Unload { object_index });
            }
        }
        b"LdCtrlLoad" => {
            let object_index = parse_u8_attr(e, b"LsmIdx", None)?;
            if targets.includes(object_index) {
                steps.push(LoadStep::Load { object_index });
            }
        }
        b"LdCtrlAbsSegment" => {
            let object_index = parse_u8_attr(e, b"LsmIdx", None)?;
            if !targets.includes(object_index) {
                return Ok(());
            }
            let seg_type = parse_u8_attr(e, b"SegType", Some(0))?;
            let address = parse_u16_attr(e, b"Address", None)?;
            let size = parse_u16_attr(e, b"Size", None)?;
            let access = parse_u8_attr(e, b"Access", Some(0))?;
            let mem_type = parse_u8_attr(e, b"MemType", Some(0))?;
            let seg_flags = parse_u8_attr(e, b"SegFlags", Some(0))?;

            steps.push(LoadStep::AbsSegment {
                object_index,
                seg_type,
                address,
                size,
                access,
                mem_type,
                seg_flags,
            });

            if seg_type == 0 && mem_type != 2 {
                if object_index == OBJ_ADDR_TABLE {
                    let data = build_system_7_address_table(pa, image, size)?;
                    steps.push(LoadStep::WriteRelMem { address, data });
                } else if object_index == OBJ_ASSOC_TABLE {
                    let data = build_system_7_association_table(image, size)?;
                    steps.push(LoadStep::WriteRelMem { address, data });
                } else if let Some(seg) = image
                    .segments
                    .iter()
                    .find(|s| s.address == Some(u32::from(address)) && !s.data.is_empty())
                {
                    steps.push(LoadStep::WriteRelMem {
                        address,
                        data: seg.data.clone(),
                    });
                }
            }
        }
        b"LdCtrlTaskSegment" => {
            let object_index = parse_u8_attr(e, b"LsmIdx", None)?;
            if targets.includes(object_index) {
                let address = parse_u16_attr(e, b"Address", None)?;
                let (manufacturer_id, application_number, application_version) =
                    if object_index == OBJ_APP_PROGRAM {
                        (
                            parse_manufacturer_id(&app.manufacturer_id),
                            app.application_number
                                .and_then(|v| u16::try_from(v).ok())
                                .unwrap_or(0),
                            app.application_version
                                .and_then(|v| u8::try_from(v).ok())
                                .unwrap_or(0),
                        )
                    } else {
                        (0, 0, 0)
                    };
                steps.push(LoadStep::TaskSegment {
                    object_index,
                    address,
                    pei_type: 0,
                    manufacturer_id,
                    application_number,
                    application_version,
                });
            }
        }
        b"LdCtrlLoadCompleted" => {
            let object_index = parse_u8_attr(e, b"LsmIdx", None)?;
            if targets.includes(object_index) {
                steps.push(LoadStep::LoadCompleted { object_index });
            }
        }
        b"LdCtrlRestart" => {
            steps.push(LoadStep::Restart);
        }
        _ => {}
    }
    Ok(())
}

/// Builds System B (`07B0`) `LoadStep` sequence from a compiled memory image.
pub fn build_system_b_steps(image: &CompiledMemoryImage, mode: &str) -> Vec<LoadStep> {
    let mut steps = Vec::new();
    let is_full = mode.eq_ignore_ascii_case("full");

    if is_full {
        steps.push(LoadStep::Unload {
            object_index: OBJ_APP_PROGRAM,
        });
        steps.push(LoadStep::Unload {
            object_index: OBJ_GROUP_OBJ_TABLE,
        });
        steps.push(LoadStep::Unload {
            object_index: OBJ_ASSOC_TABLE,
        });
        steps.push(LoadStep::Unload {
            object_index: OBJ_ADDR_TABLE,
        });

        steps.push(LoadStep::Load {
            object_index: OBJ_ADDR_TABLE,
        });
        steps.push(LoadStep::LoadCompleted {
            object_index: OBJ_ADDR_TABLE,
        });

        steps.push(LoadStep::Load {
            object_index: OBJ_ASSOC_TABLE,
        });
        steps.push(LoadStep::LoadCompleted {
            object_index: OBJ_ASSOC_TABLE,
        });

        steps.push(LoadStep::Load {
            object_index: OBJ_GROUP_OBJ_TABLE,
        });
        steps.push(LoadStep::LoadCompleted {
            object_index: OBJ_GROUP_OBJ_TABLE,
        });

        steps.push(LoadStep::Load {
            object_index: OBJ_APP_PROGRAM,
        });
    } else {
        steps.push(LoadStep::Unload {
            object_index: OBJ_APP_PROGRAM,
        });
        steps.push(LoadStep::Load {
            object_index: OBJ_APP_PROGRAM,
        });
    }

    for seg in &image.segments {
        let addr_opt = seg.address.or(seg.offset);
        if let Some(addr) = addr_opt
            && let Ok(addr_u16) = u16::try_from(addr)
            && !seg.data.is_empty()
        {
            steps.push(LoadStep::WriteRelMem {
                address: addr_u16,
                data: seg.data.clone(),
            });
        }
    }

    steps.push(LoadStep::LoadCompleted {
        object_index: OBJ_APP_PROGRAM,
    });
    steps.push(LoadStep::Restart);
    steps
}

type ProgressTracker = Arc<Mutex<(i64, i64, String)>>;

fn format_knx_error(err: KnxError, pa: IndividualAddress, gateway: SocketAddr) -> String {
    match err {
        KnxError::Timeout => {
            format!("KNXnet/IP request timed out (device {pa} did not respond via {gateway})")
        }
        other => other.to_string(),
    }
}

/// Spawns an asynchronous commissioning job and streams progress via SQLite + `/ws`.
pub fn spawn_commissioning_job(
    state: AppState,
    job: CommissioningJobRecord,
    device: DeviceRecord,
    mode: String,
    gateway: SocketAddr,
) {
    tokio::spawn(async move {
        execute_commissioning_job(&state, job.id, &device, &mode, gateway).await;
    });
}

/// Spawns a sequential batch of commissioning jobs so devices do not contend for gateway tunnels.
pub fn spawn_batch_commissioning_jobs(
    state: AppState,
    tasks: Vec<(CommissioningJobRecord, DeviceRecord)>,
    mode: String,
    gateway: SocketAddr,
) {
    tokio::spawn(async move {
        for (job, device) in tasks {
            execute_commissioning_job(&state, job.id, &device, &mode, gateway).await;
        }
    });
}

async fn execute_commissioning_job(
    state: &AppState,
    job_id: i64,
    device: &DeviceRecord,
    mode: &str,
    gateway: SocketAddr,
) {
    let tracker: ProgressTracker =
        Arc::new(Mutex::new((0, 0, "Initializing commissioning".to_string())));
    let res = run_commissioning(state, job_id, device, mode, gateway, &tracker).await;
    if let Err(err_msg) = res {
        let (last_step, last_total, last_desc) = tracker.lock().await.clone();
        let fail_message = format!("Failed during: {last_desc}");
        tracing::warn!(
            job_id = job_id,
            device_id = %device.id,
            step = last_step,
            total_steps = last_total,
            error = %err_msg,
            "commissioning job failed"
        );
        publish_job_status(
            state,
            job_id,
            "failed",
            last_step,
            last_total,
            &fail_message,
            Some(&err_msg),
        )
        .await;
    }
}

async fn update_and_publish(
    state: &AppState,
    tracker: &ProgressTracker,
    job_id: i64,
    progress_step: i64,
    total_steps: i64,
    description: &str,
) {
    {
        let mut guard = tracker.lock().await;
        *guard = (progress_step, total_steps, description.to_string());
    }
    publish_job_status(
        state,
        job_id,
        "running",
        progress_step,
        total_steps,
        description,
        None,
    )
    .await;
}

async fn run_commissioning(
    state: &AppState,
    job_id: i64,
    device: &DeviceRecord,
    mode: &str,
    gateway: SocketAddr,
    tracker: &ProgressTracker,
) -> Result<(), String> {
    let pa: IndividualAddress = device
        .individual_address
        .parse()
        .map_err(|e| format!("invalid device individual address: {e}"))?;

    if mode == "pa" {
        const PA_TOTAL_STEPS: i64 = 4;
        const PA_POLL_INTERVAL: Duration = Duration::from_secs(1);
        const PA_MAX_WAIT: Duration = Duration::from_secs(120);

        update_and_publish(
            state,
            tracker,
            job_id,
            0,
            PA_TOTAL_STEPS,
            &format!("Connecting to gateway {gateway}"),
        )
        .await;

        let client = TunnelingClient::connect(gateway, Duration::from_secs(3))
            .await
            .map_err(|e| format_knx_error(e, pa, gateway))?;

        let (poll_tx, mut poll_rx) = mpsc::unbounded_channel::<(usize, usize)>();
        let state_clone = state.clone();
        let tracker_clone = Arc::clone(tracker);
        let poll_task = tokio::spawn(async move {
            while let Some((poll, max)) = poll_rx.recv().await {
                let elapsed = poll.saturating_sub(1);
                update_and_publish(
                    &state_clone,
                    &tracker_clone,
                    job_id,
                    1,
                    PA_TOTAL_STEPS,
                    &format!("Waiting for programming button... ({elapsed}s / {max}s)"),
                )
                .await;
            }
        });

        let wait_res = wait_for_programming_mode_device(
            &client,
            PA_POLL_INTERVAL,
            PA_MAX_WAIT,
            |poll, max| {
                let _ = poll_tx.send((poll, max));
            },
        )
        .await;
        drop(poll_tx);
        let _ = poll_task.await;

        let current_pa = match wait_res {
            Ok(detected) => detected,
            Err(KnxError::Timeout) => {
                let _ = client.disconnect().await;
                return Err(format!(
                    "No device entered programming mode within {}s",
                    PA_MAX_WAIT.as_secs()
                ));
            }
            Err(err) => {
                let _ = client.disconnect().await;
                return Err(format_knx_error(err, pa, gateway));
            }
        };

        update_and_publish(
            state,
            tracker,
            job_id,
            2,
            PA_TOTAL_STEPS,
            &format!("Device detected ({current_pa}). Assigning {pa}..."),
        )
        .await;

        if let Err(err) = write_individual_address(&client, pa).await {
            let _ = client.disconnect().await;
            return Err(format_knx_error(err, pa, gateway));
        }

        // Allow device EEPROM to commit the new Individual Address before opening ManagementSession.
        tokio::time::sleep(Duration::from_millis(300)).await;

        update_and_publish(
            state,
            tracker,
            job_id,
            3,
            PA_TOTAL_STEPS,
            &format!("Verifying new address {pa}..."),
        )
        .await;

        let verify_res = async {
            let mut session =
                ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
            let mask_res = session.read_device_descriptor().await;
            if mask_res.is_ok()
                && session
                    .write_property(OBJ_DEVICE, PID_PROGMODE, 1, 1, vec![0x00])
                    .await
                    .is_err()
            {
                let _ = session.restart().await;
            }
            let _ = session.disconnect().await;
            mask_res
        }
        .await;
        let _ = client.disconnect().await;
        let mask = verify_res.map_err(|e| format_knx_error(e, pa, gateway))?;

        publish_job_status(
            state,
            job_id,
            "completed",
            PA_TOTAL_STEPS,
            PA_TOTAL_STEPS,
            &format!("Assigned Physical Address {pa} (verified mask {mask})"),
            None,
        )
        .await;
        return Ok(());
    }

    let app_id = device
        .application_program_id
        .as_deref()
        .ok_or_else(|| "device has no linked application program".to_string())?;
    let app = state
        .db
        .get_catalog_application(app_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("application '{app_id}' not found in catalog"))?;

    let overrides = state
        .db
        .get_device_parameters(&device.id)
        .await
        .map_err(|e| e.to_string())?;
    let (links, ga_map) = state
        .db
        .load_device_compiler_links(&device.id)
        .await
        .map_err(|e| e.to_string())?;

    let previous_image = state
        .db
        .get_device_last_flashed_image(&device.id)
        .await
        .map_err(|e| e.to_string())?;
    let flag_overrides = state
        .db
        .get_device_com_object_flags(&device.id)
        .await
        .map_err(|e| e.to_string())?;
    let mut schema = evaluate_dynamic(&app, &overrides).map_err(|e| e.to_string())?;
    schema.apply_flag_overrides(&flag_overrides);
    let image = compile_memory_image(&app, &schema, &links, &ga_map).map_err(|e| e.to_string())?;
    let steps = build_commissioning_steps(&app, &image, mode, pa, previous_image.as_ref())?;
    let total_steps = i64::try_from(steps.len() + 1).unwrap_or(0);

    update_and_publish(
        state,
        tracker,
        job_id,
        0,
        total_steps,
        &format!("Connecting to {pa} via {gateway}"),
    )
    .await;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3))
        .await
        .map_err(|e| format_knx_error(e, pa, gateway))?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3))
        .await
        .map_err(|e| format_knx_error(e, pa, gateway))?;

    let (prog_tx, mut prog_rx) = mpsc::unbounded_channel::<CommissioningProgress>();
    let state_clone = state.clone();
    let tracker_clone = Arc::clone(tracker);
    let progress_task = tokio::spawn(async move {
        while let Some(prog) = prog_rx.recv().await {
            let step = i64::try_from(prog.step_index).unwrap_or(0);
            let total = i64::try_from(prog.total_steps).unwrap_or(0);
            update_and_publish(
                &state_clone,
                &tracker_clone,
                job_id,
                step,
                total,
                &prog.description,
            )
            .await;
        }
    });

    let exec_res = execute_load_procedure(&mut session, app.mask_version, &steps, |prog| {
        let _ = prog_tx.send(prog);
    })
    .await;
    drop(prog_tx);
    let _ = progress_task.await;
    let _ = session.disconnect().await;
    let _ = client.disconnect().await;

    exec_res.map_err(|e| format_knx_error(e, pa, gateway))?;

    state
        .db
        .set_device_last_flashed_image(&device.id, &image)
        .await
        .map_err(|e| e.to_string())?;

    publish_job_status(
        state,
        job_id,
        "completed",
        total_steps,
        total_steps,
        &format!("Commissioned {pa} and verified memory"),
        None,
    )
    .await;
    Ok(())
}

async fn publish_job_status(
    state: &AppState,
    job_id: i64,
    status: &str,
    progress_step: i64,
    total_steps: i64,
    message: &str,
    error: Option<&str>,
) {
    if let Ok(Some(updated)) = state
        .db
        .update_job(job_id, status, progress_step, total_steps, message, error)
        .await
    {
        let _ = state.events_tx.send(WsEvent::JobProgress(updated));
    }
}

#[cfg(test)]
mod tests {
    use wkx_catalog::{MemorySegmentKind, ParameterTypeKind};
    use wkx_compiler::{CompiledSegment, CompiledTable};
    use wkx_knx::MaskVersion;

    use super::*;

    fn sample_app(mask: u16, raw_load_xml: Option<&str>) -> ApplicationProgramRecord {
        ApplicationProgramRecord {
            id: "M-0083_A-TEST".to_string(),
            manufacturer_id: "M-0083".to_string(),
            name: "Test".to_string(),
            application_number: None,
            application_version: None,
            program_type: None,
            mask_version: MaskVersion::new(mask),
            load_procedure_style: Some("ProductProcedure".to_string()),
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: Vec::new(),
            parameter_types: vec![wkx_catalog::ParameterTypeDef {
                id: "PT-1".to_string(),
                name: "None".to_string(),
                kind: ParameterTypeKind::None,
            }],
            parameters: Vec::new(),
            parameter_refs: Vec::new(),
            com_objects: Vec::new(),
            com_object_refs: Vec::new(),
            raw_dynamic_xml: None,
            raw_load_procedures_xml: raw_load_xml.map(ToString::to_string),
        }
    }

    fn sample_image() -> CompiledMemoryImage {
        CompiledMemoryImage {
            application_id: "M-0083_A-TEST".to_string(),
            mask_version: MaskVersion::new(0x0705),
            segments: vec![
                CompiledSegment {
                    id: "AS-4000".to_string(),
                    kind: MemorySegmentKind::Absolute,
                    address: Some(16384),
                    offset: None,
                    load_state_machine: None,
                    data: vec![0xAA, 0xBB],
                    sha256: "h1".to_string(),
                },
                CompiledSegment {
                    id: "AS-4400".to_string(),
                    kind: MemorySegmentKind::Absolute,
                    address: Some(17408),
                    offset: None,
                    load_state_machine: None,
                    data: vec![0x11, 0x22, 0x33],
                    sha256: "h2".to_string(),
                },
            ],
            address_table: CompiledTable {
                name: "addr".to_string(),
                entry_count: 0,
                data: Vec::new(),
                sha256: "t1".to_string(),
            },
            association_table: CompiledTable {
                name: "assoc".to_string(),
                entry_count: 0,
                data: Vec::new(),
                sha256: "t2".to_string(),
            },
            group_object_table: CompiledTable {
                name: "co".to_string(),
                entry_count: 0,
                data: Vec::new(),
                sha256: "t3".to_string(),
            },
            overall_sha256: "all".to_string(),
        }
    }

    #[test]
    fn parses_system7_load_procedure_full_and_partial() {
        let xml = r#"<LoadProcedures><LoadProcedure>
          <LdCtrlCompareProp ObjIdx="0" PropId="78" InlineData="00000000030600000000" />
          <LdCtrlUnload LsmIdx="1" />
          <LdCtrlUnload LsmIdx="3" />
          <LdCtrlLoad LsmIdx="1" />
          <LdCtrlAbsSegment LsmIdx="1" SegType="0" Address="16384" Size="513" Access="255" MemType="3" SegFlags="128" />
          <LdCtrlTaskSegment LsmIdx="1" Address="16384" />
          <LdCtrlLoadCompleted LsmIdx="1" />
          <LdCtrlLoad LsmIdx="3" />
          <LdCtrlAbsSegment LsmIdx="3" SegType="0" Address="1792" Size="306" Access="0" MemType="2" SegFlags="0" />
          <LdCtrlAbsSegment LsmIdx="3" SegType="1" Address="2098" Size="1" Access="0" MemType="2" SegFlags="0" />
          <LdCtrlAbsSegment LsmIdx="3" SegType="0" Address="17408" Size="568" Access="255" MemType="3" SegFlags="128" />
          <LdCtrlTaskSegment LsmIdx="3" Address="17408" />
          <LdCtrlLoadCompleted LsmIdx="3" />
          <LdCtrlRestart />
        </LoadProcedure></LoadProcedures>"#;

        let app = sample_app(0x0705, Some(xml));
        let img = sample_image();
        let pa = IndividualAddress::new(1, 2, 10).unwrap();

        let full_steps =
            build_commissioning_steps(&app, &img, "full", pa, None).expect("full steps");
        // Includes CompareProp + LsmIdx 1 (with 0x4000 WriteRelMem) + LsmIdx 3 (RAM/Stack NOT written, 0x4400 written) + Restart
        assert!(full_steps.iter().any(|s| matches!(
            s,
            LoadStep::WriteRelMem {
                address: 0x4000,
                ..
            }
        )));
        assert!(full_steps.iter().any(|s| matches!(
            s,
            LoadStep::WriteRelMem {
                address: 0x4400,
                ..
            }
        )));
        assert!(
            !full_steps
                .iter()
                .any(|s| matches!(s, LoadStep::WriteRelMem { address: 1792, .. }))
        );

        let mut prev = sample_image();
        prev.segments[1].sha256 = "changed".to_string();
        let partial_steps = build_commissioning_steps(&app, &img, "partial", pa, Some(&prev))
            .expect("partial steps");
        // Only AS-4400 changed -> Partial only touches LsmIdx=3 (never LsmIdx=1)
        assert!(!partial_steps.iter().any(|s| matches!(
            s,
            LoadStep::Unload { object_index: 1 } | LoadStep::Load { object_index: 1 }
        )));
        assert!(partial_steps.iter().any(|s| matches!(
            s,
            LoadStep::WriteRelMem {
                address: 0x4400,
                ..
            }
        )));
        assert!(matches!(partial_steps.last(), Some(LoadStep::Restart)));
    }

    #[test]
    fn system7_partial_flashes_tables_when_links_change() {
        let xml = r#"<LoadProcedures><LoadProcedure>
          <LdCtrlUnload LsmIdx="1" />
          <LdCtrlUnload LsmIdx="2" />
          <LdCtrlUnload LsmIdx="3" />
          <LdCtrlLoad LsmIdx="1" />
          <LdCtrlAbsSegment LsmIdx="1" SegType="0" Address="16384" Size="513" MemType="3" />
          <LdCtrlTaskSegment LsmIdx="1" Address="16384" />
          <LdCtrlLoadCompleted LsmIdx="1" />
          <LdCtrlLoad LsmIdx="2" />
          <LdCtrlAbsSegment LsmIdx="2" SegType="0" Address="16897" Size="511" MemType="3" />
          <LdCtrlTaskSegment LsmIdx="2" Address="16897" />
          <LdCtrlLoadCompleted LsmIdx="2" />
          <LdCtrlLoad LsmIdx="3" />
          <LdCtrlAbsSegment LsmIdx="3" SegType="0" Address="17408" Size="568" MemType="3" />
          <LdCtrlTaskSegment LsmIdx="3" Address="17408" />
          <LdCtrlLoadCompleted LsmIdx="3" />
          <LdCtrlRestart />
        </LoadProcedure></LoadProcedures>"#;
        let app = sample_app(0x0705, Some(xml));
        let prev = sample_image();
        let mut next = sample_image();
        next.address_table.sha256 = "addr-new".to_string();
        next.association_table.sha256 = "assoc-new".to_string();
        let pa = IndividualAddress::new(1, 2, 10).unwrap();

        let steps = build_commissioning_steps(&app, &next, "partial", pa, Some(&prev))
            .expect("partial link steps");
        assert!(steps.iter().any(|s| matches!(
            s,
            LoadStep::Load {
                object_index: OBJ_ADDR_TABLE
            }
        )));
        assert!(steps.iter().any(|s| matches!(
            s,
            LoadStep::Load {
                object_index: OBJ_ASSOC_TABLE
            }
        )));
        assert!(!steps.iter().any(|s| matches!(
            s,
            LoadStep::Load {
                object_index: OBJ_APP_PROGRAM
            }
        )));
    }

    #[test]
    fn system7_address_and_association_tables_preserve_device_pa() {
        let mut img = sample_image();
        // System B address table: count=2 (u16), GA 1/0/1 (0x0801), GA 1/0/2 (0x0802)
        img.address_table.entry_count = 2;
        img.address_table.data = vec![0x00, 0x02, 0x08, 0x01, 0x08, 0x02];
        // System B association table: count=2 (u16), (tsap=1, asap=0), (tsap=2, asap=5)
        img.association_table.entry_count = 2;
        img.association_table.data =
            vec![0x00, 0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x05];

        let xml = r#"<LoadProcedures><LoadProcedure>
          <LdCtrlLoad LsmIdx="1" />
          <LdCtrlAbsSegment LsmIdx="1" SegType="0" Address="16384" Size="513" MemType="3" />
          <LdCtrlLoad LsmIdx="2" />
          <LdCtrlAbsSegment LsmIdx="2" SegType="0" Address="16897" Size="511" MemType="3" />
          <LdCtrlLoad LsmIdx="3" />
          <LdCtrlTaskSegment LsmIdx="3" Address="17408" />
        </LoadProcedure></LoadProcedures>"#;
        let mut app = sample_app(0x0705, Some(xml));
        app.application_number = Some(108);
        app.application_version = Some(68);
        let pa = IndividualAddress::new(1, 2, 10).unwrap();

        let steps =
            build_system_7_steps(xml, &img, "full", pa, &app, None).expect("build system 7 steps");

        assert!(steps.iter().any(|s| matches!(
            s,
            LoadStep::TaskSegment {
                object_index: OBJ_APP_PROGRAM,
                address: 17408,
                pei_type: 0,
                manufacturer_id: 0x0083,
                application_number: 108,
                application_version: 68,
            }
        )));

        let addr_write = steps.iter().find_map(|s| match s {
            LoadStep::WriteRelMem {
                address: 0x4000,
                data,
            } => Some(data.clone()),
            _ => None,
        });
        assert_eq!(
            addr_write,
            Some(vec![0x03, 0x12, 0x0A, 0x08, 0x01, 0x08, 0x02])
        );

        let assoc_write = steps.iter().find_map(|s| match s {
            LoadStep::WriteRelMem {
                address: 0x4201,
                data,
            } => Some(data.clone()),
            _ => None,
        });
        assert_eq!(assoc_write, Some(vec![0x02, 0x01, 0x00, 0x02, 0x05]));
    }

    #[test]
    fn guard_rejects_missing_load_procedures_and_unsupported_masks() {
        let img = sample_image();
        let pa = IndividualAddress::new(1, 2, 10).unwrap();
        let sys7_no_xml = sample_app(0x0705, None);
        let err_xml = build_commissioning_steps(&sys7_no_xml, &img, "full", pa, None)
            .expect_err("must reject 0705 without LoadProcedures");
        assert!(err_xml.contains("missing <LoadProcedures>"));

        let unsupported = sample_app(0x0012, None);
        let err_mask = build_commissioning_steps(&unsupported, &img, "partial", pa, None)
            .expect_err("must reject unsupported mask 0012");
        assert!(err_mask.contains("unsupported mask version 0012"));
    }
}
