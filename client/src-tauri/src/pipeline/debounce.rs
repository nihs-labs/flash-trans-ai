//! Stable → Changing → (stable for `debounce_ms`) → Emit (SPEC-002 AC-05, AC-08).

use std::time::Duration;
use tokio::time::Instant;

use super::diff::Hash;

/// No frame changed for this long → the capture loop slows down (AC-021-08).
pub const IDLE_AFTER: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub struct Debouncer {
    prev: Option<Hash>,
    stable_since: Option<Instant>,
    emitted: Option<Hash>,
    /// Last time a frame differed from the previous one (SPEC-021).
    last_change: Option<Instant>,
}

impl Debouncer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget what was emitted (e.g. after the region changed) so the next
    /// stable frame is processed again.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Marks activity now, so the first capture after a hold comes within one
    /// capture period (SPEC-039 AC-039-80).
    pub fn touch(&mut self, now: Instant) {
        self.last_change = Some(now);
    }

    /// No frame changed for [`IDLE_AFTER`] (AC-021-08). A loop that has not seen
    /// a frame yet counts as active.
    pub fn is_idle(&self, now: Instant) -> bool {
        self.last_change
            .is_some_and(|t| now.duration_since(t) >= IDLE_AFTER)
    }

    /// When the frame being waited on becomes stable enough to be read: the
    /// capture loop wakes then instead of one capture period later (AC-021-06).
    /// `None` when nothing is pending.
    pub fn confirm_at(&self, debounce: Duration, threshold: u32) -> Option<Instant> {
        let (prev, since) = (self.prev?, self.stable_since?);
        let done = self.emitted.is_some_and(|e| e.distance(&prev) < threshold);
        (!done).then_some(since + debounce)
    }

    /// Feeds one frame hash; returns true when this frame should go to OCR.
    pub fn feed(&mut self, h: Hash, now: Instant, threshold: u32, debounce: Duration) -> bool {
        let same_as_prev = self.prev.is_some_and(|p| p.distance(&h) < threshold);
        self.prev = Some(h);
        if !same_as_prev {
            self.stable_since = Some(now);
            self.last_change = Some(now);
        }
        let since = *self.stable_since.get_or_insert(now);
        if now.duration_since(since) < debounce {
            return false;
        }
        let already = self.emitted.is_some_and(|e| e.distance(&h) < threshold);
        if already {
            return false;
        }
        self.emitted = Some(h);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(bits: u32) -> Hash {
        // A hash with the low `bits` bits set: distance(h(a), h(b)) = |a-b|.
        let mut v = [0u64; 4];
        for i in 0..bits as usize {
            v[i / 64] |= 1 << (i % 64);
        }
        Hash(v)
    }

    #[test]
    fn ac_002_05_emits_once_after_frames_stay_stable_for_debounce() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let deb = Duration::from_millis(300);
        let mut d = Debouncer::new();
        // Subtitle typing in: frames keep changing every 100 ms.
        let mut emits = vec![];
        for (i, bits) in [0, 30, 60, 90].into_iter().enumerate() {
            emits.push(d.feed(h(bits), ms(i as u64 * 100), 12, deb));
        }
        // Then stable at 90 bits for 500 ms.
        for t in [400, 500, 600, 700, 800] {
            emits.push(d.feed(h(90), ms(t), 12, deb));
        }
        assert_eq!(emits.iter().filter(|e| **e).count(), 1);
        // Emitted at the first frame ≥ 300 ms after stability began (t=300).
        assert_eq!(emits.iter().position(|e| *e), Some(6)); // t = 600
    }

    #[test]
    fn ac_002_08_unchanged_content_is_never_emitted_again() {
        let t0 = Instant::now();
        let mut d = Debouncer::new();
        let mut n = 0;
        for i in 0..100 {
            if d.feed(
                h(40),
                t0 + Duration::from_millis(i * 100),
                12,
                Duration::from_millis(300),
            ) {
                n += 1;
            }
        }
        assert_eq!(n, 1, "only the first stable frame in 10 s");
    }

    #[test]
    fn ac_002_04_small_differences_count_as_same() {
        let t0 = Instant::now();
        let mut d = Debouncer::new();
        let deb = Duration::from_millis(200);
        assert!(!d.feed(h(40), t0, 12, deb));
        // Jitter of a few bits never resets the stability timer.
        assert!(!d.feed(h(43), t0 + Duration::from_millis(100), 12, deb));
        assert!(d.feed(h(41), t0 + Duration::from_millis(200), 12, deb));
        assert!(!d.feed(h(44), t0 + Duration::from_millis(300), 12, deb));
    }
}
