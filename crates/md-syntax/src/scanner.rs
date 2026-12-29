//! The index-and-export tier: `scan` reads links, tags, headings, block ids, callouts and the
//! frontmatter properties of one note.
//!
//! The body is taken from the same parser as the editor tier, so the two tiers cannot disagree about
//! what is code, math, a comment or HTML (D3). The frontmatter is read by a small YAML reader that
//! keeps the exact line span of every key (5.8).

use crate::contract::{
    Attrs, BlockIdRef, ByteRange, CalloutRef, FrontmatterScan, HeadingRef, LinkFragment, LinkKind,
    LinkRef, Node, NodeId, NodeKind, NoteScan, ParseOptions, Property, PropertyValue,
    SyntaxSnapshot, TagRef, WikiTarget,
};
use crate::tree::build_nodes;
use crate::util::{is_ws, percent_decode};

/// Scan one note.
pub(crate) fn scan_note(text: &str) -> NoteScan {
    let nodes = build_nodes(text, &ParseOptions::default());
    let node_by_id = |id: NodeId| nodes.get(id.0 as usize);
    let mut scan = NoteScan::default();
    let mut frontmatter_tags: Vec<TagRef> = Vec::new();
    for n in &nodes {
        match n.kind {
            NodeKind::Frontmatter => {
                let (fm, links, tags) = scan_frontmatter(text, n);
                scan.links.extend(links);
                frontmatter_tags = tags;
                scan.frontmatter = Some(fm);
            }
            NodeKind::Heading => {
                if let Attrs::Heading { level, .. } = n.attrs {
                    scan.headings.push(HeadingRef {
                        level,
                        text: text[n.content_range.clone()].trim().to_string(),
                        plain: plain_heading_text(text, n, &node_by_id),
                        range: n.range.clone(),
                    });
                }
            }
            NodeKind::Wikilink => {
                if let Attrs::Wikilink(t) = &n.attrs {
                    scan.links
                        .push(wiki_link(text, n, LinkKind::Wikilink, t, false));
                }
            }
            NodeKind::Embed => {
                if let Attrs::Embed(t) = &n.attrs {
                    scan.links
                        .push(wiki_link(text, n, LinkKind::Embed, t, false));
                }
            }
            NodeKind::Link | NodeKind::Image => {
                if let Some(link) = markdown_link(text, n) {
                    scan.links.push(link);
                }
            }
            NodeKind::Tag => {
                if let Attrs::Tag { name } = &n.attrs {
                    scan.tags.push(TagRef {
                        range: n.range.clone(),
                        name: text[name.clone()].to_string(),
                        from_frontmatter: false,
                    });
                }
            }
            NodeKind::BlockId => {
                if let Attrs::BlockId { id } = &n.attrs {
                    scan.block_ids.push(BlockIdRef {
                        range: n.range.clone(),
                        id: text[id.clone()].to_string(),
                    });
                }
            }
            NodeKind::Callout => {
                if let Attrs::Callout {
                    callout_type,
                    fold,
                    title,
                } = &n.attrs
                {
                    scan.callouts.push(CalloutRef {
                        range: n.range.start..header_end(text, n),
                        callout_type: text[callout_type.clone()].to_lowercase(),
                        fold: *fold,
                        title: title.as_ref().map(|t| text[t.clone()].trim().to_string()),
                    });
                }
            }
            _ => {}
        }
    }
    scan.tags.extend(frontmatter_tags);
    scan
}

/// The headings of an already-parsed snapshot (Md 9b): the same [`HeadingRef`]s the scanner
/// builds in [`scan_note`], read from the editor tier's tree instead of a fresh parse, so a
/// caller that already holds a snapshot (the window, on every edit) need not parse the note
/// again. `text` is the text the snapshot describes; node ids are indexes into it.
pub fn headings_of_snapshot(text: &str, snapshot: &dyn SyntaxSnapshot) -> Vec<HeadingRef> {
    let node_by_id = |id: NodeId| Some(snapshot.node(id));
    let mut headings = Vec::new();
    for k in 0..snapshot.node_count() {
        let n = snapshot.node(NodeId(k as u32));
        if n.kind != NodeKind::Heading {
            continue;
        }
        if let Attrs::Heading { level, .. } = n.attrs {
            headings.push(HeadingRef {
                level,
                text: text[n.content_range.clone()].trim().to_string(),
                plain: plain_heading_text(text, n, &node_by_id),
                range: n.range.clone(),
            });
        }
    }
    headings
}

