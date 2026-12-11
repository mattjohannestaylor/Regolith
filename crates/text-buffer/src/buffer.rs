//! The buffer: text, version, history, saved state and snapshots (REQ-BUF-1 to REQ-BUF-7).

use std::borrow::Cow;
use std::ops::Range;

use crate::contract::{
    Applied, ApplyError, Change, EditDelta, FileFormat, Newline, OpenError, Origin, Selection,
    TextBuffer, TextChunk, TextSnapshot, TextSource, Transaction, Version,
};
use crate::rope::Text;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Undo steps kept per buffer (D4). 256 follows the editor engine's snapshot cap (`UNDO_LIMIT` in
/// editor-engine); the canvas board's whole-document snapshots cap lower (50) because each holds a
/// full board. Steps here are deltas (forward + inverse changes), so 256 bounds a long session's
/// memory the same way, per open document.
const MAX_HISTORY_STEPS: usize = 256;

/// Forward every `TextSource` method to a `Text` field.
macro_rules! forward_text_source {
    ($ty:ty, $field:ident) => {
        impl TextSource for $ty {
            fn len_bytes(&self) -> usize {
                self.$field.len_bytes()
            }
            fn chunk_at(&self, offset: usize) -> TextChunk<'_> {
                self.$field.chunk_at(offset)
            }
            fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
                self.$field.slice(range)
            }
            fn len_lines(&self) -> usize {
                self.$field.len_lines()
            }
            fn line_range(&self, line: usize) -> Range<usize> {
                self.$field.line_range(line)
            }
            fn line_range_with_break(&self, line: usize) -> Range<usize> {
                self.$field.line_range_with_break(line)
            }
            fn line_of_offset(&self, offset: usize) -> usize {
                self.$field.line_of_offset(offset)
            }
            fn is_char_boundary(&self, offset: usize) -> bool {
                self.$field.is_char_boundary(offset)
            }
            fn is_grapheme_boundary(&self, offset: usize) -> bool {
                self.$field.is_grapheme_boundary(offset)
            }
            fn prev_grapheme_boundary(&self, offset: usize) -> usize {
                self.$field.prev_grapheme_boundary(offset)
            }
            fn next_grapheme_boundary(&self, offset: usize) -> usize {
                self.$field.next_grapheme_boundary(offset)
            }
            fn prev_word_boundary(&self, offset: usize) -> usize {
                self.$field.prev_word_boundary(offset)
            }
            fn next_word_boundary(&self, offset: usize) -> usize {
                self.$field.next_word_boundary(offset)
            }
            fn word_range_at(&self, offset: usize) -> Range<usize> {
                self.$field.word_range_at(offset)
            }
        }
    };
}

