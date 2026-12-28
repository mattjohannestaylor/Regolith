# tasks contract

Requirements: REQ-TASK-1 to 8 (section 6.5), D24, D27. Code: `crates/tasks/src/contract.rs`.
Tests: `crates/tasks/tests/acceptance.rs`.

## What it is

A task is a list item with a checkbox; its metadata is plain text in the same line (P1, P4). Everything
here is a **pure function over text that returns the exact edit to make**. The crate never touches a
file: `workspace` applies the edit through `vault-core`, and the criterion "only the target line
changes" (REQ-TASK-6) is checked on the edit itself. Dates are calendar dates with no time and no zone,
so daylight-saving changes cannot affect date arithmetic (REQ-TASK-4).

Surface: `parse_task_line`, `set_metadata`, `toggle`, `verified_toggle` (re-read, find the line by
number and text hash, abort if it changed), `quick_add`, `parse_recurrence` and `next_occurrence`,
`tasks_from_rows` (from `index`), saved views as TOML (`view_to_toml`, `view_from_toml`) and
`apply_view` (filter, group, sort, limit).

## Decisions `[A]`

- **Status** is any single character; space is to-do, `x` or `X` done, anything else custom.
- **Ordered lists count as tasks** (`1. [ ] x`); indentation and the list marker are preserved.
- **Both syntaxes are read, the writer is configurable**; the default writer is emoji (D24).
  `[repeat:: ...]` is an alias of `[recurrence:: ...]`. A variation selector after an emoji is accepted.
- **Impossible dates are not metadata** (`2026-02-30` stays in the description).
- **Removing metadata** keeps the order of the rest of the line.
- **Completing a recurring task** puts the **new occurrence below** the completed one. "Fixed schedule"
  shifts from the old due date; "when done" shifts from the completion date. **Without a due date, the
  first date present drives the shift; with no date at all there is nothing to count from and no new
  occurrence is made.**
- **Sorting**: earliest first, undated last.

## What the tests exercise

Golden parsing over both syntaxes and custom statuses; recurrence tables (month ends, leap years,
weekday lists, "last day", DST-safe date math); toggle round trips proving only the target line
changes; verified toggle aborting on a changed line; quick-add placement; view TOML round trip and
filtering, grouping and sorting.

## Not covered

The task panel itself (REQ-TASK-5's UI: click to jump, in-place checkbox) is `app-ui`.
