# Navigation panels

All panels are real tabs. Open them from the View menu (graph, backlinks, tags, tasks, bases), the
Note menu (history, trash, templates, properties, dated notes) or with the keys below.

## Backlinks (`Ctrl+Alt+K`)
Lists every note that links to the currently open note. Clicking a row jumps to the link in that
note.

## Tags (`Ctrl+Alt+L`)
Lists all tags in the vault with counts. Click a tag to open the notes that carry it. The Properties
panel edits a note's tags and the list refreshes.

## Tasks (`Ctrl+Alt+J`)
Lists tasks across the vault. Filter by status, group by note or date, and click a checkbox to
toggle it. Toggling writes a verified edit to the source note and saves it.

## Bases (`Ctrl+Alt+Shift+B`)
A table over the vault with one row per note and its typed frontmatter properties as columns. Click
a row and use **Open the note** to jump to it. Nothing is parsed or written to build the view — it
reads the index.

## Daily, weekly and monthly notes (`Ctrl+Alt+D` / `Ctrl+Alt+Shift+D` / `Ctrl+Alt+Shift+M`)
A dated note opens with today's date (`2026-11-24.md`), the current ISO week
(`Weekly/2026-W48.md`) or the current month (`Monthly/2026-11.md`). They are unsaved new notes
pre-filled from the daily template until the first edit.

## Templates (`Ctrl+Alt+E`)
The template picker lists the templates in `.regolith/templates/`. Select one to insert it at the
caret of the open note, or create a new note from it.

## Properties (`Ctrl+Alt+Y`)
Shows the open note's YAML frontmatter with typed values. Select a property to edit just that value;
the edit is applied as a targeted replacement in the source text, so no other frontmatter is
rewritten. Queries that read the property refresh.

## Outline context menu
Right-click any entry in the Outline for a dozen-plus actions: open or jump, open in a split,
rename, copy link, copy path, reveal in the file tree, insert link, move heading, duplicate, delete,
open history and trash the note. `Escape` dismisses the menu.
