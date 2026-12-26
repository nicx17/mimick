//! Original-resolution lightbox fetching and shared download progress tracking.

use std::future::Future;
use std::sync::Arc;

use crate::api_client::TransferProgressCallback;
use crate::app_context::AppContext;
use crate::library::download::{begin_download_session, finish_download_item, track_download_item};

use super::super::details::{
    drag_export_path, edited_original_cache_path, original_preview_cache_path,
};
use super::super::{FullSource, Lightbox, LoadResult, PictureLoad};

/// Run an async asset download wired into the global transfer progress tracker.
pub(super) async fn run_tracked_download<T, Fut>(
    ctx: &Arc<AppContext>,
    asset_id: &str,
    run: impl FnOnce(TransferProgressCallback) -> Fut,
) -> Result<T, String>
where
    Fut: Future<Output = Result<T, String>>,
{
    begin_download_session(ctx, format!("preview {asset_id}"));
    let progress = track_download_item(
        ctx,
        asset_id.to_string(),
        Some(format!("preview {asset_id}")),
        None,
    );
    let result = run(progress).await;
    finish_download_item(ctx, asset_id);
    result
}

impl Lightbox {
    /// Original file from the preview cache when disk caching is on, or straight
    /// into RAM (falling back to a scoped temp file for non-in-memory codecs) when off.
    pub(super) async fn fetch_original(&self, load: &PictureLoad) -> LoadResult {
        if let Some(pinned) =
            self.ui
                .ctx
                .offline
                .pinned_original_path(&load.asset_id, &load.filename, load.edited)
        {
            return self.decode_original_file(load, pinned).await;
        }
        if !self.ui.ctx.thumbnail_cache.disk_cache_enabled() {
            return self.fetch_original_cacheless(load).await;
        }
        let Some(cache_dir) = crate::profile::cache_dir().map(|p| p.join("preview")) else {
            return LoadResult::Unavailable(None);
        };
        let _ = tokio::fs::create_dir_all(&cache_dir).await;
        let temp = if load.edited {
            edited_original_cache_path(&cache_dir, &load.asset_id)
        } else {
            original_preview_cache_path(&cache_dir, &load.asset_id, &load.filename)
        };
        if !self.ensure_cached_original(load, &temp).await {
            return LoadResult::Unavailable(None);
        }
        self.decode_original_file(load, temp).await
    }

    async fn decode_original_file(
        &self,
        load: &PictureLoad,
        path: std::path::PathBuf,
    ) -> LoadResult {
        let drag_path = if load.edited {
            load.edited_local_path()
        } else {
            drag_export_path(&load.asset_id, &load.filename, &path)
        };
        match self.load_screen(&load.asset_id, load.edited, &path).await {
            Some(texture) => LoadResult::Texture {
                texture,
                drag_path,
                full_source: Some(FullSource::Path(path)),
            },
            None if load.edited => LoadResult::Unavailable(None),
            None => LoadResult::Unavailable(Some(path.display().to_string())),
        }
    }

    async fn ensure_cached_original(&self, load: &PictureLoad, temp: &std::path::Path) -> bool {
        if temp.exists() {
            log::debug!(
                "Lightbox original cache hit for {} at {}",
                load.asset_id,
                temp.display(),
            );
            crate::cache_manager::mark_used(temp);
            return true;
        }
        if let Err(err) = self
            .download_original(&load.asset_id, temp, load.edited)
            .await
        {
            log::warn!("Lightbox original fetch failed: {err}");
            return false;
        }
        true
    }

    /// Download an original to `temp`, registered with the download progress tracker.
    async fn download_original(
        &self,
        asset_id: &str,
        temp: &std::path::Path,
        edited: bool,
    ) -> Result<(), String> {
        let ctx = &self.ui.ctx;
        let started = std::time::Instant::now();
        run_tracked_download(ctx, asset_id, |progress| async move {
            if edited {
                ctx.api_client
                    .download_edited_original_to_file(asset_id, temp, Some(progress))
                    .await
            } else {
                ctx.api_client
                    .download_original_to_file(asset_id, temp, Some(progress))
                    .await
            }
        })
        .await?;
        let downloaded_bytes = tokio::fs::metadata(temp)
            .await
            .as_ref()
            .map(std::fs::Metadata::len)
            .unwrap_or(0);
        log::debug!(
            "Lightbox original downloaded for {} in {}ms ({} bytes)",
            asset_id,
            started.elapsed().as_millis(),
            downloaded_bytes,
        );
        Ok(())
    }
}
