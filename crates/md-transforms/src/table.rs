//! Tables: finding one in the text, a model of its cells, rendering, and the table commands
//! (REQ-TBL-2 to REQ-TBL-7). Only the table containing the caret is ever rewritten (REQ-TBL-5).

use std::ops::Range;

use regolith_markdown_syntax::Alignment;
use regolith_markdown_text_buffer::Selection;

use crate::contract::{Move, TableCommand, TableCopyFormat, TransformError};
use crate::edit::{Edit, Line, Outcome, line_index_at, lines_of, minimal_replace};

/// The cells of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    pub headers: Vec<String>,
    pub aligns: Vec<Alignment>,
    pub rows: Vec<Vec<String>>,
}

/// A table rendered as text, with where each cell's content starts (row 0 is the header).
pub(crate) struct Rendered {
    pub text: String,
    pub cell_starts: Vec<Vec<usize>>,
}

/// A table found in a text.
pub(crate) struct Located {
    pub table: Table,
    /// From the first byte of the header line to the end of the last row, without its break.
    pub range: Range<usize>,
    /// Row (0 is the header) and column of the caret.
    pub caret: (usize, usize),
    /// Where each cell's content starts in the original text.
    pub starts: Vec<Vec<usize>>,
}

fn unescaped_pipes(line: &str) -> Vec<usize> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'|' => out.push(i),
            _ => {}
        }
        i += 1;
    }
    out
}

/// Split a row into trimmed cells at unescaped pipes; the outer pipes are not cells.
pub(crate) fn split_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let pipes = unescaped_pipes(t);
    let mut bounds: Vec<usize> = Vec::new();
    let leading = pipes.first() == Some(&0);
    let trailing = t.len() > 1 && pipes.last() == Some(&(t.len() - 1));
    let mut start = if leading { 1 } else { 0 };
    for &p in &pipes {
        if p == 0 && leading {
            continue;
        }
        if trailing && p == t.len() - 1 {
            continue;
        }
        bounds.push(p);
    }
    let mut cells = Vec::new();
    for p in bounds {
        cells.push(t[start..p].trim().to_string());
        start = p + 1;
    }
    let end = if trailing { t.len() - 1 } else { t.len() };
    if start <= end {
        cells.push(t[start..end].trim().to_string());
    }
    cells
}

fn is_delimiter_row(line: &str) -> bool {
    if !line.contains('-') || !has_pipe(line) {
        return false;
    }
    let cells = split_cells(line);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let core = c.trim_matches(':');
            !core.is_empty() && core.bytes().all(|b| b == b'-') && c.matches(':').count() <= 2
        })
}

fn has_pipe(line: &str) -> bool {
    !unescaped_pipes(line).is_empty()
}

fn alignment_of(cell: &str) -> Alignment {
    match (cell.starts_with(':'), cell.ends_with(':')) {
        (true, true) => Alignment::Center,
        (true, false) => Alignment::Left,
        (false, true) => Alignment::Right,
        (false, false) => Alignment::None,
    }
}

fn cell_offsets(line: &str, line_start: usize, columns: usize) -> Vec<usize> {
    let pipes = unescaped_pipes(line);
    let leading = line.trim_start().starts_with('|');
    let mut out = Vec::with_capacity(columns);
    for k in 0..columns {
        let boundary = if leading {
            pipes.get(k).map(|p| p + 1)
        } else if k == 0 {
            Some(line.len() - line.trim_start().len())
        } else {
            pipes.get(k - 1).map(|p| p + 1)
        };
        let next = pipes
            .iter()
            .copied()
            .find(|&p| boundary.is_some_and(|b| p >= b))
            .unwrap_or(line.len());
        let at = match boundary {
            Some(mut b) => {
                while b < next && line.as_bytes()[b] == b' ' {
                    b += 1;
                }
                if b >= next {
                    boundary.unwrap_or(line.len())
                } else {
                    b
                }
            }
            None => line.len(),
        };
        out.push(line_start + at);
    }
    out
}

impl Table {
    pub(crate) fn new(headers: Vec<String>, rows: Vec<Vec<String>>) -> Table {
        let n = headers.len();
        Table {
            headers,
            aligns: vec![Alignment::None; n],
            rows,
        }
    }

    pub(crate) fn columns(&self) -> usize {
        self.headers.len()
    }

    fn normalize(&mut self) {
        let n = self
            .rows
            .iter()
            .map(Vec::len)
            .chain([self.headers.len(), self.aligns.len()])
            .max()
            .unwrap_or(0)
            .max(1);
        self.headers.resize(n, String::new());
        self.aligns.resize(n, Alignment::None);
        for r in &mut self.rows {
            r.resize(n, String::new());
        }
    }

