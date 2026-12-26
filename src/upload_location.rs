//! Automatic location tagging for uploads: device-location caching, local EXIF fast-path,
//! and resolution of global vs. per-folder location rules.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::app_context::AppContext;
use crate::config::{FolderRules, ResolvedFolderLocation, watch_entry_for_album_target};
use crate::library::{GeoPoint, background_position, current_position};

/// Coordinates captured at enqueue time and applied to the asset after upload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UploadLocation {
    pub latitude: f64,
    pub longitude: f64,
    /// When false (default), only apply if the asset has no GPS coordinates after extraction.
    #[serde(default)]
    pub overwrite_existing: bool,
}

impl UploadLocation {
    pub fn from_point(point: GeoPoint, overwrite_existing: bool) -> Self {
        Self {
            latitude: point.lat,
            longitude: point.lon,
            overwrite_existing,
        }
    }
}

/// Radius around `(0, 0)` treated as "Null Island" (missing GPS from broken/uninitialized devices).
const NULL_ISLAND_EPSILON: f64 = 1e-6;
/// Reuse a recent device GPS fix for burst uploads before querying the portal again.
const FIX_TTL: Duration = Duration::from_secs(120);
/// After a portal error or denial, fail fast for this window so uploads never stall.
const FAILURE_COOLDOWN: Duration = Duration::from_secs(180);
/// Upper bound for a headless background location request.
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(10);

/// True when `(lat, lon)` is a valid WGS84 coordinate and not `(0.0, 0.0)` ("Null Island").
pub fn is_valid_non_null_island(lat: f64, lon: f64) -> bool {
    GeoPoint::new(lat, lon).is_some()
        && !(lat.abs() < NULL_ISLAND_EPSILON && lon.abs() < NULL_ISLAND_EPSILON)
}

/// Fast local EXIF check: true when `nom-exif` finds valid non-Null-Island GPS coordinates.
///
/// Formats `nom-exif` cannot read (such as camera RAWs or XMP sidecars) return `false` here
/// and are still protected by the server-side `exifInfo` check before tagging.
pub fn local_file_has_valid_gps(path: &Path) -> bool {
    let Some(exif) = crate::library::local_exif::read_exif(path) else {
        return false;
    };
    exif.latitude
        .zip(exif.longitude)
        .is_some_and(|(lat, lon)| is_valid_non_null_island(lat, lon))
}

#[derive(Default)]
struct ProviderState {
    cached: Option<(GeoPoint, Instant)>,
    failed_until: Option<Instant>,
}

impl ProviderState {
    fn valid_cached(&self, now: Instant) -> Option<GeoPoint> {
        let (point, fetched_at) = self.cached?;
        (now.saturating_duration_since(fetched_at) < FIX_TTL).then_some(point)
    }

    fn in_cooldown(&self, now: Instant) -> bool {
        self.failed_until.is_some_and(|until| now < until)
    }

    fn record_success(&mut self, point: GeoPoint, now: Instant) {
        self.cached = Some((point, now));
        self.failed_until = None;
    }

    fn record_failure(&mut self, now: Instant) {
        self.failed_until = Some(now + FAILURE_COOLDOWN);
    }
}

/// Shared, single-flight device location cache with failure cooldown for background uploads.
#[derive(Default)]
pub struct LocationProvider {
    state: Mutex<ProviderState>,
}

impl LocationProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return a cached or freshly queried device position, or `None` if unavailable.
    pub async fn current_device_location(&self) -> Option<GeoPoint> {
        let mut state = self.state.lock().await;
        let now = Instant::now();
        if let Some(point) = state.valid_cached(now) {
            return Some(point);
        }
        if state.in_cooldown(now) {
            log::debug!("Skipping device location lookup during failure cooldown");
            return None;
        }
        match background_position(BACKGROUND_TIMEOUT).await {
            Ok(point) if is_valid_non_null_island(point.lat, point.lon) => {
                state.record_success(point, Instant::now());
                log::debug!("Captured device upload location: {}", point.display());
                Some(point)
            }
            Ok(point) => {
                log::warn!(
                    "Ignoring Null Island device location ({}, {})",
                    point.lat,
                    point.lon
                );
                state.record_failure(Instant::now());
                None
            }
            Err(err) => {
                log::warn!("Device location unavailable for upload tagging: {}", err);
                state.record_failure(Instant::now());
                None
            }
        }
    }

    /// Prime XDG Location portal consent from an active window and warm the cache.
    pub async fn prime_with_window(
        &self,
        window: &impl gtk::prelude::IsA<gtk::Window>,
    ) -> Result<GeoPoint, String> {
        self.clear_cooldown().await;
        let point = current_position(window).await?;
        if is_valid_non_null_island(point.lat, point.lon) {
            self.state
                .lock()
                .await
                .record_success(point, Instant::now());
        }
        Ok(point)
    }

    /// Clear any active failure cooldown (e.g. when the user toggles location tagging back on).
    pub async fn clear_cooldown(&self) {
        self.state.lock().await.failed_until = None;
    }
}

