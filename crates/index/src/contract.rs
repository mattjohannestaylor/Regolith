//! The `index` interface contract (task G0-5; REQ-SRCH-1 to REQ-SRCH-11, REQ-LNK-2, REQ-LNK-3,
//! REQ-LNK-7, REQ-VLT-10). A compiling sketch; prose and rationale are in
//! `docs/code_documentation/interfaces/index.md`.
//!
//! The index holds everything derived from the vault: a full-text index, a metadata store (links,
//! tags, headings, block IDs, properties, tasks, file table) and a quick-switch matcher. All of it
//! is **rebuildable at any time** from the files (REQ-SRCH-1); nothing in it is the only copy of
//! anything. It reads files through [`IndexSource`], so it can be tested without a vault, and it
//! writes only into the cache directory it is given (INV-NOWRITE).

use std::ops::Range;
use std::path::PathBuf;

use regolith_markdown_syntax::{LinkFragment, LinkKind, PropertyValue};

/// A file the index may read: path relative to the vault root, `/`-separated, and its fingerprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    /// Path relative to the vault root.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// Creation time in nanoseconds since the Unix epoch where the platform reports it; `None`
    /// falls back to `mtime_ns` for `file.ctime`.
    pub created_ns: Option<i128>,
}

/// What kind of file a [`FileInfo`] row describes. This is the all-file view
/// used by bases; `Kind::Note` remains the only kind `Index::notes()` returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A Markdown note (`.md`).
    Note,
    /// A PDF.
    Pdf,
    /// An image attachment.
    Image,
    /// An Obsidian Bases document (`.base`).
    Base,
    /// Any other attachment or file.
    Other,
}

/// One file row for bases: every non-ignored file in path order, notes, attachments and bases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    /// Path relative to the vault root.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// Creation time in nanoseconds since the Unix epoch, when known.
    pub created_ns: Option<i128>,
    /// File kind.
    pub kind: FileKind,
}

/// Where the index gets files from. The workspace adapts a `Vault` to this; tests use memory.
pub trait IndexSource: Send + Sync {
    /// Every file that should be indexed (ignored paths are already left out), with fingerprints.
    fn files(&self) -> Result<Vec<SourceFile>, IndexError>;

    /// One file's fingerprint, or `None` if it is gone, ignored or not a file. Sources backed by a
    /// folder can answer with a single stat instead of walking the whole vault (D191); the default
    /// keeps in-memory sources working.
    fn stat(&self, path: &str) -> Result<Option<SourceFile>, IndexError> {
        Ok(self.files()?.into_iter().find(|f| f.path == path))
    }

    /// The exact bytes of a file.
    fn read(&self, path: &str) -> Result<Vec<u8>, IndexError>;

    /// Text extracted from a PDF or an image by OCR, if any (REQ-OCR-2; field "extracted text").
    fn extracted_text(&self, path: &str) -> Result<Option<String>, IndexError> {
        let _ = path;
        Ok(None)
    }
}

/// Why an index operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexError {
    /// The source failed.
    Source(String),
    /// The persisted index is unreadable. It is discarded and rebuilt; this is reported, not fatal.
    Corrupt(String),
    /// No such file in the index.
    NotFound(String),
}

/// Index settings.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct IndexOptions {
    /// Where to persist the index (`.regolith/cache/`). `None` keeps everything in memory and
    /// writes nothing.
    pub cache_dir: Option<PathBuf>,
}

/// A change reported by the watcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A file was created or modified.
    Upsert(String),
    /// A file was removed.
    Remove(String),
}

/// What an update did. `files_read` is how the "startup does not read every file" requirement is
/// observed (REQ-VLT-10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    /// Files whose bytes were read.
    pub files_read: usize,
    /// Files added or re-indexed.
    pub files_indexed: usize,
    /// Files dropped from the index.
    pub files_removed: usize,
    /// Files whose fingerprint was unchanged and that were not touched.
    pub files_unchanged: usize,
}

// ---- Queries (REQ-SRCH-5) ------------------------------------------------------------------------

/// A word or phrase in a query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    /// The text, without quotes or a leading minus.
    pub text: String,
    /// It was quoted: the words must be adjacent and in order.
    pub phrase: bool,
    /// It was written `-term`: notes containing it are excluded.
    pub negated: bool,
}

/// A filter in a query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    /// `tag:work`. A tag also matches its nested tags (`work/alpha`). A leading `#` is ignored.
    Tag(String),
    /// `path:Projects/`: the path contains this text.
    Path(String),
    /// `file:readme`: the file name contains this text.
    File(String),
    /// `prop:status=open`.
    Property {
        /// The key.
        key: String,
        /// The value to match.
        value: String,
    },
    /// `in:heading`: terms must match inside a heading.
    InHeading,
    /// `is:task`: notes with a task line matching the terms.
    IsTask,
    /// `kind:note`, `kind:pdf`, `kind:image`, `kind:other`.
    Kind(String),
}

