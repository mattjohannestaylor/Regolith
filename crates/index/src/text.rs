//! Tokenization and the analysis of one file into everything the index stores about it.

use std::ops::Range;

use regolith_markdown_syntax::{LinkKind, LinkRef, PropertyValue, scan};
use regolith_markdown_vault_core::fold_name;

use crate::contract::{AppointmentRow, BlockIdRow, HeadingRow, PropertyRow, TaskRow};

/// Number of searchable fields (the ten of `Field` plus the internal task-line field).
pub(crate) const FIELD_COUNT: usize = 11;
pub(crate) const F_PATH: u8 = 0;
pub(crate) const F_TITLE: u8 = 1;
pub(crate) const F_ALIASES: u8 = 2;
pub(crate) const F_HEADINGS: u8 = 3;
pub(crate) const F_TAGS: u8 = 4;
pub(crate) const F_PROPS: u8 = 5;
pub(crate) const F_BODY: u8 = 6;
pub(crate) const F_CODE: u8 = 7;
pub(crate) const F_EXTRACTED: u8 = 8;
pub(crate) const F_LINKS: u8 = 9;
/// Internal: the text of task lines, for `is:task`. Never reported as a field of a hit.
pub(crate) const F_TASKS: u8 = 10;

/// What kind of file this is, for `kind:` filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Note,
    Pdf,
    Image,
    Base,
    Other,
}

impl Kind {
    pub(crate) fn of(path: &str) -> Kind {
        let name = path.rsplit('/').next().unwrap_or(path);
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "md" => Kind::Note,
            "pdf" => Kind::Pdf,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" => Kind::Image,
            "base" => Kind::Base,
            _ => Kind::Other,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Note => "note",
            Kind::Pdf => "pdf",
            Kind::Image => "image",
            Kind::Base => "base",
            Kind::Other => "other",
        }
    }
}

/// Whether the character is written without spaces between words (searched by bigrams, REQ-SRCH-8).
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0xAC00..=0xD7AF | 0xFF66..=0xFF9F | 0x20000..=0x2A6DF)
}

/// Whether the character is a combining mark (an accent written after its letter). It belongs to the
/// word it follows, so `E` + U+0301 is one letter, not a word break.
pub(crate) fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// One token with its place in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tok {
    /// Folded text of the token.
    pub text: String,
    /// Byte range in the source text.
    pub range: Range<usize>,
    /// Position, for phrase matching: consecutive words differ by one.
    pub pos: u32,
}

fn fold_run(run: &str) -> String {
    if run.is_ascii() {
        run.to_ascii_lowercase()
    } else {
        fold_name(run)
    }
}

