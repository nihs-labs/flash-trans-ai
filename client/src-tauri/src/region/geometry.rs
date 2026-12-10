//! Logical ↔ physical coordinates for the selected region (SPEC-001 AC-04).

use serde::{Deserialize, Serialize};

/// A rectangle in logical pixels, relative to the top-left of a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A monitor in the global *physical* desktop space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// The selected region in global physical pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicalRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub monitor_id: String,
    pub monitor_name: String,
    pub scale_factor: f64,
}

/// Minimum accepted selection, in logical pixels (AC-001-02).
pub const MIN_SIZE: f64 = 16.0;

impl MonitorInfo {
    /// Whether `r` lies completely inside this monitor.
    pub fn contains(&self, r: &PhysicalRegion) -> bool {
        let right = self.x as i64 + self.width as i64;
        let bottom = self.y as i64 + self.height as i64;
        r.x >= self.x
            && r.y >= self.y
            && r.x as i64 + r.width as i64 <= right
            && r.y as i64 + r.height as i64 <= bottom
    }
}

/// Converts a monitor-relative logical rect to global physical pixels.
/// Edges are rounded outward so no partially covered pixel is lost, then the
/// result is clamped to the monitor.
pub fn to_physical(rect: &LogicalRect, m: &MonitorInfo) -> PhysicalRegion {
    let s = m.scale_factor;
    let left = (rect.x * s).floor().max(0.0);
    let top = (rect.y * s).floor().max(0.0);
    let right = ((rect.x + rect.width) * s).ceil().min(m.width as f64);
    let bottom = ((rect.y + rect.height) * s).ceil().min(m.height as f64);
    PhysicalRegion {
        x: m.x + left as i32,
        y: m.y + top as i32,
        width: (right - left).max(0.0) as u32,
        height: (bottom - top).max(0.0) as u32,
        monitor_id: m.id.clone(),
        monitor_name: m.name.clone(),
        scale_factor: s,
    }
}

/// Inverse of [`to_physical`]: the region as a monitor-relative logical rect,
/// `(physical - origin) / scale` (AC-001-31). Not clamped: a region that sticks
/// out of a smaller monitor stays outside, the selector clips it (AC-001-33).
pub fn to_logical(r: &PhysicalRegion, m: &MonitorInfo) -> LogicalRect {
    let s = if m.scale_factor > 0.0 {
        m.scale_factor
    } else {
        1.0
    };
    LogicalRect {
        x: (r.x as f64 - m.x as f64) / s,
        y: (r.y as f64 - m.y as f64) / s,
        width: r.width as f64 / s,
        height: r.height as f64 / s,
    }
}

/// Every edge of `a` and `b` differs by less than `tol` logical px.
pub fn edges_within(a: &LogicalRect, b: &LogicalRect, tol: f64) -> bool {
    (a.x - b.x).abs() < tol
        && (a.y - b.y).abs() < tol
        && ((a.x + a.width) - (b.x + b.width)).abs() < tol
        && ((a.y + a.height) - (b.y + b.height)).abs() < tol
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorInfo {
        MonitorInfo {
            id: format!("m@{x},{y}"),
            name: "Test".into(),
            x,
            y,
            width: w,
            height: h,
            scale_factor: scale,
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> LogicalRect {
        LogicalRect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn ac_001_04_scale_1x_identity() {
        let r = to_physical(
            &rect(10.0, 20.0, 300.0, 40.0),
            &monitor(0, 0, 1920, 1080, 1.0),
        );
        assert_eq!((r.x, r.y, r.width, r.height), (10, 20, 300, 40));
        assert_eq!(r.scale_factor, 1.0);
    }

    #[test]
    fn ac_001_04_scale_2x_retina() {
        let r = to_physical(
            &rect(100.0, 50.0, 560.0, 60.0),
            &monitor(0, 0, 3024, 1964, 2.0),
        );
        assert_eq!((r.x, r.y, r.width, r.height), (200, 100, 1120, 120));
    }

    #[test]
    fn ac_001_04_fractional_scale_rounds_outward() {
        // 1.5×: 10.3 → 15.45 → floor 15; (10.3+20.2)*1.5 = 45.75 → ceil 46.
        let r = to_physical(
            &rect(10.3, 0.0, 20.2, 10.0),
            &monitor(0, 0, 2880, 1620, 1.5),
        );
        assert_eq!((r.x, r.width), (15, 31));
        assert_eq!(r.height, 15);
    }

    #[test]
    fn ac_001_04_monitor_origin_is_added_including_negative() {
        let left_screen = monitor(-1920, 120, 1920, 1080, 1.0);
        let r = to_physical(&rect(100.0, 10.0, 50.0, 50.0), &left_screen);
        assert_eq!((r.x, r.y), (-1820, 130));
        assert_eq!(r.monitor_id, "m@-1920,120");

        let right_screen = monitor(3024, 0, 2560, 1440, 1.25);
        let r = to_physical(&rect(8.0, 8.0, 80.0, 40.0), &right_screen);
        assert_eq!((r.x, r.y, r.width, r.height), (3034, 10, 100, 50));
    }

    #[test]
    fn ac_001_04_result_is_clamped_to_monitor() {
        let m = monitor(0, 0, 1000, 800, 2.0);
        let r = to_physical(&rect(450.0, 350.0, 200.0, 200.0), &m);
        assert_eq!((r.x, r.y, r.width, r.height), (900, 700, 100, 100));
        assert!(m.contains(&r));
    }

    #[test]
    fn ac_001_31_to_logical_inverts_origin_and_scale_for_1x_1_5x_2x() {
        for (scale, ox) in [(1.0, 0), (1.5, 3024), (2.0, -1920)] {
            let m = monitor(ox, 40, 3000, 2000, scale);
            let logical = rect(120.0, 36.0, 410.0, 66.0);
            let phys = to_physical(&logical, &m);
            let back = to_logical(&phys, &m);
            // The frame the user sees is the physical region; the overlay draws
            // `back`. Both agree within 1 logical px on every edge.
            assert!(
                edges_within(&back, &logical, 1.0),
                "scale {scale}: {back:?} vs {logical:?}"
            );
            let frame_left = (phys.x - m.x) as f64 / scale;
            assert!((back.x - frame_left).abs() <= 1.0);
        }
    }

    #[test]
    fn ac_001_31_negative_origin_secondary_monitor() {
        let m = monitor(-1920, 0, 1920, 1080, 1.0);
        let p = PhysicalRegion {
            x: -1820,
            y: 10,
            width: 50,
            height: 50,
            monitor_id: m.id.clone(),
            monitor_name: "T".into(),
            scale_factor: 1.0,
        };
        let l = to_logical(&p, &m);
        assert_eq!((l.x, l.y, l.width, l.height), (100.0, 10.0, 50.0, 50.0));
    }
}
