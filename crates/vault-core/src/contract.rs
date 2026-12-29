//! The `vault-core` interface contract (task G0-5; REQ-VLT-1 to REQ-VLT-11, REQ-LNK-1 to
//! REQ-LNK-7, REQ-FOLD-1 to REQ-FOLD-3, REQ-DAILY-1 to REQ-DAILY-4, REQ-TPL-1 to REQ-TPL-5). A
//! compiling sketch; prose and rationale are in `docs/code_documentation/interfaces/vault-core.md`.
//!
//! `vault-core` owns everything that touches files: reading, atomic writing, watching, conflicts,
//! recovery, the link graph and rename. Its one rule is INV-NOWRITE: it writes a note only when a
//! caller asks it to save that note, and never otherwise. Operations that edit other notes (rename)
//! are planned first, so the caller can show exactly what will change.
//!
//! Snapshots before bulk operations (REQ-VLT-7, REQ-WIN-8) are not taken here: `vcs` depends on
//! this crate, so the session in `workspace` takes the snapshot and then calls `apply_rename`.

use std::path::Path;

use regolith_markdown_syntax::{ByteRange, LinkFragment, LinkKind, LinkRef};

/// A path inside a vault: relative to the root, `/`-separated, never starting with `/`, never
/// containing `..`. The actual spelling on disk is kept; comparisons that must ignore case or
/// Unicode normalization are done by the vault (REQ-VLT-8).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VaultPath(String);

impl VaultPath {
    /// Validate and wrap a path.
    pub fn new(path: &str) -> Result<VaultPath, VaultError> {
        let bad = path.is_empty()
            || path.starts_with('/')
            || path.contains('\\')
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..");
        if bad {
            return Err(VaultError::InvalidPath(path.to_string()));
        }
        Ok(VaultPath(path.to_string()))
    }

    /// The path as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last component.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The containing folder, or `None` at the vault root.
    pub fn parent(&self) -> Option<VaultPath> {
        self.0
            .rfind('/')
            .map(|i| VaultPath(self.0[..i].to_string()))
    }

    /// The file name without its last extension.
    pub fn stem(&self) -> &str {
        let name = self.file_name();
        match name.rfind('.') {
            Some(i) if i > 0 => &name[..i],
            _ => name,
        }
    }
}

/// Identity of a file's content on disk: (size, modification time, content hash) (REQ-VLT-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    /// Size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// Hash of the content.
    pub hash: u64,
}

/// A note read from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteFile {
    /// Where it is.
    pub path: VaultPath,
    /// Exact bytes.
    pub bytes: Vec<u8>,
    /// Fingerprint at the time of reading.
    pub fingerprint: Fingerprint,
}

/// What a file is, for the tree and the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A markdown note (`.md`).
    Note,
    /// An Obsidian Bases document (`.base`), a YAML text file that is neither a note nor an
    /// attachment. It is stored and edited through the session document protocol like a note,
    /// but it is never indexed or scanned as Markdown.
    Base,
    /// Any other file in the vault.
    Attachment,
    /// A folder.
    Folder,
}

/// Whether a vault path names a `.base` document (case-insensitive extension).
pub fn is_base(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.len() > 5 && name[name.len() - 5..].eq_ignore_ascii_case(".base")
}

/// One entry of the vault listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Where it is.
    pub path: VaultPath,
    /// What it is.
    pub kind: FileKind,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// Creation time, nanoseconds since the Unix epoch when the platform and file system expose
    /// it. A file system without birth time leaves this `None`; readers fall back to `mtime_ns`.
    pub created_ns: Option<i128>,
}

/// Errors from vault operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultError {
    /// The path is not valid inside a vault.
    InvalidPath(String),
    /// No such file.
    NotFound(VaultPath),
    /// The target already exists.
    AlreadyExists(VaultPath),
    /// An operating-system error, as text.
    Io(String),
}

/// Vault settings that change what the vault sees (REQ-VLT-9).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct VaultOptions {
    /// Extra ignore globs on top of the defaults (any dot component, `node_modules`, OS junk).
    pub ignore_globs: Vec<String>,
}

