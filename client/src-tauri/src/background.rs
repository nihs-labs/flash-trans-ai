//! The long-lived background tasks of the app (SPEC-055 AC-055-43).
//!
//! Every task that lives as long as the app is started through [`spawn`], so the set that is
//! really running is recorded and can be compared with the fixed baseline [`Task::ALL`].
//! There is no license renewal task any more.

use std::future::Future;
use std::sync::Mutex;

/// The fixed set of lifetime tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Task {
    /// Signed model catalog: one sync at start, then every 24 h.
    CatalogSync,
    ToolbarController,
    TooltipTracker,
    PowerMonitor,
    TranslateEngineUnloader,
    OcrIdleUnloader,
    ContentService,
    UpdateChecker,
}

impl Task {
    pub const ALL: [Task; 8] = [
        Task::CatalogSync,
        Task::ToolbarController,
        Task::TooltipTracker,
        Task::PowerMonitor,
        Task::TranslateEngineUnloader,
        Task::OcrIdleUnloader,
        Task::ContentService,
        Task::UpdateChecker,
    ];
}

static STARTED: Mutex<Vec<Task>> = Mutex::new(Vec::new());

/// Starts `fut` on the app runtime and records that `task` runs.
pub fn spawn<F>(task: Task, fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    STARTED.lock().unwrap_or_else(|p| p.into_inner()).push(task);
    tauri::async_runtime::spawn(fut);
}

/// The tasks started so far, in start order.
pub fn started() -> Vec<Task> {
    STARTED.lock().unwrap_or_else(|p| p.into_inner()).clone()
}
