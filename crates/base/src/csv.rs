//! Deterministic CSV and TSV serialization for views and clipboard copy.
//!
//! CSV follows RFC 4180: UTF-8 without BOM by default, CRLF line endings, a header row of display
//! names, fields quoted when they contain a comma, quote, CR or LF, and embedded quotes doubled.
//! Spreadsheet formula injection is **not** neutralized by default (data fidelity); set
//! [`CsvOptions::neutralize_formulas`] to prefix a leading `=`, `+`, `-`, `@`, tab or CR with an
//! apostrophe. Clipboard TSV uses the same quoting rules with a tab delimiter.

use crate::plan::{BaseResult, Cell, ResultRow};
use crate::view::TableView;

/// CSV line ending choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    /// RFC 4180 CRLF.
    Crlf,
    /// LF.
    Lf,
}

impl LineEnding {
    fn as_str(self) -> &'static str {
        match self {
            LineEnding::Crlf => "\r\n",
            LineEnding::Lf => "\n",
        }
    }
}

/// CSV export options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvOptions {
    /// Include the header row (display names) first.
    pub include_header: bool,
    /// Prefix cells beginning with spreadsheet formula markers with `'` (default off).
    pub neutralize_formulas: bool,
    /// Line ending (CRLF default).
    pub line_ending: LineEnding,
    /// Prepend a group-label column for grouped views (default off).
    pub include_groups: bool,
    /// Emit a UTF-8 BOM first (default off).
    pub bom: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        CsvOptions {
            include_header: true,
            neutralize_formulas: false,
            line_ending: LineEnding::Crlf,
            include_groups: false,
            bom: false,
        }
    }
}

/// Neutralize a spreadsheet formula marker when the option asks for it.
pub fn neutralize_formula(field: &str) -> String {
    if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{field}")
    } else {
        field.to_string()
    }
}

/// Quote one CSV field according to RFC 4180.
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\r', '\n']) {
        let mut out = String::with_capacity(field.len() + 2);
        out.push('"');
        for c in field.chars() {
            if c == '"' {
                out.push('"');
                out.push('"');
            } else {
                out.push(c);
            }
        }
        out.push('"');
        out
    } else {
        field.to_string()
    }
}

/// Quote one TSV field: tabs, quotes, CR and LF force quoting with doubled quotes.
pub fn tsv_escape(field: &str) -> String {
    if field.contains(['\t', '"', '\r', '\n']) {
        let mut out = String::with_capacity(field.len() + 2);
        out.push('"');
        for c in field.chars() {
            if c == '"' {
                out.push('"');
                out.push('"');
            } else {
                out.push(c);
            }
        }
        out.push('"');
        out
    } else {
        field.to_string()
    }
}

fn join_row(fields: &[String], delimiter: char, escape: fn(&str) -> String) -> String {
    let mut out = String::new();
    for (i, field) in fields.iter().enumerate() {
        if i > 0 {
            out.push(delimiter);
        }
        out.push_str(&escape(field));
    }
    out
}

/// Serialize headers and rows as CSV with the given options.
pub fn to_csv(headers: Option<&[String]>, rows: &[Vec<String>], options: &CsvOptions) -> String {
    let ending = options.line_ending.as_str();
    let mut out = String::new();
    if options.bom {
        out.push('\u{feff}');
    }
    let prepare = |fields: &[String]| -> Vec<String> {
        fields
            .iter()
            .map(|f| {
                if options.neutralize_formulas {
                    neutralize_formula(f)
                } else {
                    f.clone()
                }
            })
            .collect()
    };
    if options.include_header
        && let Some(headers) = headers
    {
        let prepared = prepare(headers);
        out.push_str(&join_row(&prepared, ',', csv_escape));
        out.push_str(ending);
    }
    for row in rows {
        let prepared = prepare(row);
        out.push_str(&join_row(&prepared, ',', csv_escape));
        out.push_str(ending);
    }
    out
}

/// Serialize headers and rows as clipboard TSV (LF line endings, no BOM).
pub fn to_tsv(headers: Option<&[String]>, rows: &[Vec<String>], neutralize: bool) -> String {
    let mut out = String::new();
    let prepare = |fields: &[String]| -> Vec<String> {
        fields
            .iter()
            .map(|f| {
                if neutralize {
                    neutralize_formula(f)
                } else {
                    f.clone()
                }
            })
            .collect()
    };
    if let Some(headers) = headers {
        let prepared = prepare(headers);
        out.push_str(&join_row(&prepared, '\t', tsv_escape));
        out.push('\n');
    }
    for row in rows {
        let prepared = prepare(row);
        out.push_str(&join_row(&prepared, '\t', tsv_escape));
        out.push('\n');
    }
    out
}

fn row_texts(result: &BaseResult) -> Vec<Vec<String>> {
    result
        .rows
        .iter()
        .map(|row: &ResultRow| row.cells.iter().map(Cell::display).collect())
        .collect()
}

fn headers_of(result: &BaseResult, include_groups: bool) -> Vec<String> {
    let mut headers: Vec<String> = result.columns.iter().map(|c| c.title.clone()).collect();
    if include_groups && result.grouped {
        headers.insert(0, "Group".to_string());
    }
    headers
}

fn group_label_by_row(result: &BaseResult) -> Vec<String> {
    let mut labels = vec![String::new(); result.rows.len()];
    for g in &result.groups {
        for &ri in &g.rows {
            if let Some(slot) = labels.get_mut(ri) {
                *slot = g.label.clone();
            }
        }
    }
    labels
}

/// Export the visible rows of a result as CSV (header row of display names, rows in view order).
pub fn result_csv(result: &BaseResult, options: &CsvOptions) -> String {
    let headers = headers_of(result, options.include_groups);
    let mut rows = row_texts(result);
    if options.include_groups && result.grouped {
        let labels = group_label_by_row(result);
        for (i, row) in rows.iter_mut().enumerate() {
            row.insert(0, labels.get(i).cloned().unwrap_or_default());
        }
    }
    to_csv(Some(&headers), &rows, options)
}

/// Copy the visible rows of a result as clipboard TSV (header row included).
pub fn result_tsv(result: &BaseResult, neutralize_formulas: bool) -> String {
    let headers = headers_of(result, false);
    let rows = row_texts(result);
    to_tsv(Some(&headers), &rows, neutralize_formulas)
}

/// Export a table view model as CSV (equivalent text to [`result_csv`], useful for tests).
pub fn table_csv(table: &TableView, options: &CsvOptions) -> String {
    let headers: Vec<String> = table.columns.iter().map(|c| c.title.clone()).collect();
    let rows: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(|row| row.cells.iter().map(|c| c.text.clone()).collect())
        .collect();
    to_csv(Some(&headers), &rows, options)
}