/// The result of a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Written atomically; this is the new fingerprint.
    Saved(Fingerprint),
    /// The file on disk is not the one the caller last saw. Nothing was written (REQ-VLT-5).
    Conflict {
        /// What is on disk now.
        on_disk: Fingerprint,
    },
}

/// Something that changed under the vault (REQ-VLT-4). Events caused by the application's own
/// writes are filtered out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultEvent {
    /// A file was created.
    Created(VaultPath),
    /// A file changed.
    Changed(VaultPath),
    /// A file was removed.
    Removed(VaultPath),
    /// The watcher overflowed or the burst was too large: reconcile with a scan.
    NeedsReconcile,
}

/// How a recovery snapshot relates to the file on disk now (REQ-VLT-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryRelation {
    /// The file on disk is unchanged since the snapshot's base.
    DiskUnchanged,
    /// The file on disk changed after the snapshot's base.
    DiskChanged,
    /// The file no longer exists.
    DiskMissing,
}

/// A recovered unsaved buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryEntry {
    /// Opaque id for discarding.
    pub id: u64,
    /// The note the buffer belonged to.
    pub path: VaultPath,
    /// The unsaved bytes.
    pub bytes: Vec<u8>,
    /// Relation to the file on disk.
    pub relation: RecoveryRelation,
}

/// Recovery snapshots of dirty buffers under `.regolith/recovery/` (REQ-VLT-6).
pub trait RecoveryStore {
    /// Record a dirty buffer. `base` is the fingerprint the buffer was last saved or loaded at.
    fn snapshot(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        base: Option<Fingerprint>,
    ) -> Result<(), VaultError>;

    /// The same snapshot in two steps, so that the slow one can run on another thread: write these bytes with
    /// the [`crate::Stager`], offer the result to the vault, then call [`snapshot`](Self::snapshot) with the
    /// same arguments, which only moves the finished file into place. `None` when that is not possible.
    fn stage(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        base: Option<Fingerprint>,
    ) -> Option<(crate::Stager, Vec<u8>)> {
        let _ = (path, bytes, base);
        None
    }

    /// Snapshots left by a previous run, with their relation to disk. Unreadable ones are listed too and never deleted.
    fn pending(&self) -> Result<Vec<RecoveryEntry>, VaultError>;

    /// Forget a snapshot after the user restored or dismissed it.
    fn discard(&mut self, id: u64) -> Result<(), VaultError>;
}

/// What a link points at (REQ-LNK-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Exactly one file.
    Resolved(VaultPath),
    /// Several files match equally; listed, never guessed.
    Ambiguous(Vec<VaultPath>),
    /// Nothing matches.
    Unresolved,
}

/// One row of the links table (REQ-LNK-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRecord {
    /// The note containing the link.
    pub source: VaultPath,
    /// The link's bytes in the source.
    pub range: ByteRange,
    /// Target as written.
    pub target_text: String,
    /// What it resolves to.
    pub target: Resolution,
    /// Heading, block or page fragment.
    pub fragment: Option<LinkFragment>,
    /// How it is written.
    pub kind: LinkKind,
}

/// One planned text edit in another note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedEdit {
    /// The note to edit.
    pub path: VaultPath,
    /// The bytes to replace (in the note as it is now).
    pub range: ByteRange,
    /// What is there now.
    pub old_text: String,
    /// What will be there.
    pub new_text: String,
}

/// A link that cannot be updated safely (REQ-VLT-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmbiguousLink {
    /// The note containing it.
    pub source: VaultPath,
    /// Its bytes.
    pub range: ByteRange,
    /// The candidates it could mean.
    pub candidates: Vec<VaultPath>,
}

/// A rename or move, planned and not yet applied (REQ-VLT-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamePlan {
    /// The file or folder being moved.
    pub from: VaultPath,
    /// Where it goes.
    pub to: VaultPath,
    /// Every edit to other notes, for the preview.
    pub edits: Vec<PlannedEdit>,
    /// Links left alone.
    pub ambiguous: Vec<AmbiguousLink>,
}

