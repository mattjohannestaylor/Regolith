//! The `workspace` interface contract (task G0-5; REQ-WIN-1 to REQ-WIN-10, REQ-DAILY-1 to 3,
//! REQ-TPL-1 and 3, and the session-level parts of REQ-VLT-5 and REQ-VLT-7). A compiling sketch;
//! prose and rationale are in `docs/code_documentation/interfaces/workspace.md`.
//!
//! `workspace` is the headless middle layer between the cores and the windows. One process holds
//! any number of vaults (a [`Workspace`]); each open vault has one [`Session`] that owns everything
//! with a cost or a risk (vault model, watcher, index, git service, documents); each window is only
//! a presentation of a session (REQ-WIN-1). A **document** is per file per session and is shared by
//! every view, tab and window that shows the file; caret and scroll are per **view** (REQ-WIN-2).
//!
//! Nothing here opens a window or draws anything. "Window" means a handle with a focus state, a
//! list of views and a layout; `app-ui` attaches real toolkit windows to those handles.
//!
//! `workspace` may depend on `vault-core`, `editor-core`, `index` and `vcs` (section 4.2). The
//! text-buffer types that appear in its signatures (`Transaction`, `Applied`, `Version`,
//! `Selection`) come from the `editor-core` re-export (D49).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use regolith_markdown_editor_core::{
    Applied, Editor, EditorError, EditorMode, OpenError, Selection, Transaction, Version,
};
use regolith_markdown_index::Index;
use regolith_markdown_media::BatchOp;
use regolith_markdown_vault_core::{
    CivilDate, CivilDateTime, DailySettings, DayDirection, FileEntry, Fingerprint, LinkCandidate,
    NoteFile, RecoveryEntry, RenamePlan, RenameReport, Resolution, Staged, Stager, VaultError,
    VaultOptions, VaultPath,
};
use regolith_markdown_vcs::{
    CommitId, HistoryEntry, Snapshot, SnapshotTrigger, VcsError, VcsOptions,
};

// ---- identifiers ----------------------------------------------------------------------------------

/// A vault session. Identifiers are never reused within one process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// A window. Unique across the whole workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// A document: one open file in one session. Unique across the whole workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub u64);

/// A view: one tab or pane showing one document in one window. Unique across the whole workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(pub u64);

/// The position of an event in a session's event stream. Starts at 0 (nothing yet) and grows by one
/// per event, so every window that reads the stream sees the same events in the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct EventSeq(pub u64);

// ---- errors ---------------------------------------------------------------------------------------

/// Why a workspace operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceError {
    /// A vault operation failed.
    Vault(VaultError),
    /// A history operation failed.
    Vcs(VcsError),
    /// An editor operation failed (for example a transaction outside the text).
    Editor(EditorError),
    /// The file is not valid UTF-8 and cannot become a document (REQ-BUF-3).
    Open(OpenError),
    /// No such session, window, document or view (closed, or never existed).
    Unknown(String),
    /// The operation would overwrite unsaved changes in these documents; nothing was done `[A]`.
    DirtyDocuments(Vec<VaultPath>),
    /// A setting or real-disk vault root is not allowed, such as a template folder inside `.obsidian/`
    /// (REQ-TPL-1) or a network/device/reparse vault root (REQ-OFF-1).
    InvalidSetting(String),
    /// `state.toml` could not be read or written, or is not valid.
    Layout(String),
    /// The single-instance endpoint could not be created or reached (REQ-WIN-4).
    Ipc(String),
    /// A file or directory outside the vault could not be read or written.
    Io(String),
}

// ---- the process: settings, clock, vaults, windows ---------------------------------------------

/// A source of the local date and time (REQ-DAILY-2, REQ-TPL-5). "Today" is asked for each time a
/// command runs and is never cached, so midnight rollover and time zone changes behave.
pub trait Clock: Send + Sync {
    /// The current local date and time.
    fn now(&self) -> CivilDateTime;
}

/// Settings of the whole process.
#[derive(Clone)]
pub struct WorkspaceOptions {
    /// The application's state directory: the recent-vault list lives here, never inside a vault
    /// (REQ-WIN-6). Created on first write. Tests pass a temporary directory.
    pub state_dir: PathBuf,
    /// The application's cache directory: vault extract/index caches and temporary VCS index files
    /// live here (owner, 2026-12-24), so vault metadata is never written into a user's vault.
    pub cache_dir: PathBuf,
    /// Folder holding temporary copies of the developer test vault. A vault opened from here is
    /// never added to the recent list; `None` when the caller makes no temporary vaults.
    pub transient_vaults_dir: Option<PathBuf>,
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// This device's name, for git snapshot refs.
    pub device: String,
}

/// Settings of one vault session. Everything has a default; none of it is written to the vault by
/// opening it (REQ-VLT-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionOptions {
    /// What the vault sees.
    pub vault: VaultOptions,
    /// Daily-note settings (REQ-DAILY-1).
    pub daily: DailySettings,
    /// The template for new daily notes, relative to the vault, if any.
    pub daily_template: Option<VaultPath>,
    /// The template folder (REQ-TPL-1), relative to the vault. Default `.regolith/templates`.
    /// A folder at or below `.obsidian` is refused with `InvalidSetting` `[A]`.
    pub template_folder: String,
    /// Version history and its two timers (D268). A vault is in git only when this is on and
    /// `<vault>/.git` exists; a repository above the vault is never adopted.
    pub history: HistoryOptions,
    /// Text extraction for search (Media-8): a snapshot taken at vault open, feeding the
    /// session's extract queue. OCR stays off until the user opts in (REQ-OCR-3).
    pub extract: ExtractSettings,
    /// How long all windows of the vault must be unfocused before the blur save fires, in
    /// milliseconds (REQ-WIN-9). Default 500 `[A]`.
    pub blur_debounce_ms: u64,
}

/// Version history settings (D268), stored as `history.*` in `settings.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryOptions {
    /// Version history is on for this vault.
    pub enabled: bool,
    /// Whether Regolith may use git at all (D268 §7): create a repository at the vault root, or
    /// do not use git.
    pub repository: RepositoryChoice,
    /// Make versions automatically and on demand.
    pub versions: bool,
    /// A save takes a version with it: the commit follows the save system. Default `true`.
    pub sync_saves: bool,
    /// Take automatic saves.
    pub saves: bool,
    /// Most often one automatic save may be taken while editing, in milliseconds. 30,000: the chain
    /// advances at most twice a minute, and the newest state is never older than it.
    pub save_throttle_ms: u64,
    /// How long without an edit before a version is committed, in milliseconds. 600,000 (ten
    /// minutes); the timer resets on every edit.
    pub version_idle_ms: u64,
}

