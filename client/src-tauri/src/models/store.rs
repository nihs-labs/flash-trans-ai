//! `ModelStore`: the facade behind the Tauri commands (SPEC-006).
//!
//! One download runs at a time; others wait in a FIFO queue (AC-006-09).
//! All state lives in a `std::sync::Mutex` that is never held across `.await`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::catalog::{Catalog, HostPolicy, ModelEntry, ModelKind, ModelStatus, Tier};
use super::download::{self, Downloader, Fetch, RetryPolicy};
use super::error::{ModelError, ModelResult};
use super::explainer;
use super::hardware::{self, BlockReason, HwSnapshot, Machine, SlowReason};
use super::state::{self, Layout, ModelState};
use super::system::SystemInfo;
use crate::lang::Lang;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressEvent {
    pub id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: u64,
    /// Index into the file's `urls`; > 0 means a fallback source (SPEC-017 AC-17).
    pub source_index: usize,
}

/// Where state changes and progress go (Tauri events in the app, a recorder in tests).
///
/// Called while the store's internal lock is held: implementations must not
/// call back into the `ModelStore`.
pub trait EventSink: Send + Sync + 'static {
    /// `version` increases with every state change of any model; the UI uses it
    /// to discard stale snapshots (AC-006-29).
    fn state_changed(&self, id: &str, state: &ModelState, version: u64);
    fn progress(&self, event: &ProgressEvent);
    /// The catalog was replaced (SPEC-017 AC-11); the UI reloads the list.
    fn catalog_changed(&self) {}
    /// The active model of a kind changed: chosen by itself (first of its kind,
    /// AC-006-27) or by the user in the Library (`set_active`).
    fn active_changed(&self) {}
}

/// Brings the local catalog up to date with the server before a download
/// (SPEC-017 AC-22). Returns a newer verified catalog, or `None` when the
/// local one is current or the server cannot be reached.
pub trait CatalogSync: Send + Sync + 'static {
    fn sync(&self) -> Pin<Box<dyn Future<Output = Option<Catalog>> + Send + '_>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Recommended,
    Ok,
    /// Allowed, but likely to run slowly (SPEC-026 AC-026-11, 12, 41).
    MayBeSlow,
    InsufficientRam,
}

