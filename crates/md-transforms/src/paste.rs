//! Smart paste (REQ-XLS-1, REQ-XLS-2): spreadsheet text and HTML tables become markdown tables, a
//! URL over a selection becomes a link.

use regolith_markdown_syntax::Alignment;

use crate::contract::{ClipboardPayload, PasteOptions, PasteOutcome};
use crate::table::Table;

/// Parse tab-separated text with quoted cells (a quoted cell may hold tabs and line breaks, and a
/// doubled quote is one quote).
fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut i = 0;
    let mut at_cell_start = true;
    while i < chars.len() {
        let c = chars[i];
        if at_cell_start && c == '"' {
            i += 1;
            loop {
                match chars.get(i) {
                    None => break,
                    Some('"') if chars.get(i + 1) == Some(&'"') => {
                        cell.push('"');
                        i += 2;
                    }
                    Some('"') => {
                        i += 1;
                        break;
                    }
                    Some(&other) => {
                        cell.push(other);
                        i += 1;
                    }
                }
            }
            at_cell_start = false;
            continue;
        }
        match c {
            '\t' => {
                row.push(std::mem::take(&mut cell));
                at_cell_start = true;
            }
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                at_cell_start = true;
            }
            other => {
                cell.push(other);
                at_cell_start = false;
            }
        }
        i += 1;
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Rows of the first `<table>` in an HTML fragment. Tags inside cells are dropped, `<br>` is kept.
fn parse_html_table(html: &str) -> Option<Vec<Vec<String>>> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<table")?;
    let end = lower[start..]
        .find("</table")
        .map_or(html.len(), |e| start + e);
    let body = &html[start..end];
    let low = &lower[start..end];
    let mut rows = Vec::new();
    let mut pos = 0;
    while let Some(r) = low[pos..].find("<tr") {
        let row_start = pos + r;
        let row_end = low[row_start + 3..]
            .find("<tr")
            .map_or(low.len(), |e| row_start + 3 + e);
        let row_low = &low[row_start..row_end];
        let row_html = &body[row_start..row_end];
        let mut cells = Vec::new();
        let mut cp = 0;
        loop {
            let th = row_low[cp..].find("<th");
            let td = row_low[cp..].find("<td");
            let next = match (th, td) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => break,
            };
            let open = cp + next;
            let Some(gt) = row_low[open..].find('>') else {
                break;
            };
            let content_start = open + gt + 1;
            let content_end = row_low[content_start..]
                .find("</t")
                .map_or(row_low.len(), |e| content_start + e);
            cells.push(clean_html_cell(&row_html[content_start..content_end]));
            cp = content_end;
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        pos = row_end;
    }
    if rows.is_empty() { None } else { Some(rows) }
}

fn clean_html_cell(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let Some(gt) = rest[lt..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[lt + 1..lt + gt].trim().to_ascii_lowercase();
        if tag == "br" || tag == "br/" || tag == "br /" {
            out.push_str("<br>");
        }
        rest = &rest[lt + gt + 1..];
    }
    out.push_str(rest);
    decode_entities(out.trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize(cell: &str) -> String {
    let cell = cell.replace("\r\n", "\n").replace('\r', "\n");
    let cell = cell.trim_matches('\n').replace('\n', "<br>");
    let mut out = String::new();
    let mut prev_backslash = false;
    for c in cell.chars() {
        if c == '|' && !prev_backslash {
            out.push('\\');
        }
        out.push(c);
        prev_backslash = c == '\\';
    }
    out.trim().to_string()
}

fn is_number(cell: &str) -> bool {
    let t = cell.trim().replace(',', "");
    !t.is_empty() && t.parse::<f64>().is_ok()
}

fn to_markdown(rows: Vec<Vec<String>>, options: &PasteOptions) -> Option<(String, usize)> {
    let cols = rows.iter().map(Vec::len).max()?;
    if cols == 0 {
        return None;
    }
    let mut grid: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| {
            let mut r: Vec<String> = r.iter().map(|c| sanitize(c)).collect();
            r.resize(cols, String::new());
            r
        })
        .collect();
    let headers = if options.first_row_is_header {
        grid.remove(0)
    } else {
        vec![String::new(); cols]
    };
    let cells = (grid.len() + 1) * cols;
    let mut table = Table::new(headers, grid);
    if options.right_align_numbers {
        for c in 0..cols {
            let column: Vec<&String> = table
                .rows
                .iter()
                .map(|r| &r[c])
                .filter(|v| !v.trim().is_empty())
                .collect();
            if !column.is_empty() && column.iter().all(|v| is_number(v)) {
                table.aligns[c] = Alignment::Right;
            }
        }
    }
    Some((table.render("\n").text, cells))
}

fn looks_like_url(s: &str) -> bool {
    let t = s.trim();
    (t.starts_with("http://") || t.starts_with("https://"))
        && !t.contains(char::is_whitespace)
        && t.len() > 8
}

/// Decide how to paste (REQ-XLS-1).
pub(crate) fn convert(
    payload: &ClipboardPayload,
    selected: &str,
    options: &PasteOptions,
) -> PasteOutcome {
    if let Some(plain) = &payload.plain {
        if looks_like_url(plain) && !selected.trim().is_empty() {
            return PasteOutcome::Converted(format!("[{}]({})", selected, plain.trim()));
        }
        if plain.contains('\t') {
            let rows = parse_tsv(plain);
            let cols = rows.first().map_or(0, Vec::len);
            if rows.len() >= 2 && cols >= 2 && rows.iter().all(|r| r.len() == cols) {
                return finish(rows, options);
            }
        }
    }
    if let Some(html) = &payload.html {
        if let Some(rows) = parse_html_table(html) {
            let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
            if cols >= 1 && !(rows.len() == 1 && cols == 1) {
                return finish(rows, options);
            }
        }
    }
    PasteOutcome::Plain
}

fn finish(rows: Vec<Vec<String>>, options: &PasteOptions) -> PasteOutcome {
    match to_markdown(rows, options) {
        Some((_, cells)) if cells > options.confirm_above_cells => {
            PasteOutcome::NeedsConfirmation { cells }
        }
        Some((md, _)) => PasteOutcome::Converted(md),
        None => PasteOutcome::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_handles_quotes_and_trailing_cells() {
        let rows = parse_tsv("\"a\nb\"\tx\n1\t2\n");
        assert_eq!(rows, vec![vec!["a\nb", "x"], vec!["1", "2"]]);
        assert_eq!(
            parse_tsv("a\tb\t\n1\t2\t"),
            vec![vec!["a", "b", ""], vec!["1", "2", ""]]
        );
        assert_eq!(
            parse_tsv("\"say \"\"hi\"\"\"\tx"),
            vec![vec!["say \"hi\"", "x"]]
        );
    }

    #[test]
    fn html_tables_are_read() {
        let rows = parse_html_table(
            "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2&amp;3</td></tr></table>",
        )
        .expect("rows");
        assert_eq!(rows, vec![vec!["A", "B"], vec!["1", "2&3"]]);
    }

    #[test]
    fn cells_are_made_safe_for_a_table() {
        assert_eq!(sanitize("a|b"), "a\\|b");
        assert_eq!(sanitize("a\\|b"), "a\\|b");
        assert_eq!(sanitize("x\ny"), "x<br>y");
    }
}
