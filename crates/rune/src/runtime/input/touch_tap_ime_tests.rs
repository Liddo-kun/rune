//! UPSTREAM-DIVERGENCE: Tandem-owned tests (not in upstream) for `commit_touch_tap` finishing an
//! open input-method composition before a finger tap's press runs, as a mouse press does.
use super::*;
use crate::edit::Ime;
use crate::{ScrollSpec, TextEdit, TextStyle, col, el, text_input};

#[derive(Default)]
struct Page {
    field: TextEdit,
    /// What the "send" button read from the field on each tap.
    sent: Vec<String>,
    /// What `App::on_ime` and the app editor's key bar heard, in order.
    log: Vec<String>,
    rows: usize,
}

fn view(s: &Page, _: &mut Cx<Page>) -> El {
    col().size(320.0, 520.0).children([
        text_input(&s.field, TextStyle::new(14.0, 400.0))
            .key("field")
            .size(200.0, 36.0)
            .on_edit(|s: &mut Page| &mut s.field),
        // A composer's send button: it keeps the field's focus (and the soft keyboard), reads
        // the field's text and empties it.
        el().key("send")
            .size(120.0, 44.0)
            .preserve_focus_on_press(true)
            .on_press(|s: &mut Page| {
                s.sent.push(s.field.text.clone());
                s.field.clear();
            }),
        // A terminal: an app-owned editor (`App::on_ime`) with a focus-keeping key bar button.
        el().key("editor")
            .size(200.0, 60.0)
            .focusable(true)
            .child(el().key("caret").absolute(12.0, 12.0).size(2.0, 18.0).ime_cursor()),
        el().key("bar-key")
            .size(120.0, 44.0)
            .preserve_focus_on_press(true)
            .on_press(|s: &mut Page| s.log.push("bar-key".into())),
        col().key("list").w_full().h(200.0).scroll(ScrollSpec { stick_bottom: false }).children(
            (0..30).map(|i| el().key(format!("row{i}")).w_full().h(40.0).on_press(|s: &mut Page| s.rows += 1)),
        ),
    ])
}

fn rig() -> Runtime<Page> {
    let mut rt = Runtime::new(Page::default(), view, (320.0, 520.0), Env::new(true, 1.0));
    rt.hooks.on_ime = Some(|s, ev, _| {
        s.log.push(format!("{ev:?}"));
        true
    });
    rt.frame(0.0);
    rt
}

fn tap(rt: &mut Runtime<Page>, key: &str, time: f64) {
    let (x, y) = rt.find(key).unwrap();
    rt.touch(1, TouchPhase::Started, x, y, time);
    rt.touch(1, TouchPhase::Ended, x, y, time + 0.05);
    rt.frame(0.0);
}

fn compose(rt: &mut Runtime<Page>, text: &str) {
    rt.ime(Ime::Preedit(text.into(), Some((text.len(), text.len())), Vec::new()));
    rt.frame(0.0);
    rt.core_mut().edit.ime_reset = false;
}

#[test]
fn a_finger_tap_on_a_focus_keeping_button_sends_the_word_still_being_composed() {
    let mut rt = rig();
    tap(&mut rt, "field", 1.0);
    assert!(rt.state.field.focused);
    rt.ime(Ime::Commit("Reply with the single word ".into()));
    compose(&mut rt, "pong");
    assert_eq!(rt.state.field.text, "Reply with the single word ", "the preedit is not text yet");
    assert_eq!(rt.state.field.preedit().map(|p| p.0), Some("pong"));

    tap(&mut rt, "send", 2.0);
    assert_eq!(rt.state.sent, ["Reply with the single word pong"], "the press reads what the field shows");
    assert!(rt.state.field.focused, "the button keeps the field's focus");
    assert_eq!(rt.state.field.text, "");
    assert_eq!(rt.state.field.preedit(), None, "no composition is left over in the emptied field");
    assert!(rt.core().edit.ime_reset, "the input method is told to drop its own copy");

    // The next word starts clean.
    compose(&mut rt, "again");
    tap(&mut rt, "send", 3.0);
    assert_eq!(rt.state.sent.last().map(String::as_str), Some("again"));
}

#[test]
fn a_finger_tap_without_a_composition_asks_for_no_input_method_reset() {
    let mut rt = rig();
    tap(&mut rt, "field", 1.0);
    rt.ime(Ime::Commit("done".into()));
    rt.frame(0.0);
    rt.core_mut().edit.ime_reset = false;
    tap(&mut rt, "send", 2.0);
    assert_eq!(rt.state.sent, ["done"]);
    assert!(!rt.core().edit.ime_reset);
}

#[test]
fn a_finger_tap_on_a_focus_keeping_button_finishes_the_apps_composition_before_its_press() {
    let mut rt = rig();
    tap(&mut rt, "editor", 1.0);
    rt.state.log.clear();
    compose(&mut rt, "ls");
    assert!(rt.core().edit.app_ime_composing());

    tap(&mut rt, "bar-key", 2.0);
    assert!(!rt.core().edit.app_ime_composing());
    assert!(rt.core().edit.ime_reset);
    assert_eq!(rt.state.log, [r#"Preedit("ls", Some((2, 2)), [])"#, r#"Commit("ls")"#, "bar-key"]);
}

#[test]
fn a_finger_pan_leaves_the_composition_open() {
    let mut rt = rig();
    tap(&mut rt, "field", 1.0);
    compose(&mut rt, "pong");

    let (x, y) = rt.find("row2").unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 2.0);
    for i in 1..=6 {
        rt.touch(1, TouchPhase::Moved, x, y - 12.0 * i as f32, 2.0 + i as f64 * 0.01);
    }
    rt.touch(1, TouchPhase::Ended, x, y - 72.0, 2.07);
    rt.frame(0.0);
    assert_eq!(rt.state.rows, 0, "a pan taps nothing");
    assert_eq!(rt.state.field.preedit().map(|p| p.0), Some("pong"), "scrolling keeps the word being composed");
    assert!(!rt.core().edit.ime_reset);
}
