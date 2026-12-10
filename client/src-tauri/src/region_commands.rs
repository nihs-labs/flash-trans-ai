//! Tauri commands for region selection (SPEC-001). Window-creating commands are
//! async: creating webviews from a sync command can deadlock on Windows.

use std::sync::Arc;

use tauri::{State, WebviewWindow};

use crate::pipeline_commands::{StartOutcome, Translation};
use crate::region::controller::SelectorInit;
use crate::region::{LogicalRect, RegionController, RegionError, RegionState};

type Ctl<'a> = State<'a, Arc<RegionController>>;

// Async so it never runs on the main thread while a host call waits there.
#[tauri::command]
pub async fn region_get(ctl: Ctl<'_>) -> Result<RegionState, RegionError> {
    Ok(ctl.state())
}

#[tauri::command]
pub async fn region_select_start(ctl: Ctl<'_>) -> Result<(), RegionError> {
    ctl.start()
}

/// "Chỉnh vùng" (AC-001-28): overlay only on the monitor holding the region.
#[tauri::command]
pub async fn region_edit_start(ctl: Ctl<'_>) -> Result<(), RegionError> {
    ctl.edit_start()
}

/// Asked by a selector window on load: draw a new region or adjust one.
#[tauri::command]
pub async fn region_selector_init(ctl: Ctl<'_>) -> Result<SelectorInit, RegionError> {
    Ok(ctl.selector_init())
}

#[tauri::command]
pub async fn region_cancel(ctl: Ctl<'_>) -> Result<(), RegionError> {
    ctl.cancel();
    Ok(())
}

fn confirm_from(
    window: &WebviewWindow,
    ctl: &RegionController,
    rect: LogicalRect,
) -> Result<RegionState, RegionError> {
    let index = crate::region::tauri_host::selector_index(window.label())
        .ok_or(RegionError::NotSelecting)?;
    let monitor_id = ctl
        .monitor_id_at(index)
        .ok_or(RegionError::MonitorNotFound {
            id: window.label().to_string(),
        })?;
    ctl.confirm(&monitor_id, rect)
}

/// Called by a selector window; the monitor comes from its label `selector-<i>`.
#[tauri::command]
pub async fn region_confirm(
    window: WebviewWindow,
    ctl: Ctl<'_>,
    rect: LogicalRect,
) -> Result<RegionState, RegionError> {
    confirm_from(&window, &ctl, rect)
}

/// ⇧Enter in the selector (AC-001-61): confirm, then start translating like
/// the `toggle_translate` shortcut. One command, because confirming closes the
/// selector window and its page could not issue a second call afterwards.
#[tauri::command]
pub async fn region_confirm_and_start(
    app: tauri::AppHandle,
    window: WebviewWindow,
    ctl: Ctl<'_>,
    t: State<'_, Arc<Translation>>,
    rect: LogicalRect,
) -> Result<RegionState, RegionError> {
    let st = confirm_from(&window, &ctl, rect)?;
    if !t.pipeline.is_running() {
        t.start_or_route(&app, true);
    }
    Ok(st)
}

#[tauri::command]
pub async fn region_clear(ctl: Ctl<'_>) -> Result<RegionState, RegionError> {
    ctl.clear()
}

#[tauri::command]
pub async fn region_frame_visible(ctl: Ctl<'_>, visible: bool) -> Result<RegionState, RegionError> {
    ctl.set_frame_visible(visible)
}

/// ▶ on the region bar (AC-001-53..55): starts like `toggle_translate`; a
/// refusal shows the main window (permission guide or error toast).
#[tauri::command]
pub async fn toolbar_start(
    app: tauri::AppHandle,
    t: State<'_, Arc<Translation>>,
) -> Result<StartOutcome, String> {
    // SPEC-036 AC-036-84: the bar learns whether the start worked (reason code only).
    Ok(toolbar_start_via(|show_window_on_error| {
        t.start_or_route(&app, show_window_on_error)
    }))
}

/// ▶ on the bar always asks `start_or_route` for the main window on refusal
/// (AC-001-54/55), exactly once (seam for tests: no `AppHandle`).
pub(crate) fn toolbar_start_via(start_or_route: impl FnOnce(bool) -> StartOutcome) -> StartOutcome {
    start_or_route(true)
}

/// The bar shows a `no_text` / error badge while hidden: show it for `ms` (≤ 5000),
/// unless AC-001-49 says there is no bar (SPEC-036 AC-036-96). Carries no text.
#[tauri::command]
pub async fn toolbar_attention(
    bar: State<'_, Arc<crate::region::toolbar::ToolbarController>>,
    ms: u64,
) -> Result<(), String> {
    bar.attention(ms);
    Ok(())
}

/// ✕ Ẩn on the region bar (AC-001-57).
#[tauri::command]
pub async fn toolbar_dismiss(
    bar: State<'_, Arc<crate::region::toolbar::ToolbarController>>,
) -> Result<(), String> {
    bar.dismiss();
    Ok(())
}

