//! PaddleOCR via ONNX Runtime (SPEC-003 AC-003-09).
//!
//! Pipeline (same defaults as PaddleOCR's `predict_system`):
//! 1. **Detection** (DB, `det.onnx`): keep the resolution (short side ≥ 64, long side
//!    ≤ 2048, multiples of 32),
//!    normalize with ImageNet mean/std in BGR order, threshold the probability map at 0.3,
//!    take connected components, keep those with mean score ≥ 0.6 and expand them by the
//!    DB "unclip" distance (ratio 1.5). Boxes are axis-aligned (horizontal text).
//! 2. **Recognition** (CRNN/SVTR, `rec.onnx`): crop each box, resize to height 48 keeping
//!    the aspect ratio (padded to ≥ 320 px wide), normalize to [-1, 1] in BGR order.
//! 3. **CTC decode** with `dict.txt`: class 0 = blank, class i = line i of the dict, the
//!    last class = space; repeated classes collapse. Lines with score < 0.5 are dropped.
//!
//! ONNX Runtime is linked statically at build time (`ort` feature `download-binaries`),
//! so nothing is downloaded at runtime — see ADR-001.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use image::{RgbImage, imageops};
use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use super::{Frame, OcrEngine, Rect, TextBlock};
use crate::error::{CoreError, Result};
use crate::lang::Lang;

/// Detection keeps the native resolution (PaddleOCR 3.x `limit_type=min`, 64): the short
/// side is upscaled to ≥ 64 px, the long side capped at [`DET_MAX_SIDE`] for latency.
pub const DET_MIN_SIDE: u32 = 64;
pub const DET_MAX_SIDE: u32 = 2048;
pub const DET_THRESH: f32 = 0.3;
pub const DET_BOX_THRESH: f32 = 0.6;
pub const DET_UNCLIP_RATIO: f32 = 1.5;
pub const DET_MIN_SIZE: u32 = 3;
pub const REC_HEIGHT: u32 = 48;
pub const REC_MIN_WIDTH: u32 = 320;
pub const REC_MAX_WIDTH: u32 = 3200;
pub const DROP_SCORE: f32 = 0.5;

const DET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const DET_STD: [f32; 3] = [0.229, 0.224, 0.225];

fn ocr_err(context: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::Ocr(format!("PaddleOCR {context}: {e}"))
}

/// One process-wide ONNX Runtime environment (telemetry off: the app is offline).
fn environment() -> Result<Environment> {
    static ENV: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_name("flashtrans-ocr")
            .with_telemetry(false)
            .build()
            .map_err(|e| e.to_string())
    })
    .clone()
    .map_err(|e| ocr_err("runtime init", e))
}

/// `performance.cpu_threads` → ONNX Runtime intra-op threads. 0 = automatic (ORT default:
/// one thread per physical core) → `None`.
pub fn intra_threads(cpu_threads: u32) -> Option<usize> {
    (cpu_threads > 0).then_some(cpu_threads as usize)
}

fn load_session(env: &Environment, path: &Path, cpu_threads: u32) -> Result<Session> {
    let ctx = path.display().to_string();
    let mut builder = Session::builder(env)
        .map_err(|e| ocr_err(&ctx, e))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| ocr_err(&ctx, e))?;
    if let Some(n) = intra_threads(cpu_threads) {
        builder = builder
            .with_intra_threads(n)
            .map_err(|e| ocr_err(&ctx, e))?;
    }
    builder.commit_from_file(path).map_err(|e| ocr_err(&ctx, e))
}

/// Parses `dict.txt` (one symbol per line; `\r` stripped, empty lines kept as-is so
/// class indices stay aligned with the model).
pub fn parse_dict(text: &str) -> Vec<String> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect()
}

pub struct PaddleOcr {
    det: Mutex<Session>,
    rec: Mutex<Session>,
    dict: Vec<String>,
    name: String,
}

/// [`super::service::PaddleLoader`] for the real engine.
pub fn load_engine(dir: &Path, cpu_threads: u32) -> Result<Arc<dyn OcrEngine>> {
    Ok(Arc::new(PaddleOcr::load(dir, cpu_threads)?))
}

