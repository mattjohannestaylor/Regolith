//! The `editor-core` interface contract (task G0-5; section 5.2, 5.5, 5.6, 5.11, REQ-ED-1 to
//! REQ-ED-6, REQ-ED-11 to REQ-ED-13, invariants INV-ED-1 to INV-ED-6). A compiling sketch; prose
//! and rationale are in `docs/contributor/interfaces/editor-core.md`.
//!
//! This crate is headless: no window, no GPU, no toolkit (INV-ARCH-1). Geometry (rectangles, hit
//! testing, scrolling) lives in the engine adapter in `editor-ui`; here positions are expressed in
//! display lines and display columns. If an existing engine is adopted (D1), this contract
//! describes what the adapter must observably do, and the same tests apply (5.11).
//!
//! Decorations and the display map are pure functions of their inputs (INV-ED-5).

use std::ops::Range;
use std::sync::Arc;

// The syntax types that appear in this crate's signatures are re-exported for the layers above (D49).
pub use regolith_markdown_syntax::{Attrs, ByteRange, Node, NodeId, NodeKind, SyntaxSnapshot};
// The text-buffer types that appear in this crate's signatures are re-exported so that `workspace`
// (which may depend on `editor-core` but not on `text-buffer`, section 4.2) can name them (D49).
pub use regolith_markdown_text_buffer::{
    Applied, ApplyError, Assoc, Change, EditDelta, FileFormat, Newline, OpenError, Origin,
    Selection, Transaction, Version,
};
use regolith_markdown_transforms::{Command, TransformError};
// The smart-input types that appear in this crate's signatures (5.9).
pub use regolith_markdown_transforms::{ClipboardPayload, Key, PasteOptions};

/// How a paste is performed (5.9, REQ-XLS-1 to REQ-XLS-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteMode {
    /// Convert where a conversion applies: a URL over a selection, spreadsheet data, HTML.
    Smart,
    /// The user confirmed a large conversion that [`PasteResult::NeedsConfirmation`] asked about.
    SmartConfirmed,
    /// The plain-paste shortcut: the `text/plain` payload is inserted as it is. Conversion is never
    /// consulted (REQ-XLS-3).
    Plain,
}

/// What a paste did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteResult {
    /// The text was inserted, converted or not. One undo step.
    Done(Applied),
    /// A conversion exists but is large; nothing changed. Ask, then paste with
    /// [`PasteMode::SmartConfirmed`] (REQ-XLS-2).
    NeedsConfirmation {
        /// Number of cells.
        cells: usize,
    },
    /// The payload had nothing this mode can insert (no `text/plain`).
    NothingToPaste,
}

/// The three modes of REQ-ED-1. Switching keeps caret, selection, scroll and undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorMode {
    /// Rendered markup with reveal rules (the default).
    LivePreview,
    /// Plain source, nothing concealed.
    Source,
    /// Rendered and read-only.
    Reading,
}

/// Style of a `Mark` decoration (5.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkStyle {
    /// Bold weight.
    pub bold: bool,
    /// Italic slant.
    pub italic: bool,
    /// Strikethrough.
    pub strikethrough: bool,
    /// Underline (links).
    pub underline: bool,
    /// Highlight background.
    pub highlight: bool,
    /// Code font class instead of the prose font.
    pub code: bool,
}

/// Line-level styling (5.5 `LineStyle`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineStyle {
    /// Heading scale for level 1 to 6.
    Heading(u8),
    /// A quote bar at this nesting depth.
    Quote(u8),
    /// A callout box of this type.
    Callout(String),
    /// Hanging indent for list continuation lines, in columns.
    ListIndent(u8),
}

