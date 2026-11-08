//! Evaluating a query (6.18.7, REQ-QRY-5 to REQ-QRY-8, REQ-QRY-11, REQ-QRY-12, REQ-QRY-14).
//!
//! `evaluate(query, data, clock, budget, cancel)` reads rows from a [`QueryData`] (the index and
//! nothing else), filters, orders, groups and aggregates them, and returns typed rows plus the
//! facts about truncation. With the same query, data and clock the result is the same rows in the
//! same order. The only things that can change a result without a change of input are the budgets:
//! the time budget and the cancel flag. Nothing here does I/O.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use regolith_markdown_index::fold_text;
use regolith_markdown_tasks::{
    Date, Every, IndexedTask, Priority, Recurrence, Unit, View, Weekday, apply_view,
};

use super::data::{HeadingItem, LinkItem, NoteRow, QueryData, TagItem, TaskItem, is_open};
use super::dates::{Clock, DateExpr, Resolved, resolve, resolve_day};
use super::schema::{self, RowKind, Value};
use super::spec::{
    AggKind, Arg, Bucket, Column, ColumnKind, Cond, FieldRef, Op, Query, Source, ViewKind,
};
use crate::chart::{ChartSpec, Series};
use crate::common::{BlockError, group_thousands, trim_number};

/// Most rows examined by one evaluation (REQ-QRY-7).
pub const MAX_SCAN: usize = 200_000;
/// The default time budget (REQ-QRY-7).
pub const DEFAULT_TIME_BUDGET: Duration = Duration::from_millis(250);

/// The limits of one evaluation. When one is reached the result is partial and says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Most rows to examine.
    pub max_scan: usize,
    /// Wall-clock limit; `None` for none (tests, reference comparisons).
    pub max_time: Option<Duration>,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            max_scan: MAX_SCAN,
            max_time: Some(DEFAULT_TIME_BUDGET),
        }
    }
}

impl Budget {
    /// The scan limit only: the result is then a pure function of the inputs (REQ-QRY-8).
    pub fn scan_only(max_scan: usize) -> Budget {
        Budget {
            max_scan,
            max_time: None,
        }
    }
}

/// One cell of a result row.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// No value.
    Empty,
    /// Text.
    Text(String),
    /// A number; the interface formats it.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// A date or date and time, as `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
    Date(String),
    /// Items such as tags.
    List(Vec<String>),
    /// A link to a note.
    Link {
        /// What is shown.
        text: String,
        /// The note's path.
        path: String,
    },
}

/// What clicking a row does (REQ-QRY-10).
#[derive(Clone, Debug, PartialEq)]
pub enum RowTarget {
    /// Open a note.
    Note {
        /// The path.
        path: String,
    },
    /// Open a note at a heading, found by its text.
    Line {
        /// The path.
        path: String,
        /// The heading's text.
        heading: String,
    },
    /// A task: open its note at its line; its checkbox toggles by the verified edit of REQ-TASK-6.
    Task(IndexedTask),
    /// A tag.
    Tag(String),
}

/// One row of a result.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultRow {
    /// One cell per column.
    pub cells: Vec<Cell>,
    /// What a click does.
    pub target: Option<RowTarget>,
}

/// A group of rows. Without `group` there is one group with no title.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultGroup {
    /// The group's heading.
    pub title: Option<String>,
    /// Its rows.
    pub rows: Vec<ResultRow>,
}

/// The result of a query.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryResult {
    /// The kind of rows the source has.
    pub row_kind: RowKind,
    /// The view to draw.
    pub view: ViewKind,
    /// `title:` of the query.
    pub title: Option<String>,
    /// Column headings.
    pub columns: Vec<String>,
    /// The rows, in groups.
    pub groups: Vec<ResultGroup>,
    /// Whether the query groups.
    pub grouped: bool,
    /// The number of `view: count`.
    pub count: Option<Cell>,
    /// The chart of `view: chart`, when there is something to plot.
    pub chart: Option<ChartSpec>,
    /// Rows that matched (for a grouped table or chart: the number of groups).
    pub total: usize,
    /// Rows or groups shown.
    pub shown: usize,
    /// Fewer were shown than matched.
    pub truncated: bool,
    /// A budget was reached: the result is what was found so far.
    pub partial: bool,
    /// Evaluation was canceled.
    pub canceled: bool,
    /// Rows examined.
    pub scanned: usize,
    /// Text shown when nothing matches.
    pub empty_text: String,
    /// The line that says what is missing: "Showing 200 of 1,432", "Partial result", or empty.
    pub notice: String,
    /// The text alternative: the query's `alt`, else a generated sentence (REQ-BLK-13).
    pub alt: String,
    /// What assistive technology announces: kind of result with row and column counts (REQ-QRY-14).
    pub announcement: String,
}

