//! UPSTREAM-DIVERGENCE: Tandem-owned tests (not in upstream) for keys and editor actions that
//! reach the view while the keyboard is composing, a keyboard's Return committed as a line break
//! to an app-owned editor, a terminal's raw-key keyboard configuration, and a keyboard re-marking
//! a word right after the Return it sent as an editor action.

use crate::edit::TextEdit;
use crate::runtime::HostRuntime;
use crate::{Cx, El, Env, ImePurpose, Runtime, TextStyle, TouchPhase, col, el, text_input};

use super::*;
use crate::platform::android::editor::{
    EditorConfig, EditorSnapshot, IME_FLAG_NO_EXTRACT_UI, IME_FLAG_NO_FULLSCREEN, active_editor_config, sample_editor,
};
use crate::platform::android::ime_window::{ImeEdit, ImeWindow, apply_ime_edit};

#[derive(Default)]
struct Form {
    search: TextEdit,
    notes: TextEdit,
    /// A composer: the app writes the line break for Return itself.
    prompt: TextEdit,
    submitted: Vec<String>,
}

fn form_view(s: &Form, _: &mut Cx<Form>) -> El {
    let st = TextStyle::new(14.0, 400.0);
    col().size(360.0, 300.0).children([
        text_input(&s.search, st)
            .key("search")
            .single_line()
            .size(280.0, 32.0)
            .on_edit(|f: &mut Form| &mut f.search)
            .on_submit(|f: &mut Form, _| f.submitted.push(f.search.text.clone())),
        text_input(&s.notes, st).key("notes").size(280.0, 80.0).on_edit(|f: &mut Form| &mut f.notes),
        text_input(&s.prompt, st)
            .key("prompt")
            .size(280.0, 80.0)
            .on_edit(|f: &mut Form| &mut f.prompt)
            .on_input_key(|f: &mut Form, ev: &KeyEvent, _| {
                if ev.key != Key::Enter || f.prompt.is_composing() {
                    return false;
                }
                f.prompt.insert("\n");
                true
            }),
    ])
}

fn form(focus: &str) -> (HostRuntime<Form>, ImeWindow) {
    let mut rt = Runtime::new(Form::default(), form_view, (360.0, 300.0), Env::new(true, 3.0));
    rt.frame(0.0);
    let (x, y) = rt.find(focus).unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.0);
    rt.frame(0.016);
    rt.touch(1, TouchPhase::Ended, x, y, 0.04);
    let mut host = HostRuntime::from(rt);
    let mut window = ImeWindow::default();
    let _ = frame(&mut host, &mut window);
    (host, window)
}

fn rt<S: 'static>(host: &mut HostRuntime<S>) -> &mut Runtime<S> {
    let HostRuntime::Owned(rt) = host else { unreachable!() };
    rt
}

/// A frame, then what the Android host does after one: samples the editor (taking the pending
/// keyboard restart request) and re-anchors the `InputConnection` text window.
fn frame<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow) -> EditorSnapshot {
    let rt = rt(host);
    rt.frame(0.016);
    let core = rt.core_mut();
    let editor = sample_editor(core);
    let allowed = editor.config.is_some();
    let prev_start = if editor.reset { None } else { window.origin() };
    let text = if allowed { core.ime_text_window(prev_start) } else { None };
    let preedit = if allowed { core.focused_preedit() } else { None };
    let _ = window.sync_after_frame(allowed, text, preedit, editor.reset);
    editor
}

/// One `InputConnection` edit, as the keyboard makes it, then a frame.
fn edit<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow, edit: ImeEdit) -> EditorSnapshot {
    apply_ime_edit(rt(host).core_mut(), window, edit);
    frame(host, window)
}

fn compose<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow, text: &str) {
    let _ = edit(host, window, ImeEdit::SetComposingText { text: text.into(), new_cursor_position: 1 });
}

/// A key press or editor action that reached the view (`RuneView.onKeyDown`, `sendKeyEvent`,
/// `performEditorAction`), then a frame.
fn device_key<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow, event: KeyEvent) -> EditorSnapshot {
    send_key(host, window, event);
    frame(host, window)
}

/// What `Page::text_input` does with a key from the view: queues it in the runtime and marks the
/// keyboard's window behind it until the next frame.
fn send_key<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow, event: KeyEvent) {
    let mut action = Some(TextInputAction::key_down(event, false));
    host.with_driver(&mut |core, app| {
        if let Some(a) = action.take() {
            assert!(apply_text_input_with_driver(core, app, a));
        }
    });
    window.note_runtime_key();
}

/// One `InputConnection` edit with no frame after it.
fn edit_now<S: 'static>(host: &mut HostRuntime<S>, window: &mut ImeWindow, edit: ImeEdit) {
    apply_ime_edit(rt(host).core_mut(), window, edit);
}

