//! Data access for bases: an immutable snapshot of every file, with an adapter over the index and
//! an in-memory implementation for tests.
//!
//! The `base` crate reads no files and does no I/O. [`BaseData::snapshot`] is called once per
//! evaluation and returns compact [`FileRecord`] values for every non-ignored vault file (notes,
//! attachments and `.base` files), so per-cell evaluation does not call the index again.

use std::collections::BTreeMap;

use regolith_markdown_index::{FileKind as IndexFileKind, Index, LinkRow};
use regolith_markdown_syntax::PropertyValue;

/// Broad file category for base rows and file properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCategory {
    /// Markdown note (`.md`).
    Note,
    /// Base document (`.base`).
    Base,
    /// PDF.
    Pdf,
    /// Image attachment.
    Image,
    /// Any other file.
    Other,
}

impl FileCategory {
    /// Lower-case word used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            FileCategory::Note => "note",
            FileCategory::Base => "base",
            FileCategory::Pdf => "pdf",
            FileCategory::Image => "image",
            FileCategory::Other => "other",
        }
    }
}

/// One outgoing link or embed, resolved against the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkTarget {
    /// Target text as written.
    pub target_text: String,
    /// Resolved vault path, when the link resolves.
    pub resolved: Option<String>,
    /// Whether this link is written as an embed.
    pub embed: bool,
    /// Fragment text (heading path, block id or page).
    pub fragment: Option<String>,
    /// Optional display alias (not reported by `Index::links_from`; memory data may set it).
    pub display: Option<String>,
}

impl LinkTarget {
    /// Whether the link or embed targets `path` (resolved, or by target text/name).
    pub fn targets(&self, path: &str) -> bool {
        let wanted = path.trim().trim_start_matches('/');
        let wanted_fold = regolith_markdown_index::fold_text(wanted);
        let wanted_name = wanted.rsplit('/').next().unwrap_or(wanted);
        let wanted_stem = wanted_name.rsplit_once('.').map_or(wanted_name, |(s, _)| s);
        if let Some(resolved) = &self.resolved {
            let resolved_fold = regolith_markdown_index::fold_text(resolved);
            if resolved_fold == wanted_fold {
                return true;
            }
            let resolved_name = resolved.rsplit('/').next().unwrap_or(resolved);
            let resolved_stem = resolved_name
                .rsplit_once('.')
                .map_or(resolved_name, |(s, _)| s);
            return regolith_markdown_index::fold_text(resolved_name)
                == regolith_markdown_index::fold_text(wanted_name)
                || regolith_markdown_index::fold_text(resolved_stem)
                    == regolith_markdown_index::fold_text(wanted_stem);
        }
        let target = self.target_text.trim().trim_start_matches('/');
        if target.is_empty() {
            return false;
        }
        let target_fold = regolith_markdown_index::fold_text(target);
        let target_name = target.rsplit('/').next().unwrap_or(target);
        let target_stem = target_name.rsplit_once('.').map_or(target_name, |(s, _)| s);
        target_fold == wanted_fold
            || regolith_markdown_index::fold_text(target_name)
                == regolith_markdown_index::fold_text(wanted_name)
            || regolith_markdown_index::fold_text(target_stem)
                == regolith_markdown_index::fold_text(wanted_stem)
            || target == wanted
            || target == wanted_name
            || target == wanted_stem
    }
}

/// One file row of a base evaluation snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRecord {
    /// Vault-relative path with `/`.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time, nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// Creation time when the platform reports it.
    pub created_ns: Option<i128>,
    /// File category.
    pub kind: FileCategory,
    /// Frontmatter properties (notes only), in file order.
    pub properties: Vec<(String, PropertyValue)>,
    /// Tags without `#`, including inline tags and frontmatter `tags`/`tag`.
    pub tags: Vec<String>,
    /// All outgoing links and embeds (notes only).
    pub links: Vec<LinkTarget>,
    /// Outgoing embeds (subset of `links`).
    pub embeds: Vec<LinkTarget>,
    /// Source paths of files linking to this file.
    pub backlinks: Vec<String>,
}

