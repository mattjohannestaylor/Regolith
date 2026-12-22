# Blocks: charts, drawings, formatted text and queries

## Blocks in the window

The cards described here are drawn live in the editor. A **query** card's rows are clickable: a
row opens its note at the right heading or line, and a task row's checkbox toggles the task with a
verified edit that is saved to the source note. Results are exposed to screen readers as a list or
a table with their row and column counts announced. A block that cannot be drawn shows an alert
card with the reason; it never takes over the note. The status line reports what a click did.

A block is a fenced code block whose first word is one of these. In the editor it is drawn in place of its text
while the cursor is elsewhere; put the cursor inside it to edit the text. Nothing is ever written into your note
except what you type: the drawing is made from the text each time. Other editors show the text as code.

| Fence | What it draws |
|---|---|
| ` ```rg-chart ` | a bar, line, area, pie or scatter chart from a few lines of YAML |
| ` ```rg-query ` | a live list, table, count, chart or task list from your notes |
| ` ```rg-svg ` | a vector drawing; scripts, links out and animation are removed |
| ` ```rg-html ` | simple formatted text; only a safe subset is kept |
| ` ```mermaid ` | a diagram, drawn as a vector card with a text alternative |
| `[TOC]` on its own line | the headings of the note, each a link to its heading |

Use the slash menu (`/chart`, `/query`, `/svg`, `/html`) to insert a block that already works.

## Mermaid diagrams
A `mermaid` fence draws its source as a vector card; the source stays plain text in the note and is
never rewritten by the drawing. For visual editing open the native Mermaid editor from the View menu
or with `Ctrl+Alt+Shift+V` (see the "Views beyond notes" page).

Blocks are drawn in the colors of the one dark theme: a chart's ink, an HTML block's page and the
color an SVG gets for `currentColor` are the theme's. Charts use a crimson ramp, never green.

One page for each kind has all its keys, limits and examples: [chart](block-chart.md), [query](block-query.md),
[SVG](block-svg.md), [HTML](block-html.md) and [table of contents](block-toc.md). What follows is the short version.

## Chart

````
```rg-chart
type: bar
title: Notes per month
x: { label: Month }
y: { label: Notes, min: 0 }
labels: [Jan, Feb, Mar]
series:
  - name: 2026
    values: [12, 18, 15]
```
````

Keys: `type` (bar, line, area, pie, scatter), `title`, `alt` (the text a screen reader reads), `x` and `y` (`label`,
`min`, `max`, `ticks`, `format`: number, percent or date), `labels`, `series` (`name` and `values`, or `points` for
scatter), `legend` (auto, top, bottom, none), `height` (120 to 800), `stacked`. At most 5,000 values. Colors come
from your theme.

## Query

````
```rg-query
from: tasks
where:
  status: open
  due: { before: today+7d }
sort: [due, -priority]
limit: 50
view: tasks
```
````

- `from`: `notes`, `tasks`, `links`, `tags`, `headings`, or `view:Name` for a saved task view.
- `where`: a field and a value (`status: open`), or a field and one operator (`{ gte: 3 }`). Operators: is, not, in,
  not_in, contains, starts_with, ends_with, matches (a regular expression), lt, lte, gt, gte, between, before, after,
  exists, empty. Join conditions with `and:`, `or:` and `not:`. Text comparisons ignore case and Unicode normalization (NFC/NFD); accents are kept, so `cafe` does not match `café`.
- Dates: `2026-10-29`, `today`, `tomorrow`, `yesterday`, `now`, `start_of_week`, `end_of_month` and so on, with an
  offset such as `today+7d`, `today-2w`, `start_of_month+1m`. Weeks start on the day your region uses.
- `sort`: field names; a `-` sorts downwards. Missing values go last.
- `group`: a field, or a date field with a bucket: `due:week`, `modified:month`.
- `view`: `list` (the default), `table`, `count`, `chart`, `tasks`. A table can show `columns`; with `group` it shows
  `count`, `sum(field)`, `min(field)`, `max(field)` and `avg(field)`. A chart needs `group` and `chart: { type: bar }`.
- `limit`: up to 5,000; 200 if you say nothing. When fewer rows are shown than matched, the block says "Showing 200 of
  1,432".

A query reads only what the index knows (names, tags, links, headings, tasks, properties), never the text of your notes.
Click a row to open its note; tick a task to complete it, which changes exactly that line of that note.

When something is wrong the block shows the message with the line and column and your text, so you can fix it.

## Formulas

A formula between single dollar signs (`$E = mc^2$`) is drawn in its line, and one between double dollar signs (`$$…$$`) as a block of its own, in the colour and size of the text around it. The note keeps the LaTeX as you typed it. A formula that cannot be read stays visible as its LaTeX, so nothing disappears.

Click a formula to change it, or press `Ctrl+Alt+F` (also in **Insert → Blocks**, the formatting bar and the command palette) to make a new one. The formula editor shows the formula to type in, buttons for symbols, and the LaTeX below; a change in one shows in the other.

- `/` puts what is before it over a line: `a/b` becomes a fraction.
- `\` starts a name, such as `\alpha` or `\sqrt`, and offers the names that fit.
- **In a line** and **On its own line** choose between `$…$` and `$$…$$`.
- `Enter` writes the formula into the note as one step for undo. `Escape` or **Cancel** leaves the note as it was.

Some LaTeX, for example `aligned`, cannot be shown in the visual part without changing it. It is edited as LaTeX, with the drawn formula above it. To change the LaTeX in the note itself, move the caret into the formula with the arrow keys.

## Colours in code

A fenced code block with a language after the backticks (for example ` ```rust `) shows comments, strings, numbers and keywords in the colours of the theme. Without a language, or with one Regolith does not know, the code is shown in one colour.

## Printing

Print (`Mod+Alt+P`) lays the note out on A4 pages with 56 pt margins. Charts and SVG are printed as vector drawings;
formatted text (`rg-html`) is printed as text with its styles. Formulas are printed as they are drawn in the note. A query block prints its text description, not its
table. A block wider than the page is scaled to the text width; a block is never split between two pages. Anything
that cannot be drawn in print is left out and reported after printing (for example, an SVG effect such as a
gradient or a transform on a group).

## Waiting for a block

A block takes a moment to draw. While it draws you see "Drawing…". If it takes longer than the time set by
`blocks.timeout_ms` (2000 ms by default), it stops and shows a message with the setting's name; raise the setting to
allow more time. A block that changes while its new drawing is on its way keeps the old drawing, marked
"Refreshing…", until the new one is ready.

## Removed parts

A formatted-text block keeps only the parts of the safe subset. When something was removed (a script, an event
handler, a link with an unsafe address, a style property that could run code), the block shows a badge that counts
what was removed. Nothing is ever repaired into something else: the part is simply not drawn.

## For screen-reader users

Every block has a text description. A chart is announced by its `alt:` text, or by a generated summary such as
"Chart: bar, 3 series, 12 points". A query result is a list or a table with its rows, not a picture. Failed blocks
are announced as alerts with the message and the line.
