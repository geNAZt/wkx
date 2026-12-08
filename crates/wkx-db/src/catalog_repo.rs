use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::{Row, Sqlite, Transaction};
use wkx_catalog::{
    ApplicationProgramRecord, KnxProdArchive, KnxProjArchive, MasterData, ProductRecord,
};

use crate::{Database, DbError};

/// Summary returned after importing a `.knxprod` archive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnxProdImportSummary {
    pub manufacturers_imported: usize,
    pub mask_versions_imported: usize,
    pub datapoint_types_imported: usize,
    pub products_imported: usize,
    pub applications_imported: usize,
    pub dca_or_plugin_warnings: Vec<String>,
}

/// Summary returned after importing a `.knxproj` archive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnxProjImportSummary {
    pub project_id: i64,
    pub knx_project_id: String,
    pub name: String,
    pub areas_imported: usize,
    pub lines_imported: usize,
    pub devices_imported: usize,
    pub group_addresses_imported: usize,
    pub catalog_products_imported: usize,
    pub catalog_applications_imported: usize,
}

/// Product catalog row joined with its primary application metadata.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogProductRow {
    pub id: String,
    pub hardware_id: String,
    pub manufacturer_id: String,
    pub order_number: String,
    pub text: String,
    pub default_language: Option<String>,
    pub application_program_id: Option<String>,
    pub application_name: Option<String>,
    pub mask_version: Option<String>,
    pub has_dca_or_plugin: bool,
    pub dca_plugin_reason: Option<String>,
}

/// Summary metadata for an installed catalog application (without `definition_json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogApplicationSummary {
    pub id: String,
    pub manufacturer_id: String,
    pub name: String,
    pub mask_version: String,
    pub application_number: Option<i64>,
    pub application_version: Option<i64>,
    pub is_secure_enabled: bool,
    pub has_dca_or_plugin: bool,
    pub dca_plugin_reason: Option<String>,
}

/// Incremental unit emitted by a streaming `.knxprod` parser into [`Database::save_knxprod_stream`].
#[derive(Debug)]
pub enum CatalogStreamItem {
    Master(MasterData),
    Products(Vec<ProductRecord>),
    Application(Box<ApplicationProgramRecord>),
    Commit,
}

/// Master manufacturer row.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MasterManufacturerRow {
    pub id: String,
    pub knx_manufacturer_id: u16,
    pub name: String,
}

/// Master datapoint type row.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MasterDatapointTypeRow {
    pub id: String,
    pub main_number: u16,
    pub sub_number: Option<u16>,
    pub name: String,
    pub text: String,
    pub size_in_bit: Option<u32>,
}

/// Project summary row with aggregate counts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectSummary {
    pub id: i64,
    pub knx_project_id: Option<String>,
    pub name: String,
    pub created_at: String,
    pub device_count: i64,
    pub group_address_count: i64,
}

impl Database {
    /// Persists parsed `knx_master.xml` metadata.
    pub async fn save_master_data(
        &self,
        master: &MasterData,
    ) -> Result<(usize, usize, usize), DbError> {
        let mut tx = self.pool().begin().await?;
        let counts = save_master_data_tx(&mut tx, master).await?;
        tx.commit().await?;
        Ok(counts)
    }

    /// Persists a parsed `.knxprod` archive in a single transaction.
    pub async fn save_knxprod(
        &self,
        archive: &KnxProdArchive,
    ) -> Result<KnxProdImportSummary, DbError> {
        let mut tx = self.pool().begin().await?;

        let (mfr_count, mv_count, dpt_count) = match &archive.master_data {
            Some(master) => save_master_data_tx(&mut tx, master).await?,
            None => (0, 0, 0),
        };

        let warnings =
            save_catalog_items_tx(&mut tx, &archive.products, &archive.applications).await?;
        tx.commit().await?;

        Ok(KnxProdImportSummary {
            manufacturers_imported: mfr_count,
            mask_versions_imported: mv_count,
            datapoint_types_imported: dpt_count,
            products_imported: archive.products.len(),
            applications_imported: archive.applications.len(),
            dca_or_plugin_warnings: warnings,
        })
    }

