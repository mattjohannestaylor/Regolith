//! The `tasks` interface contract (task G0-5; REQ-TASK-1 to REQ-TASK-8, section 6.5, D24, D27). A
//! compiling sketch; prose and rationale are in `docs/code_documentation/interfaces/tasks.md`.
//!
//! A task is a list item with a checkbox, and its metadata is plain text in the same line (P1, P4).
//! Everything here is a **pure function over text** that returns the exact edit to make: the crate
//! never touches a file. The workspace applies the edit through `vault-core`, and the criterion
//! "only the target line changes" (REQ-TASK-6) is checked on the edit itself.
//!
//! Dates are calendar dates with no zone, and the optional time-of-day fields are unzoned `HH:MM`
//! wall-clock values, so daylight-saving changes cannot be affected by or affect date arithmetic
//! (REQ-TASK-4). Appointment lines (`@appointment ...`) parse with optional start/end times, and
//! the calendar-day and todo-list builders are pure projections of indexed tasks and appointments.
//!
//! Emoji tokens follow the Tasks plugin `[U]`: due 📅, start 🛫, scheduled ⏳, created ➕, done ✅,
//! cancelled ❌, recurrence 🔁, priority 🔺 ⏫ 🔼 🔽 ⏬, id 🆔, depends-on ⛔. Inline fields use the
//! same names: `[due:: 2026-10-12]`. Due, start and scheduled may carry a trailing ` HH:MM` time.

use std::ops::Range;

use regolith_markdown_index::{AppointmentRow, TaskRow};

/// A time of day without a date or time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    /// Hour 0 to 23.
    pub hour: u8,
    /// Minute 0 to 59.
    pub minute: u8,
}

impl Time {
    /// Parse exactly `HH:MM` (24-hour clock, two ASCII digits each). `None` for anything else.
    pub fn parse(text: &str) -> Option<Time> {
        crate::dates::parse_time(text)
    }

