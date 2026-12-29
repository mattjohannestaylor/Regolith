//! Shared byte-preserving source scanning helpers for every Mermaid diagram kind.
//!
//! Every function works on byte ranges over `&str`, checks bounds and char boundaries before
//! slicing, and never panics on hostile or truncated input.

use crate::error::EditorError;

/// A physical source line with byte offsets. `end` excludes the line terminator; `full_end`
/// includes it (and equals the byte after the source when the final line has no terminator).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line<'a> {
    /// 1-based line number.
    pub index: usize,
    pub start: usize,
    pub end: usize,
    pub full_end: usize,
    pub text: &'a str,
}

impl Line<'_> {
    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }

    pub fn indent(&self) -> &str {
        let len = self
            .text
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        &self.text[..len]
    }

    pub fn content_start(&self) -> usize {
        self.start + self.indent().len()
    }
}

/// Whole-line comment syntax for a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentStyle {
    /// `%%` whole-line and trailing comments (Flowchart, Class, State, Sequence, ER, Pie, Mindmap,
    /// Journey, Timeline, Gantt, Requirement, GitGraph, C4, Sankey, Quadrant, Block, Packet,
    /// Kanban, Architecture, Radar, Treemap, XYChart).
    PercentPercent,
    /// `//` comments (ZenUML).
    SlashSlash,
}

impl CommentStyle {
    fn leading(self, text: &str) -> bool {
        let trimmed = text.trim_start();
        match self {
            CommentStyle::PercentPercent => trimmed.starts_with("%%"),
            CommentStyle::SlashSlash => trimmed.starts_with("//"),
        }
    }

    fn trailing_marker(self) -> Option<&'static str> {
        match self {
            CommentStyle::PercentPercent => Some("%%"),
            CommentStyle::SlashSlash => Some("//"),
        }
    }
}

/// Split source into physical lines, preserving byte ranges and CRLF/LF terminators.
pub(crate) fn lines_with_spans(source: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut index = 1usize;
    for (pos, ch) in source.char_indices() {
        if ch == '\n' {
            let mut end = pos;
            if end > start && source.as_bytes()[end - 1] == b'\r' {
                end -= 1;
            }
            out.push(Line {
                index,
                start,
                end,
                full_end: pos + 1,
                text: &source[start..end],
            });
            start = pos + 1;
            index += 1;
        }
    }
    out.push(Line {
        index,
        start,
        end: source.len(),
        full_end: source.len(),
        text: &source[start..],
    });
    out
}

/// The newline sequence the source already uses (CRLF if any CRLF appears, else LF).
pub(crate) fn line_ending(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// Lines outside frontmatter (`--- ... ---`), whole-line comments, directives and blank lines.
/// The diagram header is the first returned line when present.
pub(crate) fn code_lines<'a>(source: &'a str, style: CommentStyle) -> Vec<Line<'a>> {
    let mut out = Vec::new();
    let mut in_frontmatter = false;
    for line in lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed == "---" {
            in_frontmatter = !in_frontmatter;
            continue;
        }
        if in_frontmatter || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("%%{") || style.leading(line.text) {
            continue;
        }
        out.push(line);
    }
    out
}

/// Remove a trailing comment marked by the style's marker, ignoring markers inside quotes.
pub(crate) fn strip_trailing_comment<'a>(text: &'a str, style: CommentStyle) -> &'a str {
    let Some(marker) = style.trailing_marker() else {
        return text;
    };
    let bytes = text.as_bytes();
    let marker = marker.as_bytes();
    let mut quote: Option<u8> = None;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            index += 1;
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if bytes[index..].starts_with(marker) {
            return &text[..index];
        }
        index += 1;
    }
    text
}

/// The width of leading whitespace in the renderer's indentation units (space = 1, tab = 2).
pub(crate) fn indent_width(text: &str) -> usize {
    text.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .map(|ch| if ch == '\t' { 2 } else { 1 })
        .sum()
}

/// The indent unit to add for one tree level: a tab if the source indents with tabs, else two
/// spaces. Returns the literal characters appended to a parent's indent.
pub(crate) fn detect_indent_unit(lines: &[Line<'_>]) -> &'static str {
    let mut base: Option<usize> = None;
    for line in lines {
        let trimmed = line.trimmed();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        let width = indent_width(line.text);
        match base {
            None => base = Some(width),
            Some(base_width) => {
                if width > base_width {
                    return if line.indent().contains('\t') {
                        "\t"
                    } else {
                        "  "
                    };
                }
            }
        }
    }
    "  "
}

/// Build an insertion at a line boundary with the source's own line ending. `pos` is a byte offset
/// at the start of a line (or EOF). When the source ends without a terminator, the appended text
/// keeps that final-line convention.
pub(crate) fn insert_lines_edit(source: &str, pos: usize, lines: &[String]) -> crate::SourceEdit {
    let pos = pos.min(source.len());
    let newline = line_ending(source);
    let at_line_start = pos == 0 || source.as_bytes().get(pos - 1) == Some(&b'\n');
    let ends_with_newline = source.ends_with('\n');
    let mut replacement = String::new();
    if !at_line_start {
        replacement.push_str(newline);
    }
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            replacement.push_str(newline);
        }
        replacement.push_str(line);
    }
    if pos < source.len() || ends_with_newline || at_line_start {
        // Inserting at a line start mid-file or after a terminated line: every new line is
        // terminated so the following existing line stays on its own line.
        if pos < source.len() || ends_with_newline {
            replacement.push_str(newline);
        }
    }
    crate::SourceEdit {
        range: pos..pos,
        replacement,
    }
}

