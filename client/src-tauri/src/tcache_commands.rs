//! Settings > Riêng tư: size of the on-device translation memory and the
//! "Xoá bộ nhớ dịch" button (SPEC-037 §6.1).

use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::pipeline::runner::Pipeline;
use crate::pipeline_commands::Translation;
use crate::translate::disk_cache::{CacheState, LIMIT};
use crate::translate::engine::Engine;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TcacheStats {
    pub enabled: bool,
    pub state: CacheState,
    /// Size on disk of the database and its log.
    pub bytes: u64,
    pub limit_bytes: u64,
}

/// Looks at the disk tier of `engine`. Never creates anything.
pub fn stats_of(engine: &Engine) -> TcacheStats {
    let state = engine.disk_state();
    TcacheStats {
        enabled: state != CacheState::Off,
        state,
        bytes: engine.vault().map_or(0, |v| v.bytes()),
        limit_bytes: LIMIT,
    }
}

/// Forgets every remembered translation: both RAM tiers and the disk, key
/// included (SPEC-037 AC-037-57, AC-037-86).
pub fn clear_all(engine: &Engine, pipeline: &Pipeline) {
    engine.clear_memory();
    pipeline.clear_frame_memory();
}

type T<'a> = State<'a, Arc<Translation>>;

#[tauri::command]
pub fn tcache_stats(t: T<'_>) -> TcacheStats {
    stats_of(&t.engine)
}

#[tauri::command]
pub async fn tcache_clear(t: T<'_>) -> std::result::Result<(), String> {
    let t = t.inner().clone();
    tauri::async_runtime::spawn_blocking(move || clear_all(&t.engine, &t.pipeline))
        .await
        .map_err(|e| e.to_string())
}
