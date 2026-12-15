# Query block

A query block shows a live list, table, count, chart or task list made from your notes. It reads only what the index
knows about them (names, folders, tags, links, headings, tasks and frontmatter properties), never the text of your
notes, and it never writes to a note except when you tick a task.

Insert one from the slash menu (`/query`), or type it:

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

## Keys

`from` is required. The others are `where`, `sort`, `group`, `limit`, `columns`, `view`, `chart`, `title`, `alt` and
`empty`. A key that is not on this list is an error, and the message names the closest one.

| Key | What it does |
|---|---|
| `from` | `notes`, `tasks`, `links`, `tags`, `headings`, or `view:Name` for a saved task view. |
| `where` | A field and a value (`status: open`), or a field and one operator (`due: { before: today }`). Join conditions with `and:`, `or:` and `not:`. |
| `sort` | Field names; a `-` sorts downwards. A missing value goes last. |
| `group` | A field, or a date field with a bucket: `due:week`, `modified:month`. |
| `limit` | How many rows to show: up to 5,000; 200 if you say nothing; the setting `blocks.query.limit_default` changes that default. |
| `columns` | The columns of a table. With `group` it can show `count`, `sum(field)`, `min(field)`, `max(field)` and `avg(field)`. |
| `view` | `list` (the default), `table`, `count`, `chart` or `tasks`. |
| `chart` | For `view: chart`: `{ type: bar }`. A chart view needs `group`. |
| `title`, `alt` | A heading, and the sentence a screen reader reads instead of the generated one. |
| `empty` | The text to show when nothing matches. |

## Fields

- **notes**: `path`, `name`, `folder`, `title`, `ext`, `modified`, `size`, `tags`, `aliases`, `links_out`, `links_in`,
  `orphan`, `headings`, `open_tasks`, `unresolved_links`, `words`, and any frontmatter property as `props.<key>`.
- **tasks**: `text`, `status`, `done`, `open`, `due`, `start`, `scheduled`, `created`, `done_date`, `priority`, `tags`,
  `recurrence`, `path`, `name`, `folder`, `line`, `heading`.
- **links**: `source`, `target`, `resolved`, `kind`, `embed`, `fragment`, `broken`.
- **tags**: `tag`, `count`, `notes`.
- **headings**: `text`, `level`, `path`.

Operators: `is`, `not`, `in`, `not_in`, `contains`, `starts_with`, `ends_with`, `matches` (a regular expression),
`lt`, `lte`, `gt`, `gte`, `between`, `before`, `after`, `exists`, `empty`. Text comparisons ignore case and Unicode normalization (NFC/NFD); accents are kept, so `cafe` does not match `café`. A nested tag
counts under its parent. Priority is a number, 5 for the highest and 1 for the lowest, and the names are accepted.

Dates are `2026-10-29`, `today`, `tomorrow`, `yesterday`, `now`, `start_of_week`, `end_of_month` and so on, with an
offset such as `today+7d`, `today-2w` or `start_of_month+1m`. Weeks start on the day your region uses.

## One example for each view

````
```rg-query
from: notes
where:
  tags: { contains: demo }
sort: -modified
view: list
```
````

````
```rg-query
from: notes
where: { orphan: true }
view: count
```
````

````
```rg-query
from: tasks
where:
  status: open
group: due:week
view: table
columns: [count]
```
````

````
```rg-query
from: notes
group: modified:month
view: chart
chart: { type: bar }
```
````

## What a result looks like

Every result starts with its description ("Query results from tasks. List of 4 items"). A table follows with a header line
and its rows; its columns line up, each as wide as its longest cell, up to 320 units. A count is one line, the
description with the number ("Count: 9"). A task list has a checkbox in front of each task.

## Using the result

- Click a row to open its note.
- Tick a task in a task view to complete it. This changes exactly that line of that note, and only if the line still
  reads as it did when the block was drawn; if it changed, nothing is written and you are told to refresh.
- A result is a list or a table, not a picture, so a screen reader reads its rows. Its description says the counts, for
  example "Table with 4 rows and 3 columns".

## When the result is long

The block is as tall as its result, up to 480 units, which leaves room for about nine rows after its description and
header. When more rows matched than fit, the block shows the rows that fit and a last line such as "… and 31 more". Its description says "Showing 18 of 49 rows". To see fewer, narrower rows,
add a `where`, a smaller `limit` or a `group`.

## Keeping up with your notes

A query block follows the index. About a quarter of a second after the last change to your notes, and when the date
changes at midnight, every query block on the open note is drawn again. Until the new rows are ready, the block keeps
the old ones, marked "Refreshing…". A note without a query block does no such work.

Saved task views in `.regolith/views/` work in the window: `from: view:Name` runs the saved view's filter, and the block's own `where`, `sort` and
`group` keys refine it. If the name is not saved, the block names the missing view and lists the saved views when there are any.

## When something is wrong

The block shows the message, the line and column, and your text. Nothing else in the note is affected.
