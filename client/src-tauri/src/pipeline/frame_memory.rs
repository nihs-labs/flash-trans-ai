//! Memory of recently seen frames (SPEC-037 part B). A frame that comes back
//! (A → B → A) shows its earlier result again without OCR and without the
//! model. RAM only: nothing here is ever written anywhere.
//!
//! A hit needs two things: the dHash of the stable frame is within the
//! debouncer's own tolerance, and a small grey thumbnail agrees cell by cell
//! (L-infinity). The thumbnail is what keeps a changed glyph from being
//! mistaken for the old frame (dHash alone is too forgiving for that).

use std::collections::VecDeque;

use super::diff::Hash;
use super::runner::{OcrEvent, OverlayBlock};
use crate::lang::Lang;
use crate::ocr::Frame;
use crate::translate::engine::Done;

pub const MAX_ENTRIES: usize = 32;
pub const MAX_BYTES: usize = 1024 * 1024;
/// Largest grey-level difference of any thumbnail cell that still counts as
/// the same frame (video noise is a few levels; a changed stroke is dozens).
pub const THUMB_TOLERANCE: u8 = 12;
const MAX_CELLS: u64 = 4096;

/// Hash of everything a result depends on besides the pixels (SPEC-037 §6.3).
pub type Fingerprint = u64;

/// Grey thumbnail of a frame: square cells of `s = max(2, ceil(sqrt(w*h/4096)))`
/// physical pixels, each the mean Rec. 601 luma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    width: u32,
    height: u32,
    cells: Vec<u8>,
}

impl Thumb {
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

#[cfg(test)]
thread_local! {
    static THUMB_CALLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Thumbnails computed on this thread so far (AC-037-84).
#[cfg(test)]
pub(crate) fn thumb_calls() -> u64 {
    THUMB_CALLS.with(|c| c.get())
}

/// An empty thumbnail (no cells) never matches anything: a frame whose
/// size and pixel buffer disagree is simply a miss.
pub fn thumb(f: &Frame) -> Thumb {
    #[cfg(test)]
    THUMB_CALLS.with(|c| c.set(c.get() + 1));
    let needed = (f.width as usize)
        .checked_mul(f.height as usize)
        .and_then(|n| n.checked_mul(4));
    if f.width == 0 || f.height == 0 || needed.is_none_or(|n| f.rgba.len() < n) {
        return Thumb {
            width: f.width,
            height: f.height,
            cells: Vec::new(),
        };
    }
    let (w, h) = (f.width, f.height);
    let cell = (((w as u64 * h as u64).div_ceil(MAX_CELLS) as f64)
        .sqrt()
        .ceil() as u32)
        .max(2);
    let (cols, rows) = (w.div_ceil(cell) as usize, h.div_ceil(cell) as usize);
    let mut sum = vec![0u32; cols * rows];
    let mut count = vec![0u32; cols * rows];
    let (fw, fh) = (w as usize, h as usize);
    for y in 0..fh {
        let row = &f.rgba[y * fw * 4..(y + 1) * fw * 4];
        let base = (y / cell as usize) * cols;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let luma = (299 * px[0] as u32 + 587 * px[1] as u32 + 114 * px[2] as u32) / 1000;
            let i = base + x / cell as usize;
            sum[i] += luma;
            count[i] += 1;
        }
    }
    let cells = sum
        .iter()
        .zip(&count)
        .map(|(&s, &n)| (s + n / 2).checked_div(n).unwrap_or(0) as u8)
        .collect();
    Thumb {
        width: w,
        height: h,
        cells,
    }
}

/// Same size and no cell differs by more than [`THUMB_TOLERANCE`].
pub fn verify(a: &Thumb, b: &Thumb) -> bool {
    !a.cells.is_empty()
        && a.width == b.width
        && a.height == b.height
        && a.cells.len() == b.cells.len()
        && a.cells
            .iter()
            .zip(&b.cells)
            .all(|(x, y)| x.abs_diff(*y) <= THUMB_TOLERANCE)
}

/// What identifies a frame: its dHash and thumbnail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSig {
    pub hash: Hash,
    pub thumb: Thumb,
}

/// One event the first run of the frame sent to the UI. Streaming events
/// (`chunk`, `block_chunk`) and state changes are not kept.
#[derive(Debug, Clone, PartialEq)]
pub enum Recorded {
    Ocr(OcrEvent),
    Block {
        index: usize,
        text: String,
        kept: bool,
    },
    Done(Done),
}