/// What a rename did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameReport {
    /// Notes whose bytes changed.
    pub edited: Vec<VaultPath>,
}

/// A file a link may resolve to, with the names it answers to besides its file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkCandidate {
    /// Where it is.
    pub path: VaultPath,
    /// Frontmatter `aliases` (empty for attachments).
    pub aliases: Vec<String>,
}

/// Resolve `link`, as written in `from`, among `candidates` (REQ-LNK-1). Pure: no disk, so the index
/// (which stores resolved links) and rename planning use the same rules as `Vault::resolve_link`,
/// which delegates here. The rules are in `docs/code_documentation/interfaces/vault-core.md`.
///
/// Implemented in `src/resolve.rs`. Written, not compiled.
pub fn resolve_link_among(
    from: &VaultPath,
    link: &LinkRef,
    candidates: &[LinkCandidate],
) -> Resolution {
    crate::resolve::resolve(from, link, candidates)
}

/// Which syntax a new link is written in (REQ-LNK-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewLinkSyntax {
    /// `[[target]]`
    Wikilink,
    /// `[text](target)`
    Markdown,
}

/// How much of the path a new link carries (REQ-LNK-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewLinkPath {
    /// The fewest trailing path parts that still reach the file.
    Shortest,
    /// Relative to the note that holds the link.
    Relative,
    /// From the vault root.
    Absolute,
}

/// The setting that decides how new links are written (REQ-LNK-4). Default: wikilink, shortest path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewLinkFormat {
    /// Wikilink or markdown link.
    pub syntax: NewLinkSyntax,
    /// Path style.
    pub path: NewLinkPath,
}

impl Default for NewLinkFormat {
    fn default() -> Self {
        NewLinkFormat {
            syntax: NewLinkSyntax::Wikilink,
            path: NewLinkPath::Shortest,
        }
    }
}

/// The text of a new link from `from` to `target` (REQ-LNK-4). `embed` writes `![[...]]` or
/// `![...](...)`. The result always resolves back to `target` among `candidates` (which must
/// contain it): the configured style is used when it can say which file is meant, and otherwise an
/// absolute markdown link is written `[A]`. Notes lose `.md` in a wikilink and keep it in a
/// markdown link.
///
/// Implemented in `src/newlink.rs`. Written, not compiled.
pub fn format_new_link(
    format: &NewLinkFormat,
    from: &VaultPath,
    target: &VaultPath,
    fragment: Option<&LinkFragment>,
    alias: Option<&str>,
    embed: bool,
    candidates: &[LinkCandidate],
) -> String {
    crate::newlink::format(format, from, target, fragment, alias, embed, candidates)
}

/// A vault: files, links, safety.
pub trait Vault {
    /// The vault root on disk.
    fn root(&self) -> &Path;

    /// Everything not ignored. Reads metadata only; writes nothing (REQ-VLT-2).
    fn list(&self) -> Result<Vec<FileEntry>, VaultError>;

    /// Read a file's exact bytes.
    fn read(&self, path: &VaultPath) -> Result<NoteFile, VaultError>;

    /// Save atomically (REQ-VLT-3): temp file in the same directory, flush, rename over the target,
    /// flush the directory. Keeps the file mode, writes through symlinks. If `expected` is given
    /// and the file on disk has a different fingerprint, nothing is written and the outcome is
    /// `Conflict` (REQ-VLT-5). `expected: None` is for creating a file that must not exist yet; it
    /// creates missing parent folders `[A]` (REQ-DAILY-1: a slash in the date format makes subfolders
    /// on demand), and nothing else is created if the save fails.
    fn save(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        expected: Option<&Fingerprint>,
    ) -> Result<SaveOutcome, VaultError>;

    /// What writes the temporary file of a save of `path` ahead of it, on any thread. `None` when
    /// the file does not exist yet or may not be written.
    fn stager(&self, path: &VaultPath) -> Option<crate::Stager> {
        let _ = path;
        None
    }

