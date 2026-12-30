//! Background downloader and incremental syncer for pinned offline albums.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::stream::{self, StreamExt};
use tokio_util::sync::CancellationToken;

use crate::api_client::{
    ImmichApiClient, LibraryAlbum, LibraryAsset, ThumbnailSize, TransferProgressCallback,
};
use crate::app_context::AppContext;
use crate::state_manager::TransferDirection;

use super::pinned::{
    PinnedAlbumManifest, details_path, gc_unreferenced_assets, offline_root, original_path,
    save_details, save_manifest, thumb_path, video_path,
};
use super::{OfflineAlbumStatus, OfflineManager};

const SYNC_CONCURRENCY: usize = 3;
const ALBUM_PAGE_SIZE: u32 = 250;

/// Resolve the grid thumbnail bucket matching the user's Settings → Thumbnail Quality choice.
pub fn grid_thumbnail_size(setting: &str) -> ThumbnailSize {
    match setting {
        "thumbnail" => ThumbnailSize::Thumbnail,
        "fullsize" => ThumbnailSize::Fullsize,
        _ => ThumbnailSize::Preview,
    }
}

/// Download or incrementally update one pinned album under `<cache_dir>/offline/`.
pub(super) async fn sync_pinned_album(
    ctx: Arc<AppContext>,
    album: LibraryAlbum,
    cancel: CancellationToken,
) {
    let album_id = album.id.clone();
    let Some(root) = offline_root() else {
        ctx.offline.set_album_status(
            &album_id,
            OfflineAlbumStatus::Error("Cache directory unavailable".into()),
        );
        return;
    };

    ctx.offline
        .set_album_status(&album_id, OfflineAlbumStatus::Syncing { done: 0, total: 0 });
    let outcome = run_album_sync(&ctx, &root, album, &cancel).await;
    ctx.offline.finish_sync_slot(&album_id);

    if cancel.is_cancelled() {
        return;
    }
    match outcome {
        Ok(count) => ctx
            .offline
            .set_album_status(&album_id, OfflineAlbumStatus::Ready { asset_count: count }),
        Err(err) => {
            log::warn!("Offline album sync failed for {album_id}: {err}");
            ctx.offline
                .set_album_status(&album_id, OfflineAlbumStatus::Error(err));
        }
    }
}

async fn run_album_sync(
    ctx: &Arc<AppContext>,
    root: &Path,
    fallback_album: LibraryAlbum,
    cancel: &CancellationToken,
) -> Result<usize, String> {
    let album_id = fallback_album.id.clone();
    let album = ctx
        .api_client
        .fetch_album_detail(&album_id)
        .await
        .unwrap_or(fallback_album);
    let assets = fetch_all_album_assets(&ctx.api_client, &album_id, cancel).await?;
    if cancel.is_cancelled() {
        return Ok(0);
    }

    let total = assets.len();
    ctx.offline
        .set_album_status(&album_id, OfflineAlbumStatus::Syncing { done: 0, total });
    let grid_size = grid_thumbnail_size(&ctx.config.read().data.library_grid_quality);
    download_album_assets(ctx, root, &album, &assets, grid_size, cancel).await?;
    if cancel.is_cancelled() {
        return Ok(0);
    }

    let manifest = PinnedAlbumManifest {
        album,
        assets,
        updated_at_secs: now_secs(),
    };
    let root_buf = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        save_manifest(&root_buf, &manifest)?;
        gc_unreferenced_assets(&root_buf);
        Ok::<(), String>(())
    })
    .await
    .map_err(|err| err.to_string())??;
    Ok(total)
}

async fn fetch_all_album_assets(
    api: &ImmichApiClient,
    album_id: &str,
    cancel: &CancellationToken,
) -> Result<Vec<LibraryAsset>, String> {
    let mut all = Vec::new();
    let mut page = 1_u32;
    loop {
        if cancel.is_cancelled() {
            return Ok(all);
        }
        let (batch, has_more) = api
            .fetch_album_assets(album_id, page, ALBUM_PAGE_SIZE, None)
            .await?;
        all.extend(batch);
        if !has_more {
            break;
        }
        page = page.saturating_add(1);
    }
    Ok(all)
}

async fn download_album_assets(
    ctx: &Arc<AppContext>,
    root: &Path,
    album: &LibraryAlbum,
    assets: &[LibraryAsset],
    grid_size: ThumbnailSize,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let total = assets.len();
    let done = Arc::new(AtomicUsize::new(0));
    let root = root.to_path_buf();
    let album_id = album.id.clone();
    let album_name = album.album_name.clone();
    let results: Vec<Result<(), String>> = stream::iter(assets.iter().cloned())
        .map(|asset| {
            let (ctx, root, done, cancel) =
                (ctx.clone(), root.clone(), done.clone(), cancel.clone());
            let (album_id, album_name) = (album_id.clone(), album_name.clone());
            async move {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                let res =
                    download_one_asset(&ctx, &root, &album_id, &album_name, &asset, grid_size)
                        .await;
                let completed = done.fetch_add(1, Ordering::Relaxed) + 1;
                ctx.offline.set_album_status(
                    &album_id,
                    OfflineAlbumStatus::Syncing {
                        done: completed,
                        total,
                    },
                );
                res
            }
        })
        .buffer_unordered(SYNC_CONCURRENCY)
        .collect()
        .await;

    for res in results {
        res?;
    }
    Ok(())
}