/// Split text into tokens: runs of letters and digits, folded; runs of CJK characters become
/// overlapping bigrams (a single character stands alone).
pub(crate) fn tokenize(text: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut pos: u32 = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (start, c) = chars[i];
        if is_cjk(c) {
            let mut j = i;
            while j < chars.len() && is_cjk(chars[j].1) {
                j += 1;
            }
            let n = j - i;
            let end_of = |k: usize| -> usize {
                if k < chars.len() {
                    chars[k].0
                } else {
                    text.len()
                }
            };
            if n == 1 {
                out.push(Tok {
                    text: c.to_string(),
                    range: start..end_of(i + 1),
                    pos,
                });
            } else {
                for k in 0..n - 1 {
                    let a = chars[i + k].0;
                    let b = end_of(i + k + 2);
                    out.push(Tok {
                        text: text[a..b].to_string(),
                        range: a..b,
                        pos: pos + k as u32,
                    });
                }
            }
            pos += n as u32;
            i = j;
        } else if c.is_alphanumeric() {
            let mut j = i;
            while j < chars.len()
                && (chars[j].1.is_alphanumeric() || is_combining(chars[j].1))
                && !is_cjk(chars[j].1)
            {
                j += 1;
            }
            let end = if j < chars.len() {
                chars[j].0
            } else {
                text.len()
            };
            out.push(Tok {
                text: fold_run(&text[start..end]),
                range: start..end,
                pos,
            });
            pos += 1;
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether a token is a single CJK character or bigram.
pub(crate) fn is_cjk_token(token: &str) -> bool {
    !token.is_empty() && token.chars().all(is_cjk)
}

/// Everything the index keeps about one file, apart from the postings.
#[derive(Clone, Debug)]
pub(crate) struct Doc {
    pub path: String,
    pub size: u64,
    pub mtime_ns: i128,
    pub created_ns: Option<i128>,
    pub kind: Kind,
    /// A note's text, or the text extracted from another file.
    pub text: String,
    /// The extracted text as the source gave it (non-notes), to notice when it changes.
    pub extracted: Option<String>,
    pub title: String,
    pub aliases: Vec<String>,
    pub headings: Vec<HeadingRow>,
    pub block_ids: Vec<BlockIdRow>,
    pub props: Vec<PropertyRow>,
    pub tags: Vec<String>,
    pub raw_links: Vec<LinkRef>,
    pub tasks: Vec<TaskRow>,
    pub appointments: Vec<AppointmentRow>,
    /// Byte ranges where a plain-text mention does not count: frontmatter, code, links.
    pub masks: Vec<Range<usize>>,
    /// Distinct tokens of the file, so its postings can be removed.
    pub tokens: Vec<String>,
    /// Tokens per field.
    pub field_len: [u32; FIELD_COUNT],
}

/// A posting before it is stored: (field, token, position).
pub(crate) type RawPosting = (u8, String, u32);

fn stem_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name.to_string(),
    }
}

fn aliases_from(props: &[PropertyRow]) -> Vec<String> {
    let mut out = Vec::new();
    for p in props {
        if p.key.eq_ignore_ascii_case("aliases") || p.key.eq_ignore_ascii_case("alias") {
            match &p.value {
                PropertyValue::List(list) => out.extend(list.iter().cloned()),
                PropertyValue::TypedList(items) => {
                    for item in items {
                        out.extend(value_texts(item));
                    }
                }
                PropertyValue::Text(t) => out.push(t.clone()),
                _ => {}
            }
        }
    }
    out.retain(|a| !a.trim().is_empty());
    out
}

fn value_texts(value: &PropertyValue) -> Vec<String> {
    match value {
        PropertyValue::Text(t) | PropertyValue::Date(t) | PropertyValue::DateTime(t) => {
            vec![t.clone()]
        }
        PropertyValue::List(l) => l.clone(),
        PropertyValue::TypedList(items) => items.iter().flat_map(value_texts).collect(),
        PropertyValue::Number(n) => vec![n.to_string()],
        PropertyValue::Checkbox(b) => vec![b.to_string()],
        PropertyValue::Other(t) => vec![t.clone()],
    }
}

/// Byte ranges of inline code spans in a line, backticks included.
fn inline_code_spans(line: &str) -> Vec<Range<usize>> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i] == b'`' {
            i += 1;
        }
        let n = i - start;
        let mut j = i;
        let mut found = None;
        while j < bytes.len() {
            if bytes[j] == b'`' {
                let run_start = j;
                while j < bytes.len() && bytes[j] == b'`' {
                    j += 1;
                }
                if j - run_start == n {
                    found = Some(j);
                    break;
                }
            } else {
                j += 1;
            }
        }
        if let Some(end) = found {
            out.push(start..end);
            i = end;
        }
    }
    out
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start();
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|&x| x == c).count();
    if n >= 3 && line.len() - t.len() <= 3 {
        if c == '`' && t[n..].contains('`') {
            return None;
        }
        Some((c, n))
    } else {
        None
    }
}

fn fence_close(line: &str, open: (char, usize)) -> bool {
    let t = line.trim();
    let n = t.chars().take_while(|&x| x == open.0).count();
    n >= open.1 && t[n * open.0.len_utf8()..].trim().is_empty()
}

