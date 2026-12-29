//! Acceptance tests for `tasks` (task G0-6), written from the specification: REQ-TASK-1 to 7
//! (section 6.5): parser golden tests over both metadata syntaxes and custom statuses, recurrence
//! table tests (month ends, leap years, DST-safe date math), and toggle tests proving that only the
//! target line changes.
//!
//! The parser, writer, recurrence and view functions are `todo!()` until Gate 1 task B6, so these
//! tests fail until then and must pass unedited afterwards. Where the specification is silent, the
//! expectation is marked `[A]`; the assumptions are listed in `docs/code_documentation/interfaces/tasks.md`.
//! The recurrence and date tables were produced by an independent Python reference implementation of
//! the documented rules.

use regolith_markdown_index::{AppointmentRow, TaskRow};
use regolith_markdown_tasks::{
    CalendarFilter, CalendarKind, Date, DateField, DueRange, Every, GroupBy, IndexedAppointment,
    IndexedTask, MetadataChange, Priority, QuickAddOptions, Recurrence, SortKey, StatusFilter,
    Task, TaskError, TaskFilter, TaskScope, Time, ToggleOptions, Unit, View, Weekday, WriterFormat,
    apply_view, appointments_from_rows, calendar_days, line_hash, next_occurrence,
    parse_appointment_line, parse_recurrence, parse_task_line, quick_add, set_metadata,
    tasks_from_rows, todo_lists, toggle, verified_toggle, view_from_toml, view_to_toml,
};
use regolith_markdown_testkit::rng::DEFAULT_SEED;
use regolith_markdown_testkit::vaultgen::VaultSpec;

const DUE: &str = "\u{1F4C5}";
const START: &str = "\u{1F6EB}";
const SCHEDULED: &str = "\u{23F3}";
const CREATED: &str = "\u{2795}";
const DONE: &str = "\u{2705}";
const CANCELLED: &str = "\u{274C}";
const REPEAT: &str = "\u{1F501}";
const HIGH: &str = "\u{23EB}";
const MEDIUM: &str = "\u{1F53C}";
const LOW: &str = "\u{1F53D}";
const HIGHEST: &str = "\u{1F53A}";
const LOWEST: &str = "\u{23EC}";
const ID: &str = "\u{1F194}";
const DEPENDS: &str = "\u{26D4}";

fn d(year: i32, month: u8, day: u8) -> Date {
    Date { year, month, day }
}

fn today() -> Date {
    d(2026, 10, 12) // a Monday
}

fn task(line: &str) -> Task {
    match parse_task_line(line) {
        Some(t) => t,
        None => panic!("{line:?} should parse as a task"),
    }
}

fn opts() -> ToggleOptions {
    ToggleOptions::default()
}

fn lines(line: &str, on: Date) -> Vec<String> {
    match toggle(line, on, &opts()) {
        Ok(t) => t.lines,
        Err(e) => panic!("toggle {line:?}: {e:?}"),
    }
}

// ---- REQ-TASK-1: what a task is -------------------------------------------------------------------------

#[test]
fn req_task_1_the_status_is_any_single_character() {
    let cases = [
        (" ", true, false),
        ("x", false, true),
        ("X", false, true),
        ("/", false, false),
        ("-", false, false),
        (">", false, false),
        ("!", false, false),
        ("?", false, false),
    ];
    for (status, todo, done) in cases {
        let t = task(&format!("- [{status}] something"));
        assert_eq!(t.status, status.chars().next().expect("a character"));
        assert_eq!(
            (t.is_todo(), t.is_done()),
            (todo, done),
            "status {status:?}"
        );
        assert_eq!(t.description, "something");
    }
    assert_eq!(
        task("- [\u{2713}] unicode status").status,
        '\u{2713}',
        "a status is one character, not one byte"
    );
}

#[test]
fn req_task_1_list_markers_and_indentation() {
    for marker in ["-", "*", "+", "1.", "23.", "1)", "2)"] {
        assert_eq!(
            task(&format!("{marker} [ ] text")).description,
            "text",
            "{marker}"
        );
    }
    assert_eq!(task("    - [ ] nested").indent, 4);
    assert_eq!(
        task("\t- [ ] tabbed").indent,
        1,
        "indent is counted in bytes"
    );
    assert_eq!(task("- [ ] top").indent, 0);
}

#[test]
fn req_task_1_lines_that_are_not_tasks() {
    for line in [
        "- [] no space inside",
        "- [xx] two characters",
        "- [ ]no space after",
        "text [ ] not a list item",
        "[ ] no list marker",
        "- plain item",
        "",
    ] {
        assert!(
            parse_task_line(line).is_none(),
            "{line:?} is not a task [A]"
        );
    }
}

#[test]
fn req_task_1_any_whitespace_after_the_marker_and_the_box() {
    // The canonical grammar (shared with the index and the editor): any run of spaces or tabs
    // after the marker, `.` or `)` ordered delimiters, and end-of-line or any white space after
    // `]` — including a box at the very end of the line.
    for line in [
        "-\t[ ] tab after marker",
        "-  [ ]  two spaces",
        "1)\t[x] paren tab",
        "- [ ]\ttab after box",
        "- [ ]   spaced after box",
        "- [ ]",
        "1) [ ] ordered paren",
    ] {
        assert!(parse_task_line(line).is_some(), "{line:?} parses");
    }
    assert_eq!(task("- [ ]").description, "");
    assert_eq!(task("-  [ ]  spaced").description, "spaced");
    assert_eq!(task("1) [ ] ordered paren").description, "ordered paren");
    // Still rejected: no white space after the marker, or text hard against the box.
    for line in [
        "-[ ] no space after marker",
        "1.[ ] no space after marker",
        "- [ ]no space after",
    ] {
        assert!(parse_task_line(line).is_none(), "{line:?} is not a task");
    }
}

#[test]
fn req_task_1_quoted_task_lines_parse() {
    // The index strips `>` prefixes only for its own extraction test; the row keeps the raw
    // line, and the editor renders quoted checkboxes — so a quoted task must parse here or
    // `tasks_from_rows` would silently drop a line both other tiers treat as a task.
    for line in [
        "> - [ ] quoted",
        "> > - [x] nested quote",
        ">>- [ ] compact quote",
        "> 1) [ ] quoted ordered",
        ">- [ ] tight quote",
    ] {
        assert!(parse_task_line(line).is_some(), "{line:?} parses");
    }
    assert_eq!(task("> - [ ] quoted thing").description, "quoted thing");
    let rows: Vec<TaskRow> = [
        "> - [ ] quoted",
        "1) [ ] paren",
        "- [ ]",
        "-  [ ]  spaced",
        "-\t[ ]\ttabbed",
    ]
    .iter()
    .enumerate()
    .map(|(i, text)| TaskRow {
        path: "a.md".to_string(),
        line: i,
        line_start: i * 10,
        text: text.to_string(),
    })
    .collect();
    assert_eq!(
        tasks_from_rows(&rows).len(),
        5,
        "every row the widened index grammar extracts survives into the tasks views"
    );
}

