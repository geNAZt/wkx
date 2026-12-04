use serde::{Deserialize, Serialize};
use sqlx::Row;
use wkx_catalog::{EtsAppManifest, matches_application_program};

use crate::{Database, DbError};

/// Metadata record for an installed `.etsapp` Device Configuration App.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DcaAppRecord {
    pub app_id: String,
    pub name: String,
    pub assembly_name: String,
    pub is_64bit_compatible: bool,
    pub target_application_ids: Vec<String>,
    pub bound_assemblies: Vec<String>,
    pub has_icon: bool,
    pub archive_size: usize,
    pub created_at: String,
}

/// Summary of a named binary configuration blob attached to a device (`device_binary_data`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceBinaryDataSummary {
    pub name: String,
    pub size: usize,
    pub updated_at: String,
}

impl Database {
    /// Saves or updates an `.etsapp` archive and its parsed manifest metadata.
    pub async fn save_dca_app(
        &self,
        manifest: &EtsAppManifest,
        archive_bytes: &[u8],
    ) -> Result<DcaAppRecord, DbError> {
        let targets_json = serde_json::to_string(&manifest.target_application_ids)?;
        let bound_json = serde_json::to_string(&manifest.bound_assemblies)?;

        sqlx::query(
            "INSERT INTO dca_apps (
                app_id, name, assembly_name, is_64bit_compatible,
                target_application_ids_json, bound_assemblies_json,
                icon_png, archive_bytes
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(app_id) DO UPDATE SET
                name = excluded.name,
                assembly_name = excluded.assembly_name,
                is_64bit_compatible = excluded.is_64bit_compatible,
                target_application_ids_json = excluded.target_application_ids_json,
                bound_assemblies_json = excluded.bound_assemblies_json,
                icon_png = excluded.icon_png,
                archive_bytes = excluded.archive_bytes",
        )
        .bind(&manifest.app_id)
        .bind(&manifest.name)
        .bind(&manifest.assembly_name)
        .bind(i64::from(manifest.is_64bit_compatible))
        .bind(&targets_json)
        .bind(&bound_json)
        .bind(&manifest.icon_bytes)
        .bind(archive_bytes)
        .execute(self.pool())
        .await?;

        self.get_dca_app(&manifest.app_id).await?.ok_or_else(|| {
            DbError::NotFound(format!(
                "dca app '{}' missing after insert",
                manifest.app_id
            ))
        })
    }

