pub mod catalog_repo;
pub mod dca_repo;
pub mod project_repo;

use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;

pub use catalog_repo::{
    CatalogApplicationSummary, CatalogProductRow, CatalogStreamItem, KnxProdImportSummary,
    KnxProjImportSummary, MasterDatapointTypeRow, MasterManufacturerRow, ProjectSummary,
};
pub use dca_repo::{DcaAppRecord, DeviceBinaryDataSummary};
pub use project_repo::{
    CommissioningJobRecord, CreateDeviceInput, DeviceLinkRecord, DeviceRecord, FloorPlanImage,
    FloorPlanPinRecord, FloorPlanRecord, GroupAddressLinkUsage, GroupAddressRecord,
    MergeProjectsSummary, ProjectTopology, TopologyAreaRecord, TopologyLineRecord,
    UpdateDeviceInput,
};
use sqlx::SqlitePool;
use sqlx::error::BoxDynError;
use sqlx::migrate::{Migration, MigrationSource, MigrationType, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use thiserror::Error;

#[derive(Debug)]
struct EmbeddedMigrations;

impl MigrationSource<'static> for EmbeddedMigrations {
    fn resolve(
        self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Migration>, BoxDynError>> + Send + 'static>> {
        Box::pin(async {
            Ok(vec![
                Migration::new(
                    1,
                    Cow::Borrowed("init"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!("../migrations/0001_init.sql")),
                    false,
                ),
                Migration::new(
                    2,
                    Cow::Borrowed("catalog_and_projects"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!("../migrations/0002_catalog_and_projects.sql")),
                    false,
                ),
                Migration::new(
                    3,
                    Cow::Borrowed("jobs_and_snapshots"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!("../migrations/0003_jobs_and_snapshots.sql")),
                    false,
                ),
                Migration::new(
                    4,
                    Cow::Borrowed("com_object_flag_overrides"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!(
                        "../migrations/0004_com_object_flag_overrides.sql"
                    )),
                    false,
                ),
                Migration::new(
                    5,
                    Cow::Borrowed("floor_plans"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!("../migrations/0005_floor_plans.sql")),
                    false,
                ),
                Migration::new(
                    6,
                    Cow::Borrowed("dca_apps"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!("../migrations/0006_dca_apps.sql")),
                    false,
                ),
                Migration::new(
                    7,
                    Cow::Borrowed("device_application_override"),
                    MigrationType::Simple,
                    Cow::Borrowed(include_str!(
                        "../migrations/0007_device_application_override.sql"
                    )),
                    false,
                ),
            ])
        })
    }
}

/// Errors returned by the SQLite persistence layer.
#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("database migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("record not found: {0}")]
    NotFound(String),

    #[error("catalog import stream aborted before commit")]
    StreamAborted,
}