#[test]
fn req_task_2_set_metadata_keeps_widened_spacing() {
    // Writers measure spans instead of assuming one-space forms: a tab-separated token is
    // replaced in place and removed with its adjoining tab.
    let line = format!("-\t[ ]\ta\t{DUE} 2026-10-12");
    assert_eq!(
        set_metadata(
            &line,
            &MetadataChange::Date(DateField::Due, Some(d(2026, 11, 1))),
            WriterFormat::Emoji,
        )
        .expect("set"),
        format!("-\t[ ]\ta\t{DUE} 2026-11-01")
    );
    assert_eq!(
        set_metadata(
            &line,
            &MetadataChange::Date(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove"),
        "-\t[ ]\ta"
    );
    let quoted = format!("> - [ ] a {DUE} 2026-10-12");
    assert_eq!(
        set_metadata(
            &quoted,
            &MetadataChange::Date(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove"),
        "> - [ ] a"
    );
}

#[test]
fn req_task_3_toggling_keeps_widened_spacing_and_quotes() {
    assert_eq!(
        lines("-  [ ]  spaced", today()),
        [format!("-  [x]  spaced {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("-\t[ ]\ttabbed", today()),
        [format!("-\t[x]\ttabbed {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("> - [ ] quoted", today()),
        [format!("> - [x] quoted {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("2) [ ] paren", today()),
        [format!("2) [x] paren {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("- [ ]", today()),
        [format!("- [x] {DONE} 2026-10-12")]
    );
}

#[test]
fn req_task_3_a_block_id_stays_last_and_is_not_copied_to_the_next_occurrence() {
    let out = lines("- [ ] Call Ana ^call-1", today());
    assert_eq!(
        out,
        vec![format!("- [x] Call Ana {DONE} 2026-10-12 ^call-1")]
    );
    let out = lines(
        &format!("- [ ] Pay {DUE} 2026-10-12 {REPEAT} every week ^rent"),
        today(),
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out[0].ends_with("2026-10-12 ^rent"), "{out:?}");
    assert!(!out[1].contains('^'), "one id, one block: {out:?}");
    // A caret in the text is not an id.
    let out = lines("- [ ] Work out x ^2 y", today());
    assert_eq!(
        out,
        vec![format!("- [x] Work out x ^2 y {DONE} 2026-10-12")]
    );
}

#[test]
fn req_task_3_recurring_spawn_drops_the_id_and_refreshes_created() {
    let line = format!(
        "- [ ] Pay {CREATED} 2026-09-01 {DUE} 2026-10-12 {REPEAT} every week {HIGH} {ID} rent1"
    );
    let out = lines(&line, today());
    assert_eq!(out.len(), 2, "{out:?}");
    // The completed line keeps its id and its original created date.
    assert!(
        out[0].contains(&format!("{ID} rent1")),
        "completed keeps 🆔: {:?}",
        out[0]
    );
    assert!(
        out[0].contains(&format!("{CREATED} 2026-09-01")),
        "completed keeps ➕: {:?}",
        out[0]
    );
    // The spawn is a new occurrence: no 🆔 (never two live lines claiming one id), ➕ refreshed
    // to the toggle day, 🔁, priority and description preserved, due shifted, no done date.
    assert!(!out[1].contains(ID), "spawn has no 🆔: {:?}", out[1]);
    assert!(
        out[1].contains(&format!("{CREATED} 2026-10-12")),
        "spawn ➕ is the toggle day: {:?}",
        out[1]
    );
    assert!(
        out[1].contains(&format!("{REPEAT} every week")),
        "{:?}",
        out[1]
    );
    assert!(out[1].contains(HIGH), "priority kept: {:?}", out[1]);
    assert!(
        out[1].contains(&format!("{DUE} 2026-10-19")),
        "due shifted by the week: {:?}",
        out[1]
    );
    assert!(!out[1].contains(DONE), "spawn is not done: {:?}", out[1]);
    let spawned = task(&out[1]);
    assert_eq!(spawned.description, "Pay");
    assert_eq!(spawned.id, None);
    assert_eq!(spawned.created, Some(today()));
    assert_eq!(spawned.priority, Some(Priority::High));
}

// ---- REQ-TASK-2: metadata in two syntaxes ---------------------------------------------------------------

#[test]
fn req_task_2_every_emoji_token_is_read() {
    let line = format!(
        "- [ ] Pay rent {CREATED} 2026-09-01 {START} 2026-10-01 {SCHEDULED} 2026-10-10 {DUE} 2026-10-12 {REPEAT} every month {HIGH} {ID} rent1 {DEPENDS} a1,b2"
    );
    let t = task(&line);
    assert_eq!(t.description, "Pay rent");
    assert_eq!(
        (t.created, t.start, t.scheduled, t.due),
        (
            Some(d(2026, 9, 1)),
            Some(d(2026, 10, 1)),
            Some(d(2026, 10, 10)),
            Some(d(2026, 10, 12))
        )
    );
    assert_eq!(
        t.recurrence,
        Some(Recurrence {
            every: Every::Interval {
                n: 1,
                unit: Unit::Month
            },
            when_done: false
        })
    );
    assert_eq!(t.priority, Some(Priority::High));
    assert_eq!(
        (t.id.as_deref(), t.depends_on.clone()),
        (Some("rent1"), vec!["a1".to_string(), "b2".to_string()])
    );
    let done = task(&format!("- [x] Done {DONE} 2026-10-11"));
    assert_eq!(done.done, Some(d(2026, 10, 11)));
    let cancelled = task(&format!("- [-] Dropped {CANCELLED} 2026-10-01"));
    assert_eq!(
        (cancelled.cancelled, cancelled.status),
        (Some(d(2026, 10, 1)), '-')
    );
}

#[test]
fn req_task_2_all_five_priority_emoji() {
    for (emoji, p) in [
        (HIGHEST, Priority::Highest),
        (HIGH, Priority::High),
        (MEDIUM, Priority::Medium),
        (LOW, Priority::Low),
        (LOWEST, Priority::Lowest),
    ] {
        assert_eq!(
            task(&format!("- [ ] x {emoji}")).priority,
            Some(p),
            "{emoji}"
        );
    }
    assert_eq!(task("- [ ] x").priority, None);
}

#[test]
fn req_task_2_inline_fields_are_read_too() {
    let t = task(
        "- [ ] Task [due:: 2026-10-12] [start:: 2026-10-10] [priority:: high] [recurrence:: every week]",
    );
    assert_eq!(t.description, "Task");
    assert_eq!(
        (t.due, t.start, t.priority),
        (
            Some(d(2026, 10, 12)),
            Some(d(2026, 10, 10)),
            Some(Priority::High)
        )
    );
    assert_eq!(
        t.recurrence,
        Some(Recurrence {
            every: Every::Interval {
                n: 1,
                unit: Unit::Week
            },
            when_done: false
        })
    );
    assert_eq!(
        task("- [ ] T [repeat:: every day]")
            .recurrence
            .map(|r| r.every),
        Some(Every::Interval {
            n: 1,
            unit: Unit::Day
        }),
        "[A] repeat is an alias of recurrence"
    );
    assert_eq!(
        task("- [x] T [done:: 2026-10-11]").done,
        Some(d(2026, 10, 11))
    );
    for (word, p) in [
        ("highest", Priority::Highest),
        ("high", Priority::High),
        ("medium", Priority::Medium),
        ("low", Priority::Low),
        ("lowest", Priority::Lowest),
    ] {
        assert_eq!(
            task(&format!("- [ ] x [priority:: {word}]")).priority,
            Some(p),
            "{word}"
        );
    }
}

#[test]
fn req_task_2_both_syntaxes_may_be_mixed_and_odd_input_is_tolerated() {
    let t = task(&format!(
        "- [ ] Mixed {DUE} 2026-10-12 [priority:: low] extra words"
    ));
    assert_eq!(
        (t.due, t.priority),
        (Some(d(2026, 10, 12)), Some(Priority::Low))
    );
    assert_eq!(
        t.description, "Mixed extra words",
        "[A] metadata is removed and the rest keeps its order"
    );
    let spaced = task(&format!("- [ ] x {DUE}\u{FE0F} 2026-10-12"));
    assert_eq!(
        spaced.due,
        Some(d(2026, 10, 12)),
        "[A] a variation selector after the emoji is accepted"
    );
    let bad = task(&format!("- [ ] x {DUE} 2026-13-45"));
    assert_eq!(bad.due, None, "[A] an impossible date is not metadata");
    assert!(
        bad.description.contains("2026-13-45"),
        "and stays in the description: {:?}",
        bad.description
    );
    assert_eq!(task("- [ ] x [due:: soon]").due, None);
}

#[test]
fn req_task_2_tags_stay_in_the_description() {
    let t = task(&format!(
        "- [ ] call #work/phone and #home {DUE} 2026-10-12"
    ));
    assert_eq!(t.description, "call #work/phone and #home");
    assert_eq!(t.tags, ["work/phone", "home"]);
}

#[test]
fn req_task_2_set_metadata_replaces_in_place_appends_and_removes() {
    let set_due = |line: &str, date: Option<Date>, w: WriterFormat| {
        set_metadata(line, &MetadataChange::Date(DateField::Due, date), w).expect("set")
    };
    // Replace in the syntax the token already uses, wherever it is in the line.
    assert_eq!(
        set_due(
            &format!("- [ ] a {DUE} 2026-10-12 {HIGH} tail"),
            Some(d(2026, 11, 1)),
            WriterFormat::Emoji
        ),
        format!("- [ ] a {DUE} 2026-11-01 {HIGH} tail")
    );
    assert_eq!(
        set_due(
            "- [ ] a [due:: 2026-10-12] tail",
            Some(d(2026, 11, 1)),
            WriterFormat::Emoji
        ),
        "- [ ] a [due:: 2026-11-01] tail",
        "an existing inline field stays an inline field"
    );
    // Append a missing token in the writer's syntax.
    assert_eq!(
        set_due("- [ ] a", Some(d(2026, 11, 1)), WriterFormat::Emoji),
        format!("- [ ] a {DUE} 2026-11-01")
    );
    assert_eq!(
        set_due("- [ ] a", Some(d(2026, 11, 1)), WriterFormat::InlineFields),
        "- [ ] a [due:: 2026-11-01]"
    );
    assert_eq!(
        set_due(
            &format!("- [ ] a {HIGH}"),
            Some(d(2026, 11, 1)),
            WriterFormat::Emoji
        ),
        format!("- [ ] a {HIGH} {DUE} 2026-11-01"),
        "appended at the end of the line"
    );
    // Remove a token and one adjoining space.
    assert_eq!(
        set_due(
            &format!("- [ ] a {DUE} 2026-10-12 {HIGH}"),
            None,
            WriterFormat::Emoji
        ),
        format!("- [ ] a {HIGH}")
    );
    assert_eq!(
        set_due("- [ ] a [due:: 2026-10-12]", None, WriterFormat::Emoji),
        "- [ ] a"
    );
    assert_eq!(
        set_due("- [ ] a", None, WriterFormat::Emoji),
        "- [ ] a",
        "removing what is not there changes nothing"
    );
    // Priority and recurrence.
    let pri = |line: &str, p: Option<Priority>| {
        set_metadata(line, &MetadataChange::Priority(p), WriterFormat::Emoji).expect("set")
    };
    assert_eq!(
        pri("- [ ] a", Some(Priority::High)),
        format!("- [ ] a {HIGH}")
    );
    assert_eq!(
        pri(&format!("- [ ] a {LOW}"), Some(Priority::Highest)),
        format!("- [ ] a {HIGHEST}")
    );
    assert_eq!(pri(&format!("- [ ] a {LOW} b"), None), "- [ ] a b");
    let rec = set_metadata(
        "- [ ] a",
        &MetadataChange::Recurrence(Some("every week".to_string())),
        WriterFormat::Emoji,
    )
    .expect("set");
    assert_eq!(rec, format!("- [ ] a {REPEAT} every week"));
    assert!(matches!(
        set_metadata(
            "not a task",
            &MetadataChange::Priority(None),
            WriterFormat::Emoji
        ),
        Err(TaskError::NotATask)
    ));
}

// ---- REQ-TASK-3: completing --------------------------------------------------------------------------------

#[test]
fn req_task_3_completing_toggles_the_box_and_stamps_the_done_date() {
    assert_eq!(
        lines("- [ ] a", today()),
        [format!("- [x] a {DONE} 2026-10-12")]
    );
    assert_eq!(
        toggle(
            "- [ ] a",
            today(),
            &ToggleOptions {
                stamp_done_date: false,
                writer: WriterFormat::Emoji
            }
        )
        .expect("toggle")
        .lines,
        ["- [x] a"]
    );
    assert_eq!(
        toggle(
            "- [ ] a",
            today(),
            &ToggleOptions {
                stamp_done_date: true,
                writer: WriterFormat::InlineFields
            }
        )
        .expect("toggle")
        .lines,
        ["- [x] a [done:: 2026-10-12]"]
    );
}

#[test]
fn req_task_3_uncompleting_removes_the_done_date() {
    assert_eq!(
        lines(&format!("- [x] a {DONE} 2026-10-11"), today()),
        ["- [ ] a"]
    );
    assert_eq!(lines("- [X] a [done:: 2026-10-11]", today()), ["- [ ] a"]);
    assert_eq!(lines("- [x] a", today()), ["- [ ] a"]);
}

#[test]
fn req_task_3_the_marker_indent_and_everything_else_are_kept() {
    assert_eq!(
        lines("    - [ ] nested #tag", today()),
        [format!("    - [x] nested #tag {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("3. [ ] ordered", today()),
        [format!("3. [x] ordered {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines("* [ ] star", today()),
        [format!("* [x] star {DONE} 2026-10-12")]
    );
    assert_eq!(
        lines(&format!("- [ ] a {HIGH} {DUE} 2026-10-20"), today()),
        [format!("- [x] a {HIGH} {DUE} 2026-10-20 {DONE} 2026-10-12")]
    );
}

#[test]
fn req_task_3_a_custom_status_completes_to_x() {
    assert_eq!(
        lines("- [/] in progress", today()),
        [format!("- [x] in progress {DONE} 2026-10-12")],
        "[A]"
    );
    assert!(matches!(
        toggle("not a task", today(), &opts()),
        Err(TaskError::NotATask)
    ));
}

#[test]
fn req_task_3_completing_a_recurring_task_inserts_the_next_occurrence() {
    let line = format!("- [ ] Pay {DUE} 2026-10-12 {REPEAT} every month");
    let on = d(2026, 10, 20);
    assert_eq!(
        lines(&line, on),
        [
            format!("- [x] Pay {DUE} 2026-10-12 {REPEAT} every month {DONE} 2026-10-20"),
            format!("- [ ] Pay {DUE} 2026-11-12 {REPEAT} every month")
        ],
        "fixed schedule: counted from the due date, not from the day it was done"
    );
    let when_done = format!("- [ ] Water {DUE} 2026-10-12 {REPEAT} every week when done");
    assert_eq!(
        lines(&when_done, on),
        [
            format!("- [x] Water {DUE} 2026-10-12 {REPEAT} every week when done {DONE} 2026-10-20"),
            format!("- [ ] Water {DUE} 2026-10-27 {REPEAT} every week when done")
        ],
        "when done: counted from the day it was done"
    );
}

#[test]
fn req_task_3_the_other_dates_move_with_the_due_date() {
    let line = format!("- [ ] Report {START} 2026-10-10 {DUE} 2026-10-12 {REPEAT} every day");
    let out = lines(&line, today());
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[1],
        format!("- [ ] Report {START} 2026-10-11 {DUE} 2026-10-13 {REPEAT} every day")
    );
    let scheduled = lines(
        &format!("- [ ] x {SCHEDULED} 2026-10-12 {REPEAT} every week"),
        today(),
    );
    assert_eq!(
        scheduled[1],
        format!("- [ ] x {SCHEDULED} 2026-10-19 {REPEAT} every week"),
        "[A] without a due date the first date present drives the shift"
    );
}

#[test]
fn req_task_3_without_a_date_or_with_an_unknown_rule_there_is_no_next_occurrence() {
    assert_eq!(
        lines(&format!("- [ ] x {REPEAT} every week"), today()).len(),
        1,
        "[A] nothing to count from"
    );
    assert_eq!(
        lines(
            &format!("- [ ] x {DUE} 2026-10-12 {REPEAT} sometimes"),
            today()
        )
        .len(),
        1,
        "an unsupported rule is just text"
    );
}

#[test]
fn req_task_3_uncompleting_a_recurring_task_changes_only_its_own_line() {
    let out = lines(
        &format!("- [x] Pay {DUE} 2026-10-12 {REPEAT} every month {DONE} 2026-10-20"),
        today(),
    );
    assert_eq!(
        out,
        [format!("- [ ] Pay {DUE} 2026-10-12 {REPEAT} every month")]
    );
}

// ---- REQ-TASK-4: recurrence ----------------------------------------------------------------------------------

#[test]
fn req_task_4_the_supported_rules_parse() {
    let every = |text: &str| parse_recurrence(text).map(|r| (r.every, r.when_done));
    assert_eq!(
        every("every day"),
        Some((
            Every::Interval {
                n: 1,
                unit: Unit::Day
            },
            false
        ))
    );
    assert_eq!(
        every("every 3 days"),
        Some((
            Every::Interval {
                n: 3,
                unit: Unit::Day
            },
            false
        ))
    );
    assert_eq!(
        every("every 2 weeks"),
        Some((
            Every::Interval {
                n: 2,
                unit: Unit::Week
            },
            false
        ))
    );
    assert_eq!(
        every("every month"),
        Some((
            Every::Interval {
                n: 1,
                unit: Unit::Month
            },
            false
        ))
    );
    assert_eq!(
        every("every year"),
        Some((
            Every::Interval {
                n: 1,
                unit: Unit::Year
            },
            false
        ))
    );
    assert_eq!(
        every("every weekday"),
        Some((
            Every::Weekdays(vec![
                Weekday::Monday,
                Weekday::Tuesday,
                Weekday::Wednesday,
                Weekday::Thursday,
                Weekday::Friday
            ]),
            false
        ))
    );
    assert_eq!(
        every("every monday and friday"),
        Some((
            Every::Weekdays(vec![Weekday::Monday, Weekday::Friday]),
            false
        ))
    );
    assert_eq!(
        every("Every Monday, Wednesday and Friday"),
        Some((
            Every::Weekdays(vec![Weekday::Monday, Weekday::Wednesday, Weekday::Friday]),
            false
        )),
        "case is ignored"
    );
    assert_eq!(
        every("every month on the 15th"),
        Some((Every::MonthDay(15), false))
    );
    assert_eq!(
        every("every month on the 1st"),
        Some((Every::MonthDay(1), false))
    );
    assert_eq!(
        every("every month on the last day"),
        Some((Every::LastDayOfMonth, false))
    );
    assert_eq!(
        every("every month on the last"),
        Some((Every::LastDayOfMonth, false))
    );
    assert_eq!(
        every("every week when done"),
        Some((
            Every::Interval {
                n: 1,
                unit: Unit::Week
            },
            true
        ))
    );
    for bad in [
        "",
        "sometimes",
        "every",
        "every 0 days",
        "every -1 weeks",
        "every fortnight",
        "every month on the 32nd",
        "every month on the 0th",
        "daily",
    ] {
        assert!(parse_recurrence(bad).is_none(), "{bad:?}");
    }
}

/// One row of the table: a recurrence rule and three dates, as the test below uses them.
type NextCase = (&'static str, (i32, u8, u8), (i32, u8, u8), (i32, u8, u8));
/// One row of the table: a start date, a number of days to add, and the expected date.
type AddCase = ((i32, u8, u8), i64, (i32, u8, u8));

#[test]
fn req_task_4_next_occurrence_table() {
    let table: &[NextCase] = &[
        ("every day", (2026, 10, 12), (2026, 10, 20), (2026, 10, 13)),
        ("every day", (2028, 2, 29), (2026, 10, 20), (2028, 3, 1)),
        ("every day", (2026, 12, 31), (2026, 10, 20), (2027, 1, 1)),
        ("every day", (2026, 10, 16), (2026, 10, 20), (2026, 10, 17)),
        (
            "every 3 days",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 15),
        ),
        ("every 3 days", (2028, 2, 29), (2026, 10, 20), (2028, 3, 3)),
        ("every 3 days", (2026, 12, 31), (2026, 10, 20), (2027, 1, 3)),
        (
            "every 3 days",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 19),
        ),
        ("every week", (2026, 10, 12), (2026, 10, 20), (2026, 10, 19)),
        ("every week", (2028, 2, 29), (2026, 10, 20), (2028, 3, 7)),
        ("every week", (2026, 12, 31), (2026, 10, 20), (2027, 1, 7)),
        ("every week", (2026, 10, 16), (2026, 10, 20), (2026, 10, 23)),
        (
            "every 2 weeks",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 26),
        ),
        (
            "every 2 weeks",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 3, 14),
        ),
        (
            "every 2 weeks",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 14),
        ),
        (
            "every 2 weeks",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 30),
        ),
        (
            "every month",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 11, 12),
        ),
        ("every month", (2026, 1, 31), (2026, 10, 20), (2026, 2, 28)),
        ("every month", (2028, 1, 31), (2026, 10, 20), (2028, 2, 29)),
        ("every month", (2028, 2, 29), (2026, 10, 20), (2028, 3, 29)),
        ("every month", (2026, 12, 31), (2026, 10, 20), (2027, 1, 31)),
        (
            "every month",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 11, 16),
        ),
        ("every month", (2026, 4, 30), (2026, 10, 20), (2026, 5, 30)),
        (
            "every month",
            (2026, 10, 31),
            (2026, 10, 20),
            (2026, 11, 30),
        ),
        ("every month", (2026, 3, 8), (2026, 10, 20), (2026, 4, 8)),
        (
            "every 3 months",
            (2026, 10, 12),
            (2026, 10, 20),
            (2027, 1, 12),
        ),
        (
            "every 3 months",
            (2026, 1, 31),
            (2026, 10, 20),
            (2026, 4, 30),
        ),
        (
            "every 3 months",
            (2028, 1, 31),
            (2026, 10, 20),
            (2028, 4, 30),
        ),
        (
            "every 3 months",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 5, 29),
        ),
        (
            "every 3 months",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 3, 31),
        ),
        (
            "every 3 months",
            (2026, 10, 16),
            (2026, 10, 20),
            (2027, 1, 16),
        ),
        (
            "every 3 months",
            (2026, 4, 30),
            (2026, 10, 20),
            (2026, 7, 30),
        ),
        (
            "every 3 months",
            (2026, 10, 31),
            (2026, 10, 20),
            (2027, 1, 31),
        ),
        ("every 3 months", (2026, 3, 8), (2026, 10, 20), (2026, 6, 8)),
        ("every year", (2026, 10, 12), (2026, 10, 20), (2027, 10, 12)),
        ("every year", (2026, 1, 31), (2026, 10, 20), (2027, 1, 31)),
        ("every year", (2028, 1, 31), (2026, 10, 20), (2029, 1, 31)),
        ("every year", (2028, 2, 29), (2026, 10, 20), (2029, 2, 28)),
        ("every year", (2026, 12, 31), (2026, 10, 20), (2027, 12, 31)),
        ("every year", (2026, 10, 16), (2026, 10, 20), (2027, 10, 16)),
        ("every year", (2026, 4, 30), (2026, 10, 20), (2027, 4, 30)),
        ("every year", (2026, 10, 31), (2026, 10, 20), (2027, 10, 31)),
        ("every year", (2026, 3, 8), (2026, 10, 20), (2027, 3, 8)),
        (
            "every 4 years",
            (2026, 10, 12),
            (2026, 10, 20),
            (2030, 10, 12),
        ),
        (
            "every 4 years",
            (2026, 1, 31),
            (2026, 10, 20),
            (2030, 1, 31),
        ),
        (
            "every 4 years",
            (2028, 1, 31),
            (2026, 10, 20),
            (2032, 1, 31),
        ),
        (
            "every 4 years",
            (2028, 2, 29),
            (2026, 10, 20),
            (2032, 2, 29),
        ),
        (
            "every 4 years",
            (2026, 12, 31),
            (2026, 10, 20),
            (2030, 12, 31),
        ),
        (
            "every 4 years",
            (2026, 10, 16),
            (2026, 10, 20),
            (2030, 10, 16),
        ),
        (
            "every 4 years",
            (2026, 4, 30),
            (2026, 10, 20),
            (2030, 4, 30),
        ),
        (
            "every 4 years",
            (2026, 10, 31),
            (2026, 10, 20),
            (2030, 10, 31),
        ),
        ("every 4 years", (2026, 3, 8), (2026, 10, 20), (2030, 3, 8)),
        (
            "every weekday",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 13),
        ),
        ("every weekday", (2028, 2, 29), (2026, 10, 20), (2028, 3, 1)),
        (
            "every weekday",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 1),
        ),
        (
            "every weekday",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 19),
        ),
        (
            "every monday and friday",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 16),
        ),
        (
            "every monday and friday",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 3, 3),
        ),
        (
            "every monday and friday",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 1),
        ),
        (
            "every monday and friday",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 19),
        ),
        (
            "every month on the 15th",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 15),
        ),
        (
            "every month on the 15th",
            (2026, 1, 31),
            (2026, 10, 20),
            (2026, 2, 15),
        ),
        (
            "every month on the 15th",
            (2028, 1, 31),
            (2026, 10, 20),
            (2028, 2, 15),
        ),
        (
            "every month on the 15th",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 3, 15),
        ),
        (
            "every month on the 15th",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 15),
        ),
        (
            "every month on the 15th",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 11, 15),
        ),
        (
            "every month on the 15th",
            (2026, 4, 30),
            (2026, 10, 20),
            (2026, 5, 15),
        ),
        (
            "every month on the 15th",
            (2026, 10, 31),
            (2026, 10, 20),
            (2026, 11, 15),
        ),
        (
            "every month on the 15th",
            (2026, 3, 8),
            (2026, 10, 20),
            (2026, 3, 15),
        ),
        (
            "every month on the last day",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 31),
        ),
        (
            "every month on the last day",
            (2026, 1, 31),
            (2026, 10, 20),
            (2026, 2, 28),
        ),
        (
            "every month on the last day",
            (2028, 1, 31),
            (2026, 10, 20),
            (2028, 2, 29),
        ),
        (
            "every month on the last day",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 3, 31),
        ),
        (
            "every month on the last day",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 31),
        ),
        (
            "every month on the last day",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 31),
        ),
        (
            "every month on the last day",
            (2026, 4, 30),
            (2026, 10, 20),
            (2026, 5, 31),
        ),
        (
            "every month on the last day",
            (2026, 10, 31),
            (2026, 10, 20),
            (2026, 11, 30),
        ),
        (
            "every month on the last day",
            (2026, 3, 8),
            (2026, 10, 20),
            (2026, 3, 31),
        ),
        (
            "every month on the 31st",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 31),
        ),
        (
            "every month on the 31st",
            (2026, 1, 31),
            (2026, 10, 20),
            (2026, 2, 28),
        ),
        (
            "every month on the 31st",
            (2028, 1, 31),
            (2026, 10, 20),
            (2028, 2, 29),
        ),
        (
            "every month on the 31st",
            (2028, 2, 29),
            (2026, 10, 20),
            (2028, 3, 31),
        ),
        (
            "every month on the 31st",
            (2026, 12, 31),
            (2026, 10, 20),
            (2027, 1, 31),
        ),
        (
            "every month on the 31st",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 31),
        ),
        (
            "every month on the 31st",
            (2026, 4, 30),
            (2026, 10, 20),
            (2026, 5, 31),
        ),
        (
            "every month on the 31st",
            (2026, 10, 31),
            (2026, 10, 20),
            (2026, 11, 30),
        ),
        (
            "every month on the 31st",
            (2026, 3, 8),
            (2026, 10, 20),
            (2026, 3, 31),
        ),
        (
            "every week when done",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 27),
        ),
        (
            "every week when done",
            (2028, 2, 29),
            (2026, 10, 20),
            (2026, 10, 27),
        ),
        (
            "every week when done",
            (2026, 12, 31),
            (2026, 10, 20),
            (2026, 10, 27),
        ),
        (
            "every week when done",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 27),
        ),
        (
            "every month when done",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 1, 31),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2028, 1, 31),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2028, 2, 29),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 12, 31),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 4, 30),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 10, 31),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every month when done",
            (2026, 3, 8),
            (2026, 10, 20),
            (2026, 11, 20),
        ),
        (
            "every day when done",
            (2026, 10, 12),
            (2026, 10, 20),
            (2026, 10, 21),
        ),
        (
            "every day when done",
            (2028, 2, 29),
            (2026, 10, 20),
            (2026, 10, 21),
        ),
        (
            "every day when done",
            (2026, 12, 31),
            (2026, 10, 20),
            (2026, 10, 21),
        ),
        (
            "every day when done",
            (2026, 10, 16),
            (2026, 10, 20),
            (2026, 10, 21),
        ),
    ];
    for (rule, anchor, completed, expected) in table {
        let r = parse_recurrence(rule).unwrap_or_else(|| panic!("{rule:?} should parse"));
        let got = next_occurrence(
            &r,
            d(anchor.0, anchor.1, anchor.2),
            d(completed.0, completed.1, completed.2),
        );
        assert_eq!(
            got,
            d(expected.0, expected.1, expected.2),
            "{rule:?} from {anchor:?} completed on {completed:?}"
        );
    }
}

