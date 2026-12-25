//! Server-level statistics, about information, and version history.

use std::time::Duration;

use super::super::errors::{RequestContext, classify_http_issue, classify_network_issue};
use super::super::{
    ImmichApiClient, ServerAbout, ServerStatistics, ServerStats, VersionHistoryEntry,
};
use super::v2::{is_search_v2_version, parse_major_minor};

impl ImmichApiClient {
    /// Retrieve total images, videos, and overall asset count statistics from the server.
    pub async fn fetch_server_stats(&self) -> Result<ServerStats, String> {
        self.fetch_server_info("/api/assets/statistics", RequestContext::ServerStats)
            .await
    }

    /// Fetch server-wide statistics including per-user usage breakdown.
    ///
    /// Admin-only endpoint; non-admin sessions will receive an HTTP 403 and an
    /// `Err` is returned. Caller should fall back to per-user asset counts.
    pub async fn fetch_server_statistics(&self) -> Result<ServerStatistics, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{}/api/server/statistics", base_url);

        match self
            .authorized_request(reqwest::Method::GET, &url)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp
                .json::<ServerStatistics>()
                .await
                .map_err(|err| err.to_string()),
            Ok(resp) => Err(format!("HTTP {}", resp.status())),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Versions this server has run, newest first.
    pub async fn fetch_version_history(&self) -> Result<Vec<VersionHistoryEntry>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/server/version-history", None)
            .await?;
        let mut history: Vec<VersionHistoryEntry> =
            resp.json().await.map_err(|err| err.to_string())?;
        history.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(history)
    }

    /// Retrieve detailed Immich server system information (e.g. version).
    pub async fn fetch_server_about(&self) -> Result<ServerAbout, String> {
        let about: ServerAbout = self
            .fetch_server_info("/api/server/about", RequestContext::ServerAbout)
            .await?;
        if let Some(version) = parse_major_minor(&about.version) {
            *self.server_version.write() = Some(version);
        }
        Ok(about)
    }

    /// Detect whether the server supports Immich v3.2+ Search v2 (`filter` + `cursor`).
    /// Falls back to `false` when the version cannot be determined so older servers never drop filters.
    pub(super) async fn supports_search_v2(&self) -> bool {
        if let Some(ver) = *self.server_version.read() {
            return is_search_v2_version(ver);
        }
        #[derive(serde::Deserialize)]
        struct VersionDto {
            major: u32,
            minor: u32,
        }
        if let Ok(resp) = self
            .send_json(reqwest::Method::GET, "/api/server/version", None)
            .await
            && let Ok(ver) = resp.json::<VersionDto>().await
        {
            let pair = (ver.major, ver.minor);
            *self.server_version.write() = Some(pair);
            return is_search_v2_version(pair);
        }
        false
    }

    async fn fetch_server_info<T>(
        &self,
        endpoint: &str,
        context: RequestContext,
    ) -> Result<T, String>
    where
        T: serde::de::DeserializeOwned,
    {
        let base_url = self.require_active_url().await?;
        let url = format!("{base_url}{endpoint}");
        let response = self
            .authorized_request(reqwest::Method::GET, &url)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(10))
            .send()
            .await;

        match response {
            Ok(response) if response.status().is_success() => {
                let info = response.json::<T>().await.map_err(|err| err.to_string())?;
                self.clear_issue().await;
                Ok(info)
            }
            Ok(response) => {
                let status = response.status();
                self.set_issue(classify_http_issue(context, status.as_u16(), None))
                    .await;
                Err(format!("HTTP {status}"))
            }
            Err(err) => {
                self.invalidate_connection().await;
                self.set_issue(classify_network_issue(context, &err)).await;
                Err(err.to_string())
            }
        }
    }
}
