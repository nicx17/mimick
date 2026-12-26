//! Two-tier (memory + disk) thumbnail cache for the library grid.
//!
//! Remote thumbnails are fetched via the API client and decoded into
//! GDK textures. An LRU memory cache with a configurable byte budget
//! keeps hot textures in RAM, while a persistent disk cache avoids
//! redundant network requests across sessions. In-flight deduplication
//! ensures concurrent requests for the same asset coalesce into one load.

use gettextrs::gettext;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gdk4::Texture;
use tokio::sync::{Semaphore, watch};

use crate::api_client::{ImmichApiClient, ThumbnailSize};

mod decode;
mod local;
mod memory;
mod screen;
pub(in crate::library) use decode::decode_fast_in_process;
#[cfg(test)]
use decode::read_cached_texture;
use decode::{check_cancelled, decode_to_scaled_texture, read_cached_bytes, target_dim_for_bucket};
use memory::{SizedLruCache, memory_budget, read_meminfo_total_bytes, split_budget};

const FALLBACK_CPUS: usize = 4;
const SMALL_LOAD_MAX: usize = 16;
const LARGE_LOAD_MAX: usize = 6;

type InflightSlot = Option<Result<Texture, String>>;
type InflightRx = watch::Receiver<InflightSlot>;
type InflightMap = Arc<Mutex<HashMap<String, InflightRx>>>;

/// Guard that cleans up in-flight channel entries on drop.
struct InflightGuard {
    inflight: InflightMap,
    key: String,
    tx: watch::Sender<InflightSlot>,
}

impl InflightGuard {
    /// Publish the load result to all listening subscribers.
    fn publish(&self, result: Result<Texture, String>) {
        let _ = self.tx.send(Some(result));
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let mut map = self.inflight.lock();
        map.remove(&self.key);
    }
}

/// Helper to await an in-flight thumbnail load result from a subscriber channel.
async fn await_inflight(mut rx: InflightRx) -> Result<Texture, String> {
    if let Some(result) = rx.borrow_and_update().clone() {
        return result;
    }
    match rx.changed().await {
        Ok(()) => rx
            .borrow()
            .clone()
            .unwrap_or_else(|| Err(gettext("Thumbnail load cancelled"))),
        Err(_) => Err(gettext("Thumbnail load cancelled")),
    }
}

#[derive(Clone, Copy)]
enum CacheTier {
    Grid,
    Preview,
}

struct RemoteThumbReq<'a> {
    asset_id: &'a str,
    size: ThumbnailSize,
    edited: bool,
    key: String,
    max_dim: i32,
    tier: CacheTier,
}

/// A combined memory (LRU) and disk-based caching manager for remote and local assets.
pub struct ThumbnailCache {
    api_client: std::sync::Arc<ImmichApiClient>,
    memory: Mutex<SizedLruCache>,
    previews: Mutex<SizedLruCache>,
    cache_dir: PathBuf,
    disk_cache_enabled: AtomicBool,
    small_semaphore: Arc<Semaphore>,
    large_semaphore: Arc<Semaphore>,
    inflight: InflightMap,
}