impl Default for HistoryOptions {
    fn default() -> Self {
        HistoryOptions {
            enabled: true,
            repository: RepositoryChoice::Create,
            versions: true,
            sync_saves: true,
            saves: true,
            save_throttle_ms: 30_000,
            version_idle_ms: 600_000,
        }
    }
}

/// Extraction settings (Media-8), mirroring the window's OCR settings: whether OCR runs at
/// all, the languages to recognize, and the two `ocrs` model files. There is no language
/// choice in the product yet, so `languages` holds the one language the engines claim when
/// OCR is enabled; empty means the loaded engine's own list is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractSettings {
    /// OCR runs only when enabled, both models load, and a language is chosen (REQ-OCR-3).
    /// A PDF's own text layer is read either way.
    pub ocr_enabled: bool,
    /// Languages to recognize, as BCP-47 primary tags. Empty means the loaded engine's list.
    pub languages: Vec<String>,
    /// The detection model file, when configured.
    pub detection_model: Option<PathBuf>,
    /// The recognition model file, when configured.
    pub recognition_model: Option<PathBuf>,
    /// Largest total size of the vault's extract cache, in bytes; oldest entries are evicted
    /// at open over the cap (Media 2). `0` means unbounded.
    pub cache_max_bytes: u64,
}

impl Default for ExtractSettings {
    fn default() -> Self {
        ExtractSettings {
            ocr_enabled: false,
            languages: vec!["en".to_string()],
            detection_model: None,
            recognition_model: None,
            cache_max_bytes: regolith_markdown_extract::DEFAULT_CACHE_MAX_BYTES,
        }
    }
}

/// D268 §7's repository choice: create a repository inside the vault, or do not use git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepositoryChoice {
    /// Create one at the vault root when history is turned on (after the ask).
    Create,
    /// Never create one and do not use an existing one.
    None,
}

/// The default template folder (REQ-TPL-1).
pub const DEFAULT_TEMPLATE_FOLDER: &str = ".regolith/templates";

/// The folder read instead of the default one when the default holds no note (D260, SURF-1): the
/// `Templates/` folder most vaults already have. A configured folder is never replaced.
pub const FALLBACK_TEMPLATE_FOLDER: &str = "Templates";

impl Default for SessionOptions {
    fn default() -> Self {
        SessionOptions {
            vault: VaultOptions::default(),
            daily: DailySettings::default(),
            daily_template: None,
            template_folder: DEFAULT_TEMPLATE_FOLDER.to_string(),
            history: HistoryOptions::default(),
            extract: ExtractSettings::default(),
            blur_debounce_ms: 500,
        }
    }
}

/// A window handle returned when a vault is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedWindow {
    /// The session.
    pub session: SessionId,
    /// The window.
    pub window: WindowId,
    /// The session was created by this call; `false` means the vault was already open and its
    /// watcher, index and git service are shared (REQ-WIN-1, REQ-WIN-10).
    pub created_session: bool,
}

/// What a request from a second launch did (REQ-WIN-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchOutcome {
    /// The session the request ended up in.
    pub session: SessionId,
    /// The window that was focused or opened.
    pub window: WindowId,
    /// The vault was not open before; a session was created.
    pub created_session: bool,
    /// An existing window was focused; no new window was made.
    pub focused_existing: bool,
}

/// A request to open a vault, from a second launch or from the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchRequest {
    /// The vault, as a canonical path. `None` means "just bring the application forward".
    pub vault: Option<PathBuf>,
    /// Open another window even if the vault is already shown in one. Without it, the most recently
    /// focused window of an open vault is focused `[A]`.
    pub new_window: bool,
    /// A note to make the active tab once the vault is showing (D250): the file a launch named, as an
    /// absolute path. `None` when the launch named a folder or nothing.
    pub note: Option<PathBuf>,
    /// The launch named loose files and no vault (D279): the files are Markdown files with no
    /// `.regolith/`/`.obsidian/` marker above them, and the running window opens one editable tab per
    /// file (REQ-WIN-12). The workspace must refuse this; no session, recent entry or `.regolith`
    /// folder is ever made for a loose file.
    pub loose: bool,
    /// The files a positional argument list named, in argument order (D279). For a loose launch this
    /// is every file to open and the first is focused. For a vault launch they are further notes to
    /// open after [`LaunchRequest::note`], so `%F` opens one tab per file either way.
    pub files: Vec<PathBuf>,
    /// The launch asked for the built-in test vault (`--test-vault` or File → Open test vault) with
    /// no vault path (owner bug fix, 2026-12-24): the window resolves this to a temporary copy under
    /// `<Data>/Cache/test-vaults` before the request reaches the workspace, which has no source
    /// tree to copy. The workspace must refuse an unresolved request, like [`loose`].
    pub test_vault: bool,
}

/// One entry of the recent-vault list (D251): the canonical root and when it was last opened.
/// `last_opened` is `None` for an entry written before dates were recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentVault {
    /// The vault's canonical root.
    pub root: PathBuf,
    /// When the vault was last opened, by the workspace clock.
    pub last_opened: Option<CivilDateTime>,
}

/// What the user chose when closing the last view of a dirty document (REQ-WIN-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsavedChoice {
    /// Save the changes, then close.
    Save,
    /// Discard the changes, then close. The recovery snapshot of the document is removed.
    Discard,
}

/// What closing a window did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowClosed {
    /// The window is gone. `session_released` is `true` when it was the vault's last window: the
    /// session, its watcher, its index and its memory were released (REQ-WIN-1, REQ-WIN-10).
    Closed {
        /// The vault's session was released.
        session_released: bool,
    },
    /// Nothing was closed: these documents are dirty and this window holds their last view. Call
    /// again with a choice, or leave the window open.
    NeedsDecision {
        /// The documents that would lose unsaved changes.
        documents: Vec<DocumentId>,
    },
}

/// Resource counts for the whole process. They count live objects, not memory; the memory budget of
/// AC-WIN-3 is measured by a benchmark (7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceStats {
    /// Open vault sessions.
    pub sessions: usize,
    /// Open windows.
    pub windows: usize,
    /// Running file watchers. One per session, never more.
    pub watchers: usize,
    /// Live indexes. One per session, never more.
    pub indexes: usize,
}

/// The process-level object (REQ-WIN-1 to REQ-WIN-7).
pub trait Workspace {
    /// Open the vault at `root`, in a new window. If the vault is already open the new window joins
    /// its session: no second watcher, index or git service (REQ-WIN-1, REQ-WIN-10). Opening
    /// creates nothing in the vault (REQ-VLT-1) and records the vault as recent in the state directory.
    /// Two spellings of one directory (a symlink, a trailing slash) are one vault.
    fn open_vault(
        &mut self,
        root: &Path,
        options: &SessionOptions,
    ) -> Result<OpenedWindow, WorkspaceError>;

