//! The `md-syntax` interface contract (task G0-5; section 5.4, REQ-LNK-2, REQ-LNK-5, REQ-LNK-6,
//! Appendix A). A compiling sketch; prose and rationale are in
//! `docs/code_documentation/interfaces/md-syntax.md`.
//!
//! Two tiers, held in agreement by the shared corpus F6 (D3):
//!
//! - the **editor tier**: [`parse`] and [`SyntaxService`], incremental and error-tolerant, which
//!   exposes the marker contract below;
//! - the **index-and-export tier**: [`scan`], a one-shot, strict extraction of links, tags,
//!   headings, block IDs, callouts and properties. It needs no incrementality and no `text-buffer`.
//!
//! All ranges are byte offsets into the buffer text at the snapshot's version. A node never refers
//! to text that is not in the buffer.

use std::ops::Range;
use std::sync::Arc;

use regolith_markdown_text_buffer::{Applied, TextSource, Version};

/// A half-open byte range.
pub type ByteRange = Range<usize>;

/// Identifies a node within one snapshot. Not stable across snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Node kinds: every construct of section 3.3. Mermaid fences and plugin blocks (dataview, tasks,
/// excalidraw, ...) are `CodeBlock` nodes; the caller decides from the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    // Blocks.
    /// The whole text. Always the root.
    Document,
    /// YAML frontmatter at the very start, fences included.
    Frontmatter,
    /// ATX or setext heading.
    Heading,
    /// A paragraph.
    Paragraph,
    /// `---`, `***`, `___`.
    ThematicBreak,
    /// A blockquote that is not a callout.
    BlockQuote,
    /// A blockquote whose first line is `[!type]`.
    Callout,
    /// A list. Its children are `ListItem`s.
    List,
    /// A list item, ordered or not, task or not.
    ListItem,
    /// The `[ ]` or `[x]` of a task item, a child of its `ListItem`.
    TaskCheckbox,
    /// Fenced or indented code.
    CodeBlock,
    /// A block of HTML.
    HtmlBlock,
    /// A GFM table.
    Table,
    /// A row of a table, header included.
    TableRow,
    /// A cell of a table row.
    TableCell,
    /// `[^label]: text`.
    FootnoteDefinition,
    /// `$$ ... $$`.
    MathBlock,
    /// A link reference definition: `[ref]: url`.
    LinkReferenceDefinition,
    /// A `[TOC]` line.
    TocMarker,
    // Inline.
    /// Plain text.
    Text,
    /// `*x*` or `_x_`.
    Emphasis,
    /// `**x**` or `__x__`.
    Strong,
    /// `~~x~~`.
    Strikethrough,
    /// `==x==`.
    Highlight,
    /// `` `x` ``.
    InlineCode,
    /// Inline, reference or shortcut link.
    Link,
    /// `<https://...>` or a bare URL.
    Autolink,
    /// `![alt](url)`.
    Image,
    /// `[[target#fragment|alias]]`.
    Wikilink,
    /// `![[target#fragment|size]]`.
    Embed,
    /// `#tag`.
    Tag,
    /// `^block-id`.
    BlockId,
    /// `%%comment%%`, inline or block.
    Comment,
    /// `$x$`.
    InlineMath,
    /// `[^label]`.
    FootnoteReference,
    /// `^[text]`.
    InlineFootnote,
    /// Inline HTML.
    InlineHtml,
    /// A hard line break.
    HardBreak,
    /// A backslash escape.
    Escape,
    /// An HTML entity.
    Entity,
}

/// A replacement shown instead of a marker: a bullet glyph for `-`, a box for `[ ]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Substitution {
    /// The marker bytes that the text replaces.
    pub marker: ByteRange,
    /// What to show.
    pub text: String,
}

/// Fold flag of a callout header: none, `+` (open) or `-` (closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// No fold suffix.
    None,
    /// `+`: foldable, open by default.
    Open,
    /// `-`: foldable, closed by default.
    Closed,
}

