//! Tauri commands for the dictionary (SPEC-014 §6).

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::dictionary::explain::ExplainCtx;
use crate::dictionary::pack::DataSource;
use crate::dictionary::rewrite::{self, Register, RewriteEvent, RewriteSupport};
use crate::dictionary::{
    Analysis, DictError, Dictionary, Entry, ExplainEvent, ExplainSink, KanjiDetail, MeaningLang,
    PackLocator, SearchResult, StarItem, Status,
};
use crate::i18n::UiLang;
use crate::lang::Lang;
use crate::models::{ModelKind, ModelStore};
use crate::settings::SettingsStore;

pub const EVENT_EXPLAIN: &str = "dict://explain";

/// The pack comes from the model store (`kind: dictionary`). Debug builds may
/// point `FLASHTRANS_DICT_PACK` at a locally built pack (`tools/dictbuild`).
pub struct ModelsPackLocator(pub ModelStore);

impl PackLocator for ModelsPackLocator {
    fn pack_dir(&self) -> Option<PathBuf> {
        if cfg!(debug_assertions)
            && let Some(p) = std::env::var_os("FLASHTRANS_DICT_PACK")
        {
            return Some(PathBuf::from(p));
        }
        self.0
            .active_installed(ModelKind::Dictionary)
            .map(|(_, d)| d)
    }

    fn catalog_pack(&self) -> Option<(String, u64)> {
        self.0
            .list()
            .into_iter()
            .find(|m| m.kind == ModelKind::Dictionary)
            .map(|m| (m.id, m.size_bytes))
    }
}

/// `dict://rewrite` (SPEC-041).
pub const EVENT_REWRITE: &str = "dict://rewrite";

pub struct TauriExplainSink(pub AppHandle);

impl ExplainSink for TauriExplainSink {
    fn emit(&self, ev: &ExplainEvent) {
        let _ = self.0.emit(EVENT_EXPLAIN, ev);
    }

    fn emit_rewrite(&self, ev: &RewriteEvent) {
        let _ = self.0.emit(EVENT_REWRITE, ev);
    }
}

/// The language explanations are written in: the UI language (SPEC-041 Q5);
/// L = `ja` translates into `translate.target` (AC-041-69).
fn explain_ctx(settings: &SettingsStore) -> ExplainCtx {
    let s = settings.get();
    ExplainCtx::new(ui_lang(s.appearance.ui_language), s.translate.target)
}

fn ui_lang(l: UiLang) -> Lang {
    match l {
        UiLang::Vi => Lang::Vi,
        UiLang::En => Lang::En,
        UiLang::Ja => Lang::Ja,
    }
}

type Dict<'a> = State<'a, Arc<Dictionary>>;

/// Runs pack / SQLite work off the async runtime threads.
async fn blocking<T: Send + 'static>(
    d: &Arc<Dictionary>,
    f: impl FnOnce(&Dictionary) -> Result<T, DictError> + Send + 'static,
) -> Result<T, DictError> {
    let d = d.clone();
    tauri::async_runtime::spawn_blocking(move || f(&d))
        .await
        .map_err(|e| DictError::Pack(e.to_string()))?
}

#[tauri::command]
pub async fn dict_status(d: Dict<'_>) -> Result<Status, DictError> {
    blocking(&d, |d| Ok(d.status())).await
}

/// `meaning_lang` is `"vi"` or `"en"` (SPEC-042); missing = `"vi"`.
#[tauri::command(rename_all = "snake_case")]
pub async fn dict_search(
    d: Dict<'_>,
    query: String,
    limit: Option<usize>,
    meaning_lang: Option<String>,
) -> Result<SearchResult, DictError> {
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let lang = MeaningLang::parse(meaning_lang.as_deref());
    blocking(&d, move |d| d.search(&query, limit, lang)).await
}