fn appointment_date(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        if b[r.clone()].iter().all(u8::is_ascii_digit) {
            text[r].parse().ok()
        } else {
            None
        }
    };
    let Some(year) = digits(0..4) else {
        return false;
    };
    let Some(month) = digits(5..7) else {
        return false;
    };
    let Some(day) = digits(8..10) else {
        return false;
    };
    if !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        _ => 28,
    };
    day <= max
}

fn appointment_time(text: &str) -> Option<(u8, u8)> {
    let b = text.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 2 || c.is_ascii_digit())
    {
        return None;
    }
    let hour = (b[0] - b'0') * 10 + (b[1] - b'0');
    let minute = (b[3] - b'0') * 10 + (b[4] - b'0');
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

fn appointment_time_range(rest: &str) -> bool {
    if rest.len() < 5 || !rest.is_char_boundary(5) {
        return false;
    }
    let Some(start) = appointment_time(&rest[..5]) else {
        return false;
    };
    let mut pos = 5;
    if let Some(first) = rest[pos..].chars().next()
        && (first == '-' || first == '\u{2013}')
    {
        pos += first.len_utf8();
        if rest.len() < pos + 5 || !rest.is_char_boundary(pos + 5) {
            return false;
        }
        let Some(end) = appointment_time(&rest[pos..pos + 5]) else {
            return false;
        };
        if end < start {
            return false;
        }
        pos += 5;
    }
    let tail = &rest[pos..];
    let Some(sep) = tail.chars().next() else {
        return false;
    };
    if !sep.is_whitespace() {
        return false;
    }
    let ws = tail.len() - tail.trim_start_matches(char::is_whitespace).len();
    !tail[ws..].is_empty()
}

/// Whether a line is a complete appointment: optional indentation, blockquote markers and list
/// marker, then `@appointment`, whitespace, a valid date, an optional time or time range and a
/// non-empty title. Mirrors `tasks::appointment::parse` so the index and tasks agree on rows.
pub(crate) fn is_appointment_line(line: &str) -> bool {
    let mut t = line.trim_start_matches(char::is_whitespace);
    while let Some(rest) = t.strip_prefix('>') {
        t = rest.trim_start_matches(char::is_whitespace);
    }
    let Some(first) = t.chars().next() else {
        return false;
    };
    let after_marker = if matches!(first, '-' | '*' | '+') {
        let rest = &t[first.len_utf8()..];
        let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        if ws == 0 {
            return false;
        }
        &rest[ws..]
    } else if first.is_ascii_digit() {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 || !matches!(t.as_bytes().get(digits), Some(b'.' | b')')) {
            return false;
        }
        let rest = &t[digits + 1..];
        let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        if ws == 0 {
            return false;
        }
        &rest[ws..]
    } else {
        t
    };
    let Some(rest) = after_marker.strip_prefix("@appointment") else {
        return false;
    };
    let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
    if ws == 0 {
        return false;
    }
    let rest = &rest[ws..];
    if rest.len() < 10 || !rest.is_char_boundary(10) || !appointment_date(&rest[..10]) {
        return false;
    }
    let after_date = &rest[10..];
    let ws = after_date.len() - after_date.trim_start_matches(char::is_whitespace).len();
    if ws == 0 {
        return false;
    }
    let rest = &after_date[ws..];
    if rest.is_empty() {
        return false;
    }
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let first_token = &rest[..token_end];
    let time_like = first_token
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
        && first_token.contains(':');
    if time_like {
        appointment_time_range(rest)
    } else {
        !rest.trim_end().is_empty()
    }
}

/// Whether a line (after any blockquote markers) is a task list item.
pub(crate) fn is_task_line(line: &str) -> bool {
    let mut t = line.trim_start();
    while let Some(rest) = t.strip_prefix('>') {
        t = rest.trim_start();
    }
    let rest = if matches!(t.as_bytes().first(), Some(b'-' | b'*' | b'+')) {
        &t[1..]
    } else {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return false;
        }
        match t.as_bytes().get(digits) {
            Some(b'.' | b')') => &t[digits + 1..],
            _ => return false,
        }
    };
    // D358: any run of spaces or tabs after the marker (shared task grammar with the editor/tasks).
    if !matches!(rest.as_bytes().first(), Some(b' ' | b'\t')) {
        return false;
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    let mut chars = rest.chars();
    chars.next() == Some('[')
        && chars.next().is_some()
        && chars.next() == Some(']')
        && matches!(chars.next(), None | Some(' ' | '\t'))
}

