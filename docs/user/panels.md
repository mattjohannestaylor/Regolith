# Navigation panels

The navigation surfaces live in three places, not one tab list. **Backlinks**, **Tags**, **Properties**, **Outline** and **History** are tabs on the right sidebar. **Graph** is its own top-level menu and tab. **Tasks**, **Frontmatter Index**, **Templates** and the filtered **Tags** panel open as main tabs, while the dated-note commands open notes.

## Sidebar tabs (right side of the window)

The sidebar follows the active note: on a tab that shows no note it says so. It remembers the tab it was showing per window.

- **Outline** lists the open note's headings; clicking one jumps to it, and the chevron folds its headings in the list. Right-clicking a heading opens the Outline context menu below.
- **Backlinks** (`Ctrl+Alt+K` or View → Backlinks) lists every note that links to the open note, with a snippet around the link. Clicking a row opens that note.
- **Tags** (`Ctrl+Alt+L` or View → Tags) lists the tags on the open note with vault-wide note counts. Clicking a tag opens the centre **Tags** panel filtered to that tag (titled `TAGS · #tag`); the regular View → Tags command selects the sidebar tab again.
- **Properties** (`Ctrl+Alt+Y`) shows the open note's YAML frontmatter. Double-click a property value to edit just that value; Enter applies a targeted replacement in the source text, so no other frontmatter is rewritten, and Escape abandons the edit. The **Add property** row adds a property. Queries that read the property refresh.
- **History** lists the open note's versions and automatic saves; clicking one opens it in the History tab (see [views.md](views.md)). `Ctrl+Alt+H` opens the History tab directly.

## Graph (`Ctrl+Alt+G`, Graph menu)

The Graph menu opens the graph tab, or closes it while the graph is showing, and holds the local, whole-vault, filter and map/list rows. The graph is described in [views.md](views.md).

## Tasks (`Ctrl+Alt+J` or View → Tasks view)

A main tab listing tasks across the vault as checkbox rows with `note · line N`. Clicking a checkbox toggles the task in its source note through a verified one-line edit and saves it; clicking the row opens the note at that line. The header has a filter box and **Open**, **Done** and **All** buttons; rows are grouped **Overdue**, **Today**, **Later**, **No date** and **Done**. Open is the default view.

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
