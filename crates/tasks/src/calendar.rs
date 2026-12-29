//! Calendar aggregation and todo-list grouping. Pure functions; nothing here depends on `today`.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::contract::{
    CalendarDay, CalendarEntry, CalendarFilter, CalendarKind, Date, IndexedAppointment,
    IndexedTask, Task, TaskScope, TodoList,
};

fn task_is_done(task: &Task) -> bool {
    task.is_done() || task.status == '-'
}

fn scope_matches(scope: TaskScope, done: bool) -> bool {
    match scope {
        TaskScope::Open => !done,
        TaskScope::Done => done,
        TaskScope::All => true,
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    needle_lower.is_empty() || haystack.to_lowercase().contains(needle_lower)
}

fn tag_matches(tags: &[String], wanted: &str) -> bool {
    let tag = wanted.trim().trim_start_matches('#');
    tags.iter()
        .any(|t| t == tag || t.starts_with(&format!("{tag}/")))
}

fn note_title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let bytes = name.as_bytes();
    if bytes.len() >= 3 && bytes[bytes.len() - 3..].eq_ignore_ascii_case(b".md") {
        name[..name.len() - 3].to_string()
    } else {
        name.to_string()
    }
}

fn compare_entries(a: &CalendarEntry, b: &CalendarEntry) -> Ordering {
    match (a.start, b.start) {
        (None, None) => {}
        (None, Some(_)) => return Ordering::Less,
        (Some(_), None) => return Ordering::Greater,
        (Some(x), Some(y)) => {
            let c = x.cmp(&y);
            if c != Ordering::Equal {
                return c;
            }
            let c = a.end.cmp(&b.end);
            if c != Ordering::Equal {
                return c;
            }
        }
    }
    let rank = |k: CalendarKind| match k {
        CalendarKind::Appointment => 0,
        CalendarKind::Task => 1,
    };
    rank(a.kind)
        .cmp(&rank(b.kind))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        .then_with(|| a.path.cmp(&b.path))
        .then_with(|| a.line.cmp(&b.line))
}

pub(crate) fn calendar_days(
    appointments: &[IndexedAppointment],
    tasks: &[IndexedTask],
    from: Date,
    to: Date,
    filter: &CalendarFilter,
) -> Vec<CalendarDay> {
    if from > to {
        return Vec::new();
    }
    let query = filter.query.trim().to_lowercase();
    let mut by_date: BTreeMap<Date, Vec<CalendarEntry>> = BTreeMap::new();

    if filter.show_appointments {
        for row in appointments {
            let a = &row.appointment;
            if a.date < from || a.date > to {
                continue;
            }
            if let Some(tag) = &filter.tag
                && !tag_matches(&a.tags, tag)
            {
                continue;
            }
            if !query.is_empty()
                && !contains_ci(&a.title, &query)
                && !contains_ci(&row.path, &query)
                && !contains_ci(&row.text, &query)
            {
                continue;
            }
            by_date.entry(a.date).or_default().push(CalendarEntry {
                kind: CalendarKind::Appointment,
                date: a.date,
                start: a.start,
                end: a.end,
                title: a.title.clone(),
                path: row.path.clone(),
                line: row.line,
                line_start: row.line_start,
                text: row.text.clone(),
                done: false,
                task: None,
            });
        }
    }

    if filter.show_tasks {
        for row in tasks {
            let task = &row.task;
            let Some(date) = task.scheduled.or(task.due) else {
                continue;
            };
            if date < from || date > to {
                continue;
            }
            let start = if task.scheduled.is_some() {
                task.scheduled_time
            } else {
                task.due_time
            };
            let done = task_is_done(task);
            if !scope_matches(filter.task_scope, done) {
                continue;
            }
            if let Some(tag) = &filter.tag
                && !tag_matches(&task.tags, tag)
            {
                continue;
            }
            if !query.is_empty()
                && !contains_ci(&task.description, &query)
                && !contains_ci(&row.path, &query)
                && !contains_ci(&row.text, &query)
            {
                continue;
            }
            by_date.entry(date).or_default().push(CalendarEntry {
                kind: CalendarKind::Task,
                date,
                start,
                end: None,
                title: task.description.clone(),
                path: row.path.clone(),
                line: row.line,
                line_start: row.line_start,
                text: row.text.clone(),
                done,
                task: Some(task.clone()),
            });
        }
    }

    let mut days = Vec::new();
    let mut date = from;
    loop {
        let mut entries = by_date.remove(&date).unwrap_or_default();
        entries.sort_by(compare_entries);
        days.push(CalendarDay { date, entries });
        if date == to {
            break;
        }
        date = date.add_days(1);
    }
    days
}

pub(crate) fn todo_lists(tasks: &[IndexedTask], scope: TaskScope, query: &str) -> Vec<TodoList> {
    let q = query.trim().to_lowercase();
    let mut by_path: BTreeMap<String, Vec<IndexedTask>> = BTreeMap::new();
    for row in tasks {
        let task = &row.task;
        if !scope_matches(scope, task_is_done(task)) {
            continue;
        }
        let title = note_title(&row.path);
        if !q.is_empty()
            && !contains_ci(&task.description, &q)
            && !contains_ci(&row.path, &q)
            && !contains_ci(&title, &q)
        {
            continue;
        }
        by_path
            .entry(row.path.clone())
            .or_default()
            .push(row.clone());
    }
    by_path
        .into_iter()
        .map(|(path, mut list)| {
            list.sort_by_key(|t| t.line);
            let title = note_title(&path);
            TodoList {
                path,
                title,
                tasks: list,
            }
        })
        .collect()
}
