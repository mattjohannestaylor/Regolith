//! The vault: listing, reading, atomic saving, watching, links, recovery (REQ-VLT, REQ-LNK).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use regolith_markdown_syntax::{LinkRef, PropertyValue, scan};

use crate::contract::{
    FileEntry, FileKind, FileMeta, FileSystem, Fingerprint, LinkCandidate, LinkRecord, NoteFile,
    RecoveryEntry, RecoveryRelation, RecoveryStore, RenamePlan, RenameReport, Resolution,
    SaveOutcome, Vault, VaultError, VaultEvent, VaultOptions, VaultPath,
};
use crate::glob::{default_ignored, user_ignored};
use crate::resolve::resolve;
use crate::staged::{Staged, Stager};

/// More events than this in one poll mean a burst: the caller should reconcile with a scan.
const BURST_LIMIT: usize = 5_000;

/// FNV-1a over bytes: the content hash of a fingerprint.
pub(crate) fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub(crate) fn io_err(e: std::io::Error) -> VaultError {
    VaultError::Io(e.to_string())
}

/// Same size and content. The modification time is not compared: a `touch` is not a conflict.
pub(crate) fn same_content(a: &Fingerprint, b: &Fingerprint) -> bool {
    a.size == b.size && a.hash == b.hash
}

/// What a write may replace.
#[derive(Clone, Copy)]
pub(crate) enum Over {
    /// Whatever is there.
    Anything,
    /// Nothing: the name must be free.
    Nothing,
    /// The file with this size and modification time.
    Seen(u64, i128),
}

/// A cached alias list: the note's size and modification time when it was read, and the aliases found.
type AliasEntry = (u64, i128, Vec<String>);

pub(crate) struct VaultImpl {
    root: PathBuf,
    options: VaultOptions,
    fs: Arc<dyn FileSystem>,
    /// Temporary files made ahead of a save, at most one for each file.
    staged: Vec<Staged>,
    /// What the last scan saw, for change detection: path to (size, mtime).
    known: BTreeMap<String, (u64, i128)>,
    /// Aliases per note, cached by (size, mtime).
    aliases: Mutex<HashMap<String, AliasEntry>>,
    /// The globs read from `.regolithignore` (D252), and the (size, mtime) they were read at, so a
    /// change to the file is picked up by the next scan.
    file_globs: Vec<String>,
    file_globs_stamp: Option<(u64, i128)>,
    /// Tells this run's recovery snapshots from an earlier run's (D360).
    run_stamp: String,
}

impl VaultImpl {
    pub(crate) fn run_stamp(&self) -> &str {
        &self.run_stamp
    }