/// The rendered display text of a heading (Md 2): inline markers dropped, link/code/image/
/// wikilink text kept, escapes and entities decoded, comments and HTML tags dropped.
/// Display only — the heading's identity stays the raw [`HeadingRef::text`].
fn plain_heading_text<'n>(
    text: &str,
    heading: &Node,
    node: &(dyn Fn(NodeId) -> Option<&'n Node> + 'n),
) -> String {
    let mut out = String::new();
    for child in &heading.children {
        plain_node_text(text, node, *child, &mut out);
    }
    out.trim().to_string()
}

fn plain_node_text<'n>(
    text: &str,
    node: &(dyn Fn(NodeId) -> Option<&'n Node> + 'n),
    id: NodeId,
    out: &mut String,
) {
    let Some(n) = node(id) else {
        return;
    };
    match n.kind {
        // Content between the markers is exactly what a reader sees.
        NodeKind::Text
        | NodeKind::InlineCode
        | NodeKind::InlineMath
        | NodeKind::Autolink
        | NodeKind::Escape => out.push_str(&text[n.content_range.clone()]),
        NodeKind::Entity => out.push_str(&decode_entity(&text[n.content_range.clone()])),
        NodeKind::Comment | NodeKind::InlineHtml => {}
        NodeKind::HardBreak => out.push(' '),
        NodeKind::Image => {
            if !n.children.is_empty() {
                for child in &n.children {
                    plain_node_text(text, node, *child, out);
                }
            } else if let Attrs::Image { alt, .. } = &n.attrs {
                out.push_str(text[alt.clone()].trim());
            }
        }
        NodeKind::Wikilink | NodeKind::Embed => {
            let target = match &n.attrs {
                Attrs::Wikilink(t) | Attrs::Embed(t) => Some(t),
                _ => None,
            };
            if let Some(t) = target {
                let range = t.alias.as_ref().unwrap_or(&t.target);
                out.push_str(text[range.clone()].trim());
            }
        }
        // A tag or block id in a heading shows as written.
        NodeKind::Tag | NodeKind::BlockId => out.push_str(&text[n.range.clone()]),
        NodeKind::FootnoteReference => {
            if let Attrs::Footnote { label } = &n.attrs {
                out.push_str(&text[label.clone()]);
            }
        }
        // Emphasis, strong, strikethrough, highlight, links and inline footnotes show
        // their children's text; anything else recurses the same way.
        _ => {
            for child in &n.children {
                plain_node_text(text, node, *child, out);
            }
        }
    }
}

/// Decode one entity body (`&amp;`, `&#65;`, `&#x41;`) for display; an unknown named
/// entity stays as written. The named set mirrors the sanitizer's small table in
/// `blocks` — display text needs the common cases, not the full HTML name list.
fn decode_entity(raw: &str) -> String {
    let Some(body) = raw.strip_prefix('&').and_then(|s| s.strip_suffix(';')) else {
        return raw.to_string();
    };
    if let Some(num) = body.strip_prefix('#') {
        let value = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => num.parse::<u32>().ok(),
        };
        return value
            .and_then(char::from_u32)
            .map_or_else(|| raw.to_string(), |c| c.to_string());
    }
    let decoded = match body {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "middot" => '\u{b7}',
        "times" => '\u{d7}',
        "bull" => '\u{2022}',
        "deg" => '\u{b0}',
        _ => return raw.to_string(),
    };
    decoded.to_string()
}

/// The end of the first line of a node, without its line break.
fn header_end(text: &str, n: &Node) -> usize {
    let from = n.range.start;
    let mut end = text[from..]
        .find('\n')
        .map(|p| from + p)
        .unwrap_or(text.len());
    if end > from && text.as_bytes()[end - 1] == b'\r' {
        end -= 1;
    }
    end.min(n.range.end)
}

fn fragment_of(s: &str) -> LinkFragment {
    if let Some(block) = s.strip_prefix('^') {
        return LinkFragment::Block(block.to_string());
    }
    if let Some(page) = s.strip_prefix("page=")
        && let Ok(n) = page.parse::<u32>()
    {
        return LinkFragment::Page(n);
    }
    LinkFragment::Heading(s.split('#').map(|p| p.trim().to_string()).collect())
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn wiki_link(
    text: &str,
    n: &Node,
    kind: LinkKind,
    t: &WikiTarget,
    in_frontmatter: bool,
) -> LinkRef {
    LinkRef {
        range: n.range.clone(),
        kind,
        target: text[t.target.clone()].trim().to_string(),
        fragment: t
            .fragment
            .as_ref()
            .and_then(|r| non_empty(&text[r.clone()]))
            .map(|f| fragment_of(&f)),
        alias: t.alias.as_ref().and_then(|r| non_empty(&text[r.clone()])),
        in_frontmatter,
    }
}

/// Whether a destination is an external URL (`https:`, `mailto:`, ...).
fn is_external(dest: &str) -> bool {
    if dest.starts_with("//") {
        return true;
    }
    match dest.find(':') {
        Some(colon) => {
            colon >= 2
                && dest.as_bytes()[0].is_ascii_alphabetic()
                && dest[..colon]
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'.' || c == b'-')
        }
        None => false,
    }
}

