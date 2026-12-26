//! Integrates with the Immich API, handles connectivity failover, and provides album/cache helpers.
//!
//! The client probes both an internal (LAN) and external (WAN) URL and
//! locks onto whichever responds first. Submodules split the API surface
//! by domain: `albums`, `library`, `search`, `upload`, and `errors`.
//! All HTTP requests share a single `reqwest::Client` connection pool.

use gettextrs::gettext;
use parking_lot::RwLock;
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore};

mod account;
pub use account::{Account, ApiKey, Session};
mod admin;
pub use admin::{
    IntegrityItem, IntegritySummary, MaintenanceStatus, QueueInfo, ServerStorage, VersionCheckState,
};
mod activities;
pub use activities::{Activity, ActivityKind, ActivityStatistics, NewActivity};
mod albums;
pub use albums::{AlbumStatistics, BulkIdResult, BulkOutcome, SeveralAdded};
mod asset_files;
pub use asset_files::{AssetFile, AssetFileType};
mod asset_jobs;
pub use asset_jobs::AssetJob;
mod download;
pub use download::DownloadArchive;
mod duplicates;
pub use duplicates::DuplicateGroup;
mod edits;
pub use edits::{AssetEdit, CopyUpload, MirrorAxis};
mod errors;
mod faces;
pub use faces::{AssetFace, NewFace};
mod features;
pub use features::LibraryFeatures;
mod folders;
mod heatmap;
mod library;
pub use library::DateChange;
mod map;
pub use map::{MAP_USER_AGENT, MapMarker, MarkerFilter, Place, PlaceName, TileFetch};
mod memories;
pub use memories::Memory;
#[cfg(test)]
pub use memories::MemoryData;
mod photon;
pub use photon::{PhotonPlace, PhotonProperties, PhotonReply, SearchBias};
mod notifications;
pub use notifications::Notification;
mod ocr;
pub use ocr::OcrBox;
mod partners;
pub use partners::{Partner, PartnerDirection};
mod preferences;
pub use preferences::UserPreferences;
mod people;
pub use people::PersonUpdate;
mod search;
pub use search::TakenRange;
mod shared_people;
pub use shared_people::{
    ClusterGroupRequest, OptionalApi, PeopleShareDirection, PersonUserAccess, PersonUserRevoke,
    PersonUserRole,
};
mod sharing;
pub use sharing::AlbumRole;
mod stacks;
pub use stacks::Stack;
mod shared_links;
pub use shared_links::{SharedLink, SharedLinkOptions, SharedLinkTarget, share_url};
mod models;
mod suggestions;
pub use suggestions::{SuggestionContext, SuggestionField};
mod tags;
pub use tags::TagAssetMembership;
mod timeline;
pub use timeline::BucketScope;
mod trash;
mod upload;
mod workflows;
pub(super) use models::SearchResponse;
pub use models::*;
pub use workflows::{
    PluginMethod, PluginTemplate, Workflow, WorkflowDraft, WorkflowLogEntry, WorkflowLogs,
    WorkflowStep, WorkflowTriggerInfo,
};
mod upload_helpers;
pub(crate) use upload_helpers::local_timezone_name;

#[cfg(test)]
use errors::{RequestContext, classify_http_issue};
#[cfg(test)]
use upload_helpers::{
    looks_like_iana_timezone, mime_for_path, normalize_file_timestamps, unix_to_utc_iso8601,
};

pub type TransferProgressCallback = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

/// Represents an actionable API or connection issue encountered during operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiIssue {
    /// Concise summary of the encountered issue.
    pub summary: String,
    /// Guidance text showing the user how to resolve it.
    pub guidance: String,
    /// True when retrying the same request without user/server changes cannot succeed.
    pub permanent: bool,
}

/// In-memory API client connection URLs and configuration settings.
#[derive(Debug, Clone)]
pub(super) struct ApiClientSettings {
    /// Server URL for local network connections.
    pub(super) internal_url: String,
    /// Server URL for external network connections.
    pub(super) external_url: String,
    /// Immich authorization API key.
    pub(super) api_key: String,
    /// Custom HTTP headers (e.g. Cloudflare Access service tokens).
    pub(super) custom_headers: Vec<crate::config::CustomHeader>,
}

