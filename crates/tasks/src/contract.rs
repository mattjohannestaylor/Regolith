//! The `tasks` interface contract (task G0-5; REQ-TASK-1 to REQ-TASK-8, section 6.5, D24, D27). A
//! compiling sketch; prose and rationale are in `docs/contributor/interfaces/tasks.md`.
//!
//! A task is a list item with a checkbox, and its metadata is plain text in the same line (P1, P4).
//! Everything here is a **pure function over text** that returns the exact edit to make: the crate
//! never touches a file. The workspace applies the edit through `vault-core`, and the criterion
//! "only the target line changes" (REQ-TASK-6) is checked on the edit itself.
//!
//! Dates are calendar dates with no time and no zone, so date arithmetic cannot be affected by
//! daylight-saving changes (REQ-TASK-4).
//!
//! Emoji tokens follow the Tasks plugin `[U]`: due 📅, start 🛫, scheduled ⏳, created ➕, done ✅,
//! cancelled ❌, recurrence 🔁, priority 🔺 ⏫ 🔼 🔽 ⏬, id 🆔, depends-on ⛔. Inline fields use the
//! same names: `[due:: 2026-10-12]`.

use std::ops::Range;

use regolith_markdown_index::TaskRow;

/// A calendar date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    /// Year.
    pub year: i32,
    /// Month 1 to 12.
    pub month: u8,
    /// Day 1 to 31.
    pub day: u8,
}

/// A day of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

impl Date {
    /// This date moved by `days` calendar days (negative goes back). Pure calendar arithmetic.
    ///
    /// Not implemented yet: Gate 1 task B6.
    pub fn add_days(self, days: i64) -> Date {
        let _ = days;
        todo!("B6: date arithmetic (Gate 1, section 8.5)")
    }

    /// The day of the week.
    ///
    /// Not implemented yet: Gate 1 task B6.
    pub fn weekday(self) -> Weekday {
        todo!("B6: date arithmetic (Gate 1, section 8.5)")
    }

    /// Parse `YYYY-MM-DD`; `None` for anything else, including impossible dates.
    ///
    /// Not implemented yet: Gate 1 task B6.
    pub fn parse(text: &str) -> Option<Date> {
        let _ = text;
        todo!("B6: date arithmetic (Gate 1, section 8.5)")
    }
}

/// Task priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// 🔺
    Highest,
    /// ⏫
    High,
    /// 🔼
    Medium,
    /// 🔽
    Low,
    /// ⏬
    Lowest,
}

/// The unit of an `every N units` rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Days.
    Day,
    /// Weeks.
    Week,
    /// Months.
    Month,
    /// Years.
    Year,
}

/// The shape of a recurrence rule (REQ-TASK-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Every {
    /// `every 3 days`, `every week`, `every 2 months`, `every year`.
    Interval {
        /// How many units.
        n: u32,
        /// The unit.
        unit: Unit,
    },
    /// `every weekday`, `every monday and friday`.
    Weekdays(Vec<Weekday>),
    /// `every month on the 15th`. A month without that day gets its last day (clamping).
    MonthDay(u8),
    /// `every month on the last day`.
    LastDayOfMonth,
}

/// A parsed recurrence rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recurrence {
    /// The rule.
    pub every: Every,
    /// `when done`: the next date counts from the completion date, not from the due date.
    pub when_done: bool,
}

/// Parse the text after 🔁 or `recurrence::`. `None` if it is not in the supported subset.
///
/// Not implemented yet: Gate 1 task B6.
pub fn parse_recurrence(text: &str) -> Option<Recurrence> {
    let _ = text;
    todo!("B6: recurrence (Gate 1, section 8.5)")
}

/// The date of the next occurrence. For a fixed schedule it is the first date of the rule strictly
/// after `anchor` (the task's due date); `when_done` rules count from `completed_on` instead.
/// Month ends are clamped (31 January plus one month is 28 or 29 February); a year rule on 29
/// February gives 28 February in a common year.
///
/// Not implemented yet: Gate 1 task B6.
pub fn next_occurrence(rule: &Recurrence, anchor: Date, completed_on: Date) -> Date {
    let _ = (rule, anchor, completed_on);
    todo!("B6: recurrence (Gate 1, section 8.5)")
}

