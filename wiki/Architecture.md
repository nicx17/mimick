# Architecture Overview

This document describes the high-level architecture of `mimick`, a Linux desktop daemon and client for syncing media to Immich.

## System Components

The application is a **single-process** Rust daemon using the GTK4/Tokio runtime with application ID `dev.nicx.mimick`.

```mermaid
graph TD
    User[User] -->|Clicks Library| Tray[System Tray Icon - ksni]
    Tray -->|tokio::sync::watch channel| Main[GTK Main Loop - main.rs]

    subgraph Daemon [Primary Process]
        Main --> Monitor[File Monitor - notify crate]
        Main --> QueueManager[Queue Manager]
        Main --> SharedState["Arc<Mutex<AppState>> - in memory"]
        Main --> RuntimeEnv[Runtime Environment Checks]
        Main --> StartupScan[Startup Catch-Up Scan]
        Main --> RemoteSync[Remote Album Reconciler - 5 min loop]

        Monitor -->|File Events + SHA-1| QueueManager
        StartupScan -->|Unsynced files| QueueManager
        RemoteSync -->|Diff & re-queue| QueueManager
        QueueManager -->|1-10 async workers| API[Immich API Client - shared]
        QueueManager -->|Update directly| SharedState
        QueueManager -->|Pause policy checks| RuntimeEnv

        API -->|LAN / WAN failover| Immich[(Immich Server)]
    end

    subgraph Library UI [GTK4 / Libadwaita]
        Window[Library / Settings Window] -->|500ms timer| SharedState
        Window -->|Diagnostics export| Diagnostics[diagnostics.rs]
        Window -->|Fetch / Bidirectional Sync| API
        Window -->|Server thumbnails + ThumbHash placeholder| ThumbCache[Thumbnail Cache - LRU + disk]
        Window --> LocalSource[Local Source Enumeration]
        Window --> LocalExif[Local EXIF Parser]
        Window --> Lightbox[Lightbox + Multi-format Decoders]
        Lightbox -->|libraw, libheif-rs, jxl-oxide, resvg, psd, turbojpeg| ThumbCache
        Lightbox -->|In-app playback: GstPlay + gtk4paintablesink| VideoPlayer[Video Player]
        Lightbox -->|Open with: spawn_video_handoff| ExternalPlayer[Chosen External App]
        LocalSource -->|Synthetic asset rows| Window
        LocalExif -->|Cached EXIF| Window
    end

    Main -->|present / set_visible| Window

    subgraph Storage
        Config["config.json (~/.config/mimick/)"]
        Keyring[Keyring - oo7 via Secure Portal / D-Bus]
        RetryFile["retries.json (~/.cache/mimick/) - written on shutdown only"]
        StateFile["status.json (~/.cache/mimick/) - written on shutdown only"]
        ThumbStore["thumbnails/ (~/.cache/mimick/thumbnails/)"]
        RawCache["raw_decode/ (~/.cache/mimick/raw_decode/)"]
        ExifCache["exif/ (~/.cache/mimick/exif/)"]
        VideoCache["video/ (~/.cache/mimick/video/) - Open with handoff"]
        SyncIndex["synced_index.json (~/.local/share/mimick/)"]
    end

    Window -->|Read/Write| Config
    Window -->|Read/Write| Keyring
    Main -->|Read on startup, Write on exit| StateFile
    QueueManager -->|Write on exit| RetryFile
    Main -->|Read/Write| SyncIndex
    ThumbCache -->|LRU / Write| ThumbStore
    Lightbox -->|Demosaic cache write| RawCache
    LocalExif -->|Write| ExifCache
    Lightbox -->|Remote video download| VideoCache
    Diagnostics -->|Copy selected files| Storage
```

## Component Details

### 1. Core Daemon (`src/main.rs`)

Initializes the GTK4 `adw::Application` with ID `dev.nicx.mimick`. Only the primary instance (determined via D-Bus single-instance enforcement) spawns daemon services. Secondary processes forward their command line to the primary via GTK's single-instance mechanism.

