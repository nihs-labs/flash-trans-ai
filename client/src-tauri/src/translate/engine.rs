//! One translation job end to end (SPEC-004): language pair check, cache,
//! prompt with context + matching glossary, streaming, crash retry, cleanup.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::cache::Lru;
use super::context::ContextStore;
use super::disk_cache::{CacheState, EntryKey, PROMPT_KEY, TranslationVault};
use super::glossary::GlossaryEntry;
use super::glossary::GlossaryStore;
use super::llama::{Sidecar, SidecarConfig, StreamEnd, stream_chat};
use super::postprocess::clean;
use super::prompt::{ChatPayload, Family, PromptInput, build, family_for, uses_context};
use crate::error::Result;
use crate::lang::Lang;

pub const CACHE_SIZE: usize = 2000;
/// AC-004-14: at most 20 chunk events per second.
const CHUNK_INTERVAL: Duration = Duration::from_millis(50);

/// Decides which streamed texts become `chunk` events (AC-004-14, AC-004-19):
/// an empty text (e.g. an unclosed `<think>` after `clean`) or a repeat of the
/// last emitted one is dropped and does not start the 50 ms window; the first
/// real text goes out at once.
struct ChunkGate {
    last_at: Option<tokio::time::Instant>,
    last_text: Option<String>,
}

impl ChunkGate {
    fn new() -> Self {
        Self {
            last_at: None,
            last_text: None,
        }
    }

    /// Cheap pre-check (before `clean`, which is O(n) per token): is the 50 ms
    /// window over?
    fn window_open(&self) -> bool {
        self.last_at.is_none_or(|t| t.elapsed() >= CHUNK_INTERVAL)
    }

    fn admit(&mut self, text: &str) -> bool {
        if text.is_empty() || self.last_text.as_deref() == Some(text) {
            return false;
        }
        if self.last_at.is_some_and(|t| t.elapsed() < CHUNK_INTERVAL) {
            return false;
        }
        self.last_at = Some(tokio::time::Instant::now());
        self.last_text = Some(text.to_string());
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: u64,
    pub text: String,
    /// Source language after detection (SPEC-003).
    pub source: Lang,
    pub target: Lang,
    /// (source, translation) of previous lines, oldest first.
    pub previous: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Done {
    pub job_id: u64,
    pub text: String,
    pub ms: u64,
    pub cached: bool,
    pub suspicious: bool,
    /// e.g. "already Vietnamese" (AC-004-18).
    pub note: Option<String>,
    /// Blocks kept as is because they are already in the target language
    /// (SPEC-036). Empty for a plain translation.
    pub kept: KeptInfo,
}

/// Why a block is not sent to the model (SPEC-036).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepReason {
    /// The block is already in the target language.
    SameAsTarget,
    /// The block has no letters (`12:30`, `100%`).
    NoLetters,
}

/// One part of a result: text and whether it was kept as is (SPEC-036 §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeptSegment {
    pub text: String,
    pub kept: bool,
}

/// Which parts of a result were not sent to the model (SPEC-036 §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeptInfo {
    /// Every block was kept (no model call at all).
    pub all: bool,
    /// Number of blocks kept.
    pub count: u32,
    pub reason: Option<KeepReason>,
    /// The target language: what the kept blocks already are.
    pub lang: Lang,
    /// Result parts in order (a translated part may span several blocks). Empty
    /// when nothing was kept.
    pub segments: Vec<KeptSegment>,
}

impl Default for KeptInfo {
    fn default() -> Self {
        Self {
            all: false,
            count: 0,
            reason: None,
            lang: Lang::Vi,
            segments: Vec::new(),
        }
    }
}

pub trait ChunkSink: Send + Sync {
    fn chunk(&self, job_id: u64, text_so_far: &str);
}

/// Where the engine gets the active model + thread count from.
pub trait ConfigSource: Send + Sync {
    fn sidecar_config(&self) -> Result<SidecarConfig>;

    /// SHA-256 of the model file from the catalog; empty when unknown
    /// (part of the on-disk memory key, SPEC-037).
    fn model_sha256(&self) -> String {
        String::new()
    }

    /// `translate.disk_cache` (SPEC-037), read on every look so a change in
    /// Settings applies at once.
    fn disk_cache_enabled(&self) -> bool {
        true
    }

