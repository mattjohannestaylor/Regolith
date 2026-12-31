# Navigation panels

The navigation surfaces live in three places, not one tab list. **Backlinks**, **Tags**, **Properties**, **Outline** and **History** are tabs on the right sidebar. **Graph** is its own top-level menu and tab. **Tasks**, **Calendar**, **Todo**, **Frontmatter Index**, **Templates** and the filtered **Tags** panel open as main tabs, while the dated-note commands open notes. Notes in the vault's template folder are left out of Tasks, Calendar, Todo and the Frontmatter Index.

## Sidebar tabs (right side of the window)

The sidebar follows the active note: on a tab that shows no note it says so. It remembers the tab it was showing per window.

- **Outline** lists the open note's headings; clicking one jumps to it, and the chevron folds its headings in the list. The **H1–H6** buttons above the list set the deepest heading level shown: **H6** (the default) lists every heading, **H2** shows H1 and H2 and hides deeper ones, and the active level is highlighted. The choice is saved in the user's `settings.toml` and applies to every note. Right-clicking a heading opens the Outline context menu below.
- **Backlinks** (`Ctrl+Alt+K` or View → Backlinks) lists every note that links to the open note, with a snippet around the link. Clicking a row opens that note.
- **Tags** (`Ctrl+Alt+L` or View → Tags) lists the tags on the open note with vault-wide note counts. Clicking a tag opens the centre **Tags** panel filtered to that tag (titled `TAGS · #tag`); the regular View → Tags command selects the sidebar tab again.
- **Properties** (`Ctrl+Alt+Y`) shows the open note's YAML frontmatter. Double-click a property value to edit just that value; Enter applies a targeted replacement in the source text, so no other frontmatter is rewritten, and Escape abandons the edit. The **Add property** row adds a property. Queries that read the property refresh.
- **History** lists the open note's versions and automatic saves; clicking one opens it in the History tab (see [views.md](views.md)). `Ctrl+Alt+H` opens the History tab directly.

## Graph (`Ctrl+Alt+G`, Graph menu)

The Graph menu opens the graph tab, or closes it while the graph is showing, and holds the local, whole-vault, filter and map/list rows. The graph is described in [views.md](views.md).

## Tasks (`Ctrl+Alt+J` or View → Tasks view)

A main tab listing tasks across the vault as checkbox rows with the description, any `#tags`, and a detail with the note, line number and due, scheduled or done date when set. Clicking a checkbox toggles the task in its source note through a verified one-line edit and saves it; clicking the row opens the note at that line. The header has a filter box and **Open**, **Done** and **All** buttons; rows are grouped **Overdue**, **Today**, **Later**, **No date** and **Done**. Open is the default view. Tasks groups by urgency; Calendar and Todo below show the same task lines by day and by note. No date or time prevents a task from being listed or toggled.

### Task lines

Task metadata is plain text on the same line as the checkbox. A task line has optional indentation and blockquote `>` prefixes, then a `-`, `*` or `+` marker (or a number of up to nine digits with `.` or `)`), at least one space or tab after the marker, a `[c]` checkbox with a single status character, and then the end of the line or whitespace followed by the description and metadata. A space is open, `x` or `X` is done, and `-` is cancelled and appears in the Done scope; other status characters are custom. The two metadata syntaxes can be mixed: due `📅 2026-10-12`, start `🛫 2026-10-12`, scheduled `⏳ 2026-10-12`, created ➕, done ✅ and cancelled ❌ dates, or inline fields such as `[due:: 2026-10-12]`, `[start:: ...]`, `[scheduled:: ...]`, `[created:: ...]`, `[done:: ...]` and `[cancelled:: ...]`. Other metadata uses the same emoji or inline forms (`🔁` recurrence, priority, `🆔` id, `⛔` depends-on); `[repeat:: ...]` is an alias of `[recurrence:: ...]`.

Due, start and scheduled accept an optional 24-hour time after the date, separated by whitespace, in both syntaxes: `📅 2026-10-12 14:30` or `[due:: 2026-10-12 14:30]`. A time has two digits for hour and minute, from `00:00` to `23:59`. Created, done and cancelled dates stay date-only; a time after them stays in the description. A malformed time-like suffix such as `25:00` does not discard the valid date: the date stays and no time is recorded. `#tags` stay in the description and are read as tags; metadata tokens are not part of the description.

## Calendar (`Ctrl+Alt+Shift+J` or View → Calendar view)

A main tab showing one month at a time as an agenda. It opens on the current month; **Previous month**, **Today** and **Next month** in the header move the month, and the heading reads the month and year such as `December 2026`. The filter box narrows the agenda to appointments and tasks whose title or description, note path or whole source line contains the text, ignoring case. **Appointments** and **Tasks** toggle those entry types on and off (both start on), and **Open**, **Done** and **All** choose which task statuses appear (Open is the default; Done includes done and cancelled tasks). The scope buttons affect tasks only; appointments follow the Appointments toggle.

