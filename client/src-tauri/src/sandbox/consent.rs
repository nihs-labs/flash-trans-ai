//! Windows: one UAC grant lets the AppContainer reach loopback (AC-027-16).
//! The logic is OS-independent so it is tested with a mock `Elevator`.

use std::sync::Mutex;

/// The two things that need the OS: asking whether the AppContainer may use
/// loopback, and running the elevated helper (`FlashTransAI.exe
/// --grant-sidecar-loopback`) that grants it.
pub trait Elevator: Send + Sync {
    fn loopback_exempt(&self) -> bool;
    fn grant_elevated(&self) -> Result<(), String>;
}

pub struct Consent {
    elevator: Box<dyn Elevator>,
    prompted: Mutex<bool>,
}

impl Consent {
    pub fn new(elevator: Box<dyn Elevator>) -> Self {
        Self {
            elevator,
            prompted: Mutex::new(false),
        }
    }

    /// The sandbox cannot run until the grant is made.
    pub fn needs_grant(&self) -> bool {
        !self.elevator.loopback_exempt()
    }

    /// True once per app session when the explanation dialog should open on
    /// its own (before UAC). Later asks come from the "Thử lại" button.
    pub fn should_prompt(&self) -> bool {
        if !self.needs_grant() {
            return false;
        }
        let mut p = self.prompted.lock().unwrap_or_else(|e| e.into_inner());
        !std::mem::replace(&mut *p, true)
    }

    /// The user agreed (or pressed "Thử lại"): run the elevated helper.
    pub fn grant(&self) -> Result<(), String> {
        if !self.needs_grant() {
            return Ok(());
        }
        self.elevator.grant_elevated()?;
        if self.needs_grant() {
            return Err("loopback is still not exempt".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct Mock {
        exempt: Arc<AtomicBool>,
        calls: Arc<AtomicUsize>,
        fail: bool,
    }

    impl Elevator for Mock {
        fn loopback_exempt(&self) -> bool {
            self.exempt.load(Ordering::SeqCst)
        }
        fn grant_elevated(&self) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err("UAC bị từ chối".into());
            }
            self.exempt.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    fn consent(exempt: bool, fail: bool) -> (Consent, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = Consent::new(Box::new(Mock {
            exempt: Arc::new(AtomicBool::new(exempt)),
            calls: calls.clone(),
            fail,
        }));
        (c, calls)
    }

    #[test]
    fn ac_027_16_dialog_once_per_session_then_grant_makes_it_run() {
        let (c, calls) = consent(false, false);
        assert!(c.needs_grant());
        assert!(c.should_prompt(), "first start asks");
        assert!(
            !c.should_prompt(),
            "not again by itself in the same session"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "no UAC before the user agrees"
        );
        assert!(c.grant().is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!c.needs_grant());
        assert!(!c.should_prompt());
    }

    #[test]
    fn ac_027_16_refusal_keeps_it_unavailable_and_retry_asks_again() {
        let (c, calls) = consent(false, true);
        assert!(c.should_prompt());
        assert!(c.grant().is_err());
        assert!(c.needs_grant(), "still unavailable (handled as AC-027-14)");
        assert!(!c.should_prompt());
        assert!(c.grant().is_err(), "the Thử lại button asks again");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn ac_027_16_already_exempt_needs_nothing() {
        let (c, calls) = consent(true, false);
        assert!(!c.should_prompt());
        assert!(c.grant().is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
