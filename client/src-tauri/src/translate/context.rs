//! User translation context (SPEC-004 AC-07..09, AC-12): a short note telling
//! the model what the user is looking at, plus quick presets and history.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

pub const MAX_CONTEXT_CHARS: usize = 500;
const MAX_RECENT: usize = 10;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub text: &'static str,
}

/// Quick presets (AC-004-07). Users edit the filled text freely.
pub const PRESETS: [Preset; 4] = [
    Preset {
        id: "subtitles",
        label: "Phụ đề phim",
        text: "Phụ đề phim / anime. Dịch tự nhiên như lời thoại, ngắn gọn, giữ cảm xúc và cách xưng hô phù hợp giữa các nhân vật.",
    },
    Preset {
        id: "game",
        label: "Game",
        text: "Chữ trong game (hội thoại, menu, nhiệm vụ). Giữ nguyên tên nhân vật, tên kỹ năng và vật phẩm; nhãn menu dịch ngắn gọn.",
    },
    Preset {
        id: "tech",
        label: "Tài liệu kỹ thuật / IT",
        text: "Tài liệu kỹ thuật phần mềm. Giữ nguyên tên biến, lệnh, đường dẫn, tên API; dùng thuật ngữ IT thông dụng của Việt Nam.",
    },
    Preset {
        id: "uiux",
        label: "Thiết kế giao diện (UI/UX)",
        text: "Tài liệu thiết kế giao diện / màn hình phần mềm. Nhãn nút và tiêu đề dịch ngắn gọn; giữ nguyên tên trường dữ liệu và mã màn hình.",
    },
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextState {
    pub text: String,
    /// Last used contexts, newest first (AC-004-09).
    #[serde(default)]
    pub recent: Vec<String>,
}

pub struct ContextStore {
    path: PathBuf,
    inner: Mutex<ContextState>,
}

impl ContextStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let state = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Mutex::new(state),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ContextState> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self) -> ContextState {
        self.lock().clone()
    }

    /// The text sent to the model ("" = none).
    pub fn text(&self) -> String {
        self.lock().text.clone()
    }

    /// Saves a new context. The previous non-empty one moves into `recent`.
    pub fn set(&self, text: &str) -> Result<ContextState> {
        let text = text.trim().to_string();
        if text.chars().count() > MAX_CONTEXT_CHARS {
            return Err(CoreError::Translate(format!(
                "ngữ cảnh tối đa {MAX_CONTEXT_CHARS} ký tự"
            )));
        }
        let mut g = self.lock();
        if g.text == text {
            return Ok(g.clone());
        }
        // Built on a copy: memory changes only once the file is written, so a
        // failed save leaves the old context in use and the next save of the
        // same text tries the disk again instead of reporting "unchanged"
        // (AC-038-52, 53).
        let mut next = g.clone();
        let old = std::mem::replace(&mut next.text, text.clone());
        // Saves happen while typing (500 ms debounce): an edit of the same
        // context (one is a prefix of the other) replaces it in `recent`
        // instead of filling the list with half-typed versions.
        let related = |a: &str, b: &str| a.starts_with(b) || b.starts_with(a);
        if !old.is_empty() && !related(&old, &text) {
            next.recent.retain(|r| r != &old);
            next.recent.insert(0, old);
        }
        if !text.is_empty() {
            next.recent.retain(|r| r != &text && !related(r, &text));
            next.recent.insert(0, text);
        }
        next.recent.truncate(MAX_RECENT);
        // The lock is held across the (small) write so two saves cannot
        // interleave memory and disk.
        write_json(&self.path, &next)?;
        *g = next.clone();
        Ok(next)
    }
}

pub(crate) fn write_json<T: Serialize>(path: &std::path::Path, value: &T) -> Result<()> {
    let io = |e: std::io::Error| CoreError::Translate(e.to_string());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let json = serde_json::to_vec_pretty(value).map_err(|e| CoreError::Translate(e.to_string()))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, json).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_004_07_four_presets_with_text() {
        let labels: Vec<_> = PRESETS.iter().map(|p| p.label).collect();
        assert_eq!(
            labels,
            [
                "Phụ đề phim",
                "Game",
                "Tài liệu kỹ thuật / IT",
                "Thiết kế giao diện (UI/UX)"
            ]
        );
        assert!(
            PRESETS
                .iter()
                .all(|p| !p.text.is_empty() && p.text.chars().count() <= MAX_CONTEXT_CHARS)
        );
    }

    /// a write that fails must not change the context in memory, or the next
    /// save of the same text answers "unchanged" without ever reaching the disk.
    #[test]
    fn ac_038_52_failed_write_keeps_the_old_context_and_retries_the_disk() {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("ctx.json");
        let s = ContextStore::open(&path);
        s.set("Phần mềm quản lý kho").unwrap();
        let before = s.get();
        // `write_json` writes `<file>.tmp` first: a directory there makes every write fail.
        let blocker = d.path().join("ctx.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        assert!(s.set("Ngữ cảnh mới").is_err());
        assert_eq!(s.get().text, before.text);
        assert_eq!(s.get().recent, before.recent);
        assert!(
            s.set("Ngữ cảnh mới").is_err(),
            "the second save of the same text must try the disk again"
        );
        std::fs::remove_dir(&blocker).unwrap();
        s.set("Ngữ cảnh mới").unwrap();
        assert_eq!(ContextStore::open(&path).text(), "Ngữ cảnh mới");
    }

    #[test]
    fn ac_004_09_context_and_recent_persist() {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("ctx.json");
        {
            let s = ContextStore::open(&path);
            s.set("Màn hình đăng nhập").unwrap();
            s.set("Phim tình cảm").unwrap();
        }
        let s = ContextStore::open(&path);
        assert_eq!(s.text(), "Phim tình cảm");
        assert_eq!(s.get().recent, ["Phim tình cảm", "Màn hình đăng nhập"]);
    }

    #[test]
    fn ac_004_09_recent_keeps_ten_without_duplicates() {
        let d = tempfile::TempDir::new().unwrap();
        let s = ContextStore::open(d.path().join("ctx.json"));
        for i in 0..15 {
            s.set(&format!("ngữ cảnh {i}")).unwrap();
        }
        s.set("ngữ cảnh 3").unwrap();
        let recent = s.get().recent;
        assert_eq!(recent.len(), 10);
        assert_eq!(recent[0], "ngữ cảnh 3");
        assert_eq!(recent.iter().filter(|r| *r == "ngữ cảnh 3").count(), 1);
    }

    #[test]
    fn ac_004_09_typing_does_not_fill_recent_with_prefixes() {
        let d = tempfile::TempDir::new().unwrap();
        let s = ContextStore::open(d.path().join("ctx.json"));
        s.set("Phim tình cảm").unwrap();
        for t in ["Màn", "Màn hình", "Màn hình quản", "Màn hình quản lý kho"] {
            s.set(t).unwrap();
        }
        assert_eq!(s.get().recent, ["Màn hình quản lý kho", "Phim tình cảm"]);
    }

    #[test]
    fn ac_004_07_context_limited_to_500_chars() {
        let d = tempfile::TempDir::new().unwrap();
        let s = ContextStore::open(d.path().join("ctx.json"));
        assert!(s.set(&"a".repeat(501)).is_err());
        assert!(
            s.set(&"ạ".repeat(500)).is_ok(),
            "counts characters, not bytes"
        );
    }
}
