use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::api_client::ImmichApiClient;
use crate::app_context::AppContext;
use crate::config::{FolderSyncMethod, WatchPathEntry};
use crate::library::album_sync;
use crate::sync_index::ShardedSyncIndex;

/// Parallel reconcile for each watch path entry against their remote albums.
pub(super) async fn sync_album_to_folder_entries(
    watch_paths: &[WatchPathEntry],
    app_ctx: Arc<AppContext>,
) {
    for entry in watch_paths {
        reconcile_entry(app_ctx.clone(), entry).await;
    }
}

/// Reconcile a single watch entry against its remote album: download new
/// items, trash local files removed from the album, and trash remote items
/// missing locally — gated by the entry's per-folder rules.
pub async fn reconcile_entry(app_ctx: Arc<AppContext>, entry: &WatchPathEntry) {
    if entry.uploads_to_library() {
        return;
    }

    let rules = entry.rules();
    let download_enabled = rules.sync_method != FolderSyncMethod::UploadOnly;
    if !download_enabled && !rules.delete_album_to_folder && !rules.delete_folder_to_album {
        return;
    }

    let watch_path = Path::new(entry.path()).to_path_buf();
    if !watch_path.is_dir() {
        return;
    }

    let album_name = entry
        .album_name()
        .map(ToString::to_string)
        .or_else(|| {
            watch_path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "Mimick".to_string());

    let album_id = resolve_entry_album_id(&app_ctx, entry, &album_name).await;
    let Some(album_id) = album_id else {
        return;
    };
    reconcile_album_folder(app_ctx, album_name, album_id, watch_path, rules).await;
}

async fn resolve_entry_album_id(
    app_ctx: &AppContext,
    entry: &WatchPathEntry,
    album_name: &str,
) -> Option<String> {
    if let Some(id) = configured_album_id(entry) {
        return Some(id);
    }
    match app_ctx.api_client.get_album_id_if_exists(album_name).await {
        Ok(id) => id,
        Err(err) => {
            log::warn!(
                "Album-to-folder sync could not resolve album '{}': {}",
                album_name,
                err
            );
            None
        }
    }
}

async fn reconcile_album_folder(
    app_ctx: Arc<AppContext>,
    album_name: String,
    album_id: String,
    watch_path: PathBuf,
    rules: crate::config::FolderRules,
) {
    // Per-album lock: drop the reconcile if another instance (periodic or
    // manual) is already running for this album.
    let _guard = match app_ctx.reconcile_locks.try_acquire(album_id.clone()) {
        Some(g) => g,
        None => {
            log::debug!(
                "Reconcile already in progress for album {}, skipping",
                album_id
            );
            return;
        }
    };

    let diff = match album_sync::diff_album_vs_folder(
        app_ctx.clone(),
        &album_id,
        &watch_path,
        &rules,
        false,
    )
    .await
    {
        Ok(diff) => diff,
        Err(err) => {
            log::warn!(
                "Album-to-folder sync diff failed for '{}': {}",
                album_name,
                err
            );
            return;
        }
    };

    execute_reconcile_diff(app_ctx.clone(), &album_name, &album_id, watch_path, diff).await;
}

async fn execute_reconcile_diff(
    app_ctx: Arc<AppContext>,
    album_name: &str,
    album_id: &str,
    watch_path: std::path::PathBuf,
    diff: crate::library::album_sync::AlbumDiff,
) {
    if !diff.to_download.is_empty() {
        let (downloaded, failed) = album_sync::execute_downloads(
            app_ctx.clone(),
            watch_path.clone(),
            Some(album_id.to_string()),
            Some(album_name.to_string()),
            diff.to_download,
        )
        .await;
        log::info!(
            "Album-to-folder sync for '{}' downloaded {} item(s), {} failure(s)",
            album_name,
            downloaded,
            failed
        );
    }

    if !diff.to_delete_local.is_empty() {
        let (trashed, failed) =
            album_sync::execute_local_deletions(app_ctx.clone(), diff.to_delete_local).await;
        log::info!(
            "Album-to-folder deletion sync for '{}' moved {} local item(s) to trash, {} failure(s)",
            album_name,
            trashed,
            failed
        );
    }

    if !diff.to_delete_remote.is_empty() {
        let count = diff.to_delete_remote.len();
        let trashed =
            album_sync::execute_remote_deletions(app_ctx.clone(), album_id, diff.to_delete_remote)
                .await;
        log::info!(
            "Folder-to-album deletion sync for '{}' moved {} of {} remote item(s) to Immich trash",
            album_name,
            trashed,
            count
        );
    }
}

/// Trash remote Immich assets when their corresponding local file has been removed.
pub(super) async fn trash_remote_assets_for_missing_local_files(
    watch_paths: &[WatchPathEntry],
    seen_paths: &HashSet<String>,
    sync_index: Arc<ShardedSyncIndex>,
    api_client: Arc<ImmichApiClient>,
) {
    for entry in watch_paths {
        sync_missing_files_for_entry(entry, seen_paths, &sync_index, &api_client).await;
    }
}

async fn sync_missing_files_for_entry(
    entry: &WatchPathEntry,
    seen_paths: &HashSet<String>,
    sync_index: &ShardedSyncIndex,
    api_client: &ImmichApiClient,
) {
    if entry.uploads_to_library() || !entry.rules().delete_folder_to_album {
        return;
    }
    for (path, record) in sync_index.records_under_path(Path::new(entry.path())) {
        if seen_paths.contains(&path) {
            continue;
        }
        let album_name = missing_file_album_name(entry, &path, &record.album_name);
        let album_id = configured_album_id(entry).or(record.album_id);
        let album_id = match album_id {
            Some(id) => id,
            None => match api_client.get_album_id_if_exists(&album_name).await {
                Ok(Some(id)) => id,
                Ok(None) => continue,
                Err(err) => {
                    log::warn!(
                        "Startup deletion sync could not resolve album '{}': {}",
                        album_name,
                        err
                    );
                    continue;
                }
            },
        };
        trash_remote_asset_by_checksum(
            api_client,
            sync_index,
            &path,
            &album_id,
            &record.checksum,
            &album_name,
        )
        .await;
    }
}

fn missing_file_album_name(
    entry: &WatchPathEntry,
    path: &str,
    recorded_name: &Option<String>,
) -> String {
    entry
        .album_name()
        .map(ToString::to_string)
        .or(recorded_name.clone())
        .or_else(|| {
            Path::new(path)
                .parent()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "Mimick".to_string())
}

fn configured_album_id(entry: &WatchPathEntry) -> Option<String> {
    match entry {
        WatchPathEntry::WithConfig { album_id, .. } => album_id.clone(),
        WatchPathEntry::Simple(_) => None,
    }
}

pub(super) fn prune_index_entries_for_missing_files(
    watch_paths: &[WatchPathEntry],
    seen_paths: &mut HashSet<String>,
    sync_index: &ShardedSyncIndex,
) {
    for entry in watch_paths {
        let rules = entry.rules();
        if entry.uploads_to_library() || !rules.delete_folder_to_album {
            continue;
        }
        let root = Path::new(entry.path());
        for (path, _) in sync_index.records_under_path(root) {
            seen_paths.insert(path);
        }
    }
    if let Err(err) = sync_index.prune_missing(seen_paths) {
        log::warn!("Failed to prune sync index after startup scan: {}", err);
    }
}

/// Locate and move a remote asset to Immich trash by looking up its checksum in an album.
async fn trash_remote_asset_by_checksum(
    api_client: &ImmichApiClient,
    sync_index: &ShardedSyncIndex,
    local_path: &str,
    album_id: &str,
    checksum: &str,
    album_name: &str,
) -> bool {
    match find_album_asset_id_by_checksum(api_client, album_id, checksum).await {
        Ok(Some((asset_id, filename))) => {
            trash_remote_asset(
                api_client, sync_index, local_path, album_name, asset_id, filename,
            )
            .await
        }
        Ok(None) => false,
        Err(err) => {
            log::warn!(
                "Startup deletion sync could not inspect album '{}': {}",
                album_name,
                err
            );
            false
        }
    }
}

async fn trash_remote_asset(
    api_client: &ImmichApiClient,
    sync_index: &ShardedSyncIndex,
    local_path: &str,
    album_name: &str,
    asset_id: String,
    filename: String,
) -> bool {
    match api_client.delete_assets(&[asset_id]).await {
        Ok(()) => {
            if let Err(err) = sync_index.remove_path(local_path) {
                log::warn!(
                    "Startup deletion sync trashed '{}' in album '{}' but could not remove sync record for '{}': {}",
                    filename,
                    album_name,
                    local_path,
                    err
                );
            }
            log::info!(
                "Startup deletion sync moved '{}' in album '{}' to Immich trash",
                filename,
                album_name
            );
            true
        }
        Err(err) => {
            log::warn!(
                "Startup deletion sync could not move '{}' in album '{}' to trash: {}",
                filename,
                album_name,
                err
            );
            false
        }
    }
}

/// Find the remote asset ID matching the given checksum inside an album.
async fn find_album_asset_id_by_checksum(
    api_client: &ImmichApiClient,
    album_id: &str,
    checksum: &str,
) -> Result<Option<(String, String)>, String> {
    let mut page = 1;
    loop {
        let (assets, has_more) = api_client
            .fetch_album_assets(album_id, page, 1000, None)
            .await?;
        if let Some(asset) = assets
            .into_iter()
            .find(|asset| asset.checksum.as_deref() == Some(checksum))
        {
            return Ok(Some((asset.id, asset.filename)));
        }
        if !has_more {
            return Ok(None);
        }
        page += 1;
    }
}