/// What a widget shows (5.8). Used for both inline boxes and block slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    /// A task box.
    Checkbox {
        /// Whether it is checked.
        checked: bool,
    },
    /// An image.
    Image,
    /// Typeset math.
    Math,
    /// A table grid.
    Table,
    /// A fenced code block with chrome.
    CodeBlock,
    /// A Mermaid diagram.
    Mermaid,
    /// A registered rich block (6.18.3): `rg-chart`, `rg-query`, `rg-svg` or `rg-html`. The kind
    /// is the registry's word. The fence is replaced by the drawn block unless a selection
    /// endpoint is inside it; the note's text is never changed (REQ-BLK-2).
    Block(&'static str),
    /// An embedded note, heading or block.
    Embed,
    /// The frontmatter properties panel.
    Properties,
    /// A footnote definition area.
    Footnote,
    /// A `[TOC]` line drawn as a live, clickable table of contents (REQ-TOC-2). The source line is
    /// never replaced by generated text; the entries come from the note's headings.
    Toc,
}

/// Identifies a widget instance for the providers (images, diagrams).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetId(pub u64);

/// What an overlay marks (5.5). Other subsystems contribute overlays through the same mechanism.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayKind {
    /// Search results.
    SearchMatch,
    /// Find-in-note matches (REQ-ED-12).
    FindMatch,
    /// Spelling squiggles (REQ-ED-10).
    Spelling,
    /// Git inline diff.
    GitDiff,
    /// A link that does not resolve.
    BrokenLink,
    /// The line with the caret.
    CurrentLine,
    /// A diagnostic, such as a Mermaid error.
    Diagnostic,
}

/// Where a decoration came from. Decorations resolve by priority, then by this order, then by
/// insertion order, so the result is deterministic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationSource {
    /// Derived from the syntax tree and reveal rules.
    Syntax,
    /// Contributed by another subsystem.
    Overlay(OverlayKind),
}

/// The kinds of 5.5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecorationKind {
    /// Style span.
    Mark(MarkStyle),
    /// Hide a range, optionally showing text instead.
    Conceal {
        /// Replacement text, such as a bullet glyph.
        substitution: Option<String>,
    },
    /// Line style, applied to every line the range touches.
    LineStyle(LineStyle),
    /// A box in the text flow.
    InlineWidget(WidgetKind),
    /// A widget replacing a whole line range.
    BlockWidget(WidgetKind),
    /// Hide lines behind a placeholder.
    Fold,
    /// A gutter mark (fold chevron, git change).
    Gutter,
}

/// One decoration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    /// The bytes it applies to.
    pub range: ByteRange,
    /// What it does.
    pub kind: DecorationKind,
    /// Higher wins.
    pub priority: i32,
    /// Where it came from.
    pub source: DecorationSource,
}

/// Which side of a position an offset sticks to where a display position is ambiguous (before or
/// after a concealed range, at a wrap).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinity {
    /// Stay with the preceding text.
    Upstream,
    /// Stay with the following text.
    Downstream,
}

/// A position in the display: a display line and a column counted in grapheme clusters of the
/// displayed text (concealed text does not count; substitutions do).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DisplayPosition {
    /// Display line, from 0.
    pub line: usize,
    /// Display column, from 0.
    pub column: usize,
}

/// One piece of a display line (5.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Source text shown as is.
    Text {
        /// Source bytes.
        src_range: ByteRange,
        /// Combined style.
        style: MarkStyle,
    },
    /// Source bytes replaced by other text.
    Substitution {
        /// Source bytes.
        src_range: ByteRange,
        /// What is shown.
        text: String,
        /// Combined style.
        style: MarkStyle,
    },
    /// A box in the text flow.
    InlineBox {
        /// Source bytes.
        src_range: ByteRange,
        /// Size hint in logical pixels.
        size: (u32, u32),
        /// The widget.
        widget: WidgetId,
    },
    /// Source bytes that are not shown.
    Concealed {
        /// Source bytes.
        src_range: ByteRange,
    },
    /// A whole block replaced by a widget.
    BlockSlot {
        /// Source bytes.
        src_range: ByteRange,
        /// The widget.
        widget: WidgetId,
        /// Height hint in logical pixels.
        height_hint: u32,
    },
}

/// A line of the display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLine {
    /// The source lines it covers, without the final line break.
    pub src_range: ByteRange,
    /// Its pieces, in order. Together they tile `src_range`.
    pub segments: Vec<Segment>,
}

