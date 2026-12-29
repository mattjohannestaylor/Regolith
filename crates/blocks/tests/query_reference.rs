//! REQ-QRY-13: the query parser and evaluator agree with a naive reference implementation on
//! generated vaults and generated queries.
//!
//! The reference does not use the parser, the schema or any code of the crate under test: each
//! generated condition knows how to write itself as YAML and how to test a row with plain loops
//! and `std` string functions. Ordering uses `Vec::sort_by` with its own comparator.

use std::cmp::Ordering;
use std::sync::atomic::AtomicBool;

use regolith_markdown_blocks::query::*;
use regolith_markdown_tasks::{Date, IndexedTask, Priority, Task, Weekday};
use regolith_markdown_testkit::rng::{DEFAULT_SEED, Rng};

const TODAY: Date = Date {
    year: 2026,
    month: 10,
    day: 29,
};

fn clock() -> Clock {
    Clock::from_unix(
        days_from_date(TODAY) * 86_400 + 12 * 3600,
        0,
        Weekday::Monday,
    )
}

/// A date from days since the epoch, by the tasks crate's own arithmetic.
fn date_of(secs: i64) -> Date {
    Date {
        year: 1970,
        month: 1,
        day: 1,
    }
    .add_days(secs.div_euclid(86_400))
}

const TAG_POOL: [&str; 6] = ["a", "a/b", "a/b/c", "d", "e", "ab"];
const WORDS: [&str; 8] = [
    "alpha", "beta", "gamma", "delta", "report", "call", "buy", "plan",
];

fn gen_data(rng: &mut Rng) -> MemoryData {
    let mut data = MemoryData {
        version: 1,
        ..Default::default()
    };
    let n_notes = rng.range_inclusive(20, 60);
    for i in 0..n_notes {
        let path = format!("f{}/n{:03}.md", i % 3, i);
        let mut tags: Vec<String> = Vec::new();
        for t in TAG_POOL {
            if rng.chance(1, 4) {
                tags.push(t.to_string());
            }
        }
        let mut props = Vec::new();
        if rng.chance(1, 2) {
            props.push((
                "rating".to_string(),
                Value::Num(rng.range_inclusive(0, 5) as f64),
            ));
        }
        data.notes.push(NoteRow {
            name: format!("n{i:03}"),
            title: format!("n{i:03}"),
            folder: format!("f{}", i % 3),
            ext: "md".into(),
            modified_secs: clock().now_secs
                - (rng.range_inclusive(0, 120) as i64) * 86_400
                - rng.range_inclusive(0, 80_000) as i64,
            size: rng.range_inclusive(0, 5000) as u64,
            tags,
            aliases: Vec::new(),
            props,
            links_out: 0,
            links_in: 0,
            orphan: rng.chance(1, 3),
            headings: 1,
            open_tasks: 0,
            unresolved_links: 0,
            words: 0,
            path,
        });
    }
    let n_tasks = rng.range_inclusive(30, 120);
    let mut line = 0usize;
    for i in 0..n_tasks {
        let note = &data.notes[i % data.notes.len()];
        line += 1 + rng.range_inclusive(0, 3);
        let status = *rng.pick(&[' ', ' ', ' ', 'x', '-', '/']);
        let due = if rng.chance(2, 3) {
            Some(TODAY.add_days(rng.range_inclusive(0, 60) as i64 - 30))
        } else {
            None
        };
        let priority = match rng.range_inclusive(0, 5) {
            1 => Some(Priority::Lowest),
            2 => Some(Priority::Low),
            3 => Some(Priority::Medium),
            4 => Some(Priority::High),
            5 => Some(Priority::Highest),
            _ => None,
        };
        let mut tags = Vec::new();
        for t in TAG_POOL {
            if rng.chance(1, 6) {
                tags.push(t.to_string());
            }
        }
        let description = format!("{} {}", rng.pick(&WORDS), rng.pick(&WORDS));
        let task = Task {
            status,
            indent: 0,
            description: description.clone(),
            due,
            due_time: None,
            start: None,
            start_time: None,
            scheduled: None,
            scheduled_time: None,
            created: None,
            done: None,
            cancelled: None,
            recurrence: None,
            priority,
            id: None,
            depends_on: Vec::new(),
            tags,
        };
        data.tasks.push(TaskItem {
            indexed: IndexedTask {
                path: note.path.clone(),
                line,
                line_start: line * 30,
                text: format!("- [{status}] {description}"),
                task,
            },
            name: note.name.clone(),
            folder: note.folder.clone(),
            heading: None,
        });
    }
    data.tasks.sort_by(|a, b| {
        a.indexed
            .path
            .cmp(&b.indexed.path)
            .then(a.indexed.line.cmp(&b.indexed.line))
    });
    data
}

