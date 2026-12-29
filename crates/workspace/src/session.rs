//! One open vault: its vault model, index, git service and documents (REQ-WIN-1, REQ-WIN-2).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use regolith_markdown_editor_core::{
    Applied, Change, Editor, EditorMode, OpenError, Origin, Selection, Transaction, new_editor,
    open_editor,
};
use regolith_markdown_extract::{Extractor, JobOutcome, Priority};
use regolith_markdown_index::{
    Change as IndexChange, Index, IndexError, IndexOptions, IndexSource, SourceFile, open_index,
};
use regolith_markdown_media::{BatchItem, BatchOp, plan_batch, run_batch};
use regolith_markdown_vault_core::{
    CivilDate, CivilDateTime, DailySettings, DayDirection, FileEntry, Fingerprint, NoteFile,
    RecoveryEntry, RenamePlan, RenameReport, Resolution, SaveOutcome, Staged, Stager,
    TemplateContext, Vault, VaultError, VaultEvent, VaultPath, daily_note_path, expand_template,
    merge_template_frontmatter, monthly_note_path, neighbour_daily_note, open_vault,
    path_is_ignored, weekly_note_path,
};
use regolith_markdown_vcs::{CommitId, SnapshotRequest, SnapshotTrigger, Vcs, VcsError, detect};

use crate::contract::*;
use crate::merge::merge;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// One finished extraction job, as the worker recorded it: `Done` carries the vault path
/// (its text is in the queue, ready for the next reconcile to pick up); `Failed` carries
/// the path and the failure as text, for the session's `OperationFailed` drain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtractFinished {
    Done(String),
    Failed(String, String),
    /// Nothing was extracted (OCR off, missing backend). A reconcile still runs so any text
    /// indexed for an earlier version of the file is cleared (D358).
    Skipped(String),
}

/// The per-path (size, mtime) fingerprints `extracted_text` has enqueued, shared
/// between the `FsSource` and the session that invalidates entries on watcher
/// changes (D352).
type ExtractFingerprints = Arc<Mutex<BTreeMap<String, (u64, i128)>>>;

/// What the index reads: the folder itself, with the vault's ignore rules.
pub struct FsSource {
    pub root: PathBuf,
    pub globs: Vec<String>,
    /// The extraction queue for PDFs and images (Media-8), driven by the worker thread
    /// `new` spawns: `extracted_text` only enqueues (plus the cache-first `text` read)
    /// and asks with `try_lock`, so while the worker is running a job an ask returns
    /// `Ok(None)` without recording a fingerprint instead of freezing indexing behind
    /// OCR or a first-pass PDF sweep (D352). `None` extracts nothing. Behind a mutex
    /// because `IndexSource` methods take `&self` while the queue takes `&mut self`.
    pub extractor: Option<Arc<Mutex<Box<dyn Extractor>>>>,
    /// Jobs the worker has finished since the last drain, in completion order. The
    /// session's pump paths (and the CLI's settle loop) drain this: a `Done` means
    /// "reconcile so the index picks the text up", a `Failed` becomes one
    /// `OperationFailed` event.
    pub finished: Arc<Mutex<Vec<ExtractFinished>>>,
    /// The (size, mtime) fingerprint `extracted_text` last enqueued per path. The index
    /// asks on every reconcile stale-check, so without this guard a finished job would
    /// re-enqueue itself into a forever loop of reconciles; with it, a path is queued
    /// once per file version — and a failed job is retried only when the watcher
    /// reports the file changed (the session invalidates this entry then, so a
    /// same-size edit with a preserved mtime is re-read too). Shared with the session
    /// so `pump_paths` can invalidate entries for changed and removed paths.
    enqueued: ExtractFingerprints,
    /// Set under the extractor lock whenever `extracted_text` enqueues, and cleared by the
    /// worker only under the same lock once the queue is empty. An idle worker sleeps
    /// without touching the lock, so `try_lock` in `extracted_text` only contends with a
    /// job actually running (D352) and never with an empty-queue poll.
    worker_wake: Arc<AtomicBool>,
    worker_stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl FsSource {
    /// A source over `root`, with the worker thread driving `extractor` when one is
    /// given. The thread polls at 50 ms when the queue is empty (the `Extractor`
    /// contract has no wakeup API, and `std::thread::spawn` offers no OS-priority
    /// knob here) and is signalled to stop when the source is dropped; the handle is
    /// detached rather than joined, so teardown never waits behind an in-flight job.
    pub fn new(
        root: PathBuf,
        globs: Vec<String>,
        extractor: Option<Box<dyn Extractor>>,
    ) -> FsSource {
        let finished = Arc::new(Mutex::new(Vec::new()));
        let worker_wake = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::new(AtomicBool::new(false));
        let (extractor, worker) = match extractor {
            Some(extractor) => {
                let extractor = Arc::new(Mutex::new(extractor));
                let worker = spawn_extract_worker(
                    extractor.clone(),
                    finished.clone(),
                    worker_wake.clone(),
                    worker_stop.clone(),
                );
                (Some(extractor), Some(worker))
            }
            None => (None, None),
        };
        FsSource {
            root,
            globs,
            extractor,
            finished,
            enqueued: Arc::new(Mutex::new(BTreeMap::new())),
            worker_wake,
            worker_stop,
            worker,
        }
    }
}

impl Drop for FsSource {
    fn drop(&mut self) {
        self.worker_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // Deliberately detach the worker (its `JoinHandle` drops with this struct)
        // instead of joining: a hung or very long PDFium/ocrs call must not hang
        // vault close or process exit — the same failure class D349 removed from
        // primary teardown. The worker owns `Arc`s for the extractor, the finished
        // list and the stop flag, and checks the flag between jobs, so finishing the
        // current cache write detached is harmless.
        let _detached = self.worker.take();
    }
}

/// The extraction worker (D352): lock, run one job, record its outcome, repeat; sleep
/// when the queue is empty. `run_next` already catch-unwinds panicking backends into
/// `Failed` outcomes, so a bad file never takes this thread down silently — the failure
/// is recorded for the drain instead.
fn spawn_extract_worker(
    extractor: Arc<Mutex<Box<dyn Extractor>>>,
    finished: Arc<Mutex<Vec<ExtractFinished>>>,
    wake: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if !wake.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            let event = {
                let mut extractor = extractor.lock().unwrap_or_else(|p| p.into_inner());
                let event = extractor.run_next();
                // Clear the wake flag only under the extractor lock and only when no job
                // remains queued. An enqueue also holds this lock and sets the flag before
                // releasing it, so it either happened before this check (and the queue
                // shows it) or after the lock is released (and sets the flag again).
                if extractor.progress().queued == 0 {
                    wake.store(false, Ordering::Release);
                }
                event
            };
            match event {
                Some(event) => {
                    let record = match &event.outcome {
                        JobOutcome::Done(_) => {
                            Some(ExtractFinished::Done(event.path.as_str().to_string()))
                        }
                        JobOutcome::Failed(error) => Some(ExtractFinished::Failed(
                            event.path.as_str().to_string(),
                            format!("{error:?}"),
                        )),
                        JobOutcome::Skipped(_) => {
                            Some(ExtractFinished::Skipped(event.path.as_str().to_string()))
                        }
                        JobOutcome::Cancelled => None,
                    };
                    if let Some(record) = record {
                        finished
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .push(record);
                    }
                }
                None => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
    })
}

/// Birth time of a file in nanoseconds since the Unix epoch where the platform reports it.
/// File systems without birth time and older kernels yield `None`, and readers fall back to the
/// modification time for `file.ctime` (documented decision, base ticket §10.16).
fn file_created_ns(meta: &std::fs::Metadata) -> Option<i128> {
    meta.created().ok().and_then(|t| {
        t.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_nanos() as i128)
    })
}

impl FsSource {
    /// Config globs plus the current `.regolithignore`, read on every call so an edit applies to
    /// the next walk or stat without reopening the vault (D252, D358).
    fn effective_globs(&self) -> Vec<String> {
        let mut globs = self.globs.clone();
        globs.extend(regolith_markdown_vault_core::ignore_file_globs(&self.root));
        globs
    }
}

impl IndexSource for FsSource {
    fn files(&self) -> Result<Vec<SourceFile>, IndexError> {
        let globs = self.effective_globs();
        let mut out = Vec::new();
        let mut stack: Vec<String> = vec![String::new()];
        while let Some(dir) = stack.pop() {
            let abs = if dir.is_empty() {
                self.root.clone()
            } else {
                self.root.join(&dir)
            };
            let entries = match std::fs::read_dir(&abs) {
                Ok(e) => e,
                Err(e) if dir.is_empty() => return Err(IndexError::Source(e.to_string())),
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                // A name that is not text has no vault path, so nothing could open it.
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let rel = if dir.is_empty() {
                    name
                } else {
                    format!("{dir}/{name}")
                };
                if path_is_ignored(&rel, &globs) {
                    continue;
                }
                let Ok(link_meta) = std::fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if link_meta.is_dir() {
                    stack.push(rel);
                } else {
                    // A symlink to a file is listed and never walked through, like the vault's own
                    // walk: following a linked folder would index files outside the vault. A
                    // dangling link, or a link to a folder, is skipped outright (its metadata
                    // fails or is not a file) rather than listed as a file the index cannot read.
                    let Ok(meta) = std::fs::metadata(entry.path()) else {
                        continue;
                    };
                    if !meta.is_file() {
                        continue;
                    }
                    let mtime_ns = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos() as i128);
                    out.push(SourceFile {
                        path: rel,
                        size: meta.len(),
                        mtime_ns,
                        created_ns: file_created_ns(&meta),
                    });
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<Option<SourceFile>, IndexError> {
        if path_is_ignored(path, &self.effective_globs()) {
            return Ok(None);
        }
        let abs = self.root.join(path);
        let Ok(meta) = std::fs::metadata(&abs) else {
            return Ok(None);
        };
        if !meta.is_file() {
            return Ok(None);
        }
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i128);
        Ok(Some(SourceFile {
            path: path.to_string(),
            size: meta.len(),
            mtime_ns,
            created_ns: file_created_ns(&meta),
        }))
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, IndexError> {
        std::fs::read(self.root.join(path)).map_err(|e| IndexError::Source(e.to_string()))
    }

    /// Extracted text for the index, from the queue: enqueue this file at background
    /// priority and return whatever text the queue has already produced for it —
    /// cache-first, never a wait (Media-8, D352). The worker thread runs the job; when
    /// it finishes, the session's pump drains `finished` and reconciles, and this
    /// method then returns the text, so the index's stale check reindexes the file.
    /// Until then `Ok(None)` — the accepted first-search-miss window, same shape as a
    /// thumbnail placeholder. Never `Err`: the index propagates errors out of
    /// `reconcile`, and one bad attachment must not brick vault open (REQ-OCR-4);
    /// failures surface through the drain as `OperationFailed` events instead.
    fn extracted_text(&self, path: &str) -> Result<Option<String>, IndexError> {
        let Some(extractor) = &self.extractor else {
            return Ok(None);
        };
        let Some(kind) = crate::extract_wire::source_kind(path) else {
            return Ok(None);
        };
        let Ok(vault_path) = VaultPath::new(path) else {
            return Ok(None);
        };
        // The file's current fingerprint, so a path is enqueued once per version (see
        // the `enqueued` field): unchanged + already produced → serve the text with no
        // new job; unchanged + pending or failed → nothing new to do; changed → queue
        // the new version and serve nothing until it lands (the old text is stale).
        let Ok(meta) = std::fs::metadata(self.root.join(path)) else {
            return Ok(None);
        };
        let fingerprint = (
            meta.len(),
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos() as i128),
        );
        // Try-lock: the worker holds this mutex across `run_next`, so a blocking lock
        // here would freeze the reconcile behind the whole job. On contention answer
        // `Ok(None)` WITHOUT recording the fingerprint — the next reconcile (the pump
        // drain after the job finishes) retries the enqueue. A poisoned lock means a
        // job panicked outside the queue's own catch; recover the queue rather than
        // disabling extraction for the rest of the session.
        let mut extractor = match extractor.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        };
        let already = self
            .enqueued
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(path)
            .copied();
        if already == Some(fingerprint) {
            return Ok(extractor.text(&vault_path));
        }
        self.enqueued
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(path.to_string(), fingerprint);
        extractor.enqueue(&vault_path, kind, Priority::Background);
        self.worker_wake.store(true, Ordering::Release);
        // A changed file's old text must not be served as current; an unchanged file
        // reaching here has no text yet (the branch above returned it).
        Ok(None)
    }
}

struct DocEntry {
    path: VaultPath,
    editor: Box<dyn Editor>,
    fingerprint: Option<Fingerprint>,
    base_text: String,
    unsaved_new: bool,
    conflict: Option<ConflictView>,
}

impl DocEntry {
    /// The file state a recovery snapshot of this document starts from.
    fn recovery_base(&self) -> Option<Fingerprint> {
        self.fingerprint.filter(|_| !self.unsaved_new)
    }
}

struct ViewEntry {
    doc: DocumentId,
    window: WindowId,
    selections: Vec<Selection>,
    scroll: f32,
}

/// Why a version attempt made nothing: the distinct causes `make_version` used to collapse into
/// `Ok(None)`. Idle and save-synced versions keep the quiet `Ok(None)`-plus-notice treatment;
/// a user-requested pin and the first version at enable-time use the cause instead (D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VersionSkipped {
    /// No git service to write to (history off, refused, or no repository).
    NoService,
    /// Work staged outside the application (notice already emitted).
    StagedIndex,
    /// HEAD detached with commits (notice already emitted).
    DetachedHead,
    /// A git merge has unresolved conflicts (notice already emitted).
    MergeConflicts,
    /// Nothing new to commit: the ordinary quiet case, with no notice.
    NothingNew,
}

