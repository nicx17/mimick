//! Upload-related helper functions: MIME detection, timezone fixup, file timestamps.
//!
//! Pure utility functions shared by the upload pipeline. Includes IANA
//! timezone resolution from `/etc/localtime` or `$TZ`, ISO 8601
//! formatting, and filesystem timestamp normalization.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{SecondsFormat, TimeZone, Utc};
use reqwest::Client;

use crate::upload_location::{UploadLocation, is_valid_non_null_island};

/// Resolve the standard MIME type for a given local file path.
pub(super) fn mime_for_path(path: &Path) -> &'static str {
    crate::media_kinds::mime_for_path(path)
}

/// Send PATCH (Immich v4+) with PUT fallback (Immich v3) to `/api/assets`.
async fn patch_or_put_assets(
    client: &Client,
    api_key: &str,
    custom_headers: &[(String, String)],
    base_url: &str,
    body: &serde_json::Value,
) -> Result<reqwest::Response, reqwest::Error> {
    let url = format!("{base_url}/api/assets");
    let send = |method: reqwest::Method| {
        let mut req = client
            .request(method, &url)
            .header("x-api-key", api_key)
            .header("Accept", "application/json");
        for (name, val) in custom_headers {
            req = req.header(name, val);
        }
        req.json(body).send()
    };
    match send(reqwest::Method::PATCH).await {
        Ok(resp) if matches!(resp.status().as_u16(), 404 | 405) => send(reqwest::Method::PUT).await,
        other => other,
    }
}

/// Make a PATCH (Immich v4+) or fallback PUT (Immich v3) request to update an asset's timezone.
pub(super) async fn apply_asset_timezone_fixup(
    client: &Client,
    api_key: &str,
    custom_headers: &[(String, String)],
    base_url: &str,
    asset_id: &str,
    time_zone: &str,
) {
    let body = serde_json::json!({
        "ids": [asset_id],
        "timeZone": time_zone,
    });
    match patch_or_put_assets(client, api_key, custom_headers, base_url, &body).await {
        Ok(resp) if resp.status().is_success() => {
            log::debug!("Updated timezone for asset {} to {}", asset_id, time_zone);
        }
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            log::warn!(
                "Uploaded asset {} but failed to update timezone [{}]: {}",
                asset_id,
                status,
                body
            );
        }
        Err(e) => {
            log::warn!(
                "Uploaded asset {} but timezone update request failed: {}",
                asset_id,
                e
            );
        }
    }
}

/// Retrieve and normalize the creation and modification timestamps of a local file.
pub(super) fn file_timestamps(meta: &std::fs::Metadata) -> (u64, u64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let created = meta.created().ok().and_then(system_time_to_unix_secs);
    let modified = meta.modified().ok().and_then(system_time_to_unix_secs);
    let (created, modified) = normalize_file_timestamps(created, modified, now);

    (created, modified)
}

/// Convert a standard `SystemTime` to standard unix epoch seconds.
pub(super) fn system_time_to_unix_secs(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Coalesce and normalize creation/modification timestamps using standard rules.
pub(super) fn normalize_file_timestamps(
    created: Option<u64>,
    modified: Option<u64>,
    now: u64,
) -> (u64, u64) {
    // Birth time is frequently the copy/import time on Linux and for moved files.
    // Use the earliest available filesystem timestamp as the asset creation time so
    // Immich's timeline is closer to the media's original timestamp.
    let created = match (created, modified) {
        (Some(created), Some(modified)) => created.min(modified),
        (Some(created), None) => created,
        (None, Some(modified)) => modified,
        (None, None) => now,
    };

    let modified = modified.unwrap_or(created);

    (created, modified)
}

/// Convert standard unix epoch seconds to standard UTC ISO 8601 formatted string.
pub(super) fn unix_to_utc_iso8601(secs: u64) -> String {
    Utc.timestamp_opt(secs as i64, 0)
        .single()
        .map(|dt| dt.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000+00:00".to_string())
}

/// Resolve the user's current local timezone name (IANA format) from system files or environment.
pub(crate) fn local_timezone_name() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim().trim_start_matches(':');
        if looks_like_iana_timezone(tz) {
            return Some(tz.to_string());
        }
    }

    if let Ok(target) = std::fs::read_link("/etc/localtime")
        && let Some(path) = target.to_str()
        && let Some((_, tz)) = path.split_once("/zoneinfo/")
        && looks_like_iana_timezone(tz)
    {
        return Some(tz.to_string());
    }

    if let Ok(tz) = std::fs::read_to_string("/etc/timezone") {
        let tz = tz.trim();
        if looks_like_iana_timezone(tz) {
            return Some(tz.to_string());
        }
    }

    None
}

/// Check if the timezone name string strictly matches IANA zone style.
pub(super) fn looks_like_iana_timezone(value: &str) -> bool {
    !value.is_empty() && value.contains('/') && !value.contains(' ')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetGpsState {
    HasValidGps,
    MissingGps,
    ExifNotReady,
    FetchFailed,
}

struct LocationPatchCtx<'a> {
    client: &'a Client,
    api_key: &'a str,
    custom_headers: &'a [(String, String)],
    base_url: &'a str,
    asset_id: &'a str,
    location: &'a UploadLocation,
}

