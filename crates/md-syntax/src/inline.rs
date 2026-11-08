//! The inline parser.
//!
//! A paragraph can span several lines of a container (`> a` / `> b`). The inline text of such a
//! paragraph is built as one virtual buffer: the line contents joined by `\n`, with tables that map
//! every position of the buffer back to the original text. Nodes are created in buffer coordinates
//! and converted to original byte ranges when they are made.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::contract::{Attrs, ByteRange, NodeKind, WikiTarget};
use crate::tree::TNode;
use crate::util::{char_len, normalize_label};

/// Inline nesting deeper than this is kept as plain text.
const MAX_INLINE_DEPTH: usize = 16;

/// Parse the inline content of the given segments of `text` (each a `(start, end)` byte range of
/// one line). Returns the inline nodes with ranges in `text`.
pub(crate) fn parse_segments(
    text: &str,
    segs: &[(usize, usize)],
    defs: &HashSet<String>,
) -> Vec<TNode> {
    let segs: Vec<(usize, usize)> = segs.iter().copied().filter(|s| s.0 < s.1).collect();
    if segs.is_empty() {
        return Vec::new();
    }
    let mut buf = String::new();
    let mut starts: Vec<usize> = Vec::new();
    let mut ends: Vec<usize> = vec![segs[0].0];
    for (k, &(s, e)) in segs.iter().enumerate() {
        if k > 0 {
            let prev_end = segs[k - 1].1;
            buf.push('\n');
            starts.push(prev_end);
            ends.push(prev_end);
        }
        buf.push_str(&text[s..e]);
        for off in 0..(e - s) {
            starts.push(s + off);
            ends.push(s + off + 1);
        }
    }
    starts.push(segs[segs.len() - 1].1);
    let ctx = Inline {
        buf: &buf,
        b: buf.as_bytes(),
        starts,
        ends,
        defs,
        memo: RefCell::new(HashMap::new()),
    };
    ctx.parse(0, buf.len(), 0)
}

struct Inline<'a> {
    buf: &'a str,
    b: &'a [u8],
    starts: Vec<usize>,
    ends: Vec<usize>,
    defs: &'a HashSet<String>,
    /// Result of `find_delim` by `(position, limit)`: marker length and closer position.
    memo: RefCell<HashMap<(usize, usize), DelimMemo>>,
}

/// The pieces of a link that depend on how it is written.
struct LinkParts {
    destination: Option<ByteRange>,
    title: Option<ByteRange>,
    reference: Option<ByteRange>,
}

/// Destination, title and the position after the closing parenthesis, in buffer coordinates.
/// A remembered `find_delim` answer: the marker length and the closer position, or `None` when there is no closer.
type DelimMemo = Option<(usize, usize)>;

type DestParse = (Option<(usize, usize)>, Option<(usize, usize)>, usize);

fn is_autolink_inner(s: &str) -> bool {
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return false;
    }
    if let Some(colon) = s.find(':') {
        let scheme = &s[..colon];
        let ok_scheme = scheme.len() >= 2
            && scheme.len() <= 32
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'.' || c == b'-');
        return ok_scheme && colon + 1 < s.len();
    }
    match s.find('@') {
        Some(at) => at > 0 && at + 1 < s.len(),
        None => false,
    }
}

fn is_html_tag(s: &str) -> bool {
    let s = s.strip_prefix('/').unwrap_or(s);
    let b = s.as_bytes();
    if b.is_empty() || !b[0].is_ascii_alphabetic() {
        return false;
    }
    let mut k = 0;
    while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'-') {
        k += 1;
    }
    k == b.len() || b[k] == b' ' || b[k] == b'\t' || b[k] == b'/' || b[k] == b'\n'
}

