//! Japanese dictionary & sentence analysis (SPEC-014): open data from the
//! installed pack + explanations from the local AI model. Nothing leaves the
//! machine (ADR-004): the pack is read locally, the model runs locally, and
//! the learner's data stays in `<app_data>/dictionary/user.sqlite`.

pub mod analyze;
pub mod explain;
pub mod hanviet;
pub mod keigo;
pub mod langcheck;
pub mod pack;
pub mod rewrite;
pub mod search;
pub mod user_data;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flashtrans_jptext::{is_kanji, to_hiragana};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use analyze::{Seg, Token};
use explain::{ExplainCtx, Llm, SentenceExplanation, WordExplanation, WordInput};
use pack::{DataSource, MtSense, Pack, PackMeta, Sense, ViSense};
use user_data::{Star, StarKind, UserData};

use crate::translate::llama::StreamEnd;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "code", content = "message", rename_all = "snake_case")]
pub enum DictError {
    #[error("Chưa cài gói từ điển")]
    NotInstalled,
    #[error("Không tìm thấy")]
    NotFound,
    #[error("Gói từ điển lỗi: {0}")]
    Pack(String),
    #[error("Dữ liệu người dùng lỗi: {0}")]
    User(String),
    #[error("Chưa có model AI")]
    NoModel,
    /// A rewrite request that cannot run; the message is its code
    /// (`rewrite_not_japanese`, `rewrite_too_long`, …, SPEC-041).
    #[error("{0}")]
    Rewrite(String),
}

/// Where the installed pack is, and what the catalog offers (AC-014-01).
pub trait PackLocator: Send + Sync {
    fn pack_dir(&self) -> Option<PathBuf>;
    /// (catalog id, download size) of the dictionary pack, if listed.
    fn catalog_pack(&self) -> Option<(String, u64)>;
}

/// Receives `dict://explain` events.
pub trait ExplainSink: Send + Sync {
    fn emit(&self, ev: &ExplainEvent);

    /// `dict://rewrite` events (SPEC-041).
    fn emit_rewrite(&self, _ev: &rewrite::RewriteEvent) {}
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplainPhase {
    Streaming,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExplainEvent {
    pub req: u64,
    /// "word" | "sentence"
    pub target: &'static str,
    /// Entry id (word) or the sentence text.
    pub key: String,
    pub phase: ExplainPhase,
    /// Partial (streaming) or final explanation, as JSON.
    pub data: serde_json::Value,
    pub message: Option<String>,
    /// Machine-readable reason the UI translates: `explainer_needs_pause`,
    /// `preempted_by_translation`, `model_start_failed` (SPEC-045).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiStatus {
    pub available: bool,
    pub model_id: Option<String>,
    /// False for translate-only models (TranslateGemma).
    pub explainer: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub installed: bool,
    pub meta: Option<PackMeta>,
    pub pack_model_id: Option<String>,
    pub pack_size_bytes: Option<u64>,
    pub ai: AiStatus,
    pub error: Option<String>,
}

/// Language of the meanings shown (SPEC-042). The UI resolves `auto` and sends
/// one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeaningLang {
    Vi,
    En,
}

impl MeaningLang {
    /// `"en"` → English; anything else (or nothing) → Vietnamese, the
    /// behaviour before SPEC-042.
    pub fn parse(s: Option<&str>) -> Self {
        if s == Some("en") { Self::En } else { Self::Vi }
    }
}

/// One meaning chosen for display, with its language and where it came from
/// (AC-042-09..13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gloss {
    pub text: String,
    /// "vi" | "en"
    pub lang: &'static str,
    /// "wiktionary" | "ai" | "mt" | "jmdict"
    pub src: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub id: i64,
    pub headword: String,
    pub reading: String,
    pub common: bool,
    pub gloss: String,
    /// "vi" | "en"
    pub gloss_lang: &'static str,
    /// "wiktionary" | "ai" (saved AI meaning) | "mt" (machine translation) | "jmdict"
    pub gloss_src: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub query: String,
    /// Kana the romaji query was read as.
    pub kana: Option<String>,
    /// Dictionary form when the query was a conjugated form (AC-014-05).
    pub base_form: Option<String>,
    pub hits: Vec<Hit>,
    /// More than one word: suggest "Phân tích câu" (AC-014-07).
    pub multi_word: bool,
    pub ms: u64,
    /// Matches in the other meaning language when this one found nothing (AC-042-32).
    pub other_lang_hits: u32,
    /// False for a pack from before SPEC-042: no search by English meaning (AC-042-34).
    pub en_search_supported: bool,
}

