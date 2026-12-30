# Blocks: charts, drawings, formatted text and queries

## Blocks in the window

The cards described here are drawn live in the editor. A **query** card's rows are clickable: a row opens its note at the right heading or line, and a task row's checkbox toggles the task with a verified edit that is saved to the source note. Results are exposed to screen readers as a list or a table with their row and column counts announced. A block that cannot be drawn shows an alert card with the reason; it never takes over the note. A click either performs its action or shows the reason in the status line.

A block is a fenced code block whose first word is one of these. In the editor it is drawn in place of its text while the cursor is elsewhere; put the cursor inside it to edit the text. Nothing is ever written into your note except what you type: the drawing is made from the text each time. Other editors show the text as code.

| Fence | What it draws |
|---|---|
| ```` ```rg-chart ```` | a bar, line, area, pie or scatter chart from a few lines of YAML |
| ```` ```rg-query ```` | a live list, table, count, chart or task list from your notes |
| ```` ```rg-svg ```` | a vector drawing; scripts, links out and animation are removed |
| ```` ```rg-html ```` | simple formatted text; only a safe subset is kept |
| ```` ```mermaid ```` | a diagram, drawn as a vector card with a text alternative |
| ```` ```base ```` | a Bases view evaluated from YAML, with clickable rows |
| `[TOC]` on its own line | the headings of the note, each a link to its heading |

Use the slash menu (`Ctrl+Alt+I`, or **Insert → Insert block**) to insert a working starter for Chart, Query, SVG drawing or HTML block.

## Mermaid diagrams

A `mermaid` fence draws its source as a vector card; the source stays plain text in the note. Double-click the card to open the native Mermaid editor bound to that fence; saving or leaving the editor writes the edited source back into the fence (see [Views beyond notes](views.md#native-diagram-tabs)). The Mermaid, Excalidraw and draw.io menus in the top row and `Ctrl+Alt+Shift+V` also open standalone native diagram editors. The same double-click-to-edit flow applies to `excalidraw` and `drawio` fences.

## Bases blocks

A `base` fence draws the first view of its Bases YAML in place as a live card. A Table view is drawn as a table and Cards, List and Kanban views as a list of their rows; grouped results show their group headings, and clicking a row opens its target note. The YAML stays plain text in the note and is never rewritten by the drawing, and the containing note is the `this` file inside the Base, so filters such as `file.hasLink(this)` see that note. A malformed Base shows an error card with the line and column; an empty view says no rows. Like other blocks, it draws off the main thread, keeps the last drawing marked as refreshing while a new one is made, and refreshes when the vault snapshot changes. `.base` files and `![[Board.base]]` embeds are described in [Bases](bases.md).

Blocks are drawn in the colours of the one dark theme: a chart's ink, an HTML block's page, an SVG's default fill and `currentColor` come from the theme. Chart series use the theme's red-led palette, never green.

One page for each kind has all its keys, limits and examples: [chart](block-chart.md), [query](block-query.md), [SVG](block-svg.md), [HTML](block-html.md) and [table of contents](block-toc.md). What follows is the short version.

## Chart

`rg-chart` draws a bar, line, area, pie or scatter chart from YAML. Keys: `type` (bar, line, area, pie, scatter), `title`, `alt` (the text a screen reader reads), `x` and `y` (`label`, `min`, `max`, `ticks`, `format`: number, percent or date), `labels`, `series` (`name` and `values`, or `points` for scatter), `legend` (auto, top, bottom, none), `height` (120 to 800), `stacked`. At most 16 KB and 5,000 values; colours come from the theme. See [Chart](block-chart.md) for examples and limits.

## Query

`rg-query` shows a live list, table, count, chart or task list from the index: names, folders, tags, links, headings, tasks and frontmatter properties, never the text of your notes. Sources are `notes`, `tasks`, `links`, `tags`, `headings` and saved task views (`view:Name`); `where`, `sort`, `group`, `limit`, `columns`, `view`, `chart`, `title`, `alt` and `empty` shape the result. Rows are clickable; a task view's checkbox completes the task with a verified line edit. A note without a query block does no query work; saved views live in `.regolith/views/`. See [Query](block-query.md) for fields, operators, dates, examples and limits.

## Formulas

A formula between single dollar signs (`$E = mc^2$`) is drawn in its line, and one between double dollar signs (`$$…$$`) as a block of its own, in the colour and size of the text around it. The note keeps the LaTeX as you typed it. A formula that cannot be read stays visible as its LaTeX, so nothing disappears.

Click a formula to change it, or press `Ctrl+Alt+F` (also in **Insert → Blocks**, the formatting bar and the command palette) to make a new one. The formula editor shows the formula to type in, buttons for symbols, and the LaTeX below; a change in one shows in the other.

- `/` puts what is before it over a line: `a/b` becomes a fraction.
- `\` starts a name, such as `\alpha` or `\sqrt`, and offers the names that fit.
- **In a line** and **On its own line** choose between `$…$` and `$$…$$`.
- `Enter` writes the formula into the note as one step for undo (`Ctrl+Enter` when it is edited as LaTeX). `Escape` or **Cancel** leaves the note as it was.

Some LaTeX, for example `aligned`, cannot be shown in the visual part without changing it. It is edited as LaTeX, with the drawn formula above it. To change the LaTeX in the note itself, move the caret into the formula with the arrow keys.

## Colours in code

A fenced code block with a language after the backticks (for example `rust`) shows comments, strings, numbers and keywords in the colours of the theme. Without a language, or with one Regolith does not know, the code is shown in one colour.

## Printing

Print (`Ctrl+Alt+P`) asks for a folder and writes a PDF of the note there. Pages are A4 with 56 pt margins. Charts and SVG are printed as vectors; formatted text (`rg-html`) is printed as styled text. Formulas are printed as they are drawn in the note. A query block prints its text description, not its table. A drawing (chart, SVG or Mermaid) wider than the page is scaled to the text width, and drawings and table rows are never split across pages. Anything that cannot be drawn in print is left out, for example an SVG gradient or a transform on a group; the app log records the count.

## Waiting for a block

A block takes a moment to draw. While it draws you see "Drawing…". If it takes longer than the time set by `blocks.timeout_ms` (2000 ms by default), it stops and shows a message with the setting's name; raise the setting to allow more time. A block that changes while its new drawing is on its way keeps the old drawing, marked "Refreshing…", until the new one is ready.

## Removed parts

A formatted-text block keeps only the parts of the safe subset. When something was removed (a script, an event handler, a link with an unsafe address, a style property that could run code), the block shows a badge that counts what was removed. Nothing is ever repaired into something else: the part is simply not drawn.

## For screen-reader users

Every block has a text description. A chart is announced by its `alt:` text, its title, or a generated summary such as "Chart: bar, 3 series, 12 points". List and table query results are rows with counts announced, not pictures, and a chart view is announced by its summary. Failed blocks are announced as alerts with the message and the line.
