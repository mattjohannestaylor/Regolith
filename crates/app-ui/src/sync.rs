//! The boundary between the window's editor view and the workspace session's document (D101, REQ-WIN-2, REQ-ED-2,
//! REQ-ED-11, AC-WIN-1). Pure: nothing here knows gpui, so all of it is tested without a window.
//!
//! The session owns each document as a rope-backed `editor_core::Editor`: the text, the undo history and the dirty
//! state. The window's editor is the vendored regolith-markdown-editor-engine, which keeps one `String` and is only a per-view input and
//! display layer. They stay in step through exact deltas:
//!
//! - **View to document.** zorite queues every edit as `(range, replacement)` in the coordinates of the text just before
//!   that edit (`EditorState::take_edits`). [`compose_edits`] folds a sequence of those into the sorted, non-overlapping
//!   [`Change`] list of a [`Transaction`] (all in the coordinates of the text before the transaction), and
//!   [`edits_to_transaction`] adds the selections and the origin.
//! - **Document to view.** [`applied_to_editor_edits`] turns the session's [`Applied`] (an edit made through another
//!   view, an undo or a redo) into edits for `EditorState::apply_external_edit`.
//!
//! **Line breaks.** The session keeps the file's text exactly, CRLF included (REQ-BUF-2, INV-RT-1). zorite lays out
//! `\n`-based rows and garbles a literal `\r`, so the view is given the text with each `\r\n` pair turned into `\n`
//! ([`editor_text`]). [`CrMap`] converts offsets between the two texts. A document with no `\r\n` pair (the common
//! case) has the identity map and costs nothing. A `\n` the user types in a CRLF document becomes the document's
//! dominant break (`\r\n`); existing breaks are never converted. Offsets exclude any byte order mark in both texts
//! (REQ-BUF-2), so the BOM needs no mapping.
//!
//! Unit tests: the module's own `tests`, including randomized round trips that prove no byte changes outside an edit.

use std::ops::Range;

use regolith_markdown_editor_core::{Applied, Change, Newline, Origin, Selection, Transaction};
use regolith_markdown_syntax::HeadingRef;

/// One edit of the view's text, as zorite queues it: `range` of the text just before this edit becomes the string.
pub type EditorEdit = (Range<usize>, String);

/// Why a conversion was refused. The caller falls back to loading the whole text again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// A range is reversed, outside the text, or not on a character boundary.
    BadEdit,
    /// An edit starts or ends between the `\r` and the `\n` of one line break, which the view's text cannot express.
    SplitsLineBreak,
}

/// The view's text for a session text: each `\r\n` pair becomes `\n`. A lone `\r` stays (the contract says it is
/// ordinary text). Without a `\r` the text is returned as it is.
pub fn editor_text(session_text: &str) -> String {
    if session_text.contains('\r') {
        session_text.replace("\r\n", "\n")
    } else {
        session_text.to_string()
    }
}

/// Offsets of a session text against the view's text (the same text with each `\r\n` as `\n`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrMap {
    /// The session offset of the `\r` of every `\r\n` pair, ascending.
    crs: Vec<usize>,
    /// How many `\n` are not part of a pair.
    bare_lf: usize,
}