    /// Open another window on an open session (REQ-WIN-5).
    fn new_window(&mut self, session: SessionId) -> Result<WindowId, WorkspaceError>;

    /// Show another vault in an existing window: the window leaves its session and joins the vault's
    /// (REQ-WIN-5). Fails with `DirtyDocuments` if the window holds the last view of a dirty document;
    /// the caller closes those views first.
    fn open_vault_in_window(
        &mut self,
        window: WindowId,
        root: &Path,
        options: &SessionOptions,
    ) -> Result<OpenedWindow, WorkspaceError>;

    /// Close a window (REQ-WIN-3). A dirty document that is also open in another window does not
    /// prompt. With `choice` `None`, the last view of a dirty document returns `NeedsDecision`.
    fn close_window(
        &mut self,
        window: WindowId,
        choice: Option<UnsavedChoice>,
    ) -> Result<WindowClosed, WorkspaceError>;

    /// The last non-fatal VCS error raised while releasing a session. A final snapshot can refuse
    /// under the offline policy just before the session is dropped; closing still succeeds, but the
    /// reason stays observable here (REQ-OFF-1 / D186).
    fn last_vcs_error(&self) -> Option<&VcsError>;

    /// Move a tab to a new window of the same session (REQ-WIN-5). The document is not reloaded, so
    /// undo history and dirty state go with it. The view keeps its caret and scroll.
    fn move_tab_to_new_window(
        &mut self,
        view: ViewId,
    ) -> Result<(WindowId, ViewId), WorkspaceError>;

    /// Move a tab to an existing window of the same session (REQ-WIN-5).
    fn move_tab_to_window(
        &mut self,
        view: ViewId,
        window: WindowId,
    ) -> Result<ViewId, WorkspaceError>;

    /// Handle a request from a second launch (REQ-WIN-4): open the vault if needed, then focus its
    /// window or open one. `history` is the caller's global Version history preference (settings):
    /// a session created here is opened with it rather than with compiled-in defaults, and an
    /// existing session has it applied, so a second launch can never enable git against an
    /// explicit "off" or "Don't use git" choice.
    fn handle_launch(
        &mut self,
        request: &LaunchRequest,
        history: &HistoryOptions,
    ) -> Result<LaunchOutcome, WorkspaceError>;

    /// The open sessions.
    fn sessions(&self) -> Vec<SessionId>;

    /// The session a window belongs to.
    fn session_of(&self, window: WindowId) -> Option<SessionId>;

    /// A session.
    fn session(&self, id: SessionId) -> Option<&dyn Session>;

    /// A session, for changes.
    fn session_mut(&mut self, id: SessionId) -> Option<&mut dyn Session>;

    /// Resource counts (REQ-WIN-10).
    fn stats(&self) -> WorkspaceStats;

    /// Recent vaults, most recent first, canonical paths, no duplicates (REQ-WIN-6). Read from the
    /// state directory, so a new `Workspace` with the same state directory sees them.
    fn recent_vaults(&self) -> Vec<PathBuf>;

    /// The recent-vault list with each vault's last-opened time, most recent first (D251). The same
    /// order and roots as [`Workspace::recent_vaults`].
    fn recent_vault_entries(&self) -> Vec<RecentVault>;

    /// Remove a vault from the recent list.
    fn forget_recent(&mut self, root: &Path) -> Result<(), WorkspaceError>;
}

// ---- documents and views ------------------------------------------------------------------------

/// What is known about a document (section 4.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentInfo {
    /// The document.
    pub id: DocumentId,
    /// Its path now. A rename changes this and keeps `id`.
    pub path: VaultPath,
    /// The buffer version.
    pub version: Version,
    /// The text differs from the last saved or loaded text.
    pub dirty: bool,
    /// The note does not exist on disk yet: a new daily note or a new note whose first edit has not
    /// happened (REQ-DAILY-3).
    pub unsaved_new: bool,
    /// The buffer and the disk disagree and the merge failed; the user must choose (REQ-VLT-5).
    pub in_conflict: bool,
    /// The disk fingerprint last seen, `None` for a note not on disk.
    pub disk: Option<Fingerprint>,
    /// How many views show it, across all windows.
    pub views: usize,
}

/// What a save did (REQ-VLT-3, REQ-VLT-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveResult {
    /// The buffer was written.
    Saved,
    /// The file had changed on disk; the changes were merged into the buffer (one undoable step,
    /// `Origin::ExternalMerge`) and the merged text was written `[A]`.
    SavedAfterMerge,
    /// The buffer was clean: nothing was written (INV-NOWRITE).
    Unchanged,
    /// The merge failed. Nothing was written; the document is in conflict.
    Conflict,
}

/// The three sides of a conflict, for the side-by-side diff (REQ-VLT-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictView {
    /// The text as last saved or loaded.
    pub base: String,
    /// The buffer.
    pub mine: String,
    /// The file on disk.
    pub theirs: String,
}

/// A recovery snapshot on its way to the disk ([`Session::stage_recovery`]).
pub struct RecoveryCopy {
    pub(crate) doc: DocumentId,
    pub(crate) path: VaultPath,
    pub(crate) bytes: Vec<u8>,
    pub(crate) base: Option<Fingerprint>,
    /// What to write, and with what. Taken by the thread that writes it.
    pub work: Option<(Stager, Vec<u8>)>,
}

/// How the user resolves a conflict (REQ-VLT-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    /// Take the disk version; the buffer's changes are discarded.
    Reload,
    /// Write the buffer over the disk version.
    Overwrite,
    /// Write the buffer to this new path, then take the disk version `[A]`.
    SaveCopy(VaultPath),
}

/// A document opened through a command, with a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedNote {
    /// The document.
    pub doc: DocumentId,
    /// The view in the requested window. If the window already showed the document, that view.
    pub view: ViewId,
    /// The path.
    pub path: VaultPath,
}

/// What closing a view did (REQ-WIN-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewClosed {
    /// The view is gone. `document_released` is `true` when it was the document's last view.
    Closed {
        /// The document's memory was released.
        document_released: bool,
    },
    /// The view is the last one of a dirty document and no choice was given; nothing changed.
    NeedsDecision,
}