impl PaddleOcr {
    /// Loads `det.onnx`, `rec.onnx` and `dict.txt` from `dir`.
    pub fn load(dir: &Path, cpu_threads: u32) -> Result<Self> {
        let env = environment()?;
        let dict_path = dir.join("dict.txt");
        let dict_text =
            std::fs::read_to_string(&dict_path).map_err(|e| ocr_err("read dict.txt", e))?;
        let dict = parse_dict(&dict_text);
        if dict.is_empty() {
            return Err(CoreError::Ocr("PaddleOCR dict.txt is empty".into()));
        }
        let det = load_session(&env, &dir.join("det.onnx"), cpu_threads)?;
        let rec = load_session(&env, &dir.join("rec.onnx"), cpu_threads)?;
        let name = format!(
            "paddleocr:{}",
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        Ok(Self {
            det: Mutex::new(det),
            rec: Mutex::new(rec),
            dict,
            name,
        })
    }

    fn detect(&self, img: &RgbImage) -> Result<Vec<Rect>> {
        let (w, h) = img.dimensions();
        let (dw, dh) = det_size(w, h);
        let resized = imageops::resize(img, dw, dh, imageops::FilterType::Triangle);
        let input = to_chw_bgr(&resized, |c, v| (v / 255.0 - DET_MEAN[c]) / DET_STD[c]);
        let tensor = Tensor::from_array((vec![1i64, 3, i64::from(dh), i64::from(dw)], input))
            .map_err(|e| ocr_err("det input", e))?;
        let mut session = self
            .det
            .lock()
            .map_err(|_| CoreError::Ocr("PaddleOCR det session poisoned".into()))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|e| ocr_err("det run", e))?;
        let (shape, prob) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| ocr_err("det output", e))?;
        // [1, 1, H, W]
        let (ph, pw) = match **shape {
            [.., ph, pw] if ph > 0 && pw > 0 => (ph as u32, pw as u32),
            _ => return Err(CoreError::Ocr(format!("PaddleOCR det shape {shape:?}"))),
        };
        let boxes = db_boxes(prob, pw, ph, DET_THRESH, DET_BOX_THRESH, DET_UNCLIP_RATIO);
        let sx = w as f32 / pw as f32;
        let sy = h as f32 / ph as f32;
        Ok(boxes
            .into_iter()
            .filter_map(|(r, _)| clamp_rect(r, sx, sy, w, h))
            .collect())
    }

    fn recognize_line(&self, crop: &RgbImage) -> Result<(String, f32)> {
        let (input, width) = rec_input(crop);
        let tensor = Tensor::from_array((
            vec![1i64, 3, i64::from(REC_HEIGHT), i64::from(width)],
            input,
        ))
        .map_err(|e| ocr_err("rec input", e))?;
        let mut session = self
            .rec
            .lock()
            .map_err(|_| CoreError::Ocr("PaddleOCR rec session poisoned".into()))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|e| ocr_err("rec run", e))?;
        let (shape, probs) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| ocr_err("rec output", e))?;
        // [1, T, C]
        let (steps, classes) = match **shape {
            [_, t, c] if t > 0 && c > 0 => (t as usize, c as usize),
            _ => return Err(CoreError::Ocr(format!("PaddleOCR rec shape {shape:?}"))),
        };
        Ok(ctc_decode(probs, steps, classes, &self.dict))
    }
}

impl OcrEngine for PaddleOcr {
    fn name(&self) -> &str {
        &self.name
    }

    fn recognize(&self, frame: &Frame, _hint: Option<Lang>) -> Result<Vec<TextBlock>> {
        let img = frame_to_rgb(frame)?;
        let mut out = Vec::new();
        for rect in self.detect(&img)? {
            let crop = imageops::crop_imm(
                &img,
                rect.x.max(0) as u32,
                rect.y.max(0) as u32,
                rect.width,
                rect.height,
            )
            .to_image();
            let (text, score) = self.recognize_line(&crop)?;
            if score >= DROP_SCORE && !text.trim().is_empty() {
                out.push(TextBlock {
                    text,
                    bbox: rect,
                    confidence: score,
                    lang: None,
                });
            }
        }
        Ok(out)
    }

    fn supports(&self, lang: Lang) -> bool {
        match lang {
            Lang::En => true,
            // Japanese needs kana in the dictionary (the English-only model has none).
            Lang::Ja => self.dict.iter().any(|s| s == "あ"),
            Lang::Vi => false,
        }
    }
}

fn frame_to_rgb(frame: &Frame) -> Result<RgbImage> {
    let expected = frame.width as usize * frame.height as usize * 4;
    if frame.rgba.len() != expected {
        return Err(CoreError::Ocr("frame size mismatch".into()));
    }
    let rgb: Vec<u8> = frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    RgbImage::from_raw(frame.width, frame.height, rgb)
        .ok_or_else(|| CoreError::Ocr("frame size mismatch".into()))
}