/// A parsed query.
///
/// The default (empty) query — no terms, no filters — matches every document. That is
/// load-bearing, not an accident: filter-only searches (`tag:x`), negation-only searches
/// (`-term`) and the switcher's empty input all start from all documents and narrow from
/// there, so empty must mean "everything" for those forms to work at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// Words and phrases, in order.
    pub terms: Vec<Term>,
    /// Filters, in order.
    pub filters: Vec<Filter>,
}

/// Parse the query syntax of REQ-SRCH-5: `"quoted phrases"`, `-term`, `-"phrase"` and the filters
/// `tag:`, `path:`, `file:`, `prop:key=value`, `in:heading`, `is:task`, `kind:`. A filter value may be
/// quoted (`path:"My Folder/"`). An unknown `key:value` is an ordinary term `[A]`.
///
/// Implemented in `src/query.rs`. Written, not compiled.
pub fn parse_query(input: &str) -> Query {
    crate::query::parse(input)
}

/// How many typos a term of this length may have (REQ-SRCH-4): under 4 characters none, 4 to 7 one,
/// 8 or more two. Length is counted in characters, not bytes.
///
/// Implemented in `src/fuzzy.rs`. Written, not compiled.
pub fn max_edits(term: &str) -> u8 {
    crate::fuzzy::max_edits(term)
}

// ---- Results --------------------------------------------------------------------------------------

/// The fields of REQ-SRCH-2 that a hit can match in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The path.
    Path,
    /// The title (first heading, else file name).
    Title,
    /// Frontmatter aliases.
    Aliases,
    /// Any heading.
    Headings,
    /// Tags.
    Tags,
    /// Property values.
    Properties,
    /// Body text with markers stripped.
    Body,
    /// Code blocks and inline code (lower weight).
    Code,
    /// Text extracted from a PDF or image.
    Extracted,
    /// Outgoing link targets.
    Links,
}

/// A highlighted excerpt with the exact place to jump to (REQ-SRCH-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// The excerpt text.
    pub text: String,
    /// Byte ranges inside `text` to highlight.
    pub highlights: Vec<Range<usize>>,
    /// Zero-based line of the first match in the note.
    pub line: usize,
    /// Byte range of the first match in the note: where a jump lands.
    pub range: Range<usize>,
}

/// One note in the results.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    /// The note.
    pub path: String,
    /// Relevance; larger is better. Only the order is promised.
    pub score: f64,
    /// Up to `snippets_per_note` excerpts.
    pub snippets: Vec<Snippet>,
    /// Fields that matched.
    pub fields: Vec<Field>,
    /// The best match needed a typo allowance. Exact hits always score above fuzzy ones.
    pub fuzzy: bool,
}

/// Search settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    /// Most notes to return.
    pub limit: usize,
    /// Most snippets per note (REQ-SRCH-6 says three).
    pub snippets_per_note: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions {
            limit: 50,
            snippets_per_note: 3,
        }
    }
}

/// Score `pattern` against `text` with the quick switcher's matcher (REQ-SRCH-10, REQ-TPL-5): both are
/// folded first (Unicode normalization, case). `None` is no match; larger is better. Pure.
///
/// Implemented in `src/fuzzy.rs`. Written, not compiled.
pub fn switch_match_score(pattern: &str, text: &str) -> Option<u32> {
    let pattern = pattern.trim();
    if pattern.is_ascii() && text.is_ascii() {
        return crate::fuzzy::subsequence_score_ascii(pattern, text);
    }
    use regolith_markdown_vault_core::fold_name;
    crate::fuzzy::subsequence_score(&fold_name(pattern), &fold_name(text))
}

/// What a quick-switcher candidate matched on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchField {
    /// The file name.
    FileName,
    /// The title.
    Title,
    /// An alias.
    Alias,
    /// A heading.
    Heading,
}

/// A quick-switcher result (REQ-SRCH-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchHit {
    /// The note.
    pub path: String,
    /// What matched.
    pub matched: SwitchField,
    /// The heading, alias or title text that matched.
    pub matched_text: String,
    /// Match quality with recency and frequency boosts; larger is better.
    pub score: u32,
}

// ---- Metadata tables (REQ-SRCH-11, REQ-LNK-2, 3, 7) ----------------------------------------------

