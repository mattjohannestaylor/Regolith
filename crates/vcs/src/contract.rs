//! The `vcs` interface contract (REQ-GIT-1 to REQ-GIT-12, REQ-OFF-1, INV-GIT-1, D6, D185). Prose and
//! rationale are in `docs/code_documentation/interfaces/vcs.md`.
//!
//! `vcs` is the history layer: a private chain of **saves** (`refs/regolith/autosave/<device>`) and
//! user-visible **versions** (real commits on the vault's branch), per-note history, restore, and sync.
//! The one rule above all: **a save never touches the index, HEAD, the current branch or the working
//! tree** (INV-GIT-1), so a user who ignores Regolith's history sees their repository exactly as git
//! left it. A version is an ordinary commit and does move the branch (D268).
//!
//! D185 keeps local work on the Git CLI, superseding D6's never-implemented libgit2 split. The local
//! runner cannot contact a remote; only explicit `fetch` and `push` use the remote runner (REQ-OFF-1).

use std::path::{Path, PathBuf};

use regolith_markdown_vault_core::VaultPath;

/// A commit id as lowercase hex.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CommitId(pub String);

/// Why a history operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VcsError {
    /// Not inside a git repository.
    NotARepo,
    /// The `git` binary is needed and is missing. Local features still work; the message says what to install.
    GitBinaryMissing(String),
    /// Git reported an error (the binary's standard error).
    Git(String),
    /// The repository or request violates Regolith's offline Git policy (REQ-OFF-1, D185). The text
    /// names the setting or rejected operation, never a configured command's value.
    OfflinePolicyRefusal(String),
    /// A file operation failed.
    Io(String),
    /// The operation needs a clean state: a merge is in progress or conflicts are unresolved.
    Unresolved,
}

/// Settings for opening a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VcsOptions {
    /// This device's name: the last part of the hidden ref (`refs/regolith/autosave/<device>`).
    pub device: String,
    /// The `git` binary to use for all work, including explicit fetch and push; `None` looks it up on
    /// `PATH`, then (on Unix) in the standard local install directories (`/usr/local/bin`, `/usr/bin`,
    /// `/bin`, `/usr/local/sbin`, `/usr/sbin`, `/sbin`) when `PATH` is empty, unset or lacks `git`.
    /// Local commands use the same binary under the offline policy (D185).
    pub git_binary: Option<PathBuf>,
    /// Folder for the private temporary Git index files snapshots and checkpoints use. It lives in
    /// the application's cache folder (`<Data>/Cache/vcs`), so a snapshot writes nothing outside
    /// the application's data folder or the vault (owner, 2026-12-24).
    pub cache_dir: PathBuf,
}

/// What opening found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    /// The repository root: always the vault root (D268). A repository above the vault is never adopted.
    pub root: PathBuf,
    /// The current branch, `None` when HEAD is detached or unborn.
    pub branch: Option<String>,
    /// HEAD, `None` in a repository with no commit.
    pub head: Option<CommitId>,
    /// The `git` binary found, `None` if missing.
    pub git_binary: Option<PathBuf>,
}

/// Something about the repository the user should know before relying on it (REQ-GIT-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoWarning {
    /// `core.autocrlf` rewrites line endings, which changes notes the user did not edit.
    AutoCrlf,
    /// The repository uses git LFS.
    Lfs,
    /// A file is very large for a note repository.
    LargeFile {
        /// The path.
        path: String,
        /// Its size in bytes.
        size: u64,
    },
}

/// Why a snapshot was taken (REQ-GIT-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotTrigger {
    /// An automatic save was due: edits are pending and the save throttle allows one (D268).
    Idle,
    /// No window of the vault has focus (REQ-WIN-9).
    FocusLost,
    /// The last window of the vault closed.
    LastWindowClosed,
    /// The application is closing.
    AppClose,
    /// Before a bulk operation: rename with links, batch conversion, restore.
    BeforeBulk(String),
}