/// Something that happened in a session. Every window reads the same stream (4.5, REQ-WIN-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// A document's text changed through an edit, undo, redo or merge.
    DocumentChanged {
        /// The document.
        doc: DocumentId,
        /// Its version now.
        version: Version,
    },
    /// A document was written.
    DocumentSaved(DocumentId),
    /// A clean document was replaced silently from disk (REQ-VLT-5).
    DocumentReloaded(DocumentId),
    /// A dirty document was merged with a change from disk (REQ-VLT-5).
    DocumentMerged(DocumentId),
    /// A document is in conflict (REQ-VLT-5).
    DocumentConflict(DocumentId),
    /// A document's last view closed and it was released.
    DocumentReleased(DocumentId),
    /// A file changed on disk and no document shows it.
    FileChanged(VaultPath),
    /// A bulk operation was applied. One event for the whole operation (REQ-WIN-8).
    BulkApplied(BulkKind),
    /// A snapshot was requested by a trigger.
    SnapshotTaken {
        /// What triggered it.
        trigger: SnapshotTrigger,
        /// A new commit was made.
        created: bool,
    },
    /// A version was made (D268).
    VersionCreated {
        /// What asked for it.
        trigger: VersionTrigger,
        /// How many files the version changed.
        changed: usize,
    },
    /// A history operation was skipped or explained; the text is ready to show (D268).
    HistoryNotice(String),
    /// A maintenance run finished (D268 §9): the thinning figures, and whether the detached
    /// compaction was started. The window writes the two structured log lines; this is not shown
    /// to the user as a status message.
    HistoryMaintenance {
        /// Saves in the chain afterwards.
        kept: usize,
        /// Saves removed.
        dropped: usize,
        /// Saves kept because a version came from them.
        protected: usize,
        /// How long the thinning took.
        thin_ms: u64,
        /// A detached `git gc --auto` was started.
        compacted: bool,
        /// How long starting it took (not how long it runs).
        gc_ms: u64,
        /// Why it could not be started, when it could not.
        gc_error: Option<String>,
    },
    /// Git refused a repository under the offline policy (REQ-OFF-1, D185, D186). Note editing continues;
    /// windows show the reason instead of presenting an empty history as if Git were absent.
    VcsRefused(VcsError),
    /// An ordinary Git failure (broken repository, missing object, failed read or write) that must not
    /// be mistaken for "no history". The service stays enabled and note editing continues (D186).
    VcsFailed(VcsError),
    /// A background step the session asked for failed and the session carried on without it (an
    /// index reconcile or update, a document reload from disk, a recovery discard, or the
    /// last-thinned housekeeping write). The `operation` names the step and `message` is the
    /// failure as text. This is log evidence for the window, not a status message: the operation
    /// that asked for the step has already reported its own outcome, so nothing propagates.
    OperationFailed {
        /// The step that failed, in words ("index reconcile", "document reload", ...).
        operation: &'static str,
        /// The failure, as [`std::fmt::Debug`] text.
        message: String,
    },
}

/// Why a version was made (D268).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionTrigger {
    /// Ten minutes passed without an edit.
    Idle,
    /// The user pressed **Pin this version**.
    Pinned,
    /// The last window of the vault closed.
    Close,
    /// The save system asked for a version, because a save takes a version with it.
    Save,
}

/// What the History pane and the turn-on card should show (D268).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryState {
    /// Version history is on and the vault has its own repository.
    On,
    /// Version history is switched off.
    Off,
    /// The user has not been asked yet: there is no repository, or there is one that Regolith did not make.
    NeedsAsk,
    /// The user said **Not now** for this vault.
    Declined,
}

/// A bulk operation (REQ-WIN-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BulkKind {
    /// A rename or move with link updates (REQ-VLT-7).
    Rename {
        /// Old path.
        from: VaultPath,
        /// New path.
        to: VaultPath,
        /// Notes whose text was edited, not counting the renamed note itself.
        edited: Vec<VaultPath>,
    },
    /// A note was restored from history (REQ-GIT-6).
    Restore {
        /// The note.
        path: VaultPath,
    },
}

/// One vault's session: documents, views, events, bulk operations (REQ-WIN-1 to REQ-WIN-3,
/// REQ-WIN-8, REQ-WIN-9; REQ-VLT-5, REQ-VLT-7; REQ-DAILY; REQ-TPL).
pub trait Session {
    /// The vault root.
    fn root(&self) -> &Path;

    /// The windows showing this vault.
    fn windows(&self) -> Vec<WindowId>;

    /// Record that a window gained or lost focus at `now_ms` (any monotonic millisecond clock).
    /// Moving focus between windows of this vault changes nothing outwardly (REQ-WIN-9).
    fn window_focus_changed(&mut self, window: WindowId, focused: bool, now_ms: u64);

    /// Take the snapshots that are due at `now_ms` and report which triggers fired: `FocusLost` once
    /// every window has been unfocused for the debounce time, `Idle` when editing has gone on for the
    /// throttle (D268). Each trigger fires once per occasion. Without git, or with saves off, it
    /// returns an empty list and takes nothing.
    fn run_due_snapshots(&mut self, now_ms: u64) -> Result<Vec<SnapshotTrigger>, WorkspaceError>;

    /// Take the versions that are due at `now_ms`: one after `version_idle_ms` without an edit, with
    /// the timer reset by every edit (D268). Returns the trigger when one was made.
    fn run_due_versions(&mut self, now_ms: u64) -> Result<Vec<VersionTrigger>, WorkspaceError>;

    /// Make a version now, as the user asked, with an optional message (D268).
    fn pin_version(&mut self, message: Option<&str>) -> Result<CommitId, WorkspaceError>;

    /// Take a version when a save asked for one, so git history follows the save system. The
    /// version goes through the same path as every other version, so its snapshot, message and
    /// refusals are the usual ones. A timed call (autosave, `manual` `false`) is coalesced to one
    /// commit per `history.save_throttle_ms`; a manual call always commits. Does nothing and
    /// returns `None` when `history.sync_saves` is off, when `history.versions` is off, or when
    /// there is no Git service.
    fn sync_history(&mut self, manual: bool) -> Result<Option<CommitId>, WorkspaceError>;

    /// What the History pane and the turn-on card should show (D268).
    fn history_state(&self) -> HistoryState;

    /// Turn version history on: create a repository in the vault folder when there is none (D268).
    fn enable_history(&mut self) -> Result<(), WorkspaceError>;

    /// Apply new Version history settings from Settings without reopening the vault (D268). Turning
    /// it off detaches the service and never deletes `.git`.
    fn set_history_options(&mut self, history: HistoryOptions) -> Result<(), WorkspaceError>;

    /// Use these folders for the daily notes and templates made from now on, without reopening the vault. The
    /// same rules hold as when a vault is opened.
    fn set_folders(
        &mut self,
        daily: DailySettings,
        daily_template: Option<VaultPath>,
        template_folder: &str,
    ) -> Result<(), WorkspaceError>;

    /// Record that the user said **Not now**; the vault keeps working without history (D268).
    fn decline_history(&mut self) -> Result<(), WorkspaceError>;

    /// Thin old saves and, when any were dropped, hand the object store to `git gc --auto` (D268).
    /// `now_ms` is epoch milliseconds (wall clock): it is compared in seconds against the
    /// persisted last-thinning time and against snapshot commit times, unlike the monotonic
    /// readings the focus and snapshot timers take.
    fn run_history_maintenance(&mut self, now_ms: u64) -> Result<(), WorkspaceError>;

