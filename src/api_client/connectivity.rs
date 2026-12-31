//! LAN/WAN connectivity probing, ping validation, and active URL resolution.

use gettextrs::gettext;
use std::time::{Duration, Instant};

use super::{ActiveConnection, ApiIssue, ImmichApiClient};

impl ImmichApiClient {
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
        let client = self.client_for_route(is_external);
        ping_with_client(&client, url, is_external, custom_headers).await
    }

    /// Ping a base URL with an explicit HTTP client (used when testing unsaved mTLS settings).
    pub async fn ping_url_with_client(
        client: &reqwest::Client,
        url: &str,
        is_external: bool,
        custom_headers: &[crate::config::CustomHeader],
    ) -> bool {
        ping_with_client(client, url, is_external, custom_headers).await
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

async fn ping_with_client(
    client: &reqwest::Client,
    url: &str,
    is_external: bool,
    custom_headers: &[crate::config::CustomHeader],
) -> bool {
    if url.is_empty() {
        return false;
    }
    let endpoint = format!("{}/api/server/ping", url.trim_end_matches('/'));
    log::debug!("Pinging: {}", endpoint);

    let mut request = client.get(&endpoint).timeout(Duration::from_secs(5));
    for header in custom_headers {
        if header.scope.matches_route(is_external) && header.is_valid_name() {
            request = request.header(&header.name, &header.value);
        }
    }

    match request.send().await {
        Ok(resp) if resp.status().as_u16() == 200 => match resp.json::<serde_json::Value>().await {
            Ok(json) if json["res"].as_str().map(str::to_lowercase) == Some("pong".into()) => {
                log::debug!("Ping success: {}", endpoint);
                true
            }
            _ => {
                log::warn!("Ping failed (not a valid Immich response): {}", endpoint);
                false
            }
        },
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
