//! Tests of the explanation host (SPEC-045 §4.3, §4.4, §4.7): fake
//! `llama-server` processes behind a host that logs every spawn and kill.

use super::*;
use crate::lang::Lang;
use crate::sandbox::{SandboxPolicy, SandboxStatus};
use crate::translate::context::ContextStore;
use crate::translate::engine::{ChunkSink, ConfigSource, Job};
use crate::translate::glossary::GlossaryStore;
use crate::translate::llama::fake::{Behaviour, FakeHost};
use crate::translate::llama::{ChildProc, ModelEvents, ModelState, ProcessHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

type Log = Arc<Mutex<Vec<String>>>;

/// Wraps a fake host: logs every spawn / kill and counts live processes.
struct LogHost {
    inner: Arc<FakeHost>,
    log: Log,
    live: Arc<AtomicUsize>,
    max_live: Arc<AtomicUsize>,
}

struct LogChild {
    inner: Box<dyn ChildProc>,
    name: String,
    log: Log,
    live: Arc<AtomicUsize>,
    killed: bool,
}

impl ChildProc for LogChild {
    fn pid(&self) -> u32 {
        self.inner.pid()
    }
    fn alive(&mut self) -> bool {
        self.inner.alive()
    }
    fn kill(&mut self) {
        if !self.killed {
            self.killed = true;
            self.live.fetch_sub(1, Ordering::SeqCst);
            lock(&self.log).push(format!("kill:{}", self.name));
        }
        self.inner.kill();
    }
}

impl ProcessHost for LogHost {
    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        policy: &SandboxPolicy,
    ) -> Result<Box<dyn ChildProc>> {
        let inner = self.inner.spawn(program, args, policy)?;
        let name = args
            .iter()
            .position(|a| a == "-m")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| Path::new(p).file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let n = self.live.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_live.fetch_max(n, Ordering::SeqCst);
        lock(&self.log).push(format!("spawn:{name}"));
        Ok(Box::new(LogChild {
            inner,
            name,
            log: self.log.clone(),
            live: self.live.clone(),
            killed: false,
        }))
    }
    fn sandbox_status(&self) -> SandboxStatus {
        self.inner.sandbox_status()
    }
    fn kill_stale(&self, pid: u32, name: &str) {
        self.inner.kill_stale(pid, name);
    }
}

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct NoChunks;
impl ChunkSink for NoChunks {
    fn chunk(&self, _job: u64, _t: &str) {}
}

