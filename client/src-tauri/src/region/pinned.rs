//! Pinned regions (SPEC-009 AC-009-07..09): up to 9 named regions saved in
//! `pinned-regions.json`, switched from the list or with `CmdOrCtrl+Alt+1…9`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::controller::{RegionController, RegionError, RegionState, RegionStatus};
use super::geometry::PhysicalRegion;

/// AC-009-07.
pub const MAX_PINNED: usize = 9;
pub const MAX_NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinnedRegion {
    pub id: u64,
    pub name: String,
    pub region: PhysicalRegion,
}

#[derive(Debug, Clone, Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum PinnedError {
    /// The 10th pin (AC-009-07).
    #[error("at most {max} regions can be pinned")]
    Full { max: usize },
    #[error("there is no valid region to pin")]
    NoRegion,
    #[error("invalid region name: {reason}")]
    InvalidName { reason: String },
    #[error("pinned region not found")]
    NotFound,
    /// AC-009-09 (same wording as AC-001-10).
    #[error("the screen holding this region is no longer connected")]
    MonitorDisconnected { monitor_name: String },
    #[error("an app update is required before switching regions")]
    Blocked,
    #[error("could not save: {message}")]
    Io { message: String },
}

impl From<RegionError> for PinnedError {
    fn from(e: RegionError) -> Self {
        match e {
            RegionError::Blocked => PinnedError::Blocked,
            other => PinnedError::Io {
                message: other.to_string(),
            },
        }
    }
}

pub trait PinnedSink: Send + Sync {
    fn changed(&self, list: &[PinnedRegion]);
}

pub struct PinnedRegions {
    path: PathBuf,
    region: Arc<RegionController>,
    sink: Arc<dyn PinnedSink>,
    list: Mutex<Vec<PinnedRegion>>,
}

impl PinnedRegions {
    pub fn open(
        path: impl Into<PathBuf>,
        region: Arc<RegionController>,
        sink: Arc<dyn PinnedSink>,
    ) -> Self {
        let path = path.into();
        let mut list: Vec<PinnedRegion> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        list.truncate(MAX_PINNED);
        Self {
            path,
            region,
            sink,
            list: Mutex::new(list),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<PinnedRegion>> {
        self.list.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// In slot order: the first entry is `CmdOrCtrl+Alt+1`.
    pub fn list(&self) -> Vec<PinnedRegion> {
        self.lock().clone()
    }

    /// Name of the pinned region equal to `region`, for history (AC-009-02).
    pub fn name_for(&self, region: &PhysicalRegion) -> Option<String> {
        self.lock()
            .iter()
            .find(|p| {
                let r = &p.region;
                (r.x, r.y, r.width, r.height, &r.monitor_id)
                    == (
                        region.x,
                        region.y,
                        region.width,
                        region.height,
                        &region.monitor_id,
                    )
            })
            .map(|p| p.name.clone())
    }

    /// Pins the current region under `name` (AC-009-07).
    pub fn add(&self, name: &str) -> Result<Vec<PinnedRegion>, PinnedError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PinnedError::InvalidName {
                reason: "empty".into(),
            });
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(PinnedError::InvalidName {
                reason: format!("too_long:{MAX_NAME_CHARS}"),
            });
        }
        let st = self.region.state();
        let (Some(region), RegionStatus::Valid) = (st.region, st.status) else {
            return Err(PinnedError::NoRegion);
        };
        let mut g = self.lock();
        if g.len() >= MAX_PINNED {
            return Err(PinnedError::Full { max: MAX_PINNED });
        }
        let id = g.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let mut next = g.clone();
        next.push(PinnedRegion {
            id,
            name: name.to_string(),
            region,
        });
        self.save(&next)?;
        *g = next;
        self.sink.changed(&g);
        Ok(g.clone())
    }

    pub fn remove(&self, id: u64) -> Result<Vec<PinnedRegion>, PinnedError> {
        let mut g = self.lock();
        let next: Vec<_> = g.iter().filter(|p| p.id != id).cloned().collect();
        if next.len() == g.len() {
            return Err(PinnedError::NotFound);
        }
        self.save(&next)?;
        *g = next;
        self.sink.changed(&g);
        Ok(g.clone())
    }

