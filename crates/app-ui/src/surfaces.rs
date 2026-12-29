//! The vault-wide lists behind the Tasks, frontmatter index and Graph surfaces (D260, SURF-3/4/5), computed from a session.
//!
//! Notes in the session's resolved template folder (`Session::is_template_path`) are left out of all three: a
//! template's unchecked tasks, placeholder fields and links are not the vault's. The window draws these lists;
//! keeping them here, over `&dyn Session`, lets the acceptance tests check the exclusion on a real session.

use regolith_markdown_index::{NoteInfo, PropertyRow};
use regolith_markdown_tasks::{
    Date, IndexedAppointment, IndexedTask, Task, appointments_from_rows, tasks_from_rows,
};
use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_workspace::Session;

use crate::graphview::{LinkTo, NoteEntry};

fn is_template(session: &dyn Session, path: &str) -> bool {
    VaultPath::new(path).is_ok_and(|p| session.is_template_path(&p))
}

/// Every task of the vault from the index, in index order, without the template folder's.
pub fn vault_tasks(session: &dyn Session) -> Vec<IndexedTask> {
    tasks_from_rows(&session.index().tasks())
        .into_iter()
        .filter(|t| !is_template(session, &t.path))
        .collect()
}

/// Every appointment of the vault from the index, without the template folder's.
///
/// Appointments are ordinary Markdown lines the index reports through `Index::appointments()`: a
/// date, an optional time or time range, a title and optional tags, parsed by the tasks crate. The
/// window only displays them; calendar editing is not offered here.
pub fn vault_appointments(session: &dyn Session) -> Vec<IndexedAppointment> {
    let rows = session.index().appointments();
    appointments_from_rows(&rows)
        .into_iter()
        .filter(|a| !is_template(session, &a.path))
        .collect()
}

/// Today by the application's clock, as the tasks crate's calendar date.
pub fn today_date() -> Date {
    let civil = crate::folders::today();
    Date {
        year: civil.year,
        month: civil.month,
        day: civil.day,
    }
}

/// Days in a calendar month, with the Gregorian leap-year rule.
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        // Not a month: no calendar has a day outside 1..=31, and none has one here.
        _ => 30,
    }
}

/// The date moved by whole months, keeping the day where the target month has it and clamping to
/// its last day otherwise.
pub fn add_months(date: Date, delta: i32) -> Date {
    let months = date.year * 12 + i32::from(date.month) - 1 + delta;
    let year = months.div_euclid(12);
    let month = (months.rem_euclid(12) + 1) as u8;
    let day = date.day.min(days_in_month(year, month));
    Date { year, month, day }
}

/// The first and last day of the month containing `date`, inclusive.
pub fn month_bounds(date: Date) -> (Date, Date) {
    let first = Date {
        year: date.year,
        month: date.month,
        day: 1,
    };
    let last = Date {
        year: date.year,
        month: date.month,
        day: days_in_month(date.year, date.month),
    };
    (first, last)
}

/// Byte offset of the start of a zero-based line, as the editor positions its caret.
///
/// Line 0 starts at byte 0; a line past the last one clamps to `text.len()`. The scan counts `\n`
/// bytes only, so a CRLF line ending moves the next line past both bytes.
pub fn line_offset(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    let mut current = 0usize;
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            current += 1;
            if current == line {
                return i + 1;
            }
        }
    }
    text.len()
}

/// Which tasks the Tasks view lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskShow {
    /// Neither done nor cancelled.
    #[default]
    Open,
    /// Done or cancelled.
    Done,
    /// Every task.
    All,
}

/// The heading a task stands under in the Tasks view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskGroup {
    Overdue,
    Today,
    Later,
    NoDate,
    Done,
}

/// Whether nothing is left to do: done, or cancelled (`-`).
pub fn task_is_closed(task: &Task) -> bool {
    task.is_done() || task.status == '-'
}

/// The day a task asks for attention: when it is due, or when it is planned.
pub fn task_day(task: &Task) -> Option<Date> {
    task.due.or(task.scheduled)
}

