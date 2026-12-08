use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, timeout_at};
use wkx_catalog::{
    ApplicationProgramRecord, CatalogError, ExportArea, ExportComObject, ExportComObjectFlags,
    ExportComObjectLink, ExportDevice, ExportDpt, ExportGroupAddress, ExportLine,
    ExportManufacturer, ExportProduct, ExportProjectData, MemorySegmentKind,
};
use wkx_compiler::{
    ComObjectFlagOverride, EvaluatedDeviceSchema, ImageDiff, compile_memory_image,
    decode_parameters_from_segments, diff_images, evaluate_dynamic,
};
use wkx_db::{
    CatalogApplicationSummary, CatalogProductRow, CatalogStreamItem, CommissioningJobRecord,
    CreateDeviceInput, DeviceLinkRecord, DeviceRecord, GroupAddressLinkUsage, GroupAddressRecord,
    KnxProdImportSummary, KnxProjImportSummary, MergeProjectsSummary, ProjectSummary,
    ProjectTopology, TopologyAreaRecord, TopologyLineRecord, UpdateDeviceInput,
};
use wkx_knx::{
    Apdu, BusTelegram, CemiDestination, CemiFrame, CemiMessageCode, DiscoveredGateway,
    GroupAddress, IndividualAddress, KnxBus, KnxError, ManagementSession, OBJ_ADDR_TABLE,
    OBJ_APP_PROGRAM, OBJ_ASSOC_TABLE, OBJ_DEVICE, PID_PROGMODE, PID_TABLE_REFERENCE, Tpci,
    TunnelingCheckResult, TunnelingClient, decode_npdu, encode_group_write_npdu, encode_npdu,
};

use crate::commissioning::{
    spawn_batch_commissioning_jobs, spawn_commissioning_job, system7_table_addresses,
};
use crate::error::ApiError;
use crate::ws::WsEvent;
use crate::{AppState, GroupValueEvent};

