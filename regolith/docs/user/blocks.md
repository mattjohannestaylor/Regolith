# Blocks: charts, drawings, formatted text and queries

A block is a fenced code block whose first word is one of these. In the editor it is drawn in place of its text
while the cursor is elsewhere; put the cursor inside it to edit the text. Nothing is ever written into your note
except what you type: the drawing is made from the text each time. Other editors show the text as code.

| Fence | What it draws |
|---|---|
| ` ```rg-chart ` | a bar, line, area, pie or scatter chart from a few lines of YAML |
| ` ```rg-query ` | a live list, table, count, chart or task list from your notes |
| ` ```rg-svg ` | a vector drawing; scripts, links out and animation are removed |
| ` ```rg-html ` | simple formatted text; only a safe subset is kept |

Use the slash menu (`/chart`, `/query`, `/svg`, `/html`) to insert a block that already works.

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
  exists, empty. Join conditions with `and:`, `or:` and `not:`. Text ignores case and accents.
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