    pub(crate) fn new(
        root: &Path,
        options: &VaultOptions,
        fs: Box<dyn FileSystem>,
    ) -> Result<VaultImpl, VaultError> {
        let meta = fs.metadata(root).map_err(io_err)?;
        let is_dir = if meta.is_symlink {
            fs.canonicalize(root)
                .and_then(|c| fs.metadata(&c))
                .map(|m| m.is_dir)
                .unwrap_or(false)
        } else {
            meta.is_dir
        };
        if !is_dir {
            return Err(VaultError::Io(format!(
                "{} is not a directory",
                root.display()
            )));
        }
        let mut vault = VaultImpl {
            root: root.to_path_buf(),
            options: options.clone(),
            fs: Arc::from(fs),
            staged: Vec::new(),
            known: BTreeMap::new(),
            aliases: Mutex::new(HashMap::new()),
            file_globs: Vec::new(),
            file_globs_stamp: None,
            run_stamp: format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ),
        };
        vault.reload_ignore_file();
        vault.known = vault.scan_files()?;
        Ok(vault)
    }

    pub(crate) fn abs(&self, path: &VaultPath) -> PathBuf {
        let mut full = self.root.clone();
        for part in path.as_str().split('/') {
            full.push(part);
        }
        full
    }

    /// Intermediate-component containment (REQ-VLT-3): every component of `path` except the
    /// final one must resolve inside the vault root. The walk and the index already refuse to
    /// descend a symlinked folder; this extends the same rule to direct reads and writes, so
    /// `linkdir/note.md` with `linkdir` pointing outside cannot read, overwrite, or create
    /// files there. The final component is deliberately exempt: a file symlink as the last
    /// component may point anywhere and is written/read through (tested behaviour).
    ///
    /// The check canonicalizes the longest *existing* ancestor of the parent folder and
    /// compares it with the canonical root; the lexical remainder below it contains no links
    /// (missing components are plain names, and `VaultPath` admits no `..`), so creation under
    /// it stays inside. An intermediate link that cannot be canonicalized at all (dangling) is
    /// refused rather than skipped past. The residual check-then-use race (an ancestor swapped
    /// for a link after this check) is the same one the listing already accepts.
    pub(crate) fn ensure_intermediate_contained(&self, path: &VaultPath) -> Result<(), VaultError> {
        let canonical_root = self.fs.canonicalize(&self.root).map_err(io_err)?;
        let mut chain: Vec<PathBuf> = Vec::new();
        let mut current = match path.parent() {
            Some(parent) => self.abs(&parent),
            None => self.root.clone(),
        };
        loop {
            let at_root = current == self.root;
            chain.push(current.clone());
            if at_root {
                break;
            }
            match current.parent() {
                Some(parent) => current = parent.to_path_buf(),
                None => break,
            }
        }
        for ancestor in &chain {
            if self.fs.metadata(ancestor).is_err() {
                continue;
            }
            return match self.fs.canonicalize(ancestor) {
                Ok(canonical)
                    if canonical == canonical_root || canonical.starts_with(&canonical_root) =>
                {
                    Ok(())
                }
                Ok(_) => Err(VaultError::InvalidPath(format!(
                    "{} escapes the vault through an intermediate link",
                    path.as_str()
                ))),
                Err(_) => Err(VaultError::InvalidPath(format!(
                    "{} has an intermediate link that cannot be resolved inside the vault",
                    path.as_str()
                ))),
            };
        }
        Err(io_err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the vault root does not exist",
        )))
    }

    fn ignored(&self, path: &str) -> bool {
        default_ignored(path)
            || user_ignored(&self.options.ignore_globs, path)
            || user_ignored(&self.file_globs, path)
    }

    /// Read `.regolithignore` again when its size or time changed (D252). Returns whether the
    /// globs changed.
    fn reload_ignore_file(&mut self) -> bool {
        let file = self.root.join(crate::IGNORE_FILE);
        let stamp = self.fs.metadata(&file).ok().map(|m| (m.size, m.mtime_ns));
        if stamp == self.file_globs_stamp {
            return false;
        }
        self.file_globs_stamp = stamp;
        let globs = match stamp {
            Some(_) => self
                .fs
                .read(&file)
                .map(|b| crate::parse_ignore_file(&String::from_utf8_lossy(&b)))
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let changed = globs != self.file_globs;
        self.file_globs = globs;
        changed
    }

    /// Walk the vault: every non-ignored file and folder, sorted by path.
    fn walk(&self) -> Result<Vec<(String, FileKind, FileMeta)>, VaultError> {
        let mut out = Vec::new();
        let mut stack: Vec<String> = vec![String::new()];
        while let Some(dir) = stack.pop() {
            let abs = if dir.is_empty() {
                self.root.clone()
            } else {
                self.abs(&VaultPath::new(&dir)?)
            };
            let entries = match self.fs.read_dir(&abs) {
                Ok(e) => e,
                Err(e) if !dir.is_empty() => {
                    // A folder that vanished or cannot be read is skipped; the root must be readable.
                    let _ = e;
                    continue;
                }
                Err(e) => return Err(io_err(e)),
            };
            for entry in entries {
                let rel = if dir.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{dir}/{}", entry.name)
                };
                if self.ignored(&rel) {
                    continue;
                }
                if VaultPath::new(&rel).is_err() {
                    continue;
                }
                let meta = match self.fs.metadata(
                    &self
                        .root
                        .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)),
                ) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if entry.is_dir && !meta.is_symlink {
                    out.push((rel.clone(), FileKind::Folder, meta));
                    stack.push(rel);
                } else {
                    let kind = if is_markdown(&rel) {
                        FileKind::Note
                    } else if crate::contract::is_base(&rel) {
                        FileKind::Base
                    } else {
                        FileKind::Attachment
                    };
                    out.push((rel, kind, meta));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn scan_files(&self) -> Result<BTreeMap<String, (u64, i128)>, VaultError> {
        Ok(self
            .walk()?
            .into_iter()
            .filter(|(_, kind, _)| *kind != FileKind::Folder)
            .map(|(p, _, m)| (p, (m.size, m.mtime_ns)))
            .collect())
    }

    /// Forget what the last scan saw and take a fresh picture (after an operation of our own).
    pub(crate) fn refresh_known(&mut self) {
        if let Ok(fresh) = self.scan_files() {
            self.known = fresh;
        }
    }

    /// The real file behind a path (following symlinks) and its metadata.
    fn target_of(&self, path: &VaultPath) -> Result<(PathBuf, FileMeta), VaultError> {
        self.ensure_intermediate_contained(path)?;
        let abs = self.abs(path);
        let canonical = match self.fs.canonicalize(&abs) {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(VaultError::NotFound(path.clone()));
            }
            Err(e) => return Err(io_err(e)),
        };
        let meta = self.fs.metadata(&canonical).map_err(io_err)?;
        if meta.is_dir {
            return Err(VaultError::NotFound(path.clone()));
        }
        Ok((canonical, meta))
    }

    fn fingerprint_of(&self, canonical: &Path, meta: &FileMeta, bytes: &[u8]) -> Fingerprint {
        let _ = canonical;
        Fingerprint {
            size: bytes.len() as u64,
            mtime_ns: meta.mtime_ns,
            hash: hash_bytes(bytes),
        }
    }

    pub(crate) fn fingerprint(&self, path: &VaultPath) -> Result<Fingerprint, VaultError> {
        let (canonical, meta) = self.target_of(path)?;
        let bytes = self.fs.read(&canonical).map_err(io_err)?;
        Ok(self.fingerprint_of(&canonical, &meta, &bytes))
    }

    pub(crate) fn fs(&self) -> &dyn FileSystem {
        self.fs.as_ref()
    }

    /// Writes a file that [`Self::write_atomic`] can then move to `target`.
    /// `over` says that `target` is a file of the user's that is there now.
    pub(crate) fn stager_for(&self, target: &Path, over: bool) -> Option<Stager> {
        let stem = target.file_name()?.to_string_lossy().into_owned();
        Some(Stager::new(
            self.fs.clone(),
            target.parent()?.to_path_buf(),
            stem,
            over.then(|| target.to_path_buf()),
        ))
    }

    fn candidates(&self) -> Result<Vec<LinkCandidate>, VaultError> {
        let entries = self.walk()?;
        let mut out = Vec::new();
        for (path, kind, meta) in entries {
            if kind == FileKind::Folder {
                continue;
            }
            let Ok(vp) = VaultPath::new(&path) else {
                continue;
            };
            let aliases = if kind == FileKind::Note {
                self.aliases_of(&vp, &meta)
            } else {
                Vec::new()
            };
            out.push(LinkCandidate { path: vp, aliases });
        }
        Ok(out)
    }

    fn aliases_of(&self, path: &VaultPath, meta: &FileMeta) -> Vec<String> {
        if let Ok(cache) = self.aliases.lock()
            && let Some((size, mtime, list)) = cache.get(path.as_str())
            && *size == meta.size
            && *mtime == meta.mtime_ns
        {
            return list.clone();
        }
        let list = match self.fs.read(&self.abs(path)) {
            Ok(bytes) => aliases_in(&String::from_utf8_lossy(&bytes)),
            Err(_) => Vec::new(),
        };
        if let Ok(mut cache) = self.aliases.lock() {
            cache.insert(
                path.as_str().to_string(),
                (meta.size, meta.mtime_ns, list.clone()),
            );
        }
        list
    }

    pub(crate) fn all_candidates(&self) -> Result<Vec<LinkCandidate>, VaultError> {
        self.candidates()
    }

    pub(crate) fn walk_paths(&self) -> Result<Vec<(String, FileKind)>, VaultError> {
        Ok(self.walk()?.into_iter().map(|(p, k, _)| (p, k)).collect())
    }

    pub(crate) fn read_text(&self, path: &VaultPath) -> Result<String, VaultError> {
        let (canonical, _) = self.target_of(path)?;
        let bytes = self.fs.read(&canonical).map_err(io_err)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn records_for(
        &self,
        source: &VaultPath,
        text: &str,
        candidates: &[LinkCandidate],
    ) -> Vec<LinkRecord> {
        scan(text)
            .links
            .into_iter()
            .map(|link: LinkRef| LinkRecord {
                source: source.clone(),
                range: link.range.clone(),
                target_text: link.target.clone(),
                target: resolve(source, &link, candidates),
                fragment: link.fragment.clone(),
                kind: link.kind,
            })
            .collect()
    }

    /// Write `bytes` to a temporary file and move it to `target`. `Ok(false)` when `over` does not
    /// allow what is at the target by then; nothing has changed in that case.
    pub(crate) fn write_atomic(
        &mut self,
        target: &Path,
        bytes: &[u8],
        mode: Option<u32>,
        over: Over,
    ) -> Result<bool, VaultError> {
        // A bare filename's parent is `""`: use `"."` (J, D349) so the temp file is
        // created in — and the folder sync opens — the current directory, not the
        // empty path (which failed the sync and warned spuriously on every such save).
        let dir = target
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ready = self
            .staged
            .iter()
            .position(|s| s.is_for(&dir, &stem))
            .and_then(|at| self.staged.swap_remove(at).take(bytes));
        let ahead = ready.is_some();
        let temp = match ready {
            Some(temp) => temp,
            None => self.fs.create_temp_file(&dir, &stem).map_err(io_err)?,
        };
        let result = (|| -> std::io::Result<bool> {
            if !ahead {
                if mode.is_some() {
                    self.fs.inherit(target, &temp);
                }
                self.fs.write_all(&temp, bytes)?;
                self.fs.sync_file(&temp)?;
            }
            if let Some(mode) = mode {
                self.fs.set_mode(&temp, mode & 0o7777)?;
            }
            match over {
                Over::Anything => self.fs.rename(&temp, target)?,
                Over::Nothing => match self.fs.rename_new(&temp, target) {
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
                    done => done?,
                },
                // The write and the sync above can take a while on a slow disk. Another program may
                // have saved the file since it was compared (D10).
                Over::Seen(size, mtime_ns) => {
                    let now = self.fs.metadata(target)?;
                    if (now.size, now.mtime_ns) != (size, mtime_ns) {
                        return Ok(false);
                    }
                    self.fs.rename(&temp, target)?;
                }
            }
            // The rename has landed, so the bytes are on disk; syncing the folder only makes the
            // rename itself durable. A failure there is warned about, not reported as a failed
            // save (F11): every failure before the rename still returns `Err` below as before.
            let sync = {
                let (fs, dir, target) = (self.fs.clone(), dir.clone(), target.to_path_buf());
                move || {
                    if let Err(e) = fs.sync_dir(&dir) {
                        crate::warn::emit(&format!(
                            "warning: saved {} but syncing its folder failed ({e}); the file is on disk",
                            target.display()
                        ));
                    }
                }
            };
            // A save whose file was made ahead must not wait here either.
            if ahead {
                std::thread::spawn(sync);
            } else {
                sync();
            }
            Ok(true)
        })();
        if !matches!(result, Ok(true)) {
            // Best effort: under a real failure this removes the leftover; after a crash it cannot run.
            let _ = self.fs.remove_file(&temp);
        }
        result.map_err(io_err)
    }

    fn relative_to_root(&self, abs: &Path) -> Option<String> {
        let root = self
            .fs
            .canonicalize(&self.root)
            .unwrap_or_else(|_| self.root.clone());
        let rel = abs
            .strip_prefix(&root)
            .ok()
            .or_else(|| abs.strip_prefix(&self.root).ok())?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("/"))
        }
    }

    pub(crate) fn root_path(&self) -> &Path {
        &self.root
    }

    pub(crate) fn save_inner(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        expected: Option<&Fingerprint>,
    ) -> Result<SaveOutcome, VaultError> {
        // Before any parent creation below: a linked intermediate must not let a new file be
        // created outside the vault, and an escaped existing file must not be overwritten.
        self.ensure_intermediate_contained(path)?;
        let abs = self.abs(path);
        let (target, mode, over) = match expected {
            Some(expected) => {
                let (canonical, meta) = self.target_of(path)?;
                let current_bytes = self.fs.read(&canonical).map_err(io_err)?;
                let current = self.fingerprint_of(&canonical, &meta, &current_bytes);
                if !same_content(&current, expected) {
                    return Ok(SaveOutcome::Conflict { on_disk: current });
                }
                (canonical, meta.mode, Over::Seen(meta.size, meta.mtime_ns))
            }
            None => {
                if self.fs.metadata(&abs).is_ok() {
                    return Err(VaultError::AlreadyExists(path.clone()));
                }
                if let Some(parent) = abs.parent()
                    && self.fs.metadata(parent).is_err()
                {
                    self.fs.create_dir_all(parent).map_err(io_err)?;
                }
                (abs, None, Over::Nothing)
            }
        };
        if !self.write_atomic(&target, bytes, mode, over)? {
            if expected.is_none() {
                return Err(VaultError::AlreadyExists(path.clone()));
            }
            let (canonical, meta) = self.target_of(path)?;
            let now = self.fs.read(&canonical).map_err(io_err)?;
            return Ok(SaveOutcome::Conflict {
                on_disk: self.fingerprint_of(&canonical, &meta, &now),
            });
        }
        let meta = self.fs.metadata(&target).map_err(io_err)?;
        let fp = self.fingerprint_of(&target, &meta, bytes);
        // The application's own write must not come back as an event (REQ-VLT-4).
        if let Some(rel) = self.relative_to_root(&target)
            && !self.ignored(&rel)
        {
            self.known.insert(rel, (meta.size, meta.mtime_ns));
        }
        if let Ok(link_meta) = self.fs.metadata(&self.abs(path))
            && !self.ignored(path.as_str())
        {
            self.known.insert(
                path.as_str().to_string(),
                (link_meta.size, link_meta.mtime_ns),
            );
        }
        Ok(SaveOutcome::Saved(fp))
    }
}

