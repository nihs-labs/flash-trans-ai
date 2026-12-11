//! Background run + system tray icon (SPEC-020).
//!
//! Everything that decides *what* the tray / background behaviour is lives here
//! and talks to the OS only through small traits ([`TrayHost`], [`AppOps`],
//! [`NoticeStore`]) so it is unit-testable without a window system. The Tauri
//! adapters are in [`tauri_tray`].

pub mod icons;
pub mod tauri_tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::copy::{CopyAvailability, CopyKind};
use crate::i18n::{UiLang, raw, tr};
use crate::pipeline::runner::{PipelineState, Status};
use crate::region::{RegionState, RegionStatus};
use crate::settings::model::{BackgroundSettings, DisplayMode};

/// Command-line flag the OS autostart entry passes (SPEC-020 AC-020-10).
pub const AUTOSTART_ARG: &str = "--autostart";

// --------------------------------------------------------------- state / icon

/// The four icon variants (AC-020-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayState {
    Idle,
    Watching,
    Paused,
    /// SPEC-039: the translation is frozen; the icon is the pause one.
    Held,
    Error,
}

impl TrayState {
    pub fn from_pipeline(s: &PipelineState) -> Self {
        match s.status {
            Status::Idle => TrayState::Idle,
            Status::Watching | Status::Ocr | Status::Translating => TrayState::Watching,
            Status::Paused => TrayState::Paused,
            Status::Held => TrayState::Held,
            Status::Error => TrayState::Error,
        }
    }
}

/// Why the pipeline is in error, worded in `lang`: the text of its reason code
/// (`error.<reason>`), never the raw technical message (ADR-004).
fn reason_text(s: &PipelineState, lang: UiLang) -> String {
    match s.reason.as_deref() {
        Some(r) if raw(lang, &format!("error.{r}")).is_some() => {
            tr(lang, &format!("error.{r}"), &[])
        }
        _ => tr(lang, "tray.status.unknown_reason", &[]),
    }
}

/// Same wording as the status pill of the main window (SPEC-005 AC-005-03).
pub fn status_label(s: &PipelineState, lang: UiLang) -> String {
    let key = match s.status {
        Status::Idle => "tray.status.idle",
        Status::Watching => "tray.status.watching",
        Status::Ocr => "tray.status.ocr",
        Status::Translating => "tray.status.translating",
        Status::Paused => "tray.status.paused",
        Status::Held => "tray.status.held",
        Status::Error => {
            return tr(
                lang,
                "tray.status.error",
                &[("reason", &reason_text(s, lang))],
            );
        }
    };
    tr(lang, key, &[])
}

/// Longest error reason shown in the menu status line (AC-020-30).
const STATUS_REASON_MAX_CHARS: usize = 40;

/// Label of the menu's status line (AC-020-30): follows the coarse
/// [`TrayState`], so OCR / translating steps never change it (AC-020-32).
/// Never carries OCR or translated text (ADR-004).
pub fn menu_status_label(s: &TraySnapshot) -> String {
    let base = menu_status_base(s);
    if s.ocr_only {
        // AC-040-04: a suffix on every state while reading text only.
        format!("{base}{}", tr(s.lang, "tray.status.ocr_only", &[]))
    } else {
        base
    }
}

fn menu_status_base(s: &TraySnapshot) -> String {
    let lang = s.lang;
    match TrayState::from_pipeline(&s.pipeline) {
        TrayState::Idle if s.region.status != RegionStatus::Valid => {
            tr(lang, "tray.status.no_region", &[])
        }
        TrayState::Idle => tr(lang, "tray.status.idle", &[]),
        TrayState::Watching => tr(lang, "tray.status.watching", &[]),
        TrayState::Paused => tr(lang, "tray.status.paused", &[]),
        TrayState::Held => tr(lang, "tray.status.held", &[]),
        TrayState::Error => {
            let reason = reason_text(&s.pipeline, lang);
            let shown = if reason.chars().count() > STATUS_REASON_MAX_CHARS {
                let head: String = reason.chars().take(STATUS_REASON_MAX_CHARS).collect();
                format!("{head}…")
            } else {
                reason
            };
            tr(lang, "tray.status.error", &[("reason", &shown)])
        }
    }
}

pub fn tooltip(s: &PipelineState, lang: UiLang) -> String {
    tr(lang, "tray.tooltip", &[("status", &status_label(s, lang))])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub mac: bool,
    pub windows: bool,
}

impl Platform {
    pub const fn current() -> Self {
        Self {
            mac: cfg!(target_os = "macos"),
            windows: cfg!(windows),
        }
    }
}

// --------------------------------------------------------------------- menu

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    OpenMain,
    SelectRegion,
    /// Hide / show the region frame (AC-020-15).
    ToggleFrame,
    /// Clear the translation region (AC-020-15).
    ClearRegion,
    ToggleTranslate,
    /// Freeze / unfreeze the translation (SPEC-039 AC-039-55).
    HoldTranslation,
    /// Turn "read text only" on / off (SPEC-040 AC-040-04). A check item.
    ToggleOcrOnly,
    ShowFloat,
    /// Copy the latest original text (AC-020-25).
    CopySource,
    /// Copy the latest finished translation (AC-020-25).
    CopyTranslation,
    OpenSettings,
    Update,
    Quit,
}

impl MenuAction {
    pub const fn id(self) -> &'static str {
        match self {
            MenuAction::OpenMain => "tray.open",
            MenuAction::SelectRegion => "tray.region",
            MenuAction::ToggleFrame => "tray.frame",
            MenuAction::ClearRegion => "tray.clear",
            MenuAction::ToggleTranslate => "tray.toggle",
            MenuAction::HoldTranslation => "tray.hold",
            MenuAction::ToggleOcrOnly => "tray.ocr_only",
            MenuAction::ShowFloat => "tray.float",
            MenuAction::CopySource => "tray.copy_source",
            MenuAction::CopyTranslation => "tray.copy_translation",
            MenuAction::OpenSettings => "tray.settings",
            MenuAction::Update => "tray.update",
            MenuAction::Quit => "tray.quit",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            MenuAction::OpenMain,
            MenuAction::SelectRegion,
            MenuAction::ToggleFrame,
            MenuAction::ClearRegion,
            MenuAction::ToggleTranslate,
            MenuAction::HoldTranslation,
            MenuAction::ToggleOcrOnly,
            MenuAction::ShowFloat,
            MenuAction::CopySource,
            MenuAction::CopyTranslation,
            MenuAction::OpenSettings,
            MenuAction::Update,
            MenuAction::Quit,
        ]
        .into_iter()
        .find(|a| a.id() == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Action {
        action: MenuAction,
        label: String,
        enabled: bool,
    },
    /// An item with a check mark (SPEC-040 AC-040-04).
    Check {
        action: MenuAction,
        label: String,
        checked: bool,
        enabled: bool,
    },
    /// Greyed, not clickable.
    Info(String),
    Separator,
}

/// SPEC-057 AC-057-16: the Store build has no "open at login" (the registry `Run` key is virtualised inside the
/// package, so the plugin would do nothing useful). The IPC command and the start-up sync refuse with this code.
pub const STORE_UNSUPPORTED: &str = "store_unsupported";

pub fn launch_at_login_guard(dist: crate::distribution::Distribution) -> Result<(), &'static str> {
    if dist.is_store() {
        Err(STORE_UNSUPPORTED)
    } else {
        Ok(())
    }
}

/// The menu shows "Update" only while an update is required (SPEC-013); the Store build never reports one.
pub fn update_required(view: &crate::update::UpdateView) -> bool {
    view.status == crate::update::Status::Required
}

/// Everything the menu and the icon depend on.
#[derive(Debug, Clone)]
pub struct TraySnapshot {
    pub pipeline: PipelineState,
    /// Language of the menu text (SPEC-030).
    pub lang: UiLang,
    /// An update is required (SPEC-013): translating / region selection are off.
    pub update_required: bool,
    pub display: DisplayMode,
    pub float_window: bool,
    /// Active translation model's display name, if one is installed.
    pub model: Option<String>,
    pub select_region_accel: String,
    pub toggle_accel: String,
    /// A result is on screen that can be frozen (SPEC-039). A flag only.
    pub can_hold: bool,
    /// Registered accelerator of `hold_translation`; `""` = none.
    pub hold_accel: String,
    /// "Read text only" is on (SPEC-040).
    pub ocr_only: bool,
    /// Registered accelerator of `toggle_ocr_only`; `""` = none.
    pub ocr_only_accel: String,
    /// Region state behind the two region items (AC-020-16..18).
    pub region: RegionState,
    /// Accelerators actually registered with the OS; `""` = none (AC-020-19).
    pub toggle_frame_accel: String,
    pub clear_region_accel: String,
    /// Which copy items can be clicked (flags only, never text; AC-020-27).
    pub copy: CopyAvailability,
    /// Registered accelerators of the copy shortcuts; `""` = none (AC-020-26).
    pub copy_source_accel: String,
    pub copy_translation_accel: String,
}

pub trait TraySource: Send + Sync {
    fn snapshot(&self) -> TraySnapshot;
}