/// Embedded SQLite database pool with automatic forward-only migrations.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Connects to SQLite, enables WAL + foreign keys, and runs embedded migrations.
    pub async fn connect(database_url: &str) -> Result<Self, DbError> {
        let options = SqliteConnectOptions::from_str(database_url)?
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal);

        let max_conns = if database_url.contains(":memory:") {
            1
        } else {
            5
        };

        let pool = SqlitePoolOptions::new()
            .max_connections(max_conns)
            .connect_with(options)
            .await?;

        let migrator = Migrator::new(EmbeddedMigrations).await?;
        migrator.run(&pool).await?;
        tracing::info!(url = %database_url, "SQLite database initialized and migrated");

        Ok(Self { pool })
    }

    /// Returns a reference to the underlying `SqlitePool`.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Executes a lightweight connectivity check against SQLite.
    pub async fn ping(&self) -> Result<(), DbError> {
        let row: (i64,) = sqlx::query_as("SELECT 1").fetch_one(&self.pool).await?;
        if row.0 != 1 {
            return Err(DbError::Sqlx(sqlx::Error::Protocol(
                "unexpected SELECT 1 result".to_string(),
            )));
        }
        Ok(())
    }

    /// Fetches a setting value by key.
    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM app_settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// Inserts or updates a setting value by key.
    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?, ?, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET
                 value = excluded.value,
                 updated_at = datetime('now')",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_db_migrates_and_crud_works() {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect in-memory sqlite");

        db.ping().await.expect("ping sqlite");

        let fk_enabled: (i64,) = sqlx::query_as("PRAGMA foreign_keys;")
            .fetch_one(db.pool())
            .await
            .expect("query PRAGMA foreign_keys");
        assert_eq!(fk_enabled.0, 1);

        assert_eq!(
            db.get_setting("knx.gateway")
                .await
                .expect("get missing setting"),
            None
        );

        db.set_setting("knx.gateway", "192.168.1.10:3671")
            .await
            .expect("set setting");
        assert_eq!(
            db.get_setting("knx.gateway")
                .await
                .expect("get saved setting")
                .as_deref(),
            Some("192.168.1.10:3671")
        );

        db.set_setting("knx.gateway", "192.168.1.11:3671")
            .await
            .expect("update setting");
        assert_eq!(
            db.get_setting("knx.gateway")
                .await
                .expect("get updated setting")
                .as_deref(),
            Some("192.168.1.11:3671")
        );
    }

    #[tokio::test]
    async fn catalog_and_project_persistence_works() {
        use std::io::{Cursor, Write};
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect sqlite");

        let hw_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <Hardware>
        <Hardware Id="H-1" Name="Test Switch" HasIndividualAddress="true" HasApplicationProgram="true">
          <Products>
            <Product Id="P-1" Text="Test Switch 4x" OrderNumber="AKK-0416" DefaultLanguage="en-US" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="HP-1" MediumTypes="MT-0">
              <ApplicationProgramRef RefId="A-1" />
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
        <ApplicationProgram Id="A-1" Name="Switch App" MaskVersion="MV-07B0" ApplicationNumber="1" ApplicationVersion="1" />
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            zip.start_file("M-0083/Hardware.xml", opts).expect("hw");
            zip.write_all(hw_xml).expect("write hw");
            zip.start_file("M-0083/M-0083_A-1.xml", opts).expect("app");
            zip.write_all(app_xml).expect("write app");
            zip.finish().expect("finish");
        }
        let knxprod = wkx_catalog::parse_knxprod(Cursor::new(buf.into_inner())).expect("parse");
        let prod_summary = db.save_knxprod(&knxprod).await.expect("save knxprod");
        assert_eq!(prod_summary.products_imported, 1);
        assert_eq!(prod_summary.applications_imported, 1);

        let products = db.list_catalog_products().await.expect("list products");
        assert_eq!(products.len(), 1);
        assert_eq!(products[0].order_number, "AKK-0416");
        assert_eq!(products[0].mask_version.as_deref(), Some("07B0"));

        let loaded_app = db
            .get_catalog_application("A-1")
            .await
            .expect("get app")
            .expect("app exists");
        assert_eq!(loaded_app.name, "Switch App");

        let proj_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <Project Id="P-100"><ProjectInformation Name="Test House" /></Project>
</KNX>"#;
        let zero_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <Project Id="P-100">
    <Installations>
      <Installation>
        <Topology>
          <Area Id="A-1" Address="1" Name="Area 1">
            <Line Id="L-1" Address="1" Name="Line 1">
              <DeviceInstance Id="D-1" Address="5" Name="Actor 1" ProductRefId="P-1" Hardware2ProgramRefId="HP-1">
                <ComObjectInstanceRefs>
                  <ComObjectInstanceRef RefId="O-1" Links="GA-1" />
                </ComObjectInstanceRefs>
              </DeviceInstance>
            </Line>
          </Area>
        </Topology>
        <GroupAddresses>
          <GroupRanges>
            <GroupRange Id="GR-1" Name="Lights">
              <GroupAddress Id="GA-1" Address="2049" Name="Living Room" DatapointType="DPST-1-1" />
            </GroupRange>
          </GroupRanges>
        </GroupAddresses>
      </Installation>
    </Installations>
  </Project>
