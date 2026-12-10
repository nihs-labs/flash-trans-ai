//! Power source detection + battery saver mode (SPEC-021 §4.4).
//!
//! The OS-specific readers sit behind [`PowerSource`] so the monitor can be
//! tested with a fake source and a fake clock.

pub mod linux;
pub mod macos;
pub mod windows;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::pipeline::runner::Blocking;
use crate::settings::model::BatterySaver;

/// How often the power source is read (AC-021-34, NFR-021-17).
pub const POLL_EVERY: Duration = Duration::from_secs(30);
/// Unknown-status log line at most once per this long (AC-021-30).
const LOG_EVERY: Duration = Duration::from_secs(600);

pub const EVENT_POWER: &str = "power://changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerStatus {
    Ac,
    Battery,
    NoBattery,
    Unknown,
}

pub trait PowerSource: Send + Sync {
    fn read(&self) -> PowerStatus;
}

/// The reader of the OS this build runs on.
pub struct OsPowerSource;

impl PowerSource for OsPowerSource {
    fn read(&self) -> PowerStatus {
        #[cfg(target_os = "linux")]
        {
            linux::read(std::path::Path::new("/sys/class/power_supply"))
        }
        #[cfg(windows)]
        {
            windows::read_os()
        }
        #[cfg(target_os = "macos")]
        {
            macos::read_os()
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            PowerStatus::Unknown
        }
    }
}

/// Battery saver is on iff the user forces it, or "auto" while on battery
/// (AC-021-33).
pub fn saver_active(mode: BatterySaver, status: PowerStatus) -> bool {
    match mode {
        BatterySaver::On => true,
        BatterySaver::Off => false,
        BatterySaver::Auto => status == PowerStatus::Battery,
    }
}

/// Idle time after which the translation model (and PaddleOCR) is freed: the
/// setting, at most 3 minutes under battery saver; 0 stays "never" (AC-021-39).
pub fn unload_limit(unload_after_min: u32, saver: bool) -> Duration {
    let min = if saver && unload_after_min != 0 {
        unload_after_min.min(3)
    } else {
        unload_after_min
    };
    Duration::from_secs(min as u64 * 60)
}

/// What the UI shows and `power_status` returns (AC-021-35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PowerInfo {
    pub status: PowerStatus,
    pub saver_active: bool,
}

pub trait PowerSink: Send + Sync {
    fn changed(&self, info: &PowerInfo);
}

/// Status flips only after two consecutive identical readings (AC-021-34); the
/// first reading is taken as is so start-up is accurate.
#[derive(Debug, Default)]
struct Hysteresis {
    stable: Option<PowerStatus>,
    pending: Option<PowerStatus>,
}

impl Hysteresis {
    fn feed(&mut self, reading: PowerStatus) -> PowerStatus {
        match self.stable {
            None => {
                self.stable = Some(reading);
                reading
            }
            Some(s) if s == reading => {
                self.pending = None;
                s
            }
            Some(s) => {
                if self.pending == Some(reading) {
                    self.stable = Some(reading);
                    self.pending = None;
                    reading
                } else {
                    self.pending = Some(reading);
                    s
                }
            }
        }
    }
}

struct State {
    hyst: Hysteresis,
    status: PowerStatus,
    last_emitted: Option<PowerInfo>,
    last_log: Option<Instant>,
}

pub struct PowerMonitor {
    source: Arc<dyn PowerSource>,
    mode: Arc<dyn Fn() -> BatterySaver + Send + Sync>,
    sink: Arc<dyn PowerSink>,
    state: Mutex<State>,
}