impl ApiClientSettings {
    /// Determine whether `url` targets this Immich server, and if so, whether the route is WAN (external).
    /// Returns `Some(true)` for WAN, `Some(false)` for LAN, or `None` if the URL is not an Immich endpoint.
    pub(super) fn server_route(&self, url: &str) -> Option<bool> {
        let trimmed_url = url.trim_end_matches('/');
        let ext = self.external_url.trim_end_matches('/');
        let int = self.internal_url.trim_end_matches('/');

        let matches_ext =
            !ext.is_empty() && (trimmed_url == ext || trimmed_url.starts_with(&format!("{ext}/")));
        let matches_int =
            !int.is_empty() && (trimmed_url == int || trimmed_url.starts_with(&format!("{int}/")));

        if matches_ext && !matches_int {
            Some(true)
        } else if matches_int && !matches_ext {
            Some(false)
        } else if matches_ext && matches_int {
            // When both URLs are identical and no active connection is known,
            // default to LAN (false) because connectivity probes select LAN first.
            Some(false)
        } else {
            None
        }
    }
}

/// Represents the currently active server connection and route classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveConnection {
    /// Active base URL.
    pub url: String,
    /// `true` if connected via the WAN/external route; `false` if LAN/internal.
    pub is_external: bool,
}

/// Simplified album summary response from Immich.
#[derive(Debug, serde::Deserialize)]
pub(super) struct AlbumSummary {
    /// Album identifier.
    pub(super) id: String,
    /// Name of the album.
    #[serde(rename = "albumName")]
    pub(super) album_name: String,
}

/// Asynchronous Immich API client with failover and request serialization.
pub struct ImmichApiClient {
    /// Internal HTTP client instance.
    pub client: Client,
    /// Configuration settings wrapper.
    settings: RwLock<ApiClientSettings>,
    /// The currently active connection and its selected route (LAN vs WAN).
    pub active_connection: parking_lot::RwLock<Option<ActiveConnection>>,
    /// Most recent actionable API/client problem, used for the dashboard and diagnostics.
    last_issue: Mutex<Option<ApiIssue>>,
    /// Caches album names to album IDs to avoid repeated list/create API calls.
    album_cache: Mutex<HashMap<String, String>>,
    /// Per-album-name async locks that serialize concurrent get-or-create calls
    /// for the *same* name, preventing duplicate-album creation under load.
    album_create_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Serializes `fetch_all_albums` so concurrent callers don't all hit the
    /// network and race writes into the cache.
    album_fetch_lock: Mutex<()>,
    /// Serializes `check_connection` so concurrent callers collapse into one
    /// connectivity probe instead of each issuing their own LAN+WAN pings.
    connection_check_lock: Mutex<()>,
    /// Timestamp of the most recent successful connectivity probe. Used to
    /// coalesce concurrent burst callers without suppressing periodic re-checks.
    last_successful_check: Mutex<Option<Instant>>,
    /// Flag indicating whether the album list has been successfully fetched in this session.
    albums_fetched: Mutex<bool>,
    /// Parsed Immich server `(major, minor)` version for API capability checks (e.g. Search v2).
    pub(super) server_version: RwLock<Option<(u32, u32)>>,
    /// Bounded cache of opaque Search v2 cursors keyed by request signature and target page.
    pub(super) search_cursors: Mutex<HashMap<String, String>>,
    /// Semaphore guarding maximum concurrent thumbnail downloads.
    thumbnail_semaphore: Arc<Semaphore>,
    preview_semaphore: Arc<Semaphore>,
    /// True when the user explicitly turned on Offline Mode.
    manual_offline: std::sync::atomic::AtomicBool,
}

const THUMBNAIL_DOWNLOADS: usize = 16;
const PREVIEW_DOWNLOADS: usize = 8;

