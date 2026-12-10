//! Backend that runs the app's own `translate::engine::Engine` (prompt,
//! sampling and post-processing are the app's code, AC-023-16).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashtrans_ai_lib::error::Result as AppResult;
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::pipeline_commands::CTX_SIZE;
use flashtrans_ai_lib::translate::context::ContextStore;
use flashtrans_ai_lib::translate::engine::{ChunkSink, ConfigSource, Engine, Job};
use flashtrans_ai_lib::translate::glossary::GlossaryStore;
use flashtrans_ai_lib::translate::llama::{ProcessHost, Sidecar, SidecarConfig, effective_threads};
use tokio_util::sync::CancellationToken;

use super::report;
use super::runner::{Fut, Provider, Session};

struct Cfg(SidecarConfig);
impl ConfigSource for Cfg {
    fn sidecar_config(&self) -> AppResult<SidecarConfig> {
        Ok(self.0.clone())
    }
}

struct Quiet;
impl ChunkSink for Quiet {
    fn chunk(&self, _id: u64, _t: &str) {}
}

pub struct EngineProvider {
    pub host: Arc<dyn ProcessHost>,
    /// `0` = app default (physical cores − 1).
    pub threads_setting: u32,
    pub physical_cores: u32,
}

impl Provider for EngineProvider {
    fn open(&self, model_id: &str, gguf: &Path, llama: &Path) -> Result<Box<dyn Session>, String> {
        let dir = tempfile::TempDir::new().map_err(|e| e.to_string())?;
        // The device of the app (SPEC-044): `FLASHTRANS_COMPUTE_DEVICE`.
        let compute = std::sync::Arc::new(
            flashtrans_ai_lib::compute::detect::ComputeService::new(
                self.host.clone(),
                llama.to_path_buf(),
                dir.path().join("sidecar-tmp"),
            )
            .with_data_dir(dir.path()),
        );
        let sidecar = Sidecar::new(
            self.host.clone(),
            llama.to_path_buf(),
            dir.path().join("llama.pid"),
        )
        .with_compute(compute);
        let threads = effective_threads(self.threads_setting, self.physical_cores);
        let cfg = SidecarConfig {
            model_id: model_id.into(),
            prompt_family: None,
            model_path: PathBuf::from(gguf),
            threads,
            threads_setting: self.threads_setting,
            ctx_size: CTX_SIZE,
            compute: flashtrans_ai_lib::compute::eval_device().map_err(|e| e.to_string())?,
        };
        let engine = Engine::new(
            sidecar,
            Arc::new(Cfg(cfg)),
            Arc::new(ContextStore::open(dir.path().join("ctx.json"))),
            Arc::new(GlossaryStore::open(dir.path().join("glossary.json"))),
        );
        Ok(Box::new(EngineSession {
            engine,
            next: 0,
            _dir: dir,
        }))
    }
}

pub struct EngineSession {
    engine: Engine,
    next: u64,
    _dir: tempfile::TempDir,
}

impl Session for EngineSession {
    fn translate<'a>(
        &'a mut self,
        text: &'a str,
        s: Lang,
        t: Lang,
    ) -> Fut<'a, Result<String, String>> {
        self.next += 1;
        let job = Job {
            id: self.next,
            text: text.into(),
            source: s,
            target: t,
            previous: vec![],
        };
        let engine = &self.engine;
        Box::pin(async move {
            // Dropping this future (timeout / Ctrl+C) drops the HTTP stream.
            match engine
                .translate(&job, &CancellationToken::new(), &Quiet)
                .await
            {
                Ok(Some(done)) => Ok(done.text),
                Ok(None) => Err("bị huỷ".into()),
                Err(e) => Err(e.to_string()),
            }
        })
    }

    fn sandbox(&self) -> Option<String> {
        Some(report::sandbox_name(
            self.engine.sidecar().sandbox_status().mechanism,
        ))
    }

    fn rss_mb(&self) -> Option<u64> {
        let pid = sysinfo::Pid::from_u32(self.engine.sidecar().pid()?);
        // `System::refresh_processes` needs `&mut`; a fresh handle keeps this `&self`.
        let mut sys = sysinfo::System::new().ok()?;
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        sys.process(pid).map(|p| p.memory() / (1024 * 1024))
    }

    fn shutdown(&mut self) {
        self.engine.sidecar().shutdown();
    }
}

impl Drop for EngineSession {
    fn drop(&mut self) {
        self.engine.sidecar().shutdown();
    }
}