/// Which syntax writes metadata the task does not have yet (D24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriterFormat {
    /// `📅 2026-10-12` (the default, for compatibility with existing vaults).
    Emoji,
    /// `[due:: 2026-10-12]`.
    InlineFields,
}

/// A parsed task line. The description is the line with the list marker, checkbox and metadata
/// tokens removed; tags stay in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// The status character: space, `x`, `X`, `/`, `-`, `>`, ...
    pub status: char,
    /// Leading whitespace of the line, in bytes.
    pub indent: usize,
    /// The description without metadata.
    pub description: String,
    /// Due date.
    pub due: Option<Date>,
    /// Start date.
    pub start: Option<Date>,
    /// Scheduled date.
    pub scheduled: Option<Date>,
    /// Created date.
    pub created: Option<Date>,
    /// Done date.
    pub done: Option<Date>,
    /// Cancelled date.
    pub cancelled: Option<Date>,
    /// Recurrence rule.
    pub recurrence: Option<Recurrence>,
    /// Priority.
    pub priority: Option<Priority>,
    /// Task id.
    pub id: Option<String>,
    /// Ids this task depends on.
    pub depends_on: Vec<String>,
    /// Tags in the description, without `#`.
    pub tags: Vec<String>,
}

impl Task {
    /// Space is to-do, `x` and `X` are done, anything else is a custom status (REQ-TASK-1).
    pub fn is_done(&self) -> bool {
        self.status == 'x' || self.status == 'X'
    }

    /// Whether the status is the to-do space.
    pub fn is_todo(&self) -> bool {
        self.status == ' '
    }
}

/// Parse a line as a task (REQ-TASK-1, REQ-TASK-2). The line is a list item (`-`, `*`, `+` or `1.`)
/// with `[c]` and a space after it, where `c` is one character. A date token with an impossible date
/// is not metadata and stays in the description `[A]`. Both syntaxes are read, and may be mixed.
///
/// Not implemented yet: Gate 1 task B6.
pub fn parse_task_line(line: &str) -> Option<Task> {
    let _ = line;
    todo!("B6: task parser (Gate 1, section 8.5)")
}

/// Which date field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateField {
    /// Due.
    Due,
    /// Start.
    Start,
    /// Scheduled.
    Scheduled,
    /// Created.
    Created,
    /// Done.
    Done,
    /// Cancelled.
    Cancelled,
}

/// A change to one piece of metadata in a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataChange {
    /// Set or (with `None`) remove a date.
    Date(DateField, Option<Date>),
    /// Set or remove the priority.
    Priority(Option<Priority>),
    /// Set or remove the recurrence text (what follows 🔁).
    Recurrence(Option<String>),
}

/// Why a task operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskError {
    /// The line is not a task.
    NotATask,
    /// The line is not what the index saw: abort, re-index and ask again (REQ-TASK-6).
    Changed,
    /// A saved view could not be read.
    BadView(String),
}

/// Change one piece of metadata in a task line and nothing else. An existing token is replaced in
/// place, keeping its syntax; a missing one is appended at the end of the line in `writer`'s syntax;
/// `None` removes the token and one adjoining space (REQ-TASK-2).
///
/// Not implemented yet: Gate 1 task B6.
pub fn set_metadata(
    line: &str,
    change: &MetadataChange,
    writer: WriterFormat,
) -> Result<String, TaskError> {
    let _ = (line, change, writer);
    todo!("B6: task writer (Gate 1, section 8.5)")
}

/// Settings for completing a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleOptions {
    /// Stamp the done date when completing, and remove it when un-completing.
    pub stamp_done_date: bool,
    /// Syntax for a done date that has to be added.
    pub writer: WriterFormat,
}

