//! [`PageStack`] polling while the activity is in the background.
//!
//! UPSTREAM-DIVERGENCE: Tandem's fork (see `page/entry/background.rs`).

use super::PageStack;

/// Shortest delay between background timer wakes, matching desktop's paced timer frame
/// (`TIMER_FRAME`): a poll that asks to run again at once (a stream drain left work over) runs
/// about 60 times a second, not as fast as the main looper can spin.
pub(crate) const HIDDEN_WAKE_FLOOR_SECS: f64 = 1.0 / 60.0;

impl PageStack {
    /// A wake while the activity is paused or stopped: every initialized page polls (its
    /// changes draw when the activity is shown again), then the stack pumps the window requests
    /// those polls made. Returns seconds until the earliest page asked to wake again, never less
    /// than [`HIDDEN_WAKE_FLOOR_SECS`].
    pub(crate) fn hidden_wake(&mut self) -> Option<f64> {
        let mut next: Option<f64> = None;
        for page in self.slots.iter_mut().flatten() {
            if let Some(secs) = page.hidden_wake().filter(|s| s.is_finite()) {
                next = Some(next.map_or(secs, |n| n.min(secs)));
            }
        }
        let _ = self.pump();
        next.map(|s| s.max(HIDDEN_WAKE_FLOOR_SECS))
    }
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod background_tests;
