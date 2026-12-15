# Navigation panels

The navigation surfaces live in three places, not one tab list. **Backlinks**, **Tags**, **Properties**,
**Outline** and **History** are tabs on the right sidebar. **Graph** is its own top-level menu and tab.
**Tasks**, **Bases** and **Templates** open as main tabs, while the dated-note commands open notes.

## Sidebar tabs (right side of the window)
The sidebar follows the active note: on a tab that shows no note it says so. It remembers the tab it was showing per window.

- **Outline** lists the open note's headings; clicking one jumps to it, and the chevron folds a section. Right-clicking a heading opens the Outline context menu below.
- **Backlinks** (`Ctrl+Alt+K` or View → Backlinks) lists every note that links to the open note, with a snippet around the link. Clicking a row opens that note at the link.
- **Tags** (`Ctrl+Alt+L` or View → Tags) lists the tags on the open note with vault-wide note counts. Clicking a tag opens the centre **Tags** panel filtered to that tag (titled `TAGS · #tag`); the regular View → Tags command selects the sidebar tab again.
- **Properties** (`Ctrl+Alt+Y`) shows the open note's YAML frontmatter. Double-click a property value to edit just that value; Enter or Submit applies a targeted replacement in the source text, so no other frontmatter is rewritten, and Escape or Cancel abandons the edit. Queries that read the property refresh.
- **History** (`Ctrl+Alt+H`) lists past versions of the open note grouped by day; see `views.md`.

## Graph (`Ctrl+Alt+G`, Graph menu)
The Graph menu opens the graph tab, or closes it while the graph is showing, and holds the local, whole-vault, filter and map/list rows. The graph is described in `views.md`.

## Tasks (`Ctrl+Alt+J` or View → Tasks view)
A main tab listing tasks across the vault as checkbox rows with `note · line N`. Clicking a checkbox toggles the task in its source note through a verified one-line edit and saves it; clicking the row opens the note at that line. There are no status, group or filter controls in this panel yet.

## Tags (`View → Tags` selects the sidebar tab; a sidebar tag click opens this tab)
When opened from a tag in the sidebar, this main tab lists the notes carrying that tag, titled `TAGS · #tag`. Clicking a row opens the note. A plain Tags tab without a filter lists every vault tag with counts.

## Bases (`Ctrl+Alt+Shift+B` or View → Bases)
A table over the vault with one row per note and its typed frontmatter properties as columns. Click a column header to sort by it; a second click reverses the order. Clicking a row opens that note directly. Nothing is parsed or written to build the view — it reads the index.

## Templates (`Ctrl+Alt+E` or Note → Insert template)
A main tab listing the templates in `.regolith/templates/`. Select a row, then **Insert** to insert the template at the caret of the note that was open before the picker, or **New note** to create a note from the template. Both buttons stay disabled until a row is selected.

## Daily, weekly and monthly notes (`Ctrl+Alt+D` / `Ctrl+Alt+Shift+D` / `Ctrl+Alt+Shift+M`)
A dated note opens with today's date (`2026-11-24.md`), the current ISO week
(`Weekly/2026-W48.md`) or the current month (`Monthly/2026-11.md`). They are unsaved new notes
pre-filled from the daily template until the first edit.

## Outline context menu
Right-click any heading in the Outline for fourteen actions: **Jump here**, **Open in this tab**, **Open in split right**, **Open in split down**, **Copy link**, **Copy path**, **Reveal in file tree**, **Insert link**, **Fold/unfold**, **Rename**, **Print**, **Copy heading**, **History**, and **Move note to trash**. `Escape` or a click elsewhere dismisses the menu; near a window edge it flips to stay on screen.
