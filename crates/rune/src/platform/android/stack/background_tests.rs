//! Host tests for polling a backgrounded activity's pages (`PageStack::hidden_wake`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::platform::android::stack::PageStack;
use crate::{App, AppSpec, Tx, WindowSpec, el};

use super::HIDDEN_WAKE_FLOOR_SECS;

#[derive(Default)]
struct Polls {
    count: Arc<AtomicUsize>,
    wake_after: Option<Duration>,
}

fn poll(s: &mut Polls, _: f64, tx: &mut Tx) -> bool {
    s.count.fetch_add(1, Ordering::SeqCst);
    if let Some(after) = s.wake_after {
        tx.wake_after(after);
    }
    false
}

/// A one-page stack whose activity was shown, then sent to the background.
fn backgrounded(wake_after: Option<Duration>) -> (PageStack, Arc<AtomicUsize>) {
    let _ = crate::windows::take_opened();
    let count = Arc::new(AtomicUsize::new(0));
    let polls = Arc::clone(&count);
    let mut spec = AppSpec::new("Main", (360.0, 800.0), Polls::default, |_, _| el());
    spec.poll = Some(poll);
    let app = App::new(spec).init(move || Polls { count: Arc::clone(&polls), wake_after });
    let mut stack = PageStack::new(Arc::new(|| {}));
    stack.set_host_visible(true);
    stack.set_host_focused(true);
    stack.set_initial(vec![WindowSpec::from_app("main", app).into()]);
    let _ = stack.pump();
    // `Event::Paused` then `Event::Stopped`: `Effect::SetActive(false)`, `Effect::SetVisible(false)`.
    stack.set_host_focused(false);
    stack.set_host_visible(false);
    (stack, count)
}

#[test]
fn backgrounded_page_polls_on_a_wake_without_a_frame() {
    let (mut stack, count) = backgrounded(None);
    let before = count.load(Ordering::SeqCst);
    assert_eq!(stack.hidden_wake(), None, "a poll that asks for nothing schedules nothing");
    assert_eq!(count.load(Ordering::SeqCst), before + 1, "the backgrounded page's poll runs once per wake");
}

#[test]
fn backgrounded_page_reports_its_next_timer_but_never_sooner_than_the_floor() {
    let (mut stack, _) = backgrounded(Some(Duration::from_secs(5)));
    let next = stack.hidden_wake().expect("the poll asked to wake again");
    assert!(next > 4.0 && next <= 5.0, "next wake in {next} s");

    let (mut stack, _) = backgrounded(Some(Duration::ZERO));
    assert_eq!(stack.hidden_wake(), Some(HIDDEN_WAKE_FLOOR_SECS));
}

#[test]
fn empty_stack_wake_asks_nothing() {
    let mut stack = PageStack::new(Arc::new(|| {}));
    assert_eq!(stack.hidden_wake(), None);
}