/// Detection input size: short side ≥ [`DET_MIN_SIDE`], long side ≤ [`DET_MAX_SIDE`],
/// both rounded to a multiple of 32 (≥ 32).
pub fn det_size(w: u32, h: u32) -> (u32, u32) {
    let (w1, h1) = (w.max(1) as f32, h.max(1) as f32);
    let mut scale = 1.0f32;
    if w1.min(h1) < DET_MIN_SIDE as f32 {
        scale = DET_MIN_SIDE as f32 / w1.min(h1);
    }
    if w1.max(h1) * scale > DET_MAX_SIDE as f32 {
        scale = DET_MAX_SIDE as f32 / w1.max(h1);
    }
    let round32 = |v: f32| -> u32 {
        let s = (v * scale).round() as u32;
        (s.div_ceil(32) * 32).max(32)
    };
    (round32(w1), round32(h1))
}

/// RGB image → planar CHW float tensor data in BGR channel order (PaddleOCR reads images
/// with OpenCV), applying `norm(channel_index_in_bgr, value_0_255)`.
fn to_chw_bgr(img: &RgbImage, norm: impl Fn(usize, f32) -> f32) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let plane = (w * h) as usize;
    let mut out = vec![0.0f32; plane * 3];
    for (i, p) in img.pixels().enumerate() {
        let [r, g, b] = p.0;
        out[i] = norm(0, f32::from(b));
        out[plane + i] = norm(1, f32::from(g));
        out[2 * plane + i] = norm(2, f32::from(r));
    }
    out
}

/// Recognition input: height 48, width by aspect ratio, right-padded with 0 to at least
/// [`REC_MIN_WIDTH`]. Returns (CHW data, padded width).
pub fn rec_input(crop: &RgbImage) -> (Vec<f32>, u32) {
    let (w, h) = crop.dimensions();
    let ratio = w.max(1) as f32 / h.max(1) as f32;
    let rw = ((REC_HEIGHT as f32 * ratio).ceil() as u32).clamp(1, REC_MAX_WIDTH);
    let width = rw.max(REC_MIN_WIDTH);
    let resized = imageops::resize(crop, rw, REC_HEIGHT, imageops::FilterType::Triangle);
    let data = to_chw_bgr(&resized, |_, v| (v / 255.0 - 0.5) / 0.5);
    if width == rw {
        return (data, width);
    }
    let (rw, w_out, hh) = (rw as usize, width as usize, REC_HEIGHT as usize);
    let mut padded = vec![0.0f32; 3 * hh * w_out];
    for c in 0..3 {
        for y in 0..hh {
            let src = (c * hh + y) * rw;
            let dst = (c * hh + y) * w_out;
            padded[dst..dst + rw].copy_from_slice(&data[src..src + rw]);
        }
    }
    (padded, width)
}

/// A connected component of the binarized DB map (inclusive pixel bounds).
#[derive(Debug, Clone, Copy)]
struct Component {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    sum: f32,
    count: usize,
}

impl Component {
    fn height(&self) -> usize {
        self.y1 - self.y0 + 1
    }

    /// Same text line: vertical overlap ≥ 50% of the smaller height and horizontal gap
    /// ≤ the larger height. Joins punctuation and thin strokes (、。一 . !) that the DB
    /// map separates from the rest of the line.
    fn same_line(&self, o: &Component) -> bool {
        let overlap = self.y1.min(o.y1) as i64 - self.y0.max(o.y0) as i64 + 1;
        let min_h = self.height().min(o.height()) as i64;
        let max_h = self.height().max(o.height()) as i64;
        let gap = self.x0.max(o.x0) as i64 - self.x1.min(o.x1) as i64 - 1;
        overlap * 2 >= min_h && gap <= max_h
    }

    fn absorb(&mut self, o: &Component) {
        self.x0 = self.x0.min(o.x0);
        self.y0 = self.y0.min(o.y0);
        self.x1 = self.x1.max(o.x1);
        self.y1 = self.y1.max(o.y1);
        self.sum += o.sum;
        self.count += o.count;
    }
}