    /// Zero-padded `HH:MM`.
    pub fn format(self) -> String {
        crate::dates::format_time(self)
    }
}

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
    pub fn add_days(self, days: i64) -> Date {
        crate::dates::from_days(crate::dates::to_days(self) + days)
    }

    /// The day of the week.
    pub fn weekday(self) -> Weekday {
        crate::dates::weekday(self)
    }

    /// Parse `YYYY-MM-DD`; `None` for anything else, including impossible dates.
    pub fn parse(text: &str) -> Option<Date> {
        crate::dates::parse_date(text)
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
pub fn parse_recurrence(text: &str) -> Option<Recurrence> {
    crate::dates::parse_rule(text)
}

/// The date of the next occurrence. For a fixed schedule it is the first date of the rule strictly
/// after `anchor` (the task's due date); `when_done` rules count from `completed_on` instead.
/// Month ends are clamped (31 January plus one month is 28 or 29 February); a year rule on 29
/// February gives 28 February in a common year.
pub fn next_occurrence(rule: &Recurrence, anchor: Date, completed_on: Date) -> Date {
    crate::dates::next(rule, anchor, completed_on)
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
    /// Bytes before the list marker: leading whitespace and any blockquote prefixes (`>`).
    /// Recorded, never a validity rule.
    pub indent: usize,
    /// The description without metadata.
    pub description: String,
    /// Due date.
    pub due: Option<Date>,
    /// Due time, when the due token carried ` HH:MM`.
    pub due_time: Option<Time>,
    /// Start date.
    pub start: Option<Date>,
    /// Start time, when the start token carried ` HH:MM`.
    pub start_time: Option<Time>,
    /// Scheduled date.
    pub scheduled: Option<Date>,
    /// Scheduled time, when the scheduled token carried ` HH:MM`.
    pub scheduled_time: Option<Time>,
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

/// Parse a line as a task (REQ-TASK-1, REQ-TASK-2). The line is a list item (`-`, `*`, `+`, or
/// digits with a `.` or `)` delimiter), any run of white space (spaces or tabs), `[c]`, and then
/// end-of-line or white space, where `c` is one character. Leading indentation and blockquote
/// prefixes (`>`) may precede the marker and are recorded in `Task::indent`, never a validity
/// rule: this is the same grammar the index extracts rows with and the editor renders, so a line
/// either reaches the tasks views whole or not at all. A date token with an impossible date
/// is not metadata and stays in the description `[A]`. Both syntaxes are read, and may be mixed.
pub fn parse_task_line(line: &str) -> Option<Task> {
    crate::parse::parse_task(line)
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
    /// Set or remove the time suffix of an existing dated token. Only due, start and scheduled
    /// carry a time; setting a time when the field has no dated token leaves the line unchanged.
    Time(DateField, Option<Time>),
    /// Set or remove the priority.
    Priority(Option<Priority>),
    /// Set or remove the recurrence text (what follows 🔁).
    Recurrence(Option<String>),
    /// Set or remove the task id (🆔 / `[id:: ...]`).
    Id(Option<String>),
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
/// `None` removes the token and one adjoining white-space character (REQ-TASK-2).
pub fn set_metadata(
    line: &str,
    change: &MetadataChange,
    writer: WriterFormat,
) -> Result<String, TaskError> {
    crate::parse::set_meta(line, change, writer)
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
/// due date (or the first date present); without a date there is no next occurrence `[A]`. The next
/// occurrence drops the 🆔 id and the done date (the completed line keeps both) and, if it carries a
/// created date, has it refreshed to the toggle day.
pub fn toggle(line: &str, today: Date, options: &ToggleOptions) -> Result<Toggled, TaskError> {
    crate::parse::toggle_line(line, today, options)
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
pub fn line_hash(line: &str) -> u64 {
    crate::parse::hash_line(line)
}

/// The verified, targeted edit behind an in-place toggle from the panel (REQ-TASK-6). `file_text` is
/// the file as just re-read; `line` and `expected_hash` are what the index saw. If the line at that
/// number no longer has that hash, the result is `TaskError::Changed` and the caller re-indexes. The
/// edit covers only that line, without its line break; a second line for a recurrence is added with
/// the file's own line-break style.
pub fn verified_toggle(
    file_text: &str,
    line: usize,
    expected_hash: u64,
    today: Date,
    options: &ToggleOptions,
) -> Result<TextEdit, TaskError> {
    crate::parse::verified(file_text, line, expected_hash, today, options)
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
pub fn quick_add(
    inbox_text: &str,
    task_text: &str,
    today: Date,
    options: &QuickAddOptions,
) -> TextEdit {
    crate::parse::quick_add_edit(inbox_text, task_text, today, options)
}

// ---- Saved views (REQ-TASK-5) --------------------------------------------------------------------

// ---- Appointments -------------------------------------------------------------------------------

/// A parsed appointment line: a dated title with an optional start and end time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appointment {
    /// The appointment date.
    pub date: Date,
    /// Start time, or `None` for an all-day appointment.
    pub start: Option<Time>,
    /// End time; only present when a start time is present and end >= start.
    pub end: Option<Time>,
    /// The title as written, without surrounding white space.
    pub title: String,
    /// `#tag` names in the title, without `#`.
    pub tags: Vec<String>,
}

/// Parse an appointment line. The line has optional indentation, blockquote prefixes and an
/// optional list marker before `@appointment`, then a date, an optional `HH:MM` start and
/// `-HH:MM`/`–HH:MM` end range, and a non-empty title. `None` for malformed dates, times, ranges,
/// a missing title or a line that does not start with the literal after its optional prefixes.
pub fn parse_appointment_line(line: &str) -> Option<Appointment> {
    crate::appointment::parse(line)
}

/// An appointment found in the vault: the parsed appointment and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedAppointment {
    /// The note.
    pub path: String,
    /// Zero-based line.
    pub line: usize,
    /// Byte offset of the start of the line.
    pub line_start: usize,
    /// The whole line.
    pub text: String,
    /// The parsed appointment.
    pub appointment: Appointment,
}

/// Turn index rows into appointments, skipping rows that no longer parse.
pub fn appointments_from_rows(rows: &[AppointmentRow]) -> Vec<IndexedAppointment> {
    crate::appointment::from_rows(rows)
}

// ---- Calendar and todo lists --------------------------------------------------------------------

/// Which statuses a calendar or todo list includes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskScope {
    /// Not done and not cancelled (`-`).
    #[default]
    Open,
    /// Done or cancelled (`-`).
    Done,
    /// Both open and done.
    All,
}

/// Filters for the calendar view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarFilter {
    /// Show appointments.
    pub show_appointments: bool,
    /// Show scheduled/due tasks.
    pub show_tasks: bool,
    /// Which task statuses are visible.
    pub task_scope: TaskScope,
    /// Case-insensitive substring over title/description, path or line text.
    pub query: String,
    /// Optional tag filter (exact or nested under it; a leading `#` is ignored).
    pub tag: Option<String>,
}

impl Default for CalendarFilter {
    fn default() -> Self {
        CalendarFilter {
            show_appointments: true,
            show_tasks: true,
            task_scope: TaskScope::Open,
            query: String::new(),
            tag: None,
        }
    }
}

/// What kind of calendar entry this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarKind {
    /// An `@appointment` line.
    Appointment,
    /// A task with a scheduled or due date.
    Task,
}

/// One entry on a calendar day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarEntry {
    /// Appointment or task.
    pub kind: CalendarKind,
    /// The day it belongs to.
    pub date: Date,
    /// Start time, or `None` for all-day.
    pub start: Option<Time>,
    /// End time, when given.
    pub end: Option<Time>,
    /// Appointment title or task description.
    pub title: String,
    /// The note path.
    pub path: String,
    /// Zero-based line.
    pub line: usize,
    /// Byte offset of the start of the line.
    pub line_start: usize,
    /// The whole line.
    pub text: String,
    /// Whether a task is done (always false for an appointment).
    pub done: bool,
    /// The parsed task, when this entry is a task.
    pub task: Option<Task>,
}

