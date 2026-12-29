//! A small, tolerant, allowlisted HTML label parser for draw.io `html=1` labels.
//!
//! It produces styled lines of text runs. Script/style content is dropped, event attributes,
//! links, images and external references are ignored, and the stored raw HTML is never modified.
//! No full CSS layout is attempted.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use crate::limits::{MAX_HTML_DEPTH, MAX_HTML_NODES, MAX_LABEL_BYTES};

/// Horizontal alignment of a label line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Safe inline styling of one text run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub sub: bool,
    pub sup: bool,
    pub color: Option<String>,
    pub font_size: Option<f64>,
    pub font_family: Option<String>,
}

/// A contiguous piece of text with uniform styling.
#[derive(Clone, Debug, PartialEq)]
pub struct HtmlRun {
    pub text: String,
    pub style: TextStyle,
}

/// One rendered line of an HTML label.
#[derive(Clone, Debug, PartialEq)]
pub struct HtmlLine {
    pub runs: Vec<HtmlRun>,
    pub align: Option<Align>,
    pub bullet: Option<String>,
    pub indent: usize,
}

/// Parsed HTML label.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HtmlLabel {
    pub lines: Vec<HtmlLine>,
}

#[derive(Clone, Debug)]
struct Frame {
    tag: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    sub: bool,
    sup: bool,
    color: Option<String>,
    font_size: Option<f64>,
    font_family: Option<String>,
    align: Option<Align>,
}

impl Frame {
    fn base() -> Self {
        Frame {
            tag: String::new(),
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            sub: false,
            sup: false,
            color: None,
            font_size: None,
            font_family: None,
            align: None,
        }
    }
}

struct Builder {
    lines: Vec<HtmlLine>,
    current: HtmlLine,
    frames: Vec<Frame>,
    list_depth: usize,
    ordered: Vec<bool>,
    counter: Vec<u32>,
    nodes: usize,
}

impl Builder {
    fn new() -> Self {
        Builder {
            lines: Vec::new(),
            current: HtmlLine {
                runs: Vec::new(),
                align: None,
                bullet: None,
                indent: 0,
            },
            frames: vec![Frame::base()],
            list_depth: 0,
            ordered: Vec::new(),
            counter: Vec::new(),
            nodes: 0,
        }
    }

    fn style(&self) -> TextStyle {
        let mut style = TextStyle::default();
        for frame in &self.frames {
            style.bold |= frame.bold;
            style.italic |= frame.italic;
            style.underline |= frame.underline;
            style.strike |= frame.strike;
            style.sub |= frame.sub;
            style.sup |= frame.sup;
            if frame.color.is_some() {
                style.color = frame.color.clone();
            }
            if frame.font_size.is_some() {
                style.font_size = frame.font_size;
            }
            if frame.font_family.is_some() {
                style.font_family = frame.font_family.clone();
            }
        }
        style
    }

    fn current_align(&self) -> Option<Align> {
        self.frames.iter().rev().find_map(|f| f.align)
    }

    fn dedupe_style(&mut self, style: &TextStyle) -> TextStyle {
        let mut out = style.clone();
        if out.bold && style.bold {
            // keep
        }
        // Inline frames were OR-ed above; that is the draw.io expectation for nested tags.
        if !style.sub {
            out.sub = false;
        }
        if !style.sup {
            out.sup = false;
        }
        if out.sub && out.sup {
            out.sub = false;
        }
        out
    }

    fn push_text(&mut self, raw: &str, style: &TextStyle) {
        if raw.is_empty() {
            return;
        }
        let style = self.dedupe_style(style);
        let text = decode_entities_once(raw);
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.current.runs.last_mut()
            && last.style == style
            && !text.contains('\n')
        {
            last.text.push_str(&text);
            return;
        }
        // Split embedded newlines in text.
        for (i, part) in text.split('\n').enumerate() {
            if i > 0 {
                self.break_line();
            }
            if part.is_empty() {
                continue;
            }
            self.current.runs.push(HtmlRun {
                text: part.to_string(),
                style: style.clone(),
            });
        }
    }