fn markdown_link(text: &str, n: &Node) -> Option<LinkRef> {
    let (destination, alias_range) = match &n.attrs {
        Attrs::Link { destination, .. } => (destination.as_ref()?, n.content_range.clone()),
        Attrs::Image { alt, destination } => (destination.as_ref()?, alt.clone()),
        _ => return None,
    };
    let raw = &text[destination.clone()];
    if is_external(raw) {
        return None;
    }
    let (path, frag) = match raw.find('#') {
        Some(h) => (&raw[..h], Some(&raw[h + 1..])),
        None => (raw, None),
    };
    Some(LinkRef {
        range: n.range.clone(),
        kind: LinkKind::Markdown,
        target: percent_decode(path),
        fragment: frag
            .and_then(non_empty)
            .map(|f| fragment_of(&percent_decode(&f))),
        alias: non_empty(&text[alias_range]),
        in_frontmatter: false,
    })
}

// ---- frontmatter ------------------------------------------------------------------------------

/// A property with the individual items of its value (for tags).
struct RawProp {
    prop: Property,
    items: Vec<(String, ByteRange)>,
}

fn scan_frontmatter(text: &str, n: &Node) -> (FrontmatterScan, Vec<LinkRef>, Vec<TagRef>) {
    let content = n.content_range.clone();
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut pos = content.start;
    while pos < content.end {
        let nl = text[pos..content.end].find('\n').map(|p| pos + p);
        let (mut end, next) = match nl {
            Some(e) => (e, e + 1),
            None => (content.end, content.end),
        };
        if nl.is_some() && end > pos && text.as_bytes()[end - 1] == b'\r' {
            end -= 1;
        }
        lines.push((pos, end));
        pos = next;
    }
    let raw = parse_properties(text, &lines);
    let mut links = Vec::new();
    let mut tags = Vec::new();
    for rp in &raw {
        links.extend(frontmatter_links(text, &rp.prop.lines));
        let key = rp.prop.key.to_lowercase();
        if key == "tags" || key == "tag" {
            for (name, range) in &rp.items {
                let name = name.trim_start_matches('#');
                if !name.is_empty() {
                    tags.push(TagRef {
                        range: range.clone(),
                        name: name.to_string(),
                        from_frontmatter: true,
                    });
                }
            }
        }
    }
    let fm = FrontmatterScan {
        range: n.range.clone(),
        properties: raw.into_iter().map(|rp| rp.prop).collect(),
    };
    (fm, links, tags)
}

/// Wikilinks written inside a property value, found without the inline parser.
fn frontmatter_links(text: &str, range: &ByteRange) -> Vec<LinkRef> {
    let mut out = Vec::new();
    let region = &text[range.clone()];
    let mut from = 0;
    while let Some(p) = region[from..].find("[[") {
        let open = from + p;
        let Some(q) = region[open + 2..].find("]]") else {
            break;
        };
        let close = open + 2 + q;
        let content = &region[open + 2..close];
        if !content.is_empty() && !content.contains('\n') && !content.contains("[[") {
            let (head, alias) = match content.find('|') {
                Some(bar) => (&content[..bar], non_empty(&content[bar + 1..])),
                None => (content, None),
            };
            let head = head.trim_end_matches('\\');
            let (target, frag) = match head.find('#') {
                Some(h) => (&head[..h], Some(&head[h + 1..])),
                None => (head, None),
            };
            out.push(LinkRef {
                range: range.start + open..range.start + close + 2,
                kind: LinkKind::Wikilink,
                target: target.trim().to_string(),
                fragment: frag.and_then(non_empty).map(|f| fragment_of(&f)),
                alias,
                in_frontmatter: true,
            });
        }
        from = close + 2;
    }
    out
}

