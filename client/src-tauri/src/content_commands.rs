//! Tauri commands for content updates (SPEC-015 §6): `content_status`,
//! `content_check_now`; event `content://state`.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::content::{ContentService, ContentSink, ContentView, EVENT_STATE, SyncOutcome, Trigger};

pub struct TauriContentSink(pub AppHandle);

impl ContentSink for TauriContentSink {
    fn emit(&self, view: &ContentView) {
        let _ = self.0.emit(EVENT_STATE, view);
    }
}

#[tauri::command]
pub fn content_status(content: State<'_, Arc<ContentService>>) -> ContentView {
    content.view()
}

/// "Kiểm tra cập nhật" in the model store: runs even when automatic updates
/// are off (AC-015-23). Resolves when the check (and update) has finished.
#[tauri::command]
pub async fn content_check_now(
    content: State<'_, Arc<ContentService>>,
) -> Result<ContentView, String> {
    let content = content.inner().clone();
    if content.sync(Trigger::Manual).await == SyncOutcome::Disabled {
        eprintln!("[content] online updates are not configured in this build");
    }
    Ok(content.view())
}
