//! Admin server management endpoints: storage, integrity, maintenance, version check, and queues.

use serde::Deserialize;
use serde_json::json;

use super::ImmichApiClient;

/// Disk usage returned by `GET /api/server/storage`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerStorage {
    pub disk_available: String,
    pub disk_available_raw: u64,
    pub disk_size: String,
    pub disk_size_raw: u64,
    pub disk_usage_percentage: f64,
    pub disk_use: String,
    pub disk_use_raw: u64,
}

/// Counts returned by `GET /api/admin/integrity/summary`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct IntegritySummary {
    pub checksum_mismatch: u64,
    pub missing_file: u64,
    pub untracked_file: u64,
}

/// Maintenance state returned by `GET /api/admin/maintenance/status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MaintenanceStatus {
    pub active: bool,
    pub action: String,
    pub task: Option<String>,
    pub progress: Option<i64>,
    pub error: Option<String>,
}

/// Counts inside a queue (`QueueStatisticsDto`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct QueueStats {
    pub active: i64,
    pub completed: i64,
    pub delayed: i64,
    pub failed: i64,
    pub paused: i64,
    pub waiting: i64,
}

/// Queue state returned by `GET /api/queues`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueInfo {
    pub name: String,
    #[serde(default)]
    pub is_paused: bool,
    #[serde(default)]
    pub statistics: QueueStats,
}

/// Latest release check returned by `GET /api/server/version-check`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VersionCheckState {
    pub checked_at: Option<String>,
    pub release_version: Option<String>,
}

/// One flagged file returned by `GET /api/admin/integrity/report`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IntegrityItem {
    pub id: String,
    pub path: String,
    #[serde(rename = "type")]
    pub report_type: String,
}

#[derive(Deserialize)]
struct IntegrityReportDto {
    items: Vec<IntegrityItem>,
}

impl ImmichApiClient {
    pub async fn fetch_server_storage(&self) -> Result<ServerStorage, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/server/storage", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_integrity_summary(&self) -> Result<IntegritySummary, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/admin/integrity/summary", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_maintenance_status(&self) -> Result<MaintenanceStatus, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/admin/maintenance/status", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_queues(&self) -> Result<Vec<QueueInfo>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/queues", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    /// Pause or resume a queue (`PUT /api/queues/{name}`, falling back to `PUT /api/jobs/{name}`).
    pub async fn set_queue_paused(&self, name: &str, paused: bool) -> Result<(), String> {
        let path = format!("/api/queues/{name}");
        let res = self
            .send_json(
                reqwest::Method::PUT,
                &path,
                Some(json!({ "isPaused": paused })),
            )
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(err) if super::is_method_fallback_status(&err) => {
                let cmd = if paused { "pause" } else { "resume" };
                self.send_legacy_job_command(name, cmd).await
            }
            Err(err) => Err(err),
        }
    }

    /// Empty waiting (and optionally failed) jobs from a queue.
    pub async fn empty_queue(&self, name: &str, include_failed: bool) -> Result<(), String> {
        let path = format!("/api/queues/{name}/jobs");
        let res = self
            .send_json(
                reqwest::Method::DELETE,
                &path,
                Some(json!({ "failed": include_failed })),
            )
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(err) if super::is_method_fallback_status(&err) => {
                let cmd = if include_failed {
                    "clear-failed"
                } else {
                    "empty"
                };
                self.send_legacy_job_command(name, cmd).await
            }
            Err(err) => Err(err),
        }
    }

    /// Queue assets for a job type (`PUT /api/jobs/{name}`, `command: "start"`).
    /// When `force` is `false`, only unprocessed items are queued ("Missing").
    pub async fn start_queue_job(&self, name: &str, force: bool) -> Result<(), String> {
        let path = format!("/api/jobs/{name}");
        self.send_json(
            reqwest::Method::PUT,
            &path,
            Some(json!({ "command": "start", "force": force })),
        )
        .await
        .map(|_| ())
    }

    async fn send_legacy_job_command(&self, name: &str, command: &str) -> Result<(), String> {
        let path = format!("/api/jobs/{name}");
        self.send_json(
            reqwest::Method::PUT,
            &path,
            Some(json!({ "command": command })),
        )
        .await
        .map(|_| ())
    }

    /// Trigger a manual server job (`POST /api/jobs`).
    pub async fn create_manual_job(&self, name: &str) -> Result<(), String> {
        self.send_json(
            reqwest::Method::POST,
            "/api/jobs",
            Some(json!({ "name": name })),
        )
        .await
        .map(|_| ())
    }

    pub async fn fetch_version_check(&self) -> Result<VersionCheckState, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/server/version-check", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_integrity_report(
        &self,
        report_type: &str,
        limit: u32,
    ) -> Result<Vec<IntegrityItem>, String> {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("type", report_type);
        query.append_pair("limit", &limit.max(1).to_string());
        let path = format!("/api/admin/integrity/report?{}", query.finish());
        let resp = self.send_json(reqwest::Method::GET, &path, None).await?;
        let body: IntegrityReportDto = resp.json().await.map_err(|err| err.to_string())?;
        Ok(body.items)
    }

    pub async fn delete_integrity_item(&self, id: &str) -> Result<(), String> {
        let path = format!("/api/admin/integrity/report/{id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::{IntegritySummary, QueueInfo, ServerStorage};
    use serde_json::json;

    #[test]
    fn deserializes_queue_and_storage_payloads() {
        let storage: ServerStorage = serde_json::from_value(json!({
            "diskAvailable": "100 GiB",
            "diskAvailableRaw": 100,
            "diskSize": "200 GiB",
            "diskSizeRaw": 200,
            "diskUsagePercentage": 50.0,
            "diskUse": "100 GiB",
            "diskUseRaw": 100
        }))
        .unwrap();
        assert_eq!(storage.disk_usage_percentage, 50.0);

        let queue: QueueInfo = serde_json::from_value(json!({
            "name": "thumbnailGeneration",
            "isPaused": true,
            "statistics": { "active": 1, "completed": 9, "delayed": 0, "failed": 2, "paused": 0, "waiting": 4 }
        }))
        .unwrap();
        assert!(queue.is_paused);
        assert_eq!(queue.statistics.failed, 2);
    }

    #[test]
    fn deserializes_integrity_summary() {
        let summary: IntegritySummary = serde_json::from_value(json!({
            "checksum_mismatch": 1,
            "missing_file": 2,
            "untracked_file": 3
        }))
        .unwrap();
        assert_eq!(summary.missing_file, 2);
    }
}
