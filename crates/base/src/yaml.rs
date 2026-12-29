//! A span-preserving YAML parser for `.base` documents.
//!
//! `.base` files are YAML documents written by Obsidian and edited by hand. This module parses the
//! YAML subset those files use without throwing away source positions: every scalar, mapping entry
//! and collection keeps the byte span of its original text, so edits can replace only the bytes of
//! one node and leave comments, blank lines, quoting style, CRLF endings and unknown keys intact
//! (P2, rule 4). It is deliberately independent of the strict `rg-chart`/`rg-query` subset in
//! `md-syntax`: base files use block scalars, anchors and flow collections that subset rejects.
//!
//! Supported: block mappings and sequences by space indentation, compact mappings in sequence
//! items, flow sequences and mappings (possibly spanning lines), plain and quoted scalars, literal
//! (`|`) and folded (`>`) block scalars with chomping, comments, UTF-8 with an optional BOM, CRLF
//! and LF line endings, and bounded anchors/aliases on scalars and flow values.
//!
//! Rejected with a line, column and byte span: explicit tags (`!!str`), merge keys (`<<: *a`),
//! duplicate mapping keys, tab indentation, control characters, multiple documents and inputs
//! exceeding the documented limits. The parser never panics on arbitrary UTF-8 and does a bounded,
//! linear amount of work.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

/// Largest source accepted by the parser, in bytes (512 KiB; ticket §7).
pub const YAML_MAX_BYTES: usize = 512 * 1024;
/// Deepest collection nesting accepted.
pub const YAML_MAX_DEPTH: usize = 64;
/// Most nodes (scalars, sequences, mappings, entries) accepted in one document.
pub const YAML_MAX_NODES: usize = 100_000;
/// Most alias references expanded in one document.
pub const YAML_MAX_ALIASES: usize = 1_000;
/// Most nodes produced by alias expansion in one document.
pub const YAML_MAX_EXPANDED_NODES: usize = 100_000;
/// Longest single source line accepted, in bytes.
pub const YAML_MAX_LINE_BYTES: usize = 64 * 1024;

/// A half-open byte range in the source text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// Start byte offset.
    pub start: usize,
    /// End byte offset (exclusive).
    pub end: usize,
}

impl Span {
    /// Build a span.
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end }
    }

    /// As a standard range.
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Whether the span is empty.
    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// Whether the span contains `offset`.
    pub fn contains(&self, offset: usize) -> bool {
        self.start <= offset && offset < self.end
    }
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Span {
        Span::new(range.start, range.end)
    }
}

impl From<Span> for Range<usize> {
    fn from(span: Span) -> Range<usize> {
        span.start..span.end
    }
}

/// A 1-based line and column (columns count characters, not bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCol {
    /// Line number, from 1.
    pub line: u32,
    /// Column number, from 1.
    pub col: u32,
}

/// Byte offset to 1-based line/column lookup.
#[derive(Clone, Debug)]
pub struct SourceMap {
    line_starts: Vec<usize>,
    len: usize,
    source: String,
}

impl SourceMap {
    /// Build a map for `source`.
    pub fn new(source: &str) -> SourceMap {
        let mut line_starts = vec![0];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceMap {
            line_starts,
            len: source.len(),
            source: source.to_string(),
        }
    }

    /// 1-based line and column of a byte offset. Columns count characters, and a leading UTF-8
    /// BOM is not part of line 1's column count.
    pub fn line_col(&self, offset: usize) -> LineCol {
        let offset = offset.min(self.len);
        let idx = self.line_starts.partition_point(|&s| s <= offset);
        let line_start = self.line_starts[idx.saturating_sub(1)];
        let mut start = line_start;
        if line_start == 0 && self.source.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]) {
            start = 3.min(offset);
        }
        let mut end = offset;
        while end > start && !self.source.is_char_boundary(end) {
            end -= 1;
        }
        let chars = self.source[start..end].chars().count();
        LineCol {
            line: idx.max(1) as u32,
            col: chars as u32 + 1,
        }
    }

    /// Start of the 1-based line containing `offset`.
    pub fn line_start(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        let idx = self.line_starts.partition_point(|&s| s <= offset);
        self.line_starts[idx.saturating_sub(1)]
    }

    /// The start of the line after the one containing `offset`.
    pub fn next_line(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        match self.line_starts.partition_point(|&s| s <= offset) {
            idx if idx < self.line_starts.len() => self.line_starts[idx],
            _ => self.len,
        }
    }
}

/// Convert a byte offset to 1-based line and column.
pub fn line_col(source: &str, offset: usize) -> (u32, u32) {
    let c = SourceMap::new(source).line_col(offset);
    (c.line, c.col)
}

/// A YAML value together with its source spans and starting location.
#[derive(Clone, Debug, PartialEq)]
pub struct YamlNode {
    /// Parsed value.
    pub kind: YamlKind,
    /// The semantic value's bytes: for a scalar this includes its quotes or block-scalar
    /// indicator and body; for a collection it runs from its first token to its last.
    pub span: Span,
    /// The full syntactic extent, including an anchor prefix where present.
    pub raw_span: Span,
    /// Starting line, from 1.
    pub line: u32,
    /// Starting column, from 1.
    pub col: u32,
}

impl YamlNode {
    /// A short name of the value's kind, for messages.
    pub fn kind_name(&self) -> &'static str {
        self.kind.kind_name()
    }

    /// Whether this is `null` or an empty value.
    pub fn is_null(&self) -> bool {
        matches!(&self.kind, YamlKind::Null)
    }

    /// Text of a string scalar.
    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            YamlKind::String(s) => Some(s),
            _ => None,
        }
    }

    /// Boolean scalar.
    pub fn as_bool(&self) -> Option<bool> {
        match &self.kind {
            YamlKind::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Integer scalar.
    pub fn as_i64(&self) -> Option<i64> {
        match &self.kind {
            YamlKind::Integer(i) => Some(*i),
            _ => None,
        }
    }

    /// Number scalar, widening an integer.
    pub fn as_f64(&self) -> Option<f64> {
        match &self.kind {
            YamlKind::Integer(i) => Some(*i as f64),
            YamlKind::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// Sequence items.
    pub fn as_seq(&self) -> Option<&[YamlNode]> {
        match &self.kind {
            YamlKind::Sequence(items) => Some(items),
            _ => None,
        }
    }

    /// Mapping entries.
    pub fn as_map(&self) -> Option<&[YamlEntry]> {
        match &self.kind {
            YamlKind::Mapping(entries) => Some(entries),
            _ => None,
        }
    }

    /// Look up a mapping key.
    pub fn get(&self, key: &str) -> Option<&YamlNode> {
        self.as_map()?
            .iter()
            .find(|e| e.key == key)
            .map(|e| &e.value)
    }

    /// Look up a mapping entry.
    pub fn entry(&self, key: &str) -> Option<&YamlEntry> {
        self.as_map()?.iter().find(|e| e.key == key)
    }

    /// Number of nodes in this value (used for the alias expansion budget).
    pub fn node_count(&self) -> usize {
        let children = match &self.kind {
            YamlKind::Sequence(items) => items.iter().map(YamlNode::node_count).sum::<usize>(),
            YamlKind::Mapping(entries) => {
                entries.iter().map(|e| e.value.node_count()).sum::<usize>()
            }
            _ => 0,
        };
        1 + children
    }
}

impl YamlKind {
    /// A short name of the kind, for messages.
    pub fn kind_name(&self) -> &'static str {
        match self {
            YamlKind::Null => "empty value",
            YamlKind::Bool(_) => "true or false",
            YamlKind::Integer(_) | YamlKind::Float(_) => "number",
            YamlKind::String(_) => "text",
            YamlKind::Sequence(_) => "list",
            YamlKind::Mapping(_) => "mapping",
        }
    }
}

/// One `key: value` pair of a mapping, with source spans.
#[derive(Clone, Debug, PartialEq)]
pub struct YamlEntry {
    /// The decoded key.
    pub key: String,
    /// The key token's bytes (quotes kept for quoted keys).
    pub key_span: Span,
    /// The value.
    pub value: YamlNode,
    /// The whole entry, from the first key byte through the end of the value.
    pub span: Span,
    /// Line of the key, from 1.
    pub line: u32,
    /// Column of the key, from 1.
    pub col: u32,
}

/// The parsed YAML value.
#[derive(Clone, Debug, PartialEq)]
pub enum YamlKind {
    /// `null`, `~` or an empty value.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer that fits `i64`.
    Integer(i64),
    /// A floating-point number.
    Float(f64),
    /// Any other scalar (plain text, quoted, or a block scalar).
    String(String),
    /// A sequence.
    Sequence(Vec<YamlNode>),
    /// A mapping, in source order, with unique keys.
    Mapping(Vec<YamlEntry>),
}

/// Why a source was refused, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// Line, from 1.
    pub line: u32,
    /// Column, from 1.
    pub col: u32,
    /// Byte span of the offending text.
    pub span: Span,
    /// A short, stable message.
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.col, self.message
        )
    }
}