    /// Makes pinned region `id` the current region (AC-009-08/09).
    pub fn select(&self, id: u64) -> Result<RegionState, PinnedError> {
        let pinned = self
            .lock()
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or(PinnedError::NotFound)?;
        self.apply(pinned)
    }

    /// Shortcut `CmdOrCtrl+Alt+<slot>`; an empty slot does nothing.
    pub fn select_slot(&self, slot: u8) -> Result<Option<RegionState>, PinnedError> {
        let pinned = match (slot as usize).checked_sub(1) {
            Some(i) => self.lock().get(i).cloned(),
            None => None,
        };
        pinned.map(|p| self.apply(p)).transpose()
    }

    fn apply(&self, p: PinnedRegion) -> Result<RegionState, PinnedError> {
        match self.region.apply(p.region.clone()) {
            Ok(st) => Ok(st),
            Err(RegionError::MonitorNotFound { .. }) => Err(PinnedError::MonitorDisconnected {
                monitor_name: p.region.monitor_name,
            }),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, list: &[PinnedRegion]) -> Result<(), PinnedError> {
        let io = |e: std::io::Error| PinnedError::Io {
            message: e.to_string(),
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let json = serde_json::to_vec_pretty(list).map_err(|e| PinnedError::Io {
            message: e.to_string(),
        })?;
        let mut tmp = self.path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &self.path).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::super::controller::{RegionSink, WindowHost};
    use super::super::geometry::{LogicalRect, MonitorInfo};
    use super::*;

    #[derive(Default)]
    struct Host {
        monitors: Mutex<Vec<MonitorInfo>>,
        frames: Mutex<Vec<PhysicalRegion>>,
    }
    impl WindowHost for Host {
        fn monitors(&self) -> Vec<MonitorInfo> {
            self.monitors.lock().unwrap().clone()
        }
        fn open_selectors(&self, _m: &[MonitorInfo]) -> Result<(), String> {
            Ok(())
        }
        fn close_selectors(&self) {}
        fn hide_main(&self) {}
        fn show_main(&self) {}
        fn main_visible(&self) -> bool {
            true
        }
        fn show_frame(&self, r: &PhysicalRegion) {
            self.frames.lock().unwrap().push(r.clone());
        }
        fn hide_frame(&self) {}
    }

    struct Nop;
    impl RegionSink for Nop {
        fn changed(&self, _s: &RegionState) {}
    }
    #[derive(Default)]
    struct Pins(Mutex<Vec<usize>>);
    impl PinnedSink for Pins {
        fn changed(&self, list: &[PinnedRegion]) {
            self.0.lock().unwrap().push(list.len());
        }
    }

    fn monitor(id: &str, x: i32) -> MonitorInfo {
        MonitorInfo {
            id: id.into(),
            name: format!("Screen {id}"),
            x,
            y: 0,
            width: 1920,
            height: 1080,
            scale_factor: 1.0,
        }
    }

    struct T {
        _dir: tempfile::TempDir,
        host: Arc<Host>,
        region: Arc<RegionController>,
        pins: PinnedRegions,
        events: Arc<Pins>,
    }

    fn setup() -> T {
        let dir = tempfile::TempDir::new().unwrap();
        let host = Arc::new(Host::default());
        *host.monitors.lock().unwrap() = vec![monitor("a", 0), monitor("b", 1920)];
        let region = Arc::new(RegionController::open(
            dir.path().join("region.json"),
            host.clone(),
            Arc::new(Nop),
        ));
        let events = Arc::new(Pins::default());
        let pins = PinnedRegions::open(
            dir.path().join("pinned-regions.json"),
            region.clone(),
            events.clone(),
        );
        T {
            _dir: dir,
            host,
            region,
            pins,
            events,
        }
    }

    /// Selects a region on monitor `id` at x offset `x` (logical).
    fn select(t: &T, id: &str, x: f64) {
        t.region.start().unwrap();
        t.region
            .confirm(
                id,
                LogicalRect {
                    x,
                    y: 100.0,
                    width: 400.0,
                    height: 80.0,
                },
            )
            .unwrap();
    }

    #[test]
    fn ac_009_07_pin_current_region_with_name_and_persist() {
        let t = setup();
        assert_eq!(t.pins.add("Phim"), Err(PinnedError::NoRegion));
        select(&t, "b", 10.0);
        let list = t.pins.add("  Phim  ").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Phim");
        assert_eq!(list[0].region.monitor_id, "b");
        assert_eq!(list[0].region.x, 1930, "physical coordinates");
        assert_eq!(*t.events.0.lock().unwrap(), [1]);
        // Reloaded after restart.
        let again = PinnedRegions::open(
            t._dir.path().join("pinned-regions.json"),
            t.region.clone(),
            Arc::new(Pins::default()),
        );
        assert_eq!(again.list(), list);
    }

    #[test]
    fn ac_009_07_tenth_pin_is_refused_with_hint() {
        let t = setup();
        select(&t, "a", 10.0);
        for i in 1..=9 {
            t.pins.add(&format!("Vùng {i}")).unwrap();
        }
        let err = t.pins.add("Vùng 10").unwrap_err();
        assert_eq!(err, PinnedError::Full { max: 9 });
        assert!(err.to_string().contains("at most 9"));
        assert_eq!(t.pins.list().len(), 9);
        // Removing one makes room again.
        let id = t.pins.list()[0].id;
        t.pins.remove(id).unwrap();
        t.pins.add("Vùng 10").unwrap();
    }

    #[test]
    fn ac_009_07_name_is_required_and_bounded() {
        let t = setup();
        select(&t, "a", 10.0);
        assert!(matches!(
            t.pins.add("   "),
            Err(PinnedError::InvalidName { .. })
        ));
        assert!(matches!(
            t.pins.add(&"x".repeat(41)),
            Err(PinnedError::InvalidName { .. })
        ));
        assert_eq!(t.pins.remove(99), Err(PinnedError::NotFound));
    }

    #[test]
    fn ac_009_08_select_from_list_or_slot_makes_region_current() {
        let t = setup();
        select(&t, "a", 10.0);
        t.pins.add("Phim").unwrap();
        select(&t, "b", 300.0);
        t.pins.add("Game").unwrap();
        let film = t.pins.list()[0].clone();

        let st = t.pins.select(film.id).unwrap();
        assert_eq!(st.region.as_ref(), Some(&film.region));
        assert_eq!(t.region.state().region, Some(film.region.clone()));
        assert_eq!(t.host.frames.lock().unwrap().last(), Some(&film.region));

        let st = t.pins.select_slot(2).unwrap().unwrap();
        assert_eq!(st.region.unwrap().monitor_id, "b");
        // Empty slots and slot 0 do nothing.
        assert_eq!(t.pins.select_slot(9).unwrap(), None);
        assert_eq!(t.pins.select_slot(0).unwrap(), None);
        assert_eq!(t.region.state().region.unwrap().monitor_id, "b");
        assert_eq!(
            t.pins
                .name_for(&t.region.state().region.unwrap())
                .as_deref(),
            Some("Game")
        );
    }

    #[test]
    fn ac_009_08_selected_region_survives_restart() {
        let t = setup();
        select(&t, "a", 10.0);
        t.pins.add("Phim").unwrap();
        select(&t, "b", 300.0);
        t.pins.select_slot(1).unwrap();
        let reopened = RegionController::open(
            t._dir.path().join("region.json"),
            t.host.clone(),
            Arc::new(Nop),
        );
        assert_eq!(reopened.state().region.unwrap().monitor_id, "a");
    }

    #[test]
    fn ac_009_09_region_on_unplugged_monitor_is_refused_unchanged() {
        let t = setup();
        select(&t, "b", 10.0);
        t.pins.add("Màn phụ").unwrap();
        select(&t, "a", 10.0);
        let before = t.region.state();
        *t.host.monitors.lock().unwrap() = vec![monitor("a", 0)];
        let err = t.pins.select_slot(1).unwrap_err();
        assert_eq!(
            err,
            PinnedError::MonitorDisconnected {
                monitor_name: "Screen b".into()
            }
        );
        assert_eq!(
            err.to_string(),
            "the screen holding this region is no longer connected"
        );
        assert_eq!(t.region.state(), before);
    }

    #[test]
    fn ac_009_08_blocked_by_update_gate() {
        let t = setup();
        select(&t, "a", 10.0);
        t.pins.add("Phim").unwrap();
        t.region.set_blocked(true);
        assert_eq!(t.pins.select_slot(1), Err(PinnedError::Blocked));
    }
}