    fn break_line(&mut self) {
        let align = self.current_align();
        self.current.align = self.current.align.or(align);
        let done = std::mem::replace(
            &mut self.current,
            HtmlLine {
                runs: Vec::new(),
                align: None,
                bullet: None,
                indent: 0,
            },
        );
        self.lines.push(done);
    }

    fn finish(mut self) -> HtmlLabel {
        if !self.current.runs.is_empty() || !self.lines.is_empty() {
            self.lines.push(self.current);
        }
        let mut lines = self.lines;
        while lines
            .last()
            .is_some_and(|l| l.runs.is_empty() && l.bullet.is_none())
        {
            lines.pop();
        }
        while lines
            .first()
            .is_some_and(|l| l.runs.is_empty() && l.bullet.is_none())
        {
            lines.remove(0);
        }
        HtmlLabel { lines }
    }
}

impl HtmlLabel {
    /// Parse an HTML label, enforcing node/depth/input limits.
    pub fn parse(html: &str) -> Self {
        let html = if html.len() > MAX_LABEL_BYTES {
            &html[..floor_char_boundary(html, MAX_LABEL_BYTES)]
        } else {
            html
        };
        let mut builder = Builder::new();
        let bytes = html.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'<' {
                // Comment.
                if html[i..].starts_with("<!--") {
                    if let Some(end) = html[i + 4..].find("-->") {
                        i += 4 + end + 3;
                        continue;
                    }
                    break;
                }
                if let Some(close) = find_tag_end(html, i) {
                    let tag = &html[i + 1..close];
                    process_tag(tag, &mut builder);
                    i = close + 1;
                    if builder.nodes > MAX_HTML_NODES || builder.frames.len() > MAX_HTML_DEPTH {
                        break;
                    }
                    // Skip script/style bodies entirely.
                    let trimmed = tag.trim_start();
                    let lower = trimmed.to_ascii_lowercase();
                    if lower.starts_with("script") || lower.starts_with("style") {
                        let name = if lower.starts_with("script") {
                            "script"
                        } else {
                            "style"
                        };
                        let needle = format!("</{name}");
                        let rest = &html[i..];
                        let rest_lower = rest.to_ascii_lowercase();
                        if let Some(at) = rest_lower.find(&needle) {
                            if let Some(end2) = find_tag_end(rest, at) {
                                i += end2 + 1;
                            } else {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    continue;
                }
                // A dangling '<' is displayed literally.
                let style = builder.style();
                builder.push_text("<", &style);
                i += 1;
                continue;
            }
            // Find the next '<' and decode the text chunk once.
            let end = html[i..].find('<').map_or(html.len(), |off| i + off);
            let chunk = &html[i..end];
            let style = builder.style();
            builder.push_text(chunk, &style);
            i = end;
            if i == bytes.len() {
                break;
            }
        }
        builder.finish()
    }

    /// Plain text of the label, one string per line.
    pub fn plain_lines(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| {
                let mut text = String::new();
                if let Some(bullet) = &line.bullet {
                    text.push_str(bullet);
                    text.push(' ');
                }
                for run in &line.runs {
                    text.push_str(&run.text);
                }
                text.trim().to_string()
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.lines
            .iter()
            .all(|line| line.runs.iter().all(|r| r.text.trim().is_empty()))
    }
}

fn floor_char_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn find_tag_end(html: &str, start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut i = start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn process_tag(tag: &str, builder: &mut Builder) {
    builder.nodes += 1;
    if builder.nodes > MAX_HTML_NODES {
        return;
    }
    let tag = tag.trim();
    if tag.is_empty() {
        return;
    }
    let closing = tag.starts_with('/');
    let tag = if closing { tag[1..].trim_start() } else { tag };
    let name_end = tag
        .find(|c: char| c.is_whitespace() || c == '/')
        .unwrap_or(tag.len());
    let name = tag[..name_end].to_ascii_lowercase();
    let attrs_text = tag[name_end..].trim().trim_end_matches('/');
    let self_closing = tag.trim_end().ends_with('/');

    if closing {
        close_tag(&name, builder);
        return;
    }

    let attrs = parse_attrs(attrs_text);
    match name.as_str() {
        "br" => builder.break_line(),
        "hr" => {
            builder.break_line();
            builder.push_text("—", &builder.style());
            builder.break_line();
        }
        "b" | "strong" => push_frame(
            builder,
            &name,
            Frame {
                bold: true,
                ..Frame::base()
            },
        ),
        "i" | "em" => push_frame(
            builder,
            &name,
            Frame {
                italic: true,
                ..Frame::base()
            },
        ),
        "u" | "ins" => push_frame(
            builder,
            &name,
            Frame {
                underline: true,
                ..Frame::base()
            },
        ),
        "s" | "strike" | "del" => push_frame(
            builder,
            &name,
            Frame {
                strike: true,
                ..Frame::base()
            },
        ),
        "sub" => push_frame(
            builder,
            &name,
            Frame {
                sub: true,
                ..Frame::base()
            },
        ),
        "sup" => push_frame(
            builder,
            &name,
            Frame {
                sup: true,
                ..Frame::base()
            },
        ),
        "font" => {
            let mut frame = Frame::base();
            frame.color = attrs
                .iter()
                .find(|(k, _)| k == "color")
                .and_then(|(_, v)| sanitize_color(v));
            frame.font_family = attrs
                .iter()
                .find(|(k, _)| k == "face")
                .and_then(|(_, v)| sanitize_font_family(v));
            frame.font_size = attrs
                .iter()
                .find(|(k, _)| k == "size")
                .and_then(|(_, v)| v.trim().parse::<f64>().ok())
                .map(|s| match s as i32 {
                    ..=1 => 10.0,
                    2 => 12.0,
                    3 => 14.0,
                    4 => 16.0,
                    5 => 20.0,
                    6 => 24.0,
                    _ => 30.0,
                });
            push_frame(builder, &name, frame);
        }
        "a" => push_frame(builder, &name, Frame::base()),
        "span" => {
            let mut frame = Frame::base();
            if let Some((_, style)) = attrs.iter().find(|(k, _)| k == "style") {
                apply_inline_style(style, &mut frame);
            }
            push_frame(builder, &name, frame);
        }
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            builder.break_line();
            let mut frame = Frame::base();
            if name.starts_with('h') {
                frame.bold = true;
                frame.font_size = Some(match name.as_str() {
                    "h1" => 24.0,
                    "h2" => 20.0,
                    "h3" => 18.0,
                    "h4" => 16.0,
                    "h5" => 14.0,
                    _ => 12.0,
                });
            }
            if let Some((_, align)) = attrs.iter().find(|(k, _)| k == "align") {
                frame.align = parse_align(align);
            }
            if let Some((_, style)) = attrs.iter().find(|(k, _)| k == "style") {
                apply_inline_style(style, &mut frame);
            }
            push_frame(builder, &name, frame);
        }
        "ul" | "ol" => {
            builder.break_line();
            builder.list_depth += 1;
            builder.ordered.push(name == "ol");
            builder.counter.push(0);
            push_frame(builder, &name, Frame::base());
            let _ = self_closing;
        }
        "li" => {
            builder.break_line();
            if let Some(counter) = builder.counter.last_mut() {
                *counter += 1;
            }
            let bullet = if builder.ordered.last().copied().unwrap_or(false) {
                format!("{}.", builder.counter.last().copied().unwrap_or(1))
            } else {
                "•".to_string()
            };
            builder.current.bullet = Some(bullet);
            builder.current.indent = builder.list_depth;
            push_frame(builder, &name, Frame::base());
        }
        "table" => {
            builder.break_line();
            push_frame(builder, &name, Frame::base());
        }
        "tr" => {
            builder.break_line();
            push_frame(builder, &name, Frame::base());
        }
        "td" | "th" => {
            if !builder.current.runs.is_empty() {
                let style = builder.style();
                builder.push_text("  ", &style);
            }
            let mut frame = Frame::base();
            if name == "th" {
                frame.bold = true;
            }
            if let Some((_, align)) = attrs.iter().find(|(k, _)| k == "align") {
                frame.align = parse_align(align);
            }
            push_frame(builder, &name, frame);
        }
        "img" | "input" | "meta" | "link" | "iframe" | "object" | "embed" => {
            // Never fetched or rendered.
        }
        "script" | "style" => {
            // The caller skips the body; nothing is pushed.
        }
        _ => {
            // Unknown tag: keep the text content, ignore the tag.
            push_frame(builder, &name, Frame::base());
        }
    }
}

fn push_frame(builder: &mut Builder, name: &str, mut frame: Frame) {
    frame.tag = name.to_string();
    if builder.frames.len() < MAX_HTML_DEPTH {
        builder.frames.push(frame);
    }
}

fn close_tag(name: &str, builder: &mut Builder) {
    match name {
        "br" | "hr" | "img" => {}
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "table" => {
            builder.break_line();
            pop_frame(name, builder);
        }
        "ul" | "ol" => {
            pop_frame(name, builder);
            builder.break_line();
            builder.list_depth = builder.list_depth.saturating_sub(1);
            builder.ordered.pop();
            builder.counter.pop();
        }
        "li" => {
            pop_frame(name, builder);
            builder.break_line();
        }
        _ => pop_frame(name, builder),
    }
}

fn pop_frame(name: &str, builder: &mut Builder) {
    if let Some(position) = builder.frames.iter().rposition(|f| f.tag == name)
        && position > 0
    {
        builder.frames.truncate(position);
    }
}

fn parse_align(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => None,
    }
}

fn apply_inline_style(style: &str, frame: &mut Frame) {
    for declaration in style.split(';') {
        let Some((key, value)) = declaration.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let lower = value.to_ascii_lowercase();
        if lower.contains("url(") || lower.contains("expression(") {
            continue;
        }
        match key.as_str() {
            "color" => frame.color = sanitize_color(value),
            "font-weight" => {
                frame.bold = lower == "bold"
                    || lower == "bolder"
                    || lower.parse::<u32>().is_ok_and(|n| n >= 600);
            }
            "font-style" => frame.italic = lower == "italic" || lower == "oblique",
            "text-decoration" | "text-decoration-line" => {
                frame.underline |= lower.contains("underline");
                frame.strike |= lower.contains("line-through");
            }
            "font-size" => {
                if let Some(size) = parse_font_size(value) {
                    frame.font_size = Some(size);
                }
            }
            "font-family" => frame.font_family = sanitize_font_family(value),
            "text-align" => frame.align = parse_align(value),
            "vertical-align" => {
                if lower == "sub" {
                    frame.sub = true;
                } else if lower == "super" || lower == "sup" {
                    frame.sup = true;
                }
            }
            _ => {}
        }
    }
}

fn parse_font_size(value: &str) -> Option<f64> {
    let trimmed = value.trim().to_ascii_lowercase();
    let number: String = trimmed
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let n = number
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0 && *n <= 200.0)?;
    if trimmed.ends_with("pt") {
        Some(n * 1.333)
    } else if trimmed.ends_with("em") {
        Some(n * 12.0)
    } else {
        Some(n)
    }
}

fn sanitize_color(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("expression") || lower.contains("var(") {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        if matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(trimmed.to_string());
        }
        return None;
    }
    if lower == "none" || lower == "transparent" {
        return Some(lower);
    }
    if trimmed.chars().all(|c| {
        c.is_ascii_alphabetic()
            || c == '-'
            || c == ' '
            || c == '('
            || c == ')'
            || c == ','
            || c.is_ascii_digit()
            || c == '.'
            || c == '%'
    }) && trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
    {
        return Some(trimmed.to_string());
    }
    None
}