/// A Vietnamese kanji meaning and where it came from.
#[derive(Debug, Clone, Serialize)]
pub struct KanjiMeaning {
    pub text: String,
    /// "wiktionary" | "mt"
    pub src: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct KanjiBrief {
    pub literal: String,
    pub hanviet: String,
    pub strokes: Option<i64>,
    pub grade: Option<i64>,
    pub meaning_vi: Option<KanjiMeaning>,
    pub meaning_en: Option<String>,
}

/// A Tatoeba sentence in one language (id = Tatoeba id, for the link).
#[derive(Debug, Clone, Serialize)]
pub struct ExampleText {
    pub text: String,
    pub id: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Example {
    pub id: i64,
    pub ja: String,
    pub furigana: Vec<Vec<Seg>>,
    pub vi: Option<ExampleText>,
    pub en: Option<ExampleText>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: i64,
    pub headword: String,
    pub reading: String,
    pub furigana: Vec<Seg>,
    pub kanji_forms: Vec<String>,
    pub readings: Vec<String>,
    pub hanviet: String,
    pub common: bool,
    pub senses: Vec<Sense>,
    pub vi: Vec<ViSense>,
    /// Machine-translated Vietnamese meanings, by JMdict sense order (AC-042-16).
    pub mt: Vec<MtSense>,
    pub ai: Option<WordExplanation>,
    pub examples: Vec<Example>,
    pub kanji: Vec<KanjiBrief>,
    /// Only when the pack's JLPT word list is verified (AC-014-24).
    pub jlpt: Option<i64>,
    pub starred: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct KanjiDetail {
    pub literal: String,
    pub hanviet: String,
    pub on: Vec<String>,
    pub kun: Vec<String>,
    pub meanings: Vec<String>,
    pub meanings_vi: Vec<String>,
    /// Machine-translated meanings (AC-042-24).
    pub mt: Vec<String>,
    pub strokes: Option<i64>,
    pub radical: Option<i64>,
    pub grade: Option<i64>,
    /// KANJIDIC2's old 1–4 scale, shown as "JLPT (cũ)" (AC-014-13).
    pub jlpt_old: Option<i64>,
    pub words: Vec<Hit>,
    pub stroke_paths: Vec<String>,
    pub starred: bool,
}

/// A starred item with its meaning looked up again in the pack for the chosen
/// language (AC-042-37); `meaning` is the text saved when it was starred.
#[derive(Debug, Clone, Serialize)]
pub struct StarItem {
    #[serde(flatten)]
    pub star: Star,
    pub gloss: String,
    pub gloss_lang: &'static str,
    pub gloss_src: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub text: String,
    pub truncated: bool,
    pub tokens: Vec<Token>,
    pub ms: u64,
    pub ai: Option<SentenceExplanation>,
}

/// Open pack + the folder and file stamp it was opened from.
type LoadedPack = (PathBuf, Option<std::time::SystemTime>, Arc<Pack>);

/// Identity of an installed pack's files: a reinstall into the same folder
/// changes the database's modification time.
fn pack_stamp(dir: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir.join(pack::DB_FILE))
        .and_then(|m| m.modified())
        .ok()
}

/// Characters of a sentence sent to the AI (fits the 4096-token context).
pub const MAX_AI_CHARS: usize = 300;

/// Codes of the explanation host that the UI turns into its own text.
const EXPLAIN_CODES: [&str; 3] = [
    crate::translate::explainer::NEEDS_PAUSE,
    crate::translate::explainer::PREEMPTED,
    crate::translate::explainer::START_FAILED,
];

/// Minimum spacing of streaming events (same as SPEC-004).
const CHUNK_INTERVAL: Duration = Duration::from_millis(50);

pub struct Dictionary {
    locator: Arc<dyn PackLocator>,
    loaded: Mutex<Option<LoadedPack>>,
    pub user: UserData,
    llm: Arc<dyn Llm>,
    sink: Arc<dyn ExplainSink>,
    current: Mutex<Option<(u64, CancellationToken)>>,
    next_req: AtomicU64,
    /// The running "Gợi ý cách nói" request: its own token, so changing the
    /// tab never cancels the sentence explanation (SPEC-041 §6.1).
    rewrite_current: Mutex<Option<(u64, CancellationToken)>>,
    /// One model call of the rewrite feature at a time (AC-041-45).
    rewrite_gate: tokio::sync::Mutex<()>,
    /// Models that passed the rewrite eval (AC-041-06).
    rewrite_models: Mutex<Vec<String>>,
}

impl Dictionary {
    pub fn new(
        locator: Arc<dyn PackLocator>,
        user: UserData,
        llm: Arc<dyn Llm>,
        sink: Arc<dyn ExplainSink>,
    ) -> Self {
        Self {
            locator,
            loaded: Mutex::new(None),
            user,
            llm,
            sink,
            current: Mutex::new(None),
            next_req: AtomicU64::new(1),
            rewrite_current: Mutex::new(None),
            rewrite_gate: tokio::sync::Mutex::new(()),
            rewrite_models: Mutex::new(
                rewrite::REWRITE_MODELS
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            ),
        }
    }