#[test]
fn req_task_4_month_ends_and_leap_years_by_name() {
    let next = |rule: &str, anchor: Date| {
        next_occurrence(&parse_recurrence(rule).expect("rule"), anchor, anchor)
    };
    assert_eq!(
        next("every month", d(2027, 1, 31)),
        d(2027, 2, 28),
        "31 January plus a month in a common year"
    );
    assert_eq!(
        next("every month", d(2028, 1, 31)),
        d(2028, 2, 29),
        "and in a leap year"
    );
    assert_eq!(next("every month", d(2026, 3, 31)), d(2026, 4, 30));
    assert_eq!(
        next("every year", d(2028, 2, 29)),
        d(2029, 2, 28),
        "29 February plus a year"
    );
    assert_eq!(
        next("every 4 years", d(2028, 2, 29)),
        d(2032, 2, 29),
        "and four years on is a leap day again"
    );
    assert_eq!(
        next("every month on the last day", d(2028, 2, 15)),
        d(2028, 2, 29)
    );
    assert_eq!(
        next("every month on the last day", d(2028, 2, 29)),
        d(2028, 3, 31)
    );
    assert_eq!(
        next("every month on the 31st", d(2026, 1, 31)),
        d(2026, 2, 28),
        "a month without a 31st gets its last day"
    );
    assert_eq!(
        next("every week", d(2026, 12, 28)),
        d(2027, 1, 4),
        "across the new year"
    );
}

