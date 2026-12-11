pub mod app_restart;
pub mod app_shortcuts;
pub mod background;
pub mod commands;
pub mod compute;
pub mod compute_commands;
pub mod content;
pub mod content_commands;
pub mod context_commands;
pub mod copy;
#[cfg(debug_assertions)]
pub mod dev_tools;
pub mod dictionary;
pub mod dictionary_commands;
pub mod distribution;
pub mod error;
pub mod exit_guard;
pub mod explain_commands;
pub mod float_window;
pub mod history;
pub mod history_commands;
pub mod hold;
pub mod i18n;
pub mod lang;
pub mod logging;
pub mod model_commands;
pub mod models;
pub mod net;
pub mod network_commands;
pub mod ocr;
pub mod overlay;
pub mod perf;
pub mod pipeline;
pub mod pipeline_commands;
pub mod power;
pub mod region;
pub mod region_commands;
pub mod release_source;
pub mod report;
pub mod sandbox;
pub mod self_check;
pub mod settings;
pub mod settings_commands;
pub mod sysnotify;
pub mod tcache_commands;
pub mod toast;
pub mod translate;
pub mod tray;
pub mod update;
pub mod update_commands;
pub mod window_titles;

use std::sync::Arc;

/// Command-line flag of the release workflow's start-up check (SPEC-056 AC-056-46).
pub const SELF_CHECK_FLAG: &str = "--self-check";