/// One row of the links table (REQ-LNK-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRow {
    /// The note containing the link.
    pub source: String,
    /// The link's bytes in the source.
    pub range: Range<usize>,
    /// The target as written (decoded for markdown links).
    pub target_text: String,
    /// The path it resolves to, or `None` if unresolved or ambiguous.
    pub target: Option<String>,
    /// Heading, block or page fragment.
    pub fragment: Option<LinkFragment>,
    /// How it is written.
    pub kind: LinkKind,
}

/// A backlink with its context (REQ-LNK-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlink {
    /// The linking note.
    pub source: String,
    /// The link's bytes in the source.
    pub range: Range<usize>,
    /// The line containing the link, as context.
    pub snippet: String,
}

/// A place where a note's title or alias appears as plain text (REQ-LNK-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    /// The note containing the text.
    pub source: String,
    /// The bytes of the mention in the source: what converting to a link replaces.
    pub range: Range<usize>,
    /// The title or alias that matched.
    pub matched: String,
}

/// A tag and how many notes carry it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCount {
    /// The name without `#`, nested with `/`.
    pub name: String,
    /// Notes carrying exactly this tag.
    pub notes: usize,
}

/// A heading, for `[[Note#` completion (REQ-LNK-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingRow {
    /// Level 1 to 6.
    pub level: u8,
    /// Text without markers.
    pub text: String,
    /// The heading line's bytes.
    pub range: Range<usize>,
}

/// A block ID, for `[[Note#^` completion (REQ-LNK-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockIdRow {
    /// The id without `^`.
    pub id: String,
    /// `^id` including the caret.
    pub range: Range<usize>,
}

/// A frontmatter property.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyRow {
    /// The key.
    pub key: String,
    /// The typed value.
    pub value: PropertyValue,
}

/// A task line, for the `tasks` crate (6.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    /// The note.
    pub path: String,
    /// Zero-based line number.
    pub line: usize,
    /// Byte offset of the start of the line.
    pub line_start: usize,
    /// The whole line, without its line break.
    pub text: String,
}

/// An appointment line, for the `tasks` crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppointmentRow {
    /// The note.
    pub path: String,
    /// Zero-based line number.
    pub line: usize,
    /// Byte offset of the start of the line.
    pub line_start: usize,
    /// The whole line, without its line break.
    pub text: String,
}

/// What the index knows about one note, for query blocks (6.18.7). Everything here was read when
/// the note was indexed; asking for it reads no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteInfo {
    /// The path in the vault.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time, nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// The title the index uses (first heading or file name).
    pub title: String,
    /// Aliases from the frontmatter.
    pub aliases: Vec<String>,
    /// Tags from the frontmatter and the text, without `#`, nested with `/`.
    pub tags: Vec<String>,
    /// Words in the note: runs of non-white-space characters.
    pub words: usize,
}

/// Fold text for comparison: case and Unicode normalization, the folding of the quick switcher.
/// Query blocks compare text with it (REQ-QRY-3).
pub fn fold_text(s: &str) -> String {
    regolith_markdown_vault_core::fold_name(s)
}

/// A compiled regular expression with a work limit, for the `matches` condition of query blocks
/// (REQ-QRY-3). It uses the index's own engine. A pattern that would take too long stops and
/// reports no match; it can never hang.
#[derive(Clone, Debug)]
pub struct TextPattern {
    re: crate::regex::Regex,
}

/// Longest pattern accepted by [`TextPattern::compile`], in characters.
pub const MAX_PATTERN_CHARS: usize = 200;
/// Longest text examined by [`TextPattern::is_match`], in characters; the rest is ignored.
pub const MAX_MATCH_CHARS: usize = 1_024;
/// Matching steps allowed per call of [`TextPattern::is_match`].
pub const MATCH_STEPS: u64 = 200_000;

impl TextPattern {
    /// Compile `pattern`. `(?i)` at the start makes it case-insensitive. Errors are short
    /// messages that name the problem.
    pub fn compile(pattern: &str) -> Result<TextPattern, String> {
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err(format!(
                "the pattern is longer than {MAX_PATTERN_CHARS} characters"
            ));
        }
        Ok(TextPattern {
            re: crate::regex::Regex::new(pattern)?,
        })
    }

    /// Whether the pattern matches anywhere in the first [`MAX_MATCH_CHARS`] characters of `text`.
    /// Gives up (false) after [`MATCH_STEPS`] steps.
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().take(MAX_MATCH_CHARS).collect();
        self.re.set_fuel(MATCH_STEPS);
        let found = self.re.find_from(&chars, 0).is_some();
        self.re.set_fuel(u64::MAX);
        found
    }
}

/// The index.
pub trait Index {
    /// Changes whenever the indexed content changes: a number that goes up with every `update`,
    /// `reconcile` and `rebuild`. Part of the cache key of query results (REQ-BLK-3, REQ-QRY-8).
    fn version(&self) -> u64;