/// The display map: the buffer seen through the decorations (5.6). Derived data; every edit goes
/// through the buffer (INV-ED-4).
pub trait DisplayMap {
    /// Number of display lines.
    fn line_count(&self) -> usize;

    /// A display line.
    fn line(&self, index: usize) -> &DisplayLine;

    /// Where a source offset is displayed. Offsets inside a concealed range snap first.
    fn src_to_display(&self, offset: usize, affinity: Affinity) -> DisplayPosition;

    /// The source offset at a display position.
    fn display_to_src(&self, position: DisplayPosition) -> usize;

    /// Whether the caret may rest at `offset`. Offsets strictly inside a concealed range may not (INV-ED-2).
    fn is_caret_valid(&self, offset: usize) -> bool;

    /// The nearest caret-valid offset: the start or the end of the concealed range, by `affinity`.
    fn snap_to_caret_valid(&self, offset: usize, affinity: Affinity) -> usize;
}

/// A find-in-note query (REQ-ED-12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindQuery {
    /// Text or regular expression.
    pub pattern: String,
    /// `pattern` is a regular expression.
    pub regex: bool,
    /// Match case.
    pub case_sensitive: bool,
    /// Match whole words only.
    pub whole_word: bool,
}

/// Why an editor operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorError {
    /// A command could not run.
    Transform(TransformError),
    /// A transaction was refused.
    Apply(ApplyError),
    /// The editor is in Reading mode.
    ReadOnly,
    /// A bad query, such as an invalid regular expression.
    BadQuery(String),
    /// A widget edit named an offset that is not the target it expects.
    NotAWidget,
}

/// The headless editor: buffer, syntax, selections, reveal state, overlays and the display map,
/// kept consistent. This is what `editor-ui` drives and what the acceptance tests of 5.13 exercise.
pub trait Editor {
    /// Buffer version.
    fn version(&self) -> Version;

    /// The text, byte-exact (REQ-ED-2).
    fn text(&self) -> String;

    /// The bytes to write to disk: the byte order mark if the file had one, then the text exactly,
    /// with every line break as it was read (REQ-ED-2, REQ-BUF-2). D49.
    fn to_bytes(&self) -> Vec<u8>;

    /// Whether the text differs from the last saved or loaded text. Undoing back to it is clean. D49.
    fn is_dirty(&self) -> bool;

    /// Record that the current text is what is on disk. D49.
    fn mark_saved(&mut self);

    /// Replace the content with `bytes` from disk. The new text becomes the baseline, history is
    /// cleared, the version advances and the editor is clean, whether or not it was dirty: the caller
    /// decides first (REQ-VLT-5). Same semantics as `TextBuffer::reload`. D49.
    fn reload(&mut self, bytes: &[u8]) -> Result<Applied, OpenError>;

    /// The current mode.
    fn mode(&self) -> EditorMode;

    /// Change the mode, keeping selections and history (REQ-ED-1). Changing mode never edits the text.
    fn set_mode(&mut self, mode: EditorMode);

    /// Apply a transaction.
    fn apply(&mut self, tx: Transaction) -> Result<Applied, EditorError>;

    /// Run a command from `md-transforms` on the current selections.
    fn execute(&mut self, command: &Command) -> Result<Applied, EditorError>;

    /// A widget edit (REQ-ED-6): toggle the task box whose `[` is at `checkbox_offset`. The edit
    /// replaces exactly the one status character and nothing else, as one undo step. A space becomes
    /// `x`; `x` and `X` become a space; any other status becomes `x` `[A]`.
    /// Handle a key that has smart behaviour here (list continuation, table Enter, Shift-Enter,
    /// Backspace and header growth, 5.9). `Ok(None)` means the key has no smart meaning at the caret,
    /// or a composition is active (R4): the caller does the ordinary thing. One undo step.
    fn type_key(&mut self, key: Key) -> Result<Option<Applied>, EditorError>;