impl ThumbnailCache {
    /// Construct a new thumbnail cache manager. Disk pruning is handled
    /// centrally by `cache_manager` at startup, not here.
    pub fn new(
        api_client: std::sync::Arc<ImmichApiClient>,
        memory_limit_mb: u32,
        disk_cache_enabled: bool,
    ) -> Self {
        let cache_dir = crate::profile::cache_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp").join(crate::profile::dir_segment()))
            .join("thumbnails");

        let max_bytes = memory_budget(memory_limit_mb, read_meminfo_total_bytes().unwrap_or(0));
        let (grid_bytes, preview_bytes) = split_budget(max_bytes);
        let cpus = std::thread::available_parallelism()
            .map(std::num::NonZero::get)
            .unwrap_or(FALLBACK_CPUS);
        let small = SMALL_LOAD_MAX.min(cpus.saturating_mul(2)).max(2);
        let large = LARGE_LOAD_MAX.min(cpus).max(2);
        log::info!(
            "ThumbnailCache memory budget: grid={} MB preview={} MB (limit {} MB), disk_cache={}, concurrency small={} large={}",
            grid_bytes / (1024 * 1024),
            preview_bytes / (1024 * 1024),
            memory_limit_mb,
            disk_cache_enabled,
            small,
            large,
        );

        Self {
            api_client,
            memory: Mutex::new(SizedLruCache::new("grid", grid_bytes)),
            previews: Mutex::new(SizedLruCache::new("preview", preview_bytes)),
            cache_dir,
            disk_cache_enabled: AtomicBool::new(disk_cache_enabled),
            small_semaphore: Arc::new(Semaphore::new(small)),
            large_semaphore: Arc::new(Semaphore::new(large)),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    #[cfg(test)]
    fn new_for_test(
        api_client: std::sync::Arc<ImmichApiClient>,
        cache_dir: PathBuf,
        max_bytes: usize,
    ) -> Self {
        let (grid_bytes, preview_bytes) = split_budget(max_bytes);
        Self {
            api_client,
            memory: Mutex::new(SizedLruCache::new("grid", grid_bytes)),
            previews: Mutex::new(SizedLruCache::new("preview", preview_bytes)),
            cache_dir,
            disk_cache_enabled: AtomicBool::new(true),
            small_semaphore: Arc::new(Semaphore::new(SMALL_LOAD_MAX)),
            large_semaphore: Arc::new(Semaphore::new(LARGE_LOAD_MAX)),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn set_disk_cache_enabled(&self, enabled: bool) {
        self.disk_cache_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn disk_cache_enabled(&self) -> bool {
        self.disk_cache_enabled.load(Ordering::Relaxed)
    }

    fn cache_for(&self, tier: CacheTier) -> &Mutex<SizedLruCache> {
        match tier {
            CacheTier::Grid => &self.memory,
            CacheTier::Preview => &self.previews,
        }
    }

    /// Retrieve a thumbnail texture from memory if present, updating LRU recency.
    pub fn get_cached(&self, asset_id: &str, size: ThumbnailSize) -> Option<Texture> {
        self.get_fitted(asset_id, size, None)
    }

    /// `get_cached` for a grid tile decoded at `fit` pixels instead of the bucket's full size.
    pub fn get_fitted(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
        fit: Option<u32>,
    ) -> Option<Texture> {
        let (key, _) = memory_target(asset_id, size, false, fit);
        self.memory.lock().get(&key)
    }

    /// Read-only lookup across candidate edges and optional fallback bucket under one lock.
    pub fn peek_fitted_any(
        &self,
        asset_id: &str,
        bucket: ThumbnailSize,
        edges: &[Option<u32>],
        fallback: Option<ThumbnailSize>,
    ) -> Option<Texture> {
        let memory = self.memory.lock();
        for size in std::iter::once(bucket).chain(fallback) {
            for &edge in edges {
                let (key, _) = memory_target(asset_id, size, false, edge);
                if let Some(texture) = memory.peek(&key) {
                    return Some(texture);
                }
            }
        }
        None
    }

    /// Same as `get_cached` but does not touch LRU order. Use for read-only
    /// per-frame paint lookups.
    pub fn peek_cached(&self, asset_id: &str, size: ThumbnailSize) -> Option<Texture> {
        self.peek_fitted(asset_id, size, None)
    }

    pub fn peek_fitted(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
        fit: Option<u32>,
    ) -> Option<Texture> {
        let (key, _) = memory_target(asset_id, size, false, fit);
        self.memory.lock().peek(&key)
    }

    /// Preview texture from memory; edited renders are cached apart from unedited ones.
    pub fn get_cached_preview(&self, asset_id: &str, edited: bool) -> Option<Texture> {
        let key = cache_key(asset_id, ThumbnailSize::Preview, edited);
        self.previews.lock().get(&key)
    }

    /// (entries, current_bytes, max_bytes, evictions_since_last_call).
    pub fn cache_stats(&self) -> (usize, usize, usize, usize) {
        self.memory.lock().stats()
    }

    fn semaphore_for(&self, size: ThumbnailSize) -> Arc<Semaphore> {
        match size {
            ThumbnailSize::Thumbnail => self.small_semaphore.clone(),
            ThumbnailSize::Preview | ThumbnailSize::Fullsize => self.large_semaphore.clone(),
        }
    }

    /// Asynchronously fetch a remote thumbnail with default non-cancellable execution.
    pub async fn load_thumbnail(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
    ) -> Result<Texture, String> {
        self.load_thumbnail_cancellable(asset_id, size, || false)
            .await
    }

    /// Asynchronously fetch a remote thumbnail with cancellable hook support.
    pub async fn load_thumbnail_cancellable<F>(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
        is_cancelled: F,
    ) -> Result<Texture, String>
    where
        F: Fn() -> bool,
    {
        self.load_fitted_cancellable(asset_id, size, None, is_cancelled)
            .await
    }

    /// Grid tile load decoded at `fit` pixels; the server and disk copies stay full size.
    pub async fn load_fitted_cancellable<F>(
        &self,
        asset_id: &str,
        size: ThumbnailSize,
        fit: Option<u32>,
        is_cancelled: F,
    ) -> Result<Texture, String>
    where
        F: Fn() -> bool,
    {
        let (key, max_dim) = memory_target(asset_id, size, false, fit);
        let req = RemoteThumbReq {
            asset_id,
            size,
            edited: false,
            key,
            max_dim,
            tier: CacheTier::Grid,
        };
        self.load_remote(req, is_cancelled).await
    }

    /// Lightbox preview, or Immich's edited render of it when `edited` is set.
    pub async fn load_preview(&self, asset_id: &str, edited: bool) -> Result<Texture, String> {
        let (key, max_dim) = memory_target(asset_id, ThumbnailSize::Preview, edited, None);
        let req = RemoteThumbReq {
            asset_id,
            size: ThumbnailSize::Preview,
            edited,
            key,
            max_dim,
            tier: CacheTier::Preview,
        };
        self.load_remote(req, || false).await
    }

    /// Memory cache, then in-flight request, then disk cache, then the server.
    async fn load_remote<F>(
        &self,
        req: RemoteThumbReq<'_>,
        is_cancelled: F,
    ) -> Result<Texture, String>
    where
        F: Fn() -> bool,
    {
        if let Some(texture) = self.cache_for(req.tier).lock().lookup(&req.key) {
            return Ok(texture);
        }

        let guard = match self.enter_inflight(&req.key) {
            Ok(guard) => guard,
            Err(rx) => return await_inflight(rx).await,
        };
        let result = self.fetch_remote_thumbnail(&req, &is_cancelled).await;
        guard.publish(result.clone());
        result
    }

    /// Internal helper that performs the actual network request and disk backup logic.
    async fn fetch_remote_thumbnail(
        &self,
        req: &RemoteThumbReq<'_>,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Texture, String> {
        check_cancelled(is_cancelled)?;
        let _permit = self
            .semaphore_for(req.size)
            .acquire_owned()
            .await
            .map_err(|err| err.to_string())?;
        check_cancelled(is_cancelled)?;
        if let Some(texture) = self.cache_for(req.tier).lock().get(&req.key) {
            return Ok(texture);
        }

        let cache_file = self
            .disk_cache_enabled()
            .then(|| self.cache_file(req.asset_id, req.size, req.edited));
        if let Some(file) = &cache_file
            && let Some(bytes) = read_cached_bytes(file.clone()).await?
        {
            return self
                .decode_into_memory(bytes, req.max_dim, &req.key, req.tier)
                .await;
        }
        if let Some(pinned) = pinned_offline_thumb(req.asset_id, req.size, req.edited)
            && let Some(bytes) = read_cached_bytes(pinned).await?
        {
            return self
                .decode_into_memory(bytes, req.max_dim, &req.key, req.tier)
                .await;
        }

        check_cancelled(is_cancelled)?;
        let bytes = self
            .api_client
            .fetch_thumbnail(req.asset_id, req.size, req.edited)
            .await?;
        if let Some(file) = cache_file {
            write_cache_bytes(file, bytes.clone()).await;
        }
        self.decode_into_memory(bytes, req.max_dim, &req.key, req.tier)
            .await
    }

    /// Decode thumbnail bytes to fit `max_dim` and keep the texture in `tier` under `key`.
    async fn decode_into_memory(
        &self,
        bytes: Vec<u8>,
        max_dim: i32,
        key: &str,
        tier: CacheTier,
    ) -> Result<Texture, String> {
        let texture = decode_to_scaled_texture(bytes, max_dim)
            .await
            .map_err(|err| err.to_string())?;
        self.cache_for(tier)
            .lock()
            .insert(key.to_string(), texture.clone());
        Ok(texture)
    }

    /// Purge all memory caches and completely delete the disk cache directory.
    pub fn clear(&self) -> Result<(), String> {
        self.memory.lock().clear();
        self.previews.lock().clear();
        if self.cache_dir.exists() {
            std::fs::remove_dir_all(&self.cache_dir).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    /// Forgets an asset's thumbnails and previews, in memory and on disk, after Immich re-renders it.
    pub fn forget(&self, asset_id: &str) {
        self.memory.lock().remove_asset(asset_id);
        self.previews.lock().remove_asset(asset_id);
        let sizes = [
            ThumbnailSize::Thumbnail,
            ThumbnailSize::Preview,
            ThumbnailSize::Fullsize,
        ];
        for size in sizes {
            for edited in [false, true] {
                let _ = std::fs::remove_file(self.cache_file(asset_id, size, edited));
            }
        }
    }

    pub fn set_memory_limit(&self, limit_mb: u32) {
        let max_bytes = memory_budget(limit_mb, read_meminfo_total_bytes().unwrap_or(0));
        let (grid_bytes, preview_bytes) = split_budget(max_bytes);
        log::info!(
            "Thumbnail cache limit set to {} MB (grid={} MB preview={} MB)",
            limit_mb,
            grid_bytes / (1024 * 1024),
            preview_bytes / (1024 * 1024),
        );
        self.memory.lock().set_max_bytes(grid_bytes);
        self.previews.lock().set_max_bytes(preview_bytes);
    }

    /// Drop every cached texture from RAM without touching the disk cache.
    /// Invoked when the library window closes so the texture memory is
    /// released until the user reopens it.
    pub fn clear_memory(&self) {
        let mut memory = self.memory.lock();
        let mut previews = self.previews.lock();
        log::info!(
            "Thumbnail cache released on window close: grid[{}] preview[{}]",
            memory.summary(),
            previews.summary(),
        );
        memory.clear();
        previews.clear();
    }

    /// Return the physical disk cache path for a remote asset thumbnail.
    fn cache_file(&self, asset_id: &str, size: ThumbnailSize, edited: bool) -> PathBuf {
        self.cache_dir.join(cache_key(asset_id, size, edited))
    }

    /// Return the physical disk cache path for a local folder asset thumbnail.
    /// Register or join an ongoing in-flight loading request for a key.
    fn enter_inflight(&self, key: &str) -> Result<InflightGuard, InflightRx> {
        let mut map = self.inflight.lock();
        if let Some(rx) = map.get(key) {
            return Err(rx.clone());
        }
        let (tx, rx) = watch::channel::<InflightSlot>(None);
        map.insert(key.to_string(), rx);
        Ok(InflightGuard {
            inflight: self.inflight.clone(),
            key: key.to_string(),
            tx,
        })
    }
}

/// Construct a cache key string for remote assets; edited renders get their own `-edited` keys.
fn pinned_offline_thumb(asset_id: &str, size: ThumbnailSize, edited: bool) -> Option<PathBuf> {
    let root = crate::offline_cache::pinned::active_offline_root()?;
    let exact = crate::offline_cache::pinned::thumb_path(&root, asset_id, size, edited);
    if exact.exists() {
        return Some(exact);
    }
    if size != ThumbnailSize::Preview {
        let fallback = crate::offline_cache::pinned::thumb_path(
            &root,
            asset_id,
            ThumbnailSize::Preview,
            edited,
        );
        if fallback.exists() {
            return Some(fallback);
        }
    }
    None
}

fn cache_key(asset_id: &str, size: ThumbnailSize, edited: bool) -> String {
    memory_key(asset_id, size, edited, None)
}

fn memory_key(asset_id: &str, size: ThumbnailSize, edited: bool, edge: Option<i32>) -> String {
    let bucket = match size {
        ThumbnailSize::Thumbnail => "thumbnail",
        ThumbnailSize::Preview => "preview",
        ThumbnailSize::Fullsize => "fullsize",
    };
    let edited = if edited { "-edited" } else { "" };
    match edge {
        Some(edge) => format!("{bucket}{edited}@{edge}:{asset_id}"),
        None => format!("{bucket}{edited}:{asset_id}"),
    }
}

fn memory_target(
    asset_id: &str,
    size: ThumbnailSize,
    edited: bool,
    fit: Option<u32>,
) -> (String, i32) {
    let full = target_dim_for_bucket(size);
    let edge = fit
        .and_then(|edge| i32::try_from(edge).ok())
        .filter(|&edge| edge < full);
    (
        memory_key(asset_id, size, edited, edge),
        edge.unwrap_or(full),
    )
}

/// Construct a cache key string for local assets using hashed paths.
fn local_cache_key(asset_id: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    asset_id.hash(&mut hasher);
    format!("local-thumbnail-v2:{:x}", hasher.finish())
}

/// Best-effort write of downloaded thumbnail bytes to the disk cache.
async fn write_cache_bytes(cache_file: PathBuf, bytes: Vec<u8>) {
    let _ = tokio::task::spawn_blocking(move || {
        if let Err(err) = crate::util::atomic_write(&cache_file, &bytes) {
            log::debug!(
                "Thumbnail disk cache write failed for {}: {err}",
                cache_file.display()
            );
        }
    })
    .await;
}

#[cfg(test)]
mod tests;
