//! Keyring and file-fallback storage for mTLS certificate bundles and passphrases.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    ApiKeyStorage, Config, KeyringError, keyring_error_hint, keyring_error_message,
    keyring_with_dbus_fallback, write_secure_file,
};
use crate::config::mtls::{
    MtlsCredentials, ca_store_path, cert_store_path, key_store_path, mtls_dir, read_optional_bytes,
    remove_if_exists,
};

impl Config {
    /// Load persisted mTLS credentials (config + stored certificate files + passphrase).
    pub fn get_mtls_credentials(&self) -> MtlsCredentials {
        let config = self.data.mtls.clone();
        let cert_bytes = config
            .has_client_identity()
            .then(|| read_optional_bytes(&cert_store_path(&self.config_file)))
            .flatten();
        let key_bytes = config
            .key_filename
            .as_ref()
            .is_some_and(|s| !s.trim().is_empty())
            .then(|| read_optional_bytes(&key_store_path(&self.config_file)))
            .flatten();
        let ca_bytes = config
            .has_custom_ca()
            .then(|| read_optional_bytes(&ca_store_path(&self.config_file)))
            .flatten();
        let passphrase = if config.has_client_identity() {
            self.get_mtls_passphrase().unwrap_or_default()
        } else {
            String::new()
        };
        MtlsCredentials {
            config,
            cert_bytes,
            key_bytes,
            passphrase,
            ca_bytes,
        }
    }

    /// Persist mTLS certificate files (`0600`) and store any passphrase in the keyring / fallback.
    pub fn set_mtls_credentials(&self, creds: &MtlsCredentials) -> Result<ApiKeyStorage, String> {
        store_optional_blob(
            &cert_store_path(&self.config_file),
            creds
                .config
                .has_client_identity()
                .then_some(creds.cert_bytes.as_deref())
                .flatten(),
        )?;
        store_optional_blob(
            &key_store_path(&self.config_file),
            creds
                .config
                .key_filename
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .and(creds.key_bytes.as_deref()),
        )?;
        store_optional_blob(
            &ca_store_path(&self.config_file),
            creds
                .config
                .has_custom_ca()
                .then_some(creds.ca_bytes.as_deref())
                .flatten(),
        )?;
        cleanup_empty_mtls_dir(&self.config_file, creds);
        let secret = if creds.config.has_client_identity() {
            creds.passphrase.as_str()
        } else {
            ""
        };
        self.set_mtls_passphrase(secret)
    }

    pub fn get_mtls_passphrase(&self) -> Option<String> {
        if let Some(secret) = read_mtls_passphrase_file_fallback(&self.config_file) {
            return Some(secret);
        }
        self.get_mtls_passphrase_from_keyring()
    }

    fn get_mtls_passphrase_from_keyring(&self) -> Option<String> {
        let result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let keyring = keyring_with_dbus_fallback().await?;
                let account = crate::profile::keyring_account();
                let attributes: Vec<(&str, &str)> = vec![
                    ("service", "mimick"),
                    ("account", account.as_str()),
                    ("kind", "mtls_passphrase"),
                ];
                let items = keyring.search_items(&attributes).await?;
                if let Some(item) = items.first() {
                    let secret = item.secret().await?;
                    let text = String::from_utf8_lossy(&secret).into_owned();
                    if !text.is_empty() {
                        return Ok::<Option<String>, KeyringError>(Some(text));
                    }
                }
                Ok(None)
            })
        });
        match result {
            Ok(pass) => pass,
            Err(e) => {
                log::warn!(
                    "Keyring mTLS passphrase lookup failed ({}): {:?}",
                    keyring_error_hint(&e),
                    e
                );
                None
            }
        }
    }

    pub fn set_mtls_passphrase(&self, passphrase: &str) -> Result<ApiKeyStorage, String> {
        let is_empty = passphrase.is_empty();
        match self.save_mtls_passphrase_in_keyring(passphrase, is_empty) {
            Ok(()) => {
                remove_mtls_passphrase_file_fallback(&self.config_file);
                Ok(ApiKeyStorage::Keyring)
            }
            Err(err) => self.save_mtls_passphrase_fallback(passphrase, is_empty, err),
        }
    }

    fn save_mtls_passphrase_in_keyring(
        &self,
        passphrase: &str,
        is_empty: bool,
    ) -> Result<(), KeyringError> {
        let secret = passphrase.to_owned();
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let keyring = keyring_with_dbus_fallback().await?;
                let account = crate::profile::keyring_account();
                let attributes: Vec<(&str, &str)> = vec![
                    ("service", "mimick"),
                    ("account", account.as_str()),
                    ("kind", "mtls_passphrase"),
                ];
                if is_empty {
                    for item in keyring.search_items(&attributes).await? {
                        let _ = item.delete().await;
                    }
                    return Ok::<(), KeyringError>(());
                }
                let label = match crate::profile::name() {
                    Some(profile) => format!("Mimick mTLS Certificate Password ({profile})"),
                    None => "Mimick mTLS Certificate Password".to_string(),
                };
                keyring
                    .create_item(&label, &attributes, secret.as_bytes(), true)
                    .await?;
                Ok(())
            })
        })
    }

    fn save_mtls_passphrase_fallback(
        &self,
        passphrase: &str,
        is_empty: bool,
        keyring_error: KeyringError,
    ) -> Result<ApiKeyStorage, String> {
        let path = mtls_passphrase_fallback_path(&self.config_file);
        if is_empty {
            remove_mtls_passphrase_file_fallback(&self.config_file);
            return Ok(ApiKeyStorage::File(path));
        }
        log::error!(
            "Failed to save mTLS passphrase via oo7 keyring: {:?} -- using file fallback",
            keyring_error
        );
        write_mtls_passphrase_file_fallback(&self.config_file, passphrase)
            .map(|()| ApiKeyStorage::File(path))
            .map_err(|file_error| {
                format!(
                    "{}\n\nFile fallback also failed: {}",
                    keyring_error_message(&keyring_error),
                    file_error
                )
            })
    }
}

fn store_optional_blob(path: &Path, data: Option<&[u8]>) -> Result<(), String> {
    match data {
        Some(bytes) => write_secure_file(path, bytes),
        None => {
            remove_if_exists(path);
            Ok(())
        }
    }
}

fn cleanup_empty_mtls_dir(config_file: &Path, creds: &MtlsCredentials) {
    if !creds.config.has_client_identity() && !creds.config.has_custom_ca() {
        let dir = mtls_dir(config_file);
        if dir.exists() {
            let _ = fs::remove_dir(&dir);
        }
    }
}

pub(super) fn mtls_passphrase_fallback_path(config_file: &Path) -> PathBuf {
    let account = crate::profile::keyring_account();
    config_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{account}.mtls"))
}

pub(super) fn read_mtls_passphrase_file_fallback(config_file: &Path) -> Option<String> {
    use base64::Engine;
    let path = mtls_passphrase_fallback_path(config_file);
    let encoded = fs::read_to_string(&path).ok()?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let pass = String::from_utf8(decoded).ok()?;
    (!pass.is_empty()).then_some(pass)
}

pub(super) fn write_mtls_passphrase_file_fallback(
    config_file: &Path,
    passphrase: &str,
) -> Result<(), String> {
    use base64::Engine;
    let path = mtls_passphrase_fallback_path(config_file);
    let encoded = base64::engine::general_purpose::STANDARD.encode(passphrase.as_bytes());
    write_secure_file(&path, encoded.as_bytes())
}

pub(super) fn remove_mtls_passphrase_file_fallback(config_file: &Path) {
    remove_if_exists(&mtls_passphrase_fallback_path(config_file));
}
