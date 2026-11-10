//! Saved views: filter, group, sort, limit, and their TOML form (REQ-TASK-5).

use std::cmp::Ordering;

use crate::contract::{
    Date, DueRange, Group, GroupBy, IndexedTask, Priority, SortKey, StatusFilter, TaskError,
    TaskFilter, View,
};
use crate::dates::{format_date, from_days, parse_date, to_days};
use crate::parse::{priority_by_word, priority_word};

fn matches(filter: &TaskFilter, t: &IndexedTask, today: Date) -> bool {
    let task = &t.task;
    match filter {
        TaskFilter::Status(StatusFilter::Todo) => task.is_todo(),
        TaskFilter::Status(StatusFilter::Done) => task.is_done(),
        TaskFilter::Status(StatusFilter::Custom) => !task.is_todo() && !task.is_done(),
        TaskFilter::Status(StatusFilter::NotDone) => !task.is_done(),
        TaskFilter::Due(range) => match (range, task.due) {
            (DueRange::None, due) => due.is_none(),
            (_, None) => false,
            (DueRange::Overdue, Some(d)) => d < today,
            (DueRange::Today, Some(d)) => d == today,
            (DueRange::NextDays(n), Some(d)) => {
                d >= today && d <= from_days(to_days(today) + i64::from(*n))
            }
            (DueRange::Between(from, to), Some(d)) => {
                from.is_none_or(|f| d >= f) && to.is_none_or(|e| d <= e)
            }
        },
        TaskFilter::Tag(tag) => {
            let tag = tag.trim_start_matches('#');
            task.tags
                .iter()
                .any(|x| x == tag || x.starts_with(&format!("{tag}/")))
        }
        TaskFilter::Path(prefix) => t.path.starts_with(prefix.as_str()),
        TaskFilter::Priority(p) => task.priority == Some(*p),
    }
}

fn cmp_option<T: Ord>(a: Option<T>, b: Option<T>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare(key: SortKey, a: &IndexedTask, b: &IndexedTask) -> Ordering {
    match key {
        SortKey::Due => cmp_option(a.task.due, b.task.due),
        SortKey::Priority => cmp_option(a.task.priority, b.task.priority),
        SortKey::Path => (&a.path, a.line).cmp(&(&b.path, b.line)),
        SortKey::Description => a
            .task
            .description
            .to_lowercase()
            .cmp(&b.task.description.to_lowercase()),
    }
}

fn priority_title(p: Option<Priority>) -> String {
    match p {
        Some(Priority::Highest) => "Highest",
        Some(Priority::High) => "High",
        Some(Priority::Medium) => "Medium",
        Some(Priority::Low) => "Low",
        Some(Priority::Lowest) => "Lowest",
        None => "No priority",
    }
    .to_string()
}

/// Run a view over tasks.
pub(crate) fn apply(view: &View, tasks: &[IndexedTask], today: Date) -> Vec<Group> {
    let mut kept: Vec<IndexedTask> = tasks
        .iter()
        .filter(|t| view.filters.iter().all(|f| matches(f, t, today)))
        .cloned()
        .collect();
    for key in view.sort.iter().rev() {
        kept.sort_by(|a, b| compare(*key, a, b));
    }
    let mut groups: Vec<Group> = match view.group_by {
        None => {
            if kept.is_empty() {
                Vec::new()
            } else {
                vec![Group {
                    title: String::new(),
                    tasks: kept,
                }]
            }
        }
        Some(by) => {
            // Titles with a sort key so that groups come out in a sensible order.
            let mut keyed: Vec<(String, String, Vec<IndexedTask>)> = Vec::new();
            for t in kept {
                let (order, title) = match by {
                    GroupBy::Path => (t.path.clone(), t.path.clone()),
                    GroupBy::Due => match t.task.due {
                        Some(d) => (format_date(d), format_date(d)),
                        None => ("\u{10FFFF}".to_string(), "No due date".to_string()),
                    },
                    GroupBy::Priority => {
                        let n = t.task.priority.map_or(9, |p| p as u8);
                        (format!("{n}"), priority_title(t.task.priority))
                    }
                    GroupBy::Status => (t.task.status.to_string(), t.task.status.to_string()),
                };
                match keyed.iter_mut().find(|(_, existing, _)| *existing == title) {
                    Some((_, _, list)) => list.push(t),
                    None => keyed.push((order, title, vec![t])),
                }
            }
            keyed.sort_by(|a, b| a.0.cmp(&b.0));
            keyed
                .into_iter()
                .map(|(_, title, tasks)| Group { title, tasks })
                .collect()
        }
    };
    if let Some(limit) = view.limit {
        let mut left = limit;
        for g in &mut groups {
            g.tasks.truncate(left);
            left -= g.tasks.len();
        }
        groups.retain(|g| !g.tasks.is_empty());
    }
    groups
}

// ---- TOML ------------------------------------------------------------------------------------

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn group_name(g: GroupBy) -> &'static str {
    match g {
        GroupBy::Path => "path",
        GroupBy::Due => "due",
        GroupBy::Priority => "priority",
        GroupBy::Status => "status",
    }
}

