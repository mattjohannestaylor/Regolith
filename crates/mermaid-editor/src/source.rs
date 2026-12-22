//! Byte-offset source scanning for Mermaid statements.
//!
//! This module never parses a diagram semantically — that is the renderer's job. It only locates
//! the smallest text fragment an edit must change, so everything outside that fragment is kept
//! byte for byte. Every index is a UTF-8 byte offset and every slice is guarded, so hostile input
//! can never make it panic.

use std::ops::Range;

use mermaid_rs_renderer::NodeShape;

#[derive(Debug, Clone, Copy)]
pub(crate) struct LineSpan<'a> {
    pub start: usize,
    pub end: usize, // excludes the line terminator
    pub text: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Segment {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct NodeToken {
    /// The whole token, from the id through its shape delimiters.
    pub whole: Range<usize>,
    pub has_shape: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct EdgeToken {
    pub from: String,
    pub to: String,
    /// The arrow operator, and for `-- label -->` the label between the dashes as well.
    pub arrow: Range<usize>,
    /// The whole label fragment, including the pipes where present.
    pub label_full: Option<Range<usize>>,
    pub mid_label: bool,
    pub segment: Segment,
}

const ARROWS: &[&str] = &[
    "<-->", "-.->", "==>", "---", "-->", "===", "--o", "--x", "<--", "-.-", "==", "~~~", "--",
];

const RESERVED: &[&str] = &[
    "end",
    "subgraph",
    "direction",
    "title",
    "classDef",
    "style",
    "linkStyle",
    "click",
    "section",
    "participant",
    "actor",
    "boundary",
    "control",
    "entity",
    "database",
    "note",
    "graph",
    "flowchart",
    "x-axis",
    "y-axis",
];

pub(crate) fn lines(source: &str) -> Vec<LineSpan<'_>> {
    let mut result = Vec::new();
    let mut start = 0usize;
    for (index, ch) in source.char_indices() {
        if ch == '\n' {
            let mut end = index;
            if end > start && source.as_bytes()[end - 1] == b'\r' {
                end -= 1;
            }
            result.push(LineSpan {
                start,
                end,
                text: &source[start..end],
            });
            start = index + 1;
        }
    }
    result.push(LineSpan {
        start,
        end: source.len(),
        text: &source[start..],
    });
    result
}

/// Non-comment statements, each trimmed to its text (no surrounding whitespace or `;`).
/// Frontmatter, directives and the diagram header are not statements.
pub(crate) fn segments(source: &str) -> Vec<Segment> {
    let mut result = Vec::new();
    let mut in_frontmatter = false;
    let mut header_seen = false;
    for line in lines(source) {
        let trimmed = line.text.trim();
        if trimmed == "---" {
            in_frontmatter = !in_frontmatter;
            continue;
        }
        if in_frontmatter || trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        if !header_seen {
            header_seen = true;
            continue;
        }
        let bytes = line.text.as_bytes();
        let mut part_start = 0usize;
        let mut depth = 0i32;
        let mut quote: Option<u8> = None;
        for (index, &ch) in bytes.iter().enumerate() {
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                }
                continue;
            }
            match ch {
                b'"' | b'\'' => quote = Some(ch),
                b'[' | b'(' | b'{' => depth += 1,
                b']' | b')' | b'}' => depth -= 1,
                b';' if depth == 0 => {
                    push_segment(source, line.start, part_start, index, &mut result);
                    part_start = index + 1;
                }
                _ => {}
            }
        }
        push_segment(source, line.start, part_start, bytes.len(), &mut result);
    }
    result
}

