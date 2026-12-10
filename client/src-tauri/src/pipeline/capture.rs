//! Screen capture of the selected region (SPEC-002).

use crate::ocr::Frame;
use crate::region::geometry::PhysicalRegion;

pub trait Capturer: Send + Sync {
    fn capture(&self, r: &PhysicalRegion) -> Result<Frame, String>;
}

/// `xcap` backed capturer. On macOS xcap works in logical points relative to
/// the monitor (and returns a full-resolution image); elsewhere in physical
/// pixels.
pub struct XcapCapturer;

impl Capturer for XcapCapturer {
    fn capture(&self, r: &PhysicalRegion) -> Result<Frame, String> {
        let s = if cfg!(target_os = "macos") {
            r.scale_factor.max(0.1)
        } else {
            1.0
        };
        let (gx, gy) = (r.x as f64 / s, r.y as f64 / s);
        let (gw, gh) = (r.width as f64 / s, r.height as f64 / s);
        let cx = (gx + gw / 2.0) as i32;
        let cy = (gy + gh / 2.0) as i32;
        let m = xcap::Monitor::from_point(cx, cy).map_err(|e| e.to_string())?;
        let (mx, my) = (
            m.x().map_err(|e| e.to_string())?,
            m.y().map_err(|e| e.to_string())?,
        );
        let (mw, mh) = (
            m.width().map_err(|e| e.to_string())?,
            m.height().map_err(|e| e.to_string())?,
        );
        let lx = ((gx - mx as f64).round().max(0.0) as u32).min(mw.saturating_sub(1));
        let ly = ((gy - my as f64).round().max(0.0) as u32).min(mh.saturating_sub(1));
        let w = (gw.round() as u32).clamp(1, mw - lx);
        let h = (gh.round() as u32).clamp(1, mh - ly);
        let img = m.capture_region(lx, ly, w, h).map_err(|e| e.to_string())?;
        Ok(Frame {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }
}