/// The line `--self-check` prints: `FlashTransAI <version> <arch>`.
pub fn self_check_line() -> String {
    format!(
        "FlashTransAI {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    )
}

/// `--self-check [result-file]` (SPEC-056 AC-056-46): the result is the exit code (0 = started fine,
/// 3 = the result file could not be written), because a GUI-subsystem Windows exe may lose stdout.
/// The line is also printed and, when a path follows the flag, written to that file.
/// Returns `None` when the flag is absent.
pub fn run_self_check(args: &[String]) -> Option<i32> {
    let i = args.iter().position(|a| a == SELF_CHECK_FLAG)?;
    // SPEC-057 AC-057-23: `--self-check sidecar <fixture> <result> [--profile <name>]`.
    if args.get(i + 1).map(String::as_str) == Some(self_check::SIDECAR_ARG) {
        return Some(self_check::run_sidecar_self_check(&args[i + 2..]));
    }
    // SPEC-057 AC-057-24: `--self-check llama-version <result>`.
    if args.get(i + 1).map(String::as_str) == Some(self_check::LLAMA_VERSION_ARG) {
        return Some(self_check::run_llama_version_check(&args[i + 2..]));
    }
    let line = self_check_line();
    println!("{line}");
    let file = args.get(i + 1).filter(|p| !p.starts_with('-'));
    Some(match file {
        // SPEC-057 AC-057-21: the result file also says which distribution this is.
        Some(path)
            if std::fs::write(
                path,
                self_check::result_text(&line, distribution::distribution()),
            )
            .is_err() =>
        {
            3
        }
        _ => 0,
    })
}

/// Before any window exists (SPEC-057 AC-057-17): the Store build cannot install the WebView2 Runtime itself, so when
/// it is missing say so with a system message and return the exit code to quit with.
pub fn startup_preflight() -> Option<i32> {
    let lang = i18n::ui_language_from_os();
    distribution::webview2_preflight(
        distribution::distribution(),
        distribution::webview2_runtime_present,
        || {
            distribution::message_box(
                &i18n::tr(lang, "store.webview2_missing_title", &[]),
                &i18n::tr(
                    lang,
                    "store.webview2_missing",
                    &[("url", distribution::WEBVIEW2_DOWNLOAD_URL)],
                ),
            )
        },
    )
}

use tauri::Manager;

use models::{
    BUILTIN_CATALOG, Catalog, CatalogFetcher, FetcherConfig, ModelStore, NetPolicy, RealSystem,
    StoreConfig, SyncOutcome, dev_catalog_hosts,
};
use region::RegionController;
use settings::{SettingsStore, ShortcutAction};

/// Opens the model store with the newest catalog available locally (cached
/// signed catalog or the built-in one), then keeps it in sync with the server
/// in the background (SPEC-017 AC-11, AC-13, AC-22).
fn open_model_store(app: &tauri::App) -> Result<ModelStore, Box<dyn std::error::Error>> {
    let (builtin, warnings) = Catalog::parse(BUILTIN_CATALOG, NetPolicy::default())?;
    for w in warnings {
        eprintln!("[models] {w}");
    }
    let root = app.path().app_data_dir()?.join("models");
    let update = update::UpdateConfig::from_env(&app.package_info().version.to_string());
    // One call decides the host ceiling, the catalog net policy and the download
    // allow-list: debug builds add the local pack server (SPEC-017 AC-017-31).
    let (hosts, net) = dev_catalog_hosts(&builtin.hosts.allowed(), cfg!(debug_assertions));
    let mut fetcher_config = FetcherConfig::new(
        &update.api_base,
        FetcherConfig::build_time_keys(),
        root.join(models::remote::CACHE_FILE),
        hosts.clone(),
    );
    fetcher_config.net = net;
    let known_entries = builtin.models.clone();
    // Release: the built-in policy as is (exact hosts, path rule). Debug: the dev ceiling (local pack server).
    let download_hosts = if cfg!(debug_assertions) {
        models::catalog::HostPolicy::new(hosts, net)
    } else {
        builtin.hosts.clone()
    };
    let (catalog, warnings) = CatalogFetcher::load_initial(&fetcher_config, builtin);
    for w in warnings {
        eprintln!("[models] {w}");
    }
    let fetcher = Arc::new(CatalogFetcher::new(fetcher_config, catalog.version));

    let events = Arc::new(model_commands::TauriEvents(app.handle().clone()));
    let mut config = StoreConfig::new(root);
    config.known_entries = known_entries;
    config.download_hosts = Some(download_hosts);
    let store = ModelStore::open(catalog, Arc::new(RealSystem), events, config)?;

    if fetcher.enabled() {
        store.set_catalog_sync(fetcher.clone());
        let store = store.clone();
        background::spawn(background::Task::CatalogSync, async move {
            // Wall-clock based: a sleeping laptop does not delay the 24h check.
            let every = std::time::Duration::from_secs(24 * 3600);
            loop {
                if let SyncOutcome::Updated(catalog) = fetcher.sync(true).await {
                    store.apply_catalog(catalog);
                }
                let last = std::time::SystemTime::now();
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                    if last.elapsed().map_or(true, |d| d >= every) {
                        break;
                    }
                }
            }
        });
    }
    Ok(store)
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data = app.path().app_data_dir()?;

    let models = open_model_store(app)?;
    app.manage(models.clone());

    #[cfg(debug_assertions)]
    app.manage(Arc::new(dev_tools::DevSettingsStore::open(
        data.join("dev-settings.json"),
    )));

    let shortcuts = Arc::new(app_shortcuts::TauriShortcuts::new(handle.clone()));
    let settings_store = SettingsStore::open(
        data.join("settings").join("settings.json"),
        commands::cpu_cores(),
        Arc::new(settings_commands::TauriSettingsSink(handle.clone())),
        shortcuts.clone(),
    );
    // SPEC-010 AC-010-09: users of an older version who already translate skip the guide.
    settings_store.migrate_onboarding(
        models
            .active_installed(models::ModelKind::Translate)
            .is_some(),
    );
    // SPEC-027: the saved proxy (password from the OS secret store) goes live
    // before the first request leaves the app.
    let passwords: Arc<dyn net::PasswordStore> = Arc::new(net::KeyringPasswordStore);
    network_commands::apply_saved(
        &net::NetContext::global(),
        &settings_store.get(),
        &*passwords,
    );
    app.manage(network_commands::NetworkState { passwords });
    app.manage(settings_store);

    let host = Arc::new(region::tauri_host::TauriWindowHost::new(handle.clone()));
    // SPEC-001 AC-001-42..51: control bar attached to the region.
    let toolbar = Arc::new(region::toolbar::ToolbarController::new(Arc::new(
        region::tauri_host::TauriToolbarHost(handle.clone()),
    )));
    app.manage(toolbar.clone());
    background::spawn(background::Task::ToolbarController, toolbar.clone().run());
    // SPEC-001 AC-001-75..98: self-drawn tooltip for windows that are
    // never the key window. It shares the bar's 100 ms pointer read.
    let tooltip = region::tooltip::TooltipTracker::new(
        Arc::new(region::tooltip_tauri::TauriTooltipHost(handle.clone())),
        region::tooltip_tauri::DRAWN_TOOLTIP_ENABLED,
        tauri::async_runtime::handle().inner().clone(),
    );
    {
        let bar = toolbar.clone();
        tooltip.set_toolbar_polling(Arc::new(move || bar.is_active()));
    }
    toolbar.set_tooltip(tooltip.clone());
    app.manage(tooltip.clone());
    background::spawn(background::Task::TooltipTracker, tooltip.clone().run());
    // SPEC-038: context button next to the frame + its popup. `popup_overlap`
    // pauses capture when the popup has to sit over the region.
    let popup_overlap = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let context_button = region::context_button::ContextButtonController::new(
        Arc::new(region::context_tauri::TauriContextButtonHost(
            handle.clone(),
        )),
        toolbar.clone(),
        Arc::new(region::context_tauri::TauriContextEvents(handle.clone())),
        popup_overlap.clone(),
        Arc::new(|after, job| {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(after).await;
                job();
            });
        }),
    );
    app.manage(context_button.clone());
    context_button.set_tooltip(tooltip.clone());
    let region = Arc::new(RegionController::open(
        data.join("settings").join("region.json"),
        host.clone(),
        Arc::new(region::FanoutSink(vec![
            Arc::new(region::tauri_host::TauriRegionSink(handle.clone())),
            toolbar.clone(),
            context_button.clone(),
        ])),
    ));
    // The region was loaded before the bar existed: place it for the saved one.
    toolbar.on_region(&region.state(), false);
    context_button.on_region(&region.state());
    app.manage(region.clone());
    // SPEC-009: pinned regions + on-device history.
    let pinned = Arc::new(region::PinnedRegions::open(
        data.join("settings").join("pinned-regions.json"),
        region.clone(),
        Arc::new(history_commands::TauriPinnedSink(handle.clone())),
    ));
    app.manage(pinned.clone());
    app.manage(Arc::new(history::HistoryStore::open(data.join("history"))));
    history_commands::apply_settings(&handle);
    window_titles::install(&handle);
    {
        use tauri::Listener;
        let app = handle.clone();
        handle.listen(settings_commands::EVENT_CHANGED, move |_| {
            history_commands::apply_settings(&app);
        });
    }
    let on_closed = region.clone();
    host.set_on_selector_closed(Arc::new(move || on_closed.cancel()));

    // Power source + battery saver (SPEC-021).
    let power = Arc::new(power::PowerMonitor::new(
        Arc::new(power::OsPowerSource),
        {
            let h = handle.clone();
            Arc::new(move || h.state::<SettingsStore>().get().performance.battery_saver)
        },
        Arc::new(pipeline_commands::TauriPowerSink(handle.clone())),
    ));
    background::spawn(
        background::Task::PowerMonitor,
        power
            .clone()
            .run(power::POLL_EVERY, pipeline::runner::Blocking::Thread),
    );
    {
        use tauri::Listener;
        let p = power.clone();
        handle.listen(settings_commands::EVENT_CHANGED, move |_| p.mode_changed());
    }
    app.manage(power.clone());

    // Translation pipeline (SPEC-002..005).
    let settings_dir = data.join("settings");
    let ocr = Arc::new(ocr::OcrService::new(
        Arc::new(pipeline_commands::ModelsOcrSource(models.clone())),
        // OCR shares the CPU with llama-server: half the physical cores.
        (commands::physical_cores() / 2).max(1),
    ));
    // Never fall back to a `llama-server` on PATH: only the pinned bundled build.
    let llama_bin = translate::llama::locate_binary();
    let translator_runtime = llama_bin.is_some();
    let explain_bin = llama_bin.clone().unwrap_or_default();
    // SPEC-044: one device detection for both llama-server processes; the
    // probe runs in its own scratch dir, never at app start (AC-044-04).
    let probe_dir = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| data.clone())
        .join("sidecar-probe-tmp");
    // Emptied at start-up like the scratch dir of the sidecars (SPEC-027 §6.2).
    let _ = sandbox::reset_scratch(&probe_dir);
    let compute = Arc::new(
        compute::detect::ComputeService::new(
            Arc::new(translate::llama::OsProcessHost::new()),
            explain_bin.clone(),
            probe_dir,
        )
        .with_data_dir(&data),
    );
    app.manage(compute.clone());
    app.manage(compute_commands::ComputeApplied(std::sync::Mutex::new(
        handle
            .state::<SettingsStore>()
            .get()
            .performance
            .compute_device,
    )));
    {
        use tauri::Listener;
        let h = handle.clone();
        handle.listen(settings_commands::EVENT_CHANGED, move |_| {
            compute_commands::on_settings_changed(&h);
        });
    }
    let sidecar = translate::llama::Sidecar::new(
        Arc::new(translate::llama::OsProcessHost::new()),
        llama_bin.unwrap_or_default(),
        data.join("llama-server.pid"),
    )
    .with_compute(compute.clone())
    // SPEC-027: private temp dir (emptied at start-up) and models only from
    // the app's own model folder.
    .with_scratch_dir(
        app.path()
            .app_cache_dir()
            .unwrap_or_else(|_| data.clone())
            .join("sidecar-tmp"),
    )
    .with_models_root(data.join("models"));
    sidecar.cleanup_stale();
    sidecar.set_events(Arc::new(pipeline_commands::TauriModelEvents(
        handle.clone(),
    )));
    let engine = Arc::new(
        translate::engine::Engine::new(
            sidecar,
            Arc::new(pipeline_commands::AppTranslateConfig {
                app: handle.clone(),
                models: models.clone(),
                power: power.clone(),
            }),
            Arc::new(translate::context::ContextStore::open(
                settings_dir.join("translation-context.json"),
            )),
            Arc::new(translate::glossary::GlossaryStore::open(
                settings_dir.join("glossary.json"),
            )),
        )
        // SPEC-037: sealed translations on disk; nothing is created until used.
        .with_vault(translate::disk_cache::TranslationVault::open(&data)),
    );
    // Free the model (and PaddleOCR) after `performance.unload_after_min` idle
    // minutes, shorter under battery saver (SPEC-021 AC-021-16 / 22 / 39).
    let unload_limit: Arc<dyn Fn() -> std::time::Duration + Send + Sync> = {
        let (h, p) = (handle.clone(), power.clone());
        Arc::new(move || {
            power::unload_limit(
                h.state::<SettingsStore>()
                    .get()
                    .performance
                    .unload_after_min,
                p.saver_active(),
            )
        })
    };
    background::spawn(background::Task::TranslateEngineUnloader, {
        let engine = engine.clone();
        let limit = unload_limit.clone();
        async move {
            let _ = engine.spawn_unloader(limit).await;
        }
    });
    {
        let (ocr, limit) = (ocr.clone(), unload_limit);
        background::spawn(background::Task::OcrIdleUnloader, async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                ocr.unload_if_idle(limit());
            }
        });
    }
    let pipeline_blocked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let permission: Arc<dyn pipeline::permission::Permission> =
        Arc::new(pipeline::permission::OsPermission);
    let float = float_window::FloatController::new(
        handle.clone(),
        region.clone(),
        host.clone(),
        settings_dir.join("float.json"),
    );
    {
        use tauri::Listener;
        let f = float.clone();
        handle.listen(region::tauri_host::EVENT_CHANGED, move |_| f.refresh());
        let (f, app) = (float.clone(), handle.clone());
        handle.listen(settings_commands::EVENT_CHANGED, move |_| {
            if !app.state::<SettingsStore>().get().overlay.float_window {
                f.hide();
            }
        });
    }
    // Overlay mode (SPEC-007, ADR-003).
    let overlay_snapshot = Arc::new(overlay::SnapshotStore::default());
    let overlay = overlay::OverlayController::new(
        Arc::new(overlay::tauri_host::TauriOverlayHost(handle.clone())),
        overlay::current_strategy(),
    );
    app.manage(Arc::new(toast::StopAlerts::new(Arc::new(
        toast::TauriNotifier(handle.clone()),
    ))));
    // Copy latest original / translation (SPEC-005 §3.4): the pipeline feeds
    // `latest`, shortcuts and tray items read it through `CopyService`.
    let latest = copy::LatestResult::new();
    app.manage(latest.clone()); // `pipeline_last_result`
    let clipboard: Arc<dyn copy::Clipboard> = Arc::new(copy::TauriClipboard(handle.clone()));
    app.manage(clipboard.clone());
    app.manage(Arc::new(
        copy::CopyService::new(
            latest.clone(),
            clipboard,
            Arc::new(copy::TauriFeedback {
                app: handle.clone(),
                float: float.clone(),
            }),
            Arc::new(toast::TauriNotifier(handle.clone())),
        )
        .with_ocr_only({
            let h = handle.clone();
            Arc::new(move || h.state::<SettingsStore>().get().translate.ocr_only)
        }),
    ));
    let hold_flow = hold::HoldFlow::new(Arc::new(float_window::FloatReader(float.clone())));
    let runner = pipeline::runner::Pipeline::new(pipeline::runner::Deps {
        blocking: pipeline::runner::Blocking::Thread,
        capturer: Arc::new(overlay::OverlayAwareCapturer {
            inner: Arc::new(pipeline::capture::XcapCapturer),
            overlay: overlay.clone(),
            settle: overlay::CAPTURE_SETTLE,
        }),
        reader: Arc::new(pipeline_commands::OcrReader(ocr.clone())),
        translator: Arc::new(pipeline_commands::EngineStep(engine.clone())),
        env: Arc::new(pipeline_commands::AppEnv {
            app: handle.clone(),
            region: region.clone(),
            models: models.clone(),
            blocked: pipeline_blocked.clone(),
            permission: permission.clone(),
            translator_runtime,
            power: power.clone(),
            popup_overlap: popup_overlap.clone(),
            ocr: ocr.clone(),
        }),
        events: Arc::new(pipeline_commands::TauriPipelineEvents {
            app: handle.clone(),
            float: float.clone(),
            overlay: overlay.clone(),
            snapshot: overlay_snapshot.clone(),
            latest: latest.clone(),
            hold: hold_flow.clone(),
        }),
    });
    // Dictionary (SPEC-014): pack from the model store, AI = the same local model.
    {
        let (m, has_runtime) = (models.clone(), translator_runtime);
        // Online updates of the pack (SPEC-015): the dictionary reads the newest
        // verified copy; the model store's pack stays the base of the first delta.
        let installed: Arc<dyn dictionary::PackLocator> =
            Arc::new(dictionary_commands::ModelsPackLocator(models.clone()));
        let packs = Arc::new(content::PackStore::open(
            &data.join("content").join(content::CHANNEL),
        ));
        packs.cleanup();
        let content_service = content::ContentService::new(
            content::ContentConfig::from_build(&app.package_info().version.to_string()),
            content::ContentDeps {
                store: packs.clone(),
                installed: installed.clone(),
                sink: Arc::new(content_commands::TauriContentSink(handle.clone())),
                auto_update: {
                    let h = handle.clone();
                    Arc::new(move || h.state::<SettingsStore>().get().data.auto_update)
                },
                system: Arc::new(models::RealSystem),
            },
        );
        app.manage(content_service.clone());
        background::spawn(background::Task::ContentService, content_service.run());
        // SPEC-045: the explanation model, its second process and the events.
        let second = translate::llama::Sidecar::new(
            Arc::new(translate::llama::OsProcessHost::new()),
            explain_bin,
            data.join("llama-explain.pid"),
        )
        .with_compute(compute.clone())
        .with_scratch_dir(
            app.path()
                .app_cache_dir()
                .unwrap_or_else(|_| data.clone())
                .join("llama-explain"),
        )
        .with_models_root(data.join("models"));
        second.cleanup_stale();
        second.set_events(Arc::new(explain_commands::TauriExplainModelEvents(
            handle.clone(),
        )));
        let support_cache = Arc::new(explain_commands::SupportCache::default());
        let core = translate::explainer::Core::new(
            second,
            Arc::new(explain_commands::AppExplainDeps {
                app: handle.clone(),
                models: m.clone(),
                power: power.clone(),
                runtime: has_runtime,
                cache: support_cache.clone(),
            }),
        );
        engine.set_gate(core.clone());
        let host = Arc::new(translate::explainer::ExplainerHost::new(
            engine.clone(),
            core,
        ));
        app.manage(host.clone());
        let service = Arc::new(explain_commands::ExplainService::new(
            Arc::new(explain_commands::TauriSupportSink(handle.clone())),
            m.clone(),
            has_runtime,
            support_cache,
        ));
        app.manage(service);
        let dict = dictionary::Dictionary::new(
            Arc::new(content::ContentPackLocator {
                inner: installed,
                store: packs,
            }),
            dictionary::user_data::UserData::open(&data.join("dictionary")).unwrap_or_else(|e| {
                eprintln!("[dictionary] {e}");
                dictionary::user_data::UserData::in_memory()
            }),
            host,
            Arc::new(dictionary_commands::TauriExplainSink(handle.clone())),
        );
        app.manage(Arc::new(dict));
    }
    let translation = Arc::new(pipeline_commands::Translation {
        pipeline: runner,
        ocr,
        engine,
        float: float.clone(),
        overlay: overlay.clone(),
        snapshot: overlay_snapshot,
        applied_display: std::sync::Mutex::new(None),
        ocr_switch_from_keys: std::sync::atomic::AtomicBool::new(false),
        applied_source: std::sync::Mutex::new(
            handle.state::<SettingsStore>().get().translate.source,
        ),
        applied_ocr_only: std::sync::atomic::AtomicBool::new(
            handle.state::<SettingsStore>().get().translate.ocr_only,
        ),
        region: region.clone(),
        permission,
        window: host.clone(),
        models: models.clone(),
        power: power.clone(),
        hold: hold_flow,
    });
    app.manage(translation.clone());
    // One save path for the context from every window (SPEC-038 AC-038-61).
    let context_service = Arc::new(translate::context_service::ContextService::new(
        Arc::new(context_commands::AppContextBackend {
            translation: translation.clone(),
            models: translation.models.clone(),
        }),
        Arc::new(region::context_tauri::TauriContextEvents(handle.clone())),
    ));
    {
        use tauri::Listener;
        let svc = context_service.clone();
        handle.listen(model_commands::EVENT_ACTIVE, move |_| svc.announce());
    }
    app.manage(context_service);
    {
        // SPEC-037: a changed setting empties the remembered frames at once.
        use tauri::Listener;
        let t = translation.clone();
        handle.listen(settings_commands::EVENT_CHANGED, move |_| {
            t.pipeline.params_changed()
        });
        // A new active model also changes what a remembered result stands for.
        let t = translation.clone();
        handle.listen(model_commands::EVENT_ACTIVE, move |_| {
            t.pipeline.params_changed()
        });
    }
    {
        // Overlay follows the region (or hides when it is removed) and the display
        // setting (SPEC-007 AC-007-01, AC-007-06).
        use tauri::Listener;
        let (o, r) = (overlay.clone(), region.clone());
        handle.listen(region::tauri_host::EVENT_CHANGED, move |_| {
            let s = r.state();
            let valid = s.status == region::RegionStatus::Valid;
            o.refresh(s.region.as_ref().filter(|_| valid));
        });
        // A frozen translation follows (or ends with) the region (SPEC-039 AC-039-72, 73).
        let (t, app) = (translation.clone(), handle.clone());
        handle.listen(region::tauri_host::EVENT_CHANGED, move |_| {
            let (t, app) = (t.clone(), app.clone());
            tauri::async_runtime::spawn(async move { t.on_region_changed(&app) });
        });
        // A new model while frozen translates the held text again (AC-039-71).
        let t = translation.clone();
        handle.listen(model_commands::EVENT_ACTIVE, move |_| {
            // On the async runtime: the event may come from a sync command on the
            // main thread, where `retranslate` cannot spawn.
            let t = t.clone();
            tauri::async_runtime::spawn(async move { t.pipeline.retranslate_if_held_changed() });
        });
        let (t, app) = (translation.clone(), handle.clone());
        handle.listen(settings_commands::EVENT_CHANGED, move |_| {
            // Off the main thread: `settings_update` is a sync command and creating
            // the overlay window inside it deadlocks WebView2 on Windows.
            let (t, app) = (t.clone(), app.clone());
            tauri::async_runtime::spawn(async move { t.on_settings_changed(&app) });
        });
    }

    let checker = Arc::new(update::UpdateChecker::open(
        update::UpdateConfig::from_env(&app.package_info().version.to_string()),
        data.join("settings").join("update-state.json"),
        Arc::new(update_commands::TauriUpdateSink(handle.clone())),
        Arc::new(update_commands::AppGate {
            region: region.clone(),
            models: models.clone(),
            pipeline_blocked,
            translation: translation.clone(),
        }),
    ));
    app.manage(checker.clone());
    // Check once at startup (in the background), then on the server's interval.
    background::spawn(
        background::Task::UpdateChecker,
        checker.clone().run(|d| async move {
            tokio::time::sleep(d).await;
            true
        }),
    );

    // Background run + tray icon (SPEC-020); also shows / hides the main window.
    tray::tauri_tray::install(
        &handle,
        &data,
        translation.clone(),
        models,
        checker.clone(),
        region.clone(),
    );

    shortcuts.set_dispatch(Arc::new(move |app, action| {
        // Window creation must not run inside the shortcut callback.
        match action {
            ShortcutAction::SelectRegion => {
                let region = region.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = region.start() {
                        eprintln!("[region] {e}");
                    }
                });
            }
            ShortcutAction::ToggleTranslate => {
                let (t, app) = (translation.clone(), app.clone());
                tauri::async_runtime::spawn(async move { t.toggle(&app) });
            }
            ShortcutAction::ToggleOcrOnly => {
                let (t, app) = (translation.clone(), app.clone());
                tauri::async_runtime::spawn(async move { t.toggle_ocr_only(&app) });
            }
            ShortcutAction::HoldTranslation => {
                let (t, app) = (translation.clone(), app.clone());
                tauri::async_runtime::spawn(async move { t.toggle_hold(&app) });
            }
            ShortcutAction::ToggleFrame => {
                let region = region.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = region.toggle_frame() {
                        eprintln!("[region] {e}");
                    }
                });
            }
            ShortcutAction::ClearRegion => {
                let region = region.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = region.clear_if_set() {
                        eprintln!("[region] {e}");
                    }
                });
            }
            ShortcutAction::CopySource | ShortcutAction::CopyTranslation => {
                // Clipboard + feedback off the shortcut callback (AC-008-24).
                if let Some(svc) = copy::service(app) {
                    tauri::async_runtime::spawn(async move {
                        svc.on_shortcut(action);
                    });
                }
            }
            ShortcutAction::EditContext => {
                let app = app.clone();
                // Window creation must not run inside the shortcut callback.
                tauri::async_runtime::spawn(async move {
                    let supported = app
                        .state::<Arc<translate::context_service::ContextService>>()
                        .support()
                        .supported;
                    app.state::<Arc<region::context_button::ContextButtonController>>()
                        .on_shortcut(supported);
                });
            }
            ShortcutAction::SwitchRegion(slot) => {
                let (pins, app) = (pinned.clone(), app.clone());
                tauri::async_runtime::spawn(async move {
                    history_commands::switch_slot(&app, &pins, slot)
                });
            }
        }
    }));
    Ok(())
}

