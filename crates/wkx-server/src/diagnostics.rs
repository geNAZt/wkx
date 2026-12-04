use std::net::SocketAddr;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use wkx_db::{CreateDeviceInput, DeviceRecord, UpdateDeviceInput};
use wkx_knx::{
    IndividualAddress, KnxError, LoadEvent, LoadState, ManagementSession, OBJ_ADDR_TABLE,
    OBJ_APP_PROGRAM, OBJ_ASSOC_TABLE, OBJ_DEVICE, PID_HARDWARE_TYPE, PID_LOAD_STATE_CONTROL,
    PID_MANUFACTURER_ID, PID_ORDER_INFO, PID_PROGMODE, PID_PROGRAM_VERSION, PID_RUN_STATE_CONTROL,
    PID_SERIAL_NUMBER, TunnelingClient, read_programming_mode_devices,
};

use crate::AppState;
use crate::api::{DeviceLiveReadResponse, read_device_live_inner, resolve_gateway};
use crate::error::ApiError;

#[derive(Debug, Default, Deserialize)]
pub struct ProgModeScanRequest {
    pub gateway: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct ProgModeScanResponse {
    pub devices: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct DevicePaRequest {
    pub pa: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeviceInfoResponse {
    pub individual_address: String,
    pub mask_version: String,
    pub serial_number_hex: Option<String>,
    pub manufacturer_id: Option<String>,
    pub order_info_hex: Option<String>,
    pub hardware_type_hex: Option<String>,
    pub program_version_hex: Option<String>,
    pub application_number: Option<u16>,
    pub application_version: Option<u8>,
    pub load_state_addr_table: Option<String>,
    pub load_state_assoc_table: Option<String>,
    pub load_state_app_program: Option<String>,
    pub run_state: Option<String>,
    pub programming_mode: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct LineScanRequest {
    pub area: u8,
    pub line: u8,
    pub start_device: Option<u8>,
    pub end_device: Option<u8>,
    pub timeout_ms: Option<u64>,
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LineScanDevice {
    pub individual_address: String,
    pub mask_version: String,
}

#[derive(Debug, Serialize)]
pub struct LineScanResponse {
    pub area: u8,
    pub line: u8,
    pub start_device: u8,
    pub end_device: u8,
    pub scanned: usize,
    pub found: Vec<LineScanDevice>,
}

#[derive(Debug, Serialize)]
pub struct RestartDeviceResponse {
    pub pa: String,
    pub restarted: bool,
}

#[derive(Debug, Serialize)]
pub struct UnloadDeviceResponse {
    pub pa: String,
    pub mask_version: String,
    pub unloaded: bool,
}

#[derive(Debug, Deserialize)]
pub struct UploadDeviceFromBusRequest {
    pub pa: String,
    #[serde(default)]
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UploadDeviceFromBusResponse {
    pub device: DeviceRecord,
    pub created: bool,
    pub matched_product_name: Option<String>,
    pub device_info: DeviceInfoResponse,
    pub live_read: Option<DeviceLiveReadResponse>,
    pub warning: Option<String>,
}

pub async fn scan_programming_mode(
    State(state): State<AppState>,
    Json(req): Json<ProgModeScanRequest>,
) -> Result<Json<ProgModeScanResponse>, ApiError> {
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let wait_ms = req.timeout_ms.unwrap_or(2000).clamp(300, 10_000);
    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let res = read_programming_mode_devices(&client, Duration::from_millis(wait_ms)).await;
    let _ = client.disconnect().await;
    let devices = res?.into_iter().map(|pa| pa.to_string()).collect();
    Ok(Json(ProgModeScanResponse { devices }))
}

pub async fn read_device_info(
    State(state): State<AppState>,
    Json(req): Json<DevicePaRequest>,
) -> Result<Json<DeviceInfoResponse>, ApiError> {
    let pa: IndividualAddress = req
        .pa
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid individual address: {e}")))?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let info = read_device_info_inner(pa, gateway).await?;
    Ok(Json(info))
}

pub(crate) async fn read_device_info_inner(
    pa: IndividualAddress,
    gateway: SocketAddr,
) -> Result<DeviceInfoResponse, ApiError> {
    let wait = Duration::from_secs(2);
    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = match ManagementSession::connect(&client, pa, wait).await {
        Ok(s) => s,
        Err(err) => {
            let _ = client.disconnect().await;
            return Err(map_device_knx_error(pa, gateway, err));
        }
    };

    let info_res = async {
        let mask_version = session.read_device_descriptor().await?;
        let serial_number_hex = read_prop_opt(&mut session, OBJ_DEVICE, PID_SERIAL_NUMBER)
            .await
            .map(|b| format_hex_upper(&b));
        let manufacturer_bytes = read_prop_opt(&mut session, OBJ_DEVICE, PID_MANUFACTURER_ID).await;
        let manufacturer_id = manufacturer_bytes.as_deref().and_then(|b| {
            (b.len() >= 2).then(|| format!("M-{:04X}", u16::from_be_bytes([b[0], b[1]])))
        });
        let order_info_hex = read_prop_opt(&mut session, OBJ_DEVICE, PID_ORDER_INFO)
            .await
            .map(|b| format_hex_upper(&b));
        let hardware_type_hex = read_prop_opt(&mut session, OBJ_DEVICE, PID_HARDWARE_TYPE)
            .await
            .map(|b| format_hex_upper(&b));
        let prog_ver_bytes =
            read_prop_opt(&mut session, OBJ_APP_PROGRAM, PID_PROGRAM_VERSION).await;
        let program_version_hex = prog_ver_bytes.as_deref().map(format_hex_upper);
        let (prog_mfr_id, application_number, application_version) = prog_ver_bytes
            .as_deref()
            .and_then(parse_program_version)
            .map(|(m, n, v)| (Some(format!("M-{m:04X}")), Some(n), Some(v)))
            .unwrap_or((None, None, None));
        let manufacturer_id = manufacturer_id.or(prog_mfr_id);

        let load_state_addr_table =
            read_prop_opt(&mut session, OBJ_ADDR_TABLE, PID_LOAD_STATE_CONTROL)
                .await
                .and_then(|b| format_load_state(&b));
        let load_state_assoc_table =
            read_prop_opt(&mut session, OBJ_ASSOC_TABLE, PID_LOAD_STATE_CONTROL)
                .await
                .and_then(|b| format_load_state(&b));
        let load_state_app_program =
            read_prop_opt(&mut session, OBJ_APP_PROGRAM, PID_LOAD_STATE_CONTROL)
                .await
                .and_then(|b| format_load_state(&b));
        let run_state = read_prop_opt(&mut session, OBJ_APP_PROGRAM, PID_RUN_STATE_CONTROL)
            .await
            .and_then(|b| format_run_state(&b));
        let programming_mode = read_prop_opt(&mut session, OBJ_DEVICE, PID_PROGMODE)
            .await
            .and_then(|b| b.first().map(|&v| (v & 0x01) != 0));

        Ok::<DeviceInfoResponse, KnxError>(DeviceInfoResponse {
            individual_address: pa.to_string(),
            mask_version: mask_version.to_string(),
            serial_number_hex,
            manufacturer_id,
            order_info_hex,
            hardware_type_hex,
            program_version_hex,
            application_number,
            application_version,
            load_state_addr_table,
            load_state_assoc_table,
            load_state_app_program,
            run_state,
            programming_mode,
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;

    info_res.map_err(|e| map_device_knx_error(pa, gateway, e))
}

/// Discovers a live device on the KNX bus by PA, matches or creates it in `project_id`,
/// and uploads its live parameters, group addresses, and ComObject links into `wkx.db`.
pub async fn upload_device_from_bus(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<UploadDeviceFromBusRequest>,
) -> Result<Json<UploadDeviceFromBusResponse>, ApiError> {
    if state.db.get_project_topology(project_id).await?.is_none() {
        return Err(ApiError::not_found(format!(
            "project '{project_id}' not found"
        )));
    }

    let pa: IndividualAddress = req
        .pa
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid individual address: {e}")))?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let device_info = read_device_info_inner(pa, gateway).await?;
    let matched_product = state
        .db
        .find_catalog_product_by_device_info(
            device_info.manufacturer_id.as_deref(),
            device_info.application_number,
            device_info.application_version,
            &device_info.mask_version,
        )
        .await?;
    let matched_product_name = matched_product.as_ref().map(|p| p.text.clone());

    let pa_str = pa.to_string();
    let existing = state
        .db
        .list_project_devices(project_id)
        .await?
        .into_iter()
        .find(|d| d.individual_address == pa_str);

    let (mut device, created) = if let Some(found) = existing {
        let updated = if found.product_ref_id.is_none()
            && let Some(ref prod) = matched_product
        {
            state
                .db
                .update_device(
                    &found.id,
                    &UpdateDeviceInput {
                        product_ref_id: Some(prod.id.clone()),
                        ..Default::default()
                    },
                )
                .await?
                .unwrap_or(found)
        } else {
            found
        };
        (updated, false)
    } else {
        let line = state
            .db
            .ensure_area_and_line(project_id, pa.area(), pa.line())
            .await?;
        let name = matched_product
            .as_ref()
            .map(|p| p.text.clone())
            .unwrap_or_else(|| format!("Device {pa_str}"));
        let created_dev = state
            .db
            .create_device(
                project_id,
                &CreateDeviceInput {
                    line_id: line.id,
                    individual_address: pa,
                    name,
                    description: None,
                    product_ref_id: matched_product.as_ref().map(|p| p.id.clone()),
                    hardware2program_ref_id: None,
                },
            )
            .await?;
        (created_dev, true)
    };

    if let Some(ref serial_hex) = device_info.serial_number_hex {
        state
            .db
            .set_device_serial_number(&device.id, serial_hex)
            .await?;
        if let Some(reloaded) = state.db.get_device(&device.id).await? {
            device = reloaded;
        }
    }

    let (live_read, warning) = if device.application_program_id.is_some() {
        let live = read_device_live_inner(&state, &device.id, gateway).await?;
        if let Some(reloaded) = state.db.get_device(&device.id).await? {
            device = reloaded;
        }
        (Some(live), None)
    } else {
        let warn = format!(
            "Device {pa_str} saved to database, but no matching catalog application was found \
             (mask {}, mfr {:?}, app {:?} v{:?}). Import its .knxprod in Catalog, assign the \
             product, and click Upload from Device.",
            device_info.mask_version,
            device_info.manufacturer_id,
            device_info.application_number,
            device_info.application_version,
        );
        (None, Some(warn))
    };

    tracing::info!(
        project_id,
        device_id = %device.id,
        pa = %pa_str,
        created,
        matched_product = ?matched_product_name,
        params_synced = live_read.as_ref().map(|r| r.parameters_synced),
        links_synced = live_read.as_ref().map(|r| r.links_synced),
        "uploaded KNX device from bus into project database"
    );

    Ok(Json(UploadDeviceFromBusResponse {
        device,
        created,
        matched_product_name,
        device_info,
        live_read,
        warning,
    }))
}

pub async fn scan_line(
    State(state): State<AppState>,
    Json(req): Json<LineScanRequest>,
) -> Result<Json<LineScanResponse>, ApiError> {
    if req.area > 15 || req.line > 15 {
        return Err(ApiError::bad_request(
            "area and line must each be in range 0..=15",
        ));
    }
    let start_device = req.start_device.unwrap_or(1);
    let end_device = req.end_device.unwrap_or(32);
    if start_device > end_device {
        return Err(ApiError::bad_request("start_device must be <= end_device"));
    }

    let timeout_ms = req.timeout_ms.unwrap_or(250).clamp(100, 3000);
    let wait = Duration::from_millis(timeout_ms);
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut found = Vec::new();
    let mut scanned = 0usize;

    for dev in start_device..=end_device {
        let Ok(pa) = IndividualAddress::new(req.area, req.line, dev) else {
            continue;
        };
        scanned += 1;
        if let Ok(mut session) = ManagementSession::connect(&client, pa, wait).await
            && let Ok(mask) = session.read_device_descriptor().await
        {
            found.push(LineScanDevice {
                individual_address: pa.to_string(),
                mask_version: mask.to_string(),
            });
            let _ = session.disconnect().await;
        }
    }

    let _ = client.disconnect().await;

    Ok(Json(LineScanResponse {
        area: req.area,
        line: req.line,
        start_device,
        end_device,
        scanned,
        found,
    }))
}

pub async fn restart_bus_device(
    State(state): State<AppState>,
    Json(req): Json<DevicePaRequest>,
) -> Result<Json<RestartDeviceResponse>, ApiError> {
    let pa: IndividualAddress = req
        .pa
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid individual address: {e}")))?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(2))
        .await
        .map_err(|e| map_device_knx_error(pa, gateway, e))?;
    let res = session.restart().await;
    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map_err(|e| map_device_knx_error(pa, gateway, e))?;

    Ok(Json(RestartDeviceResponse {
        pa: pa.to_string(),
        restarted: true,
    }))
}

pub async fn unload_bus_device(
    State(state): State<AppState>,
    Json(req): Json<DevicePaRequest>,
) -> Result<Json<UnloadDeviceResponse>, ApiError> {
    let pa: IndividualAddress = req
        .pa
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid individual address: {e}")))?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = match ManagementSession::connect(&client, pa, Duration::from_secs(2)).await {
        Ok(s) => s,
        Err(err) => {
            let _ = client.disconnect().await;
            return Err(map_device_knx_error(pa, gateway, err));
        }
    };

    let res = async {
        // Verify MaskVersion first per KNX hardware safety rules.
        let mask_version = session.read_device_descriptor().await?;
        let unload_payload = [LoadEvent::Unload as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        for obj_idx in [OBJ_APP_PROGRAM, OBJ_ASSOC_TABLE, OBJ_ADDR_TABLE] {
            let _ = session
                .write_property(
                    obj_idx,
                    PID_LOAD_STATE_CONTROL,
                    1,
                    1,
                    unload_payload.to_vec(),
                )
                .await;
        }
        session.restart().await?;
        Ok::<String, KnxError>(mask_version.to_string())
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;

    let mask_version = res.map_err(|e| map_device_knx_error(pa, gateway, e))?;
    Ok(Json(UnloadDeviceResponse {
        pa: pa.to_string(),
        mask_version,
        unloaded: true,
    }))
}

async fn read_prop_opt<B: wkx_knx::KnxBus>(
    session: &mut ManagementSession<'_, B>,
    obj: u8,
    pid: u8,
) -> Option<Vec<u8>> {
    session.read_property(obj, pid, 1, 1).await.ok()
}

fn map_device_knx_error(
    pa: IndividualAddress,
    gateway: std::net::SocketAddr,
    err: KnxError,
) -> ApiError {
    match err {
        KnxError::Timeout => ApiError::gateway_timeout(format!(
            "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
        )),
        other => ApiError::from(other),
    }
}

fn format_hex_upper(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_load_state(bytes: &[u8]) -> Option<String> {
    let raw = *bytes.first()?;
    let label = match LoadState::from_u8(raw) {
        Ok(LoadState::Unloaded) => "Unloaded".to_string(),
        Ok(LoadState::Loaded) => "Loaded".to_string(),
        Ok(LoadState::Loading) => "Loading".to_string(),
        Ok(LoadState::Error) => "Error".to_string(),
        Ok(LoadState::Unloading) => "Unloading".to_string(),
        Ok(LoadState::LoadCompleting) => "LoadCompleting".to_string(),
        Err(_) => format!("Unknown({raw})"),
    };
    Some(label)
}

fn format_run_state(bytes: &[u8]) -> Option<String> {
    let raw = *bytes.first()?;
    let label = match raw {
        0 => "Halted".to_string(),
        1 => "Running".to_string(),
        2 => "Ready".to_string(),
        3 => "Terminated".to_string(),
        other => format!("Unknown({other})"),
    };
    Some(label)
}

fn parse_program_version(bytes: &[u8]) -> Option<(u16, u16, u8)> {
    if bytes.len() < 5 {
        return None;
    }
    let mfr = u16::from_be_bytes([bytes[0], bytes[1]]);
    let app_num = u16::from_be_bytes([bytes[2], bytes[3]]);
    let app_ver = bytes[4];
    Some((mfr, app_num, app_ver))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_load_and_run_states_and_program_version() {
        assert_eq!(format_load_state(&[1]).as_deref(), Some("Loaded"));
        assert_eq!(format_load_state(&[0]).as_deref(), Some("Unloaded"));
        assert_eq!(format_load_state(&[3]).as_deref(), Some("Error"));
        assert_eq!(format_load_state(&[99]).as_deref(), Some("Unknown(99)"));

        assert_eq!(format_run_state(&[1]).as_deref(), Some("Running"));
        assert_eq!(format_run_state(&[0]).as_deref(), Some("Halted"));

        assert_eq!(
            parse_program_version(&[0x00, 0x83, 0x00, 0x6C, 0x43]),
            Some((0x0083, 0x006C, 0x43))
        );
    }
}