fn sort_name(s: SortKey) -> &'static str {
    match s {
        SortKey::Due => "due",
        SortKey::Priority => "priority",
        SortKey::Path => "path",
        SortKey::Description => "description",
    }
}

fn status_name(s: StatusFilter) -> &'static str {
    match s {
        StatusFilter::Todo => "todo",
        StatusFilter::Done => "done",
        StatusFilter::Custom => "custom",
        StatusFilter::NotDone => "not_done",
    }
}

/// Write a view as TOML.
pub(crate) fn to_toml(view: &View) -> String {
    let mut out = String::new();
    if let Some(g) = view.group_by {
        out.push_str(&format!("group_by = {}\n", quote(group_name(g))));
    }
    if !view.sort.is_empty() {
        let items: Vec<String> = view.sort.iter().map(|s| quote(sort_name(*s))).collect();
        out.push_str(&format!("sort = [{}]\n", items.join(", ")));
    }
    if let Some(l) = view.limit {
        out.push_str(&format!("limit = {l}\n"));
    }
    for f in &view.filters {
        out.push_str("\n[[filters]]\n");
        match f {
            TaskFilter::Status(s) => {
                out.push_str(&format!(
                    "type = \"status\"\nvalue = {}\n",
                    quote(status_name(*s))
                ));
            }
            TaskFilter::Due(r) => {
                out.push_str("type = \"due\"\n");
                match r {
                    DueRange::Overdue => out.push_str("range = \"overdue\"\n"),
                    DueRange::Today => out.push_str("range = \"today\"\n"),
                    DueRange::NextDays(n) => {
                        out.push_str(&format!("range = \"next_days\"\ndays = {n}\n"));
                    }
                    DueRange::Between(a, b) => {
                        out.push_str("range = \"between\"\n");
                        if let Some(a) = a {
                            out.push_str(&format!("from = {}\n", quote(&format_date(*a))));
                        }
                        if let Some(b) = b {
                            out.push_str(&format!("to = {}\n", quote(&format_date(*b))));
                        }
                    }
                    DueRange::None => out.push_str("range = \"none\"\n"),
                }
            }
            TaskFilter::Tag(t) => out.push_str(&format!("type = \"tag\"\nvalue = {}\n", quote(t))),
            TaskFilter::Path(p) => {
                out.push_str(&format!("type = \"path\"\nvalue = {}\n", quote(p)))
            }
            TaskFilter::Priority(p) => {
                out.push_str(&format!(
                    "type = \"priority\"\nvalue = {}\n",
                    quote(priority_word(*p))
                ));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Int(u64),
    List(Vec<String>),
}

fn bad(msg: impl Into<String>) -> TaskError {
    TaskError::BadView(msg.into())
}

/// Read one quoted string starting at `s` (which begins with `"`); returns it and the rest.
fn read_string(s: &str) -> Result<(String, &str), TaskError> {
    let mut chars = s.char_indices();
    chars.next();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &s[i + 1..])),
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                _ => return Err(bad("unknown escape in a string")),
            },
            other => out.push(other),
        }
    }
    Err(bad("unterminated string"))
}

fn parse_value(text: &str) -> Result<Value, TaskError> {
    let t = text.trim();
    if t.starts_with('"') {
        let (s, rest) = read_string(t)?;
        if !rest.trim().is_empty() && !rest.trim().starts_with('#') {
            return Err(bad("text after a string"));
        }
        Ok(Value::Str(s))
    } else if let Some(stripped) = t.strip_prefix('[') {
        let mut rest = stripped.trim_start();
        let mut items = Vec::new();
        loop {
            if let Some(after) = rest.strip_prefix(']') {
                if !after.trim().is_empty() && !after.trim().starts_with('#') {
                    return Err(bad("text after an array"));
                }
                return Ok(Value::List(items));
            }
            if !rest.starts_with('"') {
                return Err(bad("an array of strings is expected"));
            }
            let (s, after) = read_string(rest)?;
            items.push(s);
            rest = after.trim_start();
            if let Some(after) = rest.strip_prefix(',') {
                rest = after.trim_start();
            } else if !rest.starts_with(']') {
                return Err(bad("expected , or ] in an array"));
            }
        }
    } else {
        let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty()
            || !t[digits.len()..].trim().is_empty() && !t[digits.len()..].trim().starts_with('#')
        {
            return Err(bad(format!("cannot read the value {t:?}")));
        }
        Ok(Value::Int(
            digits.parse().map_err(|_| bad("number too large"))?,
        ))
    }
}

type Table = Vec<(String, Value)>;

fn get<'a>(t: &'a Table, key: &str) -> Option<&'a Value> {
    t.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn get_str<'a>(t: &'a Table, key: &str) -> Result<Option<&'a str>, TaskError> {
    match get(t, key) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s)),
        Some(_) => Err(bad(format!("{key} must be a string"))),
    }
}

