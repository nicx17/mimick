//! Route-scoped TLS `reqwest::Client` construction and selection for mTLS and custom CAs.

use std::time::Duration;

use reqwest::{Client, Url, redirect};

use crate::config::{HeaderScope, MtlsCredentials};

use super::{ImmichApiClient, PREVIEW_DOWNLOADS, THUMBNAIL_DOWNLOADS};

const MAX_REDIRECT_HOPS: usize = 5;

/// Paired route scope and configured HTTP client carrying mTLS identity / custom CA settings.
#[derive(Clone)]
pub(super) struct ScopedTlsClient {
    pub(super) scope: HeaderScope,
    pub(super) client: Client,
}

pub(super) fn is_same_origin(initial: &Url, next: &Url) -> bool {
    next.scheme() == initial.scheme()
        && next.host_str() == initial.host_str()
        && next.port_or_known_default() == initial.port_or_known_default()
}

/// Only follow redirects on the exact origin of the initial request so `x-api-key`
/// and route-scoped custom headers are never forwarded across hosts, ports, or HTTP downgrades.
pub(super) fn same_origin_redirect_policy() -> redirect::Policy {
    redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECT_HOPS {
            return attempt.error("too many redirects");
        }
        let Some(initial) = attempt.previous().first() else {
            return attempt.stop();
        };
        if is_same_origin(initial, attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

fn shared_pool_builder() -> reqwest::ClientBuilder {
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(THUMBNAIL_DOWNLOADS + PREVIEW_DOWNLOADS)
        .pool_idle_timeout(Duration::from_secs(90));
    #[cfg(test)]
    let builder = builder.no_proxy();
    builder
}

pub(super) fn base_client_builder() -> reqwest::ClientBuilder {
    shared_pool_builder().redirect(same_origin_redirect_policy())
}

pub(super) fn build_default_client() -> Client {
    base_client_builder()
        .build()
        .expect("build default HTTP client")
}

/// Unauthenticated client for public map tiles/styles and geocoding (allows CDN redirects).
pub(super) fn build_public_client() -> Client {
    shared_pool_builder()
        .redirect(redirect::Policy::limited(MAX_REDIRECT_HOPS))
        .build()
        .expect("build public HTTP client")
}

/// Build an HTTP client configured with `creds` (client certificate, custom CA, self-signed).
pub fn build_tls_client(creds: &MtlsCredentials) -> Result<Client, String> {
    let mut builder = base_client_builder();
    if let Some(identity) = creds.build_identity()? {
        builder = builder.identity(identity);
    }
    for ca in creds.build_ca_certificates()? {
        builder = builder.add_root_certificate(ca);
    }
    if creds.config.accept_invalid_certs {
        builder = builder.danger_accept_invalid_certs(true);
    }
    builder.build().map_err(|e| e.to_string())
}

pub(super) fn build_scoped_tls_client(creds: &MtlsCredentials) -> Option<ScopedTlsClient> {
    if !creds.is_active() {
        return None;
    }
    match build_tls_client(creds) {
        Ok(client) => Some(ScopedTlsClient {
            scope: creds.config.scope,
            client,
        }),
        Err(err) => {
            log::error!("Could not initialize mTLS HTTP client: {}", err);
            None
        }
    }
}

impl ImmichApiClient {
    /// Install or clear the route-scoped mTLS / custom-TLS HTTP client.
    pub fn set_mtls_credentials(&self, creds: &MtlsCredentials) {
        *self.mtls_client.write() = build_scoped_tls_client(creds);
    }

    /// Return the HTTP client matching `target_url` (mTLS client when route scope matches,
    /// otherwise the standard client so third-party or unscoped endpoints stay unaffected).
    pub(super) fn client_for_url(&self, target_url: &str) -> Client {
        if let Some(is_external) = self.is_external_route(target_url) {
            self.client_for_route(is_external)
        } else {
            self.client.clone()
        }
    }

    /// Return the HTTP client for an explicit LAN (`false`) or WAN (`true`) route.
    pub(super) fn client_for_route(&self, is_external: bool) -> Client {
        if let Some(scoped) = self.mtls_client.read().as_ref()
            && scoped.scope.matches_route(is_external)
        {
            return scoped.client.clone();
        }
        self.client.clone()
    }
}
