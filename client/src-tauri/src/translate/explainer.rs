//! Runs the Dictionary's explanation model next to the translation model
//! (SPEC-045 §6.2): `shared` (same process), `concurrent` (second
//! `llama-server`) or `swap` (one process, replaced when the other role needs
//! the RAM).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::engine::{Engine, TranslateGate};
use super::llama::{Sidecar, SidecarConfig, StreamEnd, stream_chat};
use super::prompt::ChatPayload;
use crate::compute::ComputeDevice;
use crate::dictionary::explain::{BoxFut, Llm};
use crate::error::{CoreError, Result};
use crate::models::explainer::{ExplainSupport, RunMode};

/// Mode `swap`, a capture loop is running: the user must pause it first.
pub const NEEDS_PAUSE: &str = "explainer_needs_pause";
/// The explanation was stopped because a translation needed the model's RAM.
pub const PREEMPTED: &str = "preempted_by_translation";
/// The explanation model did not start.
pub const START_FAILED: &str = "model_start_failed";

fn err(code: &str) -> CoreError {
    CoreError::Translate(code.to_string())
}

/// What the host needs from the app.
pub trait ExplainDeps: Send + Sync {
    /// The current resolution (SPEC-045 §6.1).
    fn support(&self) -> ExplainSupport;
    /// Process config (model file, threads) of the installed model `id`.
    fn config_for(&self, id: &str) -> Result<SidecarConfig>;
    /// The capture loop is `watching` or has a job (not idle / paused / held).
    fn capture_running(&self) -> bool;
    /// Idle time after which the separate explainer process is freed (AC-045-30).
    fn unload_limit(&self) -> Duration;
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// State shared by the host and the translation gate.
pub struct Core {
    second: Sidecar,
    deps: Arc<dyn ExplainDeps>,
    /// Serialises "kill one process, spawn the other" (AC-045-21).
    slot: tokio::sync::Mutex<()>,
    /// Cancel tokens of the explanations in flight, to stop them when a
    /// translation needs the RAM (AC-045-24).
    runs: Mutex<Vec<(u64, CancellationToken)>>,
    next_run: std::sync::atomic::AtomicU64,
    /// One idle deadline for the whole process, moved by every request
    /// (AC-045-33).
    deadline: Mutex<Option<tokio::time::Instant>>,
    notify: Notify,
    unloader: Mutex<Option<tokio::task::JoinHandle<()>>>,
    wakeups: AtomicUsize,
}

impl Core {
    pub fn new(second: Sidecar, deps: Arc<dyn ExplainDeps>) -> Arc<Self> {
        Arc::new(Self {
            second,
            deps,
            slot: tokio::sync::Mutex::new(()),
            runs: Mutex::new(Vec::new()),
            next_run: std::sync::atomic::AtomicU64::new(0),
            deadline: Mutex::new(None),
            notify: Notify::new(),
            unloader: Mutex::new(None),
            wakeups: AtomicUsize::new(0),
        })
    }

    pub fn second(&self) -> &Sidecar {
        &self.second
    }

    /// When the explainer process will be freed; `None` when it is not
    /// loaded (no timer then, AC-045-33).
    pub fn release_deadline(&self) -> Option<tokio::time::Instant> {
        *lock(&self.deadline)
    }

    /// How many times the idle task woke up (tests: 0 while unloaded).
    pub fn wakeups(&self) -> usize {
        self.wakeups.load(Ordering::SeqCst)
    }

    /// Timers waiting right now (0 or 1).
    pub fn pending_timers(&self) -> usize {
        lock(&self.unloader)
            .as_ref()
            .filter(|h| !h.is_finished())
            .map_or(0, |_| 1)
    }

    /// Cancels the explanations in flight and stops the process.
    fn kill_second(&self) {
        for (_, t) in lock(&self.runs).iter() {
            t.cancel();
        }
        self.second.unload_now();
        *lock(&self.deadline) = None;
        self.notify.notify_one();
    }

