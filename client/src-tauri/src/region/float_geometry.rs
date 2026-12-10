//! Placement of the floating result window (SPEC-005 AC-09, AC-10, AC-13).
//! Everything is in global physical pixels.

use serde::{Deserialize, Serialize};

use super::geometry::{MonitorInfo, PhysicalRegion};

pub const MIN_WIDTH_LOGICAL: f64 = 320.0;
pub const HEIGHT_LOGICAL: f64 = 132.0;
/// Smallest height the user can drag the window to (SPEC-039 AC-039-17).
pub const MIN_HEIGHT_LOGICAL: f64 = 96.0;
pub const GAP_LOGICAL: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }
    fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }
    pub fn overlaps(&self, o: &Rect) -> bool {
        (self.x as i64) < o.right()
            && (o.x as i64) < self.right()
            && (self.y as i64) < o.bottom()
            && (o.y as i64) < self.bottom()
    }
}

/// Offset of the float window's top-left from the region's top-left,
/// remembered after the user drags it (AC-005-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloatOffset {
    pub dx: i32,
    pub dy: i32,
    /// Size the user dragged the window to, in logical px (SPEC-039 AC-039-17).
    /// Files from before this field still load: both stay `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
}

impl FloatOffset {
    pub fn at(dx: i32, dy: i32) -> Self {
        Self {
            dx,
            dy,
            w: None,
            h: None,
        }
    }

    /// The same offset with a user-chosen size (logical px), clamped to the
    /// limits of AC-039-17 on screen `m`.
    pub fn with_size(self, w_logical: f64, h_logical: f64, m: &MonitorInfo) -> Self {
        let s = m.scale_factor.max(0.5);
        let max_w = (m.width as f64 / s).floor();
        let max_h = (m.height as f64 / s).floor();
        Self {
            w: Some(
                w_logical
                    .round()
                    .clamp(MIN_WIDTH_LOGICAL, max_w.max(MIN_WIDTH_LOGICAL)) as u32,
            ),
            h: Some(
                h_logical
                    .round()
                    .clamp(MIN_HEIGHT_LOGICAL, max_h.max(MIN_HEIGHT_LOGICAL))
                    as u32,
            ),
            ..self
        }
    }
}