/// `CmdOrCtrl+Shift+E` → `⌘⇧E` (macOS) / `Ctrl+Shift+E`.
pub fn display_accel(accel: &str, mac: bool) -> String {
    let parts: Vec<String> = accel
        .split('+')
        .map(|p| match (p.to_ascii_lowercase().as_str(), mac) {
            ("cmdorctrl" | "commandorcontrol", true) => "⌘".into(),
            ("cmdorctrl" | "commandorcontrol", false) => "Ctrl".into(),
            ("shift", true) => "⇧".into(),
            ("alt" | "option", true) => "⌥".into(),
            ("ctrl" | "control", true) => "⌃".into(),
            ("cmd" | "command" | "super", true) => "⌘".into(),
            _ => p.to_string(),
        })
        .collect();
    parts.join(if mac { "" } else { "+" })
}

fn with_accel(label: &str, accel: &str, mac: bool) -> String {
    if accel.is_empty() {
        label.to_string()
    } else {
        format!("{label}  ({})", display_accel(accel, mac))
    }
}

/// AC-020-03 / AC-020-12: the menu, in the order the spec fixes.
pub fn build_menu(s: &TraySnapshot, mac: bool) -> Vec<MenuEntry> {
    let lang = s.lang;
    let item = |action, label: String, enabled| MenuEntry::Action {
        action,
        label,
        enabled,
    };
    // AC-020-30 / 31: disabled text line (the dot is plain text, no icon, no accelerator).
    let mut m = vec![
        MenuEntry::Info(format!("● {}", menu_status_label(s))),
        MenuEntry::Separator,
        item(MenuAction::OpenMain, tr(lang, "tray.open", &[]), true),
    ];
    if s.update_required {
        m.push(item(MenuAction::Update, tr(lang, "tray.update", &[]), true));
    }
    let usable = !s.update_required;
    m.push(item(
        MenuAction::SelectRegion,
        with_accel(
            &tr(lang, "tray.select_region", &[]),
            &s.select_region_accel,
            mac,
        ),
        usable,
    ));
    // AC-020-15..18, 24: not gated by `update_required` (nothing is captured).
    let idle = !s.region.selecting;
    let has_region = s.region.status != RegionStatus::None;
    let can_toggle_frame = idle && s.region.status == RegionStatus::Valid;
    m.push(item(
        MenuAction::ToggleFrame,
        with_accel(
            &tr(
                lang,
                if s.region.frame_visible {
                    "tray.hide_frame"
                } else {
                    "tray.show_frame"
                },
                &[],
            ),
            &s.toggle_frame_accel,
            mac,
        ),
        can_toggle_frame,
    ));
    m.push(item(
        MenuAction::ClearRegion,
        with_accel(
            &tr(lang, "tray.clear_region", &[]),
            &s.clear_region_accel,
            mac,
        ),
        idle && has_region,
    ));
    let held = s.pipeline.status == Status::Held;
    let toggle = tr(
        lang,
        if s.pipeline.running || held {
            "tray.pause"
        } else {
            "tray.start"
        },
        &[],
    );
    m.push(item(
        MenuAction::ToggleTranslate,
        with_accel(&toggle, &s.toggle_accel, mac),
        usable,
    ));
    // AC-039-55: right under start / pause.
    m.push(item(
        MenuAction::HoldTranslation,
        with_accel(
            &tr(
                lang,
                if held {
                    "tray.resume_hold"
                } else {
                    "tray.hold"
                },
                &[],
            ),
            &s.hold_accel,
            mac,
        ),
        usable && (held || (s.pipeline.running && s.can_hold)),
    ));
    // AC-040-04: right under freeze / resume; never gated (it only saves a setting).
    m.push(MenuEntry::Check {
        action: MenuAction::ToggleOcrOnly,
        label: with_accel(&tr(lang, "tray.ocr_only", &[]), &s.ocr_only_accel, mac),
        checked: s.ocr_only,
        enabled: true,
    });
    // AC-039-44: while held the reader can be opened in overlay mode too.
    let float_item =
        (s.pipeline.running && s.display == DisplayMode::Panel && s.float_window) || held;
    if float_item {
        m.push(item(
            MenuAction::ShowFloat,
            tr(lang, "tray.show_float", &[]),
            true,
        ));
    }
    // AC-020-25: right after start / pause (and the float item), before the separator.
    m.push(item(
        MenuAction::CopySource,
        with_accel(
            &tr(lang, "tray.copy_source", &[]),
            &s.copy_source_accel,
            mac,
        ),
        s.copy.source,
    ));
    m.push(item(
        MenuAction::CopyTranslation,
        with_accel(
            &tr(lang, "tray.copy_translation", &[]),
            &s.copy_translation_accel,
            mac,
        ),
        s.copy.translation && !s.ocr_only, // AC-040-30: nothing translated to copy
    ));
    m.push(MenuEntry::Separator);
    m.push(MenuEntry::Info(match &s.model {
        Some(name) => tr(lang, "tray.model", &[("name", name)]),
        None => tr(lang, "tray.no_model", &[]),
    }));
    m.push(item(
        MenuAction::OpenSettings,
        tr(lang, "tray.settings", &[]),
        true,
    ));
    m.push(MenuEntry::Separator);
    m.push(item(MenuAction::Quit, tr(lang, "tray.quit", &[]), true));
    m
}

// ----------------------------------------------------------- tray controller

pub trait TrayHost: Send + Sync {
    /// `template` = macOS monochrome image the menu bar tints itself.
    fn set_icon(&self, state: TrayState, template: bool);
    fn set_tooltip(&self, text: &str);
    fn set_menu(&self, menu: &[MenuEntry]);
}

/// Keeps the tray icon, tooltip and menu in step with the app state.
pub struct TrayController {
    host: Arc<dyn TrayHost>,
    source: Arc<dyn TraySource>,
    platform: Platform,
    last: Mutex<Option<(TrayState, String, Vec<MenuEntry>)>>,
}

impl TrayController {
    pub fn new(host: Arc<dyn TrayHost>, source: Arc<dyn TraySource>, platform: Platform) -> Self {
        Self {
            host,
            source,
            platform,
            last: Mutex::new(None),
        }
    }

    /// Re-reads the state and pushes only what changed.
    pub fn refresh(&self) {
        // Snapshot taken under the lock so concurrent refreshes apply in order.
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        let snap = self.source.snapshot();
        let state = TrayState::from_pipeline(&snap.pipeline);
        let tip = tooltip(&snap.pipeline, snap.lang);
        let menu = build_menu(&snap, self.platform.mac);
        let (icon_same, tip_same, menu_same) = match last.as_ref() {
            Some((s, t, m)) => (*s == state, *t == tip, *m == menu),
            None => (false, false, false),
        };
        if !icon_same {
            self.host.set_icon(state, self.platform.mac);
        }
        if !tip_same {
            self.host.set_tooltip(&tip);
        }
        if !menu_same {
            self.host.set_menu(&menu);
        }
        *last = Some((state, tip, menu));
    }
}

/// Rebuilds the menu when the copy flags change — not on every streamed
/// chunk (AC-020-29). Ends when the sender is dropped.
pub async fn follow_copy_availability(
    mut rx: tokio::sync::watch::Receiver<CopyAvailability>,
    controller: Arc<TrayController>,
) {
    while rx.changed().await.is_ok() {
        controller.refresh();
    }
}

// --------------------------------------------------------------- background

/// What the controller needs from the app. Every method must be safe to call
/// from any thread; the real implementation hops to a task / the main thread.
pub trait AppOps: Send + Sync {
    fn show_main(&self);
    fn hide_main(&self);
    fn main_visible(&self) -> bool;
    /// Shows the main window on the Settings page.
    fn open_settings(&self);
    /// Same behaviour as the `region.start` shortcut (SPEC-001).
    fn select_region(&self);
    /// Hide / show the region frame (the handler shared with the shortcut).
    fn toggle_frame(&self);
    /// Clear the region (the handler shared with the shortcut).
    fn clear_region(&self);
    /// Same behaviour as the `toggle_translate` shortcut (SPEC-002).
    fn toggle_translate(&self);
    /// Freeze / unfreeze (SPEC-039), same as the `hold_translation` shortcut.
    fn hold_translation(&self);
    /// Same as the `toggle_ocr_only` shortcut (SPEC-040 AC-040-04).
    fn toggle_ocr_only(&self);
    /// Floating result window (SPEC-005).
    fn show_float(&self);
    /// Same copy as the `copy_source` / `copy_translation` shortcuts (SPEC-005
    /// AC-005-27); never shows the main window.
    fn copy(&self, kind: CopyKind);
    /// macOS only: Dock icon / ⌘Tab entry on (`true`) or off (`false`).
    fn set_dock_visible(&self, visible: bool);
    /// System notification (first time the app keeps running in the background).
    fn notify_background(&self);
    /// Stops the pipeline, the `llama-server` sidecar and every helper window.
    fn shutdown_services(&self);
    /// Stops everything (`shutdown_services`) and leaves; must not block the caller.
    fn exit(&self);
}

pub trait BackgroundConfig: Send + Sync {
    fn background(&self) -> BackgroundSettings;
}

/// Remembers that the "still running in the background" notice was shown.
pub trait NoticeStore: Send + Sync {
    fn shown(&self) -> bool;
    fn mark_shown(&self);
}

