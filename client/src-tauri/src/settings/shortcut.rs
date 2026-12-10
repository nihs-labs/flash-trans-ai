//! Keyboard accelerators ("CmdOrCtrl+Shift+E") and the host that registers them
//! globally (SPEC-008 AC-08, SPEC-001 AC-05/13).

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShortcutAction {
    SelectRegion,
    ToggleTranslate,
    /// Hide / show the region frame (SPEC-008 AC-008-14).
    ToggleFrame,
    /// Clear the translation region (SPEC-008 AC-008-14).
    ClearRegion,
    /// Copy the latest original (OCR) text (SPEC-008 AC-008-21, SPEC-005 AC-005-27).
    CopySource,
    /// Copy the latest finished translation (AC-008-21).
    CopyTranslation,
    /// Open the context popup on the frame (SPEC-038 AC-038-91).
    EditContext,
    /// Freeze / resume the translation (SPEC-039 AC-039-57).
    HoldTranslation,
    /// Turn "read text only" on / off (SPEC-040 AC-040-05).
    ToggleOcrOnly,
    /// Switch to pinned region `1..=9` (SPEC-009 AC-009-08).
    SwitchRegion(u8),
}

/// Pinned-region slots with a shortcut (AC-009-07: at most 9 regions).
pub const PINNED_SLOTS: u8 = 9;

impl ShortcutAction {
    /// Every action that can own a global shortcut.
    pub fn all() -> impl Iterator<Item = ShortcutAction> {
        [
            ShortcutAction::SelectRegion,
            ShortcutAction::ToggleTranslate,
            ShortcutAction::ToggleFrame,
            ShortcutAction::ClearRegion,
            ShortcutAction::CopySource,
            ShortcutAction::CopyTranslation,
            ShortcutAction::EditContext,
            ShortcutAction::HoldTranslation,
            ShortcutAction::ToggleOcrOnly,
        ]
        .into_iter()
        .chain((1..=PINNED_SLOTS).map(ShortcutAction::SwitchRegion))
    }

    /// Wire name: `select_region`, `toggle_translate`, `switch_region_3`.
    pub fn name(self) -> String {
        match self {
            ShortcutAction::SelectRegion => "select_region".into(),
            ShortcutAction::ToggleTranslate => "toggle_translate".into(),
            ShortcutAction::ToggleFrame => "toggle_frame".into(),
            ShortcutAction::ClearRegion => "clear_region".into(),
            ShortcutAction::CopySource => "copy_source".into(),
            ShortcutAction::CopyTranslation => "copy_translation".into(),
            ShortcutAction::EditContext => "edit_context".into(),
            ShortcutAction::HoldTranslation => "hold_translation".into(),
            ShortcutAction::ToggleOcrOnly => "toggle_ocr_only".into(),
            ShortcutAction::SwitchRegion(n) => format!("switch_region_{n}"),
        }
    }
}

impl Serialize for ShortcutAction {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

/// Fixed accelerator of pinned slot `n` (AC-009-08): ⌘⌥n / Ctrl+Alt+n.
pub fn pinned_accelerator(n: u8) -> String {
    format!("CmdOrCtrl+Alt+{n}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Modifier {
    CmdOrCtrl,
    Ctrl,
    Alt,
    Shift,
    Super,
}

/// A normalized accelerator: a set of modifiers plus exactly one key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Accelerator {
    modifiers: BTreeSet<Modifier>,
    key: String,
}

fn parse_key(token: &str) -> Option<String> {
    let upper = token.to_ascii_uppercase();
    let named = [
        "SPACE",
        "TAB",
        "ENTER",
        "BACKSPACE",
        "DELETE",
        "INSERT",
        "HOME",
        "END",
        "PAGEUP",
        "PAGEDOWN",
        "UP",
        "DOWN",
        "LEFT",
        "RIGHT",
        "MINUS",
        "EQUAL",
        "COMMA",
        "PERIOD",
        "SLASH",
        "BACKQUOTE",
        "SEMICOLON",
        "QUOTE",
        "BRACKETLEFT",
        "BRACKETRIGHT",
        "BACKSLASH",
    ];
    let is_char = upper.len() == 1 && upper.chars().all(|c| c.is_ascii_alphanumeric());
    let is_fn = upper
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    (is_char || is_fn || named.contains(&upper.as_str())).then_some(upper)
}

impl Accelerator {
    /// `CmdOrCtrl` replaced by the platform's real modifier (⌘ on macOS, Ctrl
    /// elsewhere), so `Ctrl+Alt+1` on Windows equals `CmdOrCtrl+Alt+1`.
    pub fn resolved(&self, mac: bool) -> Accelerator {
        let modifiers = self
            .modifiers
            .iter()
            .map(|m| match m {
                Modifier::CmdOrCtrl if mac => Modifier::Super,
                Modifier::CmdOrCtrl => Modifier::Ctrl,
                m => *m,
            })
            .collect();
        Accelerator {
            modifiers,
            key: self.key.clone(),
        }
    }
}

/// Why an accelerator text could not be read (SPEC-030: the UI words it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutParseError {
    /// More than one non-modifier key.
    OneKey,
    /// A key this app cannot register.
    BadKey(String),
    /// Only modifiers.
    NoKey,
    /// A key without any modifier.
    NeedModifier,
}