    /// Give the next save of the same file its finished temporary file. The save uses it when it
    /// writes the same bytes, and otherwise writes its own.
    fn offer_staged(&mut self, staged: crate::Staged) {
        drop(staged);
    }

    /// Changes since the last call, debounced, without the application's own writes.
    fn poll_events(&mut self) -> Vec<VaultEvent>;

    /// Whether the path is ignored (REQ-VLT-9).
    fn is_ignored(&self, path: &VaultPath) -> bool;

    /// Files that look like sync-tool conflict copies (REQ-VLT-11). Never merged automatically.
    fn conflict_copies(&self) -> Result<Vec<VaultPath>, VaultError>;

    /// Resolve a link as written in `from` (REQ-LNK-1). Delegates to [`resolve_link_among`].
    fn resolve_link(&self, from: &VaultPath, link: &LinkRef) -> Resolution;

    /// Every file a link can resolve to, with each note's frontmatter aliases: the list
    /// [`Vault::resolve_link`] reads. A caller that resolves many links (the editor's unresolved-link
    /// styling, D259) takes it once and uses [`resolve_link_among`] in memory.
    fn link_candidates(&self) -> Result<Vec<LinkCandidate>, VaultError>;

    /// Links in `path`, resolved.
    fn links_from(&self, path: &VaultPath) -> Result<Vec<LinkRecord>, VaultError>;

    /// Links anywhere in the vault that resolve to `path`.
    fn links_to(&self, path: &VaultPath) -> Result<Vec<LinkRecord>, VaultError>;

    /// Plan a rename or move: the file move and every link edit it needs, skipping code (REQ-VLT-7).
    fn plan_rename(&self, from: &VaultPath, to: &VaultPath) -> Result<RenamePlan, VaultError>;

    /// Apply a plan: the move and all edits, or nothing.
    fn apply_rename(&mut self, plan: &RenamePlan) -> Result<RenameReport, VaultError>;

    /// The recovery store.
    fn recovery(&mut self) -> &mut dyn RecoveryStore;
}

/// Metadata the vault reads about a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMeta {
    /// Size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// A directory.
    pub is_dir: bool,
    /// A symbolic link (this is the link itself, not its target).
    pub is_symlink: bool,
    /// Unix permission bits, where the platform has them.
    pub mode: Option<u32>,
}

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    /// File name without a path.
    pub name: String,
    /// Whether it is a directory.
    pub is_dir: bool,
}