    /// Render with padded columns and a rewritten delimiter row.
    pub(crate) fn render(&self, nl: &str) -> Rendered {
        let n = self.columns();
        let width = |c: usize| -> usize {
            let mut w = 3;
            w = w.max(self.headers[c].chars().count());
            for r in &self.rows {
                w = w.max(r[c].chars().count());
            }
            w
        };
        let widths: Vec<usize> = (0..n).map(width).collect();
        let mut text = String::new();
        let mut starts: Vec<Vec<usize>> = Vec::new();
        let emit = |cells: &[String], text: &mut String, starts: &mut Vec<Vec<usize>>| {
            let mut row = Vec::with_capacity(n);
            for (c, cell) in cells.iter().enumerate() {
                text.push_str("| ");
                row.push(text.len());
                text.push_str(cell);
                for _ in cell.chars().count()..widths[c] {
                    text.push(' ');
                }
                text.push(' ');
            }
            text.push('|');
            starts.push(row);
        };
        emit(&self.headers, &mut text, &mut starts);
        text.push_str(nl);
        for (c, &w) in widths.iter().enumerate().take(n) {
            text.push_str(if c == 0 { "| " } else { " " });
            let cell = match self.aligns[c] {
                Alignment::None => "-".repeat(w),
                Alignment::Left => format!(":{}", "-".repeat(w - 1)),
                Alignment::Right => format!("{}:", "-".repeat(w - 1)),
                Alignment::Center => format!(":{}:", "-".repeat(w - 2)),
            };
            text.push_str(&cell);
            text.push_str(" |");
        }
        for row in &self.rows {
            text.push_str(nl);
            emit(row, &mut text, &mut starts);
        }
        Rendered {
            text,
            cell_starts: starts,
        }
    }
}

/// Find the table that contains `offset`.
pub(crate) fn locate(text: &str, offset: usize) -> Option<Located> {
    let lines = lines_of(text);
    let mut i = 0;
    while i + 1 < lines.len() {
        let head = lines[i];
        let head_text = &text[head.start..head.end];
        let delim = lines[i + 1];
        if !crate::typing::in_code_fence(text, &lines, i)
            && has_pipe(head_text)
            && is_delimiter_row(&text[delim.start..delim.end])
        {
            let mut last = i + 1;
            while last + 1 < lines.len() {
                let l = lines[last + 1];
                let t = &text[l.start..l.end];
                if t.trim().is_empty() || !has_pipe(t) {
                    break;
                }
                last += 1;
            }
            if offset >= head.start && offset <= lines[last].end {
                return Some(parse(text, &lines, i, last, offset));
            }
            i = last + 1;
        } else {
            i += 1;
        }
    }
    None
}

fn parse(text: &str, lines: &[Line], head: usize, last: usize, offset: usize) -> Located {
    let line_text = |i: usize| &text[lines[i].start..lines[i].end];
    let headers = split_cells(line_text(head));
    let aligns: Vec<Alignment> = split_cells(line_text(head + 1))
        .iter()
        .map(|c| alignment_of(c))
        .collect();
    let rows: Vec<Vec<String>> = (head + 2..=last)
        .map(|i| split_cells(line_text(i)))
        .collect();
    let mut table = Table {
        headers,
        aligns,
        rows,
    };
    table.normalize();
    let n = table.columns();
    let mut starts: Vec<Vec<usize>> = vec![cell_offsets(line_text(head), lines[head].start, n)];
    for (i, line) in lines.iter().enumerate().take(last + 1).skip(head + 2) {
        starts.push(cell_offsets(line_text(i), line.start, n));
    }
    let caret_line = line_index_at(lines, offset).clamp(head, last);
    let row = if caret_line <= head + 1 {
        0
    } else {
        caret_line - head - 1
    };
    let l = lines[caret_line];
    let local = offset.saturating_sub(l.start).min(l.end - l.start);
    let before = unescaped_pipes(&text[l.start..l.end])
        .into_iter()
        .filter(|&p| p < local)
        .count();
    let leading = text[l.start..l.end].trim_start().starts_with('|');
    let col = (if leading {
        before.saturating_sub(1)
    } else {
        before
    })
    .min(n - 1);
    Located {
        table,
        range: lines[head].start..lines[last].end,
        caret: (row, col),
        starts,
    }
}

fn empty_row(n: usize) -> Vec<String> {
    vec![String::new(); n]
}

fn numeric(cell: &str) -> Option<f64> {
    cell.trim().replace(',', "").parse::<f64>().ok()
}