enum VersionAttempt {
    Made(CommitId),
    Skipped(VersionSkipped),
}

pub(crate) struct SessionImpl {
    // Kept for diagnostics and for events that will name their session; nothing reads it yet.
    #[allow(dead_code)]
    pub(crate) id: SessionId,
    root: PathBuf,
    options: SessionOptions,
    vault: Box<dyn Vault>,
    index: Box<dyn Index>,
    vcs: Option<Box<dyn Vcs>>,
    /// The policy refusal that disabled the service, retained after its event is consumed (D186).
    vcs_disabled_reason: Option<VcsError>,
    clock: Arc<dyn Clock>,
    pub(crate) windows: Vec<WindowId>,
    docs: BTreeMap<DocumentId, DocEntry>,
    views: BTreeMap<ViewId, ViewEntry>,
    events: Vec<(EventSeq, SessionEvent)>,
    /// Per-window consumed-through positions (Vault D8): events at or below the slowest
    /// live window's position may be dropped. A window with no recorded position blocks
    /// pruning entirely.
    event_cursors: BTreeMap<WindowId, EventSeq>,
    next_seq: u64,
    focused: BTreeSet<WindowId>,
    pub(crate) focus_order: Vec<WindowId>,
    blur_since: Option<u64>,
    blur_fired: bool,
    changes_pending: bool,
    /// Paths the watcher or an edit reported since the last save commit (D268, REQ-GIT-3).
    pending_paths: BTreeSet<VaultPath>,
    /// Milliseconds of the last automatic save, for the throttle (D268).
    save_at: Option<u64>,
    /// The clock reading of the last save that took a version, for the sync throttle.
    sync_at: Option<CivilDateTime>,
    /// Counts edits, so the version timer can tell a new edit from a repeat visit.
    change_serial: u64,
    /// The `change_serial` the version timer last saw.
    version_acked: u64,
    /// Milliseconds of the last edit seen by the version timer; reset by every edit (D268).
    version_since: Option<u64>,
    /// The Git options this session was opened with, kept for `enable_history` (D268).
    vcs_options: regolith_markdown_vcs::VcsOptions,
    /// Whether this vault has been asked about version history (`.regolith/history.toml`).
    history_asked: bool,
    /// Whether the user said **Not now** for this vault.
    history_declined: bool,
    /// The vault has a git repository of its own that Regolith may use and does not, for want of a yes.
    repository_waits: bool,
    /// The extract worker's finished list (D352), shared with the `FsSource` inside the
    /// index: the pump paths drain it — a `Done` triggers one reconcile, a `Failed`
    /// becomes one `OperationFailed` event. Empty forever when the vault has no extractor.
    extract_finished: Option<Arc<Mutex<Vec<ExtractFinished>>>>,
    /// The same per-path fingerprint guard the `FsSource` enqueues through (D352), so
    /// `pump_paths` can invalidate a changed or removed non-note path and force its
    /// next index ask to re-read and re-enqueue — a same-size edit with a preserved
    /// mtime included.
    extract_enqueued: Option<ExtractFingerprints>,
    /// Recovery snapshots that were already there when the vault opened: the text of a run that
    /// ended before it saved (REQ-VLT-6). They stay until the user restores or discards them.
    left_behind: BTreeSet<u64>,
    /// The notes this session has a snapshot of, so a note that is no longer dirty loses its own.
    snapped: BTreeSet<VaultPath>,
}

fn io_err(e: std::io::Error) -> WorkspaceError {
    WorkspaceError::Io(e.to_string())
}

fn stem(path: &VaultPath) -> String {
    let name = path.file_name();
    let bytes = name.as_bytes();
    if bytes.len() >= 3 && bytes[bytes.len() - 3..].eq_ignore_ascii_case(b".md") {
        name[..name.len() - 3].to_string()
    } else {
        name.to_string()
    }
}

/// Milliseconds since 1970-01-01 00:00 for a civil time. Only a difference between two readings of
/// the same clock is ever used, so the local zone cancels out. A civil date before 1970 gives a
/// negative value.
fn civil_millis(time: CivilDateTime) -> i64 {
    let y = i64::from(time.date.year) - i64::from(time.date.month <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let m = i64::from(time.date.month);
    let d = i64::from(time.date.day);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = ((days * 24 + i64::from(time.hour)) * 60 + i64::from(time.minute)) * 60
        + i64::from(time.second);
    seconds * 1_000
}

fn map_offset(deltas: &[regolith_markdown_editor_core::EditDelta], offset: usize) -> usize {
    let mut shift: isize = 0;
    for d in deltas {
        if d.range.end <= offset {
            shift += d.new_len as isize - (d.range.end - d.range.start) as isize;
        } else if d.range.start < offset {
            return (d.range.start as isize + shift) as usize + d.new_len;
        } else {
            break;
        }
    }
    (offset as isize + shift) as usize
}

fn replace_all_minimal(old: &str, new: &str) -> (std::ops::Range<usize>, String) {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while prefix > 0 && !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max)
        .take_while(|(a, b)| a == b)
        .count();
    while suffix > 0
        && !(old.is_char_boundary(old.len() - suffix) && new.is_char_boundary(new.len() - suffix))
    {
        suffix -= 1;
    }
    (
        prefix..old.len() - suffix,
        new[prefix..new.len() - suffix].to_string(),
    )
}

/// The end of a note's frontmatter block, if it has one (just after the closing line).
fn frontmatter_end(text: &str) -> Option<usize> {
    if !text.starts_with("---\n") && !text.starts_with("---\r\n") {
        return None;
    }
    let mut offset = text.find('\n')? + 1;
    for line in text[offset..].split_inclusive('\n') {
        offset += line.len();
        if line.trim_end() == "---" {
            return Some(offset);
        }
    }
    None
}

/// What the application keeps in a vault for itself, which must never enter the version history.
/// Trashed notes are in it: a deleted note was committed again as its copy in the trash (D15).
const PRIVATE_FILES: [&str; 5] = [
    "**/.regolith/cache/",
    "**/.regolith/recovery/",
    "**/.regolith/trash/",
    "**/.regolith/state.toml",
    "**/.regolith/history.toml",
];

impl SessionImpl {
    /// Take over the history settings of a launch that joins this session. A launch is not an answer to the question
    /// about a repository that was there before: until there is one, the vault keeps asking (owner, D360).
    pub(crate) fn join_history_options(
        &mut self,
        history: HistoryOptions,
    ) -> Result<(), WorkspaceError> {
        let unanswered = !self.history_asked || self.history_declined;
        if self.vcs.is_none()
            && self.vcs_disabled_reason.is_none()
            && unanswered
            && self.root.join(".git").exists()
        {
            self.repository_waits = true;
            self.options.history = history;
            return Ok(());
        }
        self.set_history_options(history)
    }
}

