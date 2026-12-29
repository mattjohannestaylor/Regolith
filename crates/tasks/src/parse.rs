//! Reading and writing one task line (REQ-TASK-1 to REQ-TASK-3, REQ-TASK-6, REQ-TASK-7).
//!
//! `analyze` finds the task and the exact span of every metadata token in the line. The writers
//! replace or remove those spans and change nothing else, which is what makes "only the target line
//! changes" checkable (REQ-TASK-6).

use std::ops::Range;

use crate::contract::{
    Date, DateField, MetadataChange, Priority, QuickAddOptions, Recurrence, Task, TaskError,
    TextEdit, Time, ToggleOptions, Toggled, WriterFormat,
};
use crate::dates::{format_date, from_days, next, parse_date, parse_rule, to_days};

const DUE: char = '\u{1F4C5}';
const START: char = '\u{1F6EB}';
const SCHEDULED: char = '\u{23F3}';
const CREATED: char = '\u{2795}';
const DONE: char = '\u{2705}';
const CANCELLED: char = '\u{274C}';
const REPEAT: char = '\u{1F501}';
const HIGHEST: char = '\u{1F53A}';
const HIGH: char = '\u{23EB}';
const MEDIUM: char = '\u{1F53C}';
const LOW: char = '\u{1F53D}';
const LOWEST: char = '\u{23EC}';
const ID: char = '\u{1F194}';
const DEPENDS: char = '\u{26D4}';
const VS16: char = '\u{FE0F}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Date(DateField),
    Priority,
    Recurrence,
    Id,
    Depends,
}

#[derive(Clone, Debug)]
struct Span {
    slot: Slot,
    range: Range<usize>,
    /// For an inline field, the key as written.
    inline_key: Option<String>,
}

struct Analysis {
    task: Task,
    spans: Vec<Span>,
    /// Byte range of the status character.
    status: Range<usize>,
}

fn is_marker_emoji(c: char) -> bool {
    matches!(
        c,
        DUE | START
            | SCHEDULED
            | CREATED
            | DONE
            | CANCELLED
            | REPEAT
            | HIGHEST
            | HIGH
            | MEDIUM
            | LOW
            | LOWEST
            | ID
            | DEPENDS
    )
}

fn date_field_of(c: char) -> Option<DateField> {
    Some(match c {
        DUE => DateField::Due,
        START => DateField::Start,
        SCHEDULED => DateField::Scheduled,
        CREATED => DateField::Created,
        DONE => DateField::Done,
        CANCELLED => DateField::Cancelled,
        _ => return None,
    })
}

fn emoji_of(field: DateField) -> char {
    match field {
        DateField::Due => DUE,
        DateField::Start => START,
        DateField::Scheduled => SCHEDULED,
        DateField::Created => CREATED,
        DateField::Done => DONE,
        DateField::Cancelled => CANCELLED,
    }
}

fn field_name(field: DateField) -> &'static str {
    match field {
        DateField::Due => "due",
        DateField::Start => "start",
        DateField::Scheduled => "scheduled",
        DateField::Created => "created",
        DateField::Done => "done",
        DateField::Cancelled => "cancelled",
    }
}

fn field_by_name(name: &str) -> Option<DateField> {
    Some(match name {
        "due" => DateField::Due,
        "start" => DateField::Start,
        "scheduled" => DateField::Scheduled,
        "created" => DateField::Created,
        "done" => DateField::Done,
        "cancelled" | "canceled" => DateField::Cancelled,
        _ => return None,
    })
}

fn supports_time(field: DateField) -> bool {
    matches!(
        field,
        DateField::Due | DateField::Start | DateField::Scheduled
    )
}

fn set_date_slot(task: &mut Task, field: DateField, d: Date) -> bool {
    let slot = match field {
        DateField::Due => &mut task.due,
        DateField::Start => &mut task.start,
        DateField::Scheduled => &mut task.scheduled,
        DateField::Created => &mut task.created,
        DateField::Done => &mut task.done,
        DateField::Cancelled => &mut task.cancelled,
    };
    if slot.is_some() {
        return false;
    }
    *slot = Some(d);
    true
}