    /// (Re)starts the idle countdown: one deadline, one task.
    fn arm(self: &Arc<Self>) {
        let limit = self.deps.unload_limit();
        if limit.is_zero() {
            return;
        }
        let mut task = lock(&self.unloader);
        *lock(&self.deadline) = Some(tokio::time::Instant::now() + limit);
        if task.as_ref().is_some_and(|h| !h.is_finished()) {
            self.notify.notify_one();
            return;
        }
        let weak = Arc::downgrade(self);
        *task = Some(tokio::spawn(async move {
            loop {
                let Some(core) = weak.upgrade() else { return };
                // Lock order as in `arm`: unloader, then deadline. Reading `None`
                // and leaving happen under the same lock, so an `arm` that comes
                // in between either sees this task alive or starts a new one.
                let d = {
                    let mut t = lock(&core.unloader);
                    match *lock(&core.deadline) {
                        Some(d) => d,
                        None => {
                            *t = None;
                            return;
                        }
                    }
                };
                tokio::select! {
                    _ = tokio::time::sleep_until(d) => {}
                    _ = core.notify.notified() => {
                        core.wakeups.fetch_add(1, Ordering::SeqCst);
                        continue;
                    }
                }
                core.wakeups.fetch_add(1, Ordering::SeqCst);
                // Still answering: count again from the end of the request
                // (AC-045-32).
                if core.second.is_busy() {
                    *lock(&core.deadline) =
                        Some(tokio::time::Instant::now() + core.deps.unload_limit());
                    continue;
                }
                let mut t = lock(&core.unloader);
                if lock(&core.deadline).is_some_and(|d| tokio::time::Instant::now() < d) {
                    continue;
                }
                core.second.unload_now();
                *lock(&core.deadline) = None;
                *t = None;
                return;
            }
        }));
    }
}

impl TranslateGate for Core {
    /// A translation is about to use the translation model: when the
    /// explainer cannot live next to it, it goes first (AC-045-24 / 25).
    fn before_translate<'a>(
        &'a self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            if !self.second.is_alive() && lock(&self.runs).is_empty() {
                return;
            }
            let s = self.deps.support();
            if s.available && s.mode == Some(RunMode::Concurrent) {
                return;
            }
            // The translation wins: stop the explanations first, so one that is
            // waiting for the translation model to be idle lets go of the slot.
            for (_, t) in lock(&self.runs).iter() {
                t.cancel();
            }
            let _slot = self.slot.lock().await;
            self.kill_second();
        })
    }
}

/// Registration of one explanation request: removed when dropped.
struct Run<'a> {
    core: &'a Core,
    id: u64,
    token: CancellationToken,
}

impl<'a> Run<'a> {
    fn new(core: &'a Core, parent: &CancellationToken) -> Self {
        let token = parent.child_token();
        let id = core.next_run.fetch_add(1, Ordering::SeqCst);
        lock(&core.runs).push((id, token.clone()));
        Self { core, id, token }
    }
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        lock(&self.core.runs).retain(|(id, _)| *id != self.id);
    }
}

/// The `Llm` the Dictionary talks to.
pub struct ExplainerHost {
    engine: Arc<Engine>,
    core: Arc<Core>,
}