/// SwiftKey's Return in a multi-line field, as logged on a tablet: `finishComposingText` and
/// `performEditorAction(UNSPECIFIED)` in one batch, then, before the app's next frame, it reads the
/// text and marks the word before its cursor composing again.
#[test]
fn return_as_an_editor_action_leaves_the_caret_after_the_new_line() {
    let (mut host, mut window) = form("prompt");
    compose(&mut host, &mut window, "Ping");

    edit_now(&mut host, &mut window, ImeEdit::FinishComposingText);
    send_key(&mut host, &mut window, map_editor_action(0).unwrap());
    assert_eq!(window.window_text().as_deref(), Some("Ping"), "the keyboard reads the window before the frame");
    edit_now(&mut host, &mut window, ImeEdit::SetComposingRegion { start: 0, end: 4 });
    let _ = frame(&mut host, &mut window);

    let state = &rt(&mut host).state.prompt;
    assert_eq!(state.text, "Ping\n");
    assert_eq!(state.preedit(), None, "the stale region is not composed");
    assert_eq!(state.range(), (5, 5), "the caret is after the line break");
    assert_eq!(window.selection_state().map(|s| (s.sel_start, s.composing_start)), Some((5, -1)));

    // The next letter goes on the new line, and the keyboard can mark words again.
    compose(&mut host, &mut window, "x");
    assert_eq!(rt(&mut host).state.prompt.display().0, "Ping\nx");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("x".into()));
    let _ = edit(&mut host, &mut window, ImeEdit::SetComposingRegion { start: 5, end: 6 });
    assert_eq!(rt(&mut host).state.prompt.preedit().map(|p| p.0), Some("x"));
}

/// The same Return when the app's frame lands first and the keyboard's re-marking arrives after
/// it (also seen on the tablet): the region is away from the caret, so nothing is composed and
/// the caret stays after the line break.
#[test]
fn a_composing_region_away_from_the_caret_does_not_move_it() {
    let (mut host, mut window) = form("prompt");
    compose(&mut host, &mut window, "teh");
    edit_now(&mut host, &mut window, ImeEdit::FinishComposingText);
    send_key(&mut host, &mut window, map_editor_action(0).unwrap());
    let _ = frame(&mut host, &mut window);
    assert_eq!(window.selection_state().map(|s| s.sel_start), Some(4));

    assert!(apply_ime_edit(rt(&mut host).core_mut(), &mut window, ImeEdit::SetComposingRegion { start: 0, end: 3 }));
    let rt_ref = rt(&mut host);
    rt_ref.frame(0.016);
    let core = rt_ref.core_mut();
    let text = core.ime_text_window(window.origin());
    let sync = window.sync_after_frame(true, text, core.focused_preedit(), false);
    assert_eq!(rt(&mut host).state.prompt.preedit(), None);
    assert_eq!(rt(&mut host).state.prompt.range(), (4, 4));
    assert_eq!(
        sync.update_selection.map(|s| (s.sel_start, s.sel_end, s.composing_start, s.composing_end)),
        Some((4, 4, -1, -1)),
        "the keyboard hears that nothing is composing, even though the selection did not change",
    );
}

/// The same Return with the caret inside a line ("Ab c|d"): the line splits at the caret.
#[test]
fn return_as_an_editor_action_mid_line_splits_at_the_caret() {
    let (mut host, mut window) = form("prompt");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("Ab cd".into()));
    let _ = edit(&mut host, &mut window, ImeEdit::SetSelection { start: 4, end: 4 });

    edit_now(&mut host, &mut window, ImeEdit::FinishComposingText);
    send_key(&mut host, &mut window, map_editor_action(0).unwrap());
    edit_now(&mut host, &mut window, ImeEdit::SetComposingRegion { start: 3, end: 4 });
    let _ = frame(&mut host, &mut window);
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("x".into()));
    assert_eq!(rt(&mut host).state.prompt.text, "Ab c\nxd");
}

#[test]
fn the_keyboards_action_key_submits_a_field_with_the_word_still_being_composed() {
    let (mut host, mut window) = form("search");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("ping ".into()));
    compose(&mut host, &mut window, "pong");
    assert_eq!(rt(&mut host).state.search.text, "ping ");
    assert_eq!(window.window_text().as_deref(), Some("ping pong"), "the keyboard reads the word in place");

    let after = device_key(&mut host, &mut window, map_editor_action(IME_ACTION_DONE).unwrap());
    let rt = rt(&mut host);
    assert_eq!(rt.state.submitted, ["ping pong"], "Return is not swallowed, and submits what the field shows");
    assert_eq!(rt.state.search.preedit(), None);
    assert!(after.reset, "the keyboard is told to drop its copy of the word");
}