impl std::error::Error for YamlError {}

/// Parse a `.base` YAML document into a span-carrying tree.
pub fn parse_yaml(source: &str) -> Result<YamlNode, YamlError> {
    if source.len() > YAML_MAX_BYTES {
        return Err(YamlError {
            line: 1,
            col: 1,
            span: Span::new(0, 0),
            message: format!(
                "the base source is larger than the {} KiB limit",
                YAML_MAX_BYTES / 1024
            ),
        });
    }
    // Reject NUL, C0 controls other than tab/newline/CR, DEL, and over-long lines up front.
    let mut line_no: u32 = 1;
    let mut line_len = 0usize;
    for (i, c) in source.char_indices() {
        let code = c as u32;
        if (code < 0x20 && c != '\t' && c != '\n' && c != '\r') || code == 0x7f {
            let lc = line_col(source, i);
            return Err(YamlError {
                line: lc.0,
                col: lc.1,
                span: Span::new(i, i + c.len_utf8()),
                message: "control characters are not allowed".to_string(),
            });
        }
        if c == '\n' {
            line_len = 0;
            line_no += 1;
        } else {
            line_len += c.len_utf8();
            if line_len > YAML_MAX_LINE_BYTES {
                let lc = line_col(source, i);
                return Err(YamlError {
                    line: lc.0,
                    col: lc.1,
                    span: Span::new(i, i + c.len_utf8()),
                    message: format!(
                        "line {line_no} is longer than the {} KiB limit",
                        YAML_MAX_LINE_BYTES / 1024
                    ),
                });
            }
        }
    }

    let map = SourceMap::new(source);
    let mut parser = Parser {
        src: source,
        map,
        pos: 0,
        nodes: 0,
        aliases: 0,
        expanded: 0,
        anchors: BTreeMap::new(),
    };
    // UTF-8 BOM: skip it as content but keep byte offsets.
    if source.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]) {
        parser.pos = 3;
    }
    // A leading document-start marker is allowed; YAML directives are not.
    parser.skip_blank_lines()?;
    if parser.pos < source.len() {
        let line = parser.line_info(parser.pos);
        let content = line.content(source);
        if content.starts_with('%') {
            return Err(parser.err_at(line.content_start, "YAML directives are not supported"));
        }
        if content == "---" || content.starts_with("--- ") || content == "..." {
            parser.pos = parser.map.next_line(line.start);
            parser.skip_blank_lines()?;
        }
    }
    if parser.pos >= source.len() {
        let line = parser.map.line_col(source.len());
        return Ok(YamlNode {
            kind: YamlKind::Null,
            span: Span::new(source.len(), source.len()),
            raw_span: Span::new(source.len(), source.len()),
            line: line.line,
            col: line.col,
        });
    }
    let line = parser.line_info(parser.pos);
    if line.indent_had_tab {
        return Err(parser.err_at(line.start, "tab characters are not allowed in indentation"));
    }
    let indent = line.indent;
    let root = parser.parse_block(indent, 0)?;
    parser.skip_blank_lines()?;
    if parser.pos < source.len() {
        let line = parser.line_info(parser.pos);
        let content = line.content(source);
        if content == "---" || content.starts_with("--- ") {
            return Err(parser.err_at(
                line.content_start,
                "multiple YAML documents are not supported",
            ));
        }
        if content == "..." {
            return Err(parser.err_at(
                line.content_start,
                "document end markers are not supported after content",
            ));
        }
        return Err(parser.err_at(
            line.content_start,
            "unexpected indentation or content after the document",
        ));
    }
    Ok(root)
}

#[derive(Clone, Copy, Debug)]
struct LineInfo {
    start: usize,
    /// Byte offset of first content byte after spaces.
    content_start: usize,
    /// End of the line's content without `\r\n` or `\n`.
    content_end: usize,
    /// Start of the next line (past the line break), or source length.
    after: usize,
    indent: usize,
    indent_had_tab: bool,
}

impl LineInfo {
    fn content<'a>(&self, src: &'a str) -> &'a str {
        &src[self.content_start..self.content_end]
    }

    fn raw<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.content_end]
    }

    fn is_blank(&self, src: &str) -> bool {
        let c = self.content(src);
        c.is_empty() || c.starts_with('#')
    }

    fn has_newline(&self, src: &str) -> bool {
        self.after > self.start
            && self.after <= src.len()
            && src.as_bytes().get(self.after - 1) == Some(&b'\n')
    }
}

struct Parser<'a> {
    src: &'a str,
    map: SourceMap,
    pos: usize,
    nodes: usize,
    aliases: usize,
    expanded: usize,
    anchors: BTreeMap<String, YamlNode>,
}

impl<'a> Parser<'a> {
    fn err_at(&self, offset: usize, message: impl Into<String>) -> YamlError {
        let lc = self.map.line_col(offset);
        YamlError {
            line: lc.line,
            col: lc.col,
            span: Span::new(offset, offset),
            message: message.into(),
        }
    }

    fn err_span(&self, span: Span, message: impl Into<String>) -> YamlError {
        let lc = self.map.line_col(span.start);
        YamlError {
            line: lc.line,
            col: lc.col,
            span,
            message: message.into(),
        }
    }

    fn bump_node(&mut self) -> Result<(), YamlError> {
        self.nodes += 1;
        if self.nodes > YAML_MAX_NODES {
            return Err(self.err_at(
                self.pos,
                format!("the document has more than {} YAML nodes", YAML_MAX_NODES),
            ));
        }
        Ok(())
    }

    fn enter_depth(&mut self, depth: usize) -> Result<(), YamlError> {
        if depth > YAML_MAX_DEPTH {
            return Err(self.err_at(
                self.pos,
                format!("YAML nesting is deeper than {}", YAML_MAX_DEPTH),
            ));
        }
        Ok(())
    }

    fn line_info(&self, start: usize) -> LineInfo {
        let start = start.min(self.src.len());
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        let mut i = start;
        let mut indent = 0usize;
        let mut tab = false;
        while i < bytes.len() && bytes[i] != b'\n' {
            match bytes[i] {
                b' ' => {
                    indent += 1;
                    i += 1;
                }
                b'\t' => {
                    // A tab before content is an indentation error; remember it. Tabs inside
                    // content are left to the scalar parsers.
                    if i == start + indent {
                        tab = true;
                    }
                    break;
                }
                _ => break,
            }
        }
        let content_start = i;
        let mut content_end = content_start;
        while content_end < bytes.len() && bytes[content_end] != b'\n' {
            content_end += 1;
        }
        let raw_end =
            if content_end > content_start && bytes[content_end.saturating_sub(1)] == b'\r' {
                content_end - 1
            } else {
                content_end
            };
        let after = if content_end < bytes.len() {
            content_end + 1
        } else {
            bytes.len()
        };
        LineInfo {
            start,
            content_start,
            content_end: raw_end,
            after,
            indent,
            indent_had_tab: tab,
        }
    }

    fn skip_blank_lines(&mut self) -> Result<(), YamlError> {
        while self.pos < self.src.len() {
            let line = self.line_info(self.pos);
            if line.is_blank(self.src) {
                self.pos = line.after;
                continue;
            }
            if line.indent_had_tab {
                return Err(
                    self.err_at(line.start, "tab characters are not allowed in indentation")
                );
            }
            break;
        }
        Ok(())
    }