/// A request to take a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRequest {
    /// Why.
    pub trigger: SnapshotTrigger,
    /// The paths the file watcher reported since the last snapshot. `Some` is the incremental path
    /// (REQ-GIT-3); `None` rescans the whole working tree, which is for startup, watcher overflow and
    /// bulk external changes only.
    pub changed_paths: Option<Vec<VaultPath>>,
    /// Commit time in seconds since the Unix epoch, `None` for now. For tests and for imports.
    pub time: Option<i64>,
}

/// What a snapshot did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotResult {
    /// The snapshot at the head of the chain afterwards. Unchanged content creates no new commit, so
    /// this is then the previous snapshot `[A]`.
    pub commit: Option<CommitId>,
    /// A new commit was made.
    pub created: bool,
    /// Paths examined: the number reported for an incremental snapshot, all files for a full one.
    pub paths_examined: usize,
    /// The whole tree was rescanned.
    pub full_scan: bool,
}

/// A snapshot in the chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The commit.
    pub commit: CommitId,
    /// The previous snapshot in the chain, `None` for the oldest.
    pub parent: Option<CommitId>,
    /// Commit time in seconds since the Unix epoch.
    pub time: i64,
    /// Why it was taken.
    pub trigger: SnapshotTrigger,
}

/// Retention thinning (REQ-GIT-4, D268): every save for `keep_all_days`, then the newest save in
/// each **rolling** age bucket of an hour until `hourly_days`, then the newest in each rolling day.
/// Rolling means the bucket is `(now - save.time) / 3600`, not the save's wall-clock hour, so
/// coverage does not bunch at clock boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetentionPolicy {
    /// Keep everything this young.
    pub keep_all_days: u32,
    /// Keep one per rolling hour up to this age.
    pub hourly_days: u32,
    /// Most saves one run may drop; `0` is no limit. Bounds the rewrite a first thinning does.
    pub max_drops: usize,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        RetentionPolicy {
            keep_all_days: 7,
            hourly_days: 30,
            max_drops: 0,
        }
    }
}

/// What thinning did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThinReport {
    /// Saves in the chain afterwards.
    pub kept: usize,
    /// Saves removed.
    pub dropped: usize,
    /// Saves that would have been removed but are referenced by a version.
    pub protected: usize,
}

/// The state of a path in the working tree (REQ-GIT-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Changed since HEAD.
    Modified,
    /// Staged as new.
    Added,
    /// Removed.
    Deleted,
    /// Not tracked and not ignored.
    Untracked,
    /// In conflict.
    Conflicted,
}

/// A path and its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStatus {
    /// The path, relative to the vault.
    pub path: VaultPath,
    /// Its state.
    pub state: FileState,
}

/// Commits ahead of and behind the upstream (REQ-GIT-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// Local commits the upstream lacks.
    pub ahead: usize,
    /// Upstream commits missing locally.
    pub behind: usize,
}

/// What an entry in a note's history is (REQ-GIT-6, D268).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    /// A version: a real commit on the vault's branch.
    Version,
    /// A save: a hidden commit on the device's private chain.
    Save,
}

/// One entry of a note's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// The commit.
    pub commit: CommitId,
    /// Commit time.
    pub time: i64,
    /// First line of the message.
    pub summary: String,
    /// Which kind.
    pub kind: HistoryKind,
}

/// How to bring in upstream changes (REQ-GIT-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStrategy {
    /// Only fast-forward. A diverged branch is reported, not changed.
    FastForwardOnly,
    /// Merge.
    Merge,
    /// Rebase.
    Rebase,
}

/// Sync settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncOptions {
    /// The remote.
    pub remote: String,
    /// How to integrate.
    pub strategy: SyncStrategy,
    /// Push after integrating.
    pub push: bool,
}

