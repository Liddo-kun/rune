# Tandem's Rune fork

Tandem-owned file (not in upstream). This branch, `tandem`, is `anomalyco/rune` at the commit Tandem's OpenCode Android build pins, plus the fixes listed below. What the fork is for, how it is kept up to date and the rules for changing it: `~/code/Tandem-v2/notes/rune-android.md`.

This file is only an inventory of the edits that exist in the code. Each edit to an upstream file carries an `UPSTREAM-DIVERGENCE: <why>` comment. When an edit is removed, or upstream ships an equivalent, delete its entry. Plans and to-dos do not belong here.

Based on upstream commit: `b4f6cdb66de0583e074c58237bc5b97c0786acbc`.

## Divergence from upstream

Keyboard input:

- A finger tap finishes an open keyboard composition before its press runs, as a mouse press does; without it a tap on a focus-keeping button (a composer's Send) read the field without the word being composed. `crates/rune/src/runtime/input/touch.rs` (`queue_tap_finish_ime`).
- Android: a key press or editor action that reaches the view finishes an open composition first, instead of Return and Escape being swallowed as on desktop. `crates/rune/src/platform/android/input.rs` (`finish_composition_before_device_key`).
- Android: a lone line break committed to an app-drawn editor arrives as a Return key, as on iOS. `crates/rune/src/platform/android/input.rs`, `editor.rs` (`app_editor_has_keyboard`).
- Android: an app-drawn editor with `ImePurpose::Terminal` gets a raw-key keyboard (`TYPE_NULL`); upstream ignored `ime_purpose` on Android. `crates/rune/src/platform/android/editor.rs` (`EditorConfig::for_app`).
- Android: a composing region the keyboard marks while a key or editor action it sent is still queued (SwiftKey's Return is `finishComposingText` + `performEditorAction`, followed at once by re-marking the word before the cursor) is ignored, and a composing region away from a collapsed caret is not composed and does not move the caret, as on an Android `EditText`; before, the caret was pulled back in front of the new line. `crates/rune/src/platform/android/ime_window.rs` (`WindowPhase::Behind`, `note_runtime_key`, `wants_report`, `edit_set_composing_region`, `apply_ime_edit`), `page.rs` (`text_input`).
- Tandem-owned tests for the above, registered at the end of `touch.rs` and `platform/android/input.rs`. `crates/rune/src/runtime/input/touch_tap_ime_tests.rs`, `crates/rune/src/platform/android/tandem_ime_tests.rs`.

Touch:

- Android: finger and stylus touches are converted from window dp to view points by the view's zoom (`Cx::zoom`), as mouse, hover and wheel input already were; upstream passed them unconverted, so at any zoom other than 1 every tap landed off target by the zoom factor. `crates/rune/src/platform/android/touch.rs` (`apply_android_touch`), `page.rs`; Tandem-owned test `tandem_touch_zoom_tests.rs`, registered at the end of `touch.rs`.
- Tab strip: `TabStrip::hold_to_drag` attaches a tab's drag with `El::on_long_press_drag` instead of `on_drag` + `claims_drag_axis`, so a finger swipe scrolls the strip and a hold starts the drag; `TabStrip::on_drag_begin` reports a tab starting to move, so the app can close the menu the hold opened. Both off unless set; Tandem's Android app sets them. `crates/rune-kit-core/src/shell/tab_strip.rs` (`TabHandlers`, `bind_tab`).
- Tab strip, Android: a tab's title fades over its last 8 points instead of 16, and a tab with no close button or status mark leaves no 4 point margin after its title, because Tandem's Android tabs have no close button. `crates/rune-kit-core/src/shell/tab_strip/tab.rs` (`FADE`), `tab/heading.rs` (`PLAIN_END`).

File picker:

- Android path-based Open dialogs (`Tx::open_file`, `Tx::open_files`) run the document picker and answer with copies in `<cacheDir>/rune-picked/` made on a task thread (copies from earlier processes or older than 24 hours are removed), instead of being refused; path-based Save and folder dialogs are still refused. Why: OpenCode asks for paths when a plugin picks a file (`plugin_host/bridge/requests/dispatch.rs`) and for a project's picture, a session import, a diagnostics capture and a cookie import (`open_file`); its attach button no longer does (`Tx::pick_files` since opencode#70845). `crates/rune/src/platform/android/picker_copy.rs` (Tandem-owned), `picker_copy_tests.rs` (Tandem-owned), `picker.rs`, `picker_tests.rs`, `page.rs`, `host/mod.rs`, `host/emit.rs`, `android.rs`.

Back:

- Android Back that no handler takes as `Key::Escape` is offered again as `Key::BrowserBack` before the Activity leaves, so apps can go back a screen. `crates/rune/src/platform/android/machine/back_gesture.rs`, `machine_tests.rs` (test), `ANDROID.md`, `changelog/unreleased/2026-12-14-android-back-browser-back.md`.

Notifications and background:

- Android: a paused or stopped activity polls its pages on wakes (`RuntimeCore::hidden_wake`, as desktop does for hidden windows) and keeps their timers, paced at no more than 60 Hz, so background stream events reach the app and can post notifications. `crates/rune/src/platform/android/host/jni.rs`, `page.rs`, `page/entry.rs`, `stack.rs`; Tandem-owned `page/entry/background.rs`, `stack/background.rs`, `stack/background_tests.rs`.

Memory:

- The Android host runs desktop's visible idle rest: after upstream's `REST_AFTER` (2 s) without a drawn frame it gives back unused runtime and renderer caches and calls `App::on_rest`, and soft-trims every 30 s of sustained drawing, because Android 14+ sends no foreground `onTrimMemory`. `crates/rune/src/platform/android/idle_rest.rs` (Tandem-owned), `idle_rest_tests.rs` (Tandem-owned), `platform/android.rs`, `platform/android/host/{mod.rs,emit.rs}`.
