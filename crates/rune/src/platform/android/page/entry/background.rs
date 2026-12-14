//! A page's wake while the activity is in the background (paused or stopped, so no frame comes).
//!
//! UPSTREAM-DIVERGENCE: Tandem's fork. Upstream's Android host only runs an app's `poll` inside a
//! drawn frame, so a backgrounded app never reads what its worker threads woke it for (a stream
//! reader's events, a finished request) until the user returns. Desktop hosts poll hidden windows
//! on their wakes (`RuntimeCore::hidden_wake`); this gives Android pages the same, so an app can
//! post a notification while the user is in another app.

use super::TypedPage;

impl<S: 'static> TypedPage<S> {
    /// Runs [`RuntimeCore::hidden_wake`](crate::runtime::RuntimeCore::hidden_wake) on an
    /// initialized page: `poll` and due timers run now, the view and layout wait, dirty, for the
    /// frame that shows the page. Returns seconds until the page's next wake, if it asked for one.
    /// A page whose runtime was never created stays untouched.
    pub(in super::super) fn hidden_wake_inner(&mut self) -> Option<f64> {
        let rt = self.rt.as_mut()?;
        #[cfg(target_os = "android")]
        let _ = self.clipboard.receive_core(rt.core_mut());
        rt.with_driver(&mut |core, app| {
            let _ = core.hidden_wake(app);
        });
        #[cfg(target_os = "android")]
        self.clipboard.flush_core(rt.core_mut());
        #[cfg(not(target_os = "android"))]
        crate::clipboard::flush_memory(rt.core_mut());
        crate::platform::embed_frame::wake_after_secs(rt.core())
    }
}
