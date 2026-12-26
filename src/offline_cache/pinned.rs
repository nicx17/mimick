//! Pinned offline album storage under `<cache_dir>/offline/`.
//!
//! Lives inside the app's cache directory so external cache clearing removes it,
//! while remaining excluded from in-app Clear Cache and LRU pruning. Assets shared
//! across multiple pinned albums are deduplicated by asset ID and garbage-collected
//! only when no pinned album references them.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api_client::{AssetDetails, LibraryAlbum, LibraryAsset, ThumbnailSize};

use super::metadata::CachedMonth;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedAlbumManifest {
    pub album: LibraryAlbum,
    pub assets: Vec<LibraryAsset>,
    #[serde(default)]
    pub updated_at_secs: u64,
}

pub fn offline_root() -> Option<PathBuf> {
    crate::profile::cache_dir().map(|dir| dir.join("offline"))
}

/// Offline directory when disk caching is enabled; `None` in cacheless mode.
pub fn active_offline_root() -> Option<PathBuf> {
    if !crate::cache_manager::is_enabled() {
        return None;
    }
    offline_root()
}

pub fn album_manifest_path(root: &Path, album_id: &str) -> PathBuf {
    root.join("albums")
        .join(format!("{}.json", sanitize_id(album_id)))
}

pub fn thumb_path(root: &Path, asset_id: &str, size: ThumbnailSize, edited: bool) -> PathBuf {
    let size_tag = match size {
        ThumbnailSize::Thumbnail => "thumb",
        ThumbnailSize::Preview => "preview",
        ThumbnailSize::Fullsize => "fullsize",
    };
    let suffix = if edited { "_edited" } else { "" };
    root.join("assets")
        .join(format!("{}_{}{}", sanitize_id(asset_id), size_tag, suffix))
}

pub fn original_path(root: &Path, asset_id: &str, filename: &str, edited: bool) -> PathBuf {
    let id = sanitize_id(asset_id);
    if edited {
        return root.join("assets").join(format!("{id}_orig_edited"));
    }
    let ext = sanitized_extension(filename);
    if ext.is_empty() {
        root.join("assets").join(format!("{id}_orig"))
    } else {
        root.join("assets").join(format!("{id}_orig.{ext}"))
    }
}

pub fn video_path(root: &Path, asset_id: &str, filename: &str) -> PathBuf {
    let id = sanitize_id(asset_id);
    let ext = sanitized_extension(filename);
    if ext.is_empty() {
        root.join("assets").join(format!("{id}_video"))
    } else {
        root.join("assets").join(format!("{id}_video.{ext}"))
    }
}

pub fn details_path(root: &Path, asset_id: &str) -> PathBuf {
    root.join("details")
        .join(format!("{}.json", sanitize_id(asset_id)))
}

pub fn save_manifest(root: &Path, manifest: &PinnedAlbumManifest) -> Result<(), String> {
    let path = album_manifest_path(root, &manifest.album.id);
    let bytes = serde_json::to_vec(manifest).map_err(|err| err.to_string())?;
    crate::util::atomic_write(&path, &bytes).map_err(|err| err.to_string())
}