/// Column alignment from the delimiter row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    /// `---`
    None,
    /// `:--`
    Left,
    /// `:-:`
    Center,
    /// `--:`
    Right,
}

/// Table structure (5.4: rows, columns, cell ranges, alignment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableAttrs {
    /// Columns declared by the delimiter row.
    pub columns: usize,
    /// Rows including the header, excluding the delimiter row.
    pub rows: usize,
    /// One alignment per declared column.
    pub alignments: Vec<Alignment>,
    /// Cell content ranges per row, trimmed of padding. Ragged rows keep their own length: nothing
    /// is padded (REQ-TBL-6).
    pub cells: Vec<Vec<ByteRange>>,
}

/// Parts of `[[target#fragment|alias]]` and `![[target#fragment|size]]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiTarget {
    /// The note, file or path before `#` and `|`. May be empty (`[[#Heading]]`).
    pub target: ByteRange,
    /// Everything after the first `#` up to `|`, if present (`Heading#Sub`, `^block-id`, `page=3`).
    pub fragment: Option<ByteRange>,
    /// Everything after `|`. For an embed this may be a size (`300`, `300x200`); the caller decides.
    pub alias: Option<ByteRange>,
}

/// Per-kind data (5.4 `attrs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attrs {
    /// Nothing beyond the common fields.
    None,
    /// Heading level 1 to 6.
    Heading {
        /// The level.
        level: u8,
        /// Setext rather than ATX.
        setext: bool,
    },
    /// Link data.
    Link {
        /// Destination text, without angle brackets.
        destination: Option<ByteRange>,
        /// Title text.
        title: Option<ByteRange>,
        /// Reference label for `[text][ref]` and `[ref]`.
        reference: Option<ByteRange>,
    },
    /// Image data.
    Image {
        /// Alt text range.
        alt: ByteRange,
        /// Destination.
        destination: Option<ByteRange>,
    },
    /// Callout header data.
    Callout {
        /// The type word, without `!`.
        callout_type: ByteRange,
        /// Fold flag.
        fold: Fold,
        /// Custom title.
        title: Option<ByteRange>,
    },
    /// List item data.
    ListItem {
        /// Ordered rather than bulleted.
        ordered: bool,
        /// The number of an ordered item.
        number: Option<u64>,
    },
    /// Task checkbox data.
    TaskCheckbox {
        /// The status character: space, `x`, `X`, `/`, `-`, ...
        status: char,
    },
    /// Code block data.
    CodeBlock {
        /// The first word of the info string.
        language: Option<ByteRange>,
        /// Fenced rather than indented.
        fenced: bool,
    },
    /// Table data.
    Table(TableAttrs),
    /// `[[...]]`.
    Wikilink(WikiTarget),
    /// `![[...]]`.
    Embed(WikiTarget),
    /// Tag name without `#`.
    Tag {
        /// The name.
        name: ByteRange,
    },
    /// Block ID without `^`.
    BlockId {
        /// The id.
        id: ByteRange,
    },
    /// Footnote label.
    Footnote {
        /// The label.
        label: ByteRange,
    },
}

/// A syntax node with the marker contract (5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Position in the snapshot.
    pub id: NodeId,
    /// What it is.
    pub kind: NodeKind,
    /// The whole node, markers included. A block's range excludes its final line break.
    pub range: ByteRange,
    /// The content between the markers. Equals `range` when the node has no markers.
    pub content_range: ByteRange,
    /// Ranges that may be concealed, in order, before the content. For a block marker the range
    /// includes the space after it: `# ` for a heading, `- ` for a bullet.
    pub open_markers: Vec<ByteRange>,
    /// Ranges that may be concealed, in order, after the content. For a link this is `](url)`.
    pub close_markers: Vec<ByteRange>,
    /// A glyph to show in place of a marker, if any.
    pub substitution: Option<Substitution>,
    /// Per-kind data.
    pub attrs: Attrs,
    /// The parent; `None` only for the root.
    pub parent: Option<NodeId>,
    /// Children in document order. Their ranges lie inside `range`, in order and without overlap.
    pub children: Vec<NodeId>,
}