/// Apply post-upload GPS coordinates to a newly uploaded asset.
///
/// When `overwrite_existing` is false (default), waits briefly for Immich's async
/// metadata-extraction job so GPS extracted from RAW files or XMP sidecars is preserved.
pub(super) async fn apply_asset_location_tag(
    client: &Client,
    api_key: &str,
    custom_headers: &[(String, String)],
    base_url: &str,
    asset_id: &str,
    location: &UploadLocation,
) {
    let ctx = LocationPatchCtx {
        client,
        api_key,
        custom_headers,
        base_url,
        asset_id,
        location,
    };
    if location.overwrite_existing {
        apply_overwrite_location(&ctx).await;
    } else {
        apply_missing_location(&ctx).await;
    }
}

async fn apply_overwrite_location(ctx: &LocationPatchCtx<'_>) {
    for delay_secs in [2_u64, 8] {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        send_asset_location_patch(ctx).await;
    }
}

async fn apply_missing_location(ctx: &LocationPatchCtx<'_>) {
    let mut saw_exif_null = false;
    for delay_secs in [3_u64, 7, 15] {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        match fetch_asset_gps_state(ctx).await {
            AssetGpsState::HasValidGps => {
                log::debug!(
                    "Asset {} already has GPS coordinates on server; keeping existing location",
                    ctx.asset_id
                );
                return;
            }
            AssetGpsState::MissingGps => {
                send_asset_location_patch(ctx).await;
                return;
            }
            AssetGpsState::ExifNotReady => saw_exif_null = true,
            AssetGpsState::FetchFailed => saw_exif_null = false,
        }
    }
    if saw_exif_null {
        send_asset_location_patch(ctx).await;
    }
}

async fn fetch_asset_gps_state(ctx: &LocationPatchCtx<'_>) -> AssetGpsState {
    let url = format!("{}/api/assets/{}", ctx.base_url, ctx.asset_id);
    let mut req = ctx
        .client
        .get(&url)
        .header("x-api-key", ctx.api_key)
        .header("Accept", "application/json");
    for (name, val) in ctx.custom_headers {
        req = req.header(name, val);
    }
    let Ok(resp) = req.send().await else {
        return AssetGpsState::FetchFailed;
    };
    if !resp.status().is_success() {
        return AssetGpsState::FetchFailed;
    }
    match resp.json::<serde_json::Value>().await {
        Ok(json) => parse_asset_gps_state(&json),
        Err(_) => AssetGpsState::FetchFailed,
    }
}

fn parse_asset_gps_state(json: &serde_json::Value) -> AssetGpsState {
    let Some(exif) = json.get("exifInfo").and_then(serde_json::Value::as_object) else {
        return AssetGpsState::ExifNotReady;
    };
    let lat = exif.get("latitude").and_then(serde_json::Value::as_f64);
    let lon = exif.get("longitude").and_then(serde_json::Value::as_f64);
    match lat.zip(lon) {
        Some((lat, lon)) if is_valid_non_null_island(lat, lon) => AssetGpsState::HasValidGps,
        _ => AssetGpsState::MissingGps,
    }
}

async fn send_asset_location_patch(ctx: &LocationPatchCtx<'_>) {
    let body = serde_json::json!({
        "ids": [ctx.asset_id],
        "latitude": ctx.location.latitude,
        "longitude": ctx.location.longitude,
    });
    match patch_or_put_assets(
        ctx.client,
        ctx.api_key,
        ctx.custom_headers,
        ctx.base_url,
        &body,
    )
    .await
    {
        Ok(resp) if resp.status().is_success() => {
            log::debug!(
                "Tagged uploaded asset {} with location ({:.6}, {:.6})",
                ctx.asset_id,
                ctx.location.latitude,
                ctx.location.longitude
            );
        }
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            log::warn!(
                "Uploaded asset {} but failed to set location [{}]: {}",
                ctx.asset_id,
                status,
                body
            );
        }
        Err(err) => {
            log::warn!(
                "Uploaded asset {} but location update request failed: {}",
                ctx.asset_id,
                err
            );
        }
    }
}

#[cfg(test)]
mod location_tests {
    use super::*;

    #[test]
    fn parse_asset_gps_state_distinguishes_valid_missing_null_island_and_pending() {
        assert_eq!(
            parse_asset_gps_state(&serde_json::json!({
                "exifInfo": { "latitude": 35.6762, "longitude": 139.6503 }
            })),
            AssetGpsState::HasValidGps
        );
        assert_eq!(
            parse_asset_gps_state(&serde_json::json!({
                "exifInfo": { "latitude": 0.0, "longitude": 0.0 }
            })),
            AssetGpsState::MissingGps
        );
        assert_eq!(
            parse_asset_gps_state(&serde_json::json!({
                "exifInfo": { "latitude": null, "longitude": null }
            })),
            AssetGpsState::MissingGps
        );
        assert_eq!(
            parse_asset_gps_state(&serde_json::json!({ "exifInfo": null })),
            AssetGpsState::ExifNotReady
        );
        assert_eq!(
            parse_asset_gps_state(&serde_json::json!({})),
            AssetGpsState::ExifNotReady
        );
    }
}