// ---- REQ-TASK-4: date arithmetic is calendar arithmetic (DST-safe) ------------------------------------

#[test]
fn req_task_4_add_days_table() {
    let table: &[AddCase] = &[
        ((2026, 10, 12), 1, (2026, 10, 13)),
        ((2026, 10, 12), -1, (2026, 10, 11)),
        ((2026, 10, 12), 365, (2027, 10, 12)),
        ((2026, 10, 12), -366, (2025, 10, 11)),
        ((2026, 10, 12), 10000, (2054, 2, 27)),
        ((2026, 2, 28), 1, (2026, 3, 1)),
        ((2026, 2, 28), -1, (2026, 2, 27)),
        ((2026, 2, 28), 365, (2027, 2, 28)),
        ((2026, 2, 28), -366, (2025, 2, 27)),
        ((2026, 2, 28), 10000, (2053, 7, 16)),
        ((2028, 2, 28), 1, (2028, 2, 29)),
        ((2028, 2, 28), -1, (2028, 2, 27)),
        ((2028, 2, 28), 365, (2029, 2, 27)),
        ((2028, 2, 28), -366, (2027, 2, 27)),
        ((2028, 2, 28), 10000, (2055, 7, 16)),
        ((2026, 12, 31), 1, (2027, 1, 1)),
        ((2026, 12, 31), -1, (2026, 12, 30)),
        ((2026, 12, 31), 365, (2027, 12, 31)),
        ((2026, 12, 31), -366, (2025, 12, 30)),
        ((2026, 12, 31), 10000, (2054, 5, 18)),
        ((2026, 3, 8), 1, (2026, 3, 9)),
        ((2026, 3, 8), -1, (2026, 3, 7)),
        ((2026, 3, 8), 365, (2027, 3, 8)),
        ((2026, 3, 8), -366, (2025, 3, 7)),
        ((2026, 3, 8), 10000, (2053, 7, 24)),
        ((2026, 11, 1), 1, (2026, 11, 2)),
        ((2026, 11, 1), -1, (2026, 10, 31)),
        ((2026, 11, 1), 365, (2027, 11, 1)),
        ((2026, 11, 1), -366, (2025, 10, 31)),
        ((2026, 11, 1), 10000, (2054, 3, 19)),
        ((2026, 10, 25), 1, (2026, 10, 26)),
        ((2026, 10, 25), -1, (2026, 10, 24)),
        ((2026, 10, 25), 365, (2027, 10, 25)),
        ((2026, 10, 25), -366, (2025, 10, 24)),
        ((2026, 10, 25), 10000, (2054, 3, 12)),
        ((2000, 1, 1), 1, (2000, 1, 2)),
        ((2000, 1, 1), -1, (1999, 12, 31)),
        ((2000, 1, 1), 365, (2000, 12, 31)),
        ((2000, 1, 1), -366, (1998, 12, 31)),
        ((2000, 1, 1), 10000, (2027, 5, 19)),
        ((2100, 2, 28), 1, (2100, 3, 1)),
        ((2100, 2, 28), -1, (2100, 2, 27)),
        ((2100, 2, 28), 365, (2101, 2, 28)),
        ((2100, 2, 28), -366, (2099, 2, 27)),
        ((2100, 2, 28), 10000, (2127, 7, 17)),
        ((1970, 1, 1), 1, (1970, 1, 2)),
        ((1970, 1, 1), -1, (1969, 12, 31)),
        ((1970, 1, 1), 365, (1971, 1, 1)),
        ((1970, 1, 1), -366, (1968, 12, 31)),
        ((1970, 1, 1), 10000, (1997, 5, 19)),
    ];
    for (start, delta, expected) in table {
        assert_eq!(
            d(start.0, start.1, start.2).add_days(*delta),
            d(expected.0, expected.1, expected.2),
            "{start:?} + {delta}"
        );
    }
}

#[test]
fn req_task_4_weekdays_of_known_dates() {
    let table: &[((i32, u8, u8), Weekday)] = &[
        ((2026, 10, 12), Weekday::Monday),
        ((2000, 1, 1), Weekday::Saturday),
        ((2024, 2, 29), Weekday::Thursday),
        ((1970, 1, 1), Weekday::Thursday),
        ((2100, 3, 1), Weekday::Monday),
        ((2026, 3, 8), Weekday::Sunday),
        ((2026, 12, 31), Weekday::Thursday),
    ];
    for (date, weekday) in table {
        assert_eq!(d(date.0, date.1, date.2).weekday(), *weekday, "{date:?}");
    }
}

#[test]
fn req_task_4_every_day_for_a_decade_steps_by_exactly_one_calendar_day() {
    // Daylight-saving changes fall inside this range in most time zones; a date has no time, so they
    // must make no difference. The expected next day is computed here by hand from month lengths.
    fn leap(y: i32) -> bool {
        (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
    }
    fn next_day(x: Date) -> Date {
        let dim = match x.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ => {
                if leap(x.year) {
                    29
                } else {
                    28
                }
            }
        };
        if x.day < dim {
            d(x.year, x.month, x.day + 1)
        } else if x.month < 12 {
            d(x.year, x.month + 1, 1)
        } else {
            d(x.year + 1, 1, 1)
        }
    }
    let mut x = d(2020, 1, 1);
    let mut weekday_index = d(2020, 1, 1).weekday() as usize;
    while x < d(2030, 12, 31) {
        let n = x.add_days(1);
        assert_eq!(n, next_day(x), "{x:?} + 1");
        assert_eq!(n.add_days(-1), x, "{n:?} - 1");
        weekday_index = (weekday_index + 1) % 7;
        assert_eq!(n.weekday() as usize, weekday_index, "weekday of {n:?}");
        x = n;
    }
}

#[test]
fn req_task_4_dates_parse_strictly() {
    assert_eq!(Date::parse("2026-10-12"), Some(d(2026, 10, 12)));
    assert_eq!(Date::parse("2028-02-29"), Some(d(2028, 2, 29)));
    for bad in [
        "2026-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-10-00",
        "2026-10-32",
        "2026-1-1",
        "20261012",
        "2026-10-12x",
        " 2026-10-12",
        "",
    ] {
        assert_eq!(Date::parse(bad), None, "{bad:?}");
    }
}

// ---- REQ-TASK-5: panel, filters, grouping, sorting, saved views ----------------------------------------

fn it(path: &str, line: usize, text: &str) -> IndexedTask {
    IndexedTask {
        path: path.to_string(),
        line,
        line_start: line * 100,
        text: text.to_string(),
        task: task(text),
    }
}