    /// The installed pack, (re)opened when the model store installed,
    /// replaced or removed one since the last call.
    pub fn pack(&self) -> Result<Arc<Pack>, DictError> {
        let mut g = self.loaded.lock().unwrap_or_else(|p| p.into_inner());
        let Some(dir) = self.locator.pack_dir() else {
            // Removed: drop the open SQLite + memory-mapped UniDic.
            *g = None;
            return Err(DictError::NotInstalled);
        };
        let stamp = pack_stamp(&dir);
        if let Some((d, s, p)) = g.as_ref()
            && *d == dir
            && *s == stamp
        {
            return Ok(p.clone());
        }
        *g = None;
        let p = Arc::new(Pack::open(&dir)?);
        *g = Some((dir, stamp, p.clone()));
        Ok(p)
    }

    /// Closes the pack so its files can be deleted or replaced (Windows keeps
    /// open / mapped files locked). Called before the model store deletes it.
    pub fn release(&self) {
        *self.loaded.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub fn ai_status(&self) -> AiStatus {
        let explainer = self.llm.model_id();
        let translate = self.llm.translate_model_id();
        AiStatus {
            available: explainer.is_some() || translate.is_some(),
            explainer: explainer.is_some(),
            model_id: explainer.or(translate),
        }
    }

    pub fn status(&self) -> Status {
        let catalog = self.locator.catalog_pack();
        let (meta, error) = match self.pack() {
            Ok(p) => (Some(p.meta.clone()), None),
            Err(DictError::NotInstalled) => (None, None),
            Err(e) => (None, Some(e.to_string())),
        };
        Status {
            installed: meta.is_some(),
            meta,
            pack_model_id: catalog.as_ref().map(|c| c.0.clone()),
            pack_size_bytes: catalog.map(|c| c.1),
            ai: self.ai_status(),
            error,
        }
    }

    /// The meaning shown for an entry in lists, by the order of AC-042-09..13:
    /// M = Vietnamese → Wiktionary, saved AI meaning, machine translation, then
    /// the English of JMdict; M = English → JMdict only.
    pub fn gloss_of(&self, p: &Pack, id: i64, lang: MeaningLang) -> Result<Gloss, DictError> {
        if lang == MeaningLang::Vi {
            if let Some(v) = p.vi_senses(id)?.into_iter().next() {
                return Ok(Gloss {
                    text: v.gloss,
                    lang: "vi",
                    src: "wiktionary",
                });
            }
            if let Some(ai) = self
                .user
                .ai_word(id)
                .and_then(|j| serde_json::from_str::<WordExplanation>(&j).ok())
            {
                return Ok(Gloss {
                    text: ai.meaning_vi,
                    lang: "vi",
                    src: "ai",
                });
            }
            if let Some(m) = p.mt_senses(id)?.into_iter().next() {
                return Ok(Gloss {
                    text: m.gloss,
                    lang: "vi",
                    src: "mt",
                });
            }
        }
        Ok(Gloss {
            text: p
                .senses(id)?
                .first()
                .map(|s| s.glosses.join("; "))
                .unwrap_or_default(),
            lang: "en",
            src: "jmdict",
        })
    }

    fn hit(&self, p: &Pack, e: &pack::EntryRow, lang: MeaningLang) -> Result<Hit, DictError> {
        let g = self.gloss_of(p, e.id, lang)?;
        Ok(Hit {
            id: e.id,
            headword: e.headword.clone(),
            reading: e.reading.clone(),
            common: e.common,
            gloss: g.text,
            gloss_lang: g.lang,
            gloss_src: g.src,
        })
    }

    /// Type-ahead search (AC-014-03..07, AC-042-29..34).
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        lang: MeaningLang,
    ) -> Result<SearchResult, DictError> {
        let t0 = Instant::now();
        let p = self.pack()?;
        let found = search::run(&p, &self.user, query, limit, lang)?;
        let hits = found
            .rows
            .iter()
            .map(|e| self.hit(&p, e, lang))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(SearchResult {
            query: query.to_string(),
            kana: found.kana,
            base_form: found.base_form,
            multi_word: found.multi_word,
            hits,
            ms: t0.elapsed().as_millis() as u64,
            other_lang_hits: found.other_lang_hits,
            en_search_supported: p.en_search_supported(),
        })
    }