impl QueryResult {
    /// Rows shown, over all groups.
    pub fn row_count(&self) -> usize {
        self.groups.iter().map(|g| g.rows.len()).sum()
    }
}

enum RowRef<'a> {
    Note(&'a NoteRow),
    Task(&'a TaskItem),
    Link(&'a LinkItem),
    Tag(&'a TagItem),
    Heading(&'a HeadingItem),
}

enum Rows {
    Notes(Vec<NoteRow>),
    Tasks(Vec<TaskItem>),
    Links(Vec<LinkItem>),
    Tags(Vec<TagItem>),
    Headings(Vec<HeadingItem>),
}

impl Rows {
    fn len(&self) -> usize {
        match self {
            Rows::Notes(v) => v.len(),
            Rows::Tasks(v) => v.len(),
            Rows::Links(v) => v.len(),
            Rows::Tags(v) => v.len(),
            Rows::Headings(v) => v.len(),
        }
    }

    fn get(&self, i: usize) -> RowRef<'_> {
        match self {
            Rows::Notes(v) => RowRef::Note(&v[i]),
            Rows::Tasks(v) => RowRef::Task(&v[i]),
            Rows::Links(v) => RowRef::Link(&v[i]),
            Rows::Tags(v) => RowRef::Tag(&v[i]),
            Rows::Headings(v) => RowRef::Heading(&v[i]),
        }
    }
}

fn fmt_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn fmt_time(secs: i64, clock: &Clock) -> String {
    let local = secs + i64::from(clock.utc_offset_secs);
    let tod = local.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}",
        fmt_date(clock.local_date(secs)),
        tod / 3600,
        (tod % 3600) / 60
    )
}

fn weekday_name(w: Weekday) -> &'static str {
    match w {
        Weekday::Monday => "monday",
        Weekday::Tuesday => "tuesday",
        Weekday::Wednesday => "wednesday",
        Weekday::Thursday => "thursday",
        Weekday::Friday => "friday",
        Weekday::Saturday => "saturday",
        Weekday::Sunday => "sunday",
    }
}

fn recurrence_text(r: &Recurrence) -> String {
    let base = match &r.every {
        Every::Interval { n, unit } => {
            let u = match unit {
                Unit::Day => "day",
                Unit::Week => "week",
                Unit::Month => "month",
                Unit::Year => "year",
            };
            if *n == 1 {
                format!("every {u}")
            } else {
                format!("every {n} {u}s")
            }
        }
        Every::Weekdays(days) => format!(
            "every {}",
            days.iter()
                .map(|d| weekday_name(*d))
                .collect::<Vec<_>>()
                .join(" and ")
        ),
        Every::MonthDay(d) => format!("every month on day {d}"),
        Every::LastDayOfMonth => "every month on the last day".to_string(),
    };
    if r.when_done {
        format!("{base} when done")
    } else {
        base
    }
}

fn priority_value(p: Priority) -> f64 {
    match p {
        Priority::Highest => 5.0,
        Priority::High => 4.0,
        Priority::Medium => 3.0,
        Priority::Low => 2.0,
        Priority::Lowest => 1.0,
    }
}

fn opt_date(d: Option<Date>) -> Value {
    d.map_or(Value::Null, Value::Date)
}

fn task_status_word(c: char) -> &'static str {
    match c {
        'x' | 'X' => "done",
        '-' => "cancelled",
        _ => "open",
    }
}