/// Resolve the upload location to attach to a watched-folder file task.
pub async fn resolve_for_watch_file(
    ctx: &AppContext,
    path: &Path,
    rules: &FolderRules,
    allow_device: bool,
) -> Option<UploadLocation> {
    let global_enabled = ctx.config.read().data.auto_tag_upload_location;
    let resolved = rules.resolve_location(global_enabled, allow_device);
    resolve_policy(ctx, path, resolved).await
}

/// Resolve the upload location for a manual upload (Upload button, drag-drop, staging, stack).
///
/// If uploading into an album that has a linked watch folder configured with a fixed location,
/// that linked folder's fixed location is used; otherwise the device's current location is used
/// (when the global auto-tag toggle is enabled).
pub async fn resolve_for_manual_upload(
    ctx: &AppContext,
    path: &Path,
    album: Option<&(String, String)>,
) -> Option<UploadLocation> {
    let global_enabled = ctx.config.read().data.auto_tag_upload_location;
    if !global_enabled {
        return None;
    }
    let linked_fixed = album.and_then(|(id, name)| {
        let entries = ctx.live_watch_paths.lock();
        let entry = watch_entry_for_album_target(id, name, &entries)?;
        match entry.rules().resolve_location(true, false) {
            ResolvedFolderLocation::Fixed {
                latitude,
                longitude,
                overwrite_existing,
            } => Some(ResolvedFolderLocation::Fixed {
                latitude,
                longitude,
                overwrite_existing,
            }),
            _ => None,
        }
    });
    let policy = linked_fixed.unwrap_or(ResolvedFolderLocation::Device {
        overwrite_existing: false,
    });
    resolve_policy(ctx, path, policy).await
}

async fn resolve_policy(
    ctx: &AppContext,
    path: &Path,
    policy: ResolvedFolderLocation,
) -> Option<UploadLocation> {
    let overwrite = match &policy {
        ResolvedFolderLocation::None => return None,
        ResolvedFolderLocation::Device { overwrite_existing }
        | ResolvedFolderLocation::Fixed {
            overwrite_existing, ..
        } => *overwrite_existing,
    };
    if !overwrite && local_gps_exists_async(path).await {
        log::debug!(
            "Skipping auto-location tagging (local EXIF already has GPS): {}",
            path.display()
        );
        return None;
    }
    match policy {
        ResolvedFolderLocation::None => None,
        ResolvedFolderLocation::Fixed {
            latitude,
            longitude,
            overwrite_existing,
        } => Some(UploadLocation {
            latitude,
            longitude,
            overwrite_existing,
        }),
        ResolvedFolderLocation::Device { overwrite_existing } => ctx
            .location_provider
            .current_device_location()
            .await
            .map(|point| UploadLocation::from_point(point, overwrite_existing)),
    }
}

async fn local_gps_exists_async(path: &Path) -> bool {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || local_file_has_valid_gps(&owned))
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_non_null_island_filters_zero_and_invalid() {
        assert!(is_valid_non_null_island(35.6762, 139.6503));
        assert!(is_valid_non_null_island(-33.8688, 151.2093));
        assert!(!is_valid_non_null_island(0.0, 0.0));
        assert!(!is_valid_non_null_island(1e-8, -1e-8));
        assert!(!is_valid_non_null_island(95.0, 10.0));
        assert!(!is_valid_non_null_island(f64::NAN, 10.0));
    }

    #[test]
    fn provider_state_caches_within_ttl_and_honors_cooldown() {
        let mut state = ProviderState::default();
        let t0 = Instant::now();
        let point = GeoPoint::new(48.8566, 2.3522).unwrap();

        state.record_success(point, t0);
        assert_eq!(
            state.valid_cached(t0 + Duration::from_secs(30)),
            Some(point)
        );
        assert_eq!(state.valid_cached(t0 + FIX_TTL), None);

        state.record_failure(t0);
        assert!(state.in_cooldown(t0 + Duration::from_secs(60)));
        assert!(!state.in_cooldown(t0 + FAILURE_COOLDOWN));

        state.record_success(point, t0 + Duration::from_secs(10));
        assert!(!state.in_cooldown(t0 + Duration::from_secs(11)));
    }

    #[test]
    fn upload_location_round_trips_json_with_default_overwrite_false() {
        let parsed: UploadLocation =
            serde_json::from_str(r#"{"latitude": 35.68, "longitude": 139.65}"#).unwrap();
        assert!(!parsed.overwrite_existing);
        let with_overwrite = UploadLocation {
            latitude: 35.68,
            longitude: 139.65,
            overwrite_existing: true,
        };
        let json = serde_json::to_string(&with_overwrite).unwrap();
        assert_eq!(
            serde_json::from_str::<UploadLocation>(&json).unwrap(),
            with_overwrite
        );
    }
}