impl FileRecord {
    /// A bare file record with empty properties, tags, links and backlinks.
    pub fn new(path: impl Into<String>, kind: FileCategory) -> FileRecord {
        FileRecord {
            path: path.into(),
            size: 0,
            mtime_ns: 0,
            created_ns: None,
            kind,
            properties: Vec::new(),
            tags: Vec::new(),
            links: Vec::new(),
            embeds: Vec::new(),
            backlinks: Vec::new(),
        }
    }

    /// Creation time for `file.ctime`: the recorded birth time, or the modification time when the
    /// platform or file system did not report one (documented fallback).
    pub fn ctime_ns(&self) -> i128 {
        self.created_ns.unwrap_or(self.mtime_ns)
    }

    /// File name with extension.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// File name without its extension (everything before the last dot; dotfiles keep their name).
    pub fn basename(&self) -> &str {
        let name = self.name();
        match name.rfind('.') {
            Some(i) if i > 0 => &name[..i],
            _ => name,
        }
    }

    /// Extension without the dot, lower case.
    pub fn ext(&self) -> String {
        let name = self.name();
        match name.rfind('.') {
            Some(i) if i > 0 => name[i + 1..].to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    /// Containing folder, empty at the vault root.
    pub fn folder(&self) -> &str {
        self.path.rfind('/').map_or("", |i| &self.path[..i])
    }

    /// Look up a frontmatter property by exact key.
    pub fn property(&self, key: &str) -> Option<&PropertyValue> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Whether this file carries a tag, matching nested tags: `hasTag("project")` matches
    /// `project/alpha`; leading `#` is ignored.
    pub fn has_tag(&self, tag: &str) -> bool {
        let wanted = tag.trim().trim_start_matches('#').trim_matches('/');
        if wanted.is_empty() {
            return false;
        }
        let wanted_fold = regolith_markdown_index::fold_text(wanted);
        self.tags.iter().any(|t| {
            let name = t.trim().trim_start_matches('#').trim_matches('/');
            let folded = regolith_markdown_index::fold_text(name);
            folded == wanted_fold
                || folded
                    .strip_prefix(&wanted_fold)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    /// Whether this file is in `folder` or one of its subfolders. The root (`""` or `"/"`) matches
    /// every file. Comparison folds case and Unicode like vault link resolution.
    pub fn in_folder(&self, folder: &str) -> bool {
        let folder = folder.trim().trim_matches('/');
        if folder.is_empty() {
            return true;
        }
        let wanted = regolith_markdown_index::fold_text(folder);
        let file_folder = self.folder();
        if file_folder.is_empty() {
            return false;
        }
        let folded = regolith_markdown_index::fold_text(file_folder);
        folded == wanted
            || folded
                .strip_prefix(&wanted)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Whether this file has a property key (frontmatter key present, even if empty).
    pub fn has_property(&self, key: &str) -> bool {
        let key = key
            .strip_prefix("note.")
            .or_else(|| key.strip_prefix("this."))
            .unwrap_or(key);
        self.properties.iter().any(|(k, _)| k == key)
    }

    /// Whether this file has a link or embed to `other` (a vault path, file name or target text).
    pub fn has_link_to(&self, other: &str) -> bool {
        self.links.iter().any(|l| l.targets(other))
    }
}

/// An immutable snapshot of all files in the vault for one evaluation.
#[derive(Clone, Debug, Default)]
pub struct BaseSnapshot {
    /// Data version (index version).
    pub version: u64,
    /// Files in path order.
    pub files: Vec<FileRecord>,
    by_path: BTreeMap<String, usize>,
    by_folded: BTreeMap<String, usize>,
}

impl BaseSnapshot {
    /// Build a snapshot, sorting files by path for deterministic evaluation.
    pub fn new(version: u64, mut files: Vec<FileRecord>) -> BaseSnapshot {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut by_path = BTreeMap::new();
        let mut by_folded = BTreeMap::new();
        for (i, f) in files.iter().enumerate() {
            by_path.insert(f.path.clone(), i);
            by_folded
                .entry(regolith_markdown_index::fold_text(&f.path))
                .or_insert(i);
        }
        BaseSnapshot {
            version,
            files,
            by_path,
            by_folded,
        }
    }

    /// Look up a file by exact vault path.
    pub fn get(&self, path: &str) -> Option<&FileRecord> {
        self.by_path.get(path).and_then(|&i| self.files.get(i))
    }

    /// Look up a file by exact or folded path.
    pub fn get_folded(&self, path: &str) -> Option<&FileRecord> {
        if let Some(f) = self.get(path) {
            return Some(f);
        }
        self.by_folded
            .get(&regolith_markdown_index::fold_text(path))
            .and_then(|&i| self.files.get(i))
    }

    /// Resolve a link target text (`Board.base`, `notes/a.md`, `[[...]]` content without brackets)
    /// to a file in the snapshot: exact path, folded path, file name or stem, preferring the
    /// shortest matching path (RFC: name resolution). Returns `None` if nothing matches; ambiguity
    /// prefers the first in path order and is deterministic.
    pub fn resolve_target(&self, target: &str) -> Option<&FileRecord> {
        let t = target
            .trim()
            .trim_start_matches("./")
            .trim_start_matches('/');
        if t.is_empty() {
            return None;
        }
        if let Some(f) = self.get_folded(t) {
            return Some(f);
        }
        let folded = regolith_markdown_index::fold_text(t);
        let base = folded.rsplit('/').next().unwrap_or(&folded);
        let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
        let mut found: Option<&FileRecord> = None;
        for f in &self.files {
            let name = f.name();
            let folded_name = regolith_markdown_index::fold_text(name);
            let folded_stem = regolith_markdown_index::fold_text(f.basename());
            let path_folded = regolith_markdown_index::fold_text(&f.path);
            if folded_name == base
                || folded_stem == stem
                || path_folded == folded
                || path_folded.ends_with(&format!("/{folded}"))
            {
                // Prefer an exact path match, then shallower path.
                let better = match found {
                    None => true,
                    Some(prev) => {
                        let prev_exact = prev.path.eq_ignore_ascii_case(t);
                        let this_exact = f.path.eq_ignore_ascii_case(t);
                        this_exact
                            || (!prev_exact
                                && (f.path.matches('/').count(), &f.path)
                                    < (prev.path.matches('/').count(), &prev.path))
                    }
                };
                if better {
                    found = Some(f);
                }
            }
        }
        found
    }
}

/// The data source for a base evaluation. Implementations are pure reads of an existing snapshot
/// or index; they never read a file from disk themselves (the workspace index owns file reading).
pub trait BaseData {
    /// Changes whenever the underlying file data changes; part of result cache keys.
    fn version(&self) -> u64;
    /// Build the immutable snapshot once per evaluation.
    fn snapshot(&self) -> BaseSnapshot;
}

/// A [`BaseData`] adapter over the workspace [`Index`]. It calls the index only while building one
/// snapshot; evaluation itself holds no index references.
pub struct IndexBaseData<'a> {
    index: &'a dyn Index,
}

impl<'a> IndexBaseData<'a> {
    /// Wrap an index.
    pub fn new(index: &'a dyn Index) -> IndexBaseData<'a> {
        IndexBaseData { index }
    }
}

fn category(kind: IndexFileKind) -> FileCategory {
    match kind {
        IndexFileKind::Note => FileCategory::Note,
        IndexFileKind::Pdf => FileCategory::Pdf,
        IndexFileKind::Image => FileCategory::Image,
        IndexFileKind::Base => FileCategory::Base,
        IndexFileKind::Other => FileCategory::Other,
    }
}

fn link_target(row: &LinkRow) -> LinkTarget {
    LinkTarget {
        target_text: row.target_text.clone(),
        resolved: row.target.clone(),
        embed: row.kind == regolith_markdown_syntax::LinkKind::Embed,
        fragment: row.fragment.as_ref().map(|f| match f {
            regolith_markdown_syntax::LinkFragment::Heading(parts) => parts.join("#"),
            regolith_markdown_syntax::LinkFragment::Block(id) => format!("^{id}"),
            regolith_markdown_syntax::LinkFragment::Page(p) => format!("page={p}"),
        }),
        display: None,
    }
}

impl BaseData for IndexBaseData<'_> {
    fn version(&self) -> u64 {
        self.index.version()
    }

    fn snapshot(&self) -> BaseSnapshot {
        let infos = self.index.files();
        let notes: BTreeMap<String, regolith_markdown_index::NoteInfo> = self
            .index
            .notes()
            .into_iter()
            .map(|n| (n.path.clone(), n))
            .collect();
        let mut records: Vec<FileRecord> = Vec::with_capacity(infos.len());
        let mut backlinks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for info in infos {
            let is_note = info.kind == IndexFileKind::Note;
            let properties = if is_note {
                self.index
                    .properties(&info.path)
                    .into_iter()
                    .map(|p| (p.key, p.value))
                    .collect()
            } else {
                Vec::new()
            };
            let tags = notes
                .get(&info.path)
                .map(|n| n.tags.clone())
                .unwrap_or_default();
            let mut links = Vec::new();
            if is_note {
                for row in self.index.links_from(&info.path) {
                    if let Some(target) = &row.target
                        && target != &info.path
                    {
                        backlinks
                            .entry(target.clone())
                            .or_default()
                            .push(info.path.clone());
                    }
                    links.push(link_target(&row));
                }
            }
            let embeds = links.iter().filter(|l| l.embed).cloned().collect();
            records.push(FileRecord {
                path: info.path,
                size: info.size,
                mtime_ns: info.mtime_ns,
                created_ns: info.created_ns,
                kind: category(info.kind),
                properties,
                tags,
                links,
                embeds,
                backlinks: Vec::new(),
            });
        }
        for rec in &mut records {
            if let Some(mut sources) = backlinks.remove(&rec.path) {
                sources.sort();
                sources.dedup();
                rec.backlinks = sources;
            }
        }
        BaseSnapshot::new(self.index.version(), records)
    }
}

/// In-memory base data for unit tests, parity fixtures and previews.
#[derive(Clone, Debug, Default)]
pub struct MemoryData {
    /// Data version.
    pub version: u64,
    /// File records; order is normalized by the snapshot.
    pub files: Vec<FileRecord>,
}

impl MemoryData {
    /// Build from records and compute each record's backlinks from the outgoing links.
    pub fn new(version: u64, files: Vec<FileRecord>) -> MemoryData {
        let mut data = MemoryData { version, files };
        data.compute_backlinks();
        data
    }

    /// Add or replace a record (matching by path).
    pub fn set(&mut self, record: FileRecord) {
        if let Some(existing) = self.files.iter_mut().find(|f| f.path == record.path) {
            *existing = record;
        } else {
            self.files.push(record);
        }
    }

    /// Recompute `backlinks` from every record's outgoing links. Call after editing links in a
    /// test fixture; [`MemoryData::new`] does this automatically.
    pub fn compute_backlinks(&mut self) {
        for f in &mut self.files {
            f.backlinks.clear();
        }
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for f in &self.files {
            for l in &f.links {
                if let Some(target) = &l.resolved
                    && target != &f.path
                {
                    map.entry(target.clone()).or_default().push(f.path.clone());
                }
            }
        }
        for f in &mut self.files {
            if let Some(mut list) = map.remove(&f.path) {
                list.sort();
                list.dedup();
                f.backlinks = list;
            }
        }
    }
}

impl BaseData for MemoryData {
    fn version(&self) -> u64 {
        self.version
    }

    fn snapshot(&self) -> BaseSnapshot {
        BaseSnapshot::new(self.version, self.files.clone())
    }
}
