//! Mutual TLS (mTLS) client certificate and custom Root CA configuration, parsing, and storage.

use std::fs;
use std::path::{Path, PathBuf};

use gettextrs::gettext;
use serde::{Deserialize, Serialize};

use super::HeaderScope;

/// Format of the imported client certificate identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MtlsFormat {
    /// PKCS#12 archive (`.p12` / `.pfx`) containing certificate chain and private key.
    #[default]
    Pkcs12,
    /// PEM-encoded X.509 certificate chain paired with a PEM-encoded private key.
    Pem,
}

impl MtlsFormat {
    pub fn label(&self) -> String {
        match self {
            Self::Pkcs12 => gettext("PKCS#12 (.p12 / .pfx)"),
            Self::Pem => gettext("PEM Certificate + Key"),
        }
    }
}

/// Non-secret mTLS configuration saved in `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MtlsConfig {
    /// Whether custom TLS / client certificate settings are active.
    pub enabled: bool,
    /// Which server routes use these TLS settings (`Wan` by default, `All`, or `Lan`).
    pub scope: HeaderScope,
    /// Format of the imported client identity when a client certificate is configured.
    pub format: MtlsFormat,
    /// Display filename of the imported client certificate or `.p12` bundle.
    pub cert_filename: Option<String>,
    /// Display filename of the separate PEM private key (when `format == Pem` and split).
    pub key_filename: Option<String>,
    /// Display filename of an optional custom Root CA certificate (`.pem` / `.crt` / `.der`).
    pub ca_filename: Option<String>,
    /// Allow self-signed or invalid server certificates on the scoped route.
    pub accept_invalid_certs: bool,
}

impl MtlsConfig {
    /// True when any mTLS identity, custom Root CA, or self-signed override is active.
    pub fn is_active(&self) -> bool {
        self.enabled
            && (self.has_client_identity() || self.has_custom_ca() || self.accept_invalid_certs)
    }

    pub fn has_client_identity(&self) -> bool {
        self.cert_filename
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn has_custom_ca(&self) -> bool {
        self.ca_filename
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }
}

/// In-memory TLS material ready to build a route-scoped `reqwest::Client`.
#[derive(Clone, Default)]
pub struct MtlsCredentials {
    pub config: MtlsConfig,
    /// Raw PKCS#12 DER bytes or PEM certificate chain bytes.
    pub cert_bytes: Option<Vec<u8>>,
    /// Separate PEM private key bytes (optional if `cert_bytes` is combined PEM or PKCS#12).
    pub key_bytes: Option<Vec<u8>>,
    /// Optional password / passphrase for PKCS#12 or encrypted PEM private key.
    pub passphrase: String,
    /// Optional custom Root CA certificate bytes (PEM or DER).
    pub ca_bytes: Option<Vec<u8>>,
}

impl std::fmt::Debug for MtlsCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MtlsCredentials")
            .field("config", &self.config)
            .field("has_cert", &self.cert_bytes.is_some())
            .field("has_key", &self.key_bytes.is_some())
            .field("has_passphrase", &!self.passphrase.is_empty())
            .field("has_ca", &self.ca_bytes.is_some())
            .finish()
    }
}

impl PartialEq for MtlsCredentials {
    fn eq(&self, other: &Self) -> bool {
        self.config == other.config
            && self.cert_bytes == other.cert_bytes
            && self.key_bytes == other.key_bytes
            && self.passphrase == other.passphrase
            && self.ca_bytes == other.ca_bytes
    }
}

impl Eq for MtlsCredentials {}

impl MtlsCredentials {
    pub fn is_active(&self) -> bool {
        self.config.is_active()
    }

    /// Parse and validate the client identity into a `reqwest::Identity` if configured.
    pub fn build_identity(&self) -> Result<Option<reqwest::Identity>, String> {
        if !self.config.has_client_identity() {
            return Ok(None);
        }
        let Some(cert_bytes) = self.cert_bytes.as_deref() else {
            return Err(gettext("Client certificate file is missing."));
        };
        let identity = match self.config.format {
            MtlsFormat::Pkcs12 => parse_pkcs12_identity(cert_bytes, &self.passphrase)?,
            MtlsFormat::Pem => {
                parse_pem_identity(cert_bytes, self.key_bytes.as_deref(), &self.passphrase)?
            }
        };
        Ok(Some(identity))
    }

    /// Parse optional custom Root CA certificates (PEM bundle or single DER certificate).
    pub fn build_ca_certificates(&self) -> Result<Vec<reqwest::Certificate>, String> {
        if !self.config.has_custom_ca() {
            return Ok(Vec::new());
        }
        let Some(ca_bytes) = self.ca_bytes.as_deref() else {
            return Err(gettext("Custom CA certificate file is missing."));
        };
        parse_ca_certificates(ca_bytes)
    }
}

