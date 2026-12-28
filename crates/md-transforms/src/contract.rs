//! The `md-transforms` interface contract (task G0-5; REQ-CMD-3, REQ-CMD-4, REQ-TBL-1 to
//! REQ-TBL-7, REQ-XLS-1 to REQ-XLS-3, REQ-LNK-4). A compiling sketch; prose and rationale are in
//! `docs/code_documentation/interfaces/md-transforms.md`.
//!
//! Every function here is pure: it reads text, syntax and selections and returns a [`Transaction`]
//! that changes only the intended ranges (INV-RT-3). Nothing parses a note and writes it back (P2).

use regolith_markdown_syntax::SyntaxSnapshot;
use regolith_markdown_text_buffer::{Newline, Selection, TextSource, Transaction};

/// Inline formats toggled by commands (REQ-CMD-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineFormat {
    /// `**x**`
    Bold,
    /// `*x*`
    Italic,
    /// `~~x~~`
    Strikethrough,
    /// `==x==`
    Highlight,
    /// `` `x` ``
    InlineCode,
}

/// Block-level list kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// `- item`
    Bullet,
    /// `1. item`
    Numbered,
    /// `- [ ] item`
    Task,
}

/// Direction for moving a table row or column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Up (row) or left (column).
    Backward,
    /// Down (row) or right (column).
    Forward,
}

/// Table commands (REQ-TBL-4). The table is the one containing the selection head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCommand {
    /// Insert a row above or below the current row.
    InsertRow {
        /// Below rather than above.
        below: bool,
    },
    /// Delete the current row.
    DeleteRow,
    /// Insert a column left or right of the current column.
    InsertColumn {
        /// Right rather than left.
        right: bool,
    },
    /// Delete the current column.
    DeleteColumn,
    /// Move the current row.
    MoveRow(Move),
    /// Move the current column.
    MoveColumn(Move),
    /// Set the alignment of the current column.
    Align(regolith_markdown_syntax::Alignment),
    /// Sort body rows by the current column.
    SortByColumn {
        /// Descending rather than ascending.
        descending: bool,
    },
    /// Normalize padding and the delimiter row of this table only (REQ-TBL-5).
    Format,
    /// Tab: next cell; appends a row after the last cell (REQ-TBL-2). Moves the selection.
    NextCell,
    /// Shift-Tab: previous cell.
    PreviousCell,
}

/// A command (REQ-CMD-3). All emit standard markdown or the Obsidian dialect, never HTML color or font spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Toggle an inline format. Idempotent and invertible (REQ-CMD-4).
    Format(InlineFormat),
    /// Heading level 1 to 6, or a paragraph for `None`.
    Heading(Option<u8>),
    /// Toggle a list kind on the selected lines.
    List(ListKind),
    /// Toggle a blockquote.
    Quote,
    /// Wrap in a callout of this type.
    Callout {
        /// Type word.
        callout_type: String,
    },
    /// Insert or wrap a fenced code block.
    CodeBlock {
        /// Info string.
        language: Option<String>,
    },
    /// Insert an empty table.
    InsertTable {
        /// Body rows.
        rows: usize,
        /// Columns.
        columns: usize,
    },
    /// `---`
    HorizontalRule,
    /// Insert `[^n]` and its definition.
    Footnote,
    /// Toggle math: inline `$x$` or a `$$` block.
    Math {
        /// Block rather than inline.
        block: bool,
    },
    /// Wrap the selection (or the word) as a link.
    Link,
    /// Wrap the selection (or the word) as a wikilink.
    Wikilink,
    /// Insert an image link.
    Image,
    /// Indent list items, with children.
    Indent,
    /// Outdent list items, with children.
    Outdent,
    /// Remove inline markers around the selection.
    ClearFormatting,
    /// Convert the selected tab- or comma-separated block to a table (REQ-TBL-7). Tabs win if the
    /// block contains any; otherwise commas.
    ConvertToTable,
    /// A table command.
    Table(TableCommand),
}

/// Why a command did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransformError {
    /// The command needs the caret in a table (or list, ...) and it is not.
    NotApplicable,
    /// An argument is invalid (heading level 7, a table of 0 columns).
    InvalidArgument(String),
}

/// Everything a command may read.
pub struct TransformContext<'a> {
    /// The text.
    pub text: &'a dyn TextSource,
    /// The syntax tree at the same version.
    pub syntax: &'a dyn SyntaxSnapshot,
    /// Selections; commands act on the primary (first) one and map the others.
    pub selections: &'a [Selection],
    /// Line break for text the command writes (REQ-BUF-2).
    pub newline: Newline,
}