/// Run a table command.
pub(crate) fn command(
    text: &str,
    sel: Selection,
    cmd: TableCommand,
    nl: &str,
) -> Result<Outcome, TransformError> {
    let loc = locate(text, sel.head).ok_or(TransformError::NotApplicable)?;
    let (r, c) = loc.caret;
    let mut t = loc.table.clone();
    let n = t.columns();

    // Moves that do not edit.
    let go = |row: usize, col: usize| -> Outcome {
        Outcome::unchanged(Selection::caret(loc.starts[row][col]))
    };
    let (new_r, new_c) = match cmd {
        TableCommand::NextCell => {
            if c + 1 < n {
                return Ok(go(r, c + 1));
            }
            if r < t.rows.len() {
                return Ok(go(r + 1, 0));
            }
            t.rows.push(empty_row(n));
            (r + 1, 0)
        }
        TableCommand::PreviousCell => {
            if c > 0 {
                return Ok(go(r, c - 1));
            }
            if r > 0 {
                return Ok(go(r - 1, n - 1));
            }
            return Ok(Outcome::unchanged(sel));
        }
        TableCommand::InsertRow { below } => {
            let at = if r == 0 {
                0
            } else if below {
                r
            } else {
                r - 1
            };
            t.rows.insert(at, empty_row(n));
            (at + 1, c)
        }
        TableCommand::DeleteRow => {
            if r == 0 {
                return Err(TransformError::NotApplicable);
            }
            t.rows.remove(r - 1);
            (r.min(t.rows.len()), c)
        }
        TableCommand::InsertColumn { right } => {
            let at = if right { c + 1 } else { c };
            t.headers.insert(at, String::new());
            t.aligns.insert(at, Alignment::None);
            for row in &mut t.rows {
                row.insert(at, String::new());
            }
            (r, at)
        }
        TableCommand::DeleteColumn => {
            if n == 1 {
                return Err(TransformError::NotApplicable);
            }
            t.headers.remove(c);
            t.aligns.remove(c);
            for row in &mut t.rows {
                row.remove(c);
            }
            (r, c.min(n - 2))
        }
        TableCommand::MoveRow(direction) => {
            if r == 0 {
                return Err(TransformError::NotApplicable);
            }
            let b = r - 1;
            match direction {
                Move::Forward if b + 1 < t.rows.len() => {
                    t.rows.swap(b, b + 1);
                    (r + 1, c)
                }
                Move::Backward if b > 0 => {
                    t.rows.swap(b - 1, b);
                    (r - 1, c)
                }
                _ => return Ok(Outcome::unchanged(sel)),
            }
        }
        TableCommand::MoveColumn(direction) => {
            let other = match direction {
                Move::Forward if c + 1 < n => c + 1,
                Move::Backward if c > 0 => c - 1,
                _ => return Ok(Outcome::unchanged(sel)),
            };
            t.headers.swap(c, other);
            t.aligns.swap(c, other);
            for row in &mut t.rows {
                row.swap(c, other);
            }
            (r, other)
        }
        TableCommand::Align(a) => {
            t.aligns[c] = a;
            (r, c)
        }
        TableCommand::SortByColumn { descending } => {
            let all_numbers = t
                .rows
                .iter()
                .filter(|row| !row[c].trim().is_empty())
                .all(|row| numeric(&row[c]).is_some());
            let cmp = |a: &Vec<String>, b: &Vec<String>| {
                if all_numbers {
                    let (x, y) = (numeric(&a[c]), numeric(&b[c]));
                    match (x, y) {
                        // A total order: "nan" reads as a number and compares with nothing else.
                        (Some(x), Some(y)) => x.total_cmp(&y),
                        _ => x.is_some().cmp(&y.is_some()),
                    }
                } else {
                    a[c].to_lowercase().cmp(&b[c].to_lowercase())
                }
            };
            if descending {
                t.rows.sort_by(|a, b| cmp(b, a));
            } else {
                t.rows.sort_by(cmp);
            }
            (r, c)
        }
        TableCommand::Format => (r, c),
    };
    let rendered = t.render(nl);
    let cols = t.columns();
    let caret = loc.range.start
        + rendered.cell_starts[new_r.min(rendered.cell_starts.len() - 1)][new_c.min(cols - 1)];
    let edits: Vec<Edit> = minimal_replace(text, loc.range.clone(), &rendered.text)
        .into_iter()
        .collect();
    Ok(Outcome {
        edits,
        selection: Selection::caret(caret),
    })
}