/// An immutable view of the syntax tree at one buffer version (readers: UI and workers).
pub trait SyntaxSnapshot: Send + Sync {
    /// The buffer version this tree describes.
    fn version(&self) -> Version;

    /// The `Document` node.
    fn root(&self) -> NodeId;

    /// A node. `id` must come from this snapshot.
    fn node(&self, id: NodeId) -> &Node;

    /// Number of nodes.
    fn node_count(&self) -> usize;

    /// The deepest node whose range contains `offset` (`start <= offset < end`). At the end of the
    /// text, or in a gap, the innermost enclosing node.
    fn deepest_node_at(&self, offset: usize) -> NodeId;

    /// Every node whose range intersects `range`, in document order, parents before children.
    fn nodes_in(&self, range: ByteRange) -> Vec<NodeId>;
}

/// What an update changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxChange {
    /// Bytes, in the new text, whose nodes may differ from before. On any uncertainty this grows,
    /// up to the whole document, rather than guess (5.4).
    pub dirty_range: ByteRange,
    /// The buffer version now described.
    pub version: Version,
}

/// Parser options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParseOptions {
    /// Show a single newline as a space (CommonMark) instead of a break (Obsidian). D21.
    pub strict_line_breaks: bool,
}

/// The editor-tier syntax service: owns a tree, updates it incrementally, hands out snapshots.
pub trait SyntaxService {
    /// Update after the buffer applied a transaction. `text` is the buffer after the change.
    fn apply(&mut self, text: &dyn TextSource, applied: &Applied) -> SyntaxChange;

    /// The current tree.
    fn snapshot(&self) -> Arc<dyn SyntaxSnapshot>;
}

/// Parse `text` and return a service for it (editor tier).
///
/// Block and inline parser in `src/blocks.rs` and `src/inline.rs`. [A] `SyntaxService::apply` rebuilds
/// the whole tree and reports the whole document as dirty, which the contract allows ("on any
/// uncertainty this grows, up to the whole document"). Written, not compiled.
pub fn parse(text: &str, options: &ParseOptions) -> Box<dyn SyntaxService> {
    crate::tree::new_service(text, options)
}

// ---------------------------------------------------------------------------------------------
// Index-and-export tier.

/// A property value, typed from YAML (REQ-LNK-5).
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    /// Text.
    Text(String),
    /// A list of strings.
    List(Vec<String>),
    /// A list whose elements are not all plain text (numbers, booleans, dates, nested values).
    /// All-text lists use [`PropertyValue::List`] for API compatibility.
    TypedList(Vec<PropertyValue>),
    /// A number.
    Number(f64),
    /// `true` or `false`.
    Checkbox(bool),
    /// `YYYY-MM-DD`.
    Date(String),
    /// `YYYY-MM-DDTHH:MM[:SS]`.
    DateTime(String),
    /// A value the scanner does not type (nested maps, anchors). Kept as raw text.
    Other(String),
}

/// One frontmatter key and the exact bytes a targeted edit may replace (5.8).
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    /// The key.
    pub key: String,
    /// Where the key text is.
    pub key_range: ByteRange,
    /// All lines of this key, including continuation and list lines, without the final line break.
    /// Replacing exactly this range changes this key and nothing else.
    pub lines: ByteRange,
    /// The typed value.
    pub value: PropertyValue,
}

/// The frontmatter block.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontmatterScan {
    /// From the opening `---` to the end of the closing `---` or `...` line, without its line break.
    pub range: ByteRange,
    /// Properties in file order.
    pub properties: Vec<Property>,
}

