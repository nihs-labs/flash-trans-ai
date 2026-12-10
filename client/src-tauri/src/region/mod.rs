//! Region selection (SPEC-001).

pub mod context_button;
pub mod context_tauri;
pub mod controller;
pub mod float_geometry;
pub mod focus;
pub mod geometry;
pub mod non_activating;
pub mod pinned;
pub mod tauri_host;
pub mod toolbar;
pub mod tooltip;
pub mod tooltip_tauri;

pub use controller::{
    FanoutSink, RegionController, RegionError, RegionSink, RegionState, RegionStatus, WindowHost,
};
pub use geometry::{LogicalRect, MonitorInfo, PhysicalRegion};
pub use pinned::{PinnedError, PinnedRegion, PinnedRegions, PinnedSink};