- `connect_command_line` opens the library window when `--settings` or `--library` is passed **or** when `cmdline.is_remote()` is true (user clicks the app icon while the daemon is already running)
- Shared `Arc<Mutex<AppState>>` is created before all closures and threaded into both `connect_startup` (workers) and `connect_command_line` (library window)
- Shared `AppContext` is stored in a `OnceLock` and reused by UI windows and shutdown paths (single API client, queue manager, monitor handle)
- `main/ui_lifecycle.rs` handles the command line, tray, window opening, and shutdown; `main/file_events.rs` runs the file event loop, the catch-up scan, and the **Sync Now** listener

### 2. File Monitor (`src/monitor.rs`)

Uses the `notify` crate for inotify-based filesystem events. Inside Flatpak, falls back to a polling watcher so portal-backed directories continue to sync reliably.

- Filters to media extensions only
- Applies per-folder rules before queueing files
- Ignores temporary files until the final media filename exists
- 2-second debounce per path
- Per-file `wait_for_file_completion` (async, Tokio task -- no OS thread per file)
- SHA-1 checksum via 64KB chunked `spawn_blocking` (no load into RAM)
- Supports live watch-path replacement via `MonitorHandle` without restarting the daemon

### 3. Queue Manager (`src/queue_manager.rs`)

Thread-safe upload orchestrator using a single `Arc<Mutex<AppState>>` for all counters and status.

- **Configurable async workers** (1-10, default 3) sharing one `mpsc::Receiver` via `Arc<tokio::sync::Mutex>`
- Workers update `AppState` directly in memory -- no disk writes during uploads
- **In-memory retry list** (`Arc<std::sync::Mutex<Vec<FileTask>>>`): retries on next successful upload (network recovery), flushed to disk only on graceful shutdown via `QueueManager::flush_retries()`
- Reads persisted retries from disk on startup (crash recovery); re-queues after 5s delay
- Supports manual `Pause / Resume`, `Sync Now`, queue inspection, per-item retry, retry-all, and failed-queue clearing
- Records recent queue events and pause reasons in shared state for UI visibility and diagnostics
- The `QueueManager` lives in `AppContext`; shutdown calls `flush_retries()` from the shared handle after `app.run()` returns
- Environment-aware pause policy: metered network, battery power, and quiet-hours window deferral
- `queue_manager/progress.rs` runs the worker loop and retry requeueing, `upload.rs` uploads one file and reads and writes the retry file, and `batch_notifications.rs` schedules the batch summary

### 4. API Client (`src/api_client/`)

- LAN-first, WAN fallback connectivity check
- Active URL cached in `Mutex<Option<String>>`; cleared on network error to force re-check
- Files streamed with `reqwest::multipart::Part::stream_with_length` -- zero RAM buffering
- Full 40-char SHA-1 hex used as `device_asset_id` for reliable Immich server-side deduplication
- Connection pool: up to 24 idle connections per host (one per download slot below), 90s idle timeout, so thumbnail bursts reuse connections
- Image downloads use two permit pools: 16 for grid thumbnails and 8 for previews and originals, so the lightbox never waits behind the grid
- Explore places come from `GET /api/search/cities` (one asset per city), falling back to paging `/api/search/metadata` when that fails
- Single shared instance via `AppContext` -- no new reqwest pool per window open
- Structured error diagnostics with actionable guidance for common failure modes
- Extended endpoints for library integration (Explore, Albums, Search, Smart Search, OCR)
- Request and response types live in `models.rs`; album zip downloads (`download.rs`) ask `/api/download/info` how Immich splits the album and stream each part from `/api/download/archive`

### 5. Library View & Settings UI (`src/settings_window/`, `src/library/`)