fn has_tag(tags: &[String], t: &str) -> bool {
    tags.iter()
        .any(|x| x == t || x.starts_with(&format!("{t}/")))
}

fn prio(p: Priority) -> f64 {
    match p {
        Priority::Highest => 5.0,
        Priority::High => 4.0,
        Priority::Medium => 3.0,
        Priority::Low => 2.0,
        Priority::Lowest => 1.0,
    }
}

#[derive(Clone, Debug)]
enum NC {
    NameContains(String),
    SizeGt(u64),
    SizeBetween(u64, u64),
    TagHas(String),
    Orphan(bool),
    ModBefore(i64),
    RatingGte(f64),
    NoRating,
}

impl NC {
    fn yaml(&self) -> String {
        match self {
            NC::NameContains(s) => format!("name: {{ contains: '{s}' }}"),
            NC::SizeGt(n) => format!("size: {{ gt: {n} }}"),
            NC::SizeBetween(a, b) => format!("size: {{ between: [{a}, {b}] }}"),
            NC::TagHas(t) => format!("tags: {t}"),
            NC::Orphan(b) => format!("orphan: {b}"),
            NC::ModBefore(k) => format!("modified: {{ before: today-{k}d }}"),
            NC::RatingGte(n) => format!("props.rating: {{ gte: {n} }}"),
            NC::NoRating => "props.rating: { exists: false }".to_string(),
        }
    }

    fn test(&self, n: &NoteRow) -> bool {
        match self {
            NC::NameContains(s) => n.name.to_lowercase().contains(s.as_str()),
            NC::SizeGt(x) => n.size > *x,
            NC::SizeBetween(a, b) => n.size >= *a && n.size <= *b,
            NC::TagHas(t) => has_tag(&n.tags, t),
            NC::Orphan(b) => n.orphan == *b,
            NC::ModBefore(k) => date_of(n.modified_secs) < TODAY.add_days(-*k),
            NC::RatingGte(x) => n
                .props
                .iter()
                .any(|(k, v)| k == "rating" && matches!(v, Value::Num(r) if r >= x)),
            NC::NoRating => !n.props.iter().any(|(k, _)| k == "rating"),
        }
    }

    fn generate(rng: &mut Rng) -> NC {
        match rng.range_inclusive(0, 7) {
            0 => NC::NameContains(rng.pick(&["n0", "1", "2", "n00", "9", "x"]).to_string()),
            1 => NC::SizeGt(rng.range_inclusive(0, 5000) as u64),
            2 => {
                let a = rng.range_inclusive(0, 4000) as u64;
                NC::SizeBetween(a, a + rng.range_inclusive(0, 1500) as u64)
            }
            3 => NC::TagHas(rng.pick(&TAG_POOL).to_string()),
            4 => NC::Orphan(rng.chance(1, 2)),
            5 => NC::ModBefore(rng.range_inclusive(0, 120) as i64),
            6 => NC::RatingGte(rng.range_inclusive(0, 5) as f64),
            _ => NC::NoRating,
        }
    }
}

#[derive(Clone, Debug)]
enum TC {
    DueBefore(i64),
    DueNone,
    PrioGte(u8),
    Status(&'static str),
    TagHas(String),
    TextContains(String),
}

impl TC {
    fn yaml(&self) -> String {
        match self {
            TC::DueBefore(k) if *k >= 0 => format!("due: {{ before: today+{k}d }}"),
            TC::DueBefore(k) => format!("due: {{ before: today-{}d }}", -k),
            TC::DueNone => "due: { exists: false }".to_string(),
            TC::PrioGte(n) => format!("priority: {{ gte: {n} }}"),
            TC::Status(s) => format!("status: {s}"),
            TC::TagHas(t) => format!("tags: {t}"),
            TC::TextContains(s) => format!("text: {{ contains: '{s}' }}"),
        }
    }