/// The tasks to list, most urgent first: by group, then by day, then as they stand in the vault. Finished
/// tasks come last, the newest first.
pub fn listed_tasks(
    tasks: Vec<IndexedTask>,
    show: TaskShow,
    today: Date,
) -> Vec<(TaskGroup, IndexedTask)> {
    let mut out: Vec<(TaskGroup, IndexedTask)> = tasks
        .into_iter()
        .filter(|t| match show {
            TaskShow::Open => !task_is_closed(&t.task),
            TaskShow::Done => task_is_closed(&t.task),
            TaskShow::All => true,
        })
        .map(|t| {
            let group = match task_day(&t.task) {
                _ if task_is_closed(&t.task) => TaskGroup::Done,
                Some(day) if day < today => TaskGroup::Overdue,
                Some(day) if day == today => TaskGroup::Today,
                Some(_) => TaskGroup::Later,
                None => TaskGroup::NoDate,
            };
            (group, t)
        })
        .collect();
    out.sort_by(|(a, x), (b, y)| {
        a.cmp(b).then_with(|| match a {
            TaskGroup::Done => y.task.done.cmp(&x.task.done),
            _ => task_day(&x.task).cmp(&task_day(&y.task)),
        })
    });
    out
}

/// Every note of the vault with its typed frontmatter properties, without the template folder's notes.
pub fn frontmatter_index_notes(session: &dyn Session) -> Vec<(NoteInfo, Vec<PropertyRow>)> {
    let index = session.index();
    index
        .notes()
        .into_iter()
        .filter(|n| !is_template(session, &n.path))
        .map(|n| {
            let props = index.properties(&n.path);
            (n, props)
        })
        .collect()
}

/// The graph's notes: every note but the template folder's, each with its links (a link into the template
/// folder is dropped too, so no template node comes back as a link target).
pub(crate) fn graph_entries(session: &dyn Session) -> Vec<NoteEntry> {
    let index = session.index();
    index
        .notes()
        .into_iter()
        .filter(|n| !is_template(session, &n.path))
        .map(|info| {
            let links = index
                .links_from(&info.path)
                .into_iter()
                .filter(|row| {
                    !row.target
                        .as_deref()
                        .is_some_and(|t| is_template(session, t))
                })
                .map(|row| LinkTo {
                    target: row.target,
                    target_text: row.target_text,
                    kind: row.kind,
                })
                .collect();
            NoteEntry {
                path: info.path,
                title: info.title,
                tags: info.tags,
                links,
            }
        })
        .collect()
}

/// The ids of the graph's nodes (note paths, attachment paths and ghost labels), sorted: what the graph view
/// would draw, before its own filters.
pub fn graph_node_ids(session: &dyn Session) -> Vec<String> {
    let mut ids: Vec<String> = crate::graphview::graph_from_notes(&graph_entries(session))
        .nodes
        .into_iter()
        .map(|n| n.id)
        .collect();
    ids.sort();
    ids
}

/// The frontmatter index surface (D260, SURF-4): a read-only table over the vault's `.md` notes, with a `Note`
/// column and then one column per frontmatter key that at least one row has, in alphabetical order. It is built
/// from indexed properties, not from Obsidian `.base` files. A row without a key has an empty cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontmatterIndex {
    /// The property columns, after `Note`.
    pub columns: Vec<String>,
    /// The rows.
    pub rows: Vec<FrontmatterIndexRow>,
}

/// One note of the frontmatter index.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontmatterIndexRow {
    /// The note's vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// One cell per column of [`FrontmatterIndex::columns`]; empty when the note has no such key.
    pub cells: Vec<String>,
}