    // -- documents and views --

    /// The document for an existing note, opening it if needed. The same path always gives the same
    /// document (REQ-WIN-2). Opening a document writes nothing.
    fn open_document(&mut self, path: &VaultPath) -> Result<DocumentId, WorkspaceError>;

    /// A document's state.
    fn document(&self, id: DocumentId) -> Option<DocumentInfo>;

    /// All open documents, in the order they were opened.
    fn documents(&self) -> Vec<DocumentInfo>;

    /// Show a document in a window. Selections start at the start of the text; scroll at 0.
    fn attach_view(&mut self, window: WindowId, doc: DocumentId) -> Result<ViewId, WorkspaceError>;

    /// Close a view (REQ-WIN-3). Closing one of several views of a dirty document never prompts.
    fn close_view(
        &mut self,
        view: ViewId,
        choice: Option<UnsavedChoice>,
    ) -> Result<ViewClosed, WorkspaceError>;

    /// The views of a document.
    fn views_of(&self, doc: DocumentId) -> Vec<ViewId>;

    /// The document a view shows.
    fn document_of(&self, view: ViewId) -> Option<DocumentId>;

    /// The window a view is in.
    fn window_of(&self, view: ViewId) -> Option<WindowId>;

    /// The editor of a document, for reading text, decorations and the display map. Edits go through
    /// [`Session::apply`] so that every view is kept in step.
    fn editor(&self, doc: DocumentId) -> Option<&dyn Editor>;

    /// A view's selections. Per view, not per document (REQ-WIN-2).
    fn view_selections(&self, view: ViewId) -> Vec<Selection>;

    /// Set a view's selections.
    fn set_view_selections(&mut self, view: ViewId, selections: Vec<Selection>);

    /// A view's scroll position in pixels. Per view.
    fn view_scroll(&self, view: ViewId) -> f32;

    /// Set a view's scroll position.
    fn set_view_scroll(&mut self, view: ViewId, scroll: f32);

    /// Apply a transaction made in `view` to its document. Every other view of the document has its
    /// selections mapped through the change; the editing view gets the transaction's own
    /// `selection_after`. Publishes `DocumentChanged`. The first edit of an unsaved new note creates
    /// the file (REQ-DAILY-3).
    fn apply(&mut self, view: ViewId, tx: Transaction) -> Result<Applied, WorkspaceError>;

    /// Undo in the view's document. Undo history belongs to the document, not the view.
    fn undo(&mut self, view: ViewId) -> Result<Option<Applied>, WorkspaceError>;

    /// Redo in the view's document.
    fn redo(&mut self, view: ViewId) -> Result<Option<Applied>, WorkspaceError>;

    /// Set the display mode of a document's editor (REQ-ED-1); every view of it shows the new mode.
    fn set_mode(&mut self, doc: DocumentId, mode: EditorMode);

    /// Save a document. If the disk changed since it was last read, compare first (REQ-VLT-5): a clean
    /// buffer is simply replaced, a dirty one is merged three ways with the last saved text as base.
    /// A clean document writes nothing (INV-NOWRITE).
    fn save(&mut self, doc: DocumentId) -> Result<SaveResult, WorkspaceError>;

    // -- changes from outside --

    /// Read the vault's file events and bring documents up to date: a clean document reloads
    /// silently, a dirty one is merged or put in conflict (REQ-VLT-5). Returns how many events were
    /// published. Does not block; callers poll (the tests poll with a bound).
    fn pump(&mut self) -> usize;

    /// Apply changes already reported by an OS file watcher: `(vault path, removed)`. Same document
    /// reconciliation and index update as `pump`, without the full-vault scan (D191).
    fn pump_paths(&mut self, changes: &[(String, bool)]) -> usize;

    /// The events after `cursor`, oldest first, each with its position. A window keeps the position
    /// of the last event it saw. Every window sees the same events in the same order (REQ-WIN-8).
    fn events_after(&self, cursor: EventSeq) -> Vec<(EventSeq, SessionEvent)>;

    /// Record that `window` has consumed the stream through `cursor` (Vault D8): events every
    /// live window has passed may then be dropped, so the retained history stays bounded by
    /// the slowest live window's lag. Windows are registered by the workspace when they open
    /// (seeded at the latest sequence); advancing an unknown window records nothing, and
    /// pruning never drops an event a live window has not been recorded as passing.
    fn advance_event_cursor(&mut self, window: WindowId, cursor: EventSeq);

    /// The offline-policy refusal that disabled Git for this session (REQ-OFF-1), retained
    /// after its `VcsRefused` event has been consumed or pruned; `None` when Git was not
    /// refused by policy. A window adopting an existing session reports this instead of
    /// scanning event history, which pruning may already have dropped.
    fn vcs_disabled_reason(&self) -> Option<VcsError>;

    /// The sides of a document in conflict.
    fn conflict(&self, doc: DocumentId) -> Option<ConflictView>;

    /// Resolve a conflict (REQ-VLT-5).
    fn resolve_conflict(
        &mut self,
        doc: DocumentId,
        choice: ConflictChoice,
    ) -> Result<(), WorkspaceError>;

    /// Write a recovery snapshot of every dirty document (REQ-VLT-6). Per document: which window is
    /// closed makes no difference (REQ-WIN-3). Returns how many were written.
    fn flush_recovery(&mut self) -> Result<usize, WorkspaceError>;

    /// [`flush_recovery`](Self::flush_recovery) without waiting for the disk: what another thread has to write.
    /// Hand each result to [`keep_recovery`](Self::keep_recovery). A document whose copy cannot be written that
    /// way is written here.
    fn stage_recovery(&mut self) -> Result<Vec<RecoveryCopy>, WorkspaceError>;

    /// Move a finished copy into place. `Ok(false)`, and nothing is kept, when the document was saved, undone or
    /// closed while the copy was being written.
    fn keep_recovery(&mut self, copy: RecoveryCopy, staged: Staged)
    -> Result<bool, WorkspaceError>;

    /// Recovery snapshots waiting for the user.
    fn pending_recovery(&mut self) -> Result<Vec<RecoveryEntry>, WorkspaceError>;

    /// The snapshots an earlier run left because it ended before it saved (REQ-VLT-6, D360), without
    /// those whose text is already in the file. Saving a note never removes one of these; only
    /// [`Session::discard_recovery`] does.
    fn left_behind(&mut self) -> Result<Vec<RecoveryEntry>, WorkspaceError>;

    /// Remove one recovery snapshot, after its text was restored or the user let it go.
    fn discard_recovery(&mut self, id: u64) -> Result<(), WorkspaceError>;

