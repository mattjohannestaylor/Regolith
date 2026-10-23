# md-transforms contract

Requirements: REQ-CMD-3, REQ-CMD-4, REQ-TBL-2 to REQ-TBL-7, REQ-XLS-1 to REQ-XLS-3, INV-RT-3.
Code: `crates/md-transforms/src/contract.rs`. Tests: `crates/md-transforms/tests/acceptance.rs`.

## What it is

Pure functions: text, syntax and selections in, a `Transaction` out. `apply` is the real interface;
`apply_to_str` is the form the specification asks tests to use (6.12): `(text, selection)` in,
`(text, selection)` out. Nothing here parses a note and writes it back (P2).

## Decisions `[A]` (the specification is silent; the tests encode them)

- **Toggling an inline format.** An empty selection keeps its place in the word: `hello world` with
  the caret at 2 becomes `**hello** world` with the caret at 4. A selection keeps covering the same
  text, now inside the markers. The same command again removes the markers and restores the
  selection exactly. On an empty line the command writes an empty pair with the caret between.
  Bold inside italic is written `***x***`.
- **Table commands put the caret in the new row or column**, so the inverse command (delete) acts on it.
  Shift-Tab in the first cell stays put. Tab in the last cell appends a row and moves into it.
- **Sorting** treats a column of numbers as numbers.
- **Format** pads columns, rewrites the delimiter row, pads ragged rows (REQ-TBL-6), and touches only
  the table containing the caret (REQ-TBL-5). Tests compare cell grids, not padding.
- **Copy as TSV** has no trailing newline.
- **Paste conversion.** TSV is preferred over HTML when both are present (XLS-1). Quoted cells with
  newlines become `<br>`; pipes are escaped; doubled quotes are one quote; trailing empty cells are
  kept. With `first_row_is_header = false` an empty header row is added, because a markdown table needs one.
  Above `confirm_above_cells` the outcome is `NeedsConfirmation`. A URL pasted over a selection becomes `[sel](url)`.
- **Convert to table**: tabs win over commas when a block has both.
- **No command emits HTML or style attributes** (CMD-3). Tested over every non-table command.
- A link command leaves the caret inside the empty `()`.

## Not in this contract yet

Smart typing (Enter and Shift-Enter in tables, backspace on an empty new row: REQ-TBL-2 and TBL-3) and
list continuation (5.9). They need an input API that is not designed yet; their tests are pending
stubs in `acceptance_pending.rs`.

## Smart typing (0.1.3, D51)

`Key` is `Enter`, `ShiftEnter`, `Backspace` or `Char(c)`. `apply_key` and `apply_key_to_str` return a
transaction (origin `Typing`, one undo step) or `NotApplicable`, which means the caller does the ordinary
action. Nothing is smart inside a fenced code block, and `Editor::type_key` is off while composing (R4).

| Key | Where | Result |
|---|---|---|
| Enter | table | caret moves down one row, same column; on the last row a row is appended `[A]` |
| Enter | list item | continues the list (same marker, indent and checkbox); an empty item ends the level (outdent when nested, marker removed at top level); text after the caret moves to the new item; a counting numbered list is renumbered after the new item, a list numbered 1. 1. 1. keeps its style |
| Shift-Enter | a typed header row that is not yet a table | delimiter row and one empty body row are written, caret in the first body cell; a blank line is added if a paragraph follows directly |
| Backspace | a body row whose cells are all empty | the row is removed, caret goes to the row above, same column |
| Char | the header row of a table | if the typed character makes the header wider than the delimiter or a body row, those rows grow in place (` --- |` and ` |`); nothing else is rewritten |

Formulas are out (D10, REQ-TBL-8): a cell that looks like a formula is text, and a test pins that.