pub fn load_manifest(root: &Path, album_id: &str) -> Option<PinnedAlbumManifest> {
    let path = album_manifest_path(root, album_id);
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn load_all_manifests(root: &Path) -> Vec<PinnedAlbumManifest> {
    let dir = root.join("albums");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("json") {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(manifest) = serde_json::from_slice::<PinnedAlbumManifest>(&bytes)
        {
            out.push(manifest);
        }
    }
    out
}

pub fn load_details(root: &Path, asset_id: &str) -> Option<AssetDetails> {
    let bytes = std::fs::read(details_path(root, asset_id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_details(root: &Path, asset_id: &str, details: &AssetDetails) -> Result<(), String> {
    let bytes = serde_json::to_vec(details).map_err(|err| err.to_string())?;
    crate::util::atomic_write(&details_path(root, asset_id), &bytes).map_err(|err| err.to_string())
}

pub fn remove_manifest_and_gc(root: &Path, album_id: &str) {
    let path = album_manifest_path(root, album_id);
    let _ = std::fs::remove_file(path);
    gc_unreferenced_assets(root);
}

/// Delete any cached offline asset or details file not referenced by any remaining pinned album.
pub fn gc_unreferenced_assets(root: &Path) {
    let kept: HashSet<String> = load_all_manifests(root)
        .into_iter()
        .flat_map(|manifest| {
            let cover = manifest.album.thumbnail_asset_id;
            manifest
                .assets
                .into_iter()
                .map(|a| sanitize_id(&a.id))
                .chain(cover.map(|id| sanitize_id(&id)))
        })
        .collect();
    prune_dir_unreferenced(&root.join("assets"), &kept, asset_prefix_id);
    prune_dir_unreferenced(&root.join("details"), &kept, details_file_id);
}

fn prune_dir_unreferenced(dir: &Path, kept: &HashSet<String>, extract: fn(&str) -> Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
            continue;
        };
        if let Some(id) = extract(name)
            && !kept.contains(id)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn asset_prefix_id(name: &str) -> Option<&str> {
    name.split_once('_').map(|(id, _)| id)
}

fn details_file_id(name: &str) -> Option<&str> {
    name.strip_suffix(".json")
}

/// Total bytes and album count under `<cache_dir>/offline/`. Call from `spawn_blocking`.
pub fn storage_stats_blocking() -> (u64, usize) {
    let Some(root) = offline_root() else {
        return (0, 0);
    };
    let count = load_all_manifests(&root).len();
    let bytes = dir_size(&root);
    (bytes, count)
}

/// Remove every pinned offline album and its downloaded media. Call from `spawn_blocking`.
pub fn clear_all_blocking() -> Result<(), String> {
    let Some(root) = offline_root() else {
        return Ok(());
    };
    if !root.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&root).map_err(|err| format!("{}: {err}", root.display()))
}

/// Group a pinned album's assets into synthetic timeline month buckets matching Immich's format.
pub fn months_from_assets(assets: &[LibraryAsset], newest_first: bool) -> Vec<CachedMonth> {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for asset in assets {
        let key = month_bucket_key(asset);
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut months: Vec<CachedMonth> = counts
        .into_iter()
        .map(|(key, count)| CachedMonth { key, count })
        .collect();
    if newest_first {
        months.reverse();
    }
    months
}

/// Return the assets belonging to `month_key` from a pinned album, ordered by date.
pub fn assets_for_month(
    assets: &[LibraryAsset],
    month_key: &str,
    newest_first: bool,
) -> Vec<LibraryAsset> {
    let mut matched: Vec<LibraryAsset> = assets
        .iter()
        .filter(|asset| month_bucket_key(asset) == month_key)
        .cloned()
        .collect();
    matched.sort_by(|a, b| {
        let ka = sort_date(a);
        let kb = sort_date(b);
        if newest_first { kb.cmp(ka) } else { ka.cmp(kb) }
    });
    matched
}

fn sort_date(asset: &LibraryAsset) -> &str {
    asset
        .local_date_time
        .as_deref()
        .unwrap_or(&asset.created_at)
}

fn month_bucket_key(asset: &LibraryAsset) -> String {
    let date = sort_date(asset);
    if date.len() >= 7 {
        format!("{}-01T00:00:00.000Z", &date[..7])
    } else {
        "1970-01-01T00:00:00.000Z".to_string()
    }
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0_u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(dir_size(&entry.path()));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn sanitized_extension(filename: &str) -> String {
    Path::new(filename)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(|ext| {
            ext.chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_album(id: &str, name: &str) -> LibraryAlbum {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "albumName": name,
            "assetCount": 1,
            "albumThumbnailAssetId": "a1",
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }))
        .unwrap()
    }

    fn sample_asset(id: &str, date: &str) -> LibraryAsset {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "originalFileName": format!("{id}.jpg"),
            "originalMimeType": "image/jpeg",
            "fileCreatedAt": date,
            "type": "IMAGE",
            "thumbhash": null,
            "width": 100,
            "height": 100,
            "localDateTime": date
        }))
        .unwrap()
    }

    #[test]
    fn gc_keeps_shared_assets_and_removes_orphans() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let shared = sample_asset("shared-1", "2026-05-10T10:00:00Z");
        let only_a = sample_asset("only-a", "2026-05-11T10:00:00Z");

        save_manifest(
            root,
            &PinnedAlbumManifest {
                album: sample_album("alb-a", "A"),
                assets: vec![shared.clone(), only_a.clone()],
                updated_at_secs: 1,
            },
        )
        .unwrap();
        save_manifest(
            root,
            &PinnedAlbumManifest {
                album: sample_album("alb-b", "B"),
                assets: vec![shared.clone()],
                updated_at_secs: 1,
            },
        )
        .unwrap();

        let shared_thumb = thumb_path(root, "shared-1", ThumbnailSize::Preview, false);
        let only_a_thumb = thumb_path(root, "only-a", ThumbnailSize::Preview, false);
        crate::util::atomic_write(&shared_thumb, b"img").unwrap();
        crate::util::atomic_write(&only_a_thumb, b"img").unwrap();

        remove_manifest_and_gc(root, "alb-a");
        assert!(shared_thumb.exists());
        assert!(!only_a_thumb.exists());
    }

    #[test]
    fn months_and_assets_group_and_sort_cleanly() {
        let assets = vec![
            sample_asset("a1", "2026-01-10T10:00:00Z"),
            sample_asset("a2", "2026-03-02T10:00:00Z"),
            sample_asset("a3", "2026-03-15T10:00:00Z"),
        ];
        let months = months_from_assets(&assets, true);
        assert_eq!(months.len(), 2);
        assert_eq!(months[0].key, "2026-03-01T00:00:00.000Z");
        assert_eq!(months[0].count, 2);
        let march = assets_for_month(&assets, "2026-03-01T00:00:00.000Z", true);
        assert_eq!(march[0].id, "a3");
        assert_eq!(march[1].id, "a2");
    }
}