    /// Paste over the primary selection as one undo step (5.9). `PasteMode::Plain` never converts
    /// (REQ-XLS-3).
    fn paste(
        &mut self,
        payload: &ClipboardPayload,
        mode: PasteMode,
        options: &PasteOptions,
    ) -> Result<PasteResult, EditorError>;

    fn toggle_task(&mut self, checkbox_offset: usize) -> Result<Applied, EditorError>;

    /// Undo one step, restoring the selection.
    fn undo(&mut self) -> Option<Applied>;

    /// Redo one step.
    fn redo(&mut self) -> Option<Applied>;

    /// Current selections. The first is primary.
    fn selections(&self) -> &[Selection];

    /// Replace the selections. This changes reveal state and nothing else: never the text (R5).
    fn set_selections(&mut self, selections: Vec<Selection>);

    /// An IME composition started or ended. While active, reveal state is frozen (R4).
    fn set_composition(&mut self, active: bool);

    /// Replace all overlays of `kind`.
    fn set_overlay(&mut self, kind: OverlayKind, ranges: Vec<ByteRange>);

    /// Resolved decorations touching `range`, in paint order (priority, then source, then insertion).
    fn decorations(&self, range: ByteRange) -> Vec<Decoration>;

    /// The display map for the current text, decorations and reveal state.
    fn display_map(&self) -> &dyn DisplayMap;

    /// The syntax tree for the current text.
    fn syntax(&self) -> Arc<dyn SyntaxSnapshot>;

    /// Source bytes for copying `selection`: exactly the buffer bytes between its endpoints (INV-ED-3).
    fn copy(&self, selection: Selection) -> String;

    /// Matches of a query, in order (REQ-ED-12).
    fn find(&self, query: &FindQuery) -> Result<Vec<ByteRange>, EditorError>;

    /// Replace every match as one undo step (REQ-ED-12).
    fn replace_all(&mut self, query: &FindQuery, replacement: &str)
    -> Result<Applied, EditorError>;

    /// Folded ranges. Fold state lives in `state.toml`, never in the note (REQ-ED-13).
    fn folds(&self) -> Vec<ByteRange>;

    /// Replace the folded ranges.
    fn set_folds(&mut self, folds: Vec<ByteRange>);
}

/// Create an editor for `text` (byte-exact, REQ-ED-3: creating one never changes anything).
///
/// Not implemented yet: the editor tier follows the engine validation (D1, Gate 1 track A).
pub fn new_editor(text: &str) -> Box<dyn Editor> {
    crate::editor::new_editor(text)
}

/// Create an editor from file bytes: keeps a byte order mark and every line break as read, and
/// fails on bytes that are not UTF-8 (REQ-BUF-3). `workspace` opens documents with this. D49.
///
/// Not implemented yet: the editor tier follows the engine validation (D1, Gate 1 track A).
pub fn open_editor(bytes: &[u8]) -> Result<Box<dyn Editor>, OpenError> {
    crate::editor::open_editor(bytes)
}

/// Helper for tests and callers: the ranges concealed in `decorations`.
pub fn concealed_ranges(decorations: &[Decoration]) -> Vec<Range<usize>> {
    decorations
        .iter()
        .filter(|d| matches!(d.kind, DecorationKind::Conceal { .. }))
        .map(|d| d.range.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conceal(range: Range<usize>) -> Decoration {
        Decoration {
            range,
            kind: DecorationKind::Conceal { substitution: None },
            priority: 0,
            source: DecorationSource::Syntax,
        }
    }

    #[test]
    fn concealed_ranges_picks_only_conceal_decorations() {
        let ds = vec![
            conceal(0..2),
            Decoration {
                range: 2..6,
                kind: DecorationKind::Mark(MarkStyle::default()),
                priority: 0,
                source: DecorationSource::Syntax,
            },
            conceal(6..8),
        ];
        assert_eq!(concealed_ranges(&ds), vec![0..2, 6..8]);
    }

    #[test]
    fn display_positions_order_by_line_then_column() {
        assert!(DisplayPosition { line: 0, column: 9 } < DisplayPosition { line: 1, column: 0 });
    }
}