    fn furigana_of(p: &Pack, text: &str) -> Vec<Vec<Seg>> {
        p.analyzer
            .analyze(text, p)
            .into_iter()
            .map(|t| t.furigana)
            .collect()
    }

    /// Word details, all from the pack (no waiting for AI, AC-014-08).
    pub fn entry(&self, id: i64) -> Result<Entry, DictError> {
        let p = self.pack()?;
        let row = p.entry_row(id)?.ok_or(DictError::NotFound)?;
        let (kanji_forms, readings) = p.forms(id)?;
        let mut kanji = Vec::new();
        for c in row.headword.chars().filter(|c| is_kanji(*c)) {
            let lit = c.to_string();
            if kanji.iter().any(|k: &KanjiBrief| k.literal == lit) {
                continue;
            }
            if let Some(k) = p.kanji(&lit)? {
                // Vietnamese: Wiktionary first, then machine translation (AC-042-22).
                let meaning_vi = match k.meanings_vi.first() {
                    Some(t) => Some(KanjiMeaning {
                        text: t.clone(),
                        src: "wiktionary",
                    }),
                    None => p
                        .mt_kanji(&lit)?
                        .into_iter()
                        .next()
                        .map(|t| KanjiMeaning { text: t, src: "mt" }),
                };
                kanji.push(KanjiBrief {
                    hanviet: k.hanviet.to_uppercase(),
                    strokes: k.strokes,
                    grade: k.grade,
                    meaning_vi,
                    meaning_en: k.meanings.first().cloned(),
                    literal: lit,
                });
            }
        }
        let examples = p
            .examples(id)?
            .into_iter()
            .filter(|x| x.vi.is_some() || x.en.is_some())
            .map(|x| {
                let text = |t: Option<(i64, String)>| t.map(|(id, text)| ExampleText { text, id });
                Example {
                    furigana: Self::furigana_of(&p, &x.ja),
                    id: x.id,
                    ja: x.ja,
                    vi: text(x.vi),
                    en: text(x.en),
                }
            })
            .collect();
        let furigana = if row.headword == row.reading {
            vec![Seg {
                text: row.headword.clone(),
                ruby: None,
            }]
        } else {
            analyze::align(&row.headword, &row.reading)
        };
        Ok(Entry {
            id,
            hanviet: p.hanviet_of(&row.headword),
            furigana,
            kanji_forms,
            readings,
            common: row.common,
            senses: p.senses(id)?,
            vi: p.vi_senses(id)?,
            mt: p.mt_senses(id)?,
            ai: self
                .user
                .ai_word(id)
                .and_then(|j| serde_json::from_str(&j).ok()),
            examples,
            kanji,
            jlpt: p.jlpt_word(id)?,
            starred: self.user.is_starred(&StarKind::Word, &id.to_string()),
            headword: row.headword,
            reading: row.reading,
        })
    }

