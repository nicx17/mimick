//! Asset upload flow including duplicate detection, checksum computation, and retry logic.
//!
//! Builds a multipart request with the file payload and EXIF-derived timestamps.
//! After a successful upload, the asset is assigned to the target album and a
//! timezone fixup is scheduled.

use gettextrs::gettext;
use std::path::Path;
use std::time::Duration;

use futures_util::TryStreamExt;

use super::errors::{RequestContext, classify_http_issue, classify_network_issue};
use super::upload_helpers::{
    apply_asset_location_tag, apply_asset_timezone_fixup, file_timestamps, local_timezone_name,
    mime_for_path, unix_to_utc_iso8601,
};
use super::{ApiIssue, ImmichApiClient, TransferProgressCallback};
use crate::upload_location::UploadLocation;

struct UploadPostActions {
    desired_time_zone: Option<String>,
    location: Option<UploadLocation>,
}

impl ImmichApiClient {
    /// Upload a single local asset to the Immich server with progressive status tracking.
    ///
    /// When `sidecar_path` points to an existing XMP file it is attached as the
    /// `sidecarData` multipart field so Immich ingests it alongside the asset.
    pub async fn upload_asset(
        &self,
        file_path: &str,
        checksum: &str,
        sidecar_path: Option<&str>,
        upload_location: Option<UploadLocation>,
        progress: Option<TransferProgressCallback>,
    ) -> Option<String> {
        let base_url = match self.check_active_url(file_path).await {
            Some(u) => u,
            None => return None,
        };

        let (form, filename, file_len, desired_time_zone) = self
            .prepare_upload_form(file_path, checksum, sidecar_path, progress.as_ref())
            .await?;
        let post = UploadPostActions {
            desired_time_zone,
            location: upload_location,
        };
        self.execute_upload_request(form, base_url, filename, file_len, post, progress)
            .await
    }

    async fn prepare_upload_form(
        &self,
        file_path: &str,
        checksum: &str,
        sidecar_path: Option<&str>,
        progress: Option<&TransferProgressCallback>,
    ) -> Option<(reqwest::multipart::Form, String, u64, Option<String>)> {
        let meta = self.read_asset_metadata(file_path).await?;
        let path = Path::new(file_path);
        let (created_ts, modified_ts) = file_timestamps(&meta);
        let created_at = unix_to_utc_iso8601(created_ts);
        let modified_at = unix_to_utc_iso8601(modified_ts);
        let desired_time_zone = local_timezone_name();
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "upload".to_string());
        let file_len = meta.len();
        log::info!("Uploading: {} ({} bytes)", file_path, file_len);
        log::debug!("  checksum={}, created={}", checksum, created_at);

