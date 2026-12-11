//! Tauri glue for SPEC-013: status events, feature gate, install via Tauri updater.

use std::sync::Arc;

use flashtrans_protocol::ReleaseNote;
use serde::Serialize;
use tauri::utils::config::BundleType;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

use crate::distribution::{Distribution, distribution};
use crate::models::ModelStore;
use crate::net::NetContext;
use crate::net::updater::{
    check_download_url, check_package_url, client_config, package_policy, updater_proxy,
};
use crate::region::RegionController;
use crate::update::{Gate, UpdateChecker, UpdateError, UpdateSink, UpdateView};

pub const EVENT_STATUS: &str = "update://status";
pub const EVENT_PROGRESS: &str = "update://progress";

pub struct TauriUpdateSink(pub AppHandle);

impl UpdateSink for TauriUpdateSink {
    fn status(&self, view: &UpdateView) {
        let _ = self.0.emit(EVENT_STATUS, view);
    }
}

/// While an update is required: no region selection, no model downloads (AC-013-05).
pub struct AppGate {
    pub region: Arc<RegionController>,
    pub models: ModelStore,
    /// Read by the pipeline preflight (SPEC-002 AC-02).
    pub pipeline_blocked: Arc<std::sync::atomic::AtomicBool>,
    pub translation: Arc<crate::pipeline_commands::Translation>,
}

impl Gate for AppGate {
    fn set_blocked(&self, blocked: bool) {
        self.region.set_blocked(blocked);
        self.models.set_blocked(blocked);
        self.pipeline_blocked
            .store(blocked, std::sync::atomic::Ordering::SeqCst);
        self.translation.set_blocked(blocked);
    }
}

type Checker<'a> = State<'a, Arc<UpdateChecker>>;

/// SPEC-057 AC-057-13: in the Store build every IPC that would check for, download or open an update refuses before
/// any network access, plugin call or browser launch.
pub(crate) fn store_guard(dist: Distribution) -> Result<(), UpdateError> {
    if dist.is_store() {
        Err(UpdateError::StoreManaged)
    } else {
        Ok(())
    }
}

#[tauri::command]
pub fn update_status(checker: Checker<'_>) -> UpdateView {
    checker.view()
}

#[tauri::command]
pub async fn update_check_now(checker: Checker<'_>) -> Result<UpdateView, UpdateError> {
    store_guard(distribution())?;
    Ok(checker.check_now().await)
}

#[tauri::command]
pub fn update_dismiss(checker: Checker<'_>, version: String) -> UpdateView {
    checker.dismiss(&version)
}

#[tauri::command]
pub fn update_mark_seen(checker: Checker<'_>) -> UpdateView {
    checker.mark_seen()
}

#[tauri::command]
pub async fn releases_get(
    checker: Checker<'_>,
    after: Option<String>,
    upto: Option<String>,
) -> Result<Vec<ReleaseNote>, UpdateError> {
    checker.releases(after.as_deref(), upto.as_deref()).await
}

/// "Tải bản mới từ trang web": opens the build's https download page in the
/// default browser; the URL never comes from the webview (AC-013-21/22).
#[tauri::command]
pub fn update_open_download_page(app: AppHandle, checker: Checker<'_>) -> Result<(), UpdateError> {
    store_guard(distribution())?;
    use tauri_plugin_opener::OpenerExt;
    let url = checker.download_url().ok_or(UpdateError::NotConfigured)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| UpdateError::Open {
            message: e.to_string(),
        })
}

/// "Thoát" on the forced-update screen: quit the whole app, including the
/// region frame window (review fix).
#[tauri::command]
pub fn app_quit(app: AppHandle) {
    // on Windows, Quit ends the process even if shutdown blocks.
    crate::exit_guard::arm_quit_watchdog();
    app.exit(0);
}

#[derive(Clone, Serialize)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