/// Every disk operation the vault performs goes through this trait, so that tests can fail or
/// "crash" it at any step (section 7.1, fault injection) and so that a vault can be tested without
/// touching a real disk. The standard-library implementation is `StdFs` in the testkit and, at B2,
/// in `vault-core` itself.
///
/// The save protocol is these calls in this order (REQ-VLT-3): `create_temp_file`, `inherit` over an
/// existing file, `write_all`, `sync_file`, optionally `set_mode`, `rename`, `sync_dir`. A crash between any two of them must leave
/// the target file entirely old or entirely new (INV-ATOMIC). Temporary files are named
/// `.<name>.regolith-tmp-<id>` and are ignored by default (REQ-VLT-9), so one left behind by a crash is
/// never mistaken for a note.
pub trait FileSystem: Send + Sync {
    /// Read a whole file, following symlinks.
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    /// Metadata of the path itself (does not follow a final symlink).
    fn metadata(&self, path: &Path) -> std::io::Result<FileMeta>;
    /// Birth time of the path in nanoseconds since the Unix epoch, when the file system reports
    /// it. The default returns `None` so in-memory and fault-injection file systems keep their
    /// existing behaviour; callers fall back to `mtime_ns`.
    fn created_ns(&self, path: &Path) -> std::io::Result<Option<i128>> {
        let _ = path;
        Ok(None)
    }
    /// Entries of a directory, in no particular order.
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<DirEntryInfo>>;
    /// The path with symlinks resolved.
    fn canonicalize(&self, path: &Path) -> std::io::Result<std::path::PathBuf>;
    /// Create an empty file with a fresh unique name in `dir` for the save protocol; returns its path.
    fn create_temp_file(&self, dir: &Path, stem: &str) -> std::io::Result<std::path::PathBuf>;
    /// Give the empty temporary file `temp` what belongs to `from`, the file it will replace, and is
    /// not content or permission bits: group, access list and extended attributes. Until `set_mode`
    /// nobody but the owner may read it, so a private note is not readable while it is saved. What
    /// the platform refuses is left out, because a save must not fail over it.
    fn inherit(&self, from: &Path, temp: &Path) {
        let _ = (from, temp);
    }
    /// Replace the content of a file with `bytes`.
    fn write_all(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
    /// Flush a file's content and metadata to stable storage.
    fn sync_file(&self, path: &Path) -> std::io::Result<()>;
    /// Set Unix permission bits (a no-op where the platform has none).
    fn set_mode(&self, path: &Path, mode: u32) -> std::io::Result<()>;
    /// Atomically rename `from` over `to`.
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    /// Rename `from` to `to`, failing with `AlreadyExists` when `to` is taken.
    fn rename_new(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.metadata(to).is_ok() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        self.rename(from, to)
    }
    /// Flush a directory so a rename in it is durable (a no-op where the platform cannot).
    fn sync_dir(&self, dir: &Path) -> std::io::Result<()>;
    /// Remove a file.
    fn remove_file(&self, path: &Path) -> std::io::Result<()>;
    /// Create a directory and its parents.
    fn create_dir_all(&self, path: &Path) -> std::io::Result<()>;
}

/// Open a vault at `root` using the real disk. Any directory is a vault; nothing is created, not
/// even `.regolith/` (REQ-VLT-1, REQ-VLT-2).
///
/// Implemented in `src/vault_impl.rs`. Written, not compiled.
pub fn open_vault(root: &Path, options: &VaultOptions) -> Result<Box<dyn Vault>, VaultError> {
    let root =
        crate::validate_vault_root(root).map_err(|error| VaultError::Io(error.to_string()))?;
    open_vault_with(&root, options, Box::new(crate::stdfs::StdFileSystem))
}

/// Open a vault that performs all its I/O through `fs` (fault injection, in-memory tests).
///
/// Implemented in `src/vault_impl.rs`. Written, not compiled.
pub fn open_vault_with(
    root: &Path,
    options: &VaultOptions,
    fs: Box<dyn FileSystem>,
) -> Result<Box<dyn Vault>, VaultError> {
    Ok(Box::new(crate::vault_impl::VaultImpl::new(
        root, options, fs,
    )?))
}

// ---------------------------------------------------------------------------------------------
// Pure helpers: daily notes (6.15), templates (6.15), folder pages (6.11).

/// A calendar date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CivilDate {
    /// Year.
    pub year: i32,
    /// Month 1 to 12.
    pub month: u8,
    /// Day 1 to 31.
    pub day: u8,
}

/// A local date and time (REQ-TPL-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDateTime {
    /// The date.
    pub date: CivilDate,
    /// Hour 0 to 23.
    pub hour: u8,
    /// Minute 0 to 59.
    pub minute: u8,
    /// Second 0 to 59.
    pub second: u8,
}

/// Daily-note settings (REQ-DAILY-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailySettings {
    /// Folder, `""` for the vault root.
    pub folder: String,
    /// Moment-style format, default `YYYY-MM-DD`. A `/` makes subfolders.
    pub format: String,
}

impl Default for DailySettings {
    fn default() -> Self {
        DailySettings {
            folder: String::new(),
            format: "YYYY-MM-DD".to_string(),
        }
    }
}

/// Direction for neighbouring daily notes (REQ-DAILY-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayDirection {
    /// The nearest earlier existing note.
    Previous,
    /// The nearest later existing note.
    Next,
}

/// Path of the daily note for `date`, with `.md` (REQ-DAILY-1). Pure: it never touches the disk.
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn daily_note_path(settings: &DailySettings, date: CivilDate) -> Result<VaultPath, VaultError> {
    crate::dates::daily_path(settings, date)
}