#[test]
fn a_backspace_key_that_reaches_the_view_edits_the_word_being_composed_as_text() {
    let (mut host, mut window) = form("notes");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("ping ".into()));
    compose(&mut host, &mut window, "pong");

    let after = device_key(&mut host, &mut window, KeyEvent::from(Key::Backspace));
    assert!(after.reset);
    let rt = rt(&mut host);
    assert_eq!(rt.state.notes.text, "ping pon", "the composed word is kept, less its last letter");
    assert_eq!(rt.state.notes.preedit(), None);
    assert_eq!(window.window_text().as_deref(), Some("ping pon"));
}

#[test]
fn a_key_that_reaches_the_view_with_nothing_composing_asks_for_no_keyboard_restart() {
    let (mut host, mut window) = form("notes");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("ping".into()));

    let after = device_key(&mut host, &mut window, KeyEvent::from(Key::Backspace));
    assert_eq!(rt(&mut host).state.notes.text, "pin");
    assert!(!after.reset);
}

#[test]
fn the_keyboards_own_word_replacement_still_deletes_its_whole_region() {
    let (mut host, mut window) = form("notes");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("hello wrold".into()));

    // `setComposingRegion` over the word, then `setComposingText("")`: the Backspace `ImeWindow`
    // makes for it takes the whole region, not one letter of a finished composition.
    let _ = edit(&mut host, &mut window, ImeEdit::SetComposingRegion { start: 6, end: 11 });
    assert_eq!(rt(&mut host).state.notes.preedit().map(|p| p.0), Some("wrold"));
    let after = edit(&mut host, &mut window, ImeEdit::SetComposingText { text: String::new(), new_cursor_position: 1 });
    assert!(!after.reset);
    assert_eq!(rt(&mut host).state.notes.text, "hello ");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("world".into()));
    assert_eq!(rt(&mut host).state.notes.text, "hello world");
}

#[test]
fn a_line_break_committed_to_a_text_field_is_still_a_line_break() {
    let (mut host, mut window) = form("notes");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("a".into()));
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("\n".into()));
    assert_eq!(rt(&mut host).state.notes.text, "a\n");
}

#[derive(Default)]
struct Terminal {
    /// What `App::on_ime` and `on_key` heard, in order.
    log: Vec<String>,
    purpose: ImePurpose,
}

fn terminal_view(s: &Terminal, _: &mut Cx<Terminal>) -> El {
    col().size(360.0, 200.0).child(el().key("caret").size(2.0, 18.0).ime_cursor().ime_purpose(s.purpose))
}

fn terminal(purpose: ImePurpose) -> HostRuntime<Terminal> {
    let mut rt = Runtime::new(Terminal { purpose, ..Default::default() }, terminal_view, (360.0, 200.0), Env::new(true, 3.0));
    rt.hooks.on_ime = Some(|s, ev, _| {
        s.log.push(format!("{ev:?}"));
        true
    });
    rt.on_key = Some(|s, ev, _| {
        s.log.push(format!("key {:?}", ev.key));
        true
    });
    rt.frame(0.0);
    HostRuntime::from(rt)
}

#[test]
fn a_terminal_gets_a_raw_key_keyboard_and_other_app_editors_keep_the_text_keyboard() {
    let mut host = terminal(ImePurpose::Terminal);
    assert_eq!(
        active_editor_config(rt(&mut host).core()),
        Some(EditorConfig {
            input_type: 0,
            ime_options: IME_FLAG_NO_EXTRACT_UI | IME_FLAG_NO_FULLSCREEN,
            autofill: None,
            accepts_content: false,
        }),
    );
    let mut host = terminal(ImePurpose::Normal);
    assert_eq!(active_editor_config(rt(&mut host).core()), Some(EditorConfig::default_multiline()));
}

#[test]
fn return_reaches_an_app_editor_as_a_key_after_the_word_still_being_composed() {
    let mut host = terminal(ImePurpose::Terminal);
    let mut window = ImeWindow::default();
    let _ = frame(&mut host, &mut window);

    // A Return key event (or editor action) mid-composition: the word, then the key.
    compose(&mut host, &mut window, "42");
    let _ = device_key(&mut host, &mut window, KeyEvent::from(Key::Enter));
    assert_eq!(rt(&mut host).state.log, [r#"Preedit("42", Some((2, 2)), [])"#, r#"Commit("42")"#, "key Enter"]);

    // Return committed as a line break, alone and mid-composition: a key, not pasted text.
    rt(&mut host).state.log.clear();
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("ls".into()));
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("\n".into()));
    compose(&mut host, &mut window, "pwd");
    let _ = edit(&mut host, &mut window, ImeEdit::CommitText("\n".into()));
    assert_eq!(
        rt(&mut host).state.log,
        [r#"Commit("ls")"#, "key Enter", r#"Preedit("pwd", Some((3, 3)), [])"#, r#"Commit("pwd")"#, "key Enter"],
    );
}