/// How the upstream was integrated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integration {
    /// Nothing to integrate.
    None,
    /// Fast-forwarded.
    FastForward,
    /// Merged.
    Merge,
    /// Rebased.
    Rebase,
}

/// What a sync did. Sync never force-pushes and never resolves a conflict silently (REQ-GIT-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncReport {
    /// A snapshot was taken first.
    pub snapshotted: bool,
    /// Upstream changes were fetched.
    pub fetched: bool,
    /// How they were integrated.
    pub integration: Integration,
    /// Local commits were pushed.
    pub pushed: bool,
    /// The branches diverged and the strategy did not allow integrating: nothing was changed.
    pub diverged: bool,
    /// Files in conflict. When there are any, nothing was pushed and the notes hold no conflict markers.
    pub conflicts: Vec<VaultPath>,
}

/// The three sides of a conflicted file (REQ-GIT-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictSides {
    /// The common ancestor, `None` if the file was added on both sides.
    pub base: Option<Vec<u8>>,
    /// Our version.
    pub ours: Vec<u8>,
    /// Their version.
    pub theirs: Vec<u8>,
}

/// The history layer of one repository.
pub trait Vcs {
    /// What was found.
    fn info(&self) -> &RepoInfo;

    /// Warnings about the repository (REQ-GIT-1).
    fn warnings(&self) -> Result<Vec<RepoWarning>, VcsError>;

    /// Add the application's untracked paths (such as `.regolith/cache/`) to `.git/info/exclude`.
    /// Returns whether the file changed. Idempotent. It never touches the user's git config (REQ-GIT-1).
    fn ensure_excluded(&mut self, patterns: &[&str]) -> Result<bool, VcsError>;

    /// Take a snapshot (REQ-GIT-2, REQ-GIT-3, INV-GIT-1).
    fn snapshot(&mut self, request: &SnapshotRequest) -> Result<SnapshotResult, VcsError>;

    /// The snapshot chain, newest first.
    fn snapshots(&self) -> Result<Vec<Snapshot>, VcsError>;

    /// Thin old snapshots (REQ-GIT-4). The chain stays linear. A snapshot referenced by a checkpoint
    /// is never dropped.
    fn thin_snapshots(
        &mut self,
        now: i64,
        policy: &RetentionPolicy,
    ) -> Result<ThinReport, VcsError>;

    /// Make a version: a real commit on the vault's branch of the working tree's changes
    /// (tracked plus untracked and not ignored), or of `paths` only. With no message a summary of the
    /// changed files is generated (REQ-GIT-5, D268). The commit records the save it was made from,
    /// which protects that save from thinning. The working tree is not modified; the index is moved
    /// to the commit so `git status` stays clean.
    fn checkpoint(
        &mut self,
        message: Option<&str>,
        paths: Option<&[VaultPath]>,
    ) -> Result<CommitId, VcsError>;

    /// Per-file working tree status (REQ-GIT-11).
    fn status(&self) -> Result<Vec<FileStatus>, VcsError>;

    /// Whether nothing is staged (`git diff-index --cached --quiet HEAD`). A version is only made
    /// while this is true, so it cannot sweep up work staged outside the application (D268).
    fn index_is_clean(&self) -> Result<bool, VcsError>;

    /// Ahead and behind counts against the upstream, `None` if there is no upstream.
    fn divergence(&self) -> Result<Option<Divergence>, VcsError>;

    /// A note's history, checkpoints and snapshots merged, newest first, labeled (REQ-GIT-6).
    fn note_history(&self, path: &VaultPath) -> Result<Vec<HistoryEntry>, VcsError>;

    /// A file as it was at `commit`, `None` if it did not exist.
    fn file_at(&self, commit: &CommitId, path: &VaultPath) -> Result<Option<Vec<u8>>, VcsError>;