/// File-backed [`NoticeStore`].
pub struct FileNotice(pub std::path::PathBuf);

impl NoticeStore for FileNotice {
    fn shown(&self) -> bool {
        self.0.exists()
    }
    fn mark_shown(&self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.0, b"{\"background_notice_shown\":true}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// The window was hidden, the app keeps running.
    Hidden,
    /// The app is quitting.
    Quit,
}

pub struct Background {
    ops: Arc<dyn AppOps>,
    config: Arc<dyn BackgroundConfig>,
    notice: Arc<dyn NoticeStore>,
    platform: Platform,
    tray_available: AtomicBool,
    quitting: AtomicBool,
}

/// AC-020-10: launched by the OS autostart entry → stay hidden, unless the
/// tray is missing (nobody could reopen the window) or an update is required.
pub fn should_start_hidden(args: &[String], tray_available: bool, update_required: bool) -> bool {
    args.iter().any(|a| a == AUTOSTART_ARG) && tray_available && !update_required
}

impl Background {
    pub fn new(
        ops: Arc<dyn AppOps>,
        config: Arc<dyn BackgroundConfig>,
        notice: Arc<dyn NoticeStore>,
        platform: Platform,
    ) -> Self {
        Self {
            ops,
            config,
            notice,
            platform,
            tray_available: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
        }
    }

    pub fn set_tray_available(&self, available: bool) {
        self.tray_available.store(available, Ordering::SeqCst);
    }

    pub fn tray_available(&self) -> bool {
        self.tray_available.load(Ordering::SeqCst)
    }

    /// Hiding is only offered when there is a tray icon to bring the window back
    /// (AC-020-13).
    pub fn stays_in_background(&self) -> bool {
        self.config.background().run_in_background && self.tray_available()
    }

    pub fn show_main(&self) {
        if self.platform.mac {
            self.ops.set_dock_visible(true);
        }
        self.ops.show_main();
    }

    /// Hides the window, and the Dock icon when the user wants that (AC-020-08).
    pub fn hide_main(&self) {
        self.ops.hide_main();
        self.apply_dock_policy();
    }

    fn apply_dock_policy(&self) {
        if self.platform.mac && self.config.background().hide_dock_icon && !self.ops.main_visible()
        {
            self.ops.set_dock_visible(false);
        }
    }

    /// The main window asked to close (✕, Alt+F4, ⌘W).
    pub fn on_close_requested(&self) -> CloseOutcome {
        if self.stays_in_background() {
            self.hide_main();
            if !self.notice.shown() {
                self.notice.mark_shown();
                self.ops.notify_background();
            }
            CloseOutcome::Hidden
        } else {
            self.quit();
            CloseOutcome::Quit
        }
    }

    /// "Thoát FlashTransAI": stop everything, then leave (AC-020-07).
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        // on Windows, Quit ends the process even if shutdown blocks.
        crate::exit_guard::arm_quit_watchdog();
        // `exit` stops the services itself, off the calling (UI) thread.
        self.ops.exit();
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Cleanup for every way out (also ⌘Q, which does not go through `quit`).
    pub fn on_exit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.ops.shutdown_services();
    }

    /// `RunEvent::ExitRequested`: `code` is `None` when the last window closed
    /// implicitly. Returns `true` when the exit must be prevented.
    pub fn should_prevent_exit(&self, code: Option<i32>) -> bool {
        code.is_none() && !self.is_quitting() && self.stays_in_background()
    }

    /// Dock icon clicked while the app is running (macOS): the main window shows
    /// and gets focus. `has_visible_windows` is not used: the region frame, the
    /// result window and the context button always count as visible windows,
    /// so it says nothing about the main window.
    pub fn on_reopen(&self, _has_visible_windows: bool) {
        self.show_main();
    }

    /// A second copy of the app was started (AC-020-11).
    pub fn on_second_instance(&self) {
        self.show_main();
    }

    /// Left click on the tray icon: Windows toggles the window; macOS / Linux
    /// open the menu instead (AC-020-05).
    pub fn on_tray_left_click(&self) {
        if !self.platform.windows {
            return;
        }
        if self.ops.main_visible() {
            self.hide_main();
        } else {
            self.show_main();
        }
    }

    /// Settings changed: re-apply the Dock policy while the window is hidden.
    pub fn on_settings_changed(&self) {
        if self.platform.mac && !self.ops.main_visible() && self.tray_available() {
            let hide = self.config.background().hide_dock_icon;
            self.ops.set_dock_visible(!hide);
        }
    }

