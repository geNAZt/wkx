use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use serde::Deserialize;
use wkx_db::{FloorPlanPinRecord, FloorPlanRecord};

use crate::AppState;
use crate::error::ApiError;

const MAX_FLOOR_PLAN_BYTES: usize = 30 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct RenameFloorPlanRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct UpsertFloorPlanPinRequest {
    pub device_id: String,
    pub x_norm: f64,
    pub y_norm: f64,
    pub label: Option<String>,
    pub color: Option<String>,
}

pub async fn list_floor_plans(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<FloorPlanRecord>>, ApiError> {
    let list = state.db.list_floor_plans(project_id).await?;
    Ok(Json(list))
}

pub async fn upload_floor_plan(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<FloorPlanRecord>), ApiError> {
    let mut name: Option<String> = None;
    let mut file_name: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut image_bytes: Option<Vec<u8>> = None;
    let mut width: Option<i64> = None;
    let mut height: Option<i64> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::bad_request(format!("multipart error: {err}")))?
    {
        match field.name() {
            Some("file") => {
                file_name = field.file_name().map(str::to_string);
                content_type = field.content_type().map(str::to_string);
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|err| ApiError::bad_request(format!("failed reading file: {err}")))?;
                if bytes.len() > MAX_FLOOR_PLAN_BYTES {
                    return Err(ApiError::bad_request(format!(
                        "floor plan image exceeds {} MiB limit",
                        MAX_FLOOR_PLAN_BYTES / (1024 * 1024)
                    )));
                }
                image_bytes = Some(bytes.to_vec());
            }
            Some("name") => {
                let text = field.text().await.map_err(|err| {
                    ApiError::bad_request(format!("failed reading floor plan name: {err}"))
                })?;
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    name = Some(trimmed);
                }
            }
            Some("width") => {
                if let Ok(text) = field.text().await
                    && let Ok(val) = text.trim().parse::<i64>()
                    && val > 0
                {
                    width = Some(val);
                }
            }
            Some("height") => {
                if let Ok(text) = field.text().await
                    && let Ok(val) = text.trim().parse::<i64>()
                    && val > 0
                {
                    height = Some(val);
                }
            }
            _ => {}
        }
    }

    let bytes =
        image_bytes.ok_or_else(|| ApiError::bad_request("missing multipart 'file' field"))?;
    if bytes.is_empty() {
        return Err(ApiError::bad_request("uploaded floor plan file is empty"));
    }

    let mime_type = resolve_allowed_image_mime(content_type.as_deref(), file_name.as_deref())?;
    let display_name = name
        .or_else(|| {
            file_name.as_deref().and_then(|f| {
                let stem = f.rsplit('.').next_back().unwrap_or(f);
                let base = f.strip_suffix(&format!(".{stem}")).unwrap_or(f).trim();
                (!base.is_empty()).then(|| base.to_string())
            })
        })
        .unwrap_or_else(|| "Floor Plan".to_string());

    let record = state
        .db
        .create_floor_plan(project_id, &display_name, &mime_type, &bytes, width, height)
        .await?;
    Ok((StatusCode::CREATED, Json(record)))
}

pub async fn get_floor_plan_image(
    State(state): State<AppState>,
    Path(floor_plan_id): Path<String>,
) -> Result<Response, ApiError> {
    let image = state
        .db
        .get_floor_plan_image(&floor_plan_id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("floor plan '{floor_plan_id}' not found")))?;

    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, &image.mime_type)
        .header(header::CACHE_CONTROL, "public, max-age=3600");
    if image.mime_type == "image/svg+xml" {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, "sandbox");
    }

    builder
        .body(Body::from(image.data))
        .map_err(|err| ApiError::internal(format!("failed building image response: {err}")))
}

pub async fn rename_floor_plan(
    State(state): State<AppState>,
    Path(floor_plan_id): Path<String>,
    Json(req): Json<RenameFloorPlanRequest>,
) -> Result<Json<FloorPlanRecord>, ApiError> {
    let trimmed = req.name.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("floor plan name cannot be empty"));
    }
    let updated = state
        .db
        .rename_floor_plan(&floor_plan_id, trimmed)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("floor plan '{floor_plan_id}' not found")))?;
    Ok(Json(updated))
}

pub async fn delete_floor_plan(
    State(state): State<AppState>,
    Path(floor_plan_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !state.db.delete_floor_plan(&floor_plan_id).await? {
        return Err(ApiError::not_found(format!(
            "floor plan '{floor_plan_id}' not found"
        )));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_floor_plan_pins(
    State(state): State<AppState>,
    Path(floor_plan_id): Path<String>,
) -> Result<Json<Vec<FloorPlanPinRecord>>, ApiError> {
    let pins = state.db.list_floor_plan_pins(&floor_plan_id).await?;
    Ok(Json(pins))
}

pub async fn upsert_floor_plan_pin(
    State(state): State<AppState>,
    Path(floor_plan_id): Path<String>,
    Json(req): Json<UpsertFloorPlanPinRequest>,
) -> Result<Json<FloorPlanPinRecord>, ApiError> {
    if !req.x_norm.is_finite() || !req.y_norm.is_finite() {
        return Err(ApiError::bad_request("pin coordinates must be finite"));
    }
    let x = req.x_norm.clamp(0.0, 1.0);
    let y = req.y_norm.clamp(0.0, 1.0);
    let label = req
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let color = req
        .color
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let pin = state
        .db
        .upsert_floor_plan_pin(&floor_plan_id, &req.device_id, x, y, label, color)
        .await?;
    Ok(Json(pin))
}

pub async fn delete_floor_plan_pin(
    State(state): State<AppState>,
    Path((floor_plan_id, device_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    state
        .db
        .delete_floor_plan_pin(&floor_plan_id, &device_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn resolve_allowed_image_mime(
    content_type: Option<&str>,
    file_name: Option<&str>,
) -> Result<String, ApiError> {
    let normalized = content_type
        .and_then(|ct| ct.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase());

    match normalized.as_deref() {
        Some("image/png") => return Ok("image/png".to_string()),
        Some("image/jpeg") | Some("image/jpg") => return Ok("image/jpeg".to_string()),
        Some("image/webp") => return Ok("image/webp".to_string()),
        Some("image/svg+xml") => return Ok("image/svg+xml".to_string()),
        _ => {}
    }

    if let Some(ext) = file_name
        .and_then(|n| n.rsplit('.').next())
        .map(str::to_ascii_lowercase)
    {
        return match ext.as_str() {
            "png" => Ok("image/png".to_string()),
            "jpg" | "jpeg" => Ok("image/jpeg".to_string()),
            "webp" => Ok("image/webp".to_string()),
            "svg" => Ok("image/svg+xml".to_string()),
            _ => Err(ApiError::bad_request(
                "unsupported floor plan image format; expected PNG, JPEG, WEBP, SVG, or rendered PDF",
            )),
        };
    }

    Err(ApiError::bad_request(
        "unsupported floor plan image format; expected PNG, JPEG, WEBP, or SVG",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_allowed_image_mimes_and_rejects_others() {
        assert_eq!(
            resolve_allowed_image_mime(Some("image/png; charset=binary"), None).expect("png"),
            "image/png"
        );
        assert_eq!(
            resolve_allowed_image_mime(Some("application/octet-stream"), Some("ground.SVG"))
                .expect("svg by ext"),
            "image/svg+xml"
        );
        assert!(resolve_allowed_image_mime(Some("text/html"), Some("evil.html")).is_err());
    }
}
