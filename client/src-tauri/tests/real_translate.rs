//! Real llama-server + real GGUF model (SPEC-004). Not part of `test:all`:
//! needs `scripts/fetch-llama.sh` and an installed translation model.
//!
//! FLASHTRANS_TRANSLATE_MODEL=<path/to/model.gguf> FLASHTRANS_TRANSLATE_MODEL_ID=translategemma-4b-q4km \
//!   cargo test --manifest-path src-tauri/Cargo.toml --test real_translate -- --ignored --nocapture

use std::path::PathBuf;
use std::sync::Arc;

use flashtrans_ai_lib::error::Result;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::engine::{ChunkSink, ConfigSource, Engine, Job};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{OsProcessHost, Sidecar, SidecarConfig, locate_binary};
use tokio_util::sync::CancellationToken;

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct Print;
impl ChunkSink for Print {
    fn chunk(&self, _id: u64, t: &str) {
        eprintln!("  … {t}");
    }
}

#[tokio::test]
#[ignore = "needs llama-server binary and a ~2.5GB model"]
async fn real_llama_server_translates_ja_to_vi() {
    let model = PathBuf::from(std::env::var("FLASHTRANS_TRANSLATE_MODEL").expect("model path"));
    let model_id = std::env::var("FLASHTRANS_TRANSLATE_MODEL_ID").unwrap_or_default();
    let bin = locate_binary().expect("run scripts/fetch-llama.sh first");
    let d = tempfile::TempDir::new().unwrap();
    let compute = Arc::new(
        flashtrans_ai_lib::compute::detect::ComputeService::new(
            Arc::new(OsProcessHost::new()),
            bin.clone(),
            d.path().join("sidecar-probe-tmp"),
        )
        .with_data_dir(d.path()),
    );
    let sidecar = Sidecar::new(
        Arc::new(OsProcessHost::new()),
        bin,
        d.path().join("llama.pid"),
    )
    .with_compute(compute);
    let engine = Engine::new(
        sidecar,
        Arc::new(Cfg(SidecarConfig {
            model_id,
            prompt_family: None,
            model_path: model,
            threads: 4,
            threads_setting: 4,
            ctx_size: 2048,
            compute: flashtrans_ai_lib::compute::eval_device().expect("FLASHTRANS_COMPUTE_DEVICE"),
        })),
        Arc::new(ContextStore::open(d.path().join("ctx.json"))),
        Arc::new(GlossaryStore::open(d.path().join("glossary.json"))),
    );
    for (i, text) in ["在庫データを保存しました。", "今日はいい天気ですね。"]
        .into_iter()
        .enumerate()
    {
        let job = Job {
            id: i as u64,
            text: text.into(),
            source: Lang::Ja,
            target: Lang::Vi,
            previous: vec![],
        };
        let done = engine
            .translate(&job, &CancellationToken::new(), &Print)
            .await
            .unwrap()
            .unwrap();
        eprintln!("{text} → {} ({} ms)", done.text, done.ms);
        assert!(!done.text.is_empty() && !done.suspicious);
        assert!(!done.text.contains("<think>"));
    }
    let again = engine
        .translate(
            &Job {
                id: 9,
                text: "今日はいい天気ですね。".into(),
                source: Lang::Ja,
                target: Lang::Vi,
                previous: vec![],
            },
            &CancellationToken::new(),
            &Print,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(again.cached);
    engine.sidecar().shutdown();
}