- The settings window (`settings_window/`) has **Status** and **Settings** pages; when the Library View is on, the library window (`library/`) opens instead and settings stay one click away.
- Built on demand from `AppContext`; close destroys the window (unless background sync is disabled, in which case the app quits)
- Includes distinct library pages: **Photos**, **Explore**, **Albums**, and **Search**.
- Supports manual uploads via the `upload_picker` module, directly enqueueing multi-file selections.
- The main menu's **Keyboard Shortcuts** item (`win.shortcuts`, **Ctrl+?**) opens an `AdwShortcutsDialog` built from the static table in `shortcuts_dialog.rs`; a unit test checks every listed key name parses.
- `Arc<Mutex<AppState>>` accessed from `AppContext`; the 500ms `glib::timeout_add_local` timer in `status_poll.rs` reads it without any disk I/O to drive the Status page headline and folder list.
- Test Connection button uses the shared client -- no new reqwest pool per click
- Settings apply as soon as they change; server URLs and the API key wait for **Save and Connect**. Either way they reach the running process without a restart
- Library actions report results and quick-action errors as `adw::Toast`s on the window's `ToastOverlay` (`dialogs::toast_with_action`, `context_menu::show_error_toast`) instead of dialogs

The library UI is split by responsibility so view construction, event wiring, and shared behavior stay separate:

- `search_view.rs`, `search_filters.rs`, `search_panel.rs`, and `search_wiring.rs` divide the search form, filter widgets, side panel, and event handlers.
- `albums_view/tile.rs` and `explore_view/tiles.rs` use `thumbnail_loader.rs` for delayed tile thumbnail loading. The shared loader preserves the grid's reveal treatment where needed and uses the common thumbnail cache.
- `content_state.rs` centralizes library loading, empty, and error widget construction, plus the merge logic for remote assets and locally enumerated files.
- `navigation.rs` and `sidebar.rs` keep source routing separate from sidebar row construction and selection.
- `api_client/search/server_info.rs` shares request handling for server info endpoints, including timeout and connection issue reporting, while keeping endpoint-specific response types.
- `source_loading.rs` loads each source and page: `fetch_source_page` and `remote_filters` map a `LibrarySource` to API calls.
- Album management lives in `album_picker.rs` (Add to Album), `album_assets.rs` (remove, set cover, leave), `album_delete.rs` (delete, and detaching the watch folders that would re-create it), `album_options.rs`, and `album_download.rs`; the lightbox's **Appears In** list is `lightbox/albums.rs`.
- **Change Date** is `bulk_date.rs`, with the time zone list from the system's tzdata in `time_zones.rs`.
- **Memories** (`memories.rs`) is the card row in the source header's extra slot on Photos; a card opens `LibrarySource::Memory` (assets from the row's cache, else `GET /api/memories/{id}`) and starts a story slideshow once the grid fills.
- **Duplicates** (`duplicates_view.rs`) is a page over `GET /api/duplicates`, resolved with `POST /api/duplicates/resolve` or dismissed with `DELETE /api/duplicates/{id}`; gated on the server's `duplicateDetection` flag.
- **View Similar Photos** and **View in Timeline** are in `related.rs`: the first is `LibrarySource::Similar` (`queryAssetId` on `/api/search/smart`); the second sets `timeline_reveal`, which `timeline::show` uses to scroll to the photo's month, load it, and ring the tile with `MasonryCanvas::reveal_tile`.
- `photo_canvas.rs` has `BoxLayer`, boxes in image pixels over a photo another widget draws (tap targets, and one box to draw, move, or resize), taking input from any widget through a point-mapping closure. **Tag People** is face mode in the lightbox (`lightbox/faces.rs`): a `BoxLayer` inside the photo's zoomed content, fed from capture-phase gestures on the picture scroller only while face mode is on, with `person_picker.rs` as a popover at the face. **Edit Photo** is edit mode in the lightbox (`lightbox/edit.rs`): a second `BoxLayer` with the crop look, over the current picture swapped for the turned preview; `photo_editor.rs` is the UI-free `EditSession` (preview pixels, orientation, crop, and the edits list). The edit session keeps the crop in the original's pixels and the mirrors and quarter turns in `photo_editor/orientation.rs`, matching Immich, which crops first and then applies the mirror and rotate edits in list order.

### 6. Thumbnail Cache (`src/library/thumbnail_cache.rs`)

Provides fast, responsive image previews for the Library View.

- Uses `ThumbHash` and Base64 encoded payload storage for extremely small footprints.
- Two-tier caching mechanism:
  - **Memory Cache**: `lru::LruCache` for instantaneous rendering while browsing.
  - **Disk Cache**: Persisted to `~/.cache/mimick/thumbnails/` to survive application restarts.