/// 8-connected components of `prob > thresh`.
fn components(prob: &[f32], w: usize, h: usize, thresh: f32) -> Vec<Component> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] <= thresh {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut c = Component {
            x0: w,
            y0: h,
            x1: 0,
            y1: 0,
            sum: 0.0,
            count: 0,
        };
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            c.x0 = c.x0.min(x);
            c.x1 = c.x1.max(x);
            c.y0 = c.y0.min(y);
            c.y1 = c.y1.max(y);
            c.sum += prob[i];
            c.count += 1;
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if !seen[j] && prob[j] > thresh {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push(c);
    }
    out
}

/// Merges components lying on the same text line (repeated until stable).
fn merge_lines(mut comps: Vec<Component>) -> Vec<Component> {
    comps.sort_by_key(|c| (c.x0, c.y0));
    loop {
        let mut merged: Vec<Component> = Vec::with_capacity(comps.len());
        let mut changed = false;
        for c in comps {
            match merged.iter_mut().find(|m| m.same_line(&c)) {
                Some(m) => {
                    m.absorb(&c);
                    changed = true;
                }
                None => merged.push(c),
            }
        }
        comps = merged;
        if !changed {
            return comps;
        }
    }
}

/// DB post-processing on a `w × h` probability map. Returns expanded boxes in map
/// coordinates with their mean score.
pub fn db_boxes(
    prob: &[f32],
    w: u32,
    h: u32,
    thresh: f32,
    box_thresh: f32,
    unclip_ratio: f32,
) -> Vec<(Rect, f32)> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || prob.len() < w * h {
        return Vec::new();
    }
    let mut out = Vec::new();
    for c in merge_lines(components(prob, w, h, thresh)) {
        let bw = (c.x1 - c.x0 + 1) as f32;
        let bh = (c.y1 - c.y0 + 1) as f32;
        let score = c.sum / c.count as f32;
        if bw.min(bh) < DET_MIN_SIZE as f32 || score < box_thresh {
            continue;
        }
        // DB unclip: offset the polygon by area × ratio / perimeter.
        let d = bw * bh * unclip_ratio / (2.0 * (bw + bh));
        let ex0 = (c.x0 as f32 - d).max(0.0);
        let ey0 = (c.y0 as f32 - d).max(0.0);
        let ex1 = (c.x1 as f32 + 1.0 + d).min(w as f32);
        let ey1 = (c.y1 as f32 + 1.0 + d).min(h as f32);
        out.push((
            Rect {
                x: ex0.round() as i32,
                y: ey0.round() as i32,
                width: (ex1 - ex0).round() as u32,
                height: (ey1 - ey0).round() as u32,
            },
            score,
        ));
    }
    out
}

