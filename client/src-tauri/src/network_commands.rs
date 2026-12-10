//! Settings > Mạng: proxy get / set / test, sandbox status (SPEC-027 §6.8.3).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::net::proxy::{ManualProxy, ProxyEndpoint, ProxyKind, ProxyMode, split_bypass};
use crate::net::{NetContext, PasswordStore, ProxyConfig, ProxyResolver, TrustConfig, probe};
use crate::settings::network::{ProxyFieldError, ProxyModeSetting, ProxySettings};
use crate::settings::{Settings, SettingsError, SettingsStore};

/// What the UI gets: never the password, only whether one is stored (AC-027-57).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProxyView {
    pub mode: ProxyModeSetting,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u32,
    pub username: String,
    pub bypass: String,
    pub has_password: bool,
}

/// The fields the user edits.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProxyInput {
    pub mode: ProxyModeSetting,
    pub kind: ProxyKind,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u32,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub bypass: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PasswordChange {
    Keep,
    Clear,
    Set { value: String },
}

/// Why `network_proxy_set` refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ProxyError {
    /// A field was rejected; the value in use did not change (AC-027-58).
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
    /// The OS secret store did not accept the password.
    SecretStore,
    Settings {
        message: String,
    },
}

impl From<SettingsError> for ProxyError {
    fn from(e: SettingsError) -> Self {
        ProxyError::Settings {
            message: e.to_string(),
        }
    }
}

fn view(p: &ProxySettings, has_password: bool) -> ProxyView {
    ProxyView {
        mode: p.mode,
        kind: p.kind,
        host: p.host.clone(),
        port: p.port,
        username: p.username.clone(),
        bypass: p.bypass.clone(),
        has_password,
    }
}

/// The runtime configuration for saved settings. The password (only needed
/// with a user name) comes from the secret store.
pub fn build_config(p: &ProxySettings, password: Option<String>) -> ProxyConfig {
    match p.mode {
        ProxyModeSetting::System => ProxyConfig::system(),
        ProxyModeSetting::None => ProxyConfig::none(),
        ProxyModeSetting::Manual => {
            if p.validate().is_err() {
                // Cannot happen for a saved file (validated); stay safe.
                return ProxyConfig::system();
            }
            let username = (!p.username.is_empty()).then(|| p.username.clone());
            ProxyConfig {
                mode: ProxyMode::Manual(ManualProxy {
                    endpoint: ProxyEndpoint {
                        kind: p.kind,
                        host: p.host.clone(),
                        port: p.port as u16,
                        password: username.as_ref().and(password),
                        username,
                    },
                    bypass: split_bypass(&p.bypass),
                }),
            }
        }
    }
}

fn stored_password(store: &dyn PasswordStore) -> Option<String> {
    store.get().ok().flatten()
}

/// Applies the saved proxy to the live network context (app start, reset).
pub fn apply_saved(ctx: &NetContext, s: &Settings, store: &dyn PasswordStore) {
    ctx.set_proxy(build_config(&s.network.proxy, stored_password(store)));
}

pub fn proxy_get(settings: &SettingsStore, store: &dyn PasswordStore) -> ProxyView {
    view(
        &settings.get().network.proxy,
        stored_password(store).is_some(),
    )
}

/// Validates, stores the password in the OS secret store, saves the settings
/// file (without the password) and switches the live configuration; new
/// requests use it at once (AC-027-68).
pub fn proxy_set(
    settings: &SettingsStore,
    store: &dyn PasswordStore,
    ctx: &NetContext,
    input: ProxyInput,
    change: PasswordChange,
) -> Result<ProxyView, ProxyError> {
    let candidate = ProxySettings {
        mode: input.mode,
        kind: input.kind,
        host: input.host.trim().to_string(),
        port: input.port,
        username: input.username,
        bypass: if input.bypass.trim().is_empty() {
            crate::net::proxy::DEFAULT_BYPASS.to_string()
        } else {
            input.bypass
        },
    };
    candidate
        .validate()
        .map_err(|ProxyFieldError { field, code }| ProxyError::Invalid {
            field,
            reason: code,
        })?;
    // Password first, then the file; if the file cannot be saved the previous
    // password comes back, so the two never disagree.
    let previous = stored_password(store);
    match &change {
        PasswordChange::Keep => {}
        PasswordChange::Clear => store.set(None).map_err(|_| ProxyError::SecretStore)?,
        PasswordChange::Set { value } => store
            .set(Some(value))
            .map_err(|_| ProxyError::SecretStore)?,
    }
    let patch = serde_json::json!({ "network": { "proxy": &candidate } });
    let saved = match settings.update(&patch) {
        Ok(s) => s,
        Err(e) => {
            if change != PasswordChange::Keep {
                let _ = store.set(previous.as_deref());
            }
            return Err(e.into());
        }
    };
    ctx.set_proxy(build_config(&saved.network.proxy, stored_password(store)));
    Ok(view(&saved.network.proxy, stored_password(store).is_some()))
}