    /// Write `bytes` to a new file next to `path`, named `<stem> (<label>).<ext>` with a number when
    /// that name is taken. It never overwrites. Returns the path written (D360).
    fn save_text_beside(
        &mut self,
        path: &VaultPath,
        label: &str,
        bytes: &[u8],
    ) -> Result<VaultPath, WorkspaceError>;

    /// Every document with unsaved changes, whichever tab, pane or window shows it (D360).
    fn dirty_documents(&self) -> Vec<DocumentId>;

    // -- bulk operations (REQ-WIN-8) --

    /// What a rename would do, without doing it (REQ-VLT-7: the preview). Writes nothing.
    fn plan_rename(&self, from: &VaultPath, to: &VaultPath) -> Result<RenamePlan, WorkspaceError>;

    /// Rename or move a note with link updates, as one operation: refuse if a note it would edit has
    /// unsaved changes (`DirtyDocuments`, nothing done) `[A]`, take a snapshot first (trigger
    /// `BeforeBulk("rename")`), apply once, bring open documents up to date (a renamed document keeps
    /// its id and changes path), update the index, publish one `BulkApplied` event.
    fn rename(&mut self, from: &VaultPath, to: &VaultPath) -> Result<RenameReport, WorkspaceError>;

    /// Run an image batch over the whole vault (REQ-IMG-2): plan it, refuse if an affected document has
    /// unsaved changes, take a snapshot first (trigger `BeforeBulk("image batch")`), then for each step
    /// write the new bytes and move the file to its new name with `plan_rename`, so links follow. Files
    /// the plan skips are reported, not touched. The index is updated once at the end.
    fn image_batch(&mut self, op: &BatchOp) -> Result<ImageBatchReport, WorkspaceError>;

    /// Overwrite an image with `bytes` (REQ-IMG-4, "replace takes a snapshot"). The snapshot is taken
    /// first (trigger `BeforeBulk("image replace")`), so the previous pixels stay in history even
    /// though the file itself changes. Refuses with `DirtyDocuments` when the window holds unsaved
    /// changes to the image seen as a document, and with an error when the file changed on disk
    /// between the read and the write. The index is updated for the new bytes.
    fn replace_image(&mut self, path: &VaultPath, bytes: &[u8]) -> Result<(), WorkspaceError>;

    /// Restore the note shown in `view` to its text at `commit` (REQ-GIT-6): take a snapshot first
    /// (`BeforeBulk("restore")`), then replace the whole buffer in one undoable transaction. The
    /// file is not written until the user saves.
    fn restore(&mut self, view: ViewId, commit: &CommitId) -> Result<Applied, WorkspaceError>;

    // -- daily notes and templates (REQ-DAILY, REQ-TPL) --

    /// Open the daily note for `date`, or for today by the session's clock when `None`. If the note
    /// does not exist, the document is an unsaved new note pre-filled from the template, and nothing
    /// is written until the first edit or an explicit save (REQ-DAILY-3, D35). Calling it again
    /// gives the same document.
    fn open_daily_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError>;

    /// The nearest existing daily note before or after `from` (REQ-DAILY-2), opened in `window`.
    fn open_neighbour_daily_note(
        &mut self,
        window: WindowId,
        from: CivilDate,
        direction: DayDirection,
    ) -> Result<Option<OpenedNote>, WorkspaceError>;

    /// Open the weekly note for the ISO week containing `date`, or for today when `None` (item 15). If it does not
    /// exist yet, the document is an unsaved new note pre-filled from the daily template, and nothing is written
    /// until the first edit or an explicit save. Calling it again gives the same document.
    fn open_weekly_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError>;

    /// Open the monthly note for the calendar month containing `date`, or for today when `None` (D151, item 11).
    /// If it does not exist yet, the document is an unsaved new note pre-filled from the daily template, and nothing
    /// is written until the first edit or an explicit save. Calling it again gives the same document.
    fn open_monthly_note(
        &mut self,
        window: WindowId,
        date: Option<CivilDate>,
    ) -> Result<OpenedNote, WorkspaceError>;

    /// The notes in the template folder, sorted by path (REQ-TPL-1). A missing folder is an empty list.
    /// With the default setting and no note in `.regolith/templates`, the vault's `Templates/` is read
    /// instead (D260); see [`Session::template_folder`].
    fn templates(&self) -> Result<Vec<VaultPath>, WorkspaceError>;

    /// The template folder this session reads, vault-relative without slashes: the setting, or
    /// [`FALLBACK_TEMPLATE_FOLDER`] when the setting is the default, the default folder holds no
    /// note, and `Templates/` holds one (D260).
    fn template_folder(&self) -> String;

