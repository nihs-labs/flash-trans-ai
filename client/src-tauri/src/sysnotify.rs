//! System notifications (SPEC-020 AC "vẫn chạy nền", SPEC-025 AC-025-19, SPEC-005 AC-005-29).
//!
//! macOS: `tauri-plugin-notification` goes through `notify-rust` → `mac-notification-sys`, which
//! posts with the deprecated `NSUserNotificationCenter`. On macOS 26 those notifications are never
//! delivered (no banner, no permission prompt, the app never shows up under System Settings >
//! Notifications). Inside an `.app` bundle we therefore post with
//! `UNUserNotificationCenter`: ask for permission once, then add the request. A delegate lets the
//! banner show even while FlashTransAI is the active app (it usually is: the background notice
//! fires right after the user closes the main window).
//! Outside a bundle (`cargo run`, tests, `pnpm tauri dev`, whose embedded Info.plist has no
//! `CFBundleIdentifier`) `UNUserNotificationCenter` aborts the process, so the plugin path is kept
//! there. Do not add a `CFBundleIdentifier` to a dev Info.plist without revisiting this check.
//! Windows / Linux keep using the plugin.
//!
//! Known limitation (observed 2026-12-02 on macOS 26, not yet verified on a signed build):
//! ad-hoc / linker-signed builds — dev builds and the `-unsigned` macOS release (SPEC-022) — get
//! `UNErrorDomain` 1 "Notifications are not allowed for this application" from
//! `requestAuthorization` with no prompt, so they cannot show any notification (the old plugin
//! path could not either). Banners need a build signed with an Apple Development or Developer ID
//! certificate. The refusal is logged once as `[notify] system notifications not allowed: …`.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt as _;

/// How a notification is posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// `UNUserNotificationCenter` (macOS, running from an app bundle).
    UserNotifications,
    /// `tauri-plugin-notification`.
    Plugin,
}

/// Picks the backend: `UNUserNotificationCenter` needs a bundle identifier, which only an app
/// launched from its `.app` bundle has.
pub fn backend_for(is_macos: bool, bundle_id: Option<&str>) -> Backend {
    match (is_macos, bundle_id) {
        (true, Some(id)) if !id.trim().is_empty() => Backend::UserNotifications,
        _ => Backend::Plugin,
    }
}

/// Shows a system notification; nothing panics. Plugin errors are returned for the caller to log.
/// On macOS (bundle) the request is asynchronous: it returns `Ok` at once and a later refusal or
/// failure is logged here as `[notify] …`.
pub fn show(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if backend_for(true, macos::bundle_id().as_deref()) == Backend::UserNotifications {
            macos::show(title, body);
            return Ok(());
        }
    }
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString, NSUUID};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
        UNNotificationPresentationOptions, UNNotificationRequest, UNUserNotificationCenter,
        UNUserNotificationCenterDelegate,
    };

    define_class!(
        // SAFETY: NSObject has no subclassing requirements; the class has no ivars.
        #[unsafe(super(NSObject))]
        #[name = "FTNotificationPresenter"]
        struct Presenter;

        unsafe impl NSObjectProtocol for Presenter {}

        unsafe impl UNUserNotificationCenterDelegate for Presenter {
            /// Show the banner even while FlashTransAI is the active app.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                completion_handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }
        }
    );

    impl Presenter {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: plain `init` of an NSObject subclass without ivars.
            unsafe { msg_send![super(this), init] }
        }
    }

    pub(super) fn bundle_id() -> Option<String> {
        NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|s| s.to_string())
    }

    static DELEGATE: Once = Once::new();
    /// "Not allowed" is logged once per run, not on every notification.
    static NOT_ALLOWED_LOGGED: AtomicBool = AtomicBool::new(false);

    fn center() -> Retained<UNUserNotificationCenter> {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        // Set lazily: enough for `willPresent`. A click handler (`didReceiveNotificationResponse`)
        // would need the delegate set before the app finishes launching.
        DELEGATE.call_once(|| {
            let presenter = Presenter::new();
            center.setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
            // The center keeps a weak reference: keep the delegate for the app's lifetime.
            std::mem::forget(presenter);
        });
        center
    }

    /// Asks for permission (macOS shows the prompt only the first time) and posts the request.
    pub(super) fn show(title: &str, body: &str) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        let id = NSUUID::new().UUIDString();
        let request =
            UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        let request = std::sync::Mutex::new(Some(request));
        let done = RcBlock::new(move |granted: Bool, err: *mut NSError| {
            let Some(request) = request.lock().ok().and_then(|mut r| r.take()) else {
                return;
            };
            if !granted.as_bool() {
                if NOT_ALLOWED_LOGGED.swap(true, Ordering::Relaxed) {
                    return;
                }
                // SAFETY: `err` is either null or a valid NSError for the duration of the call.
                let why = unsafe { err.as_ref() }.map(|e| e.localizedDescription().to_string());
                eprintln!(
                    "[notify] system notifications not allowed{}",
                    why.map(|w| format!(": {w}")).unwrap_or_default()
                );
                return;
            }
            let added = RcBlock::new(|err: *mut NSError| {
                // SAFETY: as above.
                if let Some(e) = unsafe { err.as_ref() } {
                    eprintln!("[notify] could not post: {}", e.localizedDescription());
                }
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .addNotificationRequest_withCompletionHandler(&request, Some(&added));
        });
        // Cheap once the user has decided: macOS answers from the stored setting without a prompt.
        center().requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &done,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flas_239_macos_bundle_uses_user_notifications() {
        assert_eq!(
            backend_for(true, Some("io.github.nihs-labs.flashtransai")),
            Backend::UserNotifications
        );
    }

    #[test]
    fn flas_239_no_bundle_or_other_os_uses_plugin() {
        assert_eq!(backend_for(true, None), Backend::Plugin);
        assert_eq!(backend_for(true, Some("  ")), Backend::Plugin);
        assert_eq!(
            backend_for(false, Some("io.github.nihs-labs.flashtransai")),
            Backend::Plugin
        );
        assert_eq!(backend_for(false, None), Backend::Plugin);
    }
}