/// Read the bytes of a file: strip a byte order mark, require UTF-8, describe the format.
fn parse_bytes(bytes: &[u8]) -> Result<(String, FileFormat), OpenError> {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => {
            return Err(OpenError::NotUtf8 {
                valid_up_to: e.valid_up_to(),
            });
        }
    };
    let bom = bytes.starts_with(BOM);
    let body = if bom { &text[BOM.len()..] } else { text };
    let (mut lf, mut crlf) = (0usize, 0usize);
    let raw = body.as_bytes();
    for (i, b) in raw.iter().enumerate() {
        if *b == b'\n' {
            if i > 0 && raw[i - 1] == b'\r' {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
    }
    let format = FileFormat {
        bom,
        dominant_newline: if crlf > lf {
            Newline::CrLf
        } else {
            Newline::Lf
        },
        mixed_newlines: lf > 0 && crlf > 0,
        trailing_newline: body.ends_with('\n'),
    };
    Ok((body.to_string(), format))
}

/// One recorded transaction: the changes as applied, and the changes that undo them.
#[derive(Clone, Debug)]
struct Entry {
    /// In coordinates of the text before the transaction.
    forward: Vec<Change>,
    /// In coordinates of the text after the transaction.
    inverse: Vec<Change>,
}

/// Where the last typed insertion ended, and whether it ended in whitespace.
#[derive(Clone, Copy, Debug)]
struct TypingRun {
    next_pos: usize,
    last_is_space: bool,
}

/// One undo step: one or more transactions.
#[derive(Clone, Debug)]
struct Step {
    entries: Vec<Entry>,
    selection_before: Vec<Selection>,
    selection_after: Vec<Selection>,
    /// Set while the step consists of contiguous typing and may take more of it.
    run: Option<TypingRun>,
}

#[derive(Clone, Copy, Debug)]
enum Group {
    Off,
    Open { started: bool },
}

pub(crate) struct Buffer {
    text: Text,
    version: Version,
    format: FileFormat,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The text equals the state after exactly this many undo steps.
    saved_at: Option<usize>,
    /// The top undo step may take more typing.
    open_typing: bool,
    group: Group,
}

forward_text_source!(Buffer, text);

struct Snapshot {
    text: Text,
    version: Version,
}

forward_text_source!(Snapshot, text);

impl TextSnapshot for Snapshot {
    fn version(&self) -> Version {
        self.version
    }

    fn as_source(&self) -> &dyn TextSource {
        self
    }
}

pub(crate) fn open_buffer(bytes: &[u8]) -> Result<Box<dyn TextBuffer>, OpenError> {
    let (text, format) = parse_bytes(bytes)?;
    Ok(Box::new(Buffer {
        text: Text::new(&text),
        version: Version(0),
        format,
        undo: Vec::new(),
        redo: Vec::new(),
        saved_at: Some(0),
        open_typing: false,
        group: Group::Off,
    }))
}

fn apply_to_text(text: &mut Text, changes: &[Change]) -> Vec<EditDelta> {
    let view: Vec<(Range<usize>, &str)> = changes
        .iter()
        .map(|c| (c.range.clone(), c.insert.as_str()))
        .collect();
    text.apply_changes(&view);
    changes
        .iter()
        .map(|c| EditDelta {
            range: c.range.clone(),
            new_len: c.insert.len(),
        })
        .collect()
}

/// The span of a list of deltas: `(start, end in the old text, end in the new text)`.
fn hull(deltas: &[EditDelta]) -> Option<(usize, usize, usize)> {
    let first = deltas.first()?;
    let last = deltas.last()?;
    let a = first.range.start;
    let b = last.range.end;
    let mut size = (b - a) as isize;
    for d in deltas {
        size += d.new_len as isize - (d.range.end - d.range.start) as isize;
    }
    Some((a, b, a + size.max(0) as usize))
}

/// Combine the deltas of two successive applications into one delta covering both.
fn combine(first: &[EditDelta], second: &[EditDelta]) -> Vec<EditDelta> {
    match (hull(first), hull(second)) {
        (None, _) => second.to_vec(),
        (_, None) => first.to_vec(),
        (Some((a, b, c)), Some((s, e, c2))) => {
            let start = a.min(s);
            let mid = c.max(e);
            let old_end = (mid as isize + b as isize - c as isize).max(0) as usize;
            let new_end = (mid as isize + c2 as isize - e as isize).max(0) as usize;
            vec![EditDelta {
                range: start..old_end,
                new_len: new_end.saturating_sub(start),
            }]
        }
    }
}

fn starts_with_non_space(s: &str) -> bool {
    s.chars().next().is_some_and(|c| !c.is_whitespace())
}

impl Buffer {
    fn validate(&self, changes: &[Change]) -> Result<(), ApplyError> {
        let len = self.text.len_bytes();
        for c in changes {
            if c.range.start > c.range.end || c.range.end > len {
                return Err(ApplyError::OutOfRange);
            }
            if !self.text.is_char_boundary(c.range.start)
                || !self.text.is_char_boundary(c.range.end)
            {
                return Err(ApplyError::NotOnCharBoundary);
            }
        }
        for pair in changes.windows(2) {
            if pair[1].range.start < pair[0].range.end {
                return Err(ApplyError::UnorderedChanges);
            }
        }
        Ok(())
    }

    /// The changes that undo `changes`, in coordinates of the text after them. Read from the text
    /// before they are applied.
    fn inverse_of(&self, changes: &[Change]) -> Vec<Change> {
        let mut shift: isize = 0;
        let mut out = Vec::with_capacity(changes.len());
        for c in changes {
            let start = (c.range.start as isize + shift) as usize;
            out.push(Change {
                range: start..start + c.insert.len(),
                insert: self.text.slice(c.range.clone()).into_owned(),
            });
            shift += c.insert.len() as isize - (c.range.end - c.range.start) as isize;
        }
        out
    }

    /// Drop the oldest undo steps past [`MAX_HISTORY_STEPS`], shifting the saved-state index with
    /// them: a saved state inside the dropped prefix is unreachable, so `saved_at` becomes `None`
    /// (dirty until the next `mark_saved`) instead of pointing at the wrong text. The redo stack
    /// needs no drop of its own: steps only move between the two stacks, `record` clears redo
    /// before pushing, and undo/redo conserve the total, so capping undo in `record` (and
    /// defensively after a redo push) bounds both.
    fn cap_history(&mut self) {
        let overflow = self.undo.len().saturating_sub(MAX_HISTORY_STEPS);
        if overflow == 0 {
            return;
        }
        self.undo.drain(..overflow);
        self.saved_at = match self.saved_at {
            Some(saved) if saved >= overflow => Some(saved - overflow),
            _ => None,
        };
    }

    fn record(&mut self, entry: Entry, tx: TxInfo) {
        // A new edit discards the redo history. If the saved text was in it, nothing is clean.
        if !self.redo.is_empty() {
            self.redo.clear();
            if self.saved_at.is_some_and(|s| s > self.undo.len()) {
                self.saved_at = None;
            }
        }
        if let Group::Open { started } = self.group {
            if started {
                if let Some(top) = self.undo.last_mut() {
                    top.entries.push(entry);
                    top.selection_after = tx.selection_after;
                    top.run = None;
                } else {
                    // No step to merge into (the group outlived its step): record
                    // this edit as its own step rather than dropping it.
                    self.undo.push(Step {
                        entries: vec![entry],
                        selection_before: tx.selection_before,
                        selection_after: tx.selection_after,
                        run: None,
                    });
                }
            } else {
                self.undo.push(Step {
                    entries: vec![entry],
                    selection_before: tx.selection_before,
                    selection_after: tx.selection_after,
                    run: None,
                });
                self.group = Group::Open { started: true };
            }
            self.cap_history();
            self.open_typing = false;
            return;
        }
        let new_run = tx.typing.as_ref().map(|(pos, ins)| TypingRun {
            next_pos: pos + ins.len(),
            last_is_space: ins.chars().last().is_some_and(char::is_whitespace),
        });
        let join = match (&tx.typing, self.open_typing) {
            (Some((pos, ins)), true) => self.undo.last().and_then(|s| s.run).is_some_and(|r| {
                r.next_pos == *pos && !(r.last_is_space && starts_with_non_space(ins))
            }),
            _ => false,
        };
        self.open_typing = new_run.is_some();
        if join {
            if let Some(top) = self.undo.last_mut() {
                top.entries.push(entry);
                top.selection_after = tx.selection_after;
                top.run = new_run;
            }
        } else {
            self.undo.push(Step {
                entries: vec![entry],
                selection_before: tx.selection_before,
                selection_after: tx.selection_after,
                run: new_run,
            });
        }
        self.cap_history();
    }

    /// Apply the entries of a step (inverse changes in reverse order for an undo, forward changes
    /// in order for a redo) and describe the whole as one `Applied`. One entry gives its exact
    /// deltas; several give one delta that covers them all.
    fn run_step(&mut self, step: &Step, reverse: bool, selection: Vec<Selection>) -> Applied {
        let old_version = self.version;
        let entries: Vec<&Entry> = if reverse {
            step.entries.iter().rev().collect()
        } else {
            step.entries.iter().collect()
        };
        let mut deltas: Vec<EditDelta> = Vec::new();
        for (n, entry) in entries.into_iter().enumerate() {
            let changes = if reverse {
                &entry.inverse
            } else {
                &entry.forward
            };
            let these = apply_to_text(&mut self.text, changes);
            deltas = if n == 0 {
                these
            } else {
                combine(&deltas, &these)
            };
        }
        self.version = self.version.next();
        self.open_typing = false;
        Applied {
            old_version,
            new_version: self.version,
            deltas,
            selection,
        }
    }
}

/// What `record` needs from a transaction after its changes have been moved into an entry.
struct TxInfo {
    selection_before: Vec<Selection>,
    selection_after: Vec<Selection>,
    /// Position and text of a pure typed insertion, if that is what the transaction is.
    typing: Option<(usize, String)>,
}

impl TextBuffer for Buffer {
    fn version(&self) -> Version {
        self.version
    }

    fn format(&self) -> FileFormat {
        self.format
    }

    fn to_bytes(&self) -> Vec<u8> {
        let body = self.text.to_string_all();
        let mut out = Vec::with_capacity(body.len() + BOM.len());
        if self.format.bom {
            out.extend_from_slice(BOM);
        }
        out.extend_from_slice(body.as_bytes());
        out
    }

    fn apply(&mut self, tx: Transaction) -> Result<Applied, ApplyError> {
        self.validate(&tx.changes)?;
        let old_version = self.version;
        let Transaction {
            changes,
            selection_before,
            selection_after,
            origin,
        } = tx;
        if changes.is_empty() {
            self.version = self.version.next();
            return Ok(Applied {
                old_version,
                new_version: self.version,
                deltas: Vec::new(),
                selection: selection_after,
            });
        }
        let inverse = self.inverse_of(&changes);
        let deltas = apply_to_text(&mut self.text, &changes);
        self.version = self.version.next();
        let typing = if origin == Origin::Typing
            && changes.len() == 1
            && changes[0].range.is_empty()
            && !changes[0].insert.is_empty()
        {
            Some((changes[0].range.start, changes[0].insert.clone()))
        } else {
            None
        };
        let info = TxInfo {
            selection_before,
            selection_after: selection_after.clone(),
            typing,
        };
        self.record(
            Entry {
                forward: changes,
                inverse,
            },
            info,
        );
        Ok(Applied {
            old_version,
            new_version: self.version,
            deltas,
            selection: selection_after,
        })
    }

    fn undo(&mut self) -> Option<Applied> {
        // History navigation ends any open group: a later grouped edit must not
        // merge into the step below the one just undone.
        self.group = Group::Off;
        let step = self.undo.pop()?;
        let applied = self.run_step(&step, true, step.selection_before.clone());
        self.redo.push(step);
        Some(applied)
    }

    fn redo(&mut self) -> Option<Applied> {
        self.group = Group::Off;
        let step = self.redo.pop()?;
        let applied = self.run_step(&step, false, step.selection_after.clone());
        self.undo.push(step);
        // Total steps are conserved across undo/redo, so this never drops; it keeps the cap
        // enforced at every site that pushes onto `undo`.
        self.cap_history();
        Some(applied)
    }

    fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn begin_group(&mut self) {
        if matches!(self.group, Group::Off) {
            self.group = Group::Open { started: false };
        }
    }

    fn end_group(&mut self) {
        self.group = Group::Off;
        self.open_typing = false;
    }

    fn mark_saved(&mut self) {
        self.saved_at = Some(self.undo.len());
        self.open_typing = false;
        // The group step on top is the saved state: a later grouped edit merging
        // into it would change the text while `undo.len()` still equals the saved
        // depth, wrongly reporting clean. Saving ends the group.
        self.group = Group::Off;
    }

    fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.undo.len())
    }

    fn reload(&mut self, bytes: &[u8]) -> Result<Applied, OpenError> {
        let (body, format) = parse_bytes(bytes)?;
        let old_version = self.version;
        let old_len = self.text.len_bytes();
        self.text = Text::new(&body);
        self.format = format;
        self.undo.clear();
        self.redo.clear();
        self.saved_at = Some(0);
        self.open_typing = false;
        self.group = Group::Off;
        self.version = self.version.next();
        Ok(Applied {
            old_version,
            new_version: self.version,
            deltas: vec![EditDelta {
                range: 0..old_len,
                new_len: body.len(),
            }],
            selection: vec![Selection::caret(0)],
        })
    }

    fn snapshot(&self) -> Box<dyn TextSnapshot> {
        Box::new(Snapshot {
            text: self.text.clone(),
            version: self.version,
        })
    }

    fn as_source(&self) -> &dyn TextSource {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_covers_both_edits() {
        // "abcdef": replace 1..2 by "XY" -> "aXYcdef"; then delete 5..6 -> "aXYcdf".
        let first = [EditDelta {
            range: 1..2,
            new_len: 2,
        }];
        let second = [EditDelta {
            range: 5..6,
            new_len: 0,
        }];
        let c = combine(&first, &second);
        // In the original text the changed span is 1..5 and it became "XYcd" minus "e": 1..5 -> 4 bytes.
        assert_eq!(
            c,
            vec![EditDelta {
                range: 1..5,
                new_len: 4
            }]
        );
    }

    #[test]
    fn parse_reports_format() {
        let (text, f) = parse_bytes(b"\xEF\xBB\xBFa\r\nb\n").expect("utf-8");
        assert_eq!(text, "a\r\nb\n");
        assert!(f.bom && f.mixed_newlines && f.trailing_newline);
        assert_eq!(f.dominant_newline, Newline::Lf);
    }
}
