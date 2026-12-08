use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;
use wkx_catalog::KnxProdArchive;

use crate::api::{TempFileGuard, create_temp_import_file};
use crate::error::ApiError;

const MDT_CATALOG_URL: &str = "https://www.mdt.de/en/for-professionals/downloads/ets-product-data";
const OPENKNX_REPOS_URL: &str =
    "https://api.github.com/orgs/OpenKNX/repos?per_page=100&sort=updated";
const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_DOWNLOAD_BYTES: usize = 512 * 1024 * 1024;

/// A single entry in the online KNX product catalog.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OnlineCatalogEntry {
    pub id: String,
    pub source: String,
    pub manufacturer: String,
    pub name: String,
    pub category: Option<String>,
    pub series: Option<String>,
    pub version: Option<String>,
    pub release_date: Option<String>,
    pub file_name: String,
    pub download_url: String,
}

/// API response for searching/listing online catalog items.
#[derive(Debug, Clone, Serialize)]
pub struct OnlineCatalogResponse {
    pub entries: Vec<OnlineCatalogEntry>,
    pub sources_loaded: Vec<String>,
    pub warnings: Vec<String>,
    pub cached: bool,
}

/// Cached online catalog snapshot.
#[derive(Debug, Clone)]
pub struct CachedCatalog {
    pub fetched_at: Instant,
    pub entries: Vec<OnlineCatalogEntry>,
    pub sources_loaded: Vec<String>,
    pub warnings: Vec<String>,
}

/// Shared HTTP client builder configured for public catalog downloads.
pub fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("wkx-knx/0.1 (+https://github.com/geNAZt/wkx)")
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Fetches (or returns cached) entries from public MDT and OpenKNX catalog sources,
/// optionally filtered by `source` and search query `q`.
pub async fn search_online_catalog(
    client: &reqwest::Client,
    cache: &RwLock<Option<CachedCatalog>>,
    query: Option<&str>,
    source_filter: Option<&str>,
    force_refresh: bool,
) -> OnlineCatalogResponse {
    let mut snapshot = if !force_refresh {
        let guard = cache.read().await;
        guard
            .as_ref()
            .filter(|c| c.fetched_at.elapsed() < CACHE_TTL)
            .cloned()
            .map(|c| (c, true))
    } else {
        None
    };

    if snapshot.is_none() {
        let fresh = fetch_all_sources(client).await;
        if !fresh.entries.is_empty() {
            let mut guard = cache.write().await;
            *guard = Some(fresh.clone());
        }
        snapshot = Some((fresh, false));
    }

    let (data, cached) = snapshot.unwrap_or_else(|| {
        (
            CachedCatalog {
                fetched_at: Instant::now(),
                entries: Vec::new(),
                sources_loaded: Vec::new(),
                warnings: Vec::new(),
            },
            false,
        )
    });

    let q_lower = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let src_lower = source_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(str::to_ascii_lowercase);

    let entries = data
        .entries
        .into_iter()
        .filter(|entry| {
            if let Some(src) = &src_lower
                && entry.source.to_ascii_lowercase() != *src
            {
                return false;
            }
            if let Some(q) = &q_lower {
                let matches = entry.name.to_ascii_lowercase().contains(q)
                    || entry.manufacturer.to_ascii_lowercase().contains(q)
                    || entry.file_name.to_ascii_lowercase().contains(q)
                    || entry
                        .series
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(q))
                    || entry
                        .category
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(q))
                    || entry
                        .version
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(q));
                if !matches {
                    return false;
                }
            }
            true
        })
        .collect();

    OnlineCatalogResponse {
        entries,
        sources_loaded: data.sources_loaded,
        warnings: data.warnings,
        cached,
    }
}

async fn fetch_all_sources(client: &reqwest::Client) -> CachedCatalog {
    let (mdt_res, openknx_res) = tokio::join!(fetch_mdt_catalog(client), fetch_openknx(client));

    let mut entries = Vec::new();
    let mut sources_loaded = Vec::new();
    let mut warnings = Vec::new();

    match mdt_res {
        Ok(list) => {
            sources_loaded.push("mdt".to_string());
            entries.extend(list);
        }
        Err(err) => {
            tracing::warn!(error = %err, "failed to fetch MDT online catalog");
            warnings.push(format!("MDT catalog unavailable: {err}"));
        }
    }

    match openknx_res {
        Ok(list) => {
            sources_loaded.push("openknx".to_string());
            entries.extend(list);
        }
        Err(err) => {
            tracing::warn!(error = %err, "failed to fetch OpenKNX online catalog");
            warnings.push(format!("OpenKNX catalog unavailable: {err}"));
        }
    }

    CachedCatalog {
        fetched_at: Instant::now(),
        entries,
        sources_loaded,
        warnings,
    }
}