fn push_segment(
    source: &str,
    line_start: usize,
    from: usize,
    to: usize,
    result: &mut Vec<Segment>,
) {
    let raw = match source.get(line_start + from..line_start + to) {
        Some(text) => text,
        None => return,
    };
    let mut start = 0usize;
    let mut end = raw.len();
    while start < end && raw.as_bytes()[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && raw.as_bytes()[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if start < end && raw.is_char_boundary(start) && raw.is_char_boundary(end) {
        result.push(Segment {
            start: line_start + from + start,
            end: line_start + from + end,
        });
    }
}

pub(crate) fn line_of(source: &str, at: usize) -> Option<LineSpan<'_>> {
    lines(source)
        .into_iter()
        .find(|line| at >= line.start && at <= line.end)
}

/// Range covering a whole line including its terminator, when the segment is the whole statement.
pub(crate) fn removal_range(source: &str, segment: Segment) -> Range<usize> {
    let Some(line) = line_of(source, segment.start) else {
        return segment.start..segment.end;
    };
    let text = source.get(segment.start..segment.end).unwrap_or("");
    if line.text.trim() == text {
        let bytes = source.as_bytes();
        let mut end = line.end;
        if end < bytes.len() && bytes[end] == b'\r' {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'\n' {
            end += 1;
        }
        line.start..end
    } else {
        // A `;`-separated statement: take the following separator, if any.
        let bytes = source.as_bytes();
        let mut end = segment.end;
        while end < bytes.len() && bytes[end].is_ascii_whitespace() && bytes[end] != b'\n' {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b';' {
            end += 1;
        }
        segment.start..end
    }
}

/// The bytes of a statement that are outside labels and quotes, with their positions.
fn top_level_bytes(source: &str, segment: Segment) -> Vec<(usize, u8)> {
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut out = Vec::new();
    for at in segment.start..segment.end {
        let ch = source.as_bytes()[at];
        match (quote, ch) {
            (Some(q), _) if ch == q => quote = None,
            (Some(_), _) => {}
            (None, b'"') => quote = Some(ch),
            (None, b'[' | b'(' | b'{') => depth += 1,
            (None, b']' | b')' | b'}') => depth -= 1,
            _ if depth <= 0 => out.push((at, ch)),
            _ => {}
        }
    }
    out
}

/// Whether `at` is in the statement and outside every label.
pub(crate) fn at_top_level(source: &str, segment: Segment, at: usize) -> bool {
    top_level_bytes(source, segment)
        .iter()
        .any(|&(i, _)| i == at)
}

/// Whether the statement has `byte` outside every label.
pub(crate) fn top_level_byte(source: &str, segment: Segment, byte: u8) -> bool {
    top_level_bytes(source, segment)
        .iter()
        .any(|&(_, b)| b == byte)
}

/// The end of a node with its class (`B:::warning`), when it has one right after `end`.
pub(crate) fn class_end(source: &str, end: usize) -> usize {
    let Some(class) = source.get(end..).and_then(|rest| rest.strip_prefix(":::")) else {
        return end;
    };
    let name = class
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(class.len());
    end + 3 + name
}

pub(crate) fn node_tokens(source: &str, id: &str) -> Vec<NodeToken> {
    let mut result = Vec::new();
    if id.is_empty() {
        return result;
    }
    for (position, _) in source.match_indices(id) {
        let bytes = source.as_bytes();
        let end = position + id.len();
        if position > 0 && is_word_byte(bytes[position - 1]) {
            continue;
        }
        if end < bytes.len() && is_word_byte(bytes[end]) {
            continue;
        }
        let mut cursor = end;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() && bytes[cursor] != b'\n'
        {
            cursor += 1;
        }
        let (_shape, label, whole_end) = if cursor < bytes.len() {
            match bytes[cursor] {
                b'[' => bracket_token(source, cursor),
                b'(' => paren_token(source, cursor),
                b'{' => brace_token(source, cursor),
                b'>' => asymmetric_token(source, cursor),
                _ => (NodeShape::Rectangle, position..end, end),
            }
        } else {
            (NodeShape::Rectangle, position..end, end)
        };
        if source.get(label.clone()).is_none()
            || source.get(position..whole_end).is_none()
            || source.get(whole_end..).is_none()
        {
            continue;
        }
        result.push(NodeToken {
            whole: position..whole_end,
            has_shape: whole_end > end,
        });
    }
    result
}

fn bracket_token(source: &str, open: usize) -> (NodeShape, Range<usize>, usize) {
    let Some(close) = matching_close(source, open, b'[') else {
        return (NodeShape::Rectangle, open + 1..open + 1, open + 1);
    };
    let inner = open + 1..close;
    let raw = source.get(inner.clone()).unwrap_or("").trim();
    let shape = if raw.starts_with("[/") && raw.ends_with("/]") {
        NodeShape::Parallelogram
    } else if raw.starts_with("[\\") && raw.ends_with("\\]") {
        NodeShape::ParallelogramAlt
    } else if raw.starts_with("[/") && raw.ends_with("\\]") {
        NodeShape::Trapezoid
    } else if raw.starts_with("[\\") && raw.ends_with("/]") {
        NodeShape::TrapezoidAlt
    } else if raw.starts_with("[[") && raw.ends_with("]]") {
        NodeShape::Subroutine
    } else if raw.starts_with("[(") && raw.ends_with(")]") {
        NodeShape::Cylinder
    } else if let Some(inner2) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner2.trim().starts_with('(') && inner2.trim().ends_with(')') {
            NodeShape::Stadium
        } else {
            NodeShape::Rectangle
        }
    } else {
        NodeShape::Rectangle
    };
    (shape, inner, close + 1)
}

fn paren_token(source: &str, open: usize) -> (NodeShape, Range<usize>, usize) {
    let Some(close) = matching_close(source, open, b'(') else {
        return (NodeShape::RoundRect, open + 1..open + 1, open + 1);
    };
    let inner = open + 1..close;
    let raw = source.get(inner.clone()).unwrap_or("").trim();
    let shape = if raw.starts_with("(((") && raw.ends_with(")))")
        || raw.starts_with("((") && raw.ends_with("))")
    {
        NodeShape::DoubleCircle
    } else if let Some(inner2) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        if inner2.trim().starts_with('[') && inner2.trim().ends_with(']') {
            NodeShape::Stadium
        } else {
            NodeShape::RoundRect
        }
    } else {
        NodeShape::RoundRect
    };
    (shape, inner, close + 1)
}

fn brace_token(source: &str, open: usize) -> (NodeShape, Range<usize>, usize) {
    let Some(close) = matching_close(source, open, b'{') else {
        return (NodeShape::Diamond, open + 1..open + 1, open + 1);
    };
    let inner = open + 1..close;
    let raw = source.get(inner.clone()).unwrap_or("").trim();
    let shape = if raw.starts_with("{{") && raw.ends_with("}}") {
        NodeShape::Hexagon
    } else {
        NodeShape::Diamond
    };
    (shape, inner, close + 1)
}

fn asymmetric_token(source: &str, open: usize) -> (NodeShape, Range<usize>, usize) {
    let bytes = source.as_bytes();
    if let Some(relative) = bytes[open + 1..].iter().position(|&ch| ch == b']') {
        let close = open + 1 + relative;
        return (NodeShape::Asymmetric, open + 1..close, close + 1);
    }
    (NodeShape::Asymmetric, open + 1..open + 1, open + 1)
}

fn matching_close(source: &str, open: usize, opener: u8) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut stack = vec![opener];
    let mut quote: Option<u8> = None;
    for (index, &ch) in bytes.iter().enumerate().skip(open + 1) {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            b'"' | b'\'' => quote = Some(ch),
            b'[' | b'(' | b'{' => stack.push(ch),
            b']' | b')' | b'}' => {
                let expected = match ch {
                    b']' => b'[',
                    b')' => b'(',
                    _ => b'{',
                };
                if stack.last() == Some(&expected) {
                    stack.pop();
                    if stack.is_empty() {
                        return Some(index);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn edges(source: &str) -> Vec<EdgeToken> {
    let mut result = Vec::new();
    for segment in segments(source) {
        let Some(text) = source.get(segment.start..segment.end) else {
            continue;
        };
        let bytes = text.as_bytes();
        let mut index = 0usize;
        let mut depth = 0i32;
        let mut quote: Option<u8> = None;
        while index < bytes.len() {
            let ch = bytes[index];
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                }
                index += 1;
                continue;
            }
            match ch {
                b'"' | b'\'' => {
                    quote = Some(ch);
                    index += 1;
                    continue;
                }
                b'[' | b'(' | b'{' => {
                    depth += 1;
                    index += 1;
                    continue;
                }
                b']' | b')' | b'}' => {
                    depth -= 1;
                    index += 1;
                    continue;
                }
                _ => {}
            }
            if depth > 0 {
                index += 1;
                continue;
            }
            let Some((operator, operator_len)) = ARROWS.iter().find_map(|op| {
                bytes[index..]
                    .starts_with(op.as_bytes())
                    .then_some((*op, op.len()))
            }) else {
                index += 1;
                continue;
            };

            let arrow_start = segment.start + index;
            let mut arrow_end = arrow_start + operator_len;
            let mut label: Option<Range<usize>> = None;
            let mut label_full: Option<Range<usize>> = None;
            let mut mid_label = false;

            // Postfix form: A -->|label| B
            let mut after = index + operator_len;
            while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                after += 1;
            }
            if after < bytes.len()
                && bytes[after] == b'|'
                && let Some(relative) = bytes[after + 1..].iter().position(|&ch| ch == b'|')
            {
                let close = after + 1 + relative;
                label_full = Some(segment.start + after..segment.start + close + 1);
                label = Some(segment.start + after + 1..segment.start + close);
                arrow_end = segment.start + close + 1;
            }

            // Infix form: A -- label --> B. Only `--` (not `-->`) reaches here.
            if operator == "--" && label.is_none() {
                let text_start = after;
                if let Some(relative) = find_substring(bytes, text_start, b"-->") {
                    let text_end = text_start + relative;
                    if text_end > text_start {
                        let between = text.get(text_start..text_end).unwrap_or("").trim();
                        if !between.is_empty() && !between.contains('|') {
                            mid_label = true;
                            let range = segment.start + text_start..segment.start + text_end;
                            label_full = Some(range);
                            arrow_end = segment.start + text_end + 3;
                        }
                    }
                }
            }

            let Some((from, _from_range)) = ident_before(source, arrow_start) else {
                index = (arrow_end.saturating_sub(segment.start)).max(index + operator_len);
                continue;
            };
            let Some((to, _to_range)) = ident_after(source, arrow_end) else {
                index = (arrow_end.saturating_sub(segment.start)).max(index + operator_len);
                continue;
            };
            result.push(EdgeToken {
                from,
                to,
                arrow: arrow_start..arrow_end,
                label_full,
                mid_label,
                segment,
            });
            index = (arrow_end.saturating_sub(segment.start)).max(index + operator_len);
        }
    }
    result
}

fn find_substring(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > haystack.len() || needle.len() > haystack.len() - from {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
}

fn ident_before(source: &str, at: usize) -> Option<(String, Range<usize>)> {
    let bytes = source.as_bytes();
    let mut end = at;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() && bytes[end - 1] != b'\n' {
        end -= 1;
    }
    if end == 0 {
        return None;
    }
    // `B:::hot --> C` starts at B; `hot` is its class.
    let mut class = end;
    while class > 0 && is_word_byte(bytes[class - 1]) {
        class -= 1;
    }
    if class < end && class > 3 && bytes[..class].ends_with(b":::") {
        end = class - 3;
    }
    if matches!(bytes[end - 1], b']' | b')' | b'}') {
        let closer = bytes[end - 1];
        let opener = match closer {
            b']' => b'[',
            b')' => b'(',
            _ => b'{',
        };
        let mut stack = vec![closer];
        let mut cursor = end - 1;
        while cursor > 0 {
            cursor -= 1;
            let ch = bytes[cursor];
            if ch == closer {
                stack.push(ch);
            } else if ch == opener {
                stack.pop();
                if stack.is_empty() {
                    end = cursor;
                    break;
                }
            }
        }
        while end > 0 && bytes[end - 1].is_ascii_whitespace() && bytes[end - 1] != b'\n' {
            end -= 1;
        }
    }
    let mut start = end;
    while start > 0 && is_word_byte(bytes[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let id = source.get(start..end)?;
    if RESERVED.contains(&id) {
        return None;
    }
    Some((id.to_string(), start..end))
}

fn ident_after(source: &str, at: usize) -> Option<(String, Range<usize>)> {
    let bytes = source.as_bytes();
    let mut start = at;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() && bytes[start] != b'\n' {
        start += 1;
    }
    if start >= bytes.len() {
        return None;
    }
    if bytes[start] == b'|' {
        let relative = bytes[start + 1..].iter().position(|&ch| ch == b'|')?;
        start = start + relative + 2;
        while start < bytes.len() && bytes[start].is_ascii_whitespace() && bytes[start] != b'\n' {
            start += 1;
        }
    }
    if start >= bytes.len() {
        return None;
    }
    let mut end = start;
    if bytes[start] == b'"' || bytes[start] == b'\'' {
        let quote = bytes[start];
        end += 1;
        while end < bytes.len() && bytes[end] != quote {
            end += 1;
        }
        let id = source.get(start + 1..end)?;
        return (!id.is_empty()).then(|| (id.to_string(), start + 1..end.min(bytes.len() - 1)));
    }
    while end < bytes.len() && is_word_byte(bytes[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let id = source.get(start..end)?;
    if RESERVED.contains(&id) {
        return None;
    }
    Some((id.to_string(), start..end))
}

fn is_word_byte(ch: u8) -> bool {
    ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-'
}

/// The byte range of the value on a `key value`, `key: value` or `key = value` line.
pub(crate) fn property_line(source: &str, key: &str) -> Option<(Range<usize>, Range<usize>)> {
    for line in lines(source) {
        let text = line.text.trim_start();
        let indent = line.text.len() - text.len();
        let Some(rest) = text.strip_prefix(key) else {
            continue;
        };
        if !(rest.starts_with(char::is_whitespace)
            || rest.starts_with(':')
            || rest.starts_with('='))
        {
            continue;
        }
        let value_text = rest.trim_start_matches([' ', '\t', ':', '=']);
        let value_start_in_text = key.len() + rest.len() - value_text.len();
        let value_end_in_text = value_start_in_text + value_text.trim_end().len();
        if value_end_in_text <= value_start_in_text {
            continue;
        }
        let absolute = line.start + indent;
        let line_range = absolute..line.end;
        let value_range = absolute + value_start_in_text..absolute + value_end_in_text;
        return Some((line_range, value_range));
    }
    None
}

/// Byte range of a word after the diagram keyword in the header line, if there is one.
pub(crate) fn header_direction(source: &str) -> Option<Range<usize>> {
    let line = lines(source).into_iter().find(|line| {
        let text = line.text.trim();
        !text.is_empty() && !text.starts_with('%') && text != "---"
    })?;
    let text = line.text.trim_start();
    let mut parts = text.split_whitespace();
    let keyword = parts.next()?;
    if !matches!(
        keyword.to_ascii_lowercase().as_str(),
        "flowchart" | "graph" | "timeline"
    ) {
        return None;
    }
    let direction = parts.next()?;
    // The token's own offset, counted past the keyword and the whitespace after it: searching
    // for the word from the line's start could find it inside the keyword itself.
    let indent = line.text.len() - text.len();
    let after_keyword = &text[keyword.len()..];
    let skipped = after_keyword.len() - after_keyword.trim_start().len();
    // `text` is trimmed, so the check indexes it without the indent; the returned
    // range is in the original line's coordinates, indent included.
    let start = keyword.len() + skipped;
    if text.get(start..start + direction.len()) != Some(direction) {
        return None;
    }
    Some(line.start + indent + start..line.start + indent + start + direction.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_direction_finds_the_token_after_an_indented_keyword() {
        // Regression (D293 review): the offset folded the indent in and then indexed
        // the trimmed text with it, so any indented header returned None and
        // set_direction inserted a duplicate direction line instead of replacing.
        let source = "  flowchart TD\n  A --> B\n";
        let range = header_direction(source).expect("indented header direction");
        assert_eq!(&source[range], "TD");
        let plain = "flowchart TD\n";
        let range = header_direction(plain).expect("plain header direction");
        assert_eq!(&plain[range], "TD");
    }
}
