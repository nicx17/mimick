//! Tags: list, create, and apply/remove tags on assets.

use crate::i18n::fill;
use gettextrs::gettext;
use std::time::Duration;

use super::{ImmichApiClient, Tag};

/// Per-asset outcome of a tag/untag request.
#[derive(Debug, serde::Deserialize)]
struct BulkIdResult {
    success: bool,
    #[serde(default)]
    error: Option<String>,
}

/// Tag membership returned by Immich v4.0.0+ `POST /api/tags/assets/search`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagAssetMembership {
    pub tag_id: String,
    #[serde(default)]
    pub asset_ids: Vec<String>,
}

/// Fail on the first rejected asset. "duplicate" (already tagged) and "not_found"
/// on untag (already removed) leave the asset in the requested state, so they count as success.
fn check_bulk_results(results: &[BulkIdResult]) -> Result<(), String> {
    match results.iter().find(|r| {
        !r.success && !matches!(r.error.as_deref(), Some("duplicate") | Some("not_found"))
    }) {
        Some(failed) => Err(failed
            .error
            .clone()
            .unwrap_or_else(|| "unknown error".to_string())),
        None => Ok(()),
    }
}

impl ImmichApiClient {
    /// All tags on the server, sorted by their full path.
    pub async fn fetch_tags(&self) -> Result<Vec<Tag>, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{}/api/tags", base_url);
        let resp = self
            .authorized_request(reqwest::Method::GET, &url)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let mut tags: Vec<Tag> = resp.json().await.map_err(|err| err.to_string())?;
        tags.sort_by_key(|tag| tag.value.to_lowercase());
        Ok(tags)
    }

    /// Create a tag (and any missing parents for a `Parent/Child` path), or return it if it exists.
    pub async fn create_tag(&self, value: &str) -> Result<Tag, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{}/api/tags", base_url);
        let resp = self
            .authorized_request(reqwest::Method::PUT, &url)
            .header("Accept", "application/json")
            .json(&serde_json::json!({ "tags": [value] }))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let tags: Vec<Tag> = resp.json().await.map_err(|err| err.to_string())?;
        // The response includes created parents too; pick the requested leaf.
        tags.into_iter()
            .find(|tag| tag.value == value)
            .ok_or_else(|| {
                fill(
                    gettext("Immich did not return the tag \"{value}\""),
                    &[("value", value)],
                )
            })
    }

    pub async fn rename_tag(&self, tag_id: &str, name: &str) -> Result<(), String> {
        let tag = self
            .update_tag(tag_id, serde_json::json!({ "name": name }))
            .await?;
        if tag.name != name {
            return Err(gettext("Renaming tags needs a newer version of Immich."));
        }
        Ok(())
    }

    pub async fn set_tag_color(&self, tag_id: &str, color: &str) -> Result<(), String> {
        self.update_tag(tag_id, serde_json::json!({ "color": color }))
            .await
            .map(|_| ())
    }

    async fn update_tag(&self, tag_id: &str, body: serde_json::Value) -> Result<Tag, String> {
        let path = format!("/api/tags/{tag_id}");
        let resp = self.send_patch_or_put(&path, body).await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    pub async fn delete_tag(&self, tag_id: &str) -> Result<(), String> {
        let path = format!("/api/tags/{tag_id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }

    /// Apply a tag to an asset.
    pub async fn tag_asset(&self, tag_id: &str, asset_id: &str) -> Result<(), String> {
        self.tag_assets(tag_id, std::slice::from_ref(&asset_id.to_string()))
            .await
    }

    /// Remove a tag from an asset.
    pub async fn untag_asset(&self, tag_id: &str, asset_id: &str) -> Result<(), String> {
        self.untag_assets(tag_id, std::slice::from_ref(&asset_id.to_string()))
            .await
    }

    /// Apply a tag to multiple assets in one request.
    pub async fn tag_assets(&self, tag_id: &str, asset_ids: &[String]) -> Result<(), String> {
        self.change_tag_assets(reqwest::Method::PUT, tag_id, asset_ids)
            .await
    }

    /// Remove a tag from multiple assets in one request.
    pub async fn untag_assets(&self, tag_id: &str, asset_ids: &[String]) -> Result<(), String> {
        self.change_tag_assets(reqwest::Method::DELETE, tag_id, asset_ids)
            .await
    }

    /// Fetch tag memberships for `asset_ids` (`POST /api/tags/assets/search`, Immich v4.0.0+).
    /// Returns `Ok(None)` when an older server answers 404/405.
    pub async fn fetch_tags_for_assets(
        &self,
        asset_ids: &[String],
    ) -> Result<Option<Vec<TagAssetMembership>>, String> {
        let body = serde_json::json!({ "assetIds": asset_ids });
        match self
            .send_json(reqwest::Method::POST, "/api/tags/assets/search", Some(body))
            .await
        {
            Ok(resp) => resp.json().await.map(Some).map_err(|err| err.to_string()),
            Err(err) if super::is_method_fallback_status(&err) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Apply multiple tags to multiple assets in one request (`PUT /api/tags/assets`).
    pub async fn bulk_tag_assets(
        &self,
        tag_ids: &[String],
        asset_ids: &[String],
    ) -> Result<(), String> {
        if tag_ids.is_empty() || asset_ids.is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({ "tagIds": tag_ids, "assetIds": asset_ids });
        self.send_json(reqwest::Method::PUT, "/api/tags/assets", Some(body))
            .await
            .map(|_| ())
    }

    /// Remove multiple tags from multiple assets (`DELETE /api/tags/assets`, Immich v4.0.0+),
    /// falling back to per-tag `DELETE /api/tags/{id}/assets` on older servers.
    pub async fn bulk_untag_assets(
        &self,
        tag_ids: &[String],
        asset_ids: &[String],
    ) -> Result<(), String> {
        if tag_ids.is_empty() || asset_ids.is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({ "tagIds": tag_ids, "assetIds": asset_ids });
        match self
            .send_json(reqwest::Method::DELETE, "/api/tags/assets", Some(body))
            .await
        {
            Err(err) if super::is_method_fallback_status(&err) => {
                for tag_id in tag_ids {
                    self.untag_assets(tag_id, asset_ids).await?;
                }
                Ok(())
            }
            result => result.map(|_| ()),
        }
    }

    async fn change_tag_assets(
        &self,
        method: reqwest::Method,
        tag_id: &str,
        asset_ids: &[String],
    ) -> Result<(), String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{}/api/tags/{}/assets", base_url, tag_id);
        let resp = self
            .authorized_request(method, &url)
            .header("Accept", "application/json")
            .json(&serde_json::json!({ "ids": asset_ids }))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let results: Vec<BulkIdResult> = resp.json().await.map_err(|err| err.to_string())?;
        check_bulk_results(&results)?;
        self.clear_issue().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(json: serde_json::Value) -> Vec<BulkIdResult> {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn bulk_results_accept_success_and_no_op_errors() {
        let ok = results(serde_json::json!([
            { "id": "a", "success": true },
            { "id": "b", "success": false, "error": "duplicate" },
            { "id": "c", "success": false, "error": "not_found" },
        ]));
        assert_eq!(check_bulk_results(&ok), Ok(()));
    }

    #[test]
    fn bulk_results_report_real_failures() {
        let failed = results(serde_json::json!([
            { "id": "a", "success": false, "error": "no_permission" },
        ]));
        assert_eq!(
            check_bulk_results(&failed),
            Err("no_permission".to_string())
        );
    }

    #[test]
    fn tag_deserializes_from_immich_response() {
        let tag: Tag = serde_json::from_value(serde_json::json!({
            "id": "t1",
            "name": "2024",
            "value": "Trips/2024",
            "parentId": "t0",
            "createdAt": "2024-01-01T00:00:00.000Z",
            "updatedAt": "2024-01-01T00:00:00.000Z"
        }))
        .unwrap();
        assert_eq!(tag.value, "Trips/2024");
        assert_eq!(tag.name, "2024");
    }

    #[test]
    fn tag_asset_membership_deserializes() {
        let m: TagAssetMembership = serde_json::from_value(serde_json::json!({
            "tagId": "t1",
            "assetIds": ["a1", "a2"]
        }))
        .unwrap();
        assert_eq!(m.tag_id, "t1");
        assert_eq!(m.asset_ids, vec!["a1", "a2"]);
    }
}