fn value_of(row: &RowRef<'_>, field: &FieldRef) -> Value {
    match (row, field) {
        (RowRef::Note(n), FieldRef::Prop(key)) => n
            .props
            .iter()
            .find(|(k, _)| k == key)
            .map_or(Value::Null, |(_, v)| v.clone()),
        (RowRef::Note(n), FieldRef::Std(i)) => {
            use schema::note::*;
            match *i {
                PATH => Value::Text(n.path.clone()),
                NAME => Value::Text(n.name.clone()),
                FOLDER => Value::Text(n.folder.clone()),
                TITLE => Value::Text(n.title.clone()),
                EXT => Value::Text(n.ext.clone()),
                MODIFIED => Value::Time(n.modified_secs),
                SIZE => Value::Num(n.size as f64),
                TAGS => Value::List(n.tags.clone()),
                ALIASES => Value::List(n.aliases.clone()),
                LINKS_OUT => Value::Num(n.links_out as f64),
                LINKS_IN => Value::Num(n.links_in as f64),
                ORPHAN => Value::Bool(n.orphan),
                HEADINGS => Value::Num(n.headings as f64),
                OPEN_TASKS => Value::Num(n.open_tasks as f64),
                UNRESOLVED_LINKS => Value::Num(n.unresolved_links as f64),
                WORDS => Value::Num(n.words as f64),
                _ => Value::Null,
            }
        }
        (RowRef::Task(t), FieldRef::Std(i)) => {
            use schema::task::*;
            let k = &t.indexed.task;
            match *i {
                TEXT => Value::Text(k.description.clone()),
                STATUS => Value::Text(task_status_word(k.status).to_string()),
                DONE => Value::Bool(k.is_done()),
                OPEN => Value::Bool(is_open(k.status)),
                DUE => opt_date(k.due),
                START => opt_date(k.start),
                SCHEDULED => opt_date(k.scheduled),
                CREATED => opt_date(k.created),
                DONE_DATE => opt_date(k.done),
                PRIORITY => k
                    .priority
                    .map_or(Value::Null, |p| Value::Num(priority_value(p))),
                TAGS => Value::List(k.tags.clone()),
                RECURRENCE => k
                    .recurrence
                    .as_ref()
                    .map_or(Value::Null, |r| Value::Text(recurrence_text(r))),
                PATH => Value::Text(t.indexed.path.clone()),
                NAME => Value::Text(t.name.clone()),
                FOLDER => Value::Text(t.folder.clone()),
                LINE => Value::Num((t.indexed.line + 1) as f64),
                HEADING => t.heading.clone().map_or(Value::Null, Value::Text),
                _ => Value::Null,
            }
        }
        (RowRef::Link(l), FieldRef::Std(i)) => {
            use schema::link::*;
            match *i {
                SOURCE => Value::Text(l.source.clone()),
                TARGET => Value::Text(l.target.clone()),
                RESOLVED => Value::Bool(l.resolved),
                KIND => Value::Text(l.kind.to_string()),
                EMBED => Value::Bool(l.embed),
                FRAGMENT => Value::Text(l.fragment.clone()),
                BROKEN => Value::Bool(!l.resolved),
                _ => Value::Null,
            }
        }
        (RowRef::Tag(t), FieldRef::Std(i)) => match *i {
            schema::tag::TAG => Value::Text(t.tag.clone()),
            schema::tag::COUNT => Value::Num(t.count as f64),
            schema::tag::NOTES => Value::Num(t.notes as f64),
            _ => Value::Null,
        },
        (RowRef::Heading(h), FieldRef::Std(i)) => match *i {
            schema::heading::TEXT => Value::Text(h.text.clone()),
            schema::heading::LEVEL => Value::Num(f64::from(h.level)),
            schema::heading::PATH => Value::Text(h.path.clone()),
            _ => Value::Null,
        },
        _ => Value::Null,
    }
}

fn is_empty_value(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Text(s) => s.is_empty(),
        Value::List(l) => l.is_empty(),
        _ => false,
    }
}

/// One comparison operand.
enum Operand<'a> {
    T(&'a str),
    N(f64),
    B(bool),
    D(&'a DateExpr),
}

fn cmp_day(a: Date, b: Date) -> Option<Ordering> {
    Some(a.cmp(&b))
}

/// Order `v` against `o`, or `None` when they cannot be compared.
fn compare(v: &Value, o: &Operand<'_>, clock: &Clock) -> Option<Ordering> {
    match (v, o) {
        (Value::Text(s), Operand::T(a)) => Some(fold_text(s).as_str().cmp(a)),
        (Value::Num(x), Operand::N(y)) => x.partial_cmp(y),
        (Value::Bool(x), Operand::B(y)) => Some(x.cmp(y)),
        (Value::Date(d), Operand::D(e)) => match resolve(e, clock) {
            Resolved::Day(day) => cmp_day(*d, day),
            Resolved::Instant(i) => cmp_day(*d, clock.local_date(i)),
        },
        (Value::Time(t), Operand::D(e)) => match resolve(e, clock) {
            Resolved::Day(day) => cmp_day(clock.local_date(*t), day),
            Resolved::Instant(i) => Some(t.cmp(&i)),
        },
        (Value::Date(_) | Value::Time(_), Operand::T(a)) => {
            let e = super::dates::parse_date_expr(a).ok()?;
            compare(v, &Operand::D(&e), clock)
        }
        (Value::Num(x), Operand::T(a)) => x.partial_cmp(&a.trim().parse::<f64>().ok()?),
        (Value::Text(s), Operand::N(y)) => s.trim().parse::<f64>().ok()?.partial_cmp(y),
        _ => None,
    }
}

fn list_has(list: &[String], folded: &str) -> bool {
    list.iter().any(|t| {
        let t = fold_text(t);
        t == folded
            || (t.len() > folded.len()
                && t.starts_with(folded)
                && t.as_bytes()[folded.len()] == b'/')
    })
}

fn operands<'a>(arg: &'a Arg) -> Vec<Operand<'a>> {
    match arg {
        Arg::Text(t) => vec![Operand::T(t)],
        Arg::Num(n) => vec![Operand::N(*n)],
        Arg::Bool(b) => vec![Operand::B(*b)],
        Arg::Date(d) => vec![Operand::D(d)],
        Arg::Texts(v) => v.iter().map(|t| Operand::T(t)).collect(),
        Arg::Nums(v) => v.iter().map(|n| Operand::N(*n)).collect(),
        Arg::Dates(v) => v.iter().map(Operand::D).collect(),
        Arg::Pattern(_) | Arg::Flag(_) => Vec::new(),
    }
}