impl Inline<'_> {
    /// The original range of buffer range `a..z`.
    fn r(&self, a: usize, z: usize) -> ByteRange {
        let s = self.starts[a];
        let e = if z > a { self.ends[z].max(s) } else { s };
        s..e
    }

    fn prev_char(&self, i: usize) -> Option<char> {
        self.buf[..i].chars().next_back()
    }

    fn char_at(&self, i: usize) -> Option<char> {
        if i >= self.buf.len() {
            return None;
        }
        self.buf[i..].chars().next()
    }

    fn push_text(&self, out: &mut Vec<TNode>, a: usize, z: usize) {
        if a < z {
            let rg = self.r(a, z);
            if rg.start < rg.end {
                out.push(TNode::new(NodeKind::Text, rg));
            }
        }
    }

    fn parse(&self, lo: usize, hi: usize, depth: usize) -> Vec<TNode> {
        let mut out: Vec<TNode> = Vec::new();
        if lo >= hi {
            return out;
        }
        if depth > MAX_INLINE_DEPTH {
            self.push_text(&mut out, lo, hi);
            return out;
        }
        let b = self.b;
        let mut text_start = lo;
        let mut i = lo;
        while i < hi {
            let c = b[i];
            let attempt: Option<(TNode, usize)> = match c {
                b'\\' => self.escape(i, hi),
                b'`' => self.code_span(i, hi),
                b'%' => self.comment(i, hi),
                b'$' => self.math(i, hi),
                b'!' => self.bang(i, hi, depth),
                b'[' => self.bracket(i, hi, depth),
                b'^' => self.caret(i, hi, depth),
                b'*' | b'_' | b'~' | b'=' => self.delim_node(i, hi, depth),
                b'#' => self.tag(i, hi),
                b'<' => self.angle(i, hi),
                b'h' => self.bare_url(i, hi),
                b'&' => self.entity(i, hi),
                b' ' => self.hard_break(i, hi),
                _ => None,
            };
            match attempt {
                Some((node, next)) => {
                    self.push_text(&mut out, text_start, i);
                    out.push(node);
                    i = next;
                    text_start = i;
                }
                None => i += self.skip_len(i, hi),
            }
        }
        self.push_text(&mut out, text_start, hi);
        out
    }

    /// How far to advance after a failed construct at `i`: whole runs of the same marker.
    fn skip_len(&self, i: usize, hi: usize) -> usize {
        let c = self.b[i];
        match c {
            b'`' | b' ' | b'*' | b'_' | b'~' | b'=' => {
                let mut k = i;
                while k < hi && self.b[k] == c {
                    k += 1;
                }
                k - i
            }
            _ => char_len(c),
        }
    }

    // ---- escapes, code, comments, math ----------------------------------------------------

    fn escape(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        if i + 1 >= hi {
            return None;
        }
        let n = self.b[i + 1];
        if n == b'\n' {
            return Some((TNode::new(NodeKind::HardBreak, self.r(i, i + 1)), i + 1));
        }
        if n.is_ascii_punctuation() {
            let mut node = TNode::new(NodeKind::Escape, self.r(i, i + 2));
            node.open = vec![self.r(i, i + 1)];
            node.content = self.r(i + 1, i + 2);
            return Some((node, i + 2));
        }
        None
    }

    fn code_span(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let b = self.b;
        let mut n = 0;
        while i + n < hi && b[i + n] == b'`' {
            n += 1;
        }
        let mut j = i + n;
        while j < hi {
            if b[j] == b'`' {
                let mut m = 0;
                while j + m < hi && b[j + m] == b'`' {
                    m += 1;
                }
                if m == n {
                    let mut node = TNode::new(NodeKind::InlineCode, self.r(i, j + m));
                    node.open = vec![self.r(i, i + n)];
                    node.close = vec![self.r(j, j + m)];
                    node.content = self.r(i + n, j);
                    return Some((node, j + m));
                }
                j += m;
            } else {
                j += 1;
            }
        }
        None
    }

    fn comment(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        if !(i + 1 < hi && self.b[i + 1] == b'%') {
            return None;
        }
        let p = self.buf[i + 2..hi].find("%%")?;
        let close = i + 2 + p;
        let mut node = TNode::new(NodeKind::Comment, self.r(i, close + 2));
        node.open = vec![self.r(i, i + 2)];
        node.close = vec![self.r(close, close + 2)];
        node.content = self.r(i + 2, close);
        Some((node, close + 2))
    }

    fn math(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let b = self.b;
        if i + 1 < hi && b[i + 1] == b'$' {
            let p = self.buf[i + 2..hi].find("$$")?;
            let close = i + 2 + p;
            if close == i + 2 {
                return None;
            }
            let mut node = TNode::new(NodeKind::InlineMath, self.r(i, close + 2));
            node.open = vec![self.r(i, i + 2)];
            node.close = vec![self.r(close, close + 2)];
            node.content = self.r(i + 2, close);
            return Some((node, close + 2));
        }
        if i + 1 >= hi {
            return None;
        }
        let next = self.char_at(i + 1)?;
        if next.is_whitespace() {
            return None;
        }
        let mut j = i + 1;
        while j < hi {
            match b[j] {
                b'\\' => {
                    j += 2;
                    continue;
                }
                b'$' => {
                    let prev_ws = self.prev_char(j).is_some_and(char::is_whitespace);
                    let next_digit = j + 1 < b.len() && b[j + 1].is_ascii_digit();
                    if j > i + 1 && !prev_ws && !next_digit {
                        let mut node = TNode::new(NodeKind::InlineMath, self.r(i, j + 1));
                        node.open = vec![self.r(i, i + 1)];
                        node.close = vec![self.r(j, j + 1)];
                        node.content = self.r(i + 1, j);
                        return Some((node, j + 1));
                    }
                }
                _ => {}
            }
            j += 1;
        }
        None
    }

    // ---- brackets: wikilinks, embeds, footnotes, links, images ----------------------------

    fn bang(&self, i: usize, hi: usize, depth: usize) -> Option<(TNode, usize)> {
        if i + 1 < hi && self.b[i + 1] == b'[' {
            if i + 2 < hi && self.b[i + 2] == b'[' {
                return self.wiki(i, hi, true);
            }
            return self.link(i, hi, depth, true);
        }
        None
    }

    fn bracket(&self, i: usize, hi: usize, depth: usize) -> Option<(TNode, usize)> {
        if i + 1 < hi && self.b[i + 1] == b'[' {
            return self
                .wiki(i, hi, false)
                .or_else(|| self.link(i, hi, depth, false));
        }
        if i + 1 < hi && self.b[i + 1] == b'^' {
            return self
                .footnote_ref(i, hi)
                .or_else(|| self.link(i, hi, depth, false));
        }
        self.link(i, hi, depth, false)
    }

    fn wiki(&self, i: usize, hi: usize, embed: bool) -> Option<(TNode, usize)> {
        let open = if embed { 3 } else { 2 };
        let start = i + open;
        if start > hi {
            return None;
        }
        let p = self.buf[start..hi].find("]]")?;
        let close = start + p;
        let content = &self.buf[start..close];
        if content.is_empty() || content.contains('\n') || content.contains("[[") {
            return None;
        }
        let kind = if embed {
            NodeKind::Embed
        } else {
            NodeKind::Wikilink
        };
        let target = self.wiki_target(start, close);
        let mut node = TNode::new(kind, self.r(i, close + 2));
        node.open = vec![self.r(i, start)];
        node.close = vec![self.r(close, close + 2)];
        node.content = self.r(start, close);
        node.attrs = if embed {
            Attrs::Embed(target)
        } else {
            Attrs::Wikilink(target)
        };
        Some((node, close + 2))
    }

    fn wiki_target(&self, cs: usize, ce: usize) -> WikiTarget {
        let b = self.b;
        let pipe = self.buf[cs..ce].find('|').map(|p| cs + p);
        let head_end = pipe.unwrap_or(ce);
        let hash = self.buf[cs..head_end].find('#').map(|p| cs + p);
        // A backslash before the pipe (an escaped pipe inside a table) is not part of the text.
        let esc = |end: usize| -> usize {
            if pipe.is_some() && end == head_end && end > cs && b[end - 1] == b'\\' {
                end - 1
            } else {
                end
            }
        };
        let target = self.r(cs, esc(hash.unwrap_or(head_end)));
        let fragment = hash.map(|h| self.r(h + 1, esc(head_end).max(h + 1)));
        let alias = pipe.map(|p| self.r(p + 1, ce));
        WikiTarget {
            target,
            fragment,
            alias,
        }
    }

    fn footnote_ref(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let b = self.b;
        let mut k = i + 2;
        while k < hi && b[k] != b']' && !matches!(b[k], b' ' | b'\t' | b'\n' | b'[') {
            k += 1;
        }
        if k == i + 2 || k >= hi || b[k] != b']' {
            return None;
        }
        let mut node = TNode::new(NodeKind::FootnoteReference, self.r(i, k + 1));
        node.open = vec![self.r(i, i + 2)];
        node.close = vec![self.r(k, k + 1)];
        node.content = self.r(i + 2, k);
        node.attrs = Attrs::Footnote {
            label: self.r(i + 2, k),
        };
        Some((node, k + 1))
    }

    fn caret(&self, i: usize, hi: usize, depth: usize) -> Option<(TNode, usize)> {
        let b = self.b;
        if i + 1 < hi && b[i + 1] == b'[' {
            let mut nest = 1usize;
            let mut j = i + 2;
            let mut close: Option<usize> = None;
            while j < hi {
                match b[j] {
                    b'\\' => {
                        j += 2;
                        continue;
                    }
                    b'[' => nest += 1,
                    b']' => {
                        nest -= 1;
                        if nest == 0 {
                            close = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            let close = close?;
            let mut node = TNode::new(NodeKind::InlineFootnote, self.r(i, close + 1));
            node.open = vec![self.r(i, i + 2)];
            node.close = vec![self.r(close, close + 1)];
            node.content = self.r(i + 2, close);
            node.children = self.parse(i + 2, close, depth + 1);
            return Some((node, close + 1));
        }
        // A block id: `^id` at the end of a line, after white space or at the start.
        let prev_ok = match self.prev_char(i) {
            None => true,
            Some(c) => c.is_whitespace(),
        };
        if !prev_ok {
            return None;
        }
        let mut k = i + 1;
        while k < hi && (b[k].is_ascii_alphanumeric() || b[k] == b'-') {
            k += 1;
        }
        if k == i + 1 {
            return None;
        }
        let mut q = k;
        while q < b.len() && (b[q] == b' ' || b[q] == b'\t') {
            q += 1;
        }
        if q < b.len() && b[q] != b'\n' {
            return None;
        }
        let mut node = TNode::new(NodeKind::BlockId, self.r(i, k));
        node.open = vec![self.r(i, i + 1)];
        node.content = self.r(i + 1, k);
        node.attrs = Attrs::BlockId {
            id: self.r(i + 1, k),
        };
        Some((node, k))
    }

    fn parse_dest(&self, from: usize, hi: usize) -> Option<DestParse> {
        let b = self.b;
        let mut k = from;
        while k < hi && matches!(b[k], b' ' | b'\t' | b'\n') {
            k += 1;
        }
        let mut dest: Option<(usize, usize)> = None;
        if k < hi && b[k] == b'<' {
            let mut e = k + 1;
            while e < hi && b[e] != b'>' && b[e] != b'\n' {
                e += 1;
            }
            if e >= hi || b[e] != b'>' {
                return None;
            }
            dest = Some((k + 1, e));
            k = e + 1;
        } else {
            let s = k;
            let mut parens = 0i32;
            while k < hi {
                let c = b[k];
                if c == b'\\' {
                    k += 2;
                    continue;
                }
                if matches!(c, b' ' | b'\t' | b'\n') {
                    break;
                }
                if c == b'(' {
                    parens += 1;
                } else if c == b')' {
                    if parens == 0 {
                        break;
                    }
                    parens -= 1;
                }
                k += 1;
            }
            let k_end = k.min(hi);
            if k_end > s {
                dest = Some((s, k_end));
            }
            k = k_end;
        }
        while k < hi && matches!(b[k], b' ' | b'\t' | b'\n') {
            k += 1;
        }
        let mut title: Option<(usize, usize)> = None;
        if k < hi && (b[k] == b'"' || b[k] == b'\'' || b[k] == b'(') {
            let quote = if b[k] == b'(' { b')' } else { b[k] };
            let mut e = k + 1;
            while e < hi && b[e] != quote {
                if b[e] == b'\\' {
                    e += 1;
                }
                e += 1;
            }
            if e >= hi {
                return None;
            }
            title = Some((k + 1, e));
            k = e + 1;
            while k < hi && matches!(b[k], b' ' | b'\t' | b'\n') {
                k += 1;
            }
        }
        if k < hi && b[k] == b')' {
            Some((dest, title, k + 1))
        } else {
            None
        }
    }

    fn make_link(
        &self,
        i: usize,
        close: usize,
        end: usize,
        image: bool,
        parts: LinkParts,
        depth: usize,
    ) -> TNode {
        let open = if image { 2 } else { 1 };
        let kind = if image {
            NodeKind::Image
        } else {
            NodeKind::Link
        };
        let mut n = TNode::new(kind, self.r(i, end));
        n.open = vec![self.r(i, i + open)];
        n.close = vec![self.r(close, end)];
        n.content = self.r(i + open, close);
        if image {
            n.attrs = Attrs::Image {
                alt: self.r(i + open, close),
                destination: parts.destination,
            };
        } else {
            n.attrs = Attrs::Link {
                destination: parts.destination,
                title: parts.title,
                reference: parts.reference,
            };
            n.children = self.parse(i + open, close, depth + 1);
        }
        n
    }

    fn link(&self, i: usize, hi: usize, depth: usize, image: bool) -> Option<(TNode, usize)> {
        let b = self.b;
        let open = if image { 2 } else { 1 };
        let ts = i + open;
        if ts > hi {
            return None;
        }
        let mut nest = 1usize;
        let mut j = ts;
        let mut close: Option<usize> = None;
        while j < hi {
            match b[j] {
                b'\\' => {
                    j += 2;
                    continue;
                }
                b'`' => {
                    if let Some((_, n)) = self.code_span(j, hi) {
                        j = n;
                    } else {
                        let mut k = j;
                        while k < hi && b[k] == b'`' {
                            k += 1;
                        }
                        j = k;
                    }
                    continue;
                }
                b'[' => nest += 1,
                b']' => {
                    nest -= 1;
                    if nest == 0 {
                        close = Some(j);
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let close = close?;
        let after = close + 1;
        if after < hi
            && b[after] == b'('
            && let Some((dest, title, end)) = self.parse_dest(after + 1, hi)
        {
            let parts = LinkParts {
                destination: dest.map(|(a, z)| self.r(a, z)),
                title: title.map(|(a, z)| self.r(a, z)),
                reference: None,
            };
            return Some((self.make_link(i, close, end, image, parts, depth), end));
        }
        if after < hi
            && b[after] == b'['
            && let Some(rel) = self.buf[after + 1..hi].find(']')
        {
            let label_close = after + 1 + rel;
            let label_start = after + 1;
            let (key_a, key_z) = if label_close == label_start {
                (ts, close)
            } else {
                (label_start, label_close)
            };
            let key = normalize_label(&self.buf[key_a..key_z]);
            if !key.is_empty() && self.defs.contains(&key) {
                let end = label_close + 1;
                let parts = LinkParts {
                    destination: None,
                    title: None,
                    reference: Some(self.r(key_a, key_z)),
                };
                return Some((self.make_link(i, close, end, image, parts, depth), end));
            }
        }
        let key = normalize_label(&self.buf[ts..close]);
        if !key.is_empty() && self.defs.contains(&key) {
            let end = close + 1;
            let parts = LinkParts {
                destination: None,
                title: None,
                reference: Some(self.r(ts, close)),
            };
            return Some((self.make_link(i, close, end, image, parts, depth), end));
        }
        None
    }

    // ---- emphasis, strong, strikethrough, highlight ---------------------------------------

    fn delim_node(&self, i: usize, hi: usize, depth: usize) -> Option<(TNode, usize)> {
        let (m, close) = self.find_delim(i, hi)?;
        let c = self.b[i];
        let kind = match (c, m) {
            (b'*' | b'_', 1) => NodeKind::Emphasis,
            (b'*' | b'_', _) => NodeKind::Strong,
            (b'~', _) => NodeKind::Strikethrough,
            _ => NodeKind::Highlight,
        };
        let mut n = TNode::new(kind, self.r(i, close + m));
        n.open = vec![self.r(i, i + m)];
        n.close = vec![self.r(close, close + m)];
        n.content = self.r(i + m, close);
        n.children = self.parse(i + m, close, depth + 1);
        Some((n, close + m))
    }

    /// For a delimiter run at `i`: the marker length and the position of the matching closer.
    fn find_delim(&self, i: usize, hi: usize) -> Option<(usize, usize)> {
        if let Some(v) = self.memo.borrow().get(&(i, hi)) {
            return *v;
        }
        let v = self.find_delim_uncached(i, hi);
        self.memo.borrow_mut().insert((i, hi), v);
        v
    }

    fn find_delim_uncached(&self, i: usize, hi: usize) -> Option<(usize, usize)> {
        let b = self.b;
        let c = b[i];
        let mut n = 0;
        while i + n < hi && b[i + n] == c {
            n += 1;
        }
        let markers: Vec<usize> = match c {
            b'*' | b'_' => {
                if n >= 3 {
                    vec![2, 1]
                } else if n == 2 {
                    vec![2]
                } else {
                    vec![1]
                }
            }
            _ => {
                if n == 2 {
                    vec![2]
                } else {
                    Vec::new()
                }
            }
        };
        for m in markers {
            let p = i + m;
            if p >= hi {
                continue;
            }
            let Some(next) = self.char_at(p) else {
                continue;
            };
            if next.is_whitespace() {
                continue;
            }
            if c == b'_'
                && let Some(pc) = self.prev_char(i)
                && pc.is_alphanumeric()
            {
                continue;
            }
            if let Some(closer) = self.find_closer(hi, c, m, p) {
                return Some((m, closer));
            }
        }
        None
    }

    fn find_closer(&self, hi: usize, c: u8, m: usize, p: usize) -> Option<usize> {
        let b = self.b;
        let mut j = p;
        while j < hi {
            let cj = b[j];
            if cj == c {
                let mut rl = 0;
                while j + rl < hi && b[j + rl] == c {
                    rl += 1;
                }
                if rl >= m && j > p {
                    let prev_ws = match self.prev_char(j) {
                        None => true,
                        Some(pc) => pc.is_whitespace(),
                    };
                    let next_ok = if c == b'_' {
                        match self.char_at(j + m) {
                            Some(nc) => !nc.is_alphanumeric(),
                            None => true,
                        }
                    } else {
                        true
                    };
                    if !prev_ws && next_ok {
                        return Some(j);
                    }
                }
                if let Some((m2, closer2)) = self.find_delim(j, hi) {
                    j = closer2 + m2;
                    continue;
                }
                j += rl;
                continue;
            }
            if let Some(next) = self.skip_protected(j, hi) {
                j = next;
                continue;
            }
            j += char_len(cj);
        }
        None
    }

    /// If a construct that hides its content starts at `j`, the position after it.
    fn skip_protected(&self, j: usize, hi: usize) -> Option<usize> {
        match self.b[j] {
            b'`' => {
                if let Some((_, n)) = self.code_span(j, hi) {
                    Some(n)
                } else {
                    let mut k = j;
                    while k < hi && self.b[k] == b'`' {
                        k += 1;
                    }
                    Some(k)
                }
            }
            b'\\' => Some((j + 2).min(hi)),
            b'$' => self.math(j, hi).map(|(_, n)| n),
            b'%' => self.comment(j, hi).map(|(_, n)| n),
            b'[' => {
                if j + 1 < hi && self.b[j + 1] == b'[' {
                    self.wiki(j, hi, false).map(|(_, n)| n)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    // ---- tags, html, urls, entities, breaks -----------------------------------------------

    fn tag(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let prev_ok = match self.prev_char(i) {
            None => true,
            Some(c) => c.is_whitespace() || "*_~=([{\"'".contains(c),
        };
        if !prev_ok {
            return None;
        }
        let rest = &self.buf[i + 1..hi];
        let mut end = i + 1;
        for (off, ch) in rest.char_indices() {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '/' {
                end = i + 1 + off + ch.len_utf8();
            } else {
                break;
            }
        }
        while end > i + 1 && self.b[end - 1] == b'/' {
            end -= 1;
        }
        if end == i + 1 {
            return None;
        }
        if !self.buf[i + 1..end].chars().any(|ch| !ch.is_ascii_digit()) {
            return None;
        }
        let mut node = TNode::new(NodeKind::Tag, self.r(i, end));
        node.open = vec![self.r(i, i + 1)];
        node.content = self.r(i + 1, end);
        node.attrs = Attrs::Tag {
            name: self.r(i + 1, end),
        };
        Some((node, end))
    }

    fn angle(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        if i + 1 >= hi {
            return None;
        }
        let rest = &self.buf[i + 1..hi];
        if let Some(after) = rest.strip_prefix("!--") {
            let p = after.find("-->")?;
            let end = i + 1 + 3 + p + 3;
            return Some((TNode::new(NodeKind::InlineHtml, self.r(i, end)), end));
        }
        let gt = rest.find('>')?;
        let inner = &rest[..gt];
        if inner.contains('<') || inner.contains('\n') {
            return None;
        }
        let end = i + 1 + gt + 1;
        if is_autolink_inner(inner) {
            let mut node = TNode::new(NodeKind::Autolink, self.r(i, end));
            node.open = vec![self.r(i, i + 1)];
            node.close = vec![self.r(end - 1, end)];
            node.content = self.r(i + 1, end - 1);
            return Some((node, end));
        }
        if is_html_tag(inner) {
            return Some((TNode::new(NodeKind::InlineHtml, self.r(i, end)), end));
        }
        None
    }

    fn bare_url(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let rest = &self.buf[i..hi];
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            return None;
        };
        if let Some(pc) = self.prev_char(i)
            && pc.is_alphanumeric()
        {
            return None;
        }
        let mut end = i;
        for (off, ch) in rest.char_indices() {
            if ch.is_whitespace() || ch == '<' {
                break;
            }
            end = i + off + ch.len_utf8();
        }
        while end > i + scheme {
            let last = self.b[end - 1];
            let trim = match last {
                b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'"' | b'*' | b'_' | b'~' => true,
                b')' => {
                    let slice = &self.buf[i..end];
                    slice.matches(')').count() > slice.matches('(').count()
                }
                _ => false,
            };
            if trim {
                end -= 1;
            } else {
                break;
            }
        }
        if end <= i + scheme {
            return None;
        }
        Some((TNode::new(NodeKind::Autolink, self.r(i, end)), end))
    }

    fn entity(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let rest = &self.buf[i + 1..hi];
        let semi = rest.find(';')?;
        if semi == 0 || semi > 32 {
            return None;
        }
        let name = &rest[..semi];
        let ok = if let Some(num) = name.strip_prefix('#') {
            if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                !hex.is_empty() && hex.bytes().all(|c| c.is_ascii_hexdigit())
            } else {
                !num.is_empty() && num.bytes().all(|c| c.is_ascii_digit())
            }
        } else {
            name.bytes().all(|c| c.is_ascii_alphanumeric())
        };
        if !ok {
            return None;
        }
        let end = i + 1 + semi + 1;
        Some((TNode::new(NodeKind::Entity, self.r(i, end)), end))
    }

    fn hard_break(&self, i: usize, hi: usize) -> Option<(TNode, usize)> {
        let b = self.b;
        let mut k = i;
        while k < hi && b[k] == b' ' {
            k += 1;
        }
        if k - i >= 2 && k < hi && b[k] == b'\n' {
            return Some((TNode::new(NodeKind::HardBreak, self.r(i, k)), k));
        }
        None
    }
}
