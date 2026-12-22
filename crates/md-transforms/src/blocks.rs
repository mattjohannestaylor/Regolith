//! Block commands: headings, lists, quotes, callouts, code blocks, rules, footnotes, indentation.

use regolith_markdown_text_buffer::Selection;

use crate::contract::{ListKind, TransformError};
use crate::edit::{
    Edit, Line, Outcome, line_index_at, lines_of, map_selection, selected_line_indices,
};

/// A prefix to swap on one line: replace `range` with `text`.
fn swap(
    text: &str,
    sel: Selection,
    make: impl Fn(&str, usize) -> (usize, usize, String),
) -> Outcome {
    let lines = lines_of(text);
    let idx = selected_line_indices(&lines, sel);
    let mut edits = Vec::new();
    for (n, i) in idx.enumerate() {
        let l = lines[i];
        let (from, to, new) = make(&text[l.start..l.end], n);
        edits.push(Edit::replace(l.start + from..l.start + to, &new));
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// Heading level 1 to 6, or a plain paragraph for `None`.
pub(crate) fn heading(
    text: &str,
    sel: Selection,
    level: Option<u8>,
) -> Result<Outcome, TransformError> {
    if let Some(n) = level
        && !(1..=6).contains(&n)
    {
        return Err(TransformError::InvalidArgument(format!(
            "heading level {n} is not between 1 and 6"
        )));
    }
    Ok(swap(text, sel, |line, _| {
        let hashes = line.bytes().take_while(|&b| b == b'#').count();
        let strip = if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            hashes + 1
        } else {
            0
        };
        let new = level.map_or(String::new(), |n| {
            format!("{} ", "#".repeat(usize::from(n)))
        });
        (0, strip, new)
    }))
}

/// A list marker at the start of a line: (indent length, marker length, kind).
fn list_marker(line: &str) -> Option<(usize, usize, ListKind)> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    for bullet in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            let b = after.as_bytes();
            if b.len() >= 3 && b[0] == b'[' && b[2] == b']' && (b.len() == 3 || b[3] == b' ') {
                let marker = 2 + if b.len() == 3 { 3 } else { 4 };
                return Some((indent, marker, ListKind::Task));
            }
            return Some((indent, 2, ListKind::Bullet));
        }
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 9 {
        let tail = &rest[digits..];
        if tail.starts_with(". ") || tail.starts_with(") ") {
            return Some((indent, digits + 2, ListKind::Numbered));
        }
    }
    None
}

