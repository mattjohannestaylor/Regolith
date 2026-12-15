//! The editor: buffer, syntax, selections, mode, reveal state, overlays and the derived views.

use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Arc;

use regolith_markdown_syntax::{
    ByteRange, NodeKind, ParseOptions, SyntaxService, SyntaxSnapshot, parse,
};
use regolith_markdown_text_buffer::{TextBuffer, open};
use regolith_markdown_transforms::{
    ClipboardPayload, Command, Key, PasteOptions, PasteOutcome, TransformContext, TransformError,
    apply as apply_command, apply_key, convert_paste,
};

use crate::contract::{
    Applied, Change, Decoration, DisplayMap, Editor, EditorError, EditorMode, FindQuery, OpenError,
    Origin, OverlayKind, PasteMode, PasteResult, Selection, Transaction, Version,
};
use crate::decor::{self, Inputs};
use crate::display::DisplayMapImpl;
use crate::regex::{MATCH_STEPS, Regex};

pub(crate) struct EditorImpl {
    buffer: Box<dyn TextBuffer>,
    syntax: Box<dyn SyntaxService>,
    mode: EditorMode,
    selections: Vec<Selection>,
    /// The selections that decide what is revealed while composing (R4).
    frozen: Option<Vec<Selection>>,
    overlays: Vec<(OverlayKind, Vec<ByteRange>)>,
    decorations: OnceCell<Vec<Decoration>>,
    display: OnceCell<DisplayMapImpl>,
}

fn overlay_order(kind: OverlayKind) -> u8 {
    match kind {
        OverlayKind::SearchMatch => 0,
        OverlayKind::FindMatch => 1,
        OverlayKind::Spelling => 2,
        OverlayKind::GitDiff => 3,
        OverlayKind::BrokenLink => 4,
        OverlayKind::CurrentLine => 5,
        OverlayKind::Diagnostic => 6,
    }
}

impl EditorImpl {
    pub(crate) fn from_buffer(buffer: Box<dyn TextBuffer>) -> EditorImpl {
        let text = buffer.text();
        let syntax = parse(&text, &ParseOptions::default());
        EditorImpl {
            buffer,
            syntax,
            mode: EditorMode::LivePreview,
            selections: vec![Selection::caret(0)],
            frozen: None,
            overlays: Vec::new(),
            decorations: OnceCell::new(),
            display: OnceCell::new(),
        }
    }

    fn invalidate(&mut self) {
        self.decorations = OnceCell::new();
        self.display = OnceCell::new();
    }

    /// The service keeps the live tree; the editor holds no handle between calls, so an update can
    /// mutate the tree in place instead of cloning it (REQ-ED-14).
    fn snapshot(&self) -> Arc<dyn SyntaxSnapshot> {
        self.syntax.snapshot()
    }

    fn all_decorations(&self) -> &Vec<Decoration> {
        self.decorations.get_or_init(|| {
            let snapshot = self.snapshot();
            let reveal: &[Selection] = self.frozen.as_deref().unwrap_or(&self.selections);
            decor::compute(&Inputs {
                text: self.buffer.as_source(),
                syntax: snapshot.as_ref(),
                reveal,
                mode: self.mode,
                overlays: &self.overlays,
            })
        })
    }

    fn after_change(&mut self, applied: &Applied) {
        self.syntax.apply(self.buffer.as_source(), applied);
        let len = self.buffer.len_bytes();
        self.selections = if applied.selection.is_empty() {
            self.selections.clone()
        } else {
            applied.selection.clone()
        };
        self.clamp_selections(len);
        self.invalidate();
    }

    fn clamp_selections(&mut self, len: usize) {
        let source = self.buffer.as_source();
        let fix = |mut x: usize| {
            x = x.min(len);
            while x > 0 && !source.is_char_boundary(x) {
                x -= 1;
            }
            x
        };
        let fixed: Vec<Selection> = self
            .selections
            .iter()
            .map(|s| Selection {
                anchor: fix(s.anchor),
                head: fix(s.head),
            })
            .collect();
        self.selections = if fixed.is_empty() {
            vec![Selection::caret(0)]
        } else {
            fixed
        };
    }