fn set_time_slot(task: &mut Task, field: DateField, time: Option<Time>) {
    let slot = match field {
        DateField::Due => &mut task.due_time,
        DateField::Start => &mut task.start_time,
        DateField::Scheduled => &mut task.scheduled_time,
        _ => return,
    };
    *slot = time;
}

fn date_of(task: &Task, field: DateField) -> Option<Date> {
    match field {
        DateField::Due => task.due,
        DateField::Start => task.start,
        DateField::Scheduled => task.scheduled,
        DateField::Created => task.created,
        DateField::Done => task.done,
        DateField::Cancelled => task.cancelled,
    }
}

fn time_of(task: &Task, field: DateField) -> Option<Time> {
    match field {
        DateField::Due => task.due_time,
        DateField::Start => task.start_time,
        DateField::Scheduled => task.scheduled_time,
        _ => None,
    }
}

fn looks_like_time_token(text: &str) -> bool {
    !text.is_empty() && text.contains(':') && text.chars().all(|c| c.is_ascii_digit() || c == ':')
}

/// Parse an inline field's value as a date and, for the time-bearing fields, an optional
/// ` HH:MM` suffix. A invalid time-like suffix does not discard the valid date; arbitrary extra
/// text keeps the field unparsed as before.
fn parse_inline_date(value: &str, allow_time: bool) -> Option<(Date, Option<Time>)> {
    if value.len() < 10 || !value.is_char_boundary(10) {
        return None;
    }
    let date = parse_date(&value[..10])?;
    let rest = &value[10..];
    if rest.is_empty() {
        return Some((date, None));
    }
    if !allow_time || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let token = rest.trim();
    if let Some(t) = Time::parse(token) {
        return Some((date, Some(t)));
    }
    if looks_like_time_token(token) {
        return Some((date, None));
    }
    None
}

fn priority_emoji(p: Priority) -> char {
    match p {
        Priority::Highest => HIGHEST,
        Priority::High => HIGH,
        Priority::Medium => MEDIUM,
        Priority::Low => LOW,
        Priority::Lowest => LOWEST,
    }
}

fn priority_of_emoji(c: char) -> Option<Priority> {
    Some(match c {
        HIGHEST => Priority::Highest,
        HIGH => Priority::High,
        MEDIUM => Priority::Medium,
        LOW => Priority::Low,
        LOWEST => Priority::Lowest,
        _ => return None,
    })
}

pub(crate) fn priority_word(p: Priority) -> &'static str {
    match p {
        Priority::Highest => "highest",
        Priority::High => "high",
        Priority::Medium => "medium",
        Priority::Low => "low",
        Priority::Lowest => "lowest",
    }
}

