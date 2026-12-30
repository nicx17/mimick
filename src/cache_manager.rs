//! Unified prune + clear over every on-disk cache subdirectory.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

static DISK_CACHE_ENABLED: AtomicBool = AtomicBool::new(true);
static EPHEMERAL_DIR: parking_lot::Mutex<Option<tempfile::TempDir>> = parking_lot::Mutex::new(None);

pub fn set_enabled(enabled: bool) {
    DISK_CACHE_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn is_enabled() -> bool {
    DISK_CACHE_ENABLED.load(Ordering::Relaxed)
}

fn ephemeral_root() -> Option<PathBuf> {
    let mut slot = EPHEMERAL_DIR.lock();
    if let Some(dir) = slot.as_ref() {
        return Some(dir.path().to_path_buf());
    }
    let prefix = format!("{}-ephemeral-", crate::profile::dir_segment());
    let created = match dirs::runtime_dir() {
        Some(rt) => tempfile::Builder::new().prefix(&prefix).tempdir_in(rt),
        None => tempfile::Builder::new().prefix(&prefix).tempdir(),
    }
    .ok()?;
    let path = created.path().to_path_buf();
    *slot = Some(created);
    Some(path)
}

/// Directory for OS handoff files (`video`, `open-in`, `drag_export`).
/// Uses the persistent cache when enabled, or a secure random temp folder purged on exit.
pub fn handoff_dir(subdir: &str) -> Option<PathBuf> {
    handoff_dir_for(is_enabled(), subdir)
}

fn handoff_dir_for(enabled: bool, subdir: &str) -> Option<PathBuf> {
    if enabled {
        crate::profile::cache_dir().map(|dir| dir.join(subdir))
    } else {
        ephemeral_root().map(|root| root.join(subdir))
    }
}

/// Remove ephemeral handoff files created while disk caching was disabled.
pub fn cleanup_ephemeral_blocking() {
    let _ = EPHEMERAL_DIR.lock().take();
}

/// Cache subdirectories managed by normal LRU pruning and "Clear Cache".
/// Pinned offline albums live in a sibling `offline/` subdir under `cache_dir()`
/// so external OS cache clears include them, while in-app Clear Cache / pruning keeps them.
pub const CACHE_SUBDIRS: &[&str] = &[
    "thumbnails",
    "raw_decode",
    "exif",
    "video",
    "preview",
    "open-in",
    "drag_export",
    "metadata",
    "map_tiles",
];

const SHUMATE_MAP_IDS: &[&str] = &[
    "versatiles-satellite",
    "opentopomap",
    "humanitarian",
    "cyclosm",
];

/// Yield to the scheduler every N file ops during a prune sweep.
const YIELD_EVERY: usize = 64;

fn cache_root() -> Option<PathBuf> {
    crate::profile::cache_dir()
}

fn managed_cache_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = cache_root()
        .map(|root| CACHE_SUBDIRS.iter().map(|s| root.join(s)).collect())
        .unwrap_or_default();
    if let Some(shumate_root) = dirs::cache_dir().map(|d| d.join("shumate"))
        && let Ok(entries) = std::fs::read_dir(shumate_root)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(s) = name.to_str()
                && (s.starts_with("mimick-") || SHUMATE_MAP_IDS.contains(&s))
            {
                dirs.push(entry.path());
            }
        }
    }
    dirs
}

/// Remove every managed cache subdir. Call from `spawn_blocking`.
pub fn clear_all_blocking() -> Result<(), String> {
    let mut first_error: Option<String> = None;
    for dir in managed_cache_dirs() {
        if !dir.exists() {
            continue;
        }
        if let Err(err) = std::fs::remove_dir_all(&dir)
            && first_error.is_none()
        {
            first_error = Some(format!("{}: {}", dir.display(), err));
        }
    }
    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Bytes used by every managed cache subdir. Call from `spawn_blocking`.
pub fn total_size_blocking() -> u64 {
    let (mut entries, mut total) = (Vec::new(), 0);
    for dir in managed_cache_dirs() {
        collect_files(&dir, &mut entries, &mut total);
    }
    total
}

/// A file read from the cache counts as recently used, so pruning keeps it; at most once a day,
/// to keep reads from turning into writes.
pub fn mark_used(path: &std::path::Path) {
    const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let now = SystemTime::now();
    let stale = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| is_stale(modified, now, STALE_AFTER));
    if stale && let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(now);
    }
}

fn is_stale(modified: SystemTime, now: SystemTime, after: std::time::Duration) -> bool {
    now.duration_since(modified).is_ok_and(|age| age > after)
}

/// LRU-evict files across all subdirs until total size ≤ `cap_bytes`.
pub fn prune_all_blocking(cap_bytes: u64) {
    let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for dir in managed_cache_dirs() {
        collect_files(&dir, &mut entries, &mut total);
    }
    if total <= cap_bytes {
        return;
    }
    entries.sort_by_key(|(_, _, mtime)| *mtime);
    let mut count: usize = 0;
    for (path, size, _) in entries {
        if total <= cap_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
        count += 1;
        if count.is_multiple_of(YIELD_EVERY) {
            std::thread::yield_now();
        }
    }
}

fn collect_files(
    dir: &std::path::Path,
    out: &mut Vec<(PathBuf, u64, SystemTime)>,
    total: &mut u64,
) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            collect_files(&path, out, total);
            continue;
        }
        let size = metadata.len();
        let mtime = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        *total = total.saturating_add(size);
        out.push((path, size, mtime));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_files_untouched_for_a_day_are_marked_again() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10 * 86_400);
        let day = Duration::from_secs(86_400);
        assert!(is_stale(now - 2 * day, now, day));
        assert!(!is_stale(now - day / 2, now, day));
        assert!(!is_stale(now + day, now, day));
    }

    #[test]
    fn handoff_dir_uses_ephemeral_temp_when_disabled() {
        let ephemeral = handoff_dir_for(false, "video").unwrap();
        assert!(ephemeral.is_absolute());
        assert!(ephemeral.ends_with("video"));
        if let Some(persistent) = handoff_dir_for(true, "video") {
            assert_ne!(persistent, ephemeral);
        }
    }
}