const MAX_PROBE_TIMEOUT_MS: u64 = 15_000;

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub database: &'static str,
    pub configured_gateway: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DiscoverRequest {
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct TestConnectionRequest {
    pub endpoint: String,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct SetGatewayRequest {
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SetGatewayResponse {
    pub configured_gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateAreaRequest {
    pub address: u8,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateLineRequest {
    pub area_id: String,
    pub address: u8,
    pub name: String,
    pub medium_type_ref_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDeviceRequest {
    pub line_id: String,
    pub individual_address: String,
    pub name: String,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub hardware2program_ref_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateDeviceRequest {
    pub individual_address: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub application_program_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PatchParametersRequest {
    pub parameters: HashMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct DeviceDiffResponse {
    pub device_id: String,
    pub application_id: String,
    pub overall_sha256: String,
    pub diff: ImageDiff,
}

#[derive(Debug, Deserialize)]
pub struct CreateGroupAddressRequest {
    pub address: String,
    pub name: String,
    pub datapoint_type: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroupAddressRequest {
    pub address: Option<String>,
    pub name: Option<String>,
    pub datapoint_type: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DeviceLinkMutationRequest {
    pub com_object_ref_id: String,
    pub group_address_id: String,
    #[serde(default)]
    pub is_sending: bool,
}

#[derive(Debug, Deserialize)]
pub struct CommissionRequest {
    pub mode: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ReadDescriptorRequest {
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeviceDescriptorProbeResponse {
    pub device_id: String,
    pub individual_address: String,
    pub gateway: String,
    pub actual_mask_version: String,
    pub expected_mask_version: Option<String>,
    pub matches: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DeviceLiveReadRequest {
    pub gateway: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct IdentifyDeviceRequest {
    pub gateway: Option<String>,
    pub blinks: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct DeviceIdentifyResponse {
    pub device_id: String,
    pub individual_address: String,
    pub mask_version: String,
    pub blinks_completed: u8,
}

#[derive(Debug, Serialize)]
pub struct DeviceLiveReadResponse {
    pub device_id: String,
    pub individual_address: String,
    pub mask_version: String,
    pub schema: EvaluatedDeviceSchema,
    pub links: Vec<DeviceLinkRecord>,
    pub group_addresses_read: Vec<String>,
    pub parameters_synced: usize,
    pub links_synced: usize,
}

#[derive(Debug, Default, Deserialize)]
pub struct StartMonitorRequest {
    pub gateway: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct BusMonitorStatus {
    pub running: bool,
    pub gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GroupHistoryQuery {
    pub address: String,
}

#[derive(Debug, Deserialize)]
pub struct GroupReadRequest {
    pub address: String,
    pub gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GroupWriteRequest {
    pub address: String,
    pub payload_hex: String,
    pub is_short: Option<bool>,
    pub gateway: Option<String>,
}

pub async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    state.db.ping().await?;
    let configured_gateway = state
        .configured_gateway
        .read()
        .await
        .map(|addr| addr.to_string());
    Ok(Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        database: "ok",
        configured_gateway,
    }))
}

pub async fn set_gateway(
    State(state): State<AppState>,
    Json(req): Json<SetGatewayRequest>,
) -> Result<Json<SetGatewayResponse>, ApiError> {
    let parsed = match req
        .gateway
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            let addr: SocketAddr = raw
                .parse()
                .map_err(|_| ApiError::bad_request(format!("invalid gateway endpoint '{raw}'")))?;
            state
                .db
                .set_setting("knx.gateway", &addr.to_string())
                .await?;
            Some(addr)
        }
        None => {
            state.db.set_setting("knx.gateway", "").await?;
            None
        }
    };

    {
        let mut guard = state.configured_gateway.write().await;
        *guard = parsed;
    }

    let gw_str = parsed.map(|a| a.to_string());
    let _ = state.events_tx.send(WsEvent::GatewayStatus {
        connected: gw_str.is_some(),
        gateway: gw_str.clone(),
    });

    Ok(Json(SetGatewayResponse {
        configured_gateway: gw_str,
    }))
}

pub async fn discover_gateways(body: Bytes) -> Result<Json<Vec<DiscoveredGateway>>, ApiError> {
    let req: DiscoverRequest = if body.is_empty() {
        DiscoverRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };

    let timeout_ms = req
        .timeout_ms
        .unwrap_or(2000)
        .clamp(200, MAX_PROBE_TIMEOUT_MS);
    let gateways = wkx_knx::discover_gateways(Duration::from_millis(timeout_ms)).await?;
    Ok(Json(gateways))
}

pub async fn test_gateway_connection(
    Json(req): Json<TestConnectionRequest>,
) -> Result<Json<TunnelingCheckResult>, ApiError> {
    let endpoint: SocketAddr = req
        .endpoint
        .trim()
        .parse()
        .map_err(|_| ApiError::bad_request(format!("invalid endpoint '{}'", req.endpoint)))?;

    let timeout_ms = req
        .timeout_ms
        .unwrap_or(3000)
        .clamp(200, MAX_PROBE_TIMEOUT_MS);
    let result =
        wkx_knx::test_tunneling_connection(endpoint, Duration::from_millis(timeout_ms)).await?;
    Ok(Json(result))
}

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// RAII guard removing a temporary upload/download file when dropped.
pub(crate) struct TempFileGuard(pub(crate) PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) async fn create_temp_import_file(
    prefix: &str,
) -> Result<(TempFileGuard, tokio::fs::File), ApiError> {
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("{prefix}_{}_{}.tmp", std::process::id(), seq));
    let file = tokio::fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .await
        .map_err(|err| ApiError::internal(format!("failed creating temporary file: {err}")))?;
    Ok((TempFileGuard(path), file))
}

pub(crate) async fn import_knxprod_file_streaming(
    db: &wkx_db::Database,
    file: std::fs::File,
) -> Result<KnxProdImportSummary, ApiError> {
    let (tx, rx) = tokio::sync::mpsc::channel::<CatalogStreamItem>(4);
    let parse_handle = tokio::task::spawn_blocking(move || -> Result<(), CatalogError> {
        let send_err = || CatalogError::InvalidArchive("catalog import stream closed".to_string());
        wkx_catalog::parse_knxprod_streaming(
            file,
            |master| {
                tx.blocking_send(CatalogStreamItem::Master(master))
                    .map_err(|_| send_err())
            },
            |_hw, prods| {
                if prods.is_empty() {
                    return Ok(());
                }
                tx.blocking_send(CatalogStreamItem::Products(prods))
                    .map_err(|_| send_err())
            },
            |app| {
                tx.blocking_send(CatalogStreamItem::Application(Box::new(app)))
                    .map_err(|_| send_err())
            },
        )?;
        tx.blocking_send(CatalogStreamItem::Commit)
            .map_err(|_| send_err())
    });

    let (db_res, parse_res) = tokio::join!(db.save_knxprod_stream(rx), parse_handle);
    let parse_result = parse_res
        .map_err(|err| ApiError::internal(format!("catalog parser task failed: {err}")))?;

    match (db_res, parse_result) {
        (Ok(summary), Ok(())) => Ok(summary),
        (Err(wkx_db::DbError::StreamAborted), Err(cat_err)) => Err(ApiError::from(cat_err)),
        (Err(db_err), _) => Err(ApiError::from(db_err)),
        (Ok(_), Err(cat_err)) => Err(ApiError::from(cat_err)),
    }
}

pub async fn import_catalog(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<KnxProdImportSummary>, ApiError> {
    let mut temp_guard: Option<TempFileGuard> = None;
    let mut total_bytes: usize = 0;
    let mut password: Option<String> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("multipart error: {err}")))?
    {
        match field.name() {
            Some("file") => {
                let (guard, mut file) = create_temp_import_file("wkx_catalog_upload").await?;
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|err| ApiError::bad_request(format!("failed reading file: {err}")))?
                {
                    total_bytes = total_bytes.saturating_add(chunk.len());
                    if total_bytes > crate::IMPORT_BODY_LIMIT_BYTES {
                        return Err(ApiError::bad_request(format!(
                            "catalog archive exceeds {} MiB limit",
                            crate::IMPORT_BODY_LIMIT_BYTES / (1024 * 1024)
                        )));
                    }
                    file.write_all(&chunk).await.map_err(|err| {
                        ApiError::internal(format!("failed buffering upload to temp file: {err}"))
                    })?;
                }
                file.flush().await.map_err(|err| {
                    ApiError::internal(format!("failed flushing upload temp file: {err}"))
                })?;
                temp_guard = Some(guard);
            }
            Some("password") => {
                let text = field.text().await.map_err(|err| {
                    ApiError::bad_request(format!("failed reading password: {err}"))
                })?;
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    password = Some(trimmed);
                }
            }
            _ => {}
        }
    }

    let guard =
        temp_guard.ok_or_else(|| ApiError::bad_request("missing multipart 'file' field"))?;
    let path = guard.0.clone();
    let summary = import_catalog_from_temp_path(&state.db, path, password).await?;
    drop(guard);
    Ok(Json(summary))
}

async fn import_catalog_from_temp_path(
    db: &wkx_db::Database,
    path: PathBuf,
    password: Option<String>,
) -> Result<KnxProdImportSummary, ApiError> {
    let (mut std_file, is_vd) = tokio::task::spawn_blocking(move || -> Result<_, CatalogError> {
        let mut f = std::fs::File::open(&path)?;
        let is_vd = wkx_catalog::is_vd_archive(&mut f)?;
        f.seek(SeekFrom::Start(0))?;
        Ok((f, is_vd))
    })
    .await
    .map_err(|err| ApiError::internal(format!("catalog probe task failed: {err}")))??;

    if is_vd {
        let archive = tokio::task::spawn_blocking(move || {
            std_file.seek(SeekFrom::Start(0))?;
            wkx_catalog::parse_vd(std_file, password.as_deref())
        })
        .await
        .map_err(|err| ApiError::internal(format!("catalog parser task failed: {err}")))??;
        Ok(db.save_knxprod(&archive).await?)
    } else {
        import_knxprod_file_streaming(db, std_file).await
    }
}

#[derive(Debug, Serialize)]
pub struct InitCatalogUploadResponse {
    pub upload_id: String,
    pub max_chunk_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct AppendCatalogChunkResponse {
    pub upload_id: String,
    pub bytes_written: usize,
}

#[derive(Debug, Default, Deserialize)]
pub struct FinishCatalogUploadRequest {
    pub password: Option<String>,
}

pub async fn init_catalog_upload(
    State(state): State<AppState>,
) -> Result<Json<InitCatalogUploadResponse>, ApiError> {
    let (guard, _file) = create_temp_import_file("wkx_chunked_catalog").await?;
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let upload_id = format!("u-{}-{seq}-{epoch_ms}", std::process::id());

    let mut uploads = state.catalog_uploads.lock().await;
    uploads.retain(|_, s| s.created_at.elapsed() < Duration::from_secs(3600));
    uploads.insert(
        upload_id.clone(),
        crate::CatalogUploadSession {
            guard,
            bytes_written: 0,
            created_at: std::time::Instant::now(),
        },
    );

    Ok(Json(InitCatalogUploadResponse {
        upload_id,
        max_chunk_bytes: 8 * 1024 * 1024,
    }))
}

pub async fn append_catalog_upload_chunk(
    State(state): State<AppState>,
    Path(upload_id): Path<String>,
    body: Bytes,
) -> Result<Json<AppendCatalogChunkResponse>, ApiError> {
    let (path, total_after) = {
        let mut uploads = state.catalog_uploads.lock().await;
        let session = uploads.get_mut(&upload_id).ok_or_else(|| {
            ApiError::not_found(format!("catalog upload session '{upload_id}' not found"))
        })?;
        let next_total = session.bytes_written.saturating_add(body.len());
        if next_total > crate::IMPORT_BODY_LIMIT_BYTES {
            return Err(ApiError::bad_request(format!(
                "catalog archive exceeds {} MiB limit",
                crate::IMPORT_BODY_LIMIT_BYTES / (1024 * 1024)
            )));
        }
        session.bytes_written = next_total;
        (session.guard.0.clone(), next_total)
    };

    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .await
        .map_err(|err| ApiError::internal(format!("failed opening chunked upload file: {err}")))?;
    file.write_all(&body).await.map_err(|err| {
        ApiError::internal(format!("failed writing upload chunk to temp file: {err}"))
    })?;
    file.flush()
        .await
        .map_err(|err| ApiError::internal(format!("failed flushing upload chunk: {err}")))?;

    Ok(Json(AppendCatalogChunkResponse {
        upload_id,
        bytes_written: total_after,
    }))
}

pub async fn finish_catalog_upload(
    State(state): State<AppState>,
    Path(upload_id): Path<String>,
    body: Bytes,
) -> Result<Json<KnxProdImportSummary>, ApiError> {
    let req: FinishCatalogUploadRequest = if body.is_empty() {
        FinishCatalogUploadRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid finish payload: {err}")))?
    };
    let password = req
        .password
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let session = {
        let mut uploads = state.catalog_uploads.lock().await;
        uploads.remove(&upload_id).ok_or_else(|| {
            ApiError::not_found(format!("catalog upload session '{upload_id}' not found"))
        })?
    };

    let path = session.guard.0.clone();
    let summary = import_catalog_from_temp_path(&state.db, path, password).await?;
    drop(session);
    Ok(Json(summary))
}

pub async fn list_catalog_products(
    State(state): State<AppState>,
) -> Result<Json<Vec<CatalogProductRow>>, ApiError> {
    let products = state.db.list_catalog_products().await?;
    Ok(Json(products))
}

#[derive(Debug, Deserialize)]
pub struct CatalogApplicationsQuery {
    pub manufacturer_id: Option<String>,
    pub application_number: Option<i64>,
}

pub async fn list_catalog_applications(
    State(state): State<AppState>,
    Query(query): Query<CatalogApplicationsQuery>,
) -> Result<Json<Vec<CatalogApplicationSummary>>, ApiError> {
    let apps = state
        .db
        .list_catalog_applications(query.manufacturer_id.as_deref(), query.application_number)
        .await?;
    Ok(Json(apps))
}

#[derive(Debug, Deserialize)]
pub struct OnlineCatalogQuery {
    pub q: Option<String>,
    pub source: Option<String>,
    pub refresh: Option<bool>,
}

pub async fn search_online_catalog(
    State(state): State<AppState>,
    Query(query): Query<OnlineCatalogQuery>,
) -> Result<Json<crate::online_catalog::OnlineCatalogResponse>, ApiError> {
    let resp = crate::online_catalog::search_online_catalog(
        &state.http_client,
        &state.online_catalog_cache,
        query.q.as_deref(),
        query.source.as_deref(),
        query.refresh.unwrap_or(false),
    )
    .await;
    Ok(Json(resp))
}

#[derive(Debug, Deserialize)]
pub struct ImportOnlineCatalogRequest {
    pub url: String,
}

pub async fn import_online_catalog(
    State(state): State<AppState>,
    Json(req): Json<ImportOnlineCatalogRequest>,
) -> Result<Json<KnxProdImportSummary>, ApiError> {
    let guard = crate::online_catalog::download_to_temp_file(&state.http_client, &req.url).await?;
    let downloaded_path = guard.0.clone();

    enum PreparedCatalogFile {
        Direct(std::fs::File),
        ExtractedNested(TempFileGuard, std::fs::File),
    }

    let prepared = tokio::task::spawn_blocking(move || -> Result<PreparedCatalogFile, ApiError> {
        let mut f = std::fs::File::open(&downloaded_path)
            .map_err(|err| ApiError::internal(format!("failed opening downloaded file: {err}")))?;
        let mut is_knxprod = false;
        if let Ok(mut zip) = zip::ZipArchive::new(&mut f) {
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i).map_err(|err| {
                    ApiError::bad_request(format!("failed reading downloaded zip entry: {err}"))
                })?;
                let lower = entry.name().to_ascii_lowercase();
                if lower == "hardware.xml"
                    || lower.ends_with("/hardware.xml")
                    || (lower.ends_with(".xml") && lower.contains("_a-"))
                {
                    is_knxprod = true;
                    break;
                }
            }
            if !is_knxprod {
                for i in 0..zip.len() {
                    let mut entry = zip.by_index(i).map_err(|err| {
                        ApiError::bad_request(format!("failed reading downloaded zip entry: {err}"))
                    })?;
                    if entry.is_dir() {
                        continue;
                    }
                    if entry.name().to_ascii_lowercase().ends_with(".knxprod") {
                        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
                        let nested_path = std::env::temp_dir().join(format!(
                            "wkx_nested_{}_{}.tmp",
                            std::process::id(),
                            seq
                        ));
                        let nested_guard = TempFileGuard(nested_path.clone());
                        let mut out = std::fs::OpenOptions::new()
                            .create_new(true)
                            .read(true)
                            .write(true)
                            .open(&nested_path)
                            .map_err(|err| {
                                ApiError::internal(format!(
                                    "failed creating nested temp file: {err}"
                                ))
                            })?;
                        std::io::copy(&mut entry, &mut out).map_err(|err| {
                            ApiError::bad_request(format!(
                                "failed extracting nested .knxprod: {err}"
                            ))
                        })?;
                        out.seek(SeekFrom::Start(0)).map_err(|err| {
                            ApiError::internal(format!("failed rewinding nested temp file: {err}"))
                        })?;
                        return Ok(PreparedCatalogFile::ExtractedNested(nested_guard, out));
                    }
                }
            }
        }
        f.seek(SeekFrom::Start(0))
            .map_err(|err| ApiError::internal(format!("failed rewinding temp file: {err}")))?;
        Ok(PreparedCatalogFile::Direct(f))
    })
    .await
    .map_err(|err| ApiError::internal(format!("online catalog extract task failed: {err}")))??;

    let summary = match prepared {
        PreparedCatalogFile::Direct(file) => import_knxprod_file_streaming(&state.db, file).await?,
        PreparedCatalogFile::ExtractedNested(nested_guard, file) => {
            let res = import_knxprod_file_streaming(&state.db, file).await?;
            drop(nested_guard);
            res
        }
    };
    drop(guard);
    Ok(Json(summary))
}

pub async fn import_project(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<KnxProjImportSummary>, ApiError> {
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut password: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("multipart error: {err}")))?
    {
        match field.name() {
            Some("file") => {
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|err| ApiError::bad_request(format!("failed reading file: {err}")))?;
                file_bytes = Some(bytes.to_vec());
            }
            Some("password") => {
                let text = field.text().await.map_err(|err| {
                    ApiError::bad_request(format!("failed reading password: {err}"))
                })?;
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    password = Some(trimmed);
                }
            }
            _ => {}
        }
    }

    let bytes =
        file_bytes.ok_or_else(|| ApiError::bad_request("missing multipart 'file' field"))?;

    let archive = tokio::task::spawn_blocking(move || {
        wkx_catalog::parse_knxproj(Cursor::new(bytes), password.as_deref())
    })
    .await
    .map_err(|err| ApiError::internal(format!("project parser task failed: {err}")))??;

    let summary = state.db.save_knxproj(&archive).await?;
    Ok(Json(summary))
}

pub async fn list_projects(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProjectSummary>>, ApiError> {
    let projects = state.db.list_projects().await?;
    Ok(Json(projects))
}

pub async fn export_project_knxproj(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Response, ApiError> {
    let topology = state
        .db
        .get_project_topology(project_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;

    let project_knx_id = state
        .db
        .list_projects()
        .await?
        .into_iter()
        .find(|p| p.id == project_id)
        .and_then(|p| p.knx_project_id)
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| format!("P-{project_id:04}"));

    let ga_records = state.db.list_group_addresses(project_id).await?;
    let manufacturers = state.db.list_master_manufacturers().await?;
    let dpts = state.db.list_master_datapoint_types().await?;
    let catalog_products = state.db.list_catalog_products().await?;

    let mut ga_knx_by_id: HashMap<String, String> = HashMap::with_capacity(ga_records.len());
    let mut export_gas = Vec::with_capacity(ga_records.len());
    for (idx, ga) in ga_records.into_iter().enumerate() {
        let Ok(parsed_ga) = ga.address.parse::<GroupAddress>() else {
            continue;
        };
        let knx_id = if ga.knx_id.trim().is_empty() {
            format!("{project_knx_id}-0_GA-{}", idx + 1)
        } else {
            ga.knx_id.clone()
        };
        ga_knx_by_id.insert(ga.id, knx_id.clone());
        export_gas.push(ExportGroupAddress {
            knx_id,
            address: parsed_ga,
            name: ga.name,
            description: ga.description,
            datapoint_type: ga.datapoint_type,
        });
    }

    let mut export_devices = Vec::with_capacity(topology.devices.len());
    for (dev_idx, dev) in topology.devices.iter().enumerate() {
        let Ok(parsed_ia) = dev.individual_address.parse::<IndividualAddress>() else {
            continue;
        };
        let links = state.db.list_device_links(&dev.id).await?;
        let mut links_by_co: HashMap<String, Vec<ExportComObjectLink>> = HashMap::new();
        for lk in links {
            if let Some(ga_knx_id) = ga_knx_by_id.get(&lk.group_address_id) {
                links_by_co
                    .entry(lk.com_object_ref_id)
                    .or_default()
                    .push(ExportComObjectLink {
                        group_address_knx_id: ga_knx_id.clone(),
                        is_sending: lk.is_sending,
                    });
            }
        }

        let mut export_com_objects = Vec::new();
        if let Some(app_id) = dev.application_program_id.as_deref()
            && let Some(app) = state.db.get_catalog_application(app_id).await?
        {
            let overrides = state.db.get_device_parameters(&dev.id).await?;
            let schema = evaluate_device_schema(&state, &dev.id, &app, &overrides).await?;
            for co in schema.active_com_objects {
                let co_links = links_by_co
                    .remove(&co.com_object_ref_id)
                    .unwrap_or_default();
                export_com_objects.push(ExportComObject {
                    ref_id: co.com_object_ref_id,
                    object_id: co.com_object_id,
                    number: co.number,
                    name: co.name,
                    text: co.text,
                    function_text: co.function_text,
                    object_size: co.object_size,
                    datapoint_type: co.datapoint_type,
                    flags: ExportComObjectFlags {
                        communication: co.flags.communication,
                        read: co.flags.read,
                        write: co.flags.write,
                        transmit: co.flags.transmit,
                        update: co.flags.update,
                        read_on_init: co.flags.read_on_init,
                    },
                    links: co_links,
                });
            }
        }

        // Preserve any custom/unmatched ComObject links even when offline catalog metadata is missing
        let mut fallback_entries: Vec<(String, Vec<ExportComObjectLink>)> =
            links_by_co.into_iter().collect();
        fallback_entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (fallback_idx, (co_ref_id, co_links)) in fallback_entries.into_iter().enumerate() {
            let next_num = u32::try_from(export_com_objects.len() + fallback_idx + 1).unwrap_or(1);
            export_com_objects.push(ExportComObject {
                ref_id: co_ref_id.clone(),
                object_id: co_ref_id.clone(),
                number: next_num,
                name: format!("CO {next_num}"),
                text: co_ref_id,
                function_text: None,
                object_size: Some("1 Bit".to_string()),
                datapoint_type: None,
                flags: ExportComObjectFlags {
                    communication: true,
                    read: true,
                    write: true,
                    transmit: true,
                    update: false,
                    read_on_init: false,
                },
                links: co_links,
            });
        }

        let dev_knx_id = if dev.knx_id.trim().is_empty() {
            format!("{project_knx_id}-0_DI-{}", dev_idx + 1)
        } else {
            dev.knx_id.clone()
        };

        export_devices.push(ExportDevice {
            id: dev.id.clone(),
            knx_id: dev_knx_id,
            line_id: dev.line_id.clone(),
            individual_address: parsed_ia,
            name: dev.name.clone(),
            description: dev.description.clone(),
            product_ref_id: dev.product_ref_id.clone(),
            hardware2program_ref_id: dev.hardware2program_ref_id.clone(),
            application_program_id: dev.application_program_id.clone(),
            com_objects: export_com_objects,
        });
    }

    let export_data = ExportProjectData {
        project_knx_id,
        name: topology.name.clone(),
        areas: topology
            .areas
            .into_iter()
            .map(|a| ExportArea {
                id: a.id,
                address: a.address,
                name: a.name,
            })
            .collect(),
        lines: topology
            .lines
            .into_iter()
            .map(|l| ExportLine {
                id: l.id,
                area_id: l.area_id,
                address: l.address,
                name: l.name,
                medium_type_ref_id: l.medium_type_ref_id,
            })
            .collect(),
        devices: export_devices,
        group_addresses: export_gas,
        manufacturers: manufacturers
            .into_iter()
            .map(|m| ExportManufacturer {
                id: m.id,
                knx_manufacturer_id: m.knx_manufacturer_id,
                name: m.name,
            })
            .collect(),
        datapoint_types: dpts
            .into_iter()
            .map(|d| ExportDpt {
                id: d.id,
                main_number: d.main_number,
                sub_number: d.sub_number,
                name: d.name,
                text: d.text,
                size_in_bit: d.size_in_bit,
            })
            .collect(),
        products: catalog_products
            .into_iter()
            .map(|p| ExportProduct {
                id: p.id,
                hardware_id: p.hardware_id,
                manufacturer_id: p.manufacturer_id,
                order_number: p.order_number,
                text: p.text,
                application_program_id: p.application_program_id,
            })
            .collect(),
    };

    let bytes = tokio::task::spawn_blocking(move || wkx_catalog::export_knxproj(&export_data))
        .await
        .map_err(|err| ApiError::internal(format!("export task failed: {err}")))??;

    let safe_stem: String = topology
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let file_stem = if safe_stem.trim_matches('_').is_empty() {
        format!("project-{project_id}")
    } else {
        safe_stem
    };
    let disposition = format!("attachment; filename=\"{file_stem}.knxproj\"");

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, disposition)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

pub async fn create_project(
    State(state): State<AppState>,
    Json(req): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ProjectSummary>), ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("project name cannot be empty"));
    }
    let summary = state.db.create_project(name).await?;
    Ok((StatusCode::CREATED, Json(summary)))
}

#[derive(Debug, Deserialize)]
pub struct MergeProjectsRequest {
    pub name: String,
    pub source_project_ids: Vec<i64>,
    #[serde(default)]
    pub delete_sources: bool,
}

pub async fn merge_projects(
    State(state): State<AppState>,
    Json(req): Json<MergeProjectsRequest>,
) -> Result<(StatusCode, Json<MergeProjectsSummary>), ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("merged project name cannot be empty"));
    }
    let mut unique_count = std::collections::HashSet::new();
    for &id in &req.source_project_ids {
        unique_count.insert(id);
    }
    if unique_count.len() < 2 {
        return Err(ApiError::bad_request(
            "select at least two distinct projects to merge",
        ));
    }
    let summary = state
        .db
        .merge_projects(name, &req.source_project_ids, req.delete_sources)
        .await?;
    Ok((StatusCode::CREATED, Json(summary)))
}

pub async fn get_project_topology(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<ProjectTopology>, ApiError> {
    let topo = state
        .db
        .get_project_topology(project_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;
    Ok(Json(topo))
}

pub async fn create_area(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<CreateAreaRequest>,
) -> Result<(StatusCode, Json<TopologyAreaRecord>), ApiError> {
    if req.address > 15 {
        return Err(ApiError::bad_request("area address must be <= 15"));
    }
    let area = state
        .db
        .create_area(project_id, req.address, req.name.trim())
        .await?;
    Ok((StatusCode::CREATED, Json(area)))
}

pub async fn create_line(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<CreateLineRequest>,
) -> Result<(StatusCode, Json<TopologyLineRecord>), ApiError> {
    if req.address > 15 {
        return Err(ApiError::bad_request("line address must be <= 15"));
    }
    let line = state
        .db
        .create_line(
            project_id,
            &req.area_id,
            req.address,
            req.name.trim(),
            req.medium_type_ref_id.as_deref(),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(line)))
}

pub async fn list_project_devices(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<DeviceRecord>>, ApiError> {
    let devices = state.db.list_project_devices(project_id).await?;
    Ok(Json(devices))
}

pub async fn create_device(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<CreateDeviceRequest>,
) -> Result<(StatusCode, Json<DeviceRecord>), ApiError> {
    let pa: IndividualAddress = req.individual_address.parse()?;
    let device = state
        .db
        .create_device(
            project_id,
            &CreateDeviceInput {
                line_id: req.line_id,
                individual_address: pa,
                name: req.name.trim().to_string(),
                description: req.description,
                product_ref_id: req.product_ref_id,
                hardware2program_ref_id: req.hardware2program_ref_id,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(device)))
}

pub async fn get_device(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<DeviceRecord>, ApiError> {
    let device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
    Ok(Json(device))
}

pub async fn update_device(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<UpdateDeviceRequest>,
) -> Result<Json<DeviceRecord>, ApiError> {
    let pa = req
        .individual_address
        .as_deref()
        .map(str::parse::<IndividualAddress>)
        .transpose()?;

    let app_override = req
        .application_program_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let updated = state
        .db
        .update_device(
            &device_id,
            &UpdateDeviceInput {
                individual_address: pa,
                name: req.name,
                description: req.description,
                product_ref_id: req.product_ref_id,
                application_program_id: app_override,
            },
        )
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
    Ok(Json(updated))
}

pub async fn delete_device(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !state.db.delete_device(&device_id).await? {
        return Err(ApiError::not_found(format!(
            "device '{device_id}' not found"
        )));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_device_schema(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<EvaluatedDeviceSchema>, ApiError> {
    let (_device, app, overrides) = load_device_and_app(&state, &device_id).await?;
    let schema = evaluate_device_schema(&state, &device_id, &app, &overrides).await?;
    Ok(Json(schema))
}

pub async fn patch_device_parameters(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<PatchParametersRequest>,
) -> Result<Json<EvaluatedDeviceSchema>, ApiError> {
    let (_device, app, mut overrides) = load_device_and_app(&state, &device_id).await?;

    let valid_ref_ids: HashSet<&str> = app.parameter_refs.iter().map(|r| r.id.as_str()).collect();
    for key in req.parameters.keys() {
        if !valid_ref_ids.contains(key.as_str()) {
            return Err(ApiError::bad_request(format!(
                "unknown parameter_ref_id '{key}' for application '{}'",
                app.id
            )));
        }
    }

    for (k, v) in &req.parameters {
        overrides.insert(k.clone(), v.clone());
    }

    let schema = evaluate_device_schema(&state, &device_id, &app, &overrides).await?;
    let (links, ga_map) = state.db.load_device_compiler_links(&device_id).await?;
    // Validate values pack cleanly before committing overrides to SQLite
    let _ = compile_memory_image(&app, &schema, &links, &ga_map)?;

    state
        .db
        .upsert_device_parameters(&device_id, &req.parameters)
        .await?;
    Ok(Json(schema))
}

pub async fn get_device_diff(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<DeviceDiffResponse>, ApiError> {
    let (_device, app, overrides) = load_device_and_app(&state, &device_id).await?;
    let schema = evaluate_device_schema(&state, &device_id, &app, &overrides).await?;
    let (links, ga_map) = state.db.load_device_compiler_links(&device_id).await?;
    let next_image = compile_memory_image(&app, &schema, &links, &ga_map)?;
    let prev_image = state.db.get_device_last_flashed_image(&device_id).await?;
    let diff = diff_images(prev_image.as_ref(), &next_image);

    Ok(Json(DeviceDiffResponse {
        device_id,
        application_id: app.id,
        overall_sha256: next_image.overall_sha256,
        diff,
    }))
}

pub async fn list_group_addresses(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<GroupAddressRecord>>, ApiError> {
    let gas = state.db.list_group_addresses(project_id).await?;
    Ok(Json(gas))
}

pub async fn list_project_group_address_usages(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<HashMap<String, Vec<GroupAddressLinkUsage>>>, ApiError> {
    let usages = state
        .db
        .list_project_group_address_usages(project_id)
        .await?;
    Ok(Json(usages))
}

pub async fn create_group_address(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<CreateGroupAddressRequest>,
) -> Result<(StatusCode, Json<GroupAddressRecord>), ApiError> {
    let ga: GroupAddress = req.address.parse()?;
    let created = state
        .db
        .create_group_address(
            project_id,
            ga,
            req.name.trim(),
            req.datapoint_type.as_deref(),
            req.description.as_deref(),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_group_address(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateGroupAddressRequest>,
) -> Result<Json<GroupAddressRecord>, ApiError> {
    let ga = req
        .address
        .as_deref()
        .map(str::parse::<GroupAddress>)
        .transpose()?;
    let updated = state
        .db
        .update_group_address(
            &id,
            ga,
            req.name.as_deref(),
            req.datapoint_type.as_deref(),
            req.description.as_deref(),
        )
        .await?
        .ok_or_else(|| ApiError::not_found(format!("group address '{id}' not found")))?;
    Ok(Json(updated))
}

pub async fn delete_group_address(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !state.db.delete_group_address(&id).await? {
        return Err(ApiError::not_found(format!(
            "group address '{id}' not found"
        )));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_device_links(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<Vec<DeviceLinkRecord>>, ApiError> {
    let links = state.db.list_device_links(&device_id).await?;
    Ok(Json(links))
}

pub async fn set_device_link(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<DeviceLinkMutationRequest>,
) -> Result<Json<Vec<DeviceLinkRecord>>, ApiError> {
    state
        .db
        .set_com_object_link(
            &device_id,
            &req.com_object_ref_id,
            &req.group_address_id,
            req.is_sending,
        )
        .await?;
    let links = state.db.list_device_links(&device_id).await?;
    Ok(Json(links))
}

pub async fn delete_device_link(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<DeviceLinkMutationRequest>,
) -> Result<Json<Vec<DeviceLinkRecord>>, ApiError> {
    state
        .db
        .delete_com_object_link(&device_id, &req.com_object_ref_id, &req.group_address_id)
        .await?;
    let links = state.db.list_device_links(&device_id).await?;
    Ok(Json(links))
}

#[derive(Debug, Deserialize)]
pub struct ComObjectFlagsMutationRequest {
    pub com_object_ref_id: String,
    pub communication: Option<bool>,
    pub read: Option<bool>,
    pub write: Option<bool>,
    pub transmit: Option<bool>,
    pub update: Option<bool>,
    pub read_on_init: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ResetComObjectFlagsRequest {
    pub com_object_ref_id: String,
}

pub async fn set_device_com_object_flags(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<ComObjectFlagsMutationRequest>,
) -> Result<Json<EvaluatedDeviceSchema>, ApiError> {
    let (_device, app, overrides) = load_device_and_app(&state, &device_id).await?;
    let exists = app
        .com_object_refs
        .iter()
        .any(|r| r.id == req.com_object_ref_id)
        || app
            .com_objects
            .iter()
            .any(|c| c.id == req.com_object_ref_id);
    if !exists {
        return Err(ApiError::bad_request(format!(
            "unknown com_object_ref_id '{}' for application '{}'",
            req.com_object_ref_id, app.id
        )));
    }

    let existing = state.db.get_device_com_object_flags(&device_id).await?;
    let mut ov = existing
        .get(&req.com_object_ref_id)
        .cloned()
        .unwrap_or_default();
    if let Some(v) = req.communication {
        ov.communication = Some(v);
    }
    if let Some(v) = req.read {
        ov.read = Some(v);
    }
    if let Some(v) = req.write {
        ov.write = Some(v);
    }
    if let Some(v) = req.transmit {
        ov.transmit = Some(v);
    }
    if let Some(v) = req.update {
        ov.update = Some(v);
    }
    if let Some(v) = req.read_on_init {
        ov.read_on_init = Some(v);
    }

    state
        .db
        .set_device_com_object_flags(&device_id, &req.com_object_ref_id, &ov)
        .await?;
    let schema = evaluate_device_schema(&state, &device_id, &app, &overrides).await?;
    Ok(Json(schema))
}

pub async fn delete_device_com_object_flags(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<ResetComObjectFlagsRequest>,
) -> Result<Json<EvaluatedDeviceSchema>, ApiError> {
    let (_device, app, overrides) = load_device_and_app(&state, &device_id).await?;
    state
        .db
        .delete_device_com_object_flags(&device_id, &req.com_object_ref_id)
        .await?;
    let schema = evaluate_device_schema(&state, &device_id, &app, &overrides).await?;
    Ok(Json(schema))
}

pub(crate) async fn resolve_gateway(
    state: &AppState,
    override_gw: Option<&str>,
) -> Result<SocketAddr, ApiError> {
    match override_gw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => raw
            .parse()
            .map_err(|_| ApiError::bad_request(format!("invalid gateway endpoint '{raw}'"))),
        None => (*state.configured_gateway.read().await)
            .ok_or_else(|| ApiError::bad_request("no KNXnet/IP gateway configured")),
    }
}

pub async fn read_device_descriptor(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<ReadDescriptorRequest>,
) -> Result<Json<DeviceDescriptorProbeResponse>, ApiError> {
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let device = state
        .db
        .get_device(&device_id)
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
            .map(|app| app.mask_version.to_string()),
        None => None,
    };

    let wait = Duration::from_secs(3);
    let mgmt_guard = state.lock_gateway_mgmt(gateway).await;
    let client = TunnelingClient::connect(gateway, wait).await?;
    let mut session = ManagementSession::connect(&client, pa, wait).await?;
    let mask_res = session.read_device_descriptor().await;
    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    drop(mgmt_guard);

    let actual_mask = match mask_res {
        Ok(mask) => mask.to_string(),
        Err(KnxError::Timeout) => {
            return Err(ApiError::gateway_timeout(format!(
                "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
            )));
        }
        Err(other) => return Err(ApiError::from(other)),
    };

    let matches = expected_mask.as_deref().map(|exp| exp == actual_mask);
    Ok(Json(DeviceDescriptorProbeResponse {
        device_id,
        individual_address: pa.to_string(),
        gateway: gateway.to_string(),
        actual_mask_version: actual_mask,
        expected_mask_version: expected_mask,
        matches,
    }))
}

pub async fn identify_device(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<IdentifyDeviceRequest>,
) -> Result<Json<DeviceIdentifyResponse>, ApiError> {
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;

    let pa: IndividualAddress = device
        .individual_address
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid device individual address: {e}")))?;

    let blinks = req.blinks.unwrap_or(5).clamp(1, 10);
    let wait = Duration::from_secs(3);
    let blink_interval = Duration::from_millis(450);

    let mgmt_guard = state.lock_gateway_mgmt(gateway).await;
    let client = TunnelingClient::connect(gateway, wait)
        .await
        .map_err(|e| match e {
            KnxError::Timeout => ApiError::gateway_timeout(format!(
                "Gateway {gateway} did not respond (KNXnet/IP request timed out)"
            )),
            other => ApiError::from(other),
        })?;

    let mut session = match ManagementSession::connect(&client, pa, wait).await {
        Ok(session) => session,
        Err(err) => {
            let _ = client.disconnect().await;
            drop(mgmt_guard);
            return Err(match err {
                KnxError::Timeout => ApiError::gateway_timeout(format!(
                    "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
                )),
                other => ApiError::from(other),
            });
        }
    };

    let mut led_on = false;
    let identify_res: Result<String, KnxError> = async {
        let mask_version = session.read_device_descriptor().await?;
        for idx in 0..blinks {
            session
                .write_property(OBJ_DEVICE, PID_PROGMODE, 1, 1, vec![0x01])
                .await?;
            led_on = true;
            tokio::time::sleep(blink_interval).await;
            session
                .write_property(OBJ_DEVICE, PID_PROGMODE, 1, 1, vec![0x00])
                .await?;
            led_on = false;
            if idx + 1 < blinks {
                tokio::time::sleep(blink_interval).await;
            }
        }
        Ok(mask_version.to_string())
    }
    .await;

    if identify_res.is_err() && led_on {
        let _ = session
            .write_property(OBJ_DEVICE, PID_PROGMODE, 1, 1, vec![0x00])
            .await;
    }

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    drop(mgmt_guard);

    let mask_version = match identify_res {
        Ok(mask) => mask,
        Err(KnxError::Timeout) => {
            return Err(ApiError::gateway_timeout(format!(
                "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
            )));
        }
        Err(other) => return Err(ApiError::from(other)),
    };

    Ok(Json(DeviceIdentifyResponse {
        device_id,
        individual_address: pa.to_string(),
        mask_version,
        blinks_completed: blinks,
    }))
}

async fn read_table_address<B: KnxBus>(
    session: &mut ManagementSession<'_, B>,
    object_index: u8,
    fallback: Option<u16>,
) -> Result<Option<u16>, KnxError> {
    match session
        .read_property(object_index, PID_TABLE_REFERENCE, 1, 1)
        .await
    {
        Ok(bytes) if bytes.len() >= 2 => {
            let addr = u16::from_be_bytes([bytes[0], bytes[1]]);
            if addr != 0 {
                return Ok(Some(addr));
            }
            Ok(fallback)
        }
        Ok(_) => Ok(fallback),
        Err(err @ (KnxError::Timeout | KnxError::Disconnected)) => Err(err),
        Err(_) => Ok(fallback),
    }
}

pub async fn read_device_live(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<DeviceLiveReadRequest>,
) -> Result<Json<DeviceLiveReadResponse>, ApiError> {
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let resp = read_device_live_inner(&state, &device_id, gateway).await?;
    Ok(Json(resp))
}

pub(crate) async fn read_device_live_inner(
    state: &AppState,
    device_id: &str,
    gateway: std::net::SocketAddr,
) -> Result<DeviceLiveReadResponse, ApiError> {
    let (device, app, _) = load_device_and_app(state, device_id).await?;
    let pa: IndividualAddress = device
        .individual_address
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid device individual address: {e}")))?;

    let sys7_addrs = app
        .raw_load_procedures_xml
        .as_deref()
        .map(system7_table_addresses)
        .unwrap_or_default();
    let is_system7 = matches!(app.mask_version.raw(), 0x0701 | 0x0705);
    let needed_seg_ids: HashSet<&str> = app
        .parameters
        .iter()
        .filter_map(|p| p.code_segment.as_deref())
        .collect();
    let needs_app_ref = app.segments.iter().any(|s| {
        needed_seg_ids.contains(s.id.as_str())
            && s.size > 0
            && s.kind == MemorySegmentKind::Relative
    });

    let wait = Duration::from_secs(3);
    let mgmt_guard = state.lock_gateway_mgmt(gateway).await;
    let client = TunnelingClient::connect(gateway, wait)
        .await
        .map_err(|e| match e {
            KnxError::Timeout => ApiError::gateway_timeout(format!(
                "Gateway {gateway} did not respond (KNXnet/IP request timed out)"
            )),
            other => ApiError::from(other),
        })?;

    let mut session = match ManagementSession::connect(&client, pa, wait).await {
        Ok(session) => session,
        Err(err) => {
            let _ = client.disconnect().await;
            return Err(match err {
                KnxError::Timeout => ApiError::gateway_timeout(format!(
                    "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
                )),
                other => ApiError::from(other),
            });
        }
    };

    enum BusReadError {
        MaskMismatch { expected: String, actual: String },
        Knx(KnxError),
    }

    let bus_result: Result<_, BusReadError> = async {
        let actual_mask = session
            .read_device_descriptor()
            .await
            .map_err(BusReadError::Knx)?;
        if actual_mask != app.mask_version {
            return Err(BusReadError::MaskMismatch {
                expected: app.mask_version.to_string(),
                actual: actual_mask.to_string(),
            });
        }

        let mut live_gas: Vec<GroupAddress> = Vec::new();
        if let Some(addr_ptr) = read_table_address(
            &mut session,
            OBJ_ADDR_TABLE,
            sys7_addrs.get(&OBJ_ADDR_TABLE).copied(),
        )
        .await
        .map_err(BusReadError::Knx)?
        {
            if is_system7 {
                let cnt = session
                    .read_memory(addr_ptr, 1)
                    .await
                    .map_err(BusReadError::Knx)?;
                let entry_count = usize::from(cnt.first().copied().unwrap_or(0));
                if entry_count > 1 {
                    let ga_count = entry_count - 1;
                    let ga_bytes = session
                        .read_memory(addr_ptr.wrapping_add(3), ga_count * 2)
                        .await
                        .map_err(BusReadError::Knx)?;
                    for chunk in ga_bytes.chunks_exact(2) {
                        live_gas.push(GroupAddress::from_be_bytes([chunk[0], chunk[1]]));
                    }
                }
            } else {
                let cnt = session
                    .read_memory(addr_ptr, 2)
                    .await
                    .map_err(BusReadError::Knx)?;
                let ga_count = usize::from(u16::from_be_bytes([cnt[0], cnt[1]]));
                if ga_count > 0 {
                    let ga_bytes = session
                        .read_memory(addr_ptr.wrapping_add(2), ga_count * 2)
                        .await
                        .map_err(BusReadError::Knx)?;
                    for chunk in ga_bytes.chunks_exact(2) {
                        live_gas.push(GroupAddress::from_be_bytes([chunk[0], chunk[1]]));
                    }
                }
            }
        }

        let mut live_assocs: Vec<(u16, u16)> = Vec::new();
        if let Some(assoc_ptr) = read_table_address(
            &mut session,
            OBJ_ASSOC_TABLE,
            sys7_addrs.get(&OBJ_ASSOC_TABLE).copied(),
        )
        .await
        .map_err(BusReadError::Knx)?
        {
            if is_system7 {
                let cnt = session
                    .read_memory(assoc_ptr, 1)
                    .await
                    .map_err(BusReadError::Knx)?;
                let entry_count = usize::from(cnt.first().copied().unwrap_or(0));
                if entry_count > 0 {
                    let assoc_bytes = session
                        .read_memory(assoc_ptr.wrapping_add(1), entry_count * 2)
                        .await
                        .map_err(BusReadError::Knx)?;
                    for chunk in assoc_bytes.chunks_exact(2) {
                        live_assocs.push((u16::from(chunk[0]), u16::from(chunk[1])));
                    }
                }
            } else {
                let cnt = session
                    .read_memory(assoc_ptr, 2)
                    .await
                    .map_err(BusReadError::Knx)?;
                let entry_count = usize::from(u16::from_be_bytes([cnt[0], cnt[1]]));
                if entry_count > 0 {
                    let assoc_bytes = session
                        .read_memory(assoc_ptr.wrapping_add(2), entry_count * 4)
                        .await
                        .map_err(BusReadError::Knx)?;
                    for chunk in assoc_bytes.chunks_exact(4) {
                        live_assocs.push((
                            u16::from_be_bytes([chunk[0], chunk[1]]),
                            u16::from_be_bytes([chunk[2], chunk[3]]),
                        ));
                    }
                }
            }
        }

        let app_table_ref = if needs_app_ref {
            read_table_address(
                &mut session,
                OBJ_APP_PROGRAM,
                sys7_addrs.get(&OBJ_APP_PROGRAM).copied(),
            )
            .await
            .map_err(BusReadError::Knx)?
        } else {
            None
        };

        let mut live_segments: HashMap<String, Vec<u8>> = HashMap::new();
        for seg in &app.segments {
            if !needed_seg_ids.contains(seg.id.as_str()) || seg.size == 0 {
                continue;
            }
            let start_addr = match seg.kind {
                MemorySegmentKind::Absolute => seg.address.and_then(|a| u16::try_from(a).ok()),
                MemorySegmentKind::Relative => app_table_ref.and_then(|base| {
                    seg.offset
                        .and_then(|off| u16::try_from(off).ok())
                        .and_then(|off| base.checked_add(off))
                }),
            };
            if let (Some(addr), Ok(len)) = (start_addr, usize::try_from(seg.size)) {
                let bytes = session
                    .read_memory(addr, len)
                    .await
                    .map_err(BusReadError::Knx)?;
                live_segments.insert(seg.id.clone(), bytes);
            }
        }

        Ok((actual_mask, live_gas, live_assocs, live_segments))
    }
    .await;

    let _ = session.disconnect().await;
    let _ = client.disconnect().await;
    drop(mgmt_guard);

    let (actual_mask, live_gas, live_assocs, live_segments) = match bus_result {
        Ok(res) => res,
        Err(BusReadError::MaskMismatch { expected, actual }) => {
            return Err(ApiError::conflict(format!(
                "device mask version mismatch: expected {expected}, got {actual}"
            )));
        }
        Err(BusReadError::Knx(KnxError::Timeout)) => {
            return Err(ApiError::gateway_timeout(format!(
                "Device {pa} did not respond via {gateway} (KNXnet/IP request timed out)"
            )));
        }
        Err(BusReadError::Knx(err)) => return Err(ApiError::from(err)),
    };

    let decoded = decode_parameters_from_segments(&app, &live_segments)?;
    state
        .db
        .replace_device_parameters(device_id, &decoded)
        .await?;
    let schema = evaluate_device_schema(state, device_id, &app, &decoded).await?;

    let existing_gas = state.db.list_group_addresses(device.project_id).await?;
    let mut ga_by_addr: HashMap<String, GroupAddressRecord> = existing_gas
        .into_iter()
        .map(|ga| (ga.address.clone(), ga))
        .collect();

    let mut resolved_links: Vec<(String, String, bool)> = Vec::new();
    let mut dedup_links: HashSet<(String, String)> = HashSet::new();
    let mut sending_co_seen: HashSet<String> = HashSet::new();

    for (tsap, asap) in live_assocs {
        let Some(ga_idx) = tsap.checked_sub(1) else {
            continue;
        };
        let Some(ga) = live_gas.get(usize::from(ga_idx)) else {
            continue;
        };
        let Some(co) = schema
            .active_com_objects
            .iter()
            .find(|c| c.number == u32::from(asap))
        else {
            continue;
        };

        let ga_str = ga.to_string();
        let ga_record = if let Some(found) = ga_by_addr.get(&ga_str) {
            found.clone()
        } else {
            let created = state
                .db
                .create_group_address(
                    device.project_id,
                    *ga,
                    &format!("Group {ga_str}"),
                    None,
                    None,
                )
                .await?;
            ga_by_addr.insert(ga_str.clone(), created.clone());
            created
        };

        let pair = (co.com_object_ref_id.clone(), ga_record.id.clone());
        if dedup_links.insert(pair) {
            let is_sending = sending_co_seen.insert(co.com_object_ref_id.clone());
            resolved_links.push((co.com_object_ref_id.clone(), ga_record.id, is_sending));
        }
    }

    let links = state
        .db
        .replace_device_links(device_id, &resolved_links)
        .await?;
    let (compiler_links, ga_map) = state.db.load_device_compiler_links(device_id).await?;
    let image = compile_memory_image(&app, &schema, &compiler_links, &ga_map)?;
    state
        .db
        .set_device_last_flashed_image(device_id, &image)
        .await?;

    Ok(DeviceLiveReadResponse {
        device_id: device_id.to_string(),
        individual_address: pa.to_string(),
        mask_version: actual_mask.to_string(),
        schema,
        links_synced: links.len(),
        links,
        group_addresses_read: live_gas.into_iter().map(|g| g.to_string()).collect(),
        parameters_synced: decoded.len(),
    })
}

pub async fn commission_device(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(req): Json<CommissionRequest>,
) -> Result<(StatusCode, Json<CommissioningJobRecord>), ApiError> {
    let mode = req.mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(), "pa" | "partial" | "full") {
        return Err(ApiError::bad_request(
            "mode must be one of 'pa', 'partial', or 'full'",
        ));
    }

    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let device = state
        .db
        .get_device(&device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;

    if mode != "pa" && device.application_program_id.is_none() {
        return Err(ApiError::bad_request(
            "device has no linked application program for partial/full commissioning",
        ));
    }

    let job = state
        .db
        .create_job(&device_id, &mode, "Queued for commissioning")
        .await?;
    let _ = state.events_tx.send(WsEvent::JobProgress(job.clone()));
    spawn_commissioning_job(state.clone(), job.clone(), device, mode, gateway);

    Ok((StatusCode::ACCEPTED, Json(job)))
}

#[derive(Debug, Deserialize)]
pub struct BatchCommissionRequest {
    pub device_ids: Vec<String>,
    pub mode: String,
    pub gateway: Option<String>,
}

pub async fn commission_project_batch(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(req): Json<BatchCommissionRequest>,
) -> Result<(StatusCode, Json<Vec<CommissioningJobRecord>>), ApiError> {
    let mode = req.mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(), "partial" | "full") {
        return Err(ApiError::bad_request(
            "batch commissioning mode must be 'partial' or 'full'",
        ));
    }
    if req.device_ids.is_empty() {
        return Err(ApiError::bad_request(
            "device_ids must contain at least one device",
        ));
    }

    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let mut devices = Vec::with_capacity(req.device_ids.len());
    for device_id in &req.device_ids {
        let dev = state
            .db
            .get_device(device_id)
            .await?
            .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;
        if dev.project_id != project_id {
            return Err(ApiError::bad_request(format!(
                "device '{device_id}' does not belong to project {project_id}"
            )));
        }
        if dev.application_program_id.is_none() {
            return Err(ApiError::bad_request(format!(
                "device '{}' has no linked application program",
                dev.individual_address
            )));
        }
        devices.push(dev);
    }

    let mut tasks = Vec::with_capacity(devices.len());
    let mut created_jobs = Vec::with_capacity(devices.len());
    for dev in devices {
        let job = state
            .db
            .create_job(&dev.id, &mode, "Queued for batch commissioning")
            .await?;
        let _ = state.events_tx.send(WsEvent::JobProgress(job.clone()));
        created_jobs.push(job.clone());
        tasks.push((job, dev));
    }

    spawn_batch_commissioning_jobs(state, tasks, mode, gateway);
    Ok((StatusCode::ACCEPTED, Json(created_jobs)))
}

pub async fn list_jobs(
    State(state): State<AppState>,
) -> Result<Json<Vec<CommissioningJobRecord>>, ApiError> {
    let jobs = state.db.list_jobs(50).await?;
    Ok(Json(jobs))
}

pub async fn get_job(
    State(state): State<AppState>,
    Path(job_id): Path<i64>,
) -> Result<Json<CommissioningJobRecord>, ApiError> {
    let job = state
        .db
        .get_job(job_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("job {job_id} not found")))?;
    Ok(Json(job))
}

pub async fn bus_monitor_status(
    State(state): State<AppState>,
) -> Result<Json<BusMonitorStatus>, ApiError> {
    let running = state.monitor_shutdown.lock().await.is_some();
    let gateway = state.configured_gateway.read().await.map(|a| a.to_string());
    Ok(Json(BusMonitorStatus { running, gateway }))
}

/// Starts (or restarts) an auto-reconnecting KNX bus monitor task for `gateway`.
pub async fn start_bus_monitor_for_gateway(
    state: &AppState,
    gateway: SocketAddr,
) -> Result<(), ApiError> {
    let initial = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut rx = initial.subscribe();
    let mut client = Some(initial);
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    {
        let mut guard = state.monitor_shutdown.lock().await;
        if let Some(old_tx) = guard.take() {
            let _ = old_tx.send(());
        }
        *guard = Some(shutdown_tx);
    }

    let state_for_monitor = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                msg = rx.recv() => {
                    match msg {
                        Ok(frame) => {
                            let tg = BusTelegram::from_cemi(&frame);
                            state_for_monitor.record_group_telegram(&tg).await;
                            let _ = state_for_monitor.events_tx.send(WsEvent::BusTelegram(tg));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            if let Some(old) = client.take() {
                                let _ = old.disconnect().await;
                            }
                            tracing::warn!(%gateway, "bus monitor tunneling stream closed; reconnecting");
                            let mut shut_down = false;
                            loop {
                                tokio::select! {
                                    _ = &mut shutdown_rx => {
                                        shut_down = true;
                                        break;
                                    }
                                    _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                                }
                                match TunnelingClient::connect(gateway, Duration::from_secs(3)).await {
                                    Ok(new_client) => {
                                        tracing::info!(%gateway, "bus monitor reconnected to KNXnet/IP gateway");
                                        rx = new_client.subscribe();
                                        client = Some(new_client);
                                        break;
                                    }
                                    Err(err) => {
                                        tracing::warn!(%gateway, error = %err, "bus monitor reconnect attempt failed");
                                    }
                                }
                            }
                            if shut_down {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if let Some(active) = client.take() {
            let _ = active.disconnect().await;
        }
    });

    Ok(())
}

pub async fn start_bus_monitor(
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<BusMonitorStatus>, ApiError> {
    let req: StartMonitorRequest = if body.is_empty() {
        StartMonitorRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?
    };

    let gateway: SocketAddr = match req
        .gateway
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => raw
            .parse()
            .map_err(|_| ApiError::bad_request(format!("invalid gateway endpoint '{raw}'")))?,
        None => (*state.configured_gateway.read().await)
            .ok_or_else(|| ApiError::bad_request("no KNXnet/IP gateway configured"))?,
    };

    start_bus_monitor_for_gateway(&state, gateway).await?;

    Ok(Json(BusMonitorStatus {
        running: true,
        gateway: Some(gateway.to_string()),
    }))
}

pub async fn stop_bus_monitor(
    State(state): State<AppState>,
) -> Result<Json<BusMonitorStatus>, ApiError> {
    let old_tx = { state.monitor_shutdown.lock().await.take() };
    if let Some(tx) = old_tx {
        let _ = tx.send(());
    }
    let gateway = state.configured_gateway.read().await.map(|a| a.to_string());
    Ok(Json(BusMonitorStatus {
        running: false,
        gateway,
    }))
}

pub async fn list_latest_group_values(
    State(state): State<AppState>,
) -> Result<Json<HashMap<String, GroupValueEvent>>, ApiError> {
    let guard = state.group_history.read().await;
    let mut latest = HashMap::new();
    for (addr, queue) in guard.iter() {
        if let Some(ev) = queue.iter().find(|e| {
            matches!(e.apci.as_str(), "GroupValueWrite" | "GroupValueResponse")
                && !e.payload_hex.is_empty()
        }) {
            latest.insert(addr.clone(), ev.clone());
        }
    }
    Ok(Json(latest))
}

pub async fn get_group_value_history(
    State(state): State<AppState>,
    Query(query): Query<GroupHistoryQuery>,
) -> Result<Json<Vec<GroupValueEvent>>, ApiError> {
    let guard = state.group_history.read().await;
    let list = guard
        .get(query.address.trim())
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default();
    Ok(Json(list))
}

pub async fn read_group_value(
    State(state): State<AppState>,
    Json(req): Json<GroupReadRequest>,
) -> Result<Json<Option<GroupValueEvent>>, ApiError> {
    let ga: GroupAddress = req
        .address
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid group address: {e}")))?;
    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;

    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let mut rx = client.subscribe();

    let send_res = async {
        let npdu = encode_npdu(Tpci::UnnumberedData, Some(&Apdu::GroupValueRead))?;
        let frame =
            CemiFrame::l_data_req(client.assigned_address(), CemiDestination::Group(ga), npdu);
        client.send_cemi(frame).await?;

        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            match timeout_at(deadline, rx.recv()).await {
                Ok(Ok(rx_frame)) => {
                    if rx_frame.message_code == CemiMessageCode::LDataInd
                        && rx_frame.destination == CemiDestination::Group(ga)
                        && let Ok((_, Some(Apdu::GroupValueResponse(_)))) =
                            decode_npdu(&rx_frame.npdu)
                    {
                        return Ok::<Option<BusTelegram>, KnxError>(Some(BusTelegram::from_cemi(
                            &rx_frame,
                        )));
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                Err(_) => break,
            }
        }
        Ok(None)
    }
    .await;

    let _ = client.disconnect().await;
    let maybe_tg = send_res?;

    if let Some(tg) = maybe_tg {
        let event = state.record_group_telegram(&tg).await;
        let _ = state.events_tx.send(WsEvent::BusTelegram(tg));
        return Ok(Json(event));
    }

    Ok(Json(None))
}

pub async fn write_group_value(
    State(state): State<AppState>,
    Json(req): Json<GroupWriteRequest>,
) -> Result<Json<GroupValueEvent>, ApiError> {
    let ga: GroupAddress = req
        .address
        .trim()
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid group address: {e}")))?;
    let payload = parse_payload_hex(&req.payload_hex)?;
    let is_short = req
        .is_short
        .unwrap_or(payload.len() == 1 && payload[0] <= 0x3F);
    let npdu = encode_group_write_npdu(&payload, is_short)?;

    let gateway = resolve_gateway(&state, req.gateway.as_deref()).await?;
    let client = TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
    let source = client.assigned_address().to_string();
    let frame = CemiFrame::l_data_req(client.assigned_address(), CemiDestination::Group(ga), npdu);
    let send_res = client.send_cemi(frame).await;
    let _ = client.disconnect().await;
    send_res?;

    let payload_hex = payload
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>();
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);

    let event = GroupValueEvent {
        timestamp_ms,
        source,
        destination: ga.to_string(),
        apci: "GroupValueWrite".to_string(),
        payload_hex,
    };
    state.record_group_event(&event).await;
    Ok(Json(event))
}

fn parse_payload_hex(raw: &str) -> Result<Vec<u8>, ApiError> {
    let cleaned: String = raw
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if cleaned.is_empty() || !cleaned.len().is_multiple_of(2) {
        return Err(ApiError::bad_request(format!(
            "invalid payload_hex '{raw}'; expected even number of hex digits"
        )));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for idx in (0..cleaned.len()).step_by(2) {
        let byte = u8::from_str_radix(&cleaned[idx..idx + 2], 16)
            .map_err(|err| ApiError::bad_request(format!("invalid hex in '{raw}': {err}")))?;
        out.push(byte);
    }
    Ok(out)
}

pub async fn not_found() -> ApiError {
    ApiError::not_found("API endpoint not found")
}

async fn load_device_and_app(
    state: &AppState,
    device_id: &str,
) -> Result<
    (
        DeviceRecord,
        ApplicationProgramRecord,
        HashMap<String, String>,
    ),
    ApiError,
> {
    let device = state
        .db
        .get_device(device_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("device '{device_id}' not found")))?;

    let app_id = device
        .application_program_id
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("device has no linked application program"))?;

    let app = state
        .db
        .get_catalog_application(app_id)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(format!("application '{app_id}' not found in catalog"))
        })?;

    let overrides = state.db.get_device_parameters(device_id).await?;
    Ok((device, app, overrides))
}

async fn evaluate_device_schema(
    state: &AppState,
    device_id: &str,
    app: &ApplicationProgramRecord,
    param_overrides: &HashMap<String, String>,
) -> Result<EvaluatedDeviceSchema, ApiError> {
    let mut schema = evaluate_dynamic(app, param_overrides)?;
    let flag_overrides: HashMap<String, ComObjectFlagOverride> =
        state.db.get_device_com_object_flags(device_id).await?;
    schema.apply_flag_overrides(&flag_overrides);
    Ok(schema)
}
