//! The `text-buffer` interface contract (task G0-5, requirements REQ-BUF-1 to REQ-BUF-7).
//!
//! This file is a compiling sketch, not an implementation. Prose and rationale are in
//! `docs/code_documentation/interfaces/text-buffer.md`.
//!
//! Conventions that hold for the whole crate:
//!
//! - Every offset is a **UTF-8 byte offset** into the buffer text. The byte order mark, when a file
//!   has one, is not part of the text: offsets start after it (REQ-BUF-2).
//! - Ranges are half-open (`start..end`) and always fall on character boundaries.
//! - A **line break** is `\n` or `\r\n`. A lone `\r` is ordinary text. (Markdown needs exactly this;
//!   other line-break characters that some libraries accept are not breaks here.)
//! - The buffer holds the file's text exactly as read, CRLF included, so `to_bytes()` of an
//!   untouched buffer is byte-identical to the input (INV-RT-1).

use std::borrow::Cow;
use std::ops::Range;

/// Buffer version (REQ-BUF-7). A freshly opened buffer is version 0. Applying a transaction, undo
/// and redo each move the version forward by one, so a version identifies one exact text for the
/// life of the buffer and is never reused. All derived data is keyed by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u64);

impl Version {
    /// The next version.
    pub fn next(self) -> Version {
        Version(self.0 + 1)
    }
}

/// A line-break style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Newline {
    /// `\n`
    Lf,
    /// `\r\n`
    CrLf,
}

impl Newline {
    /// The break as text.
    pub fn as_str(self) -> &'static str {
        match self {
            Newline::Lf => "\n",
            Newline::CrLf => "\r\n",
        }
    }
}

/// What the file looked like when it was opened, so it can be saved the same way (REQ-BUF-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileFormat {
    /// The file began with a UTF-8 byte order mark.
    pub bom: bool,
    /// The more common line break. A file with no line break at all reports `Lf`.
    pub dominant_newline: Newline,
    /// Both styles occur. Existing breaks are never converted.
    pub mixed_newlines: bool,
    /// The text ends with a line break.
    pub trailing_newline: bool,
}

/// Why a file could not become a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The bytes are not UTF-8 (REQ-BUF-3). The caller opens the file read-only and shows a message;
    /// nothing is transcoded.
    NotUtf8 {
        /// Length of the valid prefix, counted in the input bytes (a byte order mark counts).
        valid_up_to: usize,
    },
}

/// Which way an offset leans when an edit happens exactly at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    /// Stay before text inserted at the offset.
    Before,
    /// Move after text inserted at the offset.
    After,
}

/// A selection. `head` is the caret; `anchor` is the other end. They are equal when collapsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The fixed end.
    pub anchor: usize,
    /// The moving end, where the caret is drawn.
    pub head: usize,
}

impl Selection {
    /// A collapsed selection (a caret).
    pub fn caret(at: usize) -> Selection {
        Selection {
            anchor: at,
            head: at,
        }
    }

    /// Whether anchor and head coincide.
    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }

    /// The covered range in ascending order.
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// One replacement: `range` of the text as it was *before* the transaction becomes `insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Range replaced, in coordinates of the text before the transaction.
    pub range: Range<usize>,
    /// Replacement text. Empty for a deletion.
    pub insert: String,
}

/// What produced a transaction. It decides how undo groups it (REQ-ED-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Keystrokes. Consecutive typing coalesces into one undo step per word.
    Typing,
    /// A command such as a format toggle. Always one undo step.
    Command,
    /// A paste or paste conversion. One undo step.
    Paste,
    /// An edit made through a widget (checkbox, table cell, image size). One undo step.
    Widget,
    /// The merge of an external change into a dirty buffer (REQ-VLT-5). One undo step.
    ExternalMerge,
}