/// A name for the vault at `root` in the cache folder.
fn vault_key(root: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Where the texts read out of the PDFs and pictures of the vault at `root` are kept.
pub fn extract_cache_dir(cache_dir: &Path, root: &Path) -> PathBuf {
    vault_cache_dir(cache_dir, root).join("extract")
}

/// The folder in the application's cache folder for what can be made again from the files of the
/// vault at `root`.
pub fn vault_cache_dir(cache_dir: &Path, root: &Path) -> PathBuf {
    cache_dir.join("vault-caches").join(vault_key(root))
}

impl SessionImpl {
    pub(crate) fn open(
        id: SessionId,
        root: PathBuf,
        options: SessionOptions,
        clock: Arc<dyn Clock>,
        cache_dir: &Path,
        vcs_options: &regolith_markdown_vcs::VcsOptions,
    ) -> Result<SessionImpl, WorkspaceError> {
        let vault = open_vault(&root, &options.vault).map_err(WorkspaceError::Vault)?;
        let key = vault_key(&root);
        // The extract queue reads PDFs and images for the index (Media-8). Its cache is in the application's
        // cache folder, not in the vault (owner, D360; install layout owner, 2026-12-24): a vault from
        // somebody else could bring a cache with false text.
        let extractor = crate::extract_wire::build_extractor(
            &root,
            &extract_cache_dir(cache_dir, &root),
            &options.extract,
        );
        let source = FsSource::new(root.clone(), options.vault.ignore_globs.clone(), extractor);
        let extract_finished = Some(source.finished.clone());
        let extract_enqueued = Some(source.enqueued.clone());
        let mut index = open_index(
            Box::new(source),
            &IndexOptions {
                cache_dir: Some(cache_dir.join("index").join(key)),
            },
        )
        .map_err(|e| WorkspaceError::Io(format!("{e:?}")))?;
        let index_open_notice = index.take_open_notice();
        index
            .reconcile()
            .map_err(|e| WorkspaceError::Io(format!("{e:?}")))?;
        // D268 §7: "Don't use git" means no repository is adopted, even one already at the root.
        // Owner, 2026-12-22 (D360): one that was there before is used only after the person has said so, once.
        let (history_asked, history_declined) = read_history_flags(&root);
        let (vcs, detection_error) =
            if options.history.enabled && options.history.repository == RepositoryChoice::Create {
                match detect(&root, vcs_options) {
                    Ok(vcs) => (vcs, None),
                    // A missing binary or an unreadable repository must not make the vault uneditable,
                    // but it must be reported rather than looking like a vault without history (D186).
                    Err(error) => (None, Some(error)),
                }
            } else {
                (None, None)
            };
        let repository_waits = vcs.is_some() && (!history_asked || history_declined);
        let vcs = vcs.filter(|_| !repository_waits);
        let mut session = SessionImpl {
            id,
            root,
            options,
            vault,
            index,
            vcs,
            vcs_disabled_reason: None,
            clock,
            windows: Vec::new(),
            docs: BTreeMap::new(),
            views: BTreeMap::new(),
            events: Vec::new(),
            event_cursors: BTreeMap::new(),
            next_seq: 1,
            focused: BTreeSet::new(),
            focus_order: Vec::new(),
            blur_since: None,
            blur_fired: false,
            changes_pending: false,
            pending_paths: BTreeSet::new(),
            save_at: Some(0),
            sync_at: None,
            change_serial: 0,
            version_acked: 0,
            version_since: None,
            vcs_options: vcs_options.clone(),
            history_asked,
            history_declined,
            repository_waits,
            extract_finished,
            extract_enqueued,
            left_behind: BTreeSet::new(),
            snapped: BTreeSet::new(),
        };
        match session.vault.recovery().pending() {
            Ok(entries) => session.left_behind = entries.iter().map(|e| e.id).collect(),
            Err(error) => session.note_failure("recovery list", &error),
        }
        if let Some(error) = detection_error {
            let _ = session.vcs_error(error);
        }
        if let Some(notice) = index_open_notice {
            session.emit(SessionEvent::OperationFailed {
                operation: "index cache",
                message: notice,
            });
        }
        Ok(session)
    }

    /// Drain the extract worker's finished list (D352): a `Done` means its text is in
    /// the queue and the index's stale check will now see it differ — one reconcile
    /// indexes it. A `Failed` becomes one `OperationFailed` event per job (the failure
    /// visibility the synchronous path discarded), unless the file is gone by now —
    /// a stale failure for a removed file is not worth reporting. Called from both
    /// `pump` and the top of `pump_paths`: the app's 50 ms tick calls `pump_paths`
    /// (with an empty batch on a quiet tick), while `pump` itself runs only on the
    /// 30 s safety poll, so draining here too keeps pickup at tick latency rather
    /// than poll latency. Draining twice in one `pump` is harmless — the second
    /// drain is empty.
    fn pump_extract(&mut self) {
        let Some(finished) = &self.extract_finished else {
            return;
        };
        let drained: Vec<ExtractFinished> =
            std::mem::take(&mut *finished.lock().unwrap_or_else(|p| p.into_inner()));
        let mut extracted = false;
        for record in drained {
            extracted = true;
            match record {
                ExtractFinished::Done(_) | ExtractFinished::Skipped(_) => {}
                ExtractFinished::Failed(path, message) => {
                    if std::fs::metadata(self.root.join(&path)).is_ok() {
                        self.emit(SessionEvent::OperationFailed {
                            operation: "extract",
                            message: format!("{path}: {message}"),
                        });
                    }
                }
            }
        }
        if extracted && let Err(error) = self.index.reconcile() {
            self.note_failure("index reconcile", &error);
        }
    }

    fn emit(&mut self, event: SessionEvent) {
        self.events.push((EventSeq(self.next_seq), event));
        self.next_seq += 1;
    }

    /// Drop events every live window has passed (Vault D8). The floor is the slowest live
    /// window's recorded position; a live window with no recorded position, or no live
    /// windows at all, retains everything — pruning never drops an unconsumed event.
    /// Called from `advance_event_cursor` only, so sessions whose consumers never advance
    /// cursors keep the previous append-only behaviour byte for byte.
    fn prune_events(&mut self) {
        let mut floor: Option<EventSeq> = None;
        for window in &self.windows {
            let Some(cursor) = self.event_cursors.get(window).copied() else {
                return;
            };
            floor = Some(match floor {
                None => cursor,
                Some(floor) => floor.min(cursor),
            });
        }
        let Some(floor) = floor else {
            return;
        };
        let drop_to = self.events.partition_point(|(seq, _)| *seq <= floor);
        if drop_to > 0 {
            self.events.drain(..drop_to);
        }
    }

    /// Record a swallowed background failure (F7): the step named by `operation` failed, the
    /// caller carries on exactly as it did when the error was dropped, and the failure stays
    /// visible as an [`SessionEvent::OperationFailed`] instead of vanishing. One event per
    /// failure, distinguished by `operation`.
    fn note_failure(&mut self, operation: &'static str, error: &impl std::fmt::Debug) {
        self.emit(SessionEvent::OperationFailed {
            operation,
            message: format!("{error:?}"),
        });
    }

    /// One path for every VCS failure: an offline-policy refusal disables the unsafe service and is
    /// published once, while the caller still receives the typed error. Note editing does not depend on
    /// the Git service and continues (REQ-OFF-1 / D185, D186).
    fn vcs_error(&mut self, error: VcsError) -> WorkspaceError {
        if let VcsError::OfflinePolicyRefusal(_) = &error {
            // Retain the reason: after the one event is consumed, later operations must not claim
            // the vault simply has no Git service (REQ-OFF-1 / D186).
            if self.vcs_disabled_reason.is_none() {
                self.emit(SessionEvent::VcsRefused(error.clone()));
            }
            self.vcs_disabled_reason = Some(error.clone());
            self.vcs = None;
        } else {
            // Ordinary failures stay visible without disabling Git or blocking local work.
            self.emit(SessionEvent::VcsFailed(error.clone()));
        }
        WorkspaceError::Vcs(error)
    }

    fn snapshot_before_bulk(&mut self, operation: &str) -> Result<(), WorkspaceError> {
        let Some(vcs) = self.vcs.as_mut() else {
            return Ok(());
        };
        let result = vcs.snapshot(&SnapshotRequest {
            trigger: SnapshotTrigger::BeforeBulk(operation.to_string()),
            changed_paths: None,
            time: None,
        });
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    pub(crate) fn add_window(&mut self, window: WindowId) {
        self.windows.push(window);
        self.focus_order.insert(0, window);
        // Seed at the latest emitted sequence (Vault D8): a window opening or adopting
        // the session does not replay history, matching the app's cursor seeding.
        let latest = EventSeq(self.next_seq.saturating_sub(1));
        self.event_cursors.insert(window, latest);
    }

    pub(crate) fn most_recent_window(&self) -> Option<WindowId> {
        self.focus_order
            .iter()
            .find(|w| self.windows.contains(w))
            .copied()
    }

    pub(crate) fn dirty_paths_losing_last_view(&self, window: WindowId) -> Vec<VaultPath> {
        let mut v: Vec<VaultPath> = self
            .docs_losing_last_view(window)
            .into_iter()
            .filter_map(|d| self.docs.get(&d).map(|e| e.path.clone()))
            .collect();
        v.sort();
        v
    }

    pub(crate) fn docs_losing_last_view(&self, window: WindowId) -> Vec<DocumentId> {
        self.docs
            .iter()
            .filter(|(id, d)| {
                d.editor.is_dirty() && {
                    let views: Vec<&ViewEntry> =
                        self.views.values().filter(|v| v.doc == **id).collect();
                    !views.is_empty() && views.iter().all(|v| v.window == window)
                }
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub(crate) fn save_for_close(&mut self, doc: DocumentId) -> Result<(), WorkspaceError> {
        match self.save_doc(doc)? {
            SaveResult::Conflict => Err(WorkspaceError::Unknown(
                "a document has a conflict that must be resolved first".to_string(),
            )),
            _ => Ok(()),
        }
    }

    pub(crate) fn discard_doc_recovery(&mut self, doc: DocumentId) {
        if let Some(path) = self.docs.get(&doc).map(|d| d.path.clone()) {
            self.discard_recovery_of(&path);
        }
    }

    /// Drop this session's snapshots of notes that have nothing unsaved any more: an edit that was
    /// undone, or a note closed without saving (D360). They must not come back at the next start.
    fn sweep_recovery(&mut self) {
        let settled: Vec<VaultPath> = self
            .snapped
            .iter()
            .filter(|p| {
                !self
                    .docs
                    .values()
                    .any(|d| &d.path == *p && d.editor.is_dirty())
            })
            .cloned()
            .collect();
        for path in settled {
            self.discard_recovery_of(&path);
        }
    }

    fn discard_recovery_of(&mut self, path: &VaultPath) {
        self.snapped.remove(path);
        if let Ok(entries) = self.vault.recovery().pending() {
            // A snapshot an earlier run left is the user's to decide about (D360): only the ones
            // this session wrote go with a save.
            let mine: Vec<_> = entries
                .into_iter()
                .filter(|e| &e.path == path && !self.left_behind.contains(&e.id))
                .map(|e| e.id)
                .collect();
            for id in mine {
                if let Err(error) = self.vault.recovery().discard(id) {
                    self.note_failure("recovery discard", &error);
                }
            }
        }
    }

    /// Remove every view in `window`, releasing documents that lose their last view.
    pub(crate) fn remove_window(&mut self, window: WindowId) {
        let views: Vec<ViewId> = self
            .views
            .iter()
            .filter(|(_, v)| v.window == window)
            .map(|(id, _)| *id)
            .collect();
        for v in views {
            self.drop_view(v);
        }
        self.windows.retain(|w| *w != window);
        self.event_cursors.remove(&window);
        self.focused.remove(&window);
        self.focus_order.retain(|w| *w != window);
        self.sweep_recovery();
        if self.focused.is_empty() && self.blur_since.is_none() {
            // Nothing to fire: closing a window is not a blur of the vault.
        }
    }

    fn drop_view(&mut self, view: ViewId) -> bool {
        let Some(entry) = self.views.remove(&view) else {
            return false;
        };
        let still_used = self.views.values().any(|v| v.doc == entry.doc);
        if !still_used {
            self.docs.remove(&entry.doc);
            self.emit(SessionEvent::DocumentReleased(entry.doc));
            return true;
        }
        false
    }

    pub(crate) fn release(&mut self) -> Option<WorkspaceError> {
        let mut error = None;
        // The last window closing always leaves a save, and with versions on a version too (D268,
        // §5.3). Both run here rather than on the tick so a short session still records its state.
        if self.vcs.is_some() && self.options.history.saves {
            let taken = self.vcs.as_mut().map(|v| {
                v.snapshot(&SnapshotRequest {
                    trigger: SnapshotTrigger::LastWindowClosed,
                    changed_paths: None,
                    time: None,
                })
            });
            if let Some(Err(e)) = taken {
                error = Some(self.vcs_error(e));
            }
            self.changes_pending = false;
            self.pending_paths.clear();
        }
        if self.vcs.is_some()
            && self.options.history.versions
            && let Err(e) = self.make_version(VersionTrigger::Close, None)
        {
            error.get_or_insert(e);
        }
        error
    }

    pub(crate) fn move_view(
        &mut self,
        view: ViewId,
        window: WindowId,
    ) -> Result<ViewId, WorkspaceError> {
        let old = self
            .views
            .remove(&view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let new = ViewId(next_id());
        self.views.insert(
            new,
            ViewEntry {
                doc: old.doc,
                window,
                selections: old.selections,
                scroll: old.scroll,
            },
        );
        Ok(new)
    }

    pub(crate) fn has_view(&self, view: ViewId) -> bool {
        self.views.contains_key(&view)
    }

    fn after_apply(&mut self, doc: DocumentId, acting: Option<ViewId>, applied: &Applied) {
        let ids: Vec<ViewId> = self
            .views
            .iter()
            .filter(|(_, v)| v.doc == doc)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(v) = self.views.get_mut(&id) {
                if Some(id) == acting && !applied.selection.is_empty() {
                    v.selections = applied.selection.clone();
                } else {
                    v.selections = v
                        .selections
                        .iter()
                        .map(|s| Selection {
                            anchor: map_offset(&applied.deltas, s.anchor),
                            head: map_offset(&applied.deltas, s.head),
                        })
                        .collect();
                }
            }
        }
        let version = self.docs.get(&doc).map(|d| d.editor.version());
        if let Some(version) = version {
            self.emit(SessionEvent::DocumentChanged { doc, version });
        }
        // Only a vault with history takes these; without it nothing would ever empty the set.
        if self.vcs.is_some()
            && let Some(path) = self.docs.get(&doc).map(|d| d.path.clone())
        {
            self.pending_paths.insert(path);
        }
        self.changes_pending = true;
        // D268: every edit restarts the version timer. The timer reads the serial, so a run of
        // edits keeps moving it forward even when the UI tick is late.
        self.change_serial = self.change_serial.wrapping_add(1);
    }

    fn load_doc(&mut self, path: &VaultPath) -> Result<DocumentId, WorkspaceError> {
        if let Some((id, _)) = self.docs.iter().find(|(_, d)| &d.path == path) {
            return Ok(*id);
        }
        let note = self.vault.read(path).map_err(WorkspaceError::Vault)?;
        let editor = open_editor(&note.bytes).map_err(WorkspaceError::Open)?;
        let id = DocumentId(next_id());
        let base_text = editor.text();
        self.docs.insert(
            id,
            DocEntry {
                path: path.clone(),
                editor,
                fingerprint: Some(note.fingerprint),
                base_text,
                unsaved_new: false,
                conflict: None,
            },
        );
        Ok(id)
    }

    fn info(&self, id: DocumentId) -> Option<DocumentInfo> {
        let d = self.docs.get(&id)?;
        Some(DocumentInfo {
            id,
            path: d.path.clone(),
            version: d.editor.version(),
            dirty: d.editor.is_dirty(),
            unsaved_new: d.unsaved_new,
            in_conflict: d.conflict.is_some(),
            disk: d.fingerprint,
            views: self.views.values().filter(|v| v.doc == id).count(),
        })
    }

    fn attach(&mut self, window: WindowId, doc: DocumentId) -> Result<ViewId, WorkspaceError> {
        if !self.windows.contains(&window) {
            return Err(WorkspaceError::Unknown(
                "the window does not show this vault".to_string(),
            ));
        }
        if !self.docs.contains_key(&doc) {
            return Err(WorkspaceError::Unknown("no such document".to_string()));
        }
        let id = ViewId(next_id());
        self.views.insert(
            id,
            ViewEntry {
                doc,
                window,
                selections: vec![Selection::caret(0)],
                scroll: 0.0,
            },
        );
        Ok(id)
    }

    fn finish_save(&mut self, doc: DocumentId, fp: Fingerprint) {
        let mut path = None;
        if let Some(d) = self.docs.get_mut(&doc) {
            d.editor.mark_saved();
            d.fingerprint = Some(fp);
            d.base_text = d.editor.text();
            d.unsaved_new = false;
            d.conflict = None;
            path = Some(d.path.clone());
        }
        if let Some(p) = path {
            if let Err(error) = self
                .index
                .update(&[IndexChange::Upsert(p.as_str().to_string())])
            {
                self.note_failure("index update", &error);
            }
            self.discard_recovery_of(&p);
        }
        self.emit(SessionEvent::DocumentSaved(doc));
    }

    pub(crate) fn save_doc(&mut self, id: DocumentId) -> Result<SaveResult, WorkspaceError> {
        let (dirty, unsaved_new, path, bytes, expected) = {
            let d = self
                .docs
                .get(&id)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            (
                d.editor.is_dirty(),
                d.unsaved_new,
                d.path.clone(),
                d.editor.to_bytes(),
                d.fingerprint,
            )
        };
        if !dirty {
            return Ok(SaveResult::Unchanged);
        }
        let expected = if unsaved_new { None } else { expected };
        match self.vault.save(&path, &bytes, expected.as_ref()) {
            Ok(SaveOutcome::Saved(fp)) => {
                self.finish_save(id, fp);
                Ok(SaveResult::Saved)
            }
            Ok(SaveOutcome::Conflict { .. }) => self.merge_and_save(id, &path),
            // An unsaved-new buffer (a dated note filled from its template) whose path another
            // device or app has since created: not a hard error stranding the edits, but the
            // ordinary conflict flow against the template base — a clean three-way merge
            // applies, anything else becomes the conflict view.
            Err(VaultError::AlreadyExists(existing)) if unsaved_new && existing == path => {
                self.merge_and_save(id, &path)
            }
            // The file is gone (deleted or moved outside the app) while the user was still writing.
            // Their text is the only copy left, so it is written back at the path the note has
            // (D360). A vault folder that is itself gone is a real failure: writing there would
            // fill an unmounted drive's mount point.
            Err(VaultError::NotFound(gone)) if gone == path && self.root.is_dir() => {
                match self
                    .vault
                    .save(&path, &bytes, None)
                    .map_err(WorkspaceError::Vault)?
                {
                    SaveOutcome::Saved(fp) => {
                        self.finish_save(id, fp);
                        Ok(SaveResult::Saved)
                    }
                    SaveOutcome::Conflict { .. } => self.merge_and_save(id, &path),
                }
            }
            Err(error) => Err(WorkspaceError::Vault(error)),
        }
    }

    fn merge_and_save(
        &mut self,
        id: DocumentId,
        path: &VaultPath,
    ) -> Result<SaveResult, WorkspaceError> {
        let (base, mine) = {
            let d = self
                .docs
                .get(&id)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            (d.base_text.clone(), d.editor.text())
        };
        let settled = self.read_settled(path, &base)?;
        let (theirs_bytes, on_disk) = (settled.bytes, settled.fingerprint);
        let theirs = match String::from_utf8(theirs_bytes) {
            Ok(text) => text,
            Err(error) => {
                // Never merge lossy text into a clean save: replacement characters would
                // rewrite the bytes outside the edited region. Leave the choice to the user.
                let lossy = String::from_utf8_lossy(error.as_bytes()).into_owned();
                return self.mark_conflict(id, base, mine, lossy);
            }
        };
        match merge(&base, &mine, &theirs) {
            crate::contract::Merge3::Clean(merged) => {
                let (range, insert) = replace_all_minimal(&mine, &merged);
                let applied = {
                    let d = self
                        .docs
                        .get_mut(&id)
                        .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
                    let sels = d.editor.selections().to_vec();
                    let tx = Transaction {
                        changes: vec![Change { range, insert }],
                        selection_before: sels.clone(),
                        selection_after: sels,
                        origin: Origin::ExternalMerge,
                    };
                    d.editor.apply(tx).map_err(WorkspaceError::Editor)?
                };
                self.after_apply(id, None, &applied);
                let bytes = self
                    .docs
                    .get(&id)
                    .map(|d| d.editor.to_bytes())
                    .unwrap_or_default();
                match self
                    .vault
                    .save(path, &bytes, Some(&on_disk))
                    .map_err(WorkspaceError::Vault)?
                {
                    SaveOutcome::Saved(fp) => {
                        self.emit(SessionEvent::DocumentMerged(id));
                        self.finish_save(id, fp);
                        Ok(SaveResult::SavedAfterMerge)
                    }
                    SaveOutcome::Conflict { .. } => self.mark_conflict(id, base, mine, theirs),
                }
            }
            crate::contract::Merge3::Conflict { .. } => self.mark_conflict(id, base, mine, theirs),
        }
    }

    /// The file as it is once nobody seems to be writing it. Many programs empty a file and then fill
    /// it; merging the half that is there would delete the rest of the note (D10).
    fn read_settled(
        &self,
        path: &VaultPath,
        base: &str,
    ) -> Result<regolith_markdown_vault_core::NoteFile, WorkspaceError> {
        let read = || self.vault.read(path).map_err(WorkspaceError::Vault);
        let mut note = read()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i128);
        if now - note.fingerprint.mtime_ns > 2_000_000_000 {
            return Ok(note);
        }
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            let again = read()?;
            let same = again.fingerprint == note.fingerprint;
            note = again;
            let cut_short =
                note.bytes.len() < base.len() && base.as_bytes().starts_with(&note.bytes);
            if same && !cut_short {
                break;
            }
        }
        Ok(note)
    }

    fn mark_conflict(
        &mut self,
        id: DocumentId,
        base: String,
        mine: String,
        theirs: String,
    ) -> Result<SaveResult, WorkspaceError> {
        // The buffer may already have moved on from `mine` (a clean merge was applied to the
        // editor before the second save conflicted): the view must show the buffer as it is.
        let mine = self.docs.get(&id).map(|d| d.editor.text()).unwrap_or(mine);
        if let Some(d) = self.docs.get_mut(&id) {
            d.conflict = Some(ConflictView { base, mine, theirs });
        }
        self.emit(SessionEvent::DocumentConflict(id));
        Ok(SaveResult::Conflict)
    }

    /// Replace a clean or conflicted buffer with what is on disk.
    fn reload_doc(&mut self, id: DocumentId) -> Result<(), WorkspaceError> {
        let path = self
            .docs
            .get(&id)
            .map(|d| d.path.clone())
            .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
        let note = self.vault.read(&path).map_err(WorkspaceError::Vault)?;
        let applied = {
            let d = self
                .docs
                .get_mut(&id)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            let applied = d.editor.reload(&note.bytes).map_err(WorkspaceError::Open)?;
            d.fingerprint = Some(note.fingerprint);
            d.base_text = d.editor.text();
            d.conflict = None;
            applied
        };
        // D358: the buffer now matches disk, so an older recovery snapshot for this path must not
        // be offered again (for example after a conflict Reload).
        self.discard_recovery_of(&path);
        self.after_apply(id, None, &applied);
        self.emit(SessionEvent::DocumentReloaded(id));
        Ok(())
    }

    fn open_view_of(
        &mut self,
        window: WindowId,
        doc: DocumentId,
        path: VaultPath,
    ) -> Result<OpenedNote, WorkspaceError> {
        let existing = self
            .views
            .iter()
            .find(|(_, v)| v.doc == doc && v.window == window)
            .map(|(id, _)| *id);
        let view = match existing {
            Some(v) => v,
            None => self.attach(window, doc)?,
        };
        Ok(OpenedNote { doc, view, path })
    }

    fn template_text(&self, template: &VaultPath) -> Result<String, WorkspaceError> {
        let note = self.vault.read(template).map_err(WorkspaceError::Vault)?;
        Ok(String::from_utf8_lossy(&note.bytes).into_owned())
    }

    /// Open a dated note at `path`. Daily, weekly and monthly notes differ only in how they choose the path:
    /// an existing document or file is reused, and a new note is an unsaved buffer filled from the daily template
    /// (REQ-DAILY-3, D35).
    fn open_dated_note(
        &mut self,
        window: WindowId,
        path: VaultPath,
        now: regolith_markdown_vault_core::CivilDateTime,
    ) -> Result<OpenedNote, WorkspaceError> {
        if let Some((id, _)) = self.docs.iter().find(|(_, d)| d.path == path) {
            let id = *id;
            return self.open_view_of(window, id, path);
        }
        if self.vault.read(&path).is_ok() {
            let id = self.load_doc(&path)?;
            return self.open_view_of(window, id, path);
        }
        let text = match &self.options.daily_template {
            Some(t) => {
                let raw = self.template_text(t)?;
                expand_template(
                    &raw,
                    &TemplateContext {
                        title: stem(&path),
                        now,
                    },
                )
            }
            None => String::new(),
        };
        let editor = new_editor(&text);
        let id = DocumentId(next_id());
        self.docs.insert(
            id,
            DocEntry {
                path: path.clone(),
                editor,
                fingerprint: None,
                base_text: text,
                unsaved_new: true,
                conflict: None,
            },
        );
        self.open_view_of(window, id, path)
    }
    /// Make a version now: a real commit on the vault's branch (D268). `None` when there is nothing
    /// to commit — that is the ordinary case for the idle timer, not an error. The three
    /// preconditions of §5 are checked here, because a version must never sweep up work staged
    /// outside the application, commit onto a detached HEAD, or run over an unresolved merge.
    fn make_version(
        &mut self,
        trigger: VersionTrigger,
        message: Option<&str>,
    ) -> Result<Option<CommitId>, WorkspaceError> {
        // The timer and save-sync callers keep the historical shape: a skipped attempt is
        // `None`, and the refusals that matter to the user already became notices inside.
        match self.make_version_detailed(trigger, message)? {
            VersionAttempt::Made(commit) => Ok(Some(commit)),
            VersionAttempt::Skipped(_) => Ok(None),
        }
    }

    fn make_version_detailed(
        &mut self,
        trigger: VersionTrigger,
        message: Option<&str>,
    ) -> Result<VersionAttempt, WorkspaceError> {
        // Application state must never enter the user's version history, including in a repository
        // the user already had. Exclusion is best-effort, as everywhere else.
        let _ = self.ensure_excluded(&PRIVATE_FILES);
        // Gather the preconditions while holding the service borrow, then drop it before emitting.
        let checked: Result<
            (bool, bool, Option<Vec<regolith_markdown_vcs::FileStatus>>),
            VcsError,
        > = {
            let Some(vcs) = self.vcs.as_mut() else {
                return Ok(VersionAttempt::Skipped(VersionSkipped::NoService));
            };
            (|| {
                let clean = vcs.index_is_clean()?;
                if !clean {
                    return Ok((false, false, None));
                }
                let info = vcs.info();
                // An unborn HEAD has no branch yet and is valid: that is the first version of a
                // new vault. A detached HEAD with commits is not, because the branch would be left
                // behind.
                let detached = info.branch.is_none() && info.head.is_some();
                if detached {
                    Ok((true, true, None))
                } else {
                    Ok((true, false, Some(vcs.status()?)))
                }
            })()
        };
        let (clean, detached, status) = match checked {
            Ok(v) => v,
            Err(error) => return Err(self.vcs_error(error)),
        };
        if !clean {
            self.emit(SessionEvent::HistoryNotice(
                "A version was skipped: this vault has changes staged in git. Commit or unstage \
                     them and the next version will include the notes."
                    .to_string(),
            ));
            return Ok(VersionAttempt::Skipped(VersionSkipped::StagedIndex));
        }
        if detached {
            self.emit(SessionEvent::HistoryNotice(
                "A version was skipped: git HEAD is detached. Check out a branch to keep a version."
                    .to_string(),
            ));
            return Ok(VersionAttempt::Skipped(VersionSkipped::DetachedHead));
        }
        let status = status.unwrap_or_default();
        if status
            .iter()
            .any(|f| f.state == regolith_markdown_vcs::FileState::Conflicted)
        {
            self.emit(SessionEvent::HistoryNotice(
                "A version was skipped: a git merge has unresolved conflicts.".to_string(),
            ));
            return Ok(VersionAttempt::Skipped(VersionSkipped::MergeConflicts));
        }
        if status.is_empty() {
            return Ok(VersionAttempt::Skipped(VersionSkipped::NothingNew));
        }
        let changed = status.len();
        let made = match self.vcs.as_mut() {
            Some(vcs) => vcs.checkpoint(message, None),
            None => {
                return Ok(VersionAttempt::Skipped(VersionSkipped::NoService));
            }
        };
        let commit = match made {
            Ok(commit) => commit,
            // The tree can become empty between the status and the commit; that is a quiet skip.
            Err(VcsError::Git(reason)) if reason == "nothing to commit" => {
                return Ok(VersionAttempt::Skipped(VersionSkipped::NothingNew));
            }
            Err(error) => return Err(self.vcs_error(error)),
        };
        // `checkpoint` took a save of the whole tree, so nothing is pending any more and the timers
        // agree that the newest state is now this version.
        self.changes_pending = false;
        self.pending_paths.clear();
        self.version_since = None;
        self.version_acked = self.change_serial;
        self.emit(SessionEvent::VersionCreated { trigger, changed });
        Ok(VersionAttempt::Made(commit))
    }
}

impl Session for SessionImpl {
    fn root(&self) -> &Path {
        &self.root
    }

    fn windows(&self) -> Vec<WindowId> {
        self.windows.clone()
    }

    fn window_focus_changed(&mut self, window: WindowId, focused: bool, now_ms: u64) {
        if focused {
            self.focused.insert(window);
            self.focus_order.retain(|w| *w != window);
            self.focus_order.insert(0, window);
            self.blur_since = None;
            self.blur_fired = false;
        } else {
            self.focused.remove(&window);
            if self.focused.is_empty() {
                self.blur_since = Some(now_ms);
                self.blur_fired = false;
            }
        }
    }

    fn run_due_snapshots(&mut self, now_ms: u64) -> Result<Vec<SnapshotTrigger>, WorkspaceError> {
        if self.vcs.is_none() || !self.options.history.saves {
            return Ok(Vec::new());
        }
        let mut due: Vec<SnapshotTrigger> = Vec::new();
        if let Some(since) = self.blur_since
            && !self.blur_fired
            && now_ms >= since + self.options.blur_debounce_ms
        {
            self.blur_fired = true;
            due.push(SnapshotTrigger::FocusLost);
        }
        // D268: a throttle, not a debounce. The first change after a save waits at most
        // `save_throttle_ms`, and continuous editing advances the chain no faster than that.
        if self.changes_pending && due.is_empty() {
            let throttled = self.save_at.is_some_and(|at| {
                now_ms < at.saturating_add(self.options.history.save_throttle_ms)
            });
            if !throttled {
                due.push(SnapshotTrigger::Idle);
            }
        }
        let mut taken = Vec::new();
        for trigger in due {
            // The incremental path is safe for an edit; blur and close rescan, because an external
            // change (a checkout, a sync) is exactly what a rescan is for.
            let changed = match trigger {
                SnapshotTrigger::Idle => Some(
                    std::mem::take(&mut self.pending_paths)
                        .into_iter()
                        .collect(),
                ),
                _ => {
                    self.pending_paths.clear();
                    None
                }
            };
            let result = match self.vcs.as_mut() {
                Some(v) => v.snapshot(&SnapshotRequest {
                    trigger: trigger.clone(),
                    changed_paths: changed,
                    time: None,
                }),
                None => break,
            };
            let result = match result {
                Ok(result) => result,
                Err(error) => return Err(self.vcs_error(error)),
            };
            self.changes_pending = false;
            self.save_at = Some(now_ms);
            self.emit(SessionEvent::SnapshotTaken {
                trigger: trigger.clone(),
                created: result.created,
            });
            taken.push(trigger);
        }
        Ok(taken)
    }

    /// D268: a version after `version_idle_ms` without an edit. The timer is reset by every edit
    /// (`change_serial`), which is the part the 20 s snapshot timer got wrong.
    fn run_due_versions(&mut self, now_ms: u64) -> Result<Vec<VersionTrigger>, WorkspaceError> {
        if self.vcs.is_none() || !self.options.history.versions {
            return Ok(Vec::new());
        }
        if self.change_serial != self.version_acked {
            self.version_acked = self.change_serial;
            self.version_since = Some(now_ms);
        }
        let Some(since) = self.version_since else {
            return Ok(Vec::new());
        };
        if now_ms < since.saturating_add(self.options.history.version_idle_ms) {
            return Ok(Vec::new());
        }
        self.version_since = None;
        match self.make_version(VersionTrigger::Idle, None)? {
            Some(_) => Ok(vec![VersionTrigger::Idle]),
            None => Ok(Vec::new()),
        }
    }

    fn pin_version(&mut self, message: Option<&str>) -> Result<CommitId, WorkspaceError> {
        // D269 + D4: report the true cause of a skipped version instead of mapping every skip
        // to "no change since the last version" (false for staged, detached and conflicted
        // vaults, and for a vault with no service at all). The notices `make_version` already
        // emitted still stand for the timer paths; here the refusal itself is the error.
        match self.make_version_detailed(VersionTrigger::Pinned, message)? {
            VersionAttempt::Made(id) => Ok(id),
            VersionAttempt::Skipped(VersionSkipped::NoService) => {
                let text = if self.options.history.enabled {
                    // Enabled but there is no repository: the ask is unanswered, the user
                    // declined, or the repository could not be opened. The History pane names
                    // which (D186).
                    "Version history is not running for this vault, so there is no version to pin. \
                     The History pane explains why."
                } else {
                    "Version history is off for this vault, so there is no version to pin. Turn it \
                     on in Settings, under Version history."
                };
                Err(WorkspaceError::Vcs(VcsError::Git(text.to_string())))
            }
            VersionAttempt::Skipped(VersionSkipped::StagedIndex) => {
                Err(WorkspaceError::Vcs(VcsError::Git(
                    "there is nothing to pin: this vault has changes staged in git. Commit or \
                     unstage them and the next version will include the notes."
                        .to_string(),
                )))
            }
            VersionAttempt::Skipped(VersionSkipped::DetachedHead) => {
                Err(WorkspaceError::Vcs(VcsError::Git(
                    "there is nothing to pin: git HEAD is detached. Check out a branch to keep a \
                     version."
                        .to_string(),
                )))
            }
            VersionAttempt::Skipped(VersionSkipped::MergeConflicts) => {
                Err(WorkspaceError::Vcs(VcsError::Git(
                    "there is nothing to pin: a git merge has unresolved conflicts.".to_string(),
                )))
            }
            VersionAttempt::Skipped(VersionSkipped::NothingNew) => {
                Err(WorkspaceError::Vcs(VcsError::Git(
                    "there is nothing to pin: no change since the last version".to_string(),
                )))
            }
        }
    }

    /// A save takes a version with it, through the ordinary version path: the whole-tree snapshot,
    /// the default message and the three refusals are the ones every version gets. Autosave is
    /// coalesced to one commit per `save_throttle_ms`; a manual save always commits.
    fn sync_history(&mut self, manual: bool) -> Result<Option<CommitId>, WorkspaceError> {
        if !self.options.history.sync_saves || !self.options.history.versions || self.vcs.is_none()
        {
            return Ok(None);
        }
        let now = self.clock.now();
        if !manual && let Some(at) = self.sync_at {
            let elapsed = civil_millis(now).saturating_sub(civil_millis(at));
            let throttle = i64::try_from(self.options.history.save_throttle_ms).unwrap_or(i64::MAX);
            if elapsed < throttle {
                return Ok(None);
            }
        }
        let made = self.make_version(VersionTrigger::Save, None)?;
        if made.is_some() {
            self.sync_at = Some(now);
        }
        Ok(made)
    }

    fn history_state(&self) -> HistoryState {
        if !self.options.history.enabled
            || self.options.history.repository == RepositoryChoice::None
        {
            return HistoryState::Off;
        }
        if self.vcs.is_some() {
            return HistoryState::On;
        }
        if self.repository_waits {
            return if self.history_declined {
                HistoryState::Declined
            } else {
                HistoryState::NeedsAsk
            };
        }
        // A repository is there but the service is not using it (an unsafe configuration, a broken
        // repository, a missing binary). The card must not offer to create a second one; the
        // History pane reports the real reason (D186).
        if self.root.join(".git").exists() {
            return HistoryState::Off;
        }
        if self.history_declined {
            HistoryState::Declined
        } else if self.history_asked {
            // Asked before but no repository now (for example the `.git` folder was deleted). The
            // History pane offers a turn-on button; the card must not appear again unasked.
            HistoryState::Off
        } else {
            HistoryState::NeedsAsk
        }
    }

    fn enable_history(&mut self) -> Result<(), WorkspaceError> {
        self.options.history.enabled = true;
        if self.options.history.repository == RepositoryChoice::None {
            // D268 §7: Don't use git is an explicit refusal; Turn on does not override it.
            self.emit(SessionEvent::HistoryNotice(
                "Regolith is set not to use git. Change Repository in Settings, under Version history, to Create here."
                    .to_string(),
            ));
            return Ok(());
        }
        let mut first_version_refused = false;
        if self.vcs.is_none() {
            // In a repository that was there, the first version is named after the notes in it, as any other.
            let title = (!self.root.join(".git").exists()).then_some("Version — vault created");
            match regolith_markdown_vcs::init(&self.root, &self.vcs_options) {
                Ok(vcs) => {
                    self.vcs = Some(vcs);
                    self.vcs_disabled_reason = None;
                    self.repository_waits = false;
                }
                Err(error) => {
                    if let Err(e) = write_history_flags(&self.root, true, false) {
                        self.note_failure("history flags write", &e);
                    }
                    self.history_asked = true;
                    return Err(self.vcs_error(error));
                }
            }
            let _ = self.ensure_excluded(&PRIVATE_FILES);
            // One version so the branch exists and the vault's files are tracked from the start.
            // A refusal here (staged, detached, or conflicted — or the existing repository the
            // init adopted is in one of those states) has already been announced as a notice,
            // and a hard failure was already published as a VCS event by the error path; the
            // success announcement below must not mask either in the same batch (D4). The
            // quiet nothing-new case (an empty vault) still announces: history did turn on.
            // A hard failure is also reported through note_failure (QC-1).
            match self.make_version_detailed(VersionTrigger::Pinned, title) {
                Ok(VersionAttempt::Made(_))
                | Ok(VersionAttempt::Skipped(VersionSkipped::NothingNew)) => {}
                Ok(VersionAttempt::Skipped(_)) => {
                    first_version_refused = true;
                }
                Err(error) => {
                    self.note_failure("initial version", &error);
                    first_version_refused = true;
                }
            }
        }
        self.history_asked = true;
        self.history_declined = false;
        if let Err(e) = write_history_flags(&self.root, true, false) {
            self.note_failure("history flags write", &e);
        }
        if !first_version_refused {
            self.emit(SessionEvent::HistoryNotice(
                "Version history is on.".to_string(),
            ));
        }
        Ok(())
    }

    fn set_history_options(&mut self, history: HistoryOptions) -> Result<(), WorkspaceError> {
        let was_enabled = self.options.history.enabled;
        self.options.history = history;
        let run_now = history.enabled && history.repository == RepositoryChoice::Create;
        if run_now && !was_enabled {
            return self.enable_history();
        }
        if !run_now && self.vcs.is_some() {
            // Switching off, or "Don't use git", never deletes the repository; it only stops using
            // it (D268 §6.4, §7).
            self.vcs = None;
            self.vcs_disabled_reason = None;
            self.emit(SessionEvent::HistoryNotice(
                "Version history is off. The vault's .git folder is left exactly as it is."
                    .to_string(),
            ));
        }
        Ok(())
    }

    fn set_folders(
        &mut self,
        daily: DailySettings,
        daily_template: Option<VaultPath>,
        template_folder: &str,
    ) -> Result<(), WorkspaceError> {
        crate::workspace_impl::check_template_folder(template_folder)?;
        self.options.daily = daily;
        self.options.daily_template = daily_template;
        self.options.template_folder = template_folder.to_string();
        Ok(())
    }

    fn decline_history(&mut self) -> Result<(), WorkspaceError> {
        self.history_asked = true;
        self.history_declined = true;
        if let Err(e) = write_history_flags(&self.root, true, true) {
            self.note_failure("history flags write", &e);
        }
        self.emit(SessionEvent::HistoryNotice(
            "Version history stays off. Turn it on from Settings whenever you want.".to_string(),
        ));
        Ok(())
    }

    fn run_history_maintenance(&mut self, now_ms: u64) -> Result<(), WorkspaceError> {
        if self.vcs.is_none() {
            return Ok(());
        }
        let now = (now_ms / 1000) as i64;
        let last = read_last_thinned(&self.root).unwrap_or(0);
        if last != 0 && now.saturating_sub(last) < 86_400 {
            return Ok(());
        }
        let policy = regolith_markdown_vcs::RetentionPolicy {
            max_drops: 500,
            ..regolith_markdown_vcs::RetentionPolicy::default()
        };
        let started = std::time::Instant::now();
        let report = match self.vcs.as_mut().map(|v| v.thin_snapshots(now, &policy)) {
            Some(Ok(report)) => report,
            Some(Err(error)) => return Err(self.vcs_error(error)),
            None => return Ok(()),
        };
        let thin_ms = started.elapsed().as_millis() as u64;
        if let Err(error) = write_last_thinned(&self.root, now) {
            self.note_failure("last thinned write", &error);
        }
        // D268 §9: compaction is detached and never waited for. `--auto` honours git's thresholds,
        // and its default grace protects the user's own unreachable work, so `--prune=now` is
        // never used. `gc_ms` is the cost of starting it, not of the collection itself.
        let (compacted, gc_ms, gc_error) = if report.dropped > 0 {
            let binary = self.vcs.as_ref().and_then(|v| v.info().git_binary.clone());
            match binary {
                Some(binary) => {
                    let gc_started = std::time::Instant::now();
                    // Fenced by the vcs runner itself (N6): `maintenance_gc_command` builds
                    // this spawn through the runner construction, so the inherited-environment
                    // fence (every named `GIT_*` removal plus the dynamic `GIT_TRACE2*` sweep)
                    // and the hooks/protocol `-c` settings have their one source in `vcs`. No
                    // repository hooks (a `pre-auto-gc` hook is code from the vault's
                    // `.git/hooks`) and no inherited environment can redirect this gc to
                    // another repository.
                    let spawned =
                        regolith_markdown_vcs::maintenance_gc_command(&binary, &self.root)
                            .map_err(|error| format!("{error:?}"))
                            .and_then(|mut cmd| cmd.spawn().map_err(|e| e.to_string()));
                    let ms = gc_started.elapsed().as_millis() as u64;
                    match spawned {
                        Ok(mut child) => {
                            // Detached, but still reaped: dropping the child without waiting
                            // would leave a zombie for the life of the process.
                            std::thread::spawn(move || {
                                let _ = child.wait();
                            });
                            (true, ms, None)
                        }
                        Err(error) => (false, ms, Some(error)),
                    }
                }
                None => (false, 0, Some("the git binary is missing".to_string())),
            }
        } else {
            (false, 0, None)
        };
        self.emit(SessionEvent::HistoryMaintenance {
            kept: report.kept,
            dropped: report.dropped,
            protected: report.protected,
            thin_ms,
            compacted,
            gc_ms,
            gc_error: gc_error.clone(),
        });
        if report.dropped > 0 {
            self.emit(SessionEvent::HistoryNotice(format!(
                "History thinned: {} saves kept, {} dropped.",
                report.kept, report.dropped
            )));
        }
        Ok(())
    }

    fn open_document(&mut self, path: &VaultPath) -> Result<DocumentId, WorkspaceError> {
        self.load_doc(path)
    }

    fn document(&self, id: DocumentId) -> Option<DocumentInfo> {
        self.info(id)
    }

    fn documents(&self) -> Vec<DocumentInfo> {
        self.docs.keys().filter_map(|id| self.info(*id)).collect()
    }

    fn attach_view(&mut self, window: WindowId, doc: DocumentId) -> Result<ViewId, WorkspaceError> {
        self.attach(window, doc)
    }

    fn close_view(
        &mut self,
        view: ViewId,
        choice: Option<UnsavedChoice>,
    ) -> Result<ViewClosed, WorkspaceError> {
        let doc = self
            .views
            .get(&view)
            .map(|v| v.doc)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let last = self.views.values().filter(|v| v.doc == doc).count() == 1;
        let dirty = self.docs.get(&doc).is_some_and(|d| d.editor.is_dirty());
        if last && dirty {
            match choice {
                None => return Ok(ViewClosed::NeedsDecision),
                Some(UnsavedChoice::Save) => self.save_for_close(doc)?,
                Some(UnsavedChoice::Discard) => self.discard_doc_recovery(doc),
            }
        }
        let released = self.drop_view(view);
        Ok(ViewClosed::Closed {
            document_released: released,
        })
    }

    fn views_of(&self, doc: DocumentId) -> Vec<ViewId> {
        self.views
            .iter()
            .filter(|(_, v)| v.doc == doc)
            .map(|(id, _)| *id)
            .collect()
    }

    fn document_of(&self, view: ViewId) -> Option<DocumentId> {
        self.views.get(&view).map(|v| v.doc)
    }

    fn window_of(&self, view: ViewId) -> Option<WindowId> {
        self.views.get(&view).map(|v| v.window)
    }

    fn editor(&self, doc: DocumentId) -> Option<&dyn Editor> {
        self.docs.get(&doc).map(|d| d.editor.as_ref())
    }

    fn view_selections(&self, view: ViewId) -> Vec<Selection> {
        self.views
            .get(&view)
            .map(|v| v.selections.clone())
            .unwrap_or_default()
    }

    fn set_view_selections(&mut self, view: ViewId, selections: Vec<Selection>) {
        if let Some(v) = self.views.get_mut(&view) {
            v.selections = selections;
        }
    }

    fn view_scroll(&self, view: ViewId) -> f32 {
        self.views.get(&view).map_or(0.0, |v| v.scroll)
    }

    fn set_view_scroll(&mut self, view: ViewId, scroll: f32) {
        if let Some(v) = self.views.get_mut(&view) {
            v.scroll = scroll;
        }
    }

    fn apply(&mut self, view: ViewId, tx: Transaction) -> Result<Applied, WorkspaceError> {
        let doc = self
            .document_of(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let selections = self.view_selections(view);
        let applied = {
            let d = self
                .docs
                .get_mut(&doc)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            d.editor.set_selections(selections);
            d.editor.apply(tx).map_err(WorkspaceError::Editor)?
        };
        self.after_apply(doc, Some(view), &applied);
        // The first edit of a new note creates its file.
        let create = self
            .docs
            .get(&doc)
            .is_some_and(|d| d.unsaved_new && d.editor.is_dirty());
        if create {
            self.save_doc(doc)?;
        }
        Ok(applied)
    }

    fn undo(&mut self, view: ViewId) -> Result<Option<Applied>, WorkspaceError> {
        let doc = self
            .document_of(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let applied = self.docs.get_mut(&doc).and_then(|d| d.editor.undo());
        if let Some(a) = &applied {
            self.after_apply(doc, Some(view), a);
        }
        Ok(applied)
    }

    fn redo(&mut self, view: ViewId) -> Result<Option<Applied>, WorkspaceError> {
        let doc = self
            .document_of(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let applied = self.docs.get_mut(&doc).and_then(|d| d.editor.redo());
        if let Some(a) = &applied {
            self.after_apply(doc, Some(view), a);
        }
        Ok(applied)
    }

    fn set_mode(&mut self, doc: DocumentId, mode: EditorMode) {
        if let Some(d) = self.docs.get_mut(&doc) {
            d.editor.set_mode(mode);
        }
    }

    fn save(&mut self, doc: DocumentId) -> Result<SaveResult, WorkspaceError> {
        self.save_doc(doc)
    }

    fn pump(&mut self) -> usize {
        self.pump_extract();
        let events = self.vault.poll_events();
        let mut paths = Vec::new();
        let mut reconcile = false;
        for event in events {
            match event {
                VaultEvent::Created(p) | VaultEvent::Changed(p) => {
                    paths.push((p.as_str().to_string(), false));
                }
                VaultEvent::Removed(p) => paths.push((p.as_str().to_string(), true)),
                VaultEvent::NeedsReconcile => reconcile = true,
            }
        }
        if reconcile && let Err(error) = self.index.reconcile() {
            self.note_failure("index reconcile", &error);
        }
        self.pump_paths(&paths)
    }

    fn pump_paths(&mut self, paths: &[(String, bool)]) -> usize {
        // D352/M2: drain finished extraction jobs on this per-tick path too (the app
        // calls `pump_paths` with an empty batch on a quiet tick), not only in the
        // 30 s `pump`.
        self.pump_extract();
        // D352/M6: the watcher reporting a non-note path changed (or was removed) is
        // ground truth the fingerprint guard cannot see — a same-size edit with a
        // preserved mtime keeps its (size, mtime) fingerprint. Forget the guard entry
        // so the index update below re-reads and re-enqueues the file instead of
        // serving the queue's stale text for the rest of the session. Removing the
        // entry for a removed path also keeps the guard map from growing without
        // bound over the session.
        if let Some(enqueued) = &self.extract_enqueued {
            let mut enqueued = enqueued.lock().unwrap_or_else(|p| p.into_inner());
            for (path_text, _) in paths {
                if crate::extract_wire::source_kind(path_text).is_some() {
                    enqueued.remove(path_text);
                }
            }
        }
        let mut changes: Vec<IndexChange> = Vec::new();
        let mut reload: Vec<DocumentId> = Vec::new();
        let mut applied = 0;
        for (path_text, removed) in paths {
            let Ok(path) = VaultPath::new(path_text) else {
                continue;
            };
            // The OS sees every file, including the ones the vault deliberately excludes.
            // A removal is processed even when the path is now ignored (D358): ignoring a file
            // that was already indexed must remove its stale documents, tags and backlinks.
            if !*removed && self.vault.is_ignored(&path) {
                continue;
            }
            changes.push(if *removed {
                IndexChange::Remove(path.as_str().to_string())
            } else {
                IndexChange::Upsert(path.as_str().to_string())
            });
            if self.vcs.is_some() {
                self.pending_paths.insert(path.clone());
            }
            self.changes_pending = true;
            self.change_serial = self.change_serial.wrapping_add(1);
            if !removed
                && let Some((id, d)) = self.docs.iter().find(|(_, d)| d.path == path)
                && d.conflict.is_none()
                && !d.editor.is_dirty()
                && !d.unsaved_new
            {
                let disk_differs = match (self.vault.read(&path), &d.fingerprint) {
                    (Ok(note), Some(fp)) => {
                        note.fingerprint.hash != fp.hash || note.fingerprint.size != fp.size
                    }
                    (Ok(_), None) => true,
                    (Err(_), _) => false,
                };
                if disk_differs {
                    reload.push(*id);
                }
            }
            self.emit(SessionEvent::FileChanged(path));
            applied += 1;
        }
        if !changes.is_empty()
            && let Err(error) = self.index.update(&changes)
        {
            self.note_failure("index update", &error);
        }
        for id in reload {
            if let Err(error) = self.reload_doc(id) {
                self.note_failure("document reload", &error);
            }
        }
        applied
    }

    fn events_after(&self, cursor: EventSeq) -> Vec<(EventSeq, SessionEvent)> {
        self.events
            .iter()
            .filter(|(seq, _)| *seq > cursor)
            .cloned()
            .collect()
    }

    fn advance_event_cursor(&mut self, window: WindowId, cursor: EventSeq) {
        if !self.windows.contains(&window) {
            return;
        }
        let recorded = self.event_cursors.entry(window).or_default();
        if cursor > *recorded {
            *recorded = cursor;
        }
        self.prune_events();
    }

    fn vcs_disabled_reason(&self) -> Option<VcsError> {
        self.vcs_disabled_reason.clone()
    }

    fn conflict(&self, doc: DocumentId) -> Option<ConflictView> {
        self.docs.get(&doc).and_then(|d| d.conflict.clone())
    }

    fn resolve_conflict(
        &mut self,
        doc: DocumentId,
        choice: ConflictChoice,
    ) -> Result<(), WorkspaceError> {
        self.conflict(doc)
            .ok_or_else(|| WorkspaceError::Unknown("the document has no conflict".to_string()))?;
        let path = self
            .docs
            .get(&doc)
            .map(|d| d.path.clone())
            .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
        // Overwrite and SaveCopy write the buffer as it is now, not the snapshot taken when
        // the conflict was marked: edits made since then are the user's work too.
        let buffer = self
            .docs
            .get(&doc)
            .map(|d| d.editor.to_bytes())
            .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
        match choice {
            ConflictChoice::Reload => self.reload_doc(doc),
            ConflictChoice::Overwrite => {
                let current = self
                    .vault
                    .read(&path)
                    .map_err(WorkspaceError::Vault)?
                    .fingerprint;
                match self
                    .vault
                    .save(&path, &buffer, Some(&current))
                    .map_err(WorkspaceError::Vault)?
                {
                    SaveOutcome::Saved(fp) => {
                        self.finish_save(doc, fp);
                        Ok(())
                    }
                    SaveOutcome::Conflict { .. } => Err(WorkspaceError::Unknown(
                        "the file changed again while resolving; try again".to_string(),
                    )),
                }
            }
            ConflictChoice::SaveCopy(copy) => {
                match self
                    .vault
                    .save(&copy, &buffer, None)
                    .map_err(WorkspaceError::Vault)?
                {
                    SaveOutcome::Saved(_) => {
                        if let Err(error) = self
                            .index
                            .update(&[IndexChange::Upsert(copy.as_str().to_string())])
                        {
                            self.note_failure("index update", &error);
                        }
                        self.reload_doc(doc)
                    }
                    SaveOutcome::Conflict { .. } => {
                        Err(WorkspaceError::Vault(VaultError::AlreadyExists(copy)))
                    }
                }
            }
        }
    }

    fn flush_recovery(&mut self) -> Result<usize, WorkspaceError> {
        self.sweep_recovery();
        let dirty: Vec<(VaultPath, Vec<u8>, Option<Fingerprint>)> = self
            .docs
            .values()
            .filter(|d| d.editor.is_dirty())
            .map(|d| (d.path.clone(), d.editor.to_bytes(), d.recovery_base()))
            .collect();
        if dirty.is_empty() {
            return Ok(0);
        }
        // Exclusion is best-effort: a refusal disables Git and is published by the session, but it must
        // never prevent the local state from being written.
        let _ = self.ensure_excluded(&PRIVATE_FILES);
        let n = dirty.len();
        for (path, bytes, base) in dirty {
            self.vault
                .recovery()
                .snapshot(&path, &bytes, base)
                .map_err(WorkspaceError::Vault)?;
            self.snapped.insert(path);
        }
        Ok(n)
    }

    fn stage_recovery(&mut self) -> Result<Vec<RecoveryCopy>, WorkspaceError> {
        self.sweep_recovery();
        let mut copies: Vec<RecoveryCopy> = self
            .docs
            .iter()
            .filter(|(_, d)| d.editor.is_dirty())
            .map(|(id, d)| RecoveryCopy {
                doc: *id,
                path: d.path.clone(),
                bytes: d.editor.to_bytes(),
                base: d.recovery_base(),
                work: None,
            })
            .collect();
        if copies.is_empty() {
            return Ok(copies);
        }
        // As in `flush_recovery`.
        let _ = self.ensure_excluded(&PRIVATE_FILES);
        for copy in &mut copies {
            copy.work = self
                .vault
                .recovery()
                .stage(&copy.path, &copy.bytes, copy.base);
            if copy.work.is_none() {
                self.vault
                    .recovery()
                    .snapshot(&copy.path, &copy.bytes, copy.base)
                    .map_err(WorkspaceError::Vault)?;
                self.snapped.insert(copy.path.clone());
            }
        }
        copies.retain(|copy| copy.work.is_some());
        Ok(copies)
    }

    fn keep_recovery(
        &mut self,
        copy: RecoveryCopy,
        staged: Staged,
    ) -> Result<bool, WorkspaceError> {
        let wanted = self.docs.get(&copy.doc).is_some_and(|d| {
            d.editor.is_dirty() && d.path == copy.path && d.recovery_base() == copy.base
        });
        if !wanted {
            return Ok(false);
        }
        self.vault.offer_staged(staged);
        self.vault
            .recovery()
            .snapshot(&copy.path, &copy.bytes, copy.base)
            .map_err(WorkspaceError::Vault)?;
        self.snapped.insert(copy.path);
        Ok(true)
    }

    fn pending_recovery(&mut self) -> Result<Vec<RecoveryEntry>, WorkspaceError> {
        self.vault
            .recovery()
            .pending()
            .map_err(WorkspaceError::Vault)
    }

    fn left_behind(&mut self) -> Result<Vec<RecoveryEntry>, WorkspaceError> {
        let mut left = self.pending_recovery()?;
        left.retain(|e| self.left_behind.contains(&e.id));
        // A snapshot equal to the file is a save that finished just before the run ended.
        let mut same = Vec::new();
        left.retain(|e| {
            let saved = self.vault.read(&e.path).is_ok_and(|n| n.bytes == e.bytes);
            if saved {
                same.push(e.id);
            }
            !saved
        });
        for id in same {
            self.discard_recovery(id)?;
        }
        Ok(left)
    }

    fn discard_recovery(&mut self, id: u64) -> Result<(), WorkspaceError> {
        self.vault
            .recovery()
            .discard(id)
            .map_err(WorkspaceError::Vault)?;
        self.left_behind.remove(&id);
        Ok(())
    }

    fn save_text_beside(
        &mut self,
        path: &VaultPath,
        label: &str,
        bytes: &[u8],
    ) -> Result<VaultPath, WorkspaceError> {
        let (stem, extension) = match path.as_str().rsplit_once('.') {
            Some((stem, ext)) if !ext.contains('/') => (stem, format!(".{ext}")),
            _ => (path.as_str(), String::new()),
        };
        for n in 1..1000 {
            let suffix = if n == 1 {
                format!(" ({label})")
            } else {
                format!(" ({label} {n})")
            };
            let copy = VaultPath::new(&format!("{stem}{suffix}{extension}"))
                .map_err(WorkspaceError::Vault)?;
            match self.vault.save(&copy, bytes, None) {
                Ok(_) => {
                    if let Err(error) = self
                        .index
                        .update(&[IndexChange::Upsert(copy.as_str().to_string())])
                    {
                        self.note_failure("index update", &error);
                    }
                    return Ok(copy);
                }
                Err(VaultError::AlreadyExists(_)) => {}
                Err(error) => return Err(WorkspaceError::Vault(error)),
            }
        }
        Err(WorkspaceError::Unknown(format!(
            "no free name beside {}",
            path.as_str()
        )))
    }

    fn dirty_documents(&self) -> Vec<DocumentId> {
        self.docs
            .iter()
            .filter(|(_, d)| d.editor.is_dirty())
            .map(|(id, _)| *id)
            .collect()
    }

    fn new_note(
        &mut self,
        window: WindowId,
        path: &VaultPath,
        text: &str,
    ) -> Result<OpenedNote, WorkspaceError> {
        self.vault
            .save(path, text.as_bytes(), None)
            .map_err(WorkspaceError::Vault)?;
        if let Err(error) = self
            .index
            .update(&[IndexChange::Upsert(path.as_str().to_string())])
        {
            self.note_failure("index update", &error);
        }
        let id = self.load_doc(path)?;
        self.open_view_of(window, id, path.clone())
    }

    fn plan_rename(&self, from: &VaultPath, to: &VaultPath) -> Result<RenamePlan, WorkspaceError> {
        self.vault
            .plan_rename(from, to)
            .map_err(WorkspaceError::Vault)
    }

    fn image_batch(&mut self, op: &BatchOp) -> Result<ImageBatchReport, WorkspaceError> {
        let entries = self.vault.list().map_err(WorkspaceError::Vault)?;
        let existing: Vec<String> = entries
            .iter()
            .map(|e| e.path.as_str().to_string())
            .collect();
        let items: Vec<BatchItem> = existing
            .iter()
            .map(|p| BatchItem { path: p.clone() })
            .collect();
        let plan = plan_batch(&items, &existing, op);
        let dirty: Vec<VaultPath> = plan
            .steps
            .iter()
            .filter_map(|s| VaultPath::new(&s.path).ok())
            .filter(|p| {
                self.docs
                    .values()
                    .any(|d| &d.path == p && d.editor.is_dirty())
            })
            .collect();
        if !dirty.is_empty() {
            return Err(WorkspaceError::DirtyDocuments(dirty));
        }
        self.snapshot_before_bulk("image batch")?;
        let vault = &self.vault;
        let run = run_batch(&plan, op, |p| {
            let path = VaultPath::new(p).ok()?;
            vault.read(&path).ok().map(|f| f.bytes)
        });
        let mut report = ImageBatchReport {
            converted: Vec::new(),
            failed: run.failed,
            skipped: plan.skipped.clone(),
        };
        let mut changes: Vec<IndexChange> = Vec::new();
        for out in run.done {
            let from = match VaultPath::new(&out.path) {
                Ok(p) => p,
                Err(_) => {
                    report
                        .failed
                        .push((out.path.clone(), "not a vault path".to_string()));
                    continue;
                }
            };
            let current = match self.vault.read(&from) {
                Ok(f) => f,
                Err(e) => {
                    report.failed.push((out.path.clone(), format!("{e:?}")));
                    continue;
                }
            };
            match self
                .vault
                .save(&from, &out.bytes, Some(&current.fingerprint))
            {
                Ok(SaveOutcome::Saved(_)) => {}
                Ok(SaveOutcome::Conflict { .. }) => {
                    report.failed.push((
                        out.path.clone(),
                        "changed on disk; nothing written".to_string(),
                    ));
                    continue;
                }
                Err(e) => {
                    report.failed.push((out.path.clone(), format!("{e:?}")));
                    continue;
                }
            }
            if out.write_to != out.path {
                let to = match VaultPath::new(&out.write_to) {
                    Ok(p) => p,
                    Err(_) => {
                        report.failed.push((
                            out.path.clone(),
                            "the new name is not a vault path".to_string(),
                        ));
                        continue;
                    }
                };
                let rename = self
                    .vault
                    .plan_rename(&from, &to)
                    .and_then(|plan| self.vault.apply_rename(&plan));
                match rename {
                    Ok(r) => {
                        changes.push(IndexChange::Remove(out.path.clone()));
                        changes.push(IndexChange::Upsert(out.write_to.clone()));
                        changes.extend(
                            r.edited
                                .iter()
                                .map(|p| IndexChange::Upsert(p.as_str().to_string())),
                        );
                    }
                    Err(e) => {
                        report
                            .failed
                            .push((out.path.clone(), format!("written, but not renamed: {e:?}")));
                        continue;
                    }
                }
            } else {
                changes.push(IndexChange::Upsert(out.path.clone()));
            }
            report.converted.push((out.path, out.write_to));
        }
        if let Err(error) = self.index.update(&changes) {
            self.note_failure("index update", &error);
        }
        if let Err(error) = self.index.reconcile() {
            self.note_failure("index reconcile", &error);
        }
        Ok(report)
    }

    fn replace_image(&mut self, path: &VaultPath, bytes: &[u8]) -> Result<(), WorkspaceError> {
        let dirty: Vec<VaultPath> = self
            .docs
            .values()
            .filter(|d| &d.path == path && d.editor.is_dirty())
            .map(|d| d.path.clone())
            .collect();
        if !dirty.is_empty() {
            return Err(WorkspaceError::DirtyDocuments(dirty));
        }
        let current = self.vault.read(path).map_err(WorkspaceError::Vault)?;
        self.snapshot_before_bulk("image replace")?;
        match self
            .vault
            .save(path, bytes, Some(&current.fingerprint))
            .map_err(WorkspaceError::Vault)?
        {
            SaveOutcome::Saved(_) => {}
            SaveOutcome::Conflict { .. } => {
                return Err(WorkspaceError::Unknown(
                    "the image changed on disk while replacing it; try again".to_string(),
                ));
            }
        }
        if let Err(error) = self
            .index
            .update(&[IndexChange::Upsert(path.as_str().to_string())])
        {
            self.note_failure("index update", &error);
        }
        Ok(())
    }

    fn rename(&mut self, from: &VaultPath, to: &VaultPath) -> Result<RenameReport, WorkspaceError> {
        let plan = self
            .vault
            .plan_rename(from, to)
            .map_err(WorkspaceError::Vault)?;
        let mut touched: Vec<VaultPath> = plan.edits.iter().map(|e| e.path.clone()).collect();
        touched.sort();
        touched.dedup();
        let dirty: Vec<VaultPath> = touched
            .iter()
            .filter(|p| {
                self.docs
                    .values()
                    .any(|d| &d.path == *p && d.editor.is_dirty())
            })
            .cloned()
            .collect();
        if !dirty.is_empty() {
            return Err(WorkspaceError::DirtyDocuments(dirty));
        }
        self.snapshot_before_bulk("rename")?;
        let report = self
            .vault
            .apply_rename(&plan)
            .map_err(WorkspaceError::Vault)?;
        // Open documents follow their files: moved ones change path, edited ones reload.
        let moved: Vec<(DocumentId, VaultPath)> = self
            .docs
            .iter()
            .filter_map(|(id, d)| {
                let p = d.path.as_str();
                let new = if p == from.as_str() {
                    Some(to.as_str().to_string())
                } else {
                    p.strip_prefix(from.as_str())
                        .and_then(|r| r.strip_prefix('/'))
                        .map(|r| format!("{}/{r}", to.as_str()))
                };
                new.and_then(|n| VaultPath::new(&n).ok()).map(|n| (*id, n))
            })
            .collect();
        let mut old_paths = Vec::new();
        for (id, new_path) in moved {
            if let Some(d) = self.docs.get_mut(&id) {
                old_paths.push(d.path.clone());
                d.path = new_path;
            }
        }
        // D358: recovery snapshots are keyed by path; a rename discards the old path's snapshot
        // so a restart cannot offer the renamed note (or a deleted duplicate) under the old name.
        for old_path in old_paths {
            self.discard_recovery_of(&old_path);
        }
        for path in &report.edited {
            // Edited paths are pre-rename paths: an edited note inside a renamed folder now
            // lives under `to`, exactly as in the moved-documents mapping above.
            let target = if path.as_str() == from.as_str() {
                to.clone()
            } else if let Some(rest) = path
                .as_str()
                .strip_prefix(from.as_str())
                .and_then(|r| r.strip_prefix('/'))
            {
                VaultPath::new(&format!("{}/{rest}", to.as_str())).unwrap_or_else(|_| path.clone())
            } else {
                path.clone()
            };
            if let Some(id) = self
                .docs
                .iter()
                .find(|(_, d)| d.path == target)
                .map(|(id, _)| *id)
                && let Err(error) = self.reload_doc(id)
            {
                self.note_failure("document reload", &error);
            }
        }
        let mut changes: Vec<IndexChange> = vec![IndexChange::Remove(from.as_str().to_string())];
        changes.push(IndexChange::Upsert(to.as_str().to_string()));
        changes.extend(
            report
                .edited
                .iter()
                .map(|p| IndexChange::Upsert(p.as_str().to_string())),
        );
        if let Err(error) = self.index.update(&changes) {
            self.note_failure("index update", &error);
        }
        if let Err(error) = self.index.reconcile() {
            self.note_failure("index reconcile", &error);
        }
        self.emit(SessionEvent::BulkApplied(BulkKind::Rename {
            from: from.clone(),
            to: to.clone(),
            edited: report.edited.clone(),
        }));
        Ok(report)
    }

    fn restore(&mut self, view: ViewId, commit: &CommitId) -> Result<Applied, WorkspaceError> {
        let doc = self
            .document_of(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let path = self
            .docs
            .get(&doc)
            .map(|d| d.path.clone())
            .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
        let result = match self.vcs.as_mut() {
            Some(v) => v.restore_content(commit, &path),
            None => {
                return Err(self
                    .vcs_disabled_reason
                    .clone()
                    .map(WorkspaceError::Vcs)
                    .unwrap_or_else(|| {
                        WorkspaceError::Unknown("the vault is not in a git repository".to_string())
                    }));
            }
        };
        let bytes = result.map_err(|error| self.vcs_error(error))?;
        // Never transcode historical bytes into a live document (REQ-BUF-3).
        let text = String::from_utf8(bytes).map_err(|error| {
            WorkspaceError::Open(OpenError::NotUtf8 {
                valid_up_to: error.utf8_error().valid_up_to(),
            })
        })?;
        let applied = {
            let d = self
                .docs
                .get_mut(&doc)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            let old = d.editor.text();
            let (range, insert) = replace_all_minimal(&old, &text);
            let sels = d.editor.selections().to_vec();
            d.editor
                .apply(Transaction {
                    changes: vec![Change { range, insert }],
                    selection_before: sels.clone(),
                    selection_after: sels,
                    origin: Origin::Command,
                })
                .map_err(WorkspaceError::Editor)?
        };
        self.after_apply(doc, Some(view), &applied);
        self.emit(SessionEvent::BulkApplied(BulkKind::Restore { path }));
        Ok(applied)
    }

    fn open_daily_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError> {
        let now = self.clock.now();
        let date = date.unwrap_or(now.date);
        let path = daily_note_path(&self.options.daily, date).map_err(WorkspaceError::Vault)?;
        self.open_dated_note(window, path, now)
    }

    fn open_neighbour_daily_note(
        &mut self,
        window: WindowId,
        from: CivilDate,
        direction: DayDirection,
    ) -> Result<Option<OpenedNote>, WorkspaceError> {
        let existing: Vec<VaultPath> = self
            .vault
            .list()
            .map_err(WorkspaceError::Vault)?
            .into_iter()
            .map(|e| e.path)
            .collect();
        let Some(path) = neighbour_daily_note(&self.options.daily, &existing, from, direction)
        else {
            return Ok(None);
        };
        let id = self.load_doc(&path)?;
        Ok(Some(self.open_view_of(window, id, path)?))
    }

    fn open_weekly_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError> {
        let now = self.clock.now();
        let date = date.unwrap_or(now.date);
        let path = weekly_note_path(date).map_err(WorkspaceError::Vault)?;
        self.open_dated_note(window, path, now)
    }

    fn open_monthly_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError> {
        let now = self.clock.now();
        let date = date.unwrap_or(now.date);
        let path = monthly_note_path(date).map_err(WorkspaceError::Vault)?;
        self.open_dated_note(window, path, now)
    }

    fn template_folder(&self) -> String {
        let configured = self.options.template_folder.trim_matches('/');
        let has_note = |folder: &str| {
            std::fs::read_dir(self.root.join(folder)).is_ok_and(|entries| {
                entries.flatten().any(|e| {
                    e.path().is_file()
                        && e.file_name()
                            .to_string_lossy()
                            .to_lowercase()
                            .ends_with(".md")
                })
            })
        };
        if configured == crate::contract::DEFAULT_TEMPLATE_FOLDER.trim_matches('/')
            && !has_note(configured)
            && has_note(crate::contract::FALLBACK_TEMPLATE_FOLDER)
        {
            return crate::contract::FALLBACK_TEMPLATE_FOLDER.to_string();
        }
        configured.to_string()
    }

    fn templates(&self) -> Result<Vec<VaultPath>, WorkspaceError> {
        let resolved = self.template_folder();
        let folder = resolved.as_str();
        let dir = self.root.join(folder);
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(e)),
        };
        let mut out: Vec<VaultPath> = entries
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.to_lowercase().ends_with(".md"))
            .filter_map(|n| VaultPath::new(&format!("{folder}/{n}")).ok())
            .collect();
        out.sort();
        Ok(out)
    }

    fn insert_template(
        &mut self,
        view: ViewId,
        template: &VaultPath,
    ) -> Result<Applied, WorkspaceError> {
        let doc = self
            .document_of(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let (path, note_text) = {
            let d = self
                .docs
                .get(&doc)
                .ok_or_else(|| WorkspaceError::Unknown("no such document".to_string()))?;
            (d.path.clone(), d.editor.text())
        };
        let raw = self.template_text(template)?;
        let expanded = expand_template(
            &raw,
            &TemplateContext {
                title: stem(&path),
                now: self.clock.now(),
            },
        );
        let caret = self
            .view_selections(view)
            .first()
            .map_or(0, |s| s.range().end)
            .min(note_text.len());
        let body: String = match frontmatter_end(&expanded) {
            Some(end) => expanded[end..].to_string(),
            None => expanded.clone(),
        };
        let mut changes: Vec<Change> = merge_template_frontmatter(&note_text, &expanded)
            .into_iter()
            .map(|(range, insert)| Change { range, insert })
            .collect();
        let added: usize = changes.iter().map(|c| c.insert.len()).sum();
        changes.push(Change {
            range: caret..caret,
            insert: body.clone(),
        });
        changes.sort_by_key(|c| (c.range.start, c.range.end));
        let selections = self.view_selections(view);
        let after = Selection::caret(caret + added + body.len());
        let tx = Transaction {
            changes,
            selection_before: selections,
            selection_after: vec![after],
            origin: Origin::Command,
        };
        self.apply(view, tx)
    }

    fn new_note_from_template(
        &mut self,
        window: WindowId,
        path: &VaultPath,
        template: &VaultPath,
    ) -> Result<OpenedNote, WorkspaceError> {
        let raw = self.template_text(template)?;
        let text = expand_template(
            &raw,
            &TemplateContext {
                title: stem(path),
                now: self.clock.now(),
            },
        );
        self.new_note(window, path, &text)
    }

    fn index(&self) -> &dyn Index {
        self.index.as_ref()
    }

    fn list_files(&self) -> Result<Vec<FileEntry>, WorkspaceError> {
        self.vault.list().map_err(WorkspaceError::Vault)
    }

    fn read_file(&self, path: &VaultPath) -> Result<NoteFile, WorkspaceError> {
        self.vault.read(path).map_err(WorkspaceError::Vault)
    }

    fn saved_view_files(&self) -> Result<Vec<crate::contract::SavedViewFile>, WorkspaceError> {
        // Read directly, like the index's own walk: `.regolith/` is skipped by the index, and the views are tracked
        // files the user may edit outside the app (REQ-TASK-5).
        let dir = self.root.join(".regolith").join("views");
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(WorkspaceError::Io(format!("{}: {e}", dir.display()))),
        };
        let mut files = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") || !path.is_file() {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            files.push(crate::contract::SavedViewFile {
                name: name.to_string(),
                text,
            });
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(files)
    }

    fn resolve_link(&self, from: &VaultPath, target: &str) -> Resolution {
        regolith_markdown_vault_core::resolve_wikilink(&*self.vault, from, target)
    }

    fn link_candidates(&self) -> Vec<regolith_markdown_vault_core::LinkCandidate> {
        self.vault.link_candidates().unwrap_or_default()
    }

    fn has_vcs(&self) -> bool {
        self.vcs.is_some()
    }

    fn vcs_unavailable_reason(&self) -> Option<&VcsError> {
        self.vcs_disabled_reason.as_ref()
    }

    fn snapshots(&mut self) -> Result<Vec<regolith_markdown_vcs::Snapshot>, WorkspaceError> {
        let Some(vcs) = self.vcs.as_mut() else {
            return Ok(Vec::new());
        };
        match vcs.snapshots() {
            Ok(snapshots) => Ok(snapshots),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    fn note_history(
        &mut self,
        path: &VaultPath,
    ) -> Result<Vec<regolith_markdown_vcs::HistoryEntry>, WorkspaceError> {
        let Some(vcs) = self.vcs.as_mut() else {
            return Ok(Vec::new());
        };
        match vcs.note_history(path) {
            Ok(history) => Ok(history),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    fn file_at(
        &mut self,
        commit: &CommitId,
        path: &VaultPath,
    ) -> Result<Option<Vec<u8>>, WorkspaceError> {
        let Some(vcs) = self.vcs.as_mut() else {
            return Ok(None);
        };
        match vcs.file_at(commit, path) {
            Ok(file) => Ok(file),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    fn changed_between(
        &mut self,
        from: Option<&CommitId>,
        to: &CommitId,
    ) -> Result<Vec<VaultPath>, WorkspaceError> {
        let Some(vcs) = self.vcs.as_ref() else {
            return Ok(Vec::new());
        };
        match vcs.changed_between(from, to) {
            Ok(paths) => Ok(paths),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    fn ensure_excluded(&mut self, patterns: &[&str]) -> Result<bool, WorkspaceError> {
        let Some(vcs) = self.vcs.as_mut() else {
            return Ok(false);
        };
        match vcs.ensure_excluded(patterns) {
            Ok(changed) => Ok(changed),
            Err(error) => Err(self.vcs_error(error)),
        }
    }

    fn save_layout(&mut self, layout: &VaultLayout) -> Result<(), WorkspaceError> {
        let path = VaultPath::new(".regolith/state.toml").map_err(WorkspaceError::Vault)?;
        let text = crate::layout::to_toml(layout);
        let expected = self.vault.read(&path).ok().map(|n| n.fingerprint);
        // Exclusion is best-effort: a refusal disables Git and is published by the session, but it must
        // never prevent the local state from being written.
        let _ = self.ensure_excluded(&PRIVATE_FILES);
        match self
            .vault
            .save(&path, text.as_bytes(), expected.as_ref())
            .map_err(WorkspaceError::Vault)?
        {
            SaveOutcome::Saved(_) => Ok(()),
            SaveOutcome::Conflict { .. } => Err(WorkspaceError::Layout(
                "the layout file changed while it was being written".to_string(),
            )),
        }
    }

    fn stage_document(&self, doc: DocumentId) -> Option<(Stager, Vec<u8>)> {
        let doc = self.docs.get(&doc)?;
        if !doc.editor.is_dirty() || doc.unsaved_new {
            return None;
        }
        Some((self.vault.stager(&doc.path)?, doc.editor.to_bytes()))
    }

    fn stage_layout(&self, layout: &VaultLayout) -> Option<(Stager, Vec<u8>)> {
        let path = VaultPath::new(".regolith/state.toml").ok()?;
        let bytes = crate::layout::to_toml(layout).into_bytes();
        Some((self.vault.stager(&path)?, bytes))
    }

    fn offer_staged(&mut self, staged: Staged) {
        self.vault.offer_staged(staged);
    }

    fn load_layout(&self) -> Result<Option<VaultLayout>, WorkspaceError> {
        let path = VaultPath::new(".regolith/state.toml").map_err(WorkspaceError::Vault)?;
        match self.vault.read(&path) {
            Ok(note) => crate::layout::from_toml(&String::from_utf8_lossy(&note.bytes)).map(Some),
            Err(VaultError::NotFound(_)) => Ok(None),
            Err(e) => Err(WorkspaceError::Vault(e)),
        }
    }
}

/// Write `bytes` to `target` through a synced temporary file in the same directory, then rename
/// over the target and sync the directory (where the platform allows), so a crash cannot leave a
/// truncated file at `target`.
pub(crate) fn write_synced_rename(temp: &Path, target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(temp, target)?;
    // D294: aligned with D291/F11 — the rename has landed, so a folder-sync failure
    // warns instead of reporting a failed write whose bytes are already on disk.
    #[cfg(unix)]
    {
        // A bare filename's parent is `""`: sync `"."` for it (J, D349) instead of
        // skipping the folder sync — unreachable from today's callers, correct anyway.
        let dir = target
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let Err(e) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
            regolith_markdown_vault_core::warn::emit(&format!(
                "warning: saved {} but syncing its folder failed ({e}); the file is on disk",
                target.display()
            ));
        }
    }
    Ok(())
}

/// The per-vault history answer, `.regolith/history.toml` (D268). A flat file of three keys, kept
/// separate from `state.toml` because the app rewrites that file whole and a second writer would
/// lose the other's keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HistoryFile {
    /// Whether the turn-on card has been answered (either way).
    asked: bool,
    /// Whether the answer was **Not now**.
    declined: bool,
    /// Unix seconds of the last thinning run; `0` means never.
    last_thinned_secs: i64,
}

impl HistoryFile {
    fn path(root: &Path) -> PathBuf {
        root.join(".regolith").join("history.toml")
    }

    /// Read the file, tolerating absence and unknown keys: a file from a newer version is not an
    /// error, and no answer at all is the default.
    fn read(root: &Path) -> HistoryFile {
        let Ok(text) = std::fs::read_to_string(Self::path(root)) else {
            return HistoryFile::default();
        };
        let mut file = HistoryFile::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "asked" => file.asked = value.trim() == "true",
                "declined" => file.declined = value.trim() == "true",
                "last_thinned_secs" => {
                    file.last_thinned_secs = value.trim().parse().unwrap_or(0);
                }
                _ => {}
            }
        }
        file
    }

    /// Write the file atomically, so a crash leaves either the old answer or the new one.
    fn write(&self, root: &Path) -> std::io::Result<()> {
        let dir = root.join(".regolith");
        std::fs::create_dir_all(&dir)?;
        let text = format!(
            "asked = {}\ndeclined = {}\nlast_thinned_secs = {}\n",
            self.asked, self.declined, self.last_thinned_secs
        );
        let temp = dir.join("history.toml.tmp");
        write_synced_rename(&temp, &dir.join("history.toml"), text.as_bytes())
    }
}

/// The answer recorded for this vault: `(asked, declined)`.
fn read_history_flags(root: &Path) -> (bool, bool) {
    let file = HistoryFile::read(root);
    (file.asked, file.declined)
}

fn write_history_flags(root: &Path, asked: bool, declined: bool) -> std::io::Result<()> {
    let mut file = HistoryFile::read(root);
    file.asked = asked;
    file.declined = declined;
    file.write(root)
}

fn read_last_thinned(root: &Path) -> Option<i64> {
    let file = HistoryFile::read(root);
    (file.last_thinned_secs > 0).then_some(file.last_thinned_secs)
}

fn write_last_thinned(root: &Path, secs: i64) -> std::io::Result<()> {
    let mut file = HistoryFile::read(root);
    file.last_thinned_secs = secs;
    file.write(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn fs_source_skips_dangling_and_directory_symlinks() {
        use regolith_markdown_testkit::tempdir::scratch_root;
        use std::os::unix::fs::symlink;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = scratch_root().join(format!(
            "regolith-fs-source-test-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(base.join("sub")).expect("create fixture dirs");
        std::fs::write(base.join("real.md"), "# real\n").expect("write real note");
        std::fs::write(base.join("sub/inner.md"), "# inner\n").expect("write inner note");
        symlink(base.join("sub"), base.join("dirlink")).expect("link to a folder");
        symlink("missing-target.md", base.join("dangling.md")).expect("dangling link");
        symlink(base.join("real.md"), base.join("filelink.md")).expect("link to a file");
        let source = FsSource::new(base.clone(), Vec::new(), None);
        let files = source.files().expect("walk the fixture vault");
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["filelink.md", "real.md", "sub/inner.md"],
            "dangling and directory links are skipped, never listed as files"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn frontmatter_ends_after_the_closing_line() {
        assert_eq!(frontmatter_end("---\na: 1\n---\nbody"), Some(13));
        assert_eq!(frontmatter_end("no front"), None);
        assert_eq!(frontmatter_end("---\nunclosed\n"), None);
    }

    #[test]
    fn offsets_follow_deltas() {
        use regolith_markdown_editor_core::EditDelta;
        let d = [EditDelta {
            range: 0..0,
            new_len: 3,
        }];
        assert_eq!(map_offset(&d, 12), 15);
        assert_eq!(map_offset(&d, 0), 3);
    }

    #[test]
    fn minimal_replacement_trims() {
        assert_eq!(
            replace_all_minimal("abcdef", "abXef"),
            (2..4, "X".to_string())
        );
    }

    /// D268 §9: compaction uses git's own thresholds and grace, never an immediate prune.
    /// The command is built by `vcs` (N6), so this pins the actual spawn's arguments rather
    /// than a local copy of them.
    #[test]
    fn gc_uses_auto_and_never_prunes_now() {
        let cmd = regolith_markdown_vcs::maintenance_gc_command(
            std::path::Path::new("git"),
            std::path::Path::new("repo"),
        )
        .expect("the maintenance command builds");
        let args: Vec<String> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        for expected in ["gc", "--auto", "--quiet"] {
            assert!(
                args.iter().any(|arg| arg == expected),
                "{expected} in {args:?}"
            );
        }
        assert!(
            !args.iter().any(|arg| arg.contains("prune")),
            "never an immediate prune: {args:?}"
        );
    }
}
