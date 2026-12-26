//! Retry queue tracking, persistence checkpointing, and non-blocking requeue helpers.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::state_manager::AppState;

use super::batch_notifications::activate_batch_if_needed;
use super::upload::{load_retries, save_retries};
use super::{FileTask, QueueManager, WorkerContext};

const MAX_AUTO_RETRIES: u32 = 5;
const AUTO_REQUEUE_COOLDOWN: Duration = Duration::from_secs(15);
const RETRY_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub(super) struct RetryTracker {
    pub(super) attempts: Arc<parking_lot::Mutex<HashMap<String, u32>>>,
    pub(super) permanent: Arc<parking_lot::Mutex<HashSet<String>>>,
    pub(super) last_auto_requeue: Arc<parking_lot::Mutex<Option<Instant>>>,
    pub(super) dirty: Arc<AtomicBool>,
}

impl Default for RetryTracker {
    fn default() -> Self {
        Self {
            attempts: Arc::new(parking_lot::Mutex::new(HashMap::new())),
            permanent: Arc::new(parking_lot::Mutex::new(HashSet::new())),
            last_auto_requeue: Arc::new(parking_lot::Mutex::new(None)),
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Update `failed_count`, `total_queued`, and `queue_size` without inflating already-counted tasks.
pub(super) fn account_requeued_tasks(state: &mut AppState, count: usize) {
    state.failed_count = state.failed_count.saturating_sub(count);
    let min_accounted = state.processed_count + state.failed_count + count;
    if state.total_queued < min_accounted {
        state.total_queued = min_accounted;
    }
    state.queue_size = state
        .total_queued
        .saturating_sub(state.processed_count + state.failed_count);
}

/// Send `tasks` onto `sender` asynchronously so neither workers nor UI callers block on channel capacity.
pub(super) fn spawn_channel_enqueue(
    sender: mpsc::Sender<FileTask>,
    cancel: CancellationToken,
    tasks: Vec<FileTask>,
) {
    tokio::spawn(async move {
        for task in tasks {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                res = sender.send(task) => {
                    if res.is_err() {
                        break;
                    }
                }
            }
        }
    });
}

fn take_eligible_auto_retries(
    retry_ref: &parking_lot::Mutex<Vec<FileTask>>,
    tracker: &RetryTracker,
) -> Vec<FileTask> {
    {
        let mut last = tracker.last_auto_requeue.lock();
        if last.is_some_and(|t| t.elapsed() < AUTO_REQUEUE_COOLDOWN) {
            return Vec::new();
        }
        *last = Some(Instant::now());
    }
    let attempts = tracker.attempts.lock();
    let permanent = tracker.permanent.lock();
    let mut all = retry_ref.lock();
    let mut eligible = Vec::new();
    let mut kept = Vec::new();
    for task in all.drain(..) {
        let count = attempts.get(&task.path).copied().unwrap_or(0);
        if !permanent.contains(&task.path) && count < MAX_AUTO_RETRIES {
            eligible.push(task);
        } else {
            kept.push(task);
        }
    }
    *all = kept;
    if !eligible.is_empty() {
        tracker.dirty.store(true, Ordering::Release);
    }
    eligible
}

pub(super) fn requeue_retries_after_success(ctx: &WorkerContext) {
    if ctx.retry_ref.lock().is_empty() {
        return;
    }
    let retries = take_eligible_auto_retries(&ctx.retry_ref, &ctx.retry_tracker);
    if retries.is_empty() {
        return;
    }
    log::info!(
        "Network active. Re-queuing {} retry item(s).",
        retries.len()
    );
    {
        let mut state = ctx.state_ref.lock();
        let mut batch_state = ctx.batch_notify.lock();
        activate_batch_if_needed(&mut batch_state, &state);
        account_requeued_tasks(&mut state, retries.len());
    }
    spawn_channel_enqueue(ctx.sender.clone(), ctx.cancel.clone(), retries);
}

/// Periodically persist `retry_list` to `retries.json` when modified so crashes don't lose retries.
pub(super) fn spawn_retry_checkpointer(qm: &QueueManager) {
    let dirty = qm.retry_tracker.dirty.clone();
    let retry_list = qm.retry_list.clone();
    let retry_path = qm.retry_path.clone();
    let cancel = qm.shutdown_token.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(RETRY_CHECKPOINT_INTERVAL) => {}
            }
            if dirty.swap(false, Ordering::AcqRel) {
                let snapshot = retry_list.lock().clone();
                let path = retry_path.clone();
                let _ = tokio::task::spawn_blocking(move || save_retries(&path, &snapshot)).await;
            }
        }
    });
}

pub(super) fn retry_file_path() -> PathBuf {
    let mut path = crate::profile::cache_dir()
        .unwrap_or_else(|| PathBuf::from("~/.cache").join(crate::profile::dir_segment()));
    path.push("retries.json");
    path
}

/// Load persisted retries without wiping disk first; checkpointer updates it once drained.
pub(super) fn load_and_clear_retries(
    retry_path: &PathBuf,
    shared_state: &Arc<parking_lot::Mutex<AppState>>,
) -> Vec<FileTask> {
    let loaded_retries = load_retries(retry_path);
    if !loaded_retries.is_empty() {
        log::info!("Loaded {} item(s) from retry queue.", loaded_retries.len());
        shared_state.lock().failed_count = loaded_retries.len();
    }
    loaded_retries
}

/// Paths already waiting in the queue, so duplicates of retried files aren't queued twice.
pub(super) fn pending_paths_of(tasks: &[FileTask]) -> HashSet<String> {
    tasks.iter().map(|task| task.path.clone()).collect()
}

/// Re-queue persisted retries after startup so the main daemon can settle first.
pub(super) fn spawn_retry_requeue(qm: &QueueManager, loaded_retries: Vec<FileTask>) {
    if loaded_retries.is_empty() {
        return;
    }
    let sender = qm.sender.clone();
    let state_ref = qm.shared_state.clone();
    let batch_notify_state = qm.batch_notify_state.clone();
    let dirty = qm.retry_tracker.dirty.clone();
    let cancel = qm.shutdown_token.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
        {
            let mut s = state_ref.lock();
            let mut batch_state = batch_notify_state.lock();
            activate_batch_if_needed(&mut batch_state, &s);
            account_requeued_tasks(&mut s, loaded_retries.len());
        }
        dirty.store(true, Ordering::Release);
        spawn_channel_enqueue(sender, cancel, loaded_retries);
    });
}