/// A list of replacements plus the selections before and after (REQ-BUF-4).
///
/// Changes are sorted by `range.start`, do not overlap, and all use coordinates of the text before
/// the transaction. That makes the order of application irrelevant and mapping offsets simple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    /// The replacements.
    pub changes: Vec<Change>,
    /// Selections to restore on undo.
    pub selection_before: Vec<Selection>,
    /// Selections to set after the transaction, and to restore on redo.
    pub selection_after: Vec<Selection>,
    /// What produced it.
    pub origin: Origin,
}

impl Transaction {
    /// A transaction with one change and a collapsed caret after it.
    pub fn single(
        range: Range<usize>,
        insert: &str,
        selection_before: Selection,
        origin: Origin,
    ) -> Transaction {
        let caret = range.start + insert.len();
        Transaction {
            changes: vec![Change {
                range,
                insert: insert.to_string(),
            }],
            selection_before: vec![selection_before],
            selection_after: vec![Selection::caret(caret)],
            origin,
        }
    }
}

/// Why a transaction was refused. The buffer is unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// A range lies outside the text.
    OutOfRange,
    /// A range boundary is inside a character.
    NotOnCharBoundary,
    /// Changes are unsorted or overlap.
    UnorderedChanges,
}

/// What one change did, in old coordinates (REQ-BUF-5): `range` was replaced by `new_len` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditDelta {
    /// Range replaced, in the old text.
    pub range: Range<usize>,
    /// Length of the text that replaced it.
    pub new_len: usize,
}

/// The result of applying a transaction, an undo or a redo. Downstream layers (syntax, decorations,
/// display map, index) consume this and nothing else to stay in step with the buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Version before.
    pub old_version: Version,
    /// Version after.
    pub new_version: Version,
    /// One delta per change, ascending, in old coordinates.
    pub deltas: Vec<EditDelta>,
    /// Selections the editor should now show.
    pub selection: Vec<Selection>,
}

impl Applied {
    /// Where an offset of the old text is in the new text.
    ///
    /// Before a change: unchanged. After a change: shifted by its length difference. Inside a
    /// replaced range: pushed to the start of the replacement (`Before`) or its end (`After`). At a
    /// pure insertion point: before or after the inserted text according to `assoc`. At the start of
    /// a non-empty replaced range: stays before it.
    pub fn map_offset(&self, offset: usize, assoc: Assoc) -> usize {
        let mut shift: isize = 0;
        for d in &self.deltas {
            let start = d.range.start;
            let end = d.range.end;
            let at_start_of_replace = offset == start && end > start;
            if offset < start || at_start_of_replace {
                break;
            }
            if offset == start || offset < end {
                // Pure insertion at the offset, or inside a replaced range.
                let base = (start as isize + shift) as usize;
                return match assoc {
                    Assoc::Before => base,
                    Assoc::After => base + d.new_len,
                };
            }
            shift += d.new_len as isize - (end - start) as isize;
        }
        (offset as isize + shift) as usize
    }
}

/// A piece of contiguous text and where it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChunk<'a> {
    /// The text of the chunk.
    pub text: &'a str,
    /// Byte offset of the first byte of `text` in the buffer.
    pub start: usize,
}

/// Read-only access to text. Implemented by the buffer, by snapshots and by test oracles.
/// Object safe, so parsers can take `&dyn TextSource`.
pub trait TextSource {
    /// Length of the text in bytes.
    fn len_bytes(&self) -> usize;

    /// The chunk containing `offset`. At `len_bytes()` it returns an empty or final chunk.
    fn chunk_at(&self, offset: usize) -> TextChunk<'_>;

    /// The text in `range`. Borrowed when contiguous, owned otherwise.
    fn slice(&self, range: Range<usize>) -> Cow<'_, str>;

    /// Number of lines. A text ending in a line break has a final empty line; the empty text has one line.
    fn len_lines(&self) -> usize;

    /// Range of line `line` without its line break.
    fn line_range(&self, line: usize) -> Range<usize>;

    /// Range of line `line` including its line break.
    fn line_range_with_break(&self, line: usize) -> Range<usize>;

