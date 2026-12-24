//! Admin user management endpoints (`/api/admin/users`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::ImmichApiClient;

/// Full user record returned by `GET /api/admin/users`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminUser {
    pub id: String,
    #[serde(default, deserialize_with = "super::super::null_as_empty")]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub is_admin: bool,
    #[serde(default)]
    pub quota_size_in_bytes: Option<u64>,
    #[serde(default)]
    pub quota_usage_in_bytes: Option<u64>,
    #[serde(default)]
    pub deleted_at: Option<String>,
    #[serde(default)]
    pub should_change_password: bool,
    #[serde(default)]
    pub storage_label: Option<String>,
}

/// Fields sent to `POST /api/admin/users`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminUserCreate {
    pub email: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub is_admin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota_size_in_bytes: Option<u64>,
    pub should_change_password: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_label: Option<String>,
}

impl ImmichApiClient {
    pub async fn fetch_admin_users(&self, with_deleted: bool) -> Result<Vec<AdminUser>, String> {
        let path = format!("/api/admin/users?withDeleted={with_deleted}");
        let resp = self.send_json(reqwest::Method::GET, &path, None).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn create_admin_user(&self, draft: &AdminUserCreate) -> Result<AdminUser, String> {
        let body = serde_json::to_value(draft).map_err(|err| err.to_string())?;
        let resp = self
            .send_json(reqwest::Method::POST, "/api/admin/users", Some(body))
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    /// Update a user (`PATCH /api/admin/users/{id}` on v4+, `PUT` on v3).
    pub async fn update_admin_user(&self, id: &str, body: Value) -> Result<AdminUser, String> {
        let path = format!("/api/admin/users/{id}");
        let resp = self.send_patch_or_put(&path, body).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn delete_admin_user(&self, id: &str, force: bool) -> Result<(), String> {
        let path = format!("/api/admin/users/{id}");
        self.send_json(
            reqwest::Method::DELETE,
            &path,
            Some(json!({ "force": force })),
        )
        .await
        .map(|_| ())
    }

    pub async fn restore_admin_user(&self, id: &str) -> Result<AdminUser, String> {
        let path = format!("/api/admin/users/{id}/restore");
        let resp = self.send_json(reqwest::Method::POST, &path, None).await?;
        resp.json().await.map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_admin_user_with_nullable_v4_name() {
        let user: AdminUser = serde_json::from_value(json!({
            "id": "u1",
            "name": null,
            "email": "a@example.com",
            "isAdmin": true,
            "quotaSizeInBytes": 1073741824,
            "quotaUsageInBytes": 512,
            "deletedAt": null
        }))
        .unwrap();
        assert_eq!(user.name, "");
        assert!(user.is_admin);
        assert_eq!(user.quota_size_in_bytes, Some(1073741824));
    }
}