    pub fn kanji(&self, literal: &str, lang: MeaningLang) -> Result<KanjiDetail, DictError> {
        let p = self.pack()?;
        let k = p.kanji(literal)?.ok_or(DictError::NotFound)?;
        let words = p
            .kanji_words(literal)?
            .iter()
            .map(|e| self.hit(&p, e, lang))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(KanjiDetail {
            mt: p.mt_kanji(literal)?,
            hanviet: k.hanviet.to_uppercase(),
            on: k.on,
            kun: k.kun.iter().map(|s| to_hiragana(s)).collect(),
            meanings: k.meanings,
            meanings_vi: k.meanings_vi,
            strokes: k.strokes,
            radical: k.radical,
            grade: k.grade,
            jlpt_old: k.jlpt,
            words,
            stroke_paths: p.strokes(literal)?,
            starred: self.user.is_starred(&StarKind::Kanji, literal),
            literal: k.literal,
        })
    }

    /// Instant analysis from the pack (AC-014-16); AI runs separately.
    pub fn analyze(&self, text: &str, lang: MeaningLang) -> Result<Analysis, DictError> {
        self.analyze_for(text, lang, ExplainCtx::default())
    }

    /// The same, with the saved explanation of the sentence in `explain_ctx`
    /// (L, AC-041-70).
    pub fn analyze_for(
        &self,
        text: &str,
        lang: MeaningLang,
        explain_ctx: ExplainCtx,
    ) -> Result<Analysis, DictError> {
        let t0 = Instant::now();
        let p = self.pack()?;
        let (text, truncated) = analyze::cap(text.trim());
        let mut tokens = p.analyzer.analyze(&text, &*p);
        for t in &mut tokens {
            if let Some(id) = t.entry_id {
                let g = self.gloss_of(&p, id, lang)?;
                t.gloss = Some(g.text).filter(|s| !s.is_empty());
                t.gloss_lang = Some(g.lang);
                t.gloss_src = Some(g.src);
            }
        }
        let ai = self
            .user
            .ai_sentence(&text, &explain_ctx.cache_key())
            .and_then(|j| serde_json::from_str(&j).ok());
        Ok(Analysis {
            ms: t0.elapsed().as_millis() as u64,
            text,
            truncated,
            tokens,
            ai,
        })
    }

    pub fn sources(&self) -> Result<Vec<DataSource>, DictError> {
        self.pack()?.data_sources()
    }

    pub fn license(&self, file: &str) -> Result<String, DictError> {
        self.pack()?.license_text(file)
    }

    // ------------------------------------------------------------ AI

    /// Starts a request; any previous one is cancelled first (AC-014-22).
    pub fn begin(&self) -> (u64, CancellationToken) {
        let req = self.next_req.fetch_add(1, Ordering::SeqCst);
        let token = CancellationToken::new();
        let mut g = self.current.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, old)) = g.replace((req, token.clone())) {
            old.cancel();
        }
        (req, token)
    }

    fn finish(&self, req: u64) {
        let mut g = self.current.lock().unwrap_or_else(|p| p.into_inner());
        if g.as_ref().is_some_and(|(r, _)| *r == req) {
            *g = None;
        }
    }

