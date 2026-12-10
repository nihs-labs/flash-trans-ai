//! TLS trust (SPEC-027 §6.8.1, AC-027-50, AC-027-51).
//!
//! reqwest's `rustls` feature validates certificates with
//! `rustls-platform-verifier` (macOS Security framework, Windows CryptoAPI,
//! Linux system CA bundle), so a company CA installed in the OS is trusted.
//! This file is the only place that touches the trust configuration; there is
//! no switch to turn certificate checks off.

use reqwest::ClientBuilder;

#[derive(Clone, Default)]
pub enum TrustConfig {
    /// The verifier of the OS (release).
    #[default]
    Platform,
    /// The OS verifier plus extra DER roots (`Verifier::new_with_extra_roots`).
    /// Only for tests, so AC-027-50 can run without editing the real store.
    #[cfg(test)]
    PlatformWithExtra(Vec<Vec<u8>>),
}

impl TrustConfig {
    pub(crate) fn apply(&self, b: ClientBuilder) -> ClientBuilder {
        match self {
            TrustConfig::Platform => b,
            #[cfg(test)]
            TrustConfig::PlatformWithExtra(roots) => b.tls_certs_merge(
                roots
                    .iter()
                    .filter_map(|der| reqwest::Certificate::from_der(der).ok()),
            ),
        }
    }
}
