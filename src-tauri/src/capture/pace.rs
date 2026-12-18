//! When the next frame is due.
//!
//! Frames are due on a fixed 1/fps schedule. A game presenting near that
//! rate (VSync at 60, say) lands its frames at an arbitrary phase relative to
//! the schedule, so checking once per slot misses a frame whenever it arrives
//! just after the check. Instead, a slot stays open until it has a frame or
//! has fully passed, with quick re-checks in between.

use std::time::{Duration, Instant};

/// Between due frames, collect new game frames this often.
pub const IDLE_STEP: Duration = Duration::from_millis(2);
/// When a frame is due but none has arrived yet, look again after this long.
pub const RETRY_STEP: Duration = Duration::from_millis(1);

pub struct FrameClock {
    next_due: Instant,
}

impl FrameClock {
    pub fn new() -> Self {
        Self {
            next_due: Instant::now(),
        }
    }

    /// How long until the next frame is due; zero when it is due now.
    pub fn until_due(&self) -> Duration {
        self.next_due.saturating_duration_since(Instant::now())
    }

    /// Records the outcome of a due slot. A stored frame moves the schedule
    /// one slot on. Without one, the slot stays open until it has passed.
    /// Far behind (after a stall), the schedule starts over from now rather
    /// than rushing to catch up.
    pub fn settle(&mut self, produced: bool, frame_dt: Duration) {
        let now = Instant::now();
        if produced || now >= self.next_due + frame_dt {
            self.next_due += frame_dt;
        }
        if now > self.next_due + frame_dt * 2 {
            self.next_due = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_frame_keeps_the_schedule() {
        let dt = Duration::from_millis(16);
        let mut clock = FrameClock::new();
        let first = clock.next_due;
        // Nothing yet: the slot stays open.
        clock.settle(false, dt);
        assert_eq!(clock.next_due, first);
        // A frame arrives late in the slot: the next one is due on schedule,
        // not a full slot after the late frame.
        std::thread::sleep(Duration::from_millis(10));
        clock.settle(true, dt);
        assert_eq!(clock.next_due, first + dt);
    }

    #[test]
    fn a_stall_restarts_the_schedule() {
        let dt = Duration::from_millis(5);
        let mut clock = FrameClock::new();
        std::thread::sleep(Duration::from_millis(40));
        clock.settle(true, dt);
        assert!(clock.until_due() <= dt, "should not owe a burst of frames");
        assert!(clock.next_due >= Instant::now() - dt);
    }
}