impl PowerMonitor {
    pub fn new(
        source: Arc<dyn PowerSource>,
        mode: Arc<dyn Fn() -> BatterySaver + Send + Sync>,
        sink: Arc<dyn PowerSink>,
    ) -> Self {
        Self {
            source,
            mode,
            sink,
            state: Mutex::new(State {
                hyst: Hysteresis::default(),
                status: PowerStatus::Unknown,
                last_emitted: None,
                last_log: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn info(&self) -> PowerInfo {
        let status = self.lock().status;
        PowerInfo {
            status,
            saver_active: saver_active((self.mode)(), status),
        }
    }

    /// Battery saver in effect right now (read on every capture tick).
    pub fn saver_active(&self) -> bool {
        self.info().saver_active
    }

    /// Emits `power://changed` when `(status, saver_active)` differs from the
    /// last emission. The very first reading only records the baseline when it
    /// matches the initial `Unknown` assumption of the UI.
    fn emit_if_changed(&self) {
        let info = self.info();
        let changed = {
            let mut g = self.lock();
            let changed = g.last_emitted != Some(info);
            if changed {
                g.last_emitted = Some(info);
            }
            changed
        };
        if changed {
            self.sink.changed(&info);
        }
    }

    /// Reads the source once and applies the hysteresis (blocking read).
    pub fn tick(&self) {
        let reading = self.source.read();
        {
            let mut g = self.lock();
            if reading == PowerStatus::Unknown {
                let now = Instant::now();
                if g.last_log
                    .is_none_or(|t| now.duration_since(t) >= LOG_EVERY)
                {
                    g.last_log = Some(now);
                    eprintln!("[power] could not read the power state");
                }
            }
            let stable = g.hyst.feed(reading);
            g.status = stable;
        }
        self.emit_if_changed();
    }

    /// `performance.battery_saver` changed in Settings.
    pub fn mode_changed(&self) {
        self.emit_if_changed();
    }

    /// Reads every [`POLL_EVERY`] until the task is dropped.
    pub async fn run(self: Arc<Self>, every: Duration, blocking: Blocking) {
        loop {
            match blocking {
                Blocking::Inline => self.tick(),
                Blocking::Thread => {
                    let me = self.clone();
                    let _ = tokio::task::spawn_blocking(move || me.tick()).await;
                }
            }
            tokio::time::sleep(every).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake(Mutex<PowerStatus>, AtomicUsize);
    impl PowerSource for Fake {
        fn read(&self) -> PowerStatus {
            self.1.fetch_add(1, Ordering::SeqCst);
            *self.0.lock().unwrap()
        }
    }
    #[derive(Default)]
    struct Rec(Mutex<Vec<PowerInfo>>);
    impl PowerSink for Rec {
        fn changed(&self, i: &PowerInfo) {
            self.0.lock().unwrap().push(*i);
        }
    }

    fn monitor(
        start: PowerStatus,
        mode: BatterySaver,
    ) -> (
        Arc<PowerMonitor>,
        Arc<Fake>,
        Arc<Rec>,
        Arc<Mutex<BatterySaver>>,
    ) {
        let src = Arc::new(Fake(Mutex::new(start), AtomicUsize::new(0)));
        let rec = Arc::new(Rec::default());
        let m = Arc::new(Mutex::new(mode));
        let m2 = m.clone();
        let mon = Arc::new(PowerMonitor::new(
            src.clone(),
            Arc::new(move || *m2.lock().unwrap()),
            rec.clone(),
        ));
        (mon, src, rec, m)
    }

    #[test]
    fn ac_021_33_saver_table_all_12_combinations() {
        use BatterySaver::*;
        use PowerStatus::*;
        for mode in [Auto, On, Off] {
            for st in [Ac, Battery, NoBattery, Unknown] {
                let want = mode == On || (mode == Auto && st == Battery);
                assert_eq!(saver_active(mode, st), want, "{mode:?} × {st:?}");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ac_021_34_battery_needs_two_consecutive_readings_within_60s() {
        let (mon, src, _rec, _) = monitor(PowerStatus::Ac, BatterySaver::Auto);
        tokio::spawn(mon.clone().run(POLL_EVERY, Blocking::Inline));
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert_eq!(mon.info().status, PowerStatus::Ac);
        // Unplugged right after the first reading (t = 0+).
        *src.0.lock().unwrap() = PowerStatus::Battery;
        tokio::time::advance(POLL_EVERY).await; // 2nd tick: first Battery reading
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert!(!mon.saver_active(), "one reading is not enough");
        tokio::time::advance(POLL_EVERY).await; // 3rd tick: second Battery reading
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert!(mon.saver_active(), "≤ 60 s after the first Battery reading");
    }

    #[test]
    fn ac_021_34_a_single_odd_reading_does_not_change_the_mode() {
        let (mon, src, _rec, _) = monitor(PowerStatus::Ac, BatterySaver::Auto);
        mon.tick();
        *src.0.lock().unwrap() = PowerStatus::Battery;
        mon.tick();
        *src.0.lock().unwrap() = PowerStatus::Ac;
        mon.tick();
        *src.0.lock().unwrap() = PowerStatus::Battery;
        mon.tick();
        assert!(!mon.saver_active(), "flapping readings never agree twice");
        assert_eq!(mon.info().status, PowerStatus::Ac);
    }

    #[test]
    fn ac_021_35_event_once_per_change() {
        let (mon, src, rec, mode) = monitor(PowerStatus::Ac, BatterySaver::Auto);
        mon.tick(); // baseline Ac
        mon.tick(); // same: nothing
        assert_eq!(rec.0.lock().unwrap().len(), 1);
        *src.0.lock().unwrap() = PowerStatus::Battery;
        mon.tick();
        mon.tick(); // flips here
        mon.tick(); // stable: nothing more
        {
            let ev = rec.0.lock().unwrap();
            assert_eq!(ev.len(), 2);
            assert_eq!(
                ev[1],
                PowerInfo {
                    status: PowerStatus::Battery,
                    saver_active: true
                }
            );
        }
        // Mode change from Settings is a change too, once.
        *mode.lock().unwrap() = BatterySaver::Off;
        mon.mode_changed();
        mon.mode_changed();
        let ev = rec.0.lock().unwrap();
        assert_eq!(ev.len(), 3);
        assert!(!ev[2].saver_active);
    }

    #[test]
    fn ac_021_39_unload_limit_is_capped_by_saver_but_zero_stays_never() {
        let m = |n: u32| Duration::from_secs(n as u64 * 60);
        assert_eq!(unload_limit(10, true), m(3));
        assert_eq!(unload_limit(10, false), m(10));
        assert_eq!(unload_limit(3, true), m(3));
        assert_eq!(unload_limit(0, true), Duration::ZERO);
        assert_eq!(unload_limit(0, false), Duration::ZERO);
    }

    #[test]
    fn ac_021_30_unknown_logging_is_throttled_and_never_panics() {
        let (mon, _src, rec, _) = monitor(PowerStatus::Unknown, BatterySaver::Auto);
        for _ in 0..5 {
            mon.tick();
        }
        assert_eq!(mon.info().status, PowerStatus::Unknown);
        assert!(!mon.saver_active());
        assert_eq!(rec.0.lock().unwrap().len(), 1);
        assert!(mon.lock().last_log.is_some(), "logged once, then throttled");
    }

    #[test]
    fn nfr_021_17_one_read_is_fast() {
        let d = tempfile::TempDir::new().unwrap();
        linux::tests::write(d.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        linux::tests::write(
            d.path(),
            "BAT0",
            &[("type", "Battery"), ("status", "Charging")],
        );
        let t0 = Instant::now();
        let st = linux::read(d.path());
        assert!(t0.elapsed() < Duration::from_millis(5));
        assert_eq!(st, PowerStatus::Ac);
    }
}