fn test(v: &Value, op: Op, arg: &Arg, clock: &Clock) -> bool {
    match op {
        Op::Exists => return matches!(arg, Arg::Flag(f) if *f == !is_empty_value(v)),
        Op::Empty => return matches!(arg, Arg::Flag(f) if *f == is_empty_value(v)),
        _ => {}
    }
    if matches!(v, Value::Null) {
        return matches!(op, Op::Not | Op::NotIn);
    }
    let ops = operands(arg);
    if let Value::List(list) = v {
        let any = |ops: &[Operand<'_>]| {
            ops.iter()
                .any(|o| matches!(o, Operand::T(a) if list_has(list, a)))
        };
        return match op {
            Op::Is | Op::Contains | Op::In => any(&ops),
            Op::Not | Op::NotIn => !any(&ops),
            _ => false,
        };
    }
    let eq = |o: &Operand<'_>| compare(v, o, clock) == Some(Ordering::Equal);
    match op {
        Op::Is => ops.first().is_some_and(eq),
        Op::Not => !ops.first().is_some_and(eq),
        Op::In => ops.iter().any(eq),
        Op::NotIn => !ops.iter().any(eq),
        Op::Lt | Op::Before => {
            ops.first().and_then(|o| compare(v, o, clock)) == Some(Ordering::Less)
        }
        Op::Lte => matches!(
            ops.first().and_then(|o| compare(v, o, clock)),
            Some(Ordering::Less | Ordering::Equal)
        ),
        Op::Gt | Op::After => {
            ops.first().and_then(|o| compare(v, o, clock)) == Some(Ordering::Greater)
        }
        Op::Gte => matches!(
            ops.first().and_then(|o| compare(v, o, clock)),
            Some(Ordering::Greater | Ordering::Equal)
        ),
        Op::Between => {
            if ops.len() != 2 {
                return false;
            }
            let lo = compare(v, &ops[0], clock);
            let hi = compare(v, &ops[1], clock);
            matches!(lo, Some(Ordering::Greater | Ordering::Equal))
                && matches!(hi, Some(Ordering::Less | Ordering::Equal))
        }
        Op::Contains | Op::StartsWith | Op::EndsWith => match (v, ops.first()) {
            (Value::Text(s), Some(Operand::T(a))) => {
                let f = fold_text(s);
                match op {
                    Op::Contains => f.contains(a),
                    Op::StartsWith => f.starts_with(a),
                    _ => f.ends_with(a),
                }
            }
            _ => false,
        },
        Op::Matches => match (v, arg) {
            (Value::Text(s), Arg::Pattern(p)) => p.is_match(s),
            _ => false,
        },
        Op::Exists | Op::Empty => false,
    }
}

fn eval_cond(row: &RowRef<'_>, c: &Cond, clock: &Clock) -> bool {
    match c {
        Cond::Test { field, op, arg } => test(&value_of(row, field), *op, arg, clock),
        Cond::And(v) => v.iter().all(|c| eval_cond(row, c, clock)),
        Cond::Or(v) => v.iter().any(|c| eval_cond(row, c, clock)),
        Cond::Not(c) => !eval_cond(row, c, clock),
    }
}

/// A sortable form of a value: text is folded so that its order is the folded order.
fn sort_key(v: Value) -> Value {
    match v {
        Value::Text(s) => Value::Text(fold_text(&s)),
        Value::List(l) => Value::Text(fold_text(&l.join(","))),
        other => other,
    }
}

