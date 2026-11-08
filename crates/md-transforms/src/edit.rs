//! Edits on a string: the small vocabulary every command is written in.
//!
//! A command computes a list of [`Edit`]s against the text it was given plus the selection that
//! should result. Applying the edits, or mapping other selections through them, is done here, so a
//! command can never change anything it did not name (INV-RT-3).

use std::ops::Range;

use regolith_markdown_text_buffer::Selection;

/// Replace `range` of the original text with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub(crate) fn insert(at: usize, text: &str) -> Edit {
        Edit {
            range: at..at,
            text: text.to_string(),
        }
    }

    pub(crate) fn replace(range: Range<usize>, text: &str) -> Edit {
        Edit {
            range,
            text: text.to_string(),
        }
    }

    pub(crate) fn delete(range: Range<usize>) -> Edit {
        Edit {
            range,
            text: String::new(),
        }
    }
}

/// What a command produces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub edits: Vec<Edit>,
    pub selection: Selection,
}

impl Outcome {
    pub(crate) fn unchanged(selection: Selection) -> Outcome {
        Outcome {
            edits: Vec::new(),
            selection,
        }
    }
}

/// Sort edits, drop no-ops and apply them to `text`.
pub(crate) fn normalize(mut edits: Vec<Edit>) -> Vec<Edit> {
    edits.retain(|e| !(e.range.is_empty() && e.text.is_empty()));
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    edits
}

pub(crate) fn apply_edits(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        out.push_str(&text[at..e.range.start]);
        out.push_str(&e.text);
        at = e.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// Where `offset` of the original text is after the edits. An insertion exactly at `offset` is
/// before it when `after` is true and after it otherwise.
pub(crate) fn map_offset(edits: &[Edit], offset: usize, after: bool) -> usize {
    let mut shift: isize = 0;
    for e in edits {
        let (s, t) = (e.range.start, e.range.end);
        let new_len = e.text.len();
        if t == s {
            if s < offset || (s == offset && after) {
                shift += new_len as isize;
            } else {
                break;
            }
        } else if t <= offset {
            shift += new_len as isize - (t - s) as isize;
        } else if s < offset {
            let base = (s as isize + shift) as usize;
            return if after { base + new_len } else { base };
        } else {
            break;
        }
    }
    (offset as isize + shift) as usize
}

/// Map a selection: its start keeps its place before an insertion at it when the selection is not
/// empty (the selection grows to cover the new text); a caret moves past it.
pub(crate) fn map_selection(edits: &[Edit], sel: Selection) -> Selection {
    if sel.is_collapsed() {
        let p = map_offset(edits, sel.head, true);
        return Selection::caret(p);
    }
    let forward = sel.anchor <= sel.head;
    let (start, end) = (sel.range().start, sel.range().end);
    let s = map_offset(edits, start, false);
    let e = map_offset(edits, end, true);
    if forward {
        Selection { anchor: s, head: e }
    } else {
        Selection { anchor: e, head: s }
    }
}

/// An edit that replaces `range` with `new_text`, trimmed to the bytes that actually differ.
pub(crate) fn minimal_replace(text: &str, range: Range<usize>, new_text: &str) -> Option<Edit> {
    let old = &text[range.clone()];
    if old == new_text {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(new_text.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while prefix > 0 && !(old.is_char_boundary(prefix) && new_text.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_suffix = old.len().min(new_text.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new_text.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while suffix > 0
        && !(old.is_char_boundary(old.len() - suffix)
            && new_text.is_char_boundary(new_text.len() - suffix))
    {
        suffix -= 1;
    }
    Some(Edit {
        range: range.start + prefix..range.end - suffix,
        text: new_text[prefix..new_text.len() - suffix].to_string(),
    })
}

/// One line of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    /// First byte.
    pub start: usize,
    /// End without the line break.
    pub end: usize,
    /// End with the line break.
    pub full_end: usize,
}

/// Split into lines. Text that is empty or ends with a break has a final empty line.
pub(crate) fn lines_of(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        let full_end = start + raw.len();
        let mut end = full_end;
        if raw.ends_with('\n') {
            end -= 1;
            if raw.ends_with("\r\n") {
                end -= 1;
            }
        }
        out.push(Line {
            start,
            end,
            full_end,
        });
        start = full_end;
    }
    if text.is_empty() || text.ends_with('\n') {
        out.push(Line {
            start: text.len(),
            end: text.len(),
            full_end: text.len(),
        });
    }
    out
}

pub(crate) fn line_index_at(lines: &[Line], offset: usize) -> usize {
    let mut idx = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.start <= offset {
            idx = i;
        } else {
            break;
        }
    }
    idx
}

/// Indices of the lines a selection touches. A selection that ends exactly at the start of a line
/// does not include it.
pub(crate) fn selected_line_indices(lines: &[Line], sel: Selection) -> Range<usize> {
    let r = sel.range();
    let first = line_index_at(lines, r.start);
    let mut last = line_index_at(lines, r.end);
    if !r.is_empty() && last > first && lines[last].start == r.end {
        last -= 1;
    }
    first..last + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_apply_and_map() {
        let edits = vec![Edit::insert(0, "> "), Edit::replace(3..4, "XY")];
        assert_eq!(apply_edits("a\nb\nc", &edits), "> a\nbXYc");
        assert_eq!(map_offset(&edits, 0, true), 2);
        assert_eq!(map_offset(&edits, 0, false), 0);
        assert_eq!(map_offset(&edits, 5, true), 8);
    }

    #[test]
    fn minimal_replace_trims_common_ends() {
        let e = minimal_replace("abcdef", 0..6, "abXYef").expect("differs");
        assert_eq!((e.range, e.text.as_str()), (2..4, "XY"));
        assert!(minimal_replace("same", 0..4, "same").is_none());
    }

    #[test]
    fn lines_include_a_final_empty_one() {
        assert_eq!(lines_of("a\nb").len(), 2);
        assert_eq!(lines_of("a\n").len(), 2);
        assert_eq!(lines_of("").len(), 1);
        let l = lines_of("a\r\nb");
        assert_eq!((l[0].end, l[0].full_end), (1, 3));
    }

    #[test]
    fn selections_cover_whole_lines() {
        let text = "a\nb\nc";
        let l = lines_of(text);
        assert_eq!(
            selected_line_indices(&l, Selection { anchor: 0, head: 2 }),
            0..1
        );
        assert_eq!(
            selected_line_indices(&l, Selection { anchor: 0, head: 3 }),
            0..2
        );
    }
}