/// Enter inside a table: move down a row; on the last row append one (REQ-TBL-2).
pub(crate) fn enter(text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    let loc = locate(text, sel.head).ok_or(TransformError::NotApplicable)?;
    let (r, c) = loc.caret;
    if r + 1 < loc.starts.len() {
        return Ok(Outcome::unchanged(Selection::caret(loc.starts[r + 1][c])));
    }
    command(text, sel, TableCommand::InsertRow { below: true }, nl)
}

/// Shift-Enter on a typed header row that is not yet a table: scaffold the delimiter row and one
/// empty body row, and put the caret in the first body cell (REQ-TBL-2).
pub(crate) fn shift_enter(text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    if locate(text, sel.head).is_some() {
        return Err(TransformError::NotApplicable);
    }
    let lines = lines_of(text);
    let i = line_index_at(&lines, sel.head);
    let l = lines[i];
    let line = &text[l.start..l.end];
    if line.trim().is_empty() || !has_pipe(line) {
        return Err(TransformError::NotApplicable);
    }
    let headers = split_cells(line);
    if headers.is_empty() {
        return Err(TransformError::NotApplicable);
    }
    let n = headers.len();
    let table = Table::new(headers, vec![empty_row(n)]);
    let rendered = table.render(nl);
    let mut new_text = rendered.text.clone();
    let next_has_text = lines
        .get(i + 1)
        .is_some_and(|nx| !text[nx.start..nx.end].trim().is_empty());
    if next_has_text {
        new_text.push_str(nl);
    }
    let edits: Vec<Edit> = minimal_replace(text, l.start..l.end, &new_text)
        .into_iter()
        .collect();
    Ok(Outcome {
        edits,
        selection: Selection::caret(l.start + rendered.cell_starts[1][0]),
    })
}

/// Backspace in a body row whose cells are all empty removes the row; the caret goes to the row
/// above in the same column (REQ-TBL-3).
pub(crate) fn backspace(text: &str, sel: Selection) -> Result<Outcome, TransformError> {
    let loc = locate(text, sel.head).ok_or(TransformError::NotApplicable)?;
    let (r, c) = loc.caret;
    if r == 0 || !loc.table.rows[r - 1].iter().all(String::is_empty) {
        return Err(TransformError::NotApplicable);
    }
    let lines = lines_of(text);
    let idx = line_index_at(&lines, sel.head);
    let l = lines[idx];
    let range = if l.full_end > l.end {
        l.start..l.full_end
    } else {
        lines[idx - 1].end..l.end
    };
    Ok(Outcome {
        edits: vec![Edit::delete(range)],
        selection: Selection::caret(loc.starts[r - 1][c]),
    })
}

/// Typing `c` over the selection. If the character lands in a header row and makes it wider than
/// the delimiter row or a body row, those rows grow in place by the missing cells (REQ-TBL-3).
/// Otherwise nothing special happens and the caller inserts the character itself.
pub(crate) fn grow_on_char(text: &str, sel: Selection, c: char) -> Result<Outcome, TransformError> {
    let r = sel.range();
    let mut new_text = String::with_capacity(text.len() + 8);
    new_text.push_str(&text[..r.start]);
    new_text.push(c);
    new_text.push_str(&text[r.end..]);
    let caret_new = r.start + c.len_utf8();
    let loc = locate(&new_text, caret_new).ok_or(TransformError::NotApplicable)?;
    if loc.caret.0 != 0 {
        return Err(TransformError::NotApplicable);
    }
    let lines = lines_of(&new_text);
    let head = line_index_at(&lines, loc.range.start);
    let last = line_index_at(&lines, loc.range.end);
    if head != line_index_at(&lines, caret_new) {
        return Err(TransformError::NotApplicable);
    }
    let wanted = split_cells(&new_text[lines[head].start..lines[head].end]).len();
    let delta = c.len_utf8() as isize - (r.end - r.start) as isize;
    let mut edits = vec![Edit::replace(r.clone(), &c.to_string())];
    let mut grown = false;
    for (j, line) in lines.iter().enumerate().take(last + 1).skip(head + 1) {
        let row = &new_text[line.start..line.end];
        let have = split_cells(row).len();
        if have >= wanted {
            continue;
        }
        let trimmed = row.trim_end();
        let ends_with_pipe = trimmed.ends_with('|') && !trimmed.ends_with("\\|");
        let mut suffix = String::new();
        if !ends_with_pipe {
            suffix.push_str(" |");
        }
        let unit = if j == head + 1 { " --- |" } else { " |" };
        for _ in have..wanted {
            suffix.push_str(unit);
        }
        let at_new = line.start + trimmed.len();
        edits.push(Edit::insert((at_new as isize - delta) as usize, &suffix));
        grown = true;
    }
    if !grown {
        return Err(TransformError::NotApplicable);
    }
    Ok(Outcome {
        edits,
        selection: Selection::caret(caret_new),
    })
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace("&lt;br&gt;", "<br>")
}

