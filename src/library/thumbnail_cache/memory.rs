//! Byte-budgeted LRU texture storage and RAM sizing helpers for [`super::ThumbnailCache`].

use gdk4::Texture;
use gdk4::prelude::TextureExt;
use lru::LruCache;

/// LRU Cache that limits memory usage based on estimated byte size.
pub(super) struct SizedLruCache {
    label: &'static str,
    pub(super) inner: LruCache<String, Texture>,
    pub(super) current_bytes: usize,
    max_bytes: usize,
    evictions_since_log: usize,
    pub(super) hits: u64,
    pub(super) misses: u64,
    pub(super) evictions: u64,
    pub(super) full: bool,
}

impl SizedLruCache {
    /// Construct a new LRU cache with a specific byte limit.
    pub(super) fn new(label: &'static str, max_bytes: usize) -> Self {
        Self {
            label,
            inner: LruCache::unbounded(),
            current_bytes: 0,
            max_bytes,
            evictions_since_log: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
            full: false,
        }
    }

    pub(super) fn stats(&mut self) -> (usize, usize, usize, usize) {
        let evictions = self.evictions_since_log;
        self.evictions_since_log = 0;
        (
            self.inner.len(),
            self.current_bytes,
            self.max_bytes,
            evictions,
        )
    }

    /// Retrieve a texture from the cache if present, updating LRU recency.
    pub(super) fn get(&mut self, key: &str) -> Option<Texture> {
        self.inner.get(key).cloned()
    }

    pub(super) fn peek(&self, key: &str) -> Option<Texture> {
        self.inner.peek(key).cloned()
    }

    pub(super) fn lookup(&mut self, key: &str) -> Option<Texture> {
        let found = self.get(key);
        if found.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        found
    }

    /// Insert a texture into the cache, evicting entries to respect the byte budget.
    pub(super) fn insert(&mut self, key: String, texture: Texture) {
        let added = estimate_texture_bytes(&texture);
        if let Some(previous) = self.inner.put(key, texture) {
            self.current_bytes = self
                .current_bytes
                .saturating_sub(estimate_texture_bytes(&previous));
        }
        self.current_bytes = self.current_bytes.saturating_add(added);
        self.evict_to_budget();
    }

    /// Drops every entry for `asset_id`; all its keys end in `:{asset_id}`.
    pub(super) fn remove_asset(&mut self, asset_id: &str) {
        let suffix = format!(":{asset_id}");
        let keys: Vec<String> = self
            .inner
            .iter()
            .filter(|(key, _)| key.ends_with(&suffix))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(texture) = self.inner.pop(&key) {
                self.current_bytes = self
                    .current_bytes
                    .saturating_sub(estimate_texture_bytes(&texture));
            }
        }
    }

    pub(super) fn set_max_bytes(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
        self.evict_to_budget();
    }

    fn evict_to_budget(&mut self) {
        let evictions_before = self.evictions;
        while self.current_bytes > self.max_bytes {
            let Some((_key, removed)) = self.inner.pop_lru() else {
                break;
            };
            self.current_bytes = self
                .current_bytes
                .saturating_sub(estimate_texture_bytes(&removed));
            self.evictions_since_log += 1;
            self.evictions += 1;
        }
        if self.evictions > evictions_before && !self.full {
            self.full = true;
            log::info!(
                "Thumbnail {} cache reached its budget, evicting least recently used: {}",
                self.label,
                self.summary()
            );
        }
    }

    /// Clear all cached items, drop backing storage, and reset the byte counter.
    pub(super) fn clear(&mut self) {
        self.inner = LruCache::unbounded();
        self.current_bytes = 0;
        self.full = false;
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "entries={} used={}MB budget={}MB hits={} misses={} evictions={}",
            self.inner.len(),
            self.current_bytes / (1024 * 1024),
            self.max_bytes / (1024 * 1024),
            self.hits,
            self.misses,
            self.evictions,
        )
    }
}

/// Estimate memory byte size occupied by a texture.
pub(super) fn estimate_texture_bytes(texture: &Texture) -> usize {
    texture.width().max(1) as usize * texture.height().max(1) as usize * 4
}

/// The user's limit, but never more than half of `total_ram` (when known) so phones stay usable.
pub(super) fn memory_budget(limit_mb: u32, total_ram: usize) -> usize {
    let limit = limit_mb as usize * 1024 * 1024;
    if total_ram == 0 {
        return limit;
    }
    limit.min(total_ram / 2)
}

/// Carve `total_budget` into `(grid_bytes, preview_bytes)` so lightbox frames never evict grid tiles.
pub(super) fn split_budget(total_budget: usize) -> (usize, usize) {
    const MB: usize = 1024 * 1024;
    let preview = if total_budget < 64 * MB {
        total_budget / 2
    } else {
        (total_budget / 4).clamp(32 * MB, 192 * MB)
    };
    (total_budget.saturating_sub(preview), preview)
}

pub(super) fn read_meminfo_total_bytes() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: usize = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb.saturating_mul(1024));
        }
    }
    None
}
