use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Multipart, Path, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast, mpsc};
use wkx_catalog::parse_etsapp;
use wkx_db::{DcaAppRecord, DeviceBinaryDataSummary, DeviceRecord};
use wkx_knx::{IndividualAddress, ManagementSession, MaskVersion, TunnelingClient};

use crate::AppState;
use crate::api::resolve_gateway;
use crate::commissioning::decode_hex_bytes;
use crate::error::ApiError;

const MAX_ETSAPP_BYTES: usize = 100 * 1024 * 1024;

/// Shared state tracking active `.etsapp` virtual-UI bridge sessions.
#[derive(Debug, Default)]
pub struct DcaBridgeState {
    sessions: RwLock<HashMap<String, Arc<DcaSession>>>,
    next_seq: AtomicU64,
}

#[derive(Debug)]
pub struct DcaSession {
    pub id: String,
    pub device_id: String,
    pub app_id: String,
    pub browser_tx: broadcast::Sender<String>,
    pub host_tx: RwLock<Option<mpsc::UnboundedSender<String>>>,
    pub last_ui_tree: RwLock<Option<serde_json::Value>>,
    pub host_connected: AtomicBool,
}

impl DcaBridgeState {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn create_session(&self, device_id: String, app_id: String) -> DcaSessionInfo {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let session_id = format!("dca-{seq}");
        let (browser_tx, _) = broadcast::channel(128);
        let session = Arc::new(DcaSession {
            id: session_id.clone(),
            device_id: device_id.clone(),
            app_id: app_id.clone(),
            browser_tx,
            host_tx: RwLock::new(None),
            last_ui_tree: RwLock::new(None),
            host_connected: AtomicBool::new(false),
        });
        self.sessions
            .write()
            .await
            .insert(session_id.clone(), session);
        DcaSessionInfo {
            session_id,
            device_id,
            app_id,
            host_connected: false,
        }
    }

    pub async fn get_session(&self, session_id: &str) -> Option<Arc<DcaSession>> {
        self.sessions.read().await.get(session_id).cloned()
    }

    pub async fn sessions_for_device(&self, device_id: &str) -> Vec<DcaSessionInfo> {
        self.sessions
            .read()
            .await
            .values()
            .filter(|s| s.device_id == device_id)
            .map(|s| DcaSessionInfo {
                session_id: s.id.clone(),
                device_id: s.device_id.clone(),
                app_id: s.app_id.clone(),
                host_connected: s.host_connected.load(Ordering::Relaxed),
            })
            .collect()
    }