/// A heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingRef {
    /// Level 1 to 6.
    pub level: u8,
    /// Heading source text without the `#` markers, inline markup kept as written. This is
    /// the heading's identity: index heading rows, query `headings.text`, link fragments
    /// and jump-by-heading all compare against it, so it never changes spelling.
    pub text: String,
    /// The heading as rendered for display (Md 2): inline markers dropped (link, code,
    /// image and wikilink text kept; escapes and entities decoded; comments and HTML tags
    /// dropped). The outline and `[TOC]` draw this; identity stays [`HeadingRef::text`].
    pub plain: String,
    /// The heading line without its line break.
    pub range: ByteRange,
}

/// How a link is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// `[[...]]`
    Wikilink,
    /// `[text](target)` or an image `![alt](target)`.
    Markdown,
    /// `![[...]]`
    Embed,
}

/// The part of a link after `#`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkFragment {
    /// A heading path: `Heading#Sub` is `["Heading", "Sub"]`.
    Heading(Vec<String>),
    /// A block ID, without `^`.
    Block(String),
    /// A PDF page: `page=3`.
    Page(u32),
}

/// One link, for the links table (REQ-LNK-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRef {
    /// The whole link text in the note.
    pub range: ByteRange,
    /// How it is written.
    pub kind: LinkKind,
    /// The target, URL-decoded for markdown links, without fragment. Empty for `[[#Heading]]`.
    /// External URLs (`https://...`) are not links: they are not reported.
    pub target: String,
    /// Fragment.
    pub fragment: Option<LinkFragment>,
    /// Display text after `|`, or the markdown link text.
    pub alias: Option<String>,
    /// Found in frontmatter (a quoted wikilink in a property value).
    pub in_frontmatter: bool,
}

/// A tag (REQ-LNK-6, A.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagRef {
    /// `#tag` including the `#`, or the frontmatter value. For frontmatter, the whole value range.
    pub range: ByteRange,
    /// Name without `#`, nested with `/`.
    pub name: String,
    /// From frontmatter `tags`.
    pub from_frontmatter: bool,
}

/// A block ID (`^id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockIdRef {
    /// `^id` including the caret.
    pub range: ByteRange,
    /// The id.
    pub id: String,
}

/// A callout header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutRef {
    /// The header line without its line break.
    pub range: ByteRange,
    /// Type word as written, lower-cased.
    pub callout_type: String,
    /// Fold flag.
    pub fold: Fold,
    /// Title if present.
    pub title: Option<String>,
}

/// Everything the index needs from one note.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NoteScan {
    /// Frontmatter, if any.
    pub frontmatter: Option<FrontmatterScan>,
    /// Headings in order.
    pub headings: Vec<HeadingRef>,
    /// Links in order, including embeds.
    pub links: Vec<LinkRef>,
    /// Tags in order, inline then frontmatter.
    pub tags: Vec<TagRef>,
    /// Block IDs in order.
    pub block_ids: Vec<BlockIdRef>,
    /// Callouts in order.
    pub callouts: Vec<CalloutRef>,
}

/// Scan one note (index-and-export tier). Constructs inside code, math, comments and HTML are not
/// recognized (precedence in 5.4, negative cases in A.9).
///
/// The body is read with the same parser as the editor tier; the frontmatter is read by the
/// scanner in `src/scanner.rs`. Written, not compiled.
pub fn scan(text: &str) -> NoteScan {
    crate::scanner::scan_note(text)
}

/// The headings of a snapshot already parsed by the editor tier (Md 9b): the same
/// [`HeadingRef`]s [`scan`] reports for `text`, read from `snapshot` instead of a fresh parse,
/// so a caller that already holds a snapshot need not parse the note again. `text` is the text
/// the snapshot describes.
pub fn headings_of_snapshot(text: &str, snapshot: &dyn SyntaxSnapshot) -> Vec<HeadingRef> {
    crate::scanner::headings_of_snapshot(text, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_options_default_to_obsidian_line_breaks() {
        assert!(!ParseOptions::default().strict_line_breaks);
    }

    #[test]
    fn an_empty_scan_has_nothing_in_it() {
        let s = NoteScan::default();
        assert!(s.frontmatter.is_none() && s.links.is_empty() && s.tags.is_empty());
    }
}