    fn test(&self, t: &TaskItem) -> bool {
        let k = &t.indexed.task;
        match self {
            TC::DueBefore(d) => k.due.is_some_and(|due| due < TODAY.add_days(*d)),
            TC::DueNone => k.due.is_none(),
            TC::PrioGte(n) => k.priority.is_some_and(|p| prio(p) >= f64::from(*n)),
            TC::Status(s) => {
                let word = match k.status {
                    'x' | 'X' => "done",
                    '-' => "cancelled",
                    _ => "open",
                };
                word == *s
            }
            TC::TagHas(tag) => has_tag(&k.tags, tag),
            TC::TextContains(s) => k.description.to_lowercase().contains(s.as_str()),
        }
    }

    fn generate(rng: &mut Rng) -> TC {
        match rng.range_inclusive(0, 5) {
            0 => TC::DueBefore(rng.range_inclusive(0, 60) as i64 - 30),
            1 => TC::DueNone,
            2 => TC::PrioGte(rng.range_inclusive(1, 5) as u8),
            3 => TC::Status(rng.pick(&["open", "done", "cancelled"])),
            4 => TC::TagHas(rng.pick(&TAG_POOL).to_string()),
            _ => TC::TextContains(rng.pick(&WORDS).to_string()),
        }
    }
}

/// A generated query over one source: all of `and`, one of `or`, none of `not`.
struct Gen<C> {
    and: Vec<C>,
    or: Option<(C, C)>,
    not: Option<C>,
    sort: Vec<(&'static str, bool)>,
    limit: usize,
}

impl<C: Clone> Gen<C> {
    fn make(
        rng: &mut Rng,
        mut one: impl FnMut(&mut Rng) -> C,
        sort_fields: &[&'static str],
    ) -> Gen<C> {
        let and = (0..rng.range_inclusive(0, 3)).map(|_| one(rng)).collect();
        let or = if rng.chance(1, 3) {
            Some((one(rng), one(rng)))
        } else {
            None
        };
        let not = if rng.chance(1, 4) {
            Some(one(rng))
        } else {
            None
        };
        let mut sort = Vec::new();
        for _ in 0..rng.range_inclusive(0, 2) {
            let f = *rng.pick(sort_fields);
            if !sort.iter().any(|(g, _): &(&str, bool)| *g == f) {
                sort.push((f, rng.chance(1, 2)));
            }
        }
        Gen {
            and,
            or,
            not,
            sort,
            limit: rng.range_inclusive(1, 80),
        }
    }

    fn yaml(&self, source: &str, cond: impl Fn(&C) -> String) -> String {
        let mut s = format!("from: {source}\n");
        if !self.and.is_empty() || self.or.is_some() || self.not.is_some() {
            s.push_str("where:\n");
            if !self.and.is_empty() {
                s.push_str("  and:\n");
                for c in &self.and {
                    s.push_str(&format!("    - {}\n", cond(c)));
                }
            }
            if let Some((a, b)) = &self.or {
                s.push_str(&format!("  or:\n    - {}\n    - {}\n", cond(a), cond(b)));
            }
            if let Some(c) = &self.not {
                s.push_str(&format!("  not:\n    {}\n", cond(c)));
            }
        }
        if !self.sort.is_empty() {
            let keys: Vec<String> = self
                .sort
                .iter()
                .map(|(f, d)| {
                    if *d {
                        format!("-{f}")
                    } else {
                        (*f).to_string()
                    }
                })
                .collect();
            s.push_str(&format!("sort: [{}]\n", keys.join(", ")));
        }
        s.push_str(&format!("limit: {}\n", self.limit));
        s
    }

    fn holds(&self, test: impl Fn(&C) -> bool) -> bool {
        self.and.iter().all(&test)
            && self.or.as_ref().is_none_or(|(a, b)| test(a) || test(b))
            && self.not.as_ref().is_none_or(|c| !test(c))
    }
}

fn cmp_opt<T: PartialOrd>(a: Option<T>, b: Option<T>, desc: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let o = x.partial_cmp(&y).unwrap_or(Ordering::Equal);
            if desc { o.reverse() } else { o }
        }
    }
}

fn evaluate_query(src: &str, data: &MemoryData) -> QueryResult {
    let q =
        parse_query(src).unwrap_or_else(|e| panic!("the generated query must parse:\n{src}\n{e}"));
    evaluate(
        &q,
        data,
        &clock(),
        &Budget::scan_only(MAX_SCAN),
        &AtomicBool::new(false),
    )
    .unwrap_or_else(|e| panic!("{src}\n{e}"))
}

fn result_ids(r: &QueryResult) -> Vec<String> {
    r.groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .map(|row| match row.target.as_ref().expect("a target") {
            RowTarget::Note { path } => path.clone(),
            RowTarget::Task(t) => format!("{}:{}", t.path, t.line),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn req_qry_13_the_evaluator_agrees_with_a_naive_reference_on_generated_vaults_and_queries() {
    let mut checked = 0;
    let mut non_empty = 0;
    for round in 0..4u64 {
        let mut rng = Rng::derive(DEFAULT_SEED, &format!("qry13-{round}"));
        let data = gen_data(&mut rng);
        for _ in 0..150 {
            // notes
            let g = Gen::make(&mut rng, NC::generate, &["name", "size", "modified"]);
            let src = g.yaml("notes", NC::yaml);
            let mut rows: Vec<&NoteRow> = data
                .notes
                .iter()
                .filter(|n| g.holds(|c| c.test(n)))
                .collect();
            let matched = rows.len();
            rows.sort_by(|a, b| {
                for (f, desc) in &g.sort {
                    let o = match *f {
                        "name" => cmp_opt(
                            Some(a.name.to_lowercase()),
                            Some(b.name.to_lowercase()),
                            *desc,
                        ),
                        "size" => cmp_opt(Some(a.size), Some(b.size), *desc),
                        _ => cmp_opt(Some(a.modified_secs), Some(b.modified_secs), *desc),
                    };
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                Ordering::Equal
            });
            rows.truncate(g.limit);
            let want: Vec<String> = rows.iter().map(|n| n.path.clone()).collect();
            let got = evaluate_query(&src, &data);
            assert_eq!(result_ids(&got), want, "round {round}\n{src}");
            assert_eq!(got.total, matched, "round {round}\n{src}");
            checked += 1;
            non_empty += usize::from(!want.is_empty());

            // tasks
            let g = Gen::make(&mut rng, TC::generate, &["due", "priority"]);
            let src = g.yaml("tasks", TC::yaml);
            let mut rows: Vec<&TaskItem> = data
                .tasks
                .iter()
                .filter(|t| g.holds(|c| c.test(t)))
                .collect();
            let matched = rows.len();
            rows.sort_by(|a, b| {
                for (f, desc) in &g.sort {
                    let o = match *f {
                        "due" => cmp_opt(
                            a.indexed.task.due.map(|d| (d.year, d.month, d.day)),
                            b.indexed.task.due.map(|d| (d.year, d.month, d.day)),
                            *desc,
                        ),
                        _ => cmp_opt(
                            a.indexed.task.priority.map(prio),
                            b.indexed.task.priority.map(prio),
                            *desc,
                        ),
                    };
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                Ordering::Equal
            });
            rows.truncate(g.limit);
            let want: Vec<String> = rows
                .iter()
                .map(|t| format!("{}:{}", t.indexed.path, t.indexed.line))
                .collect();
            let got = evaluate_query(&src, &data);
            assert_eq!(result_ids(&got), want, "round {round}\n{src}");
            assert_eq!(got.total, matched, "round {round}\n{src}");
            checked += 1;
            non_empty += usize::from(!want.is_empty());
        }
    }
    assert_eq!(checked, 1200);
    assert!(
        non_empty > 300,
        "the generated queries must select something often enough to mean something ({non_empty})"
    );
}

#[test]
fn req_qry_13_grouped_counts_agree_with_a_plain_count_per_group() {
    let mut rng = Rng::derive(DEFAULT_SEED, "qry13-groups");
    let data = gen_data(&mut rng);
    let r = evaluate_query(
        "from: tasks\nview: table\ngroup: status\nlimit: 5000\n",
        &data,
    );
    let mut want = std::collections::BTreeMap::new();
    for t in &data.tasks {
        let word = match t.indexed.task.status {
            'x' | 'X' => "done",
            '-' => "cancelled",
            _ => "open",
        };
        *want.entry(word).or_insert(0.0f64) += 1.0;
    }
    let got: Vec<(String, f64)> = r.groups[0]
        .rows
        .iter()
        .map(|row| match (&row.cells[0], &row.cells[1]) {
            (Cell::Text(t), Cell::Number(n)) => (t.clone(), *n),
            other => panic!("{other:?}"),
        })
        .collect();
    let expected: Vec<(String, f64)> = want.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert_eq!(
        got, expected,
        "BTreeMap order is the folded text order of these ASCII words"
    );
    let sizes = evaluate_query("from: notes\nview: count\ncolumns: [sum(size)]\n", &data);
    let total: u64 = data.notes.iter().map(|n| n.size).sum();
    assert_eq!(sizes.count, Some(Cell::Number(total as f64)));
}
