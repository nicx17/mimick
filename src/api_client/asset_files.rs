//! Asset files inspector (`/api/asset-files`, Immich v4+).

use std::time::Duration;

use serde::Deserialize;

use super::ImmichApiClient;

/// Kind of stored file attached to an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetFileType {
    Fullsize,
    Preview,
    Thumbnail,
    Sidecar,
    EncodedVideo,
}

impl AssetFileType {
    /// Whether this file can safely be offered for deletion (never the fullsize file).
    pub fn can_delete(self) -> bool {
        !matches!(self, Self::Fullsize)
    }
}

/// One file entry returned by `GET /api/asset-files`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetFile {
    pub id: String,
    #[serde(rename = "type")]
    pub file_type: AssetFileType,
    pub path: String,
    #[serde(default)]
    pub is_edited: bool,
    #[serde(default)]
    pub is_progressive: bool,
    #[serde(default)]
    pub is_transparent: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl AssetFile {
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

fn search_path(asset_id: &str) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("assetId", asset_id);
    format!("/api/asset-files?{}", query.finish())
}

impl ImmichApiClient {
    /// List stored files for an asset (Immich v4+). Returns `Ok(None)` when the endpoint is absent.
    pub async fn fetch_asset_files(
        &self,
        asset_id: &str,
    ) -> Result<Option<Vec<AssetFile>>, String> {
        let path = search_path(asset_id);
        match self.send_json(reqwest::Method::GET, &path, None).await {
            Ok(resp) => Ok(Some(resp.json().await.map_err(|err| err.to_string())?)),
            Err(err) if super::is_method_fallback_status(&err) => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub async fn download_asset_file(&self, file_id: &str) -> Result<Vec<u8>, String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{base_url}/api/asset-files/{file_id}/download");
        let resp = self
            .authorized_request(reqwest::Method::GET, &url)
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        Ok(resp.bytes().await.map_err(|err| err.to_string())?.to_vec())
    }

    pub async fn delete_asset_file(&self, file_id: &str) -> Result<(), String> {
        let path = format!("/api/asset-files/{file_id}");
        self.send_json(reqwest::Method::DELETE, &path, None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_asset_file_and_checks_delete_guard() {
        let full: AssetFile = serde_json::from_value(serde_json::json!({
            "id": "f1",
            "type": "fullsize",
            "path": "/data/encoded/photo.jpg",
            "isEdited": true,
            "isProgressive": false,
            "isTransparent": false,
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-01T00:00:00.000Z"
        }))
        .unwrap();
        assert_eq!(full.file_name(), "photo.jpg");
        assert!(!full.file_type.can_delete());
        assert!(AssetFileType::Sidecar.can_delete());
        assert!(AssetFileType::EncodedVideo.can_delete());
        assert_eq!(search_path("a 1"), "/api/asset-files?assetId=a+1");
    }
}