/// What `models_list` returns (SPEC-026 AC-026-02).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    pub machine: Machine,
    pub models: Vec<ModelView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelView {
    pub id: String,
    pub name: String,
    pub kind: ModelKind,
    pub runtime: String,
    pub languages: Vec<Lang>,
    pub size_bytes: u64,
    pub ram_required_mb: u64,
    pub license: String,
    pub commercial_use: bool,
    pub description: String,
    pub fit: Fit,
    /// Empty = can be downloaded / activated (SPEC-026 §4.7).
    pub blocked_reasons: Vec<BlockReason>,
    /// Why `fit` is `may_be_slow` (also filled for suggested models).
    pub slow_reasons: Vec<SlowReason>,
    /// `false` until a model is measured (SPEC-026 AC-026-14).
    pub evaluated: bool,
    /// The model needs a newer app than this one (AC-026-08).
    pub needs_app_update: bool,
    /// Lifecycle from the catalog (SPEC-017 §4.5).
    pub status: ModelStatus,
    pub replaced_by: Option<String>,
    /// `translate`, `explain` for translation models; empty otherwise (SPEC-045).
    pub capabilities: Vec<String>,
    /// Suggested for this machine's tier to explain in the Dictionary and
    /// allowed to run here (AC-045-49).
    pub explain_recommended: bool,
    pub state: ModelState,
    /// Version of `state` (see [`EventSink::state_changed`]).
    pub state_version: u64,
    pub active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveModels {
    pub ocr: Option<String>,
    pub translate: Option<String>,
    #[serde(default)]
    pub dictionary: Option<String>,
    /// Model that explains in the Dictionary (SPEC-045): `None` = `"auto"`,
    /// `"none"`, or a model id. Older apps ignore the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
}

impl ActiveModels {
    fn slot(&mut self, kind: ModelKind) -> &mut Option<String> {
        match kind {
            ModelKind::Ocr => &mut self.ocr,
            ModelKind::Translate => &mut self.translate,
            ModelKind::Dictionary => &mut self.dictionary,
        }
    }

    pub fn get(&self, kind: ModelKind) -> Option<&str> {
        match kind {
            ModelKind::Ocr => self.ocr.as_deref(),
            ModelKind::Translate => self.translate.as_deref(),
            ModelKind::Dictionary => self.dictionary.as_deref(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StoreConfig {
    /// `<app_data>/models`
    pub root: PathBuf,
    pub retry: RetryPolicy,
    /// Minimum spacing of progress events (AC-006-08: ≤ 5/s).
    pub progress_interval: Duration,
    /// Entries used for installed models that no catalog lists any more and
    /// whose manifest predates SPEC-017 (the built-in catalog in the app).
    pub known_entries: Vec<ModelEntry>,
    /// Hosts the downloader may reach; defaults to the opening catalog's.
    /// The app passes its built-in allow-list so later catalogs work too.
    pub download_hosts: Option<HostPolicy>,
    /// Version of the running app, for `min_app_version` (SPEC-026 AC-026-08).
    pub app_version: String,
}

impl StoreConfig {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            retry: RetryPolicy::default(),
            progress_interval: Duration::from_millis(250),
            known_entries: Vec::new(),
            download_hosts: None,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Pause,
    Cancel,
}

struct Running {
    id: String,
    token: CancellationToken,
    stop: Option<Stop>,
}

struct Shared {
    states: HashMap<String, ModelState>,
    /// Version of the last state change per model, and the global counter.
    versions: HashMap<String, u64>,
    version: u64,
    active: ActiveModels,
    queue: VecDeque<String>,
    running: Option<Running>,
}

struct Inner {
    catalog: RwLock<Arc<Catalog>>,
    syncer: Mutex<Option<Arc<dyn CatalogSync>>>,
    layout: Layout,
    sys: Arc<dyn SystemInfo>,
    events: Arc<dyn EventSink>,
    downloader: Downloader,
    hw: HwSnapshot,
    config: StoreConfig,
    shared: Mutex<Shared>,
    /// Set while an app update is required (SPEC-013 AC-05).
    blocked: std::sync::atomic::AtomicBool,
}

#[derive(Clone)]
pub struct ModelStore {
    inner: Arc<Inner>,
}

impl ModelStore {
    /// Opens the store, deriving every model's state from disk (AC-006-19, AC-006-26).
    pub fn open(
        catalog: Catalog,
        sys: Arc<dyn SystemInfo>,
        events: Arc<dyn EventSink>,
        config: StoreConfig,
    ) -> ModelResult<Self> {
        let layout = Layout::new(&config.root);
        std::fs::create_dir_all(layout.root())?;
        let hosts = config
            .download_hosts
            .clone()
            .unwrap_or_else(|| catalog.hosts.clone());
        let downloader = Downloader::new(hosts, config.retry)?;
        let catalog = reconcile(catalog, None, &layout, &config.known_entries);
        let hw = HwSnapshot {
            ram_mb: sys.total_ram_mb(),
            arch: sys.arch(),
            os: sys.os(),
            physical_cores: sys.physical_cores(),
            cpu_features: sys.cpu_features(),
        };

        let states: HashMap<_, _> = catalog
            .models
            .iter()
            .map(|m| (m.id.clone(), state::scan(&layout, m)))
            .collect();

        let mut active: ActiveModels = std::fs::read(layout.active())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let stored = active.clone();
        // A chosen explainer that is gone or not installed goes back to auto.
        if let Some(id) = active.explain.clone()
            && id != explainer::AUTO
            && id != explainer::NONE
            && !(catalog.get(&id).is_some_and(|m| m.can_explain())
                && states.get(&id) == Some(&ModelState::Installed))
        {
            active.explain = None;
        }
        for kind in [ModelKind::Ocr, ModelKind::Translate, ModelKind::Dictionary] {
            let slot = active.slot(kind);
            let valid = slot.as_deref().is_some_and(|id| {
                catalog.get(id).is_some_and(|m| m.kind == kind)
                    && states.get(id) == Some(&ModelState::Installed)
            });
            if !valid {
                *slot = None;
            }
        }

        let store = Self {
            inner: Arc::new(Inner {
                blocked: std::sync::atomic::AtomicBool::new(false),
                hw,
                catalog: RwLock::new(Arc::new(catalog)),
                syncer: Mutex::new(None),
                layout,
                sys,
                events,
                downloader,
                config,
                shared: Mutex::new(Shared {
                    states,
                    versions: HashMap::new(),
                    version: 0,
                    active: active.clone(),
                    queue: VecDeque::new(),
                    running: None,
                }),
            }),
        };
        if active != stored {
            store.persist_active(&active)?;
        }
        Ok(store)
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        // A poisoned lock only means another thread panicked mid-update; the
        // data is still a valid map, so keep going.
        self.inner
            .shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The catalog in use (replaced by [`ModelStore::apply_catalog`]).
    pub fn catalog(&self) -> Arc<Catalog> {
        self.inner
            .catalog
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Hooks the server sync run before every download (SPEC-017 AC-22).
    pub fn set_catalog_sync(&self, sync: Arc<dyn CatalogSync>) {
        *self.inner.syncer.lock().unwrap_or_else(|p| p.into_inner()) = Some(sync);
    }

    /// Switches to a newer catalog without touching running downloads, files
    /// or the active models (SPEC-017 AC-15, AC-20).
    pub fn apply_catalog(&self, catalog: Catalog) {
        let merged = {
            // Version check and swap under one write lock: a catalog fetched
            // earlier can never replace a newer one (no going backwards).
            let mut slot = self
                .inner
                .catalog
                .write()
                .unwrap_or_else(|p| p.into_inner());
            if catalog.version <= slot.version {
                return;
            }
            let merged = Arc::new(reconcile(
                catalog,
                Some(&slot),
                &self.inner.layout,
                &self.inner.config.known_entries,
            ));
            *slot = merged.clone();
            merged
        };
        {
            let mut g = self.lock();
            for m in &merged.models {
                if !g.states.contains_key(&m.id) {
                    let s = state::scan(&self.inner.layout, m);
                    g.states.insert(m.id.clone(), s);
                }
            }
        }
        self.inner.events.catalog_changed();
    }

    fn entry(&self, id: &str) -> ModelResult<ModelEntry> {
        self.catalog()
            .get(id)
            .cloned()
            .ok_or_else(|| ModelError::NotFound { id: id.to_string() })
    }

    /// Tier of this machine under the policy of the catalog in use.
    fn machine_tier(&self, catalog: &Catalog) -> Tier {
        Tier::for_ram_mb(self.inner.hw.ram_mb, &catalog.policy)
    }

    /// `insufficient_ram` → `recommended` → `may_be_slow` → `ok` (SPEC-026 §4.3).
    fn assess(&self, m: &ModelEntry, catalog: &Catalog) -> (Fit, Vec<SlowReason>) {
        let hw = &self.inner.hw;
        let policy = &catalog.policy;
        let tier = self.machine_tier(catalog);
        let slow = hardware::slow_reasons(m, hw, policy, tier);
        let fit = if hw.ram_mb < m.ram_required_mb.saturating_add(policy.ram_headroom_mb) {
            Fit::InsufficientRam
        } else if m.recommended_tiers().contains(&tier) {
            Fit::Recommended
        } else if !slow.is_empty() {
            Fit::MayBeSlow
        } else {
            Fit::Ok
        };
        (fit, slow)
    }

    /// RAM / CPU / architecture reasons (no disk): what stops a download or
    /// an activation outright.
    fn hardware_blocks(&self, m: &ModelEntry, catalog: &Catalog) -> Vec<BlockReason> {
        hardware::hardware_blocks(m, &self.inner.hw, &catalog.policy)
    }

    /// `true` when the model's `min_app_version` is above the running app.
    fn needs_app_update(&self, m: &ModelEntry) -> bool {
        m.min_app_version.as_deref().is_some_and(|min| {
            flashtrans_protocol::compare_str(min, &self.inner.config.app_version)
                .is_ok_and(|o| o == std::cmp::Ordering::Greater)
        })
    }

    /// Disk space a (re)start of this model's download needs, from the bytes
    /// still missing.
    fn disk_needed_for(&self, m: &ModelEntry, state: &ModelState, catalog: &Catalog) -> u64 {
        let size = m.size_bytes();
        let remaining = match state {
            ModelState::Paused { .. } | ModelState::Failed { .. } => {
                size.saturating_sub(state::downloaded_bytes(&self.inner.layout, m))
            }
            _ => size,
        };
        hardware::disk_needed(remaining, &catalog.policy)
    }

    pub fn tier(&self) -> Tier {
        self.machine_tier(&self.catalog())
    }

    pub fn machine(&self) -> Machine {
        Machine {
            ram_mb: self.inner.hw.ram_mb,
            tier: self.tier(),
            ram_headroom_mb: self.catalog().policy.ram_headroom_mb,
            free_disk_bytes: self.inner.sys.free_disk_bytes(self.inner.layout.root()),
            disk_margin_permille: (self.catalog().policy.disk_margin_ratio * 1000.0).round() as u64,
            disk_margin_mb: self.catalog().policy.disk_margin_mb,
        }
    }

    pub fn listing(&self) -> Listing {
        Listing {
            machine: self.machine(),
            models: self.list(),
        }
    }

    pub fn list(&self) -> Vec<ModelView> {
        let catalog = self.catalog();
        let tier = self.machine_tier(&catalog);
        // Free disk is read once per list (NFR-026-09).
        let free_disk = self.inner.sys.free_disk_bytes(self.inner.layout.root());
        let g = self.lock();
        catalog
            .models
            .iter()
            .filter_map(|m| {
                let state = g
                    .states
                    .get(&m.id)
                    .cloned()
                    .unwrap_or(ModelState::NotInstalled);
                // Retired and nothing on disk: hidden (SPEC-017 AC-19).
                let hidden = m.status == ModelStatus::Retired && state == ModelState::NotInstalled;
                // Needs a newer app and nothing on disk: hidden (AC-026-08).
                let too_new = self.needs_app_update(m) && state == ModelState::NotInstalled;
                (!hidden && !too_new).then_some((m, state))
            })
            .map(|(m, state)| {
                let (fit, slow_reasons) = self.assess(m, &catalog);
                let mut blocked_reasons = self.hardware_blocks(m, &catalog);
                let can_download = matches!(
                    state,
                    ModelState::NotInstalled
                        | ModelState::Broken
                        | ModelState::Paused { .. }
                        | ModelState::Failed { .. }
                );
                if can_download {
                    let needed = self.disk_needed_for(m, &state, &catalog);
                    if free_disk < needed {
                        blocked_reasons.push(BlockReason::Disk {
                            needed_bytes: needed,
                            available_bytes: free_disk,
                        });
                    }
                }
                ModelView {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    kind: m.kind,
                    runtime: m.runtime.clone(),
                    languages: m.languages.clone(),
                    size_bytes: m.size_bytes(),
                    ram_required_mb: m.ram_required_mb,
                    license: m.license.clone(),
                    commercial_use: m.commercial_use,
                    description: m.description.clone(),
                    fit,
                    blocked_reasons,
                    slow_reasons,
                    evaluated: m.evaluated,
                    needs_app_update: self.needs_app_update(m),
                    status: m.status,
                    replaced_by: m.replaced_by.clone(),
                    capabilities: m.capabilities(),
                    explain_recommended: m.explain_recommended_tiers().contains(&tier)
                        && m.status == ModelStatus::Active
                        && !self.needs_app_update(m)
                        && self.hardware_blocks(m, &catalog).is_empty(),
                    state,
                    state_version: g.versions.get(&m.id).copied().unwrap_or(0),
                    active: g.active.get(m.kind) == Some(m.id.as_str()),
                }
            })
            .collect()
    }

    /// An installed model (any kind) and its directory, whether or not it is
    /// the active one (SPEC-045: the explainer is not "active" in the usual sense).
    pub fn installed(&self, id: &str) -> Option<(ModelEntry, PathBuf)> {
        if self.lock().states.get(id) != Some(&ModelState::Installed) {
            return None;
        }
        let entry = self.catalog().get(id)?.clone();
        Some((entry, self.inner.layout.model_dir(id)))
    }

    pub fn state(&self, id: &str) -> Option<ModelState> {
        self.lock().states.get(id).cloned()
    }

    pub fn active(&self) -> ActiveModels {
        self.lock().active.clone()
    }

    /// The active model of `kind` if it is fully installed: its catalog entry
    /// and directory (SPEC-003 / SPEC-004 load models from here).
    pub fn active_installed(&self, kind: ModelKind) -> Option<(ModelEntry, PathBuf)> {
        let g = self.lock();
        let id = g.active.get(kind)?.to_string();
        if g.states.get(&id) != Some(&ModelState::Installed) {
            return None;
        }
        drop(g);
        let entry = self.catalog().get(&id)?.clone();
        Some((entry, self.inner.layout.model_dir(&id)))
    }

    fn set_state(&self, g: &mut Shared, id: &str, state: ModelState) {
        g.version += 1;
        let version = g.version;
        g.versions.insert(id.to_string(), version);
        g.states.insert(id.to_string(), state.clone());
        self.inner.events.state_changed(id, &state, version);
    }

    fn invalid(state: &ModelState) -> ModelError {
        ModelError::InvalidState {
            state: state.name().to_string(),
        }
    }

    /// Queues a download (AC-006-07, AC-006-09). Accepts not-installed, failed,
    /// broken (full re-download) and paused models.
    pub fn download(&self, id: &str) -> ModelResult<()> {
        self.enqueue(id, true)
    }

    /// Continues a paused or failed download from the bytes on disk (AC-006-17).
    pub fn resume(&self, id: &str) -> ModelResult<()> {
        self.enqueue(id, false)
    }

    fn enqueue(&self, id: &str, fresh_allowed: bool) -> ModelResult<()> {
        if self.inner.blocked.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ModelError::UpdateRequired {});
        }
        let entry = self.entry(id)?;
        if entry.status == ModelStatus::Retired {
            return Err(ModelError::Retired { id: id.to_string() });
        }
        // Before any state change or request (SPEC-018 AC-018-23).
        if self.needs_app_update(&entry) {
            return Err(ModelError::AppTooOld { id: id.to_string() });
        }
        // Hardware limits also hold for a call that skips the UI (AC-026-36).
        let catalog = self.catalog();
        let reasons = self.hardware_blocks(&entry, &catalog);
        if !reasons.is_empty() {
            return Err(ModelError::HardwareInsufficient {
                id: id.to_string(),
                reasons,
            });
        }
        let mut g = self.lock();
        let current = g
            .states
            .get(id)
            .cloned()
            .unwrap_or(ModelState::NotInstalled);
        let allowed = match current {
            ModelState::Paused { .. } | ModelState::Failed { .. } => true,
            ModelState::NotInstalled | ModelState::Broken => fresh_allowed,
            _ => false,
        };
        if !allowed {
            return Err(Self::invalid(&current));
        }

        // Fresh downloads need the whole model; resumes only what is missing.
        let needed = self.disk_needed_for(&entry, &current, &catalog);
        let available = self.inner.sys.free_disk_bytes(self.inner.layout.root());
        if available < needed {
            return Err(ModelError::InsufficientDisk { needed, available });
        }

        if current == ModelState::Broken {
            remove_dir(&self.inner.layout, id)?;
        }
        self.set_state(&mut g, id, ModelState::Queued);
        g.queue.push_back(id.to_string());
        drop(g);
        self.pump();
        Ok(())
    }

    /// Pauses the running download, keeping `.part` files (AC-006-16). A queued
    /// model is simply taken out of the queue.
    pub fn pause(&self, id: &str) -> ModelResult<()> {
        let entry = self.entry(id)?;
        let mut g = self.lock();
        if let Some(r) = g.running.as_mut().filter(|r| r.id == id) {
            r.stop = Some(Stop::Pause);
            r.token.cancel();
            return Ok(());
        }
        match g.states.get(id) {
            Some(ModelState::Queued) => {
                g.queue.retain(|q| q != id);
                let s = state::scan(&self.inner.layout, &entry);
                self.set_state(&mut g, id, s);
                Ok(())
            }
            other => Err(Self::invalid(other.unwrap_or(&ModelState::NotInstalled))),
        }
    }

    /// Blocks new downloads (and pauses current ones) while an app update is
    /// required (SPEC-013 AC-05).
    pub fn set_blocked(&self, blocked: bool) {
        self.inner
            .blocked
            .store(blocked, std::sync::atomic::Ordering::SeqCst);
        if blocked {
            self.pause_all();
        }
    }

    /// Pauses the running download and takes every queued model out of the
    /// queue (used while an update is required, SPEC-013 AC-05).
    pub fn pause_all(&self) {
        let ids: Vec<String> = {
            let g = self.lock();
            g.running
                .iter()
                .map(|r| r.id.clone())
                .chain(g.queue.iter().cloned())
                .collect()
        };
        for id in ids {
            let _ = self.pause(&id);
        }
    }

    /// Stops and forgets a download, deleting its temporary files (AC-006-20).
    pub fn cancel(&self, id: &str) -> ModelResult<()> {
        self.entry(id)?;
        let mut g = self.lock();
        if let Some(r) = g.running.as_mut().filter(|r| r.id == id) {
            r.stop = Some(Stop::Cancel);
            r.token.cancel();
            return Ok(());
        }
        match g
            .states
            .get(id)
            .cloned()
            .unwrap_or(ModelState::NotInstalled)
        {
            ModelState::Queued | ModelState::Paused { .. } | ModelState::Failed { .. } => {
                g.queue.retain(|q| q != id);
                remove_dir(&self.inner.layout, id)?;
                self.set_state(&mut g, id, ModelState::NotInstalled);
                Ok(())
            }
            other => Err(Self::invalid(&other)),
        }
    }

    /// Deletes an installed (or broken) model (AC-006-22) and moves the active
    /// selection to another installed model of the same kind (AC-006-24).
    pub fn delete(&self, id: &str) -> ModelResult<()> {
        let entry = self.entry(id)?;
        let mut g = self.lock();
        let current = g
            .states
            .get(id)
            .cloned()
            .unwrap_or(ModelState::NotInstalled);
        if !matches!(current, ModelState::Installed | ModelState::Broken) {
            return Err(Self::invalid(&current));
        }
        remove_dir(&self.inner.layout, id)?;
        self.set_state(&mut g, id, ModelState::NotInstalled);

        // The chosen explainer is gone: back to auto (AC-045-13).
        let explain_reset = g.active.explain.as_deref() == Some(id);
        if explain_reset {
            g.active.explain = None;
        }
        if g.active.get(entry.kind) == Some(id) {
            let fallback = self.fallback(&g, entry.kind);
            *g.active.slot(entry.kind) = fallback;
            let active = g.active.clone();
            drop(g);
            self.persist_active(&active)?;
            // the active model of this kind changed (fallback or none).
            self.inner.events.active_changed();
        } else if explain_reset {
            let active = g.active.clone();
            drop(g);
            self.persist_active(&active)?;
        }
        Ok(())
    }

    /// What the Dictionary's explanations use (`"auto"` when never chosen).
    pub fn explain_choice(&self) -> String {
        self.lock()
            .active
            .explain
            .clone()
            .unwrap_or_else(|| explainer::AUTO.to_string())
    }

    /// Chooses the explanation model: `"auto"`, `"none"` or an installed
    /// model that can explain (AC-045-08).
    pub fn set_explainer(&self, value: &str) -> ModelResult<()> {
        let stored = match value {
            explainer::AUTO => None,
            explainer::NONE => Some(explainer::NONE.to_string()),
            id => {
                let entry = self.entry(id)?;
                if entry.kind != ModelKind::Translate || !entry.can_explain() {
                    return Err(ModelError::NotExplainCapable { id: id.to_string() });
                }
                let reasons = self.hardware_blocks(&entry, &self.catalog());
                if !reasons.is_empty() {
                    return Err(ModelError::HardwareInsufficient {
                        id: id.to_string(),
                        reasons,
                    });
                }
                if self.needs_app_update(&entry) {
                    return Err(ModelError::AppTooOld { id: id.to_string() });
                }
                if self.lock().states.get(id) != Some(&ModelState::Installed) {
                    return Err(ModelError::NotInstalled { id: id.to_string() });
                }
                Some(id.to_string())
            }
        };
        let mut g = self.lock();
        g.active.explain = stored;
        let active = g.active.clone();
        drop(g);
        self.persist_active(&active)
    }

    /// Resolves the explanation model now (SPEC-045 §6.1). `translate_local`
    /// is false when translation runs on an AI server of the user's (the
    /// explainer is local anyway).
    pub fn explain_support(&self, translate_local: bool) -> explainer::ExplainSupport {
        let catalog = self.catalog();
        let g = self.lock();
        let choice = g
            .active
            .explain
            .clone()
            .unwrap_or_else(|| explainer::AUTO.to_string());
        let installed = |id: &str| g.states.get(id) == Some(&ModelState::Installed);
        let translate = g
            .active
            .translate
            .as_deref()
            .filter(|id| installed(id))
            .and_then(|id| catalog.get(id));
        let blocked = |m: &ModelEntry| explainer::Blocked {
            reasons: self.hardware_blocks(m, &catalog),
            app_too_old: self.needs_app_update(m),
        };
        explainer::resolve(&explainer::Inputs {
            catalog: &catalog,
            tier: self.machine_tier(&catalog),
            ram_mb: self.inner.hw.ram_mb,
            translate,
            choice: &choice,
            translate_local,
            installed: &installed,
            blocked: &blocked,
        })
    }

    /// The model to switch to when the active one goes away (AC-006-24):
    /// installed, not blocked by the hardware, best fit first (AC-026-16, 40).
    fn fallback(&self, g: &Shared, kind: ModelKind) -> Option<String> {
        let catalog = self.catalog();
        let rank = |fit: Fit| match fit {
            Fit::Recommended => 0,
            Fit::Ok => 1,
            Fit::MayBeSlow => 2,
            Fit::InsufficientRam => 3,
        };
        catalog
            .models
            .iter()
            .filter(|m| m.kind == kind && g.states.get(&m.id) == Some(&ModelState::Installed))
            .filter(|m| !self.needs_app_update(m) && self.hardware_blocks(m, &catalog).is_empty())
            // Never silently pick a model that "may be slow" (AC-026-16).
            .map(|m| (rank(self.assess(m, &catalog).0), m))
            .filter(|(r, _)| *r <= 1)
            .min_by_key(|(r, _)| *r)
            .map(|(_, m)| m.id.clone())
    }

    /// Chooses the model used for `kind` (AC-006-23, AC-006-25).
    pub fn set_active(&self, kind: ModelKind, id: &str) -> ModelResult<()> {
        let entry = self.entry(id)?;
        if entry.kind != kind {
            return Err(ModelError::KindMismatch {
                id: id.to_string(),
                expected: kind,
            });
        }
        let mut g = self.lock();
        if g.states.get(id) != Some(&ModelState::Installed) {
            return Err(ModelError::NotInstalled { id: id.to_string() });
        }
        if self.needs_app_update(&entry) {
            return Err(ModelError::AppTooOld { id: id.to_string() });
        }
        let reasons = self.hardware_blocks(&entry, &self.catalog());
        if !reasons.is_empty() {
            return Err(ModelError::HardwareInsufficient {
                id: id.to_string(),
                reasons,
            });
        }
        let changed = g.active.get(kind) != Some(id);
        *g.active.slot(kind) = Some(id.to_string());
        let active = g.active.clone();
        drop(g);
        self.persist_active(&active)?;
        // a model chosen in the Library is announced like one chosen by
        // itself, so a frozen translation is translated again (SPEC-039 AC-039-71)
        // and the frame memory follows the new model (SPEC-037).
        if changed {
            self.inner.events.active_changed();
        }
        Ok(())
    }

    fn persist_active(&self, active: &ActiveModels) -> ModelResult<()> {
        let json =
            serde_json::to_vec_pretty(active).map_err(|e| std::io::Error::other(e.to_string()))?;
        state::write_atomic(&self.inner.layout.active(), &json)
    }

    /// Starts the next queued download if nothing is running.
    fn pump(&self) {
        let mut g = self.lock();
        if g.running.is_some() {
            return;
        }
        let Some(id) = g.queue.pop_front() else {
            return;
        };
        let token = CancellationToken::new();
        g.running = Some(Running {
            id: id.clone(),
            token: token.clone(),
            stop: None,
        });
        drop(g);
        let this = self.clone();
        tokio::spawn(async move { this.run(id, token).await });
    }

    async fn run(self, id: String, token: CancellationToken) {
        // Sync with the server first; if it is down, the local catalog is used
        // (SPEC-017 AC-22). The model stays `queued` meanwhile.
        let syncer = self
            .inner
            .syncer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(syncer) = syncer {
            let synced = tokio::select! {
                c = syncer.sync() => c,
                _ = token.cancelled() => None,
            };
            if let Some(catalog) = synced {
                self.apply_catalog(catalog);
            }
        }
        let entry = self.catalog().get(&id).cloned();
        let result = match &entry {
            _ if token.is_cancelled() => Ok(false),
            Some(e) if e.status != ModelStatus::Retired => self.download_files(e, &token).await,
            _ => Err(ModelError::Retired { id: id.clone() }),
        };

        let mut g = self.lock();
        let stop = g.running.take().and_then(|r| r.stop);
        // A cancel always wins, whatever the download ended with (AC-006-28).
        let next = match (stop, result) {
            (Some(Stop::Cancel), _) => match remove_dir(&self.inner.layout, &id) {
                Ok(()) => ModelState::NotInstalled,
                Err(error) => ModelState::Failed { error },
            },
            (_, Ok(true)) => ModelState::Installed,
            (_, Ok(false)) => match &entry {
                Some(entry) => ModelState::Paused {
                    downloaded_bytes: state::downloaded_bytes(&self.inner.layout, entry),
                    total_bytes: entry.size_bytes(),
                },
                None => ModelState::NotInstalled,
            },
            (_, Err(error)) => ModelState::Failed { error },
        };
        // The first installed model of a kind becomes the active one (AC-006-27).
        let kind = entry.as_ref().map(|e| e.kind);
        let usable = entry.as_ref().is_some_and(|e| {
            !self.needs_app_update(e) && self.hardware_blocks(e, &self.catalog()).is_empty()
        });
        let auto_active = usable
            && next == ModelState::Installed
            && kind.is_some_and(|k| g.active.get(k).is_none());
        if auto_active && let Some(kind) = kind {
            *g.active.slot(kind) = Some(id.clone());
        }
        let active = g.active.clone();
        self.set_state(&mut g, &id, next);
        drop(g);
        if auto_active && let Err(e) = self.persist_active(&active) {
            eprintln!("[models] could not save active models: {e}");
        }
        if auto_active {
            self.inner.events.active_changed();
        }
        self.pump();
    }

    /// Downloads, verifies and installs every file. `Ok(false)` = stopped by the user.
    async fn download_files(
        &self,
        entry: &ModelEntry,
        token: &CancellationToken,
    ) -> ModelResult<bool> {
        let layout = &self.inner.layout;
        let id = entry.id.as_str();
        std::fs::create_dir_all(layout.model_dir(id))?;
        state::write_entry(layout, entry)?;

        let mut progress = Progress {
            session_start: Instant::now(),
            start_bytes: state::downloaded_bytes(layout, entry),
            last_emit: None,
            done: 0,
            last_file: false,
        };

        let complete = |file: &super::catalog::ModelFile| {
            std::fs::metadata(layout.file(id, &file.path))
                .ok()
                .map(|m| m.len())
                == Some(file.size)
        };
        // Only the last file still to fetch shows `verifying`; files before it
        // are hashed while the state stays `downloading`, so a pack of many
        // files shows one progress bar, not a flicker per file (SPEC-006 AC-07).
        let last_to_fetch = entry.files.iter().rposition(|f| !complete(f));

        for (index, file) in entry.files.iter().enumerate() {
            let final_path = layout.file(id, &file.path);
            if complete(file) {
                progress.done += file.size;
                continue;
            }
            if let Some(parent) = final_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            progress.last_file = last_to_fetch == Some(index);
            // Sources in order; the `.part` file is shared between them since
            // they serve the same bytes (SPEC-017 AC-16).
            let mut last_error = None;
            let mut installed = false;
            for (source_index, url) in file.urls.iter().enumerate() {
                match self
                    .fetch_from(entry, file, url, source_index, token, &mut progress)
                    .await
                {
                    Ok(Some(true)) => {
                        installed = true;
                        break;
                    }
                    Ok(Some(false)) => return Ok(false),
                    Ok(None) => {
                        last_error = Some(ModelError::ChecksumMismatch {
                            file: file.path.clone(),
                        })
                    }
                    // Local disk problems are not the source's fault.
                    Err(e @ ModelError::Io { .. }) => return Err(e),
                    Err(e) => last_error = Some(e),
                }
                if token.is_cancelled() {
                    return Ok(false);
                }
            }
            if !installed {
                return Err(last_error.unwrap_or_else(|| ModelError::Network {
                    message: format!("no source for {}", file.path),
                }));
            }
            progress.done += file.size;
        }

        if token.is_cancelled() {
            return Ok(false);
        }
        state::write_manifest(layout, entry)?;
        Ok(true)
    }

    /// Downloads one file from one source and installs it.
    /// `Some(true)` installed, `Some(false)` stopped, `None` checksum mismatch.
    async fn fetch_from(
        &self,
        entry: &ModelEntry,
        file: &super::catalog::ModelFile,
        url: &str,
        source_index: usize,
        token: &CancellationToken,
        progress: &mut Progress,
    ) -> ModelResult<Option<bool>> {
        let layout = &self.inner.layout;
        let id = entry.id.as_str();
        let total = entry.size_bytes();
        let part = layout.part(id, &file.path);
        {
            let mut g = self.lock();
            let s = ModelState::Downloading {
                downloaded_bytes: state::downloaded_bytes(layout, entry),
                total_bytes: total,
            };
            self.set_state(&mut g, id, s);
        }

        let interval = self.inner.config.progress_interval;
        let mut on_bytes = |current: u64| {
            let downloaded = progress.done + current;
            {
                let mut g = self.lock();
                g.states.insert(
                    id.to_string(),
                    ModelState::Downloading {
                        downloaded_bytes: downloaded,
                        total_bytes: total,
                    },
                );
            }
            let due = progress.last_emit.is_none_or(|t| t.elapsed() >= interval);
            if due {
                progress.last_emit = Some(Instant::now());
                let secs = progress.session_start.elapsed().as_secs_f64();
                let bytes_per_sec = if secs > 0.0 {
                    (downloaded.saturating_sub(progress.start_bytes) as f64 / secs) as u64
                } else {
                    0
                };
                self.inner.events.progress(&ProgressEvent {
                    id: id.to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    bytes_per_sec,
                    source_index,
                });
            }
        };

        let fetched = self
            .inner
            .downloader
            .fetch_file(url, &part, file.size, token, &mut on_bytes)
            .await?;
        if let Fetch::Cancelled = fetched {
            return Ok(Some(false));
        }

        if progress.last_file {
            let mut g = self.lock();
            self.set_state(&mut g, id, ModelState::Verifying);
        }
        let Some(hash) = download::sha256_file(&part, token).await? else {
            return Ok(Some(false)); // stopped while hashing
        };
        if token.is_cancelled() {
            return Ok(Some(false));
        }
        if hash != file.sha256 {
            std::fs::remove_file(&part).ok();
            return Ok(None);
        }
        std::fs::rename(&part, layout.file(id, &file.path))?;
        Ok(Some(true))
    }
}

/// Progress bookkeeping across the files and sources of one download.
struct Progress {
    session_start: Instant,
    start_bytes: u64,
    last_emit: Option<Instant>,
    /// Bytes of files already verified.
    done: u64,
    /// The file being fetched is the last one still to fetch: only it shows
    /// `verifying` (SPEC-006 AC-07).
    last_file: bool,
}

/// Makes `catalog` safe for what is on disk (SPEC-017 AC-20): installed or
/// partly downloaded models the catalog no longer lists are added back as
/// `retired`, and an installed model whose catalog entry now describes other
/// files keeps the entry it was installed with (also `retired`). The catalog
/// therefore never breaks, deletes or locks an installed model.
fn reconcile(
    mut catalog: Catalog,
    previous: Option<&Catalog>,
    layout: &Layout,
    known: &[ModelEntry],
) -> Catalog {
    // The entry `id`'s data on disk was downloaded with, if we can tell.
    let local_entry = |id: &str, want: Option<&state::Fingerprint>| {
        let matches = |e: &ModelEntry| want.is_none_or(|w| state::fingerprint(e) == *w);
        state::read_manifest_entry(layout, id)
            .filter(|e| matches(e))
            .or_else(|| state::read_entry(layout, id).filter(|e| matches(e)))
            .or_else(|| {
                previous
                    .and_then(|c| c.get(id))
                    .cloned()
                    .filter(|e| matches(e))
            })
            .or_else(|| {
                known
                    .iter()
                    .find(|m| m.id == id)
                    .cloned()
                    .filter(|e| matches(e))
            })
    };
    let retire = |mut e: ModelEntry| {
        e.status = ModelStatus::Retired;
        e.replaced_by = None;
        e
    };

    for m in &mut catalog.models {
        let Some(installed) = state::installed_fingerprint(layout, &m.id) else {
            continue;
        };
        if state::fingerprint(m) != installed
            && let Some(e) = local_entry(&m.id, Some(&installed))
        {
            *m = retire(e);
        }
    }

    let listed: HashSet<String> = catalog.models.iter().map(|m| m.id.clone()).collect();
    let Ok(dirs) = std::fs::read_dir(layout.root()) else {
        return catalog;
    };
    let mut ids: Vec<String> = dirs
        .filter_map(|d| d.ok())
        .filter(|d| d.path().is_dir())
        .filter_map(|d| d.file_name().into_string().ok())
        .filter(|id| flashtrans_protocol::valid_id(id) && !listed.contains(id))
        .collect();
    ids.sort();
    for id in ids {
        let installed = state::installed_fingerprint(layout, &id);
        let Some(entry) = local_entry(&id, installed.as_ref()) else {
            continue;
        };
        if state::scan(layout, &entry) == ModelState::NotInstalled {
            continue;
        }
        catalog.models.push(retire(entry));
    }
    catalog
}

fn remove_dir(layout: &Layout, id: &str) -> ModelResult<()> {
    match std::fs::remove_dir_all(layout.model_dir(id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