Only days with entries are listed. An appointment row shows its title, its time (`09:30`, `09:30–10:45` or `All day`) and `note · line N`; clicking it opens the source note at that line. A task appears on its scheduled date when it has one, otherwise on its due date, and shows that field's time when it has one; a task with only a start date or no date does not appear. A task row has a checkbox that toggles the task in its source note through a verified one-line edit and saves it; clicking the row opens the note at its line. Past and future dates and times do not hide rows or block a toggle. Within a day, all-day entries come first, then timed entries by start time.

Appointments are display-only in the Calendar: creating, editing, moving or deleting an appointment in the Calendar is not offered; change the appointment line in its note. The source syntax is described under [Appointment lines](#appointment-lines).

## Todo (`Ctrl+Alt+Shift+K` or View → Todo view)

A main tab that groups every task in the vault by source note, one list per note in path order and tasks in line order. Each list heading shows the note's title, its task count and the note path; each row shows the task description with `note · line N`. The header has a filter box and **Open**, **Done** and **All** buttons (Open is the default; Done includes done and cancelled tasks). The filter matches the task description, note path or note title, ignoring case. A row's checkbox toggles the task in its source note through a verified one-line edit and saves it; clicking the row opens the note at that line. Like the other task views, Todo has no date or time gate: past and future scheduled tasks are listed when their scope matches, and checkboxes toggle before or after the scheduled date and time.

## Appointment lines

Write an appointment on its own Markdown line in a note body, outside frontmatter and fenced code, for example `- @appointment 2026-10-12 09:30-10:45 Review #work`. The line may have leading indentation, blockquote `>` prefixes and an optional list marker (`-`, `*`, `+`, or a number of up to nine digits followed by `.` or `)` with whitespace after it); then comes `@appointment` and whitespace. The date is a valid `YYYY-MM-DD`. After the date and whitespace, the start time is optional: `HH:MM` for one time or `HH:MM-HH:MM` for a range (an en dash `–` also works, the end must not be before the start, and there are no spaces around the dash); without a time the appointment is all day. A non-empty title follows after whitespace. Times use the 24-hour clock with two digits for hour and minute. If the first word after the date starts with a digit and contains a colon, it must be a valid time or range; a malformed time rejects the line instead of making it part of the title. Lines that do not parse are ignored by the Calendar.

`#tags` in the title are read as appointment tags and stay in the visible title. A tag starts at `#` at a word boundary and continues with letters, digits, `_`, `-` or `/` (nested tags such as `#work/sync` work); a trailing `/` is dropped and repeated tags are listed once. The Calendar's filter box matches the title and line text, so typing `#tag` narrows the agenda to entries containing it; the Calendar has no separate tag-filter control.

## Tags (`View → Tags` selects the sidebar tab; a sidebar tag click opens this tab)

When opened from a tag in the sidebar, this main tab lists the notes carrying that tag, titled `TAGS · #tag`. Clicking a row opens the note. A plain Tags tab without a filter lists every vault tag with counts.

## Frontmatter Index (`Ctrl+Alt+Shift+B` or View → Frontmatter Index)

A read-only, index-backed table over the vault's `.md` notes: one row per note and columns for the typed frontmatter properties the notes carry; template notes are left out. It is built from the index's stored properties, without parsing notes or Obsidian `.base` files, and nothing is written to build the view. Click a column header to sort by it; a second click reverses the order. Clicking a row opens that note directly. The filter box narrows the rows.

## Templates (`Ctrl+Alt+E` or Note → Insert template)

A main tab listing the vault's templates: `.regolith/templates/`, or `Templates/` when that folder is empty. The first template is selected when the list opens. Select a row, then **Insert at the caret** inserts the template at the caret of the note that was open before the picker, or **New note from template** creates a note from the template. Both buttons stay disabled until a row is selected; **Insert at the caret** also needs a note open. The template folder is set in Settings → Vault, under Folders.

## Daily, weekly and monthly notes (`Ctrl+Alt+D` / `Ctrl+Alt+Shift+D` / `Ctrl+Alt+Shift+M`)

A dated note opens with today's date (`2026-11-24.md`), the current ISO week (`Weekly/2026-W48.md`) or the current month (`Monthly/2026-11.md`). The daily folder, note name and template are set in Settings → Vault, under Folders. New notes are unsaved until the first edit and are pre-filled from the daily template when one is set.

## Outline context menu

Right-click any heading in the Outline for fourteen actions: **Jump to this heading**, **Fold or unfold this heading**, **Copy heading text**, **Copy link to this heading**, **Insert a link at the caret**, **Open note in a new tab**, **Open note in a split to the right**, **Open note in a split below**, **Copy note path**, **Reveal in the file tree**, **Rename this note**, **Print this note**, **Version history of this note** and **Move this note to the trash**. `Escape` or a click elsewhere dismisses the menu; near a window edge it flips to stay on screen.