/// The draft as a live configuration, for the connection test.
fn draft_config(
    input: &ProxyInput,
    change: &PasswordChange,
    store: &dyn PasswordStore,
) -> Result<ProxyConfig, ProxyError> {
    let p = ProxySettings {
        mode: input.mode,
        kind: input.kind,
        host: input.host.trim().to_string(),
        port: input.port,
        username: input.username.clone(),
        bypass: input.bypass.clone(),
    };
    p.validate()
        .map_err(|ProxyFieldError { field, code }| ProxyError::Invalid {
            field,
            reason: code,
        })?;
    let password = match change {
        PasswordChange::Keep => stored_password(store),
        PasswordChange::Clear => None,
        PasswordChange::Set { value } => Some(value.clone()),
    };
    Ok(build_config(&p, password))
}

/// `network_test`: `GET <manifests>/version-policy.signed.json` through the draft configuration.
pub async fn proxy_test(
    api_base: &str,
    store: &dyn PasswordStore,
    input: ProxyInput,
    change: PasswordChange,
    resolver: ProxyResolver,
    trust: TrustConfig,
) -> Result<probe::TestResult, ProxyError> {
    let cfg = draft_config(&input, &change, store)?;
    let ctx = NetContext::new(resolver, trust);
    ctx.set_proxy(cfg);
    Ok(probe::run(ctx, api_base).await)
}

pub struct NetworkState {
    pub passwords: Arc<dyn PasswordStore>,
}

// The OS secret store (keyring) can block, so these run on the async runtime
// and wrap the blocking part, never on the UI thread.
#[tauri::command]
pub async fn network_proxy_get(
    settings: State<'_, SettingsStore>,
    net: State<'_, NetworkState>,
) -> Result<ProxyView, ProxyError> {
    Ok(tokio::task::block_in_place(|| {
        proxy_get(&settings, &*net.passwords)
    }))
}

#[tauri::command]
pub async fn network_proxy_set(
    settings: State<'_, SettingsStore>,
    net: State<'_, NetworkState>,
    config: ProxyInput,
    password: PasswordChange,
) -> Result<ProxyView, ProxyError> {
    tokio::task::block_in_place(|| {
        proxy_set(
            &settings,
            &*net.passwords,
            &NetContext::global(),
            config,
            password,
        )
    })
}

#[tauri::command]
pub async fn network_test(
    checker: State<'_, Arc<crate::update::UpdateChecker>>,
    net: State<'_, NetworkState>,
    config: ProxyInput,
    password: PasswordChange,
) -> Result<probe::TestResult, ProxyError> {
    let base = checker.api_base().to_string();
    proxy_test(
        &base,
        &*net.passwords,
        config,
        password,
        ProxyResolver::os(),
        TrustConfig::Platform,
    )
    .await
}