/// Ascending order of two values of one field; missing values are not compared here.
fn order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.cmp(y),
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        (Value::Time(x), Value::Time(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

/// Missing values last, in both directions.
fn compare_keys(a: &[Value], b: &[Value], desc: &[bool]) -> Ordering {
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let o = match (matches!(x, Value::Null), matches!(y, Value::Null)) {
            (true, true) => Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => {
                let o = order(x, y);
                if desc[i] { o.reverse() } else { o }
            }
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// The bucket a date falls in, as a date (the first day of the bucket).
fn bucket_start(d: Date, b: Bucket, clock: &Clock) -> Date {
    match b {
        Bucket::Day => d,
        Bucket::Week => {
            let idx = |w: Weekday| match w {
                Weekday::Monday => 0i64,
                Weekday::Tuesday => 1,
                Weekday::Wednesday => 2,
                Weekday::Thursday => 3,
                Weekday::Friday => 4,
                Weekday::Saturday => 5,
                Weekday::Sunday => 6,
            };
            d.add_days(-(idx(d.weekday()) - idx(clock.week_start)).rem_euclid(7))
        }
        Bucket::Month => Date { day: 1, ..d },
        Bucket::Year => Date {
            month: 1,
            day: 1,
            ..d
        },
    }
}

/// The group key of a value and its title.
fn group_of(v: &Value, bucket: Option<Bucket>, clock: &Clock) -> (Value, String) {
    let day = match (v, bucket) {
        (Value::Date(d), Some(b)) => Some(bucket_start(*d, b, clock)),
        (Value::Time(t), Some(b)) => Some(bucket_start(clock.local_date(*t), b, clock)),
        _ => None,
    };
    if let Some(d) = day {
        let title = match bucket {
            Some(Bucket::Week) => format!("Week of {}", fmt_date(d)),
            Some(Bucket::Month) => format!("{:04}-{:02}", d.year, d.month),
            Some(Bucket::Year) => format!("{:04}", d.year),
            _ => fmt_date(d),
        };
        return (Value::Date(d), title);
    }
    match v {
        Value::Null => (Value::Null, "(none)".to_string()),
        Value::Text(s) => (
            Value::Text(fold_text(s)),
            if s.is_empty() {
                "(empty)".to_string()
            } else {
                s.clone()
            },
        ),
        Value::Num(n) => (v.clone(), trim_number(*n, 6)),
        Value::Bool(b) => (v.clone(), b.to_string()),
        Value::Date(d) => (v.clone(), fmt_date(*d)),
        Value::Time(t) => (v.clone(), fmt_time(*t, clock)),
        Value::List(l) => (Value::Text(fold_text(&l.join(","))), l.join(", ")),
    }
}

fn cell_of(v: Value, clock: &Clock) -> Cell {
    match v {
        Value::Null => Cell::Empty,
        Value::Text(s) => Cell::Text(s),
        Value::Num(n) => Cell::Number(n),
        Value::Bool(b) => Cell::Bool(b),
        Value::Date(d) => Cell::Date(fmt_date(d)),
        Value::Time(t) => Cell::Date(fmt_time(t, clock)),
        Value::List(l) => Cell::List(l),
    }
}

fn agg_value(kind: AggKind, field: Option<&FieldRef>, rows: &Rows, members: &[usize]) -> Value {
    match kind {
        AggKind::Count => Value::Num(members.len() as f64),
        _ => {
            let Some(field) = field else {
                return Value::Null;
            };
            let nums: Vec<f64> = members
                .iter()
                .filter_map(|&i| match value_of(&rows.get(i), field) {
                    Value::Num(n) => Some(n),
                    _ => None,
                })
                .collect();
            if nums.is_empty() {
                return if kind == AggKind::Sum {
                    Value::Num(0.0)
                } else {
                    Value::Null
                };
            }
            let sum: f64 = nums.iter().sum();
            match kind {
                AggKind::Sum => Value::Num(sum),
                AggKind::Avg => Value::Num(sum / nums.len() as f64),
                AggKind::Min => Value::Num(nums.iter().copied().fold(f64::INFINITY, f64::min)),
                _ => Value::Num(nums.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
            }
        }
    }
}

fn column_label(c: &Column, kind: RowKind) -> String {
    if let Some(l) = &c.label {
        return l.clone();
    }
    match &c.kind {
        ColumnKind::Field(f) => f.name(kind),
        ColumnKind::Agg(AggKind::Count, _) => "count".to_string(),
        ColumnKind::Agg(a, Some(f)) => {
            let w = match a {
                AggKind::Sum => "sum",
                AggKind::Min => "min",
                AggKind::Max => "max",
                _ => "avg",
            };
            format!("{w}({})", f.name(kind))
        }
        ColumnKind::Agg(_, None) => "count".to_string(),
    }
}

fn target_of(row: &RowRef<'_>) -> Option<RowTarget> {
    match row {
        RowRef::Note(n) => Some(RowTarget::Note {
            path: n.path.clone(),
        }),
        RowRef::Task(t) => Some(RowTarget::Task(t.indexed.clone())),
        RowRef::Link(l) => Some(RowTarget::Note {
            path: l.source.clone(),
        }),
        RowRef::Tag(t) => Some(RowTarget::Tag(t.tag.clone())),
        RowRef::Heading(h) => Some(RowTarget::Line {
            path: h.path.clone(),
            heading: h.text.clone(),
        }),
    }
}

fn field_cell(row: &RowRef<'_>, field: &FieldRef, clock: &Clock) -> Cell {
    let v = value_of(row, field);
    // The name of a note is a link to it.
    if let (
        RowRef::Note(n),
        FieldRef::Std(schema::note::NAME | schema::note::TITLE | schema::note::PATH),
    ) = (row, field)
    {
        if let Value::Text(t) = &v {
            return Cell::Link {
                text: t.clone(),
                path: n.path.clone(),
            };
        }
    }
    cell_of(v, clock)
}

struct Gate<'a> {
    budget: &'a Budget,
    cancel: &'a AtomicBool,
    started: Instant,
    partial: bool,
    canceled: bool,
}

impl Gate<'_> {
    /// Check the budgets; true to stop. Called every 256 rows.
    fn stop(&mut self) -> bool {
        if self.cancel.load(AtomicOrdering::Relaxed) {
            self.canceled = true;
            self.partial = true;
            return true;
        }
        if let Some(limit) = self.budget.max_time {
            if self.started.elapsed() > limit {
                self.partial = true;
                return true;
            }
        }
        false
    }
}

fn load_rows(q: &Query, data: &dyn QueryData, clock: &Clock) -> Result<Rows, BlockError> {
    Ok(match &q.source {
        Source::Rows(RowKind::Notes) => Rows::Notes(data.notes()),
        Source::Rows(RowKind::Tasks) => Rows::Tasks(data.tasks()),
        Source::Rows(RowKind::Links) => Rows::Links(data.links()),
        Source::Rows(RowKind::Tags) => Rows::Tags(data.tags()),
        Source::Rows(RowKind::Headings) => Rows::Headings(data.headings()),
        Source::View(name) => {
            let views = data.saved_views();
            let Some(view) = views.iter().find(|v| &v.name == name) else {
                let known: Vec<&str> = views.iter().map(|v| v.name.as_str()).collect();
                return Err(BlockError::whole(if known.is_empty() {
                    format!("there is no saved task view named `{name}`, and no saved views yet")
                } else {
                    format!(
                        "there is no saved task view named `{name}`; the saved views are {}",
                        known.join(", ")
                    )
                }));
            };
            // The saved view is only the filter; the block's own keys refine it (REQ-QRY-11).
            let filter_only = View {
                name: view.name.clone(),
                filters: view.filters.clone(),
                group_by: None,
                sort: Vec::new(),
                limit: None,
            };
            let tasks = data.tasks();
            let indexed: Vec<IndexedTask> = tasks.iter().map(|t| t.indexed.clone()).collect();
            let kept: BTreeSet<(String, usize)> = apply_view(&filter_only, &indexed, clock.today)
                .into_iter()
                .flat_map(|g| g.tasks)
                .map(|t| (t.path, t.line))
                .collect();
            Rows::Tasks(
                tasks
                    .into_iter()
                    .filter(|t| kept.contains(&(t.indexed.path.clone(), t.indexed.line)))
                    .collect(),
            )
        }
    })
}

/// Evaluate `q` over `data` at `clock` within `budget`. `cancel` is read about every 256 rows.
///
/// The error is for what can only be known now: a `view:<name>` that is not saved.
pub fn evaluate(
    q: &Query,
    data: &dyn QueryData,
    clock: &Clock,
    budget: &Budget,
    cancel: &AtomicBool,
) -> Result<QueryResult, BlockError> {
    let kind = q.source.kind();
    let rows = load_rows(q, data, clock)?;
    let mut gate = Gate {
        budget,
        cancel,
        started: Instant::now(),
        partial: false,
        canceled: false,
    };

    // Scan and filter.
    let mut matched: Vec<usize> = Vec::new();
    let mut scanned = 0usize;
    let available = rows.len();
    let limit_scan = available.min(budget.max_scan);
    for i in 0..limit_scan {
        if i % 256 == 0 && gate.stop() {
            break;
        }
        scanned += 1;
        let row = rows.get(i);
        if q.filter.iter().all(|c| eval_cond(&row, c, clock)) {
            matched.push(i);
        }
    }
    if scanned == limit_scan && available > limit_scan {
        gate.partial = true;
    }
    if !gate.canceled && cancel.load(AtomicOrdering::Relaxed) {
        gate.canceled = true;
        gate.partial = true;
    }

    // Order: the group key first, then the sort keys. Stable.
    let desc: Vec<bool> = q.sort.iter().map(|k| k.descending).collect();
    let group_keys: Vec<(Value, String)> = match &q.group {
        Some(g) => matched
            .iter()
            .map(|&i| group_of(&value_of(&rows.get(i), &g.field), g.bucket, clock))
            .collect(),
        None => Vec::new(),
    };
    let sort_keys: Vec<Vec<Value>> = if q.sort.is_empty() {
        Vec::new()
    } else {
        matched
            .iter()
            .map(|&i| {
                q.sort
                    .iter()
                    .map(|k| sort_key(value_of(&rows.get(i), &k.field)))
                    .collect()
            })
            .collect()
    };
    let mut perm: Vec<usize> = (0..matched.len()).collect();
    perm.sort_by(|&a, &b| {
        let mut o = Ordering::Equal;
        if q.group.is_some() {
            o = compare_keys(
                std::slice::from_ref(&group_keys[a].0),
                std::slice::from_ref(&group_keys[b].0),
                &[false],
            );
        }
        if o == Ordering::Equal && !q.sort.is_empty() {
            o = compare_keys(&sort_keys[a], &sort_keys[b], &desc);
        }
        o
    });

    let total_matched = matched.len();
    let ordered: Vec<usize> = perm.iter().map(|&p| matched[p]).collect();
    let ordered_groups: Vec<&(Value, String)> = if q.group.is_some() {
        perm.iter().map(|&p| &group_keys[p]).collect()
    } else {
        Vec::new()
    };

    // Columns.
    let columns: Vec<Column> = if q.columns.is_empty() {
        match (q.view, &q.group) {
            (ViewKind::Table, Some(_)) | (ViewKind::Chart, _) | (ViewKind::Count, _) => {
                vec![Column {
                    kind: ColumnKind::Agg(AggKind::Count, None),
                    label: None,
                }]
            }
            _ => kind
                .default_columns()
                .iter()
                .map(|&i| Column {
                    kind: ColumnKind::Field(FieldRef::Std(i)),
                    label: None,
                })
                .collect(),
        }
    } else {
        q.columns.clone()
    };
    let headings: Vec<String> = columns.iter().map(|c| column_label(c, kind)).collect();

    let mut result = QueryResult {
        row_kind: kind,
        view: q.view,
        title: q.title.clone(),
        columns: headings,
        groups: Vec::new(),
        grouped: q.group.is_some(),
        count: None,
        chart: None,
        total: total_matched,
        shown: 0,
        truncated: false,
        partial: gate.partial,
        canceled: gate.canceled,
        scanned,
        empty_text: q.empty.clone().unwrap_or_else(|| "No results.".to_string()),
        notice: String::new(),
        alt: String::new(),
        announcement: String::new(),
    };

    let make_row = |i: usize| -> ResultRow {
        let row = rows.get(i);
        ResultRow {
            cells: columns
                .iter()
                .map(|c| match &c.kind {
                    ColumnKind::Field(f) => field_cell(&row, f, clock),
                    ColumnKind::Agg(..) => Cell::Empty,
                })
                .collect(),
            target: target_of(&row),
        }
    };

    match q.view {
        ViewKind::Count => {
            let members: Vec<usize> = ordered.clone();
            let v = match columns.first().map(|c| &c.kind) {
                Some(ColumnKind::Agg(a, f)) => agg_value(*a, f.as_ref(), &rows, &members),
                _ => Value::Num(members.len() as f64),
            };
            result.count = Some(cell_of(v, clock));
            result.shown = 1;
        }
        ViewKind::Table | ViewKind::Chart if q.group.is_some() => {
            // One row per group, in group order.
            let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
            let mut last: Option<&Value> = None;
            for (pos, &i) in ordered.iter().enumerate() {
                let (key, title) = ordered_groups[pos];
                let same = last.is_some_and(|l| {
                    compare_keys(std::slice::from_ref(l), std::slice::from_ref(key), &[false])
                        == Ordering::Equal
                        && matches!(l, Value::Null) == matches!(key, Value::Null)
                });
                if same {
                    if let Some(g) = groups.last_mut() {
                        g.1.push(i);
                    }
                } else {
                    groups.push((title.clone(), vec![i]));
                    last = Some(key);
                }
            }
            result.total = groups.len();
            if groups.len() > q.limit {
                groups.truncate(q.limit);
                result.truncated = true;
            }
            result.shown = groups.len();
            if q.view == ViewKind::Table {
                let mut head = vec![
                    q.group
                        .as_ref()
                        .map_or_else(String::new, |g| group_heading(g, kind)),
                ];
                head.extend(columns.iter().map(|c| column_label(c, kind)));
                result.columns = head;
            }
            let mut out_rows = Vec::new();
            let mut chart_labels = Vec::new();
            let mut chart_values = Vec::new();
            for (title, members) in &groups {
                let mut cells = vec![Cell::Text(title.clone())];
                let mut first_agg = None;
                for c in &columns {
                    if let ColumnKind::Agg(a, f) = &c.kind {
                        let v = agg_value(*a, f.as_ref(), &rows, members);
                        if first_agg.is_none() {
                            first_agg = Some(v.clone());
                        }
                        cells.push(cell_of(v, clock));
                    }
                }
                chart_labels.push(title.clone());
                chart_values.push(match first_agg {
                    Some(Value::Num(n)) => n,
                    _ => 0.0,
                });
                out_rows.push(ResultRow {
                    cells,
                    target: None,
                });
            }
            if q.view == ViewKind::Chart {
                if let (Some(def), false) = (&q.chart, out_rows.is_empty()) {
                    let label = columns
                        .first()
                        .map(|c| column_label(c, kind))
                        .unwrap_or_default();
                    let pie_empty = def.chart_type == crate::chart::ChartType::Pie
                        && chart_values.iter().sum::<f64>() <= 0.0;
                    let plotted: Vec<f64> = if def.chart_type == crate::chart::ChartType::Pie {
                        chart_values.iter().map(|v| v.max(0.0)).collect()
                    } else {
                        chart_values.clone()
                    };
                    if !pie_empty {
                        result.chart = Some(ChartSpec {
                            chart_type: def.chart_type,
                            title: def.title.clone().or_else(|| q.title.clone()),
                            alt: q.alt.clone(),
                            x: def.x.clone(),
                            y: def.y.clone(),
                            labels: chart_labels,
                            series: vec![Series {
                                name: Some(label),
                                values: plotted,
                                points: Vec::new(),
                            }],
                            legend: def.legend,
                            height: def.height,
                            stacked: false,
                        });
                    }
                }
            }
            result.groups = vec![ResultGroup {
                title: None,
                rows: out_rows,
            }];
        }
        _ => {
            // Rows, optionally in groups.
            let mut shown = ordered.len();
            if shown > q.limit {
                shown = q.limit;
                result.truncated = true;
            }
            result.shown = shown;
            if q.group.is_none() {
                result.groups = vec![ResultGroup {
                    title: None,
                    rows: ordered[..shown].iter().map(|&i| make_row(i)).collect(),
                }];
            } else {
                let mut groups: Vec<ResultGroup> = Vec::new();
                let mut last: Option<&Value> = None;
                for (pos, &i) in ordered[..shown].iter().enumerate() {
                    let (key, title) = ordered_groups[pos];
                    let same = last.is_some_and(|l| {
                        compare_keys(std::slice::from_ref(l), std::slice::from_ref(key), &[false])
                            == Ordering::Equal
                            && matches!(l, Value::Null) == matches!(key, Value::Null)
                    });
                    if !same {
                        groups.push(ResultGroup {
                            title: Some(title.clone()),
                            rows: Vec::new(),
                        });
                        last = Some(key);
                    }
                    if let Some(g) = groups.last_mut() {
                        g.rows.push(make_row(i));
                    }
                }
                result.groups = groups;
            }
        }
    }

    finish(&mut result, q);
    Ok(result)
}

fn group_heading(g: &super::spec::GroupSpec, kind: RowKind) -> String {
    let name = g.field.name(kind);
    match g.bucket {
        Some(Bucket::Day) => format!("{name} (day)"),
        Some(Bucket::Week) => format!("{name} (week)"),
        Some(Bucket::Month) => format!("{name} (month)"),
        Some(Bucket::Year) => format!("{name} (year)"),
        None => name,
    }
}

/// Fill the notice, the text alternative and the announcement.
fn finish(r: &mut QueryResult, q: &Query) {
    let mut notice: Vec<String> = Vec::new();
    if r.truncated {
        notice.push(format!(
            "Showing {} of {}",
            group_thousands(&r.shown.to_string()),
            group_thousands(&r.total.to_string())
        ));
    }
    if r.canceled {
        notice.push("Canceled".to_string());
    } else if r.partial {
        notice.push("Partial result: the scan or time budget was reached".to_string());
    }
    r.notice = notice.join(". ");
    let cols = r.columns.len();
    let rows = r.row_count();
    let noun = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    r.announcement = match q.view {
        ViewKind::Count => format!(
            "Count: {}",
            match &r.count {
                Some(Cell::Number(n)) => group_thousands(&trim_number(*n, 2)),
                _ => "none".to_string(),
            }
        ),
        ViewKind::Chart => match &r.chart {
            Some(c) => crate::chart::summary(c),
            None => "Chart: no data".to_string(),
        },
        ViewKind::Table => format!(
            "Table with {} and {}",
            noun(rows, "row", "rows"),
            noun(cols, "column", "columns")
        ),
        _ => format!("List of {}", noun(rows, "item", "items")),
    };
    r.alt = match &q.alt {
        Some(a) => a.clone(),
        None => match &q.title {
            Some(t) => format!("{t}. {}", r.announcement),
            None => format!(
                "Query results from {}. {}",
                r.row_kind.word(),
                r.announcement
            ),
        },
    };
}

/// Resolve a date expression of a query for display or testing: the day it means.
pub fn day_of(e: &DateExpr, clock: &Clock) -> Date {
    resolve_day(e, clock)
}