async fn fetch_mdt_catalog(client: &reqwest::Client) -> Result<Vec<OnlineCatalogEntry>, String> {
    let resp = client
        .get(MDT_CATALOG_URL)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
    Ok(parse_mdt_catalog_html(&html))
}

#[derive(Debug, Deserialize)]
struct GitHubRepo {
    name: String,
    description: Option<String>,
    #[serde(default)]
    archived: bool,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

async fn fetch_openknx(client: &reqwest::Client) -> Result<Vec<OnlineCatalogEntry>, String> {
    let resp = client
        .get(OPENKNX_REPOS_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let repos: Vec<GitHubRepo> = resp.json().await.map_err(|e| e.to_string())?;

    let entries = repos
        .into_iter()
        .filter(|repo| repo.name.starts_with("OAM-") && !repo.archived)
        .map(|repo| OnlineCatalogEntry {
            id: format!("openknx:{}", repo.name),
            source: "openknx".to_string(),
            manufacturer: "OpenKNX".to_string(),
            name: repo
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&repo.name)
                .to_string(),
            category: Some("OpenKNX Application Module".to_string()),
            series: Some(repo.name.clone()),
            version: Some("latest".to_string()),
            release_date: None,
            file_name: format!("{}.knxprod", repo.name),
            download_url: format!(
                "https://api.github.com/repos/OpenKNX/{}/releases/latest",
                repo.name
            ),
        })
        .collect();

    Ok(entries)
}

/// Parses MDT's public ETS Product Data HTML page into deduplicated [`OnlineCatalogEntry`] items.
pub fn parse_mdt_catalog_html(html: &str) -> Vec<OnlineCatalogEntry> {
    let mut order: Vec<String> = Vec::new();
    let mut by_url: HashMap<String, (OnlineCatalogEntry, BTreeSet<String>)> = HashMap::new();

    for row in iter_tag_blocks(html, "<tr", "</tr>") {
        let Some(href) = extract_knxprod_href(row) else {
            continue;
        };

        let download_url = if href.starts_with("http://") || href.starts_with("https://") {
            href
        } else if href.starts_with('/') {
            format!("https://www.mdt.de{href}")
        } else {
            format!("https://www.mdt.de/{href}")
        };

        let file_name = download_url
            .rsplit('/')
            .next()
            .unwrap_or(&download_url)
            .split('?')
            .next()
            .unwrap_or(&download_url)
            .to_string();

        let series_name = extract_cell_text(row, "seriesname");
        let category = extract_cell_text(row, "categorytitle");
        let series_code = extract_cell_text(row, "col-series-");
        let release_date = extract_cell_text(row, "col-date-");
        let version = extract_cell_text(row, "col-version-");

        if let Some((existing, names)) = by_url.get_mut(&download_url) {
            if let Some(sn) = series_name
                && names.insert(sn)
            {
                existing.name = names.iter().cloned().collect::<Vec<_>>().join(" / ");
            }
            if existing.series.is_none() {
                existing.series = series_code;
            }
            if existing.version.is_none() {
                existing.version = version;
            }
            if existing.release_date.is_none() {
                existing.release_date = release_date;
            }
            continue;
        }

        let mut names = BTreeSet::new();
        let display_name = match series_name {
            Some(sn) => {
                names.insert(sn.clone());
                sn
            }
            None => file_name.clone(),
        };

        order.push(download_url.clone());
        by_url.insert(
            download_url.clone(),
            (
                OnlineCatalogEntry {
                    id: format!("mdt:{file_name}"),
                    source: "mdt".to_string(),
                    manufacturer: "MDT technologies".to_string(),
                    name: display_name,
                    category,
                    series: series_code,
                    version,
                    release_date,
                    file_name,
                    download_url,
                },
                names,
            ),
        );
    }

    order
        .into_iter()
        .filter_map(|url| by_url.remove(&url).map(|(entry, _)| entry))
        .collect()
}

fn iter_tag_blocks<'a>(
    html: &'a str,
    open_prefix: &str,
    close_tag: &str,
) -> impl Iterator<Item = &'a str> {
    let mut rest = html;
    std::iter::from_fn(move || {
        let start = rest.find(open_prefix)?;
        let from_start = &rest[start..];
        let end_rel = from_start.find(close_tag)?;
        let block = &from_start[..end_rel + close_tag.len()];
        rest = &from_start[end_rel + close_tag.len()..];
        Some(block)
    })
}