impl ImmichApiClient {
    /// Initialize a new ImmichApiClient.
    pub fn new(
        internal_url: String,
        external_url: String,
        api_key: String,
        custom_headers: Vec<crate::config::CustomHeader>,
    ) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(THUMBNAIL_DOWNLOADS + PREVIEW_DOWNLOADS) // reuse connections across thumbnail bursts
            .pool_idle_timeout(Duration::from_secs(90)) // drop idle connections after 90s
            .build()
            .unwrap_or_default();

        let int = internal_url.trim_end_matches('/').to_string();
        let ext = external_url.trim_end_matches('/').to_string();

        log::debug!(
            "ImmichApiClient created: internal={}, external={}",
            int,
            ext
        );

        Self {
            client,
            settings: RwLock::new(ApiClientSettings {
                internal_url: int,
                external_url: ext,
                api_key,
                custom_headers,
            }),
            active_connection: parking_lot::RwLock::new(None),
            last_issue: Mutex::new(None),
            album_cache: Mutex::new(HashMap::new()),
            album_create_locks: Mutex::new(HashMap::new()),
            album_fetch_lock: Mutex::new(()),
            connection_check_lock: Mutex::new(()),
            last_successful_check: Mutex::new(None),
            albums_fetched: Mutex::new(false),
            server_version: RwLock::new(None),
            search_cursors: Mutex::new(HashMap::new()),
            thumbnail_semaphore: Arc::new(Semaphore::new(THUMBNAIL_DOWNLOADS)),
            preview_semaphore: Arc::new(Semaphore::new(PREVIEW_DOWNLOADS)),
            manual_offline: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Enable or disable manual Offline Mode; turning it on drops any cached active URL.
    pub fn set_manual_offline(&self, offline: bool) {
        self.manual_offline
            .store(offline, std::sync::atomic::Ordering::Relaxed);
        if offline {
            *self.active_connection.write() = None;
        }
    }

    pub fn is_manual_offline(&self) -> bool {
        self.manual_offline
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Invalidate the active connection, forcing subsequent requests to reconnect.
    pub async fn invalidate_connection(&self) {
        *self.active_connection.write() = None;
    }

    /// Determine whether a target URL belongs to the internal (LAN) or external (WAN) route.
    /// Prefers the actively selected connection's route if the URL matches.
    pub(super) fn is_external_route(&self, target_url: &str) -> Option<bool> {
        let trimmed_target = target_url.trim_end_matches('/');
        if let Some(conn) = self.active_connection.read().as_ref() {
            let trimmed_conn = conn.url.trim_end_matches('/');
            if trimmed_target == trimmed_conn
                || trimmed_target.starts_with(&format!("{trimmed_conn}/"))
            {
                return Some(conn.is_external);
            }
        }
        self.settings_snapshot().server_route(target_url)
    }

    /// Retrieve matching custom headers for a target URL based on route scoping.
    pub fn matching_custom_headers(&self, target_url: &str) -> Vec<(String, String)> {
        let mut result = Vec::new();
        if let Some(is_external) = self.is_external_route(target_url) {
            let settings = self.settings_snapshot();
            for header in &settings.custom_headers {
                if header.scope.matches_route(is_external) && header.is_valid_name() {
                    result.push((header.name.clone(), header.value.clone()));
                }
            }
        }
        result
    }

    /// Apply any configured custom headers matching the target URL route (LAN/WAN/All).
    pub(super) fn apply_custom_headers(
        &self,
        mut request: reqwest::RequestBuilder,
        target_url: &str,
    ) -> reqwest::RequestBuilder {
        for (name, value) in self.matching_custom_headers(target_url) {
            request = request.header(&name, &value);
        }
        request
    }

    /// Construct a request with the Immich API key and matching custom headers applied.
    pub(super) fn authorized_request(
        &self,
        method: reqwest::Method,
        url: &str,
    ) -> reqwest::RequestBuilder {
        let settings = self.settings_snapshot();
        let request = self
            .client
            .request(method, url)
            .header("x-api-key", &settings.api_key);
        self.apply_custom_headers(request, url)
    }

    /// Send a JSON request to `path` and fail on a non-success status.
    pub(super) async fn send_json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<reqwest::Response, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{base_url}{path}");
        let mut request = self
            .authorized_request(method, &url)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(15));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let resp = request.send().await.map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        self.clear_issue().await;
        Ok(resp)
    }