    /// Persists a stream of parsed `.knxprod` items inside a single SQLite transaction.
    pub async fn save_knxprod_stream(
        &self,
        mut rx: tokio::sync::mpsc::Receiver<CatalogStreamItem>,
    ) -> Result<KnxProdImportSummary, DbError> {
        let mut tx = self.pool().begin().await?;
        let mut mfr_count = 0usize;
        let mut mv_count = 0usize;
        let mut dpt_count = 0usize;
        let mut products_count = 0usize;
        let mut applications_count = 0usize;
        let mut warnings = Vec::new();
        let mut committed = false;

        while let Some(item) = rx.recv().await {
            match item {
                CatalogStreamItem::Master(master) => {
                    let (m, mv, d) = save_master_data_tx(&mut tx, &master).await?;
                    mfr_count += m;
                    mv_count += mv;
                    dpt_count += d;
                }
                CatalogStreamItem::Products(products) => {
                    products_count += products.len();
                    let w = save_catalog_items_tx(&mut tx, &products, &[]).await?;
                    warnings.extend(w);
                }
                CatalogStreamItem::Application(app) => {
                    applications_count += 1;
                    let w = save_catalog_items_tx(&mut tx, &[], std::slice::from_ref(app.as_ref()))
                        .await?;
                    warnings.extend(w);
                }
                CatalogStreamItem::Commit => {
                    tx.commit().await?;
                    committed = true;
                    break;
                }
            }
        }

        if !committed {
            return Err(DbError::StreamAborted);
        }

        Ok(KnxProdImportSummary {
            manufacturers_imported: mfr_count,
            mask_versions_imported: mv_count,
            datapoint_types_imported: dpt_count,
            products_imported: products_count,
            applications_imported: applications_count,
            dca_or_plugin_warnings: warnings,
        })
    }

    /// Persists only master data, catalog products, and catalog applications from a `.knxproj`,
    /// leaving existing projects, devices, parameters, and group links untouched.
    pub async fn save_knxproj_catalog_only(
        &self,
        project: &KnxProjArchive,
    ) -> Result<KnxProdImportSummary, DbError> {
        let mut tx = self.pool().begin().await?;

        let (mfr_count, mv_count, dpt_count) = match &project.master_data {
            Some(master) => save_master_data_tx(&mut tx, master).await?,
            None => (0, 0, 0),
        };

        let warnings = save_catalog_items_tx(
            &mut tx,
            &project.catalog_products,
            &project.catalog_applications,
        )
        .await?;
        tx.commit().await?;

        Ok(KnxProdImportSummary {
            manufacturers_imported: mfr_count,
            mask_versions_imported: mv_count,
            datapoint_types_imported: dpt_count,
            products_imported: project.catalog_products.len(),
            applications_imported: project.catalog_applications.len(),
            dca_or_plugin_warnings: warnings,
        })
    }