fn extract_knxprod_href(row: &str) -> Option<String> {
    let mut search = row;
    while let Some(idx) = search.find("href=\"") {
        let after = &search[idx + 6..];
        let Some(end) = after.find('"') else {
            break;
        };
        let candidate = decode_html_entities(&after[..end]);
        let path_part = candidate.split('?').next().unwrap_or(&candidate);
        if path_part.to_ascii_lowercase().ends_with(".knxprod") {
            return Some(candidate);
        }
        search = &after[end + 1..];
    }
    None
}

fn extract_cell_text(row: &str, marker: &str) -> Option<String> {
    let marker_pos = row.find(marker)?;
    let after_marker = &row[marker_pos..];
    let gt_pos = after_marker.find('>')?;
    let content_start = &after_marker[gt_pos + 1..];
    let end_td = content_start.find("</td>").unwrap_or(content_start.len());
    let cleaned = strip_html_tags(&content_start[..end_td]);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut text = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' => {
                in_tag = false;
            }
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    let decoded = decode_html_entities(&text);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&deg;", "°")
        .replace("&auml;", "ä")
        .replace("&ouml;", "ö")
        .replace("&uuml;", "ü")
        .replace("&Auml;", "Ä")
        .replace("&Ouml;", "Ö")
        .replace("&Uuml;", "Ü")
        .replace("&szlig;", "ß")
}

/// Validates and streams a `.knxprod` archive (or ZIP bundle containing one) from `url`
/// to a temporary file on disk.
pub(crate) async fn download_to_temp_file(
    client: &reqwest::Client,
    url: &str,
) -> Result<TempFileGuard, ApiError> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(ApiError::bad_request(
            "download URL must start with https:// or http://",
        ));
    }

    let resolved_url = resolve_download_url(client, trimmed).await?;

    let mut resp =
        client.get(&resolved_url).send().await.map_err(|err| {
            ApiError::bad_gateway(format!("failed fetching '{resolved_url}': {err}"))
        })?;
    if !resp.status().is_success() {
        return Err(ApiError::bad_gateway(format!(
            "remote server returned HTTP {} for '{resolved_url}'",
            resp.status()
        )));
    }

    if let Some(len) = resp.content_length()
        && len > MAX_DOWNLOAD_BYTES as u64
    {
        return Err(ApiError::bad_request(format!(
            "remote archive exceeds {} MiB limit",
            MAX_DOWNLOAD_BYTES / (1024 * 1024)
        )));
    }

    let (guard, mut file) = create_temp_import_file("wkx_online_catalog").await?;
    let mut total: usize = 0;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| ApiError::bad_gateway(format!("failed reading response body: {err}")))?
    {
        total = total.saturating_add(chunk.len());
        if total > MAX_DOWNLOAD_BYTES {
            return Err(ApiError::bad_request(format!(
                "remote archive exceeds {} MiB limit",
                MAX_DOWNLOAD_BYTES / (1024 * 1024)
            )));
        }
        file.write_all(&chunk).await.map_err(|err| {
            ApiError::internal(format!(
                "failed writing downloaded archive to temp file: {err}"
            ))
        })?;
    }
    file.flush().await.map_err(|err| {
        ApiError::internal(format!("failed flushing downloaded temp file: {err}"))
    })?;
    Ok(guard)
}

/// Validates and downloads a `.knxprod` archive (or ZIP bundle containing one) from `url`,
/// resolving GitHub `/releases/latest` endpoints automatically.
pub async fn download_and_parse_knxprod(
    client: &reqwest::Client,
    url: &str,
) -> Result<KnxProdArchive, ApiError> {
    let guard = download_to_temp_file(client, url).await?;
    let path = guard.0.clone();
    let archive = tokio::task::spawn_blocking(move || parse_knxprod_or_bundle_file(&path))
        .await
        .map_err(|err| ApiError::internal(format!("catalog parser task failed: {err}")))??;
    drop(guard);
    Ok(archive)
}

async fn resolve_download_url(client: &reqwest::Client, url: &str) -> Result<String, ApiError> {
    if url.starts_with("https://api.github.com/repos/") && url.ends_with("/releases/latest") {
        let resp = client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|err| {
                ApiError::bad_gateway(format!("failed fetching GitHub release '{url}': {err}"))
            })?;
        if !resp.status().is_success() {
            return Err(ApiError::bad_gateway(format!(
                "GitHub API returned HTTP {} for '{url}'",
                resp.status()
            )));
        }
        let release: GitHubRelease = resp
            .json()
            .await
            .map_err(|err| ApiError::bad_gateway(format!("invalid GitHub release JSON: {err}")))?;
        if let Some(asset) = release
            .assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".knxprod"))
            .or_else(|| {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
            })
        {
            return Ok(asset.browser_download_url.clone());
        }
        return Err(ApiError::not_found(
            "latest GitHub release does not contain a .knxprod or .zip asset",
        ));
    }

    Ok(url.to_string())
}