    /// The line containing `offset`. An offset between `\r` and `\n` belongs to the line it ends.
    fn line_of_offset(&self, offset: usize) -> usize;

    /// Whether `offset` is on a character boundary.
    fn is_char_boundary(&self, offset: usize) -> bool;

    /// Whether `offset` is on an extended grapheme cluster boundary (UAX #29). `\r\n` is one cluster.
    fn is_grapheme_boundary(&self, offset: usize) -> bool;

    /// The grapheme boundary before `offset`, or 0.
    fn prev_grapheme_boundary(&self, offset: usize) -> usize;

    /// The grapheme boundary after `offset`, or the length.
    fn next_grapheme_boundary(&self, offset: usize) -> usize;

    /// The start of the word before `offset` (UAX #29 word boundaries), or 0.
    fn prev_word_boundary(&self, offset: usize) -> usize;

    /// The end of the word after `offset`, or the length.
    fn next_word_boundary(&self, offset: usize) -> usize;

    /// The word at `offset` (for word-at-caret commands). Empty when `offset` is between two
    /// non-word segments.
    fn word_range_at(&self, offset: usize) -> Range<usize>;

    /// The whole text. Allocates.
    fn text(&self) -> String {
        self.slice(0..self.len_bytes()).into_owned()
    }
}

/// An immutable view of the text at one version. Cheap to create, `Send + Sync`, so workers can
/// read it while the buffer keeps changing (section 4.3).
pub trait TextSnapshot: TextSource + Send + Sync {
    /// The version this snapshot has the text of.
    fn version(&self) -> Version;

    /// This snapshot as a plain text source. (Spares callers trait upcasting, which needs Rust 1.86;
    /// the workspace supports 1.85.) An implementation returns `self`.
    fn as_source(&self) -> &dyn TextSource;
}

/// The editable buffer: text, version, transactions, history, saved state.
pub trait TextBuffer: TextSource {
    /// Current version.
    fn version(&self) -> Version;

    /// What the file looked like when opened.
    fn format(&self) -> FileFormat;

    /// The bytes to write to disk: the byte order mark if there was one, then the text, exactly.
    fn to_bytes(&self) -> Vec<u8>;

    /// Apply a transaction. On error nothing changes.
    fn apply(&mut self, tx: Transaction) -> Result<Applied, ApplyError>;

    /// Undo one step: a group of transactions. Returns what changed, with the selection from before
    /// the undone step, or `None` if there is nothing to undo.
    fn undo(&mut self) -> Option<Applied>;

    /// Redo one step, with the selection from after it.
    fn redo(&mut self) -> Option<Applied>;

    /// Whether `undo` would do something.
    fn can_undo(&self) -> bool;

    /// Whether `redo` would do something.
    fn can_redo(&self) -> bool;

    /// Start a group: every transaction until `end_group` is one undo step (replace-all, REQ-ED-12).
    /// Groups do not nest; a second `begin_group` is ignored.
    fn begin_group(&mut self);

    /// End the group started by `begin_group`.
    fn end_group(&mut self);

    /// Record that the current text is what is on disk.
    fn mark_saved(&mut self);

    /// Whether the text differs from the last saved text. Undoing back to the saved text is clean.
    fn is_dirty(&self) -> bool;

    /// Replace the content with new bytes from disk (REQ-VLT-5). The new text becomes the baseline,
    /// history is cleared, the version advances, and the buffer is clean. It replaces the content
    /// whether or not the buffer is dirty: the caller decides first (clean: reload silently; dirty:
    /// merge and apply the result as an `ExternalMerge` transaction instead).
    fn reload(&mut self, bytes: &[u8]) -> Result<Applied, OpenError>;

    /// An immutable snapshot of the current text.
    fn snapshot(&self) -> Box<dyn TextSnapshot>;

    /// This buffer as a plain text source, for parsers (see `TextSnapshot::as_source`).
    fn as_source(&self) -> &dyn TextSource;
}

