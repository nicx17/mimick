//! Offline mode state, metadata cache facade, and per-album offline pinning.

pub mod metadata;
pub mod pinned;
mod sync;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gettextrs::gettext;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::api_client::{
    AssetDetails, ImmichApiClient, LibraryAlbum, LibraryAsset, MapMarker, ThumbnailSize,
};
use crate::app_context::AppContext;
use crate::queue_manager::QueueManager;

pub use metadata::CachedMonth;
pub use pinned::{PinnedAlbumManifest, assets_for_month, months_from_assets};

/// Combined offline state observed by the UI and background services.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OfflineSnapshot {
    /// True when the user explicitly switched on Offline Mode.
    pub manual: bool,
    /// True when the server could not be reached automatically.
    pub auto_offline: bool,
}

impl OfflineSnapshot {
    pub fn is_offline(self) -> bool {
        self.manual || self.auto_offline
    }
}

/// Download/availability state of a single pinned offline album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfflineAlbumStatus {
    NotPinned,
    Syncing { done: usize, total: usize },
    Ready { asset_count: usize },
    Error(String),
}

/// Coordinates manual/automatic offline mode and per-album offline pinning.
pub struct OfflineManager {
    state: watch::Sender<OfflineSnapshot>,
    statuses: Mutex<HashMap<String, OfflineAlbumStatus>>,
    pinned_ids: Mutex<HashSet<String>>,
    albums_version: watch::Sender<u64>,
    active_syncs: Mutex<HashMap<String, CancellationToken>>,
    paused_queue_for_offline: AtomicBool,
}

impl OfflineManager {
    pub fn new() -> Self {
        let (initial_ids, initial_statuses) = load_initial_pinned_state();
        let (state, _) = watch::channel(OfflineSnapshot::default());
        let (albums_version, _) = watch::channel(0_u64);
        Self {
            state,
            statuses: Mutex::new(initial_statuses),
            pinned_ids: Mutex::new(initial_ids),
            albums_version,
            active_syncs: Mutex::new(HashMap::new()),
            paused_queue_for_offline: AtomicBool::new(false),
        }
    }

    pub fn snapshot(&self) -> OfflineSnapshot {
        *self.state.borrow()
    }

    pub fn is_offline(&self) -> bool {
        self.snapshot().is_offline()
    }

    pub fn is_manual_offline(&self) -> bool {
        self.snapshot().manual
    }

    pub fn subscribe(&self) -> watch::Receiver<OfflineSnapshot> {
        self.state.subscribe()
    }

    pub fn subscribe_albums(&self) -> watch::Receiver<u64> {
        self.albums_version.subscribe()
    }

    /// Toggle manual Offline Mode, short-circuiting network requests and pausing uploads.
    pub fn set_manual_offline(
        &self,
        enabled: bool,
        api: &ImmichApiClient,
        queue_manager: &QueueManager,
    ) {
        api.set_manual_offline(enabled);
        self.state.send_if_modified(|snap| {
            if snap.manual == enabled {
                return false;
            }
            snap.manual = enabled;
            if !enabled {
                snap.auto_offline = false;
            }
            true
        });
        if enabled {
            if !queue_manager.is_paused() {
                queue_manager.set_paused(true, Some(gettext("Offline Mode")));
                self.paused_queue_for_offline.store(true, Ordering::Relaxed);
            }
        } else if self.paused_queue_for_offline.swap(false, Ordering::Relaxed) {
            queue_manager.set_paused(false, None);
        }
    }

    /// Record automatic server reachability changes (ignored while manual offline is active).
    pub fn set_auto_offline(&self, offline: bool) {
        self.state.send_if_modified(|snap| {
            if snap.manual || snap.auto_offline == offline {
                return false;
            }
            snap.auto_offline = offline;
            true
        });
    }

    pub fn is_album_pinned(&self, album_id: &str) -> bool {
        self.pinned_ids.lock().contains(album_id)
    }

