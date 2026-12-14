//! Host-independent unit tests for path-based Open dialogs on Android (`picker_copy`).
//!
//! Tandem-owned test file (not in upstream Rune).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::file_dialog::{FileDialogOptions, FileHandle, FileHandleProvider};
use crate::{Cx, El, Env, Runtime, el};

use super::picker::{PickAction, PickAnswer, PickStep, PickedDocument, deliver_pick_or_copy, take_pick};
use super::picker_copy::{DIR_NAME, MAX_AGE, copy_all, safe_name, sniff_extension, sweep};

struct Bytes(Vec<u8>);

impl FileHandleProvider for Bytes {
    fn reader(&self) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(io::Cursor::new(self.0.clone())))
    }
}

struct Broken;

impl FileHandleProvider for Broken {
    fn reader(&self) -> io::Result<Box<dyn Read + Send>> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "no read grant"))
    }
}

#[derive(Default)]
struct AppState {
    path: Vec<Result<Option<PathBuf>, String>>,
    paths: Vec<Result<Option<Vec<PathBuf>>, String>>,
    handles: Vec<Result<Option<Vec<FileHandle>>, String>>,
}

fn make_rt() -> Runtime<AppState> {
    let view = |_: &AppState, _: &mut Cx<AppState>| -> El { el() };
    let mut rt = Runtime::new(AppState::default(), view, (360.0, 800.0), Env::default());
    rt.core_mut().host.file_dialogs = true;
    rt
}

/// A fresh, empty directory under the system temp directory.
fn temp_root(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rune-picker-copy-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn doc(uri: &str, name: &str) -> PickedDocument {
    PickedDocument { uri: uri.into(), name: name.into() }
}

fn waker() -> (Arc<AtomicBool>, crate::runtime::Waker) {
    let woke = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&woke);
    (woke, Arc::new(move || flag.store(true, Ordering::SeqCst)))
}

/// Polls `take_pick` the way the Android host does each frame until the copy job answers.
fn wait_for_answer(rt: &mut Runtime<AppState>, woke: &AtomicBool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !woke.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "copy job never woke the host");
        assert_eq!(take_pick(rt.core_mut()), PickStep::None, "dialog must stay open while copying");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(take_pick(rt.core_mut()), PickStep::Refused);
    assert!(rt.has_pending_input());
    rt.frame(1.0 / 60.0);
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR rest of image";