fn panel() -> Vec<IndexedTask> {
    vec![
        it(
            "notes/a.md",
            1,
            &format!("- [ ] overdue thing {DUE} 2026-10-01 {HIGH} #work"),
        ),
        it(
            "notes/a.md",
            2,
            &format!("- [ ] today thing {DUE} 2026-10-12 #work/phone"),
        ),
        it(
            "notes/b.md",
            1,
            &format!("- [ ] next week {DUE} 2026-10-18 {MEDIUM}"),
        ),
        it(
            "notes/b.md",
            2,
            &format!("- [x] finished {DUE} 2026-10-05 {DONE} 2026-10-05"),
        ),
        it("inbox.md", 1, "- [/] in progress"),
        it("inbox.md", 2, &format!("- [ ] no date {LOW}")),
    ]
}

fn view(filters: Vec<TaskFilter>) -> View {
    View {
        name: "t".to_string(),
        filters,
        ..View::default()
    }
}

/// The description up to the first tag: tags stay in a description, so the fixture's tags are cut off to compare names.
fn short(t: &IndexedTask) -> String {
    t.task
        .description
        .split(" #")
        .next()
        .unwrap_or("")
        .to_string()
}

fn names(groups: &[regolith_markdown_tasks::Group]) -> Vec<String> {
    groups
        .iter()
        .flat_map(|g| g.tasks.iter().map(short))
        .collect()
}

fn run(filters: Vec<TaskFilter>) -> Vec<String> {
    let mut found = names(&apply_view(&view(filters), &panel(), today()));
    found.sort();
    found
}

#[test]
fn req_task_5_filters_by_status() {
    assert_eq!(
        run(vec![TaskFilter::Status(StatusFilter::Todo)]),
        ["next week", "no date", "overdue thing", "today thing"]
    );
    assert_eq!(
        run(vec![TaskFilter::Status(StatusFilter::Done)]),
        ["finished"]
    );
    assert_eq!(
        run(vec![TaskFilter::Status(StatusFilter::Custom)]),
        ["in progress"]
    );
    assert_eq!(
        run(vec![TaskFilter::Status(StatusFilter::NotDone)]),
        [
            "in progress",
            "next week",
            "no date",
            "overdue thing",
            "today thing"
        ]
    );
}

#[test]
fn req_task_5_filters_by_due_range() {
    assert_eq!(
        run(vec![TaskFilter::Due(DueRange::Overdue)]),
        ["finished", "overdue thing"],
        "a done task with a past date is still past"
    );
    assert_eq!(
        run(vec![
            TaskFilter::Due(DueRange::Overdue),
            TaskFilter::Status(StatusFilter::NotDone)
        ]),
        ["overdue thing"],
        "filters combine with and"
    );
    assert_eq!(run(vec![TaskFilter::Due(DueRange::Today)]), ["today thing"]);
    assert_eq!(
        run(vec![TaskFilter::Due(DueRange::NextDays(7))]),
        ["next week", "today thing"]
    );
    assert_eq!(
        run(vec![TaskFilter::Due(DueRange::Between(
            Some(d(2026, 10, 2)),
            Some(d(2026, 10, 12))
        ))]),
        ["finished", "today thing"]
    );
    assert_eq!(
        run(vec![TaskFilter::Due(DueRange::Between(
            None,
            Some(d(2026, 10, 1))
        ))]),
        ["overdue thing"],
        "an open end"
    );
    assert_eq!(
        run(vec![TaskFilter::Due(DueRange::None)]),
        ["in progress", "no date"]
    );
}

#[test]
fn req_task_5_filters_by_tag_path_and_priority() {
    assert_eq!(
        run(vec![TaskFilter::Tag("work".to_string())]),
        ["overdue thing", "today thing"],
        "a nested tag counts under its parent"
    );
    assert_eq!(
        run(vec![TaskFilter::Tag("work/phone".to_string())]),
        ["today thing"]
    );
    assert_eq!(
        run(vec![TaskFilter::Path("notes/".to_string())]),
        ["finished", "next week", "overdue thing", "today thing"]
    );
    assert_eq!(
        run(vec![TaskFilter::Priority(Priority::High)]),
        ["overdue thing"]
    );
    assert!(run(vec![TaskFilter::Tag("nope".to_string())]).is_empty());
    assert_eq!(run(Vec::new()).len(), 6, "no filter shows everything");
}

#[test]
fn req_task_5_grouping_sorting_and_limits() {
    let titles = |g: GroupBy| {
        apply_view(
            &View {
                name: "t".to_string(),
                group_by: Some(g),
                ..View::default()
            },
            &panel(),
            today(),
        )
        .into_iter()
        .map(|x| x.title)
        .collect::<Vec<_>>()
    };
    assert_eq!(
        titles(GroupBy::Path),
        ["inbox.md", "notes/a.md", "notes/b.md"]
    );
    assert_eq!(
        titles(GroupBy::Due),
        [
            "2026-10-01",
            "2026-10-05",
            "2026-10-12",
            "2026-10-18",
            "No due date"
        ],
        "[A] earliest first, undated last"
    );
    let none = apply_view(&View::default(), &panel(), today());
    assert_eq!(
        (none.len(), none[0].title.as_str(), none[0].tasks.len()),
        (1, "", 6),
        "without grouping there is one untitled group"
    );
    let by_priority = apply_view(
        &View {
            sort: vec![SortKey::Priority],
            ..View::default()
        },
        &panel(),
        today(),
    );
    let order: Vec<String> = by_priority[0].tasks.iter().map(short).collect();
    assert_eq!(
        &order[..3],
        ["overdue thing", "next week", "no date"],
        "highest first"
    );
    let by_due = apply_view(
        &View {
            sort: vec![SortKey::Due],
            ..View::default()
        },
        &panel(),
        today(),
    );
    assert_eq!(short(&by_due[0].tasks[0]), "overdue thing");
    assert_eq!(
        by_due[0].tasks.last().map(|t| t.task.due),
        Some(None),
        "undated last"
    );
    let limited = apply_view(
        &View {
            limit: Some(3),
            ..View::default()
        },
        &panel(),
        today(),
    );
    assert_eq!(limited.iter().map(|g| g.tasks.len()).sum::<usize>(), 3);
    assert!(
        apply_view(
            &view(vec![TaskFilter::Tag("nope".to_string())]),
            &panel(),
            today()
        )
        .is_empty(),
        "no tasks, no groups"
    );
}

#[test]
fn req_task_5_saved_views_round_trip_through_toml() {
    let v = View {
        name: "week".to_string(),
        filters: vec![
            TaskFilter::Status(StatusFilter::NotDone),
            TaskFilter::Due(DueRange::NextDays(7)),
            TaskFilter::Due(DueRange::Between(Some(d(2026, 10, 1)), None)),
            TaskFilter::Tag("work/phone".to_string()),
            TaskFilter::Path("My Folder/".to_string()),
            TaskFilter::Priority(Priority::Medium),
        ],
        group_by: Some(GroupBy::Due),
        sort: vec![SortKey::Priority, SortKey::Description],
        limit: Some(25),
    };
    let text = view_to_toml(&v);
    assert_eq!(view_from_toml("week", &text), Ok(v.clone()));
    assert_eq!(
        view_from_toml(
            "empty",
            &view_to_toml(&View {
                name: "empty".to_string(),
                ..View::default()
            })
        ),
        Ok(View {
            name: "empty".to_string(),
            ..View::default()
        })
    );
    assert!(matches!(
        view_from_toml("bad", "this = [is not valid toml"),
        Err(TaskError::BadView(_))
    ));
    assert!(
        matches!(
            view_from_toml("bad", "group_by = \"astrology\""),
            Err(TaskError::BadView(_))
        ),
        "an unknown value is an error, not a silent default"
    );
}

#[test]
fn req_task_5_tasks_come_from_index_rows_and_stale_rows_are_skipped() {
    let rows = vec![
        TaskRow {
            path: "a.md".to_string(),
            line: 3,
            line_start: 40,
            text: format!("- [ ] real {DUE} 2026-10-12"),
        },
        TaskRow {
            path: "a.md".to_string(),
            line: 5,
            line_start: 90,
            text: "no longer a task".to_string(),
        },
    ];
    let got = tasks_from_rows(&rows);
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].path.as_str(), got[0].line, got[0].line_start),
        ("a.md", 3, 40)
    );
    assert_eq!(got[0].task.due, Some(d(2026, 10, 12)));
}

// ---- REQ-TASK-6: verified, targeted edits ---------------------------------------------------------------------

#[test]
fn req_task_6_the_edit_covers_only_the_target_line() {
    let file = format!("# Tasks\n\n- [ ] one {DUE} 2026-10-12\n- [ ] two\ntext\n");
    let target = format!("- [ ] one {DUE} 2026-10-12");
    let edit =
        verified_toggle(&file, 2, line_hash(&target), today(), &opts()).expect("verified toggle");
    assert_eq!(
        &file[edit.range.clone()],
        target,
        "the range is exactly the line, without its line break"
    );
    assert_eq!(
        edit.text,
        format!("- [x] one {DUE} 2026-10-12 {DONE} 2026-10-12")
    );
    let mut after = file.clone();
    after.replace_range(edit.range.clone(), &edit.text);
    let before_lines: Vec<&str> = file.lines().collect();
    let after_lines: Vec<&str> = after.lines().collect();
    assert_eq!(before_lines.len(), after_lines.len());
    let changed: Vec<usize> = (0..before_lines.len())
        .filter(|i| before_lines[*i] != after_lines[*i])
        .collect();
    assert_eq!(changed, [2], "INV-RT-3: only the target line differs");
}

#[test]
fn req_task_6_a_line_that_changed_aborts_so_the_index_can_catch_up() {
    let file = "# T\n\n- [ ] one\n- [ ] two\n";
    let hash = line_hash("- [ ] one");
    assert!(verified_toggle(file, 2, hash, today(), &opts()).is_ok());
    assert_eq!(
        verified_toggle(
            "# T\n\n- [ ] one, edited elsewhere\n- [ ] two\n",
            2,
            hash,
            today(),
            &opts()
        ),
        Err(TaskError::Changed),
        "same line number, different text"
    );
    assert_eq!(
        verified_toggle(
            "new line\n# T\n\n- [ ] one\n- [ ] two\n",
            2,
            hash,
            today(),
            &opts()
        ),
        Err(TaskError::Changed),
        "the line moved: the number no longer points at it"
    );
    assert_eq!(
        verified_toggle(file, 99, hash, today(), &opts()),
        Err(TaskError::Changed),
        "past the end"
    );
    assert_eq!(
        verified_toggle(file, 3, hash, today(), &opts()),
        Err(TaskError::Changed),
        "a different line with a different hash"
    );
    assert_eq!(
        verified_toggle("# T\n\nplain\n", 2, line_hash("plain"), today(), &opts()),
        Err(TaskError::NotATask)
    );
}

#[test]
fn req_task_6_the_line_hash_is_stable_and_discriminating() {
    assert_eq!(line_hash("- [ ] a"), line_hash("- [ ] a"));
    assert_ne!(line_hash("- [ ] a"), line_hash("- [ ] b"));
    assert_ne!(
        line_hash("- [ ] a"),
        line_hash("- [ ] a "),
        "trailing whitespace counts"
    );
}