/// What `Pipeline::retranslate` and the context of the next lines need.
#[derive(Debug, Clone, PartialEq)]
pub struct LastState {
    pub last: (String, Lang, Lang),
    pub fixed: Option<Lang>,
    pub texts: Vec<String>,
    pub blocks: Vec<OverlayBlock>,
    /// Original text with one `\n` per OCR line (`None` = same as `last.0`).
    pub original: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrameEntry {
    pub sig: FrameSig,
    pub fp: Fingerprint,
    pub events: Vec<Recorded>,
    /// A valid translation: `Events::finished` runs again on a hit
    /// (frame text, first source language, target).
    pub finish: Option<(String, Lang, Lang)>,
    /// `None` for a frame without text.
    pub last: Option<LastState>,
    /// Pairs the first run added to the context of the next lines.
    pub remember: Vec<(String, String)>,
}

impl FrameEntry {
    fn bytes(&self) -> usize {
        let events: usize = self
            .events
            .iter()
            .map(|e| match e {
                Recorded::Ocr(o) => o.text.len() + o.blocks.iter().map(|b| b.text.len() + 48).sum::<usize>(),
                Recorded::Block { text, .. } => text.len() + 16,
                Recorded::Done(d) => {
                    d.text.len() + d.kept.segments.iter().map(|s| s.text.len() + 8).sum::<usize>()
                }
            } + 64)
            .sum();
        let last = self.last.as_ref().map_or(0, |l| {
            l.last.0.len()
                + l.texts.iter().map(String::len).sum::<usize>()
                + l.blocks.iter().map(|b| b.text.len() + 48).sum::<usize>()
        });
        let remember: usize = self.remember.iter().map(|(a, b)| a.len() + b.len()).sum();
        self.sig.thumb.len() + 32 + events + last + remember + 128
    }
}

#[derive(Default)]
pub struct FrameMemory {
    /// Least recently used first.
    entries: VecDeque<(FrameEntry, usize)>,
    fp: Option<Fingerprint>,
    bytes: usize,
    compares: u64,
}

impl FrameMemory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Bytes counted against [`MAX_BYTES`].
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Thumbnail comparisons made so far (AC-037-75).
    pub fn compares(&self) -> u64 {
        self.compares
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    /// Drops everything when a parameter the results depend on changed.
    pub fn sync(&mut self, fp: Fingerprint) {
        if self.fp != Some(fp) {
            self.clear();
            self.fp = Some(fp);
        }
    }

    /// The entry of a frame like `sig`, if any. The thumbnail is only
    /// compared when the dHash is already within `threshold`.
    pub fn lookup(
        &mut self,
        sig: &FrameSig,
        fp: Fingerprint,
        threshold: u32,
    ) -> Option<FrameEntry> {
        self.sync(fp);
        let mut found = None;
        for (i, (e, _)) in self.entries.iter().enumerate().rev() {
            if e.sig.hash.distance(&sig.hash) >= threshold {
                continue;
            }
            self.compares += 1;
            if verify(&e.sig.thumb, &sig.thumb) {
                found = Some(i);
                break;
            }
        }
        let i = found?;
        let item = self.entries.remove(i)?;
        let entry = item.0.clone();
        self.entries.push_back(item);
        Some(entry)
    }

    pub fn insert(&mut self, entry: FrameEntry) {
        // A result computed under other parameters than the current ones is stale.
        if self.fp != Some(entry.fp) {
            if self.fp.is_some() {
                return;
            }
            self.fp = Some(entry.fp);
        }
        self.remove(&entry.sig);
        let size = entry.bytes();
        self.bytes += size;
        self.entries.push_back((entry, size));
        while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
            let Some((_, size)) = self.entries.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(size);
        }
    }

    /// Forgets the entry of exactly this frame (re-translate, AC-037-78).
    pub fn remove(&mut self, sig: &FrameSig) {
        let mut freed = 0;
        self.entries.retain(|(e, size)| {
            let same = e.sig.hash == sig.hash && e.sig.thumb == sig.thumb;
            if same {
                freed += size;
            }
            !same
        });
        self.bytes = self.bytes.saturating_sub(freed);
    }
}