/// The end of a key and the start of its value for a line like `key: value`.
fn key_of(line: &str) -> Option<(usize, usize)> {
    let b = line.as_bytes();
    if b.is_empty() || is_ws(b[0]) || b[0] == b'#' {
        return None;
    }
    if b[0] == b'-' && (b.len() == 1 || b[1] == b' ') {
        return None;
    }
    for (i, &c) in b.iter().enumerate() {
        if c == b':' && (i + 1 == b.len() || b[i + 1] == b' ' || b[i + 1] == b'\t') {
            let key_end = line[..i].trim_end().len();
            if key_end == 0 {
                return None;
            }
            return Some((key_end, i + 1));
        }
    }
    None
}

/// A key line and the lines that belong to it.
struct Pending {
    line_start: usize,
    line_end: usize,
    key_end: usize,
    value_start: usize,
    cont: Vec<(usize, usize)>,
}

fn parse_properties(text: &str, lines: &[(usize, usize)]) -> Vec<RawProp> {
    let mut out: Vec<RawProp> = Vec::new();
    let mut current: Option<Pending> = None;
    for &(start, end) in lines {
        let line = &text[start..end];
        if let Some((key_end, value_off)) = key_of(line) {
            if let Some(p) = current.take() {
                out.push(finish_property(text, p));
            }
            current = Some(Pending {
                line_start: start,
                line_end: end,
                key_end: start + key_end,
                value_start: start + value_off,
                cont: Vec::new(),
            });
        } else if let Some(p) = current.as_mut()
            && !line.trim().is_empty()
        {
            p.cont.push((start, end));
        }
    }
    if let Some(p) = current.take() {
        out.push(finish_property(text, p));
    }
    out
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_string()
    }
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn is_datetime(s: &str) -> bool {
    let b = s.as_bytes();
    if !s.is_ascii() || (b.len() != 16 && b.len() != 19) {
        return false;
    }
    if !is_date(&s[..10]) || b[10] != b'T' || b[13] != b':' {
        return false;
    }
    if !(b[11].is_ascii_digit()
        && b[12].is_ascii_digit()
        && b[14].is_ascii_digit()
        && b[15].is_ascii_digit())
    {
        return false;
    }
    b.len() == 16 || (b[16] == b':' && b[17].is_ascii_digit() && b[18].is_ascii_digit())
}

fn parse_number(s: &str) -> Option<f64> {
    let body = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (body, None),
    };
    if int.is_empty() || !int.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(f) = frac
        && (f.is_empty() || !f.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    s.parse::<f64>().ok()
}

/// Split a flow list body on commas outside quotes and nested flow collections. Ranges are
/// absolute.
fn split_flow(text: &str, start: usize, end: usize) -> Vec<(String, ByteRange)> {
    let inner = &text[start..end];
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth = 0usize;
    let mut piece_start = 0usize;
    let mut chars = inner.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        match quote {
            Some('"') => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            }
            Some('\'') => {
                if ch == '\'' {
                    if matches!(chars.peek().copied(), Some((_, '\''))) {
                        chars.next();
                    } else {
                        quote = None;
                    }
                }
            }
            Some(_) => quote = None,
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '[' | '{' => depth += 1,
                ']' | '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    cuts.push((piece_start, idx));
                    piece_start = idx + 1;
                }
                _ => {}
            },
        }
    }
    cuts.push((piece_start, inner.len()));
    let mut out = Vec::new();
    for (a, z) in cuts {
        let piece = &inner[a..z];
        let lead = piece.len() - piece.trim_start().len();
        let t = piece.trim();
        if t.is_empty() {
            continue;
        }
        let abs = start + a + lead;
        out.push((unquote(t), abs..abs + t.len()));
    }
    out
}

/// Split plain text on commas, or on white space when there is no comma. Ranges are absolute.
fn split_plain(text: &str, start: usize, end: usize) -> Vec<(String, ByteRange)> {
    let inner = &text[start..end];
    if inner.contains(',') {
        return split_flow(text, start, end);
    }
    let mut out = Vec::new();
    let mut offset = 0;
    for piece in inner.split_whitespace() {
        let at = inner[offset..]
            .find(piece)
            .map(|p| offset + p)
            .unwrap_or(offset);
        out.push((piece.to_string(), start + at..start + at + piece.len()));
        offset = at + piece.len();
    }
    out
}