impl ExplainerHost {
    pub fn new(engine: Arc<Engine>, core: Arc<Core>) -> Self {
        Self { engine, core }
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Stops an explanation in flight and the explainer process, so a model
    /// file can be deleted (AC-045-53). Returns whether a process was running.
    pub fn release_model(&self, id: &str) -> bool {
        let loaded = self
            .core
            .second
            .running_config()
            .is_some_and(|c| c.model_id == id);
        if loaded {
            self.core.kill_second();
        }
        loaded
    }

    /// The device setting changed: the separate process follows it as well
    /// (one setting for both processes, SPEC-045 Q10 / SPEC-044). No process
    /// running = nothing to do; the next start reads the new setting.
    pub async fn apply_device_change(&self, setting: ComputeDevice, grace: Duration) -> bool {
        let second = self.core.second();
        second.clear_gpu_fallback();
        // Whatever happens below, the next start uses the new setting.
        let cfg = second
            .running_config()
            .and_then(|r| self.core.deps.config_for(&r.model_id).ok());
        let Some(mut cfg) = cfg else {
            second.set_applied(setting).await;
            return false;
        };
        cfg.compute = setting;
        second.apply_device_change(&cfg, grace).await
    }

    /// Stops the explanation process (app exit, update install, SPEC-045).
    pub fn shutdown(&self) {
        self.core.kill_second();
    }

    /// Streams through the translation process (E = T, or the sentence
    /// translation when nothing explains).
    async fn stream_with_translate_model(
        &self,
        payload: ChatPayload,
        max_tokens: u32,
        cancel: &CancellationToken,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<StreamEnd> {
        let cfg = self.engine.config().sidecar_config()?;
        let sidecar = self.engine.sidecar();
        // A running explanation keeps the model loaded (SPEC-021 AC-021-17).
        let _busy = sidecar.busy();
        let mut retried = false;
        loop {
            self.engine.before_translate().await;
            let ep = sidecar.endpoint(&cfg).await?;
            match stream_chat(
                sidecar.http(),
                &ep,
                &payload,
                max_tokens,
                cancel,
                &mut *on_text,
            )
            .await
            {
                // One restart if the server crashed mid-answer (AC-004-03).
                Err(_) if !retried && !sidecar.is_alive() => retried = true,
                r => return r,
            }
        }
    }

    async fn stream_with_second(
        &self,
        mode: RunMode,
        model: &str,
        payload: ChatPayload,
        max_tokens: u32,
        cancel: &CancellationToken,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<StreamEnd> {
        let core = &self.core;
        if mode == RunMode::Swap && core.deps.capture_running() {
            return Err(err(NEEDS_PAUSE));
        }
        let cfg = core.deps.config_for(model).map_err(|_| err(START_FAILED))?;
        let run = Run::new(core, cancel);
        // `concurrent` needs no exclusion; `swap` takes the slot to kill T before E
        // spawns. The wait for T to be idle happens before the slot is taken, so a
        // translation that holds T busy and asks for the slot is never stuck
        // behind us; it cancels this run first anyway.
        let cancelled = |preempted_err: bool| {
            if preempted_err && !cancel.is_cancelled() {
                Err(err(PREEMPTED))
            } else {
                Ok(StreamEnd::Cancelled)
            }
        };
        let slot = if mode == RunMode::Swap {
            loop {
                while self.engine.sidecar().is_busy() && !run.token.is_cancelled() {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                        _ = run.token.cancelled() => {}
                    }
                }
                if run.token.is_cancelled() {
                    return cancelled(true);
                }
                let g = core.slot.lock().await;
                if run.token.is_cancelled() {
                    return cancelled(true);
                }
                if core.deps.capture_running() {
                    return Err(err(NEEDS_PAUSE));
                }
                if self.engine.sidecar().is_busy() {
                    continue; // T got busy while we waited for the slot
                }
                self.engine.sidecar().unload_now();
                break Some(g);
            }
        } else {
            None
        };
        let busy = core.second.busy();
        // A translation (or the user) can ask for the RAM while E loads: stop
        // waiting at once instead of holding the slot until E is ready.
        let start = tokio::select! {
            r = core.second.endpoint(&cfg) => Some(r),
            _ = run.token.cancelled() => None,
        };
        drop(slot);
        let started = match start {
            Some(Ok(ep)) => Ok((busy, ep)),
            Some(Err(CoreError::SandboxUnavailable(m))) => Err(CoreError::SandboxUnavailable(m)),
            Some(Err(_)) if run.token.is_cancelled() => {
                drop(busy);
                return cancelled(true);
            }
            Some(Err(_)) => Err(err(START_FAILED)),
            None => {
                core.second.unload_now();
                drop(busy);
                return cancelled(true);
            }
        };
        let (busy, mut ep) = started?;
        let mut retried = false;
        let result = loop {
            match stream_chat(
                core.second.http(),
                &ep,
                &payload,
                max_tokens,
                &run.token,
                &mut *on_text,
            )
            .await
            {
                // The process died mid-answer: one restart (AC-045-29); its
                // budget is the explainer's own.
                Err(_) if !retried && !core.second.is_alive() && !run.token.is_cancelled() => {
                    retried = true;
                    match core.second.endpoint(&cfg).await {
                        Ok(e) => ep = e,
                        Err(_) => break Err(err(START_FAILED)),
                    }
                }
                r => break r,
            }
        };
        drop(busy);
        let preempted = run.token.is_cancelled() && !cancel.is_cancelled();
        drop(run);
        core.arm();
        match result {
            Ok(StreamEnd::Cancelled) if preempted => Err(err(PREEMPTED)),
            Err(_) if preempted => Err(err(PREEMPTED)),
            r => r,
        }
    }
}

impl Llm for ExplainerHost {
    fn model_id(&self) -> Option<String> {
        let s = self.core.deps.support();
        s.available.then_some(s.model).flatten()
    }

    fn translate_model_id(&self) -> Option<String> {
        self.core.deps.support().translate_model
    }

    fn explain_reason(&self) -> Option<String> {
        let s = self.core.deps.support();
        if s.available {
            return None;
        }
        let reason = s.reason?;
        serde_json::to_value(reason)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
    }

    fn stream<'a>(
        &'a self,
        payload: ChatPayload,
        max_tokens: u32,
        cancel: &'a CancellationToken,
        on_text: &'a mut (dyn FnMut(&str) + Send),
    ) -> BoxFut<'a, Result<StreamEnd>> {
        Box::pin(async move {
            let s = self.core.deps.support();
            let (Some(model), true) = (s.model, s.available) else {
                return Err(err("no_explainer"));
            };
            match s.mode {
                Some(RunMode::Shared) | None => {
                    self.stream_with_translate_model(payload, max_tokens, cancel, on_text)
                        .await
                }
                Some(mode) => {
                    self.stream_with_second(mode, &model, payload, max_tokens, cancel, on_text)
                        .await
                }
            }
        })
    }

    fn stream_translate<'a>(
        &'a self,
        payload: ChatPayload,
        max_tokens: u32,
        cancel: &'a CancellationToken,
        on_text: &'a mut (dyn FnMut(&str) + Send),
    ) -> BoxFut<'a, Result<StreamEnd>> {
        Box::pin(async move {
            self.stream_with_translate_model(payload, max_tokens, cancel, on_text)
                .await
        })
    }
}

#[cfg(test)]
#[path = "explainer_tests.rs"]
mod tests;