fn filter_from(t: &Table) -> Result<TaskFilter, TaskError> {
    let kind = get_str(t, "type")?.ok_or_else(|| bad("a filter needs a type"))?;
    let value = |t: &Table| -> Result<String, TaskError> {
        get_str(t, "value")?
            .map(str::to_string)
            .ok_or_else(|| bad("a filter needs a value"))
    };
    Ok(match kind {
        "status" => TaskFilter::Status(match value(t)?.as_str() {
            "todo" => StatusFilter::Todo,
            "done" => StatusFilter::Done,
            "custom" => StatusFilter::Custom,
            "not_done" => StatusFilter::NotDone,
            other => return Err(bad(format!("unknown status filter {other:?}"))),
        }),
        "due" => {
            let date = |key: &str| -> Result<Option<Date>, TaskError> {
                match get_str(t, key)? {
                    None => Ok(None),
                    Some(s) => parse_date(s)
                        .map(Some)
                        .ok_or_else(|| bad(format!("bad date {s:?}"))),
                }
            };
            TaskFilter::Due(
                match get_str(t, "range")?.ok_or_else(|| bad("a due filter needs a range"))? {
                    "overdue" => DueRange::Overdue,
                    "today" => DueRange::Today,
                    "next_days" => match get(t, "days") {
                        Some(Value::Int(n)) => DueRange::NextDays(
                            u32::try_from(*n).map_err(|_| bad("days too large"))?,
                        ),
                        _ => return Err(bad("next_days needs days")),
                    },
                    "between" => DueRange::Between(date("from")?, date("to")?),
                    "none" => DueRange::None,
                    other => return Err(bad(format!("unknown due range {other:?}"))),
                },
            )
        }
        "tag" => TaskFilter::Tag(value(t)?),
        "path" => TaskFilter::Path(value(t)?),
        "priority" => TaskFilter::Priority(
            priority_by_word(&value(t)?).ok_or_else(|| bad("unknown priority"))?,
        ),
        other => return Err(bad(format!("unknown filter type {other:?}"))),
    })
}

/// Read a view from TOML.
pub(crate) fn from_toml(name: &str, text: &str) -> Result<View, TaskError> {
    let mut top: Table = Vec::new();
    let mut filters: Vec<Table> = Vec::new();
    let mut in_filter = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[filters]]" {
            filters.push(Vec::new());
            in_filter = true;
            continue;
        }
        if line.starts_with('[') {
            return Err(bad(format!("unknown table {line:?}")));
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| bad(format!("cannot read the line {line:?}")))?;
        let key = key.trim().to_string();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(bad(format!("bad key {key:?}")));
        }
        let value = parse_value(value)?;
        let table = if in_filter {
            filters.last_mut().ok_or_else(|| bad("internal"))?
        } else {
            &mut top
        };
        if table.iter().any(|(k, _)| *k == key) {
            return Err(bad(format!("duplicate key {key:?}")));
        }
        table.push((key, value));
    }
    let mut view = View {
        name: name.to_string(),
        ..View::default()
    };
    for (key, value) in &top {
        match (key.as_str(), value) {
            ("group_by", Value::Str(s)) => {
                view.group_by = Some(match s.as_str() {
                    "path" => GroupBy::Path,
                    "due" => GroupBy::Due,
                    "priority" => GroupBy::Priority,
                    "status" => GroupBy::Status,
                    other => return Err(bad(format!("unknown group_by {other:?}"))),
                });
            }
            ("sort", Value::List(items)) => {
                for s in items {
                    view.sort.push(match s.as_str() {
                        "due" => SortKey::Due,
                        "priority" => SortKey::Priority,
                        "path" => SortKey::Path,
                        "description" => SortKey::Description,
                        other => return Err(bad(format!("unknown sort key {other:?}"))),
                    });
                }
            }
            ("limit", Value::Int(n)) => {
                view.limit = Some(usize::try_from(*n).map_err(|_| bad("limit too large"))?);
            }
            (other, _) => return Err(bad(format!("unknown or mistyped key {other:?}"))),
        }
    }
    for f in &filters {
        view.filters.push(filter_from(f)?);
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_survives_toml() {
        let v = View {
            name: "w".to_string(),
            filters: vec![
                TaskFilter::Due(DueRange::Between(
                    Some(Date {
                        year: 2026,
                        month: 10,
                        day: 1,
                    }),
                    None,
                )),
                TaskFilter::Path("My \"Folder\"/".to_string()),
            ],
            group_by: Some(GroupBy::Due),
            sort: vec![SortKey::Priority],
            limit: Some(3),
        };
        assert_eq!(from_toml("w", &to_toml(&v)), Ok(v));
    }

    #[test]
    fn broken_toml_is_a_bad_view() {
        assert!(matches!(
            from_toml("x", "this = [is not valid toml"),
            Err(TaskError::BadView(_))
        ));
        assert!(matches!(
            from_toml("x", "group_by = \"astrology\""),
            Err(TaskError::BadView(_))
        ));
        assert!(matches!(
            from_toml("x", "limit = \"3\""),
            Err(TaskError::BadView(_))
        ));
    }
}
