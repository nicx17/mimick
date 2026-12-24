//! Workflows and read-only plugin metadata (`/api/workflows`, `/api/plugins`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ImmichApiClient;

/// A single plugin step inside a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStep {
    pub method: String,
    pub config: Option<Value>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// A workflow returned by Immich (`GET /api/workflows`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub logging: bool,
    pub trigger: String,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// Fields sent when creating or updating a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDraft {
    pub name: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    pub logging: bool,
    pub trigger: String,
    pub steps: Vec<WorkflowStep>,
}

/// A trigger exposed by `GET /api/workflows/triggers`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTriggerInfo {
    pub trigger: String,
    #[serde(default)]
    pub types: Vec<String>,
}

/// Last step executed when a workflow stopped early.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowLogLastStep {
    pub index: u64,
    pub method: String,
}

/// One execution log entry from `GET /api/workflows/{id}/logs` (Immich v4+).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowLogEntry {
    pub id: String,
    pub at: String,
    pub result: String,
    #[serde(default)]
    pub trigger_data_id: Option<String>,
    #[serde(default)]
    pub last_step: Option<WorkflowLogLastStep>,
}

/// Result of fetching workflow logs; distinguishes Immich v3 lacking the endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowLogs {
    Entries(Vec<WorkflowLogEntry>),
    Unsupported,
}

/// A plugin step method from `GET /api/plugins/methods`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMethod {
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub schema: Option<Value>,
}

/// A built-in workflow template from `GET /api/plugins/templates`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginTemplate {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub trigger: String,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
}

fn logs_path(workflow_id: &str, limit: u32, result: Option<&str>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("limit", &limit.max(1).to_string());
    if let Some(result) = result {
        query.append_pair("result", result);
    }
    format!("/api/workflows/{workflow_id}/logs?{}", query.finish())
}

impl ImmichApiClient {
    pub async fn fetch_workflows(&self) -> Result<Vec<Workflow>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/workflows", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_workflow_triggers(&self) -> Result<Vec<WorkflowTriggerInfo>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/workflows/triggers", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_plugin_methods(&self) -> Result<Vec<PluginMethod>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/plugins/methods", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_plugin_templates(&self) -> Result<Vec<PluginTemplate>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/plugins/templates", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn create_workflow(&self, draft: &WorkflowDraft) -> Result<Workflow, String> {
        let body = serde_json::to_value(draft).map_err(|err| err.to_string())?;
        let resp = self
            .send_json(reqwest::Method::POST, "/api/workflows", Some(body))
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    /// Update a workflow (`PATCH /api/workflows/{id}` on v4+, `PUT` on v3).
    pub async fn update_workflow(
        &self,
        workflow_id: &str,
        body: Value,
    ) -> Result<Workflow, String> {
        let path = format!("/api/workflows/{workflow_id}");
        let resp = self.send_patch_or_put(&path, body).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn delete_workflow(&self, workflow_id: &str) -> Result<(), String> {
        let path = format!("/api/workflows/{workflow_id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }

    /// Fetch execution logs (Immich v4+). Returns `Unsupported` on HTTP 404/405.
    pub async fn fetch_workflow_logs(
        &self,
        workflow_id: &str,
        limit: u32,
        result: Option<&str>,
    ) -> Result<WorkflowLogs, String> {
        let path = logs_path(workflow_id, limit, result);
        match self.send_json(reqwest::Method::GET, &path, None).await {
            Ok(resp) => {
                let entries = resp.json().await.map_err(|err| err.to_string())?;
                Ok(WorkflowLogs::Entries(entries))
            }
            Err(err) if super::is_method_fallback_status(&err) => Ok(WorkflowLogs::Unsupported),
            Err(err) => Err(err),
        }
    }

    pub async fn export_workflow_share(&self, workflow_id: &str) -> Result<Value, String> {
        let path = format!("/api/workflows/{workflow_id}/share");
        let resp = self.send_json(reqwest::Method::GET, &path, None).await?;
        resp.json().await.map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_v3_workflow_without_logging_field() {
        let wf: Workflow = serde_json::from_value(serde_json::json!({
            "id": "wf-1",
            "name": null,
            "description": null,
            "enabled": true,
            "trigger": "AssetCreate",
            "steps": [{"method": "core/filter", "config": null}],
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-02T00:00:00.000Z"
        }))
        .unwrap();
        assert!(!wf.logging);
        assert!(wf.steps[0].enabled);
        assert_eq!(wf.steps[0].method, "core/filter");
    }

    #[test]
    fn builds_logs_query_with_optional_result_filter() {
        assert_eq!(
            logs_path("abc", 50, None),
            "/api/workflows/abc/logs?limit=50"
        );
        assert_eq!(
            logs_path("abc", 0, Some("error")),
            "/api/workflows/abc/logs?limit=1&result=error"
        );
    }

    #[test]
    fn deserializes_workflow_log_entry_with_last_step() {
        let entry: WorkflowLogEntry = serde_json::from_value(serde_json::json!({
            "id": "log-1",
            "at": "2026-05-01T12:00:00.000Z",
            "result": "halted",
            "triggerDataId": "asset-1",
            "lastStep": { "index": 2, "method": "immich/tag" }
        }))
        .unwrap();
        assert_eq!(entry.result, "halted");
        assert_eq!(entry.last_step.unwrap().index, 2);
    }
}