    /// Menu click (AC-020-04).
    pub fn perform(&self, action: MenuAction) {
        match action {
            MenuAction::OpenMain | MenuAction::Update => self.show_main(),
            MenuAction::SelectRegion => self.ops.select_region(),
            MenuAction::ToggleFrame => self.ops.toggle_frame(),
            MenuAction::ClearRegion => self.ops.clear_region(),
            MenuAction::ToggleTranslate => self.ops.toggle_translate(),
            MenuAction::HoldTranslation => self.ops.hold_translation(),
            MenuAction::ToggleOcrOnly => self.ops.toggle_ocr_only(),
            MenuAction::ShowFloat => self.ops.show_float(),
            MenuAction::CopySource => self.ops.copy(CopyKind::Source),
            MenuAction::CopyTranslation => self.ops.copy(CopyKind::Translation),
            MenuAction::OpenSettings => {
                self.show_main();
                self.ops.open_settings();
            }
            MenuAction::Quit => self.quit(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::Settings;
    use std::sync::Mutex;

    fn state(status: Status, running: bool) -> PipelineState {
        PipelineState {
            status,
            reason: None,
            message: None,
            last_change_ms: None,
            running,
        }
    }

    fn snap(status: Status, running: bool) -> TraySnapshot {
        TraySnapshot {
            pipeline: state(status, running),
            lang: UiLang::Vi,
            update_required: false,
            display: DisplayMode::Panel,
            float_window: true,
            model: Some("Qwen3-4B".into()),
            select_region_accel: "CmdOrCtrl+Shift+E".into(),
            toggle_accel: "CmdOrCtrl+Shift+T".into(),
            can_hold: false,
            hold_accel: String::new(),
            ocr_only: false,
            ocr_only_accel: String::new(),
            region: region_state(RegionStatus::None, true, false),
            toggle_frame_accel: String::new(),
            clear_region_accel: String::new(),
            copy: CopyAvailability::default(),
            copy_source_accel: String::new(),
            copy_translation_accel: String::new(),
        }
    }

    fn region_state(status: RegionStatus, frame_visible: bool, selecting: bool) -> RegionState {
        RegionState {
            region: None,
            status,
            frame_visible,
            selecting,
        }
    }

    /// `(label, enabled)` of the Ẩn / Hiện khung and Xoá vùng items.
    fn region_items(m: &[MenuEntry]) -> Vec<(String, bool)> {
        m.iter()
            .filter_map(|e| match e {
                MenuEntry::Action {
                    action: MenuAction::ToggleFrame | MenuAction::ClearRegion,
                    label,
                    enabled,
                } => Some((label.clone(), *enabled)),
                _ => None,
            })
            .collect()
    }

    #[derive(Default)]
    struct FakeHost {
        icons: Mutex<Vec<(TrayState, bool)>>,
        tips: Mutex<Vec<String>>,
        menus: Mutex<Vec<Vec<MenuEntry>>>,
    }

    impl TrayHost for FakeHost {
        fn set_icon(&self, state: TrayState, template: bool) {
            self.icons.lock().unwrap().push((state, template));
        }
        fn set_tooltip(&self, text: &str) {
            self.tips.lock().unwrap().push(text.to_string());
        }
        fn set_menu(&self, menu: &[MenuEntry]) {
            self.menus.lock().unwrap().push(menu.to_vec());
        }
    }

    struct FakeSource(Mutex<TraySnapshot>);

    impl TraySource for FakeSource {
        fn snapshot(&self) -> TraySnapshot {
            self.0.lock().unwrap().clone()
        }
    }

    fn controller(
        snap: TraySnapshot,
        mac: bool,
    ) -> (TrayController, Arc<FakeHost>, Arc<FakeSource>) {
        let host = Arc::new(FakeHost::default());
        let src = Arc::new(FakeSource(Mutex::new(snap)));
        let c = TrayController::new(host.clone(), src.clone(), Platform { mac, windows: !mac });
        (c, host, src)
    }

    #[derive(Default)]
    struct FakeOps {
        log: Mutex<Vec<String>>,
        visible: AtomicBool,
    }

    impl FakeOps {
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
        fn push(&self, s: &str) {
            self.log.lock().unwrap().push(s.to_string());
        }
    }

    impl AppOps for FakeOps {
        fn show_main(&self) {
            self.visible.store(true, Ordering::SeqCst);
            self.push("show_main");
        }
        fn hide_main(&self) {
            self.visible.store(false, Ordering::SeqCst);
            self.push("hide_main");
        }
        fn main_visible(&self) -> bool {
            self.visible.load(Ordering::SeqCst)
        }
        fn open_settings(&self) {
            self.push("open_settings");
        }
        fn select_region(&self) {
            self.push("select_region");
        }
        fn toggle_frame(&self) {
            self.push("toggle_frame");
        }
        fn clear_region(&self) {
            self.push("clear_region");
        }
        fn hold_translation(&self) {
            self.push("hold_translation");
        }
        fn toggle_ocr_only(&self) {
            self.push("toggle_ocr_only");
        }
        fn toggle_translate(&self) {
            self.push("toggle_translate");
        }
        fn show_float(&self) {
            self.push("show_float");
        }
        fn copy(&self, kind: CopyKind) {
            self.push(&format!("copy:{kind:?}"));
        }
        fn set_dock_visible(&self, visible: bool) {
            self.push(&format!("dock:{visible}"));
        }
        fn notify_background(&self) {
            self.push("notify");
        }
        fn shutdown_services(&self) {
            self.push("shutdown");
        }
        fn exit(&self) {
            self.push("exit");
        }
    }

    struct FakeConfig(Mutex<BackgroundSettings>);

    impl BackgroundConfig for FakeConfig {
        fn background(&self) -> BackgroundSettings {
            self.0.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct FakeNotice(AtomicBool);

    impl NoticeStore for FakeNotice {
        fn shown(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
        fn mark_shown(&self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    fn background(
        platform: Platform,
        settings: BackgroundSettings,
        tray: bool,
    ) -> (Background, Arc<FakeOps>, Arc<FakeConfig>) {
        let ops = Arc::new(FakeOps::default());
        ops.visible.store(true, Ordering::SeqCst);
        let cfg = Arc::new(FakeConfig(Mutex::new(settings)));
        let bg = Background::new(
            ops.clone(),
            cfg.clone(),
            Arc::new(FakeNotice::default()),
            platform,
        );
        bg.set_tray_available(tray);
        (bg, ops, cfg)
    }

    const MAC: Platform = Platform {
        mac: true,
        windows: false,
    };
    const WIN: Platform = Platform {
        mac: false,
        windows: true,
    };
    const LINUX: Platform = Platform {
        mac: false,
        windows: false,
    };

    // ------------------------------------------------------------------ icon

    #[test]
    fn ac_020_01_tray_icon_is_template_on_macos_and_colour_elsewhere() {
        let (c, host, _) = controller(snap(Status::Idle, false), true);
        c.refresh();
        assert_eq!(host.icons.lock().unwrap()[0], (TrayState::Idle, true));
        assert_eq!(host.tips.lock().unwrap()[0], "FlashTransAI — Chưa bắt đầu");

        let (c, host, _) = controller(snap(Status::Idle, false), false);
        c.refresh();
        assert_eq!(host.icons.lock().unwrap()[0], (TrayState::Idle, false));

        // Template image: black + alpha only. Colour image: orange frame corners.
        let t = icons::render(TrayState::Idle, true);
        assert!(t.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]));
        assert!(t.rgba.chunks(4).any(|p| p[3] == 255));
        let col = icons::render(TrayState::Idle, false);
        let amber = [0xf2, 0x7a, 0x1e];
        assert!(
            col.rgba
                .chunks(4)
                .any(|p| p[3] == 255 && p[..3].iter().zip(amber).all(|(a, b)| a.abs_diff(b) < 6))
        );
    }

    #[test]
    fn ac_020_01_icon_colours_match_design_tokens() {
        let css = include_str!("../../../src/lib/design/tokens.css");
        for (name, value) in [
            ("--ink", icons::INK),
            ("--amber", icons::AMBER),
            ("--rose", icons::ROSE),
            ("--muted", icons::MUTED),
        ] {
            let line = format!("{name}: {value};");
            assert!(css.contains(&line), "{name} drifted from tokens.css");
        }
    }

    #[test]
    fn ac_020_02_icon_and_tooltip_follow_pipeline_state() {
        let (c, host, src) = controller(snap(Status::Idle, false), true);
        c.refresh();
        for (status, running, want, tip) in [
            (Status::Watching, true, TrayState::Watching, "Đang theo dõi"),
            (Status::Paused, false, TrayState::Paused, "Tạm dừng"),
            (Status::Error, true, TrayState::Error, "Lỗi: không rõ"),
        ] {
            src.0.lock().unwrap().pipeline = state(status, running);
            c.refresh();
            assert_eq!(host.icons.lock().unwrap().last().unwrap().0, want);
            assert_eq!(
                *host.tips.lock().unwrap().last().unwrap(),
                format!("FlashTransAI — {tip}")
            );
        }
        // Unchanged state pushes nothing new.
        let n = host.icons.lock().unwrap().len();
        c.refresh();
        assert_eq!(host.icons.lock().unwrap().len(), n);
    }

    #[test]
    fn ac_020_02_four_icon_variants_differ_in_both_flavours() {
        for template in [true, false] {
            let all = [
                TrayState::Idle,
                TrayState::Watching,
                TrayState::Paused,
                TrayState::Error,
            ]
            .map(|s| icons::render(s, template).rgba);
            for i in 0..4 {
                for j in i + 1..4 {
                    assert_ne!(all[i], all[j], "variants {i} and {j} (template={template})");
                }
            }
        }
        // Watching shows an orange dot, error a red one (colour flavour).
        let at = |s| {
            let r = icons::render(s, false).rgba;
            let i = ((24 * icons::SIZE + 24) * 4) as usize;
            [r[i], r[i + 1], r[i + 2]]
        };
        assert_eq!(at(TrayState::Watching), [0xf2, 0x7a, 0x1e]);
        assert_eq!(at(TrayState::Error), [0xc8, 0x41, 0x3c]);
    }

    // ------------------------------------------------------------------ menu

    fn labels(m: &[MenuEntry]) -> Vec<String> {
        m.iter()
            .map(|e| match e {
                MenuEntry::Action { label, .. } | MenuEntry::Check { label, .. } => label.clone(),
                MenuEntry::Info(l) => format!("i:{l}"),
                MenuEntry::Separator => "-".into(),
            })
            .collect()
    }

    #[test]
    fn ac_020_03_menu_has_fixed_order() {
        let idle = build_menu(&snap(Status::Idle, false), true);
        assert_eq!(
            labels(&idle),
            [
                "i:● Chưa chọn vùng dịch",
                "-",
                "Mở FlashTransAI",
                "Chọn vùng dịch  (⌘⇧E)",
                "Ẩn khung vùng",
                "Xoá vùng dịch",
                "Bắt đầu dịch  (⌘⇧T)",
                "Đóng băng bản dịch",
                "Chỉ đọc chữ",
                "Chép gốc",
                "Chép bản dịch",
                "-",
                "i:Model dịch: Qwen3-4B",
                "Cài đặt…",
                "-",
                "Thoát FlashTransAI",
            ]
        );
        // Translating in the result-window mode adds the floating window item
        // and flips the toggle label.
        let run = build_menu(&snap(Status::Watching, true), false);
        assert_eq!(
            labels(&run),
            [
                "i:● Đang theo dõi",
                "-",
                "Mở FlashTransAI",
                "Chọn vùng dịch  (Ctrl+Shift+E)",
                "Ẩn khung vùng",
                "Xoá vùng dịch",
                "Tạm dừng dịch  (Ctrl+Shift+T)",
                "Đóng băng bản dịch",
                "Chỉ đọc chữ",
                "Hiện cửa sổ nổi",
                "Chép gốc",
                "Chép bản dịch",
                "-",
                "i:Model dịch: Qwen3-4B",
                "Cài đặt…",
                "-",
                "Thoát FlashTransAI",
            ]
        );
        // Overlay mode has no floating window.
        let mut s = snap(Status::Watching, true);
        s.display = DisplayMode::Overlay;
        assert!(!labels(&build_menu(&s, true)).contains(&"Hiện cửa sổ nổi".to_string()));
        // No model installed.
        let mut s = snap(Status::Idle, false);
        s.model = None;
        assert!(labels(&build_menu(&s, true)).contains(&"i:Chưa cài model dịch".to_string()));
    }

    #[test]
    fn ac_020_03_menu_is_rebuilt_when_state_changes() {
        let (c, host, src) = controller(snap(Status::Idle, false), true);
        c.refresh();
        src.0.lock().unwrap().pipeline = state(Status::Watching, true);
        c.refresh();
        let menus = host.menus.lock().unwrap();
        assert_eq!(menus.len(), 2);
        assert!(
            labels(&menus[1])
                .iter()
                .any(|l| l.starts_with("Tạm dừng dịch"))
        );
    }

    // ------------------------------------------------ UI language (SPEC-030)

    fn full_snapshot(lang: UiLang) -> TraySnapshot {
        let mut s = snap(Status::Translating, true);
        s.lang = lang;
        s.region = region_state(RegionStatus::Valid, true, false);
        s.select_region_accel = "CmdOrCtrl+Shift+E".into();
        s.copy = CopyAvailability {
            source: true,
            translation: true,
        };
        s
    }

    #[test]
    fn ac_030_18_every_menu_label_comes_from_the_tray_keys_of_the_language() {
        for lang in UiLang::ALL {
            let menu = build_menu(&full_snapshot(lang), false);
            let l = labels(&menu);
            let t = |key: &str| tr(lang, key, &[]);
            assert_eq!(
                l[0],
                format!("i:● {}", t("tray.status.watching")),
                "{lang:?}"
            );
            let want = [
                t("tray.open"),
                format!("{}  (Ctrl+Shift+E)", t("tray.select_region")),
                t("tray.hide_frame"),
                t("tray.clear_region"),
                t("tray.pause"),
                t("tray.show_float"),
                t("tray.copy_source"),
                t("tray.copy_translation"),
                t("tray.settings"),
                t("tray.quit"),
            ];
            for label in want {
                assert!(
                    l.iter().any(|x| x.starts_with(&label)),
                    "{lang:?}: missing {label:?} in {l:?}"
                );
            }
            assert!(
                l.contains(&format!(
                    "i:{}",
                    tr(lang, "tray.model", &[("name", "Qwen3-4B")])
                )),
                "{lang:?}"
            );
        }
    }

    #[test]
    fn ac_030_18_menus_in_the_three_languages_differ_and_keep_the_accelerator_format() {
        let vi = labels(&build_menu(&full_snapshot(UiLang::Vi), true));
        let en = labels(&build_menu(&full_snapshot(UiLang::En), true));
        let ja = labels(&build_menu(&full_snapshot(UiLang::Ja), true));
        assert_ne!(vi, en);
        assert_ne!(en, ja);
        for m in [&vi, &en, &ja] {
            assert!(m.iter().any(|x| x.ends_with("(⌘⇧E)")), "{m:?}");
        }
    }

    #[test]
    fn ac_030_19_changing_the_language_rebuilds_the_menu_and_the_tooltip() {
        let (c, host, src) = controller(full_snapshot(UiLang::Vi), true);
        c.refresh();
        c.refresh(); // nothing changed: nothing pushed
        assert_eq!(host.menus.lock().unwrap().len(), 1);
        src.0.lock().unwrap().lang = UiLang::Ja;
        c.refresh();
        assert_eq!(host.menus.lock().unwrap().len(), 2);
        let tips = host.tips.lock().unwrap().clone();
        assert_eq!(tips.len(), 2);
        assert!(tips[1].contains(&tr(UiLang::Ja, "tray.status.translating", &[])));
        let last = host.menus.lock().unwrap()[1].clone();
        assert!(labels(&last).contains(&tr(UiLang::Ja, "tray.open", &[])));
    }

    #[test]
    fn ac_030_27_the_tooltip_fits_the_windows_limit_in_every_language() {
        for lang in UiLang::ALL {
            for status in [
                Status::Idle,
                Status::Watching,
                Status::Ocr,
                Status::Translating,
                Status::Paused,
                Status::Error,
            ] {
                let mut p = state(status, false);
                p.reason = Some("missing_translator_runtime".into());
                let tip = tooltip(&p, lang);
                assert!(tip.chars().count() <= 127, "{lang:?} {status:?}: {tip}");
            }
        }
    }

    // ------------------------------------------- status line (AC-020-30..32)

    fn status_line(m: &[MenuEntry]) -> String {
        match &m[0] {
            MenuEntry::Info(t) => t.clone(),
            other => panic!("first entry is not a text line: {other:?}"),
        }
    }

    #[test]
    fn ac_020_30_status_line_label_follows_raw_state() {
        let with = |status, region| {
            let mut s = snap(status, false);
            s.region = region_state(region, true, false);
            status_line(&build_menu(&s, true))
        };
        assert_eq!(with(Status::Idle, RegionStatus::Valid), "● Chưa bắt đầu");
        assert_eq!(
            with(Status::Idle, RegionStatus::None),
            "● Chưa chọn vùng dịch"
        );
        assert_eq!(
            with(Status::Idle, RegionStatus::Invalid),
            "● Chưa chọn vùng dịch"
        );
        for st in [Status::Watching, Status::Ocr, Status::Translating] {
            assert_eq!(with(st, RegionStatus::Valid), "● Đang theo dõi");
        }
        assert_eq!(with(Status::Paused, RegionStatus::Valid), "● Tạm dừng");

        let err = |reason: &str| {
            let mut s = snap(Status::Error, true);
            s.pipeline.reason = Some(reason.into());
            s.pipeline.message = Some("technical detail, never shown".into());
            status_line(&build_menu(&s, true))
        };
        assert_eq!(err("capture_failed"), "● Lỗi: Không chụp được vùng dịch.");
        // An unknown reason code is "không rõ", never the raw message.
        assert_eq!(err("no-such-code"), "● Lỗi: không rõ");
        // Longer than 40 characters is cut with an ellipsis.
        let full = tr(UiLang::Vi, "error.missing_translator_runtime", &[]);
        let head: String = full.chars().take(40).collect();
        assert_eq!(err("missing_translator_runtime"), format!("● Lỗi: {head}…"));
        // The line is followed by a separator, then "Mở FlashTransAI".
        let l = labels(&build_menu(&snap(Status::Idle, false), true));
        assert_eq!(&l[1..3], ["-", "Mở FlashTransAI"]);
    }

    #[test]
    fn ac_020_30_status_line_never_carries_screen_text() {
        for st in [Status::Ocr, Status::Translating, Status::Watching] {
            let mut s = snap(st, true);
            // The pipeline message of a non-error state may hold anything.
            s.pipeline.message = Some("猫 Mèo".into());
            let line = status_line(&build_menu(&s, true));
            assert!(!line.contains('猫') && !line.contains("Mèo"), "{line}");
        }
    }

    #[test]
    fn ac_020_31_status_line_is_disabled_plain_text() {
        for st in [
            Status::Idle,
            Status::Watching,
            Status::Paused,
            Status::Error,
        ] {
            let m = build_menu(&snap(st, false), true);
            // `Info` is a greyed entry with no action, accelerator or icon
            // (tauri_tray builds it with `.enabled(false)`).
            let MenuEntry::Info(t) = &m[0] else {
                panic!("status line must be a greyed Info entry")
            };
            assert!(t.starts_with("● "));
            assert!(!t.contains("  ("), "no accelerator suffix: {t}");
        }
    }

    #[test]
    fn ac_020_32_status_line_does_not_rebuild_menu_per_ocr_step() {
        let mut s = snap(Status::Watching, true);
        s.region = region_state(RegionStatus::Valid, true, false);
        let (c, host, src) = controller(s, true);
        c.refresh();
        for _ in 0..100 {
            for st in [Status::Ocr, Status::Translating, Status::Watching] {
                src.0.lock().unwrap().pipeline = state(st, true);
                c.refresh();
            }
        }
        assert_eq!(host.menus.lock().unwrap().len(), 1);
        // A raw-state change does rebuild it.
        src.0.lock().unwrap().pipeline = state(Status::Paused, false);
        c.refresh();
        assert_eq!(host.menus.lock().unwrap().len(), 2);
    }

    /// SPEC-036 Q8: the busy indicator is not in the tray; 100 jobs change neither
    /// the icon nor the menu (AC-020-32 keeps passing).
    #[test]
    fn ac_036_46_tray_icon_and_menu_ignore_ocr_and_translating_steps() {
        let mut s = snap(Status::Watching, true);
        s.region = region_state(RegionStatus::Valid, true, false);
        let (c, host, src) = controller(s, true);
        c.refresh();
        let (icons, menus) = (
            host.icons.lock().unwrap().len(),
            host.menus.lock().unwrap().len(),
        );
        for _ in 0..100 {
            for st in [Status::Ocr, Status::Translating, Status::Watching] {
                src.0.lock().unwrap().pipeline = state(st, true);
                c.refresh();
            }
        }
        assert_eq!(host.icons.lock().unwrap().len(), icons);
        assert_eq!(host.menus.lock().unwrap().len(), menus);
    }

    #[test]
    fn ac_020_04_menu_items_trigger_existing_behaviours() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        ops.visible.store(false, Ordering::SeqCst);
        bg.perform(MenuAction::OpenMain);
        bg.perform(MenuAction::SelectRegion);
        bg.perform(MenuAction::ToggleTranslate);
        bg.perform(MenuAction::ShowFloat);
        bg.perform(MenuAction::OpenSettings);
        assert_eq!(
            ops.log(),
            [
                "show_main",
                "select_region",
                "toggle_translate",
                "show_float",
                "show_main",
                "open_settings"
            ]
        );
        bg.perform(MenuAction::Quit);
        assert_eq!(&ops.log()[6..], ["exit"]);
        for a in [
            MenuAction::OpenMain,
            MenuAction::SelectRegion,
            MenuAction::ToggleFrame,
            MenuAction::ClearRegion,
            MenuAction::ToggleTranslate,
            MenuAction::ShowFloat,
            MenuAction::CopySource,
            MenuAction::CopyTranslation,
            MenuAction::OpenSettings,
            MenuAction::Update,
            MenuAction::Quit,
        ] {
            assert_eq!(MenuAction::from_id(a.id()), Some(a));
        }
        assert_eq!(MenuAction::from_id("nope"), None);
    }

    #[test]
    fn ac_020_15_region_items_sit_right_under_select_region() {
        let l = labels(&build_menu(&snap(Status::Idle, false), false));
        assert_eq!(l[3], "Chọn vùng dịch  (Ctrl+Shift+E)");
        assert_eq!(&l[4..6], ["Ẩn khung vùng", "Xoá vùng dịch"]);
        assert_eq!(l[6], "Bắt đầu dịch  (Ctrl+Shift+T)");
    }

    #[test]
    fn ac_020_15_region_items_trigger_the_shared_handlers() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        bg.perform(MenuAction::ToggleFrame);
        bg.perform(MenuAction::ClearRegion);
        assert_eq!(ops.log(), ["toggle_frame", "clear_region"]);
    }

    #[test]
    fn ac_020_16_label_follows_frame_and_menu_rebuilds_once_per_change() {
        let mut s = snap(Status::Idle, false);
        s.region = region_state(RegionStatus::Valid, true, false);
        let (c, host, src) = controller(s, true);
        c.refresh();
        assert_eq!(
            region_items(&host.menus.lock().unwrap()[0])[0].0,
            "Ẩn khung vùng"
        );
        src.0.lock().unwrap().region = region_state(RegionStatus::Valid, false, false);
        c.refresh(); // the one `region://changed` event
        c.refresh(); // no further change: nothing is pushed
        let menus = host.menus.lock().unwrap();
        assert_eq!(menus.len(), 2);
        assert_eq!(region_items(&menus[1])[0], ("Hiện khung vùng".into(), true));
    }

    #[test]
    fn ac_020_17_none_disables_both_invalid_keeps_clear_enabled() {
        let items = |st| {
            let mut s = snap(Status::Idle, false);
            s.region = region_state(st, false, false);
            region_items(&build_menu(&s, true))
        };
        assert_eq!(
            items(RegionStatus::None),
            [
                ("Hiện khung vùng".into(), false),
                ("Xoá vùng dịch".into(), false)
            ]
        );
        assert_eq!(
            items(RegionStatus::Invalid),
            [
                ("Hiện khung vùng".into(), false),
                ("Xoá vùng dịch".into(), true)
            ]
        );
        assert_eq!(
            items(RegionStatus::Valid),
            [
                ("Hiện khung vùng".into(), true),
                ("Xoá vùng dịch".into(), true)
            ]
        );
    }

    #[test]
    fn ac_020_18_selecting_disables_both_until_it_ends() {
        let mut s = snap(Status::Idle, false);
        s.region = region_state(RegionStatus::Valid, true, true);
        assert!(
            region_items(&build_menu(&s, true))
                .iter()
                .all(|(_, on)| !on)
        );
        s.region.selecting = false;
        assert!(
            region_items(&build_menu(&s, true))
                .iter()
                .all(|(_, on)| *on)
        );
    }

    #[test]
    fn ac_020_19_accelerators_shown_only_when_registered() {
        let mut s = snap(Status::Idle, false);
        s.region = region_state(RegionStatus::Valid, true, false);
        s.toggle_frame_accel = "CmdOrCtrl+Shift+H".into();
        s.clear_region_accel = "Alt+Shift+X".into();
        let on = region_items(&build_menu(&s, true));
        assert_eq!(on[0].0, "Ẩn khung vùng  (⌘⇧H)");
        assert_eq!(on[1].0, "Xoá vùng dịch  (⌥⇧X)");
        let win = region_items(&build_menu(&s, false));
        assert_eq!(win[0].0, "Ẩn khung vùng  (Ctrl+Shift+H)");
        // Unassigned or failed registration: the source passes "".
        s.toggle_frame_accel.clear();
        s.clear_region_accel.clear();
        let off = region_items(&build_menu(&s, true));
        assert_eq!(off[0].0, "Ẩn khung vùng");
        assert_eq!(off[1].0, "Xoá vùng dịch");
    }

    #[test]
    fn ac_030_56_ocr_only_menu_item_id_is_tray_ocr_only() {
        assert_eq!(MenuAction::ToggleOcrOnly.id(), "tray.ocr_only");
        assert_eq!(
            MenuAction::from_id("tray.ocr_only"),
            Some(MenuAction::ToggleOcrOnly)
        );
        assert_eq!(MenuAction::from_id(concat!("tray.", "oo")), None);
    }

    /// AC-040-04: a check item right under freeze / resume, `checked` follows the
    /// setting, a click flips it, the status line carries the suffix, the main
    /// window stays hidden.

    #[test]
    fn ac_040_04_menu_has_a_check_item_under_freeze_and_a_status_suffix() {
        for ocr_only in [false, true] {
            let mut s = snap(Status::Watching, true);
            s.ocr_only = ocr_only;
            s.ocr_only_accel = "CmdOrCtrl+Shift+J".into();
            let m = build_menu(&s, true);
            let hold = m
                .iter()
                .position(|e| {
                    matches!(
                        e,
                        MenuEntry::Action {
                            action: MenuAction::HoldTranslation,
                            ..
                        }
                    )
                })
                .unwrap();
            assert_eq!(
                m[hold + 1],
                MenuEntry::Check {
                    action: MenuAction::ToggleOcrOnly,
                    label: "Chỉ đọc chữ  (⌘⇧J)".into(),
                    checked: ocr_only,
                    enabled: true,
                }
            );
            let status = labels(&m)[0].clone();
            assert_eq!(status.ends_with(" · chỉ đọc chữ"), ocr_only, "{status}");
        }
        assert_eq!(
            MenuAction::from_id("tray.ocr_only"),
            Some(MenuAction::ToggleOcrOnly)
        );
        let (bg, ops, _) = background(MAC, BackgroundSettings::default(), true);
        ops.visible.store(false, Ordering::SeqCst);
        bg.perform(MenuAction::ToggleOcrOnly);
        assert_eq!(
            ops.log(),
            ["toggle_ocr_only"],
            "the main window is not shown"
        );
    }

    /// AC-040-30: while reading text only the tray's "Chép bản dịch" is greyed,
    /// "Chép gốc" stays.
    #[test]
    fn ac_040_30_copy_translation_is_greyed_in_ocr_only() {
        let mut s = snap(Status::Watching, true);
        s.copy = CopyAvailability {
            source: true,
            translation: true,
        };
        s.ocr_only = true;
        assert_eq!(
            copy_items(&build_menu(&s, true)),
            [
                ("Chép gốc".to_string(), true),
                ("Chép bản dịch".to_string(), false)
            ]
        );
    }

    fn copy_items(m: &[MenuEntry]) -> Vec<(String, bool)> {
        m.iter()
            .filter_map(|e| match e {
                MenuEntry::Action {
                    action: MenuAction::CopySource | MenuAction::CopyTranslation,
                    label,
                    enabled,
                } => Some((label.clone(), *enabled)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn ac_020_25_copy_items_come_right_after_start_and_float_before_the_separator() {
        for (status, running) in [(Status::Idle, false), (Status::Watching, true)] {
            let m = labels(&build_menu(&snap(status, running), true));
            let at = |l: &str| m.iter().position(|x| x.starts_with(l)).unwrap();
            let last_before = if running {
                at("Hiện cửa sổ nổi")
            } else {
                at("Chỉ đọc chữ") // SPEC-039 AC-039-55 freeze, then SPEC-040 AC-040-04
            };
            assert_eq!(at("Chép gốc"), last_before + 1);
            assert_eq!(at("Chép bản dịch"), last_before + 2);
            assert_eq!(m[last_before + 3], "-");
            assert_eq!(m[last_before + 4], "i:Model dịch: Qwen3-4B");
        }
    }

    #[test]
    fn ac_020_26_copy_accelerators_shown_only_when_registered() {
        let mut s = snap(Status::Idle, false);
        s.copy_source_accel = "CmdOrCtrl+Alt+Shift+O".into();
        s.copy_translation_accel = "CmdOrCtrl+Alt+Shift+T".into();
        let on = copy_items(&build_menu(&s, true));
        assert_eq!(on[0].0, "Chép gốc  (⌘⌥⇧O)");
        assert_eq!(on[1].0, "Chép bản dịch  (⌘⌥⇧T)");
        let win = copy_items(&build_menu(&s, false));
        assert_eq!(win[0].0, "Chép gốc  (Ctrl+Alt+Shift+O)");
        // Unassigned or failed registration -> the source passes "".
        s.copy_source_accel.clear();
        s.copy_translation_accel.clear();
        let off = copy_items(&build_menu(&s, true));
        assert_eq!(off[0].0, "Chép gốc");
        assert_eq!(off[1].0, "Chép bản dịch");
    }

    #[test]
    fn ac_020_27_copy_items_follow_the_availability_flags() {
        let mut s = snap(Status::Idle, false);
        let none = copy_items(&build_menu(&s, true));
        assert!(none.iter().all(|(_, on)| !on), "no result: both dimmed");
        s.copy = CopyAvailability {
            source: true,
            translation: false,
        };
        let streaming = copy_items(&build_menu(&s, true));
        assert_eq!([streaming[0].1, streaming[1].1], [true, false]);
        s.copy.translation = true;
        let done = copy_items(&build_menu(&s, true));
        assert!(done.iter().all(|(_, on)| *on));
    }

    #[test]
    fn ac_020_28_clicking_a_copy_item_runs_the_shared_copy_without_the_main_window() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        ops.visible.store(false, Ordering::SeqCst);
        bg.perform(MenuAction::CopySource);
        bg.perform(MenuAction::CopyTranslation);
        assert_eq!(ops.log(), ["copy:Source", "copy:Translation"]);
    }

    #[tokio::test]
    async fn ac_020_29_menu_rebuilds_only_when_copy_flags_change() {
        use crate::copy::LatestResult;
        struct LiveSource {
            latest: Arc<LatestResult>,
        }
        impl TraySource for LiveSource {
            fn snapshot(&self) -> TraySnapshot {
                let mut s = snap(Status::Watching, true);
                s.copy = self.latest.availability();
                s
            }
        }
        let latest = LatestResult::new();
        let host = Arc::new(FakeHost::default());
        let c = Arc::new(TrayController::new(
            host.clone(),
            Arc::new(LiveSource {
                latest: latest.clone(),
            }),
            Platform {
                mac: true,
                windows: false,
            },
        ));
        c.refresh();
        let follower = tokio::spawn(follow_copy_availability(latest.subscribe(), c.clone()));
        for i in 0..100u64 {
            latest.on_ocr(i, "猫", 1500);
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            // Streaming: nothing reaches LatestResult, so no rebuild.
            latest.on_done(i, "Mèo");
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
        }
        follower.abort();
        let n = host.menus.lock().unwrap().len();
        assert!(n <= 2 * 100 + 1, "{n} rebuilds");
        assert!(n > 1, "flags did change the menu");
        // Labels never carry the text.
        for m in host.menus.lock().unwrap().iter() {
            assert!(
                !labels(m)
                    .iter()
                    .any(|l| l.contains('猫') || l.contains("Mèo"))
            );
        }
    }

    struct NoSink;
    impl crate::update::UpdateSink for NoSink {
        fn status(&self, _: &crate::update::UpdateView) {}
    }
    struct NoGate;
    impl crate::update::Gate for NoGate {
        fn set_blocked(&self, _: bool) {}
    }

    #[test]
    fn ac_057_14_store_menu_has_no_update_item_and_stays_usable_with_a_required_policy_stored() {
        use crate::distribution::Distribution;
        use crate::update::{UpdateChecker, UpdateConfig};
        use flashtrans_protocol::{Version, VersionPolicy};
        // A policy stored by an NSIS run that blocks this version (shared data folder).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update-state.json");
        let policy = VersionPolicy {
            min_supported: Version::parse("9.0.0").unwrap(),
            ..VersionPolicy::default()
        };
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({ "policy": policy })).unwrap(),
        )
        .unwrap();
        let open = |dist| {
            UpdateChecker::open(
                UpdateConfig::new("https://example.invalid", "1.0.0", false)
                    .with_distribution(dist),
                &path,
                Arc::new(NoSink),
                Arc::new(NoGate),
            )
        };
        let item = |m: &[MenuEntry], a: MenuAction| {
            m.iter().find_map(|e| match e {
                MenuEntry::Action {
                    action, enabled, ..
                } if *action == a => Some(*enabled),
                _ => None,
            })
        };
        // Direct build: the stored policy blocks and the menu offers "Update".
        let mut s = snap(Status::Idle, false);
        s.update_required = update_required(&open(Distribution::Direct).view());
        let direct = build_menu(&s, true);
        assert_eq!(item(&direct, MenuAction::Update), Some(true));
        assert_eq!(item(&direct, MenuAction::SelectRegion), Some(false));
        // Store build: no "Update" item, nothing else switched off.
        s.update_required = update_required(&open(Distribution::Store).view());
        let store = build_menu(&s, true);
        assert_eq!(item(&store, MenuAction::Update), None);
        for a in [
            MenuAction::OpenMain,
            MenuAction::SelectRegion,
            MenuAction::ToggleTranslate,
            MenuAction::OpenSettings,
            MenuAction::Quit,
        ] {
            assert_eq!(item(&store, a), Some(true), "{a:?} stays on");
        }
    }

    #[test]
    fn ac_057_16_store_build_refuses_launch_at_login_and_the_tray_has_no_such_item() {
        use crate::distribution::Distribution;
        assert_eq!(
            launch_at_login_guard(Distribution::Store),
            Err("store_unsupported")
        );
        assert_eq!(launch_at_login_guard(Distribution::Direct), Ok(()));
        // The tray never had an "open at login" item.
        let ids = [
            MenuAction::OpenMain,
            MenuAction::SelectRegion,
            MenuAction::ToggleFrame,
            MenuAction::ClearRegion,
            MenuAction::ToggleTranslate,
            MenuAction::HoldTranslation,
            MenuAction::ToggleOcrOnly,
            MenuAction::ShowFloat,
            MenuAction::CopySource,
            MenuAction::CopyTranslation,
            MenuAction::OpenSettings,
            MenuAction::Update,
            MenuAction::Quit,
        ]
        .map(MenuAction::id);
        assert!(
            ids.iter()
                .all(|i| !i.contains("login") && !i.contains("autostart"))
        );
        // The IPC command refuses before it touches the plugin.
        let src = include_str!("tauri_tray.rs");
        let f = &src[src.find("pub fn background_set_launch_at_login").unwrap()..];
        assert!(
            f.find("launch_at_login_guard").unwrap() < f.find("app.autolaunch()").unwrap(),
            "guard first"
        );
    }

    #[test]
    fn ac_020_24_required_update_keeps_region_items_clickable() {
        let mut s = snap(Status::Idle, false);
        s.update_required = true;
        s.region = region_state(RegionStatus::Valid, true, false);
        let items = region_items(&build_menu(&s, true));
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|(_, on)| *on));
        // ... while selecting / translating stay off.
        let menu = build_menu(&s, true);
        assert!(menu.iter().any(|e| matches!(
            e,
            MenuEntry::Action {
                action: MenuAction::SelectRegion,
                enabled: false,
                ..
            }
        )));
    }

    #[test]
    fn ac_020_23_paused_icon_after_region_removed_and_start_stays_clickable() {
        let mut s = snap(Status::Paused, false);
        s.pipeline.reason = Some("no_region".into());
        assert_eq!(TrayState::from_pipeline(&s.pipeline), TrayState::Paused);
        let start_enabled = build_menu(&s, true).iter().any(|e| {
            matches!(
                e,
                MenuEntry::Action {
                    action: MenuAction::ToggleTranslate,
                    enabled: true,
                    ..
                }
            )
        });
        assert!(start_enabled);
    }

    #[test]
    fn ac_020_05_windows_left_click_toggles_window_others_do_nothing() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        bg.on_tray_left_click();
        assert_eq!(ops.log(), ["hide_main"]);
        bg.on_tray_left_click();
        assert_eq!(ops.log(), ["hide_main", "show_main"]);
        for p in [MAC, LINUX] {
            let (bg, ops, _) = background(p, BackgroundSettings::default(), true);
            bg.on_tray_left_click();
            assert!(ops.log().is_empty());
        }
    }

    // ------------------------------------------------------------ background

    #[test]
    fn ac_020_06_close_hides_and_notifies_once() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        assert_eq!(bg.on_close_requested(), CloseOutcome::Hidden);
        assert_eq!(ops.log(), ["hide_main", "notify"]);
        ops.visible.store(true, Ordering::SeqCst);
        assert_eq!(bg.on_close_requested(), CloseOutcome::Hidden);
        // Second time: hidden again, no second notification, nothing shut down.
        assert_eq!(ops.log(), ["hide_main", "notify", "hide_main"]);
        assert!(!bg.is_quitting());
        // The implicit "last window closed" exit is prevented.
        assert!(bg.should_prevent_exit(None));
    }

    #[test]
    fn ac_020_07_quit_stops_services_and_exits() {
        // From the menu / ⌘Q.
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        bg.perform(MenuAction::Quit);
        assert_eq!(ops.log(), ["exit"]);
        assert!(bg.is_quitting());
        assert!(
            !bg.should_prevent_exit(None),
            "an exit already in progress goes through"
        );
        // Closing the window with background mode off quits.
        let off = BackgroundSettings {
            run_in_background: false,
            ..Default::default()
        };
        let (bg, ops, _) = background(WIN, off, true);
        assert_eq!(bg.on_close_requested(), CloseOutcome::Quit);
        assert_eq!(ops.log(), ["exit"]);
        // An explicit exit code (⌘Q) is never prevented, and cleanup still runs.
        let (bg, ops, _) = background(MAC, BackgroundSettings::default(), true);
        assert!(!bg.should_prevent_exit(Some(0)));
        bg.on_exit();
        assert_eq!(ops.log(), ["shutdown"]);
    }

    #[test]
    fn ac_020_08_macos_dock_icon_follows_window_visibility() {
        let (bg, ops, cfg) = background(MAC, BackgroundSettings::default(), true);
        bg.on_close_requested();
        assert_eq!(ops.log(), ["hide_main", "dock:false", "notify"]);
        bg.show_main();
        assert_eq!(&ops.log()[3..], ["dock:true", "show_main"]);
        // Option off: the Dock icon stays.
        cfg.0.lock().unwrap().hide_dock_icon = false;
        bg.hide_main();
        assert_eq!(&ops.log()[5..], ["hide_main"]);
        // Toggling the option while hidden re-applies it.
        cfg.0.lock().unwrap().hide_dock_icon = true;
        bg.on_settings_changed();
        assert_eq!(ops.log().last().unwrap(), "dock:false");
        // Other systems never touch the Dock.
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        bg.on_close_requested();
        bg.show_main();
        assert!(ops.log().iter().all(|l| !l.starts_with("dock")));
    }

    #[test]
    fn ac_020_08_dock_click_reopens_window() {
        let (bg, ops, _) = background(MAC, BackgroundSettings::default(), true);
        bg.on_reopen(false);
        assert_eq!(ops.log(), ["dock:true", "show_main"]);
    }

    #[test]
    fn ac_020_08_dock_click_reopens_window_while_region_windows_are_visible() {
        // the region frame / result window make macOS report visible
        // windows, yet the hidden main window must come back.
        let (bg, ops, _) = background(MAC, BackgroundSettings::default(), true);
        bg.on_reopen(true);
        assert_eq!(ops.log(), ["dock:true", "show_main"]);
    }

    #[test]
    fn ac_020_10_autostart_launch_stays_hidden() {
        let auto = vec![AUTOSTART_ARG.to_string()];
        assert!(should_start_hidden(&auto, true, false));
        // Normal launch shows the window.
        assert!(!should_start_hidden(&[], true, false));
        // A required update must be visible.
        assert!(!should_start_hidden(&auto, true, true));
        // Without a tray nobody could bring the window back.
        assert!(!should_start_hidden(&auto, false, false));
    }

    #[test]
    fn ac_020_11_second_instance_shows_running_window() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        bg.hide_main();
        bg.on_second_instance();
        assert_eq!(ops.log(), ["hide_main", "show_main"]);
    }

