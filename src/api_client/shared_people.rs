//! Shared People (`/api/people/users`, v4+) and Cluster Groups (`/api/cluster-groups`, v3.2+).

use serde::{Deserialize, Serialize};

use super::{ImmichApiClient, UserSummary};

/// Access role granted when sharing people with another user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PersonUserRole {
    Read,
    Write,
    Admin,
}

impl PersonUserRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Admin => "admin",
        }
    }

    pub fn from_index(idx: u32) -> Self {
        match idx {
            1 => Self::Write,
            2 => Self::Admin,
            _ => Self::Read,
        }
    }
}

/// Direction query parameter for `GET /api/people/users`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeopleShareDirection {
    SharedBy,
    SharedWith,
}

impl PeopleShareDirection {
    fn as_str(self) -> &'static str {
        match self {
            Self::SharedBy => "shared-by",
            Self::SharedWith => "shared-with",
        }
    }
}

/// One person-sharing grant from `GET /api/people/users`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonUserAccess {
    pub person_id: String,
    pub role: PersonUserRole,
    pub shared_by_id: String,
    pub shared_with_id: String,
    pub shared_by: UserSummary,
    pub shared_with: UserSummary,
}

/// One entry in `DELETE /api/people/users`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonUserRevoke {
    pub person_id: String,
    pub shared_with_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_by_id: Option<String>,
}

/// A pending invitation to join a cluster group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterGroupRequest {
    pub id: String,
    pub cluster_group_id: String,
    pub user_id: String,
    #[serde(default)]
    pub created_at: String,
}

/// Outcome for endpoints that only exist on newer Immich versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionalApi<T> {
    Ok(T),
    Unsupported,
}

fn people_users_path(direction: Option<PeopleShareDirection>, person_id: Option<&str>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    if let Some(dir) = direction {
        query.append_pair("direction", dir.as_str());
    }
    if let Some(id) = person_id {
        query.append_pair("personId", id);
    }
    let qs = query.finish();
    if qs.is_empty() {
        "/api/people/users".to_string()
    } else {
        format!("/api/people/users?{qs}")
    }
}

impl ImmichApiClient {
    /// List shared-people access grants (Immich v4+). Returns `Unsupported` on v3 (404/405).
    pub async fn fetch_people_users(
        &self,
        direction: Option<PeopleShareDirection>,
        person_id: Option<&str>,
    ) -> Result<OptionalApi<Vec<PersonUserAccess>>, String> {
        let path = people_users_path(direction, person_id);
        match self.send_json(reqwest::Method::GET, &path, None).await {
            Ok(resp) => Ok(OptionalApi::Ok(
                resp.json().await.map_err(|err| err.to_string())?,
            )),
            Err(err) if super::is_method_fallback_status(&err) => Ok(OptionalApi::Unsupported),
            Err(err) => Err(err),
        }
    }

    /// Share one or more people with one or more users (`PUT /api/people/users`).
    pub async fn upsert_people_users(
        &self,
        person_ids: &[String],
        shared_with_ids: &[String],
        role: PersonUserRole,
    ) -> Result<(), String> {
        let body = serde_json::json!({
            "personIds": person_ids,
            "sharedWithIds": shared_with_ids,
            "role": role.as_str(),
        });
        self.send_json(reqwest::Method::PUT, "/api/people/users", Some(body))
            .await
            .map(|_| ())
    }

    /// Revoke shared-people access grants (`DELETE /api/people/users`).
    pub async fn delete_people_users(&self, items: &[PersonUserRevoke]) -> Result<(), String> {
        let body = serde_json::to_value(items).map_err(|err| err.to_string())?;
        self.send_json(reqwest::Method::DELETE, "/api/people/users", Some(body))
            .await
            .map(|_| ())
    }

    pub async fn fetch_cluster_group_users(
        &self,
        group_id: &str,
    ) -> Result<OptionalApi<Vec<UserSummary>>, String> {
        let path = format!("/api/cluster-groups/{group_id}/users");
        match self.send_json(reqwest::Method::GET, &path, None).await {
            Ok(resp) => Ok(OptionalApi::Ok(
                resp.json().await.map_err(|err| err.to_string())?,
            )),
            Err(err) if super::is_method_fallback_status(&err) => Ok(OptionalApi::Unsupported),
            Err(err) => Err(err),
        }
    }

    pub async fn fetch_cluster_group_requests_incoming(
        &self,
    ) -> Result<Vec<ClusterGroupRequest>, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/cluster-groups/requests", None)
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn fetch_cluster_group_requests_outgoing(
        &self,
        group_id: &str,
    ) -> Result<Vec<ClusterGroupRequest>, String> {
        let path = format!("/api/cluster-groups/{group_id}/requests");
        let resp = self.send_json(reqwest::Method::GET, &path, None).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn create_cluster_group_request(
        &self,
        group_id: &str,
        user_id: &str,
    ) -> Result<ClusterGroupRequest, String> {
        let path = format!("/api/cluster-groups/{group_id}/requests");
        let body = serde_json::json!({ "userId": user_id });
        let resp = self
            .send_json(reqwest::Method::PUT, &path, Some(body))
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn accept_cluster_group_request(&self, request_id: &str) -> Result<(), String> {
        let path = format!("/api/cluster-groups/requests/{request_id}/accept");
        self.send_json(reqwest::Method::POST, &path, None)
            .await
            .map(|_| ())
    }

    pub async fn decline_cluster_group_request(&self, request_id: &str) -> Result<(), String> {
        let path = format!("/api/cluster-groups/requests/{request_id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }

    pub async fn leave_cluster_group(&self, group_id: &str) -> Result<(), String> {
        let path = format!("/api/cluster-groups/{group_id}/leave");
        self.send_json(reqwest::Method::POST, &path, None)
            .await
            .map(|_| ())
    }

    pub async fn regenerate_cluster_group_people(&self, group_id: &str) -> Result<(), String> {
        let path = format!("/api/cluster-groups/{group_id}/regenerate-people");
        self.send_json(reqwest::Method::POST, &path, None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_people_users_paths() {
        assert_eq!(people_users_path(None, None), "/api/people/users");
        assert_eq!(
            people_users_path(Some(PeopleShareDirection::SharedBy), Some("p1")),
            "/api/people/users?direction=shared-by&personId=p1"
        );
    }

    #[test]
    fn deserializes_person_user_access_entry() {
        let item: PersonUserAccess = serde_json::from_value(serde_json::json!({
            "personId": "p1",
            "role": "write",
            "sharedById": "u1",
            "sharedWithId": "u2",
            "sharedBy": {"id": "u1", "name": "Alice", "email": "a@x.com"},
            "sharedWith": {"id": "u2", "name": "Bob", "email": "b@x.com"}
        }))
        .unwrap();
        assert_eq!(item.role, PersonUserRole::Write);
        assert_eq!(item.shared_with.email, "b@x.com");
    }

    #[test]
    fn serializes_revoke_without_optional_shared_by() {
        let val = serde_json::to_value(PersonUserRevoke {
            person_id: "p1".into(),
            shared_with_id: "u2".into(),
            shared_by_id: None,
        })
        .unwrap();
        assert_eq!(
            val,
            serde_json::json!({"personId": "p1", "sharedWithId": "u2"})
        );
    }
}