pub(crate) fn priority_by_word(w: &str) -> Option<Priority> {
    Some(match w.to_lowercase().as_str() {
        "highest" => Priority::Highest,
        "high" => Priority::High,
        "medium" => Priority::Medium,
        "low" => Priority::Low,
        "lowest" => Priority::Lowest,
        _ => return None,
    })
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Parse a task line and locate its metadata tokens.
///
/// The grammar is the one canonical task grammar shared with the index and the editor: an
/// optional run of blockquote prefixes (`>`, each optionally followed by white space), a marker
/// (`-`, `*`, `+`, or digits with a `.` or `)` delimiter), any run of white space (spaces or
/// tabs), `[c]`, then end-of-line or a run of white space. Leading indentation and quote
/// prefixes are recorded in `indent` (bytes before the marker), never a validity rule: the
/// index extracts rows from raw lines (it strips quote prefixes only for its own test, the row
/// keeps the raw line), and the editor renders quoted checkboxes, so both must parse here or
/// `tasks_from_rows` silently drops them. Every span is measured from the actual bytes; no
/// writer may assume a one-space form.
fn analyze(line: &str) -> Option<Analysis> {
    let bytes = line.as_bytes();
    let mut pos = 0;
    loop {
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'>' {
            pos += 1;
            continue;
        }
        break;
    }
    let indent = pos;
    let rest = &line[pos..];
    let after_marker = if matches!(rest.as_bytes().first(), Some(b'-' | b'*' | b'+')) {
        pos + 1
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
            pos + digits + 1
        } else {
            return None;
        }
    };
    // Any run of white space after the marker (at least one character), then `[c]`.
    let mut after = after_marker;
    if after >= bytes.len() || !matches!(bytes[after], b' ' | b'\t') {
        return None;
    }
    while after < bytes.len() && matches!(bytes[after], b' ' | b'\t') {
        after += 1;
    }
    if bytes.get(after) != Some(&b'[') {
        return None;
    }
    let status_start = after + 1;
    let status = line[status_start..].chars().next()?;
    let close = status_start + status.len_utf8();
    if bytes.get(close) != Some(&b']') {
        return None;
    }
    let status_range = status_start..close;
    // End-of-line after `]`, or any run of white space; the body starts after the run.
    let mut body_start = close + 1;
    if body_start < bytes.len() && !matches!(bytes[body_start], b' ' | b'\t') {
        return None;
    }
    while body_start < bytes.len() && matches!(bytes[body_start], b' ' | b'\t') {
        body_start += 1;
    }
    let body = &line[body_start..];

    let mut task = Task {
        status,
        indent,
        description: String::new(),
        due: None,
        due_time: None,
        start: None,
        start_time: None,
        scheduled: None,
        scheduled_time: None,
        created: None,
        done: None,
        cancelled: None,
        recurrence: None,
        priority: None,
        id: None,
        depends_on: Vec::new(),
        tags: Vec::new(),
    };
    let mut spans: Vec<Span> = Vec::new();

    let mut i = 0;
    while i < body.len() {
        let c = body[i..].chars().next().unwrap_or(' ');
        let clen = c.len_utf8();
        let at = body_start + i;
        // Metadata emoji must start a word.
        let word_start = i == 0 || body[..i].ends_with(char::is_whitespace);
        if is_marker_emoji(c) && word_start {
            let mut j = i + clen;
            if body[j..].starts_with(VS16) {
                j += VS16.len_utf8();
            }
            if let Some(field) = date_field_of(c) {
                let ws = body[j..].len() - body[j..].trim_start().len();
                let ds = j + ws;
                if body.len() >= ds + 10
                    && body.is_char_boundary(ds + 10)
                    && let Some(d) = parse_date(&body[ds..ds + 10])
                {
                    let boundary = body[ds + 10..]
                        .chars()
                        .next()
                        .is_none_or(|n| n.is_whitespace() || is_marker_emoji(n));
                    if boundary {
                        let date_end = ds + 10;
                        let mut span_end = date_end;
                        let mut time = None;
                        if supports_time(field) {
                            let after = &body[date_end..];
                            let ws2 = after.len() - after.trim_start().len();
                            if ws2 > 0 {
                                let ts = date_end + ws2;
                                if body.len() >= ts + 5
                                    && body.is_char_boundary(ts + 5)
                                    && let Some(t) = Time::parse(&body[ts..ts + 5])
                                {
                                    let after_time = body[ts + 5..].chars().next();
                                    if after_time
                                        .is_none_or(|n| n.is_whitespace() || is_marker_emoji(n))
                                    {
                                        time = Some(t);
                                        span_end = ts + 5;
                                    }
                                }
                            }
                        }
                        if set_date_slot(&mut task, field, d) {
                            set_time_slot(&mut task, field, time);
                            spans.push(Span {
                                slot: Slot::Date(field),
                                range: at..body_start + span_end,
                                inline_key: None,
                            });
                            i = span_end;
                            continue;
                        }
                    }
                }
            } else if c == REPEAT {
                let ws = body[j..].len() - body[j..].trim_start().len();
                let ts = j + ws;
                // The rule runs to the next metadata emoji, inline field or block id.
                let mut te = split_block_id(body).0.len().max(ts);
                for (k, ch) in body[ts..te].char_indices() {
                    let k = ts + k;
                    if is_marker_emoji(ch) || (ch == '[' && body[k..].contains("::")) {
                        te = k;
                        break;
                    }
                }
                let text = body[ts..te].trim_end();
                if task.recurrence.is_none()
                    && let Some(r) = parse_rule(text)
                {
                    task.recurrence = Some(r);
                    spans.push(Span {
                        slot: Slot::Recurrence,
                        range: at..body_start + ts + text.len(),
                        inline_key: None,
                    });
                    i = ts + text.len();
                    continue;
                }
            } else if let Some(p) = priority_of_emoji(c) {
                if task.priority.is_none() {
                    task.priority = Some(p);
                    spans.push(Span {
                        slot: Slot::Priority,
                        range: at..body_start + j,
                        inline_key: None,
                    });
                    i = j;
                    continue;
                }
            } else if c == ID {
                let ws = body[j..].len() - body[j..].trim_start().len();
                let ts = j + ws;
                let len = body[ts..]
                    .chars()
                    .take_while(|&x| is_id_char(x))
                    .map(char::len_utf8)
                    .sum::<usize>();
                if len > 0 && task.id.is_none() {
                    task.id = Some(body[ts..ts + len].to_string());
                    spans.push(Span {
                        slot: Slot::Id,
                        range: at..body_start + ts + len,
                        inline_key: None,
                    });
                    i = ts + len;
                    continue;
                }
            } else if c == DEPENDS {
                let ws = body[j..].len() - body[j..].trim_start().len();
                let ts = j + ws;
                let len = body[ts..]
                    .chars()
                    .take_while(|&x| is_id_char(x) || x == ',')
                    .map(char::len_utf8)
                    .sum::<usize>();
                if len > 0 && task.depends_on.is_empty() {
                    task.depends_on = body[ts..ts + len]
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    spans.push(Span {
                        slot: Slot::Depends,
                        range: at..body_start + ts + len,
                        inline_key: None,
                    });
                    i = ts + len;
                    continue;
                }
            }
        } else if c == '['
            && let Some(close) = body[i..].find(']')
        {
            let inner = &body[i + 1..i + close];
            if let Some((key, value)) = inner.split_once("::") {
                let key_l = key.trim().to_lowercase();
                let value = value.trim();
                let end = body_start + i + close + 1;
                let mut accepted: Option<Slot> = None;
                if let Some(field) = field_by_name(&key_l) {
                    if let Some((d, t)) = parse_inline_date(value, supports_time(field))
                        && set_date_slot(&mut task, field, d)
                    {
                        set_time_slot(&mut task, field, t);
                        accepted = Some(Slot::Date(field));
                    }
                } else if key_l == "priority" {
                    if let Some(p) = priority_by_word(value)
                        && task.priority.is_none()
                    {
                        task.priority = Some(p);
                        accepted = Some(Slot::Priority);
                    }
                } else if key_l == "recurrence" || key_l == "repeat" {
                    if let Some(r) = parse_rule(value)
                        && task.recurrence.is_none()
                    {
                        task.recurrence = Some(r);
                        accepted = Some(Slot::Recurrence);
                    }
                } else if key_l == "id" {
                    if !value.is_empty() && value.chars().all(is_id_char) && task.id.is_none() {
                        task.id = Some(value.to_string());
                        accepted = Some(Slot::Id);
                    }
                } else if (key_l == "dependson" || key_l == "depends_on")
                    && task.depends_on.is_empty()
                {
                    task.depends_on = value
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !task.depends_on.is_empty() {
                        accepted = Some(Slot::Depends);
                    }
                }
                if let Some(slot) = accepted {
                    spans.push(Span {
                        slot,
                        range: at..end,
                        inline_key: Some(key.trim().to_string()),
                    });
                    i = end - body_start;
                    continue;
                }
            }
        }
        i += clen;
    }

    // The description is the body without the metadata spans, words in their original order.
    let mut kept = String::new();
    let mut at = 0;
    let mut sorted: Vec<&Span> = spans.iter().collect();
    sorted.sort_by_key(|s| s.range.start);
    for s in sorted {
        kept.push_str(&body[at..s.range.start - body_start]);
        kept.push(' ');
        at = s.range.end - body_start;
    }
    kept.push_str(&body[at..]);
    task.description = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    task.tags = tags_in(&task.description);
    Some(Analysis {
        task,
        spans,
        status: status_range,
    })
}