/// Open a buffer from file bytes. Keeps a byte order mark and every line break as read.
///
/// The text is held in a chunked rope (`src/rope.rs`) and the buffer logic is in `src/buffer.rs`.
/// Grapheme and word boundaries use the `unicode-segmentation` crate. Written, not compiled.
pub fn open(bytes: &[u8]) -> Result<Box<dyn TextBuffer>, OpenError> {
    crate::buffer::open_buffer(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(deltas: Vec<EditDelta>) -> Applied {
        Applied {
            old_version: Version(0),
            new_version: Version(1),
            deltas,
            selection: Vec::new(),
        }
    }

    #[test]
    fn versions_move_forward() {
        assert!(Version(1) > Version(0));
        assert_eq!(Version(4).next(), Version(5));
        assert_eq!(Version::default(), Version(0));
    }

    #[test]
    fn selection_helpers() {
        let s = Selection { anchor: 9, head: 3 };
        assert_eq!(s.range(), 3..9);
        assert!(!s.is_collapsed());
        assert!(Selection::caret(4).is_collapsed());
    }

    #[test]
    fn single_transaction_puts_the_caret_after_the_insert() {
        let tx = Transaction::single(2..4, "xyz", Selection::caret(2), Origin::Typing);
        assert_eq!(
            tx.changes,
            vec![Change {
                range: 2..4,
                insert: "xyz".to_string()
            }]
        );
        assert_eq!(tx.selection_after, vec![Selection::caret(5)]);
    }

    #[test]
    fn map_offset_through_an_insertion() {
        // "abcdef", insert "XX" at 3 -> "abcXXdef".
        let a = applied(vec![EditDelta {
            range: 3..3,
            new_len: 2,
        }]);
        assert_eq!(a.map_offset(2, Assoc::Before), 2);
        assert_eq!(a.map_offset(3, Assoc::Before), 3);
        assert_eq!(a.map_offset(3, Assoc::After), 5);
        assert_eq!(a.map_offset(4, Assoc::Before), 6);
        assert_eq!(a.map_offset(6, Assoc::After), 8);
    }

    #[test]
    fn map_offset_through_a_deletion_and_a_replacement() {
        // "abcdef", delete 1..3 -> "adef".
        let del = applied(vec![EditDelta {
            range: 1..3,
            new_len: 0,
        }]);
        assert_eq!(del.map_offset(1, Assoc::After), 1);
        assert_eq!(del.map_offset(2, Assoc::Before), 1);
        assert_eq!(del.map_offset(2, Assoc::After), 1);
        assert_eq!(del.map_offset(3, Assoc::Before), 1);
        assert_eq!(del.map_offset(5, Assoc::Before), 3);
        // Replace 1..3 with three bytes -> shifts later offsets by one.
        let rep = applied(vec![EditDelta {
            range: 1..3,
            new_len: 3,
        }]);
        assert_eq!(rep.map_offset(2, Assoc::Before), 1);
        assert_eq!(rep.map_offset(2, Assoc::After), 4);
        assert_eq!(rep.map_offset(3, Assoc::Before), 4);
        assert_eq!(rep.map_offset(5, Assoc::Before), 6);
    }

    #[test]
    fn map_offset_through_several_changes() {
        // Insert 2 bytes at 1, delete 4..6.
        let a = applied(vec![
            EditDelta {
                range: 1..1,
                new_len: 2,
            },
            EditDelta {
                range: 4..6,
                new_len: 0,
            },
        ]);
        assert_eq!(a.map_offset(0, Assoc::Before), 0);
        assert_eq!(a.map_offset(3, Assoc::Before), 5);
        assert_eq!(a.map_offset(6, Assoc::Before), 6);
        assert_eq!(a.map_offset(8, Assoc::Before), 8);
    }

    #[test]
    fn newline_text() {
        assert_eq!(Newline::Lf.as_str(), "\n");
        assert_eq!(Newline::CrLf.as_str(), "\r\n");
    }
}
