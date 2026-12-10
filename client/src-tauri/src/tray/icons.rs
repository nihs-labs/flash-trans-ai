//! Tray icons drawn from the logo (SPEC-020 §6, SPEC-011: no icon library).
//!
//! The logo is the four corners of a capture frame around an "A". At tray size
//! only the frame and the "A" survive. Two flavours:
//! * **template** (macOS): black + alpha only, the menu bar tints it for light /
//!   dark backgrounds, so status can only be told by the *shape* of the dot;
//! * **colour** (Windows / Linux): dark rounded square, orange corners, light "A",
//!   status dot in colour.
//!
//! Colours mirror `client/src/lib/design/tokens.css` (a test keeps them in sync).

use super::TrayState;

pub const SIZE: u32 = 32;

type Rgb = [f32; 3];

/// `--ink`, `--amber`, `--rose`, `--muted` of the light theme in tokens.css.
pub const INK: &str = "#1a1410";
pub const AMBER: &str = "#f27a1e";
pub const ROSE: &str = "#c8413c";
pub const MUTED: &str = "#736759";
const PAPER: Rgb = [0.961, 0.937, 0.906]; // #f5efe7 (--ink of the dark theme)

fn hex(h: &str) -> Rgb {
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    [v(1), v(3), v(5)]
}

/// Straight RGBA, `SIZE` × `SIZE`.
pub struct Raster {
    pub rgba: Vec<u8>,
}

/// Distance from `p` to the segment `a`–`b`.
fn seg(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    ((p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)).sqrt()
}

fn poly(p: (f32, f32), pts: &[(f32, f32)]) -> f32 {
    pts.windows(2)
        .map(|w| seg(p, w[0], w[1]))
        .fold(f32::MAX, f32::min)
}

/// Signed distance to a rounded rectangle (negative inside).
fn round_rect(p: (f32, f32), lo: f32, hi: f32, r: f32) -> f32 {
    let c = (lo + hi) / 2.0;
    let half = (hi - lo) / 2.0 - r;
    let q = ((p.0 - c).abs() - half, (p.1 - c).abs() - half);
    (q.0.max(0.0).powi(2) + q.1.max(0.0).powi(2)).sqrt() + q.0.max(q.1).min(0.0) - r
}

const S: f32 = SIZE as f32;
const DOT: (f32, f32) = (24.5, 24.5);

/// Frame corner (top-left, in logo units scaled to 32 px); the others mirror it.
const CORNER: [(f32, f32); 4] = [(6.4, 12.0), (6.4, 8.0), (8.0, 6.4), (12.0, 6.4)];

fn corners(p: (f32, f32)) -> f32 {
    let mut d = f32::MAX;
    for (fx, fy) in [(false, false), (true, false), (true, true), (false, true)] {
        let pts: Vec<(f32, f32)> = CORNER
            .iter()
            .map(|&(x, y)| (if fx { S - x } else { x }, if fy { S - y } else { y }))
            .collect();
        d = d.min(poly(p, &pts));
    }
    d
}

fn letter_a(p: (f32, f32)) -> f32 {
    let apex = (16.0, 10.5);
    seg(p, (11.2, 22.0), apex)
        .min(seg(p, apex, (20.8, 22.0)))
        .min(seg(p, (13.1, 18.3), (18.9, 18.3)))
}

/// Anti-aliased coverage of a shape from its distance to the outline.
fn cov(dist: f32, half_width: f32) -> f32 {
    (half_width + 0.5 - dist).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
enum Dot {
    None,
    Solid(f32),
    Hollow,
}

fn dot_kind(state: TrayState, template: bool) -> Dot {
    match (state, template) {
        (TrayState::Idle, _) => Dot::None,
        (TrayState::Watching, _) => Dot::Solid(4.4),
        (TrayState::Paused | TrayState::Held, true) => Dot::Hollow,
        (TrayState::Paused | TrayState::Held, false) => Dot::Solid(4.4),
        (TrayState::Error, true) => Dot::Solid(5.8),
        (TrayState::Error, false) => Dot::Solid(4.4),
    }
}

fn dot_color(state: TrayState) -> Rgb {
    match state {
        TrayState::Watching => hex(AMBER),
        TrayState::Error => hex(ROSE),
        _ => hex(MUTED),
    }
}

/// Renders the tray icon for `state`. `template` = macOS monochrome flavour.
pub fn render(state: TrayState, template: bool) -> Raster {
    const SS: u32 = 3; // supersampling per axis
    let ink = hex(INK);
    let amber = hex(AMBER);
    let dot = dot_kind(state, template);
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (mut r, mut g, mut b, mut a) = (0f32, 0f32, 0f32, 0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let p = (
                        x as f32 + (sx as f32 + 0.5) / SS as f32,
                        y as f32 + (sy as f32 + 0.5) / SS as f32,
                    );
                    let px = shade(p, template, dot, state, ink, amber);
                    // Accumulate premultiplied.
                    r += px.0 * px.3;
                    g += px.1 * px.3;
                    b += px.2 * px.3;
                    a += px.3;
                }
            }
            let n = (SS * SS) as f32;
            let (pr, pg, pb, pa) = (r / n, g / n, b / n, a / n);
            let (cr, cg, cb) = if pa > 0.0 {
                (pr / pa, pg / pa, pb / pa)
            } else {
                (0.0, 0.0, 0.0)
            };
            for v in [cr, cg, cb, pa] {
                rgba.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
    }
    Raster { rgba }
}

/// One sample: straight colour + alpha.
fn shade(
    p: (f32, f32),
    template: bool,
    dot: Dot,
    state: TrayState,
    ink: Rgb,
    amber: Rgb,
) -> (f32, f32, f32, f32) {
    let (mut col, mut alpha);
    if template {
        col = [0.0; 3];
        alpha = cov(corners(p), 1.15).max(cov(letter_a(p), 1.05));
    } else {
        let bg = cov(round_rect(p, 0.5, S - 0.5, 7.0), 0.0);
        col = ink;
        alpha = bg;
        let c = cov(corners(p), 1.15);
        col = mix(col, amber, c);
        let l = cov(letter_a(p), 1.05);
        col = mix(col, PAPER, l);
    }
    let d = ((p.0 - DOT.0).powi(2) + (p.1 - DOT.1).powi(2)).sqrt();
    let (ring_r, shape) = match dot {
        Dot::None => return (col[0], col[1], col[2], alpha),
        Dot::Solid(r) => (r + 2.0, cov(d, r)),
        Dot::Hollow => (6.4, cov(d, 4.4) * (1.0 - cov(d, 1.4))),
    };
    // Knock-out ring around the dot so it reads on top of the frame corner.
    let ring = cov(d, ring_r);
    if template {
        alpha *= 1.0 - ring;
        // The dot is drawn in black over the cleared area.
        let a = alpha.max(shape);
        (0.0, 0.0, 0.0, a)
    } else {
        col = mix(col, ink, ring * alpha.max(0.0));
        col = mix(col, dot_color(state), shape);
        (col[0], col[1], col[2], alpha.max(shape))
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