    /// Cheap identity of the active model: `(id, sha256)`. Read on every
    /// capture tick by the frame memory, so it must not touch the disk.
    fn model_identity(&self) -> Result<(String, String)> {
        Ok((self.sidecar_config()?.model_id, self.model_sha256()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    source: Lang,
    target: Lang,
    model: String,
    model_sha256: String,
    prompt_version: u64,
    context: String,
    glossary_version: u64,
}

pub fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn already_note(target: Lang) -> &'static str {
    match target {
        Lang::Vi => "already Vietnamese",
        Lang::En => "already English",
        Lang::Ja => "already Japanese",
    }
}

/// Called before the translation model is started or used: lets the
/// explanation model make room first when the two cannot share the RAM
/// (SPEC-045 AC-045-24 / 25).
pub trait TranslateGate: Send + Sync {
    fn before_translate<'a>(
        &'a self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>>;
}

pub struct Engine {
    sidecar: Sidecar,
    gate: std::sync::OnceLock<Arc<dyn TranslateGate>>,
    config: Arc<dyn ConfigSource>,
    pub context: Arc<ContextStore>,
    pub glossary: Arc<GlossaryStore>,
    cache: Mutex<Lru<Key, (String, bool)>>,
    /// Tier 2: translations sealed on disk (SPEC-037).
    vault: Option<Arc<TranslationVault>>,
    prompt_version: std::sync::atomic::AtomicU64,
}

impl Engine {
    pub fn new(
        sidecar: Sidecar,
        config: Arc<dyn ConfigSource>,
        context: Arc<ContextStore>,
        glossary: Arc<GlossaryStore>,
    ) -> Self {
        Self {
            sidecar,
            gate: std::sync::OnceLock::new(),
            config,
            context,
            glossary,
            cache: Mutex::new(Lru::new(CACHE_SIZE)),
            vault: None,
            prompt_version: std::sync::atomic::AtomicU64::new(PROMPT_KEY),
        }
    }

    /// Installs the swap gate (once, at start-up).
    pub fn set_gate(&self, gate: Arc<dyn TranslateGate>) {
        let _ = self.gate.set(gate);
    }

    /// Makes room for the translation model when the explainer holds the RAM.
    pub async fn before_translate(&self) {
        if let Some(g) = self.gate.get() {
            g.before_translate().await;
        }
    }

    /// Adds the on-disk translation memory (SPEC-037).
    pub fn with_vault(mut self, vault: Arc<TranslationVault>) -> Self {
        self.vault = Some(vault);
        self
    }

    pub fn vault(&self) -> Option<&Arc<TranslationVault>> {
        self.vault.as_ref()
    }

    #[cfg(test)]
    fn set_prompt_version(&self, v: u64) {
        self.prompt_version
            .store(v, std::sync::atomic::Ordering::SeqCst);
    }

    /// Context sent to the model; empty for families that ignore it.
    fn context_for(&self, fam: Family) -> String {
        if uses_context(fam) {
            self.context.text()
        } else {
            String::new()
        }
    }

    fn entry_key(
        &self,
        text: &str,
        source: Lang,
        target: Lang,
        model_id: &str,
        context: &str,
    ) -> EntryKey {
        EntryKey {
            text: normalize(text),
            source,
            target,
            engine: format!("local:{model_id}"),
            model_sha256: self.config.model_sha256(),
            prompt_version: self
                .prompt_version
                .load(std::sync::atomic::Ordering::SeqCst),
            context: context.to_string(),
            glossary_version: self.glossary.version(),
        }
    }

    /// The disk tier is on: a vault exists and the setting is on.
    fn disk_on(&self) -> Option<&Arc<TranslationVault>> {
        self.vault
            .as_ref()
            .filter(|_| self.config.disk_cache_enabled())
    }

    /// State shown in Settings (`tcache_stats`, SPEC-037 §6.1).
    pub fn disk_state(&self) -> CacheState {
        match &self.vault {
            Some(v) if self.config.disk_cache_enabled() => v.state(),
            _ => CacheState::Off,
        }
    }

    /// "Xoá bộ nhớ dịch": RAM tier and disk tier (SPEC-037 AC-037-57).
    pub fn clear_memory(&self) {
        self.cache().clear();
        if let Some(v) = &self.vault {
            v.clear();
        }
    }

    /// Hash of what a cached frame result depends on besides the frame: model,
    /// glossary and user context (SPEC-037 §6.3).
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        match self.config.model_identity() {
            Ok(id) => id.hash(&mut h),
            Err(_) => "no-model".hash(&mut h),
        }
        self.context.text().hash(&mut h);
        self.glossary.version().hash(&mut h);
        "local".hash(&mut h);
        h.finish()
    }

    pub fn sidecar(&self) -> &Sidecar {
        &self.sidecar
    }

    /// Active model + thread settings (shared with the dictionary, SPEC-014).
    pub fn config(&self) -> &Arc<dyn ConfigSource> {
        &self.config
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Lru<Key, (String, bool)>> {
        self.cache.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Forgets cached translations of `text` (any context) so the line on
    /// screen is translated again after the context changes (AC-004-08).
    pub fn forget(&self, text: &str, target: Lang) {
        let n = normalize(text);
        self.cache().retain(|k| k.text != n);
        // Disk tier (SPEC-037 AC-037-10): ids are HMACs, so delete the ones
        // this text has under the current parameters for each source language.
        let Some(vault) = self.disk_on() else {
            return;
        };
        let Ok(cfg) = self.config.sidecar_config() else {
            return;
        };
        let fam = family_for(&cfg.model_id, cfg.prompt_family.as_deref());
        let context = self.context_for(fam);
        vault.forget(&self.entry_key(text, Lang::Vi, target, &cfg.model_id, &context));
    }

    /// Runs a job. `Ok(None)` = cancelled: no `done` must be emitted (AC-004-15).
    pub async fn translate(
        &self,
        job: &Job,
        cancel: &CancellationToken,
        sink: &dyn ChunkSink,
    ) -> Result<Option<Done>> {
        let t0 = Instant::now();
        let ms = |t0: Instant| t0.elapsed().as_millis() as u64;
        if job.source == job.target {
            return Ok(Some(Done {
                job_id: job.id,
                text: job.text.clone(),
                ms: 0,
                cached: false,
                suspicious: false,
                note: Some(already_note(job.target).into()),
                kept: KeptInfo::default(),
            }));
        }
        let cfg = self.config.sidecar_config()?;
        let fam = family_for(&cfg.model_id, cfg.prompt_family.as_deref());
        // TranslateGemma ignores the context, so it must not split the cache.
        let context = self.context_for(fam);
        let key = Key {
            text: normalize(&job.text),
            source: job.source,
            target: job.target,
            model: cfg.model_id.clone(),
            model_sha256: self.config.model_sha256(),
            prompt_version: self
                .prompt_version
                .load(std::sync::atomic::Ordering::SeqCst),
            context: context.clone(),
            glossary_version: self.glossary.version(),
        };
        if let Some((text, suspicious)) = self.cache().get(&key) {
            return Ok(Some(Done {
                job_id: job.id,
                text,
                ms: ms(t0),
                cached: true,
                suspicious,
                note: None,
                kept: KeptInfo::default(),
            }));
        }
        // Tier 2: sealed translations on disk, at most 20 ms (SPEC-037).
        let disk_key = self.disk_on().map(|v| {
            (
                v,
                self.entry_key(&job.text, job.source, job.target, &cfg.model_id, &context),
            )
        });
        if let Some((vault, ek)) = &disk_key
            && let Some(text) = vault.get(ek).await
        {
            self.cache().put(key, (text.clone(), false));
            return Ok(Some(Done {
                job_id: job.id,
                text,
                ms: ms(t0),
                cached: true,
                suspicious: false,
                note: None,
                kept: KeptInfo::default(),
            }));
        }

        let glossary = self.glossary.matches(&job.text);
        let _busy = self.sidecar.busy();
        let raw = match plan(fam, job, &context, &glossary, cfg.ctx_size as usize) {
            Plan::Single {
                payload,
                max_tokens,
            } => {
                let mut gate = ChunkGate::new();
                let r = self
                    .complete(&cfg, &payload, max_tokens, cancel, |so_far| {
                        if !gate.window_open() {
                            return;
                        }
                        let cur = clean(so_far, &job.text).text;
                        if gate.admit(&cur) {
                            sink.chunk(job.id, &cur);
                        }
                    })
                    .await?;
                match r {
                    Some(t) => t,
                    None => return Ok(None),
                }
            }
            // AC-021-25: too long even without the previous lines — translate
            // line groups one after another and join them.
            Plan::Split(parts) => {
                let mut done: Vec<String> = Vec::with_capacity(parts.len());
                for part in parts {
                    let part_job = Job {
                        text: part,
                        previous: Vec::new(),
                        ..job.clone()
                    };
                    let Plan::Single {
                        payload,
                        max_tokens,
                    } = plan(fam, &part_job, &context, &glossary, usize::MAX)
                    else {
                        unreachable!("an unbounded budget always fits")
                    };
                    let prefix = done.join("\n");
                    let mut gate = ChunkGate::new();
                    let r = self
                        .complete(&cfg, &payload, max_tokens, cancel, |so_far| {
                            if !gate.window_open() {
                                return;
                            }
                            let cur = clean(so_far, &part_job.text).text;
                            if cur.is_empty() {
                                return;
                            }
                            let all = if prefix.is_empty() {
                                cur
                            } else {
                                format!("{prefix}\n{cur}")
                            };
                            if gate.admit(&all) {
                                sink.chunk(job.id, &all);
                            }
                        })
                        .await?;
                    match r {
                        Some(t) => done.push(clean(&t, &part_job.text).text),
                        None => return Ok(None),
                    }
                }
                done.join("\n")
            }
        };
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let c = clean(&raw, &job.text);
        if !c.suspicious {
            self.cache().put(key, (c.text.clone(), false));
            if let Some((vault, ek)) = &disk_key {
                vault.put(ek, &c.text);
            }
        }
        Ok(Some(Done {
            job_id: job.id,
            text: c.text,
            ms: ms(t0),
            cached: false,
            suspicious: c.suspicious,
            note: None,
            kept: KeptInfo::default(),
        }))
    }

    /// One streamed completion; restarts a crashed sidecar (bounded by
    /// AC-004-03). `Ok(None)` = cancelled.
    async fn complete(
        &self,
        cfg: &SidecarConfig,
        payload: &ChatPayload,
        max_tokens: u32,
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str),
    ) -> Result<Option<String>> {
        loop {
            self.before_translate().await;
            let ep = self.sidecar.endpoint(cfg).await?;
            let r = stream_chat(
                self.sidecar.http(),
                &ep,
                payload,
                max_tokens,
                cancel,
                &mut on_text,
            )
            .await;
            match r {
                Ok(StreamEnd::Done(t)) => return Ok(Some(t)),
                Ok(StreamEnd::Cancelled) => return Ok(None),
                // Crash: `endpoint` restarts it (bounded, AC-004-03).
                Err(_) if !self.sidecar.is_alive() => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Starts the sidecar and sends a one-token request with the fixed part of
    /// the prompt so the first real job is as fast as the next ones
    /// (SPEC-021 AC-021-12). Failures are silent: the first job reports them
    /// (AC-021-15).
    pub async fn warm_up(&self) {
        let Ok(cfg) = self.config.sidecar_config() else {
            return;
        };
        let fam = family_for(&cfg.model_id, cfg.prompt_family.as_deref());
        let context = if uses_context(fam) {
            self.context.text()
        } else {
            String::new()
        };
        let _busy = self.sidecar.busy();
        let payload = build(
            fam,
            &PromptInput {
                text: ".",
                source: Lang::En,
                target: Lang::Vi,
                user_context: &context,
                glossary: &[],
                previous: &[],
            },
        );
        let _ = self
            .complete(&cfg, &payload, 1, &CancellationToken::new(), |_| {})
            .await;
    }

    /// Frees the sidecar after `limit()` idle (re-read on every look, so a
    /// Settings or battery change applies at once). Stops when the engine is
    /// dropped.
    pub fn spawn_unloader(
        self: &Arc<Self>,
        limit: Arc<dyn Fn() -> Duration + Send + Sync>,
    ) -> tokio::task::JoinHandle<()> {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let wait = {
                    let Some(e) = weak.upgrade() else { return };
                    e.sidecar.idle_check_in(limit())
                };
                tokio::time::sleep(wait).await;
                let Some(e) = weak.upgrade() else { return };
                e.sidecar.unload_if_idle(limit());
            }
        })
    }
}

/// How a job fits the context window (SPEC-021 AC-021-24 / 25).
#[derive(Debug)]
enum Plan {
    Single {
        payload: ChatPayload,
        max_tokens: u32,
    },
    /// Source split by lines into parts that each fit.
    Split(Vec<String>),
}

/// Conservative token estimate: 1 character ≈ 1 token.
fn estimate(p: &ChatPayload, max_tokens: u32) -> usize {
    p.messages
        .iter()
        .map(|m| m.content.chars().count())
        .sum::<usize>()
        + max_tokens as usize
}

fn max_tokens_for(text: &str) -> u32 {
    (text.chars().count() as u32 * 4 + 64).min(1024)
}

fn build_for(
    fam: Family,
    job: &Job,
    context: &str,
    glossary: &[GlossaryEntry],
    previous: &[(String, String)],
) -> (ChatPayload, u32) {
    let payload = build(
        fam,
        &PromptInput {
            text: &job.text,
            source: job.source,
            target: job.target,
            user_context: context,
            glossary,
            previous,
        },
    );
    (payload, max_tokens_for(&job.text))
}

/// Drops the oldest previous lines until the prompt fits `ctx` tokens; when it
/// still does not, splits the text by lines.
fn plan(fam: Family, job: &Job, context: &str, glossary: &[GlossaryEntry], ctx: usize) -> Plan {
    let mut previous: &[(String, String)] = &job.previous;
    loop {
        let (payload, max_tokens) = build_for(fam, job, context, glossary, previous);
        if estimate(&payload, max_tokens) <= ctx {
            return Plan::Single {
                payload,
                max_tokens,
            };
        }
        if previous.is_empty() {
            break;
        }
        previous = &previous[1..];
    }
    // Overhead of an empty text, then pack lines greedily.
    let empty = Job {
        text: String::new(),
        ..job.clone()
    };
    let (p0, _) = build_for(fam, &empty, context, glossary, &[]);
    let overhead = estimate(&p0, 0);
    // Each source char costs 1 (prompt) + 4 (max_tokens, capped at 1024).
    let budget = ctx.saturating_sub(overhead).max(8);
    let fits = |chars: usize| chars + (chars * 4 + 64).min(1024) <= budget;
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let push_piece = |piece: &str, parts: &mut Vec<String>, cur: &mut String| {
        let joined = if cur.is_empty() {
            0
        } else {
            cur.chars().count() + 1
        };
        if !cur.is_empty() && !fits(joined + piece.chars().count()) {
            parts.push(std::mem::take(cur));
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(piece);
    };
    for line in job.text.lines() {
        if fits(line.chars().count()) {
            push_piece(line, &mut parts, &mut cur);
        } else {
            // A single line longer than the budget: cut at char boundaries.
            let chars: Vec<char> = line.chars().collect();
            let mut size = chars.len();
            while size > 1 && !fits(size) {
                size /= 2;
            }
            for c in chars.chunks(size.max(1)) {
                let piece: String = c.iter().collect();
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
                cur = piece;
            }
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    Plan::Split(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::glossary::GlossaryEntry;
    use crate::translate::llama::fake::{Behaviour, FakeHost};
    use std::path::PathBuf;

    struct Cfg(SidecarConfig);
    impl ConfigSource for Cfg {
        fn sidecar_config(&self) -> Result<SidecarConfig> {
            Ok(self.0.clone())
        }
    }

    #[derive(Default)]
    struct Chunks(Mutex<Vec<String>>);
    impl ChunkSink for Chunks {
        fn chunk(&self, _job: u64, t: &str) {
            self.0.lock().unwrap().push(t.to_string());
        }
    }

    struct Fixture {
        _d: tempfile::TempDir,
        host: Arc<FakeHost>,
        engine: Engine,
    }

    fn fixture(b: Behaviour) -> Fixture {
        let d = tempfile::TempDir::new().unwrap();
        let model = d.path().join("model.gguf");
        std::fs::write(&model, b"gguf").unwrap();
        let host = FakeHost::new(b);
        let sidecar = Sidecar::new(
            host.clone(),
            PathBuf::from("llama-server"),
            d.path().join("pid"),
        );
        let engine = Engine::new(
            sidecar,
            Arc::new(Cfg(SidecarConfig {
                model_id: "qwen3-4b-2507-q4km".into(),
                prompt_family: None,
                model_path: model,
                threads: 2,
                threads_setting: 2,
                ctx_size: 2048,
                compute: crate::compute::ComputeDevice::Cpu,
            })),
            Arc::new(ContextStore::open(d.path().join("ctx.json"))),
            Arc::new(GlossaryStore::open(d.path().join("glossary.json"))),
        );
        Fixture {
            _d: d,
            host,
            engine,
        }
    }

    fn job(text: &str) -> Job {
        Job {
            id: 7,
            text: text.into(),
            source: Lang::Ja,
            target: Lang::Vi,
            previous: vec![],
        }
    }

    async fn run(f: &Fixture, j: &Job) -> Done {
        f.engine
            .translate(j, &CancellationToken::new(), &Chunks::default())
            .await
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn ac_004_17_second_request_is_served_from_cache() {
        let f = fixture(Behaviour::default());
        let first = run(&f, &job("こんにちは")).await;
        assert!(!first.cached);
        let t0 = Instant::now();
        let again = run(&f, &job("  こんにちは ")).await;
        assert!(again.cached && again.text == first.text);
        assert!(t0.elapsed() < Duration::from_millis(5));
        assert_eq!(f.host.spawn_count(), 1);
    }

    #[tokio::test]
    async fn ac_004_08_context_change_misses_cache_and_forget_clears_old() {
        let f = fixture(Behaviour::default());
        run(&f, &job("保存")).await;
        f.engine.context.set("Màn hình quản lý kho").unwrap();
        let d = run(&f, &job("保存")).await;
        assert!(!d.cached, "new context must re-translate");
        let body = f
            .host
            .last_body
            .lock()
            .unwrap()
            .clone()
            .unwrap()
            .to_string();
        assert!(body.contains("Màn hình quản lý kho"));
        f.engine.forget("保存", Lang::Vi);
        assert!(f.engine.cache().is_empty());
    }

    #[tokio::test]
    async fn ac_004_10_glossary_terms_reach_model_and_result() {
        let f = fixture(Behaviour {
            follow_glossary: true,
            ..Default::default()
        });
        for (s, t) in [("保存", "Lưu"), ("在庫", "Tồn kho"), ("削除", "Xoá")] {
            f.engine
                .glossary
                .upsert(GlossaryEntry {
                    id: 0,
                    source: s.into(),
                    target: t.into(),
                    note: String::new(),
                    enabled: true,
                })
                .unwrap();
        }
        let d = run(&f, &job("在庫を保存")).await;
        assert!(
            d.text.contains("Lưu") && d.text.contains("Tồn kho"),
            "{}",
            d.text
        );
        let body = f
            .host
            .last_body
            .lock()
            .unwrap()
            .clone()
            .unwrap()
            .to_string();
        assert_eq!(
            body.matches(" → ").count(),
            2,
            "only matching entries are sent"
        );
        assert!(!body.contains("Xoá"));
    }

    #[tokio::test]
    async fn ac_004_18_same_language_skips_model() {
        let f = fixture(Behaviour::default());
        let mut j = job("Xin chào");
        j.source = Lang::Vi;
        let d = run(&f, &j).await;
        assert_eq!(d.text, "Xin chào");
        assert_eq!(d.note.as_deref(), Some("already Vietnamese"));
        assert_eq!(f.host.spawn_count(), 0);
    }

    #[tokio::test]
    async fn ac_004_14_chunks_are_throttled_and_cleaned() {
        let f = fixture(Behaviour {
            pieces: std::iter::once("Bản dịch: ".to_string())
                .chain((0..40).map(|i| format!("w{i} ")))
                .collect(),
            delay: Duration::from_millis(5),
            ..Default::default()
        });
        let sink = Chunks::default();
        let t0 = Instant::now();
        let d = f
            .engine
            .translate(
                &job("x".repeat(60).as_str()),
                &CancellationToken::new(),
                &sink,
            )
            .await
            .unwrap()
            .unwrap();
        let n = sink.0.lock().unwrap().len();
        let max = (t0.elapsed().as_millis() / 50 + 1) as usize;
        assert!(n >= 1 && n <= max, "{n} chunks in {:?}", t0.elapsed());
        assert!(
            sink.0
                .lock()
                .unwrap()
                .iter()
                .all(|c| !c.starts_with("Bản dịch"))
        );
        assert!(d.text.starts_with("w0"));
    }

    #[tokio::test]
    async fn ac_004_19_empty_and_repeated_chunks_are_not_emitted() {
        let f = fixture(Behaviour {
            pieces: [
                "<think>",
                "suy nghĩ ",
                "tiếp ",
                "</think>",
                "Xin ",
                "chào ",
                "bạn",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            delay: Duration::from_millis(10),
            ..Default::default()
        });
        let sink = Chunks::default();
        let d = f
            .engine
            .translate(&job("こんにちは"), &CancellationToken::new(), &sink)
            .await
            .unwrap()
            .unwrap();
        let got = sink.0.lock().unwrap().clone();
        assert!(!got.is_empty());
        assert!(got.iter().all(|c| !c.is_empty()), "{got:?}");
        assert!(got.windows(2).all(|w| w[0] != w[1]), "{got:?}");
        // The first chunk carries the first real text, not a later one.
        assert!(got[0].starts_with("Xin"), "{got:?}");
        assert_eq!(d.text, "Xin chào bạn");
    }

    #[tokio::test(start_paused = true)]
    async fn ac_004_19_gate_skips_empty_without_starting_window_and_first_text_is_immediate() {
        let mut g = ChunkGate::new();
        // Empty chunks (unclosed <think>) never open the 50 ms window.
        assert!(!g.admit(""));
        assert!(!g.admit(""));
        // First real text goes out at once (0 ms elapsed on the fake clock).
        assert!(g.admit("Xin"));
        // Repeat of the last emitted text: dropped even after the window.
        tokio::time::advance(Duration::from_millis(60)).await;
        assert!(!g.admit("Xin"));
        // Inside the window: dropped; after it: emitted.
        assert!(g.admit("Xin chào"));
        tokio::time::advance(Duration::from_millis(10)).await;
        assert!(!g.admit("Xin chào bạn"));
        tokio::time::advance(Duration::from_millis(41)).await;
        assert!(g.admit("Xin chào bạn"));
    }

    #[tokio::test]
    async fn ac_004_20_done_text_is_clean_of_whole_output_even_if_last_chunk_dropped() {
        let f = fixture(Behaviour {
            pieces: ["Bản dịch: ", "\"Xin ", "chào", " bạn\""]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ..Default::default()
        });
        let sink = Chunks::default();
        let d = f
            .engine
            .translate(&job("こんにちは"), &CancellationToken::new(), &sink)
            .await
            .unwrap()
            .unwrap();
        // No delay: everything lands inside one 50 ms window, so the final
        // chunk is dropped, yet `done.text` is the cleaned full output.
        assert_eq!(d.text, "Xin chào bạn");
        assert!(!d.suspicious);
        let got = sink.0.lock().unwrap().clone();
        assert!(got.len() < 4, "{got:?}");
        assert!(got.iter().all(|c| !c.starts_with("Bản dịch")));
    }

    #[tokio::test]
    async fn ac_007_13_cached_block_emits_no_chunk() {
        let f = fixture(Behaviour::default());
        run(&f, &job("こんにちは")).await;
        let sink = Chunks::default();
        let d = f
            .engine
            .translate(&job("こんにちは"), &CancellationToken::new(), &sink)
            .await
            .unwrap()
            .unwrap();
        assert!(d.cached);
        assert!(sink.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn ac_004_15_cancelled_job_returns_none() {
        let f = fixture(Behaviour {
            pieces: (0..50).map(|i| format!("w{i} ")).collect(),
            delay: Duration::from_millis(20),
            ..Default::default()
        });
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            c2.cancel();
        });
        let r = f
            .engine
            .translate(&job("長い文"), &cancel, &Chunks::default())
            .await
            .unwrap();
        assert_eq!(r, None);
        assert!(f.engine.cache().is_empty());
    }

    #[tokio::test]
    async fn ac_004_03_crash_mid_job_restarts_and_finishes() {
        let f = fixture(Behaviour {
            pieces: (0..10).map(|i| format!("w{i} ")).collect(),
            delay: Duration::from_millis(20),
            ..Default::default()
        });
        let h = f.host.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            h.crash();
        });
        let d = run(&f, &job("文章")).await;
        assert!(d.text.starts_with("w0"));
        assert_eq!(f.host.spawn_count(), 2);
    }

    #[tokio::test]
    async fn ac_004_16_suspicious_output_is_flagged_and_not_cached() {
        let f = fixture(Behaviour {
            pieces: vec!["   ".into()],
            ..Default::default()
        });
        let d = run(&f, &job("保存")).await;
        assert!(d.suspicious);
        assert!(f.engine.cache().is_empty());
    }

    // ------------------------------------------------ SPEC-021

    fn gl_prev(n: usize, len: usize) -> Vec<(String, String)> {
        (0..n)
            .map(|i| {
                (
                    format!("{i}{}", "a".repeat(len)),
                    format!("{i}{}", "b".repeat(len)),
                )
            })
            .collect()
    }

    fn job_with(text: &str, previous: Vec<(String, String)>) -> Job {
        Job {
            previous,
            ..job(text)
        }
    }

    #[test]
    fn ac_021_24_oldest_previous_lines_are_dropped_until_the_prompt_fits() {
        let fam = family_for("qwen3-4b-2507-q4km", None);
        let j = job_with("短い文", gl_prev(3, 200));
        let size = |prev: &[(String, String)]| {
            let (p, m) = build_for(fam, &j, "", &[], prev);
            estimate(&p, m)
        };
        // Room for exactly the newest previous line.
        let ctx = size(&j.previous[2..]);
        assert!(size(&j.previous) > ctx);
        match plan(fam, &j, "", &[], ctx) {
            Plan::Single {
                payload,
                max_tokens,
            } => {
                assert!(estimate(&payload, max_tokens) <= ctx);
                let all = payload
                    .messages
                    .iter()
                    .map(|m| m.content.clone())
                    .collect::<String>();
                assert!(all.contains("2aaaa"), "newest kept");
                assert!(
                    !all.contains("0aaaa") && !all.contains("1aaaa"),
                    "oldest dropped"
                );
            }
            Plan::Split(_) => panic!("must not split when dropping context is enough"),
        }
        // Everything fits: nothing dropped, still one request.
        match plan(fam, &j, "", &[], 4096) {
            Plan::Single { payload, .. } => {
                let all = payload
                    .messages
                    .iter()
                    .map(|m| m.content.clone())
                    .collect::<String>();
                assert!(all.contains("0aaaa") && all.contains("2aaaa"));
            }
            Plan::Split(_) => panic!(),
        }
    }

    #[test]
    fn ac_021_25_too_long_text_is_split_by_lines_into_parts_that_fit() {
        let fam = family_for("qwen3-4b-2507-q4km", None);
        let lines: Vec<String> = (0..30).map(|i| format!("{i}{}", "x".repeat(99))).collect();
        let j = job_with(&lines.join("\n"), gl_prev(2, 50));
        let Plan::Split(parts) = plan(fam, &j, "", &[], 2048) else {
            panic!("3000 chars cannot fit 2048 tokens");
        };
        assert!(parts.len() > 1);
        assert_eq!(parts.join("\n"), j.text, "no line lost or reordered");
        for p in &parts {
            let part = Job {
                text: p.clone(),
                previous: vec![],
                ..j.clone()
            };
            let (payload, m) = build_for(fam, &part, "", &[], &[]);
            assert!(estimate(&payload, m) <= 2048, "part of {} chars", p.len());
        }
        // One huge line is cut instead of looping forever.
        let one = job_with(&"y".repeat(5000), vec![]);
        let Plan::Split(parts) = plan(fam, &one, "", &[], 2048) else {
            panic!()
        };
        assert_eq!(parts.concat(), one.text);
    }

    #[tokio::test]
    async fn ac_021_25_split_job_sends_several_requests_and_reports_one_done() {
        let f = fixture(Behaviour::default());
        let text = (0..30)
            .map(|i| format!("{i}{}", "x".repeat(99)))
            .collect::<Vec<_>>()
            .join("\n");
        let sink = Chunks::default();
        let d = f
            .engine
            .translate(&job(&text), &CancellationToken::new(), &sink)
            .await
            .unwrap()
            .unwrap();
        let requests = f.host.bodies.lock().unwrap().len();
        assert!(requests > 1, "{requests} requests");
        assert_eq!(
            d.text.lines().count(),
            requests,
            "parts joined by \\n: {}",
            d.text
        );
        assert_eq!(f.host.spawn_count(), 1);
    }

    #[tokio::test]
    async fn ac_021_12_warm_up_starts_the_sidecar_once_with_a_one_token_request() {
        let f = fixture(Behaviour::default());
        f.engine.warm_up().await;
        assert_eq!(f.host.spawn_count(), 1);
        {
            let bodies = f.host.bodies.lock().unwrap();
            assert_eq!(bodies.len(), 1);
            assert_eq!(bodies[0]["max_tokens"], 1);
            assert_eq!(bodies[0]["cache_prompt"], true);
        }
        run(&f, &job("こんにちは")).await;
        assert_eq!(
            f.host.spawn_count(),
            1,
            "the first job reuses the warm sidecar"
        );
    }

    #[tokio::test]
    async fn ac_021_15_failed_warm_up_is_silent_and_the_job_reports_the_error() {
        let f = fixture(Behaviour {
            die_on_start: true,
            ..Default::default()
        });
        f.engine.warm_up().await; // returns normally, nothing to report
        let r = f
            .engine
            .translate(&job("保存"), &CancellationToken::new(), &Chunks::default())
            .await;
        assert!(r.is_err(), "the real job surfaces the failure");
    }

    #[tokio::test]
    async fn ac_021_26_consecutive_jobs_share_a_byte_identical_prompt_prefix() {
        let f = fixture(Behaviour::default());
        f.engine.context.set("Màn hình quản lý kho").unwrap();
        run(&f, &job("在庫を保存")).await;
        run(&f, &job("削除する")).await;
        let bodies = f.host.bodies.lock().unwrap().clone();
        assert_eq!(bodies.len(), 2);
        assert!(bodies.iter().all(|b| b["cache_prompt"] == true));
        let prefix = |b: &serde_json::Value| {
            let m = b["messages"].as_array().unwrap();
            let user = m[1]["content"].as_str().unwrap();
            let cut = user.find("Text to translate:").unwrap();
            format!("{}\u{0}{}", m[0]["content"].as_str().unwrap(), &user[..cut])
        };
        assert_eq!(prefix(&bodies[0]), prefix(&bodies[1]));
        assert!(prefix(&bodies[0]).contains("Màn hình quản lý kho"));
    }

    #[tokio::test]
    async fn ac_021_16_unloader_task_frees_an_idle_engine_and_stops_with_it() {
        let f = fixture(Behaviour::default());
        run(&f, &job("保存")).await;
        let engine = Arc::new(f.engine);
        tokio::time::pause();
        let h = engine.spawn_unloader(Arc::new(|| Duration::from_secs(600)));
        for _ in 0..4 {
            tokio::time::advance(Duration::from_secs(30)).await;
            tokio::task::yield_now().await;
        }
        assert!(engine.sidecar().is_alive(), "6 min < 10 min");
        for _ in 0..20 {
            tokio::time::advance(Duration::from_secs(30)).await;
            tokio::task::yield_now().await;
        }
        assert!(
            !engine.sidecar().is_alive(),
            "unloaded after 10 idle minutes"
        );
        drop(engine);
        for _ in 0..3 {
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::task::yield_now().await;
        }
        assert!(h.is_finished(), "the watcher ends when the engine is gone");
    }
}

#[cfg(test)]
#[path = "engine_disk_tests.rs"]
mod disk_tests;