    /// Every note (not other files), in path order, with what a query block may read.
    fn notes(&self) -> Vec<NoteInfo>;

    /// Every file in the vault (notes, attachments and base files), in path order, with the
    /// metadata a base evaluation needs. This is additive to `notes()` and leaves search, the
    /// Frontmatter Index and query blocks notes-only.
    fn files(&self) -> Vec<FileInfo>;

    /// Apply watcher changes (REQ-SRCH-7).
    fn update(&mut self, changes: &[Change]) -> Result<UpdateReport, IndexError>;

    /// Compare the source's fingerprints with the stored ones and index only what changed, added or
    /// vanished (REQ-SRCH-7, REQ-VLT-10). This is also how a fresh index is first filled.
    fn reconcile(&mut self) -> Result<UpdateReport, IndexError>;

    /// Discard everything and index every file again (REQ-SRCH-1). The results afterwards are the
    /// same as before for an unchanged vault.
    fn rebuild(&mut self) -> Result<UpdateReport, IndexError>;

    /// Full-text search (REQ-SRCH-2 to 8): one hit per note, best first.
    fn search(&self, query: &Query, options: &SearchOptions) -> Result<Vec<SearchHit>, IndexError>;

    /// The secondary exact or regular-expression mode over file content (REQ-SRCH-9).
    fn search_exact(
        &self,
        pattern: &str,
        regex: bool,
        options: &SearchOptions,
    ) -> Result<Vec<SearchHit>, IndexError>;

    /// The quick switcher (REQ-SRCH-10): fuzzy over file names, titles, aliases and headings.
    fn quick_switch(&self, input: &str, limit: usize) -> Vec<SwitchHit>;

    /// Record that a note was opened, for recency and frequency boosts.
    fn record_open(&mut self, path: &str);

    /// Number of files in the file table.
    fn file_count(&self) -> usize;

    /// A notice recorded when the index opened, such as a corrupt cache that was discarded
    /// and will be rebuilt (D358). Consumed once by the caller so it can be reported.
    fn take_open_notice(&mut self) -> Option<String> {
        None
    }

    /// Links written in `path`, resolved.
    fn links_from(&self, path: &str) -> Vec<LinkRow>;

    /// Links anywhere that resolve to `path`.
    fn links_to(&self, path: &str) -> Vec<LinkRow>;

    /// Backlinks to `path` with context (REQ-LNK-3).
    fn backlinks(&self, path: &str) -> Vec<Backlink>;

    /// Links that resolve to nothing (broken-link styling, REQ-LNK-2). Ambiguous links are not here.
    fn unresolved_links(&self) -> Vec<LinkRow>;

    /// Notes nothing links to and that link to nothing (orphan detection, REQ-LNK-2).
    fn orphans(&self) -> Vec<String>;

    /// Plain-text mentions of the titles and aliases of `path`, excluding spans already linked and
    /// code (REQ-LNK-3).
    fn unlinked_mentions(&self, path: &str) -> Vec<Mention>;

    /// All tags with counts, sorted by name.
    fn tags(&self) -> Vec<TagCount>;

    /// Headings of a note, in order.
    fn headings(&self, path: &str) -> Vec<HeadingRow>;

    /// Block IDs of a note, in order.
    fn block_ids(&self, path: &str) -> Vec<BlockIdRow>;

    /// Properties of a note, in file order.
    fn properties(&self, path: &str) -> Vec<PropertyRow>;

    /// Every task line in the vault, in path then line order.
    fn tasks(&self) -> Vec<TaskRow>;

    /// Every appointment line in the vault, in path then line order.
    fn appointments(&self) -> Vec<AppointmentRow>;
}

/// Open an index over `source`. With a cache directory that holds a valid index, its metadata is
/// loaded and **no file is read**; the caller then runs `reconcile` in the background (REQ-VLT-10).
/// With none, the index starts empty.
///
/// Implemented in `src/engine.rs`: an in-memory inverted index, persisted as one file. Written, not compiled.
pub fn open_index(
    source: Box<dyn IndexSource>,
    options: &IndexOptions,
) -> Result<Box<dyn Index>, IndexError> {
    crate::engine::open(source, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_options_default_to_three_snippets() {
        assert_eq!(SearchOptions::default().snippets_per_note, 3);
    }

    #[test]
    fn index_options_default_to_memory_only() {
        assert!(IndexOptions::default().cache_dir.is_none());
    }

    #[test]
    fn an_empty_query_has_nothing_in_it() {
        let q = Query::default();
        assert!(q.terms.is_empty() && q.filters.is_empty());
    }
}