fn tags_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(rest) = word.strip_prefix('#') {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
                .collect();
            let name = name.trim_end_matches('/').to_string();
            if !name.is_empty() && !name.chars().all(|c| c.is_ascii_digit()) && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out
}

/// Parse a line as a task.
pub(crate) fn parse_task(line: &str) -> Option<Task> {
    analyze(line).map(|a| a.task)
}

fn render_date(
    writer_inline: bool,
    key: Option<&str>,
    field: DateField,
    date: Date,
    time: Option<Time>,
) -> String {
    let date = format_date(date);
    let time = time
        .filter(|_| supports_time(field))
        .map(|t| format!(" {}", t.format()))
        .unwrap_or_default();
    if writer_inline {
        format!("[{}:: {date}{time}]", key.unwrap_or(field_name(field)))
    } else {
        format!("{} {date}{time}", emoji_of(field))
    }
}

fn render_slot(
    writer_inline: bool,
    key: Option<&str>,
    change: &MetadataChange,
    time: Option<Time>,
) -> Option<String> {
    match change {
        MetadataChange::Date(field, Some(d)) => {
            Some(render_date(writer_inline, key, *field, *d, time))
        }
        MetadataChange::Priority(Some(p)) => Some(if writer_inline {
            format!("[{}:: {}]", key.unwrap_or("priority"), priority_word(*p))
        } else {
            priority_emoji(*p).to_string()
        }),
        MetadataChange::Recurrence(Some(text)) => Some(if writer_inline {
            format!("[{}:: {text}]", key.unwrap_or("recurrence"))
        } else {
            format!("{REPEAT} {text}")
        }),
        MetadataChange::Id(Some(id)) => Some(if writer_inline {
            format!("[{}:: {id}]", key.unwrap_or("id"))
        } else {
            format!("{ID} {id}")
        }),
        _ => None,
    }
}

