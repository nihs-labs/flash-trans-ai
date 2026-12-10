//! The single door to the network (SPEC-027, ADR-009).
//!
//! Every outgoing connection of the main process goes through `HttpClient`
//! (allow-listed hosts, HTTPS only, redirects checked, proxy / PAC aware, OS
//! trust store) or `LoopbackClient` (the sidecar on 127.0.0.1, no proxy).

mod error;
mod http;
pub mod open;
pub mod pac;
mod policy;
pub mod probe;
pub mod proxy;
mod secret;
mod tls;
pub mod updater;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;

pub use error::{NetError, NetKind};
pub use http::{HttpClient, HttpOptions, LoopbackClient, NetContext, Redirect};
pub use policy::{
    GITHUB_ASSET_HOSTS, GITHUB_HOST, HostPolicy, HostRule, NetPolicy, SUFFIX_HOSTS, allow_list,
    check_url, compute_allow_list,
};
pub use proxy::{ProxyChoice, ProxyConfig, ProxyEndpoint, ProxyKind, ProxyMode, ProxyResolver};
pub use secret::{KeyringPasswordStore, MemoryPasswordStore, PasswordStore};
pub use tls::TrustConfig;
