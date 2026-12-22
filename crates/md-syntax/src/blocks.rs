//! The block-level parser.
//!
//! Containers (quotes, callouts, list items, footnote definitions) are handled by building the list
//! of their lines with the container prefix removed. Every such line is still a slice of the
//! original text, so all ranges in the tree are offsets into the original text.

use std::collections::HashSet;

use crate::contract::{
    Alignment, Attrs, ByteRange, Fold, NodeKind, ParseOptions, Substitution, TableAttrs,
};
use crate::inline;
use crate::tree::TNode;
use crate::util::{is_ws, normalize_label};

/// Containers nested deeper than this are treated as plain paragraphs.
const MAX_DEPTH: usize = 24;

/// One line of a (possibly nested) container: `start..end` is the content after the container
/// prefix, without the line break; `next` is where the next line starts in the original text.
#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    end: usize,
    next: usize,
}

/// A list marker found at the start of a line.
#[derive(Clone, Copy, Debug)]
struct Marker {
    marker_start: usize,
    marker_end: usize,
    content_start: usize,
    content_cols: usize,
    ordered: bool,
    number: Option<u64>,
    delim: u8,
    empty: bool,
}

struct BlockParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    defs: &'a HashSet<String>,
    /// Pass 1 of `parse_document`: block structure only, no inline children. Block decisions
    /// never depend on inline results or on `defs`, so the probe sees the same blocks.
    collect_only: bool,
    /// Set when a block of several lines found no closing mark in the text it was given.
    unclosed: std::cell::Cell<bool>,
    /// `(from, limit)`: no line between these places ends a `%%` comment, so nobody has to look again.
    no_comment_end: std::cell::Cell<Option<(usize, usize)>>,
}

/// Split the text into lines. A line break is `\n` or `\r\n`.
fn split_lines(text: &str, base: usize) -> Vec<Line> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut pos = base;
    while pos < bytes.len() {
        let newline = bytes[pos..].iter().position(|&b| b == b'\n');
        let (mut end, next) = match newline {
            Some(k) => (pos + k, pos + k + 1),
            None => (bytes.len(), bytes.len()),
        };
        if newline.is_some() && end > pos && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        lines.push(Line {
            start: pos,
            end,
            next,
        });
        pos = next;
    }
    lines
}

/// The normalized label of a link reference definition line, if it is one.
pub(crate) fn link_ref_label(s: &str) -> Option<String> {
    let s = s.trim_start();
    let b = s.as_bytes();
    if b.first() != Some(&b'[') || b.get(1) == Some(&b'^') {
        return None;
    }
    let close = s.find(']')?;
    if close <= 1 {
        return None;
    }
    let rest = &s[close + 1..];
    if !rest.starts_with(':') {
        return None;
    }
    if rest[1..].trim().is_empty() {
        return None;
    }
    Some(normalize_label(&s[1..close]))
}

/// Parse a whole document into a tree rooted at a `Document` node, with the link reference
/// definitions it found and where their lines are (an incremental update needs both).
pub(crate) fn parse_document(
    text: &str,
    _options: &ParseOptions,
) -> (TNode, HashSet<String>, Vec<ByteRange>) {
    let base = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let lines = split_lines(text, base);
    // Pass 1: collect the labels of the lines block parse itself recognised as
    // `LinkReferenceDefinition` nodes. A definition-looking line inside a fence, frontmatter,
    // an indented code block or an HTML block is consumed by that construct and never becomes
    // a definition node, so it cannot define a label here either — the definition set and the
    // node layer cannot disagree (D3). Pass 2 then parses with the complete set, so a
    // reference used before its definition still resolves.
    let empty: HashSet<String> = HashSet::new();
    let probe = BlockParser {
        text,
        bytes: text.as_bytes(),
        defs: &empty,
        collect_only: true,
        unclosed: std::cell::Cell::new(false),
        no_comment_end: std::cell::Cell::new(None),
    };
    let probe_blocks = probe.parse_blocks(&lines, 0, true);
    let mut defs = HashSet::new();
    let mut def_lines = Vec::new();
    collect_defs(text, &probe_blocks, &mut defs, &mut def_lines);
    let parser = BlockParser {
        text,
        bytes: text.as_bytes(),
        defs: &defs,
        collect_only: false,
        unclosed: std::cell::Cell::new(false),
        no_comment_end: std::cell::Cell::new(None),
    };
    let mut root = TNode::new(NodeKind::Document, 0..text.len());
    root.children = parser.parse_blocks(&lines, 0, true);
    (root, defs, def_lines)
}