fn plain_cell(s: &str) -> String {
    s.replace("\\|", "|")
}

/// The table at `offset` in another format.
pub(crate) fn copy(text: &str, offset: usize, format: TableCopyFormat) -> Option<String> {
    let loc = locate(text, offset)?;
    let t = &loc.table;
    Some(match format {
        TableCopyFormat::Tsv => {
            let mut lines = vec![
                t.headers
                    .iter()
                    .map(|c| plain_cell(c))
                    .collect::<Vec<_>>()
                    .join("\t"),
            ];
            for r in &t.rows {
                lines.push(
                    r.iter()
                        .map(|c| plain_cell(c))
                        .collect::<Vec<_>>()
                        .join("\t"),
                );
            }
            lines.join("\n")
        }
        TableCopyFormat::Markdown => t.render("\n").text,
        TableCopyFormat::Html => {
            let mut out = String::from("<table>\n<thead>\n<tr>");
            for h in &t.headers {
                out.push_str(&format!("<th>{}</th>", html_escape(&plain_cell(h))));
            }
            out.push_str("</tr>\n</thead>\n<tbody>\n");
            for r in &t.rows {
                out.push_str("<tr>");
                for c in r {
                    out.push_str(&format!("<td>{}</td>", html_escape(&plain_cell(c))));
                }
                out.push_str("</tr>\n");
            }
            out.push_str("</tbody>\n</table>");
            out
        }
    })
}

/// Turn delimited text into a table (tabs win over commas).
pub(crate) fn convert(text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    let range = if sel.is_collapsed() {
        let lines = lines_of(text);
        let l = lines[line_index_at(&lines, sel.head)];
        l.start..l.end
    } else {
        sel.range()
    };
    let block = &text[range.clone()];
    let delimiter = if block.contains('\t') {
        '\t'
    } else if block.contains(',') {
        ','
    } else {
        return Err(TransformError::NotApplicable);
    };
    let mut grid: Vec<Vec<String>> = block
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            l.split(delimiter)
                .map(|c| c.trim().replace('|', "\\|"))
                .collect()
        })
        .collect();
    if grid.is_empty() {
        return Err(TransformError::NotApplicable);
    }
    let headers = grid.remove(0);
    let mut table = Table::new(headers, grid);
    table.normalize();
    let mut new = table.render(nl).text;
    if block.ends_with('\n') {
        new.push_str(nl);
    }
    let len = new.len();
    Ok(Outcome {
        edits: vec![Edit::replace(range.clone(), &new)],
        selection: Selection {
            anchor: range.start,
            head: range.start + len,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::apply_edits;

    const T: &str = "| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";

    #[test]
    fn cells_split_at_unescaped_pipes() {
        assert_eq!(split_cells("| a | b\\|c |"), ["a", "b\\|c"]);
        assert_eq!(split_cells("a | b"), ["a", "b"]);
        assert_eq!(split_cells("| only |"), ["only"]);
        assert_eq!(split_cells("|  |  |"), ["", ""]);
    }

    #[test]
    fn a_table_is_located_and_its_caret_cell_found() {
        let loc = locate(T, 22).expect("a table");
        assert_eq!(loc.table.headers, ["A", "B"]);
        assert_eq!(loc.table.rows.len(), 2);
        assert_eq!(loc.caret, (1, 0));
        assert!(locate("plain text", 2).is_none());
    }

    #[test]
    fn rendering_is_idempotent() {
        let loc = locate("|A|B|\n|-|-|\n|1|22|\n|333|4|\n", 1).expect("table");
        let once = loc.table.render("\n").text;
        let again = locate(&once, 1).expect("table").table.render("\n").text;
        assert_eq!(once, again);
        let widths: Vec<usize> = once.lines().map(str::len).collect();
        assert!(widths.iter().all(|w| *w == widths[0]));
    }

    #[test]
    fn delete_row_and_next_cell() {
        let o = command(T, Selection::caret(22), TableCommand::DeleteRow, "\n").expect("ok");
        let out = apply_edits(T, &o.edits);
        assert!(!out.contains("| 1 "), "{out:?}");
        let o = command(T, Selection::caret(22), TableCommand::NextCell, "\n").expect("ok");
        assert!(o.edits.is_empty());
    }
}