    pub fn pinned_album_ids(&self) -> HashSet<String> {
        self.pinned_ids.lock().clone()
    }

    pub fn album_status(&self, album_id: &str) -> OfflineAlbumStatus {
        self.statuses
            .lock()
            .get(album_id)
            .cloned()
            .unwrap_or(OfflineAlbumStatus::NotPinned)
    }

    pub(super) fn set_album_status(&self, album_id: &str, status: OfflineAlbumStatus) {
        self.statuses.lock().insert(album_id.to_string(), status);
        self.bump_albums_version();
    }

    fn bump_albums_version(&self) {
        self.albums_version.send_modify(|v| *v = v.wrapping_add(1));
    }

    /// Start downloading/refreshing `album` for offline access.
    pub fn start_pin_album(&self, ctx: Arc<AppContext>, album: LibraryAlbum) {
        let album_id = album.id.clone();
        self.pinned_ids.lock().insert(album_id.clone());
        let cancel = CancellationToken::new();
        {
            let mut syncs = self.active_syncs.lock();
            if let Some(prev) = syncs.insert(album_id.clone(), cancel.clone()) {
                prev.cancel();
            }
        }
        self.bump_albums_version();
        tokio::spawn(sync::sync_pinned_album(ctx, album, cancel));
    }

    /// Cancel any active sync and remove the album's offline copy (GC unreferenced media).
    pub fn unpin_album(&self, album_id: &str) {
        if let Some(token) = self.active_syncs.lock().remove(album_id) {
            token.cancel();
        }
        self.pinned_ids.lock().remove(album_id);
        self.statuses.lock().remove(album_id);
        self.bump_albums_version();
        let id = album_id.to_string();
        tokio::task::spawn_blocking(move || {
            if let Some(root) = pinned::offline_root() {
                pinned::remove_manifest_and_gc(&root, &id);
            }
        });
    }

    /// Cancel all active syncs and clear every pinned offline album from `<cache_dir>/offline/`.
    pub async fn clear_all_pinned(&self) -> Result<(), String> {
        for (_, token) in self.active_syncs.lock().drain() {
            token.cancel();
        }
        self.pinned_ids.lock().clear();
        self.statuses.lock().clear();
        self.bump_albums_version();
        tokio::task::spawn_blocking(pinned::clear_all_blocking)
            .await
            .map_err(|err| err.to_string())?
    }

    /// Trigger incremental background refresh for all pinned albums when online and caching is on.
    pub fn trigger_background_refresh(&self, ctx: Arc<AppContext>) {
        if !crate::cache_manager::is_enabled() {
            return;
        }
        tokio::spawn(sync::sync_all_pinned_albums(ctx));
    }

    /// Lookup a thumbnail from the pinned offline store (checking exact bucket then Preview).
    pub fn pinned_thumb_path(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
        edited: bool,
    ) -> Option<PathBuf> {
        let root = pinned::active_offline_root()?;
        let exact = pinned::thumb_path(&root, asset_id, size, edited);
        if exact.exists() {
            return Some(exact);
        }
        if size != ThumbnailSize::Preview {
            let fallback = pinned::thumb_path(&root, asset_id, ThumbnailSize::Preview, edited);
            if fallback.exists() {
                return Some(fallback);
            }
        }
        None
    }

    /// Lookup a full-resolution original from the pinned offline store.
    pub fn pinned_original_path(
        &self,
        asset_id: &str,
        filename: &str,
        edited: bool,
    ) -> Option<PathBuf> {
        let root = pinned::active_offline_root()?;
        let path = pinned::original_path(&root, asset_id, filename, edited);
        path.exists().then_some(path)
    }

    /// Lookup a downloaded video from the pinned offline store.
    pub fn pinned_video_path(&self, asset_id: &str, filename: &str) -> Option<PathBuf> {
        let root = pinned::active_offline_root()?;
        let path = pinned::video_path(&root, asset_id, filename);
        path.exists().then_some(path)
    }