/// The webview asks the app to open a link in the system browser. The
/// decision is made on the parsed URL (AC-027-41); the webview itself has no
/// `opener` permission.
#[tauri::command]
pub fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let u = crate::net::open::check_open_url(&url).map_err(|e| e.to_string())?;
    app.opener()
        .open_url(u.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Settings > Bảo mật (AC-027-18). Local only.
#[tauri::command]
pub async fn sandbox_status(
    t: State<'_, Arc<crate::pipeline_commands::Translation>>,
) -> Result<crate::sandbox::SandboxStatus, String> {
    // The first call runs `sandbox-exec` / reads the OS: off the UI thread.
    Ok(tokio::task::block_in_place(|| {
        t.engine.sidecar().sandbox_status()
    }))
}

/// Windows: the user agreed to the one UAC prompt (AC-027-16).
#[tauri::command]
pub async fn sandbox_grant_loopback() -> Result<(), String> {
    tokio::task::block_in_place(crate::sandbox::grant_loopback)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::MemoryPasswordStore;
    use crate::settings::{SettingsSink, ShortcutAction, ShortcutHost};

    struct NoSink;
    impl SettingsSink for NoSink {
        fn changed(&self, _s: &Settings) {}
    }
    struct NoKeys;
    impl ShortcutHost for NoKeys {
        fn register(&self, _a: ShortcutAction, _accel: &str) -> Result<(), String> {
            Ok(())
        }
        fn unregister(&self, _accel: &str) {}
    }

    fn fixture() -> (
        tempfile::TempDir,
        SettingsStore,
        MemoryPasswordStore,
        Arc<NetContext>,
    ) {
        let d = tempfile::tempdir().unwrap();
        let s = SettingsStore::open(
            d.path().join("settings.json"),
            8,
            Arc::new(NoSink),
            Arc::new(NoKeys),
        );
        let ctx = NetContext::new(ProxyResolver::os(), TrustConfig::Platform);
        (d, s, MemoryPasswordStore::default(), ctx)
    }

    fn manual(host: &str, port: u32) -> ProxyInput {
        ProxyInput {
            mode: ProxyModeSetting::Manual,
            kind: ProxyKind::Http,
            host: host.into(),
            port,
            username: "u".into(),
            bypass: String::new(),
        }
    }

    #[test]
    fn ac_027_57_password_only_lives_in_the_secret_store() {
        let (d, s, pw, ctx) = fixture();
        let v = proxy_set(
            &s,
            &pw,
            &ctx,
            manual("proxy.corp", 3128),
            PasswordChange::Set {
                value: "p@ss:1".into(),
            },
        )
        .unwrap();
        assert!(v.has_password);
        assert_eq!(pw.raw().as_deref(), Some("p@ss:1"));
        let file = std::fs::read_to_string(d.path().join("settings.json")).unwrap();
        assert!(!file.contains("p@ss"), "settings file: {file}");
        assert!(file.contains("proxy.corp"));
        let json = serde_json::to_string(&proxy_get(&s, &pw)).unwrap();
        assert!(!json.contains("p@ss"), "{json}");
        assert!(json.contains("\"has_password\":true"));
        // The live configuration does have it.
        match &ctx.proxy_config().mode {
            ProxyMode::Manual(m) => assert_eq!(m.endpoint.password.as_deref(), Some("p@ss:1")),
            other => panic!("{other:?}"),
        }
        // Keep leaves it; clear removes the entry.
        proxy_set(
            &s,
            &pw,
            &ctx,
            manual("proxy.corp", 3128),
            PasswordChange::Keep,
        )
        .unwrap();
        assert!(pw.raw().is_some());
        let v = proxy_set(
            &s,
            &pw,
            &ctx,
            manual("proxy.corp", 3128),
            PasswordChange::Clear,
        )
        .unwrap();
        assert!(!v.has_password);
        assert_eq!(pw.raw(), None);
    }

    #[test]
    fn ac_027_58_bad_input_is_refused_and_nothing_changes() {
        let (_d, s, pw, ctx) = fixture();
        proxy_set(
            &s,
            &pw,
            &ctx,
            manual("proxy.corp", 3128),
            PasswordChange::Keep,
        )
        .unwrap();
        let before = s.get();
        for (input, field, reason) in [
            (manual("", 8080), "host", "invalid_host"),
            (manual("http://p", 8080), "host", "invalid_host"),
            (manual("p/x", 8080), "host", "invalid_host"),
            (manual("p q", 8080), "host", "invalid_host"),
            (manual("p", 0), "port", "invalid_port"),
            (manual("p", 65536), "port", "invalid_port"),
            (
                ProxyInput {
                    username: "u".repeat(257),
                    ..manual("p", 8080)
                },
                "username",
                "invalid_username",
            ),
        ] {
            let e = proxy_set(
                &s,
                &pw,
                &ctx,
                input,
                PasswordChange::Set { value: "x".into() },
            )
            .unwrap_err();
            assert_eq!(e, ProxyError::Invalid { field, reason }, "{field}");
            assert_eq!(s.get(), before, "the value in use did not change");
            assert_eq!(pw.raw(), None, "password not stored for a refused save");
        }
        for ok in [
            manual("proxy.corp.local", 1),
            manual("10.0.0.5", 65535),
            manual("[fd00::1]", 8080),
        ] {
            assert!(proxy_set(&s, &pw, &ctx, ok, PasswordChange::Keep).is_ok());
        }
    }

    #[test]
    fn ac_027_53_old_settings_file_defaults_to_system() {
        let (_d, s, pw, _ctx) = fixture();
        assert_eq!(proxy_get(&s, &pw).mode, ProxyModeSetting::System);
        assert!(!proxy_get(&s, &pw).has_password);
    }

    #[test]
    fn ac_027_55_manual_config_carries_credentials_into_the_live_config() {
        let p = ProxySettings {
            mode: ProxyModeSetting::Manual,
            host: "proxy.corp".into(),
            port: 3128,
            username: "u".into(),
            ..ProxySettings::default()
        };
        match build_config(&p, Some("pw".into())).mode {
            ProxyMode::Manual(m) => {
                assert_eq!(m.endpoint.username.as_deref(), Some("u"));
                assert_eq!(m.endpoint.password.as_deref(), Some("pw"));
                assert!(m.bypass.contains(&"*.local".to_string()));
            }
            other => panic!("{other:?}"),
        }
        // No user name: a stray password is not sent.
        let p = ProxySettings {
            username: String::new(),
            ..p
        };
        match build_config(&p, Some("pw".into())).mode {
            ProxyMode::Manual(m) => assert!(m.endpoint.password.is_none()),
            other => panic!("{other:?}"),
        }
    }
}