</KNX>"#;
        let mut pbuf = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut pbuf);
            let opts = SimpleFileOptions::default();
            zip.start_file("P-100/project.xml", opts).expect("px");
            zip.write_all(proj_xml).expect("write px");
            zip.start_file("P-100/0.xml", opts).expect("0x");
            zip.write_all(zero_xml).expect("write 0x");
            zip.finish().expect("finish");
        }
        let knxproj =
            wkx_catalog::parse_knxproj(Cursor::new(pbuf.into_inner()), None).expect("parse proj");
        let proj_summary = db.save_knxproj(&knxproj).await.expect("save proj");
        assert_eq!(proj_summary.devices_imported, 1);
        assert_eq!(proj_summary.group_addresses_imported, 1);

        let projects = db.list_projects().await.expect("list projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Test House");
        assert_eq!(projects[0].device_count, 1);
        assert_eq!(projects[0].group_address_count, 1);
    }

    #[tokio::test]
    async fn project_device_ga_and_job_crud_works() {
        use wkx_knx::{GroupAddress, IndividualAddress};

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect sqlite");

        let proj = db.create_project("My Home").await.expect("create project");
        let topo = db
            .get_project_topology(proj.id)
            .await
            .expect("get topology")
            .expect("topology exists");
        assert_eq!(topo.areas.len(), 1);
        assert_eq!(topo.lines.len(), 1);

        let dev = db
            .create_device(
                proj.id,
                &CreateDeviceInput {
                    line_id: topo.lines[0].id.clone(),
                    individual_address: IndividualAddress::new(1, 1, 10).expect("PA"),
                    name: "Switch Actor".to_string(),
                    description: None,
                    product_ref_id: None,
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("create device");

        let ga = db
            .create_group_address(
                proj.id,
                GroupAddress::new_3level(1, 0, 1).expect("GA"),
                "Kitchen Light",
                Some("DPST-1-1"),
                None,
            )
            .await
            .expect("create GA");

        db.set_com_object_link(&dev.id, "O-1_R-1", &ga.id, true)
            .await
            .expect("link");
        let ga2 = db
            .create_group_address(
                proj.id,
                GroupAddress::new_3level(1, 0, 2).expect("GA2"),
                "Kitchen Status",
                Some("DPST-1-1"),
                None,
            )
            .await
            .expect("create GA2");
        // Marking GA2 as sending automatically demotes GA1 on the same ComObject.
        db.set_com_object_link(&dev.id, "O-1_R-1", &ga2.id, true)
            .await
            .expect("link2");

        let links = db.list_device_links(&dev.id).await.expect("list links");
        assert_eq!(links.len(), 2);
        assert_eq!(links.iter().filter(|l| l.is_sending).count(), 1);
        assert!(
            links
                .iter()
                .find(|l| l.group_address == "1/0/2")
                .expect("ga2 link")
                .is_sending
        );

        let ov = wkx_compiler::ComObjectFlagOverride {
            transmit: Some(true),
            write: Some(false),
            ..Default::default()
        };
        db.set_device_com_object_flags(&dev.id, "O-1_R-1", &ov)
            .await
            .expect("set flag overrides");
        let loaded_flags = db
            .get_device_com_object_flags(&dev.id)
            .await
            .expect("get flag overrides");
        assert_eq!(loaded_flags.get("O-1_R-1"), Some(&ov));
        assert!(
            db.delete_device_com_object_flags(&dev.id, "O-1_R-1")
                .await
                .expect("delete flag overrides")
        );

        let fp = db
            .create_floor_plan(
                proj.id,
                "Ground Floor",
                "image/png",
                b"\x89PNG\r\n\x1a\n",
                Some(1200),
                Some(800),
            )
            .await
            .expect("create floor plan");
        assert_eq!(fp.name, "Ground Floor");
        let fps = db
            .list_floor_plans(proj.id)
            .await
            .expect("list floor plans");
        assert_eq!(fps.len(), 1);
        let img = db
            .get_floor_plan_image(&fp.id)
            .await
            .expect("get floor image")
            .expect("image exists");
        assert_eq!(img.mime_type, "image/png");

        let pin = db
            .upsert_floor_plan_pin(
                &fp.id,
                &dev.id,
                0.25,
                0.75,
                Some("Kitchen"),
                Some("#22c55e"),
            )
            .await
            .expect("upsert pin");
        assert_eq!(pin.label.as_deref(), Some("Kitchen"));
        let pins = db.list_floor_plan_pins(&fp.id).await.expect("list pins");
        assert_eq!(pins.len(), 1);
        assert!(
            db.delete_floor_plan_pin(&fp.id, &dev.id)
                .await
                .expect("del pin")
        );
        assert!(db.delete_floor_plan(&fp.id).await.expect("del floor plan"));

        let job = db
            .create_job(&dev.id, "full", "Queued")
            .await
            .expect("create job");
        assert_eq!(job.status, "queued");
        let updated = db
            .update_job(job.id, "completed", 3, 3, "Done", None)
            .await
            .expect("update job")
            .expect("job exists");
        assert_eq!(updated.status, "completed");
        assert_eq!(updated.progress_step, 3);
    }

    #[tokio::test]
    async fn merge_projects_deduplicates_topology_gas_and_devices() {
        use wkx_knx::{GroupAddress, IndividualAddress};

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect sqlite");

        let p1 = db.create_project("Room A").await.expect("p1");
        let p2 = db.create_project("Room B").await.expect("p2");
        let t1 = db
            .get_project_topology(p1.id)
            .await
            .expect("t1")
            .expect("topo1");
        let t2 = db
            .get_project_topology(p2.id)
            .await
            .expect("t2")
            .expect("topo2");

        let shared_d1 = db
            .create_device(
                p1.id,
                &CreateDeviceInput {
                    line_id: t1.lines[0].id.clone(),
                    individual_address: IndividualAddress::new(1, 1, 10).expect("PA10"),
                    name: "Shared Actuator".to_string(),
                    description: None,
                    product_ref_id: None,
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("d1");
        let shared_d2 = db
            .create_device(
                p2.id,
                &CreateDeviceInput {
                    line_id: t2.lines[0].id.clone(),
                    individual_address: IndividualAddress::new(1, 1, 10).expect("PA10"),
                    name: "Shared Actuator Dup".to_string(),
                    description: None,
                    product_ref_id: None,
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("d2");
        let d_b = db
            .create_device(
                p2.id,
                &CreateDeviceInput {
                    line_id: t2.lines[0].id.clone(),
                    individual_address: IndividualAddress::new(1, 1, 11).expect("PA11"),
                    name: "Sensor B".to_string(),
                    description: None,
                    product_ref_id: None,
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("d_b");

        let ga1 = db
            .create_group_address(
                p1.id,
                GroupAddress::new_3level(1, 0, 1).expect("ga"),
                "Light A",
                Some("DPST-1-1"),
                None,
            )
            .await
            .expect("ga1");
        let ga2 = db
            .create_group_address(
                p2.id,
                GroupAddress::new_3level(1, 0, 1).expect("ga"),
                "Light B",
                None,
                None,
            )
            .await
            .expect("ga2");

        db.set_com_object_link(&shared_d1.id, "O-1_R-1", &ga1.id, true)
            .await
            .expect("l1");
        db.set_com_object_link(&shared_d2.id, "O-2_R-2", &ga2.id, true)
            .await
            .expect("l2");
        db.set_com_object_link(&d_b.id, "O-1_R-1", &ga2.id, true)
            .await
            .expect("l3");

        let fp = db
            .create_floor_plan(p2.id, "Floor 1", "image/png", b"png", Some(100), Some(100))
            .await
            .expect("fp");
        db.upsert_floor_plan_pin(&fp.id, &d_b.id, 0.3, 0.4, Some("B"), None)
            .await
            .expect("pin");

        let summary = db
            .merge_projects("Whole House", &[p1.id, p2.id], false)
            .await
            .expect("merge");
        assert_eq!(summary.project.name, "Whole House");
        assert_eq!(summary.areas_merged, 1);
        assert_eq!(summary.lines_merged, 1);
        assert_eq!(summary.devices_merged, 2);
        assert_eq!(summary.devices_deduplicated, 1);
        assert_eq!(summary.group_addresses_merged, 1);
        assert_eq!(summary.group_addresses_deduplicated, 1);
        assert_eq!(summary.links_merged, 3);
        assert_eq!(summary.floor_plans_merged, 1);

        let merged_fps = db
            .list_floor_plans(summary.project.id)
            .await
            .expect("merged fps");
        assert_eq!(merged_fps.len(), 1);
        let merged_pins = db
            .list_floor_plan_pins(&merged_fps[0].id)
            .await
            .expect("merged pins");
        assert_eq!(merged_pins.len(), 1);
    }

    #[tokio::test]
    async fn ensure_area_line_serial_and_catalog_match_work() {
        use std::io::{Cursor, Write};
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect sqlite");

        let hw_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <Hardware>
        <Hardware Id="H-1" Name="Presence Sensor" HasIndividualAddress="true" HasApplicationProgram="true">
          <Products>
            <Product Id="P-108" Text="SCN-BWM55.02" OrderNumber="SCN-BWM55.02" DefaultLanguage="en-US" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="HP-108" MediumTypes="MT-0">
              <ApplicationProgramRef RefId="A-108-2" />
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
        <ApplicationProgram Id="A-108-2" Name="Presence v2" MaskVersion="MV-0705" ApplicationNumber="108" ApplicationVersion="2" />
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            zip.start_file("M-0083/Hardware.xml", opts).expect("hw");
            zip.write_all(hw_xml).expect("write hw");
            zip.start_file("M-0083/M-0083_A-108-2.xml", opts)
                .expect("app");
            zip.write_all(app_xml).expect("write app");
            zip.finish().expect("finish");
        }
        let knxprod = wkx_catalog::parse_knxprod(Cursor::new(buf.into_inner())).expect("parse");
        db.save_knxprod(&knxprod).await.expect("save knxprod");

        // Exact version match
        let exact = db
            .find_catalog_product_by_device_info(Some("M-0083"), Some(108), Some(2), "0705")
            .await
            .expect("query exact")
            .expect("matched exact");
        assert_eq!(exact.id, "P-108");

        // Fallback when live device reports a different application version
        let fallback = db
            .find_catalog_product_by_device_info(Some("M-0083"), Some(108), Some(67), "0705")
            .await
            .expect("query fallback")
            .expect("matched fallback");
        assert_eq!(fallback.id, "P-108");

        // Wrong application number -> None
        let miss = db
            .find_catalog_product_by_device_info(Some("M-0083"), Some(999), Some(2), "0705")
            .await
            .expect("query miss");
        assert!(miss.is_none());

        // Ensure missing area 2 / line 3 is created once and reused idempotently
        let proj = db.create_project("Test Bus Upload").await.expect("project");
        let l1 = db
            .ensure_area_and_line(proj.id, 2, 3)
            .await
            .expect("ensure line first");
        let l2 = db
            .ensure_area_and_line(proj.id, 2, 3)
            .await
            .expect("ensure line second");
        assert_eq!(l1.id, l2.id);
        assert_eq!(l1.address, 3);

        let dev = db
            .create_device(
                proj.id,
                &CreateDeviceInput {
                    line_id: l1.id,
                    individual_address: wkx_knx::IndividualAddress::new(2, 3, 10).expect("pa"),
                    name: exact.text,
                    description: None,
                    product_ref_id: Some(exact.id),
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("create dev");
        db.set_device_serial_number(&dev.id, "008312345678")
            .await
            .expect("set serial");
        let reloaded = db
            .get_device(&dev.id)
            .await
            .expect("get dev")
            .expect("dev exists");
        assert_eq!(reloaded.serial_number.as_deref(), Some("008312345678"));
    }

    #[tokio::test]
    async fn dca_apps_and_device_binary_data_crud_work() {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("connect sqlite");

        let manifest = wkx_catalog::EtsAppManifest {
            app_id: "M0083-A0158".to_string(),
            name: "SCN-DA641(2).04".to_string(),
            assembly_name: "MDT-DaliDcaPlus.dll".to_string(),
            is_64bit_compatible: true,
            icon_path: Some("images/knxapp.png".to_string()),
            icon_bytes: Some(b"\x89PNG".to_vec()),
            target_application_ids: vec!["M-0083_A-0155-40-0000".to_string()],
            bound_assemblies: vec!["Knx.Falcon".to_string()],
        };

        let archive_bytes = b"PK\x03\x04FAKE";
        let saved = db
            .save_dca_app(&manifest, archive_bytes)
            .await
            .expect("save dca app");
        assert_eq!(saved.app_id, "M0083-A0158");
        assert!(saved.has_icon);
        assert_eq!(saved.archive_size, archive_bytes.len());

        let list = db.list_dca_apps().await.expect("list dca apps");
        assert_eq!(list.len(), 1);

        let matched = db
            .find_matching_dca_apps("M-0083_A-0155-40-4D9F-O00EF")
            .await
            .expect("match dca");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].app_id, "M0083-A0158");

        let icon = db
            .get_dca_app_icon("M0083-A0158")
            .await
            .expect("get icon")
            .expect("icon bytes");
        assert_eq!(icon, b"\x89PNG");
        let archive = db
            .get_dca_app_archive("M0083-A0158")
            .await
            .expect("get archive")
            .expect("archive bytes");
        assert_eq!(archive, b"PK\x03\x04FAKE");

        let proj = db.create_project("DALI Proj").await.expect("project");
        let line = db
            .ensure_area_and_line(proj.id, 1, 1)
            .await
            .expect("ensure line");
        let dev = db
            .create_device(
                proj.id,
                &CreateDeviceInput {
                    line_id: line.id,
                    individual_address: wkx_knx::IndividualAddress::new(1, 1, 5).expect("pa"),
                    name: "DALI GW".to_string(),
                    description: None,
                    product_ref_id: None,
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("create dev");

        db.put_device_binary_data(&dev.id, "DaliConfig", b"\x01\x02\x03\x04")
            .await
            .expect("put binary data");
        let bins = db
            .list_device_binary_data(&dev.id)
            .await
            .expect("list binary data");
        assert_eq!(bins.len(), 1);
        assert_eq!(bins[0].name, "DaliConfig");
        assert_eq!(bins[0].size, 4);
        assert_eq!(
            db.get_device_binary_data(&dev.id, "DaliConfig")
                .await
                .expect("get binary data")
                .as_deref(),
            Some(&[1u8, 2, 3, 4][..])
        );
        assert!(
            db.delete_device_binary_data(&dev.id, "DaliConfig")
                .await
                .expect("delete binary data")
        );
        assert!(db.delete_dca_app("M0083-A0158").await.expect("delete dca"));
    }

    #[tokio::test]
    async fn streaming_catalog_and_application_version_switch_work() {
        let db = Database::connect("sqlite::memory:").await.expect("connect");

        let make_app = |id: &str, name: &str, ver: u32| wkx_catalog::ApplicationProgramRecord {
            id: id.to_string(),
            manufacturer_id: "M-0083".to_string(),
            name: name.to_string(),
            application_number: Some(10),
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

        let prod = wkx_catalog::ProductRecord {
            id: "M-0083_H-1_P-SW".to_string(),
            hardware_id: "M-0083_H-1".to_string(),
            manufacturer_id: "M-0083".to_string(),
            text: "Switch".to_string(),
            order_number: "SW-1".to_string(),
            default_language: None,
            application_program_id: Some("M-0083_A-000A-10-0001".to_string()),
        };

        let (tx, rx) = tokio::sync::mpsc::channel(4);
        tx.send(CatalogStreamItem::Products(vec![prod]))
            .await
            .expect("send prods");
        tx.send(CatalogStreamItem::Application(Box::new(make_app(
            "M-0083_A-000A-10-0001",
            "Switch App v1",
            16,
        ))))
        .await
        .expect("send app1");
        tx.send(CatalogStreamItem::Application(Box::new(make_app(
            "M-0083_A-000A-20-0002",
            "Switch App v2",
            32,
        ))))
        .await
        .expect("send app2");
        tx.send(CatalogStreamItem::Commit).await.expect("commit");
        drop(tx);

        let summary = db.save_knxprod_stream(rx).await.expect("save stream");
        assert_eq!(summary.products_imported, 1);
        assert_eq!(summary.applications_imported, 2);

        let apps = db
            .list_catalog_applications(Some("M-0083"), Some(10))
            .await
            .expect("list apps");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].id, "M-0083_A-000A-20-0002");

        let proj = db.create_project("Version Test").await.expect("proj");
        let line = db.ensure_area_and_line(proj.id, 1, 1).await.expect("line");
        let dev = db
            .create_device(
                proj.id,
                &CreateDeviceInput {
                    line_id: line.id,
                    individual_address: wkx_knx::IndividualAddress::new(1, 1, 2).expect("pa"),
                    name: "Switch".to_string(),
                    description: None,
                    product_ref_id: Some("M-0083_H-1_P-SW".to_string()),
                    hardware2program_ref_id: None,
                },
            )
            .await
            .expect("create dev");
        assert_eq!(
            dev.application_program_id.as_deref(),
            Some("M-0083_A-000A-10-0001")
        );

        let schema = wkx_compiler::evaluate_dynamic(
            &make_app("M-0083_A-000A-10-0001", "Switch App v1", 16),
            &std::collections::HashMap::new(),
        )
        .expect("eval");
        let image = wkx_compiler::compile_memory_image(
            &make_app("M-0083_A-000A-10-0001", "Switch App v1", 16),
            &schema,
            &[],
            &std::collections::HashMap::new(),
        )
        .expect("compile");
        db.set_device_last_flashed_image(&dev.id, &image)
            .await
            .expect("mark commissioned");

        let switched = db
            .update_device(
                &dev.id,
                &UpdateDeviceInput {
                    application_program_id: Some("M-0083_A-000A-20-0002".to_string()),
                    ..Default::default()
                },
            )
            .await
            .expect("update")
            .expect("device exists");
        assert_eq!(
            switched.application_program_id.as_deref(),
            Some("M-0083_A-000A-20-0002")
        );
        assert!(!switched.application_program_loaded);
        assert!(!switched.parameters_loaded);
        assert_eq!(switched.last_flashed_image_hash, None);

        let missing = db
            .update_device(
                &dev.id,
                &UpdateDeviceInput {
                    application_program_id: Some("M-0083_A-DOES-NOT-EXIST".to_string()),
                    ..Default::default()
                },
            )
            .await
            .expect_err("unknown app should fail");
        assert!(matches!(missing, DbError::NotFound(_)));
    }
}