    fn matches(&self, query: &FindQuery) -> Result<Vec<Range<usize>>, EditorError> {
        if query.pattern.is_empty() {
            return Ok(Vec::new());
        }
        let text = self.buffer.text();
        let mut found: Vec<Range<usize>> = Vec::new();
        if query.regex {
            // D358: do not double-prefix (?i) when the user wrote it (default Find is
            // case-insensitive, and `(?i)foo` is a valid pattern).
            let pattern = if query.case_sensitive || query.pattern.starts_with("(?i)") {
                query.pattern.clone()
            } else {
                format!("(?i){}", query.pattern)
            };
            let re = Regex::new(&pattern).map_err(EditorError::BadQuery)?;
            let mut offset = 0;
            for line in text.split_inclusive('\n') {
                let body = line.trim_end_matches(['\n', '\r']);
                // Per-line fuel (D5), as in the index search: a pattern that backtracks or recurses
                // past the budget gives up on the rest of this line instead of hanging or
                // overflowing; the other lines still search.
                re.set_fuel(MATCH_STEPS);
                for r in re.find_all(body) {
                    found.push(offset + r.start..offset + r.end);
                }
                offset += line.len();
            }
        } else if query.case_sensitive {
            found.extend(
                text.match_indices(query.pattern.as_str())
                    .map(|(i, m)| i..i + m.len()),
            );
        } else {
            // D358: fold the whole text with a map back to original byte offsets, so a
            // character whose lowercase changes byte length (İ) does not disable Unicode
            // folding for the rest of the document.
            let (folded, starts) = fold_with_offsets(&text);
            let needle = query.pattern.to_lowercase();
            if !needle.is_empty() {
                for (i, m) in folded.match_indices(needle.as_str()) {
                    let start = folded_offset_to_original(&starts, folded.len(), i, text.len());
                    let end =
                        folded_offset_to_original(&starts, folded.len(), i + m.len(), text.len());
                    if let (Some(start), Some(end)) = (start, end)
                        && start <= end
                    {
                        found.push(start..end);
                    }
                }
            }
        }
        found.retain(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        if query.whole_word {
            found.retain(|r| {
                let before = text[..r.start].chars().next_back();
                let after = text[r.end..].chars().next();
                !before.is_some_and(is_word) && !after.is_some_and(is_word)
            });
        }
        Ok(found)
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Lowercase `s` and record each folded character's starting byte in `s`. A character
/// whose lowercase expands to several chars maps only its first folded char to the
/// original boundary; offsets inside the expansion map to `None` (D358).
fn fold_with_offsets(s: &str) -> (String, Vec<(usize, Option<usize>)>) {
    let mut folded = String::with_capacity(s.len());
    let mut starts = Vec::new();
    for (idx, c) in s.char_indices() {
        for (j, lc) in c.to_lowercase().enumerate() {
            starts.push((folded.len(), (j == 0).then_some(idx)));
            folded.push(lc);
        }
    }
    (folded, starts)
}

/// Map a byte offset in the folded text back to a byte offset in the original, or `None`
/// when it falls inside a multi-character lowercase expansion.
fn folded_offset_to_original(
    starts: &[(usize, Option<usize>)],
    folded_len: usize,
    pos: usize,
    original_len: usize,
) -> Option<usize> {
    if pos == folded_len {
        return Some(original_len);
    }
    let idx = starts.binary_search_by_key(&pos, |(off, _)| *off).ok()?;
    starts[idx].1
}

impl Editor for EditorImpl {
    fn version(&self) -> Version {
        self.buffer.version()
    }

    fn text(&self) -> String {
        self.buffer.text()
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.buffer.to_bytes()
    }

    fn is_dirty(&self) -> bool {
        self.buffer.is_dirty()
    }

    fn mark_saved(&mut self) {
        self.buffer.mark_saved();
    }

    fn reload(&mut self, bytes: &[u8]) -> Result<Applied, OpenError> {
        let applied = self.buffer.reload(bytes)?;
        self.after_change(&applied);
        Ok(applied)
    }

    fn mode(&self) -> EditorMode {
        self.mode
    }

    fn set_mode(&mut self, mode: EditorMode) {
        self.mode = mode;
        self.invalidate();
    }

    fn apply(&mut self, tx: Transaction) -> Result<Applied, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        let applied = self.buffer.apply(tx).map_err(EditorError::Apply)?;
        self.after_change(&applied);
        Ok(applied)
    }

    fn execute(&mut self, command: &Command) -> Result<Applied, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        let tx = {
            // Scoped so the last handle to the tree is gone before `apply` updates it in place.
            let snapshot = self.snapshot();
            let ctx = TransformContext {
                text: self.buffer.as_source(),
                syntax: snapshot.as_ref(),
                selections: &self.selections,
                newline: self.buffer.format().dominant_newline,
            };
            apply_command(command, &ctx).map_err(EditorError::Transform)?
        };
        self.apply(tx)
    }

    fn type_key(&mut self, key: Key) -> Result<Option<Applied>, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        if self.frozen.is_some() {
            // Composition is active: smart typing is off (R4).
            return Ok(None);
        }
        let tx = {
            // Scoped so the last handle to the tree is gone before `apply` updates it in place.
            let snapshot = self.snapshot();
            let ctx = TransformContext {
                text: self.buffer.as_source(),
                syntax: snapshot.as_ref(),
                selections: &self.selections,
                newline: self.buffer.format().dominant_newline,
            };
            match apply_key(key, &ctx) {
                Ok(tx) => tx,
                Err(TransformError::NotApplicable) => return Ok(None),
                Err(e) => return Err(EditorError::Transform(e)),
            }
        };
        self.apply(tx).map(Some)
    }