impl Default for ToggleOptions {
    fn default() -> Self {
        ToggleOptions {
            stamp_done_date: true,
            writer: WriterFormat::Emoji,
        }
    }
}

/// The lines that replace one task line after a toggle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toggled {
    /// Usually one line. Completing a recurring task gives two: the completed task, then the next
    /// occurrence below it `[A]`.
    pub lines: Vec<String>,
}

/// Toggle a task line (REQ-TASK-3). A space becomes `x`; `x` and `X` become a space and lose the done
/// date; any other status becomes `x` `[A]`. Completing a task with a recurrence rule and at least
/// one date adds the next occurrence with start, scheduled and due moved by the same distance as the
/// due date (or the first date present); without a date there is no next occurrence `[A]`.
///
/// Not implemented yet: Gate 1 task B6.
pub fn toggle(line: &str, today: Date, options: &ToggleOptions) -> Result<Toggled, TaskError> {
    let _ = (line, today, options);
    todo!("B6: task toggle (Gate 1, section 8.5)")
}

/// A text edit: replace `range` with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    /// Bytes to replace.
    pub range: Range<usize>,
    /// The replacement.
    pub text: String,
}

/// A hash of a line's text, used to find it again (REQ-TASK-6). It is deterministic across runs and
/// machines.
///
/// Not implemented yet: Gate 1 task B6.
pub fn line_hash(line: &str) -> u64 {
    let _ = line;
    todo!("B6: line hash (Gate 1, section 8.5)")
}

/// The verified, targeted edit behind an in-place toggle from the panel (REQ-TASK-6). `file_text` is
/// the file as just re-read; `line` and `expected_hash` are what the index saw. If the line at that
/// number no longer has that hash, the result is `TaskError::Changed` and the caller re-indexes. The
/// edit covers only that line, without its line break; a second line for a recurrence is added with
/// the file's own line-break style.
///
/// Not implemented yet: Gate 1 task B6.
pub fn verified_toggle(
    file_text: &str,
    line: usize,
    expected_hash: u64,
    today: Date,
    options: &ToggleOptions,
) -> Result<TextEdit, TaskError> {
    let _ = (file_text, line, expected_hash, today, options);
    todo!("B6: verified toggle (Gate 1, section 8.5)")
}

/// Settings for quick-add (REQ-TASK-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct QuickAddOptions {
    /// Stamp a created date.
    pub stamp_created: bool,
    /// Syntax for the created date.
    pub writer: Option<WriterFormat>,
}

/// The edit that captures a task into the inbox note: append `- [ ] text` at the end of the file,
/// starting a new line if the file does not end with one and using the file's own line-break style
/// (REQ-TASK-7, REQ-BUF-2).
///
/// Not implemented yet: Gate 1 task B6.
pub fn quick_add(
    inbox_text: &str,
    task_text: &str,
    today: Date,
    options: &QuickAddOptions,
) -> TextEdit {
    let _ = (inbox_text, task_text, today, options);
    todo!("B6: quick-add (Gate 1, section 8.5)")
}

// ---- Saved views (REQ-TASK-5) --------------------------------------------------------------------

/// A task found in the vault: the parsed task and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedTask {
    /// The note.
    pub path: String,
    /// Zero-based line.
    pub line: usize,
    /// Byte offset of the start of the line.
    pub line_start: usize,
    /// The whole line.
    pub text: String,
    /// The parsed task.
    pub task: Task,
}

/// Turn index rows into tasks, skipping rows that no longer parse.
///
/// Not implemented yet: Gate 1 task B6.
pub fn tasks_from_rows(rows: &[TaskRow]) -> Vec<IndexedTask> {
    let _ = rows;
    todo!("B6: tasks from the index (Gate 1, section 8.5)")
}

/// A status filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFilter {
    /// Status space.
    Todo,
    /// Status `x` or `X`.
    Done,
    /// Any other status.
    Custom,
    /// Everything but done: to-do and custom.
    NotDone,
}