/// Run a command and return the transaction that performs it.
///
/// Implemented in `src/run.rs`. Written, not compiled.
pub fn apply(command: &Command, ctx: &TransformContext<'_>) -> Result<Transaction, TransformError> {
    crate::run::apply(command, ctx)
}

/// The test-friendly form of [`apply`]: `(text, selection)` in, `(text, selection)` out. This is how
/// the specification states its acceptance tests (6.12) and how the command-line tool runs commands.
///
/// Implemented in `src/run.rs`. Written, not compiled.
pub fn apply_to_str(
    command: &Command,
    text: &str,
    selection: Selection,
) -> Result<(String, Selection), TransformError> {
    crate::run::apply_to_str(command, text, selection)
}

/// A key the smart-typing layer may handle (5.9, REQ-TBL-2, REQ-TBL-3, AC-ED-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Enter: continues or ends a list item; moves down a table row (appending one on the last row).
    Enter,
    /// Shift-Enter: on a typed header row, scaffolds the delimiter row and one body row.
    ShiftEnter,
    /// Backspace: removes a table body row whose cells are all empty.
    Backspace,
    /// A typed character; a new header cell grows the delimiter row and every body row in place.
    Char(char),
}

/// Handle a key with smart behaviour and return the transaction that performs it (origin
/// `Typing`, one undo step).
///
/// [`TransformError::NotApplicable`] means "no smart behaviour here": the caller performs the
/// ordinary action for the key (insert the character, break the line, delete backwards).
/// Nothing is smart inside a fenced code block, and the caller must not call this during IME
/// composition (R4).
pub fn apply_key(key: Key, ctx: &TransformContext<'_>) -> Result<Transaction, TransformError> {
    crate::typing::apply_key(key, ctx)
}

/// The test-friendly form of [`apply_key`]: `(text, selection)` in, `(text, selection)` out.
pub fn apply_key_to_str(
    key: Key,
    text: &str,
    selection: Selection,
) -> Result<(String, Selection), TransformError> {
    crate::typing::apply_key_to_str(key, text, selection)
}

/// What a paste offers (REQ-XLS-1): plain text, and HTML when the source provides it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ClipboardPayload {
    /// `text/plain`. Spreadsheets place tab-separated text here.
    pub plain: Option<String>,
    /// `text/html`.
    pub html: Option<String>,
}

/// Paste settings (REQ-XLS-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasteOptions {
    /// Treat the first row as the header.
    pub first_row_is_header: bool,
    /// Right-align columns whose cells are all numbers.
    pub right_align_numbers: bool,
    /// Pasted cells above which the caller must ask for confirmation.
    pub confirm_above_cells: usize,
}

impl Default for PasteOptions {
    fn default() -> Self {
        PasteOptions {
            first_row_is_header: true,
            right_align_numbers: true,
            confirm_above_cells: 500,
        }
    }
}

/// The outcome of smart paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    /// Paste as plain text: nothing to convert.
    Plain,
    /// A conversion produced this text. One undo step.
    Converted(String),
    /// A conversion exists but is large; ask first (REQ-XLS-2).
    NeedsConfirmation {
        /// Number of cells.
        cells: usize,
    },
}

/// Decide how to paste `payload` over a selection whose text is `selected` (REQ-XLS-1, 5.9: a URL
/// over a selection becomes a link; spreadsheet data becomes a table; HTML becomes markdown).
/// The plain-paste shortcut never calls this (REQ-XLS-3).
///
/// Implemented in `src/paste.rs`. Written, not compiled.
pub fn convert_paste(
    payload: &ClipboardPayload,
    selected: &str,
    options: &PasteOptions,
) -> PasteOutcome {
    crate::paste::convert(payload, selected, options)
}

/// Copy a table as TSV, markdown or HTML (REQ-TBL-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCopyFormat {
    /// Tab-separated values.
    Tsv,
    /// Markdown pipe table.
    Markdown,
    /// HTML `<table>`.
    Html,
}

/// Render the table at `offset` in `text` in another format.
///
/// Implemented in `src/table.rs`. Written, not compiled.
pub fn copy_table(text: &str, offset: usize, format: TableCopyFormat) -> Option<String> {
    crate::table::copy(text, offset, format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_options_default_to_header_row_and_numeric_alignment() {
        let o = PasteOptions::default();
        assert!(o.first_row_is_header && o.right_align_numbers);
        assert!(o.confirm_above_cells > 0);
    }

    #[test]
    fn clipboard_payload_defaults_to_empty() {
        let p = ClipboardPayload::default();
        assert!(p.plain.is_none() && p.html.is_none());
    }
}