/// Scales a map-space rect to the image and clamps it; `None` if it ends up empty.
fn clamp_rect(r: Rect, sx: f32, sy: f32, w: u32, h: u32) -> Option<Rect> {
    let x0 = ((r.x as f32 * sx).floor().max(0.0) as u32).min(w);
    let y0 = ((r.y as f32 * sy).floor().max(0.0) as u32).min(h);
    let x1 = ((((r.x as f32) + r.width as f32) * sx).ceil() as u32).min(w);
    let y1 = ((((r.y as f32) + r.height as f32) * sy).ceil() as u32).min(h);
    (x1 > x0 + 1 && y1 > y0 + 1).then(|| Rect {
        x: x0 as i32,
        y: y0 as i32,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Greedy CTC decode of `[steps, classes]` probabilities. Returns (text, mean probability
/// of the emitted symbols).
pub fn ctc_decode(probs: &[f32], steps: usize, classes: usize, dict: &[String]) -> (String, f32) {
    let mut text = String::new();
    let mut score = 0.0f32;
    let mut emitted = 0usize;
    let mut prev = 0usize;
    for t in 0..steps {
        let Some(row) = probs.get(t * classes..(t + 1) * classes) else {
            break;
        };
        let (idx, p) = row
            .iter()
            .copied()
            .enumerate()
            .fold(
                (0usize, f32::MIN),
                |best, (i, v)| {
                    if v > best.1 { (i, v) } else { best }
                },
            );
        if idx != 0 && idx != prev {
            let symbol = if idx <= dict.len() {
                dict[idx - 1].as_str()
            } else {
                " "
            };
            text.push_str(symbol);
            score += p;
            emitted += 1;
        }
        prev = idx;
    }
    let mean = if emitted > 0 {
        score / emitted as f32
    } else {
        0.0
    };
    (text, mean)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict() -> Vec<String> {
        parse_dict("a\nb\nあ\n")
    }

    #[test]
    fn ac_003_09_zero_cpu_threads_means_automatic() {
        assert_eq!(intra_threads(0), None);
        assert_eq!(intra_threads(4), Some(4));
    }

    #[test]
    fn ac_003_09_ctc_decode_collapses_repeats_and_blanks() {
        // classes: 0 blank, 1 a, 2 b, 3 あ, 4 space
        let one_hot = |i: usize| {
            let mut v = vec![0.0f32; 5];
            v[i] = 0.9;
            v
        };
        let seq = [1, 1, 0, 1, 2, 4, 3, 3, 0];
        let probs: Vec<f32> = seq.iter().flat_map(|&i| one_hot(i)).collect();
        let (text, score) = ctc_decode(&probs, seq.len(), 5, &dict());
        assert_eq!(text, "aab あ");
        assert!((score - 0.9).abs() < 1e-6);
    }

    #[test]
    fn ac_003_09_dict_parsing_keeps_indices() {
        assert_eq!(parse_dict("x\r\ny\n"), vec!["x", "y"]);
        assert_eq!(parse_dict("　\n一\n"), vec!["　", "一"]);
    }

    #[test]
    fn ac_003_09_det_size_bounds_sides_and_rounds_to_32() {
        assert_eq!(det_size(1200, 150), (1216, 160));
        assert_eq!(det_size(100, 20), (320, 64)); // short side upscaled to 64
        let (w, h) = det_size(4000, 3000);
        assert!(w <= DET_MAX_SIDE && w % 32 == 0 && h % 32 == 0);
    }

    #[test]
    fn ac_003_09_db_boxes_finds_text_regions_and_unclips() {
        // 40×10 map with one 20×4 text kernel at (5,3) and a weak blob at (30,1).
        let (w, h) = (40u32, 10u32);
        let mut prob = vec![0.0f32; (w * h) as usize];
        for y in 3..7 {
            for x in 5..25 {
                prob[y * w as usize + x] = 0.9;
            }
        }
        for y in 1..5 {
            for x in 30..35 {
                prob[y * w as usize + x] = 0.4; // above thresh, below box_thresh
            }
        }
        let boxes = db_boxes(&prob, w, h, 0.3, 0.6, 1.5);
        assert_eq!(boxes.len(), 1);
        let (r, score) = boxes[0];
        assert!((score - 0.9).abs() < 1e-6);
        // d = 20*4*1.5/(2*24) = 2.5
        assert_eq!((r.x, r.y), (3, 1)); // 5-2.5, 3-2.5 rounded
        assert!(r.width >= 24 && r.height >= 8);
    }

    #[test]
    fn ac_003_09_db_boxes_join_punctuation_on_the_same_line() {
        // A 20×6 word plus a 2×2 "。" 3px to its right, and a second line below.
        let (w, h) = (40u32, 30u32);
        let mut prob = vec![0.0f32; (w * h) as usize];
        let mut fill = |x0: usize, x1: usize, y0: usize, y1: usize| {
            for y in y0..y1 {
                for x in x0..x1 {
                    prob[y * w as usize + x] = 0.9;
                }
            }
        };
        fill(2, 22, 2, 8);
        fill(25, 27, 5, 7);
        fill(2, 22, 18, 24);
        let boxes = db_boxes(&prob, w, h, 0.3, 0.6, 1.5);
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert!(
            boxes
                .iter()
                .any(|(r, _)| r.x as u32 + r.width >= 27 && r.y < 10)
        );
    }

    #[test]
    fn ac_003_09_rec_input_keeps_height_and_pads_width() {
        let crop = RgbImage::new(100, 24);
        let (data, width) = rec_input(&crop);
        assert_eq!(width, REC_MIN_WIDTH);
        assert_eq!(data.len(), (3 * REC_HEIGHT * REC_MIN_WIDTH) as usize);
        let wide = RgbImage::new(2000, 20);
        let (data, width) = rec_input(&wide);
        assert_eq!(width, 4800u32.min(REC_MAX_WIDTH));
        assert_eq!(data.len(), (3 * REC_HEIGHT * width) as usize);
    }

    #[test]
    fn ac_003_11_missing_model_files_are_errors() {
        let dir = std::env::temp_dir().join("flashtrans-no-such-ocr-model");
        assert!(matches!(PaddleOcr::load(&dir, 0), Err(CoreError::Ocr(_))));
    }
}