    /// Whether `path` is a note in the resolved template folder or below it (D260). Tasks, the
    /// frontmatter index and the graph leave such notes out: a template's tasks and fields are not
    /// real ones.
    fn is_template_path(&self, path: &VaultPath) -> bool {
        let folder = self.template_folder();
        !folder.is_empty()
            && path
                .as_str()
                .strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// "Insert template" (REQ-TPL-3): expand the variables once and insert at the view's caret, in one
    /// undoable transaction. A template with frontmatter merged into a note that has frontmatter
    /// adds only missing keys (REQ-TPL-4).
    fn insert_template(
        &mut self,
        view: ViewId,
        template: &VaultPath,
    ) -> Result<Applied, WorkspaceError>;

    /// Create `path` holding `text` and open it in `window` (D360). Fails with `AlreadyExists` if the
    /// file exists.
    fn new_note(
        &mut self,
        window: WindowId,
        path: &VaultPath,
        text: &str,
    ) -> Result<OpenedNote, WorkspaceError>;

    /// "New note from template" (REQ-TPL-3): create `path` with the expanded template and open it
    /// in `window`. The user chose a name, so the file is written now. Fails with `AlreadyExists`
    /// if the note exists `[A]`.
    fn new_note_from_template(
        &mut self,
        window: WindowId,
        path: &VaultPath,
        template: &VaultPath,
    ) -> Result<OpenedNote, WorkspaceError>;

    // -- the shared services --

    /// The session's index. One per vault (REQ-WIN-1).
    fn index(&self) -> &dyn Index;

    /// Every entry of the vault, folders included (REQ-WIN-1: the session owns the vault model, so a window lists
    /// files through it and never holds a vault of its own).
    fn list_files(&self) -> Result<Vec<FileEntry>, WorkspaceError>;

    /// The bytes and fingerprint of one vault file, read from disk now (not from an open document). For files that
    /// are not documents: PDFs, images, a note that is not open.
    fn read_file(&self, path: &VaultPath) -> Result<NoteFile, WorkspaceError>;

    /// The saved task view files of the vault, from `.regolith/views/`, in name order (REQ-TASK-5). A file that is
    /// not UTF-8 is left out. The workspace crate does not parse them: `tasks` does, and the window calls it.
    fn saved_view_files(&self) -> Result<Vec<SavedViewFile>, WorkspaceError>;

    /// Resolve a wiki link target (the text inside `[[...]]`, as the editor gives it) written in `from` to a vault
    /// file, by the vault's rules (REQ-LNK-1). Never guesses between matches.
    fn resolve_link(&self, from: &VaultPath, target: &str) -> Resolution;

    /// The vault's link candidates (every file, with each note's aliases), for resolving many links in memory with
    /// `regolith_markdown_vault_core::resolve_link_among` (D259). Empty when the vault cannot be listed.
    fn link_candidates(&self) -> Vec<LinkCandidate>;

    /// Whether this session currently has an enabled Git service. A vault outside Git, a session with
    /// Git switched off, and a service disabled by an offline-policy refusal all return `false`.
    fn has_vcs(&self) -> bool;

    /// The policy refusal that disabled Git, kept after its event has been consumed so later
    /// operations can report the real reason (REQ-OFF-1 / D186).
    fn vcs_unavailable_reason(&self) -> Option<&VcsError>;

    /// The snapshot chain, newest first. Without an enabled Git service this is empty.
    fn snapshots(&mut self) -> Result<Vec<Snapshot>, WorkspaceError>;

    /// A note's checkpoints and snapshots, newest first. Without an enabled Git service this is empty.
    fn note_history(&mut self, path: &VaultPath) -> Result<Vec<HistoryEntry>, WorkspaceError>;

    /// A file as it was at `commit`, or `None` if it did not exist. Without an enabled Git service this
    /// is `None`. Every failure is returned as a typed [`WorkspaceError::Vcs`].
    fn file_at(
        &mut self,
        commit: &CommitId,
        path: &VaultPath,
    ) -> Result<Option<Vec<u8>>, WorkspaceError>;

    /// The paths that differ between two commits (D268 §8.5). `None` as `from` means the empty
    /// tree. Without an enabled Git service this is empty; every failure is a typed
    /// [`WorkspaceError::Vcs`].
    fn changed_between(
        &mut self,
        from: Option<&CommitId>,
        to: &CommitId,
    ) -> Result<Vec<VaultPath>, WorkspaceError>;

    /// Keep the application's untracked paths out of Git. Returns whether the exclude file changed;
    /// without an enabled Git service this is `false`. Policy refusals disable Git and publish one
    /// [`SessionEvent::VcsRefused`] while the typed error is still returned (REQ-OFF-1 / D185, D186).
    fn ensure_excluded(&mut self, patterns: &[&str]) -> Result<bool, WorkspaceError>;

    // -- layout (REQ-WIN-6) --

    /// Store the layout in `.regolith/state.toml` (untracked). Opening a vault never writes it; this
    /// does.
    fn save_layout(&mut self, layout: &VaultLayout) -> Result<(), WorkspaceError>;

    /// What to write ahead of the next save of a dirty document or of this layout, on another
    /// thread ([`Stager`]); hand the result to [`offer_staged`](Self::offer_staged) and save as
    /// usual. `None` when there is nothing to write or the file does not exist yet.
    fn stage_document(&self, doc: DocumentId) -> Option<(Stager, Vec<u8>)>;

    /// See [`stage_document`](Self::stage_document).
    fn stage_layout(&self, layout: &VaultLayout) -> Option<(Stager, Vec<u8>)>;

    fn offer_staged(&mut self, staged: Staged);

    /// Read the stored layout, `None` if there is none.
    fn load_layout(&self) -> Result<Option<VaultLayout>, WorkspaceError>;
}

// ---- layout ------------------------------------------------------------------------------------

/// Window position and size. Restoring is best effort: a Wayland compositor decides placement `[U]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Left edge in logical pixels.
    pub x: i32,
    /// Top edge in logical pixels.
    pub y: i32,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// The window was maximized.
    pub maximized: bool,
}

/// How a pane is divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side by side.
    Horizontal,
    /// One above the other.
    Vertical,
}

/// One tab as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct TabLayout {
    /// The note.
    pub path: VaultPath,
    /// The display mode.
    pub mode: EditorMode,
    /// The selections.
    pub selections: Vec<Selection>,
    /// The scroll position. Round trips exactly for values a decimal text can hold `[A]`.
    pub scroll: f32,
}

/// A pane with tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneLayout {
    /// The tabs, in order.
    pub tabs: Vec<TabLayout>,
    /// Index of the active tab.
    pub active: usize,
}

/// The pane tree of a window.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneNode {
    /// A pane.
    Leaf(PaneLayout),
    /// Two children.
    Split {
        /// How they are arranged.
        direction: SplitDirection,
        /// Share of the first child, 0 to 1.
        ratio: f32,
        /// First child.
        first: Box<PaneNode>,
        /// Second child.
        second: Box<PaneNode>,
    },
}

/// One window as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowLayout {
    /// Where it was, if known.
    pub geometry: Option<Geometry>,
    /// Its panes.
    pub root: PaneNode,
    /// The right sidebar's active tab (`outline`, `backlinks`, `tags`, `properties`, `history`), if one was
    /// chosen (D260). The window ignores a name it does not know.
    pub sidebar: Option<String>,
    /// The Files pane's width in logical pixels (D277). The window clamps it to the live viewport.
    pub files_width: f32,
    /// Whether the Files pane is a rail.
    pub files_collapsed: bool,
    /// The Outline pane's width in logical pixels (D277).
    pub outline_width: f32,
    /// Whether the Outline pane is a rail.
    pub outline_collapsed: bool,
}

/// The width a side pane has until the user drags it (D277), in logical pixels.
pub const DEFAULT_PANEL_WIDTH: f32 = 260.0;

/// The folded headings of one note (REQ-ED-13). A heading is kept by its trimmed line text, so a fold survives
/// edits above it, and it lives in `state.toml`, never in the note. Stored per note, not per tab, so a note keeps
/// its folds after it is closed.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteFolds {
    /// The note.
    pub path: VaultPath,
    /// The folded headings, trimmed, without repeats, in the order they were stored.
    pub headings: Vec<String>,
    /// The state of callouts the user has set (D92), in the order they were stored.
    pub callouts: Vec<CalloutFold>,
}

/// The fold state of one callout (D92). `key` is the callout's first line without its fold character, so the key
/// does not change when the default does. A callout with no entry follows its marker in the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutFold {
    /// The key: the callout's header line without its fold character.
    pub key: String,
    /// Whether the callout is collapsed.
    pub collapsed: bool,
}

/// All windows of a vault as stored in `.regolith/state.toml` (REQ-WIN-6), and the heading folds of its notes
/// (REQ-ED-13).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct VaultLayout {
    /// The windows, in the order they were opened.
    pub windows: Vec<WindowLayout>,
    /// The fold state per note: folded headings and callout states. A note with neither has no entry.
    pub note_folds: Vec<NoteFolds>,
}

