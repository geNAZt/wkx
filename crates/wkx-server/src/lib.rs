pub mod api;
pub mod commissioning;
pub mod dca;
pub mod diagnostics;
pub mod error;
pub mod floor_plans;
pub mod online_catalog;
pub mod static_assets;
pub mod ws;

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, patch, post, put};
use tokio::sync::{Mutex, RwLock, broadcast, oneshot};
use tower_http::trace::TraceLayer;
use wkx_db::Database;
use wkx_knx::BusTelegram;

use crate::ws::WsEvent;

const IMPORT_BODY_LIMIT_BYTES: usize = 512 * 1024 * 1024;
const MAX_GROUP_HISTORY_PER_GA: usize = 100;

/// Active chunked catalog upload session backed by a temporary file on disk.
pub(crate) struct CatalogUploadSession {
    pub(crate) guard: api::TempFileGuard,
    pub(crate) bytes_written: usize,
    pub(crate) created_at: std::time::Instant,
}

/// Recorded KNX GroupValue event (write, response, or read) for live values and history.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GroupValueEvent {
    pub timestamp_ms: u64,
    pub source: String,
    pub destination: String,
    pub apci: String,
    pub payload_hex: String,
}

/// Shared application state for Axum handlers.
#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub configured_gateway: Arc<RwLock<Option<SocketAddr>>>,
    pub events_tx: broadcast::Sender<WsEvent>,
    pub monitor_shutdown: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    pub group_history: Arc<RwLock<HashMap<String, VecDeque<GroupValueEvent>>>>,
    pub http_client: reqwest::Client,
    pub online_catalog_cache: Arc<RwLock<Option<online_catalog::CachedCatalog>>>,
    pub dca_bridge: Arc<dca::DcaBridgeState>,
    pub mgmt_locks: Arc<Mutex<HashMap<SocketAddr, Arc<Mutex<()>>>>>,
    pub(crate) catalog_uploads: Arc<Mutex<HashMap<String, CatalogUploadSession>>>,
}

impl AppState {
    pub fn new(db: Database, configured_gateway: Option<SocketAddr>) -> Self {
        let (events_tx, _) = broadcast::channel(256);
        Self {
            db,
            configured_gateway: Arc::new(RwLock::new(configured_gateway)),
            events_tx,
            monitor_shutdown: Arc::new(Mutex::new(None)),
            group_history: Arc::new(RwLock::new(HashMap::new())),
            http_client: online_catalog::build_http_client(),
            online_catalog_cache: Arc::new(RwLock::new(None)),
            dca_bridge: Arc::new(dca::DcaBridgeState::new()),
            mgmt_locks: Arc::new(Mutex::new(HashMap::new())),
            catalog_uploads: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Acquires a per-gateway lock to serialize KNX management tunnel sessions.
    pub async fn lock_gateway_mgmt(&self, gateway: SocketAddr) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut map = self.mgmt_locks.lock().await;
            map.entry(gateway)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }

    /// Records a group telegram into per-GA history if it is a `GroupValue*` indication.
    pub async fn record_group_telegram(&self, tg: &BusTelegram) -> Option<GroupValueEvent> {
        if !tg.is_group
            || tg.message_code != "L_Data.ind"
            || !matches!(
                tg.apci.as_str(),
                "GroupValueWrite" | "GroupValueResponse" | "GroupValueRead"
            )
        {
            return None;
        }

        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);

        let event = GroupValueEvent {
            timestamp_ms,
            source: tg.source.clone(),
            destination: tg.destination.clone(),
            apci: tg.apci.clone(),
            payload_hex: tg.payload_hex.clone(),
        };
        self.record_group_event(&event).await;
        Some(event)
    }