/// Validate and build a `reqwest::Identity` from a PKCS#12 (`.p12` / `.pfx`) archive.
pub fn parse_pkcs12_identity(der: &[u8], passphrase: &str) -> Result<reqwest::Identity, String> {
    let pkcs12 = openssl::pkcs12::Pkcs12::from_der(der)
        .map_err(|_| gettext("The file is not a valid PKCS#12 (.p12 / .pfx) certificate."))?;
    let parsed = pkcs12.parse2(passphrase).map_err(|_| {
        gettext("Could not unlock the PKCS#12 certificate. Check the export password.")
    })?;
    if parsed.pkey.is_none() || parsed.cert.is_none() {
        return Err(gettext(
            "The PKCS#12 file must contain both a client certificate and its private key.",
        ));
    }
    reqwest::Identity::from_pkcs12_der(der, passphrase)
        .map_err(|e| format!("{}: {e}", gettext("Invalid PKCS#12 identity")))
}

/// Validate and build a `reqwest::Identity` from PEM certificate(s) + PEM private key.
/// Accepts RSA (`BEGIN RSA PRIVATE KEY`), EC (`BEGIN EC PRIVATE KEY`), PKCS#8
/// (`BEGIN PRIVATE KEY`), and encrypted PKCS#8 (`BEGIN ENCRYPTED PRIVATE KEY`), either split
/// across two files or concatenated in a single PEM file.
pub fn parse_pem_identity(
    cert_pem: &[u8],
    key_pem: Option<&[u8]>,
    passphrase: &str,
) -> Result<reqwest::Identity, String> {
    let certs = openssl::x509::X509::stack_from_pem(cert_pem)
        .map_err(|_| gettext("Could not read a PEM X.509 certificate from the selected file."))?;
    if certs.is_empty() {
        return Err(gettext(
            "No X.509 certificate was found in the selected PEM file.",
        ));
    }
    let key_source = key_pem.unwrap_or(cert_pem);
    let pkey = parse_private_key_pem(key_source, passphrase)?;
    let pkcs8_pem = pkey
        .private_key_to_pem_pkcs8()
        .map_err(|_| gettext("Could not normalize the private key to PKCS#8 format."))?;
    let mut normalized_certs = Vec::new();
    for cert in &certs {
        let pem = cert
            .to_pem()
            .map_err(|_| gettext("Could not encode certificate chain."))?;
        normalized_certs.extend_from_slice(&pem);
    }
    reqwest::Identity::from_pkcs8_pem(&normalized_certs, &pkcs8_pem)
        .map_err(|e| format!("{}: {e}", gettext("Invalid PEM certificate or key")))
}

fn parse_private_key_pem(
    key_pem: &[u8],
    passphrase: &str,
) -> Result<openssl::pkey::PKey<openssl::pkey::Private>, String> {
    // Always use `private_key_from_pem_callback` (never bare `private_key_from_pem`),
    // because OpenSSL's default PEM password callback blocks waiting on `/dev/tty` stdin
    // whenever a PEM key is encrypted and no passphrase was supplied!
    let pass_bytes = passphrase.as_bytes();
    openssl::pkey::PKey::private_key_from_pem_callback(key_pem, |buf| {
        if pass_bytes.is_empty() || pass_bytes.len() > buf.len() {
            return Ok(0);
        }
        buf[..pass_bytes.len()].copy_from_slice(pass_bytes);
        Ok(pass_bytes.len())
    })
    .map_err(|_| {
        if passphrase.is_empty() {
            gettext(
                "No private key was found, or the private key is encrypted and needs a passphrase.",
            )
        } else {
            gettext("Could not read the PEM private key. Check the file and passphrase.")
        }
    })
}

/// Parse one or more X.509 CA certificates from PEM or DER bytes.
pub fn parse_ca_certificates(bytes: &[u8]) -> Result<Vec<reqwest::Certificate>, String> {
    if let Ok(stack) = openssl::x509::X509::stack_from_pem(bytes)
        && !stack.is_empty()
    {
        return stack
            .into_iter()
            .map(|c| {
                c.to_der()
                    .map_err(|e| e.to_string())
                    .and_then(|der| reqwest::Certificate::from_der(&der).map_err(|e| e.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| gettext("Invalid CA certificate in PEM bundle."));
    }
    reqwest::Certificate::from_der(bytes)
        .map(|cert| vec![cert])
        .map_err(|_| gettext("The file is not a valid PEM or DER X.509 CA certificate."))
}

/// Profile-scoped directory where imported mTLS certificate files are stored with `0600` perms.
pub(super) fn mtls_dir(config_file: &Path) -> PathBuf {
    let account = crate::profile::keyring_account();
    config_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("mtls")
        .join(account)
}

pub(super) fn cert_store_path(config_file: &Path) -> PathBuf {
    mtls_dir(config_file).join("client.cert")
}

pub(super) fn key_store_path(config_file: &Path) -> PathBuf {
    mtls_dir(config_file).join("client.key")
}

pub(super) fn ca_store_path(config_file: &Path) -> PathBuf {
    mtls_dir(config_file).join("ca.cert")
}

pub(super) fn read_optional_bytes(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok().filter(|b| !b.is_empty())
}

pub(super) fn remove_if_exists(path: &Path) {
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}