/// All entries on one date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDay {
    /// The date.
    pub date: Date,
    /// Entries on that date, sorted deterministically.
    pub entries: Vec<CalendarEntry>,
}

/// Build the calendar days from `from` to `to` inclusive, with one entry per appointment or task
/// day. There is no dependence on today: every date in the range is treated the same way.
pub fn calendar_days(
    appointments: &[IndexedAppointment],
    tasks: &[IndexedTask],
    from: Date,
    to: Date,
    filter: &CalendarFilter,
) -> Vec<CalendarDay> {
    crate::calendar::calendar_days(appointments, tasks, from, to, filter)
}

/// Tasks grouped by note for the todo-list view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoList {
    /// The note path.
    pub path: String,
    /// The note's file stem (name without folder and `.md`).
    pub title: String,
    /// Filtered tasks in line order.
    pub tasks: Vec<IndexedTask>,
}

/// Group tasks by note for the todo-list view. Lists are ordered by path ascending, tasks inside
/// each list by line ascending; empty lists are omitted.
pub fn todo_lists(tasks: &[IndexedTask], scope: TaskScope, query: &str) -> Vec<TodoList> {
    crate::calendar::todo_lists(tasks, scope, query)
}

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
pub fn tasks_from_rows(rows: &[TaskRow]) -> Vec<IndexedTask> {
    rows.iter()
        .filter_map(|r| {
            Some(IndexedTask {
                path: r.path.clone(),
                line: r.line,
                line_start: r.line_start,
                text: r.text.clone(),
                task: parse_task_line(&r.text)?,
            })
        })
        .collect()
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
pub fn view_to_toml(view: &View) -> String {
    crate::views::to_toml(view)
}

/// Read a view from TOML. The inverse of `view_to_toml`: `view_from_toml(&view_to_toml(v)) == v`.
pub fn view_from_toml(name: &str, text: &str) -> Result<View, TaskError> {
    crate::views::from_toml(name, text)
}

/// Run a view over tasks: filter, group, sort, limit (the limit applies to the total).
pub fn apply_view(view: &View, tasks: &[IndexedTask], today: Date) -> Vec<Group> {
    crate::views::apply(view, tasks, today)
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
