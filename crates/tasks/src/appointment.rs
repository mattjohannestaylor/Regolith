//! Appointment line parsing. Pure functions over text (P2: no note parse-then-serialize).

use regolith_markdown_index::AppointmentRow;

use crate::contract::{Appointment, Date, IndexedAppointment, Time};

/// Optional indentation and blockquote prefixes, optional list marker, `@appointment` followed by
/// one or more whitespace characters. Returns the text after that whitespace.
fn after_prefix(line: &str) -> Option<&str> {
    let mut t = line.trim_start_matches(char::is_whitespace);
    while let Some(rest) = t.strip_prefix('>') {
        t = rest.trim_start_matches(char::is_whitespace);
    }
    let Some(first) = t.chars().next() else {
        return None;
    };
    let after_marker = if matches!(first, '-' | '*' | '+') {
        let rest = &t[first.len_utf8()..];
        let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        if ws == 0 {
            return None;
        }
        &rest[ws..]
    } else if first.is_ascii_digit() {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        if !matches!(t.as_bytes().get(digits), Some(b'.' | b')')) {
            return None;
        }
        let rest = &t[digits + 1..];
        let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        if ws == 0 {
            return None;
        }
        &rest[ws..]
    } else {
        t
    };
    let rest = after_marker.strip_prefix("@appointment")?;
    let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
    if ws == 0 {
        return None;
    }
    Some(&rest[ws..])
}

fn extract_tags(title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, c) in title.char_indices() {
        if c != '#' {
            continue;
        }
        let prev = title[..i].chars().next_back();
        if prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == '#') {
            continue;
        }
        let name: String = title[i + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
            .collect();
        let name = name.trim_end_matches('/').to_string();
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn parse_time_range(rest: &str) -> Option<(Time, Option<Time>, &str)> {
    if rest.len() < 5 || !rest.is_char_boundary(5) {
        return None;
    }
    let start = Time::parse(&rest[..5])?;
    let mut pos = 5;
    let mut end = None;
    if let Some(first) = rest[pos..].chars().next()
        && (first == '-' || first == '\u{2013}')
    {
        pos += first.len_utf8();
        if rest.len() < pos + 5 || !rest.is_char_boundary(pos + 5) {
            return None;
        }
        let e = Time::parse(&rest[pos..pos + 5])?;
        if e < start {
            return None;
        }
        end = Some(e);
        pos += 5;
    }
    let tail = &rest[pos..];
    let Some(sep) = tail.chars().next() else {
        return None;
    };
    if !sep.is_whitespace() {
        return None;
    }
    let ws = tail.len() - tail.trim_start_matches(char::is_whitespace).len();
    let title = &tail[ws..];
    if title.is_empty() {
        return None;
    }
    Some((start, end, title))
}

pub(crate) fn parse(line: &str) -> Option<Appointment> {
    let rest = after_prefix(line)?;
    if rest.len() < 10 || !rest.is_char_boundary(10) {
        return None;
    }
    let date = Date::parse(&rest[..10])?;
    let rest = &rest[10..];
    let ws = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
    if ws == 0 {
        return None;
    }
    let rest = &rest[ws..];
    if rest.is_empty() {
        return None;
    }
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let first_token = &rest[..token_end];
    let time_like = first_token
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
        && first_token.contains(':');
    let (start, end, title_src) = if time_like {
        let (start, end, title) = parse_time_range(rest)?;
        (Some(start), end, title)
    } else {
        (None, None, rest)
    };
    let title = title_src.trim_end().to_string();
    if title.is_empty() {
        return None;
    }
    let tags = extract_tags(&title);
    Some(Appointment {
        date,
        start,
        end,
        title,
        tags,
    })
}

pub(crate) fn from_rows(rows: &[AppointmentRow]) -> Vec<IndexedAppointment> {
    rows.iter()
        .filter_map(|r| {
            Some(IndexedAppointment {
                path: r.path.clone(),
                line: r.line,
                line_start: r.line_start,
                text: r.text.clone(),
                appointment: parse(&r.text)?,
            })
        })
        .collect()
}