    /// Download raw bytes from `path` with a custom timeout.
    pub(super) async fn download_bytes(
        &self,
        path: &str,
        timeout_secs: u64,
    ) -> Result<Vec<u8>, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{base_url}{path}");
        let resp = self
            .authorized_request(reqwest::Method::GET, &url)
            .timeout(Duration::from_secs(timeout_secs))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        Ok(resp.bytes().await.map_err(|err| err.to_string())?.to_vec())
    }

    /// Send a JSON update using `PATCH` (Immich v4+), falling back to `PUT` on
    /// `404`/`405` so Immich v3 servers continue to work.
    pub(super) async fn send_patch_or_put(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<reqwest::Response, String> {
        match self
            .send_json(reqwest::Method::PATCH, path, Some(body.clone()))
            .await
        {
            Err(err) if is_method_fallback_status(&err) => {
                self.send_json(reqwest::Method::PUT, path, Some(body)).await
            }
            result => result,
        }
    }

    /// Retrieve the route label (LAN/WAN) for the currently active connection URL.
    pub async fn active_route_label(&self) -> Option<String> {
        let conn = self.active_connection.read().clone()?;
        Some(if conn.is_external {
            "WAN".to_string()
        } else {
            "LAN".to_string()
        })
    }

    /// Retrieve the most recently recorded API issue.
    pub async fn latest_issue(&self) -> Option<ApiIssue> {
        self.last_issue.lock().await.clone()
    }

    /// Update in-memory configuration settings and reset connection state.
    pub async fn update_settings(
        &self,
        internal_url: String,
        external_url: String,
        api_key: String,
        custom_headers: Vec<crate::config::CustomHeader>,
    ) {
        {
            let mut settings = self.settings.write();
            settings.internal_url = internal_url.trim_end_matches('/').to_string();
            settings.external_url = external_url.trim_end_matches('/').to_string();
            settings.api_key = api_key;
            settings.custom_headers = custom_headers;
        }

        *self.active_connection.write() = None;
        *self.server_version.write() = None;
        self.search_cursors.lock().await.clear();
        self.refresh_album_cache().await;
        self.clear_issue().await;
    }

    /// Swap in a new secret for the same key; the connection stays as it is.
    pub fn replace_api_key(&self, api_key: String) {
        self.settings.write().api_key = api_key;
    }

    /// Replace the in-memory custom headers without resetting the connection.
    pub fn replace_custom_headers(&self, custom_headers: Vec<crate::config::CustomHeader>) {
        self.settings.write().custom_headers = custom_headers;
    }

    /// Set the last encountered API issue.
    pub(super) async fn set_issue(&self, issue: ApiIssue) {
        *self.last_issue.lock().await = Some(issue);
    }

    /// Clear the active API issue.
    pub(super) async fn clear_issue(&self) {
        *self.last_issue.lock().await = None;
    }

    /// Retrieve a snapshot copy of the current configuration settings.
    pub(super) fn settings_snapshot(&self) -> ApiClientSettings {
        self.settings.read().clone()
    }

    /// Determine which base URL to use, preferring the internal address when reachable.
    pub async fn check_connection(&self) -> bool {
        if self.is_manual_offline() {
            return false;
        }
        let _check_guard = self.connection_check_lock.lock().await;

        if self.active_connection.read().is_some()
            && let Some(when) = *self.last_successful_check.lock().await
            && when.elapsed() < Duration::from_secs(1)
        {
            return true;
        }

        log::debug!("Checking connectivity...");
        let settings = self.settings.read().clone();
        let was_active = self.active_connection.read().clone();

        if !settings.internal_url.is_empty()
            && self
                .try_activate_url(&settings.internal_url, false, was_active.is_none())
                .await
        {
            return true;
        }

        if !settings.external_url.is_empty()
            && self
                .try_activate_url(&settings.external_url, true, was_active.is_none())
                .await
        {
            return true;
        }

        self.invalidate_connection().await;
        if was_active.is_some() {
            log::error!("Could not connect to Immich server.");
        } else {
            log::debug!("Server still unreachable.");
        }
        self.set_issue(ApiIssue {
            summary: gettext("Could not reach the Immich server"),
            guidance: "Check the LAN/WAN URLs, confirm the server is running, and verify your network connection."
                .to_string(),
            permanent: false,
        })
        .await;
        false
    }

    async fn try_activate_url(&self, url: &str, is_external: bool, was_offline: bool) -> bool {
        let settings = self.settings_snapshot();
        if !self
            .ping_url_custom(url, is_external, &settings.custom_headers)
            .await
        {
            return false;
        }
        *self.active_connection.write() = Some(ActiveConnection {
            url: url.to_string(),
            is_external,
        });
        *self.last_successful_check.lock().await = Some(Instant::now());
        self.clear_issue().await;
        let label = if is_external { "WAN" } else { "LAN" };
        if was_offline {
            log::info!("Connected via {}: {}", label, url);
        } else {
            log::debug!("Connected via {}: {}", label, url);
        }
        true
    }

    /// Ping a specific Immich base URL and validate that it returns a real `pong` response.
    pub async fn ping_url(&self, url: &str) -> bool {
        let settings = self.settings_snapshot();
        let is_external = settings.server_route(url).unwrap_or(false);
        self.ping_url_custom(url, is_external, &settings.custom_headers)
            .await
    }

    /// Ping a specific base URL using the provided route and headers (useful for testing unsaved settings).
    pub async fn ping_url_custom(
        &self,
        url: &str,
        is_external: bool,
        custom_headers: &[crate::config::CustomHeader],
    ) -> bool {
        if url.is_empty() {
            return false;
        }
        let endpoint = format!("{}/api/server/ping", url.trim_end_matches('/'));
        log::debug!("Pinging: {}", endpoint);

        let mut request = self.client.get(&endpoint).timeout(Duration::from_secs(5));

        for header in custom_headers {
            if header.scope.matches_route(is_external) && header.is_valid_name() {
                request = request.header(&header.name, &header.value);
            }
        }

        match request.send().await {
            Ok(resp) if resp.status().as_u16() == 200 => {
                match resp.json::<serde_json::Value>().await {
                    Ok(json)
                        if json["res"].as_str().map(str::to_lowercase) == Some("pong".into()) =>
                    {
                        log::debug!("Ping success: {}", endpoint);
                        true
                    }
                    _ => {
                        log::warn!("Ping failed (not a valid Immich response): {}", endpoint);
                        false
                    }
                }
            }
            Ok(resp) => {
                log::warn!("Ping failed ({}): {}", resp.status(), endpoint);
                false
            }
            Err(e) => {
                log::warn!("Ping error ({}): {}", e, endpoint);
                false
            }
        }
    }

    /// Return the cached active base URL, resolving connectivity first if needed.
    pub(super) async fn get_active_url(&self) -> Option<String> {
        if self.is_manual_offline() {
            return None;
        }
        {
            let conn = self.active_connection.read();
            if let Some(c) = conn.as_ref() {
                return Some(c.url.clone());
            }
        }
        if self.check_connection().await {
            let conn = self.active_connection.read();
            return conn.as_ref().map(|c| c.url.clone());
        }
        None
    }

    /// The active base URL, or a "No active connection" error for the user.
    pub(super) async fn require_active_url(&self) -> Result<String, String> {
        if self.is_manual_offline() {
            return Err(gettext("Offline Mode is enabled"));
        }
        self.get_active_url()
            .await
            .ok_or_else(|| gettext("No active connection"))
    }
}

fn is_method_fallback_status(err: &str) -> bool {
    err.starts_with("HTTP 404") || err.starts_with("HTTP 405")
}

/// Deserializes a JSON string field, treating `null` (Immich v4+) as empty.
pub(super) fn null_as_empty<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod v4_tests;