    pub async fn load_pinned_manifest(&self, album_id: &str) -> Option<PinnedAlbumManifest> {
        let root = pinned::active_offline_root()?;
        let id = album_id.to_string();
        tokio::task::spawn_blocking(move || pinned::load_manifest(&root, &id))
            .await
            .ok()
            .flatten()
    }

    pub async fn load_all_pinned_albums(&self) -> Vec<LibraryAlbum> {
        let Some(root) = pinned::active_offline_root() else {
            return Vec::new();
        };
        tokio::task::spawn_blocking(move || {
            pinned::load_all_manifests(&root)
                .into_iter()
                .map(|m| m.album)
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Geotagged markers extracted from pinned offline album manifests (optionally one album).
    pub async fn load_offline_map_markers(&self, album_id: Option<String>) -> Vec<MapMarker> {
        let Some(root) = pinned::active_offline_root() else {
            return Vec::new();
        };
        tokio::task::spawn_blocking(move || offline_markers_from_root(&root, album_id.as_deref()))
            .await
            .unwrap_or_default()
    }

    /// Resolve assets by ID from pinned offline album manifests, preserving `ids` order.
    pub async fn load_pinned_assets_by_ids(&self, ids: Vec<String>) -> Vec<LibraryAsset> {
        let Some(root) = pinned::active_offline_root() else {
            return Vec::new();
        };
        tokio::task::spawn_blocking(move || {
            let mut by_id = HashMap::new();
            for manifest in pinned::load_all_manifests(&root) {
                for asset in manifest.assets {
                    by_id.entry(asset.id.clone()).or_insert(asset);
                }
            }
            ids.iter().filter_map(|id| by_id.remove(id)).collect()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn load_cached_details(&self, asset_id: &str) -> Option<AssetDetails> {
        if let Some(root) = pinned::active_offline_root() {
            let id = asset_id.to_string();
            let from_pinned = tokio::task::spawn_blocking(move || pinned::load_details(&root, &id))
                .await
                .ok()
                .flatten();
            if from_pinned.is_some() {
                return from_pinned;
            }
        }
        metadata::load_asset_details(asset_id).await
    }
}

impl Default for OfflineManager {
    fn default() -> Self {
        Self::new()
    }
}

fn load_initial_pinned_state() -> (HashSet<String>, HashMap<String, OfflineAlbumStatus>) {
    let Some(root) = pinned::offline_root() else {
        return (HashSet::new(), HashMap::new());
    };
    let mut ids = HashSet::new();
    let mut statuses = HashMap::new();
    for manifest in pinned::load_all_manifests(&root) {
        let id = manifest.album.id.clone();
        ids.insert(id.clone());
        statuses.insert(
            id,
            OfflineAlbumStatus::Ready {
                asset_count: manifest.assets.len(),
            },
        );
    }
    (ids, statuses)
}

fn offline_markers_from_root(root: &std::path::Path, album_id: Option<&str>) -> Vec<MapMarker> {
    let manifests = match album_id {
        Some(id) => pinned::load_manifest(root, id).into_iter().collect(),
        None => pinned::load_all_manifests(root),
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for manifest in manifests {
        for asset in manifest.assets {
            let Some(exif) = asset.exif_info else {
                continue;
            };
            let (Some(lat), Some(lon)) = (exif.latitude, exif.longitude) else {
                continue;
            };
            if lat.is_finite() && lon.is_finite() && seen.insert(asset.id.clone()) {
                out.push(MapMarker {
                    id: asset.id,
                    lat,
                    lon,
                    city: exif.city,
                    country: exif.country,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_snapshot_tracks_manual_and_auto() {
        let snap = OfflineSnapshot::default();
        assert!(!snap.is_offline());
        assert!(
            OfflineSnapshot {
                manual: true,
                auto_offline: false,
            }
            .is_offline()
        );
        assert!(
            OfflineSnapshot {
                manual: false,
                auto_offline: true,
            }
            .is_offline()
        );
    }
}