impl ShortcutParseError {
    pub fn code(&self) -> crate::i18n::ErrorCode {
        use crate::i18n::ErrorCode;
        match self {
            ShortcutParseError::OneKey => ErrorCode::ShortcutOneKey,
            ShortcutParseError::BadKey(_) => ErrorCode::ShortcutBadKey,
            ShortcutParseError::NoKey => ErrorCode::ShortcutNoKey,
            ShortcutParseError::NeedModifier => ErrorCode::ShortcutNeedModifier,
        }
    }
}

impl fmt::Display for ShortcutParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShortcutParseError::OneKey => write!(f, "only one main key is allowed"),
            ShortcutParseError::BadKey(t) => write!(f, "unsupported key: {t:?}"),
            ShortcutParseError::NoKey => write!(f, "the main key is missing"),
            ShortcutParseError::NeedModifier => {
                write!(f, "at least one modifier key is required")
            }
        }
    }
}

impl FromStr for Accelerator {
    type Err = ShortcutParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut modifiers = BTreeSet::new();
        let mut key = None;
        for token in s.split('+').map(str::trim) {
            let m = match token.to_ascii_lowercase().as_str() {
                "cmdorctrl" | "commandorcontrol" | "cmdorcontrol" | "commandorctrl" => {
                    Some(Modifier::CmdOrCtrl)
                }
                "ctrl" | "control" => Some(Modifier::Ctrl),
                "alt" | "option" => Some(Modifier::Alt),
                "shift" => Some(Modifier::Shift),
                "super" | "cmd" | "command" | "meta" => Some(Modifier::Super),
                _ => None,
            };
            if let Some(m) = m {
                modifiers.insert(m);
                continue;
            }
            if key.is_some() {
                return Err(ShortcutParseError::OneKey);
            }
            key = Some(
                parse_key(token).ok_or_else(|| ShortcutParseError::BadKey(token.to_string()))?,
            );
        }
        let key = key.ok_or(ShortcutParseError::NoKey)?;
        if modifiers.is_empty() {
            return Err(ShortcutParseError::NeedModifier);
        }
        Ok(Self { modifiers, key })
    }
}

impl fmt::Display for Accelerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for m in &self.modifiers {
            let name = match m {
                Modifier::CmdOrCtrl => "CmdOrCtrl",
                Modifier::Ctrl => "Ctrl",
                Modifier::Alt => "Alt",
                Modifier::Shift => "Shift",
                Modifier::Super => "Super",
            };
            write!(f, "{name}+")?;
        }
        f.write_str(&self.key)
    }
}

/// Registers accelerators with the OS. The Tauri implementation lives in
/// `crate::app_shortcuts`; tests use a fake.
pub trait ShortcutHost: Send + Sync {
    fn register(&self, action: ShortcutAction, accelerator: &str) -> Result<(), String>;
    fn unregister(&self, accelerator: &str);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutIssue {
    pub action: ShortcutAction,
    pub accelerator: String,
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_008_08_accelerator_requires_modifier_and_one_key() {
        assert!("CmdOrCtrl+Shift+E".parse::<Accelerator>().is_ok());
        assert!("Alt+F5".parse::<Accelerator>().is_ok());
        assert!("ctrl+shift+space".parse::<Accelerator>().is_ok());
        for bad in ["E", "Shift", "Ctrl+Shift", "Ctrl+E+F", "Ctrl+Ä", ""] {
            assert!(
                bad.parse::<Accelerator>().is_err(),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn ac_008_08_accelerators_compare_normalized() {
        let a: Accelerator = "Shift+CmdOrCtrl+e".parse().unwrap();
        let b: Accelerator = "CommandOrControl+Shift+E".parse().unwrap();
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "CmdOrCtrl+Shift+E");
    }

    #[test]
    fn ac_009_08_switch_region_actions_and_accelerators() {
        let all: Vec<_> = ShortcutAction::all().collect();
        assert_eq!(all.len(), 18); // SPEC-039 hold_translation, SPEC-040 toggle_ocr_only
        assert_eq!(
            serde_json::to_value(ShortcutAction::SwitchRegion(3)).unwrap(),
            serde_json::json!("switch_region_3")
        );
        assert_eq!(
            serde_json::to_value(ShortcutAction::SelectRegion).unwrap(),
            serde_json::json!("select_region")
        );
        let a: Accelerator = pinned_accelerator(1).parse().unwrap();
        assert_eq!(a.to_string(), "CmdOrCtrl+Alt+1");
    }
}