#[test]
fn req_task_6_a_recurring_toggle_uses_the_files_own_line_endings() {
    let line = format!("- [ ] r {DUE} 2026-10-12 {REPEAT} every day");
    let crlf = format!("# T\r\n\r\n{line}\r\nnext\r\n");
    let edit = verified_toggle(&crlf, 2, line_hash(&line), today(), &opts()).expect("toggle");
    assert_eq!(
        &crlf[edit.range.clone()],
        line,
        "the range stops before the CR"
    );
    assert_eq!(
        edit.text,
        format!(
            "- [x] r {DUE} 2026-10-12 {REPEAT} every day {DONE} 2026-10-12\r\n- [ ] r {DUE} 2026-10-13 {REPEAT} every day"
        )
    );
    let lf = format!("# T\n\n{line}\nnext\n");
    let edit = verified_toggle(&lf, 2, line_hash(&line), today(), &opts()).expect("toggle");
    assert!(edit.text.contains('\n') && !edit.text.contains('\r'));
}

#[test]
fn req_task_6_toggling_every_task_of_a_generated_vault_changes_only_that_line() {
    // Property test over testkit vault notes (7.3): for each task line, toggle it and compare the
    // before and after text line by line.
    let spec = VaultSpec {
        seed: DEFAULT_SEED,
        notes: 300,
        image_every: 0,
        pdf_every: 0,
    };
    let mut toggled = 0;
    for i in 0..spec.notes {
        let file = spec.note(i);
        let text = String::from_utf8(file.bytes).expect("utf-8");
        for (n, line) in text.lines().enumerate() {
            if parse_task_line(line).is_none() {
                continue;
            }
            let edit =
                verified_toggle(&text, n, line_hash(line), today(), &opts()).expect("toggle");
            let mut after = text.clone();
            after.replace_range(edit.range.clone(), &edit.text);
            let (b, a): (Vec<&str>, Vec<&str>) = (text.lines().collect(), after.lines().collect());
            assert_eq!(
                &b[..n],
                &a[..n],
                "note {i}: lines before the target are untouched"
            );
            assert_eq!(
                &b[n + 1..],
                &a[a.len() - (b.len() - n - 1)..],
                "note {i}: lines after the target are untouched"
            );
            toggled += 1;
        }
    }
    assert!(toggled > 100, "{toggled} task lines toggled");
}

// ---- REQ-TASK-7: quick-add ------------------------------------------------------------------------------------

#[test]
fn req_task_7_quick_add_appends_a_task_to_the_inbox() {
    let add = |inbox: &str, text: &str, o: &QuickAddOptions| {
        let edit = quick_add(inbox, text, today(), o);
        let mut out = inbox.to_string();
        out.replace_range(edit.range.clone(), &edit.text);
        out
    };
    let plain = QuickAddOptions::default();
    assert_eq!(add("", "call mum", &plain), "- [ ] call mum\n");
    assert_eq!(
        add("# Inbox\n", "call mum", &plain),
        "# Inbox\n- [ ] call mum\n"
    );
    assert_eq!(
        add("# Inbox\n- [ ] old\n", "call mum", &plain),
        "# Inbox\n- [ ] old\n- [ ] call mum\n"
    );
    assert_eq!(
        add("# Inbox", "call mum", &plain),
        "# Inbox\n- [ ] call mum\n",
        "a file with no final newline gets one first"
    );
    assert_eq!(
        add("# Inbox\r\n- [ ] old\r\n", "call mum", &plain),
        "# Inbox\r\n- [ ] old\r\n- [ ] call mum\r\n",
        "the file's own line endings"
    );
    let stamped = QuickAddOptions {
        stamp_created: true,
        writer: None,
    };
    assert_eq!(
        add("", "call mum", &stamped),
        format!("- [ ] call mum {CREATED} 2026-10-12\n"),
        "[A] the default writer is emoji"
    );
    let inline = QuickAddOptions {
        stamp_created: true,
        writer: Some(WriterFormat::InlineFields),
    };
    assert_eq!(
        add("", "call mum", &inline),
        "- [ ] call mum [created:: 2026-10-12]\n"
    );
}

#[test]
fn req_task_7_quick_add_only_inserts_at_the_end() {
    let inbox = "# Inbox\n\nsome text\n";
    let edit = quick_add(inbox, "x", today(), &QuickAddOptions::default());
    assert_eq!(
        edit.range,
        inbox.len()..inbox.len(),
        "an insertion at the end touches no existing byte"
    );
}

// ---- Calendar and todo lists ----------------------------------------------------------------------------

fn t(hour: u8, minute: u8) -> Time {
    Time { hour, minute }
}

fn appt(path: &str, line: usize, text: &str) -> IndexedAppointment {
    IndexedAppointment {
        path: path.to_string(),
        line,
        line_start: line * 100,
        text: text.to_string(),
        appointment: parse_appointment_line(text)
            .unwrap_or_else(|| panic!("{text:?} should parse as an appointment")),
    }
}