    #[test]
    fn ac_020_12_required_update_disables_actions_and_offers_update() {
        let mut s = snap(Status::Idle, false);
        s.update_required = true;
        let menu = build_menu(&s, true);
        let enabled = |a: MenuAction| {
            menu.iter().find_map(|e| match e {
                MenuEntry::Action {
                    action, enabled, ..
                } if *action == a => Some(*enabled),
                _ => None,
            })
        };
        assert_eq!(enabled(MenuAction::SelectRegion), Some(false));
        assert_eq!(enabled(MenuAction::ToggleTranslate), Some(false));
        assert_eq!(enabled(MenuAction::Update), Some(true));
        assert_eq!(enabled(MenuAction::Quit), Some(true));
        assert!(labels(&menu).contains(&"Cập nhật FlashTransAI…".to_string()));
        // And not offered otherwise.
        assert_eq!(enabled(MenuAction::Update), Some(true));
        assert_eq!(
            build_menu(&snap(Status::Idle, false), true)
                .iter()
                .filter(|e| matches!(
                    e,
                    MenuEntry::Action {
                        action: MenuAction::Update,
                        ..
                    }
                ))
                .count(),
            0
        );
    }

    #[test]
    fn ac_020_13_without_tray_closing_the_window_quits() {
        let (bg, ops, _) = background(LINUX, BackgroundSettings::default(), false);
        assert!(!bg.tray_available());
        assert!(!bg.stays_in_background());
        assert_eq!(bg.on_close_requested(), CloseOutcome::Quit);
        assert_eq!(ops.log(), ["exit"]);
        assert!(!bg.should_prevent_exit(None));
    }