    fn paste(
        &mut self,
        payload: &ClipboardPayload,
        mode: PasteMode,
        options: &PasteOptions,
    ) -> Result<PasteResult, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        let primary = self
            .selections
            .first()
            .copied()
            .unwrap_or_else(|| Selection::caret(0));
        let replacement: String = match mode {
            PasteMode::Plain => match &payload.plain {
                Some(p) => p.clone(),
                None => return Ok(PasteResult::NothingToPaste),
            },
            PasteMode::Smart | PasteMode::SmartConfirmed => {
                let selected = self.copy(primary);
                let options = if mode == PasteMode::SmartConfirmed {
                    PasteOptions {
                        confirm_above_cells: usize::MAX,
                        ..*options
                    }
                } else {
                    *options
                };
                match convert_paste(payload, &selected, &options) {
                    PasteOutcome::Converted(text) => text,
                    PasteOutcome::NeedsConfirmation { cells } => {
                        return Ok(PasteResult::NeedsConfirmation { cells });
                    }
                    PasteOutcome::Plain => match &payload.plain {
                        Some(p) => p.clone(),
                        None => return Ok(PasteResult::NothingToPaste),
                    },
                }
            }
        };
        let range = primary.range();
        let caret = range.start + replacement.len();
        let tx = Transaction {
            changes: vec![Change {
                range,
                insert: replacement,
            }],
            selection_before: self.selections.clone(),
            selection_after: vec![Selection::caret(caret)],
            origin: Origin::Paste,
        };
        self.apply(tx).map(PasteResult::Done)
    }

    fn toggle_task(&mut self, checkbox_offset: usize) -> Result<Applied, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        let target: Option<(Range<usize>, char)> = {
            // Scoped so the last handle to the tree is gone before `apply` updates it in place.
            let snapshot = self.snapshot();
            let mut target = None;
            for id in snapshot.nodes_in(checkbox_offset..checkbox_offset + 1) {
                let node = snapshot.node(id);
                if node.kind == NodeKind::TaskCheckbox
                    && node.range.start <= checkbox_offset
                    && checkbox_offset < node.range.end
                    && let regolith_markdown_syntax::Attrs::TaskCheckbox { status } = node.attrs
                {
                    // The status character sits right after the opening bracket.
                    let at = node.range.start + 1;
                    target = Some((at..at + status.len_utf8(), status));
                }
            }
            target
        };
        let Some((range, status)) = target else {
            return Err(EditorError::NotAWidget);
        };
        let replacement = match status {
            ' ' => "x",
            _ if status == 'x' || status == 'X' => " ",
            _ => "x",
        };
        let tx = Transaction {
            changes: vec![Change {
                range,
                insert: replacement.to_string(),
            }],
            selection_before: self.selections.clone(),
            selection_after: self.selections.clone(),
            origin: Origin::Widget,
        };
        self.apply(tx)
    }

    fn undo(&mut self) -> Option<Applied> {
        if self.mode == EditorMode::Reading {
            return None;
        }
        let applied = self.buffer.undo()?;
        self.after_change(&applied);
        Some(applied)
    }

    fn redo(&mut self) -> Option<Applied> {
        if self.mode == EditorMode::Reading {
            return None;
        }
        let applied = self.buffer.redo()?;
        self.after_change(&applied);
        Some(applied)
    }

    fn selections(&self) -> &[Selection] {
        &self.selections
    }

    fn set_selections(&mut self, selections: Vec<Selection>) {
        self.selections = selections;
        let len = self.buffer.len_bytes();
        self.clamp_selections(len);
        self.invalidate();
    }

    fn set_composition(&mut self, active: bool) {
        if active {
            if self.frozen.is_none() {
                self.frozen = Some(self.selections.clone());
            }
        } else {
            self.frozen = None;
        }
        self.invalidate();
    }

    fn set_overlay(&mut self, kind: OverlayKind, ranges: Vec<ByteRange>) {
        self.overlays.retain(|(k, _)| *k != kind);
        if !ranges.is_empty() {
            self.overlays.push((kind, ranges));
        }
        self.overlays.sort_by_key(|(k, _)| overlay_order(*k));
        self.invalidate();
    }

    fn decorations(&self, range: ByteRange) -> Vec<Decoration> {
        let overlaps = |d: &&Decoration| d.range.start < range.end && d.range.end > range.start;
        // A full set that is already built is filtered. Otherwise only the syntax nodes that touch the range are
        // decorated, so a keystroke in a long note does not decorate the whole note (REQ-ED-14).
        if let Some(all) = self.decorations.get() {
            return all.iter().filter(overlaps).cloned().collect();
        }
        let snapshot = self.snapshot();
        let reveal: &[Selection] = self.frozen.as_deref().unwrap_or(&self.selections);
        let inputs = Inputs {
            text: self.buffer.as_source(),
            syntax: snapshot.as_ref(),
            reveal,
            mode: self.mode,
            overlays: &self.overlays,
        };
        decor::compute_in(&inputs, Some(range.clone()))
            .iter()
            .filter(overlaps)
            .cloned()
            .collect()
    }

    fn display_map(&self) -> &dyn DisplayMap {
        self.display
            .get_or_init(|| DisplayMapImpl::build(self.buffer.snapshot(), self.all_decorations()))
    }

    fn syntax(&self) -> Arc<dyn SyntaxSnapshot> {
        self.snapshot()
    }

    fn copy(&self, selection: Selection) -> String {
        let source = self.buffer.as_source();
        let len = source.len_bytes();
        let fix = |mut x: usize| {
            x = x.min(len);
            while x > 0 && !source.is_char_boundary(x) {
                x -= 1;
            }
            x
        };
        let r = selection.range();
        source.slice(fix(r.start)..fix(r.end)).into_owned()
    }

    fn find(&self, query: &FindQuery) -> Result<Vec<ByteRange>, EditorError> {
        self.matches(query)
    }

    fn replace_all(
        &mut self,
        query: &FindQuery,
        replacement: &str,
    ) -> Result<Applied, EditorError> {
        if self.mode == EditorMode::Reading {
            return Err(EditorError::ReadOnly);
        }
        let ranges = self.matches(query)?;
        if ranges.is_empty() {
            return Ok(Applied {
                old_version: self.buffer.version(),
                new_version: self.buffer.version(),
                deltas: Vec::new(),
                selection: self.selections.clone(),
            });
        }
        let tx = Transaction {
            changes: ranges
                .into_iter()
                .map(|range| Change {
                    range,
                    insert: replacement.to_string(),
                })
                .collect(),
            selection_before: self.selections.clone(),
            selection_after: self.selections.clone(),
            origin: Origin::Command,
        };
        self.apply(tx)
    }
}

/// A new editor over `text`.
pub(crate) fn new_editor(text: &str) -> Box<dyn Editor> {
    // A leading U+FEFF in `text` is content here, not a byte order mark: a second mark is prefixed
    // so that opening strips only that one.
    let mut bytes: Vec<u8> = Vec::with_capacity(text.len() + 3);
    if text.starts_with('\u{feff}') {
        bytes.extend_from_slice("\u{feff}".as_bytes());
    }
    bytes.extend_from_slice(text.as_bytes());
    let buffer = match open(&bytes) {
        Ok(b) => b,
        Err(_) => open(b"").expect("an empty buffer always opens"),
    };
    Box::new(EditorImpl::from_buffer(buffer))
}

/// An editor over file bytes.
pub(crate) fn open_editor(bytes: &[u8]) -> Result<Box<dyn Editor>, OpenError> {
    let buffer = open(bytes)?;
    Ok(Box::new(EditorImpl::from_buffer(buffer)))
}