/// Linux builds outside an AppImage (a `.deb` install) cannot be updated in
/// place by the Tauri updater, which only knows how to replace the AppImage
/// (SPEC-022 AC-022-41). `APPIMAGE` is set by the AppImage runtime.
pub(crate) fn is_package_managed(os: &str, appimage_env: Option<&str>) -> bool {
    os == "linux" && appimage_env.is_none_or(|v| v.trim().is_empty())
}

/// How `update_install` proceeds (SPEC-022 AC-022-41, AC-022-62).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InstallRoute {
    /// `.deb` install: open the download page.
    PackageManaged,
    /// Per-machine `.msi` install: open the download page (the NSIS updater would add a second per-user install).
    MsiManaged,
    /// Normal Tauri updater flow (NSIS, AppImage, macOS app).
    Updater,
}

/// Picks the route from values the caller reads (injected in tests). The MSI install is recognised by the
/// bundle type Tauri's bundler embeds in the binary (SPEC-022 §4.11 design, first choice).
pub(crate) fn install_route(
    os: &str,
    appimage_env: Option<&str>,
    bundle: Option<BundleType>,
) -> InstallRoute {
    if is_package_managed(os, appimage_env) {
        InstallRoute::PackageManaged
    } else if bundle == Some(BundleType::Msi) {
        InstallRoute::MsiManaged
    } else {
        InstallRoute::Updater
    }
}

