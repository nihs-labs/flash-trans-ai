//! OCR block → overlay window coordinates (SPEC-007 AC-007-02).
//!
//! Block boxes are in pixels of the captured frame; the overlay window covers the
//! region exactly, and its web content works in logical (CSS) pixels. The frame can be
//! a little larger or smaller than the region (rounding, Retina capture on macOS), so the
//! mapping scales by `region / frame` before dividing by the monitor's scale factor.

use serde::Serialize;

use crate::ocr::Rect;
use crate::region::geometry::PhysicalRegion;

/// Rectangle in logical pixels relative to the overlay window's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Maps `bbox` (frame pixels) to the overlay window of `region`.
pub fn map_block(bbox: &Rect, frame_w: u32, frame_h: u32, region: &PhysicalRegion) -> LogicalRect {
    let scale = if region.scale_factor > 0.0 {
        region.scale_factor
    } else {
        1.0
    };
    let sx = f64::from(region.width) / f64::from(frame_w.max(1)) / scale;
    let sy = f64::from(region.height) / f64::from(frame_h.max(1)) / scale;
    LogicalRect {
        x: f64::from(bbox.x) * sx,
        y: f64::from(bbox.y) * sy,
        width: f64::from(bbox.width) * sx,
        height: f64::from(bbox.height) * sy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(w: u32, h: u32, scale: f64) -> PhysicalRegion {
        PhysicalRegion {
            x: 300,
            y: 900,
            width: w,
            height: h,
            monitor_id: "m".into(),
            monitor_name: "M".into(),
            scale_factor: scale,
        }
    }

    fn close(a: LogicalRect, b: LogicalRect) {
        for (p, q) in [
            (a.x, b.x),
            (a.y, b.y),
            (a.width, b.width),
            (a.height, b.height),
        ] {
            assert!((p - q).abs() <= 2.0, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn ac_007_02_frame_pixels_map_to_logical_window_pixels() {
        // Windows / Linux at 150%: frame = region in physical px.
        let bbox = Rect {
            x: 150,
            y: 60,
            width: 300,
            height: 45,
        };
        let got = map_block(&bbox, 1200, 300, &region(1200, 300, 1.5));
        close(
            got,
            LogicalRect {
                x: 100.0,
                y: 40.0,
                width: 200.0,
                height: 30.0,
            },
        );
    }

    #[test]
    fn ac_007_02_retina_frame_and_rounding_mismatch_stay_within_2px() {
        // macOS Retina: region 2001×601 physical, xcap returned 2000×600.
        let bbox = Rect {
            x: 1800,
            y: 500,
            width: 200,
            height: 100,
        };
        let got = map_block(&bbox, 2000, 600, &region(2001, 601, 2.0));
        close(
            got,
            LogicalRect {
                x: 900.0,
                y: 250.0,
                width: 100.0,
                height: 50.0,
            },
        );
    }

    #[test]
    fn ac_007_02_zero_sizes_do_not_panic() {
        let bbox = Rect {
            x: 1,
            y: 1,
            width: 1,
            height: 1,
        };
        let got = map_block(&bbox, 0, 0, &region(10, 10, 0.0));
        assert!(got.x.is_finite() && got.height.is_finite());
    }
}
