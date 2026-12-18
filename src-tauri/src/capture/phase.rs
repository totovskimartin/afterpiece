//! Which step the capture loop is in, so a stall can be reported by name.

use std::sync::Mutex;
use std::time::Instant;

static PHASE: Mutex<Option<(&'static str, Instant)>> = Mutex::new(None);

pub fn set(step: &'static str) {
    if let Ok(mut phase) = PHASE.lock() {
        *phase = Some((step, Instant::now()));
    }
}

/// The current step and how long the loop has been in it.
pub fn current() -> Option<(&'static str, std::time::Duration)> {
    PHASE
        .lock()
        .ok()
        .and_then(|phase| phase.map(|(step, at)| (step, at.elapsed())))
}