/// Downloads, verifies (ed25519) and installs the update, then restarts (AC-013-07).
/// The public key comes from the build environment; dev builds have none.
#[tauri::command]
pub async fn update_install(app: AppHandle, checker: Checker<'_>) -> Result<(), UpdateError> {
    store_guard(distribution())?;
    match install_route(
        std::env::consts::OS,
        std::env::var("APPIMAGE").ok().as_deref(),
        tauri::utils::platform::bundle_type(),
    ) {
        InstallRoute::PackageManaged => {
            update_open_download_page(app, checker)?;
            return Err(UpdateError::PackageManaged);
        }
        InstallRoute::MsiManaged => {
            update_open_download_page(app, checker)?;
            return Err(UpdateError::MsiManaged);
        }
        InstallRoute::Updater => {}
    }
    // AC-056-18: the updater public key lives in `tauri.conf.json`.
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .ok_or(UpdateError::NotConfigured)?;
    // AC-056-25: the static `latest.json` of the `manifests` release.
    let endpoint = crate::release_source::manifest_url(crate::release_source::LATEST_JSON);
    let install = |e: &dyn std::fmt::Display| UpdateError::Install {
        message: e.to_string(),
    };
    let url: url::Url = endpoint.parse().map_err(|e: url::ParseError| install(&e))?;
    let policy = package_policy();
    // The manifest endpoint too must be an allow-listed host (not only the package).
    check_download_url(&policy, &endpoint).map_err(|e| {
        tracing::warn!(
            host = e.host.as_deref().unwrap_or(""),
            "update endpoint refused"
        );
        UpdateError::InvalidSource
    })?;
    let ctx = NetContext::global();
    let build = |endpoint: url::Url, proxy: Option<url::Url>| {
        let direct = proxy.is_none();
        let mut b = app
            .updater_builder()
            .pubkey(pubkey.clone())
            .endpoints(vec![endpoint])?
            // Every redirect of the plugin is checked against the same hosts
            // (AC-027-37); with no proxy chosen, no system proxy either.
            .configure_client(client_config(policy.clone(), direct));
        if let Some(p) = proxy {
            b = b.proxy(p);
        }
        b.build()
    };
    // The proxy for the manifest request (the API host).
    let api_proxy = updater_proxy(&ctx, &policy, &endpoint)
        .await
        .map_err(|e| install(&e))?;
    let updater = build(url.clone(), api_proxy.clone()).map_err(|e| install(&e))?;
    let Some(mut update) = updater.check().await.map_err(|e| install(&e))? else {
        return Err(UpdateError::NoUpdate);
    };
    // AC-027-37: the package must come from an allow-listed host.
    if let Err(e) = check_package_url(&policy, update.download_url.as_str(), &update.version) {
        tracing::warn!(
            host = e.host.as_deref().unwrap_or(""),
            "update source refused"
        );
        return Err(UpdateError::InvalidSource);
    }
    // AC-027-65: the package host may need another proxy than the API host.
    let dl_proxy = updater_proxy(&ctx, &policy, update.download_url.as_str())
        .await
        .map_err(|e| install(&e))?;
    if dl_proxy != api_proxy {
        let updater = build(url, dl_proxy).map_err(|e| install(&e))?;
        match updater.check().await.map_err(|e| install(&e))? {
            Some(u) if check_package_url(&policy, u.download_url.as_str(), &u.version).is_ok() => {
                update = u
            }
            _ => return Err(UpdateError::InvalidSource),
        }
    }
    // The installer must be able to replace a running llama-server, and the
    // Windows / macOS restart path skips RunEvent::Exit.
    if let Some(t) = app.try_state::<Arc<crate::pipeline_commands::Translation>>() {
        t.pause();
        t.engine.sidecar().shutdown();
    }
    if let Some(h) = app.try_state::<Arc<crate::translate::explainer::ExplainerHost>>() {
        h.shutdown();
    }
    let mut downloaded = 0u64;
    let app2 = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = app2.emit(EVENT_PROGRESS, Progress { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(|e| install(&e))?;
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_057_13_store_build_refuses_install_check_and_download_page() {
        // `update_install`, `update_check_now` and `update_open_download_page` all start with this guard.
        assert_eq!(
            store_guard(Distribution::Store),
            Err(UpdateError::StoreManaged)
        );
        assert_eq!(store_guard(Distribution::Direct), Ok(()));
        let json = serde_json::to_value(UpdateError::StoreManaged).unwrap();
        assert_eq!(json["code"], "store_managed");
        // The three commands call the guard first (nothing before it can reach the network).
        let src = include_str!("update_commands.rs");
        for name in [
            "pub async fn update_check_now",
            "pub fn update_open_download_page",
            "pub async fn update_install",
        ] {
            let body = &src[src.find(name).unwrap()..];
            let first_call = body.find("store_guard(distribution())?").unwrap();
            let net = ["check_now().await", "opener()", "updater_builder"]
                .iter()
                .filter_map(|n| body.find(n))
                .min()
                .unwrap();
            assert!(first_call < net, "{name}: guard must come first");
        }
    }

    #[test]
    fn ac_022_41_deb_install_is_not_updated_in_place() {
        // Linux without APPIMAGE → .deb: open the download page instead.
        assert!(is_package_managed("linux", None));
        assert!(is_package_managed("linux", Some("")));
        assert!(is_package_managed("linux", Some("  ")));
        // AppImage runtime sets APPIMAGE → normal updater flow.
        assert!(!is_package_managed(
            "linux",
            Some("/opt/u/FlashTransAI.AppImage")
        ));
        // Other platforms never use APPIMAGE.
        assert!(!is_package_managed("macos", None));
        assert!(!is_package_managed("windows", None));
    }

    #[test]
    fn ac_022_62_msi_bundle_is_not_updated_in_place() {
        // MSI bundle (any install folder): the download page is opened, no -setup.exe is fetched.
        assert_eq!(
            install_route("windows", None, Some(BundleType::Msi)),
            InstallRoute::MsiManaged
        );
        // NSIS keeps the normal updater flow.
        assert_eq!(
            install_route("windows", None, Some(BundleType::Nsis)),
            InstallRoute::Updater
        );
        // Unknown bundle type (dev build) → normal flow.
        assert_eq!(install_route("windows", None, None), InstallRoute::Updater);
        // AppImage / macOS app unchanged; a .deb stays package managed.
        assert_eq!(
            install_route("linux", Some("/x.AppImage"), Some(BundleType::AppImage)),
            InstallRoute::Updater
        );
        assert_eq!(
            install_route("macos", None, Some(BundleType::App)),
            InstallRoute::Updater
        );
        assert_eq!(
            install_route("linux", None, Some(BundleType::Deb)),
            InstallRoute::PackageManaged
        );
    }
}
