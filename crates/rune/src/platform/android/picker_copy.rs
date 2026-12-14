//! Path-based Open dialogs ([`Tx::open_file`](crate::Tx::open_file),
//! [`Tx::open_files`](crate::Tx::open_files)) on Android.
//!
//! Tandem-owned module (not in upstream Rune). The Storage Access Framework picker returns
//! `content://` URIs, not filesystem paths, so a path-based Open dialog runs the same document
//! picker as [`Tx::pick_files`](crate::Tx::pick_files) and each picked document is copied into
//! `<cacheDir>/rune-picked/` on a task thread. The dialog stays open while the copy runs; its
//! answer (the copies' paths, or the first failure) is handed back to the UI thread through a
//! process-wide slot that [`take_pick`](super::picker::take_pick) polls every frame, as iOS's
//! `UIDocumentPickerViewController(asCopy:)` hands back copies.
//!
//! Copies are kept for [`MAX_AGE`] within one process: an app may read a picked path at any time
//! before it uses it (for example when a prompt is sent). Each new copy job first deletes copies
//! left by earlier processes and copies older than [`MAX_AGE`]; Android may also clear the cache
//! directory under storage pressure.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use crate::file_dialog::{DialogAnswer, DialogOutcome, FileDialogError, FileHandle};
use crate::runtime::{RuntimeCore, Waker};

/// Subdirectory of the app cache directory that holds picked copies.
pub(crate) const DIR_NAME: &str = "rune-picked";

/// How long a copy is kept within one process.
pub(crate) const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

const COPY_BUFFER: usize = 256 * 1024;
const MAX_NAME_BYTES: usize = 200;

/// One running or finished copy for the dialog `id` of the runtime identified by `owner`.
struct Job {
    owner: usize,
    id: u64,
    outcome: Option<DialogOutcome>,
}

/// Copy jobs by runtime. Answers cross from task threads to the UI thread here because
/// `RuntimeCore` is not `Send`; each runtime has at most one job, since it shows one file dialog
/// at a time.
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

/// Identifies `rt` across frames: Android pages keep their runtime boxed in place, so its address
/// is stable for as long as a dialog it shows can be answered.
fn owner_of(rt: &RuntimeCore) -> usize {
    std::ptr::from_ref(rt).addr()
}

fn jobs() -> std::sync::MutexGuard<'static, Vec<Job>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts copying `docs` (each picked document's display name and readable handle) for dialog
/// `id` of `rt` into `cache_root/rune-picked/` on a task thread, then calls `wake` so the next
/// frame's [`answer_finished`] answers the dialog. Answers the dialog with an error at once when
/// no cache directory is known or no task thread can start.
pub(crate) fn start(rt: &mut RuntimeCore, id: u64, docs: Vec<FileHandle>, cache_root: Option<PathBuf>, wake: Waker) {
    let Some(root) = cache_root else {
        rt.answer_file_dialog(id, Err(FileDialogError("Android cache directory is not available".into())));
        return;
    };
    let owner = owner_of(rt);
    {
        let mut jobs = jobs();
        jobs.retain(|job| job.owner != owner);
        jobs.push(Job { owner, id, outcome: None });
    }
    let spawned = rune_core::task::spawn("rune-picked-copy", move || {
        let outcome = copy_all(&root.join(DIR_NAME), id, &docs, SystemTime::now());
        let delivered = {
            let mut jobs = jobs();
            match jobs.iter_mut().find(|job| job.owner == owner && job.id == id) {
                Some(job) => {
                    job.outcome = Some(outcome);
                    true
                }
                None => false,
            }
        };
        if delivered {
            wake();
        }
    });
    if let Err(err) = spawned {
        jobs().retain(|job| !(job.owner == owner && job.id == id));
        rt.answer_file_dialog(id, Err(FileDialogError(format!("couldn't start copying the picked files: {err}"))));
    }
}

/// Answers `rt`'s dialog whose copy has finished, if any. Returns `true` when it queued an answer,
/// so the host schedules the frame that runs the dialog's callback.
pub(crate) fn answer_finished(rt: &mut RuntimeCore) -> bool {
    let owner = owner_of(rt);
    let done = {
        let mut jobs = jobs();
        if jobs.is_empty() {
            return false;
        }
        let pos = jobs.iter().position(|job| job.owner == owner && job.outcome.is_some());
        pos.map(|pos| jobs.swap_remove(pos))
    };
    let Some(Job { id, outcome: Some(outcome), .. }) = done else { return false };
    rt.answer_file_dialog(id, outcome);
    true
}

/// Copies every document into a fresh directory under `base` and answers with their paths, or
/// with the first failure (removing what was copied).
pub(crate) fn copy_all(base: &Path, id: u64, docs: &[FileHandle], now: SystemTime) -> DialogOutcome {
    sweep(base, now);
    let dir = base.join(job_dir_name(id, now));
    let mut paths = Vec::with_capacity(docs.len());
    for (index, doc) in docs.iter().enumerate() {
        match copy_one(&dir.join(index.to_string()), doc) {
            Ok(path) => paths.push(path),
            Err(err) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(FileDialogError(format!("{}: {err}", doc.name())));
            }
        }
    }
    Ok(DialogAnswer::Many(Some(paths)))
}

/// `<pid>-<dialog id>-<nanoseconds>`: unique per pick, and tells [`sweep`] which process made it.
fn job_dir_name(id: u64, now: SystemTime) -> String {
    let nanos = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{}-{id}-{nanos}", std::process::id())
}

/// Deletes copies made by other processes and copies older than [`MAX_AGE`].
pub(crate) fn sweep(base: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let ours = format!("{}-", std::process::id());
    for entry in entries.flatten() {
        let name = entry.file_name();
        let fresh = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age < MAX_AGE);
        if name.to_string_lossy().starts_with(&ours) && fresh {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Streams `doc` into `dir/<safe name>`, adding an extension sniffed from the content when the
/// name has none (so apps that pick by extension still see an image as an image).
fn copy_one(dir: &Path, doc: &FileHandle) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = safe_name(doc.name());
    let mut reader = doc.reader()?;
    let mut buf = vec![0u8; COPY_BUFFER];
    let first = read_full(&mut reader, &mut buf[..16])?;
    let name = match (Path::new(&name).extension(), sniff_extension(&buf[..first])) {
        (None, Some(ext)) => format!("{name}.{ext}"),
        _ => name,
    };
    let path = dir.join(name);
    let mut out = std::fs::File::create(&path)?;
    out.write_all(&buf[..first])?;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        out.write_all(&buf[..n])?;
    }
    out.flush()?;
    Ok(path)
}

fn read_full(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// A display name usable as one path component: separators and control characters become `_`,
/// empty and dot-only names become `document`, and long names are cut to [`MAX_NAME_BYTES`]
/// keeping their extension.
pub(crate) fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.chars().all(|c| c == '.') {
        return "document".into();
    }
    if trimmed.len() <= MAX_NAME_BYTES {
        return trimmed.to_owned();
    }
    let (stem, ext) = match trimmed.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 16 => (stem, Some(ext)),
        _ => (trimmed, None),
    };
    let budget = MAX_NAME_BYTES - ext.map_or(0, |e| e.len() + 1);
    let mut cut = budget.min(stem.len());
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    match ext {
        Some(ext) => format!("{}.{ext}", &stem[..cut]),
        None => stem[..cut].to_owned(),
    }
}

/// The extension for content whose first bytes identify a common image or PDF.
pub(crate) fn sniff_extension(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("gif")
    } else if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Some("webp")
    } else if head.starts_with(b"%PDF-") {
        Some("pdf")
    } else {
        None
    }
}