    /// Persists a parsed `.knxproj` archive in a single transaction.
    pub async fn save_knxproj(
        &self,
        project: &KnxProjArchive,
    ) -> Result<KnxProjImportSummary, DbError> {
        let mut tx = self.pool().begin().await?;

        if let Some(master) = &project.master_data {
            save_master_data_tx(&mut tx, master).await?;
        }
        save_catalog_items_tx(
            &mut tx,
            &project.catalog_products,
            &project.catalog_applications,
        )
        .await?;

        let knx_pid = if project.project_id.trim().is_empty() {
            None
        } else {
            Some(project.project_id.as_str())
        };

        let existing_id: Option<(i64,)> = if let Some(pid) = knx_pid {
            sqlx::query_as("SELECT id FROM projects WHERE knx_project_id = ?")
                .bind(pid)
                .fetch_optional(&mut *tx)
                .await?
        } else {
            None
        };

        let db_project_id = if let Some((id,)) = existing_id {
            sqlx::query("UPDATE projects SET name = ? WHERE id = ?")
                .bind(&project.name)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            // Cleanly replace existing topology and group addresses (cascades to lines/devices/links)
            sqlx::query("DELETE FROM topology_areas WHERE project_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM group_addresses WHERE project_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            id
        } else {
            let res = sqlx::query("INSERT INTO projects (name, knx_project_id) VALUES (?, ?)")
                .bind(&project.name)
                .bind(knx_pid)
                .execute(&mut *tx)
                .await?;
            res.last_insert_rowid()
        };

        for area in &project.areas {
            let scoped_id = format!("{db_project_id}:{}", area.id);
            sqlx::query(
                "INSERT INTO topology_areas (id, project_id, knx_id, address, name) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&scoped_id)
            .bind(db_project_id)
            .bind(&area.id)
            .bind(i64::from(area.address))
            .bind(&area.name)
            .execute(&mut *tx)
            .await?;
        }

        for line in &project.lines {
            let scoped_id = format!("{db_project_id}:{}", line.id);
            let scoped_area_id = format!("{db_project_id}:{}", line.area_id);
            sqlx::query(
                "INSERT INTO topology_lines (id, project_id, area_id, knx_id, address, name, medium_type_ref_id)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&scoped_id)
            .bind(db_project_id)
            .bind(&scoped_area_id)
            .bind(&line.id)
            .bind(i64::from(line.address))
            .bind(&line.name)
            .bind(&line.medium_type_ref_id)
            .execute(&mut *tx)
            .await?;
        }

        let mut ga_id_lookup: HashMap<String, String> =
            HashMap::with_capacity(project.group_addresses.len() * 2);
        for ga in &project.group_addresses {
            let scoped_id = format!("{db_project_id}:{}", ga.id);
            ga_id_lookup.insert(ga.id.clone(), scoped_id.clone());
            if let Some((_, short_id)) = ga.id.rsplit_once('_') {
                ga_id_lookup
                    .entry(short_id.to_string())
                    .or_insert_with(|| scoped_id.clone());
            }
            sqlx::query(
                "INSERT INTO group_addresses (id, project_id, knx_id, address, name, datapoint_type, description)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&scoped_id)
            .bind(db_project_id)
            .bind(&ga.id)
            .bind(ga.address.to_string())
            .bind(&ga.name)
            .bind(&ga.datapoint_type)
            .bind(&ga.description)
            .execute(&mut *tx)
            .await?;
        }

        for dev in &project.devices {
            let scoped_dev_id = format!("{db_project_id}:{}", dev.id);
            let scoped_line_id = format!("{db_project_id}:{}", dev.line_id);
            sqlx::query(
                "INSERT INTO devices (
                    id, project_id, line_id, knx_id, individual_address, name, description,
                    product_ref_id, hardware2program_ref_id, serial_number,
                    application_program_loaded, communication_part_loaded, parameters_loaded
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&scoped_dev_id)
            .bind(db_project_id)
            .bind(&scoped_line_id)
            .bind(&dev.id)
            .bind(dev.individual_address.to_string())
            .bind(&dev.name)
            .bind(&dev.description)
            .bind(&dev.product_ref_id)
            .bind(&dev.hardware2program_ref_id)
            .bind(&dev.serial_number)
            .bind(i64::from(dev.application_program_loaded))
            .bind(i64::from(dev.communication_part_loaded))
            .bind(i64::from(dev.parameters_loaded))
            .execute(&mut *tx)
            .await?;

            for pv in &dev.parameter_values {
                sqlx::query(
                    "INSERT INTO device_parameters (device_id, param_ref_id, value)
                     VALUES (?, ?, ?)
                     ON CONFLICT(device_id, param_ref_id) DO UPDATE SET value = excluded.value",
                )
                .bind(&scoped_dev_id)
                .bind(&pv.param_ref_id)
                .bind(&pv.value)
                .execute(&mut *tx)
                .await?;
            }

            for link in &dev.com_object_links {
                let Some(scoped_ga_id) = ga_id_lookup.get(&link.group_address_ref_id) else {
                    tracing::warn!(
                        device_id = %dev.id,
                        group_address_ref_id = %link.group_address_ref_id,
                        "skipping ComObject link referencing unknown GroupAddress"
                    );
                    continue;
                };
                sqlx::query(
                    "INSERT INTO com_object_links (device_id, com_object_ref_id, group_address_id, is_sending)
                     VALUES (?, ?, ?, ?)
                     ON CONFLICT(device_id, com_object_ref_id, group_address_id) DO UPDATE SET is_sending = excluded.is_sending",
                )
                .bind(&scoped_dev_id)
                .bind(&link.com_object_ref_id)
                .bind(scoped_ga_id)
                .bind(i64::from(link.is_sending))
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;

        Ok(KnxProjImportSummary {
            project_id: db_project_id,
            knx_project_id: project.project_id.clone(),
            name: project.name.clone(),
            areas_imported: project.areas.len(),
            lines_imported: project.lines.len(),
            devices_imported: project.devices.len(),
            group_addresses_imported: project.group_addresses.len(),
            catalog_products_imported: project.catalog_products.len(),
            catalog_applications_imported: project.catalog_applications.len(),
        })
    }

    /// Lists imported catalog products joined with application metadata.
    pub async fn list_catalog_products(&self) -> Result<Vec<CatalogProductRow>, DbError> {
        let rows = sqlx::query(
            "SELECT
                p.id,
                p.hardware_id,
                p.manufacturer_id,
                p.order_number,
                p.text,
                p.default_language,
                p.application_program_id,
                a.name AS application_name,
                a.mask_version,
                a.has_dca_or_plugin,
                a.dca_plugin_reason
             FROM catalog_products p
             LEFT JOIN catalog_applications a ON a.id = p.application_program_id
             ORDER BY p.manufacturer_id, p.order_number, p.id",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_catalog_product_row).collect()
    }

    /// Lists installed catalog applications, optionally filtered by manufacturer and application number.
    pub async fn list_catalog_applications(
        &self,
        manufacturer_id: Option<&str>,
        application_number: Option<i64>,
    ) -> Result<Vec<CatalogApplicationSummary>, DbError> {
        let mfr = manufacturer_id.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(
            "SELECT
                id,
                manufacturer_id,
                name,
                mask_version,
                application_number,
                application_version,
                is_secure_enabled,
                has_dca_or_plugin,
                dca_plugin_reason
             FROM catalog_applications
             WHERE (? IS NULL OR UPPER(manufacturer_id) = UPPER(?))
               AND (? IS NULL OR application_number = ?)
             ORDER BY manufacturer_id, application_number, application_version DESC, id",
        )
        .bind(mfr)
        .bind(mfr)
        .bind(application_number)
        .bind(application_number)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|row| {
                let is_sec: i64 = row.try_get("is_secure_enabled")?;
                let has_dca: i64 = row.try_get("has_dca_or_plugin")?;
                Ok(CatalogApplicationSummary {
                    id: row.try_get("id")?,
                    manufacturer_id: row.try_get("manufacturer_id")?,
                    name: row.try_get("name")?,
                    mask_version: row.try_get("mask_version")?,
                    application_number: row.try_get("application_number")?,
                    application_version: row.try_get("application_version")?,
                    is_secure_enabled: is_sec != 0,
                    has_dca_or_plugin: has_dca != 0,
                    dca_plugin_reason: row.try_get("dca_plugin_reason")?,
                })
            })
            .collect()
    }

    /// Finds the best matching catalog product for live device properties read over KNX.
    ///
    /// Tries an exact `(mask_version, manufacturer_id, application_number, application_version)`
    /// match first, then relaxes `application_version` if no exact revision is installed.
    pub async fn find_catalog_product_by_device_info(
        &self,
        manufacturer_id: Option<&str>,
        application_number: Option<u16>,
        application_version: Option<u8>,
        mask_version: &str,
    ) -> Result<Option<CatalogProductRow>, DbError> {
        let Some(app_num) = application_number else {
            return Ok(None);
        };
        let mfr = manufacturer_id.map(str::trim).filter(|s| !s.is_empty());

        if let Some(app_ver) = application_version
            && let Some(found) = self
                .query_matching_catalog_product(mfr, app_num, Some(app_ver), mask_version)
                .await?
        {
            return Ok(Some(found));
        }

        self.query_matching_catalog_product(mfr, app_num, None, mask_version)
            .await
    }

    async fn query_matching_catalog_product(
        &self,
        manufacturer_id: Option<&str>,
        application_number: u16,
        application_version: Option<u8>,
        mask_version: &str,
    ) -> Result<Option<CatalogProductRow>, DbError> {
        let row = sqlx::query(
            "SELECT
                p.id, p.hardware_id, p.manufacturer_id, p.order_number, p.text,
                p.default_language, p.application_program_id,
                a.name AS application_name, a.mask_version,
                a.has_dca_or_plugin, a.dca_plugin_reason
             FROM catalog_products p
             INNER JOIN catalog_applications a ON a.id = p.application_program_id
             WHERE UPPER(a.mask_version) = UPPER(?)
               AND (? IS NULL OR UPPER(a.manufacturer_id) = UPPER(?))
               AND a.application_number = ?
               AND (? IS NULL OR a.application_version = ?)
             ORDER BY a.application_version DESC, p.order_number ASC, p.id ASC
             LIMIT 1",
        )
        .bind(mask_version)
        .bind(manufacturer_id)
        .bind(manufacturer_id)
        .bind(i64::from(application_number))
        .bind(application_version.map(i64::from))
        .bind(application_version.map(i64::from))
        .fetch_optional(self.pool())
        .await?;

        row.map(map_catalog_product_row).transpose()
    }

    /// Fetches a full deserialized `ApplicationProgramRecord` from `catalog_applications`.
    pub async fn get_catalog_application(
        &self,
        app_id: &str,
    ) -> Result<Option<ApplicationProgramRecord>, DbError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT definition_json FROM catalog_applications WHERE id = ?")
                .bind(app_id)
                .fetch_optional(self.pool())
                .await?;

        match row {
            Some((json,)) => {
                let parsed = serde_json::from_str(&json)?;
                Ok(Some(parsed))
            }
            None => Ok(None),
        }
    }

    /// Lists imported KNX projects with device and group address counts.
    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, DbError> {
        let rows: Vec<(i64, Option<String>, String, String, i64, i64)> = sqlx::query_as(
            "SELECT
                p.id,
                p.knx_project_id,
                p.name,
                p.created_at,
                (SELECT COUNT(*) FROM devices d WHERE d.project_id = p.id),
                (SELECT COUNT(*) FROM group_addresses g WHERE g.project_id = p.id)
             FROM projects p
             ORDER BY p.id DESC",
        )
        .fetch_all(self.pool())
        .await?;

        Ok(rows
            .into_iter()
            .map(
                |(id, knx_project_id, name, created_at, device_count, group_address_count)| {
                    ProjectSummary {
                        id,
                        knx_project_id,
                        name,
                        created_at,
                        device_count,
                        group_address_count,
                    }
                },
            )
            .collect())
    }

    /// Lists master manufacturer records.
    pub async fn list_master_manufacturers(&self) -> Result<Vec<MasterManufacturerRow>, DbError> {
        let rows = sqlx::query(
            "SELECT id, knx_manufacturer_id, name
             FROM master_manufacturers
             ORDER BY id",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|r| {
                let id: String = r.try_get("id")?;
                let knx_id: i64 = r.try_get("knx_manufacturer_id")?;
                let name: String = r.try_get("name")?;
                Ok(MasterManufacturerRow {
                    id,
                    knx_manufacturer_id: u16::try_from(knx_id).unwrap_or(250),
                    name,
                })
            })
            .collect()
    }

    /// Lists master datapoint type records.
    pub async fn list_master_datapoint_types(
        &self,
    ) -> Result<Vec<MasterDatapointTypeRow>, DbError> {
        let rows = sqlx::query(
            "SELECT id, main_number, sub_number, name, text, size_in_bit
             FROM master_datapoint_types
             ORDER BY main_number, sub_number",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|r| {
                let id: String = r.try_get("id")?;
                let main: i64 = r.try_get("main_number")?;
                let sub: Option<i64> = r.try_get("sub_number")?;
                let name: String = r.try_get("name")?;
                let text: String = r.try_get("text")?;
                let bits: Option<i64> = r.try_get("size_in_bit")?;
                Ok(MasterDatapointTypeRow {
                    id,
                    main_number: u16::try_from(main).unwrap_or(0),
                    sub_number: sub.and_then(|s| u16::try_from(s).ok()),
                    name,
                    text,
                    size_in_bit: bits.and_then(|b| u32::try_from(b).ok()),
                })
            })
            .collect()
    }
}

async fn save_master_data_tx(
    tx: &mut Transaction<'_, Sqlite>,
    master: &MasterData,
) -> Result<(usize, usize, usize), DbError> {
    for mfr in &master.manufacturers {
        sqlx::query(
            "INSERT INTO master_manufacturers (id, knx_manufacturer_id, name)
             VALUES (?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 knx_manufacturer_id = excluded.knx_manufacturer_id,
                 name = excluded.name",
        )
        .bind(&mfr.id)
        .bind(i64::from(mfr.knx_manufacturer_id))
        .bind(&mfr.name)
        .execute(&mut **tx)
        .await?;
    }

    for mv in &master.mask_versions {
        sqlx::query(
            "INSERT INTO master_mask_versions (id, mask_version, name, management_model, medium_type_ref_id)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 mask_version = excluded.mask_version,
                 name = excluded.name,
                 management_model = excluded.management_model,
                 medium_type_ref_id = excluded.medium_type_ref_id",
        )
        .bind(&mv.id)
        .bind(mv.mask_version.to_string())
        .bind(&mv.name)
        .bind(&mv.management_model)
        .bind(&mv.medium_type_ref_id)
        .execute(&mut **tx)
        .await?;
    }

    let mut dpt_count = 0usize;
    for dpt in &master.datapoint_types {
        dpt_count += 1;
        sqlx::query(
            "INSERT INTO master_datapoint_types (id, main_number, sub_number, dpt_id, name, text, size_in_bit)
             VALUES (?, ?, NULL, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 main_number = excluded.main_number,
                 dpt_id = excluded.dpt_id,
                 name = excluded.name,
                 text = excluded.text,
                 size_in_bit = excluded.size_in_bit",
        )
        .bind(&dpt.id)
        .bind(i64::from(dpt.number))
        .bind(dpt.number.to_string())
        .bind(&dpt.name)
        .bind(&dpt.text)
        .bind(dpt.size_in_bit.map(i64::from))
        .execute(&mut **tx)
        .await?;

        for sub in &dpt.subtypes {
            dpt_count += 1;
            sqlx::query(
                "INSERT INTO master_datapoint_types (id, main_number, sub_number, dpt_id, name, text, size_in_bit)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                     main_number = excluded.main_number,
                     sub_number = excluded.sub_number,
                     dpt_id = excluded.dpt_id,
                     name = excluded.name,
                     text = excluded.text,
                     size_in_bit = excluded.size_in_bit",
            )
            .bind(&sub.id)
            .bind(i64::from(dpt.number))
            .bind(i64::from(sub.number))
            .bind(sub.dpt_id.map(|d| d.to_string()))
            .bind(&sub.name)
            .bind(&sub.text)
            .bind(dpt.size_in_bit.map(i64::from))
            .execute(&mut **tx)
            .await?;
        }
    }

    Ok((
        master.manufacturers.len(),
        master.mask_versions.len(),
        dpt_count,
    ))
}

async fn save_catalog_items_tx(
    tx: &mut Transaction<'_, Sqlite>,
    products: &[ProductRecord],
    applications: &[ApplicationProgramRecord],
) -> Result<Vec<String>, DbError> {
    let mut warnings = Vec::new();
    for app in applications {
        if app.has_dca_or_plugin {
            warnings.push(format!(
                "{} ({}): {}",
                app.id,
                app.name,
                app.dca_plugin_reason
                    .as_deref()
                    .unwrap_or("requires DCA or ETS plugin")
            ));
        }

        let definition_json = serde_json::to_string(app)?;
        sqlx::query(
            "INSERT INTO catalog_applications (
                id, manufacturer_id, name, mask_version, application_number, application_version,
                load_procedure_style, is_secure_enabled, has_dca_or_plugin, dca_plugin_reason,
                definition_json, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
                manufacturer_id = excluded.manufacturer_id,
                name = excluded.name,
                mask_version = excluded.mask_version,
                application_number = excluded.application_number,
                application_version = excluded.application_version,
                load_procedure_style = excluded.load_procedure_style,
                is_secure_enabled = excluded.is_secure_enabled,
                has_dca_or_plugin = excluded.has_dca_or_plugin,
                dca_plugin_reason = excluded.dca_plugin_reason,
                definition_json = excluded.definition_json,
                updated_at = datetime('now')",
        )
        .bind(&app.id)
        .bind(&app.manufacturer_id)
        .bind(&app.name)
        .bind(app.mask_version.to_string())
        .bind(app.application_number.map(i64::from))
        .bind(app.application_version.map(i64::from))
        .bind(&app.load_procedure_style)
        .bind(i64::from(app.is_secure_enabled))
        .bind(i64::from(app.has_dca_or_plugin))
        .bind(&app.dca_plugin_reason)
        .bind(&definition_json)
        .execute(&mut **tx)
        .await?;
    }

    for prod in products {
        sqlx::query(
            "INSERT INTO catalog_products (
                id, hardware_id, manufacturer_id, order_number, text, default_language,
                application_program_id, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
                hardware_id = excluded.hardware_id,
                manufacturer_id = excluded.manufacturer_id,
                order_number = excluded.order_number,
                text = excluded.text,
                default_language = excluded.default_language,
                application_program_id = excluded.application_program_id,
                updated_at = datetime('now')",
        )
        .bind(&prod.id)
        .bind(&prod.hardware_id)
        .bind(&prod.manufacturer_id)
        .bind(&prod.order_number)
        .bind(&prod.text)
        .bind(&prod.default_language)
        .bind(&prod.application_program_id)
        .execute(&mut **tx)
        .await?;
    }

    Ok(warnings)
}

fn map_catalog_product_row(row: sqlx::sqlite::SqliteRow) -> Result<CatalogProductRow, DbError> {
    let has_dca: Option<i64> = row.try_get("has_dca_or_plugin")?;
    Ok(CatalogProductRow {
        id: row.try_get("id")?,
        hardware_id: row.try_get("hardware_id")?,
        manufacturer_id: row.try_get("manufacturer_id")?,
        order_number: row.try_get("order_number")?,
        text: row.try_get("text")?,
        default_language: row.try_get("default_language")?,
        application_program_id: row.try_get("application_program_id")?,
        application_name: row.try_get("application_name")?,
        mask_version: row.try_get("mask_version")?,
        has_dca_or_plugin: has_dca.unwrap_or(0) != 0,
        dca_plugin_reason: row.try_get("dca_plugin_reason")?,
    })
}