fn parse_scalar_property(raw: &str) -> PropertyValue {
    let t = raw.trim();
    if t.is_empty() {
        return PropertyValue::Text(String::new());
    }
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        return PropertyValue::Text(unquote(t));
    }
    if matches!(
        t.as_bytes()[0],
        b'{' | b'[' | b'|' | b'>' | b'&' | b'*' | b'!'
    ) {
        return PropertyValue::Other(t.to_string());
    }
    match t {
        "true" | "True" | "TRUE" => PropertyValue::Checkbox(true),
        "false" | "False" | "FALSE" => PropertyValue::Checkbox(false),
        v if is_date(v) => PropertyValue::Date(v.to_string()),
        v if is_datetime(v) => PropertyValue::DateTime(v.to_string()),
        v => match parse_number(v) {
            Some(n) => PropertyValue::Number(n),
            None => PropertyValue::Text(t.to_string()),
        },
    }
}

fn list_property(items: &[String], raws: &[PropertyValue]) -> PropertyValue {
    let all_text = raws.iter().all(|v| matches!(v, PropertyValue::Text(_)));
    if all_text {
        PropertyValue::List(items.to_vec())
    } else {
        PropertyValue::TypedList(raws.to_vec())
    }
}

fn finish_property(text: &str, p: Pending) -> RawProp {
    let key = text[p.line_start..p.key_end].to_string();
    let key_range = p.line_start..p.key_end;
    let mut vs = p.value_start;
    while vs < p.line_end && is_ws(text.as_bytes()[vs]) {
        vs += 1;
    }
    let ve = {
        let mut e = p.line_end;
        while e > vs && is_ws(text.as_bytes()[e - 1]) {
            e -= 1;
        }
        e
    };
    let last_end = p.cont.last().map(|c| c.1).unwrap_or(ve).max(ve);
    let lines = p.line_start..last_end;
    let value_text = &text[vs..ve];
    let raw_after_colon = || {
        text[p.value_start..last_end]
            .trim_start_matches(|c| c == '\r' || c == '\n')
            .trim_end()
            .to_string()
    };
    let mut items: Vec<(String, ByteRange)> = Vec::new();
    let value = if value_text.is_empty() {
        if p.cont.is_empty() {
            PropertyValue::Text(String::new())
        } else {
            let all_items = p.cont.iter().all(|&(s, e)| {
                let t = text[s..e].trim_start();
                t.starts_with("- ") || t == "-"
            });
            if all_items {
                let mut names = Vec::new();
                let mut raw_values = Vec::new();
                for &(s, e) in &p.cont {
                    let lead = text[s..e].len() - text[s..e].trim_start().len();
                    let mut is = s + lead + 1;
                    while is < e && is_ws(text.as_bytes()[is]) {
                        is += 1;
                    }
                    let mut ie = e;
                    while ie > is && is_ws(text.as_bytes()[ie - 1]) {
                        ie -= 1;
                    }
                    let name = unquote(&text[is..ie]);
                    names.push(name.clone());
                    raw_values.push(parse_scalar_property(&text[is..ie]));
                    items.push((name, is..ie));
                }
                list_property(&names, &raw_values)
            } else {
                PropertyValue::Other(raw_after_colon())
            }
        }
    } else if !p.cont.is_empty() {
        PropertyValue::Other(raw_after_colon())
    } else if value_text.starts_with('[')
        && value_text.ends_with(']')
        && !value_text.starts_with("[[")
    {
        items = split_flow(text, vs + 1, ve - 1);
        let names: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
        let raws: Vec<PropertyValue> = items
            .iter()
            .map(|(_, r)| parse_scalar_property(&text[r.clone()]))
            .collect();
        list_property(&names, &raws)
    } else if matches!(
        value_text.as_bytes()[0],
        b'{' | b'|' | b'>' | b'&' | b'*' | b'!'
    ) {
        PropertyValue::Other(raw_after_colon())
    } else if (value_text.starts_with('"') && value_text.ends_with('"') && value_text.len() >= 2)
        || (value_text.starts_with('\'') && value_text.ends_with('\'') && value_text.len() >= 2)
    {
        items = split_plain(text, vs, ve);
        PropertyValue::Text(unquote(value_text))
    } else {
        items = split_plain(text, vs, ve);
        match value_text {
            "true" | "True" | "TRUE" => PropertyValue::Checkbox(true),
            "false" | "False" | "FALSE" => PropertyValue::Checkbox(false),
            v if is_date(v) => PropertyValue::Date(v.to_string()),
            v if is_datetime(v) => PropertyValue::DateTime(v.to_string()),
            v => match parse_number(v) {
                Some(n) => PropertyValue::Number(n),
                None => PropertyValue::Text(v.to_string()),
            },
        }
    };
    RawProp {
        prop: Property {
            key,
            key_range,
            lines,
            value,
        },
        items,
    }
}