#[derive(Default)]
struct States(Mutex<Vec<(String, ModelState)>>);
struct Tagged(&'static str, Arc<States>);
impl ModelEvents for Tagged {
    fn state(&self, s: ModelState) {
        lock(&self.1.0).push((self.0.to_string(), s));
    }
}

struct Deps {
    support: Mutex<ExplainSupport>,
    capture: AtomicBool,
    limit: Mutex<Duration>,
    cfg_e: SidecarConfig,
}

impl ExplainDeps for Deps {
    fn support(&self) -> ExplainSupport {
        lock(&self.support).clone()
    }
    fn config_for(&self, _id: &str) -> Result<SidecarConfig> {
        Ok(self.cfg_e.clone())
    }
    fn capture_running(&self) -> bool {
        self.capture.load(Ordering::SeqCst)
    }
    fn unload_limit(&self) -> Duration {
        *lock(&self.limit)
    }
}

struct Rig {
    dir: tempfile::TempDir,
    t_host: Arc<FakeHost>,
    e_host: Arc<FakeHost>,
    log: Log,
    max_live: Arc<AtomicUsize>,
    engine: Arc<Engine>,
    core: Arc<Core>,
    host: ExplainerHost,
    deps: Arc<Deps>,
    states: Arc<States>,
}

fn support(mode: RunMode, model: &str) -> ExplainSupport {
    ExplainSupport {
        available: true,
        model: Some(model.into()),
        mode: Some(mode),
        translate_model: Some("t".into()),
        ..Default::default()
    }
}

fn cfg_for(dir: &Path, id: &str) -> SidecarConfig {
    let path = dir.join(format!("{id}.gguf"));
    std::fs::write(&path, b"gguf").unwrap();
    SidecarConfig {
        model_id: id.into(),
        prompt_family: None,
        model_path: path,
        threads: 2,
        threads_setting: 2,
        ctx_size: 2048,
        compute: crate::compute::ComputeDevice::Cpu,
    }
}

fn rig(mode: RunMode, e_behaviour: Behaviour, limit: Duration) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let dpath = dir.path().canonicalize().unwrap();
    let log: Log = Arc::default();
    let live = Arc::new(AtomicUsize::new(0));
    let max_live = Arc::new(AtomicUsize::new(0));
    let t_host = FakeHost::new(Behaviour::default());
    let e_host = FakeHost::new(e_behaviour);
    let wrap = |inner: &Arc<FakeHost>| {
        Arc::new(LogHost {
            inner: inner.clone(),
            log: log.clone(),
            live: live.clone(),
            max_live: max_live.clone(),
        })
    };
    let states = Arc::new(States::default());
    let t_side = Sidecar::new(
        wrap(&t_host),
        PathBuf::from("llama-server"),
        dpath.join("llama-server.pid"),
    )
    .with_scratch_dir(dpath.join("sidecar-tmp"))
    .with_models_root(dpath.clone())
    .with_health_timeout(Duration::from_secs(5));
    t_side.set_events(Arc::new(Tagged("translate", states.clone())));
    let e_side = Sidecar::new(
        wrap(&e_host),
        PathBuf::from("llama-server"),
        dpath.join("llama-explain.pid"),
    )
    .with_scratch_dir(dpath.join("llama-explain"))
    .with_models_root(dpath.clone())
    .with_health_timeout(Duration::from_secs(5));
    e_side.set_events(Arc::new(Tagged("explain", states.clone())));
    let engine = Arc::new(Engine::new(
        t_side,
        Arc::new(Cfg(cfg_for(&dpath, "t"))),
        Arc::new(ContextStore::open(dpath.join("ctx.json"))),
        Arc::new(GlossaryStore::open(dpath.join("glossary.json"))),
    ));
    let deps = Arc::new(Deps {
        support: Mutex::new(support(mode, "e")),
        capture: AtomicBool::new(false),
        limit: Mutex::new(limit),
        cfg_e: cfg_for(&dpath, "e"),
    });
    let core = Core::new(e_side, deps.clone());
    engine.set_gate(core.clone());
    let host = ExplainerHost::new(engine.clone(), core.clone());
    Rig {
        dir,
        t_host,
        e_host,
        log,
        max_live,
        engine,
        core,
        host,
        deps,
        states,
    }
}

fn payload() -> ChatPayload {
    ChatPayload {
        messages: vec![crate::translate::prompt::Message {
            role: "user",
            content: "hi".into(),
        }],
        chat_template_kwargs: None,
        response_format: None,
        temperature: None,
    }
}

impl Rig {
    async fn explain(&self) -> Result<StreamEnd> {
        let cancel = CancellationToken::new();
        let mut sink = |_: &str| {};
        self.host.stream(payload(), 64, &cancel, &mut sink).await
    }

    async fn translate(&self, text: &str) {
        let job = Job {
            id: 1,
            text: text.into(),
            source: Lang::Ja,
            target: Lang::Vi,
            previous: vec![],
        };
        self.engine
            .translate(&job, &CancellationToken::new(), &NoChunks)
            .await
            .unwrap();
    }

    fn log(&self) -> Vec<String> {
        lock(&self.log).clone()
    }
}

const LONG: Duration = Duration::from_secs(3600);

fn slow(n: usize) -> Behaviour {
    Behaviour {
        pieces: (0..n).map(|i| format!("{i} ")).collect(),
        delay: Duration::from_millis(20),
        ..Default::default()
    }
}

