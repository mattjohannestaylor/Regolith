//! Smart typing (5.9): the keys whose meaning depends on the block the caret is in. Table keys
//! live in `table.rs`; this file dispatches and implements list continuation and renumbering.
//!
//! Every function is pure and answers [`TransformError::NotApplicable`] when the key has no smart
//! meaning, so the caller falls back to the ordinary action.

use regolith_markdown_text_buffer::{Origin, Selection, Transaction};

use crate::contract::{Key, TransformContext, TransformError};
use crate::edit::{Edit, Line, Outcome, apply_edits, line_index_at, lines_of, normalize};
use crate::{blocks, run, table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Bullet(char),
    Numbered {
        number: u64,
        delimiter: char,
        width: usize,
    },
}

#[derive(Clone, Debug)]
struct Item {
    /// Leading whitespace.
    indent: String,
    marker: Marker,
    /// The spaces between the marker and the content, at least one when there is content.
    gap: usize,
    /// Byte offset in the line where the content (checkbox included) starts.
    content_start: usize,
    /// A task checkbox follows the marker.
    checkbox: bool,
    /// Byte offset in the line where the text after the checkbox starts.
    text_start: usize,
}

fn parse_item(line: &str) -> Option<Item> {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent_len..];
    let first = rest.chars().next()?;
    let (marker, marker_len) = if matches!(first, '-' | '*' | '+') {
        (Marker::Bullet(first), 1)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let delimiter = *rest.as_bytes().get(digits)?;
        if delimiter != b'.' && delimiter != b')' {
            return None;
        }
        let number = rest[..digits].parse::<u64>().ok()?;
        (
            Marker::Numbered {
                number,
                delimiter: delimiter as char,
                width: digits,
            },
            digits + 1,
        )
    };
    let after = &rest[marker_len..];
    if !(after.is_empty() || after.starts_with(' ') || after.starts_with('\t')) {
        return None;
    }
    let gap = after.len() - after.trim_start_matches(' ').len();
    let content_start = indent_len + marker_len + gap;
    let body = &line[content_start..];
    let boxed = (body.starts_with("[ ]") || body.starts_with("[x]") || body.starts_with("[X]"))
        && (body.len() == 3 || body.as_bytes()[3] == b' ');
    let text_start = if boxed {
        content_start + if body.len() == 3 { 3 } else { 4 }
    } else {
        content_start
    };
    Some(Item {
        indent: line[..indent_len].to_string(),
        marker,
        gap,
        content_start,
        checkbox: boxed,
        text_start,
    })
}

/// Whether the line `index` is inside a fenced code block that opened on an earlier line.
pub(crate) fn in_code_fence(text: &str, lines: &[Line], index: usize) -> bool {
    // Closed only by its own character, at least as long as it opened, with nothing after it.
    let mut open: Option<(char, usize)> = None;
    for l in lines.iter().take(index) {
        let t = text[l.start..l.end].trim_start();
        let Some(mark) = t.chars().next().filter(|c| matches!(c, '`' | '~')) else {
            continue;
        };
        let len = t.chars().take_while(|c| *c == mark).count();
        let rest = &t[len..];
        if len < 3 || (mark == '`' && rest.contains('`')) {
            continue;
        }
        match open {
            None => open = Some((mark, len)),
            Some((m, n)) if m == mark && len >= n && rest.trim().is_empty() => open = None,
            Some(_) => {}
        }
    }
    open.is_some()
}

/// The numbered siblings after line `from`: (offset of the digits, number of digits, number).
fn following_siblings(
    text: &str,
    lines: &[Line],
    from: usize,
    base_indent: usize,
    delimiter: char,
) -> Vec<(usize, usize, u64)> {
    let mut out = Vec::new();
    for l in lines.iter().skip(from) {
        let t = &text[l.start..l.end];
        if t.trim().is_empty() {
            break;
        }
        let indent = t.len() - t.trim_start_matches([' ', '\t']).len();
        if indent < base_indent {
            break;
        }
        if indent > base_indent {
            continue;
        }
        match parse_item(t) {
            Some(Item {
                marker:
                    Marker::Numbered {
                        number,
                        delimiter: d,
                        width,
                    },
                ..
            }) if d == delimiter => out.push((l.start + indent, width, number)),
            _ => break,
        }
    }
    out
}