    /// The paths that differ between two commits, read-only (`diff-tree --name-only`). `None` as
    /// `from` means the empty tree, for the oldest version of a repository. The History pane's
    /// timeline reads it to name the notes a version changed (D268 §8.5); it changes nothing.
    fn changed_between(
        &self,
        from: Option<&CommitId>,
        to: &CommitId,
    ) -> Result<Vec<VaultPath>, VcsError>;

    /// The content to restore: takes a snapshot first (trigger `BeforeBulk("restore")`), then returns
    /// the file as it was at `commit`. The caller writes it as an ordinary undoable edit (REQ-GIT-6).
    fn restore_content(&mut self, commit: &CommitId, path: &VaultPath)
    -> Result<Vec<u8>, VcsError>;

    /// Sync: snapshot, fetch, integrate, push (REQ-GIT-7). Needs the `git` binary; without it the result
    /// is `GitBinaryMissing` and every other method still works (REQ-GIT-10).
    fn sync(&mut self, options: &SyncOptions) -> Result<SyncReport, VcsError>;

    /// Files currently in conflict.
    fn conflicts(&self) -> Result<Vec<VaultPath>, VcsError>;

    /// The three sides of a conflicted file.
    fn conflict_sides(&self, path: &VaultPath) -> Result<ConflictSides, VcsError>;

    /// Record the resolution of one file.
    fn resolve_conflict(&mut self, path: &VaultPath, resolved: &[u8]) -> Result<(), VcsError>;

    /// Finish a merge once every conflict is resolved, then push if asked.
    fn complete_merge(&mut self, message: Option<&str>, push: bool)
    -> Result<SyncReport, VcsError>;

    /// Push the hidden snapshot ref to `remote` (REQ-GIT-12, optional, off by default). Ordinary sync
    /// never does this.
    fn push_snapshots(&mut self, remote: &str) -> Result<(), VcsError>;

    /// Git's standard error from fetch, push and merge, newest last, for the log panel (REQ-GIT-9).
    fn git_log(&self) -> Vec<String>;
}

/// Find the repository at or above `vault_root`. `Ok(None)` means there is none: the caller offers
/// init, a local clone or "no git" (REQ-GIT-1). Unsafe filter, merge-driver and promisor configurations
/// return `OfflinePolicyRefusal` before any repository content is read (REQ-OFF-1).
pub fn detect(vault_root: &Path, options: &VcsOptions) -> Result<Option<Box<dyn Vcs>>, VcsError> {
    crate::repo::detect(vault_root, options)
}

/// Create a repository in `vault_root`.
pub fn init(vault_root: &Path, options: &VcsOptions) -> Result<Box<dyn Vcs>, VcsError> {
    crate::repo::init(vault_root, options)
}

/// Build the detached maintenance compaction command (`git gc --auto --quiet`, D268 §9) fenced
/// exactly like the local runner (REQ-OFF-1, N6): the same inherited-environment removals and
/// `-c` settings, from the one list in the runner. The caller spawns it detached (never waited
/// on for the collection itself) and reaps the child; `--prune=now` is never used.
pub fn maintenance_gc_command(
    binary: &Path,
    root: &Path,
) -> Result<std::process::Command, VcsError> {
    crate::git::maintenance_gc_command(binary, root)
}

/// Clone an existing local repository path into `destination` with the `git` binary. URLs and
/// scp-style remotes are refused; remote operations are limited to explicit `fetch` and `push`
/// (REQ-OFF-1, D185).
pub fn clone_repo(
    url: &str,
    destination: &Path,
    options: &VcsOptions,
) -> Result<Box<dyn Vcs>, VcsError> {
    crate::repo::clone_repo(url, destination, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_defaults_follow_the_spec() {
        let p = RetentionPolicy::default();
        assert_eq!((p.keep_all_days, p.hourly_days), (7, 30));
    }

    #[test]
    fn commit_ids_compare_by_text() {
        assert_eq!(CommitId("ab".to_string()), CommitId("ab".to_string()));
        assert_ne!(CommitId("ab".to_string()), CommitId("ac".to_string()));
    }
}
