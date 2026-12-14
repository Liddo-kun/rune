//! Tests for the Android host's visible idle rest clock (`IdleRest`).

use std::time::Duration;

use super::IdleRest;
use crate::platform::android::memory::TrimMemoryAction;
// Upstream's own idle time, so the tests follow it when upstream changes it.
use crate::window::rest::REST_AFTER;

const SUSTAINED: Duration = Duration::from_secs(30);

#[test]
fn nothing_is_due_before_the_first_drawn_frame() {
    let t0 = crate::time::now();
    let mut idle = IdleRest::default();
    assert_eq!(idle.merge_wake(None, t0), None);
    assert_eq!(idle.merge_wake(Some(3.0), t0), Some(3.0));
    assert_eq!(idle.woke(t0 + REST_AFTER * 3), None);
    idle.frame_done(false, t0);
    assert_eq!(idle.merge_wake(None, t0), None, "a skipped frame arms nothing");
}

#[test]
fn an_idle_loop_wakes_once_to_rest_and_the_redraw_after_it_arms_nothing() {
    let t0 = crate::time::now();
    let mut idle = IdleRest::default();
    idle.frame_done(true, t0);
    let wake = idle.merge_wake(None, t0).expect("a drawn frame schedules the idle rest");
    assert!((wake - REST_AFTER.as_secs_f64()).abs() < 1e-6);
    assert_eq!(idle.merge_wake(Some(60.0), t0), Some(wake), "the earlier wake wins");
    assert_eq!(idle.merge_wake(Some(1.0), t0), Some(1.0));
    assert_eq!(idle.woke(t0 + REST_AFTER / 2), None, "not due yet");

    let due = t0 + REST_AFTER;
    assert_eq!(idle.woke(due), Some(TrimMemoryAction::Rest));
    // The frame that follows redraws what the rest gave back without arming another rest.
    idle.frame_done(true, due);
    assert_eq!(idle.merge_wake(None, due), None);
    assert_eq!(idle.woke(due + REST_AFTER * 6), None);

    // Real activity arms it again.
    let later = due + Duration::from_secs(40);
    idle.frame_done(true, later);
    assert_eq!(idle.woke(later + REST_AFTER), Some(TrimMemoryAction::Rest));
}

#[test]
fn continuous_drawing_soft_trims_every_30_seconds_and_never_rests() {
    let t0 = crate::time::now();
    let mut idle = IdleRest::default();
    idle.frame_done(true, t0);
    let mut soft = Vec::new();
    for ms in (16..=65_000).step_by(16) {
        let now = t0 + Duration::from_millis(ms);
        match idle.woke(now) {
            Some(TrimMemoryAction::Soft) => soft.push(ms / 1000),
            Some(other) => panic!("sustained drawing must not {other:?}"),
            None => {}
        }
        idle.frame_done(true, now);
    }
    assert_eq!(soft, vec![SUSTAINED.as_secs(), SUSTAINED.as_secs() * 2]);
}

#[test]
fn suspending_forgets_the_clock() {
    let t0 = crate::time::now();
    let mut idle = IdleRest::default();
    idle.frame_done(true, t0);
    idle.suspend();
    assert_eq!(idle.merge_wake(None, t0), None);
    assert_eq!(idle.woke(t0 + REST_AFTER * 2), None);
    let resumed = t0 + REST_AFTER * 3;
    idle.frame_done(true, resumed);
    assert_eq!(idle.woke(resumed + REST_AFTER), Some(TrimMemoryAction::Rest));
}