/// The date a note's path means under the settings, or `None` if it is not a daily note (REQ-DAILY-4).
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn parse_daily_note_path(settings: &DailySettings, path: &VaultPath) -> Option<CivilDate> {
    crate::dates::parse_daily(settings, path)
}

/// The nearest existing daily note before or after `from`, across gaps (REQ-DAILY-2).
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn neighbour_daily_note(
    settings: &DailySettings,
    existing: &[VaultPath],
    from: CivilDate,
    direction: DayDirection,
) -> Option<VaultPath> {
    crate::dates::neighbour(settings, existing, from, direction)
}

/// Path of the weekly note for the ISO week containing `date`, named `YYYY-Www.md` under `Weekly/`
/// (item 15). Pure: it never touches the disk. Implemented in `src/dates.rs`.
pub fn weekly_note_path(date: CivilDate) -> Result<VaultPath, VaultError> {
    crate::dates::weekly_path(date)
}

/// Path of the monthly note for the calendar month containing `date`, named `YYYY-MM.md` under `Monthly/`
/// (D151, item 11). Pure: it never touches the disk. Implemented in `src/dates.rs`.
pub fn monthly_note_path(date: CivilDate) -> Result<VaultPath, VaultError> {
    crate::dates::monthly_path(date)
}

/// Values for template variables (REQ-TPL-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateContext {
    /// The note title, for `{{title}}`.
    pub title: String,
    /// The local date and time.
    pub now: CivilDateTime,
}

/// Expand `{{title}}`, `{{date}}`, `{{time}}`, `{{date:FORMAT}}` and `{{time:FORMAT}}` once.
/// Defaults are `YYYY-MM-DD` and `HH:mm`. Unknown `{{...}}` stays as written; nothing else is
/// interpreted (REQ-TPL-2, P4). Pure.
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn expand_template(template: &str, ctx: &TemplateContext) -> String {
    crate::dates::expand(template, ctx)
}

/// Merge template frontmatter into a note's frontmatter: existing keys win, only missing keys are
/// added, nothing is overwritten (REQ-TPL-4). Returns the edits as (range, text) pairs on `note`.
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn merge_template_frontmatter(note: &str, template: &str) -> Vec<(ByteRange, String)> {
    crate::dates::merge_frontmatter(note, template)
}

/// The page of a folder by convention (REQ-FOLD-1): the first of `conventions` (default
/// `index.md`, `README.md`, `_index.md`) that exists in the folder, then a note named like the folder.
///
/// Implemented in `src/dates.rs`. Written, not compiled.
pub fn folder_page(
    files: &[VaultPath],
    folder: &VaultPath,
    conventions: &[String],
) -> Option<VaultPath> {
    crate::dates::find_folder_page(files, folder, conventions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_paths_accept_plain_relative_paths() {
        let p = VaultPath::new("notes/sub/Idea.md").expect("valid");
        assert_eq!(p.as_str(), "notes/sub/Idea.md");
        assert_eq!(p.file_name(), "Idea.md");
        assert_eq!(p.stem(), "Idea");
        assert_eq!(
            p.parent(),
            Some(VaultPath::new("notes/sub").expect("valid"))
        );
        assert_eq!(VaultPath::new("top.md").expect("valid").parent(), None);
    }

    #[test]
    fn vault_paths_reject_escapes_and_oddities() {
        for bad in [
            "",
            "/abs.md",
            "a/../b.md",
            "a//b.md",
            "./a.md",
            "a\\b.md",
            "a/",
        ] {
            assert!(VaultPath::new(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn stem_handles_dotfiles_and_double_extensions() {
        assert_eq!(VaultPath::new(".hidden").expect("valid").stem(), ".hidden");
        assert_eq!(
            VaultPath::new("a/archive.tar.gz").expect("valid").stem(),
            "archive.tar"
        );
    }

    #[test]
    fn daily_settings_default_to_the_root_and_iso_dates() {
        let s = DailySettings::default();
        assert_eq!((s.folder.as_str(), s.format.as_str()), ("", "YYYY-MM-DD"));
    }
}