pub(crate) fn is_markdown(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.len() > 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

/// The `aliases` (or `alias`) of a note's frontmatter.
fn aliases_in(text: &str) -> Vec<String> {
    let Some(fm) = scan(text).frontmatter else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for prop in fm.properties {
        if prop.key.eq_ignore_ascii_case("aliases") || prop.key.eq_ignore_ascii_case("alias") {
            match prop.value {
                PropertyValue::List(list) => out.extend(list),
                PropertyValue::TypedList(items) => {
                    for item in items {
                        match item {
                            PropertyValue::Text(t) => out.push(t),
                            PropertyValue::Number(n) => out.push(n.to_string()),
                            PropertyValue::Checkbox(b) => out.push(b.to_string()),
                            PropertyValue::Date(d) | PropertyValue::DateTime(d) => out.push(d),
                            PropertyValue::List(list) => out.extend(list),
                            PropertyValue::TypedList(nested) => {
                                for n in nested {
                                    if let PropertyValue::Text(t) = n {
                                        out.push(t);
                                    }
                                }
                            }
                            PropertyValue::Other(raw) => out.push(raw),
                        }
                    }
                }
                PropertyValue::Text(t) => out.push(t),
                _ => {}
            }
        }
    }
    out.retain(|a| !a.trim().is_empty());
    out
}

fn is_conflict_name(name: &str) -> bool {
    if name.contains(".sync-conflict-") {
        return true;
    }
    let mut from = 0;
    while let Some(open) = name[from..].find('(') {
        let open = from + open;
        if let Some(close) = name[open..].find(')') {
            if name[open..open + close].contains("conflicted copy") {
                return true;
            }
            from = open + 1;
        } else {
            break;
        }
    }
    false
}

impl Vault for VaultImpl {
    fn root(&self) -> &Path {
        &self.root
    }

    fn list(&self) -> Result<Vec<FileEntry>, VaultError> {
        let mut out = Vec::new();
        for (path, kind, meta) in self.walk()? {
            let Ok(vp) = VaultPath::new(&path) else {
                continue;
            };
            let created_ns = if kind == FileKind::Folder {
                None
            } else {
                self.fs
                    .created_ns(
                        &self
                            .root
                            .join(path.replace('/', std::path::MAIN_SEPARATOR_STR)),
                    )
                    .ok()
                    .flatten()
            };
            out.push(FileEntry {
                path: vp,
                kind,
                size: if kind == FileKind::Folder {
                    0
                } else {
                    meta.size
                },
                created_ns,
            });
        }
        Ok(out)
    }

    fn stager(&self, path: &VaultPath) -> Option<Stager> {
        self.ensure_intermediate_contained(path).ok()?;
        let (target, _) = self.target_of(path).ok()?;
        self.stager_for(&target, true)
    }

    fn offer_staged(&mut self, staged: Staged) {
        self.staged.retain(|s| !s.same_file(&staged));
        self.staged.push(staged);
    }

    fn read(&self, path: &VaultPath) -> Result<NoteFile, VaultError> {
        let (canonical, meta) = self.target_of(path)?;
        let bytes = self.fs.read(&canonical).map_err(io_err)?;
        let fingerprint = self.fingerprint_of(&canonical, &meta, &bytes);
        Ok(NoteFile {
            path: path.clone(),
            bytes,
            fingerprint,
        })
    }

    fn save(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        expected: Option<&Fingerprint>,
    ) -> Result<SaveOutcome, VaultError> {
        self.save_inner(path, bytes, expected)
    }

    fn poll_events(&mut self) -> Vec<VaultEvent> {
        self.reload_ignore_file();
        let Ok(fresh) = self.scan_files() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for (path, state) in &fresh {
            match self.known.get(path) {
                None => {
                    if let Ok(vp) = VaultPath::new(path) {
                        events.push(VaultEvent::Created(vp));
                    }
                }
                Some(old) if old != state => {
                    if let Ok(vp) = VaultPath::new(path) {
                        events.push(VaultEvent::Changed(vp));
                    }
                }
                Some(_) => {}
            }
        }
        for path in self.known.keys() {
            if !fresh.contains_key(path)
                && let Ok(vp) = VaultPath::new(path)
            {
                events.push(VaultEvent::Removed(vp));
            }
        }
        self.known = fresh;
        if events.len() > BURST_LIMIT {
            return vec![VaultEvent::NeedsReconcile];
        }
        events
    }

    fn is_ignored(&self, path: &VaultPath) -> bool {
        self.ignored(path.as_str())
    }

    fn conflict_copies(&self) -> Result<Vec<VaultPath>, VaultError> {
        let mut out: Vec<VaultPath> = self
            .walk()?
            .into_iter()
            .filter(|(_, kind, _)| *kind != FileKind::Folder)
            .filter(|(p, _, _)| is_conflict_name(p.rsplit('/').next().unwrap_or(p)))
            .filter_map(|(p, _, _)| VaultPath::new(&p).ok())
            .collect();
        out.sort();
        Ok(out)
    }

    fn link_candidates(&self) -> Result<Vec<LinkCandidate>, VaultError> {
        self.candidates()
    }

    fn resolve_link(&self, from: &VaultPath, link: &LinkRef) -> Resolution {
        match self.candidates() {
            Ok(c) => resolve(from, link, &c),
            Err(_) => Resolution::Unresolved,
        }
    }

    fn links_from(&self, path: &VaultPath) -> Result<Vec<LinkRecord>, VaultError> {
        let text = self.read_text(path)?;
        let candidates = self.candidates()?;
        Ok(self.records_for(path, &text, &candidates))
    }

    fn links_to(&self, path: &VaultPath) -> Result<Vec<LinkRecord>, VaultError> {
        let candidates = self.candidates()?;
        let mut out = Vec::new();
        for cand in &candidates {
            if !is_markdown(cand.path.as_str()) {
                continue;
            }
            let Ok(text) = self.read_text(&cand.path) else {
                continue;
            };
            for record in self.records_for(&cand.path, &text, &candidates) {
                let hit = match &record.target {
                    Resolution::Resolved(p) => p == path,
                    Resolution::Ambiguous(_) | Resolution::Unresolved => false,
                };
                if hit {
                    out.push(record);
                }
            }
        }
        Ok(out)
    }

    fn plan_rename(&self, from: &VaultPath, to: &VaultPath) -> Result<RenamePlan, VaultError> {
        crate::rename::plan(self, from, to)
    }

    fn apply_rename(&mut self, plan: &RenamePlan) -> Result<RenameReport, VaultError> {
        crate::rename::apply(self, plan)
    }

    fn recovery(&mut self) -> &mut dyn RecoveryStore {
        self
    }
}

impl RecoveryStore for VaultImpl {
    fn snapshot(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        base: Option<Fingerprint>,
    ) -> Result<(), VaultError> {
        crate::recovery::snapshot(self, path, bytes, base)
    }

    fn stage(
        &mut self,
        path: &VaultPath,
        bytes: &[u8],
        base: Option<Fingerprint>,
    ) -> Option<(Stager, Vec<u8>)> {
        crate::recovery::stage(self, path, bytes, base)
    }

    fn pending(&self) -> Result<Vec<RecoveryEntry>, VaultError> {
        crate::recovery::pending(self)
    }

    fn discard(&mut self, id: u64) -> Result<(), VaultError> {
        crate::recovery::discard(self, id)
    }
}

/// Relation of a recovery snapshot to the file on disk (used by `recovery`).
pub(crate) fn relation(
    vault: &VaultImpl,
    path: &VaultPath,
    base: Option<&Fingerprint>,
) -> RecoveryRelation {
    match vault.fingerprint(path) {
        Err(_) => RecoveryRelation::DiskMissing,
        Ok(now) => match base {
            Some(base) if same_content(&now, base) => RecoveryRelation::DiskUnchanged,
            _ => RecoveryRelation::DiskChanged,
        },
    }
}
