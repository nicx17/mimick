//! Cacheless RAM lightbox fetching and full-resolution zoom sharpening.

use std::sync::Arc;

use crate::app_context::AppContext;
use crate::library::load_texture_oriented_like;

use super::super::{FullSource, Lightbox, LoadResult, PictureLoad};
use super::original::run_tracked_download;

impl Lightbox {
    /// Load an original directly into RAM (with RAM screen-cache reuse), falling back
    /// to a scoped temp file only for codecs that require a filesystem path (RAW/HEIF/SVG).
    pub(super) async fn fetch_original_cacheless(&self, load: &PictureLoad) -> LoadResult {
        let edge = self.screen_edge();
        if let Some(texture) =
            self.ui
                .ctx
                .thumbnail_cache
                .cached_screen(&load.asset_id, load.edited, edge)
        {
            return LoadResult::Texture {
                texture,
                drag_path: load.edited_local_path(),
                full_source: Some(FullSource::Remote {
                    filename: load.filename.clone(),
                    edited: load.edited,
                }),
            };
        }
        let bytes = match self
            .download_original_bytes(&load.asset_id, load.edited)
            .await
        {
            Ok(bytes) => Arc::from(bytes),
            Err(err) => {
                log::warn!("Lightbox direct original fetch failed: {err}");
                return LoadResult::Unavailable(None);
            }
        };
        if let Some(result) = self.decode_in_memory_screen(load, edge, &bytes).await {
            return result;
        }
        self.fetch_original_via_temp(load, bytes).await
    }

    async fn decode_in_memory_screen(
        &self,
        load: &PictureLoad,
        edge: u32,
        shared: &Arc<[u8]>,
    ) -> Option<LoadResult> {
        let decode_buf = shared.clone();
        let texture = tokio::task::spawn_blocking(move || {
            crate::library::thumbnail_cache::decode_fast_in_process(&decode_buf, Some(edge))
        })
        .await
        .ok()
        .flatten()?;
        self.ui.ctx.thumbnail_cache.cache_screen(
            &load.asset_id,
            load.edited,
            edge,
            texture.clone(),
        );
        Some(LoadResult::Texture {
            texture,
            drag_path: load.edited_local_path(),
            full_source: Some(FullSource::Bytes(shared.clone())),
        })
    }

    async fn download_original_bytes(
        &self,
        asset_id: &str,
        edited: bool,
    ) -> Result<Vec<u8>, String> {
        let ctx = &self.ui.ctx;
        let started = std::time::Instant::now();
        let bytes = run_tracked_download(ctx, asset_id, |progress| {
            ctx.api_client
                .fetch_original_bytes(asset_id, edited, Some(progress))
        })
        .await?;
        log::debug!(
            "Lightbox direct original downloaded for {} in {}ms ({} bytes)",
            asset_id,
            started.elapsed().as_millis(),
            bytes.len(),
        );
        Ok(bytes)
    }

    async fn fetch_original_via_temp(&self, load: &PictureLoad, bytes: Arc<[u8]>) -> LoadResult {
        let (filename, edited) = (load.filename.clone(), load.edited);
        let temp =
            tokio::task::spawn_blocking(move || write_temp_original(&filename, edited, &bytes))
                .await
                .ok()
                .flatten();
        let Some(temp) = temp else {
            return LoadResult::Unavailable(None);
        };
        let path = temp.path().to_path_buf();
        let drag_path = if load.edited {
            load.edited_local_path()
        } else {
            Some(path.clone())
        };
        match self.load_screen(&load.asset_id, load.edited, &path).await {
            Some(texture) => LoadResult::Texture {
                texture,
                drag_path,
                full_source: Some(FullSource::Temp(Arc::new(temp))),
            },
            None => LoadResult::Unavailable(None),
        }
    }
}

pub(super) async fn decode_zoom_source(
    ctx: &AppContext,
    asset_id: &str,
    source: FullSource,
) -> Option<gdk4::Texture> {
    match source {
        FullSource::Bytes(bytes) => decode_full_in_process(bytes).await,
        FullSource::Path(path) => decode_path_oriented(ctx, asset_id, false, &path).await,
        FullSource::Temp(temp) => {
            let decoded = decode_path_oriented(ctx, asset_id, false, temp.path()).await;
            drop(temp);
            decoded
        }
        FullSource::Remote { filename, edited } => {
            decode_remote_zoom(ctx, asset_id, &filename, edited).await
        }
    }
}

async fn decode_full_in_process(bytes: Arc<[u8]>) -> Option<gdk4::Texture> {
    tokio::task::spawn_blocking(move || {
        crate::library::thumbnail_cache::decode_fast_in_process(&bytes, None)
    })
    .await
    .ok()
    .flatten()
}

async fn decode_path_oriented(
    ctx: &AppContext,
    asset_id: &str,
    edited: bool,
    path: &std::path::Path,
) -> Option<gdk4::Texture> {
    let look = ctx.thumbnail_cache.raw_look(asset_id, edited, path).await;
    load_texture_oriented_like(path, look).await
}

async fn decode_remote_zoom(
    ctx: &AppContext,
    asset_id: &str,
    filename: &str,
    edited: bool,
) -> Option<gdk4::Texture> {
    let bytes = ctx
        .api_client
        .fetch_original_bytes(asset_id, edited, None)
        .await
        .ok()?;
    let shared: Arc<[u8]> = Arc::from(bytes);
    if let Some(texture) = decode_full_in_process(shared.clone()).await {
        return Some(texture);
    }
    let name = filename.to_string();
    let temp = tokio::task::spawn_blocking(move || write_temp_original(&name, edited, &shared))
        .await
        .ok()
        .flatten()?;
    let decoded = decode_path_oriented(ctx, asset_id, edited, temp.path()).await;
    drop(temp);
    decoded
}

fn write_temp_original(
    filename: &str,
    edited: bool,
    bytes: &[u8],
) -> Option<tempfile::NamedTempFile> {
    use std::io::Write;
    let ext = if edited {
        "bin"
    } else {
        std::path::Path::new(filename)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|ext| !ext.is_empty())
            .unwrap_or("bin")
    };
    let mut temp = tempfile::Builder::new()
        .prefix("mimick_orig_")
        .suffix(&format!(".{ext}"))
        .tempfile()
        .ok()?;
    temp.write_all(bytes).ok()?;
    temp.flush().ok()?;
    Some(temp)
}