    pub async fn list_sessions(&self) -> Vec<DcaSessionInfo> {
        self.sessions
            .read()
            .await
            .values()
            .map(|s| DcaSessionInfo {
                session_id: s.id.clone(),
                device_id: s.device_id.clone(),
                app_id: s.app_id.clone(),
                host_connected: s.host_connected.load(Ordering::Relaxed),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DcaSessionInfo {
    pub session_id: String,
    pub device_id: String,
    pub app_id: String,
    pub host_connected: bool,
}

#[derive(Debug, Serialize)]
pub struct DeviceDcaInfo {
    pub device_id: String,
    pub application_program_id: Option<String>,
    pub matching_apps: Vec<DcaAppRecord>,
    pub binary_data: Vec<DeviceBinaryDataSummary>,
    pub active_sessions: Vec<DcaSessionInfo>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDcaSessionRequest {
    pub app_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceBinaryDataPayload {
    pub name: String,
    pub data_base64: String,
}

#[derive(Debug, Deserialize)]
pub struct RawPropertyReadRequest {
    pub object_index: u8,
    pub property_id: u8,
    pub start_index: Option<u16>,
    pub count: Option<u16>,
    pub element_size: Option<usize>,
    pub gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RawPropertyWriteRequest {
    pub object_index: u8,
    pub property_id: u8,
    pub start_index: Option<u16>,
    pub count: Option<u16>,
    pub data_hex: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RawBytesResponse {
    pub mask_version: String,
    pub data_hex: String,
}

#[derive(Debug, Deserialize)]
pub struct RawMemoryReadRequest {
    pub address: u16,
    pub length: usize,
    pub gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RawMemoryWriteRequest {
    pub address: u16,
    pub data_hex: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RawMemoryWriteResponse {
    pub mask_version: String,
    pub address: u16,
    pub bytes_written: usize,
    pub verified: bool,
}

#[derive(Debug, Deserialize)]
pub struct RawRestartRequest {
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RawRestartResponse {
    pub mask_version: String,
    pub restarted: bool,
}

#[derive(Debug, Deserialize)]
pub struct RawFunctionPropertyRequest {
    pub object_index: u8,
    pub property_id: u8,
    #[serde(default)]
    pub data_hex: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RawFunctionPropertyResponse {
    pub mask_version: String,
    pub return_code: u8,
    pub data_hex: String,
}

pub async fn import_dca_app(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<DcaAppRecord>), ApiError> {
    let mut file_bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("multipart error: {err}")))?
    {
        if matches!(field.name(), Some("file") | None) {
            let bytes = field
                .bytes()
                .await
                .map_err(|err| ApiError::bad_request(format!("failed reading .etsapp: {err}")))?;
            if bytes.len() > MAX_ETSAPP_BYTES {
                return Err(ApiError::bad_request(format!(
                    ".etsapp exceeds {} MiB limit",
                    MAX_ETSAPP_BYTES / (1024 * 1024)
                )));
            }
            file_bytes = Some(bytes.to_vec());
            break;
        }
    }

    let bytes =
        file_bytes.ok_or_else(|| ApiError::bad_request("missing multipart 'file' field"))?;
    let bytes_for_parse = bytes.clone();
    let manifest = tokio::task::spawn_blocking(move || parse_etsapp(Cursor::new(bytes_for_parse)))
        .await
        .map_err(|err| ApiError::internal(format!("etsapp parse join error: {err}")))??;

    let saved = state.db.save_dca_app(&manifest, &bytes).await?;
    tracing::info!(
        app_id = %saved.app_id,
        name = %saved.name,
        assembly = %saved.assembly_name,
        targets = saved.target_application_ids.len(),
        "imported .etsapp DCA package"
    );
    Ok((StatusCode::CREATED, Json(saved)))
}

pub async fn list_dca_apps(
    State(state): State<AppState>,
) -> Result<Json<Vec<DcaAppRecord>>, ApiError> {
    let apps = state.db.list_dca_apps().await?;
    Ok(Json(apps))
}

pub async fn list_dca_sessions(State(state): State<AppState>) -> Json<Vec<DcaSessionInfo>> {
    Json(state.dca_bridge.list_sessions().await)
}

pub async fn delete_dca_app(
    State(state): State<AppState>,
    Path(app_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !state.db.delete_dca_app(&app_id).await? {
        return Err(ApiError::not_found(format!("dca app '{app_id}' not found")));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_dca_app_icon(
    State(state): State<AppState>,
    Path(app_id): Path<String>,
) -> Result<Response, ApiError> {
    let bytes = state
        .db
        .get_dca_app_icon(&app_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("icon for dca app '{app_id}' not found")))?;

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .body(Body::from(bytes))
        .map_err(|err| ApiError::internal(format!("failed building icon response: {err}")))
}

pub async fn get_dca_app_archive(
    State(state): State<AppState>,
    Path(app_id): Path<String>,
) -> Result<Response, ApiError> {
    let bytes = state
        .db
        .get_dca_app_archive(&app_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("dca app '{app_id}' not found")))?;

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .body(Body::from(bytes))
        .map_err(|err| ApiError::internal(format!("failed building archive response: {err}")))
}

pub async fn get_device_dca_info(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<DeviceDcaInfo>, ApiError> {
    let device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;

    let matching_apps = match device.application_program_id.as_deref() {
        Some(app_id) => state.db.find_matching_dca_apps(app_id).await?,
        None => Vec::new(),
    };
    let binary_data = state.db.list_device_binary_data(&device_id).await?;
    let active_sessions = state.dca_bridge.sessions_for_device(&device_id).await;

    Ok(Json(DeviceDcaInfo {
        device_id,
        application_program_id: device.application_program_id,
        matching_apps,
        binary_data,
        active_sessions,
    }))
}

pub async fn create_dca_session(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<CreateDcaSessionRequest>,
) -> Result<(StatusCode, Json<DcaSessionInfo>), ApiError> {
    let _device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
    let app = state
        .db
        .get_dca_app(&req.app_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("dca app '{}' not found", req.app_id)))?;

    let session = state.dca_bridge.create_session(device_id, app.app_id).await;
    Ok((StatusCode::CREATED, Json(session)))
}

pub async fn get_device_binary_data(
    State(state): State<AppState>,
    Path((device_id, name)): Path<(String, String)>,
) -> Result<Json<DeviceBinaryDataPayload>, ApiError> {
    let bytes = state
        .db
        .get_device_binary_data(&device_id, &name)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(format!(
                "binary data '{name}' not found for device '{device_id}'"
            ))
        })?;
    Ok(Json(DeviceBinaryDataPayload {
        name,
        data_base64: BASE64_STANDARD.encode(bytes),
    }))
}

pub async fn put_device_binary_data(
    State(state): State<AppState>,
    Path((device_id, name)): Path<(String, String)>,
    Json(req): Json<DeviceBinaryDataPayload>,
) -> Result<StatusCode, ApiError> {
    let _device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("binary data name cannot be empty"));
    }
    let decoded = BASE64_STANDARD
        .decode(req.data_base64.trim())
        .map_err(|err| ApiError::bad_request(format!("invalid base64 payload: {err}")))?;
    state
        .db
        .put_device_binary_data(&device_id, trimmed, &decoded)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_device_binary_data(
    State(state): State<AppState>,
    Path((device_id, name)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    if !state
        .db
        .delete_device_binary_data(&device_id, &name)
        .await?
    {
        return Err(ApiError::not_found(format!(
            "binary data '{name}' not found for device '{device_id}'"
        )));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn ws_browser(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Result<Response, ApiError> {
    let session = state
        .dca_bridge
        .get_session(&session_id)
        .await
        .ok_or_else(|| ApiError::not_found(format!("dca session '{session_id}' not found")))?;
    Ok(ws.on_upgrade(move |socket| handle_browser_socket(socket, session)))
}

pub async fn ws_host(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Result<Response, ApiError> {
    let session = state
        .dca_bridge
        .get_session(&session_id)
        .await
        .ok_or_else(|| ApiError::not_found(format!("dca session '{session_id}' not found")))?;
    Ok(ws.on_upgrade(move |socket| handle_host_socket(socket, session)))
}

async fn handle_browser_socket(mut socket: WebSocket, session: Arc<DcaSession>) {
    let mut rx = session.browser_tx.subscribe();
    let status_msg = serde_json::json!({
        "type": "host_status",
        "connected": session.host_connected.load(Ordering::Relaxed),
    })
    .to_string();
    if socket.send(Message::Text(status_msg.into())).await.is_err() {
        return;
    }

    if let Some(tree) = session.last_ui_tree.read().await.clone()
        && let Ok(json) = serde_json::to_string(&tree)
        && socket.send(Message::Text(json.into())).await.is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(tx) = session.host_tx.read().await.as_ref() {
                            let _ = tx.send(text.to_string());
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if socket.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

async fn handle_host_socket(mut socket: WebSocket, session: Arc<DcaSession>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    *session.host_tx.write().await = Some(tx);
    session.host_connected.store(true, Ordering::Relaxed);
    let _ = session
        .browser_tx
        .send(serde_json::json!({ "type": "host_status", "connected": true }).to_string());

    loop {
        tokio::select! {
            outbound = rx.recv() => {
                match outbound {
                    Some(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let raw = text.to_string();
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                            && val.get("type").and_then(|v| v.as_str()) == Some("ui_tree")
                        {
                            *session.last_ui_tree.write().await = Some(val);
                        }
                        let _ = session.browser_tx.send(raw);
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if socket.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }

    *session.host_tx.write().await = None;
    session.host_connected.store(false, Ordering::Relaxed);
    let _ = session
        .browser_tx
        .send(serde_json::json!({ "type": "host_status", "connected": false }).to_string());
}

async fn load_device_with_expected_mask(
    state: &AppState,
    device_id: &str,
) -> Result<(DeviceRecord, IndividualAddress, Option<MaskVersion>), ApiError> {
    let device = state
        .db
        .get_device(device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
    let pa: IndividualAddress = device
        .individual_address
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid device individual address: {e}")))?;
    let expected_mask = match device.application_program_id.as_deref() {
        Some(app_id) => state
            .db
            .get_catalog_application(app_id)
            .await?
            .map(|a| a.mask_version),
        None => None,
    };
    Ok((device, pa, expected_mask))
}

async fn verify_device_mask<B: wkx_knx::KnxBus>(
    session: &mut ManagementSession<'_, B>,
    expected_mask: Option<MaskVersion>,
) -> Result<MaskVersion, ApiError> {
    let actual_mask = session.read_device_descriptor().await?;
    if let Some(expected) = expected_mask
        && actual_mask != expected
    {
        return Err(ApiError::conflict(format!(
            "device mask version mismatch: expected {expected}, got {actual_mask}"
        )));
    }
    Ok(actual_mask)
}

pub async fn knx_raw_property_read(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<RawPropertyReadRequest>,
) -> Result<Json<RawBytesResponse>, ApiError> {
    let count = req.count.unwrap_or(1);
    if count == 0 {
        return Err(ApiError::bad_request("property count must be >= 1"));
    }
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        let data = session
            .read_property_chunked(
                req.object_index,
                req.property_id,
                count,
                req.start_index.unwrap_or(1),
                req.element_size,
            )
            .await?;
        Ok::<RawBytesResponse, ApiError>(RawBytesResponse {
            mask_version: mask.to_string(),
            data_hex: encode_hex_compact(&data),
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

pub async fn knx_raw_property_write(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<RawPropertyWriteRequest>,
) -> Result<Json<RawBytesResponse>, ApiError> {
    let count = req.count.unwrap_or(1);
    if count == 0 {
        return Err(ApiError::bad_request("property count must be >= 1"));
    }
    let data = decode_hex_bytes(&req.data_hex).map_err(ApiError::bad_request)?;
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        let resp = session
            .write_property_chunked(
                req.object_index,
                req.property_id,
                count,
                req.start_index.unwrap_or(1),
                &data,
            )
            .await?;
        Ok::<RawBytesResponse, ApiError>(RawBytesResponse {
            mask_version: mask.to_string(),
            data_hex: encode_hex_compact(&resp),
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

pub async fn knx_raw_memory_read(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<RawMemoryReadRequest>,
) -> Result<Json<RawBytesResponse>, ApiError> {
    if req.length == 0 || req.length > 4096 {
        return Err(ApiError::bad_request(
            "memory read length must be in 1..=4096 bytes",
        ));
    }
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        let data = session.read_memory(req.address, req.length).await?;
        Ok::<RawBytesResponse, ApiError>(RawBytesResponse {
            mask_version: mask.to_string(),
            data_hex: encode_hex_compact(&data),
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

pub async fn knx_raw_memory_write(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<RawMemoryWriteRequest>,
) -> Result<Json<RawMemoryWriteResponse>, ApiError> {
    let data = decode_hex_bytes(&req.data_hex).map_err(ApiError::bad_request)?;
    if data.is_empty() || data.len() > 4096 {
        return Err(ApiError::bad_request(
            "memory write payload must be in 1..=4096 bytes",
        ));
    }
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        session.write_memory_verified(req.address, &data).await?;
        Ok::<RawMemoryWriteResponse, ApiError>(RawMemoryWriteResponse {
            mask_version: mask.to_string(),
            address: req.address,
            bytes_written: data.len(),
            verified: true,
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

pub async fn knx_raw_restart(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    body: Option<Json<RawRestartRequest>>,
) -> Result<Json<RawRestartResponse>, ApiError> {
    let gateway_override = body.and_then(|Json(r)| r.gateway);
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, gateway_override.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        session.restart().await?;
        Ok::<RawRestartResponse, ApiError>(RawRestartResponse {
            mask_version: mask.to_string(),
            restarted: true,
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

pub async fn knx_raw_function_property(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<RawFunctionPropertyRequest>,
) -> Result<Json<RawFunctionPropertyResponse>, ApiError> {
    let data = decode_hex_bytes(&req.data_hex).map_err(ApiError::bad_request)?;
    let (_dev, pa, expected_mask) = load_device_with_expected_mask(&state, &device_id).await?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut session = ManagementSession::connect(&client, pa, Duration::from_secs(3)).await?;
    let res = async {
        let mask = verify_device_mask(&mut session, expected_mask).await?;
        let (return_code, resp_data) = session
            .invoke_function_property(req.object_index, req.property_id, data)
            .await?;
        Ok::<RawFunctionPropertyResponse, ApiError>(RawFunctionPropertyResponse {
            mask_version: mask.to_string(),
            return_code,
            data_hex: encode_hex_compact(&resp_data),
        })
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    res.map(Json)
}

fn encode_hex_compact(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}