fn slot_of(change: &MetadataChange) -> Slot {
    match change {
        MetadataChange::Date(f, _) | MetadataChange::Time(f, _) => Slot::Date(*f),
        MetadataChange::Priority(_) => Slot::Priority,
        MetadataChange::Recurrence(_) => Slot::Recurrence,
        MetadataChange::Id(_) => Slot::Id,
    }
}

/// Remove a span and one adjoining white-space character (a space or a tab, before the span
/// when there is one, otherwise after it).
fn remove_span(line: &str, range: &Range<usize>) -> String {
    let mut start = range.start;
    let mut end = range.end;
    let bytes = line.as_bytes();
    if start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
        start -= 1;
    } else if end < bytes.len() && matches!(bytes[end], b' ' | b'\t') {
        end += 1;
    }
    format!("{}{}", &line[..start], &line[end..])
}

/// A line and its block id: `task ^id` is `("task", " ^id")`. The second part is empty without one.
fn split_block_id(line: &str) -> (&str, &str) {
    let trimmed = line.trim_end();
    let at = trimmed.rfind(" ^").filter(|at| {
        let id = &trimmed[at + 2..];
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    match at {
        Some(at) => (&line[..at], &trimmed[at..]),
        None => (line, ""),
    }
}

pub(crate) fn set_meta(
    line: &str,
    change: &MetadataChange,
    writer: WriterFormat,
) -> Result<String, TaskError> {
    let analysis = analyze(line).ok_or(TaskError::NotATask)?;
    if let MetadataChange::Time(field, time) = change {
        let Some(span) = analysis.spans.iter().find(|s| s.slot == Slot::Date(*field)) else {
            return Ok(line.to_string());
        };
        if !supports_time(*field) {
            return Ok(line.to_string());
        }
        let date = date_of(&analysis.task, *field).ok_or(TaskError::NotATask)?;
        let text = render_date(
            span.inline_key.is_some(),
            span.inline_key.as_deref(),
            *field,
            date,
            *time,
        );
        return Ok(format!(
            "{}{}{}",
            &line[..span.range.start],
            text,
            &line[span.range.end..]
        ));
    }
    let slot = slot_of(change);
    let existing = analysis.spans.iter().find(|s| s.slot == slot);
    let removal = matches!(
        change,
        MetadataChange::Date(_, None)
            | MetadataChange::Priority(None)
            | MetadataChange::Recurrence(None)
            | MetadataChange::Id(None)
    );
    match (existing, removal) {
        (Some(span), true) => Ok(remove_span(line, &span.range)),
        (None, true) => Ok(line.to_string()),
        (Some(span), false) => {
            let inline = span.inline_key.is_some();
            let preserved_time = match change {
                MetadataChange::Date(field, Some(_)) => time_of(&analysis.task, *field),
                _ => None,
            };
            let text = render_slot(inline, span.inline_key.as_deref(), change, preserved_time)
                .ok_or(TaskError::NotATask)?;
            Ok(format!(
                "{}{}{}",
                &line[..span.range.start],
                text,
                &line[span.range.end..]
            ))
        }
        (None, false) => {
            let text = render_slot(writer == WriterFormat::InlineFields, None, change, None)
                .ok_or(TaskError::NotATask)?;
            // A block id only counts at the end of its line, and links point at it (E10).
            let (body, id) = split_block_id(line);
            Ok(format!("{} {text}{id}", body.trim_end()))
        }
    }
}

/// Toggle a task line; the result is one line or, for a recurring task, two.
pub(crate) fn toggle_line(
    line: &str,
    today: Date,
    options: &ToggleOptions,
) -> Result<Toggled, TaskError> {
    let analysis = analyze(line).ok_or(TaskError::NotATask)?;
    let task = &analysis.task;
    let with_status = |new: char| -> String {
        format!(
            "{}{}{}",
            &line[..analysis.status.start],
            new,
            &line[analysis.status.end..]
        )
    };
    if task.is_done() {
        let reopened = with_status(' ');
        let out = set_meta(
            &reopened,
            &MetadataChange::Date(DateField::Done, None),
            options.writer,
        )?;
        return Ok(Toggled { lines: vec![out] });
    }
    let mut completed = with_status('x');
    if options.stamp_done_date {
        completed = set_meta(
            &completed,
            &MetadataChange::Date(DateField::Done, Some(today)),
            options.writer,
        )?;
    }
    let mut lines = vec![completed];
    if let Some(rule) = &task.recurrence
        && let Some(next_line) = next_occurrence_line(line, &analysis, rule, today, options)?
    {
        lines.push(next_line);
    }
    Ok(Toggled { lines })
}

fn next_occurrence_line(
    line: &str,
    analysis: &Analysis,
    rule: &Recurrence,
    today: Date,
    options: &ToggleOptions,
) -> Result<Option<String>, TaskError> {
    let task = &analysis.task;
    let Some(anchor) = task.due.or(task.scheduled).or(task.start) else {
        return Ok(None);
    };
    let target = next(rule, anchor, today);
    let shift = to_days(target) - to_days(anchor);
    let mut out = format!(
        "{}{}{}",
        &line[..analysis.status.start],
        ' ',
        &line[analysis.status.end..]
    );
    for (field, date) in [
        (DateField::Due, task.due),
        (DateField::Scheduled, task.scheduled),
        (DateField::Start, task.start),
    ] {
        if let Some(d) = date {
            let moved = from_days(to_days(d) + shift);
            out = set_meta(
                &out,
                &MetadataChange::Date(field, Some(moved)),
                options.writer,
            )?;
        }
    }
    // A new occurrence is not done yet.
    out = set_meta(
        &out,
        &MetadataChange::Date(DateField::Done, None),
        options.writer,
    )?;
    // Links to the block mean the task that was done, and an id names one block (E10).
    out = split_block_id(&out).0.trim_end().to_string();
    // Nor is it the completed occurrence: it must not claim the same 🆔 id (the completed line
    // above keeps it, so stripping the spawn loses nothing and two live lines never claim one
    // id). A created date it carries is refreshed to the toggle day, as `quick_add` stamps a
    // line written today; a line with no created date gains none.
    out = set_meta(&out, &MetadataChange::Id(None), options.writer)?;
    if task.created.is_some() {
        out = set_meta(
            &out,
            &MetadataChange::Date(DateField::Created, Some(today)),
            options.writer,
        )?;
    }
    Ok(Some(out))
}

/// FNV-1a over the bytes of the line.
pub(crate) fn hash_line(line: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in line.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The targeted edit of an in-place toggle.
pub(crate) fn verified(
    file_text: &str,
    line_no: usize,
    expected_hash: u64,
    today: Date,
    options: &ToggleOptions,
) -> Result<TextEdit, TaskError> {
    let mut start = 0;
    let mut found: Option<(usize, usize, bool)> = None;
    for (n, raw) in file_text.split('\n').enumerate() {
        let has_break = start + raw.len() < file_text.len();
        if n == line_no {
            let crlf = raw.ends_with('\r');
            let content = if crlf { &raw[..raw.len() - 1] } else { raw };
            found = Some((
                start,
                start + content.len(),
                crlf || (!has_break && file_text.contains("\r\n")),
            ));
            break;
        }
        start += raw.len() + 1;
    }
    let (s, e, crlf) = found.ok_or(TaskError::Changed)?;
    let line = &file_text[s..e];
    if hash_line(line) != expected_hash {
        return Err(TaskError::Changed);
    }
    let toggled = toggle_line(line, today, options)?;
    let nl = if crlf { "\r\n" } else { "\n" };
    Ok(TextEdit {
        range: s..e,
        text: toggled.lines.join(nl),
    })
}

/// Append a captured task to the inbox text.
pub(crate) fn quick_add_edit(
    inbox_text: &str,
    task_text: &str,
    today: Date,
    options: &QuickAddOptions,
) -> TextEdit {
    let nl = if inbox_text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut line = format!("- [ ] {}", task_text.trim());
    if options.stamp_created {
        let date = format_date(today);
        match options.writer.unwrap_or(WriterFormat::Emoji) {
            WriterFormat::Emoji => line.push_str(&format!(" {CREATED} {date}")),
            WriterFormat::InlineFields => line.push_str(&format!(" [created:: {date}]")),
        }
    }
    let prefix = if inbox_text.is_empty() || inbox_text.ends_with('\n') {
        ""
    } else {
        nl
    };
    TextEdit {
        range: inbox_text.len()..inbox_text.len(),
        text: format!("{prefix}{line}{nl}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn metadata_is_found_and_removed_from_the_description() {
        let t = parse_task("- [ ] Pay rent \u{1F4C5} 2026-10-12 \u{23EB} #home").expect("task");
        assert_eq!(t.description, "Pay rent #home");
        assert_eq!(t.due, Some(d(2026, 10, 12)));
        assert_eq!(t.priority, Some(Priority::High));
        assert_eq!(t.tags, ["home"]);
    }

    #[test]
    fn replacing_and_removing_keep_the_rest_of_the_line() {
        let line = "- [ ] a \u{1F4C5} 2026-10-12 \u{23EB} tail";
        let set = set_meta(
            line,
            &MetadataChange::Date(DateField::Due, Some(d(2026, 11, 1))),
            WriterFormat::Emoji,
        )
        .expect("set");
        assert_eq!(set, "- [ ] a \u{1F4C5} 2026-11-01 \u{23EB} tail");
        let gone = set_meta(
            line,
            &MetadataChange::Date(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("set");
        assert_eq!(gone, "- [ ] a \u{23EB} tail");
    }

    #[test]
    fn a_recurring_task_gets_a_next_line() {
        let line = "- [ ] Pay \u{1F4C5} 2026-10-12 \u{1F501} every month";
        let out = toggle_line(line, d(2026, 10, 20), &ToggleOptions::default()).expect("toggle");
        assert_eq!(out.lines.len(), 2);
        assert_eq!(
            out.lines[1],
            "- [ ] Pay \u{1F4C5} 2026-11-12 \u{1F501} every month"
        );
    }

    #[test]
    fn verified_edits_cover_one_line() {
        let file = "# T\r\n\r\n- [ ] one\r\nnext\r\n";
        let e = verified(
            file,
            2,
            hash_line("- [ ] one"),
            d(2026, 10, 12),
            &ToggleOptions::default(),
        )
        .expect("edit");
        assert_eq!(&file[e.range], "- [ ] one");
    }
}