        let file = self.open_asset_file(path, file_path).await?;
        let file_part =
            streaming_file_part(file, file_len, &filename, mime_for_path(path), progress)?;
        let form = reqwest::multipart::Form::new()
            .part("assetData", file_part)
            .text("fileCreatedAt", created_at)
            .text("fileModifiedAt", modified_at)
            .text("isFavorite", "false");
        let form = Self::attach_sidecar(form, sidecar_path).await;
        Some((form, filename, file_len, desired_time_zone))
    }

    async fn handle_upload_response(
        &self,
        resp: reqwest::Response,
        filename: &str,
        file_len: u64,
        post: UploadPostActions,
        base_url: String,
        progress: Option<&TransferProgressCallback>,
    ) -> Option<String> {
        let status = resp.status().as_u16();
        match status {
            200 | 201 => {
                self.handle_upload_success(resp, filename, file_len, post, base_url, progress)
                    .await
            }
            409 => {
                self.handle_upload_duplicate(resp, filename, file_len, progress)
                    .await
            }
            413 => self.handle_upload_too_large(filename).await,
            401 | 403 => self.handle_upload_auth_error().await,
            429 => self.handle_upload_rate_limited(&resp, filename).await,
            500 | 502..=504 => self.handle_upload_server_error(status, filename).await,
            _ => {
                self.handle_upload_unknown_error(resp, status, filename)
                    .await
            }
        }
    }

    async fn handle_upload_too_large(&self, filename: &str) -> Option<String> {
        log::error!("Upload failed (file too large): {}", filename);
        self.set_upload_issue(file_too_large_issue()).await;
        None
    }

    async fn handle_upload_auth_error(&self) -> Option<String> {
        self.set_upload_issue(upload_auth_issue()).await;
        None
    }

    async fn handle_upload_rate_limited(
        &self,
        resp: &reqwest::Response,
        filename: &str,
    ) -> Option<String> {
        let wait_secs = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(5, |secs| secs.clamp(1, 60));
        log::warn!(
            "Rate limited (429) uploading {filename}; backing off {wait_secs}s before retry"
        );
        self.set_upload_issue(temporary_server_issue()).await;
        tokio::time::sleep(Duration::from_secs(wait_secs)).await;
        None
    }

    async fn handle_upload_server_error(&self, status: u16, filename: &str) -> Option<String> {
        log::warn!("Server error {}: retrying later for {}", status, filename);
        self.invalidate_connection().await;
        self.set_upload_issue(temporary_server_issue()).await;
        None
    }

    async fn handle_upload_unknown_error(
        &self,
        resp: reqwest::Response,
        status: u16,
        filename: &str,
    ) -> Option<String> {
        let body = resp.text().await.unwrap_or_default();
        log::error!("Upload failed [{}] for {}: {}", status, filename, body);
        self.set_issue(classify_http_issue(
            RequestContext::Upload,
            status,
            Some(filename),
        ))
        .await;
        None
    }

    async fn set_upload_issue(&self, issue: ApiIssue) {
        self.set_issue(issue).await;
    }

    // --------------- Album Management ---------------

    /// Schedule background fixups (timezone and optional auto-location) after a fresh upload.
    fn schedule_post_upload_fixups(
        &self,
        base_url: String,
        asset_id: String,
        post: UploadPostActions,
    ) {
        let client = self.client_for_url(&base_url);
        let settings = self.settings_snapshot();
        let is_external = settings.server_route(&base_url).unwrap_or(true);
        let headers: Vec<(String, String)> = settings
            .custom_headers
            .into_iter()
            .filter(|h| h.scope.matches_route(is_external) && h.is_valid_name())
            .map(|h| (h.name, h.value))
            .collect();
        let api_key = settings.api_key;

        if let Some(location) = post.location {
            let (c, key, hdrs, url, id) = (
                client.clone(),
                api_key.clone(),
                headers.clone(),
                base_url.clone(),
                asset_id.clone(),
            );
            tokio::spawn(async move {
                apply_asset_location_tag(&c, &key, &hdrs, &url, &id, &location).await;
            });
        }
        spawn_timezone_fixup(
            client,
            api_key,
            headers,
            base_url,
            asset_id,
            post.desired_time_zone,
        );
    }

    async fn handle_upload_success(
        &self,
        resp: reqwest::Response,
        filename: &str,
        file_len: u64,
        post: UploadPostActions,
        base_url: String,
        progress: Option<&TransferProgressCallback>,
    ) -> Option<String> {
        let json = resp.json::<serde_json::Value>().await.ok()?;
        let asset_id = json["id"].as_str().map(String::from);
        if let Some(callback) = progress {
            callback(file_len, Some(file_len));
        }
        if let Some(asset_id) = asset_id.as_deref() {
            self.schedule_post_upload_fixups(base_url, asset_id.to_string(), post);
        }
        self.clear_issue().await;
        log::info!("Upload OK: {} => {:?}", filename, asset_id);
        asset_id
    }

    async fn handle_upload_duplicate(
        &self,
        resp: reqwest::Response,
        filename: &str,
        file_len: u64,
        progress: Option<&TransferProgressCallback>,
    ) -> Option<String> {
        log::info!("Duplicate (already in Immich): {}", filename);
        self.clear_issue().await;
        if let Some(callback) = progress {
            callback(file_len, Some(file_len));
        }
        if let Ok(json) = resp.json::<serde_json::Value>().await
            && let Some(id) = json["id"].as_str()
        {
            return Some(id.to_string());
        }
        Some("DUPLICATE".to_string())
    }

    async fn attach_sidecar(
        mut form: reqwest::multipart::Form,
        sidecar_path: Option<&str>,
    ) -> reqwest::multipart::Form {
        if let Some(sidecar) = sidecar_path {
            let sidecar_p = Path::new(sidecar);
            if sidecar_p.exists() {
                match tokio::fs::read(sidecar_p).await {
                    Ok(sidecar_bytes) => {
                        let sidecar_filename = sidecar_p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "sidecar.xmp".to_string());
                        if let Ok(sidecar_part) = reqwest::multipart::Part::bytes(sidecar_bytes)
                            .file_name(sidecar_filename.clone())
                            .mime_str("application/xml")
                        {
                            form = form.part("sidecarData", sidecar_part);
                            log::info!("Attaching sidecar: {}", sidecar_filename);
                        }
                    }
                    Err(err) => {
                        log::warn!("Could not read sidecar '{}': {}", sidecar, err);
                    }
                }
            }
        }
        form
    }

    async fn read_asset_metadata(&self, file_path: &str) -> Option<std::fs::Metadata> {
        let path = Path::new(file_path);
        match tokio::fs::metadata(path).await {
            Ok(m) => Some(m),
            Err(e) => {
                let missing = e.kind() == std::io::ErrorKind::NotFound;
                if missing {
                    log::warn!("File not found, skipping: {}", file_path);
                } else {
                    log::error!("Could not read metadata for {}: {}", file_path, e);
                }
                self.set_issue(ApiIssue {
                    summary: if missing {
                        gettext("A queued file is no longer available")
                    } else {
                        gettext("Mimick could not read a queued file")
                    },
                    guidance: if missing {
                        gettext("Check that the watched folder still exists and that the file was not moved or deleted before upload.")
                    } else {
                        gettext("Verify folder permissions and make sure the file is still accessible to the app.")
                    },
                    permanent: missing,
                })
                .await;
                None
            }
        }
    }
    async fn open_asset_file(&self, path: &Path, file_path: &str) -> Option<tokio::fs::File> {
        match tokio::fs::File::open(path).await {
            Ok(f) => Some(f),
            Err(e) => {
                log::error!("Failed to open {}: {}", file_path, e);
                self.set_issue(ApiIssue {
                    summary: gettext("Mimick could not open a queued file"),
                    guidance: gettext("The file may be locked, deleted, or outside the app's allowed folder access."),
                    permanent: false,
                })
                .await;
                None
            }
        }
    }
    async fn check_active_url(&self, file_path: &str) -> Option<String> {
        match self.get_active_url().await {
            Some(u) => Some(u),
            None => {
                log::error!("No active connection. Skipping upload: {}", file_path);
                self.set_issue(ApiIssue {
                    summary: gettext("No active server connection"),
                    guidance: gettext("Test the server connection in Settings and confirm at least one Immich URL is reachable."),
                    permanent: false,
                })
                .await;
                None
            }
        }
    }

    async fn execute_upload_request(
        &self,
        form: reqwest::multipart::Form,
        base_url: String,
        filename: String,
        file_len: u64,
        post: UploadPostActions,
        progress: Option<TransferProgressCallback>,
    ) -> Option<String> {
        let url = format!("{base_url}/api/assets");

        match self
            .authorized_request(reqwest::Method::POST, &url)
            .header("Accept", "application/json")
            .multipart(form)
            .send()
            .await
        {
            Ok(resp) => {
                self.handle_upload_response(
                    resp,
                    &filename,
                    file_len,
                    post,
                    base_url,
                    progress.as_ref(),
                )
                .await
            }
            Err(e) => {
                log::error!("Network error uploading {}: {}", filename, e);
                self.invalidate_connection().await;
                self.set_issue(classify_network_issue(RequestContext::Upload, &e))
                    .await;
                None
            }
        }
    }
}