/// Insert new lines immediately after `line` (after its terminator when it has one).
pub(crate) fn insert_after_line(
    source: &str,
    line: &Line<'_>,
    new_lines: &[String],
) -> crate::SourceEdit {
    let has_terminator = line.full_end > line.end;
    let mut edit = insert_lines_edit(source, line.full_end, new_lines);
    if !has_terminator && line.full_end == source.len() {
        // The old final line had no newline: put the separator before the new lines, leaving the
        // source's final-line no-newline convention unchanged.
        let newline = line_ending(source);
        if !new_lines.is_empty() {
            edit.replacement = format!("{newline}{}", new_lines.join(newline));
        }
    }
    edit
}

/// Insert new lines immediately before `line`.
pub(crate) fn insert_before_line(
    source: &str,
    line: &Line<'_>,
    new_lines: &[String],
) -> crate::SourceEdit {
    insert_lines_edit(source, line.start, new_lines)
}

/// Split a string on a delimiter outside single/double quotes and nesting delimiters.
pub(crate) fn split_outside_quotes(text: &str, delimiter: char) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let bytes = text.as_bytes();
    let delimiter = delimiter as u8;
    let mut quote: Option<u8> = None;
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'[' | b'(' | b'{' => depth += 1,
            b']' | b')' | b'}' => depth -= 1,
            _ if byte == delimiter && depth == 0 => {
                parts.push((start, index));
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    parts.push((start, bytes.len()));
    parts
}

/// Validate a single-line text value, rejecting empty/control/newline content.
pub(crate) fn require_one_line(value: &str, what: &str) -> Result<(), EditorError> {
    if value.is_empty() || value.trim().is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if value
        .chars()
        .any(|ch| ch == '\n' || ch == '\r' || ch.is_control())
    {
        return Err(EditorError::invalid(format!(
            "{what} must be a single line of text without control characters"
        )));
    }
    Ok(())
}

/// Validate a one-line value that may be empty (used for optional fields).
pub(crate) fn require_single_line_if_present(value: &str, what: &str) -> Result<(), EditorError> {
    if value
        .chars()
        .any(|ch| ch == '\n' || ch == '\r' || ch.is_control())
    {
        return Err(EditorError::invalid(format!(
            "{what} must be a single line of text without control characters"
        )));
    }
    Ok(())
}

/// Emit a double-quoted Mermaid string, refusing embedded double quotes and newlines. Renderer
/// `strip_quotes` has no escape decoding, so an embedded quote would change parse structure.
pub(crate) fn double_quoted(value: &str, what: &str) -> Result<String, EditorError> {
    require_one_line(value, what)?;
    if value.contains('"') {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain a double quote; the Mermaid renderer does not decode escaped quotes"
        )));
    }
    Ok(format!("\"{value}\""))
}

/// Quote with the smallest safe delimiter the renderer dequotes: keep plain text unless it needs
/// quoting, use `"` normally and `'` only when the text contains `"` and no `'`.
pub(crate) fn quote_or_plain(
    value: &str,
    what: &str,
    needs_quotes: bool,
) -> Result<String, EditorError> {
    require_one_line(value, what)?;
    if !needs_quotes {
        return Ok(value.to_string());
    }
    if value.contains('"') {
        if value.contains('\'') {
            return Err(EditorError::invalid(format!(
                "{what} contains both quote characters and cannot be quoted safely for the Mermaid renderer"
            )));
        }
        return Ok(format!("'{value}'"));
    }
    Ok(format!("\"{value}\""))
}

/// Remove one layer of matching quotes, mirroring the renderer's `strip_quotes`.
pub(crate) fn unquote(text: &str) -> &str {
    let trimmed = text.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

/// Parse a finite `f32` and reject NaN/infinity.
pub(crate) fn parse_finite(value: &str, what: &str) -> Result<f32, EditorError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must be a number")));
    }
    let parsed = trimmed
        .parse::<f32>()
        .map_err(|_| EditorError::invalid(format!("{what} '{value}' is not a number")))?;
    if !parsed.is_finite() {
        return Err(EditorError::invalid(format!(
            "{what} must be finite (not NaN or infinity)"
        )));
    }
    Ok(parsed)
}

/// Format a finite float compactly without scientific notation for common values.
pub(crate) fn format_number(value: f32) -> String {
    if value.is_finite() && (value - value.round()).abs() < 1e-6 {
        (value.round() as i64).to_string()
    } else {
        value.to_string()
    }
}