/// Toggle a list kind on the selected lines.
pub(crate) fn list(text: &str, sel: Selection, kind: ListKind) -> Outcome {
    let lines = lines_of(text);
    let idx = selected_line_indices(&lines, sel);
    let non_empty: Vec<usize> = idx
        .clone()
        .filter(|&i| lines[i].end > lines[i].start)
        .collect();
    let all_same = !non_empty.is_empty()
        && non_empty.iter().all(|&i| {
            let l = lines[i];
            list_marker(&text[l.start..l.end]).is_some_and(|(_, _, k)| k == kind)
        });
    let mut edits = Vec::new();
    let mut number = 0;
    for i in idx {
        let l = lines[i];
        let line = &text[l.start..l.end];
        if line.trim().is_empty() {
            continue;
        }
        let (indent, marker_len) = match list_marker(line) {
            Some((ind, len, _)) => (ind, len),
            None => (line.len() - line.trim_start().len(), 0),
        };
        let at = l.start + indent;
        let new = if all_same {
            String::new()
        } else {
            number += 1;
            match kind {
                ListKind::Bullet => "- ".to_string(),
                ListKind::Numbered => format!("{number}. "),
                ListKind::Task => "- [ ] ".to_string(),
            }
        };
        edits.push(Edit::replace(at..at + marker_len, &new));
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// Toggle a blockquote on the selected lines.
pub(crate) fn quote(text: &str, sel: Selection) -> Outcome {
    let lines = lines_of(text);
    let idx = selected_line_indices(&lines, sel);
    let all_quoted = idx.clone().all(|i| {
        let l = lines[i];
        text[l.start..l.end].trim_start().starts_with('>')
    });
    let mut edits = Vec::new();
    for i in idx {
        let l = lines[i];
        let line = &text[l.start..l.end];
        if all_quoted {
            let indent = line.len() - line.trim_start().len();
            let after = &line[indent + 1..];
            let strip = 1 + usize::from(after.starts_with(' '));
            edits.push(Edit::delete(l.start + indent..l.start + indent + strip));
        } else if line.is_empty() {
            edits.push(Edit::insert(l.start, ">"));
        } else {
            edits.push(Edit::insert(l.start, "> "));
        }
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// Wrap the selected lines in a callout.
pub(crate) fn callout(text: &str, sel: Selection, kind: &str, nl: &str) -> Outcome {
    let lines = lines_of(text);
    let idx = selected_line_indices(&lines, sel);
    let first = lines[idx.start];
    let mut edits = vec![Edit::insert(first.start, &format!("> [!{kind}]{nl}"))];
    for i in idx {
        let l = lines[i];
        edits.push(Edit::insert(
            l.start,
            if l.end == l.start { ">" } else { "> " },
        ));
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// A fenced code block around the selected lines, or an empty one at the caret.
pub(crate) fn code_block(text: &str, sel: Selection, language: Option<&str>, nl: &str) -> Outcome {
    let lines = lines_of(text);
    let fence = format!("```{}", language.unwrap_or(""));
    if sel.is_collapsed() {
        let l = lines[line_index_at(&lines, sel.head)];
        if l.end == l.start {
            let new = format!("{fence}{nl}{nl}```");
            return Outcome {
                edits: vec![Edit::replace(l.start..l.end, &new)],
                selection: Selection::caret(l.start + fence.len() + nl.len()),
            };
        }
        let new = format!("{nl}{fence}{nl}{nl}```");
        return Outcome {
            edits: vec![Edit::insert(l.end, &new)],
            selection: Selection::caret(l.end + nl.len() + fence.len() + nl.len()),
        };
    }
    let idx = selected_line_indices(&lines, sel);
    let (first, last) = (lines[idx.start], lines[idx.end - 1]);
    let body = &text[first.start..last.end];
    let new = format!("{fence}{nl}{body}{nl}```");
    let sel_start = first.start + fence.len() + nl.len();
    Outcome {
        edits: vec![Edit::replace(first.start..last.end, &new)],
        selection: Selection {
            anchor: sel_start,
            head: sel_start + body.len(),
        },
    }
}

/// A line at the caret's line end, separated from text by blank lines.
///
/// Returns the edit, the offset of the block inside the edit's text, and the offset just after it.
fn block_after_line(text: &str, sel: Selection, block: &str, nl: &str) -> (Edit, usize, usize) {
    let lines = lines_of(text);
    let l: Line = lines[line_index_at(&lines, sel.head)];
    if l.end == l.start {
        // `---` right under a line of text makes that line a heading (E19).
        let above = line_index_at(&lines, sel.head).checked_sub(1);
        let gap = match above.map(|i| lines[i]) {
            Some(a) if !text[a.start..a.end].trim().is_empty() => nl,
            _ => "",
        };
        return (
            Edit::replace(l.start..l.end, &format!("{gap}{block}")),
            gap.len(),
            l.start + gap.len() + block.len(),
        );
    }
    let new = format!("{nl}{nl}{block}{nl}");
    let after = l.end + new.len();
    (Edit::insert(l.end, &new), 2 * nl.len(), after)
}

/// `---` on its own line.
pub(crate) fn horizontal_rule(text: &str, sel: Selection, nl: &str) -> Outcome {
    let (edit, _, caret) = block_after_line(text, sel, "---", nl);
    Outcome {
        edits: vec![edit],
        selection: Selection::caret(caret),
    }
}

/// An empty table with a header, a delimiter and `rows` body rows.
pub(crate) fn insert_table(
    text: &str,
    sel: Selection,
    rows: usize,
    columns: usize,
    nl: &str,
) -> Result<Outcome, TransformError> {
    if columns == 0 {
        return Err(TransformError::InvalidArgument(
            "a table needs at least one column".to_string(),
        ));
    }
    let headers: Vec<String> = (1..=columns).map(|c| format!("Column {c}")).collect();
    let body: Vec<Vec<String>> = (0..rows).map(|_| vec![String::new(); columns]).collect();
    let table = crate::table::Table::new(headers, body);
    let rendered = table.render(nl);
    let (edit, offset, _) = block_after_line(text, sel, &rendered.text, nl);
    let caret = edit.range.start + offset + rendered.cell_starts[0][0];
    Ok(Outcome {
        edits: vec![edit],
        selection: Selection::caret(caret),
    })
}

/// A footnote reference at the caret and its definition at the end of the note.
pub(crate) fn footnote(text: &str, sel: Selection, nl: &str) -> Outcome {
    let mut max = 0u32;
    let mut rest = text;
    while let Some(i) = rest.find("[^") {
        let after = &rest[i + 2..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() && after[digits.len()..].starts_with(']') {
            max = max.max(digits.parse().unwrap_or(0));
        }
        rest = after;
    }
    let n = max + 1;
    let reference = format!("[^{n}]");
    let definition = format!("[^{n}]: ");
    let at = sel.range().end.min(text.len());
    let trailing = if text.ends_with(&format!("{nl}{nl}")) {
        String::new()
    } else if text.ends_with('\n') {
        nl.to_string()
    } else {
        format!("{nl}{nl}")
    };
    if at == text.len() {
        let new = format!("{reference}{trailing}{definition}");
        let caret = at + new.len();
        return Outcome {
            edits: vec![Edit::insert(at, &new)],
            selection: Selection::caret(caret),
        };
    }
    let end = text.len();
    let tail = format!("{trailing}{definition}");
    let caret = end + reference.len() + tail.len();
    Outcome {
        edits: vec![Edit::insert(at, &reference), Edit::insert(end, &tail)],
        selection: Selection::caret(caret),
    }
}

fn indent_unit(line: &str) -> &'static str {
    match list_marker(line) {
        Some((_, _, ListKind::Numbered)) => "   ",
        _ => "  ",
    }
}

fn leading_width(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// The selected lines plus the more deeply indented lines that follow them.
fn with_children(text: &str, lines: &[Line], sel: Selection) -> Vec<usize> {
    let idx = selected_line_indices(lines, sel);
    let mut out: Vec<usize> = Vec::new();
    let mut i = idx.start;
    while i < lines.len() {
        let l = lines[i];
        let line = &text[l.start..l.end];
        if i < idx.end {
            out.push(i);
            i += 1;
            continue;
        }
        // A following line is a child when it is more indented than the last selected line.
        let parent = &text[lines[idx.end - 1].start..lines[idx.end - 1].end];
        if !line.trim().is_empty() && leading_width(line) > leading_width(parent) {
            out.push(i);
            i += 1;
        } else {
            break;
        }
    }
    out
}

/// Indent the selected list items and their children.
pub(crate) fn indent(text: &str, sel: Selection) -> Outcome {
    let lines = lines_of(text);
    let mut edits = Vec::new();
    for i in with_children(text, &lines, sel) {
        let l = lines[i];
        let line = &text[l.start..l.end];
        if line.trim().is_empty() {
            continue;
        }
        edits.push(Edit::insert(l.start, indent_unit(line)));
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// Outdent the selected list items and their children.
pub(crate) fn outdent(text: &str, sel: Selection) -> Outcome {
    let lines = lines_of(text);
    let mut edits = Vec::new();
    for i in with_children(text, &lines, sel) {
        let l = lines[i];
        let line = &text[l.start..l.end];
        let unit = indent_unit(line).len();
        let strip = if line.starts_with('\t') {
            1
        } else {
            line.bytes().take_while(|&b| b == b' ').count().min(unit)
        };
        if strip > 0 {
            edits.push(Edit::delete(l.start..l.start + strip));
        }
    }
    let selection = map_selection(&edits, sel);
    Outcome { edits, selection }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::apply_edits;

    fn run(o: Outcome, text: &str) -> (String, Selection) {
        (
            apply_edits(text, &crate::edit::normalize(o.edits)),
            o.selection,
        )
    }

    #[test]
    fn headings_swap_the_marker() {
        let o = heading("title", Selection::caret(0), Some(2)).expect("ok");
        assert_eq!(
            run(o, "title"),
            ("## title".to_string(), Selection::caret(3))
        );
        let o = heading("## title", Selection::caret(3), None).expect("ok");
        assert_eq!(run(o, "## title").0, "title");
        assert!(heading("x", Selection::caret(0), Some(7)).is_err());
    }

    #[test]
    fn lists_toggle_and_number() {
        let sel = Selection { anchor: 0, head: 3 };
        let (t, s) = run(list("a\nb", sel, ListKind::Bullet), "a\nb");
        assert_eq!(
            (t.as_str(), s),
            ("- a\n- b", Selection { anchor: 0, head: 7 })
        );
        let (t, _) = run(list("a\nb", sel, ListKind::Numbered), "a\nb");
        assert_eq!(t, "1. a\n2. b");
        let (t, _) = run(
            list(
                "- a\n- b",
                Selection { anchor: 0, head: 7 },
                ListKind::Bullet,
            ),
            "- a\n- b",
        );
        assert_eq!(t, "a\nb");
    }

    #[test]
    fn footnotes_number_themselves() {
        let o = footnote("text [^1]\n", Selection::caret(0), "\n");
        let (t, _) = run(o, "text [^1]\n");
        assert!(t.starts_with("[^2]text") && t.ends_with("[^2]: "), "{t:?}");
    }

    #[test]
    fn indent_moves_children_too() {
        let text = "- a\n  - child\n- b";
        let (t, _) = run(indent(text, Selection::caret(0)), text);
        assert_eq!(t, "  - a\n    - child\n- b");
    }
}