#[test]
fn open_files_runs_multi_picker_and_answers_with_cached_copies() {
    let root = temp_root("multi");
    let mut rt = make_rt();
    rt.update(|_, tx| {
        tx.open_files(FileDialogOptions::default(), |s: &mut AppState, res, _| {
            s.paths.push(res.map_err(|e| e.0));
        });
    });
    let PickStep::Start(req) = take_pick(rt.core_mut()) else { panic!("expected PickStep::Start") };
    assert_eq!(req.action, PickAction::Open { multiple: true });
    assert_eq!(req.mime_type, "*/*");

    let big: Vec<u8> = (0..(600 * 1024u32)).map(|i| (i % 251) as u8).collect();
    let contents = [("content://m/1", PNG.to_vec()), ("content://m/2", big.clone())];
    let (woke, wake) = waker();
    deliver_pick_or_copy(
        rt.core_mut(),
        req.id,
        PickAnswer::Picked(vec![doc("content://m/1", "Screenshot.png"), doc("content://m/2", "notes.txt")]),
        move |uri| Bytes(contents.iter().find(|(u, _)| *u == uri).unwrap().1.clone()),
        Some(root.clone()),
        wake,
    );
    assert!(rt.state.paths.is_empty());
    wait_for_answer(&mut rt, &woke);

    let paths = rt.state.paths.pop().unwrap().unwrap().unwrap();
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| p.starts_with(root.join(DIR_NAME))));
    assert_eq!(paths[0].file_name().unwrap(), "Screenshot.png");
    assert_eq!(paths[1].file_name().unwrap(), "notes.txt");
    assert_eq!(std::fs::read(&paths[0]).unwrap(), PNG);
    assert_eq!(std::fs::read(&paths[1]).unwrap(), big);
    assert!(rt.file_dialog().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn open_file_adds_sniffed_extension_to_extensionless_names() {
    let root = temp_root("single");
    let mut rt = make_rt();
    rt.update(|_, tx| {
        tx.open_file(FileDialogOptions::default(), |s: &mut AppState, res, _| {
            s.path.push(res.map_err(|e| e.0));
        });
    });
    let PickStep::Start(req) = take_pick(rt.core_mut()) else { panic!("expected PickStep::Start") };
    assert_eq!(req.action, PickAction::Open { multiple: false });
    let (woke, wake) = waker();
    deliver_pick_or_copy(
        rt.core_mut(),
        req.id,
        PickAnswer::Picked(vec![doc("content://media/external/images/media/42", "")]),
        |_| Bytes(PNG.to_vec()),
        Some(root.clone()),
        wake,
    );
    wait_for_answer(&mut rt, &woke);
    let path = rt.state.path.pop().unwrap().unwrap().unwrap();
    assert_eq!(path.file_name().unwrap(), "42.png");
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cancel_error_and_unreadable_documents_answer_path_dialogs() {
    let root = temp_root("fail");
    let mut rt = make_rt();
    let ask = |rt: &mut Runtime<AppState>| {
        rt.update(|_, tx| {
            tx.open_files(FileDialogOptions::default(), |s: &mut AppState, res, _| {
                s.paths.push(res.map_err(|e| e.0));
            });
        });
        let PickStep::Start(req) = take_pick(rt.core_mut()) else { panic!("expected PickStep::Start") };
        req.id
    };

    let id = ask(&mut rt);
    let (_, wake) = waker();
    deliver_pick_or_copy(rt.core_mut(), id, PickAnswer::Cancelled, |_| Broken, Some(root.clone()), wake);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.paths.pop().unwrap(), Ok(None));

    let id = ask(&mut rt);
    let (_, wake) = waker();
    deliver_pick_or_copy(rt.core_mut(), id, PickAnswer::Error("no picker".into()), |_| Broken, Some(root.clone()), wake);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.paths.pop().unwrap().unwrap_err(), "no picker");

    let id = ask(&mut rt);
    let (woke, wake) = waker();
    deliver_pick_or_copy(rt.core_mut(), id, PickAnswer::Picked(vec![doc("content://x/1", "secret.pdf")]), |_| Broken, Some(root.clone()), wake);
    wait_for_answer(&mut rt, &woke);
    let err = rt.state.paths.pop().unwrap().unwrap_err();
    assert!(err.starts_with("secret.pdf: "), "unexpected error: {err}");
    let leftovers = std::fs::read_dir(root.join(DIR_NAME)).map(|d| d.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "a failed copy must remove its directory");

    let id = ask(&mut rt);
    let (_, wake) = waker();
    deliver_pick_or_copy(rt.core_mut(), id, PickAnswer::Picked(vec![doc("content://x/2", "a.txt")]), |_| Bytes(b"a".to_vec()), None, wake);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.paths.pop().unwrap().unwrap_err().contains("cache directory"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn handle_dialogs_still_receive_handles_without_copying() {
    let root = temp_root("handles");
    let mut rt = make_rt();
    rt.update(|_, tx| {
        tx.pick_files(FileDialogOptions::default(), |s: &mut AppState, res, _| {
            s.handles.push(res.map_err(|e| e.0));
        });
    });
    let PickStep::Start(req) = take_pick(rt.core_mut()) else { panic!("expected PickStep::Start") };
    let (woke, wake) = waker();
    deliver_pick_or_copy(
        rt.core_mut(),
        req.id,
        PickAnswer::Picked(vec![doc("content://h/1", "photo.png")]),
        |_| Bytes(PNG.to_vec()),
        Some(root.clone()),
        wake,
    );
    rt.frame(1.0 / 60.0);
    let handles = rt.state.handles.pop().unwrap().unwrap().unwrap();
    assert_eq!(handles[0].path(), None);
    assert_eq!(handles[0].read_bytes().unwrap(), PNG);
    assert!(!woke.load(Ordering::SeqCst));
    assert!(!root.join(DIR_NAME).exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sweep_removes_other_processes_and_stale_copies_but_keeps_fresh_ones() {
    let root = temp_root("sweep");
    let base = root.join(DIR_NAME);
    let now = SystemTime::now();
    let ours = base.join(format!("{}-1-1", std::process::id()));
    let other = base.join("1-1-1");
    let stray = base.join("stray.bin");
    for dir in [&ours, &other] {
        std::fs::create_dir_all(dir.join("0")).unwrap();
        std::fs::write(dir.join("0").join("f.txt"), b"x").unwrap();
    }
    std::fs::write(&stray, b"x").unwrap();
    sweep(&base, now);
    assert!(ours.exists());
    assert!(!other.exists());
    assert!(!stray.exists());
    // A day later even this process's copy is stale.
    sweep(&base, now + MAX_AGE + Duration::from_secs(1));
    assert!(!ours.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn copy_all_keeps_duplicate_names_apart() {
    let root = temp_root("dupes");
    let docs = [
        FileHandle::from_provider("image.png", Bytes(b"one".to_vec())),
        FileHandle::from_provider("image.png", Bytes(b"two".to_vec())),
    ];
    let outcome = copy_all(&root.join(DIR_NAME), 7, &docs, SystemTime::now());
    let paths = match outcome {
        Ok(crate::file_dialog::DialogAnswer::Many(Some(paths))) => paths,
        other => panic!("unexpected outcome: {:?}", other.map(|a| a.is_some())),
    };
    assert_ne!(paths[0], paths[1]);
    assert_eq!(std::fs::read(&paths[0]).unwrap(), b"one");
    assert_eq!(std::fs::read(&paths[1]).unwrap(), b"two");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn safe_name_and_sniffing_cover_edge_cases() {
    assert_eq!(safe_name("photo.jpg"), "photo.jpg");
    assert_eq!(safe_name("../../etc/passwd"), ".._.._etc_passwd");
    assert_eq!(safe_name("a\\b\nc"), "a_b_c");
    assert_eq!(safe_name("  "), "document");
    assert_eq!(safe_name(".."), "document");
    let long = format!("{}.jpeg", "é".repeat(150));
    let cut = safe_name(&long);
    assert!(cut.len() <= 200 && cut.ends_with(".jpeg"), "{cut}");
    assert!(Path::new(&cut).extension().is_some());

    assert_eq!(sniff_extension(PNG), Some("png"));
    assert_eq!(sniff_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
    assert_eq!(sniff_extension(b"GIF89a...."), Some("gif"));
    assert_eq!(sniff_extension(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
    assert_eq!(sniff_extension(b"%PDF-1.7"), Some("pdf"));
    assert_eq!(sniff_extension(b"hello"), None);
    assert_eq!(sniff_extension(b""), None);
}