fn list_enter(text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    let lines = lines_of(text);
    let i = line_index_at(&lines, sel.head);
    let l = lines[i];
    let line = &text[l.start..l.end];
    let item = parse_item(line).ok_or(TransformError::NotApplicable)?;
    let col = sel.head - l.start;
    if col < item.content_start
        || (item.checkbox && col < item.text_start && col != item.content_start)
    {
        return Err(TransformError::NotApplicable);
    }
    if line[item.text_start..].trim().is_empty() {
        // An empty item ends the list level: outdent a nested one, drop the marker of a top-level one.
        if !item.indent.is_empty() {
            return Ok(blocks::outdent(text, Selection::caret(sel.head)));
        }
        return Ok(Outcome {
            edits: vec![Edit::delete(l.start..l.end)],
            selection: Selection::caret(l.start),
        });
    }
    let gap = " ".repeat(item.gap.max(1));
    let mut insert = String::new();
    insert.push_str(nl);
    insert.push_str(&item.indent);
    let mut edits: Vec<Edit> = Vec::new();
    match item.marker {
        Marker::Bullet(ch) => {
            insert.push(ch);
            insert.push_str(&gap);
        }
        Marker::Numbered {
            number, delimiter, ..
        } => {
            let siblings = following_siblings(text, &lines, i + 1, item.indent.len(), delimiter);
            // A list numbered 1. 1. 1. keeps its style; a counting list is renumbered after the new item.
            let counting = siblings.first().is_none_or(|&(_, _, n)| n != number);
            let new_number = if counting { number + 1 } else { number };
            insert.push_str(&new_number.to_string());
            insert.push(delimiter);
            insert.push_str(&gap);
            if counting {
                for (expected, (at, width, n)) in (new_number + 1..).zip(siblings) {
                    if n != expected {
                        edits.push(Edit::replace(at..at + width, &expected.to_string()));
                    }
                }
            }
        }
    }
    if item.checkbox {
        insert.push_str("[ ] ");
    }
    let caret = sel.head + insert.len();
    edits.push(Edit::insert(sel.head, &insert));
    Ok(Outcome {
        edits,
        selection: Selection::caret(caret),
    })
}

fn run_key(key: Key, text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    let sel = Selection {
        anchor: sel.anchor.min(text.len()),
        head: sel.head.min(text.len()),
    };
    let lines = lines_of(text);
    if in_code_fence(text, &lines, line_index_at(&lines, sel.head)) {
        return Err(TransformError::NotApplicable);
    }
    match key {
        Key::Enter => {
            if !sel.is_collapsed() {
                return Err(TransformError::NotApplicable);
            }
            table::enter(text, sel, nl).or_else(|_| list_enter(text, sel, nl))
        }
        Key::ShiftEnter => {
            if !sel.is_collapsed() {
                return Err(TransformError::NotApplicable);
            }
            table::shift_enter(text, sel, nl)
        }
        Key::Backspace => {
            if !sel.is_collapsed() {
                return Err(TransformError::NotApplicable);
            }
            table::backspace(text, sel)
        }
        Key::Char(c) => table::grow_on_char(text, sel, c),
    }
}

pub(crate) fn apply_key(
    key: Key,
    ctx: &TransformContext<'_>,
) -> Result<Transaction, TransformError> {
    let text = ctx.text.text();
    let primary = ctx
        .selections
        .first()
        .copied()
        .unwrap_or_else(|| Selection::caret(0));
    let outcome = run_key(key, &text, primary, ctx.newline.as_str())?;
    Ok(run::to_transaction(outcome, ctx, &text, Origin::Typing))
}

pub(crate) fn apply_key_to_str(
    key: Key,
    text: &str,
    selection: Selection,
) -> Result<(String, Selection), TransformError> {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let outcome = run_key(key, text, selection, nl)?;
    let edits = normalize(outcome.edits);
    Ok((apply_edits(text, &edits), outcome.selection))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_parse_with_markers_gaps_and_boxes() {
        let it = parse_item("  - [x] done").expect("item");
        assert_eq!(
            (
                it.indent.as_str(),
                it.checkbox,
                it.content_start,
                it.text_start
            ),
            ("  ", true, 4, 8)
        );
        let n = parse_item("12) text").expect("item");
        assert_eq!(
            n.marker,
            Marker::Numbered {
                number: 12,
                delimiter: ')',
                width: 2
            }
        );
        assert!(parse_item("-text").is_none());
        assert!(parse_item("1.5 apples").is_none());
        assert!(parse_item("plain").is_none());
    }

    #[test]
    fn fences_are_tracked_by_character() {
        let text = "a\n```\n- x\n~~~\n```\n- y";
        let lines = lines_of(text);
        assert!(in_code_fence(text, &lines, 2));
        assert!(in_code_fence(text, &lines, 3));
        assert!(!in_code_fence(text, &lines, 5));
    }
}