    fn peek_next_nonblank(&self, from: usize) -> Option<LineInfo> {
        let mut p = from;
        while p < self.src.len() {
            let line = self.line_info(p);
            if line.is_blank(self.src) {
                p = line.after;
                continue;
            }
            return Some(line);
        }
        None
    }

    fn parse_block(&mut self, indent: usize, depth: usize) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        // self.pos is at the start of a non-blank line whose indent is `indent`.
        let line = self.line_info(self.pos);
        let content_len = line.content_end.saturating_sub(line.content_start);
        let starts_dash = content_len >= 1
            && self.src.as_bytes().get(line.content_start) == Some(&b'-')
            && (content_len == 1
                || matches!(
                    self.src.as_bytes().get(line.content_start + 1),
                    Some(b' ' | b'\t')
                ));
        if starts_dash {
            self.parse_block_seq(indent, depth)
        } else if self.is_key_line(&line) {
            self.parse_block_map(indent, depth)
        } else {
            let start = line.content_start;
            let parent = if indent == 0 { usize::MAX } else { indent - 1 };
            self.parse_inline(start, parent, depth)
        }
    }

    fn starts_seq_marker(&self, line: &LineInfo) -> bool {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        bytes.get(line.content_start) == Some(&b'-')
            && (line.content_start + 1 >= line.content_end
                || matches!(bytes.get(line.content_start + 1), Some(b' ' | b'\t')))
    }

    fn is_key_line(&self, line: &LineInfo) -> bool {
        let content = line.content(self.src);
        if content.is_empty() || content.starts_with('#') {
            return false;
        }
        if content.starts_with('[') || content.starts_with('{') {
            return false;
        }
        let base = line.content_start;
        if content.starts_with('"') || content.starts_with('\'') {
            if let Some((_, after)) = self.scan_quoted_token(base) {
                let mut p = after;
                let src: &'a str = self.src;
                let bytes = src.as_bytes();
                while p < line.content_end && (bytes[p] == b' ' || bytes[p] == b'\t') {
                    p += 1;
                }
                return bytes.get(p) == Some(&b':')
                    && (p + 1 >= line.content_end
                        || matches!(bytes.get(p + 1), Some(b' ' | b'\t' | b'#') | None));
            }
            return false;
        }
        self.find_block_colon(line).is_some()
    }

    /// Find the `:` that separates a plain block mapping key from its value.
    fn find_block_colon(&self, line: &LineInfo) -> Option<usize> {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        let mut i = line.content_start;
        while i < line.content_end {
            match bytes[i] {
                b':' => {
                    if i + 1 >= line.content_end
                        || matches!(bytes.get(i + 1), Some(b' ' | b'\t'))
                        || (bytes.get(i + 1) == Some(&b'#'))
                    {
                        return Some(i);
                    }
                }
                b'#' if i == line.content_start
                    || (i > line.content_start
                        && matches!(bytes.get(i - 1), Some(b' ' | b'\t'))) =>
                {
                    return None;
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn parse_block_seq(&mut self, indent: usize, depth: usize) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        self.bump_node()?;
        let start = self.src.len();
        let mut first_start = None;
        let mut last_end = self.pos;
        let mut items = Vec::new();
        loop {
            if self.pos >= self.src.len() {
                break;
            }
            let line = self.line_info(self.pos);
            if line.is_blank(self.src) {
                self.pos = line.after;
                continue;
            }
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(self.err_at(line.content_start, "unexpected indentation inside a list"));
            }
            if !self.starts_seq_marker(&line) {
                break;
            }
            if first_start.is_none() {
                first_start = Some(line.content_start);
            }
            let src: &'a str = self.src;
            let bytes = src.as_bytes();
            let mut p = line.content_start + 1;
            while p < line.content_end && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            let rest_is_comment = p >= line.content_end || bytes.get(p) == Some(&b'#');
            let _item_line_start = line.start;
            let item_line_after = line.after;
            if rest_is_comment {
                // The item's value may be on the next more-indented line.
                self.pos = item_line_after;
                if let Some(next) = self.peek_next_nonblank(self.pos) {
                    if next.indent > indent {
                        self.pos = next.start;
                        let node = self.parse_block(next.indent, depth + 1)?;
                        last_end = node.raw_span.end.max(last_end);
                        items.push(node);
                    } else {
                        let node = YamlNode {
                            kind: YamlKind::Null,
                            span: Span::new(p, p),
                            raw_span: Span::new(p, p),
                            line: self.map.line_col(p).line,
                            col: self.map.line_col(p).col,
                        };
                        self.bump_node()?;
                        last_end = p.max(last_end);
                        items.push(node);
                    }
                } else {
                    let node = YamlNode {
                        kind: YamlKind::Null,
                        span: Span::new(p, p),
                        raw_span: Span::new(p, p),
                        line: self.map.line_col(p).line,
                        col: self.map.line_col(p).col,
                    };
                    self.bump_node()?;
                    last_end = p.max(last_end);
                    items.push(node);
                }
                continue;
            }
            // A compact mapping entry inside a sequence item (`- key: value`).
            let rest_line = LineInfo {
                start: p,
                content_start: p,
                content_end: line.content_end,
                after: line.after,
                indent: indent + 2,
                indent_had_tab: false,
            };
            if !self.src[p..].starts_with(['[', '{', '"', '\'', '&', '*', '!', '|', '>'])
                && self.is_key_line(&rest_line)
            {
                let node = self.parse_compact_mapping(&rest_line, indent, depth + 1)?;
                last_end = node.raw_span.end.max(last_end);
                items.push(node);
            } else {
                let node = self.parse_inline(p, indent, depth + 1)?;
                last_end = node.raw_span.end.max(last_end);
                if self.pos < item_line_after {
                    self.pos = item_line_after;
                }
                items.push(node);
            }
        }
        let _ = start;
        let start_off = first_start.unwrap_or(self.pos);
        Ok(YamlNode {
            kind: YamlKind::Sequence(items),
            span: Span::new(start_off, last_end.max(start_off)),
            raw_span: Span::new(start_off, last_end.max(start_off)),
            line: self.map.line_col(start_off).line,
            col: self.map.line_col(start_off).col,
        })
    }

    fn parse_compact_mapping(
        &mut self,
        first_line: &LineInfo,
        seq_indent: usize,
        depth: usize,
    ) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        self.bump_node()?;
        let map_indent = first_line.content_start - self.map.line_start(first_line.content_start);
        let mut entries: Vec<YamlEntry> = Vec::new();
        let mut line = *first_line;
        let map_start = first_line.content_start;
        let mut map_end = first_line.content_end;
        loop {
            let (key, key_span, colon) = self.parse_key_at(&line)?;
            if key == "<<" {
                return Err(self.err_at(key_span.start, "merge keys are not supported"));
            }
            if entries.iter().any(|e| e.key == key) {
                return Err(self.err_at(key_span.start, format!("duplicate key `{key}`")));
            }
            let src: &'a str = self.src;
            let bytes = src.as_bytes();
            let mut p = colon + 1;
            while p < line.content_end && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            let rest_comment = p >= line.content_end || bytes.get(p) == Some(&b'#');
            let value = if rest_comment {
                self.pos = line.after;
                if let Some(next) = self.peek_next_nonblank(self.pos) {
                    if next.indent > map_indent {
                        self.pos = next.start;
                        self.parse_block(next.indent, depth + 1)?
                    } else {
                        self.bump_node()?;
                        let lc = self.map.line_col(colon + 1);
                        YamlNode {
                            kind: YamlKind::Null,
                            span: Span::new(colon + 1, colon + 1),
                            raw_span: Span::new(colon + 1, colon + 1),
                            line: lc.line,
                            col: lc.col,
                        }
                    }
                } else {
                    self.bump_node()?;
                    let lc = self.map.line_col(colon + 1);
                    YamlNode {
                        kind: YamlKind::Null,
                        span: Span::new(colon + 1, colon + 1),
                        raw_span: Span::new(colon + 1, colon + 1),
                        line: lc.line,
                        col: lc.col,
                    }
                }
            } else {
                self.parse_inline(p, map_indent, depth + 1)?
            };
            let lc = self.map.line_col(key_span.start);
            entries.push(YamlEntry {
                key,
                key_span,
                span: Span::new(key_span.start, value.raw_span.end),
                value,
                line: lc.line,
                col: lc.col,
            });
            map_end = entries.last().map(|e| e.span.end).unwrap_or(map_end);
            let mut next_start = self.pos;
            while next_start < self.src.len() {
                let probe = self.line_info(next_start);
                if probe.is_blank(self.src) {
                    next_start = probe.after;
                } else {
                    break;
                }
            }
            self.pos = next_start;
            if self.pos >= self.src.len() {
                break;
            }
            let next = self.line_info(next_start);
            if next.indent != map_indent || self.starts_seq_marker(&next) {
                break;
            }
            line = next;
            if line.indent <= seq_indent {
                break;
            }
            if !self.is_key_line(&line) {
                break;
            }
            self.pos = line.after;
        }
        Ok(YamlNode {
            kind: YamlKind::Mapping(entries),
            span: Span::new(map_start, map_end),
            raw_span: Span::new(map_start, map_end),
            line: self.map.line_col(map_start).line,
            col: self.map.line_col(map_start).col,
        })
    }

    fn parse_key_at(&self, line: &LineInfo) -> Result<(String, Span, usize), YamlError> {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        let first = bytes[line.content_start];
        if first == b'"' || first == b'\'' {
            let (text, after) = self
                .scan_quoted_token(line.content_start)
                .ok_or_else(|| self.err_at(line.content_start, "unterminated quoted key"))?;
            let mut p = after;
            while p < line.content_end && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            if bytes.get(p) != Some(&b':') {
                return Err(self.err_at(p, "expected `:` after a quoted mapping key"));
            }
            return Ok((text, Span::new(line.content_start, after), p));
        }
        let colon = self.find_block_colon(line).ok_or_else(|| {
            self.err_at(line.content_start, "expected a `key: value` mapping entry")
        })?;
        let mut key_end = colon;
        while key_end > line.content_start && matches!(bytes[key_end - 1], b' ' | b'\t') {
            key_end -= 1;
        }
        if key_end == line.content_start {
            return Err(self.err_at(line.content_start, "a mapping key cannot be empty"));
        }
        let key = self.src[line.content_start..key_end].to_string();
        Ok((key, Span::new(line.content_start, key_end), colon))
    }

    fn parse_block_map(&mut self, indent: usize, depth: usize) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        self.bump_node()?;
        let mut entries: Vec<YamlEntry> = Vec::new();
        let mut map_start = 0usize;
        let mut map_end = self.pos;
        let mut first = true;
        loop {
            self.skip_blank_lines()?;
            if self.pos >= self.src.len() {
                break;
            }
            let line = self.line_info(self.pos);
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(self.err_at(
                    line.content_start,
                    "unexpected indentation inside a mapping",
                ));
            }
            if self.starts_seq_marker(&line) {
                break;
            }
            if !self.is_key_line(&line) {
                break;
            }
            let (key, key_span, colon) = self.parse_key_at(&line)?;
            if key == "<<" {
                return Err(self.err_at(key_span.start, "merge keys are not supported"));
            }
            if entries.iter().any(|e| e.key == key) {
                return Err(self.err_at(key_span.start, format!("duplicate key `{key}`")));
            }
            if first {
                map_start = key_span.start;
                first = false;
            }
            let src: &'a str = self.src;
            let bytes = src.as_bytes();
            let mut p = colon + 1;
            while p < line.content_end && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            let rest_comment = p >= line.content_end || bytes.get(p) == Some(&b'#');
            let value = if rest_comment {
                self.pos = line.after;
                if let Some(next) = self.peek_next_nonblank(self.pos) {
                    if next.indent > indent {
                        self.pos = next.start;
                        self.parse_block(next.indent, depth + 1)?
                    } else if next.indent == indent && self.starts_seq_marker(&next) {
                        // YAML permits a sequence at the same indentation as its key.
                        self.pos = next.start;
                        self.parse_block_seq(indent, depth + 1)?
                    } else {
                        self.bump_node()?;
                        let lc = self.map.line_col(colon + 1);
                        YamlNode {
                            kind: YamlKind::Null,
                            span: Span::new(colon + 1, colon + 1),
                            raw_span: Span::new(colon + 1, colon + 1),
                            line: lc.line,
                            col: lc.col,
                        }
                    }
                } else {
                    self.bump_node()?;
                    let lc = self.map.line_col(colon + 1);
                    YamlNode {
                        kind: YamlKind::Null,
                        span: Span::new(colon + 1, colon + 1),
                        raw_span: Span::new(colon + 1, colon + 1),
                        line: lc.line,
                        col: lc.col,
                    }
                }
            } else {
                // Anchors before a nested block value: `key: &anchor` alone on the line.
                if let Some((anchor, rest_end)) = self.anchor_only_bytes(p, line.content_end) {
                    self.pos = line.after;
                    let value = if let Some(next) = self.peek_next_nonblank(self.pos) {
                        if next.indent > indent
                            || (next.indent == indent && self.starts_seq_marker(&next))
                        {
                            self.pos = next.start;
                            if self.starts_seq_marker(&next) {
                                self.parse_block_seq(next.indent, depth + 1)?
                            } else {
                                self.parse_block(next.indent, depth + 1)?
                            }
                        } else {
                            self.bump_node()?;
                            let lc = self.map.line_col(p);
                            YamlNode {
                                kind: YamlKind::Null,
                                span: Span::new(p, rest_end),
                                raw_span: Span::new(p, rest_end),
                                line: lc.line,
                                col: lc.col,
                            }
                        }
                    } else {
                        self.bump_node()?;
                        let lc = self.map.line_col(p);
                        YamlNode {
                            kind: YamlKind::Null,
                            span: Span::new(p, rest_end),
                            raw_span: Span::new(p, rest_end),
                            line: lc.line,
                            col: lc.col,
                        }
                    };
                    let anchored = YamlNode {
                        span: Span::new(p, value.span.end),
                        raw_span: Span::new(p, value.raw_span.end),
                        line: self.map.line_col(p).line,
                        col: self.map.line_col(p).col,
                        ..value
                    };
                    self.anchors.insert(anchor, anchored.clone());
                    anchored
                } else {
                    self.parse_inline(p, indent, depth + 1)?
                }
            };
            let lc = self.map.line_col(key_span.start);
            let end = value.raw_span.end;
            entries.push(YamlEntry {
                key,
                key_span,
                value,
                span: Span::new(key_span.start, end),
                line: lc.line,
                col: lc.col,
            });
            map_end = map_end.max(end);
        }
        if entries.is_empty() {
            return Err(self.err_at(map_start, "expected a mapping entry"));
        }
        Ok(YamlNode {
            kind: YamlKind::Mapping(entries),
            span: Span::new(map_start, map_end),
            raw_span: Span::new(map_start, map_end),
            line: self.map.line_col(map_start).line,
            col: self.map.line_col(map_start).col,
        })
    }

    /// If `start..end` is an anchor name and whitespace/comment only, return it and the effective
    /// end of the value on this line.
    fn anchor_only_bytes(&self, start: usize, end: usize) -> Option<(String, usize)> {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        if bytes.get(start) != Some(&b'&') {
            return None;
        }
        let mut p = start + 1;
        while p < end && is_anchor_char(bytes[p]) {
            p += 1;
        }
        if p == start + 1 {
            return None;
        }
        let name = self.src[start + 1..p].to_string();
        let mut q = p;
        while q < end && matches!(bytes[q], b' ' | b'\t') {
            q += 1;
        }
        if q == end || bytes.get(q) == Some(&b'#') {
            Some((name, p))
        } else {
            // Anchor followed by an inline value on the same line, handled by parse_inline.
            None
        }
    }

    fn parse_inline(
        &mut self,
        start: usize,
        parent_indent: usize,
        depth: usize,
    ) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        if start >= self.src.len() {
            self.bump_node()?;
            let lc = self.map.line_col(start);
            return Ok(YamlNode {
                kind: YamlKind::Null,
                span: Span::new(start, start),
                raw_span: Span::new(start, start),
                line: lc.line,
                col: lc.col,
            });
        }
        let line_start = self.map.line_start(start);
        let line = self.line_info(line_start);
        if start > line.content_end {
            return Err(self.err_at(start, "unexpected content after the line"));
        }
        match bytes.get(start).copied() {
            Some(b'!') => {
                Err(self.err_at(start, "explicit YAML tags are not supported in base files"))
            }
            Some(b'&') => {
                let anchor_start = start;
                let mut p = start + 1;
                while p < line.content_end && is_anchor_char(bytes[p]) {
                    p += 1;
                }
                if p == start + 1 {
                    return Err(self.err_at(start, "an anchor needs a name"));
                }
                let name = self.src[start + 1..p].to_string();
                let mut q = p;
                while q < line.content_end && matches!(bytes[q], b' ' | b'\t') {
                    q += 1;
                }
                let anchored = if q >= line.content_end || bytes.get(q) == Some(&b'#') {
                    // Anchor alone; the value may be on the next indented line.
                    self.pos = line.after;
                    if let Some(next) = self.peek_next_nonblank(self.pos) {
                        if next.indent > parent_indent {
                            self.pos = next.start;
                            let v = self.parse_block(next.indent, depth + 1)?;
                            let lc = self.map.line_col(anchor_start);
                            YamlNode {
                                span: Span::new(anchor_start, v.span.end),
                                raw_span: Span::new(anchor_start, v.raw_span.end),
                                line: lc.line,
                                col: lc.col,
                                ..v
                            }
                        } else {
                            self.bump_node()?;
                            let lc = self.map.line_col(anchor_start);
                            YamlNode {
                                kind: YamlKind::Null,
                                span: Span::new(p, p),
                                raw_span: Span::new(anchor_start, p),
                                line: lc.line,
                                col: lc.col,
                            }
                        }
                    } else {
                        self.bump_node()?;
                        let lc = self.map.line_col(anchor_start);
                        YamlNode {
                            kind: YamlKind::Null,
                            span: Span::new(p, p),
                            raw_span: Span::new(anchor_start, p),
                            line: lc.line,
                            col: lc.col,
                        }
                    }
                } else {
                    let v = self.parse_inline(q, parent_indent, depth + 1)?;
                    let lc = self.map.line_col(anchor_start);
                    YamlNode {
                        span: Span::new(anchor_start, v.span.end),
                        raw_span: Span::new(anchor_start, v.raw_span.end),
                        line: lc.line,
                        col: lc.col,
                        ..v
                    }
                };
                self.anchors.insert(name, anchored.clone());
                Ok(anchored)
            }
            Some(b'*') => {
                let alias_start = start;
                let mut p = start + 1;
                while p < line.content_end && is_anchor_char(bytes[p]) {
                    p += 1;
                }
                if p == start + 1 {
                    return Err(self.err_at(start, "an alias needs a name"));
                }
                let name = &self.src[start + 1..p];
                let Some(template) = self.anchors.get(name).cloned() else {
                    return Err(self.err_at(start, format!("unknown alias `*{name}`")));
                };
                self.aliases += 1;
                if self.aliases > YAML_MAX_ALIASES {
                    return Err(self.err_span(
                        Span::new(start, p),
                        format!("the document uses more than {} aliases", YAML_MAX_ALIASES),
                    ));
                }
                self.expanded += template.node_count();
                if self.expanded > YAML_MAX_EXPANDED_NODES {
                    return Err(self.err_span(
                        Span::new(start, p),
                        "alias expansion exceeds the node budget",
                    ));
                }
                self.nodes += template.node_count();
                if self.nodes > YAML_MAX_NODES {
                    return Err(self.err_span(
                        Span::new(start, p),
                        format!("the document has more than {} YAML nodes", YAML_MAX_NODES),
                    ));
                }
                self.pos = line.after;
                let lc = self.map.line_col(alias_start);
                Ok(YamlNode {
                    span: Span::new(alias_start, p),
                    raw_span: Span::new(alias_start, p),
                    line: lc.line,
                    col: lc.col,
                    ..template
                })
            }
            Some(b'|') | Some(b'>') => self.parse_block_scalar(start, parent_indent, &line, depth),
            Some(b'"') | Some(b'\'') => {
                let (text, after) = self
                    .scan_quoted_token(start)
                    .ok_or_else(|| self.err_at(start, "unterminated quoted string"))?;
                self.bump_node()?;
                // Check trailing comment only.
                let line = self.line_info(self.map.line_start(after));
                let mut p = after;
                while p < line.content_end && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
                if p < line.content_end && bytes[p] != b'#' {
                    return Err(self.err_at(p, "unexpected content after a quoted string"));
                }
                self.pos = self.next_line_after_offset(after);
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    kind: YamlKind::String(text),
                    span: Span::new(start, after),
                    raw_span: Span::new(start, after),
                    line: lc.line,
                    col: lc.col,
                })
            }
            Some(b'[') | Some(b'{') => {
                self.pos = start;
                let node = self.parse_flow_node(depth + 1)?;
                let end_line = self.line_info(self.map.line_start(node.span.end));
                let mut p = node.span.end;
                while p < end_line.content_end && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
                if p < end_line.content_end && bytes[p] != b'#' {
                    return Err(self.err_at(p, "unexpected content after a flow collection"));
                }
                self.pos = end_line.after;
                Ok(node)
            }
            Some(b'@') | Some(b'`') => {
                Err(self.err_at(start, "a plain scalar cannot start with `@` or a backtick"))
            }
            _ => {
                // Plain scalar on this line, with optional indented continuation lines.
                let line = self.line_info(self.map.line_start(start));
                let token_end = plain_token_end(self.src, start, line.content_end);
                let raw_token = &self.src[start..token_end];
                let trimmed_token = raw_token.trim_end();
                let mut text = trimmed_token.to_string();
                let mut end = start + trimmed_token.len();
                let mut next_pos = line.after;
                if text.is_empty() {
                    self.bump_node()?;
                    self.pos = line.after;
                    let lc = self.map.line_col(start);
                    return Ok(YamlNode {
                        kind: YamlKind::Null,
                        span: Span::new(start, start),
                        raw_span: Span::new(start, start),
                        line: lc.line,
                        col: lc.col,
                    });
                }
                // Continuation lines of a plain scalar are more indented than the parent key and
                // are neither a new key, a list item nor a comment.
                while let Some(next) = self.peek_next_nonblank(next_pos) {
                    if next.indent <= parent_indent {
                        break;
                    }
                    if self.starts_seq_marker(&next) || self.is_key_line(&next) {
                        break;
                    }
                    let c = next.content(self.src);
                    if c.starts_with('[')
                        || c.starts_with('{')
                        || c.starts_with('|')
                        || c.starts_with('>')
                    {
                        break;
                    }
                    let cont_end = plain_token_end(self.src, next.content_start, next.content_end);
                    let raw_piece = &self.src[next.content_start..cont_end];
                    let piece = raw_piece.trim();
                    if !piece.is_empty() {
                        text.push(' ');
                        text.push_str(piece);
                        end = next.content_start + raw_piece.trim_end().len();
                    }
                    next_pos = next.after;
                }
                self.bump_node()?;
                let kind = classify_plain(&text);
                self.pos = next_pos;
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    kind,
                    span: Span::new(start, end),
                    raw_span: Span::new(start, end),
                    line: lc.line,
                    col: lc.col,
                })
            }
        }
    }

    fn next_line_after_offset(&self, offset: usize) -> usize {
        let ls = self.map.line_start(offset);
        let line = self.line_info(ls);
        line.after
    }

    fn parse_block_scalar(
        &mut self,
        start: usize,
        parent_indent: usize,
        indicator_line: &LineInfo,
        depth: usize,
    ) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        // A root scalar has no indenting parent (`parse_block` passes `usize::MAX`).
        let parent_indent = if parent_indent == usize::MAX {
            0
        } else {
            parent_indent
        };
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        let folded = bytes[start] == b'>';
        let mut p = start + 1;
        let mut chomp = Chomp::Clip;
        let mut explicit_indent: Option<usize> = None;
        while p < indicator_line.content_end {
            match bytes[p] {
                b'-' => {
                    chomp = Chomp::Strip;
                    p += 1;
                }
                b'+' => {
                    chomp = Chomp::Keep;
                    p += 1;
                }
                b'1'..=b'9' => {
                    explicit_indent = Some((bytes[p] - b'0') as usize);
                    p += 1;
                }
                b' ' | b'\t' => {
                    p += 1;
                }
                b'#' => break,
                _ => {
                    return Err(self.err_at(p, "unexpected character in a block scalar header"));
                }
            }
        }
        let mut cursor = indicator_line.after;
        let mut content_lines: Vec<(usize, usize, bool)> = Vec::new(); // (start of content, end, had newline)
        let mut base_indent: Option<usize> = explicit_indent.map(|n| parent_indent + n);
        let mut last_line_after = indicator_line.after;
        let mut last_end = start + 1;
        loop {
            if cursor >= self.src.len() {
                break;
            }
            let line = self.line_info(cursor);
            let is_blank = line.raw(self.src).trim().is_empty();
            if is_blank {
                content_lines.push((
                    line.content_end,
                    line.content_end,
                    line.has_newline(self.src),
                ));
                last_line_after = line.after;
                last_end = line.content_end.max(last_end);
                cursor = line.after;
                continue;
            }
            if line.indent <= parent_indent {
                break;
            }
            let base = match base_indent {
                Some(b) => {
                    if line.indent < b {
                        return Err(self.err_at(
                            line.content_start,
                            "less indentation than a block scalar's first line",
                        ));
                    }
                    b
                }
                None => {
                    base_indent = Some(line.indent);
                    line.indent
                }
            };
            if line.indent < base {
                break;
            }
            let content_start = line.start + base;
            let content_end = line.content_end.max(content_start);
            content_lines.push((content_start, content_end, line.has_newline(self.src)));
            last_line_after = line.after;
            last_end = line.content_end;
            cursor = line.after;
        }
        let _ = last_line_after;
        // Trim trailing blank lines only when stripping/clipping (the chomping rules below
        // remove the trailing newlines anyway); keep their spans in the node.
        let mut text = String::new();
        if !folded {
            for (s, e, nl) in &content_lines {
                text.push_str(&self.src[*s..*e]);
                if *nl {
                    text.push('\n');
                }
            }
        } else {
            // Folded: single line breaks between ordinary lines become spaces; blank lines keep a
            // newline; more-indented lines keep their breaks.
            let mut prev: Option<(&str, bool)> = None;
            for (s, e, nl) in &content_lines {
                let body = &self.src[*s..*e];
                let more_indented = body.starts_with(' ') || body.starts_with('\t');
                if body.is_empty() {
                    if prev.is_some() {
                        text.push('\n');
                    }
                    prev = Some((body, more_indented));
                    continue;
                }
                if let Some((prev_body, prev_more)) = prev {
                    if prev_body.is_empty() {
                        // blank line already contributed a newline
                        text.push_str(body);
                    } else if prev_more || more_indented {
                        text.push('\n');
                        text.push_str(body);
                    } else {
                        text.push(' ');
                        text.push_str(body);
                    }
                } else {
                    text.push_str(body);
                }
                if *nl && !content_lines.last().is_some_and(|(ls2, _, _)| ls2 == s) {
                    // Folded line breaks are handled when the next line arrives.
                }
                prev = Some((body, more_indented));
            }
            if content_lines.last().is_some_and(|(_, _, nl)| *nl) {
                text.push('\n');
            }
        }
        // Chomp.
        let had_newline = content_lines.last().is_some_and(|(_, _, nl)| *nl);
        match chomp {
            Chomp::Strip => {
                while text.ends_with('\n') {
                    text.pop();
                }
            }
            Chomp::Clip => {
                while text.ends_with('\n') {
                    text.pop();
                }
                if had_newline && !content_lines.is_empty() {
                    text.push('\n');
                }
            }
            Chomp::Keep => {}
        }
        self.bump_node()?;
        self.pos = if cursor >= self.src.len() {
            self.src.len()
        } else {
            cursor
        };
        // Span includes the indicator but ends at the last content line (without final newline).
        let span_end = last_end.max(start + 1);
        let lc = self.map.line_col(start);
        Ok(YamlNode {
            kind: YamlKind::String(text),
            span: Span::new(start, span_end),
            raw_span: Span::new(start, span_end),
            line: lc.line,
            col: lc.col,
        })
    }

    /// Scan a single- or double-quoted scalar starting at `start`; returns decoded text and the
    /// byte offset just after the closing quote.
    fn scan_quoted_token(&self, start: usize) -> Option<(String, usize)> {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        let quote = *bytes.get(start)?;
        let mut out = String::new();
        let mut i = start + 1;
        while i < bytes.len() {
            let c = self.src[i..].chars().next()?;
            if quote == b'\'' {
                if c == '\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    return Some((out, i + 1));
                }
                if c == '\n' {
                    // Fold a line break to a space, skipping indentation.
                    i += 1;
                    let mut j = i;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                        j += 1;
                    }
                    out.push(' ');
                    i = j;
                    continue;
                }
                if c == '\r' {
                    i += 1;
                    continue;
                }
                out.push(c);
                i += c.len_utf8();
            } else {
                if c == '"' {
                    return Some((out, i + 1));
                }
                if c == '\\' {
                    let next = self.src[i + 1..].chars().next()?;
                    i += 1 + next.len_utf8();
                    match next {
                        '0' => out.push('\0'),
                        'a' => out.push('\u{7}'),
                        'b' => out.push('\u{8}'),
                        't' | '\t' => out.push('\t'),
                        'n' => out.push('\n'),
                        'v' => out.push('\u{b}'),
                        'f' => out.push('\u{c}'),
                        'r' => out.push('\r'),
                        'e' => out.push('\u{1b}'),
                        '"' => out.push('"'),
                        '/' => out.push('/'),
                        '\\' => out.push('\\'),
                        'N' => out.push('\u{85}'),
                        '_' => out.push('\u{a0}'),
                        'L' => out.push('\u{2028}'),
                        'P' => out.push('\u{2029}'),
                        ' ' => out.push(' '),
                        '\n' => {
                            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                                i += 1;
                            }
                        }
                        '\r' => {}
                        'x' | 'u' | 'U' => {
                            let n = match next {
                                'x' => 2,
                                'u' => 4,
                                _ => 8,
                            };
                            if i + n > bytes.len() {
                                return None;
                            }
                            let hex = &self.src[i..i + n];
                            let v = u32::from_str_radix(hex, 16).ok()?;
                            out.push(char::from_u32(v)?);
                            i += n;
                        }
                        other => {
                            // YAML rejects unknown escapes; keeping the character is closer to
                            // what a user editing a formula expects than dropping the input.
                            out.push(other);
                        }
                    }
                    continue;
                }
                if c == '\n' {
                    i += 1;
                    let mut j = i;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                        j += 1;
                    }
                    out.push(' ');
                    i = j;
                    continue;
                }
                if c == '\r' {
                    i += 1;
                    continue;
                }
                out.push(c);
                i += c.len_utf8();
            }
        }
        None
    }

    fn skip_flow_ws(&mut self) {
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        loop {
            while self.pos < bytes.len() && matches!(bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
            {
                self.pos += 1;
            }
            if self.pos < bytes.len() && bytes[self.pos] == b'#' {
                while self.pos < bytes.len() && bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn parse_flow_node(&mut self, depth: usize) -> Result<YamlNode, YamlError> {
        self.enter_depth(depth)?;
        self.skip_flow_ws();
        if self.pos >= self.src.len() {
            return Err(self.err_at(self.pos, "unexpected end of a flow collection"));
        }
        let start = self.pos;
        let src: &'a str = self.src;
        let bytes = src.as_bytes();
        match bytes[self.pos] {
            b'[' => {
                self.pos += 1;
                self.bump_node()?;
                let mut items = Vec::new();
                loop {
                    self.skip_flow_ws();
                    if bytes.get(self.pos) == Some(&b']') {
                        self.pos += 1;
                        break;
                    }
                    if self.pos >= bytes.len() {
                        return Err(self.err_at(start, "unterminated flow list"));
                    }
                    let item = self.parse_flow_node(depth + 1)?;
                    items.push(item);
                    self.skip_flow_ws();
                    match bytes.get(self.pos) {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b']') => {
                            self.pos += 1;
                            break;
                        }
                        _ => {
                            return Err(self.err_at(self.pos, "expected `,` or `]` in a flow list"));
                        }
                    }
                    if self.pos > YAML_MAX_BYTES + 8 {
                        return Err(self.err_at(self.pos, "flow list is too large"));
                    }
                }
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    kind: YamlKind::Sequence(items),
                    span: Span::new(start, self.pos),
                    raw_span: Span::new(start, self.pos),
                    line: lc.line,
                    col: lc.col,
                })
            }
            b'{' => {
                self.pos += 1;
                self.bump_node()?;
                let mut entries: Vec<YamlEntry> = Vec::new();
                loop {
                    self.skip_flow_ws();
                    if bytes.get(self.pos) == Some(&b'}') {
                        self.pos += 1;
                        break;
                    }
                    if self.pos >= bytes.len() {
                        return Err(self.err_at(start, "unterminated flow mapping"));
                    }
                    let key_pos = self.pos;
                    let key_node = self.parse_flow_node(depth + 1)?;
                    let key = match key_node.kind {
                        YamlKind::String(s) => s,
                        YamlKind::Integer(i) => i.to_string(),
                        YamlKind::Float(f) => f.to_string(),
                        YamlKind::Bool(b) => b.to_string(),
                        YamlKind::Null => "null".to_string(),
                        _ => {
                            return Err(self.err_at(key_pos, "a flow mapping key must be a scalar"));
                        }
                    };
                    if key == "<<" {
                        return Err(self.err_at(key_pos, "merge keys are not supported"));
                    }
                    if entries.iter().any(|e| e.key == key) {
                        return Err(self.err_at(key_pos, format!("duplicate key `{key}`")));
                    }
                    let key_span = Span::new(key_pos, key_node.span.end);
                    self.skip_flow_ws();
                    let value = if bytes.get(self.pos) == Some(&b':') {
                        self.pos += 1;
                        self.skip_flow_ws();
                        if matches!(bytes.get(self.pos), Some(b',' | b'}')) {
                            self.bump_node()?;
                            let lc = self.map.line_col(self.pos);
                            YamlNode {
                                kind: YamlKind::Null,
                                span: Span::new(self.pos, self.pos),
                                raw_span: Span::new(self.pos, self.pos),
                                line: lc.line,
                                col: lc.col,
                            }
                        } else {
                            self.parse_flow_node(depth + 1)?
                        }
                    } else {
                        return Err(self.err_at(self.pos, "expected `:` in a flow mapping"));
                    };
                    let lc = self.map.line_col(key_pos);
                    entries.push(YamlEntry {
                        span: Span::new(key_pos, value.raw_span.end),
                        key,
                        key_span,
                        value,
                        line: lc.line,
                        col: lc.col,
                    });
                    self.skip_flow_ws();
                    match bytes.get(self.pos) {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            break;
                        }
                        _ => {
                            return Err(
                                self.err_at(self.pos, "expected `,` or `}` in a flow mapping")
                            );
                        }
                    }
                }
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    kind: YamlKind::Mapping(entries),
                    span: Span::new(start, self.pos),
                    raw_span: Span::new(start, self.pos),
                    line: lc.line,
                    col: lc.col,
                })
            }
            b'"' | b'\'' => {
                let (text, after) = self
                    .scan_quoted_token(self.pos)
                    .ok_or_else(|| self.err_at(self.pos, "unterminated quoted string"))?;
                self.bump_node()?;
                let lc = self.map.line_col(start);
                self.pos = after;
                Ok(YamlNode {
                    kind: YamlKind::String(text),
                    span: Span::new(start, after),
                    raw_span: Span::new(start, after),
                    line: lc.line,
                    col: lc.col,
                })
            }
            b'!' => Err(self.err_at(
                self.pos,
                "explicit YAML tags are not supported in base files",
            )),
            b'&' => {
                self.pos += 1;
                let name_start = self.pos;
                while self.pos < bytes.len() && is_anchor_char(bytes[self.pos]) {
                    self.pos += 1;
                }
                if self.pos == name_start {
                    return Err(self.err_at(start, "an anchor needs a name"));
                }
                let name = self.src[name_start..self.pos].to_string();
                let v = self.parse_flow_node(depth + 1)?;
                let lc = self.map.line_col(start);
                let node = YamlNode {
                    span: Span::new(start, v.span.end),
                    raw_span: Span::new(start, v.raw_span.end),
                    line: lc.line,
                    col: lc.col,
                    ..v
                };
                self.anchors.insert(name, node.clone());
                Ok(node)
            }
            b'*' => {
                self.pos += 1;
                let name_start = self.pos;
                while self.pos < bytes.len() && is_anchor_char(bytes[self.pos]) {
                    self.pos += 1;
                }
                if self.pos == name_start {
                    return Err(self.err_at(start, "an alias needs a name"));
                }
                let name = &self.src[name_start..self.pos];
                let Some(template) = self.anchors.get(name).cloned() else {
                    return Err(self.err_at(start, format!("unknown alias `*{name}`")));
                };
                self.aliases += 1;
                if self.aliases > YAML_MAX_ALIASES {
                    return Err(self.err_at(
                        start,
                        format!("the document uses more than {} aliases", YAML_MAX_ALIASES),
                    ));
                }
                self.expanded += template.node_count();
                if self.expanded > YAML_MAX_EXPANDED_NODES {
                    return Err(self.err_at(start, "alias expansion exceeds the node budget"));
                }
                self.nodes += template.node_count();
                if self.nodes > YAML_MAX_NODES {
                    return Err(self.err_at(
                        start,
                        format!("the document has more than {} YAML nodes", YAML_MAX_NODES),
                    ));
                }
                let end = self.pos;
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    span: Span::new(start, end),
                    raw_span: Span::new(start, end),
                    line: lc.line,
                    col: lc.col,
                    ..template
                })
            }
            _ => {
                // Plain scalar in a flow context: stops at a delimiter, comment, or (for keys)
                // a colon followed by whitespace/delimiter.
                let mut p = self.pos;
                let mut out = String::new();
                let mut last_was_space = false;
                while p < bytes.len() {
                    let c = self.src[p..].chars().next().unwrap_or('\0');
                    match c {
                        ',' | ']' | '}' => break,
                        '#' if last_was_space => break,
                        ':' => {
                            let next = bytes.get(p + 1).copied();
                            if next.is_none()
                                || matches!(
                                    next,
                                    Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}')
                                )
                            {
                                break;
                            }
                            out.push(c);
                            p += 1;
                            last_was_space = false;
                        }
                        '\n' | '\r' | '\t' | ' ' => {
                            out.push(' ');
                            last_was_space = true;
                            p += 1;
                        }
                        _ => {
                            out.push(c);
                            p += c.len_utf8();
                            last_was_space = false;
                        }
                    }
                }
                let trimmed = out.trim().to_string();
                let end = self.pos + self.src[self.pos..p].trim_end().len();
                self.pos = p;
                if trimmed.is_empty() {
                    self.bump_node()?;
                    let lc = self.map.line_col(start);
                    return Ok(YamlNode {
                        kind: YamlKind::Null,
                        span: Span::new(start, start),
                        raw_span: Span::new(start, start),
                        line: lc.line,
                        col: lc.col,
                    });
                }
                self.bump_node()?;
                let lc = self.map.line_col(start);
                Ok(YamlNode {
                    kind: classify_plain(&trimmed),
                    span: Span::new(start, end),
                    raw_span: Span::new(start, end),
                    line: lc.line,
                    col: lc.col,
                })
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Chomp {
    Clip,
    Strip,
    Keep,
}