/// Collect definition labels (and their full line ranges, for the incremental bail-outs in
/// `tree.rs`) from every `LinkReferenceDefinition` node in a probe tree.
fn collect_defs(
    text: &str,
    nodes: &[TNode],
    defs: &mut HashSet<String>,
    def_lines: &mut Vec<ByteRange>,
) {
    for n in nodes {
        if n.kind == NodeKind::LinkReferenceDefinition
            && let Some(label) = link_ref_label(&text[n.range.clone()])
        {
            defs.insert(label);
            let start = text[..n.range.start]
                .rfind('\n')
                .map(|p| p + 1)
                .unwrap_or(0);
            let end = text[n.range.start..]
                .find('\n')
                .map(|p| n.range.start + p + 1)
                .unwrap_or(text.len())
                .min(text.len());
            def_lines.push(start..end);
        }
        collect_defs(text, &n.children, defs, def_lines);
    }
}

/// Parse one slice of a document as a run of top-level blocks, resolving reference links against
/// the whole document's definitions. The caller must have checked that the slice holds no
/// definition line of its own, so `defs` is both complete and unchanged.
///
/// Only a slice at the start of the note (`at_start`) can open with frontmatter; elsewhere `---` is a rule.
///
/// The flag is true when a block in the slice looked for its closing mark and did not find it: more text after
/// the slice could close it, and the tree would be another one.
pub(crate) fn parse_region(
    text: &str,
    _options: &ParseOptions,
    defs: &HashSet<String>,
    at_start: bool,
) -> (TNode, bool) {
    let lines = split_lines(text, 0);
    let parser = BlockParser {
        text,
        bytes: text.as_bytes(),
        defs,
        collect_only: false,
        unclosed: std::cell::Cell::new(false),
        no_comment_end: std::cell::Cell::new(None),
    };
    let mut root = TNode::new(NodeKind::Document, 0..text.len());
    root.children = parser.parse_blocks(&lines, 0, at_start);
    (root, parser.unclosed.get())
}