fn parse_knxprod_or_bundle_file(path: &std::path::Path) -> Result<KnxProdArchive, ApiError> {
    let mut file = std::fs::File::open(path)
        .map_err(|err| ApiError::internal(format!("failed opening temp file: {err}")))?;
    match wkx_catalog::parse_knxprod(&mut file) {
        Ok(archive) => Ok(archive),
        Err(direct_err) => {
            file.seek(SeekFrom::Start(0))
                .map_err(|err| ApiError::internal(format!("failed rewinding temp file: {err}")))?;
            if let Ok(mut zip) = zip::ZipArchive::new(file) {
                for i in 0..zip.len() {
                    let mut entry = zip.by_index(i).map_err(|err| {
                        ApiError::bad_request(format!("failed reading downloaded zip entry: {err}"))
                    })?;
                    if entry.is_dir() {
                        continue;
                    }
                    if entry.name().to_ascii_lowercase().ends_with(".knxprod") {
                        let mut inner = Vec::new();
                        entry.read_to_end(&mut inner).map_err(|err| {
                            ApiError::bad_request(format!(
                                "failed extracting nested .knxprod: {err}"
                            ))
                        })?;
                        return wkx_catalog::parse_knxprod(std::io::Cursor::new(inner))
                            .map_err(ApiError::from);
                    }
                }
            }
            Err(ApiError::from(direct_err))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mdt_catalog_html_and_merges_duplicate_urls() {
        let html = r#"
        <table>
          <tr>
            <td class="seriesname">Switch Actuators AKI industry</td>
            <td headers="col-categorytitle-6" class="categorytitle"><span>Productdatabase ETS5/6</span><br /><small>from ETS5.7x</small></td>
            <td headers="col-series-6">.04</td>
            <td headers="col-date-6">12/22</td>
            <td headers="col-version-6" class="dltitle">V3.2d</td>
            <td headers="col-dltitle-6" class="dllink"><a target="_blank" href="/fileadmin/user_upload/user_upload/download/MDT_KP_AKI_AKS_03_Switch_Actuator_V32d.knxprod">knxprod</a></td>
          </tr>
          <tr>
            <td class="seriesname">Switch Actuators AKS</td>
            <td headers="col-categorytitle-7" class="categorytitle"><span>Productdatabase ETS5/6</span></td>
            <td headers="col-series-7">.03</td>
            <td headers="col-date-7">12/22</td>
            <td headers="col-version-7" class="dltitle">V3.2d</td>
            <td headers="col-dltitle-7" class="dllink"><a target="_blank" href="/fileadmin/user_upload/user_upload/download/MDT_KP_AKI_AKS_03_Switch_Actuator_V32d.knxprod">knxprod</a></td>
          </tr>
          <tr>
            <td class="seriesname">Presence Detector MR16 360&deg;</td>
            <td headers="col-categorytitle-8" class="categorytitle"><span>Productdatabase ETS5/6</span></td>
            <td headers="col-series-8">.03</td>
            <td headers="col-date-8">05/24</td>
            <td headers="col-version-8" class="dltitle">V4.4</td>
            <td headers="col-dltitle-8" class="dllink"><a href="/fileadmin/download/MDT_KP_SCN_BMR_03.knxprod">knxprod</a></td>
          </tr>
        </table>
        "#;

        let entries = parse_mdt_catalog_html(html);
        assert_eq!(entries.len(), 2);

        assert_eq!(entries[0].source, "mdt");
        assert_eq!(
            entries[0].name,
            "Switch Actuators AKI industry / Switch Actuators AKS"
        );
        assert_eq!(
            entries[0].download_url,
            "https://www.mdt.de/fileadmin/user_upload/user_upload/download/MDT_KP_AKI_AKS_03_Switch_Actuator_V32d.knxprod"
        );
        assert_eq!(entries[0].version.as_deref(), Some("V3.2d"));
        assert_eq!(entries[0].release_date.as_deref(), Some("12/22"));

        assert_eq!(entries[1].name, "Presence Detector MR16 360°");
        assert_eq!(entries[1].file_name, "MDT_KP_SCN_BMR_03.knxprod");
    }

    #[tokio::test]
    async fn rejects_non_http_download_urls() {
        let client = build_http_client();
        let err = download_and_parse_knxprod(&client, "file:///etc/passwd")
            .await
            .expect_err("non-http URL should be rejected");
        let _ = err;
    }
}
