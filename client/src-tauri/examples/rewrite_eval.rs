//! Rust side of `pnpm eval --only rewrite` (SPEC-041 §6.5): the eval scores
//! the answers of a model with the app's own prompt and checks, not a copy.
//!
//!   cargo run -q -p flashtrans-ai --example rewrite_eval -- parse
//!       stdin: one JSON per line `{ raw, source, register, lang }`;
//!       stdout: one JSON per line `{ json_valid, rewrite, explanation, rewrite_ok,
//!       explanation_ok, unchanged, changes, failed }` from `parse_rewrite`.
//!
//!   cargo run -q -p flashtrans-ai --example rewrite_eval -- prompt \
//!       --pack <dir> --model <id> --register <r> --lang <l> --sentence <s> [--failed rewrite,explanation]
//!       stdout: the chat payload of `rewrite_prompt` (tokens from the pack's analyzer).
//!
//! No model runs here; the Node runner talks to `llama-server`.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use flashtrans_ai_lib::dictionary::explain::{BoxFut, Llm, json_body};
use flashtrans_ai_lib::dictionary::rewrite::{
    Register, parse_rewrite, retry_reminder, rewrite_prompt_with,
};
use flashtrans_ai_lib::dictionary::user_data::UserData;
use flashtrans_ai_lib::dictionary::{
    Dictionary, ExplainEvent, ExplainSink, MeaningLang, PackLocator,
};
use flashtrans_ai_lib::error::{CoreError, Result as CoreResult};
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::translate::llama::StreamEnd;
use flashtrans_ai_lib::translate::prompt::ChatPayload;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Is the answer JSON of the shape the schema asks for (SPEC-041 AC-041-19)?
fn json_valid(raw: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(json_body(raw)) else {
        return false;
    };
    let strings = ["rewrite", "explanation"].iter().all(|k| v[*k].is_string());
    let changes = v["changes"].as_array().is_some_and(|a| {
        a.iter()
            .all(|c| ["from", "to", "note"].iter().all(|k| c[*k].is_string()))
    });
    strings && changes
}

fn parse_mode() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let q: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        let text = |k: &str| q[k].as_str().unwrap_or_default().to_string();
        let register = Register::parse(&text("register")).ok_or("unknown register")?;
        let lang: Lang = text("lang")
            .parse()
            .map_err(|_| "unknown lang".to_string())?;
        let raw = text("raw");
        let r = parse_rewrite(&raw, &text("source"), register, lang);
        let item = json!({
            "json_valid": json_valid(&raw),
            "rewrite": r.rewrite,
            "explanation": r.explanation,
            "rewrite_ok": r.rewrite.is_some(),
            "explanation_ok": r.explanation.is_some(),
            "unchanged": r.unchanged,
            "changes": r.changes.len(),
            "failed": r.failed,
        });
        writeln!(out, "{item}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

struct Dir(PathBuf);

impl PackLocator for Dir {
    fn pack_dir(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn catalog_pack(&self) -> Option<(String, u64)> {
        None
    }
}

/// Nothing is asked of a model here.
struct NoModel;

impl Llm for NoModel {
    fn model_id(&self) -> Option<String> {
        None
    }

    fn stream<'a>(
        &'a self,
        _payload: ChatPayload,
        _max_tokens: u32,
        _cancel: &'a CancellationToken,
        _on_text: &'a mut (dyn FnMut(&str) + Send),
    ) -> BoxFut<'a, CoreResult<StreamEnd>> {
        Box::pin(async { Err(CoreError::Translate("rewrite_eval has no model".into())) })
    }
}

struct Quiet;

impl ExplainSink for Quiet {
    fn emit(&self, _ev: &ExplainEvent) {}
}

fn prompt_mode(args: &[String]) -> Result<(), String> {
    let need = |k: &str| arg(args, k).ok_or(format!("missing {k}"));
    let pack = PathBuf::from(
        arg(args, "--pack")
            .or_else(|| std::env::var("FLASHTRANS_DICT_PACK").ok())
            .ok_or("missing --pack (or FLASHTRANS_DICT_PACK)")?,
    );
    let model = need("--model")?;
    let sentence = need("--sentence")?;
    let register = Register::parse(&need("--register")?).ok_or("unknown register")?;
    let lang: Lang = need("--lang")?
        .parse()
        .map_err(|_| "unknown lang".to_string())?;
    let failed: Vec<String> = arg(args, "--failed")
        .map(|f| f.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let dict = Dictionary::new(
        Arc::new(Dir(pack)),
        UserData::in_memory(),
        Arc::new(NoModel),
        Arc::new(Quiet),
    );
    let a = dict
        .analyze(&sentence, MeaningLang::En)
        .map_err(|e| e.to_string())?;
    let reminder = (!failed.is_empty()).then(|| retry_reminder(&failed, lang));
    let payload = rewrite_prompt_with(
        &model,
        &a.text,
        &a.tokens,
        register,
        lang,
        reminder.as_deref(),
    );
    let out = json!({ "payload": payload, "max_tokens": register.max_tokens() });
    println!("{out}");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("parse") => parse_mode(),
        Some("prompt") => prompt_mode(&args),
        _ => Err("usage: rewrite_eval parse | prompt --pack <dir> --model <id> --register <r> --lang <l> --sentence <s>".into()),
    };
    if let Err(e) = r {
        eprintln!("rewrite_eval: {e}");
        std::process::exit(2);
    }
}