#[tauri::command]
pub async fn dict_entry(d: Dict<'_>, id: i64) -> Result<Entry, DictError> {
    blocking(&d, move |d| d.entry(id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dict_kanji(
    d: Dict<'_>,
    literal: String,
    meaning_lang: Option<String>,
) -> Result<KanjiDetail, DictError> {
    let lang = MeaningLang::parse(meaning_lang.as_deref());
    blocking(&d, move |d| d.kanji(&literal, lang)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dict_analyze(
    d: Dict<'_>,
    settings: State<'_, SettingsStore>,
    text: String,
    meaning_lang: Option<String>,
) -> Result<Analysis, DictError> {
    let lang = MeaningLang::parse(meaning_lang.as_deref());
    let l = explain_ctx(&settings);
    blocking(&d, move |d| d.analyze_for(&text, lang, l)).await
}

/// Starts an AI explanation and returns its request id; results arrive as
/// `dict://explain` events with that id. A newer request cancels the older
/// one (registered here, before spawning, so order is kept).
#[tauri::command]
pub async fn dict_explain(
    d: Dict<'_>,
    settings: State<'_, SettingsStore>,
    target: String,
    key: String,
) -> Result<u64, DictError> {
    let d = d.inner().clone();
    let ctx = explain_ctx(&settings);
    match target.as_str() {
        "word" => {
            let id: i64 = key.parse().map_err(|_| DictError::NotFound)?;
            let (req, cancel) = d.begin();
            tauri::async_runtime::spawn(async move { d.explain_word_req(req, cancel, id).await });
            Ok(req)
        }
        "sentence" => {
            let (req, cancel) = d.begin();
            tauri::async_runtime::spawn(async move {
                d.explain_sentence_req(req, cancel, key, ctx).await
            });
            Ok(req)
        }
        _ => Err(DictError::NotFound),
    }
}

#[tauri::command]
pub fn dict_cancel(d: Dict<'_>) {
    d.cancel();
}

/// Whether "Gợi ý cách nói" can run now, by the explanation model (AC-041-05,
/// 06). Asked when the block is drawn, never polled.
#[tauri::command]
pub fn dict_rewrite_support(d: Dict<'_>, models: State<'_, ModelStore>) -> RewriteSupport {
    let catalog: Vec<(String, String)> =
        models.list().into_iter().map(|m| (m.id, m.name)).collect();
    d.rewrite_support(&catalog)
}

/// Starts a rewrite for one context and returns its request id; the result
/// arrives as `dict://rewrite` events (AC-041-11). Nothing runs before this
/// is called (AC-041-02).
#[tauri::command(rename_all = "snake_case")]
pub async fn dict_rewrite(
    d: Dict<'_>,
    settings: State<'_, SettingsStore>,
    sentence: String,
    register: String,
    regenerate: bool,
) -> Result<u64, DictError> {
    let register = Register::parse(&register).ok_or(DictError::NotFound)?;
    let source = rewrite::check_source(&sentence)?;
    let lang = explain_ctx(&settings).lang;
    let d = d.inner().clone();
    let (req, cancel) = d.begin_rewrite();
    tauri::async_runtime::spawn(async move {
        d.rewrite_req(req, cancel, source, register, lang, regenerate)
            .await
    });
    Ok(req)
}

#[tauri::command]
pub fn dict_rewrite_cancel(d: Dict<'_>) {
    d.cancel_rewrite();
}

#[tauri::command]
pub async fn dict_history(d: Dict<'_>) -> Result<Vec<String>, DictError> {
    blocking(&d, |d| d.user.history()).await
}

#[tauri::command]
pub async fn dict_history_add(d: Dict<'_>, query: String) -> Result<(), DictError> {
    blocking(&d, move |d| d.user.history_add(&query)).await
}

#[tauri::command]
pub async fn dict_history_remove(d: Dict<'_>, query: String) -> Result<(), DictError> {
    blocking(&d, move |d| d.user.history_remove(&query)).await
}

#[tauri::command]
pub async fn dict_history_clear(d: Dict<'_>) -> Result<(), DictError> {
    blocking(&d, |d| d.user.history_clear()).await
}

#[tauri::command]
pub async fn dict_star_word(d: Dict<'_>, id: i64, on: bool) -> Result<(), DictError> {
    blocking(&d, move |d| d.star_word(id, on)).await
}

#[tauri::command]
pub async fn dict_star_kanji(d: Dict<'_>, literal: String, on: bool) -> Result<(), DictError> {
    blocking(&d, move |d| d.star_kanji(&literal, on)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn dict_stars(
    d: Dict<'_>,
    meaning_lang: Option<String>,
) -> Result<Vec<StarItem>, DictError> {
    let lang = MeaningLang::parse(meaning_lang.as_deref());
    blocking(&d, move |d| d.stars(lang)).await
}

#[tauri::command]
pub async fn dict_sources(d: Dict<'_>) -> Result<Vec<DataSource>, DictError> {
    blocking(&d, |d| d.sources()).await
}

#[tauri::command]
pub async fn dict_license(d: Dict<'_>, file: String) -> Result<String, DictError> {
    blocking(&d, move |d| d.license(&file)).await
}