    #[test]
    fn ac_020_09_autostart_reconcile_follows_the_os() {
        // The OS is the source of truth: the stored flag is overwritten at startup.
        assert_eq!(tauri_tray::reconcile_autostart(false, true), Some(true));
        assert_eq!(tauri_tray::reconcile_autostart(true, false), Some(false));
        assert_eq!(tauri_tray::reconcile_autostart(true, true), None);
    }

    #[test]
    fn ac_020_14_background_settings_defaults_and_old_files() {
        let d = BackgroundSettings::default();
        assert!(d.run_in_background);
        assert!(!d.launch_at_login);
        assert!(d.hide_dock_icon);
        // A settings file written before SPEC-020 has no `background` key.
        let old: Settings = serde_json::from_str(r#"{"translate":{"target":"ja"}}"#).unwrap();
        assert_eq!(old.background, d);
        let partial: Settings =
            serde_json::from_str(r#"{"background":{"launch_at_login":true}}"#).unwrap();
        assert!(partial.background.launch_at_login && partial.background.run_in_background);
    }
    // ---------------------------------------------------------------- SPEC-039

    fn hold_item(m: &[MenuEntry]) -> (String, bool) {
        m.iter()
            .find_map(|e| match e {
                MenuEntry::Action {
                    action: MenuAction::HoldTranslation,
                    label,
                    enabled,
                } => Some((label.clone(), *enabled)),
                _ => None,
            })
            .expect("the freeze item is always in the menu")
    }

    #[test]
    fn ac_039_55_menu_has_the_freeze_item_right_under_start_in_three_states() {
        // Can freeze.
        let mut s = snap(Status::Watching, true);
        s.can_hold = true;
        s.hold_accel = "CmdOrCtrl+Alt+Shift+G".into();
        let m = build_menu(&s, true);
        let l = labels(&m);
        let at = l
            .iter()
            .position(|x| x.starts_with("Tạm dừng dịch"))
            .unwrap();
        assert_eq!(
            l[at + 1],
            "Đóng băng bản dịch  (⌘⌥⇧G)",
            "accelerator, AC-020-26"
        );
        assert!(hold_item(&m).1);
        // Nothing to freeze yet: same label, disabled.
        let mut s = snap(Status::Watching, true);
        s.can_hold = false;
        let m = build_menu(&s, true);
        assert_eq!(hold_item(&m), ("Đóng băng bản dịch".to_string(), false));
        // Frozen: "Dịch tiếp", enabled; start / pause item reads "Tạm dừng".
        let m = build_menu(&snap(Status::Held, false), true);
        assert_eq!(hold_item(&m), ("Dịch tiếp".to_string(), true));
        let l = labels(&m);
        assert!(l.iter().any(|x| x.starts_with("Tạm dừng dịch")));
        // The status line and the icon.
        assert_eq!(l[0], "i:● Đang đóng băng bản dịch");
        assert_eq!(
            TrayState::from_pipeline(&state(Status::Held, false)),
            TrayState::Held
        );
        for template in [true, false] {
            let held = icons::render(TrayState::Held, template);
            let paused = icons::render(TrayState::Paused, template);
            assert_eq!(held.rgba, paused.rgba, "the pause icon, no new image");
        }
        // The overlay mode has no float item, except while frozen (AC-039-44).
        let mut s = snap(Status::Watching, true);
        s.display = DisplayMode::Overlay;
        assert!(!labels(&build_menu(&s, true)).contains(&"Hiện cửa sổ nổi".to_string()));
        let mut s = snap(Status::Held, false);
        s.display = DisplayMode::Overlay;
        assert!(labels(&build_menu(&s, true)).contains(&"Hiện cửa sổ nổi".to_string()));
    }

    #[test]
    fn ac_039_55_clicking_the_item_asks_for_the_freeze_toggle_only() {
        let (bg, ops, _) = background(MAC, BackgroundSettings::default(), true);
        bg.perform(MenuAction::HoldTranslation);
        assert_eq!(ops.log(), ["hold_translation"]);
        assert_eq!(
            MenuAction::from_id("tray.hold"),
            Some(MenuAction::HoldTranslation)
        );
    }

    /// AC-039-56: 100 results rebuild the menu at most twice each (the flag turns on
    /// and off), never for a streamed chunk, and no label carries text.
    #[tokio::test(start_paused = true)]
    async fn ac_039_56_freeze_item_rebuilds_only_when_can_hold_changes() {
        use crate::copy::LatestResult;
        struct LiveSource {
            latest: Arc<LatestResult>,
        }
        impl TraySource for LiveSource {
            fn snapshot(&self) -> TraySnapshot {
                let mut s = snap(Status::Watching, true);
                s.copy = self.latest.availability();
                s.can_hold = s.copy.source;
                s
            }
        }
        let latest = LatestResult::new();
        let host = Arc::new(FakeHost::default());
        let c = Arc::new(TrayController::new(
            host.clone(),
            Arc::new(LiveSource {
                latest: latest.clone(),
            }),
            MAC,
        ));
        c.refresh();
        let follower = tokio::spawn(follow_copy_availability(latest.subscribe(), c.clone()));
        for i in 0..100u64 {
            latest.on_ocr(i, "GIU_BAN_DICH_MOI_日本語_839", 1500);
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            latest.on_done(i, "bản dịch");
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
        }
        follower.abort();
        let menus = host.menus.lock().unwrap().clone();
        assert!(menus.len() <= 2 * 100 + 1, "{} rebuilds", menus.len());
        assert!(
            menus.iter().any(|m| hold_item(m).1),
            "the item became enabled"
        );
        for m in &menus {
            assert!(!labels(m).iter().any(|l| l.contains("GIU_BAN_DICH")));
        }
    }

    #[test]
    fn ac_039_76_closing_the_main_window_never_touches_a_frozen_translation() {
        let (bg, ops, _) = background(WIN, BackgroundSettings::default(), true);
        assert_eq!(bg.on_close_requested(), CloseOutcome::Hidden);
        let log = ops.log();
        assert!(
            !log.iter()
                .any(|l| l.contains("toggle_translate") || l.contains("hold_translation")),
            "{log:?}"
        );
    }
}