impl CrMap {
    /// Read the line breaks of a session text. One pass over the bytes.
    pub fn from_session_text(text: &str) -> CrMap {
        let bytes = text.as_bytes();
        let mut crs = Vec::new();
        let mut bare_lf = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                bare_lf += 1;
            } else if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                crs.push(i);
                i += 1; // the `\n` belongs to the pair
            }
            i += 1;
        }
        CrMap { crs, bare_lf }
    }

    /// No `\r\n` pair: both texts are the same bytes and every offset maps to itself.
    pub fn is_identity(&self) -> bool {
        self.crs.is_empty()
    }

    /// The more common break, by the buffer's rule: CRLF only when it is strictly more common. A text with no break
    /// at all is `Lf`.
    pub fn dominant_newline(&self) -> Newline {
        if self.crs.len() > self.bare_lf {
            Newline::CrLf
        } else {
            Newline::Lf
        }
    }

    /// Whether `offset` of the session text lies between the `\r` and the `\n` of one pair.
    pub fn splits_pair(&self, offset: usize) -> bool {
        offset >= 1 && self.crs.binary_search(&(offset - 1)).is_ok()
    }

    /// The view's offset for a session offset. The two offsets of one pair (before the `\r`, and between the two
    /// bytes) both give the position before the view's `\n`.
    pub fn to_editor(&self, session_offset: usize) -> usize {
        session_offset - self.crs.partition_point(|&c| c < session_offset)
    }

    /// The session offset for a view offset. A position before a pair's `\n` maps to before its `\r`, so an insertion
    /// there never splits the pair.
    pub fn to_session(&self, editor_offset: usize) -> usize {
        // The `\n` of pair `i` sits at view offset `crs[i] - i`, which grows with `i`. Count the pairs whose `\n` is
        // strictly before the offset.
        let (mut lo, mut hi) = (0usize, self.crs.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.crs[mid] - mid < editor_offset {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        editor_offset + lo
    }

    /// A selection of the session as `(anchor, head)` in the view's offsets.
    pub fn selection_to_editor(&self, s: &Selection) -> (usize, usize) {
        (self.to_editor(s.anchor), self.to_editor(s.head))
    }

    /// A selection of the view, `(anchor, head)`, in session offsets.
    pub fn selection_to_session(&self, anchor: usize, head: usize) -> Selection {
        Selection {
            anchor: self.to_session(anchor),
            head: self.to_session(head),
        }
    }
}

/// Rewrite each heading's `range` from session offsets into the view's offsets through `map`
/// (Md 9b): headings read from the session editor's snapshot describe the session text, but the
/// outline and `[TOC]` consumers compare them against the view editor's text, caret and length,
/// so a CRLF document's ranges must lose one byte per preceding `\r\n`. An identity map (LF)
/// leaves every range untouched. Heading ranges exclude the line break, so neither end can
/// split a `\r\n` pair.
pub fn heading_ranges_to_editor(headings: &mut [HeadingRef], map: &CrMap) {
    if map.is_identity() {
        return;
    }
    for heading in headings {
        heading.range = map.to_editor(heading.range.start)..map.to_editor(heading.range.end);
    }
}

/// The length in the session text of view text `insert` once each `\n` is written as `newline`.
fn session_len(insert: &str, newline: &str) -> usize {
    if newline == "\n" {
        insert.len()
    } else {
        insert.len() + insert.matches('\n').count() * (newline.len() - 1)
    }
}

/// View text to session text for an inserted string: each `\n` is written as the document's break. A `\r\n` already in
/// the string is first read as one break, so it is never doubled.
fn insert_for_session(insert: &str, newline: &str) -> String {
    if newline == "\n" && !insert.contains('\r') {
        return insert.to_string();
    }
    let unified = insert.replace("\r\n", "\n");
    if newline == "\n" {
        unified
    } else {
        unified.replace('\n', newline)
    }
}

/// Fold a sequence of view edits (each in the coordinates of the text after the one before it) into sorted,
/// non-overlapping changes in the coordinates of the text before the first. Edits that touch or overlap what an
/// earlier edit changed are merged into one change. A change that does nothing (empty range, empty text) is dropped.
/// Applying the result to the original text gives the same text as applying the edits one by one.
pub fn compose_edits(edits: &[EditorEdit]) -> Result<Vec<Change>, SyncError> {
    let mut changes: Vec<Change> = Vec::new();
    for (range, text) in edits {
        if range.start > range.end {
            return Err(SyncError::BadEdit);
        }
        // Where each existing change sits now: (start, end, total shift of the changes before it).
        let mut info: Vec<(usize, usize, isize)> = Vec::with_capacity(changes.len());
        let mut shift: isize = 0;
        for c in &changes {
            let cur_start = (c.range.start as isize + shift) as usize;
            info.push((cur_start, cur_start + c.insert.len(), shift));
            shift += c.insert.len() as isize - (c.range.end - c.range.start) as isize;
        }
        let touching: Vec<usize> = (0..changes.len())
            .filter(|&j| info[j].0 <= range.end && info[j].1 >= range.start)
            .collect();
        if touching.is_empty() {
            // Disjoint from every change: its place in the old text is found by undoing the shift of the changes
            // that lie wholly before it.
            let mut before_shift: isize = 0;
            let mut position = changes.len();
            for j in 0..changes.len() {
                let (cur_start, cur_end, shift_before) = info[j];
                if cur_end < range.start {
                    before_shift = shift_before + changes[j].insert.len() as isize
                        - (changes[j].range.end - changes[j].range.start) as isize;
                }
                if cur_start > range.end && position == changes.len() {
                    position = j;
                }
            }
            let start = (range.start as isize - before_shift) as usize;
            let end = (range.end as isize - before_shift) as usize;
            changes.insert(
                position,
                Change {
                    range: start..end,
                    insert: text.clone(),
                },
            );
        } else {
            let lo = touching[0];
            let hi = touching[touching.len() - 1];
            let (cur_start_lo, _cur_end_lo, shift_lo) = info[lo];
            let (cur_start_hi, cur_end_hi, shift_hi) = info[hi];
            let start = if range.start >= cur_start_lo {
                changes[lo].range.start
            } else {
                (range.start as isize - shift_lo) as usize
            };
            let shift_after_hi = shift_hi + changes[hi].insert.len() as isize
                - (changes[hi].range.end - changes[hi].range.start) as isize;
            let end = if range.end <= cur_end_hi {
                changes[hi].range.end
            } else {
                (range.end as isize - shift_after_hi) as usize
            };
            let prefix: &str = if range.start > cur_start_lo {
                changes[lo]
                    .insert
                    .get(..range.start - cur_start_lo)
                    .ok_or(SyncError::BadEdit)?
            } else {
                ""
            };
            let suffix: &str = if range.end < cur_end_hi {
                changes[hi]
                    .insert
                    .get(range.end - cur_start_hi..)
                    .ok_or(SyncError::BadEdit)?
            } else {
                ""
            };
            let mut insert = String::with_capacity(prefix.len() + text.len() + suffix.len());
            insert.push_str(prefix);
            insert.push_str(text);
            insert.push_str(suffix);
            let _merged: Vec<Change> = changes
                .splice(
                    lo..=hi,
                    [Change {
                        range: start..end,
                        insert,
                    }],
                )
                .collect();
        }
    }
    changes.retain(|c| !(c.range.is_empty() && c.insert.is_empty()));
    Ok(changes)
}

/// Where a position of the view's text after the edits is in the session text after the same changes. `changes` are
/// in view coordinates before the edits (from [`compose_edits`]), `map` is the map before them.
fn position_after(position: usize, changes: &[Change], map: &CrMap, newline: &str) -> usize {
    let mut shift_view: isize = 0;
    let mut shift_session: isize = 0;
    for c in changes {
        let new_start = (c.range.start as isize + shift_view) as usize;
        let new_end = new_start + c.insert.len();
        if position < new_start {
            return (map.to_session((position as isize - shift_view) as usize) as isize
                + shift_session) as usize;
        }
        if position <= new_end {
            let before_text = c.insert.get(..position - new_start).unwrap_or("");
            let start_session = map.to_session(c.range.start) as isize + shift_session;
            return start_session as usize + session_len(before_text, newline);
        }
        let old_session_len = map.to_session(c.range.end) - map.to_session(c.range.start);
        shift_view += c.insert.len() as isize - (c.range.end - c.range.start) as isize;
        shift_session += session_len(&c.insert, newline) as isize - old_session_len as isize;
    }
    (map.to_session((position as isize - shift_view) as usize) as isize + shift_session) as usize
}

/// The session transaction for what the user did in the view.
///
/// - `edits`: the view's queue (`take_edits`), oldest first.
/// - `map`: the map of the session text before these edits.
/// - `selection_before`: the view's selections in the session before the edits (what undo restores).
/// - `selection_after`: the view's `(anchor, head)` after the edits, in the view's offsets.
/// - `keystroke`: the last edit was one typed character or one backspace (`last_edit_was_keystroke`), so the session
///   may coalesce it with the typing before it (REQ-ED-11); anything else is one undo step.
///
/// Ranges are converted to session offsets with `map`. A `\n` in inserted text becomes the document's dominant break.
pub fn edits_to_transaction(
    edits: &[EditorEdit],
    map: &CrMap,
    selection_before: Vec<Selection>,
    selection_after: (usize, usize),
    keystroke: bool,
) -> Result<Transaction, SyncError> {
    let view_changes = compose_edits(edits)?;
    let dominant = map.dominant_newline();
    let newline = dominant.as_str();
    let changes: Vec<Change> = view_changes
        .iter()
        .map(|c| Change {
            range: map.to_session(c.range.start)..map.to_session(c.range.end),
            insert: insert_for_session(&c.insert, newline),
        })
        .collect();
    let after = Selection {
        anchor: position_after(selection_after.0, &view_changes, map, newline),
        head: position_after(selection_after.1, &view_changes, map, newline),
    };
    Ok(Transaction {
        changes,
        selection_before,
        selection_after: vec![after],
        origin: if keystroke {
            Origin::Typing
        } else {
            Origin::Command
        },
    })
}

/// The one change that turns `old` into `new`: the text between their common prefix and common suffix, on character
/// boundaries. `None` when they are equal. Used where a whole new text is computed outside the editor (a task
/// toggled from a query card) and must reach the session as an edit, not as a reload.
pub fn diff_change(old: &str, new: &str) -> Option<Change> {
    if old == new {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    Some(Change {
        range: prefix..old.len() - suffix,
        insert: new[prefix..new.len() - suffix].to_string(),
    })
}

/// Whether the map must be read again from the session text after `tx` was applied. A document with `\r\n` pairs is
/// read again after every edit (one pass over the text); a document without them only when an insertion carries a
/// `\r`.
pub fn map_needs_rebuild(map: &CrMap, tx: &Transaction) -> bool {
    !map.is_identity() || tx.changes.iter().any(|c| c.insert.contains('\r'))
}

/// The edits that show the session's `applied` (an edit through another view, an undo, a redo) in a view, ready for
/// `EditorState::apply_external_edit` in the order given (last position first, so each range is still valid when it
/// is applied).
///
/// - `old_map`: the map of the session text before `applied`.
/// - `new_text`: the session text after it.
///
/// Fails with [`SyncError::SplitsLineBreak`] when a range or its replacement would cut a `\r\n` pair, and with
/// [`SyncError::BadEdit`] when the deltas do not fit the text; the caller then loads the whole text again.
pub fn applied_to_editor_edits(
    applied: &Applied,
    old_map: &CrMap,
    new_text: &str,
) -> Result<Vec<EditorEdit>, SyncError> {
    let bytes = new_text.as_bytes();
    let mut out: Vec<EditorEdit> = Vec::with_capacity(applied.deltas.len());
    let mut shift: isize = 0;
    for d in &applied.deltas {
        if d.range.start > d.range.end {
            return Err(SyncError::BadEdit);
        }
        if old_map.splits_pair(d.range.start) || old_map.splits_pair(d.range.end) {
            return Err(SyncError::SplitsLineBreak);
        }
        let new_start = (d.range.start as isize + shift) as usize;
        let new_end = new_start + d.new_len;
        let replacement = new_text.get(new_start..new_end).ok_or(SyncError::BadEdit)?;
        // The replacement must not cut a pair that continues outside it.
        if new_start > 0
            && bytes[new_start - 1] == b'\r'
            && replacement.as_bytes().first() == Some(&b'\n')
        {
            return Err(SyncError::SplitsLineBreak);
        }
        if replacement.as_bytes().last() == Some(&b'\r') && bytes.get(new_end) == Some(&b'\n') {
            return Err(SyncError::SplitsLineBreak);
        }
        out.push((
            old_map.to_editor(d.range.start)..old_map.to_editor(d.range.end),
            editor_text(replacement),
        ));
        shift += d.new_len as isize - (d.range.end - d.range.start) as isize;
    }
    out.reverse();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_editor_core::{EditDelta, Version};

    /// Apply sorted, non-overlapping changes (old coordinates) to a text.
    fn apply_changes(text: &str, changes: &[Change]) -> String {
        let mut out = String::new();
        let mut at = 0usize;
        for c in changes {
            assert!(c.range.start >= at, "changes overlap or are unsorted");
            out.push_str(&text[at..c.range.start]);
            out.push_str(&c.insert);
            at = c.range.end;
        }
        out.push_str(&text[at..]);
        out
    }

    fn apply_edits(text: &str, edits: &[EditorEdit]) -> String {
        let mut t = text.to_string();
        for (r, s) in edits {
            t.replace_range(r.clone(), s);
        }
        t
    }

    /// A small deterministic generator, so the randomized tests need no dependency and fail the same way each run.
    struct Lcg(u64);
    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items[self.below(items.len())]
        }
    }

    fn boundaries(text: &str) -> Vec<usize> {
        let mut b: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        b.push(text.len());
        b
    }

    fn ch(range: Range<usize>, insert: &str) -> Change {
        Change {
            range,
            insert: insert.to_string(),
        }
    }

    #[test]
    fn editor_text_turns_pairs_into_lf_and_keeps_a_lone_cr() {
        assert_eq!(editor_text("a\r\nb\nc\r\n"), "a\nb\nc\n");
        assert_eq!(editor_text("plain"), "plain");
        assert_eq!(editor_text("x\ry"), "x\ry");
        assert_eq!(editor_text("\r\r\n"), "\r\n");
    }

    #[test]
    fn a_text_without_pairs_has_the_identity_map() {
        let m = CrMap::from_session_text("one\ntwo\nthree");
        assert!(m.is_identity());
        assert_eq!(m.dominant_newline(), Newline::Lf);
        for o in 0..=13 {
            assert_eq!(m.to_editor(o), o);
            assert_eq!(m.to_session(o), o);
        }
        assert!(CrMap::from_session_text("").is_identity());
        assert!(CrMap::from_session_text("a\rb").is_identity());
    }

    #[test]
    fn offsets_map_across_crlf_pairs() {
        // a(0) \r(1) \n(2) b(3) \n(4) c(5) \r(6) \n(7)   view: a(0) \n(1) b(2) \n(3) c(4) \n(5)
        let m = CrMap::from_session_text("a\r\nb\nc\r\n");
        assert_eq!(m.to_editor(0), 0);
        assert_eq!(m.to_editor(1), 1);
        assert_eq!(m.to_editor(2), 1); // between \r and \n: the position before the view's \n
        assert_eq!(m.to_editor(3), 2);
        assert_eq!(m.to_editor(6), 5);
        assert_eq!(m.to_editor(8), 6);
        assert_eq!(m.to_session(0), 0);
        assert_eq!(m.to_session(1), 1); // before the pair, not inside it
        assert_eq!(m.to_session(2), 3);
        assert_eq!(m.to_session(5), 6);
        assert_eq!(m.to_session(6), 8);
        assert!(m.splits_pair(2) && m.splits_pair(7));
        assert!(!m.splits_pair(1) && !m.splits_pair(3) && !m.splits_pair(0));
        // View offsets survive the round trip.
        for z in 0..=6 {
            assert_eq!(m.to_editor(m.to_session(z)), z);
        }
    }

    #[test]
    fn the_dominant_break_follows_the_buffer_rule() {
        assert_eq!(
            CrMap::from_session_text("a\r\nb\r\nc\n").dominant_newline(),
            Newline::CrLf
        );
        assert_eq!(
            CrMap::from_session_text("a\r\nb\nc\n").dominant_newline(),
            Newline::Lf
        ); // a tie is Lf
        assert_eq!(
            CrMap::from_session_text("no break").dominant_newline(),
            Newline::Lf
        );
    }

    #[test]
    fn composing_no_edits_gives_no_changes() {
        assert_eq!(compose_edits(&[]).unwrap(), Vec::<Change>::new());
    }

    #[test]
    fn typing_a_word_is_one_change() {
        let edits = vec![(3..3, "h".to_string()), (4..4, "i".to_string())];
        assert_eq!(compose_edits(&edits).unwrap(), vec![ch(3..3, "hi")]);
    }

    #[test]
    fn typing_then_backspacing_everything_leaves_no_change() {
        let edits = vec![(2..2, "x".to_string()), (2..3, String::new())];
        assert_eq!(compose_edits(&edits).unwrap(), Vec::<Change>::new());
    }

    #[test]
    fn disjoint_edits_stay_separate_and_sorted_in_old_coordinates() {
        // Insert 3 bytes at 10, then 2 bytes at 2: the second is earlier in the text.
        let edits = vec![(10..10, "abc".to_string()), (2..2, "xy".to_string())];
        assert_eq!(
            compose_edits(&edits).unwrap(),
            vec![ch(2..2, "xy"), ch(10..10, "abc")]
        );
        // Insert at 2, then at 12 (which was 10 in the old text).
        let edits = vec![(2..2, "xy".to_string()), (12..12, "abc".to_string())];
        assert_eq!(
            compose_edits(&edits).unwrap(),
            vec![ch(2..2, "xy"), ch(10..10, "abc")]
        );
    }

    #[test]
    fn an_edit_that_swallows_earlier_changes_merges_them() {
        let edits = vec![
            (2..2, "A".to_string()),
            (6..6, "B".to_string()),
            (1..8, "Z".to_string()), // covers both
        ];
        let c = compose_edits(&edits).unwrap();
        assert_eq!(c, vec![ch(1..6, "Z")]);
        let text = "0123456789";
        assert_eq!(apply_changes(text, &c), apply_edits(text, &edits));
    }

    #[test]
    fn a_reversed_range_is_refused() {
        #[allow(clippy::reversed_empty_ranges)]
        let edits = vec![(5..2, "x".to_string())];
        assert_eq!(compose_edits(&edits), Err(SyncError::BadEdit));
    }

    #[test]
    fn composition_matches_applying_the_edits_one_by_one() {
        let mut rng = Lcg(7);
        for _ in 0..4000 {
            let mut text = String::new();
            for _ in 0..rng.below(9) {
                text.push_str(rng.pick(&["a", "b", "é", "\n", "c"]));
            }
            let mut current = text.clone();
            let mut edits: Vec<EditorEdit> = Vec::new();
            for _ in 0..1 + rng.below(5) {
                let b = boundaries(&current);
                let i = rng.below(b.len());
                let j = i + rng.below((b.len() - i).min(4));
                let mut insert = String::new();
                for _ in 0..rng.below(4) {
                    insert.push_str(rng.pick(&["x", "y", "\n", "ü"]));
                }
                current.replace_range(b[i]..b[j], &insert);
                edits.push((b[i]..b[j], insert));
            }
            let changes = compose_edits(&edits).unwrap();
            for w in changes.windows(2) {
                assert!(
                    w[0].range.end < w[1].range.start,
                    "changes touch or overlap: {changes:?}"
                );
            }
            assert_eq!(
                apply_changes(&text, &changes),
                current,
                "text {text:?} edits {edits:?}"
            );
        }
    }

    #[test]
    fn a_typed_newline_in_a_crlf_document_is_a_crlf() {
        // session "a\r\nb\r\n": the user types Enter right after "a" (view offset 1, before the first break).
        let session = "a\r\nb\r\n";
        let map = CrMap::from_session_text(session);
        let tx = edits_to_transaction(
            &[(1..1, "\n".to_string())],
            &map,
            vec![Selection::caret(1)],
            (2, 2),
            true,
        )
        .unwrap();
        assert_eq!(tx.changes, vec![ch(1..1, "\r\n")]);
        assert_eq!(tx.selection_before, vec![Selection::caret(1)]);
        assert_eq!(tx.selection_after, vec![Selection::caret(3)]); // after the new break
        assert_eq!(tx.origin, Origin::Typing);
        let after = apply_changes(session, &tx.changes);
        assert_eq!(after, "a\r\n\r\nb\r\n");
        assert_eq!(editor_text(&after), "a\n\nb\n");
    }

    #[test]
    fn typing_in_an_lf_document_changes_exactly_what_was_typed() {
        let session = "# Title\n\nbody $$x$$ here\nlast";
        let map = CrMap::from_session_text(session);
        assert!(map.is_identity());
        let tx = edits_to_transaction(
            &[(8..8, "w".to_string())],
            &map,
            vec![Selection::caret(8)],
            (9, 9),
            true,
        )
        .unwrap();
        assert_eq!(tx.changes, vec![ch(8..8, "w")]);
        assert_eq!(tx.selection_after, vec![Selection::caret(9)]);
        let after = apply_changes(session, &tx.changes);
        // ZG1, INV-RT: every byte outside the edit is the same.
        assert_eq!(&after[..8], &session[..8]);
        assert_eq!(&after[9..], &session[8..]);
        assert!(!map_needs_rebuild(&map, &tx));
    }

    #[test]
    fn a_selection_that_is_not_collapsed_maps_both_ends() {
        let session = "ab\r\ncd\r\nef";
        let map = CrMap::from_session_text(session);
        // The view has "ab\ncd\nef". The user selects "cd" (view 3..5) and types "Q": the selection is a caret after Q.
        let tx = edits_to_transaction(
            &[(3..5, "Q".to_string())],
            &map,
            vec![Selection { anchor: 4, head: 6 }],
            (4, 4),
            false,
        )
        .unwrap();
        assert_eq!(tx.changes, vec![ch(4..6, "Q")]);
        assert_eq!(tx.selection_after, vec![Selection::caret(5)]);
        assert_eq!(tx.origin, Origin::Command);
    }

    #[test]
    fn a_rebuild_is_needed_in_a_crlf_document_and_when_an_insertion_carries_a_cr() {
        let crlf = CrMap::from_session_text("a\r\nb");
        let lf = CrMap::from_session_text("a\nb");
        let plain = Transaction::single(0..0, "x", Selection::caret(0), Origin::Typing);
        let with_cr = Transaction::single(0..0, "x\r", Selection::caret(0), Origin::Typing);
        assert!(map_needs_rebuild(&crlf, &plain));
        assert!(!map_needs_rebuild(&lf, &plain));
        assert!(map_needs_rebuild(&lf, &with_cr));
    }

    #[test]
    fn diff_change_finds_the_one_changed_span() {
        assert_eq!(diff_change("same", "same"), None);
        assert_eq!(diff_change("- [ ] task", "- [x] task"), Some(ch(3..4, "x")));
        assert_eq!(diff_change("abc", "abXc"), Some(ch(2..2, "X")));
        assert_eq!(diff_change("abXc", "abc"), Some(ch(2..3, "")));
        assert_eq!(diff_change("", "new"), Some(ch(0..0, "new")));
        // Repeated characters: the prefix and suffix never overlap.
        assert_eq!(diff_change("aa", "aaa"), Some(ch(2..2, "a")));
        // Multi-byte characters are never cut.
        assert_eq!(diff_change("é", "è"), Some(ch(0..2, "è")));
        let (old, new) = ("x☐y", "x☑y");
        let c = diff_change(old, new).unwrap();
        assert_eq!(apply_changes(old, &[c]), new);
    }

    fn applied_of(changes: &[Change]) -> Applied {
        Applied {
            old_version: Version(0),
            new_version: Version(1),
            deltas: changes
                .iter()
                .map(|c| EditDelta {
                    range: c.range.clone(),
                    new_len: c.insert.len(),
                })
                .collect(),
            selection: vec![],
        }
    }

    #[test]
    fn an_applied_edit_becomes_view_edits_last_position_first() {
        let old = "one two three";
        let changes = vec![ch(0..3, "1"), ch(8..13, "3!")];
        let new = apply_changes(old, &changes);
        let edits =
            applied_to_editor_edits(&applied_of(&changes), &CrMap::from_session_text(old), &new)
                .unwrap();
        assert_eq!(
            edits,
            vec![(8..13, "3!".to_string()), (0..3, "1".to_string())]
        );
        assert_eq!(apply_edits(&editor_text(old), &edits), editor_text(&new));
    }

    #[test]
    fn an_applied_edit_in_a_crlf_document_uses_view_offsets_and_view_text() {
        let old = "a\r\nb\r\nc";
        // The undo of a break typed after "a": delete session 1..3.
        let changes = vec![ch(1..3, "")];
        let new = apply_changes(old, &changes);
        assert_eq!(new, "ab\r\nc");
        let edits =
            applied_to_editor_edits(&applied_of(&changes), &CrMap::from_session_text(old), &new)
                .unwrap();
        assert_eq!(edits, vec![(1..2, String::new())]);
        assert_eq!(apply_edits(&editor_text(old), &edits), editor_text(&new));
        // An insertion with a break in it arrives as a view break.
        let changes = vec![ch(0..0, "x\r\ny")];
        let new = apply_changes(old, &changes);
        let edits =
            applied_to_editor_edits(&applied_of(&changes), &CrMap::from_session_text(old), &new)
                .unwrap();
        assert_eq!(edits, vec![(0..0, "x\ny".to_string())]);
    }

    #[test]
    fn an_edit_that_cuts_a_pair_is_refused_so_the_caller_reloads() {
        let old = "a\r\nb";
        let map = CrMap::from_session_text(old);
        // Delete only the `\n` of the pair (session 2..3).
        let changes = vec![ch(2..3, "")];
        let new = apply_changes(old, &changes);
        assert_eq!(
            applied_to_editor_edits(&applied_of(&changes), &map, &new),
            Err(SyncError::SplitsLineBreak)
        );
        // A replacement that begins with `\n` right after a kept `\r`.
        let changes = vec![ch(2..2, "\nz")];
        let new = apply_changes(old, &changes);
        assert_eq!(
            applied_to_editor_edits(&applied_of(&changes), &map, &new),
            Err(SyncError::SplitsLineBreak)
        );
    }

    #[test]
    fn deltas_that_do_not_fit_the_text_are_refused() {
        let applied = Applied {
            old_version: Version(0),
            new_version: Version(1),
            deltas: vec![EditDelta {
                range: 0..0,
                new_len: 50,
            }],
            selection: vec![],
        };
        assert_eq!(
            applied_to_editor_edits(&applied, &CrMap::from_session_text("abc"), "abc"),
            Err(SyncError::BadEdit)
        );
    }

    /// AC-WIN-1, REQ-ED-2, ZG1: for random documents (LF, CRLF and mixed) and random edit sequences, the session text
    /// after the transaction has the view's text, no byte outside the changed ranges differs, the caret lands where
    /// it was in the view, and the same change shown to another view gives that view's text.
    #[test]
    fn randomized_round_trip_changes_no_byte_outside_an_edit() {
        let mut rng = Lcg(2026);
        for round in 0..6000 {
            let mut session = String::new();
            for _ in 0..rng.below(10) {
                session.push_str(rng.pick(&["a", "b", "é", "\n", "\r\n", "c"]));
            }
            let map = CrMap::from_session_text(&session);
            let view = editor_text(&session);
            let mut current = view.clone();
            let mut edits: Vec<EditorEdit> = Vec::new();
            for _ in 0..1 + rng.below(4) {
                let b = boundaries(&current);
                let i = rng.below(b.len());
                let j = i + rng.below((b.len() - i).min(4));
                let mut insert = String::new();
                for _ in 0..rng.below(4) {
                    insert.push_str(rng.pick(&["x", "y", "\n", "ü"]));
                }
                current.replace_range(b[i]..b[j], &insert);
                edits.push((b[i]..b[j], insert));
            }
            let b = boundaries(&current);
            let q = b[rng.below(b.len())];
            let tx = edits_to_transaction(&edits, &map, vec![Selection::caret(0)], (q, q), true)
                .unwrap();
            let after = apply_changes(&session, &tx.changes);
            assert_eq!(
                editor_text(&after),
                current,
                "round {round}: session {session:?} edits {edits:?}"
            );
            if let (Some(first), Some(last)) = (tx.changes.first(), tx.changes.last()) {
                assert_eq!(
                    &after[..first.range.start],
                    &session[..first.range.start],
                    "round {round}"
                );
                assert!(after.ends_with(&session[last.range.end..]), "round {round}");
            } else {
                assert_eq!(after, session, "round {round}");
            }
            let new_map = CrMap::from_session_text(&after);
            assert_eq!(
                new_map.to_editor(tx.selection_after[0].head),
                q,
                "round {round}: caret"
            );
            let applied = applied_of(&tx.changes);
            let shown = applied_to_editor_edits(&applied, &map, &after).unwrap();
            assert_eq!(
                apply_edits(&view, &shown),
                current,
                "round {round}: other view"
            );
        }
    }
}