impl BlockParser<'_> {
    fn blank(&self, l: &Line) -> bool {
        self.bytes[l.start..l.end].iter().all(|&b| is_ws(b))
    }

    fn blank_from(&self, from: usize, to: usize) -> bool {
        from >= to || self.bytes[from..to].iter().all(|&b| is_ws(b))
    }

    /// Columns of leading white space and the index of the first other byte.
    fn indent(&self, l: &Line) -> (usize, usize) {
        let mut cols = 0;
        let mut i = l.start;
        while i < l.end {
            match self.bytes[i] {
                b' ' => cols += 1,
                b'\t' => cols += 4 - cols % 4,
                _ => break,
            }
            i += 1;
        }
        (cols, i)
    }

    /// `end` moved back over trailing white space, but not before `start`.
    fn trimmed_end(&self, start: usize, end: usize) -> usize {
        let mut e = end;
        while e > start && is_ws(self.bytes[e - 1]) {
            e -= 1;
        }
        e
    }

    fn trim_range(&self, from: usize, to: usize) -> ByteRange {
        let mut a = from;
        let mut z = to;
        while a < z && is_ws(self.bytes[a]) {
            a += 1;
        }
        while z > a && is_ws(self.bytes[z - 1]) {
            z -= 1;
        }
        a..z
    }

    /// Remove exactly `cols` columns of indentation. `None` when the line is indented less (a blank
    /// line gives its end).
    fn strip_cols(&self, l: &Line, cols: usize) -> Option<usize> {
        let mut c = 0;
        let mut i = l.start;
        while c < cols {
            if i >= l.end {
                return Some(l.end);
            }
            match self.bytes[i] {
                b' ' => {
                    c += 1;
                    i += 1;
                }
                b'\t' => {
                    c += 4 - c % 4;
                    i += 1;
                }
                _ => return None,
            }
        }
        Some(i)
    }

    /// Remove up to `cols` columns of indentation.
    fn strip_up_to(&self, l: &Line, cols: usize) -> usize {
        let mut c = 0;
        let mut i = l.start;
        while c < cols && i < l.end {
            match self.bytes[i] {
                b' ' => {
                    c += 1;
                    i += 1;
                }
                b'\t' => {
                    c += 4 - c % 4;
                    i += 1;
                }
                _ => break,
            }
        }
        i
    }

    fn inline(&self, segs: &[(usize, usize)]) -> Vec<TNode> {
        if self.collect_only {
            return Vec::new();
        }
        inline::parse_segments(self.text, segs, self.defs)
    }

    fn parse_blocks(&self, lines: &[Line], depth: usize, top: bool) -> Vec<TNode> {
        let mut out: Vec<TNode> = Vec::new();
        let mut i = 0usize;
        if top && let Some((node, used)) = self.frontmatter(lines) {
            out.push(node);
            i = used;
        }
        while i < lines.len() {
            let line = lines[i];
            if self.blank(&line) {
                i += 1;
                continue;
            }
            if depth >= MAX_DEPTH {
                let (node, used) = self.paragraph(lines, i);
                out.push(node);
                i += used;
                continue;
            }
            let (cols, first) = self.indent(&line);
            if cols >= 4 {
                let (node, used) = self.indented_code(lines, i);
                out.push(node);
                i += used;
                continue;
            }
            let c = self.bytes[first];
            let mut handled: Option<(TNode, usize)> = match c {
                b'#' => self.atx(&line, first).map(|n| (n, 1)),
                b'`' | b'~' => self.fence(lines, i, first),
                b'>' => Some(self.quote(lines, i, depth)),
                b'$' => self.math_block(lines, i, first),
                b'%' => self.comment_block(lines, i, first),
                b'<' => self.html_block(lines, i, first),
                b'[' => self.bracket_block(lines, i, first, depth),
                b'-' | b'*' | b'_' | b'+' | b'0'..=b'9' => {
                    if self.is_thematic(&line) {
                        let end = self.trimmed_end(first, line.end);
                        Some((TNode::new(NodeKind::ThematicBreak, first..end), 1))
                    } else {
                        self.list(lines, i, depth)
                    }
                }
                _ => None,
            };
            if handled.is_none() && self.bytes[first..line.end].contains(&b'|') {
                handled = self.table(lines, i);
            }
            match handled {
                Some((node, used)) => {
                    out.push(node);
                    i += used;
                }
                None => {
                    let (node, used) = self.paragraph(lines, i);
                    out.push(node);
                    i += used;
                }
            }
        }
        out
    }

    // ---- frontmatter ----------------------------------------------------------------------

    fn frontmatter(&self, lines: &[Line]) -> Option<(TNode, usize)> {
        let first = lines.first()?;
        if self.text[first.start..first.end].trim_end() != "---" {
            return None;
        }
        for (j, l) in lines.iter().enumerate().skip(1) {
            let t = self.text[l.start..l.end].trim_end();
            if t == "---" || t == "..." {
                let mut n = TNode::new(NodeKind::Frontmatter, first.start..l.start + t.len());
                n.open = std::iter::once(first.start..first.start + 3).collect();
                n.close = std::iter::once(l.start..l.start + 3).collect();
                n.content = first.next.min(l.start)..l.start;
                return Some((n, j + 1));
            }
        }
        self.unclosed.set(true);
        None
    }

    // ---- headings -------------------------------------------------------------------------

    fn atx(&self, line: &Line, first: usize) -> Option<TNode> {
        let b = self.bytes;
        let mut k = first;
        while k < line.end && b[k] == b'#' {
            k += 1;
        }
        let level = k - first;
        if level == 0 || level > 6 {
            return None;
        }
        if k < line.end && !is_ws(b[k]) {
            return None;
        }
        let mut after = k;
        while after < line.end && is_ws(b[after]) {
            after += 1;
        }
        let e = self.trimmed_end(first, line.end);
        let after = after.min(e);
        let mut content_end = e;
        let mut close: Option<ByteRange> = None;
        let mut m = e;
        while m > after && b[m - 1] == b'#' {
            m -= 1;
        }
        if m < e && (m == after || is_ws(b[m - 1])) {
            let mut ce = m;
            while ce > after && is_ws(b[ce - 1]) {
                ce -= 1;
            }
            content_end = ce;
            close = Some(ce..e);
        }
        let mut n = TNode::new(NodeKind::Heading, first..e);
        n.content = after..content_end;
        n.open = std::iter::once(first..after).collect();
        if let Some(c) = close {
            n.close = vec![c];
        }
        n.attrs = Attrs::Heading {
            level: level as u8,
            setext: false,
        };
        n.children = self.inline(&[(after, content_end)]);
        Some(n)
    }

    fn setext_underline(&self, f: usize, l: &Line) -> Option<usize> {
        if f >= l.end {
            return None;
        }
        let c = self.bytes[f];
        if c != b'=' && c != b'-' {
            return None;
        }
        let mut k = f;
        while k < l.end && self.bytes[k] == c {
            k += 1;
        }
        if !self.blank_from(k, l.end) {
            return None;
        }
        if c == b'=' {
            Some(1)
        } else if k - f >= 2 {
            Some(2)
        } else {
            None
        }
    }

    fn is_thematic(&self, l: &Line) -> bool {
        let (cols, f) = self.indent(l);
        if cols >= 4 || f >= l.end {
            return false;
        }
        let c = self.bytes[f];
        if c != b'-' && c != b'*' && c != b'_' {
            return false;
        }
        let mut n = 0;
        for &x in &self.bytes[f..l.end] {
            if x == c {
                n += 1;
            } else if !is_ws(x) {
                return false;
            }
        }
        n >= 3
    }

    // ---- code -----------------------------------------------------------------------------

    fn fence_start(&self, f: usize, l: &Line) -> bool {
        if f >= l.end {
            return false;
        }
        let b = self.bytes;
        let c = b[f];
        if c != b'`' && c != b'~' {
            return false;
        }
        let mut k = f;
        while k < l.end && b[k] == c {
            k += 1;
        }
        k - f >= 3 && !(c == b'`' && b[k..l.end].contains(&b'`'))
    }

    fn fence(&self, lines: &[Line], i: usize, first: usize) -> Option<(TNode, usize)> {
        let line = lines[i];
        if !self.fence_start(first, &line) {
            return None;
        }
        let b = self.bytes;
        let c = b[first];
        let mut k = first;
        while k < line.end && b[k] == c {
            k += 1;
        }
        let fence_len = k - first;
        let mut ls = k;
        while ls < line.end && is_ws(b[ls]) {
            ls += 1;
        }
        let mut le = ls;
        while le < line.end && !is_ws(b[le]) {
            le += 1;
        }
        let language = if ls < le { Some(ls..le) } else { None };
        let mut close: Option<usize> = None;
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            let (cols, f) = self.indent(l);
            if cols >= 4 || f >= l.end || b[f] != c {
                continue;
            }
            let mut e = f;
            while e < l.end && b[e] == c {
                e += 1;
            }
            if e - f >= fence_len && self.blank_from(e, l.end) {
                close = Some(j);
                break;
            }
        }
        if close.is_none() {
            self.unclosed.set(true);
        }
        let open_end = self.trimmed_end(first, line.end);
        let last = close.unwrap_or(lines.len() - 1);
        let last_line = lines[last];
        let mut n;
        if close.is_some() {
            let (_, fc) = self.indent(&last_line);
            let range_end = self.trimmed_end(fc, last_line.end);
            n = TNode::new(NodeKind::CodeBlock, first..range_end);
            n.close = std::iter::once(fc..range_end).collect();
            let content_start = line.next.min(range_end);
            n.content = content_start..last_line.start.max(content_start);
        } else {
            let range_end = last_line.end.max(open_end);
            n = TNode::new(NodeKind::CodeBlock, first..range_end);
            let content_start = line.next.min(range_end);
            n.content = content_start..range_end;
        }
        n.open = std::iter::once(first..open_end).collect();
        n.attrs = Attrs::CodeBlock {
            language,
            fenced: true,
        };
        Some((n, last + 1 - i))
    }

    fn indented_code(&self, lines: &[Line], i: usize) -> (TNode, usize) {
        let mut j = i;
        let mut last_nonblank = i;
        while j < lines.len() {
            let l = lines[j];
            if self.blank(&l) {
                j += 1;
                continue;
            }
            if self.indent(&l).0 >= 4 {
                last_nonblank = j;
                j += 1;
            } else {
                break;
            }
        }
        let start = self
            .strip_cols(&lines[i], 4)
            .unwrap_or(lines[i].start)
            .min(lines[i].end);
        let end = self.trimmed_end(start, lines[last_nonblank].end).max(start);
        let mut n = TNode::new(NodeKind::CodeBlock, start..end);
        n.attrs = Attrs::CodeBlock {
            language: None,
            fenced: false,
        };
        (n, last_nonblank - i + 1)
    }

    fn math_block(&self, lines: &[Line], i: usize, first: usize) -> Option<(TNode, usize)> {
        let l = lines[i];
        let b = self.bytes;
        if !(first + 1 < l.end && b[first] == b'$' && b[first + 1] == b'$') {
            return None;
        }
        let line_end = self.trimmed_end(first, l.end);
        let after = first + 2;
        if let Some(p) = self.text[after..line_end].find("$$") {
            let cs = after + p;
            if cs + 2 == line_end {
                let mut n = TNode::new(NodeKind::MathBlock, first..line_end);
                n.open = std::iter::once(first..after).collect();
                n.close = std::iter::once(cs..line_end).collect();
                n.content = after..cs;
                return Some((n, 1));
            }
            return None;
        }
        for (j, lj) in lines.iter().enumerate().skip(i + 1) {
            let e = self.trimmed_end(lj.start, lj.end);
            if e >= lj.start + 2 && self.text[lj.start..e].ends_with("$$") {
                let cs = e - 2;
                let mut n = TNode::new(NodeKind::MathBlock, first..e);
                n.open = std::iter::once(first..after).collect();
                n.close = std::iter::once(cs..e).collect();
                n.content = after..cs;
                return Some((n, j - i + 1));
            }
        }
        self.unclosed.set(true);
        None
    }

    fn comment_block(&self, lines: &[Line], i: usize, first: usize) -> Option<(TNode, usize)> {
        let l = lines[i];
        let b = self.bytes;
        if !(first + 1 < l.end && b[first] == b'%' && b[first + 1] == b'%') {
            return None;
        }
        let line_end = self.trimmed_end(first, l.end);
        if self.text[first + 2..line_end].contains("%%") {
            return None;
        }
        let limit = lines[lines.len() - 1].end;
        if self
            .no_comment_end
            .get()
            .is_some_and(|(from, to)| from <= first && to == limit)
        {
            self.unclosed.set(true);
            return None;
        }
        for (j, lj) in lines.iter().enumerate().skip(i + 1) {
            let e = self.trimmed_end(lj.start, lj.end);
            if e >= lj.start + 2 && self.text[lj.start..e].ends_with("%%") {
                let cs = e - 2;
                let mut n = TNode::new(NodeKind::Comment, first..e);
                n.open = std::iter::once(first..first + 2).collect();
                n.close = std::iter::once(cs..e).collect();
                n.content = first + 2..cs;
                return Some((n, j - i + 1));
            }
        }
        self.no_comment_end.set(Some((first, limit)));
        self.unclosed.set(true);
        None
    }

    fn html_block(&self, lines: &[Line], i: usize, first: usize) -> Option<(TNode, usize)> {
        let l = lines[i];
        let b = self.bytes;
        if self.text[first..l.end].starts_with("<!--") {
            for (j, lj) in lines.iter().enumerate().skip(i) {
                let from = if j == i { first + 4 } else { lj.start };
                if self.text[from..lj.end].contains("-->") {
                    let end = self.trimmed_end(lj.start, lj.end).max(first);
                    return Some((TNode::new(NodeKind::HtmlBlock, first..end), j - i + 1));
                }
            }
            self.unclosed.set(true);
            let last = lines.len() - 1;
            let end = self
                .trimmed_end(lines[last].start, lines[last].end)
                .max(first);
            return Some((TNode::new(NodeKind::HtmlBlock, first..end), lines.len() - i));
        }
        let rest = &b[first..l.end];
        let mut k = 1;
        if k < rest.len() && rest[k] == b'/' {
            k += 1;
        }
        if k >= rest.len() || !rest[k].is_ascii_alphabetic() {
            return None;
        }
        while k < rest.len() && (rest[k].is_ascii_alphanumeric() || rest[k] == b'-') {
            k += 1;
        }
        if k < rest.len() && !(is_ws(rest[k]) || rest[k] == b'>' || rest[k] == b'/') {
            return None;
        }
        let mut j = i;
        while j + 1 < lines.len() && !self.blank(&lines[j + 1]) {
            j += 1;
        }
        let end = self.trimmed_end(lines[j].start, lines[j].end).max(first);
        Some((TNode::new(NodeKind::HtmlBlock, first..end), j - i + 1))
    }

    // ---- quotes and callouts --------------------------------------------------------------

    fn callout_header(&self, l: &Line) -> Option<(ByteRange, Fold, Option<ByteRange>)> {
        let b = self.bytes;
        let mut k = l.start;
        while k < l.end && is_ws(b[k]) {
            k += 1;
        }
        if !(k + 1 < l.end && b[k] == b'[' && b[k + 1] == b'!') {
            return None;
        }
        let ts = k + 2;
        let mut te = ts;
        while te < l.end && (b[te].is_ascii_alphanumeric() || b[te] == b'-' || b[te] == b'_') {
            te += 1;
        }
        if te == ts || te >= l.end || b[te] != b']' {
            return None;
        }
        let mut after = te + 1;
        let fold = if after < l.end && b[after] == b'+' {
            after += 1;
            Fold::Open
        } else if after < l.end && b[after] == b'-' {
            after += 1;
            Fold::Closed
        } else {
            Fold::None
        };
        if after < l.end && !is_ws(b[after]) {
            return None;
        }
        let mut t_start = after;
        while t_start < l.end && is_ws(b[t_start]) {
            t_start += 1;
        }
        let t_end = self.trimmed_end(t_start, l.end);
        let title = if t_start < t_end {
            Some(t_start..t_end)
        } else {
            None
        };
        Some((ts..te, fold, title))
    }

    fn quote(&self, lines: &[Line], i: usize, depth: usize) -> (TNode, usize) {
        let mut inner: Vec<Line> = Vec::new();
        let mut marker: ByteRange = 0..0;
        let mut quote_start = 0;
        let mut j = i;
        while j < lines.len() {
            let l = lines[j];
            let (cols, f) = self.indent(&l);
            if cols < 4 && f < l.end && self.bytes[f] == b'>' {
                let mut s = f + 1;
                if s < l.end && self.bytes[s] == b' ' {
                    s += 1;
                }
                if j == i {
                    marker = f..s;
                    quote_start = f;
                }
                inner.push(Line {
                    start: s,
                    end: l.end,
                    next: l.next,
                });
                j += 1;
            } else {
                break;
            }
        }
        let last_end = inner.last().map(|l| l.end).unwrap_or(marker.end);
        let range_end = last_end.max(marker.end);
        let header = self.callout_header(&inner[0]);
        let mut n;
        if let Some((callout_type, fold, title)) = header {
            n = TNode::new(NodeKind::Callout, quote_start..range_end);
            n.attrs = Attrs::Callout {
                callout_type,
                fold,
                title,
            };
            n.children = self.parse_blocks(&inner[1..], depth + 1, false);
        } else {
            n = TNode::new(NodeKind::BlockQuote, quote_start..range_end);
            n.children = self.parse_blocks(&inner, depth + 1, false);
        }
        n.content = marker.end..range_end;
        n.open = vec![marker];
        (n, j - i)
    }

    // ---- lists ----------------------------------------------------------------------------

    fn list_marker(&self, l: &Line) -> Option<Marker> {
        let b = self.bytes;
        let (cols, f) = self.indent(l);
        if cols >= 4 || f >= l.end {
            return None;
        }
        let c = b[f];
        let (ordered, number, marker_end, delim) = if c == b'-' || c == b'*' || c == b'+' {
            (false, None, f + 1, c)
        } else if c.is_ascii_digit() {
            let mut k = f;
            while k < l.end && b[k].is_ascii_digit() {
                k += 1;
            }
            if k - f > 9 || k >= l.end || (b[k] != b'.' && b[k] != b')') {
                return None;
            }
            (true, self.text[f..k].parse::<u64>().ok(), k + 1, b[k])
        } else {
            return None;
        };
        if marker_end < l.end && !is_ws(b[marker_end]) {
            return None;
        }
        let mut k = marker_end;
        let mut spaces = 0usize;
        while k < l.end && is_ws(b[k]) {
            spaces += if b[k] == b'\t' { 4 - spaces % 4 } else { 1 };
            k += 1;
        }
        let width = marker_end - f;
        let (content_start, content_cols, empty) = if k >= l.end {
            (marker_end, cols + width + 1, true)
        } else if spaces >= 5 {
            (marker_end + 1, cols + width + 1, false)
        } else {
            (k, cols + width + spaces, false)
        };
        Some(Marker {
            marker_start: f,
            marker_end,
            content_start,
            content_cols,
            ordered,
            number,
            delim,
            empty,
        })
    }

    fn checkbox(&self, start: usize, end: usize) -> Option<(ByteRange, char, usize)> {
        let b = self.bytes;
        if start >= end || b[start] != b'[' {
            return None;
        }
        let ch = self.text[start + 1..end].chars().next()?;
        if ch == ']' {
            return None;
        }
        let close = start + 1 + ch.len_utf8();
        if close >= end || b[close] != b']' {
            return None;
        }
        let after_box = close + 1;
        if after_box < end && !is_ws(b[after_box]) {
            return None;
        }
        let mut a = after_box;
        while a < end && is_ws(b[a]) {
            a += 1;
        }
        Some((start..after_box, ch, a))
    }

    fn list(&self, lines: &[Line], i: usize, depth: usize) -> Option<(TNode, usize)> {
        let first_marker = self.list_marker(&lines[i])?;
        let mut items: Vec<TNode> = Vec::new();
        let mut j = i;
        let mut m = first_marker;
        loop {
            let (item, used_end) = self.list_item(lines, j, &m, depth);
            items.push(item);
            let mut k = used_end;
            while k < lines.len() && self.blank(&lines[k]) {
                k += 1;
            }
            if k < lines.len()
                && !self.is_thematic(&lines[k])
                && let Some(next) = self.list_marker(&lines[k])
                && next.ordered == first_marker.ordered
                && next.delim == first_marker.delim
            {
                j = k;
                m = next;
                continue;
            }
            j = used_end;
            break;
        }
        let start = items[0].range.start;
        let end = items[items.len() - 1].range.end;
        let mut n = TNode::new(NodeKind::List, start..end);
        n.children = items;
        Some((n, j - i))
    }

    fn list_item(&self, lines: &[Line], j: usize, m: &Marker, depth: usize) -> (TNode, usize) {
        let first = lines[j];
        let mut task: Option<(ByteRange, char)> = None;
        let mut first_start = m.content_start;
        if !m.empty
            && let Some((range, ch, after)) = self.checkbox(m.content_start, first.end)
        {
            task = Some((range, ch));
            first_start = after;
        }
        let mut inner: Vec<Line> = vec![Line {
            start: first_start.min(first.end),
            end: first.end,
            next: first.next,
        }];
        let mut item_end = self.trimmed_end(m.marker_end, first.end);
        let mut k = j + 1;
        while k < lines.len() {
            let l = lines[k];
            if self.blank(&l) {
                if m.empty && k == j + 1 {
                    break;
                }
                let mut n = k + 1;
                while n < lines.len() && self.blank(&lines[n]) {
                    n += 1;
                }
                if n < lines.len() && self.strip_cols(&lines[n], m.content_cols).is_some() {
                    for blank in &lines[k..n] {
                        inner.push(Line {
                            start: blank.end,
                            end: blank.end,
                            next: blank.next,
                        });
                    }
                    k = n;
                    continue;
                }
                break;
            }
            match self.strip_cols(&l, m.content_cols) {
                Some(s) => {
                    inner.push(Line {
                        start: s,
                        end: l.end,
                        next: l.next,
                    });
                    item_end = self.trimmed_end(s, l.end).max(item_end);
                    k += 1;
                }
                None => break,
            }
        }
        let mut children: Vec<TNode> = Vec::new();
        if let Some((range, ch)) = task {
            let mut cb = TNode::new(NodeKind::TaskCheckbox, range.clone());
            cb.attrs = Attrs::TaskCheckbox { status: ch };
            let glyph = match ch {
                ' ' => "\u{2610}",
                'x' | 'X' => "\u{2611}",
                _ => "\u{25D0}",
            };
            cb.subst = Some(Substitution {
                marker: range,
                text: glyph.to_string(),
            });
            children.push(cb);
        }
        children.extend(self.parse_blocks(&inner, depth + 1, false));
        let mut n = TNode::new(NodeKind::ListItem, m.marker_start..item_end);
        n.content = m.content_start.min(item_end)..item_end;
        n.open = std::iter::once(m.marker_start..m.content_start.min(item_end)).collect();
        if !m.ordered {
            n.subst = Some(Substitution {
                marker: m.marker_start..m.marker_end,
                text: "\u{2022}".to_string(),
            });
        }
        n.attrs = Attrs::ListItem {
            ordered: m.ordered,
            number: m.number,
        };
        n.children = children;
        (n, k)
    }

    // ---- brackets at the start of a line --------------------------------------------------

    fn bracket_block(
        &self,
        lines: &[Line],
        i: usize,
        first: usize,
        depth: usize,
    ) -> Option<(TNode, usize)> {
        let l = lines[i];
        let t = &self.text[first..l.end];
        let trimmed = t.trim_end();
        if trimmed.eq_ignore_ascii_case("[TOC]") {
            return Some((
                TNode::new(NodeKind::TocMarker, first..first + trimmed.len()),
                1,
            ));
        }
        if let Some(res) = self.footnote_def(lines, i, first, depth) {
            return Some(res);
        }
        if link_ref_label(t).is_some() {
            return Some((
                TNode::new(
                    NodeKind::LinkReferenceDefinition,
                    first..first + trimmed.len(),
                ),
                1,
            ));
        }
        None
    }

    fn footnote_def(
        &self,
        lines: &[Line],
        i: usize,
        first: usize,
        depth: usize,
    ) -> Option<(TNode, usize)> {
        let b = self.bytes;
        let l = lines[i];
        if first + 2 >= l.end || b[first] != b'[' || b[first + 1] != b'^' {
            return None;
        }
        let mut k = first + 2;
        while k < l.end && b[k] != b']' && !is_ws(b[k]) {
            k += 1;
        }
        if k == first + 2 || k >= l.end || b[k] != b']' || k + 1 >= l.end || b[k + 1] != b':' {
            return None;
        }
        let label = first + 2..k;
        let mut cs = k + 2;
        while cs < l.end && is_ws(b[cs]) {
            cs += 1;
        }
        let mut end_pos = self.trimmed_end(k + 2, l.end);
        let mut inner = vec![Line {
            start: cs.min(l.end),
            end: l.end,
            next: l.next,
        }];
        let mut n = i + 1;
        while n < lines.len() {
            let ln = lines[n];
            if self.blank(&ln) {
                let mut q = n + 1;
                while q < lines.len() && self.blank(&lines[q]) {
                    q += 1;
                }
                if q < lines.len() && self.indent(&lines[q]).0 >= 4 {
                    for blank in &lines[n..q] {
                        inner.push(Line {
                            start: blank.end,
                            end: blank.end,
                            next: blank.next,
                        });
                    }
                    n = q;
                    continue;
                }
                break;
            }
            if self.indent(&ln).0 < 2 {
                break;
            }
            let s = self.strip_up_to(&ln, 4);
            inner.push(Line {
                start: s,
                end: ln.end,
                next: ln.next,
            });
            end_pos = self.trimmed_end(s, ln.end).max(end_pos);
            n += 1;
        }
        let content_start = cs.min(end_pos);
        let mut node = TNode::new(NodeKind::FootnoteDefinition, first..end_pos);
        node.open = std::iter::once(first..content_start).collect();
        node.content = content_start..end_pos;
        node.attrs = Attrs::Footnote { label };
        node.children = self.parse_blocks(&inner, depth + 1, false);
        Some((node, n - i))
    }

    // ---- tables ---------------------------------------------------------------------------

    fn split_cells(&self, l: &Line) -> Vec<ByteRange> {
        let b = self.bytes;
        let mut s = l.start;
        while s < l.end && is_ws(b[s]) {
            s += 1;
        }
        let e = self.trimmed_end(s, l.end);
        if s < e && b[s] == b'|' {
            s += 1;
        }
        let mut cells = Vec::new();
        let mut cell_start = s;
        let mut k = s;
        while k < e {
            if b[k] == b'\\' {
                k += 2;
                continue;
            }
            if b[k] == b'|' {
                cells.push(self.trim_range(cell_start, k));
                cell_start = k + 1;
            }
            k += 1;
        }
        if cell_start < e {
            cells.push(self.trim_range(cell_start, e));
        }
        cells
    }

    fn table(&self, lines: &[Line], i: usize) -> Option<(TNode, usize)> {
        if i + 1 >= lines.len() {
            return None;
        }
        let header = lines[i];
        let delim = lines[i + 1];
        if !self.bytes[header.start..header.end].contains(&b'|')
            || !self.bytes[delim.start..delim.end].contains(&b'|')
        {
            return None;
        }
        let header_cells = self.split_cells(&header);
        let delim_cells = self.split_cells(&delim);
        if header_cells.is_empty() || delim_cells.len() != header_cells.len() {
            return None;
        }
        let mut alignments = Vec::new();
        for r in &delim_cells {
            let s = &self.text[r.clone()];
            let left = s.starts_with(':');
            let right = s.ends_with(':');
            let core = s.trim_matches(':');
            if core.is_empty() || !core.bytes().all(|c| c == b'-') {
                return None;
            }
            alignments.push(match (left, right) {
                (true, true) => Alignment::Center,
                (true, false) => Alignment::Left,
                (false, true) => Alignment::Right,
                (false, false) => Alignment::None,
            });
        }
        let mut rows: Vec<(Line, Vec<ByteRange>)> = vec![(header, header_cells)];
        let mut j = i + 2;
        while j < lines.len() {
            let l = lines[j];
            if self.blank(&l) {
                break;
            }
            let (cols, f) = self.indent(&l);
            if cols < 4 && (self.bytes[f] == b'>' || self.fence_start(f, &l)) {
                break;
            }
            if cols < 4 && self.bytes[f] == b'#' && self.atx(&l, f).is_some() {
                break;
            }
            let cells = self.split_cells(&l);
            rows.push((l, cells));
            j += 1;
        }
        let mut row_nodes: Vec<TNode> = Vec::new();
        let mut all_cells: Vec<Vec<ByteRange>> = Vec::new();
        for (l, cells) in &rows {
            let rs = self.indent(l).1;
            let re = self.trimmed_end(rs, l.end);
            let mut row = TNode::new(NodeKind::TableRow, rs..re);
            for r in cells {
                let mut cell = TNode::new(NodeKind::TableCell, r.clone());
                cell.children = self.inline(&[(r.start, r.end)]);
                row.children.push(cell);
            }
            row_nodes.push(row);
            all_cells.push(cells.clone());
        }
        let start = row_nodes[0].range.start;
        let end = row_nodes[row_nodes.len() - 1].range.end;
        let mut n = TNode::new(NodeKind::Table, start..end);
        n.attrs = Attrs::Table(TableAttrs {
            columns: delim_cells.len(),
            rows: rows.len(),
            alignments,
            cells: all_cells,
        });
        n.children = row_nodes;
        Some((n, j - i))
    }

    // ---- paragraphs -----------------------------------------------------------------------

    fn interrupts(&self, f: usize, l: &Line) -> bool {
        if f >= l.end {
            return false;
        }
        let b = self.bytes;
        let c = b[f];
        if c == b'#' && self.atx(l, f).is_some() {
            return true;
        }
        if self.fence_start(f, l) || c == b'>' || self.is_thematic(l) {
            return true;
        }
        if let Some(m) = self.list_marker(l)
            && !m.empty
            && (!m.ordered || m.number == Some(1))
        {
            return true;
        }
        c == b'$' && f + 1 < l.end && b[f + 1] == b'$' && self.trimmed_end(f, l.end) == f + 2
    }

    fn paragraph(&self, lines: &[Line], i: usize) -> (TNode, usize) {
        let first_line = lines[i];
        let first_start = self.indent(&first_line).1;
        let mut segs: Vec<(usize, usize)> = vec![(first_start, first_line.end)];
        let mut j = i + 1;
        let mut setext: Option<(usize, ByteRange)> = None;
        while j < lines.len() {
            let l = lines[j];
            if self.blank(&l) {
                break;
            }
            let (cols, f) = self.indent(&l);
            if cols < 4 {
                if let Some(level) = self.setext_underline(f, &l) {
                    setext = Some((level, f..self.trimmed_end(f, l.end)));
                    j += 1;
                    break;
                }
                // A comment of several lines and a table need no blank line above them, as in the editor
                // and in GitHub's rules (E16). The comment must not be missed: its text would be printed.
                if self.interrupts(f, &l)
                    || self.comment_block(lines, j, f).is_some()
                    || self.table(lines, j).is_some()
                {
                    break;
                }
            }
            segs.push((f, l.end));
            j += 1;
        }
        let last = segs.len() - 1;
        segs[last].1 = self.trimmed_end(segs[last].0, segs[last].1);
        let start = segs[0].0;
        let end = segs[last].1;
        let children = self.inline(&segs);
        if let Some((level, underline)) = setext {
            let mut n = TNode::new(NodeKind::Heading, start..underline.end);
            n.content = start..end;
            n.close = vec![underline];
            n.attrs = Attrs::Heading {
                level: level as u8,
                setext: true,
            };
            n.children = children;
            return (n, j - i);
        }
        let mut n = TNode::new(NodeKind::Paragraph, start..end);
        n.children = children;
        (n, j - i)
    }
}