fn value_text(value: &regolith_markdown_syntax::PropertyValue) -> String {
    use regolith_markdown_syntax::PropertyValue as V;
    match value {
        V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
        V::List(items) => items.join(", "),
        V::TypedList(items) => items
            .iter()
            .map(|item| match item {
                V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
                V::List(list) => list.join(", "),
                V::TypedList(inner) => inner.len().to_string(),
                V::Number(n) => n.to_string(),
                V::Checkbox(b) => b.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", "),
        V::Number(n) => n.to_string(),
        V::Checkbox(b) => b.to_string(),
    }
}

/// The table for `notes` (from [`frontmatter_index_notes`]), rows in the order given.
pub fn frontmatter_index(notes: &[(NoteInfo, Vec<PropertyRow>)]) -> FrontmatterIndex {
    let mut columns: Vec<String> = notes
        .iter()
        .flat_map(|(_, props)| props.iter().map(|p| p.key.clone()))
        .collect();
    columns.sort();
    columns.dedup();
    let rows = notes
        .iter()
        .map(|(note, props)| FrontmatterIndexRow {
            path: note.path.clone(),
            title: note.title.clone(),
            cells: columns
                .iter()
                .map(|c| {
                    props
                        .iter()
                        .find(|p| &p.key == c)
                        .map(|p| value_text(&p.value))
                        .unwrap_or_default()
                })
                .collect(),
        })
        .collect();
    FrontmatterIndex { columns, rows }
}

/// The most rows a panel draws at once. The filter reaches the rest.
pub const PANEL_ROWS: usize = 500;

/// The places of the rows with every word of `filter` in one of their texts, whatever the case, and how many
/// there are in all. At most [`PANEL_ROWS`] places come back.
pub fn matching_rows<'a, T, I>(
    rows: &'a [T],
    filter: &str,
    texts: impl Fn(&'a T) -> I,
) -> (Vec<usize>, usize)
where
    I: Iterator<Item = &'a str>,
{
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let mut found = Vec::new();
    let mut total = 0;
    for (i, row) in rows.iter().enumerate() {
        let hit = words.is_empty() || {
            let texts: Vec<String> = texts(row).map(str::to_lowercase).collect();
            words.iter().all(|w| texts.iter().any(|t| t.contains(w)))
        };
        if hit {
            total += 1;
            if found.len() < PANEL_ROWS {
                found.push(i);
            }
        }
    }
    (found, total)
}

/// Sort the rows by a column: `None` is the `Note` column, `Some(i)` a property column. Text compares without case;
/// empty cells go last either way.
pub fn sort_frontmatter_index(
    table: &mut FrontmatterIndex,
    column: Option<usize>,
    ascending: bool,
) {
    let key = |r: &FrontmatterIndexRow| -> String {
        match column {
            None => r.title.to_lowercase(),
            Some(i) => r.cells.get(i).map(|c| c.to_lowercase()).unwrap_or_default(),
        }
    };
    table.rows.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        match (ka.is_empty(), kb.is_empty()) {
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ if ascending => ka.cmp(&kb),
            _ => kb.cmp(&ka),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_needs_every_word_and_says_how_many_rows_match() {
        let rows = [["Plan", "projects/alpha"], ["Plan", "notes"], ["Café", ""]];
        let find = |filter| matching_rows(&rows, filter, |r| r.iter().copied());
        assert_eq!(find(""), (vec![0, 1, 2], 3));
        assert_eq!(find("ALPHA plan"), (vec![0], 1));
        assert_eq!(find("CAFÉ"), (vec![2], 1));
        assert_eq!(find("plan beta"), (vec![], 0));
        let many = vec!["x"; PANEL_ROWS + 7];
        let (found, total) = matching_rows(&many, "x", |r| std::iter::once(*r));
        assert_eq!((found.len(), total), (PANEL_ROWS, PANEL_ROWS + 7));
    }

    #[test]
    fn tasks_are_listed_by_urgency_and_finished_ones_apart() {
        let rows: Vec<regolith_markdown_index::TaskRow> = [
            "- [ ] plain",
            "- [ ] later 📅 2026-12-30",
            "- [x] old ✅ 2026-12-01",
            "- [ ] late 📅 2026-12-20",
            "- [-] dropped",
            "- [/] today ⏳ 2026-12-22",
            "- [x] new ✅ 2026-12-21",
        ]
        .iter()
        .enumerate()
        .map(|(line, text)| regolith_markdown_index::TaskRow {
            path: "a.md".into(),
            line,
            line_start: 0,
            text: text.to_string(),
        })
        .collect();
        let today = Date {
            year: 2026,
            month: 12,
            day: 22,
        };
        let names = |show| -> Vec<(TaskGroup, String)> {
            listed_tasks(tasks_from_rows(&rows), show, today)
                .into_iter()
                .map(|(group, t)| (group, t.task.description.trim().to_string()))
                .collect()
        };
        let open = [
            (TaskGroup::Overdue, "late".to_string()),
            (TaskGroup::Today, "today".to_string()),
            (TaskGroup::Later, "later".to_string()),
            (TaskGroup::NoDate, "plain".to_string()),
        ];
        assert_eq!(names(TaskShow::Open), open);
        let done = names(TaskShow::Done);
        assert_eq!(done[0], (TaskGroup::Done, "new".to_string()));
        assert_eq!(done.len(), 3);
        assert_eq!(names(TaskShow::All), [open.to_vec(), done].concat());
    }
    use regolith_markdown_syntax::PropertyValue;

    fn note(path: &str, props: &[(&str, &str)]) -> (NoteInfo, Vec<PropertyRow>) {
        let info = NoteInfo {
            path: path.to_string(),
            size: 0,
            mtime_ns: 0,
            title: path.trim_end_matches(".md").to_string(),
            aliases: Vec::new(),
            tags: Vec::new(),
            words: 0,
        };
        let rows = props
            .iter()
            .map(|(k, v)| PropertyRow {
                key: k.to_string(),
                value: PropertyValue::Text(v.to_string()),
            })
            .collect();
        (info, rows)
    }

    #[test]
    fn d260_frontmatter_index_columns_are_every_key_once_and_missing_cells_are_empty() {
        let mut t = frontmatter_index(&[
            note("b.md", &[("status", "done"), ("area", "x")]),
            note("a.md", &[("status", "open")]),
            note("c.md", &[]),
        ]);
        assert_eq!(t.columns, vec!["area".to_string(), "status".to_string()]);
        assert_eq!(t.rows[1].cells, vec![String::new(), "open".to_string()]);
        assert_eq!(t.rows[2].cells, vec![String::new(), String::new()]);
        sort_frontmatter_index(&mut t, Some(1), true);
        let order: Vec<&str> = t.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            order,
            vec!["b.md", "a.md", "c.md"],
            "done < open, empty last"
        );
        sort_frontmatter_index(&mut t, None, false);
        let order: Vec<&str> = t.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(order, vec!["c.md", "b.md", "a.md"]);
    }

    #[test]
    fn calendar_month_arithmetic_crosses_years_and_leap_days() {
        let dec = Date {
            year: 2026,
            month: 12,
            day: 31,
        };
        assert_eq!(
            add_months(dec, 1),
            Date {
                year: 2027,
                month: 1,
                day: 31
            }
        );
        assert_eq!(
            add_months(dec, -12),
            Date {
                year: 2025,
                month: 12,
                day: 31
            }
        );
        let jan31 = Date {
            year: 2024,
            month: 1,
            day: 31,
        };
        assert_eq!(
            add_months(jan31, 1),
            Date {
                year: 2024,
                month: 2,
                day: 29
            },
            "2024 is a leap year"
        );
        assert_eq!(
            add_months(jan31, 13),
            Date {
                year: 2025,
                month: 2,
                day: 28
            }
        );
        assert_eq!(
            month_bounds(Date {
                year: 2026,
                month: 2,
                day: 14
            }),
            (
                Date {
                    year: 2026,
                    month: 2,
                    day: 1
                },
                Date {
                    year: 2026,
                    month: 2,
                    day: 28
                }
            )
        );
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2026, 4), 30);
    }

    #[test]
    fn line_offsets_point_at_the_start_of_the_wanted_line() {
        let text = "one\ntwo\nthree\n";
        assert_eq!(line_offset(text, 0), 0);
        assert_eq!(line_offset(text, 1), 4);
        assert_eq!(line_offset(text, 2), 8);
        assert_eq!(line_offset(text, 9), text.len());
    }

    #[test]
    fn line_offsets_count_crlf_line_breaks_and_clamp_past_the_end() {
        let text = "one\r\ntwo\r\nthree\r\n";
        assert_eq!(line_offset(text, 0), 0);
        assert_eq!(line_offset(text, 1), 5);
        assert_eq!(line_offset(text, 2), 10);
        assert_eq!(line_offset(text, 3), text.len());
        assert_eq!(&text[line_offset(text, 2)..], "three\r\n");
        assert_eq!(line_offset(text, 99), text.len());
        assert_eq!(line_offset("", 0), 0);
        assert_eq!(line_offset("", 5), 0);
        let unterminated = "a\r\nb";
        assert_eq!(line_offset(unterminated, 1), 3);
        assert_eq!(line_offset(unterminated, 2), unterminated.len());
    }
}