/// A copy button on the region bar shows its feedback for `ms` (≤ 3000):
/// keeps the bar visible meanwhile (SPEC-001 AC-001-74).
#[tauri::command]
pub async fn toolbar_copy_feedback(
    bar: State<'_, Arc<crate::region::toolbar::ToolbarController>>,
    ms: u64,
) -> Result<(), String> {
    bar.hold_for_feedback(ms);
    Ok(())
}

/// An owner page (`/toolbar`, `/float`, `/context-button`) asks for its tooltip
/// after the pointer rested on an element with a `title` (SPEC-001 AC-001-75).
/// `text` is the element's `title`, nothing else (AC-001-98).
#[tauri::command]
pub async fn tooltip_show(
    window: tauri::WebviewWindow,
    tracker: State<'_, Arc<crate::region::tooltip::TooltipTracker>>,
    text: String,
    anchor: crate::region::tooltip::TipRect,
) -> Result<(), String> {
    tracker.show(window.label(), text, anchor);
    Ok(())
}

/// The owner page hides the tooltip (pointer left / pressed, `title` gone).
#[tauri::command]
pub async fn tooltip_hide(
    window: tauri::WebviewWindow,
    tracker: State<'_, Arc<crate::region::tooltip::TooltipTracker>>,
) -> Result<(), String> {
    tracker.hide_for(window.label()); // only the tooltip this page asked for
    Ok(())
}

/// The tooltip page mounted: it pulls the text it must show (if any).
#[tauri::command]
pub async fn tooltip_ready(
    tracker: State<'_, Arc<crate::region::tooltip::TooltipTracker>>,
) -> Result<Option<crate::region::tooltip::TooltipText>, String> {
    Ok(tracker.ready())
}

/// The tooltip page measured the text of `seq` (CSS px): Rust places and shows the window.
#[tauri::command]
pub async fn tooltip_measured(
    tracker: State<'_, Arc<crate::region::tooltip::TooltipTracker>>,
    seq: u64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    tracker.measured(seq, w, h);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::runner::StartError;
    use crate::pipeline_commands::{FailureRoute, failure_route, start_and_route};
    use crate::region::controller::WindowHost;
    use crate::region::{MonitorInfo, PhysicalRegion};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Host(Mutex<Vec<&'static str>>);
    impl WindowHost for Host {
        fn monitors(&self) -> Vec<MonitorInfo> {
            vec![]
        }
        fn open_selectors(&self, _: &[MonitorInfo]) -> Result<(), String> {
            Ok(())
        }
        fn close_selectors(&self) {}
        fn hide_main(&self) {}
        fn show_main(&self) {
            self.0.lock().unwrap().push("show_main");
        }
        fn main_visible(&self) -> bool {
            false
        }
        fn show_frame(&self, _: &PhysicalRegion) {}
        fn hide_frame(&self) {}
    }

    /// Runs the bar's ▶ against a fake pipeline: returns (outcome, starts, shows).
    fn press(reason: Option<&'static str>) -> (StartOutcome, u32, Vec<&'static str>) {
        let host = Host::default();
        let mut starts = 0;
        let mut asked = Vec::new();
        let out = toolbar_start_via(|show_window_on_error| {
            asked.push(show_window_on_error);
            start_and_route(
                || {
                    starts += 1;
                    match reason {
                        None => Ok(crate::pipeline::runner::PipelineState {
                            status: crate::pipeline::runner::Status::Watching,
                            reason: None,
                            message: None,
                            last_change_ms: None,
                            running: true,
                        }),
                        Some(r) => Err(StartError {
                            reason: r,
                            message: "m".into(),
                        }),
                    }
                },
                |e| {
                    if e.reason == crate::pipeline::permission::DENIED_REASON {
                        crate::pipeline::permission::route_start_failure(&host, e.reason, || {});
                    } else if failure_route(e.reason, show_window_on_error)
                        == FailureRoute::ShowMainWithToast
                    {
                        host.show_main();
                    }
                },
            )
        });
        assert_eq!(asked, [true], "the bar always asks for the window");
        let shows = host.0.lock().unwrap().clone();
        (out, starts, shows)
    }

    #[test]
    fn ac_036_84_toolbar_start_goes_through_start_or_route_once() {
        let (out, starts, shows) = press(None);
        assert!(out.started);
        assert_eq!(starts, 1);
        assert!(shows.is_empty(), "no window when the start works");
    }

    #[test]
    fn ac_036_84_and_ac_001_54_55_refused_toolbar_start_still_shows_main() {
        for reason in [
            "permission_denied",
            "missing_translate_model",
            "no_region",
            "update_required",
        ] {
            let (out, starts, shows) = press(Some(reason));
            assert!(!out.started, "{reason}");
            assert_eq!(out.reason, Some(reason));
            assert_eq!(starts, 1, "{reason}: one start only");
            assert_eq!(shows, ["show_main"], "{reason}");
        }
    }
}