    /// Cancels the running AI request (page left, sentence changed).
    pub fn cancel(&self) {
        if let Some((_, t)) = self
            .current
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            t.cancel();
        }
    }

    fn emit(
        &self,
        req: u64,
        target: &'static str,
        key: &str,
        phase: ExplainPhase,
        data: serde_json::Value,
        message: Option<String>,
    ) {
        self.sink.emit(&ExplainEvent {
            req,
            target,
            key: key.to_string(),
            phase,
            data,
            message,
            code: None,
        });
    }

    /// Streams the model's answer; `None` when cancelled.
    #[allow(clippy::too_many_arguments)]
    async fn run_llm(
        &self,
        req: u64,
        target: &'static str,
        key: &str,
        payload: crate::translate::prompt::ChatPayload,
        max_tokens: u32,
        cancel: &CancellationToken,
        json_stream: bool,
        via_translate: bool,
    ) -> Result<Option<String>, String> {
        let mut last: Option<Instant> = None;
        let mut on_text = |so_far: &str| {
            if last.is_none_or(|t| t.elapsed() >= CHUNK_INTERVAL) {
                last = Some(Instant::now());
                let data = if json_stream {
                    explain::partial_json(so_far).unwrap_or(serde_json::Value::Null)
                } else {
                    serde_json::json!({ "translation": so_far.trim() })
                };
                if !data.is_null() {
                    self.emit(req, target, key, ExplainPhase::Streaming, data, None);
                }
            }
        };
        let run = if via_translate {
            self.llm
                .stream_translate(payload, max_tokens, cancel, &mut on_text)
                .await
        } else {
            self.llm
                .stream(payload, max_tokens, cancel, &mut on_text)
                .await
        };
        match run {
            Ok(StreamEnd::Done(t)) if !cancel.is_cancelled() => Ok(Some(t)),
            Ok(_) => Ok(None),
            Err(crate::error::CoreError::Translate(m)) if EXPLAIN_CODES.contains(&m.as_str()) => {
                Err(m)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn conclude(
        &self,
        req: u64,
        target: &'static str,
        key: &str,
        result: Result<Option<serde_json::Value>, String>,
    ) {
        self.finish(req);
        let (phase, data, message) = match result {
            Ok(Some(v)) => (ExplainPhase::Done, v, None),
            // Cancelled: the UI must leave its "streaming" state (AC-014-22).
            Ok(None) => (ExplainPhase::Cancelled, serde_json::Value::Null, None),
            // A translation took the RAM: not an error (AC-045-24).
            Err(m) if m == crate::translate::explainer::PREEMPTED => {
                (ExplainPhase::Cancelled, serde_json::Value::Null, Some(m))
            }
            Err(m) => (ExplainPhase::Error, serde_json::Value::Null, Some(m)),
        };
        let code = message
            .clone()
            .filter(|m| EXPLAIN_CODES.contains(&m.as_str()));
        self.sink.emit(&ExplainEvent {
            req,
            target,
            key: key.to_string(),
            phase,
            data,
            message,
            code,
        });
    }

    /// AC-014-10: AI meaning for a word without Vietnamese data. Cached
    /// results come back at once. Returns the request id.
    pub async fn explain_word(&self, id: i64) -> Result<u64, DictError> {
        let (req, cancel) = self.begin();
        self.explain_word_req(req, cancel, id).await;
        Ok(req)
    }

    /// Runs a word request registered with [`Self::begin`].
    pub async fn explain_word_req(&self, req: u64, cancel: CancellationToken, id: i64) {
        let key = id.to_string();
        let result = self.explain_word_inner(req, id, &key, &cancel).await;
        self.conclude(req, "word", &key, result);
    }

    async fn explain_word_inner(
        &self,
        req: u64,
        id: i64,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<serde_json::Value>, String> {
        if let Some(j) = self.user.ai_word(id) {
            return Ok(serde_json::from_str(&j).ok());
        }
        let model = self
            .llm
            .model_id()
            .ok_or_else(|| DictError::NoModel.to_string())?;
        let p = self.pack().map_err(|e| e.to_string())?;
        let row = p
            .entry_row(id)
            .map_err(|e| e.to_string())?
            .ok_or("Không tìm thấy")?;
        let senses = p.senses(id).map_err(|e| e.to_string())?;
        let pos: Vec<String> = senses.first().map(|s| s.pos.clone()).unwrap_or_default();
        let glosses: Vec<Vec<String>> = senses.iter().take(6).map(|s| s.glosses.clone()).collect();
        let payload = explain::word_prompt(
            &model,
            &WordInput {
                headword: &row.headword,
                reading: &row.reading,
                pos: &pos,
                glosses_en: &glosses,
            },
        );
        let Some(text) = self
            .run_llm(req, "word", key, payload, 400, cancel, true, false)
            .await?
        else {
            return Ok(None);
        };
        let w = explain::parse_word(&text).ok_or("AI chưa trả lời được")?;
        let json = serde_json::to_string(&w).unwrap_or_default();
        let _ = self.user.save_ai_word(id, &model, &json, &w.meaning_vi);
        Ok(serde_json::to_value(&w).ok())
    }

    /// AC-014-17: translation, meaning of each word in context, grammar.
    pub async fn explain_sentence(self: &Arc<Self>, text: &str) -> Result<u64, DictError> {
        self.explain_sentence_with(text, ExplainCtx::default())
            .await
    }

    /// The same, in the languages of `ctx` (AC-041-68, 69).
    pub async fn explain_sentence_with(
        self: &Arc<Self>,
        text: &str,
        ctx: ExplainCtx,
    ) -> Result<u64, DictError> {
        let (req, cancel) = self.begin();
        self.explain_sentence_req(req, cancel, text.to_string(), ctx)
            .await;
        Ok(req)
    }

    /// Runs a sentence request registered with [`Self::begin`].
    pub async fn explain_sentence_req(
        self: &Arc<Self>,
        req: u64,
        cancel: CancellationToken,
        text: String,
        ctx: ExplainCtx,
    ) {
        let key = analyze::cap(text.trim()).0;
        // Pack / UniDic work stays off the async worker threads.
        let me = self.clone();
        // The model is always given JMdict's English glosses, whatever the
        // meaning language on screen (AC-042-36).
        let analysis =
            tokio::task::spawn_blocking(move || me.analyze_for(&text, MeaningLang::En, ctx))
                .await
                .map_err(|e| DictError::Pack(e.to_string()))
                .and_then(|r| r);
        let result = match analysis {
            Ok(a) => self.explain_sentence_inner(req, &a, &cancel, ctx).await,
            Err(e) => Err(e.to_string()),
        };
        self.conclude(req, "sentence", &key, result);
    }

    async fn explain_sentence_inner(
        &self,
        req: u64,
        a: &Analysis,
        cancel: &CancellationToken,
        ctx: ExplainCtx,
    ) -> Result<Option<serde_json::Value>, String> {
        if let Some(cached) = &a.ai {
            return Ok(serde_json::to_value(cached).ok());
        }
        // Nothing explains: the sentence translation still comes from the
        // translation model (AC-045-36).
        let explainer = self.llm.model_id();
        let model = explainer
            .clone()
            .or_else(|| self.llm.translate_model_id())
            .ok_or_else(|| DictError::NoModel.to_string())?;
        // The model's context is 4096 tokens: explain the first part only.
        let ai_text: String = a.text.chars().take(MAX_AI_CHARS).collect();
        let n_tokens = a
            .tokens
            .iter()
            .take_while(|t| t.start < MAX_AI_CHARS)
            .count();
        let tokens = &a.tokens[..n_tokens];
        let budget = (ai_text.chars().count() as u32 * 12 + 256).min(1536);
        let result = if explainer.is_some() {
            // One retry, only when a part came back in the wrong language
            // (AC-041-66): at most 2 calls.
            let mut reminder: Option<String> = None;
            let mut parsed;
            loop {
                let payload =
                    explain::sentence_prompt(&model, &ai_text, tokens, &ctx, reminder.as_deref());
                let Some(t) = self
                    .run_llm(
                        req, "sentence", &a.text, payload, budget, cancel, true, false,
                    )
                    .await?
                else {
                    return Ok(None);
                };
                parsed = explain::parse_sentence(&t, n_tokens);
                let bad = explain::wrong_language_parts(&parsed, ctx.lang);
                if bad.is_empty() {
                    break;
                }
                if reminder.is_some() {
                    explain::drop_parts(&mut parsed, &bad);
                    break;
                }
                reminder = Some(explain::lang_reminder(ctx.lang));
            }
            parsed
        } else {
            let payload = explain::translate_prompt(&model, &ai_text, ctx.translation);
            let Some(t) = self
                .run_llm(
                    req, "sentence", &a.text, payload, budget, cancel, false, true,
                )
                .await?
            else {
                return Ok(None);
            };
            let t = t.trim().to_string();
            SentenceExplanation {
                failed: if t.is_empty() {
                    vec!["translation".into()]
                } else {
                    vec![]
                },
                translation: (!t.is_empty()).then_some(t),
                explainer_missing: true,
                ..Default::default()
            }
        };
        // Only complete, valid answers are saved for next time.
        if result.failed.is_empty() && !result.explainer_missing {
            let _ = self.user.save_ai_sentence(
                &a.text,
                &ctx.cache_key(),
                &model,
                &serde_json::to_string(&result).unwrap_or_default(),
            );
        }
        Ok(serde_json::to_value(&result).ok())
    }

    // ------------------------------------------------------------ user data

    pub fn star_word(&self, id: i64, on: bool) -> Result<(), DictError> {
        if !on {
            return self.user.unstar(&StarKind::Word, &id.to_string());
        }
        let p = self.pack()?;
        let e = p.entry_row(id)?.ok_or(DictError::NotFound)?;
        let h = self.hit(&p, &e, MeaningLang::Vi)?;
        self.user.star(&Star {
            kind: StarKind::Word,
            key: id.to_string(),
            headword: e.headword,
            reading: e.reading,
            meaning: h.gloss,
        })
    }

    /// Starred items with their meanings looked up again for `lang`; the text
    /// saved at starring time is only the fallback when the pack is not
    /// installed or no longer has the item (AC-042-37).
    pub fn stars(&self, lang: MeaningLang) -> Result<Vec<StarItem>, DictError> {
        let stars = self.user.stars()?;
        let pack = self.pack().ok();
        let mut out = Vec::with_capacity(stars.len());
        for star in stars {
            let found = pack.as_ref().and_then(|p| match star.kind {
                StarKind::Word => {
                    let id: i64 = star.key.parse().ok()?;
                    self.gloss_of(p, id, lang).ok()
                }
                StarKind::Kanji => self.kanji_gloss(p, &star.key, lang),
            });
            let g = found.unwrap_or(Gloss {
                text: star.meaning.clone(),
                lang: "vi",
                src: "saved",
            });
            out.push(StarItem {
                gloss: g.text,
                gloss_lang: g.lang,
                gloss_src: g.src,
                star,
            });
        }
        Ok(out)
    }

    /// One kanji meaning for display: Vietnamese (Wiktionary, then machine
    /// translation, then English marked as such) or English (AC-042-24).
    fn kanji_gloss(&self, p: &Pack, literal: &str, lang: MeaningLang) -> Option<Gloss> {
        let k = p.kanji(literal).ok()??;
        let en = || {
            k.meanings.first().map(|t| Gloss {
                text: t.clone(),
                lang: "en",
                src: "jmdict",
            })
        };
        if lang == MeaningLang::En {
            return en();
        }
        if let Some(t) = k.meanings_vi.first() {
            return Some(Gloss {
                text: t.clone(),
                lang: "vi",
                src: "wiktionary",
            });
        }
        if let Some(t) = p.mt_kanji(literal).ok()?.into_iter().next() {
            return Some(Gloss {
                text: t,
                lang: "vi",
                src: "mt",
            });
        }
        en()
    }

    pub fn star_kanji(&self, literal: &str, on: bool) -> Result<(), DictError> {
        if !on {
            return self.user.unstar(&StarKind::Kanji, literal);
        }
        let k = self.pack()?.kanji(literal)?.ok_or(DictError::NotFound)?;
        self.user.star(&Star {
            kind: StarKind::Kanji,
            key: literal.to_string(),
            headword: literal.to_string(),
            reading: k.hanviet.to_uppercase(),
            meaning: k
                .meanings_vi
                .first()
                .or(k.meanings.first())
                .cloned()
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod meaning_tests;
#[cfg(test)]
mod rewrite_tests;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