fn is_anchor_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn plain_token_end(src: &str, start: usize, line_end: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < line_end {
        if bytes[i] == b'#' && i > start && matches!(bytes[i - 1], b' ' | b'\t') {
            return i;
        }
        i += 1;
    }
    line_end
}

fn classify_plain(text: &str) -> YamlKind {
    match text {
        "null" | "Null" | "NULL" | "~" => return YamlKind::Null,
        "true" | "True" | "TRUE" => return YamlKind::Bool(true),
        "false" | "False" | "FALSE" => return YamlKind::Bool(false),
        _ => {}
    }
    // YAML 1.2 core schema integers, including 0x/0o prefixes.
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
        && !hex.is_empty()
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
        && let Ok(v) = i64::from_str_radix(hex, 16)
    {
        return YamlKind::Integer(v);
    }
    let body = text
        .strip_prefix('+')
        .or_else(|| text.strip_prefix('-'))
        .unwrap_or(text);
    let digits_only = !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit());
    if digits_only {
        if let Ok(v) = text.parse::<i64>() {
            return YamlKind::Integer(v);
        }
        if let Ok(f) = text.parse::<f64>()
            && f.is_finite()
        {
            return YamlKind::Float(f);
        }
        return YamlKind::String(text.to_string());
    }
    let looks_float = body.contains('.') || body.contains('e') || body.contains('E');
    if looks_float {
        // Only treat it as a number when it matches a decimal float shape.
        let mut chars = body.chars().peekable();
        let mut saw_digit = false;
        let mut valid = true;
        while let Some(c) = chars.next() {
            match c {
                '0'..='9' => saw_digit = true,
                '.' => {}
                'e' | 'E' => {
                    if let Some(sign) = chars.peek()
                        && (*sign == '+' || *sign == '-')
                    {
                        chars.next();
                    }
                    let mut exp_digits = false;
                    while let Some(d) = chars.peek() {
                        if d.is_ascii_digit() {
                            exp_digits = true;
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    if !exp_digits || chars.peek().is_some() {
                        valid = false;
                    }
                    break;
                }
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if valid
            && saw_digit
            && let Ok(f) = text.parse::<f64>()
            && f.is_finite()
        {
            return YamlKind::Float(f);
        }
    }
    YamlKind::String(text.to_string())
}

/// The quoting style of a scalar token in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarStyle {
    /// Unquoted plain scalar.
    Plain,
    /// Single-quoted (`'...'`).
    Single,
    /// Double-quoted (`"..."`).
    Double,
}

/// Style of the scalar at `span` in `source`, for style-aware edits.
pub fn scalar_style(source: &str, span: Span) -> ScalarStyle {
    match source.as_bytes().get(span.start) {
        Some(b'\'') => ScalarStyle::Single,
        Some(b'"') => ScalarStyle::Double,
        _ => ScalarStyle::Plain,
    }
}

/// Quote a string as a single-quoted YAML scalar.
pub fn quote_single(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for c in value.chars() {
        if c == '\'' {
            out.push('\'');
            out.push('\'');
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Quote a string as a double-quoted YAML scalar.
pub fn quote_double(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Whether a string can be written as a plain YAML scalar without changing its decoded value.
pub fn is_plain_safe(value: &str) -> bool {
    if value.is_empty() || value.trim() != value {
        return false;
    }
    if value.contains([
        '\n', '\r', '\t', ':', '#', '"', '\'', '{', '}', '[', ']', ',', '&', '*', '!', '|', '>',
        '%', '@', '`',
    ]) {
        return false;
    }
    if matches!(
        value,
        "null" | "Null" | "NULL" | "~" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
    ) {
        return false;
    }
    if matches!(
        classify_plain(value),
        YamlKind::Null | YamlKind::Bool(_) | YamlKind::Integer(_) | YamlKind::Float(_)
    ) {
        return false;
    }
    !value.starts_with(['-', '?'])
}

/// Emit `value` as YAML in `style` (Plain falls back to quoting when unsafe).
pub fn emit_scalar(value: &str, style: ScalarStyle) -> String {
    match style {
        ScalarStyle::Single => quote_single(value),
        ScalarStyle::Double => quote_double(value),
        ScalarStyle::Plain => {
            if is_plain_safe(value) {
                value.to_string()
            } else {
                quote_double(value)
            }
        }
    }
}

/// Emit `value` in the same style as an existing scalar node, falling back to double quotes when
/// the plain form would be ambiguous. Used by edits that replace one value and nothing else.
pub fn emit_like(source: &str, node: &YamlNode, value: &str) -> String {
    emit_scalar(value, scalar_style(source, node.span))
}

/// Detect the line ending used by a source: CRLF when a `\r\n` appears before any bare `\n`.
pub fn detect_line_ending(source: &str) -> &'static str {
    match (source.find("\r\n"), source.find('\n')) {
        (Some(crlf), _) if crlf == source.find('\n').unwrap_or(usize::MAX).saturating_sub(1) => {
            "\r\n"
        }
        (Some(crlf), Some(lf)) if crlf < lf => "\r\n",
        (Some(_), None) => "\r\n",
        _ => "\n",
    }
}

/// Edit helper: the full-line span of the line containing `offset`, from the line's first byte
/// through its line break (if any).
pub fn full_line_span(source: &str, offset: usize) -> Span {
    let map = SourceMap::new(source);
    let start = map.line_start(offset);
    let after = map.next_line(offset);
    Span::new(start, after)
}

/// Edit helper: the indentation of the line containing `offset`.
pub fn line_indent(source: &str, offset: usize) -> &str {
    let map = SourceMap::new(source);
    let start = map.line_start(offset);
    let bytes = source.as_bytes();
    let mut end = start;
    while end < bytes.len() && bytes[end] == b' ' {
        end += 1;
    }
    &source[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_mapping_spans_cover_the_source() {
        let src = "views:\n  - type: table\n    name: View\nfilters: 'x > 1'\n";
        let root = parse_yaml(src).expect("parse");
        assert_eq!(root.as_map().expect("map").len(), 2);
        let views = root.get("views").expect("views");
        assert_eq!(views.as_seq().expect("seq").len(), 1);
        let view = &views.as_seq().expect("seq")[0];
        assert_eq!(view.get("type").and_then(YamlNode::as_str), Some("table"));
        assert_eq!(view.get("name").and_then(YamlNode::as_str), Some("View"));
        assert_eq!(
            root.get("filters").and_then(YamlNode::as_str),
            Some("x > 1")
        );
        assert_eq!(
            &src[root.get("filters").expect("filters").span.range()],
            "'x > 1'"
        );
    }

    #[test]
    fn flow_collections_and_types_parse() {
        let root =
            parse_yaml("order: [a, 'b c', 2]\nflag: true\nn: null\nyes: yes\n").expect("parse");
        let order = root.get("order").expect("order");
        let items = order.as_seq().expect("seq");
        assert_eq!(items[0].as_str(), Some("a"));
        assert_eq!(items[1].as_str(), Some("b c"));
        assert_eq!(items[2].as_i64(), Some(2));
        assert_eq!(root.get("flag").and_then(YamlNode::as_bool), Some(true));
        assert!(root.get("n").expect("n").is_null());
        assert_eq!(root.get("yes").and_then(YamlNode::as_str), Some("yes"));
    }

    #[test]
    fn block_scalars_keep_newlines_and_chomp() {
        let src = "a: |\n  one\n  two\nb: >-\n  one\n  two\n";
        let root = parse_yaml(src).expect("parse");
        assert_eq!(root.get("a").and_then(YamlNode::as_str), Some("one\ntwo\n"));
        assert_eq!(root.get("b").and_then(YamlNode::as_str), Some("one two"));
    }

    #[test]
    fn comments_are_ignored_but_spans_stay_exact() {
        let src = "# top\na: 1 # trailing\n\nb: 2\n";
        let root = parse_yaml(src).expect("parse");
        assert_eq!(root.get("a").expect("a").as_i64(), Some(1));
        assert_eq!(&src[root.get("a").expect("a").span.range()], "1");
        assert_eq!(&src[root.get("b").expect("b").span.range()], "2");
    }

    #[test]
    fn malformed_yaml_reports_line_and_column() {
        let err = parse_yaml("a: [1, 2\n").expect_err("unterminated");
        assert!(err.message.contains("unterminated") || err.message.contains("expected"));
        let err = parse_yaml("a: 1\na: 2\n").expect_err("duplicate");
        assert!(err.message.contains("duplicate"));
        assert_eq!(err.line, 2);
        let err = parse_yaml("a:\n\t- b\n").expect_err("tab indent");
        assert!(err.message.contains("tab"));
    }

    #[test]
    fn anchors_and_aliases_are_bounded() {
        let src = "base: &v [1, 2]\ncopy: *v\n";
        let root = parse_yaml(src).expect("parse");
        assert_eq!(
            root.get("copy").expect("copy").as_seq().expect("seq").len(),
            2
        );
        let mut bomb = String::from("a: &a [1, 2, 3]\n");
        for i in 0..1200 {
            bomb.push_str(&format!("k{i}: *a\n"));
        }
        let err = parse_yaml(&bomb).expect_err("alias budget");
        assert!(err.message.contains("alias"));
    }
}