fn region_rect(r: &PhysicalRegion) -> Rect {
    Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

fn clamp_into(mut w: Rect, m: &MonitorInfo) -> Rect {
    let max_x = m.x as i64 + m.width as i64 - w.width as i64;
    let max_y = m.y as i64 + m.height as i64 - w.height as i64;
    w.x = (w.x as i64).clamp(m.x as i64, max_x.max(m.x as i64)) as i32;
    w.y = (w.y as i64).clamp(m.y as i64, max_y.max(m.y as i64)) as i32;
    w
}

fn inside(w: &Rect, m: &MonitorInfo) -> bool {
    w.x >= m.x
        && w.y >= m.y
        && w.right() <= m.x as i64 + m.width as i64
        && w.bottom() <= m.y as i64 + m.height as i64
}

/// Moves `w` the shortest distance so it no longer overlaps the region
/// (below, above, left or right of it), preferring spots fully on screen.
pub fn push_out(w: Rect, r: &PhysicalRegion, m: &MonitorInfo) -> Rect {
    let reg = region_rect(r);
    if !w.overlaps(&reg) {
        return w;
    }
    let gap = (GAP_LOGICAL * r.scale_factor).round() as i64;
    let candidates = [
        Rect {
            y: (reg.bottom() + gap) as i32,
            ..w
        },
        Rect {
            y: (reg.y as i64 - gap - w.height as i64) as i32,
            ..w
        },
        Rect {
            x: (reg.x as i64 - gap - w.width as i64) as i32,
            ..w
        },
        Rect {
            x: (reg.right() + gap) as i32,
            ..w
        },
    ];
    let dist = |c: &Rect| (c.x - w.x).unsigned_abs() as u64 + (c.y - w.y).unsigned_abs() as u64;
    candidates
        .iter()
        .filter(|c| inside(c, m))
        .min_by_key(|c| dist(c))
        .copied()
        // Region fills the whole screen: nothing fits, keep below and clamp.
        .unwrap_or_else(|| clamp_into(candidates[0], m))
}

/// Where the float window goes for region `r` on monitor `m`.
pub fn place(r: &PhysicalRegion, m: &MonitorInfo, saved: Option<FloatOffset>) -> Rect {
    let s = r.scale_factor;
    let width = match saved.and_then(|o| o.w) {
        Some(w) => (w as f64 * s)
            .max(MIN_WIDTH_LOGICAL * s)
            .min(m.width as f64)
            .round() as u32,
        None => (r.width as f64)
            .max(MIN_WIDTH_LOGICAL * s)
            .min(m.width as f64) as u32,
    };
    let height = match saved.and_then(|o| o.h) {
        Some(h) => (h as f64 * s)
            .max(MIN_HEIGHT_LOGICAL * s)
            .min(m.height as f64)
            .round() as u32,
        None => (HEIGHT_LOGICAL * s).round() as u32,
    };
    let gap = (GAP_LOGICAL * s).round() as i64;
    let reg = region_rect(r);
    let w = match saved {
        Some(o) => Rect {
            x: r.x + o.dx,
            y: r.y + o.dy,
            width,
            height,
        },
        None => {
            let below = Rect {
                x: r.x,
                y: (reg.bottom() + gap) as i32,
                width,
                height,
            };
            if below.bottom() <= m.y as i64 + m.height as i64 {
                below
            } else {
                Rect {
                    y: (reg.y as i64 - gap - height as i64) as i32,
                    ..below
                }
            }
        }
    };
    push_out(clamp_into(w, m), r, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(scale: f64) -> MonitorInfo {
        MonitorInfo {
            id: "m".into(),
            name: "M".into(),
            x: 0,
            y: 0,
            width: (1440.0 * scale) as u32,
            height: (900.0 * scale) as u32,
            scale_factor: scale,
        }
    }

    fn reg(x: i32, y: i32, w: u32, h: u32, scale: f64) -> PhysicalRegion {
        PhysicalRegion {
            x,
            y,
            width: w,
            height: h,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: scale,
        }
    }

    #[test]
    fn ac_005_09_below_region_same_width_min_320() {
        let m = mon(2.0);
        let r = reg(200, 400, 1600, 200, 2.0);
        let w = place(&r, &m, None);
        assert_eq!((w.x, w.width), (200, 1600));
        assert_eq!(w.y, 400 + 200 + 16);
        let narrow = place(&reg(200, 400, 300, 100, 2.0), &m, None);
        assert_eq!(narrow.width, 640, "320 logical px at 2×");
    }

    #[test]
    fn ac_005_09_above_when_no_room_below() {
        let m = mon(1.0);
        let r = reg(100, 780, 800, 100, 1.0);
        let w = place(&r, &m, None);
        assert_eq!(w.y, 780 - 8 - 132);
        assert!(!w.overlaps(&region_rect(&r)));
    }

    #[test]
    fn ac_005_10_saved_offset_is_relative_to_region() {
        let m = mon(1.0);
        let o = FloatOffset::at(40, -200);
        let w = place(&reg(300, 500, 600, 80, 1.0), &m, Some(o));
        assert_eq!((w.x, w.y), (340, 300));
        let moved = place(&reg(100, 400, 600, 80, 1.0), &m, Some(o));
        assert_eq!((moved.x, moved.y), (140, 200));
    }

    #[test]
    fn ac_005_13_never_overlaps_region() {
        let m = mon(1.0);
        let r = reg(300, 300, 600, 200, 1.0);
        // User dragged it onto the region, near its lower edge.
        let dragged = Rect {
            x: 320,
            y: 420,
            width: 600,
            height: 132,
        };
        let w = push_out(dragged, &r, &m);
        assert!(!w.overlaps(&region_rect(&r)));
        assert_eq!(w.y, 508, "shortest move: just below the region");
        // Saved offset that lands inside the region is pushed out too.
        let w2 = place(&r, &m, Some(FloatOffset::at(10, 10)));
        assert!(!w2.overlaps(&region_rect(&r)));
        // Region at the bottom-right corner: still on screen, not overlapping.
        let corner = reg(840, 770, 600, 130, 1.0);
        let w3 = place(&corner, &m, None);
        assert!(!w3.overlaps(&region_rect(&corner)) && inside(&w3, &m));
    }

    /// AC-039-17: a size the user dragged is kept, clamped to 320×96 .. the screen,
    /// at every scale; an old file without a size loads and uses the default.
    #[test]
    fn ac_039_17_saved_size_is_used_and_clamped_at_every_scale() {
        for scale in [1.0, 1.5, 2.0] {
            let m = mon(scale);
            let r = reg(200, 100, 600, 80, scale);
            let o = FloatOffset::at(0, 120).with_size(400.0, 300.0, &m);
            let w = place(&r, &m, Some(o));
            assert_eq!(w.width, (400.0 * scale).round() as u32, "scale {scale}");
            assert_eq!(w.height, (300.0 * scale).round() as u32, "scale {scale}");
            // Too small: raised to the minimum.
            let tiny = FloatOffset::at(0, 120).with_size(10.0, 10.0, &m);
            assert_eq!((tiny.w, tiny.h), (Some(320), Some(96)));
            // Too big: the screen.
            let huge = FloatOffset::at(0, 120).with_size(9000.0, 9000.0, &m);
            let w = place(&r, &m, Some(huge));
            assert!(w.width <= m.width && w.height <= m.height);
        }
        // Never dragged: the sizes of AC-005-09.
        let m = mon(1.0);
        let d = place(&reg(100, 100, 600, 80, 1.0), &m, None);
        assert_eq!((d.width, d.height), (600, 132));
        // A file written before SPEC-039.
        let old: FloatOffset = serde_json::from_str(r#"{"dx":5,"dy":-7}"#).unwrap();
        assert_eq!((old.dx, old.dy, old.w, old.h), (5, -7, None, None));
        let json = serde_json::to_string(&old).unwrap();
        assert_eq!(json, r#"{"dx":5,"dy":-7}"#);
    }

    /// AC-039-95: a region on a second screen (scale 1.5, negative origin): the
    /// reader sits wholly inside that screen and off the region.
    #[test]
    fn ac_039_95_reader_stays_inside_a_negative_origin_screen_at_scale_1_5() {
        let m = MonitorInfo {
            id: "m".into(),
            name: "M".into(),
            x: -1920,
            y: -300,
            width: 1920,
            height: 1080,
            scale_factor: 1.5,
        };
        for r in [
            reg(-1900, -280, 800, 100, 1.5),
            reg(-1900, 700, 1800, 70, 1.5),
            reg(-200, -290, 190, 1000, 1.5),
        ] {
            let w = place(&r, &m, None);
            assert!(inside(&w, &m), "{w:?} outside the screen for {r:?}");
            assert!(!w.overlaps(&region_rect(&r)), "{w:?} covers {r:?}");
        }
    }
}
