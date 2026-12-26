//! Performs a startup catch-up scan for files that were missed while Mimick was not running.
//!
//! The scan runs in two stages:
//!   1. **Enumerate (parallel, sync)** -- uses `rayon` to walk all watch paths
//!      concurrently, collecting candidate files with their filesystem fingerprints.
//!   2. **Decide + queue (bounded async)** -- resolves album IDs, checks the sync
//!      index, hashes only when needed, and queues uploads with bounded concurrency.

use crate::api_client::ImmichApiClient;
use crate::app_context::AppContext;
use crate::config::StartupCatchupMode;
use crate::config::WatchPathEntry;
use crate::queue_manager::{FileTask, QueueManager};
use crate::state_manager::AppState;

mod reconcile;
use crate::sync_index::{ShardedSyncIndex, SyncDecision, SyncTarget};
use futures_util::stream::{self, StreamExt};
use parking_lot::Mutex;
pub use reconcile::reconcile_entry;
mod enumeration;
#[cfg(test)]
use enumeration::effective_album_name;
use enumeration::{
    enumerate_candidates, filter_and_reassociate_existing, hash_to_task, resolve_album,
    resolve_album_ids_for_candidates,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A file discovered during the parallel enumeration stage.
struct ScanCandidate {
    /// Absolute local path of the discovered candidate.
    path: String,
    /// Watch path entry prefix that matched the candidate.
    watch_path: String,
    /// Inferred or configured album name. `None` means upload directly to the library.
    album_name: Option<String>,
    /// Whether XMP sidecar attachment is enabled for this candidate.
    sidecar_enabled: bool,
    /// Fixed location rule for this folder, if enabled (device location is skipped on catch-up).
    fixed_location: Option<crate::upload_location::UploadLocation>,
}

/// Scans watch folders at startup and queues new, changed, or retargeted files for upload.
///
/// Stage 1 parallelises the directory walk and filtering via rayon.
/// Stage 2 resolves album IDs and processes candidates with bounded async concurrency.
pub async fn queue_unsynced_files(
    watch_paths: Vec<WatchPathEntry>,
    queue_manager: Arc<QueueManager>,
    sync_index: Arc<ShardedSyncIndex>,
    api_client: Arc<ImmichApiClient>,
    catchup_mode: StartupCatchupMode,
    shared_state: Arc<Mutex<AppState>>,
    app_ctx: Arc<AppContext>,
) {
    if watch_paths.is_empty() {
        return;
    }
    let last_sync = shared_state
        .lock()
        .last_successful_sync_at
        .unwrap_or_default();
    let (global_xmp_enabled, global_location_enabled) = {
        let cfg = app_ctx.config.read();
        (
            cfg.data.upload_xmp_sidecars,
            cfg.data.auto_tag_upload_location,
        )
    };
    let (candidates, mut seen_paths, skipped_enum, enum_errors) = enumerate_candidates(
        &watch_paths,
        catchup_mode,
        last_sync,
        &shared_state,
        global_xmp_enabled,
        global_location_enabled,
    );
    let (queued, reassociated, skipped, errors) = stage_two_sync(
        candidates,
        &watch_paths,
        &mut seen_paths,
        &queue_manager,
        &sync_index,
        &api_client,
        app_ctx,
    )
    .await;
    log_scan_summary(
        queued,
        reassociated,
        skipped_enum + skipped,
        enum_errors + errors,
    );
}

async fn stage_two_sync(
    candidates: Vec<ScanCandidate>,
    watch_paths: &[WatchPathEntry],
    seen_paths: &mut HashSet<String>,
    queue_manager: &QueueManager,
    sync_index: &Arc<ShardedSyncIndex>,
    api_client: &Arc<ImmichApiClient>,
    app_ctx: Arc<AppContext>,
) -> (usize, usize, usize, usize) {
    let server_online = api_client.check_connection().await;
    if !server_online {
        log::info!(
            "Immich server unreachable during startup scan; queueing unsynced local files offline"
        );
    }
    let album_id_cache = if server_online {
        resolve_album_ids_for_candidates(&candidates, api_client).await
    } else {
        Arc::new(Mutex::new(HashMap::new()))
    };
    let (prepared_tasks, skipped, errors) = prepare_candidates(
        candidates,
        sync_index,
        api_client,
        &album_id_cache,
        server_online,
    )
    .await;
    let (to_upload, reassociated) = if server_online {
        filter_and_reassociate_existing(prepared_tasks, api_client, sync_index).await
    } else {
        (prepared_tasks, 0)
    };
    let queued = queue_tasks(queue_manager, to_upload).await;
    finalize_scan_reconciliation(
        watch_paths,
        seen_paths,
        sync_index,
        api_client,
        app_ctx,
        server_online,
    )
    .await;
    (queued, reassociated, skipped, errors)
}

async fn finalize_scan_reconciliation(
    watch_paths: &[WatchPathEntry],
    seen_paths: &mut HashSet<String>,
    sync_index: &Arc<ShardedSyncIndex>,
    api_client: &Arc<ImmichApiClient>,
    app_ctx: Arc<AppContext>,
    server_online: bool,
) {
    if server_online {
        reconcile::trash_remote_assets_for_missing_local_files(
            watch_paths,
            seen_paths,
            sync_index.clone(),
            api_client.clone(),
        )
        .await;
        reconcile::sync_album_to_folder_entries(watch_paths, app_ctx).await;
    }
    reconcile::prune_index_entries_for_missing_files(watch_paths, seen_paths, sync_index);
}

type AlbumIdCache = Arc<Mutex<HashMap<String, Option<String>>>>;

/// What happened to one startup-scan candidate.
enum CandidateOutcome {
    Prepared(Box<FileTask>),
    /// Already synced to the same target.
    UpToDate,
    Failed,
}

/// Run `prepare_candidate` with bounded concurrency; returns the tasks plus skip/error counts.
async fn prepare_candidates(
    candidates: Vec<ScanCandidate>,
    sync_index: &Arc<ShardedSyncIndex>,
    api_client: &Arc<ImmichApiClient>,
    album_cache: &AlbumIdCache,
    server_online: bool,
) -> (Vec<FileTask>, usize, usize) {
    let prepared = Mutex::new(Vec::new());
    let skipped = AtomicUsize::new(0);
    let errors = AtomicUsize::new(0);
    stream::iter(candidates)
        .for_each_concurrent(16, |candidate| async {
            match prepare_candidate(
                candidate,
                sync_index,
                api_client,
                album_cache,
                server_online,
            )
            .await
            {
                CandidateOutcome::Prepared(task) => prepared.lock().push(*task),
                CandidateOutcome::UpToDate => {
                    skipped.fetch_add(1, Ordering::Relaxed);
                }
                CandidateOutcome::Failed => {
                    errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        })
        .await;
    (
        prepared.into_inner(),
        skipped.into_inner(),
        errors.into_inner(),
    )
}

/// Decide whether a candidate needs work, resolve its album, and hash it into a `FileTask`.
async fn prepare_candidate(
    candidate: ScanCandidate,
    sync_index: &ShardedSyncIndex,
    api_client: &Arc<ImmichApiClient>,
    album_cache: &AlbumIdCache,
    server_online: bool,
) -> CandidateOutcome {
    let target = cached_sync_target(&candidate, sync_index, album_cache, server_online);
    let (reassociate_only, cached_checksum) =
        match candidate_sync_state(&candidate.path, sync_index, &target) {
            Ok(state) => state,
            Err(outcome) => return outcome,
        };
    let album_id = match resolve_candidate_album_id(
        &candidate.path,
        candidate.album_name.as_deref(),
        &target.album_id,
        api_client,
        album_cache,
        server_online,
    )
    .await
    {
        Ok(id) => id,
        Err(outcome) => return outcome,
    };
    hash_to_task(candidate, album_id, reassociate_only, cached_checksum)
        .await
        .map_or(CandidateOutcome::Failed, |t| {
            CandidateOutcome::Prepared(Box::new(t))
        })
}

fn cached_sync_target(
    candidate: &ScanCandidate,
    sync_index: &ShardedSyncIndex,
    album_cache: &AlbumIdCache,
    server_online: bool,
) -> SyncTarget {
    let album_id = cached_target_album_id(
        &candidate.path,
        &candidate.album_name,
        sync_index,
        album_cache,
        server_online,
    );
    SyncTarget {
        album_name: candidate.album_name.clone(),
        album_id,
    }
}

async fn resolve_candidate_album_id(
    path: &str,
    album_name: Option<&str>,
    fallback_id: &Option<String>,
    api_client: &ImmichApiClient,
    album_cache: &AlbumIdCache,
    server_online: bool,
) -> Result<Option<String>, CandidateOutcome> {
    if !server_online {
        return Ok(fallback_id.clone());
    }
    let Some(name) = album_name else {
        return Ok(None);
    };
    resolve_album(api_client, name, album_cache)
        .await
        .map_err(|err| {
            log::warn!(
                "Startup scan skipping '{}': album resolution failed: {}",
                path,
                err
            );
            CandidateOutcome::Failed
        })
}

fn cached_target_album_id(
    path: &str,
    album_name: &Option<String>,
    sync_index: &ShardedSyncIndex,
    album_cache: &AlbumIdCache,
    server_online: bool,
) -> Option<String> {
    if server_online {
        album_name
            .as_ref()
            .and_then(|name| album_cache.lock().get(name).cloned().flatten())
    } else {
        sync_index
            .record_for_path(path)
            .filter(|record| &record.album_name == album_name)
            .and_then(|record| record.album_id)
    }
}

fn candidate_sync_state(
    path: &str,
    sync_index: &ShardedSyncIndex,
    target: &SyncTarget,
) -> Result<(bool, Option<String>), CandidateOutcome> {
    let decision = match sync_index.sync_decision(Path::new(path), target) {
        Ok(decision) => decision,
        Err(err) => {
            log::warn!("Startup scan could not inspect '{}': {}", path, err);
            return Err(CandidateOutcome::Failed);
        }
    };
    match decision {
        SyncDecision::UpToDate => Err(CandidateOutcome::UpToDate),
        SyncDecision::NeedsUpload => Ok((false, None)),
        SyncDecision::NeedsReassociate => Ok((true, sync_index.stored_checksum(path))),
    }
}

/// Queue each task; returns how many the queue accepted.
async fn queue_tasks(queue_manager: &QueueManager, tasks: Vec<FileTask>) -> usize {
    let mut queued = 0;
    for task in tasks {
        if queue_manager.add_to_queue(task).await {
            queued += 1;
        }
    }
    queued
}

fn log_scan_summary(queued: usize, reassociated: usize, skipped: usize, errors: usize) {
    if queued == 0 && reassociated == 0 {
        log::info!(
            "Startup scan complete: no unsynced files found ({} already current, {} error(s)).",
            skipped,
            errors
        );
        return;
    }
    log::info!(
        "Startup scan: queued={} reassociated={} skipped={} errors={}",
        queued,
        reassociated,
        skipped,
        errors
    );
}

#[cfg(test)]
mod tests;