async fn download_one_asset(
    ctx: &Arc<AppContext>,
    root: &Path,
    album_id: &str,
    album_name: &str,
    asset: &LibraryAsset,
    grid_size: ThumbnailSize,
) -> Result<(), String> {
    if asset.is_offline {
        return Ok(());
    }
    let api = &ctx.api_client;
    ensure_thumb(api, root, &asset.id, grid_size, false).await?;
    ensure_thumb(
        api,
        root,
        &asset.id,
        ThumbnailSize::Preview,
        asset.is_edited,
    )
    .await?;
    ensure_full_media(ctx, root, album_id, album_name, asset).await?;
    ensure_details(api, root, &asset.id).await;
    Ok(())
}

async fn ensure_thumb(
    api: &ImmichApiClient,
    root: &Path,
    asset_id: &str,
    size: ThumbnailSize,
    edited: bool,
) -> Result<(), String> {
    let path = thumb_path(root, asset_id, size, edited);
    if path.exists() {
        return Ok(());
    }
    let bytes = api.fetch_thumbnail(asset_id, size, edited).await?;
    write_bytes_async(path, bytes).await
}

struct OfflineTransferGuard {
    ctx: Arc<AppContext>,
    item_id: String,
}

impl OfflineTransferGuard {
    fn start(
        ctx: &Arc<AppContext>,
        item_id: String,
        label: String,
    ) -> (Self, TransferProgressCallback) {
        let state_ref = ctx.state.clone();
        {
            let mut state = state_ref.lock();
            let route = state.active_server_route.clone();
            state.transfer.register_item(
                TransferDirection::Download,
                item_id.clone(),
                None,
                Some(label),
                route,
            );
        }
        let id_for_cb = item_id.clone();
        let progress: TransferProgressCallback = Arc::new(move |bytes_done, total_bytes| {
            let mut state = state_ref.lock();
            if let Some(total_bytes) = total_bytes {
                let current = state
                    .transfer
                    .active_item_totals
                    .get(&id_for_cb)
                    .copied()
                    .unwrap_or(0);
                if current == 0 {
                    state.transfer.update_item_total(&id_for_cb, total_bytes);
                }
            }
            let route = state.active_server_route.clone();
            state.transfer.update_item_bytes(
                TransferDirection::Download,
                &id_for_cb,
                bytes_done,
                route,
            );
        });
        (
            Self {
                ctx: ctx.clone(),
                item_id,
            },
            progress,
        )
    }
}

impl Drop for OfflineTransferGuard {
    fn drop(&mut self) {
        let mut state = self.ctx.state.lock();
        let route = state.active_server_route.clone();
        state
            .transfer
            .finish_item(TransferDirection::Download, &self.item_id, route);
    }
}

async fn ensure_full_media(
    ctx: &Arc<AppContext>,
    root: &Path,
    album_id: &str,
    album_name: &str,
    asset: &LibraryAsset,
) -> Result<(), String> {
    let is_video = asset.asset_type.eq_ignore_ascii_case("VIDEO");
    let target = if is_video {
        video_path(root, &asset.id, &asset.filename)
    } else {
        original_path(root, &asset.id, &asset.filename, asset.is_edited)
    };
    if target.exists() {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| err.to_string())?;
    }
    let item_id = format!("offline:{album_id}:{}", asset.id);
    let label = format!("{album_name} — {}", asset.filename);
    let (_guard, progress) = OfflineTransferGuard::start(ctx, item_id, label);
    if !is_video && asset.is_edited {
        ctx.api_client
            .download_edited_original_to_file(&asset.id, &target, Some(progress))
            .await
    } else {
        ctx.api_client
            .download_original_to_file(&asset.id, &target, Some(progress))
            .await
    }
}

async fn ensure_details(api: &ImmichApiClient, root: &Path, asset_id: &str) {
    if details_path(root, asset_id).exists() {
        return;
    }
    if let Ok(details) = api.fetch_asset_details(asset_id).await {
        let (root_buf, id) = (root.to_path_buf(), asset_id.to_string());
        let _ = tokio::task::spawn_blocking(move || save_details(&root_buf, &id, &details)).await;
    }
}

async fn write_bytes_async(path: PathBuf, bytes: Vec<u8>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        crate::util::atomic_write(&path, &bytes).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Incremental refresh for all pinned albums when online (skips on metered/battery if paused).
pub(super) async fn sync_all_pinned_albums(ctx: Arc<AppContext>) {
    if ctx.offline.is_offline()
        || !crate::cache_manager::is_enabled()
        || !should_auto_sync_pinned(&ctx)
    {
        return;
    }
    let manifests = tokio::task::spawn_blocking(|| {
        offline_root()
            .map(|r| super::pinned::load_all_manifests(&r))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    for manifest in manifests {
        if ctx.offline.is_offline() {
            break;
        }
        ctx.offline.start_pin_album(ctx.clone(), manifest.album);
    }
}

fn should_auto_sync_pinned(ctx: &AppContext) -> bool {
    let cfg = ctx.config.read();
    if cfg.data.pause_on_metered_network && crate::runtime_env::is_metered_connection() {
        return false;
    }
    if cfg.data.pause_on_battery_power && crate::runtime_env::is_on_battery_power() {
        return false;
    }
    true
}

impl OfflineManager {
    pub(super) fn finish_sync_slot(&self, album_id: &str) {
        self.active_syncs.lock().remove(album_id);
    }
}