enum Mask {
    Code(Range<usize>),
    Link(Option<String>),
}

fn add(
    field: u8,
    text: &str,
    postings: &mut Vec<RawPosting>,
    field_len: &mut [u32; FIELD_COUNT],
    base: &mut u32,
) {
    let mut top = 0;
    for t in tokenize(text) {
        top = top.max(t.pos + 1);
        postings.push((field, t.text, *base + t.pos));
        field_len[field as usize] += 1;
    }
    *base += top + 1;
}

/// Analyze one file. For a note, `text` is its content; for any other file it is `None` and
/// `extracted` carries the OCR or PDF text if there is any.
/// The path without a Markdown extension, matching `.md` in any ASCII case (D358). The vault
/// treats `Note.MD` and `Note.Md` as notes, so every stem-based lookup must strip them too.
pub(crate) fn strip_md_extension(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[bytes.len() - 3..].eq_ignore_ascii_case(b".md") {
        &path[..path.len() - 3]
    } else {
        path
    }
}

pub(crate) fn analyze(
    path: &str,
    size: u64,
    mtime_ns: i128,
    created_ns: Option<i128>,
    note_text: Option<String>,
    extracted: Option<String>,
) -> (Doc, Vec<RawPosting>) {
    let kind = Kind::of(path);
    let stem = stem_of(path);
    let mut postings: Vec<RawPosting> = Vec::new();
    let mut field_len = [0u32; FIELD_COUNT];
    let mut bases = [0u32; FIELD_COUNT];

    let path_text = if kind == Kind::Note {
        strip_md_extension(path)
    } else {
        path
    };
    add(
        F_PATH,
        path_text,
        &mut postings,
        &mut field_len,
        &mut bases[F_PATH as usize],
    );

    let mut doc = Doc {
        path: path.to_string(),
        size,
        mtime_ns,
        created_ns,
        kind,
        text: String::new(),
        extracted: None,
        title: stem.clone(),
        aliases: Vec::new(),
        headings: Vec::new(),
        block_ids: Vec::new(),
        props: Vec::new(),
        tags: Vec::new(),
        raw_links: Vec::new(),
        tasks: Vec::new(),
        appointments: Vec::new(),
        masks: Vec::new(),
        tokens: Vec::new(),
        field_len,
    };

    if kind == Kind::Note {
        let text = note_text.unwrap_or_default();
        let scanned = scan(&text);
        let fm_end = scanned.frontmatter.as_ref().map_or(0, |f| f.range.end);
        if let Some(fm) = &scanned.frontmatter {
            doc.masks.push(fm.range.clone());
            doc.props = fm
                .properties
                .iter()
                .map(|p| PropertyRow {
                    key: p.key.clone(),
                    value: p.value.clone(),
                })
                .collect();
        }
        doc.aliases = aliases_from(&doc.props);
        doc.headings = scanned
            .headings
            .iter()
            .map(|h| HeadingRow {
                level: h.level,
                text: h.text.clone(),
                range: h.range.clone(),
            })
            .collect();
        doc.block_ids = scanned
            .block_ids
            .iter()
            .map(|b| BlockIdRow {
                id: b.id.clone(),
                range: b.range.clone(),
            })
            .collect();
        let mut tags: Vec<String> = Vec::new();
        for t in &scanned.tags {
            if !tags.contains(&t.name) {
                tags.push(t.name.clone());
            }
        }
        doc.tags = tags;
        if let Some(first) = doc.headings.first()
            && !first.text.trim().is_empty()
        {
            doc.title = first.text.trim().to_string();
        }
        doc.raw_links = scanned.links.clone();

        // One pass over the lines: body, code, tasks and the masks.
        let mut body = String::new();
        let mut code = String::new();
        let mut task_text = String::new();
        let mut link_segments: Vec<(Range<usize>, Option<String>)> = scanned
            .links
            .iter()
            .filter(|l| !l.in_frontmatter && l.range.start >= fm_end)
            .map(|l| {
                let display = match (l.kind, &l.alias) {
                    (LinkKind::Wikilink, Some(a)) | (LinkKind::Markdown, Some(a)) => {
                        Some(a.clone())
                    }
                    _ => None,
                };
                (l.range.clone(), display)
            })
            .collect();
        for (range, _) in &link_segments {
            doc.masks.push(range.clone());
        }
        link_segments.sort_by_key(|(range, _)| range.start);
        // The links before this one ended above the current line, so a note with thousands of links is not
        // searched from its first link for every line.
        let mut first_link = 0usize;
        let first_line = text[..fm_end.min(text.len())].matches('\n').count();
        let mut offset = fm_end.min(text.len());
        let mut fence: Option<(char, usize)> = None;
        let mut carry = 0usize;
        for (this_line, raw_line) in (first_line..).zip(text[offset..].split_inclusive('\n')) {
            let line_start = offset;
            let line_end = offset + raw_line.len();
            let line = raw_line.trim_end_matches(['\n', '\r']);
            offset = line_end;
            if let Some(open) = fence {
                code.push_str(raw_line);
                doc.masks.push(line_start..line_end);
                if fence_close(line, open) {
                    fence = None;
                }
                continue;
            }
            if let Some(open) = fence_open(line) {
                fence = Some(open);
                code.push_str(raw_line);
                doc.masks.push(line_start..line_end);
                continue;
            }
            if is_task_line(line) {
                doc.tasks.push(TaskRow {
                    path: path.to_string(),
                    line: this_line,
                    line_start,
                    text: line.to_string(),
                });
                task_text.push_str(line);
                task_text.push('\n');
            }
            if is_appointment_line(line) {
                doc.appointments.push(AppointmentRow {
                    path: path.to_string(),
                    line: this_line,
                    line_start,
                    text: line.to_string(),
                });
            }
            // Segments of this line that are not plain body text.
            let mut segs: Vec<(Range<usize>, Mask)> = Vec::new();
            for span in inline_code_spans(line) {
                let g = line_start + span.start..line_start + span.end;
                let ticks = line[span.clone()]
                    .bytes()
                    .take_while(|&b| b == b'`')
                    .count();
                let inner = (g.start + ticks)..(g.end.saturating_sub(ticks)).max(g.start + ticks);
                segs.push((g, Mask::Code(inner)));
            }
            while link_segments
                .get(first_link)
                .is_some_and(|(range, _)| range.end <= line_start)
            {
                first_link += 1;
            }
            for (range, display) in link_segments[first_link..]
                .iter()
                .take_while(|(range, _)| range.start < line_end)
            {
                if range.end > line_start {
                    segs.push((range.clone(), Mask::Link(display.clone())));
                }
            }
            segs.sort_by_key(|(r, _)| r.start);
            let mut pos = if carry > line_start {
                carry.min(line_end)
            } else {
                line_start
            };
            for (range, mask) in segs {
                if range.start < pos {
                    continue;
                }
                body.push_str(&text[pos..range.start]);
                match mask {
                    Mask::Code(inner) => {
                        doc.masks.push(range.clone());
                        code.push_str(&text[inner]);
                        code.push(' ');
                    }
                    Mask::Link(display) => {
                        if let Some(d) = display {
                            body.push(' ');
                            body.push_str(&d);
                            body.push(' ');
                        } else {
                            body.push(' ');
                        }
                    }
                }
                pos = range.end.min(line_end);
                if range.end > line_end {
                    carry = range.end;
                }
            }
            if pos < line_end {
                body.push_str(&text[pos..line_end]);
            }
            if carry <= line_end {
                carry = 0;
            }
        }
        doc.masks.sort_by_key(|r| (r.start, r.end));

        // Fields.
        add(
            F_TITLE,
            &doc.title.clone(),
            &mut postings,
            &mut field_len,
            &mut bases[F_TITLE as usize],
        );
        for a in doc.aliases.clone() {
            add(
                F_ALIASES,
                &a,
                &mut postings,
                &mut field_len,
                &mut bases[F_ALIASES as usize],
            );
        }
        for h in doc.headings.clone() {
            add(
                F_HEADINGS,
                &h.text,
                &mut postings,
                &mut field_len,
                &mut bases[F_HEADINGS as usize],
            );
        }
        for t in doc.tags.clone() {
            add(
                F_TAGS,
                &t,
                &mut postings,
                &mut field_len,
                &mut bases[F_TAGS as usize],
            );
        }
        for p in doc.props.clone() {
            for v in value_texts(&p.value) {
                add(
                    F_PROPS,
                    &v,
                    &mut postings,
                    &mut field_len,
                    &mut bases[F_PROPS as usize],
                );
            }
        }
        add(
            F_BODY,
            &body,
            &mut postings,
            &mut field_len,
            &mut bases[F_BODY as usize],
        );
        add(
            F_CODE,
            &code,
            &mut postings,
            &mut field_len,
            &mut bases[F_CODE as usize],
        );
        for l in doc.raw_links.clone() {
            add(
                F_LINKS,
                &l.target,
                &mut postings,
                &mut field_len,
                &mut bases[F_LINKS as usize],
            );
        }
        add(
            F_TASKS,
            &task_text,
            &mut postings,
            &mut field_len,
            &mut bases[F_TASKS as usize],
        );
        doc.text = text;
    } else {
        add(
            F_TITLE,
            &stem,
            &mut postings,
            &mut field_len,
            &mut bases[F_TITLE as usize],
        );
        if let Some(ex) = extracted {
            add(
                F_EXTRACTED,
                &ex,
                &mut postings,
                &mut field_len,
                &mut bases[F_EXTRACTED as usize],
            );
            doc.text = ex.clone();
            doc.extracted = Some(ex);
        }
    }
    doc.field_len = field_len;
    let mut tokens: Vec<String> = postings.iter().map(|(_, t, _)| t.clone()).collect();
    tokens.sort_unstable();
    tokens.dedup();
    doc.tokens = tokens;
    (doc, postings)
}