fn spawn_timezone_fixup(
    client: reqwest::Client,
    api_key: String,
    headers: Vec<(String, String)>,
    base_url: String,
    asset_id: String,
    time_zone: Option<String>,
) {
    tokio::spawn(async move {
        let Some(time_zone) = time_zone else {
            log::warn!(
                "Could not determine local timezone for uploaded asset {}; leaving Immich timezone unchanged",
                asset_id
            );
            return;
        };
        // Immich can rewrite the timeline placement after the initial upload once
        // the metadata extraction job finishes. Re-apply the intended timezone
        // after a few short delays so the final stored value matches the source file.
        for delay_secs in [2_u64, 8, 20] {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
            apply_asset_timezone_fixup(
                &client, &api_key, &headers, &base_url, &asset_id, &time_zone,
            )
            .await;
        }
    });
}

fn streaming_file_part(
    file: tokio::fs::File,
    file_len: u64,
    filename: &str,
    mime: &str,
    progress: Option<&TransferProgressCallback>,
) -> Option<reqwest::multipart::Part> {
    let progress_for_stream = progress.cloned();
    let mut uploaded_bytes = 0_u64;
    let stream = tokio_util::codec::FramedRead::new(file, tokio_util::codec::BytesCodec::new())
        .inspect_ok(move |chunk| {
            uploaded_bytes = uploaded_bytes.saturating_add(chunk.len() as u64);
            if let Some(callback) = &progress_for_stream {
                callback(uploaded_bytes, Some(file_len));
            }
        });
    reqwest::multipart::Part::stream_with_length(reqwest::Body::wrap_stream(stream), file_len)
        .file_name(filename.to_string())
        .mime_str(mime)
        .ok()
}

fn file_too_large_issue() -> ApiIssue {
    ApiIssue {
        summary: gettext("Immich rejected a file as too large"),
        guidance: gettext(
            "Reduce the file size, raise the server's upload limits, or use a folder rule to skip oversized files.",
        ),
        permanent: true,
    }
}

fn upload_auth_issue() -> ApiIssue {
    ApiIssue {
        summary: gettext("Immich rejected the API key"),
        guidance: "Update the API key in Settings and ensure it has the Asset upload + update and Album read/create/albumAsset.create permissions."
            .to_string(),
        permanent: true,
    }
}

fn temporary_server_issue() -> ApiIssue {
    ApiIssue {
        summary: gettext("Immich is temporarily unavailable"),
        guidance: gettext(
            "Wait a moment and retry. If it keeps happening, check the server logs and reverse proxy.",
        ),
        permanent: false,
    }
}
