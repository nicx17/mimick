//! Album downloads: how Immich splits an album into zip archives, and streaming each one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{ImmichApiClient, TransferProgressCallback};

const CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

async fn next_stream_chunk(resp: &mut reqwest::Response) -> Result<Option<glib::Bytes>, String> {
    match tokio::time::timeout(CHUNK_IDLE_TIMEOUT, resp.chunk()).await {
        Ok(Ok(Some(chunk))) => Ok(Some(glib::Bytes::from_owned(chunk.to_vec()))),
        Ok(Ok(None)) => Ok(None),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("Transfer timed out waiting for data".to_string()),
    }
}

/// Temporary `.part` path beside `output_path` so incomplete downloads never appear finished.
pub(super) fn partial_download_path(output_path: &Path) -> PathBuf {
    let mut raw = output_path.as_os_str().to_owned();
    raw.push(".part");
    raw.into()
}

/// Reads a response body into memory chunk by chunk, reporting bytes read.
pub(super) async fn stream_to_bytes(
    mut resp: reqwest::Response,
    progress: Option<&TransferProgressCallback>,
) -> Result<Vec<u8>, String> {
    let total_bytes = resp.content_length();
    let capacity = total_bytes
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let mut out = Vec::with_capacity(capacity.min(64 * 1024 * 1024));
    while let Some(chunk) = next_stream_chunk(&mut resp).await? {
        out.extend_from_slice(&chunk);
        if let Some(callback) = progress {
            callback(out.len() as u64, total_bytes);
        }
    }
    Ok(out)
}

/// Streams a response body into a `.part` sibling and renames it atomically to `output_path`.
pub(super) async fn stream_to_file(
    resp: reqwest::Response,
    output_path: &Path,
    progress: Option<&TransferProgressCallback>,
) -> Result<(), String> {
    let partial = partial_download_path(output_path);
    match write_stream_chunks(resp, &partial, progress).await {
        Ok(()) => tokio::fs::rename(&partial, output_path)
            .await
            .map_err(|err| {
                let _ = std::fs::remove_file(&partial);
                err.to_string()
            }),
        Err(err) => {
            let _ = tokio::fs::remove_file(&partial).await;
            Err(err)
        }
    }
}

async fn write_stream_chunks(
    mut resp: reqwest::Response,
    partial_path: &Path,
    progress: Option<&TransferProgressCallback>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let total_bytes = resp.content_length();
    let mut written = 0_u64;
    let mut file = tokio::fs::File::create(partial_path)
        .await
        .map_err(|e| e.to_string())?;
    while let Some(chunk) = next_stream_chunk(&mut resp).await? {
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        written = written.saturating_add(chunk.len() as u64);
        if let Some(callback) = progress {
            callback(written, total_bytes);
        }
    }
    file.flush().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct DownloadInfo {
    #[serde(rename = "totalSize")]
    pub total_size: u64,
    pub archives: Vec<DownloadArchive>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct DownloadArchive {
    #[serde(rename = "assetIds")]
    pub asset_ids: Vec<String>,
    pub size: u64,
}

impl ImmichApiClient {
    pub async fn album_download_info(&self, album_id: &str) -> Result<DownloadInfo, String> {
        let body = serde_json::json!({ "albumId": album_id });
        let resp = self
            .send_json(reqwest::Method::POST, "/api/download/info", Some(body))
            .await?;
        resp.json().await.map_err(|err| err.to_string())
    }

    /// Stream one zip into `output`; a failed download leaves nothing behind.
    pub async fn download_archive_to_file(
        &self,
        asset_ids: &[String],
        output: &Path,
        progress: Option<TransferProgressCallback>,
    ) -> Result<(), String> {
        let base_url = self.require_active_url().await?;
        let url = format!("{base_url}/api/download/archive");
        let resp = self
            .authorized_request(reqwest::Method::POST, &url)
            .header("Accept", "application/octet-stream")
            .json(&serde_json::json!({ "assetIds": asset_ids }))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        stream_to_file(resp, output, progress.as_ref()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_info_lists_archives() {
        let info: DownloadInfo = serde_json::from_value(serde_json::json!({
            "totalSize": 30,
            "archives": [
                { "assetIds": ["a", "b"], "size": 20 },
                { "assetIds": ["c"], "size": 10 }
            ]
        }))
        .unwrap();
        assert_eq!(info.total_size, 30);
        assert_eq!(info.archives.len(), 2);
        assert_eq!(info.archives[0].asset_ids, ["a", "b"]);
    }
}