    /// Inserts a [`GroupValueEvent`] into per-GA history with 250ms deduplication.
    pub async fn record_group_event(&self, event: &GroupValueEvent) {
        let mut guard = self.group_history.write().await;
        let queue = guard
            .entry(event.destination.clone())
            .or_insert_with(VecDeque::new);

        let is_duplicate = queue.front().is_some_and(|front| {
            front.source == event.source
                && front.apci == event.apci
                && front.payload_hex == event.payload_hex
                && event.timestamp_ms.saturating_sub(front.timestamp_ms) < 250
        });
        if !is_duplicate {
            queue.push_front(event.clone());
            while queue.len() > MAX_GROUP_HISTORY_PER_GA {
                queue.pop_back();
            }
        }
    }
}

/// Builds the Axum router with API routes, WebSocket endpoint, and embedded SPA fallback.
pub fn build_router(state: AppState) -> Router {
    let import_routes = Router::new()
        .route("/catalog/import", post(api::import_catalog))
        .route("/catalog/import/init", post(api::init_catalog_upload))
        .route(
            "/catalog/import/chunk/{upload_id}",
            post(api::append_catalog_upload_chunk),
        )
        .route(
            "/catalog/import/finish/{upload_id}",
            post(api::finish_catalog_upload),
        )
        .route("/projects/import", post(api::import_project))
        .route("/dca/import", post(dca::import_dca_app))
        .route(
            "/projects/{project_id}/floor-plans",
            post(floor_plans::upload_floor_plan),
        )
        .layer(DefaultBodyLimit::max(IMPORT_BODY_LIMIT_BYTES));

    let api_routes = Router::new()
        .route("/health", get(api::health))
        .route("/knx/discover", post(api::discover_gateways))
        .route("/knx/test-connection", post(api::test_gateway_connection))
        .route("/knx/gateway", put(api::set_gateway))
        .route("/knx/monitor/status", get(api::bus_monitor_status))
        .route("/knx/monitor/start", post(api::start_bus_monitor))
        .route("/knx/monitor/stop", post(api::stop_bus_monitor))
        .route("/knx/group-values", get(api::list_latest_group_values))
        .route(
            "/knx/group-values/history",
            get(api::get_group_value_history),
        )
        .route("/knx/group-read", post(api::read_group_value))
        .route("/knx/group-write", post(api::write_group_value))
        .route(
            "/knx/diagnostics/prog-mode",
            post(diagnostics::scan_programming_mode),
        )
        .route(
            "/knx/diagnostics/device-info",
            post(diagnostics::read_device_info),
        )
        .route("/knx/diagnostics/line-scan", post(diagnostics::scan_line))
        .route(
            "/knx/diagnostics/restart",
            post(diagnostics::restart_bus_device),
        )
        .route(
            "/knx/diagnostics/unload",
            post(diagnostics::unload_bus_device),
        )
        .route("/catalog/products", get(api::list_catalog_products))
        .route("/catalog/applications", get(api::list_catalog_applications))
        .route("/catalog/online", get(api::search_online_catalog))
        .route("/catalog/online/import", post(api::import_online_catalog))
        .route("/dca", get(dca::list_dca_apps))
        .route("/dca/sessions", get(dca::list_dca_sessions))
        .route("/dca/{app_id}", axum::routing::delete(dca::delete_dca_app))
        .route("/dca/{app_id}/icon", get(dca::get_dca_app_icon))
        .route("/dca/{app_id}/archive", get(dca::get_dca_app_archive))
        .route("/dca/ws/browser/{session_id}", get(dca::ws_browser))
        .route("/dca/ws/host/{session_id}", get(dca::ws_host))
        .route(
            "/projects",
            get(api::list_projects).post(api::create_project),
        )
        .route("/projects/merge", post(api::merge_projects))
        .route(
            "/projects/{project_id}/topology",
            get(api::get_project_topology),
        )
        .route(
            "/projects/{project_id}/export/knxproj",
            get(api::export_project_knxproj),
        )
        .route("/projects/{project_id}/areas", post(api::create_area))
        .route("/projects/{project_id}/lines", post(api::create_line))
        .route(
            "/projects/{project_id}/devices",
            get(api::list_project_devices).post(api::create_device),
        )
        .route(
            "/projects/{project_id}/devices/upload-from-bus",
            post(diagnostics::upload_device_from_bus),
        )
        .route(
            "/projects/{project_id}/group-addresses",
            get(api::list_group_addresses).post(api::create_group_address),
        )
        .route(
            "/projects/{project_id}/group-address-usages",
            get(api::list_project_group_address_usages),
        )
        .route(
            "/projects/{project_id}/commission-batch",
            post(api::commission_project_batch),
        )
        .route(
            "/projects/{project_id}/floor-plans",
            get(floor_plans::list_floor_plans),
        )
        .route(
            "/floor-plans/{id}",
            patch(floor_plans::rename_floor_plan).delete(floor_plans::delete_floor_plan),
        )
        .route(
            "/floor-plans/{id}/image",
            get(floor_plans::get_floor_plan_image),
        )
        .route(
            "/floor-plans/{id}/pins",
            get(floor_plans::list_floor_plan_pins).put(floor_plans::upsert_floor_plan_pin),
        )
        .route(
            "/floor-plans/{id}/pins/{device_id}",
            axum::routing::delete(floor_plans::delete_floor_plan_pin),
        )
        .route(
            "/devices/{id}",
            get(api::get_device)
                .patch(api::update_device)
                .delete(api::delete_device),
        )
        .route("/devices/{id}/schema", get(api::get_device_schema))
        .route(
            "/devices/{id}/parameters",
            patch(api::patch_device_parameters),
        )
        .route("/devices/{id}/diff", get(api::get_device_diff))
        .route(
            "/devices/{id}/links",
            get(api::list_device_links)
                .put(api::set_device_link)
                .delete(api::delete_device_link),
        )
        .route(
            "/devices/{id}/com-object-flags",
            put(api::set_device_com_object_flags).delete(api::delete_device_com_object_flags),
        )
        .route("/devices/{id}/commission", post(api::commission_device))
        .route(
            "/devices/{id}/read-descriptor",
            post(api::read_device_descriptor),
        )
        .route("/devices/{id}/read-live", post(api::read_device_live))
        .route("/devices/{id}/identify", post(api::identify_device))
        .route("/devices/{id}/dca", get(dca::get_device_dca_info))
        .route("/devices/{id}/dca/session", post(dca::create_dca_session))
        .route(
            "/devices/{id}/binary-data/{name}",
            get(dca::get_device_binary_data)
                .put(dca::put_device_binary_data)
                .delete(dca::delete_device_binary_data),
        )
        .route(
            "/devices/{id}/knx/property-read",
            post(dca::knx_raw_property_read),
        )
        .route(
            "/devices/{id}/knx/property-write",
            post(dca::knx_raw_property_write),
        )
        .route(
            "/devices/{id}/knx/memory-read",
            post(dca::knx_raw_memory_read),
        )
        .route(
            "/devices/{id}/knx/memory-write",
            post(dca::knx_raw_memory_write),
        )
        .route("/devices/{id}/knx/restart", post(dca::knx_raw_restart))
        .route(
            "/devices/{id}/knx/function-property",
            post(dca::knx_raw_function_property),
        )
        .route(
            "/group-addresses/{id}",
            patch(api::update_group_address).delete(api::delete_group_address),
        )
        .route("/jobs", get(api::list_jobs))
        .route("/jobs/{id}", get(api::get_job))
        .merge(import_routes)
        .fallback(any(api::not_found));

    Router::new()
        .nest("/api/v1", api_routes)
        .route("/ws", get(ws::ws_handler))
        .fallback(static_assets::serve_embedded_spa)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Normalizes a CLI `--db` path or SQLite URI into a `sqlx` connection URL.
pub fn normalize_database_url(db: &str) -> String {
    let trimmed = db.trim();
    if trimmed == ":memory:" {
        "sqlite::memory:".to_string()
    } else if trimmed.starts_with("sqlite:") {
        trimmed.to_string()
    } else {
        format!("sqlite://{trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use super::*;

    async fn test_state() -> AppState {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect test sqlite");
        AppState::new(
            db,
            Some("192.168.1.10:3671".parse().expect("valid gateway addr")),
        )
    }

    #[test]
    fn normalize_db_url_variants() {
        assert_eq!(normalize_database_url(":memory:"), "sqlite::memory:");
        assert_eq!(normalize_database_url("sqlite::memory:"), "sqlite::memory:");
        assert_eq!(normalize_database_url("./wkx.db"), "sqlite://./wkx.db");
    }

    #[tokio::test]
    async fn health_endpoint_returns_ok() {
        let app = build_router(test_state().await);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("execute request");

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        let parsed: serde_json::Value = serde_json::from_slice(&body).expect("parse JSON");
        assert_eq!(parsed["status"], "ok");
        assert_eq!(parsed["database"], "ok");
        assert_eq!(parsed["configured_gateway"], "192.168.1.10:3671");
    }

    #[tokio::test]
    async fn unknown_api_route_returns_404_json() {
        let app = build_router(test_state().await);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/nonexistent")
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("execute request");

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        let parsed: serde_json::Value = serde_json::from_slice(&body).expect("parse JSON");
        assert!(parsed["error"].as_str().is_some());
    }

    #[tokio::test]
    async fn root_serves_embedded_spa_html() {
        let app = build_router(test_state().await);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("execute request");

        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok());
        assert!(
            content_type.is_some_and(|ct| ct.starts_with("text/html")),
            "expected text/html, got {content_type:?}"
        );
    }

    #[tokio::test]
    async fn full_m5_device_schema_diff_and_commission_lifecycle() {
        use std::io::{Cursor, Write};
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let state = test_state().await;
        let app = build_router(state.clone());

        // 1. Import synthetic System B .knxprod
        let hw_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <Hardware>
        <Hardware Id="H-1" Name="Switch" HasIndividualAddress="true" HasApplicationProgram="true">
          <Products>
            <Product Id="P-SW1" Text="Switch 1x" OrderNumber="SW-01" DefaultLanguage="en-US" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="HP-1" MediumTypes="MT-0">
              <ApplicationProgramRef RefId="A-SW1" />
            </Hardware2Program>
          </Hardware2Programs>
        </Hardware>
      </Hardware>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;
        let app_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <ApplicationPrograms>
        <ApplicationProgram Id="A-SW1" Name="Switch App" MaskVersion="MV-07B0">
          <Static>
            <Code>
              <RelativeSegment Id="SEG-1" Name="Params" Size="4" Offset="0" LoadStateMachine="4" />
            </Code>
            <ParameterTypes>
              <ParameterType Id="PT-DELAY" Name="Delay">
                <TypeNumber SizeInBit="8" Type="unsignedInt" minInclusive="0" maxInclusive="60" />
              </ParameterType>
            </ParameterTypes>
            <Parameters>
              <Parameter Id="P-1" Name="Delay" ParameterType="PT-DELAY" Text="Delay" Value="5">
                <Memory CodeSegment="SEG-1" Offset="0" BitOffset="0" />
              </Parameter>
            </Parameters>
            <ParameterRefs>
              <ParameterRef Id="P-1_R-1" RefId="P-1" />
            </ParameterRefs>
            <ComObjectTable>
              <ComObject Id="O-1" Name="Switch" Number="0" ObjectSize="1 Bit" DatapointType="DPST-1-1" CommunicationFlag="Enabled" WriteFlag="Enabled" />
            </ComObjectTable>
            <ComObjectRefs>
              <ComObjectRef Id="O-1_R-1" RefId="O-1" />
            </ComObjectRefs>
          </Static>
          <Dynamic>
            <Channel Id="CH-1" Name="Channel A" Text="Channel A">
              <ParameterBlock Id="PB-1" Name="General" Text="General">
                <ParameterRefRef RefId="P-1_R-1" />
                <ComObjectRefRef RefId="O-1_R-1" />
              </ParameterBlock>
            </Channel>
          </Dynamic>
        </ApplicationProgram>
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let mut zip_buf = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut zip_buf);
            let opts = SimpleFileOptions::default();
            zip.start_file("M-0083/Hardware.xml", opts).expect("hw");
            zip.write_all(hw_xml).expect("write hw");
            zip.start_file("M-0083/M-0083_A-SW1.xml", opts)
                .expect("app");
            zip.write_all(app_xml).expect("write app");
            zip.finish().expect("finish");
        }
        let boundary = "----m5boundary";
        let mut mp = Vec::new();
        mp.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"sw.knxprod\"\r\n\r\n").as_bytes(),
        );
        mp.extend_from_slice(&zip_buf.into_inner());
        mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/catalog/import")
                    .header(
                        header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .body(Body::from(mp))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::OK);

        // 2. Create project + fetch topology
        let proj_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/projects")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"M5 Project"}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(proj_resp.status(), StatusCode::CREATED);
        let proj_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(proj_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let project_id = proj_json["id"].as_i64().expect("project id");

        let topo_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/projects/{project_id}/topology"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        let topo_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(topo_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let line_id = topo_json["lines"][0]["id"].as_str().expect("line id");

        // 3. Create device + GA + link
        let dev_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/projects/{project_id}/devices"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "line_id": line_id,
                            "individual_address": "1.1.10",
                            "name": "Hallway Light",
                            "product_ref_id": "P-SW1"
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(dev_resp.status(), StatusCode::CREATED);
        let dev_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(dev_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let dev_id = dev_json["id"].as_str().expect("dev id");

        let ga_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/projects/{project_id}/group-addresses"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"address":"1/0/1","name":"Hallway Switch","datapoint_type":"DPST-1-1"}"#,
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(ga_resp.status(), StatusCode::CREATED);
        let ga_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(ga_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let ga_id = ga_json["id"].as_str().expect("ga id");

        let link_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/v1/devices/{dev_id}/links"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "com_object_ref_id": "O-1_R-1",
                            "group_address_id": ga_id,
                            "is_sending": false
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(link_resp.status(), StatusCode::OK);

        // 4. Schema + valid PATCH + invalid PATCH (out of range -> 400)
        let schema_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/devices/{dev_id}/schema"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(schema_resp.status(), StatusCode::OK);

        let patch_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(format!("/api/v1/devices/{dev_id}/parameters"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"parameters":{"P-1_R-1":"15"}}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(patch_ok.status(), StatusCode::OK);

        let patch_bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(format!("/api/v1/devices/{dev_id}/parameters"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"parameters":{"P-1_R-1":"999"}}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(patch_bad.status(), StatusCode::BAD_REQUEST);

        // 5. Diff + Commission job creation
        let diff_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/devices/{dev_id}/diff"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(diff_resp.status(), StatusCode::OK);
        let diff_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(diff_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(diff_json["diff"]["recommendation"], "Full");

        let comm_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/devices/{dev_id}/commission"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"mode":"full"}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(comm_resp.status(), StatusCode::ACCEPTED);
        let job_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(comm_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let job_id = job_json["id"].as_i64().expect("job id");

        let get_job_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/jobs/{job_id}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(get_job_resp.status(), StatusCode::OK);

        // 6. Upload-from-bus validates project existence and PA syntax
        let missing_proj = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/projects/999999/devices/upload-from-bus")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"pa":"1.2.10"}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(missing_proj.status(), StatusCode::NOT_FOUND);

        let bad_pa = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/projects/{project_id}/devices/upload-from-bus"
                    ))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"pa":"not-a-pa"}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(bad_pa.status(), StatusCode::BAD_REQUEST);

        // 7. DCA .etsapp import, device matching, binary data & session creation
        let manifest_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<Knxapp AppId="M0083-ATEST" Icon="images\knxapp.png" AddInAssembly="TestDca.dll">
  <Configuration Is64BitCompatible="true" />
  <DisplayNames><DisplayName LanguageId="en-US" Name="Test Switch DCA" /></DisplayNames>
  <DeviceConfiguration><ApplicationProgram Id="M-0083_A-SW1-1-0000" /></DeviceConfiguration>
</Knxapp>"#;
        let mut zbuf = std::io::Cursor::new(Vec::new());
        {
            let mut z = ZipWriter::new(&mut zbuf);
            let opts = SimpleFileOptions::default();
            z.start_file("AddInManifest.xml", opts).expect("manifest");
            z.write_all(manifest_xml).expect("write manifest");
            z.start_file("Images/knxapp.png", opts).expect("icon");
            z.write_all(b"\x89PNG\r\n\x1a\n").expect("write icon");
            z.finish().expect("finish zip");
        }
        let dca_bytes = zbuf.into_inner();
        let boundary = "----wkxboundary123";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.etsapp\"\r\nContent-Type: application/zip\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&dca_bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let dca_import = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dca/import")
                    .header(
                        header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .body(Body::from(body))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(dca_import.status(), StatusCode::CREATED);

        let dca_list = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/dca")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(dca_list.status(), StatusCode::OK);
        let dca_list_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(dca_list.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(dca_list_json.as_array().expect("arr").len(), 1);

        let put_bin = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/v1/devices/{dev_id}/binary-data/DaliCfg"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"DaliCfg","data_base64":"AQIDBA=="}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(put_bin.status(), StatusCode::NO_CONTENT);

        let dev_dca = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/devices/{dev_id}/dca"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(dev_dca.status(), StatusCode::OK);
        let dev_dca_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(dev_dca.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(
            dev_dca_json["binary_data"].as_array().expect("bins").len(),
            1
        );

        let sess_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/devices/{dev_id}/dca/session"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"app_id":"M0083-ATEST"}"#))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(sess_resp.status(), StatusCode::CREATED);

        // 8. Export project as .knxproj and verify round-trip parse
        let export_resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/projects/{project_id}/export/knxproj"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(export_resp.status(), StatusCode::OK);
        assert_eq!(
            export_resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/zip")
        );
        let export_disp = export_resp
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(export_disp.contains(".knxproj"), "disp={export_disp}");
        let export_bytes = axum::body::to_bytes(export_resp.into_body(), usize::MAX)
            .await
            .expect("export bytes");
        let parsed = wkx_catalog::parse_knxproj(std::io::Cursor::new(export_bytes), None)
            .expect("exported archive should parse as valid knxproj");
        assert_eq!(parsed.name, "M5 Project");
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(parsed.devices[0].individual_address.to_string(), "1.1.10");
        assert_eq!(parsed.group_addresses.len(), 1);
        assert_eq!(parsed.group_addresses[0].address.to_string(), "1/0/1");
        assert_eq!(parsed.devices[0].com_object_links.len(), 1);
    }

    #[tokio::test]
    async fn catalog_applications_and_device_app_version_switch() {
        let state = test_state().await;

        let make_app = |id: &str, name: &str, ver: u32| wkx_catalog::ApplicationProgramRecord {
            id: id.to_string(),
            manufacturer_id: "M-00FA".to_string(),
            name: name.to_string(),
            application_number: Some(42),
            application_version: Some(ver),
            program_type: None,
            mask_version: wkx_knx::MaskVersion::new(0x07B0),
            load_procedure_style: None,
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: Vec::new(),
            parameter_types: Vec::new(),
            parameters: Vec::new(),
            parameter_refs: Vec::new(),
            com_objects: Vec::new(),
            com_object_refs: Vec::new(),
            raw_dynamic_xml: None,
            raw_load_procedures_xml: None,
        };

        let archive = wkx_catalog::KnxProdArchive {
            master_data: None,
            hardware: Vec::new(),
            products: vec![wkx_catalog::ProductRecord {
                id: "M-00FA_H-1_P-1".to_string(),
                hardware_id: "M-00FA_H-1".to_string(),
                manufacturer_id: "M-00FA".to_string(),
                text: "Demo Switch".to_string(),
                order_number: "DS-1".to_string(),
                default_language: None,
                application_program_id: Some("M-00FA_A-002A-10-0001".to_string()),
            }],
            applications: vec![
                make_app("M-00FA_A-002A-10-0001", "Demo App v1.0", 16),
                make_app("M-00FA_A-002A-20-0002", "Demo App v2.0", 32),
            ],
        };
        state.db.save_knxprod(&archive).await.expect("save catalog");

        let proj = state
            .db
            .create_project("App Switch Proj")
            .await
            .expect("create proj");
        let line = state
            .db
            .ensure_area_and_line(proj.id, 1, 1)
            .await
            .expect("line");
        let dev = state
            .db
            .create_device(
                proj.id,
                &wkx_db::CreateDeviceInput {
                    line_id: line.id,
                    individual_address: wkx_knx::IndividualAddress::new(1, 1, 9).expect("pa"),
                    name: "Switch".to_string(),
                    description: None,
                    product_ref_id: Some("M-00FA_H-1_P-1".to_string()),
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("create dev");

        let app = build_router(state);

        let apps_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(
                        "/api/v1/catalog/applications?manufacturer_id=M-00FA&application_number=42",
                    )
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(apps_resp.status(), StatusCode::OK);
        let apps_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(apps_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(apps_json.as_array().expect("arr").len(), 2);
        assert_eq!(apps_json[0]["id"], "M-00FA_A-002A-20-0002");

        let patch_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(format!("/api/v1/devices/{}", dev.id))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"application_program_id":"M-00FA_A-002A-20-0002"}"#,
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(patch_resp.status(), StatusCode::OK);

        let schema_resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/devices/{}/schema", dev.id))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(schema_resp.status(), StatusCode::OK);
        let schema_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(schema_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(schema_json["application_id"], "M-00FA_A-002A-20-0002");
        assert_eq!(schema_json["application_name"], "Demo App v2.0");
    }

    #[tokio::test]
    async fn chunked_catalog_upload_imports_knxprod() {
        use std::io::Write;
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let state = test_state().await;
        let app = build_router(state);

        let hw_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-00FA">
      <Hardware>
        <Hardware Id="M-00FA_H-9" Name="Chunked HW">
          <Products>
            <Product Id="M-00FA_H-9_P-CHK" Text="Chunked Prod" OrderNumber="CHK-1" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="M-00FA_H-9_HP-1">
              <ApplicationProgramRef RefId="M-00FA_A-0900-10-0001" />
            </Hardware2Program>
          </Hardware2Programs>
        </Hardware>
      </Hardware>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;
        let app_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData><Manufacturer RefId="M-00FA"><ApplicationPrograms>
    <ApplicationProgram Id="M-00FA_A-0900-10-0001" ApplicationNumber="2304" ApplicationVersion="16" MaskVersion="MV-07B0" Name="Chunked App" />
  </ApplicationPrograms></Manufacturer></ManufacturerData>
</KNX>"#;

        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opt = SimpleFileOptions::default();
            zip.start_file("M-00FA/Hardware.xml", opt).expect("hw");
            zip.write_all(hw_xml).expect("write hw");
            zip.start_file("M-00FA/M-00FA_A-0900-10-0001.xml", opt)
                .expect("app");
            zip.write_all(app_xml).expect("write app");
            zip.finish().expect("finish");
        }
        let zip_bytes = cursor.into_inner();
        let mid = zip_bytes.len() / 2;

        let init_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/catalog/import/init")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(init_resp.status(), StatusCode::OK);
        let init_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(init_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        let upload_id = init_json["upload_id"].as_str().expect("upload_id");

        for chunk in [&zip_bytes[..mid], &zip_bytes[mid..]] {
            let chunk_resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/api/v1/catalog/import/chunk/{upload_id}"))
                        .header(header::CONTENT_TYPE, "application/octet-stream")
                        .body(Body::from(chunk.to_vec()))
                        .expect("req"),
                )
                .await
                .expect("resp");
            assert_eq!(chunk_resp.status(), StatusCode::OK);
        }

        let finish_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/catalog/import/finish/{upload_id}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(finish_resp.status(), StatusCode::OK);
        let finish_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(finish_resp.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(finish_json["products_imported"], 1);
        assert_eq!(finish_json["applications_imported"], 1);
    }
}