#[test]
fn req_cal_1_time_parse_and_format() {
    assert_eq!(Time::parse("00:00"), Some(t(0, 0)));
    assert_eq!(Time::parse("09:05"), Some(t(9, 5)));
    assert_eq!(Time::parse("14:30"), Some(t(14, 30)));
    assert_eq!(Time::parse("23:59"), Some(t(23, 59)));
    for (text, expected) in [("00:00", "00:00"), ("09:05", "09:05"), ("23:59", "23:59")] {
        let time = Time::parse(text).expect("valid time");
        assert_eq!(time.format(), expected);
    }
    for bad in [
        "",
        "9:30",
        "09:5",
        "09:60",
        "24:00",
        "23:60",
        "14-30",
        "14:30:00",
        " 14:30",
        "14:30 ",
        "ab:cd",
        "+1:00",
        "-1:00",
        "\u{0661}\u{0662}:\u{0663}\u{0664}",
    ] {
        assert_eq!(Time::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn req_cal_2_task_time_parsing_emoji_and_inline() {
    let line = format!(
        "- [ ] Sync {START} 2026-10-10 08:00 {SCHEDULED} 2026-10-11 09:15 {DUE} 2026-10-12 14:30 #work"
    );
    let parsed = task(&line);
    assert_eq!(parsed.description, "Sync #work");
    assert_eq!(parsed.tags, ["work"]);
    assert_eq!(
        (parsed.start, parsed.start_time),
        (Some(d(2026, 10, 10)), Some(t(8, 0)))
    );
    assert_eq!(
        (parsed.scheduled, parsed.scheduled_time),
        (Some(d(2026, 10, 11)), Some(t(9, 15)))
    );
    assert_eq!(
        (parsed.due, parsed.due_time),
        (Some(d(2026, 10, 12)), Some(t(14, 30)))
    );
    assert!(
        !parsed.description.contains("14:30"),
        "time is removed from the description"
    );

    let inline = task(
        "- [ ] Sync [due:: 2026-10-12 14:30] [start:: 2026-10-10 08:00] [scheduled:: 2026-10-11 09:15]",
    );
    assert_eq!(inline.description, "Sync");
    assert_eq!(
        (inline.due, inline.due_time),
        (Some(d(2026, 10, 12)), Some(t(14, 30)))
    );
    assert_eq!(
        (inline.start, inline.start_time),
        (Some(d(2026, 10, 10)), Some(t(8, 0)))
    );
    assert_eq!(
        (inline.scheduled, inline.scheduled_time),
        (Some(d(2026, 10, 11)), Some(t(9, 15)))
    );

    let date_only = task(&format!("- [ ] x {DUE} 2026-10-12"));
    assert_eq!(
        (
            date_only.due,
            date_only.due_time,
            date_only.description.as_str()
        ),
        (Some(d(2026, 10, 12)), None, "x")
    );

    let bad_emoji = task(&format!("- [ ] x {DUE} 2026-10-12 25:00"));
    assert_eq!(bad_emoji.due, Some(d(2026, 10, 12)));
    assert_eq!(bad_emoji.due_time, None);
    assert!(
        bad_emoji.due_time.is_none() && bad_emoji.description.contains("25:00"),
        "an invalid time does not corrupt the valid date token: {:?}",
        bad_emoji.description
    );

    let bad_inline = task("- [ ] x [due:: 2026-10-12 25:00]");
    assert_eq!(bad_inline.due, Some(d(2026, 10, 12)));
    assert_eq!(bad_inline.due_time, None);

    // Other date fields stay date-only.
    let done = task(&format!("- [x] x {DONE} 2026-10-12 14:30"));
    assert_eq!(done.done, Some(d(2026, 10, 12)));
    assert!(done.description.contains("14:30"));
}

#[test]
fn req_cal_3_set_metadata_preserves_and_removes_time() {
    let emoji = format!("- [ ] a {DUE} 2026-10-12 14:30 tail");
    assert_eq!(
        set_metadata(
            &emoji,
            &MetadataChange::Date(DateField::Due, Some(d(2026, 11, 1))),
            WriterFormat::Emoji,
        )
        .expect("set"),
        format!("- [ ] a {DUE} 2026-11-01 14:30 tail")
    );
    assert_eq!(
        set_metadata(
            &emoji,
            &MetadataChange::Date(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove"),
        "- [ ] a tail"
    );
    let inline = "- [ ] a [due:: 2026-10-12 14:30] tail";
    assert_eq!(
        set_metadata(
            inline,
            &MetadataChange::Date(DateField::Due, Some(d(2026, 11, 1))),
            WriterFormat::Emoji,
        )
        .expect("set"),
        "- [ ] a [due:: 2026-11-01 14:30] tail"
    );
    assert_eq!(
        set_metadata(
            inline,
            &MetadataChange::Date(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove"),
        "- [ ] a tail"
    );
    assert_eq!(
        set_metadata(
            &emoji,
            &MetadataChange::Time(DateField::Due, Some(t(9, 5))),
            WriterFormat::Emoji,
        )
        .expect("set time"),
        format!("- [ ] a {DUE} 2026-10-12 09:05 tail")
    );
    assert_eq!(
        set_metadata(
            &emoji,
            &MetadataChange::Time(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove time"),
        format!("- [ ] a {DUE} 2026-10-12 tail")
    );
    // Inline fields accept a time update and removal in place.
    let inline_date_only = "- [ ] a [due:: 2026-10-12] tail";
    assert_eq!(
        set_metadata(
            inline_date_only,
            &MetadataChange::Time(DateField::Due, Some(t(9, 5))),
            WriterFormat::Emoji,
        )
        .expect("set inline time"),
        "- [ ] a [due:: 2026-10-12 09:05] tail"
    );
    assert_eq!(
        set_metadata(
            inline,
            &MetadataChange::Time(DateField::Due, Some(t(9, 5))),
            WriterFormat::Emoji,
        )
        .expect("replace inline time"),
        "- [ ] a [due:: 2026-10-12 09:05] tail"
    );
    assert_eq!(
        set_metadata(
            inline,
            &MetadataChange::Time(DateField::Due, None),
            WriterFormat::Emoji,
        )
        .expect("remove inline time"),
        "- [ ] a [due:: 2026-10-12] tail"
    );
    // Start and scheduled time updates use the same suffix rules.
    let start = format!("- [ ] a {START} 2026-10-10 08:15 tail");
    assert_eq!(
        set_metadata(
            &start,
            &MetadataChange::Time(DateField::Start, Some(t(9, 5))),
            WriterFormat::Emoji,
        )
        .expect("set start time"),
        format!("- [ ] a {START} 2026-10-10 09:05 tail")
    );
    assert_eq!(
        set_metadata(
            &start,
            &MetadataChange::Time(DateField::Start, None),
            WriterFormat::Emoji,
        )
        .expect("remove start time"),
        format!("- [ ] a {START} 2026-10-10 tail")
    );
    let scheduled = format!("- [ ] a {SCHEDULED} 2026-10-11 tail");
    assert_eq!(
        set_metadata(
            &scheduled,
            &MetadataChange::Time(DateField::Scheduled, Some(t(10, 45))),
            WriterFormat::Emoji,
        )
        .expect("set scheduled time"),
        format!("- [ ] a {SCHEDULED} 2026-10-11 10:45 tail")
    );
    assert_eq!(
        set_metadata(
            &format!("- [ ] a {SCHEDULED} 2026-10-11 10:45 tail"),
            &MetadataChange::Time(DateField::Scheduled, None),
            WriterFormat::Emoji,
        )
        .expect("remove scheduled time"),
        format!("- [ ] a {SCHEDULED} 2026-10-11 tail")
    );
    // A time without an existing date token leaves the line unchanged.
    let no_date = "- [ ] a tail";
    for field in [DateField::Due, DateField::Start, DateField::Scheduled] {
        assert_eq!(
            set_metadata(
                no_date,
                &MetadataChange::Time(field, Some(t(9, 0))),
                WriterFormat::Emoji,
            )
            .expect("no date is a no-op"),
            no_date,
            "setting {field:?} time without a date changes nothing"
        );
        assert_eq!(
            set_metadata(
                no_date,
                &MetadataChange::Time(field, None),
                WriterFormat::Emoji,
            )
            .expect("no date is a no-op"),
            no_date,
            "removing {field:?} time without a date changes nothing"
        );
    }

    let recurring = format!("- [ ] Pay {DUE} 2026-10-12 09:00 {REPEAT} every week");
    let out = lines(&recurring, today());
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[0],
        format!("- [x] Pay {DUE} 2026-10-12 09:00 {REPEAT} every week {DONE} 2026-10-12")
    );
    assert_eq!(
        out[1],
        format!("- [ ] Pay {DUE} 2026-10-19 09:00 {REPEAT} every week")
    );
    let spawn = task(&out[1]);
    assert_eq!(spawn.due, Some(d(2026, 10, 19)));
    assert_eq!(spawn.due_time, Some(t(9, 0)));
}

#[test]
fn req_cal_4_appointment_parsing() {
    let all_day = parse_appointment_line("@appointment 2026-10-12 Dentist").expect("all day");
    assert_eq!(all_day.date, d(2026, 10, 12));
    assert_eq!((all_day.start, all_day.end), (None, None));
    assert_eq!(all_day.title, "Dentist");
    assert!(all_day.tags.is_empty());

    let started =
        parse_appointment_line("- @appointment 2026-10-12 09:30 Standup #work").expect("start");
    assert_eq!((started.start, started.end), (Some(t(9, 30)), None));
    assert_eq!(started.title, "Standup #work");
    assert_eq!(started.tags, ["work"]);

    let ranged = parse_appointment_line(
        "> 1) @appointment 2026-10-12 09:30-10:45 Review #team/sync, #home.",
    )
    .expect("range");
    assert_eq!(
        (ranged.start, ranged.end),
        (Some(t(9, 30)), Some(t(10, 45)))
    );
    assert_eq!(ranged.title, "Review #team/sync, #home.");
    assert_eq!(ranged.tags, ["team/sync", "home"]);

    let en_dash = parse_appointment_line("@appointment 2026-10-12 09:30\u{2013}10:45 En dash")
        .expect("en dash");
    assert_eq!(
        (en_dash.start, en_dash.end),
        (Some(t(9, 30)), Some(t(10, 45)))
    );
    assert!(parse_appointment_line("@appointment 2026-10-12 09:00-09:00 Same time").is_some());
    assert!(parse_appointment_line("   \t*   @appointment\t2026-10-12   Trim   ").is_some());

    for bad in [
        "@appointment 2026-10-12",
        "@appointment 2026-10-12   ",
        "@appointment 2026-10-12 09:00",
        "@appointment 2026-02-30 Bad date",
        "@appointment 2026-10-12 25:00 Bad start",
        "@appointment 2026-10-12 09:00-10:61 Bad end",
        "@appointment 2026-10-12 10:00-09:00 End before start",
        "@appointment 2026-10-12 09:00- Missing end",
        "@appointment 2026-10-12 9:00 Short hour",
        "-@appointment 2026-10-12 Bad marker",
        "1.@appointment 2026-10-12 Bad ordered marker",
        "plain @appointment 2026-10-12 Not a list item",
        "@appointmentx 2026-10-12 Wrong keyword",
        "appointment 2026-10-12 Missing at",
    ] {
        assert!(parse_appointment_line(bad).is_none(), "{bad:?}");
    }

    let rows = [
        AppointmentRow {
            path: "a.md".to_string(),
            line: 2,
            line_start: 20,
            text: "@appointment 2026-10-12 Good".to_string(),
        },
        AppointmentRow {
            path: "a.md".to_string(),
            line: 3,
            line_start: 60,
            text: "not an appointment".to_string(),
        },
    ];
    let indexed = appointments_from_rows(&rows);
    assert_eq!(indexed.len(), 1);
    assert_eq!(
        (
            indexed[0].path.as_str(),
            indexed[0].line,
            indexed[0].line_start
        ),
        ("a.md", 2, 20)
    );
    assert_eq!(indexed[0].appointment.title, "Good");
    assert_eq!(
        parse_appointment_line("@appointment 2026-10-12  Plan #home, #work/phone.")
            .expect("punct")
            .tags,
        ["home", "work/phone"]
    );
}

#[test]
fn req_cal_5_calendar_days_combine_and_sort_entries() {
    let appointments = vec![
        appt("cal.md", 1, "@appointment 2026-10-12 Zed"),
        appt("cal.md", 2, "@appointment 2026-10-12 09:00 Beta"),
        appt("cal.md", 3, "@appointment 2026-10-12 10:00-11:00 Range"),
        appt("cal.md", 4, "@appointment 2026-10-12 11:00 alpha"),
        appt("cal.md", 5, "@appointment 2026-10-12 11:00 Beta"),
        appt("cal.md", 6, "@appointment 2026-10-13 Standup"),
    ];
    let tasks = vec![
        it("tasks.md", 1, &format!("- [ ] Alpha {DUE} 2026-10-12")),
        it(
            "tasks.md",
            2,
            &format!("- [ ] Gamma {DUE} 2026-10-12 09:00"),
        ),
        it(
            "tasks.md",
            3,
            &format!("- [ ] Point {DUE} 2026-10-12 10:00"),
        ),
        it(
            "tasks.md",
            4,
            &format!("- [ ] another day {DUE} 2026-10-13"),
        ),
        it("tasks.md", 5, "- [ ] no date"),
    ];
    let days = calendar_days(
        &appointments,
        &tasks,
        d(2026, 10, 11),
        d(2026, 10, 14),
        &CalendarFilter::default(),
    );
    assert_eq!(days.len(), 4, "every date in the range, inclusive");
    assert_eq!(
        days.iter().map(|day| day.date).collect::<Vec<_>>(),
        [
            d(2026, 10, 11),
            d(2026, 10, 12),
            d(2026, 10, 13),
            d(2026, 10, 14)
        ]
    );
    assert!(days[0].entries.is_empty());
    assert!(days[3].entries.is_empty());

    let titles =
        |day: usize| -> Vec<String> { days[day].entries.iter().map(|e| e.title.clone()).collect() };
    assert_eq!(
        titles(1),
        [
            "Zed", "Alpha", "Beta", "Gamma", "Point", "Range", "alpha", "Beta"
        ],
        "all-day first, timed by start/end, kind before title within equal start/end"
    );
    let second = &days[1].entries;
    assert_eq!(second[0].kind, CalendarKind::Appointment);
    assert_eq!(second[1].kind, CalendarKind::Task);
    assert_eq!(second[2].kind, CalendarKind::Appointment);
    assert_eq!(second[3].kind, CalendarKind::Task);
    assert_eq!(second[4].end, None);
    assert_eq!(second[5].end, Some(t(11, 0)));
    assert_eq!(second[6].title, "alpha", "title counted case-insensitively");
    assert_eq!(second[7].path, "cal.md");
    assert_eq!(
        second[1].task.as_ref().map(|x| x.description.as_str()),
        Some("Alpha")
    );
    assert!(second[0].task.is_none());
    assert!(!second[0].done);

    assert_eq!(titles(2), ["Standup", "another day"]);
    assert_eq!(
        calendar_days(
            &appointments,
            &tasks,
            d(2026, 10, 14),
            d(2026, 10, 11),
            &CalendarFilter::default()
        ),
        Vec::new(),
        "an inverted range has no days"
    );
}

#[test]
fn req_cal_6_calendar_filters_scopes_queries_and_tags() {
    let appointments = vec![
        appt("cal.md", 1, "@appointment 2026-10-12 Team Sync #work"),
        appt(
            "health/notes.md",
            1,
            "@appointment 2026-10-12 Dentist #health",
        ),
    ];
    let tasks = vec![
        it(
            "tasks/work.md",
            1,
            &format!("- [ ] Submit report #work/urgent {DUE} 2026-10-12"),
        ),
        it(
            "tasks/done.md",
            1,
            &format!("- [x] Finished thing #work {DUE} 2026-10-12 {DONE} 2026-10-11"),
        ),
        it(
            "tasks/done.md",
            2,
            &format!("- [-] Cancelled thing {DUE} 2026-10-12"),
        ),
        it(
            "tasks/home.md",
            1,
            &format!("- [ ] Personal task #home {DUE} 2026-10-12"),
        ),
    ];
    let day = |filter: &CalendarFilter| -> Vec<String> {
        calendar_days(
            &appointments,
            &tasks,
            d(2026, 10, 12),
            d(2026, 10, 12),
            filter,
        )
        .remove(0)
        .entries
        .into_iter()
        .map(|e| e.title)
        .collect()
    };
    let default = day(&CalendarFilter::default());
    assert_eq!(
        default,
        [
            "Dentist #health",
            "Team Sync #work",
            "Personal task #home",
            "Submit report #work/urgent"
        ],
        "default: appointments and open tasks only, sorted; tags stay in title"
    );

    let no_apps = day(&CalendarFilter {
        show_appointments: false,
        ..CalendarFilter::default()
    });
    assert_eq!(
        no_apps,
        ["Personal task #home", "Submit report #work/urgent"]
    );
    assert!(
        no_apps.iter().all(|t| t != "Team Sync" && t != "Dentist"),
        "appointments hidden"
    );

    let no_tasks = day(&CalendarFilter {
        show_tasks: false,
        ..CalendarFilter::default()
    });
    assert_eq!(no_tasks, ["Dentist #health", "Team Sync #work"]);

    let done = day(&CalendarFilter {
        task_scope: TaskScope::Done,
        show_appointments: false,
        ..CalendarFilter::default()
    });
    assert_eq!(
        done,
        ["Cancelled thing", "Finished thing #work"],
        "done includes x and cancelled ('-')"
    );
    let all = day(&CalendarFilter {
        task_scope: TaskScope::All,
        show_appointments: false,
        ..CalendarFilter::default()
    });
    assert_eq!(
        all,
        [
            "Cancelled thing",
            "Finished thing #work",
            "Personal task #home",
            "Submit report #work/urgent"
        ]
    );

    assert_eq!(
        day(&CalendarFilter {
            query: "DENTIST".to_string(),
            ..CalendarFilter::default()
        }),
        ["Dentist #health"],
        "query is case-insensitive over the title"
    );
    assert_eq!(
        day(&CalendarFilter {
            query: "urgent".to_string(),
            ..CalendarFilter::default()
        }),
        ["Submit report #work/urgent"],
        "query also matches raw line text"
    );
    assert_eq!(
        day(&CalendarFilter {
            query: "cal.md".to_string(),
            ..CalendarFilter::default()
        }),
        ["Team Sync #work"],
        "query matches the path"
    );
    assert_eq!(
        day(&CalendarFilter {
            query: "report".to_string(),
            task_scope: TaskScope::Open,
            ..CalendarFilter::default()
        }),
        ["Submit report #work/urgent"]
    );

    assert_eq!(
        day(&CalendarFilter {
            tag: Some("#work".to_string()),
            task_scope: TaskScope::All,
            ..CalendarFilter::default()
        }),
        [
            "Team Sync #work",
            "Finished thing #work",
            "Submit report #work/urgent"
        ],
        "a leading # is ignored and work matches nested work/urgent"
    );
    assert_eq!(
        day(&CalendarFilter {
            tag: Some("work/urgent".to_string()),
            ..CalendarFilter::default()
        }),
        ["Submit report #work/urgent"]
    );
    assert_eq!(
        day(&CalendarFilter {
            tag: Some("#home".to_string()),
            ..CalendarFilter::default()
        }),
        ["Personal task #home"]
    );
    assert_eq!(
        day(&CalendarFilter {
            tag: Some("work".to_string()),
            query: "team".to_string(),
            ..CalendarFilter::default()
        }),
        ["Team Sync #work"],
        "query and tag combine with and"
    );
}

#[test]
fn req_cal_7_calendar_has_no_temporal_gate_relative_to_today() {
    let appointments = vec![
        appt("old.md", 1, "@appointment 1999-01-01 Old appointment"),
        appt("new.md", 1, "@appointment 2099-01-01 Future appointment"),
    ];
    let tasks = vec![
        it("old.md", 1, &format!("- [ ] Old task {DUE} 1999-01-01")),
        it("new.md", 1, &format!("- [ ] Future task {DUE} 2099-01-01")),
        it("middle.md", 1, &format!("- [ ] Past task {DUE} 2026-10-11")),
    ];
    let titles_on = |date: Date| -> Vec<String> {
        calendar_days(
            &appointments,
            &tasks,
            date,
            date,
            &CalendarFilter::default(),
        )
        .remove(0)
        .entries
        .into_iter()
        .map(|e| e.title)
        .collect()
    };
    assert_eq!(
        titles_on(d(1999, 1, 1)),
        ["Old appointment", "Old task"],
        "a task far before today is still listed"
    );
    assert_eq!(
        titles_on(d(2099, 1, 1)),
        ["Future appointment", "Future task"],
        "a task far after today is still listed"
    );
    assert_eq!(titles_on(d(2026, 10, 11)), ["Past task"]);
    assert_eq!(
        titles_on(d(2026, 10, 11)),
        ["Past task"],
        "results do not depend on a 'today' passed anywhere"
    );
}

#[test]
fn req_cal_8_scheduled_date_is_preferred_and_chooses_its_time() {
    let tasks = vec![
        it(
            "a.md",
            1,
            "- [ ] Dual [due:: 2026-10-12 08:00] [scheduled:: 2026-10-13 15:00]",
        ),
        it("a.md", 2, "- [ ] Only due [due:: 2026-10-12 08:00]"),
        it("a.md", 3, &format!("- [ ] Due all day {DUE} 2026-10-12")),
    ];
    let days = calendar_days(
        &[],
        &tasks,
        d(2026, 10, 12),
        d(2026, 10, 13),
        &CalendarFilter::default(),
    );
    let day12: Vec<(&str, Option<Time>)> = days[0]
        .entries
        .iter()
        .map(|e| (e.title.as_str(), e.start))
        .collect();
    let day13: Vec<(&str, Option<Time>)> = days[1]
        .entries
        .iter()
        .map(|e| (e.title.as_str(), e.start))
        .collect();
    assert_eq!(
        day12,
        [("Due all day", None), ("Only due", Some(t(8, 0)))],
        "a task with both dates appears on its scheduled date only"
    );
    assert_eq!(day13, [("Dual", Some(t(15, 0)))]);
}

#[test]
fn req_cal_9_task_time_survives_recurrence_for_start_scheduled_and_due() {
    let line = format!(
        "- [ ] Routine {START} 2026-10-10 08:15 {SCHEDULED} 2026-10-11 09:30 {DUE} 2026-10-12 14:45 {REPEAT} every week"
    );
    let out = lines(&line, today());
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(
        out[0],
        format!(
            "- [x] Routine {START} 2026-10-10 08:15 {SCHEDULED} 2026-10-11 09:30 {DUE} 2026-10-12 14:45 {REPEAT} every week {DONE} 2026-10-12"
        )
    );
    assert_eq!(
        out[1],
        format!(
            "- [ ] Routine {START} 2026-10-17 08:15 {SCHEDULED} 2026-10-18 09:30 {DUE} 2026-10-19 14:45 {REPEAT} every week"
        ),
        "the next occurrence moves each date and keeps each time"
    );
    let spawn = task(&out[1]);
    assert_eq!(spawn.start, Some(d(2026, 10, 17)));
    assert_eq!(spawn.start_time, Some(t(8, 15)));
    assert_eq!(spawn.scheduled, Some(d(2026, 10, 18)));
    assert_eq!(spawn.scheduled_time, Some(t(9, 30)));
    assert_eq!(spawn.due, Some(d(2026, 10, 19)));
    assert_eq!(spawn.due_time, Some(t(14, 45)));
}

#[test]
fn req_todo_1_groups_by_note_title_and_order() {
    let tasks = vec![
        it("Notes/Zeta.md", 2, "- [ ] second"),
        it("Notes/Zeta.md", 0, "- [ ] first"),
        it("Projects/Alpha.MD", 3, "- [ ] alpha task"),
        it("inbox.md", 1, "- [ ] inbox task"),
        it("Notes/Zeta.md", 4, "- [x] done in zeta"),
    ];
    let lists = todo_lists(&tasks, TaskScope::Open, "");
    let summary: Vec<(&str, &str, Vec<&str>)> = lists
        .iter()
        .map(|l| {
            (
                l.path.as_str(),
                l.title.as_str(),
                l.tasks
                    .iter()
                    .map(|t| t.task.description.as_str())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("Notes/Zeta.md", "Zeta", vec!["first", "second"],),
            ("Projects/Alpha.MD", "Alpha", vec!["alpha task"],),
            ("inbox.md", "inbox", vec!["inbox task"]),
        ],
        "lists in path order, tasks in line order, empty lists omitted"
    );

    let dotted = vec![it("a/b/v1.2.md", 1, "- [ ] dotted")];
    let lists = todo_lists(&dotted, TaskScope::Open, "");
    assert_eq!(lists[0].title, "v1.2", "only the .md extension is removed");
}

#[test]
fn req_todo_2_scope_and_query_filter_lists() {
    let tasks = vec![
        it("Notes/Shopping.md", 1, "- [ ] Buy milk"),
        it("Notes/Shopping.md", 2, "- [x] Buy bread"),
        it("Notes/Shopping.md", 3, "- [-] Cancelled eggs"),
        it("Work/Plan.md", 1, "- [ ] Write report"),
        it("Old/Old.md", 1, &format!("- [ ] Ancient {DUE} 1999-01-01")),
        it(
            "Future/Future.md",
            1,
            &format!("- [ ] Far away {DUE} 2099-01-01"),
        ),
    ];
    let names = |lists: &[regolith_markdown_tasks::TodoList]| -> Vec<(String, Vec<String>)> {
        lists
            .iter()
            .map(|l| {
                (
                    l.title.clone(),
                    l.tasks.iter().map(|t| t.task.description.clone()).collect(),
                )
            })
            .collect()
    };

    let open = todo_lists(&tasks, TaskScope::Open, "");
    assert_eq!(
        names(&open),
        [
            ("Future".to_string(), vec!["Far away".to_string()]),
            ("Shopping".to_string(), vec!["Buy milk".to_string()]),
            ("Old".to_string(), vec!["Ancient".to_string()]),
            ("Plan".to_string(), vec!["Write report".to_string()]),
        ],
        "Old and Future both appear: there is no temporal gate, and lists are in path order"
    );
    let done = todo_lists(&tasks, TaskScope::Done, "");
    assert_eq!(
        names(&done),
        [(
            "Shopping".to_string(),
            vec!["Buy bread".to_string(), "Cancelled eggs".to_string()]
        )]
    );
    let all = todo_lists(&tasks, TaskScope::All, "");
    assert_eq!(
        all.iter().map(|l| l.tasks.len()).sum::<usize>(),
        6,
        "All includes open, done and cancelled"
    );

    assert_eq!(
        names(&todo_lists(&tasks, TaskScope::All, "MILK")),
        [("Shopping".to_string(), vec!["Buy milk".to_string()])],
        "case-insensitive description query"
    );
    assert_eq!(
        names(&todo_lists(&tasks, TaskScope::Open, "Write work/plan")),
        Vec::new(),
        "query is a substring, not all words across fields"
    );
    assert_eq!(
        names(&todo_lists(&tasks, TaskScope::All, "work")),
        [("Plan".to_string(), vec!["Write report".to_string()])],
        "query matches the note path"
    );
    assert_eq!(
        names(&todo_lists(&tasks, TaskScope::All, "shopping")),
        [(
            "Shopping".to_string(),
            vec![
                "Buy milk".to_string(),
                "Buy bread".to_string(),
                "Cancelled eggs".to_string()
            ]
        )],
        "query matches the list title"
    );
    assert!(todo_lists(&tasks, TaskScope::All, "nonexistent").is_empty());
}

// ---- REQ-TASK-8: no query language inside note bodies (P4, D27) ----------------------------------------

fn code_lines_of_src(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("src folder").flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("source");
            for line in text.lines() {
                if !line.trim_start().starts_with("//") {
                    out.push((
                        path.file_name()
                            .expect("name")
                            .to_string_lossy()
                            .into_owned(),
                        line.to_string(),
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn req_task_8_note_bodies_are_never_read_as_queries() {
    // A fence that looks like a query block in another tool is ordinary text here: no source line of
    // this crate recognizes one, and the lines such a block holds are not tasks.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (file, line) in code_lines_of_src(&src) {
        for marker in ["```tasks", "```dataview", "```query", "```dataviewjs"] {
            assert!(!line.contains(marker), "{file} reads a query fence: {line}");
        }
    }
    for line in [
        "not done",
        "due before tomorrow",
        "sort by due",
        "group by folder",
        "path includes notes",
    ] {
        assert!(parse_task_line(line).is_none(), "{line:?} is not a task");
    }
}