/// Fixes the runtime type of an `invoke_handler` closure for inference.
fn typed_handler<F>(f: F) -> F
where
    F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
{
    f
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::init();
    // Single instance must be registered first (SPEC-020 AC-020-11).
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(bg) = app.try_state::<Arc<tray::Background>>() {
                bg.on_second_instance();
            }
        }));
    }
    let main_handler = typed_handler(tauri::generate_handler![
        commands::app_info,
        commands::app_distribution,
        report::report_sanitize,
        copy::clipboard_write_text,
        region_commands::toolbar_copy_feedback,
        model_commands::models_list,
        model_commands::model_download,
        model_commands::model_pause,
        model_commands::model_resume,
        model_commands::model_cancel,
        model_commands::model_delete,
        model_commands::model_set_active,
        compute_commands::compute_devices,
        compute_commands::compute_redetect,
        compute_commands::compute_retry_gpu,
        explain_commands::explain_support,
        explain_commands::model_set_explainer,
        settings_commands::settings_get,
        settings_commands::settings_update,
        settings_commands::settings_reset,
        settings_commands::settings_diagnostics,
        network_commands::network_proxy_get,
        network_commands::network_proxy_set,
        network_commands::network_test,
        network_commands::sandbox_status,
        network_commands::open_external,
        network_commands::sandbox_grant_loopback,
        region_commands::region_get,
        region_commands::region_select_start,
        region_commands::region_cancel,
        region_commands::region_confirm,
        region_commands::region_confirm_and_start,
        region_commands::region_edit_start,
        region_commands::toolbar_start,
        region_commands::toolbar_attention,
        region_commands::toolbar_dismiss,
        region_commands::tooltip_show,
        region_commands::tooltip_hide,
        region_commands::tooltip_ready,
        region_commands::tooltip_measured,
        region_commands::region_selector_init,
        region_commands::region_clear,
        region_commands::region_frame_visible,
        update_commands::update_status,
        update_commands::update_check_now,
        update_commands::update_dismiss,
        update_commands::update_mark_seen,
        update_commands::update_install,
        update_commands::releases_get,
        update_commands::update_open_download_page,
        update_commands::app_quit,
        app_restart::app_restart,
        tray::tauri_tray::background_status,
        tray::tauri_tray::background_set_launch_at_login,
        settings_commands::settings_suspend_shortcuts,
        pipeline_commands::pipeline_start,
        pipeline_commands::pipeline_pause,
        pipeline_commands::pipeline_hold,
        pipeline_commands::pipeline_resume,
        pipeline_commands::overlay_truncated,
        pipeline_commands::pipeline_state,
        pipeline_commands::pipeline_retranslate,
        pipeline_commands::pipeline_last_result,
        pipeline_commands::translate_ram_warning,
        pipeline_commands::power_status,
        pipeline_commands::ocr_capability_warning,
        pipeline_commands::ocr_open_language_settings,
        pipeline_commands::permission_status,
        pipeline_commands::permission_open_settings,
        pipeline_commands::overlay_capture_support,
        pipeline_commands::overlay_snapshot,
        pipeline_commands::float_show,
        pipeline_commands::float_hide,
        pipeline_commands::context_get,
        pipeline_commands::context_set,
        pipeline_commands::context_presets,
        tcache_commands::tcache_stats,
        tcache_commands::tcache_clear,
        context_commands::context_support,
        context_commands::context_draft_get,
        context_commands::context_popup_open,
        context_commands::context_popup_close,
        context_commands::context_take_focus_request,
        pipeline_commands::glossary_list,
        pipeline_commands::glossary_upsert,
        pipeline_commands::glossary_delete,
        pipeline_commands::glossary_import_csv,
        pipeline_commands::glossary_export_csv,
        content_commands::content_status,
        content_commands::content_check_now,
        dictionary_commands::dict_status,
        dictionary_commands::dict_search,
        dictionary_commands::dict_entry,
        dictionary_commands::dict_kanji,
        dictionary_commands::dict_analyze,
        dictionary_commands::dict_explain,
        dictionary_commands::dict_cancel,
        dictionary_commands::dict_rewrite_support,
        dictionary_commands::dict_rewrite,
        dictionary_commands::dict_rewrite_cancel,
        dictionary_commands::dict_history,
        dictionary_commands::dict_history_add,
        dictionary_commands::dict_history_remove,
        dictionary_commands::dict_history_clear,
        dictionary_commands::dict_star_word,
        dictionary_commands::dict_star_kanji,
        dictionary_commands::dict_stars,
        dictionary_commands::dict_sources,
        dictionary_commands::dict_license,
        history_commands::history_search,
        history_commands::history_delete,
        history_commands::history_clear,
        history_commands::pinned_list,
        history_commands::pinned_add,
        history_commands::pinned_remove,
        history_commands::pinned_select,
    ]);
    // SPEC-043: the developer commands exist only in debug builds (compile-time).
    #[cfg(debug_assertions)]
    let handler = {
        let dev_handler = typed_handler(tauri::generate_handler![
            dev_tools::commands::dev_settings_get,
            dev_tools::commands::dev_settings_set,
        ]);
        move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
            if invoke.message.command().starts_with("dev_settings_") {
                dev_handler(invoke)
            } else {
                main_handler(invoke)
            }
        }
    };
    #[cfg(not(debug_assertions))]
    let handler = main_handler;
    let app = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![tray::AUTOSTART_ARG]),
        ))
        .on_window_event(|window, event| {
            // Closing the main window hides it when running in the background (AC-020-06/07).
            if window.label() == tray::tauri_tray::MAIN_LABEL
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
                && let Some(bg) = window.app_handle().try_state::<Arc<tray::Background>>()
            {
                api.prevent_close();
                bg.on_close_requested();
            }
        })
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(setup)
        .invoke_handler(handler)
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|app, event| match event {
        // Keep running when the last window closes implicitly (SPEC-020).
        tauri::RunEvent::ExitRequested { api, code, .. } => {
            if let Some(bg) = app.try_state::<Arc<tray::Background>>()
                && bg.should_prevent_exit(code)
            {
                api.prevent_exit();
            } else {
                exit_guard::note_exit_requested(code);
            }
        }
        // Dock icon clicked while the window is hidden (macOS).
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            if let Some(bg) = app.try_state::<Arc<tray::Background>>() {
                bg.on_reopen(has_visible_windows);
            }
        }
        // AC-004-04: never leave a llama-server process behind (every way out).
        tauri::RunEvent::Exit => {
            if let Some(bg) = app.try_state::<Arc<tray::Background>>() {
                bg.on_exit();
            }
            // Idempotent; also covers an exit that skipped the tray's shutdown.
            if let Some(h) = app.try_state::<Arc<translate::explainer::ExplainerHost>>() {
                h.shutdown();
            }
            // Windows ends the process here, after the cleanup above.
            exit_guard::finish_exit(app);
        }
        _ => {}
    });
}