/// A job text that does not fit one context window: the engine splits it.
fn split_text() -> String {
    (0..6)
        .map(|i| format!("{i}{}", "あ".repeat(900)))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn ac_045_21_a_translation_holding_the_model_busy_never_deadlocks_with_a_waiting_explanation()
{
    let r = Arc::new(rig(RunMode::Swap, Behaviour::default(), LONG));
    r.translate("a").await;
    // A translation job is running (T busy) and has not asked for the gate yet.
    let busy = r.engine.sidecar().busy();
    let r2 = r.clone();
    let explaining = tokio::spawn(async move { r2.explain().await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    // The job now needs the translation model again (re-translate while held, split
    // part, restart after a crash): it must not wait behind the explanation.
    tokio::time::timeout(Duration::from_secs(5), r.engine.before_translate())
        .await
        .expect("the gate does not wait for an explanation that waits for the busy model");
    let res = tokio::time::timeout(Duration::from_secs(5), explaining)
        .await
        .expect("the explanation lets go")
        .unwrap();
    assert_eq!(res.unwrap_err(), CoreError::Translate(PREEMPTED.into()));
    drop(busy);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ac_045_21_split_jobs_and_explanations_interleave_without_deadlock_or_two_processes() {
    let r = Arc::new(rig(RunMode::Swap, Behaviour::default(), LONG));
    let work = async {
        for round in 0..6 {
            let (a, b) = (r.clone(), r.clone());
            let text = format!("{}{round}", split_text());
            let job = tokio::spawn(async move { a.translate(&text).await });
            let ask = tokio::spawn(async move { b.explain().await });
            job.await.unwrap();
            let _ = ask.await.unwrap();
            assert!(r.max_live.load(Ordering::SeqCst) <= 1, "round {round}");
        }
    };
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("no deadlock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_045_24_a_translation_does_not_wait_for_the_explainer_to_finish_loading() {
    let loading = Behaviour {
        warmup_polls: 50, // about 5 s before /health answers
        ..Default::default()
    };
    let r = Arc::new(rig(RunMode::Swap, loading, LONG));
    let r2 = r.clone();
    let explaining = tokio::spawn(async move { r2.explain().await });
    while !r.log().contains(&"spawn:e".to_string()) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r.deps.capture.store(true, Ordering::SeqCst);
    let t0 = std::time::Instant::now();
    r.translate("câu").await;
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    assert_eq!(
        explaining.await.unwrap().unwrap_err(),
        CoreError::Translate(PREEMPTED.into())
    );
    assert_eq!(r.log(), ["spawn:e", "kill:e", "spawn:t"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_while_the_explainer_is_loading_leaves_no_process() {
    let loading = Behaviour {
        warmup_polls: 50,
        ..Default::default()
    };
    let r = Arc::new(rig(RunMode::Concurrent, loading, LONG));
    let r2 = r.clone();
    let explaining = tokio::spawn(async move { r2.explain().await });
    while r.e_host.spawn_count() == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r.core.second().unload_now();
    let done = tokio::time::timeout(Duration::from_secs(3), explaining).await;
    assert!(done.is_ok(), "the start stops when asked");
    assert!(!r.core.second().is_alive());
    assert!(!r.dir.path().join("llama-explain.pid").exists());
}

#[tokio::test]
async fn ac_045_25_after_the_explainer_leaves_the_translation_model_warms_up_as_usual() {
    let r = rig(RunMode::Swap, Behaviour::default(), LONG);
    r.explain().await.unwrap();
    r.deps.capture.store(true, Ordering::SeqCst);
    r.engine.warm_up().await;
    assert_eq!(r.log(), ["spawn:e", "kill:e", "spawn:t"]);
    assert!(r.engine.sidecar().is_alive());
    assert_eq!(lock(&r.t_host.bodies).len(), 1, "one warm-up request");
}

#[tokio::test]
async fn ac_045_12_nothing_explains_the_model_is_never_asked_but_the_sentence_still_translates() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    *lock(&r.deps.support) = ExplainSupport {
        reason: Some(crate::models::explainer::Reason::Disabled),
        translate_model: Some("t".into()),
        ..Default::default()
    };
    assert_eq!(r.host.model_id(), None);
    assert_eq!(r.host.translate_model_id().as_deref(), Some("t"));
    assert!(r.explain().await.is_err());
    assert_eq!(r.e_host.spawn_count(), 0);
    let cancel = CancellationToken::new();
    let mut sink = |_: &str| {};
    r.host
        .stream_translate(payload(), 32, &cancel, &mut sink)
        .await
        .unwrap();
    assert_eq!(r.t_host.spawn_count(), 1);
    assert!(lock(&r.e_host.bodies).is_empty());
}

#[tokio::test]
async fn ac_045_54_five_words_and_a_sentence_only_reach_loopback_in_both_modes() {
    for mode in [RunMode::Concurrent, RunMode::Swap] {
        let r = rig(mode, Behaviour::default(), LONG);
        for _ in 0..6 {
            r.explain().await.unwrap();
        }
        assert_eq!(lock(&r.e_host.bodies).len(), 6, "{mode:?}");
        for args in lock(&r.e_host.spawns).iter() {
            let i = args.iter().position(|a| a == "--host").unwrap();
            assert_eq!(args[i + 1], "127.0.0.1");
        }
        let ep = r.core.second().running_config().unwrap();
        assert_eq!(ep.model_id, "e");
    }
}

#[tokio::test]
async fn ac_004_04_leaving_the_app_kills_both_processes() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    r.translate("a").await;
    r.explain().await.unwrap();
    assert!(r.engine.sidecar().is_alive() && r.core.second().is_alive());
    // What the tray, the update installer and `RunEvent::Exit` do.
    r.engine.sidecar().shutdown();
    r.host.shutdown();
    assert!(!r.engine.sidecar().is_alive() && !r.core.second().is_alive());
    assert!(!r.dir.path().join("llama-server.pid").exists());
    assert!(!r.dir.path().join("llama-explain.pid").exists());
    assert_eq!(r.log(), ["spawn:t", "spawn:e", "kill:t", "kill:e"]);
    // Each way out of the app asks the explanation host to stop too.
    for src in [
        include_str!("../tray/tauri_tray.rs"),
        include_str!("../update_commands.rs"),
        include_str!("../lib.rs"),
    ] {
        assert!(src.contains("ExplainerHost") && src.contains(".shutdown()"));
    }
}

#[tokio::test]
async fn ac_045_19_concurrent_spawns_a_second_process_with_its_own_port_key_and_pid_file() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    r.translate("a").await;
    r.explain().await.unwrap();
    assert_eq!(r.log(), ["spawn:t", "spawn:e"]);
    let (t, e) = (
        lock(&r.t_host.spawns)[0].clone(),
        lock(&r.e_host.spawns)[0].clone(),
    );
    let val = |a: &[String], k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
    assert_ne!(val(&t, "--port"), val(&e, "--port"));
    assert_ne!(val(&t, "--api-key"), val(&e, "--api-key"));
    assert!(val(&e, "-m").ends_with("e.gguf"));
    assert!(r.dir.path().join("llama-explain.pid").exists());
    assert!(r.dir.path().join("llama-server.pid").exists());
    assert_eq!(r.max_live.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn ac_045_20_shared_uses_the_translation_process() {
    let r = rig(RunMode::Shared, Behaviour::default(), LONG);
    r.translate("a").await;
    r.explain().await.unwrap();
    r.explain().await.unwrap();
    assert_eq!(r.log(), ["spawn:t"]);
    assert_eq!(r.max_live.load(Ordering::SeqCst), 1);
    assert_eq!(r.e_host.spawn_count(), 0);
}

#[tokio::test]
async fn ac_045_34_shared_has_no_timer_of_its_own() {
    let r = rig(
        RunMode::Shared,
        Behaviour::default(),
        Duration::from_millis(50),
    );
    r.explain().await.unwrap();
    assert_eq!(r.core.release_deadline(), None);
    assert_eq!(r.core.pending_timers(), 0);
}

#[tokio::test]
async fn ac_045_21_swap_never_runs_two_processes_over_200_random_steps() {
    let r = rig(RunMode::Swap, Behaviour::default(), LONG);
    let mut seed: u64 = 0x5eed_2026;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };
    for step in 0..200 {
        match next() % 5 {
            0 => r.deps.capture.store(true, Ordering::SeqCst),
            1 => r.deps.capture.store(false, Ordering::SeqCst),
            2 => r.translate(&format!("câu {step}")).await,
            3 => {
                // Idle expiry of whichever process is up.
                r.core.second().unload_now();
                r.engine.sidecar().unload_now();
            }
            _ => match r.explain().await {
                Ok(_) => {}
                Err(CoreError::Translate(m)) => assert_eq!(m, NEEDS_PAUSE),
                Err(e) => panic!("{e}"),
            },
        }
        assert!(r.max_live.load(Ordering::SeqCst) <= 1, "step {step}");
    }
    // Every spawn follows the kill of the other model.
    let mut alive: Vec<String> = vec![];
    for line in r.log() {
        let (op, name) = line.split_once(':').unwrap();
        match op {
            "spawn" => {
                assert!(alive.is_empty(), "spawn {name} while {alive:?} is up");
                alive.push(name.into());
            }
            _ => alive.retain(|n| n != name),
        }
    }
}

#[tokio::test]
async fn ac_045_22_swap_replaces_the_translation_model_when_the_capture_is_idle() {
    let r = rig(RunMode::Swap, Behaviour::default(), LONG);
    r.translate("a").await;
    r.explain().await.unwrap();
    assert_eq!(r.log(), ["spawn:t", "kill:t", "spawn:e"]);
    let ev = lock(&r.states.0).clone();
    let tail: Vec<(&str, ModelState)> = ev.iter().skip(2).map(|(a, b)| (a.as_str(), *b)).collect();
    assert_eq!(
        tail,
        [
            ("translate", ModelState::Unloaded),
            ("explain", ModelState::Loading),
            ("explain", ModelState::Ready),
        ]
    );
}

#[tokio::test]
async fn ac_045_23_swap_while_capturing_asks_the_user_to_pause() {
    let r = rig(RunMode::Swap, Behaviour::default(), LONG);
    r.translate("a").await;
    r.deps.capture.store(true, Ordering::SeqCst);
    let e = r.explain().await.unwrap_err();
    assert_eq!(e, CoreError::Translate(NEEDS_PAUSE.into()));
    assert_eq!(r.log(), ["spawn:t"], "no kill, no spawn");
    assert!(lock(&r.e_host.bodies).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_045_24_a_translation_stops_the_explanation_and_takes_the_model_back() {
    let r = Arc::new(rig(RunMode::Swap, slow(60), LONG));
    let r2 = r.clone();
    let explaining = tokio::spawn(async move { r2.explain().await });
    // Wait until E is streaming, then the capture starts and a job comes.
    while !r.log().contains(&"spawn:e".to_string()) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    r.deps.capture.store(true, Ordering::SeqCst);
    r.translate("câu mới").await;
    let res = explaining.await.unwrap();
    assert_eq!(res.unwrap_err(), CoreError::Translate(PREEMPTED.into()));
    assert_eq!(r.log(), ["spawn:e", "kill:e", "spawn:t"]);
    assert_eq!(r.max_live.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn ac_045_25_idle_explainer_is_killed_before_the_translation_model_starts() {
    let r = rig(RunMode::Swap, Behaviour::default(), LONG);
    r.explain().await.unwrap();
    r.deps.capture.store(true, Ordering::SeqCst);
    r.translate("a").await;
    assert_eq!(r.log(), ["spawn:e", "kill:e", "spawn:t"]);
}

#[tokio::test]
async fn ac_045_26_both_stale_processes_and_pid_files_are_cleaned_at_start() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    std::fs::write(r.dir.path().join("llama-server.pid"), "111").unwrap();
    std::fs::write(r.dir.path().join("llama-explain.pid"), "222").unwrap();
    r.engine.sidecar().cleanup_stale();
    r.core.second().cleanup_stale();
    assert!(!r.dir.path().join("llama-server.pid").exists());
    assert!(!r.dir.path().join("llama-explain.pid").exists());
    assert_eq!(
        lock(&r.t_host.stale_kills).clone(),
        [(111, "llama-server".to_string())]
    );
    assert_eq!(
        lock(&r.e_host.stale_kills).clone(),
        [(222, "llama-server".to_string())]
    );
}

#[tokio::test]
async fn ac_045_27_the_explainer_runs_under_the_same_sandbox_rules() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    r.translate("a").await;
    r.explain().await.unwrap();
    let (t, e) = (
        lock(&r.t_host.spawns)[0].clone(),
        lock(&r.e_host.spawns)[0].clone(),
    );
    for args in [&t, &e] {
        for f in crate::translate::llama::FORBIDDEN_FLAGS {
            assert!(!args.iter().any(|a| a == f), "{f}");
        }
        let i = args.iter().position(|a| a == "--host").unwrap();
        assert_eq!(args[i + 1], "127.0.0.1");
    }
    let (tp, ep) = (
        lock(&r.t_host.policies)[0].clone(),
        lock(&r.e_host.policies)[0].clone(),
    );
    assert_eq!(tp.program, ep.program);
    assert_eq!(tp.read_paths, ep.read_paths);
    assert_ne!(tp.scratch_dir, ep.scratch_dir, "own temp dir");
    assert!(ep.listen_port.is_some());
    assert_eq!(
        r.core.second().sandbox_status().mechanism,
        r.engine.sidecar().sandbox_status().mechanism
    );
}

#[tokio::test]
async fn ac_045_28_explainer_start_failure_leaves_translation_alone() {
    let r = rig(
        RunMode::Concurrent,
        Behaviour {
            die_on_start: true,
            ..Default::default()
        },
        LONG,
    );
    r.translate("a").await;
    let e = r.explain().await.unwrap_err();
    assert_eq!(e, CoreError::Translate(START_FAILED.into()));
    // T still answers.
    r.translate("b").await;
    assert!(r.engine.sidecar().is_alive());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_045_29_explainer_crash_mid_answer_restarts_once_on_its_own_budget() {
    let r = Arc::new(rig(RunMode::Concurrent, slow(30), LONG));
    let r2 = r.clone();
    let t = tokio::spawn(async move { r2.explain().await });
    while r.e_host.spawn_count() == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    r.e_host.crash();
    t.await.unwrap().unwrap();
    assert_eq!(r.e_host.spawn_count(), 2, "restarted exactly once");
    // The translation model's budget is untouched: it starts fine.
    r.translate("a").await;
    assert_eq!(r.t_host.spawn_count(), 1);
}

#[tokio::test]
async fn ac_045_31_idle_explainer_is_freed_after_the_limit_and_translation_stays() {
    let r = rig(
        RunMode::Concurrent,
        Behaviour::default(),
        Duration::from_millis(200),
    );
    r.translate("a").await;
    r.explain().await.unwrap();
    assert!(r.core.second().is_alive());
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!r.core.second().is_alive());
    assert!(!r.dir.path().join("llama-explain.pid").exists());
    assert!(r.engine.sidecar().is_alive(), "T is not affected");
    let ev = lock(&r.states.0).clone();
    assert_eq!(
        ev.last(),
        Some(&("explain".to_string(), ModelState::Unloaded))
    );
    assert_eq!(r.core.release_deadline(), None);
}

#[tokio::test]
async fn ac_045_32_a_long_answer_is_not_cut_and_the_count_restarts_at_its_end() {
    let r = rig(
        RunMode::Concurrent,
        Behaviour::default(),
        Duration::from_millis(150),
    );
    r.explain().await.unwrap();
    let busy = r.core.second().busy();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(r.core.second().is_alive(), "never killed while answering");
    drop(busy);
    r.core.arm();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(r.core.second().is_alive(), "counts again from the end");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!r.core.second().is_alive());
}

#[tokio::test]
async fn ac_045_33_a_freed_explainer_costs_no_timer_and_each_request_moves_one_deadline() {
    let r = rig(
        RunMode::Concurrent,
        Behaviour::default(),
        Duration::from_millis(150),
    );
    r.explain().await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!r.core.second().is_alive());
    let wakes = r.core.wakeups();
    // 24 hours later: no wake-up, no deadline, no timer.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(24 * 3600)).await;
    assert_eq!(r.core.wakeups(), wakes);
    assert_eq!(r.core.release_deadline(), None);
    assert_eq!(r.core.pending_timers(), 0);
    tokio::time::resume();
    // Three requests: always one deadline, one timer, moved each time.
    let mut seen = vec![];
    for _ in 0..3 {
        r.explain().await.unwrap();
        seen.push(r.core.release_deadline().expect("armed"));
        assert!(r.core.pending_timers() <= 1);
    }
    assert!(seen.windows(2).all(|w| w[0] <= w[1]));
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(r.core.release_deadline(), None);
    assert_eq!(r.core.pending_timers(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_045_53_deleting_a_model_stops_its_answer_and_process_first() {
    let r = Arc::new(rig(RunMode::Concurrent, slow(100), LONG));
    let r2 = r.clone();
    let t = tokio::spawn(async move { r2.explain().await });
    while !r.core.second().is_alive() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(r.host.release_model("e"));
    assert!(!r.core.second().is_alive(), "process gone before the file");
    assert!(!r.dir.path().join("llama-explain.pid").exists());
    assert!(t.await.unwrap().is_err());
}

#[tokio::test]
async fn ac_045_54_only_loopback_requests_leave_the_app() {
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    r.translate("a").await;
    for _ in 0..3 {
        r.explain().await.unwrap();
    }
    for host in [&r.t_host, &r.e_host] {
        for args in lock(&host.spawns).iter() {
            let i = args.iter().position(|a| a == "--host").unwrap();
            assert_eq!(args[i + 1], "127.0.0.1");
        }
    }
    let running = r.core.second().running_config().unwrap();
    assert_eq!(running.model_id, "e");
    assert!(!lock(&r.e_host.bodies).is_empty());
}

/// `Deps` whose model config carries the live device setting.
struct LiveDeps {
    inner: Arc<Deps>,
    setting: Mutex<crate::compute::ComputeDevice>,
}

impl ExplainDeps for LiveDeps {
    fn support(&self) -> ExplainSupport {
        self.inner.support()
    }
    fn config_for(&self, id: &str) -> Result<SidecarConfig> {
        let mut c = self.inner.config_for(id)?;
        c.compute = *lock(&self.setting);
        Ok(c)
    }
    fn capture_running(&self) -> bool {
        self.inner.capture_running()
    }
    fn unload_limit(&self) -> Duration {
        self.inner.unload_limit()
    }
}

#[tokio::test]
async fn ac_044_29_the_explanation_process_follows_a_setting_changed_while_it_was_not_running() {
    use crate::compute::ComputeDevice;
    use crate::compute::detect::ComputeService;
    let r = rig(RunMode::Concurrent, Behaviour::default(), LONG);
    let dpath = r.dir.path().canonicalize().unwrap();
    let e_host = FakeHost::new(Behaviour {
        list_devices_output: Some(
            "Available devices:\n  MTL0: Apple M1 (12124 MiB, 12123 MiB free)\n".into(),
        ),
        ..Behaviour::default()
    });
    let svc = ComputeService::new(
        e_host.clone(),
        PathBuf::from("llama-server"),
        dpath.join("probe"),
    )
    .with_supported(true)
    .with_data_dir(&dpath)
    .with_user_cache_dir(Some(dpath.clone()))
    .with_versions("1", "1");
    let e_side = Sidecar::new(
        e_host.clone(),
        PathBuf::from("llama-server"),
        dpath.join("e2.pid"),
    )
    .with_scratch_dir(dpath.join("e2-tmp"))
    .with_models_root(dpath.clone())
    .with_health_timeout(Duration::from_secs(5))
    .with_compute(Arc::new(svc));
    let deps = Arc::new(LiveDeps {
        inner: r.deps.clone(),
        setting: Mutex::new(ComputeDevice::Gpu),
    });
    let core = Core::new(e_side, deps.clone());
    let host = ExplainerHost::new(r.engine.clone(), core.clone());
    let ngl = |h: &FakeHost| {
        let a = h.spawns.lock().unwrap().last().unwrap().clone();
        a[a.iter().position(|x| x == "-ngl").unwrap() + 1].clone()
    };
    let explain = || async {
        let mut sink = |_: &str| {};
        host.stream(payload(), 64, &CancellationToken::new(), &mut sink)
            .await
            .unwrap();
    };
    explain().await;
    assert_eq!(ngl(&e_host), "999", "E on the GPU");
    // E is freed (idle timer / a swap), then the user picks the CPU.
    core.second().unload_now();
    *lock(&deps.setting) = ComputeDevice::Cpu;
    assert!(
        !host
            .apply_device_change(ComputeDevice::Cpu, Duration::from_secs(1))
            .await
    );
    explain().await;
    assert_eq!(ngl(&e_host), "0", "the next load follows the new setting");
}