- The memory cache is cleared when the library window closes; 3s later `malloc_trim(0)` hands the freed memory back to the system, since glibc otherwise keeps it in per-thread arenas.

### 7. Local Source & Album Sync (`src/library/local_source.rs`, `src/library/album_sync.rs`)

Supports bidirectional synchronization directly from the Albums page.

- **Local Source**: Enumerates files in configured watch folders and generates synthetic standard assets identical in shape to remote assets.
- **Album Sync**: Compares SHA-1 hashes of local source items against remote album assets to identify missing items in either direction (uploads vs downloads).
- Collision avoidance using numeric suffixes (e.g., `file (1).jpg`) when downloading.

### 8. System Tray (`src/tray_icon.rs`)

- Uses `ksni` (D-Bus StatusNotifierItem)
- Clicking tray actions sends signals back to the GTK main loop -- **no child process spawned**
- The Tokio watch-forward task sets an `Arc<Mutex<bool>>` flag and wakes a `tokio::sync::Notify`; a `spawn_local` future on the GTK main loop awaits it and handles the request in-process (no polling timer)

### 9. Runtime Environment (`src/runtime_env.rs`)

Best-effort helpers used by queue policy:

- `gio::NetworkMonitor` to follow the metered-network state (the network portal inside the Flatpak)
- `/sys/class/power_supply` inspection to detect battery-powered operation

These checks are advisory and only affect uploads when the corresponding behavior switches are enabled.

### 10. Startup Scan (`src/startup_scan.rs`)

Walks all configured watch folders on launch and queues media files that are not yet recorded in the sync index.

- Respects the user's configured startup catch-up mode (`Full`, `RecentOnly`, `NewFilesOnly`)
- Applies the same per-folder rules and media-extension filter used by the live monitor
- Detects album-target changes and queues reassociation-only tasks for unchanged files that have moved albums
- Also used by the manual `Sync Now` action from the tray and Library View footer
- `startup_scan/enumeration.rs` picks candidate files and resolves their albums; `reconcile.rs` holds `reconcile_entry`, the album↔folder diff

### 11. Sync Index (`src/sync_index.rs`)

Maintains a persistent map of previously synced files at `~/.local/share/mimick/synced_index.json` (moved from the cache directory to survive user cache clears).

- Keyed by file path, stores SHA-1 checksum, album name, and album ID
- Used during startup scans to skip unchanged files and avoid redundant uploads
- Detects when a file's content has changed (checksum mismatch) and re-queues it
- Detects album-target changes and triggers reassociation without re-uploading the file data
- Written as compact JSON only when something changed: every 10s on the blocking pool, and when the upload queue goes idle (after the shared state lock is released)

### 12. Notifications (`src/notifications.rs`)

Provides desktop notification helpers using `gio::Notification` and the XDG notification portal.

- Global enable/disable toggle controlled by the user-facing **Notifications** switch
- Batch sync-complete summary notification (fired once when the queue drains, not per file)
- Connectivity-lost notification (fired once per session after consecutive upload failures)
- All dispatches route through `glib::idle_add_once` to stay on the GTK main thread

### 13. Diagnostics (`src/diagnostics.rs`)

Exports a redacted support bundle for troubleshooting.

- Writes `summary.txt`, `privacy-note.txt`, `config.redacted.json`, `status.redacted.json`, `retries.redacted.json`, and `synced_index.redacted.json`
- All local paths are redacted to filename-only hints
- API keys, raw logs, server URLs, and full local paths are intentionally omitted

### 14. Autostart (`src/autostart.rs`)

Handles autostart integration for both native and Flatpak contexts.

- Inside Flatpak: requests background permission via the `ashpd` Background portal
- Outside Flatpak: writes a standard autostart desktop entry to `~/.config/autostart/dev.nicx.mimick.desktop`
- Disabling autostart removes the entry (or revokes the portal request)

### 15. Watch Path Display (`src/watch_path_display.rs`)

Utility module for displaying user-friendly labels for watch paths, especially portal-backed Flatpak folders.