/// The line of `text` that contains byte `at`, as a byte range without its line break.
pub(crate) fn line_range(text: &str, at: usize) -> Range<usize> {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let end = if end > start && text.as_bytes()[end - 1] == b'\r' {
        end - 1
    } else {
        end
    };
    start..end
}

fn floor_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// Merge overlapping or touching ranges.
pub(crate) fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Build a snippet around `matches[first]`: the line it is on (a window of it when long), with every
/// match inside the window highlighted.
pub(crate) fn make_snippet(
    text: &str,
    matches: &[Range<usize>],
    first: usize,
) -> crate::contract::Snippet {
    let m = matches[first].clone();
    let line = line_range(text, m.start);
    let (mut ws, mut we) = (line.start, line.end);
    if we - ws > 200 {
        ws = floor_boundary(text, m.start.saturating_sub(70).max(line.start));
        we = ceil_boundary(text, (ws + 200).min(line.end));
        if we < m.end {
            we = ceil_boundary(text, m.end.min(line.end));
        }
    }
    let highlights: Vec<Range<usize>> = matches
        .iter()
        .filter(|r| r.start >= ws && r.end <= we && r.start < r.end)
        .map(|r| r.start - ws..r.end - ws)
        .collect();
    crate::contract::Snippet {
        text: text[ws..we].to_string(),
        highlights,
        line: text[..m.start].matches('\n').count(),
        range: m,
    }
}

