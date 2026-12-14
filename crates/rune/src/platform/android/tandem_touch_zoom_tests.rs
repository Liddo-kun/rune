//! Tandem-owned (not in upstream): a finger tap on a zoomed view lands where the finger is.

use std::sync::{Arc, Mutex};

use super::super::stack::PageStack;
use crate::{App, AppSpec, Cx, TouchPhase, WindowSpec, col, el};

#[test]
fn android_finger_tap_hits_the_element_under_the_finger_at_2x_zoom() {
    #[derive(Default)]
    struct AppS { taps: Arc<Mutex<Vec<&'static str>>> }

    let taps = Arc::new(Mutex::new(Vec::new()));
    let taps_init = Arc::clone(&taps);
    let app = App::new(AppSpec::new("ZoomTouch", (360.0, 640.0), AppS::default, |_, cx: &mut Cx<AppS>| {
        cx.zoom(2.0);
        col().size(180.0, 320.0)
            .child(el().key("top").size(180.0, 80.0).hit().on_press(|s: &mut AppS, _: &mut crate::el::Tx| s.taps.lock().unwrap().push("top")))
            .child(el().key("target").size(180.0, 100.0).hit().on_press(|s: &mut AppS, _: &mut crate::el::Tx| s.taps.lock().unwrap().push("target")))
    }))
    .init(move || AppS { taps: taps_init });

    let mut stack = PageStack::new(Arc::new(|| {}));
    stack.set_host_visible(true);
    stack.set_host_focused(true);
    stack.set_initial(vec![WindowSpec::from_app("main", app).into()]);
    stack.set_viewport((360.0, 640.0), 2.0);
    stack.step_top_frame(0.0);
    assert_eq!(stack.top_runtime_core().unwrap().zoom(), 2.0);

    // Window dp (120, 220) at 2x zoom is view point (60, 110): inside "target" (view y 80..180).
    // Taken as view points it would be below both elements and tap nothing.
    stack.touch(1, TouchPhase::Started, 120.0, 220.0, 0.0);
    stack.touch(1, TouchPhase::Ended, 120.0, 220.0, 0.05);
    stack.step_top_frame(1.0 / 60.0);
    assert_eq!(*taps.lock().unwrap(), vec!["target"]);

    // Window dp (120, 100) is view point (60, 50): "top". Unconverted it would hit "target".
    stack.touch(2, TouchPhase::Started, 120.0, 100.0, 1.0);
    stack.touch(2, TouchPhase::Ended, 120.0, 100.0, 1.05);
    stack.step_top_frame(1.0 / 60.0);
    assert_eq!(*taps.lock().unwrap(), vec!["target", "top"]);
}