- Detects document-portal paths (`/run/user/.../doc/...`) and shows the folder name instead
- Provides subtitle hints for portal-selected folders in the UI

### 16. Remote Album Reconciler (`src/remote_sync.rs`)

Periodic background task that re-runs the per-folder album↔folder diff on a fixed interval (5 min) so changes made directly in Immich (asset additions, deletions, album moves) propagate to local folders without requiring an app restart.

- Skips silently when background sync is disabled, when the queue is paused, or when the API connectivity check fails
- Delegates the actual diff to `startup_scan::reconcile_entry`, so the catch-up code path is shared between launch and steady-state reconciliation
- Runs alongside the live file monitor; the monitor handles fresh local edits while this loop handles remote-side and missed events

### 17. Lightbox + Decoders (`src/library/lightbox.rs`, `src/library/lightbox/`, `src/library/video_player/`, `src/library/mod.rs`)

Full-screen viewer with its own multi-format decoder pipeline, independent of the grid thumbnail cache.

- Decoder routing by extension (see `texture_decoder_for_path`): RAW via libraw + imagepipe fallback, HEIF/AVIF via libheif-rs, JXL via jxl-oxide, SVG via resvg, PSD via the pure-Rust `psd` crate, JPEG via turbojpeg, then pixbuf, then the `image` crate as final fallback
- RAW decoding uses LibRaw 0.21.3, compiled from source by the `rsraw-sys` crate (bindings generated with bindgen, so builds need libclang)
- RAW fast path extracts the embedded camera JPEG preview, picking the largest SOI-bounded payload in the file (resolves tiny previews on Samsung DNG and similar). The scan still runs when LibRaw can't open the file (e.g. a camera newer than LibRaw), relying on the preview's own EXIF orientation. LibRaw's fallback bitmap thumbnails are accepted at 8 or 16 bits per sample
- The full demosaic path is gated behind the "Full RAW Decoding" setting; grid thumbnails that have no embedded preview use a half-size demosaic instead
- Demosaics (`texture_decode/raw_develop.rs`) come out of LibRaw as 16-bit linear Display P3 with auto-brightening off. `texture_decode/raw_tone.rs` matches each channel's histogram to a reference picture's: the Immich preview the grid shows for a synced photo (`ThumbnailCache::raw_look`, passed in by the lightbox's screen and zoom loads), else the embedded preview (decoded at about 512 px). It applies one 64K-entry table per channel, in parallel, giving 8-bit Display P3. With no reference, an auto exposure and S-curve stand in. The cache key includes the reference's fingerprint. The viewer's screen-sized load develops at half size when that still covers the screen
- Full demosaics are cached in `~/.cache/mimick/raw_decode/` under a blake3 key of path, mtime and size; entries are written to a temporary file and renamed into place, so readers never see a partial PNG
- Videos take a poster path: the still thumbnail is shown with a play badge that starts in-app playback. `lightbox/video.rs` creates the player lazily on the first video and drops it when the lightbox closes. `video_player.rs` holds playback state; its submodules build the control bar (`controls.rs`), the GStreamer pipeline (`pipeline.rs`), and the audio/subtitle menu (`tracks.rs`). Player events arrive as GstPlay bus messages on a main-thread watch, since GstPlay's signal adapter needs `Send` callbacks. The player wraps GstPlay with `gtk4paintablesink` (inside `glsinkbin` when GTK has a GL context), so VA-API decoders are picked automatically when available. Remote videos stream from `/api/assets/{id}/video/playback` with the API key sent as an `x-api-key` header from playbin's `source-setup` signal; local files play from disk
- **Open with…** uses `gtk::FileLauncher` with always-ask (`open_with_chooser`); remote videos are first downloaded to `~/.cache/mimick/video/` by `spawn_video_handoff`
- Fullscreen (`lightbox/fullscreen.rs`) follows the window's `fullscreened` state: it hides the action bar and details pane, removes the viewer margins, switches the picture background to black, and lets the header overlay the content (`extend-content-to-top-edge`) so it can slide in on pointer motion or tap and auto-hide after 3 seconds
- Assets with `isEdited` load Immich's edited render: previews via `/thumbnail?size=preview&edited=true`, cached under `preview-edited:{id}`, and originals via `/original?edited=true`, cached as `{id}-edited.bin` so the decoder sniffs the format. A matching local file is used only when the edited render can't be fetched; unedited assets keep their existing URLs and cache keys
- Recognized text (`lightbox/ocr.rs`) fetches `/api/assets/{id}/ocr` once the picture loads (dropped if the user has moved on) and draws the boxes on a non-interactive `DrawingArea` overlaid on the picture stack inside the scroller, so it pans and zooms with the photo. Box corners are normalized to the edited image and mapped into the picture's contain-fit rect; boxes are grouped into rows and sorted into reading order. Input is handled on the scroller: a capture-phase drag gesture claims mouse presses on a box for selection, while touch taps toggle boxes and touch drags keep panning
- EXIF details fetched via the API for remote assets or via `local_exif` for local files (skipped entirely for videos)
- **Live photos** (`lightbox/live.rs`) play `livePhotoVideoId` through `video_player/motion.rs`, a control-less, looping GstPlay that reuses the video pipeline (and its `x-api-key` header). Its surface sits in a non-targetable layer under the Live button, so pan, pinch, and swipe still reach the photo
- **Slideshow** (`lightbox/slideshow.rs`) advances on a frame-clock tick over the lightbox, fullscreen. Crossfade lays a snapshot of the outgoing photo over the new one; shuffle picks the next photo ahead and warms its preview
- **Stacks**: Photos months come from `/api/search/metadata`, which can't hide stack members, so `fetch_month_assets` also reads `/api/timeline/bucket?withStacked=true` and keeps only the photos it lists, marking covers with their `[stackId, count]`. `lightbox/stack.rs` shows the stack's photos (`GET /api/stacks/{id}`) as a strip; picking one sets the lightbox's `member`, which `current_item()` returns instead of the grid item
- Maps (`src/library/map/`) use libshumate. `tiles.rs` loads the chosen style (`styles.rs`: the server's URLs from `/api/server/config`, a bundled VersaTiles theme, satellite imagery, or OpenStreetMap; saved as `library_map_style`) once and gives every map its light or dark source to match the saved appearance (`library_map_appearance`: follow `AdwStyleManager`, light, or dark), falling back to OpenStreetMap raster tiles. The VersaTiles themes are generated with `@versatiles/style` 8.0.0 into `src/assets/map-styles/` and compiled into the gresource, along with `satellite-labels.json`: the place-name layers of `satellite()`'s OSM overlay, without its imagery and background, which `tiles.rs` draws as a second `ShumateMapLayer` just above the base layer (below the photo markers) and credits in the map's license. The three most recently used styles stay loaded, so switching back is instant; a style's light and dark variants, and each one's TileJSON and sprite sheet, download in parallel. `style.rs` prepares the MapLibre style for libshumate's vector renderer: TileJSON links are fetched and embedded, `is-supported-script` becomes `true`, any layer libshumate still rejects is dropped, and the sprite sheet is loaded separately. Tiles are cached by libshumate under a per-style id. Satellite (`map/satellite.rs`) is a `ShumateDataSource` subclass behind a `ShumateRasterRenderer`, for VersaTiles' 512 px WebP imagery (an alpha tileset, sharp past zoom 12 only in parts of Europe). Tiles download through `fetch_map_tile`, are cached in a `ShumateFileCache` and revalidated with their ETag after 7 days like libshumate's own downloader, and a 429 pauses downloads for its `Retry-After`, as VersaTiles asks of clients with their own cache. Where a tile is missing (404), it walks up to 9 zoom levels to the nearest tile with imagery, decodes it with libwebp on a blocking thread, and hands the covering square to the renderer as a PNG, which the map enlarges; 404s are remembered for the session so later tiles skip them. It overrides `start_request` because libshumate-rs 0.8.1 completes `get_tile_data_async` and `fill_tile_async` with a NULL source object, which libshumate rejects
- The Map page (`map/view.rs`, `map/view/render.rs`) loads `/api/map/markers` (or geotagged assets from pinned offline album manifests when in Offline Mode), pre-projects normalized unit Web Mercator coordinates once (`ProjectedMarkers`), and clusters them at the equivalent 256 px integer web zoom (`map/cluster.rs`, adjusting for 256 px vs. 512 px tile sources and wrapping horizontally across `±180°`): markers are binned into 60 px cells, and the fullest bins absorb neighbouring bins whose centres are within 60 px. Clustering runs on a blocking worker thread, prioritizing the active zoom level before prefetching `level ± 1`; five levels stay cached, and results for markers that have since reloaded are dropped. Clusters render as rounded photo cards with count badges (`map/markers.rs`), and selection highlights update in-place across all open member indices without rebuilding marker widgets
- libshumate repeats the world vertically once it is shorter than the map, so `map/camera.rs` raises the zoom and clamps the centre latitude on every viewport change to keep the map's (rotated) height inside one world
- `map/layout.rs` puts the map and the content stack in a `GtkPaned`: the map alone for `LibraryPage::Map`, and beside the grid (vertical under 600 px) for `LibrarySource::MapArea`, which pages through the chosen asset IDs 32 at a time with `GET /api/assets/{id}`, 16 requests in parallel. The grid, lightbox, selection, and bulk bar are the normal ones. Switching between map areas replaces the history entry, and the sidebar is hidden while the list is open and restored after
- **Search places** (`map/search.rs` on the Map page, and the Set Location dialog) goes through `map/place_search.rs`: Photon (`api_client/photon.rs`, `photon.komoot.io/api`) with the map's centre and web-map zoom as location bias and the first system language Photon translates (`en`, `de`, `fr`, `it`, or omitted so local-script names return), falling back to Immich's `/api/search/places` when Photon fails, answers 429, or Offline Mode is enabled. One search runs at a time (a newer one replaces any waiting), answers are cached per window by query and rounded bias, and a 429 pauses Photon for its `Retry-After`. Picking a result flies there with `go_to_full`, zooming to fit Photon's `extent` within a range for the result's layer (a country's extent can span the world); zoom levels are converted for the reference source's tile size, so every style frames a place the same
- **Show my location** (`map/locate.rs`) uses the XDG Location portal through ashpd (street accuracy, 20 s timeout), so the Flatpak needs no extra permission
- **Set Location** (`map/location_dialog.rs`, `map/location_dialog/picker.rs`) shares `PlaceSearch`, includes a Hybrid satellite toggle and an optional **Remove Location** (`latitude: null, longitude: null`) action, and saves with one `PATCH`/`PUT /api/assets` for all chosen IDs. The details-pane mini map (`map/minimap.rs`) is a non-interactive map inside a button that opens the Map page there; one instance per window is moved between photos, so its tiles stay drawn

### 18. State & Persistence

- **`AppState`**: in-memory struct shared by workers and UI via `Arc<Mutex<AppState>>`; includes pause state, pause reason, last completed file, diagnostics export count, and recent queue events
- **`StateManager`** (`src/state_manager.rs`): reads saved state on startup for crash recovery; writes on graceful shutdown only
- **Retry queue**: in-memory during session; disk path `~/.cache/mimick/retries.json` written only on exit
- **Sync index**: persisted at `~/.local/share/mimick/synced_index.json` to skip unchanged files across restarts and to detect album-target changes
- **Thumbnail cache**: `~/.cache/mimick/thumbnails/` for fast preview rendering
- **RAW Decode cache**: `~/.cache/mimick/raw_decode/` for persisting full sensor demosaics
- **Local EXIF cache**: `~/.cache/mimick/exif/` for persisting local metadata reads
- **Notifications**: natively handled via `gio::Notification` and the XDG notification portal; ensures safe delivery without `notify-send` sub-processes when sandboxed
- **Config**: `src/config/schema.rs` defines `ConfigData`, and `src/config/folders.rs` the watch-folder entries and folder rules
- **Keyring** (`src/config/keyring.rs`): API keys are securely persisted through the `oo7` crate -- natively talking D-Bus Secret Service, or reading an encrypted sandbox file when running across the Flatpak boundary