#[cfg(test)]
mod task_grammar_tests {
    use super::is_task_line;

    #[test]
    fn task_lines_accept_tabs_and_both_ordered_delimiters() {
        for line in [
            "-\t[ ] buy milk",
            "- [ ]\ttab after box",
            "1.\t[ ] file taxes",
            "1)\t[x] paren tab",
            "  > 2.\t[ ] quoted",
        ] {
            assert!(is_task_line(line), "{line:?} is a task");
        }
        for line in [
            "-[ ] no space",
            "1.[ ] no space",
            "- [ ]no space after",
            "- plain",
        ] {
            assert!(!is_task_line(line), "{line:?} is not a task");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        tokenize(text).into_iter().map(|t| t.text).collect()
    }

    #[test]
    fn words_are_folded_and_split_on_punctuation() {
        assert_eq!(words("Hello, World_x-y"), ["hello", "world", "x", "y"]);
        assert_eq!(words("Caf\u{e9} CAFE\u{301}"), ["caf\u{e9}", "caf\u{e9}"]);
    }

    #[test]
    fn cjk_runs_become_overlapping_bigrams() {
        assert_eq!(
            words("\u{65E5}\u{672C}\u{8A9E}"),
            ["\u{65E5}\u{672C}", "\u{672C}\u{8A9E}"]
        );
        assert_eq!(words("\u{65E5}"), ["\u{65E5}"]);
        let toks = tokenize("ab \u{65E5}\u{672C}\u{8A9E} cd");
        let positions: Vec<u32> = toks.iter().map(|t| t.pos).collect();
        assert_eq!(positions, [0, 1, 2, 4]);
    }

    #[test]
    fn token_ranges_point_into_the_text() {
        let text = "one  Two";
        let toks = tokenize(text);
        assert_eq!(&text[toks[1].range.clone()], "Two");
    }

    #[test]
    fn task_lines_are_recognized() {
        assert!(is_task_line("- [ ] buy"));
        assert!(is_task_line("  * [x] done"));
        assert!(is_task_line("> - [-] quoted"));
        assert!(is_task_line("1. [ ] numbered"));
        assert!(!is_task_line("- plain item"));
        assert!(!is_task_line("[ ] not a list"));
        assert!(!is_task_line("- [] empty box"));
    }

    #[test]
    fn appointment_lines_are_recognized() {
        for line in [
            "@appointment 2026-10-12 Dentist",
            "  - @appointment 2026-10-12 09:00-10:00 Checkup",
            "> * @appointment 2026-10-12 Call",
            "> 2) @appointment 2026-10-12 Lunch",
            "@appointment\t2026-10-12 Tabs",
        ] {
            assert!(is_appointment_line(line), "{line:?} is an appointment");
        }
        for line in [
            "@appointment",
            "@appointment 2026-10-12",
            "@appointment_extra 2026-10-12 x",
            "-@appointment 2026-10-12 x",
            "1.@appointment 2026-10-12 x",
            "plain @appointment 2026-10-12 x",
            "- plain",
        ] {
            assert!(!is_appointment_line(line), "{line:?} is not an appointment");
        }
    }

    #[test]
    fn inline_code_spans_are_found() {
        assert_eq!(inline_code_spans("a `b` c"), vec![2..5]);
        assert_eq!(inline_code_spans("a ``b ` c`` d"), vec![2..11]);
        assert!(inline_code_spans("a ` b").is_empty());
    }

    #[test]
    fn a_note_is_split_into_body_code_and_links() {
        let text = "# T\n\nbody `inline` text [[Target]] and [[X|shown]]\n\n```\nfenced\n```\n- [ ] do it\n";
        let (doc, postings) = analyze(
            "n.md",
            text.len() as u64,
            0,
            None,
            Some(text.to_string()),
            None,
        );
        let has = |field: u8, tok: &str| postings.iter().any(|(f, t, _)| *f == field && t == tok);
        assert!(has(F_BODY, "body") && has(F_BODY, "shown"));
        assert!(!has(F_BODY, "target") && has(F_LINKS, "target"));
        assert!(has(F_CODE, "inline") && has(F_CODE, "fenced"));
        assert!(!has(F_BODY, "fenced") && !has(F_BODY, "inline"));
        assert_eq!(doc.tasks.len(), 1);
        assert_eq!(doc.tasks[0].line, 7);
        assert_eq!(doc.title, "T");
    }
}