fn sanitize_font_family(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_matches(|c| c == '"' || c == '\'');
    if trimmed.is_empty() || trimmed.len() > 80 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_')
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn parse_attrs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == start {
            break;
        }
        let key = text[start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let vstart = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let value = text[vstart..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            value
        } else {
            let vstart = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            text[vstart..i].to_string()
        };
        if out.len() < 64 {
            out.push((key, value));
        }
    }
    out
}

/// Decode XML/HTML entities once (not recursively); unknown entities are kept literally.
fn decode_entities_once(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(end) = text[i..].find(';').filter(|end| *end <= 12)
        {
            let entity = &text[i + 1..i + end];
            let replacement = match entity {
                "amp" => Some("&".to_string()),
                "lt" => Some("<".to_string()),
                "gt" => Some(">".to_string()),
                "quot" => Some("\"".to_string()),
                "apos" => Some("'".to_string()),
                "nbsp" => Some(" ".to_string()),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .filter(|c| !c.is_control())
                        .map(|c| c.to_string())
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .filter(|c| !c.is_control())
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(replacement) = replacement {
                out.push_str(&replacement);
                i += end + 1;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bold_italic_breaks_lists_and_tables() {
        let label = HtmlLabel::parse(
            "<b>bold</b> <i>it</i><br><u>under</u><s>gone</s><ul><li>one</li><li>two</li></ul><table><tr><td>a</td><td>b</td></tr></table>",
        );
        let plain = label.plain_lines();
        assert!(plain.iter().any(|l| l == "bold it"), "{plain:?}");
        assert!(plain.iter().any(|l| l.contains("one")), "{plain:?}");
        assert!(
            plain.iter().any(|l| l.contains("a") && l.contains("b")),
            "{plain:?}"
        );
        let first = &label.lines[0];
        assert!(
            first
                .runs
                .iter()
                .any(|r| r.text.contains("bold") && r.style.bold)
        );
        assert!(
            first
                .runs
                .iter()
                .any(|r| r.text.contains("it") && r.style.italic)
        );
        assert!(
            label
                .lines
                .iter()
                .flat_map(|l| &l.runs)
                .any(|r| r.text.contains("under") && r.style.underline)
        );
        assert!(
            label
                .lines
                .iter()
                .flat_map(|l| &l.runs)
                .any(|r| r.text.contains("gone") && r.style.strike)
        );
    }

    #[test]
    fn drops_scripts_events_and_external_links_for_drawing_only() {
        let label = HtmlLabel::parse(
            "<script>evil()</script><a href=\"javascript:alert(1)\" onclick=\"x()\">safe</a><img src=\"http://x/y.png\">",
        );
        let plain = label.plain_lines().join("\n");
        assert!(plain.contains("safe"));
        assert!(!plain.contains("evil"));
        assert!(!plain.contains("javascript"));
    }

    #[test]
    fn styles_and_colours_are_sanitised() {
        let label = HtmlLabel::parse(
            "<span style=\"color:#ff0000;font-size:18px;font-weight:bold;text-decoration:underline\">x</span>",
        );
        let run = &label.lines[0].runs[0];
        assert_eq!(run.style.color.as_deref(), Some("#ff0000"));
        assert_eq!(run.style.font_size, Some(18.0));
        assert!(run.style.bold && run.style.underline);
        let bad = HtmlLabel::parse("<font color=\"url(http://x)\">y</font>");
        assert_eq!(bad.lines[0].runs[0].style.color, None);
        let bad_style = HtmlLabel::parse("<span style=\"color:expression(evil())\">z</span>");
        assert_eq!(bad_style.lines[0].runs[0].style.color, None);
    }

    #[test]
    fn invalid_or_unbalanced_html_never_panics() {
        for bad in [
            "<b",
            "<<<<",
            "<b><i>x",
            "&bad; &amp;lt;",
            "<table><tr><td",
            "<br/>",
        ] {
            let _ = HtmlLabel::parse(bad);
        }
        let deep = format!("{}x{}", "<b>".repeat(200), "</b>".repeat(200));
        let label = HtmlLabel::parse(&deep);
        assert!(label.plain_lines().join("").contains('x'));
    }
}
