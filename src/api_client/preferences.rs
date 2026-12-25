//! User preferences: read and update `GET` / `PATCH` (or `PUT` on v3) `/api/users/me/preferences`.

use serde_json::Value;

use super::ImmichApiClient;

/// Subset of Immich's user preferences editable from Mimick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPreferences {
    pub memories_enabled: bool,
    pub memories_duration: u32,
    pub ratings_enabled: bool,
    pub tags_enabled: bool,
    pub folders_enabled: bool,
    pub folders_sidebar_web: bool,
    pub shared_links_enabled: bool,
    pub people_enabled: bool,
    pub download_include_embedded_videos: bool,
    pub albums_default_asset_order: super::SortOrder,
    /// Immich v4+ only; `None` when omitted by older servers.
    pub recently_added_sidebar_web: Option<bool>,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self::from_json(&Value::Object(serde_json::Map::new()))
    }
}

impl UserPreferences {
    pub fn from_json(value: &Value) -> Self {
        let bool_at = |ptr: &str, default: bool| {
            value
                .pointer(ptr)
                .and_then(Value::as_bool)
                .unwrap_or(default)
        };
        let duration = value
            .pointer("/memories/duration")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
            .unwrap_or(5);
        let albums_default_asset_order = match value
            .pointer("/albums/defaultAssetOrder")
            .and_then(Value::as_str)
        {
            Some("asc") => super::SortOrder::Asc,
            _ => super::SortOrder::Desc,
        };
        let recently_added_sidebar_web = value
            .pointer("/recentlyAdded/sidebarWeb")
            .and_then(Value::as_bool);
        Self {
            memories_enabled: bool_at("/memories/enabled", true),
            memories_duration: duration,
            ratings_enabled: bool_at("/ratings/enabled", true),
            tags_enabled: bool_at("/tags/enabled", true),
            folders_enabled: bool_at("/folders/enabled", true),
            folders_sidebar_web: bool_at("/folders/sidebarWeb", false),
            shared_links_enabled: bool_at("/sharedLinks/enabled", true),
            people_enabled: bool_at("/people/enabled", true),
            download_include_embedded_videos: bool_at("/download/includeEmbeddedVideos", false),
            albums_default_asset_order,
            recently_added_sidebar_web,
        }
    }
}

impl ImmichApiClient {
    /// Load the current user's preferences (`GET /api/users/me/preferences`).
    pub async fn fetch_preferences(&self) -> Result<UserPreferences, String> {
        let resp = self
            .send_json(reqwest::Method::GET, "/api/users/me/preferences", None)
            .await?;
        let json: Value = resp.json().await.map_err(|err| err.to_string())?;
        Ok(UserPreferences::from_json(&json))
    }

    /// Update a subset of user preferences (`PATCH` on v4+, `PUT` fallback on v3).
    pub async fn update_preferences(&self, patch: Value) -> Result<(), String> {
        self.send_patch_or_put("/api/users/me/preferences", patch)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::UserPreferences;

    #[test]
    fn defaults_apply_when_fields_are_missing() {
        let prefs = UserPreferences::from_json(&serde_json::json!({}));
        assert!(prefs.memories_enabled);
        assert_eq!(prefs.memories_duration, 5);
        assert!(prefs.ratings_enabled);
        assert!(prefs.tags_enabled);
        assert!(prefs.folders_enabled);
        assert!(!prefs.folders_sidebar_web);
        assert!(prefs.shared_links_enabled);
        assert!(prefs.people_enabled);
        assert!(!prefs.download_include_embedded_videos);
        assert_eq!(
            prefs.albums_default_asset_order,
            crate::api_client::SortOrder::Desc
        );
        assert_eq!(prefs.recently_added_sidebar_web, None);
    }

    #[test]
    fn reads_immich_preference_values() {
        let prefs = UserPreferences::from_json(&serde_json::json!({
            "memories": { "enabled": false, "duration": 10 },
            "ratings": { "enabled": false },
            "tags": { "enabled": true },
            "folders": { "enabled": false, "sidebarWeb": true },
            "sharedLinks": { "enabled": false },
            "people": { "enabled": false },
            "download": { "includeEmbeddedVideos": true },
            "albums": { "defaultAssetOrder": "asc" },
            "recentlyAdded": { "sidebarWeb": true }
        }));
        assert!(!prefs.memories_enabled);
        assert_eq!(prefs.memories_duration, 10);
        assert!(!prefs.ratings_enabled);
        assert!(prefs.tags_enabled);
        assert!(!prefs.folders_enabled);
        assert!(prefs.folders_sidebar_web);
        assert!(!prefs.shared_links_enabled);
        assert!(!prefs.people_enabled);
        assert!(prefs.download_include_embedded_videos);
        assert_eq!(
            prefs.albums_default_asset_order,
            crate::api_client::SortOrder::Asc
        );
        assert_eq!(prefs.recently_added_sidebar_web, Some(true));
    }
}