/// A due-date range, relative to today or fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueRange {
    /// Before today.
    Overdue,
    /// Today.
    Today,
    /// From today through `n` days ahead.
    NextDays(u32),
    /// A fixed range, inclusive at both ends; `None` is open.
    Between(Option<Date>, Option<Date>),
    /// No due date.
    None,
}

/// A filter of a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskFilter {
    /// By status.
    Status(StatusFilter),
    /// By due range.
    Due(DueRange),
    /// By tag (a nested tag counts under its parent).
    Tag(String),
    /// By path prefix.
    Path(String),
    /// By priority.
    Priority(Priority),
}

/// How a view groups tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    /// By note.
    Path,
    /// By due date (no date last).
    Due,
    /// By priority (none last).
    Priority,
    /// By status character.
    Status,
}

/// How a view sorts tasks within a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    /// By due date, earliest first, no date last.
    Due,
    /// By priority, highest first, none last.
    Priority,
    /// By path and line.
    Path,
    /// By description, case-insensitive.
    Description,
}

/// A saved view, stored as TOML in `.regolith/views/` (REQ-TASK-5).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct View {
    /// The view's name (its file name without `.toml`).
    pub name: String,
    /// Filters, all of which must hold.
    pub filters: Vec<TaskFilter>,
    /// Grouping.
    pub group_by: Option<GroupBy>,
    /// Sort keys, applied in order.
    pub sort: Vec<SortKey>,
    /// Most tasks to show.
    pub limit: Option<usize>,
}

/// A group of tasks in a view's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The heading: a path, a date, a priority name, or a status character; empty with no grouping.
    pub title: String,
    /// The tasks, sorted.
    pub tasks: Vec<IndexedTask>,
}

/// Write a view as TOML.
///
/// Not implemented yet: Gate 1 task B6.
pub fn view_to_toml(view: &View) -> String {
    let _ = view;
    todo!("B6: saved views (Gate 1, section 8.5)")
}

/// Read a view from TOML. The inverse of `view_to_toml`: `view_from_toml(&view_to_toml(v)) == v`.
///
/// Not implemented yet: Gate 1 task B6.
pub fn view_from_toml(name: &str, text: &str) -> Result<View, TaskError> {
    let _ = (name, text);
    todo!("B6: saved views (Gate 1, section 8.5)")
}

/// Run a view over tasks: filter, group, sort, limit (the limit applies to the total).
///
/// Not implemented yet: Gate 1 task B6.
pub fn apply_view(view: &View, tasks: &[IndexedTask], today: Date) -> Vec<Group> {
    let _ = (view, tasks, today);
    todo!("B6: saved views (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_and_todo_follow_the_status_character() {
        let mut t = Task {
            status: ' ',
            indent: 0,
            description: String::new(),
            due: None,
            start: None,
            scheduled: None,
            created: None,
            done: None,
            cancelled: None,
            recurrence: None,
            priority: None,
            id: None,
            depends_on: Vec::new(),
            tags: Vec::new(),
        };
        assert!(t.is_todo() && !t.is_done());
        for s in ['x', 'X'] {
            t.status = s;
            assert!(t.is_done() && !t.is_todo());
        }
        t.status = '/';
        assert!(!t.is_done() && !t.is_todo(), "a custom status is neither");
    }

    #[test]
    fn priorities_order_from_highest_to_lowest() {
        assert!(
            Priority::Highest < Priority::High
                && Priority::High < Priority::Medium
                && Priority::Low < Priority::Lowest
        );
    }

    #[test]
    fn toggle_options_default_to_stamping_with_emoji() {
        let o = ToggleOptions::default();
        assert!(o.stamp_done_date && o.writer == WriterFormat::Emoji);
    }

    #[test]
    fn dates_order_chronologically() {
        let d = |y, m, day| Date {
            year: y,
            month: m,
            day,
        };
        assert!(
            d(2026, 10, 12) < d(2026, 10, 13)
                && d(2026, 12, 31) < d(2027, 1, 1)
                && d(2025, 12, 31) < d(2026, 1, 1)
        );
    }
}