    /// Lists all installed `.etsapp` DCAs ordered by display name and app ID.
    pub async fn list_dca_apps(&self) -> Result<Vec<DcaAppRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT
                app_id, name, assembly_name, is_64bit_compatible,
                target_application_ids_json, bound_assemblies_json,
                (icon_png IS NOT NULL AND LENGTH(icon_png) > 0) AS has_icon,
                LENGTH(archive_bytes) AS archive_size,
                created_at
             FROM dca_apps
             ORDER BY name ASC, app_id ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_dca_app_row).collect()
    }

    /// Fetches metadata for a single installed `.etsapp` DCA by `app_id`.
    pub async fn get_dca_app(&self, app_id: &str) -> Result<Option<DcaAppRecord>, DbError> {
        let row = sqlx::query(
            "SELECT
                app_id, name, assembly_name, is_64bit_compatible,
                target_application_ids_json, bound_assemblies_json,
                (icon_png IS NOT NULL AND LENGTH(icon_png) > 0) AS has_icon,
                LENGTH(archive_bytes) AS archive_size,
                created_at
             FROM dca_apps
             WHERE app_id = ?",
        )
        .bind(app_id)
        .fetch_optional(self.pool())
        .await?;

        row.map(map_dca_app_row).transpose()
    }

    /// Fetches the raw icon PNG bytes for an installed `.etsapp` DCA.
    pub async fn get_dca_app_icon(&self, app_id: &str) -> Result<Option<Vec<u8>>, DbError> {
        let row: Option<(Option<Vec<u8>>,)> =
            sqlx::query_as("SELECT icon_png FROM dca_apps WHERE app_id = ?")
                .bind(app_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.and_then(|(bytes,)| bytes.filter(|b| !b.is_empty())))
    }

    /// Fetches the raw `.etsapp` ZIP archive bytes for `app_id`.
    pub async fn get_dca_app_archive(&self, app_id: &str) -> Result<Option<Vec<u8>>, DbError> {
        let row: Option<(Vec<u8>,)> =
            sqlx::query_as("SELECT archive_bytes FROM dca_apps WHERE app_id = ?")
                .bind(app_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.map(|(bytes,)| bytes))
    }

    /// Deletes an installed `.etsapp` DCA by `app_id`. Returns `true` if a row was removed.
    pub async fn delete_dca_app(&self, app_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM dca_apps WHERE app_id = ?")
            .bind(app_id)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Returns all installed `.etsapp` DCAs matching `application_program_id` (supporting `-0000` wildcards).
    pub async fn find_matching_dca_apps(
        &self,
        application_program_id: &str,
    ) -> Result<Vec<DcaAppRecord>, DbError> {
        let all = self.list_dca_apps().await?;
        Ok(all
            .into_iter()
            .filter(|app| {
                app.target_application_ids
                    .iter()
                    .any(|pat| matches_application_program(pat, application_program_id))
            })
            .collect())
    }

    /// Lists all named binary data blobs stored on `device_id`.
    pub async fn list_device_binary_data(
        &self,
        device_id: &str,
    ) -> Result<Vec<DeviceBinaryDataSummary>, DbError> {
        let rows = sqlx::query(
            "SELECT name, LENGTH(data) AS data_size, updated_at
             FROM device_binary_data
             WHERE device_id = ?
             ORDER BY name ASC",
        )
        .bind(device_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|r| {
                let sz: i64 = r.try_get("data_size")?;
                Ok(DeviceBinaryDataSummary {
                    name: r.try_get("name")?,
                    size: usize::try_from(sz).unwrap_or(0),
                    updated_at: r.try_get("updated_at")?,
                })
            })
            .collect()
    }

    /// Reads raw bytes for a named binary data blob attached to `device_id`.
    pub async fn get_device_binary_data(
        &self,
        device_id: &str,
        name: &str,
    ) -> Result<Option<Vec<u8>>, DbError> {
        let row: Option<(Vec<u8>,)> =
            sqlx::query_as("SELECT data FROM device_binary_data WHERE device_id = ? AND name = ?")
                .bind(device_id)
                .bind(name)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.map(|(d,)| d))
    }

    /// Stores or replaces a named binary data blob attached to `device_id`.
    pub async fn put_device_binary_data(
        &self,
        device_id: &str,
        name: &str,
        data: &[u8],
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO device_binary_data (device_id, name, data, updated_at)
             VALUES (?, ?, ?, datetime('now'))
             ON CONFLICT(device_id, name) DO UPDATE SET
                 data = excluded.data,
                 updated_at = datetime('now')",
        )
        .bind(device_id)
        .bind(name)
        .bind(data)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Deletes a named binary data blob from `device_id`. Returns `true` if removed.
    pub async fn delete_device_binary_data(
        &self,
        device_id: &str,
        name: &str,
    ) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM device_binary_data WHERE device_id = ? AND name = ?")
            .bind(device_id)
            .bind(name)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

fn map_dca_app_row(row: sqlx::sqlite::SqliteRow) -> Result<DcaAppRecord, DbError> {
    let is_64bit: i64 = row.try_get("is_64bit_compatible")?;
    let has_icon: i64 = row.try_get("has_icon")?;
    let archive_size: i64 = row.try_get("archive_size")?;
    let targets_json: String = row.try_get("target_application_ids_json")?;
    let bound_json: String = row.try_get("bound_assemblies_json")?;

    Ok(DcaAppRecord {
        app_id: row.try_get("app_id")?,
        name: row.try_get("name")?,
        assembly_name: row.try_get("assembly_name")?,
        is_64bit_compatible: is_64bit != 0,
        target_application_ids: serde_json::from_str(&targets_json)?,
        bound_assemblies: serde_json::from_str(&bound_json)?,
        has_icon: has_icon != 0,
        archive_size: usize::try_from(archive_size).unwrap_or(0),
        created_at: row.try_get("created_at")?,
    })
}
