use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::Row;
use wkx_catalog::ComObjectLinkRecord;
use wkx_compiler::{ComObjectFlagOverride, CompiledMemoryImage};
use wkx_knx::{GroupAddress, IndividualAddress};

use crate::{Database, DbError, ProjectSummary};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TopologyAreaRecord {
    pub id: String,
    pub project_id: i64,
    pub knx_id: String,
    pub address: u8,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TopologyLineRecord {
    pub id: String,
    pub project_id: i64,
    pub area_id: String,
    pub knx_id: String,
    pub address: u8,
    pub name: String,
    pub medium_type_ref_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceRecord {
    pub id: String,
    pub project_id: i64,
    pub line_id: String,
    pub knx_id: String,
    pub individual_address: String,
    pub name: String,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub hardware2program_ref_id: Option<String>,
    pub application_program_id: Option<String>,
    pub serial_number: Option<String>,
    pub application_program_loaded: bool,
    pub communication_part_loaded: bool,
    pub parameters_loaded: bool,
    pub last_flashed_image_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectTopology {
    pub project_id: i64,
    pub name: String,
    pub areas: Vec<TopologyAreaRecord>,
    pub lines: Vec<TopologyLineRecord>,
    pub devices: Vec<DeviceRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupAddressRecord {
    pub id: String,
    pub project_id: i64,
    pub knx_id: String,
    pub address: String,
    pub name: String,
    pub datapoint_type: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceLinkRecord {
    pub device_id: String,
    pub com_object_ref_id: String,
    pub group_address_id: String,
    pub group_address: String,
    pub group_address_name: String,
    pub is_sending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupAddressLinkUsage {
    pub device_id: String,
    pub individual_address: String,
    pub device_name: String,
    pub com_object_ref_id: String,
    pub is_sending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommissioningJobRecord {
    pub id: i64,
    pub device_id: String,
    pub mode: String,
    pub status: String,
    pub progress_step: i64,
    pub total_steps: i64,
    pub message: String,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FloorPlanRecord {
    pub id: String,
    pub project_id: i64,
    pub name: String,
    pub mime_type: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub sort_order: i64,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct FloorPlanImage {
    pub mime_type: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FloorPlanPinRecord {
    pub floor_plan_id: String,
    pub device_id: String,
    pub x_norm: f64,
    pub y_norm: f64,
    pub label: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MergeProjectsSummary {
    pub project: ProjectSummary,
    pub areas_merged: usize,
    pub lines_merged: usize,
    pub devices_merged: usize,
    pub devices_deduplicated: usize,
    pub group_addresses_merged: usize,
    pub group_addresses_deduplicated: usize,
    pub links_merged: usize,
    pub floor_plans_merged: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateDeviceInput {
    pub line_id: String,
    pub individual_address: IndividualAddress,
    pub name: String,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub hardware2program_ref_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateDeviceInput {
    pub individual_address: Option<IndividualAddress>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub application_program_id: Option<String>,
}

impl Database {
    /// Creates a new project with default Area 1 and Line 1.1.
    pub async fn create_project(&self, name: &str) -> Result<ProjectSummary, DbError> {
        let mut tx = self.pool().begin().await?;
        let res = sqlx::query("INSERT INTO projects (name) VALUES (?)")
            .bind(name)
            .execute(&mut *tx)
            .await?;
        let project_id = res.last_insert_rowid();

        let area_knx_id = "A-1";
        let area_id = format!("{project_id}:{area_knx_id}");
        sqlx::query(
            "INSERT INTO topology_areas (id, project_id, knx_id, address, name) VALUES (?, ?, ?, 1, 'Area 1')",
        )
        .bind(&area_id)
        .bind(project_id)
        .bind(area_knx_id)
        .execute(&mut *tx)
        .await?;

        let line_knx_id = "L-1";
        let line_id = format!("{project_id}:{line_knx_id}");
        sqlx::query(
            "INSERT INTO topology_lines (id, project_id, area_id, knx_id, address, name, medium_type_ref_id)
             VALUES (?, ?, ?, ?, 1, 'Main Line 1.1', 'MT-0')",
        )
        .bind(&line_id)
        .bind(project_id)
        .bind(&area_id)
        .bind(line_knx_id)
        .execute(&mut *tx)
        .await?;

        let created: (String,) = sqlx::query_as("SELECT created_at FROM projects WHERE id = ?")
            .bind(project_id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;

        Ok(ProjectSummary {
            id: project_id,
            knx_project_id: None,
            name: name.to_string(),
            created_at: created.0,
            device_count: 0,
            group_address_count: 0,
        })
    }

    /// Returns the full topology tree (areas, lines, devices) for a project.
    pub async fn get_project_topology(
        &self,
        project_id: i64,
    ) -> Result<Option<ProjectTopology>, DbError> {
        let proj: Option<(String,)> = sqlx::query_as("SELECT name FROM projects WHERE id = ?")
            .bind(project_id)
            .fetch_optional(self.pool())
            .await?;
        let Some((name,)) = proj else {
            return Ok(None);
        };

        let area_rows = sqlx::query(
            "SELECT id, project_id, knx_id, address, name
             FROM topology_areas WHERE project_id = ? ORDER BY address, id",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        let mut areas = Vec::with_capacity(area_rows.len());
        for r in area_rows {
            let addr: i64 = r.try_get("address")?;
            areas.push(TopologyAreaRecord {
                id: r.try_get("id")?,
                project_id: r.try_get("project_id")?,
                knx_id: r.try_get("knx_id")?,
                address: u8::try_from(addr).unwrap_or(0),
                name: r.try_get("name")?,
            });
        }

        let line_rows = sqlx::query(
            "SELECT id, project_id, area_id, knx_id, address, name, medium_type_ref_id
             FROM topology_lines WHERE project_id = ? ORDER BY address, id",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        let mut lines = Vec::with_capacity(line_rows.len());
        for r in line_rows {
            let addr: i64 = r.try_get("address")?;
            lines.push(TopologyLineRecord {
                id: r.try_get("id")?,
                project_id: r.try_get("project_id")?,
                area_id: r.try_get("area_id")?,
                knx_id: r.try_get("knx_id")?,
                address: u8::try_from(addr).unwrap_or(0),
                name: r.try_get("name")?,
                medium_type_ref_id: r.try_get("medium_type_ref_id")?,
            });
        }

        let devices = self.list_project_devices(project_id).await?;

        Ok(Some(ProjectTopology {
            project_id,
            name,
            areas,
            lines,
            devices,
        }))
    }

    /// Creates a topology area under `project_id`.
    pub async fn create_area(
        &self,
        project_id: i64,
        address: u8,
        name: &str,
    ) -> Result<TopologyAreaRecord, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_seq: (i64,) =
            sqlx::query_as("SELECT COALESCE(MAX(rowid), 0) + 1 FROM topology_areas")
                .fetch_one(&mut *tx)
                .await?;
        let knx_id = format!("A-{}", next_seq.0);
        let id = format!("{project_id}:{knx_id}");
        sqlx::query(
            "INSERT INTO topology_areas (id, project_id, knx_id, address, name) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(project_id)
        .bind(&knx_id)
        .bind(i64::from(address))
        .bind(name)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(TopologyAreaRecord {
            id,
            project_id,
            knx_id,
            address,
            name: name.to_string(),
        })
    }

    /// Creates a topology line under `project_id` and `area_id`.
    pub async fn create_line(
        &self,
        project_id: i64,
        area_id: &str,
        address: u8,
        name: &str,
        medium_type_ref_id: Option<&str>,
    ) -> Result<TopologyLineRecord, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_seq: (i64,) =
            sqlx::query_as("SELECT COALESCE(MAX(rowid), 0) + 1 FROM topology_lines")
                .fetch_one(&mut *tx)
                .await?;
        let knx_id = format!("L-{}", next_seq.0);
        let id = format!("{project_id}:{knx_id}");
        sqlx::query(
            "INSERT INTO topology_lines (id, project_id, area_id, knx_id, address, name, medium_type_ref_id)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(project_id)
        .bind(area_id)
        .bind(&knx_id)
        .bind(i64::from(address))
        .bind(name)
        .bind(medium_type_ref_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(TopologyLineRecord {
            id,
            project_id,
            area_id: area_id.to_string(),
            knx_id,
            address,
            name: name.to_string(),
            medium_type_ref_id: medium_type_ref_id.map(ToString::to_string),
        })
    }

    /// Ensures the topology area and line exist for `(area_addr, line_addr)` under `project_id`,
    /// creating any missing nodes with standard KNX naming (`Area {a}`, `Line {a}.{l}`).
    pub async fn ensure_area_and_line(
        &self,
        project_id: i64,
        area_addr: u8,
        line_addr: u8,
    ) -> Result<TopologyLineRecord, DbError> {
        let existing_area = sqlx::query(
            "SELECT id, project_id, knx_id, address, name
             FROM topology_areas
             WHERE project_id = ? AND address = ?
             ORDER BY id ASC
             LIMIT 1",
        )
        .bind(project_id)
        .bind(i64::from(area_addr))
        .fetch_optional(self.pool())
        .await?;

        let area = match existing_area {
            Some(row) => {
                let addr: i64 = row.try_get("address")?;
                TopologyAreaRecord {
                    id: row.try_get("id")?,
                    project_id: row.try_get("project_id")?,
                    knx_id: row.try_get("knx_id")?,
                    address: u8::try_from(addr).unwrap_or(area_addr),
                    name: row.try_get("name")?,
                }
            }
            None => {
                let name = format!("Area {area_addr}");
                self.create_area(project_id, area_addr, &name).await?
            }
        };

        let existing_line = sqlx::query(
            "SELECT id, project_id, area_id, knx_id, address, name, medium_type_ref_id
             FROM topology_lines
             WHERE project_id = ? AND area_id = ? AND address = ?
             ORDER BY id ASC
             LIMIT 1",
        )
        .bind(project_id)
        .bind(&area.id)
        .bind(i64::from(line_addr))
        .fetch_optional(self.pool())
        .await?;

        match existing_line {
            Some(row) => {
                let addr: i64 = row.try_get("address")?;
                Ok(TopologyLineRecord {
                    id: row.try_get("id")?,
                    project_id: row.try_get("project_id")?,
                    area_id: row.try_get("area_id")?,
                    knx_id: row.try_get("knx_id")?,
                    address: u8::try_from(addr).unwrap_or(line_addr),
                    name: row.try_get("name")?,
                    medium_type_ref_id: row.try_get("medium_type_ref_id")?,
                })
            }
            None => {
                let name = format!("Line {area_addr}.{line_addr}");
                self.create_line(project_id, &area.id, line_addr, &name, Some("MT-0"))
                    .await
            }
        }
    }

    /// Lists all devices in `project_id`.
    pub async fn list_project_devices(
        &self,
        project_id: i64,
    ) -> Result<Vec<DeviceRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT
                d.id, d.project_id, d.line_id, d.knx_id, d.individual_address, d.name,
                d.description, d.product_ref_id, d.hardware2program_ref_id,
                COALESCE(d.application_program_id, p.application_program_id) AS application_program_id,
                d.serial_number,
                d.application_program_loaded, d.communication_part_loaded, d.parameters_loaded,
                d.last_flashed_image_hash
             FROM devices d
             LEFT JOIN catalog_products p ON p.id = d.product_ref_id
             WHERE d.project_id = ?
             ORDER BY d.individual_address, d.id",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_device_row).collect()
    }

    /// Fetches a single device by ID.
    pub async fn get_device(&self, device_id: &str) -> Result<Option<DeviceRecord>, DbError> {
        let row = sqlx::query(
            "SELECT
                d.id, d.project_id, d.line_id, d.knx_id, d.individual_address, d.name,
                d.description, d.product_ref_id, d.hardware2program_ref_id,
                COALESCE(d.application_program_id, p.application_program_id) AS application_program_id,
                d.serial_number,
                d.application_program_loaded, d.communication_part_loaded, d.parameters_loaded,
                d.last_flashed_image_hash
             FROM devices d
             LEFT JOIN catalog_products p ON p.id = d.product_ref_id
             WHERE d.id = ?",
        )
        .bind(device_id)
        .fetch_optional(self.pool())
        .await?;

        row.map(map_device_row).transpose()
    }

    /// Creates a new device inside `project_id`.
    pub async fn create_device(
        &self,
        project_id: i64,
        input: &CreateDeviceInput,
    ) -> Result<DeviceRecord, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_seq: (i64,) = sqlx::query_as("SELECT COALESCE(MAX(rowid), 0) + 1 FROM devices")
            .fetch_one(&mut *tx)
            .await?;
        let knx_id = format!("DI-{}", next_seq.0);
        let id = format!("{project_id}:{knx_id}");
        let pa_str = input.individual_address.to_string();

        sqlx::query(
            "INSERT INTO devices (
                id, project_id, line_id, knx_id, individual_address, name, description,
                product_ref_id, hardware2program_ref_id
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(project_id)
        .bind(&input.line_id)
        .bind(&knx_id)
        .bind(&pa_str)
        .bind(&input.name)
        .bind(&input.description)
        .bind(&input.product_ref_id)
        .bind(&input.hardware2program_ref_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        self.get_device(&id)
            .await?
            .ok_or_else(|| DbError::NotFound(format!("device '{id}' missing after insert")))
    }

    /// Updates mutable device metadata and optional application program version override.
    pub async fn update_device(
        &self,
        device_id: &str,
        input: &UpdateDeviceInput,
    ) -> Result<Option<DeviceRecord>, DbError> {
        let Some(existing) = self.get_device(device_id).await? else {
            return Ok(None);
        };
        let existing_override: Option<String> =
            sqlx::query_scalar("SELECT application_program_id FROM devices WHERE id = ?")
                .bind(device_id)
                .fetch_optional(self.pool())
                .await?
                .flatten();

        let pa = input
            .individual_address
            .map(|a| a.to_string())
            .unwrap_or(existing.individual_address);
        let name = input.name.clone().unwrap_or(existing.name);
        let description = input.description.clone().or(existing.description);
        let product_changed = input
            .product_ref_id
            .as_deref()
            .is_some_and(|p| existing.product_ref_id.as_deref() != Some(p));
        let product_ref_id = input.product_ref_id.clone().or(existing.product_ref_id);

        let (app_override, app_changed) = if let Some(ref app_id) = input.application_program_id {
            let exists: Option<String> =
                sqlx::query_scalar("SELECT id FROM catalog_applications WHERE id = ?")
                    .bind(app_id)
                    .fetch_optional(self.pool())
                    .await?;
            if exists.is_none() {
                return Err(DbError::NotFound(format!(
                    "catalog application '{app_id}' not found"
                )));
            }
            let changed = existing.application_program_id.as_deref() != Some(app_id.as_str());
            (Some(app_id.clone()), changed)
        } else if product_changed {
            (None, true)
        } else {
            (existing_override, false)
        };

        if app_changed {
            sqlx::query(
                "UPDATE devices
                 SET individual_address = ?, name = ?, description = ?, product_ref_id = ?,
                     application_program_id = ?, application_program_loaded = 0,
                     parameters_loaded = 0, last_flashed_image_hash = NULL
                 WHERE id = ?",
            )
            .bind(&pa)
            .bind(&name)
            .bind(&description)
            .bind(&product_ref_id)
            .bind(&app_override)
            .bind(device_id)
            .execute(self.pool())
            .await?;
        } else {
            sqlx::query(
                "UPDATE devices
                 SET individual_address = ?, name = ?, description = ?, product_ref_id = ?,
                     application_program_id = ?
                 WHERE id = ?",
            )
            .bind(&pa)
            .bind(&name)
            .bind(&description)
            .bind(&product_ref_id)
            .bind(&app_override)
            .bind(device_id)
            .execute(self.pool())
            .await?;
        }

        self.get_device(device_id).await
    }

    /// Updates a device's serial number read from the physical bus.
    pub async fn set_device_serial_number(
        &self,
        device_id: &str,
        serial_number: &str,
    ) -> Result<(), DbError> {
        sqlx::query("UPDATE devices SET serial_number = ? WHERE id = ?")
            .bind(serial_number)
            .bind(device_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Deletes a device by ID. Returns `true` if a row was deleted.
    pub async fn delete_device(&self, device_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM devices WHERE id = ?")
            .bind(device_id)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Returns stored parameter overrides for `device_id`.
    pub async fn get_device_parameters(
        &self,
        device_id: &str,
    ) -> Result<HashMap<String, String>, DbError> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT param_ref_id, value FROM device_parameters WHERE device_id = ?")
                .bind(device_id)
                .fetch_all(self.pool())
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Upserts parameter overrides for `device_id` transactionally.
    pub async fn upsert_device_parameters(
        &self,
        device_id: &str,
        params: &HashMap<String, String>,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        for (k, v) in params {
            sqlx::query(
                "INSERT INTO device_parameters (device_id, param_ref_id, value)
                 VALUES (?, ?, ?)
                 ON CONFLICT(device_id, param_ref_id) DO UPDATE SET value = excluded.value",
            )
            .bind(device_id)
            .bind(k)
            .bind(v)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces all stored parameters for `device_id` transactionally.
    pub async fn replace_device_parameters(
        &self,
        device_id: &str,
        values: &HashMap<String, String>,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM device_parameters WHERE device_id = ?")
            .bind(device_id)
            .execute(&mut *tx)
            .await?;
        for (k, v) in values {
            sqlx::query(
                "INSERT INTO device_parameters (device_id, param_ref_id, value) VALUES (?, ?, ?)",
            )
            .bind(device_id)
            .bind(k)
            .bind(v)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Loads the previously flashed `CompiledMemoryImage` snapshot for a device, if present.
    pub async fn get_device_last_flashed_image(
        &self,
        device_id: &str,
    ) -> Result<Option<CompiledMemoryImage>, DbError> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT last_flashed_image_json FROM devices WHERE id = ?")
                .bind(device_id)
                .fetch_optional(self.pool())
                .await?;
        match row.and_then(|r| r.0) {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Persists the last successfully flashed `CompiledMemoryImage` snapshot & hash.
    pub async fn set_device_last_flashed_image(
        &self,
        device_id: &str,
        image: &CompiledMemoryImage,
    ) -> Result<(), DbError> {
        let json = serde_json::to_string(image)?;
        sqlx::query(
            "UPDATE devices
             SET last_flashed_image_hash = ?,
                 last_flashed_image_json = ?,
                 application_program_loaded = 1,
                 communication_part_loaded = 1,
                 parameters_loaded = 1
             WHERE id = ?",
        )
        .bind(&image.overall_sha256)
        .bind(&json)
        .bind(device_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Lists all group addresses in `project_id`.
    pub async fn list_group_addresses(
        &self,
        project_id: i64,
    ) -> Result<Vec<GroupAddressRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, project_id, knx_id, address, name, datapoint_type, description
             FROM group_addresses WHERE project_id = ? ORDER BY address, id",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|r| {
                Ok(GroupAddressRecord {
                    id: r.try_get("id")?,
                    project_id: r.try_get("project_id")?,
                    knx_id: r.try_get("knx_id")?,
                    address: r.try_get("address")?,
                    name: r.try_get("name")?,
                    datapoint_type: r.try_get("datapoint_type")?,
                    description: r.try_get("description")?,
                })
            })
            .collect()
    }

    /// Creates a group address in `project_id`.
    pub async fn create_group_address(
        &self,
        project_id: i64,
        address: GroupAddress,
        name: &str,
        datapoint_type: Option<&str>,
        description: Option<&str>,
    ) -> Result<GroupAddressRecord, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_seq: (i64,) =
            sqlx::query_as("SELECT COALESCE(MAX(rowid), 0) + 1 FROM group_addresses")
                .fetch_one(&mut *tx)
                .await?;
        let knx_id = format!("GA-{}", next_seq.0);
        let id = format!("{project_id}:{knx_id}");
        let addr_str = address.to_string();

        sqlx::query(
            "INSERT INTO group_addresses (id, project_id, knx_id, address, name, datapoint_type, description)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(project_id)
        .bind(&knx_id)
        .bind(&addr_str)
        .bind(name)
        .bind(datapoint_type)
        .bind(description)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(GroupAddressRecord {
            id,
            project_id,
            knx_id,
            address: addr_str,
            name: name.to_string(),
            datapoint_type: datapoint_type.map(ToString::to_string),
            description: description.map(ToString::to_string),
        })
    }

    /// Updates a group address.
    pub async fn update_group_address(
        &self,
        id: &str,
        address: Option<GroupAddress>,
        name: Option<&str>,
        datapoint_type: Option<&str>,
        description: Option<&str>,
    ) -> Result<Option<GroupAddressRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, project_id, knx_id, address, name, datapoint_type, description
             FROM group_addresses WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        let Some(existing) = row else {
            return Ok(None);
        };
        let project_id: i64 = existing.try_get("project_id")?;
        let knx_id: String = existing.try_get("knx_id")?;
        let next_addr = address
            .map(|a| a.to_string())
            .unwrap_or(existing.try_get("address")?);
        let next_name = name
            .map(ToString::to_string)
            .unwrap_or(existing.try_get("name")?);
        let next_dpt = datapoint_type
            .map(ToString::to_string)
            .or(existing.try_get("datapoint_type")?);
        let next_desc = description
            .map(ToString::to_string)
            .or(existing.try_get("description")?);

        sqlx::query(
            "UPDATE group_addresses
             SET address = ?, name = ?, datapoint_type = ?, description = ?
             WHERE id = ?",
        )
        .bind(&next_addr)
        .bind(&next_name)
        .bind(&next_dpt)
        .bind(&next_desc)
        .bind(id)
        .execute(self.pool())
        .await?;

        Ok(Some(GroupAddressRecord {
            id: id.to_string(),
            project_id,
            knx_id,
            address: next_addr,
            name: next_name,
            datapoint_type: next_dpt,
            description: next_desc,
        }))
    }

    /// Deletes a group address by ID.
    pub async fn delete_group_address(&self, id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM group_addresses WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Lists ComObject <-> GroupAddress links for a device.
    pub async fn list_device_links(
        &self,
        device_id: &str,
    ) -> Result<Vec<DeviceLinkRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT
                l.device_id, l.com_object_ref_id, l.group_address_id,
                g.address AS group_address, g.name AS group_address_name, l.is_sending
             FROM com_object_links l
             JOIN group_addresses g ON g.id = l.group_address_id
             WHERE l.device_id = ?
             ORDER BY l.com_object_ref_id, g.address",
        )
        .bind(device_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter()
            .map(|r| {
                let is_sending: i64 = r.try_get("is_sending")?;
                Ok(DeviceLinkRecord {
                    device_id: r.try_get("device_id")?,
                    com_object_ref_id: r.try_get("com_object_ref_id")?,
                    group_address_id: r.try_get("group_address_id")?,
                    group_address: r.try_get("group_address")?,
                    group_address_name: r.try_get("group_address_name")?,
                    is_sending: is_sending != 0,
                })
            })
            .collect()
    }

    /// Lists Where-Used ComObject links grouped by `group_address_id` for a project.
    pub async fn list_project_group_address_usages(
        &self,
        project_id: i64,
    ) -> Result<HashMap<String, Vec<GroupAddressLinkUsage>>, DbError> {
        let rows = sqlx::query(
            "SELECT
                l.group_address_id,
                l.device_id,
                d.individual_address,
                d.name AS device_name,
                l.com_object_ref_id,
                l.is_sending
             FROM com_object_links l
             JOIN devices d ON d.id = l.device_id
             WHERE d.project_id = ?
             ORDER BY l.is_sending DESC, d.individual_address ASC, l.com_object_ref_id ASC",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        let mut usages: HashMap<String, Vec<GroupAddressLinkUsage>> = HashMap::new();
        for r in rows {
            let ga_id: String = r.try_get("group_address_id")?;
            let is_sending: i64 = r.try_get("is_sending")?;
            usages
                .entry(ga_id)
                .or_default()
                .push(GroupAddressLinkUsage {
                    device_id: r.try_get("device_id")?,
                    individual_address: r.try_get("individual_address")?,
                    device_name: r.try_get("device_name")?,
                    com_object_ref_id: r.try_get("com_object_ref_id")?,
                    is_sending: is_sending != 0,
                });
        }
        Ok(usages)
    }

    /// Builds `ComObjectLinkRecord` + `HashMap<String, GroupAddress>` for image compilation.
    pub async fn load_device_compiler_links(
        &self,
        device_id: &str,
    ) -> Result<(Vec<ComObjectLinkRecord>, HashMap<String, GroupAddress>), DbError> {
        let links = self.list_device_links(device_id).await?;
        let mut records = Vec::with_capacity(links.len());
        let mut ga_map = HashMap::with_capacity(links.len());

        for link in links {
            if let Ok(parsed_ga) = link.group_address.parse::<GroupAddress>() {
                ga_map.insert(link.group_address_id.clone(), parsed_ga);
                records.push(ComObjectLinkRecord {
                    com_object_ref_id: link.com_object_ref_id,
                    group_address_ref_id: link.group_address_id,
                    is_sending: link.is_sending,
                });
            }
        }
        Ok((records, ga_map))
    }

    /// Adds or updates a ComObject <-> GroupAddress link, ensuring at most one Sending GA per ComObject.
    pub async fn set_com_object_link(
        &self,
        device_id: &str,
        com_object_ref_id: &str,
        group_address_id: &str,
        is_sending: bool,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        if is_sending {
            sqlx::query(
                "UPDATE com_object_links
                 SET is_sending = 0
                 WHERE device_id = ? AND com_object_ref_id = ? AND group_address_id <> ?",
            )
            .bind(device_id)
            .bind(com_object_ref_id)
            .bind(group_address_id)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "INSERT INTO com_object_links (device_id, com_object_ref_id, group_address_id, is_sending)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(device_id, com_object_ref_id, group_address_id) DO UPDATE SET is_sending = excluded.is_sending",
        )
        .bind(device_id)
        .bind(com_object_ref_id)
        .bind(group_address_id)
        .bind(i64::from(is_sending))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Reads all per-ComObject flag overrides for a device.
    pub async fn get_device_com_object_flags(
        &self,
        device_id: &str,
    ) -> Result<HashMap<String, ComObjectFlagOverride>, DbError> {
        let rows = sqlx::query(
            "SELECT com_object_ref_id, communication, read_flag, write_flag, transmit_flag, update_flag, read_on_init_flag
             FROM device_com_object_flags
             WHERE device_id = ?",
        )
        .bind(device_id)
        .fetch_all(self.pool())
        .await?;

        let mut out = HashMap::with_capacity(rows.len());
        for r in rows {
            let co_ref: String = r.try_get("com_object_ref_id")?;
            let opt_bool = |col: &str| -> Result<Option<bool>, DbError> {
                let raw: Option<i64> = r.try_get(col)?;
                Ok(raw.map(|v| v != 0))
            };
            out.insert(
                co_ref,
                ComObjectFlagOverride {
                    communication: opt_bool("communication")?,
                    read: opt_bool("read_flag")?,
                    write: opt_bool("write_flag")?,
                    transmit: opt_bool("transmit_flag")?,
                    update: opt_bool("update_flag")?,
                    read_on_init: opt_bool("read_on_init_flag")?,
                },
            );
        }
        Ok(out)
    }

    /// Saves or merges a per-ComObject flag override for a device.
    pub async fn set_device_com_object_flags(
        &self,
        device_id: &str,
        com_object_ref_id: &str,
        ov: &ComObjectFlagOverride,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO device_com_object_flags (
                device_id, com_object_ref_id,
                communication, read_flag, write_flag, transmit_flag, update_flag, read_on_init_flag
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(device_id, com_object_ref_id) DO UPDATE SET
                communication = excluded.communication,
                read_flag = excluded.read_flag,
                write_flag = excluded.write_flag,
                transmit_flag = excluded.transmit_flag,
                update_flag = excluded.update_flag,
                read_on_init_flag = excluded.read_on_init_flag",
        )
        .bind(device_id)
        .bind(com_object_ref_id)
        .bind(ov.communication.map(i64::from))
        .bind(ov.read.map(i64::from))
        .bind(ov.write.map(i64::from))
        .bind(ov.transmit.map(i64::from))
        .bind(ov.update.map(i64::from))
        .bind(ov.read_on_init.map(i64::from))
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Removes per-ComObject flag overrides so the ComObject reverts to catalog defaults.
    pub async fn delete_device_com_object_flags(
        &self,
        device_id: &str,
        com_object_ref_id: &str,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "DELETE FROM device_com_object_flags
             WHERE device_id = ? AND com_object_ref_id = ?",
        )
        .bind(device_id)
        .bind(com_object_ref_id)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Removes a ComObject <-> GroupAddress link.
    pub async fn delete_com_object_link(
        &self,
        device_id: &str,
        com_object_ref_id: &str,
        group_address_id: &str,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "DELETE FROM com_object_links
             WHERE device_id = ? AND com_object_ref_id = ? AND group_address_id = ?",
        )
        .bind(device_id)
        .bind(com_object_ref_id)
        .bind(group_address_id)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Replaces all ComObject <-> GroupAddress links for `device_id` transactionally.
    pub async fn replace_device_links(
        &self,
        device_id: &str,
        links: &[(String, String, bool)],
    ) -> Result<Vec<DeviceLinkRecord>, DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM com_object_links WHERE device_id = ?")
            .bind(device_id)
            .execute(&mut *tx)
            .await?;
        for (co_ref_id, ga_id, is_sending) in links {
            sqlx::query(
                "INSERT INTO com_object_links (device_id, com_object_ref_id, group_address_id, is_sending)
                 VALUES (?, ?, ?, ?)
                 ON CONFLICT(device_id, com_object_ref_id, group_address_id) DO UPDATE SET is_sending = excluded.is_sending",
            )
            .bind(device_id)
            .bind(co_ref_id)
            .bind(ga_id)
            .bind(i64::from(*is_sending))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.list_device_links(device_id).await
    }

    /// Creates a new commissioning job row.
    pub async fn create_job(
        &self,
        device_id: &str,
        mode: &str,
        message: &str,
    ) -> Result<CommissioningJobRecord, DbError> {
        let res = sqlx::query(
            "INSERT INTO commissioning_jobs (device_id, mode, status, message)
             VALUES (?, ?, 'queued', ?)",
        )
        .bind(device_id)
        .bind(mode)
        .bind(message)
        .execute(self.pool())
        .await?;

        let id = res.last_insert_rowid();
        self.get_job(id)
            .await?
            .ok_or_else(|| DbError::NotFound(format!("job {id} missing after insert")))
    }

    /// Updates a commissioning job's status and progress.
    pub async fn update_job(
        &self,
        job_id: i64,
        status: &str,
        progress_step: i64,
        total_steps: i64,
        message: &str,
        error: Option<&str>,
    ) -> Result<Option<CommissioningJobRecord>, DbError> {
        sqlx::query(
            "UPDATE commissioning_jobs
             SET status = ?, progress_step = ?, total_steps = ?, message = ?, error = ?,
                 updated_at = datetime('now')
             WHERE id = ?",
        )
        .bind(status)
        .bind(progress_step)
        .bind(total_steps)
        .bind(message)
        .bind(error)
        .bind(job_id)
        .execute(self.pool())
        .await?;

        self.get_job(job_id).await
    }

    /// Fetches a single commissioning job by ID.
    pub async fn get_job(&self, job_id: i64) -> Result<Option<CommissioningJobRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, device_id, mode, status, progress_step, total_steps, message, error, created_at, updated_at
             FROM commissioning_jobs WHERE id = ?",
        )
        .bind(job_id)
        .fetch_optional(self.pool())
        .await?;

        row.map(map_job_row).transpose()
    }

    /// Lists recent commissioning jobs (most recent first).
    pub async fn list_jobs(&self, limit: i64) -> Result<Vec<CommissioningJobRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, device_id, mode, status, progress_step, total_steps, message, error, created_at, updated_at
             FROM commissioning_jobs ORDER BY id DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_job_row).collect()
    }

    /// Marks any pending or running commissioning jobs left over from an abrupt shutdown as failed.
    pub async fn fail_interrupted_jobs(&self) -> Result<u64, DbError> {
        let res = sqlx::query(
            "UPDATE commissioning_jobs
             SET status = 'failed',
                 error = COALESCE(error, 'Interrupted by server restart'),
                 updated_at = datetime('now')
             WHERE status IN ('pending', 'running')",
        )
        .execute(self.pool())
        .await?;

        Ok(res.rows_affected())
    }

    /// Lists uploaded floor plans (metadata only) for a project.
    pub async fn list_floor_plans(&self, project_id: i64) -> Result<Vec<FloorPlanRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, project_id, name, mime_type, width, height, sort_order, created_at
             FROM floor_plans
             WHERE project_id = ?
             ORDER BY sort_order ASC, created_at ASC, id ASC",
        )
        .bind(project_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_floor_plan_row).collect()
    }

    /// Fetches metadata for a single floor plan.
    pub async fn get_floor_plan(
        &self,
        floor_plan_id: &str,
    ) -> Result<Option<FloorPlanRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, project_id, name, mime_type, width, height, sort_order, created_at
             FROM floor_plans
             WHERE id = ?",
        )
        .bind(floor_plan_id)
        .fetch_optional(self.pool())
        .await?;

        row.map(map_floor_plan_row).transpose()
    }

    /// Stores a new floor plan image/SVG in SQLite and returns its metadata.
    pub async fn create_floor_plan(
        &self,
        project_id: i64,
        name: &str,
        mime_type: &str,
        image_data: &[u8],
        width: Option<i64>,
        height: Option<i64>,
    ) -> Result<FloorPlanRecord, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_seq: (i64,) =
            sqlx::query_as("SELECT COALESCE(MAX(rowid), 0) + 1 FROM floor_plans")
                .fetch_one(&mut *tx)
                .await?;
        let next_sort: (i64,) = sqlx::query_as(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM floor_plans WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_one(&mut *tx)
        .await?;

        let id = format!("{project_id}:FP-{}", next_seq.0);
        sqlx::query(
            "INSERT INTO floor_plans (id, project_id, name, mime_type, image_data, width, height, sort_order)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(project_id)
        .bind(name)
        .bind(mime_type)
        .bind(image_data)
        .bind(width)
        .bind(height)
        .bind(next_sort.0)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        self.get_floor_plan(&id)
            .await?
            .ok_or_else(|| DbError::NotFound(format!("floor plan '{id}' missing after insert")))
    }

    /// Loads raw floor plan image bytes + MIME type.
    pub async fn get_floor_plan_image(
        &self,
        floor_plan_id: &str,
    ) -> Result<Option<FloorPlanImage>, DbError> {
        let row = sqlx::query("SELECT mime_type, image_data FROM floor_plans WHERE id = ?")
            .bind(floor_plan_id)
            .fetch_optional(self.pool())
            .await?;

        match row {
            Some(r) => Ok(Some(FloorPlanImage {
                mime_type: r.try_get("mime_type")?,
                data: r.try_get("image_data")?,
            })),
            None => Ok(None),
        }
    }

    /// Renames an existing floor plan.
    pub async fn rename_floor_plan(
        &self,
        floor_plan_id: &str,
        name: &str,
    ) -> Result<Option<FloorPlanRecord>, DbError> {
        let res = sqlx::query("UPDATE floor_plans SET name = ? WHERE id = ?")
            .bind(name)
            .bind(floor_plan_id)
            .execute(self.pool())
            .await?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_floor_plan(floor_plan_id).await
    }

    /// Deletes a floor plan (and cascades to its pins).
    pub async fn delete_floor_plan(&self, floor_plan_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM floor_plans WHERE id = ?")
            .bind(floor_plan_id)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Lists placed device pins for a floor plan.
    pub async fn list_floor_plan_pins(
        &self,
        floor_plan_id: &str,
    ) -> Result<Vec<FloorPlanPinRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT floor_plan_id, device_id, x_norm, y_norm, label, color
             FROM floor_plan_pins
             WHERE floor_plan_id = ?
             ORDER BY device_id ASC",
        )
        .bind(floor_plan_id)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(map_floor_plan_pin_row).collect()
    }

    /// Places or updates a device pin on a floor plan.
    pub async fn upsert_floor_plan_pin(
        &self,
        floor_plan_id: &str,
        device_id: &str,
        x_norm: f64,
        y_norm: f64,
        label: Option<&str>,
        color: Option<&str>,
    ) -> Result<FloorPlanPinRecord, DbError> {
        sqlx::query(
            "INSERT INTO floor_plan_pins (floor_plan_id, device_id, x_norm, y_norm, label, color)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(floor_plan_id, device_id) DO UPDATE SET
                x_norm = excluded.x_norm,
                y_norm = excluded.y_norm,
                label = excluded.label,
                color = excluded.color",
        )
        .bind(floor_plan_id)
        .bind(device_id)
        .bind(x_norm)
        .bind(y_norm)
        .bind(label)
        .bind(color)
        .execute(self.pool())
        .await?;

        let row = sqlx::query(
            "SELECT floor_plan_id, device_id, x_norm, y_norm, label, color
             FROM floor_plan_pins
             WHERE floor_plan_id = ? AND device_id = ?",
        )
        .bind(floor_plan_id)
        .bind(device_id)
        .fetch_one(self.pool())
        .await?;

        map_floor_plan_pin_row(row)
    }

    /// Removes a device pin from a floor plan.
    pub async fn delete_floor_plan_pin(
        &self,
        floor_plan_id: &str,
        device_id: &str,
    ) -> Result<bool, DbError> {
        let res =
            sqlx::query("DELETE FROM floor_plan_pins WHERE floor_plan_id = ? AND device_id = ?")
                .bind(floor_plan_id)
                .bind(device_id)
                .execute(self.pool())
                .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Merges two or more existing projects into a single new project in one transaction,
    /// deduplicating Areas by address, Lines by (area, line), Group Addresses by address,
    /// and Devices by Individual Address while preserving parameters, links, flags, and floor plans.
    pub async fn merge_projects(
        &self,
        name: &str,
        source_project_ids: &[i64],
        delete_sources: bool,
    ) -> Result<MergeProjectsSummary, DbError> {
        let mut unique_sources = Vec::new();
        let mut seen_sources = HashSet::new();
        for &pid in source_project_ids {
            if seen_sources.insert(pid) {
                unique_sources.push(pid);
            }
        }
        if unique_sources.len() < 2 {
            return Err(DbError::NotFound(
                "at least two distinct source projects are required for merge".to_string(),
            ));
        }

        let mut tx = self.pool().begin().await?;
        for &pid in &unique_sources {
            let exists: Option<(i64,)> = sqlx::query_as("SELECT id FROM projects WHERE id = ?")
                .bind(pid)
                .fetch_optional(&mut *tx)
                .await?;
            if exists.is_none() {
                return Err(DbError::NotFound(format!("project {pid} not found")));
            }
        }

        let res = sqlx::query("INSERT INTO projects (name) VALUES (?)")
            .bind(name.trim())
            .execute(&mut *tx)
            .await?;
        let target_pid = res.last_insert_rowid();

        let mut area_by_addr: HashMap<i64, String> = HashMap::new();
        let mut area_id_map: HashMap<String, (String, i64)> = HashMap::new();
        let mut line_by_key: HashMap<(i64, i64), String> = HashMap::new();
        let mut line_id_map: HashMap<String, String> = HashMap::new();
        let mut ga_by_addr: HashMap<String, String> = HashMap::new();
        let mut ga_id_map: HashMap<String, String> = HashMap::new();
        let mut dev_by_pa: HashMap<String, String> = HashMap::new();
        let mut dev_id_map: HashMap<String, String> = HashMap::new();

        let mut areas_merged = 0usize;
        let mut lines_merged = 0usize;
        let mut devices_merged = 0usize;
        let mut devices_deduplicated = 0usize;
        let mut group_addresses_merged = 0usize;
        let mut group_addresses_deduplicated = 0usize;
        let mut links_merged = 0usize;
        let mut floor_plans_merged = 0usize;

        let mut ga_seq = 0usize;
        let mut dev_seq = 0usize;

        for &src_pid in &unique_sources {
            let area_rows = sqlx::query(
                "SELECT id, address, name FROM topology_areas WHERE project_id = ? ORDER BY address ASC, id ASC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in area_rows {
                let old_id: String = r.try_get("id")?;
                let addr: i64 = r.try_get("address")?;
                let area_name: String = r.try_get("name")?;
                let target_area_id = if let Some(existing) = area_by_addr.get(&addr) {
                    existing.clone()
                } else {
                    let knx_id = format!("A-{addr}");
                    let new_id = format!("{target_pid}:{knx_id}");
                    sqlx::query(
                        "INSERT INTO topology_areas (id, project_id, knx_id, address, name) VALUES (?, ?, ?, ?, ?)",
                    )
                    .bind(&new_id)
                    .bind(target_pid)
                    .bind(&knx_id)
                    .bind(addr)
                    .bind(&area_name)
                    .execute(&mut *tx)
                    .await?;
                    area_by_addr.insert(addr, new_id.clone());
                    areas_merged += 1;
                    new_id
                };
                area_id_map.insert(old_id, (target_area_id, addr));
            }

            let line_rows = sqlx::query(
                "SELECT id, area_id, address, name, medium_type_ref_id FROM topology_lines WHERE project_id = ? ORDER BY address ASC, id ASC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in line_rows {
                let old_id: String = r.try_get("id")?;
                let old_area_id: String = r.try_get("area_id")?;
                let line_addr: i64 = r.try_get("address")?;
                let line_name: String = r.try_get("name")?;
                let medium: Option<String> = r.try_get("medium_type_ref_id")?;
                let Some((target_area_id, area_addr)) = area_id_map.get(&old_area_id).cloned()
                else {
                    continue;
                };
                let key = (area_addr, line_addr);
                let target_line_id = if let Some(existing) = line_by_key.get(&key) {
                    existing.clone()
                } else {
                    let knx_id = format!("L-{area_addr}-{line_addr}");
                    let new_id = format!("{target_pid}:{knx_id}");
                    sqlx::query(
                        "INSERT INTO topology_lines (id, project_id, area_id, knx_id, address, name, medium_type_ref_id)
                         VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&new_id)
                    .bind(target_pid)
                    .bind(&target_area_id)
                    .bind(&knx_id)
                    .bind(line_addr)
                    .bind(&line_name)
                    .bind(&medium)
                    .execute(&mut *tx)
                    .await?;
                    line_by_key.insert(key, new_id.clone());
                    lines_merged += 1;
                    new_id
                };
                line_id_map.insert(old_id, target_line_id);
            }

            let ga_rows = sqlx::query(
                "SELECT id, address, name, datapoint_type, description FROM group_addresses WHERE project_id = ? ORDER BY address ASC, id ASC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in ga_rows {
                let old_id: String = r.try_get("id")?;
                let address: String = r.try_get("address")?;
                let ga_name: String = r.try_get("name")?;
                let dpt: Option<String> = r.try_get("datapoint_type")?;
                let desc: Option<String> = r.try_get("description")?;

                let target_ga_id = if let Some(existing) = ga_by_addr.get(&address) {
                    group_addresses_deduplicated += 1;
                    sqlx::query(
                        "UPDATE group_addresses
                         SET datapoint_type = COALESCE(datapoint_type, ?),
                             description = COALESCE(description, ?)
                         WHERE id = ?",
                    )
                    .bind(&dpt)
                    .bind(&desc)
                    .bind(existing)
                    .execute(&mut *tx)
                    .await?;
                    existing.clone()
                } else {
                    ga_seq += 1;
                    let knx_id = format!("GA-{ga_seq}");
                    let new_id = format!("{target_pid}:{knx_id}");
                    sqlx::query(
                        "INSERT INTO group_addresses (id, project_id, knx_id, address, name, datapoint_type, description)
                         VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&new_id)
                    .bind(target_pid)
                    .bind(&knx_id)
                    .bind(&address)
                    .bind(&ga_name)
                    .bind(&dpt)
                    .bind(&desc)
                    .execute(&mut *tx)
                    .await?;
                    ga_by_addr.insert(address, new_id.clone());
                    group_addresses_merged += 1;
                    new_id
                };
                ga_id_map.insert(old_id, target_ga_id);
            }

            let dev_rows = sqlx::query(
                "SELECT id, line_id, individual_address, name, description, product_ref_id,
                        hardware2program_ref_id, serial_number, application_program_loaded,
                        communication_part_loaded, parameters_loaded,
                        last_flashed_image_hash, last_flashed_image_json
                 FROM devices
                 WHERE project_id = ?
                 ORDER BY individual_address ASC, id ASC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in dev_rows {
                let old_id: String = r.try_get("id")?;
                let old_line_id: String = r.try_get("line_id")?;
                let pa: String = r.try_get("individual_address")?;
                let dev_name: String = r.try_get("name")?;
                let desc: Option<String> = r.try_get("description")?;
                let prod_ref: Option<String> = r.try_get("product_ref_id")?;
                let h2p_ref: Option<String> = r.try_get("hardware2program_ref_id")?;
                let serial: Option<String> = r.try_get("serial_number")?;
                let app_loaded: i64 = r.try_get("application_program_loaded")?;
                let comm_loaded: i64 = r.try_get("communication_part_loaded")?;
                let params_loaded: i64 = r.try_get("parameters_loaded")?;
                let img_hash: Option<String> = r.try_get("last_flashed_image_hash")?;
                let img_json: Option<String> = r.try_get("last_flashed_image_json")?;

                let Some(target_line_id) = line_id_map.get(&old_line_id).cloned() else {
                    continue;
                };

                let target_dev_id = if let Some(existing) = dev_by_pa.get(&pa) {
                    devices_deduplicated += 1;
                    existing.clone()
                } else {
                    dev_seq += 1;
                    let knx_id = format!("DI-{dev_seq}");
                    let new_id = format!("{target_pid}:{knx_id}");
                    sqlx::query(
                        "INSERT INTO devices (
                            id, project_id, line_id, knx_id, individual_address, name, description,
                            product_ref_id, hardware2program_ref_id, serial_number,
                            application_program_loaded, communication_part_loaded, parameters_loaded,
                            last_flashed_image_hash, last_flashed_image_json
                         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&new_id)
                    .bind(target_pid)
                    .bind(&target_line_id)
                    .bind(&knx_id)
                    .bind(&pa)
                    .bind(&dev_name)
                    .bind(&desc)
                    .bind(&prod_ref)
                    .bind(&h2p_ref)
                    .bind(&serial)
                    .bind(app_loaded)
                    .bind(comm_loaded)
                    .bind(params_loaded)
                    .bind(&img_hash)
                    .bind(&img_json)
                    .execute(&mut *tx)
                    .await?;
                    dev_by_pa.insert(pa, new_id.clone());
                    devices_merged += 1;
                    new_id
                };
                dev_id_map.insert(old_id, target_dev_id);
            }
        }

        let mut sending_seen: HashSet<(String, String)> = HashSet::new();
        let mut fp_id_map: HashMap<String, String> = HashMap::new();
        let mut fp_seq = 0usize;

        for &src_pid in &unique_sources {
            let param_rows = sqlx::query(
                "SELECT p.device_id, p.param_ref_id, p.value
                 FROM device_parameters p
                 JOIN devices d ON d.id = p.device_id
                 WHERE d.project_id = ?",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in param_rows {
                let old_dev_id: String = r.try_get("device_id")?;
                let param_ref_id: String = r.try_get("param_ref_id")?;
                let val: String = r.try_get("value")?;
                if let Some(target_dev_id) = dev_id_map.get(&old_dev_id) {
                    sqlx::query(
                        "INSERT OR IGNORE INTO device_parameters (device_id, param_ref_id, value) VALUES (?, ?, ?)",
                    )
                    .bind(target_dev_id)
                    .bind(&param_ref_id)
                    .bind(&val)
                    .execute(&mut *tx)
                    .await?;
                }
            }

            let flag_rows = sqlx::query(
                "SELECT f.device_id, f.com_object_ref_id, f.communication, f.read_flag,
                        f.write_flag, f.transmit_flag, f.update_flag, f.read_on_init_flag
                 FROM device_com_object_flags f
                 JOIN devices d ON d.id = f.device_id
                 WHERE d.project_id = ?",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in flag_rows {
                let old_dev_id: String = r.try_get("device_id")?;
                let co_ref: String = r.try_get("com_object_ref_id")?;
                let comm: Option<i64> = r.try_get("communication")?;
                let read_f: Option<i64> = r.try_get("read_flag")?;
                let write_f: Option<i64> = r.try_get("write_flag")?;
                let tx_f: Option<i64> = r.try_get("transmit_flag")?;
                let upd_f: Option<i64> = r.try_get("update_flag")?;
                let init_f: Option<i64> = r.try_get("read_on_init_flag")?;
                if let Some(target_dev_id) = dev_id_map.get(&old_dev_id) {
                    sqlx::query(
                        "INSERT OR IGNORE INTO device_com_object_flags (
                            device_id, com_object_ref_id, communication, read_flag,
                            write_flag, transmit_flag, update_flag, read_on_init_flag
                         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(target_dev_id)
                    .bind(&co_ref)
                    .bind(comm)
                    .bind(read_f)
                    .bind(write_f)
                    .bind(tx_f)
                    .bind(upd_f)
                    .bind(init_f)
                    .execute(&mut *tx)
                    .await?;
                }
            }

            let link_rows = sqlx::query(
                "SELECT l.device_id, l.com_object_ref_id, l.group_address_id, l.is_sending
                 FROM com_object_links l
                 JOIN devices d ON d.id = l.device_id
                 WHERE d.project_id = ?
                 ORDER BY l.is_sending DESC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in link_rows {
                let old_dev_id: String = r.try_get("device_id")?;
                let co_ref: String = r.try_get("com_object_ref_id")?;
                let old_ga_id: String = r.try_get("group_address_id")?;
                let is_sending_raw: i64 = r.try_get("is_sending")?;
                let (Some(target_dev_id), Some(target_ga_id)) =
                    (dev_id_map.get(&old_dev_id), ga_id_map.get(&old_ga_id))
                else {
                    continue;
                };
                let is_sending = if is_sending_raw != 0
                    && sending_seen.insert((target_dev_id.clone(), co_ref.clone()))
                {
                    1i64
                } else {
                    0i64
                };
                let insert_res = sqlx::query(
                    "INSERT OR IGNORE INTO com_object_links (device_id, com_object_ref_id, group_address_id, is_sending)
                     VALUES (?, ?, ?, ?)",
                )
                .bind(target_dev_id)
                .bind(&co_ref)
                .bind(target_ga_id)
                .bind(is_sending)
                .execute(&mut *tx)
                .await?;
                links_merged += usize::try_from(insert_res.rows_affected()).unwrap_or(0);
            }

            let fp_rows = sqlx::query(
                "SELECT id, name, mime_type, image_data, width, height, created_at
                 FROM floor_plans
                 WHERE project_id = ?
                 ORDER BY sort_order ASC, id ASC",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in fp_rows {
                let old_fp_id: String = r.try_get("id")?;
                let fp_name: String = r.try_get("name")?;
                let mime: String = r.try_get("mime_type")?;
                let img_data: Vec<u8> = r.try_get("image_data")?;
                let width: Option<i64> = r.try_get("width")?;
                let height: Option<i64> = r.try_get("height")?;
                let created_at: String = r.try_get("created_at")?;

                fp_seq += 1;
                let new_fp_id = format!("{target_pid}:FP-{fp_seq}");
                sqlx::query(
                    "INSERT INTO floor_plans (id, project_id, name, mime_type, image_data, width, height, sort_order, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&new_fp_id)
                .bind(target_pid)
                .bind(&fp_name)
                .bind(&mime)
                .bind(&img_data)
                .bind(width)
                .bind(height)
                .bind(i64::try_from(fp_seq - 1).unwrap_or(0))
                .bind(&created_at)
                .execute(&mut *tx)
                .await?;
                fp_id_map.insert(old_fp_id, new_fp_id);
                floor_plans_merged += 1;
            }

            let pin_rows = sqlx::query(
                "SELECT p.floor_plan_id, p.device_id, p.x_norm, p.y_norm, p.label, p.color
                 FROM floor_plan_pins p
                 JOIN floor_plans f ON f.id = p.floor_plan_id
                 WHERE f.project_id = ?",
            )
            .bind(src_pid)
            .fetch_all(&mut *tx)
            .await?;

            for r in pin_rows {
                let old_fp_id: String = r.try_get("floor_plan_id")?;
                let old_dev_id: String = r.try_get("device_id")?;
                let x_norm: f64 = r.try_get("x_norm")?;
                let y_norm: f64 = r.try_get("y_norm")?;
                let label: Option<String> = r.try_get("label")?;
                let color: Option<String> = r.try_get("color")?;

                if let (Some(target_fp_id), Some(target_dev_id)) =
                    (fp_id_map.get(&old_fp_id), dev_id_map.get(&old_dev_id))
                {
                    sqlx::query(
                        "INSERT OR IGNORE INTO floor_plan_pins (floor_plan_id, device_id, x_norm, y_norm, label, color)
                         VALUES (?, ?, ?, ?, ?, ?)",
                    )
                    .bind(target_fp_id)
                    .bind(target_dev_id)
                    .bind(x_norm)
                    .bind(y_norm)
                    .bind(&label)
                    .bind(&color)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }

        if delete_sources {
            for &src_pid in &unique_sources {
                sqlx::query("DELETE FROM projects WHERE id = ?")
                    .bind(src_pid)
                    .execute(&mut *tx)
                    .await?;
            }
        }

        let summary_row = sqlx::query(
            "SELECT
                p.id,
                p.knx_project_id,
                p.name,
                p.created_at,
                (SELECT COUNT(*) FROM devices d WHERE d.project_id = p.id) AS device_count,
                (SELECT COUNT(*) FROM group_addresses g WHERE g.project_id = p.id) AS group_address_count
             FROM projects p
             WHERE p.id = ?",
        )
        .bind(target_pid)
        .fetch_one(&mut *tx)
        .await?;

        let project = ProjectSummary {
            id: summary_row.try_get("id")?,
            knx_project_id: summary_row.try_get("knx_project_id")?,
            name: summary_row.try_get("name")?,
            created_at: summary_row.try_get("created_at")?,
            device_count: summary_row.try_get("device_count")?,
            group_address_count: summary_row.try_get("group_address_count")?,
        };

        tx.commit().await?;

        Ok(MergeProjectsSummary {
            project,
            areas_merged,
            lines_merged,
            devices_merged,
            devices_deduplicated,
            group_addresses_merged,
            group_addresses_deduplicated,
            links_merged,
            floor_plans_merged,
        })
    }
}

fn map_floor_plan_row(r: sqlx::sqlite::SqliteRow) -> Result<FloorPlanRecord, DbError> {
    Ok(FloorPlanRecord {
        id: r.try_get("id")?,
        project_id: r.try_get("project_id")?,
        name: r.try_get("name")?,
        mime_type: r.try_get("mime_type")?,
        width: r.try_get("width")?,
        height: r.try_get("height")?,
        sort_order: r.try_get("sort_order")?,
        created_at: r.try_get("created_at")?,
    })
}

fn map_floor_plan_pin_row(r: sqlx::sqlite::SqliteRow) -> Result<FloorPlanPinRecord, DbError> {
    Ok(FloorPlanPinRecord {
        floor_plan_id: r.try_get("floor_plan_id")?,
        device_id: r.try_get("device_id")?,
        x_norm: r.try_get("x_norm")?,
        y_norm: r.try_get("y_norm")?,
        label: r.try_get("label")?,
        color: r.try_get("color")?,
    })
}

fn map_device_row(r: sqlx::sqlite::SqliteRow) -> Result<DeviceRecord, DbError> {
    let app_loaded: i64 = r.try_get("application_program_loaded")?;
    let comm_loaded: i64 = r.try_get("communication_part_loaded")?;
    let params_loaded: i64 = r.try_get("parameters_loaded")?;
    Ok(DeviceRecord {
        id: r.try_get("id")?,
        project_id: r.try_get("project_id")?,
        line_id: r.try_get("line_id")?,
        knx_id: r.try_get("knx_id")?,
        individual_address: r.try_get("individual_address")?,
        name: r.try_get("name")?,
        description: r.try_get("description")?,
        product_ref_id: r.try_get("product_ref_id")?,
        hardware2program_ref_id: r.try_get("hardware2program_ref_id")?,
        application_program_id: r.try_get("application_program_id")?,
        serial_number: r.try_get("serial_number")?,
        application_program_loaded: app_loaded != 0,
        communication_part_loaded: comm_loaded != 0,
        parameters_loaded: params_loaded != 0,
        last_flashed_image_hash: r.try_get("last_flashed_image_hash")?,
    })
}

fn map_job_row(r: sqlx::sqlite::SqliteRow) -> Result<CommissioningJobRecord, DbError> {
    Ok(CommissioningJobRecord {
        id: r.try_get("id")?,
        device_id: r.try_get("device_id")?,
        mode: r.try_get("mode")?,
        status: r.try_get("status")?,
        progress_step: r.try_get("progress_step")?,
        total_steps: r.try_get("total_steps")?,
        message: r.try_get("message")?,
        error: r.try_get("error")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
    })
}
