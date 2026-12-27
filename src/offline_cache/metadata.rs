//! On-disk JSON metadata cache under `<cache_dir>/metadata/` for offline browsing.
//!
//! Stores album lists, timeline buckets/months, paginated source results, and
//! lightbox asset details. Managed under `cache_manager::CACHE_SUBDIRS`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::api_client::{AssetDetails, LibraryAlbum, LibraryAsset};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedMonth {
    pub key: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedPage {
    assets: Vec<LibraryAsset>,
    has_more: bool,
}

fn metadata_root() -> Option<PathBuf> {
    if !crate::cache_manager::is_enabled() {
        return None;
    }
    crate::profile::cache_dir().map(|dir| dir.join("metadata"))
}

fn safe_key(raw: &str) -> String {
    blake3::hash(raw.as_bytes()).to_hex()[..32].to_string()
}

fn write_json<T: Serialize>(path: &Path, value: &T) {
    let Ok(bytes) = serde_json::to_vec(value) else {
        return;
    };
    let _ = crate::util::atomic_write(path, &bytes);
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    crate::cache_manager::mark_used(path);
    serde_json::from_slice(&bytes).ok()
}

pub fn save_albums(albums: &[LibraryAlbum]) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root.join("albums.json");
    let cloned = albums.to_vec();
    tokio::task::spawn_blocking(move || write_json(&path, &cloned));
}

pub async fn load_albums() -> Option<Vec<LibraryAlbum>> {
    let path = metadata_root()?.join("albums.json");
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

pub fn save_current_user_id(user_id: &str) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root.join("current_user.json");
    let owned = user_id.to_string();
    tokio::task::spawn_blocking(move || write_json(&path, &owned));
}

pub async fn load_current_user_id() -> Option<String> {
    let path = metadata_root()?.join("current_user.json");
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

pub fn save_timeline_buckets(scope_key: &str, months: &[CachedMonth]) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root
        .join("timeline")
        .join(safe_key(scope_key))
        .join("buckets.json");
    let cloned = months.to_vec();
    tokio::task::spawn_blocking(move || write_json(&path, &cloned));
}

pub async fn load_timeline_buckets(scope_key: &str) -> Option<Vec<CachedMonth>> {
    let path = metadata_root()?
        .join("timeline")
        .join(safe_key(scope_key))
        .join("buckets.json");
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

pub fn save_timeline_month(scope_key: &str, month_key: &str, assets: &[LibraryAsset]) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root
        .join("timeline")
        .join(safe_key(scope_key))
        .join(format!("m_{}.json", safe_key(month_key)));
    let cloned = assets.to_vec();
    tokio::task::spawn_blocking(move || write_json(&path, &cloned));
}

pub async fn load_timeline_month(scope_key: &str, month_key: &str) -> Option<Vec<LibraryAsset>> {
    let path = metadata_root()?
        .join("timeline")
        .join(safe_key(scope_key))
        .join(format!("m_{}.json", safe_key(month_key)));
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

pub fn save_source_page(scope_key: &str, page: u32, assets: &[LibraryAsset], has_more: bool) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root
        .join("pages")
        .join(format!("{}_p{page}.json", safe_key(scope_key)));
    let payload = CachedPage {
        assets: assets.to_vec(),
        has_more,
    };
    tokio::task::spawn_blocking(move || write_json(&path, &payload));
}

pub async fn load_source_page(scope_key: &str, page: u32) -> Option<(Vec<LibraryAsset>, bool)> {
    let path = metadata_root()?
        .join("pages")
        .join(format!("{}_p{page}.json", safe_key(scope_key)));
    let cached: CachedPage = tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()?;
    Some((cached.assets, cached.has_more))
}

pub fn save_asset_details(asset_id: &str, details: &AssetDetails) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root
        .join("details")
        .join(format!("{}.json", safe_key(asset_id)));
    let cloned = details.clone();
    tokio::task::spawn_blocking(move || write_json(&path, &cloned));
}

pub async fn load_asset_details(asset_id: &str) -> Option<AssetDetails> {
    let path = metadata_root()?
        .join("details")
        .join(format!("{}.json", safe_key(asset_id)));
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

pub fn save_asset_albums(asset_id: &str, albums: &[LibraryAlbum]) {
    let Some(root) = metadata_root() else {
        return;
    };
    let path = root
        .join("asset_albums")
        .join(format!("{}.json", safe_key(asset_id)));
    let cloned = albums.to_vec();
    tokio::task::spawn_blocking(move || write_json(&path, &cloned));
}

pub async fn load_asset_albums(asset_id: &str) -> Option<Vec<LibraryAlbum>> {
    let path = metadata_root()?
        .join("asset_albums")
        .join(format!("{}.json", safe_key(asset_id)));
    tokio::task::spawn_blocking(move || read_json(&path))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_and_read_json_round_trips_cached_months() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("buckets.json");
        let months = vec![
            CachedMonth {
                key: "2026-12-01T00:00:00.000Z".into(),
                count: 14,
            },
            CachedMonth {
                key: "2026-11-01T00:00:00.000Z".into(),
                count: 8,
            },
        ];
        write_json(&path, &months);
        assert_eq!(read_json::<Vec<CachedMonth>>(&path), Some(months));
    }
}
