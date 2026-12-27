//! Manual upload entry point.
//!
//! Opens a multi-file picker, hashes each selection on a blocking worker, and
//! enqueues a `FileTask` on the shared `QueueManager`. The Upload header-bar
//! button in the library window invokes [`pick_and_upload`]; the same flow is
//! used for both library and album scopes — the caller resolves the album.

use futures_util::stream::{self, StreamExt};
use gettextrs::gettext;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gtk::gio;
use gtk::prelude::*;

use crate::app_context::AppContext;
use crate::monitor::compute_sha1_chunked;
use crate::queue_manager::FileTask;
use crate::sync_index::SyncTarget;

const HASH_CONCURRENCY: usize = 4;

/// Open the OS file picker and enqueue every chosen file for upload.
///
/// `album` carries the target album id and display name when the caller is in
/// a selected-album view; otherwise pass `None` and files go to the library.
pub fn pick_and_upload(
    parent: &libadwaita::ApplicationWindow,
    ctx: Arc<AppContext>,
    album: Option<(String, String)>,
) {
    let dialog = gtk::FileDialog::builder()
        .title(if album.is_some() {
            gettext("Upload to album")
        } else {
            gettext("Upload to library")
        })
        .modal(true)
        .build();

    let parent = parent.clone();
    dialog.open_multiple(Some(&parent), gio::Cancellable::NONE, move |result| {
        let files = match result {
            Ok(files) => files,
            Err(err) => {
                if !err.matches(gtk::DialogError::Dismissed) {
                    log::warn!("Upload picker failed: {}", err);
                }
                return;
            }
        };
        let paths = picked_paths(&files);
        if paths.is_empty() {
            return;
        }
        spawn_enqueue(ctx.clone(), album.clone(), paths);
    });
}

/// Local paths of the files picked in a `FileDialog`, skipping any without one.
pub(super) fn picked_paths(files: &gio::ListModel) -> Vec<PathBuf> {
    (0..files.n_items())
        .filter_map(|i| files.item(i))
        .filter_map(|obj| obj.downcast::<gio::File>().ok())
        .filter_map(|file| file.path())
        .collect()
}

pub(crate) fn spawn_enqueue(
    ctx: Arc<AppContext>,
    album: Option<(String, String)>,
    paths: Vec<PathBuf>,
) {
    spawn_enqueue_with_callback(ctx, album, paths, |_, _| {});
}

/// Enqueue files for upload and invoke `on_complete(queued, skipped)` on the
/// main context when all files have been hashed and enqueued.
pub(crate) fn spawn_enqueue_with_callback<F>(
    ctx: Arc<AppContext>,
    album: Option<(String, String)>,
    paths: Vec<PathBuf>,
    on_complete: F,
) where
    F: FnOnce(usize, usize) + 'static,
{
    spawn_enqueue_with_options(ctx, album, None, paths, on_complete);
}

/// Enqueue files with an optional explicit upload location override (e.g. from staging view).
pub(crate) fn spawn_enqueue_with_options<F>(
    ctx: Arc<AppContext>,
    album: Option<(String, String)>,
    location_override: Option<crate::upload_location::UploadLocation>,
    paths: Vec<PathBuf>,
    on_complete: F,
) where
    F: FnOnce(usize, usize) + 'static,
{
    glib::MainContext::default().spawn_local(async move {
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let counts = hash_and_enqueue_batch(ctx, album, location_override, paths).await;
            let _ = tx.send(counts);
        });
        if let Ok((queued, skipped)) = rx.await {
            on_complete(queued, skipped);
        }
    });
}

async fn hash_and_enqueue_batch(
    ctx: Arc<AppContext>,
    album: Option<(String, String)>,
    location_override: Option<crate::upload_location::UploadLocation>,
    paths: Vec<PathBuf>,
) -> (usize, usize) {
    let total = paths.len();
    let xmp_enabled = ctx.config.read().data.upload_xmp_sidecars;
    let tasks: Vec<FileTask> = stream::iter(paths)
        .map(|path| {
            build_file_task(
                &ctx,
                album.clone(),
                location_override.clone(),
                xmp_enabled,
                path,
            )
        })
        .buffer_unordered(HASH_CONCURRENCY)
        .filter_map(|t| async move { t })
        .collect()
        .await;
    let to_queue = filter_existing_library_uploads(&ctx, album.is_none(), tasks).await;
    let mut queued = 0usize;
    for task in to_queue {
        if ctx.queue_manager.add_to_queue(task).await {
            queued += 1;
        }
    }
    let skipped = total.saturating_sub(queued);
    log::info!(
        "Manual upload: queued {} file(s), skipped {}",
        queued,
        skipped
    );
    (queued, skipped)
}

async fn filter_existing_library_uploads(
    ctx: &AppContext,
    library_only: bool,
    tasks: Vec<FileTask>,
) -> Vec<FileTask> {
    if !library_only || tasks.len() <= 1 {
        return tasks;
    }
    let unique: Vec<String> = tasks
        .iter()
        .map(|t| t.checksum.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let existing = ctx.api_client.bulk_existing_asset_ids(&unique).await;
    if existing.is_empty() {
        return tasks;
    }
    let empty_target = SyncTarget {
        album_name: None,
        album_id: None,
    };
    tasks
        .into_iter()
        .filter(|task| {
            if existing.contains_key(&task.checksum) {
                let _ = ctx
                    .sync_index
                    .record_synced(&task.path, &task.checksum, &empty_target);
                false
            } else {
                true
            }
        })
        .collect()
}

/// Build a `FileTask` for a single path, computing checksum and resolving sidecar.
async fn build_file_task(
    ctx: &AppContext,
    album: Option<(String, String)>,
    location_override: Option<crate::upload_location::UploadLocation>,
    xmp_enabled: bool,
    path: PathBuf,
) -> Option<FileTask> {
    let path_str = path.to_str().map(str::to_owned)?;
    let watch_path = path
        .parent()
        .and_then(std::path::Path::to_str)
        .map(str::to_owned)
        .unwrap_or_default();
    let hash_target = path_str.clone();
    let checksum =
        match tokio::task::spawn_blocking(move || compute_sha1_chunked(&hash_target)).await {
            Ok(Ok(c)) => c,
            Ok(Err(err)) => {
                log::warn!("Could not checksum upload '{}': {}", path_str, err);
                return None;
            }
            Err(err) => {
                log::warn!("Checksum task failed for '{}': {}", path_str, err);
                return None;
            }
        };
    let sidecar_path = if xmp_enabled {
        crate::sidecar::find_sidecar(&path).map(|p| p.to_string_lossy().into_owned())
    } else {
        None
    };
    let upload_location = match location_override {
        Some(loc) => Some(loc),
        None => crate::upload_location::resolve_for_manual_upload(ctx, &path, album.as_ref()).await,
    };
    let skip_album = album.is_none();
    Some(FileTask {
        path: path_str,
        watch_path,
        checksum,
        album_id: album.as_ref().map(|(id, _)| id.clone()),
        album_name: album.map(|(_, name)| name),
        reassociate_only: false,
        skip_album,
        sidecar_path,
        upload_location,
    })
}
