//! Perceptual difference between frames: dHash 16×16 on grey levels
//! (SPEC-002 AC-04, AC-06).

use crate::ocr::Frame;
use crate::settings::model::Sensitivity;

/// 256-bit difference hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hash(pub [u64; 4]);

impl Hash {
    pub fn distance(&self, other: &Hash) -> u32 {
        self.0
            .iter()
            .zip(other.0.iter())
            .map(|(a, b)| (a ^ b).count_ones())
            .sum()
    }
}

/// Minimum Hamming distance (of 256 bits) that counts as "changed".
/// Lower sensitivity needs a bigger change.
pub fn threshold(s: Sensitivity) -> u32 {
    match s {
        Sensitivity::Low => 24,
        Sensitivity::Medium => 12,
        Sensitivity::High => 5,
    }
}

/// Neighbouring cells must differ by more than this many grey levels for the
/// bit to be set, so flat backgrounds with sensor / video noise stay stable.
const MARGIN: f32 = 2.0;
const W: usize = 17;
const H: usize = 16;

/// Average grey value of each cell of a `W × H` grid (box filter).
fn grid(f: &Frame) -> [[f32; W]; H] {
    let mut sum = [[0f32; W]; H];
    let mut n = [[0u32; W]; H];
    let (fw, fh) = (f.width.max(1) as usize, f.height.max(1) as usize);
    for y in 0..fh {
        let gy = y * H / fh;
        let row = &f.rgba[y * fw * 4..(y + 1) * fw * 4];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let gx = x * W / fw;
            // Rec. 601 luma
            let l = 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
            sum[gy][gx] += l;
            n[gy][gx] += 1;
        }
    }
    for (srow, nrow) in sum.iter_mut().zip(n.iter()) {
        for (s, &c) in srow.iter_mut().zip(nrow.iter()) {
            if c > 0 {
                *s /= c as f32;
            }
        }
    }
    sum
}

pub fn dhash(f: &Frame) -> Hash {
    let g = grid(f);
    let mut bits = [0u64; 4];
    let mut i = 0;
    for row in &g {
        for x in 0..W - 1 {
            if row[x] - row[x + 1] > MARGIN {
                bits[i / 64] |= 1 << (i % 64);
            }
            i += 1;
        }
    }
    Hash(bits)
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Synthetic frames: a dark subtitle bar with "glyphs" (blocks whose
    //! pattern depends on the text seed), optional noise and a mouse cursor.
    use super::*;

    pub const FW: u32 = 1200;
    pub const FH: u32 = 150;

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 33
    }

    pub fn subtitle(text_seed: u64, noise_seed: Option<u64>, cursor: Option<(u32, u32)>) -> Frame {
        let mut rgba = vec![0u8; (FW * FH * 4) as usize];
        let put = |rgba: &mut Vec<u8>, x: u32, y: u32, v: u8| {
            let i = ((y * FW + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        };
        for y in 0..FH {
            for x in 0..FW {
                put(&mut rgba, x, y, 30);
            }
        }
        // 24 glyph cells of 32×48 px along a centred line.
        let mut s = text_seed;
        for g in 0..24u32 {
            let gx = 216 + g * 32;
            for stroke in 0..4 {
                let r = lcg(&mut s);
                let (sx, sy) = (gx + (r % 24) as u32, 50 + ((r >> 8) % 40) as u32);
                let (w, h) = if stroke % 2 == 0 { (20, 4) } else { (4, 20) };
                for y in sy..(sy + h).min(FH) {
                    for x in sx..(sx + w).min(FW) {
                        put(&mut rgba, x, y, 235);
                    }
                }
            }
        }
        if let Some(mut ns) = noise_seed {
            for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
                let d = (lcg(&mut ns) % 5) as i16 - 2;
                let v = (px[0] as i16 + d).clamp(0, 255) as u8;
                px[..3].copy_from_slice(&[v, v, v]);
            }
        }
        if let Some((cx, cy)) = cursor {
            // 12×19 arrow-ish cursor: white with black outline.
            for dy in 0..19u32 {
                for dx in 0..=(dy * 12 / 19) {
                    let (x, y) = (cx + dx, cy + dy);
                    if x < FW && y < FH {
                        let edge = dx == 0 || dx == dy * 12 / 19 || dy == 18;
                        put(&mut rgba, x, y, if edge { 0 } else { 255 });
                    }
                }
            }
        }
        Frame {
            width: FW,
            height: FH,
            rgba,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn d(a: &Frame, b: &Frame) -> u32 {
        dhash(a).distance(&dhash(b))
    }

    #[test]
    fn ac_002_04_identical_and_noisy_frames_are_unchanged() {
        let a = subtitle(1, None, None);
        assert_eq!(d(&a, &subtitle(1, None, None)), 0);
        let noisy = subtitle(1, Some(99), None);
        for s in [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High] {
            assert!(
                d(&a, &noisy) < threshold(s),
                "noise {} at {s:?}",
                d(&a, &noisy)
            );
        }
    }

    #[test]
    fn ac_002_06_thresholds_decrease_with_sensitivity() {
        assert!(threshold(Sensitivity::Low) > threshold(Sensitivity::Medium));
        assert!(threshold(Sensitivity::Medium) > threshold(Sensitivity::High));
    }

    #[test]
    fn ac_002_06_new_subtitle_is_a_change_at_every_level() {
        let a = subtitle(1, Some(5), None);
        for seed in 2..12 {
            let b = subtitle(seed, Some(6), None);
            assert!(
                d(&a, &b) >= threshold(Sensitivity::Low),
                "seed {seed}: {}",
                d(&a, &b)
            );
        }
    }

    #[test]
    fn ac_002_06_mouse_cursor_does_not_trigger_at_low_and_medium() {
        let a = subtitle(1, None, None);
        for (x, y) in [(10, 10), (300, 60), (600, 80), (1100, 120), (700, 20)] {
            let b = subtitle(1, None, Some((x, y)));
            let dist = d(&a, &b);
            assert!(
                dist < threshold(Sensitivity::Medium),
                "cursor at {x},{y}: {dist}"
            );
        }
    }
}
