//! Visible idle rest for the Android host.
//!
//! UPSTREAM-DIVERGENCE: Tandem's Android port. Desktop and web windows give back what the screen
//! on show doesn't use once they have drawn nothing for [`REST_AFTER`](crate::window::rest), and
//! trim unused caches every 30 s of sustained drawing (`window::rest`). Android pages only did so
//! on `onTrimMemory`, and Android 14+ no longer sends the `TRIM_MEMORY_RUNNING_*` levels while an
//! app is in the foreground, so a foreground Rune app never rested: runtime caches, the renderer's
//! pools and `App::on_rest`'s own caches grew with every screen visited until the app was
//! backgrounded. This drives the same `window::rest` machine from the Android frame loop and maps
//! its effects onto the existing [`TrimMemoryAction`]s: an idle rest is
//! [`TrimMemoryAction::Rest`] (`give_back(false)`, runtime `rest`, `App::on_rest`), a sustained
//! trim is [`TrimMemoryAction::Soft`].

use super::memory::TrimMemoryAction;
use crate::time::Instant;
use crate::window::{Rest, RestEffect, RestEvent, rest};

/// The Android host's rest clock (one per host: the top page draws and rests).
#[derive(Debug, Default)]
pub(crate) struct IdleRest {
    rest: Rest,
    /// The frame drawn right after a rest redraws what the rest gave back; it must not arm
    /// another rest, or an app that draws every wake (a custom compositor never skips an unchanged
    /// frame) would rest and redraw every [`REST_AFTER`](crate::window::rest) forever.
    after_rest: bool,
}

impl IdleRest {
    /// Steps the clock at the start of a frame at `now`, returning the trim to run before drawing.
    pub(crate) fn woke(&mut self, now: Instant) -> Option<TrimMemoryAction> {
        let mut action = None;
        for effect in rest::step(&mut self.rest, RestEvent::Woke { now }) {
            match effect {
                RestEffect::GiveBackUnused => {
                    self.after_rest = true;
                    action = Some(TrimMemoryAction::Rest);
                }
                RestEffect::TrimUnused => action = action.or(Some(TrimMemoryAction::Soft)),
                // Going out of sight is handled by the host's background release.
                RestEffect::GiveBackAll => {}
            }
        }
        action
    }

    /// Records the outcome of a frame at `now`: a presented frame pushes the idle deadline out.
    pub(crate) fn frame_done(&mut self, drew: bool, now: Instant) {
        if !drew {
            return;
        }
        if std::mem::take(&mut self.after_rest) {
            return;
        }
        let _ = rest::step(&mut self.rest, RestEvent::Drew { now, low: false });
    }

    /// Forgets the clock when the activity pauses or loses its surface: the host's background
    /// release gives back everything, and the first frame after resuming arms a fresh rest.
    pub(crate) fn suspend(&mut self) {
        *self = Self::default();
    }

    /// Seconds until the idle rest is due, merged into the frame loop's next wake `wake` (the
    /// earlier of the two), so an idle loop wakes once to rest.
    pub(crate) fn merge_wake(&self, wake: Option<f64>, now: Instant) -> Option<f64> {
        let Some(due) = self.rest.deadline() else {
            return wake;
        };
        let secs = due.saturating_duration_since(now).as_secs_f64();
        Some(wake.map_or(secs, |w| w.min(secs)))
    }
}

#[cfg(test)]
#[path = "idle_rest_tests.rs"]
mod tests;
