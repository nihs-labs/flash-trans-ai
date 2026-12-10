//! Titles of the app's windows in the UI language (SPEC-030 AC-030-26).
//!
//! A window gets its title from the `window.*` keys when it is created, and
//! every open window is retitled when `appearance.ui_language` changes. The
//! app name `FlashTransAI` is not translated.

use tauri::{AppHandle, Listener, Manager};

use crate::i18n::{UiLang, tr};
use crate::settings::SettingsStore;

/// Key of the title a window label uses; `None` = the window has no fixed title
/// (the main window keeps the name from `tauri.conf.json`).
pub fn title_key(label: &str) -> Option<&'static str> {
    match label {
        crate::float_window::FLOAT_LABEL => Some("window.float"),
        crate::overlay::OVERLAY_LABEL => Some("window.overlay"),
        crate::region::toolbar::TOOLBAR_LABEL => Some("window.region_controls"),
        crate::region::tooltip::TOOLTIP_LABEL => Some("window.tooltip"),
        "region-frame" => Some("window.region_frame"),
        crate::region::context_button::BUTTON_LABEL
        | crate::region::context_button::POPUP_LABEL => Some("window.context"),
        l if l.starts_with("selector-") => Some("window.selector"),
        _ => None,
    }
}

/// `(label, title)` for each of `labels` that has a translated title.
pub fn titles_for<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    lang: UiLang,
) -> Vec<(&'a str, String)> {
    labels
        .into_iter()
        .filter_map(|l| title_key(l).map(|k| (l, tr(lang, k, &[]))))
        .collect()
}

/// Language the app is currently set to.
pub fn current_lang(app: &AppHandle) -> UiLang {
    app.try_state::<SettingsStore>()
        .map(|s| s.get().appearance.ui_language)
        .unwrap_or_default()
}

/// Title for a new window.
pub fn window_title(app: &AppHandle, key: &str) -> String {
    tr(current_lang(app), key, &[])
}

/// Sets the title of every open window again.
pub fn retitle_all(app: &AppHandle) {
    let lang = current_lang(app);
    let windows = app.webview_windows();
    for (label, title) in titles_for(windows.keys().map(String::as_str), lang) {
        if let Some(w) = windows.get(label) {
            let _ = w.set_title(&title);
        }
    }
}

/// Follows `settings://changed`: open windows get the new language's titles.
pub fn install(app: &AppHandle) {
    let handle = app.clone();
    // Titles are only set again when the language really changed (not on every setting).
    let applied = std::sync::Mutex::new(current_lang(app));
    app.listen(crate::settings_commands::EVENT_CHANGED, move |_| {
        let now = current_lang(&handle);
        let mut last = applied.lock().unwrap_or_else(|p| p.into_inner());
        if *last != now {
            *last = now;
            retitle_all(&handle);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_030_26_titles_follow_the_language_and_keep_the_app_name() {
        let labels = ["result-float", "main", "selector-1-0", "region-frame"];
        let ja = titles_for(labels, UiLang::Ja);
        assert_eq!(ja.len(), 3, "main has no fixed title");
        assert!(ja.iter().all(|(_, t)| t.starts_with("FlashTransAI")));
        let en = titles_for(labels, UiLang::En);
        assert_eq!(
            en[0],
            ("result-float", "FlashTransAI — translation".to_string())
        );
        assert_ne!(ja[0].1, en[0].1);
    }

    #[test]
    fn ac_030_26_every_window_title_key_exists_in_all_sets() {
        for key in [
            "window.float",
            "window.overlay",
            "window.region_controls",
            "window.selector",
            "window.region_frame",
            "window.context",
        ] {
            for lang in UiLang::ALL {
                assert!(
                    crate::i18n::raw(lang, key).is_some(),
                    "{key} {}",
                    lang.code()
                );
            }
        }
    }
}
