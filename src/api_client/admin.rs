//! Admin server management endpoints: storage, integrity, maintenance, queues, libraries, backups.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ImmichApiClient;

pub mod users;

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

/// External library returned by `GET /api/libraries`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalLibrary {
    pub id: String,
    pub name: String,
    pub owner_id: String,
    #[serde(default)]
    pub import_paths: Vec<String>,
    #[serde(default)]
    pub exclusion_patterns: Vec<String>,
    #[serde(default)]
    pub asset_count: u64,
    #[serde(default)]
    pub refreshed_at: Option<String>,
}

/// Fields sent when creating or updating an external library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDraft {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
    pub import_paths: Vec<String>,
    pub exclusion_patterns: Vec<String>,
}

/// One database backup returned by `GET /api/admin/database-backups`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DatabaseBackup {
    pub filename: String,
    #[serde(default)]
    pub filesize: u64,
    #[serde(default)]
    pub timezone: String,
}

#[derive(Deserialize)]
struct BackupListDto {
    backups: Vec<DatabaseBackup>,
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

    pub async fn fetch_libraries(&self) -> Result<Vec<ExternalLibrary>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/libraries", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn create_library(&self, draft: &LibraryDraft) -> Result<ExternalLibrary, String> {
        let body = serde_json::to_value(draft).map_err(|err| err.to_string())?;
        let resp = self
            .send_json(reqwest::Method::POST, "/api/libraries", Some(body))
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    /// Update an external library (`PATCH /api/libraries/{id}` on v4+, `PUT` on v3).
    pub async fn update_library(&self, id: &str, body: Value) -> Result<ExternalLibrary, String> {
        let path = format!("/api/libraries/{id}");
        let resp = self.send_patch_or_put(&path, body).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn delete_library(&self, id: &str) -> Result<(), String> {
        let path = format!("/api/libraries/{id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }

    pub async fn scan_library(&self, id: &str) -> Result<(), String> {
        let path = format!("/api/libraries/{id}/scan");
        self.send_json(reqwest::Method::POST, &path, None)
            .await
            .map(|_| ())
    }

    pub async fn fetch_database_backups(&self) -> Result<Vec<DatabaseBackup>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/admin/database-backups", None)
            .await?;
        let list: BackupListDto = resp.json().await.map_err(|err| err.to_string())?;
        Ok(list.backups)
    }

    pub async fn download_database_backup(&self, filename: &str) -> Result<Vec<u8>, String> {
        let base_url = self.require_active_url().await?;
        let encoded = urlencoding_segment(filename);
        let url = format!("{base_url}/api/admin/database-backups/{encoded}");
        let resp = self
            .authorized_request(reqwest::Method::GET, &url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        Ok(resp.bytes().await.map_err(|err| err.to_string())?.to_vec())
    }

    pub async fn delete_database_backups(&self, filenames: &[String]) -> Result<(), String> {
        self.send_json(
            reqwest::Method::DELETE,
            "/api/admin/database-backups",
            Some(json!({ "backups": filenames })),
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

    pub async fn fetch_raw_server_features(&self) -> Result<BTreeMap<String, bool>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/server/features", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn send_test_email(&self) -> Result<(), String> {
        self.send_json(
            reqwest::Method::POST,
            "/api/admin/notifications/test-email",
            None,
        )
        .await
        .map(|_| ())
    }
}

fn urlencoding_segment(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn deserializes_integrity_and_backups() {
        let summary: IntegritySummary = serde_json::from_value(json!({
            "checksum_mismatch": 1,
            "missing_file": 2,
            "untracked_file": 3
        }))
        .unwrap();
        assert_eq!(summary.missing_file, 2);
        let list: BackupListDto = serde_json::from_value(json!({
            "backups": [{"filename": "immich.sql.gz", "filesize": 4096, "timezone": "UTC"}]
        }))
        .unwrap();
        assert_eq!(list.backups[0].filename, "immich.sql.gz");
    }
}