/// Write a layout as TOML (the format of `state.toml`).
pub fn layout_to_toml(layout: &VaultLayout) -> String {
    crate::layout::to_toml(layout)
}

/// Read a layout from TOML. Empty text is an empty layout. Keys this version does not know are
/// ignored, so a newer file still loads `[A]`. Text that is not valid TOML, or a known key with a
/// wrong type, is `WorkspaceError::Layout`, never a panic.
pub fn layout_from_toml(text: &str) -> Result<VaultLayout, WorkspaceError> {
    crate::layout::from_toml(text)
}

// ---- three-way merge -----------------------------------------------------------------------------

/// The result of [`merge3`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge3 {
    /// Both sides' changes are in the text.
    Clean(String),
    /// Overlapping or adjacent changes that differ; `regions` counts the conflicting regions.
    Conflict {
        /// Number of conflicting regions.
        regions: usize,
    },
}

/// Three-way merge of text by lines (REQ-VLT-5). `base` is the last saved text, `mine` the buffer,
/// `theirs` the disk. A change on one side only is taken; the same change on both sides is taken
/// once; changes to different, non-adjacent lines are both taken; a change to the same or to
/// adjacent lines on both sides, when they differ, is a conflict `[A]` (git's rule). Line breaks
/// are kept as they are, so CRLF text stays CRLF. Pure.
pub fn merge3(base: &str, mine: &str, theirs: &str) -> Merge3 {
    crate::merge::merge(base, mine, theirs)
}

// ---- single instance -----------------------------------------------------------------------------

/// Where the single-instance endpoint lives (REQ-WIN-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceOptions {
    /// The private runtime directory that holds the lock file and its sibling Unix-domain socket on Linux
    /// and Windows (`XDG_RUNTIME_DIR` by default on Linux). Never a vault. Tests pass a temporary directory.
    pub runtime_dir: PathBuf,
    /// The user the instance belongs to; one running instance per user.
    pub user: String,
}

/// The first launch, which keeps running and receives requests.
pub trait PrimaryInstance {
    /// The endpoint name (see [`endpoint_name`]).
    fn endpoint(&self) -> &str;

    /// Requests received from later launches, oldest first. Services ready local handoffs within one
    /// fixed 300 ms budget; a stalled client cannot extend the call (REQ-WIN-4 / D186).
    fn poll_requests(&mut self) -> Vec<LaunchRequest>;
}

/// Whether this launch is the running instance or handed its request to it (REQ-WIN-4).
pub enum Instance {
    /// No instance was running: this is it.
    Primary(Box<dyn PrimaryInstance>),
    /// An instance was running and received the request. The caller exits.
    Forwarded,
}

/// The name of the endpoint for `user`: deterministic, no path separators, short enough for a Unix
/// socket path, different for different users. One endpoint per user; the vault's canonical path
/// travels in the request, so one process serves every vault `[A]`.
pub fn endpoint_name(user: &str) -> String {
    crate::instance::endpoint_name(user)
}

/// The directory for the single-instance lock file of `user`, one that other users cannot open: `$XDG_RUNTIME_DIR` on
/// Linux, `%LOCALAPPDATA%\Regolith\run` on Windows, else a private directory of our own in the temporary directory.
/// Pass it as [`InstanceOptions::runtime_dir`].
pub fn default_runtime_dir(user: &str) -> std::path::PathBuf {
    crate::instance::default_runtime_dir(user)
}

/// Become the running instance, or send `request` to the one that is running over a local Unix-domain
/// socket (REQ-WIN-4, D184). Creates no TCP/IP socket. Writes only inside `options.runtime_dir`, never
/// inside a vault (REQ-VLT-1, INV-NOWRITE).
pub fn acquire_instance(
    options: &InstanceOptions,
    request: &LaunchRequest,
) -> Result<Instance, WorkspaceError> {
    crate::instance::acquire(options, request)
}

// ---- entry point -------------------------------------------------------------------------------

/// Create the process-level object. Creates nothing on disk until a vault is opened.
pub fn new_workspace(options: WorkspaceOptions) -> Result<Box<dyn Workspace>, WorkspaceError> {
    crate::workspace_impl::create(options)
}

/// Git settings are taken from the process options: the device name and the cache folder for the
/// private temporary index files. A helper so the session and tests build the same value.
pub fn vcs_options_for(options: &WorkspaceOptions) -> VcsOptions {
    VcsOptions {
        device: options.device.clone(),
        git_binary: None,
        cache_dir: options.cache_dir.clone(),
    }
}

/// A saved task view file as the session reads it (REQ-TASK-5): its name, the file name without `.toml`, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedViewFile {
    /// The file name without `.toml`.
    pub name: String,
    /// The file's text.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_defaults_follow_the_spec() {
        let o = SessionOptions::default();
        assert_eq!(o.template_folder, ".regolith/templates");
        assert_eq!(o.history.save_throttle_ms, 30_000);
        assert_eq!(o.history.version_idle_ms, 600_000);
        assert!(o.history.saves && o.history.versions && o.history.enabled);
        assert!(
            o.history.sync_saves,
            "a save takes a version with it by default"
        );
        assert_eq!(o.daily.format, "YYYY-MM-DD");
    }

    #[test]
    fn an_empty_layout_has_no_windows() {
        assert!(VaultLayout::default().windows.is_empty());
    }

    #[test]
    fn vcs_options_carry_the_device_name() {
        struct C;
        impl Clock for C {
            fn now(&self) -> CivilDateTime {
                CivilDateTime {
                    date: CivilDate {
                        year: 2026,
                        month: 1,
                        day: 1,
                    },
                    hour: 0,
                    minute: 0,
                    second: 0,
                }
            }
        }
        let o = WorkspaceOptions {
            state_dir: PathBuf::from("/nonexistent/State"),
            cache_dir: PathBuf::from("/nonexistent/Cache"),
            transient_vaults_dir: None,
            clock: Arc::new(C),
            device: "laptop".to_string(),
        };
        let vcs = vcs_options_for(&o);
        assert_eq!(vcs.device, "laptop");
        assert_eq!(vcs.cache_dir, PathBuf::from("/nonexistent/Cache"));
    }
}

/// What an image batch did (REQ-IMG-2): the files converted or renamed, the steps that failed, and the
/// files skipped by the plan. Each pair is `(from, to)` for `converted`, `(path, reason)` otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ImageBatchReport {
    /// Converted, with the path they were written to.
    pub converted: Vec<(String, String)>,
    /// Failed, with the reason.
    pub failed: Vec<(String, String)>,
    /// Left alone by the plan, with the reason.
    pub skipped: Vec<(String, String)>,
}
