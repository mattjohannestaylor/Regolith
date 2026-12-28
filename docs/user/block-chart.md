# Chart block

A chart block draws a bar, line, area, pie or scatter chart from a few lines of YAML. The chart is made from the text each time; nothing is written into your note except what you type. Colours follow the theme, and print uses a light page. Other editors show the text as code.

Insert one from the slash menu (`Ctrl+Alt+I`, or **Insert → Insert block**, then **Chart**), or type it:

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

## Keys

| Key | What it does |
|---|---|
| `type` | Required: `bar`, `line`, `area`, `pie` or `scatter`. |
| `series` | Required: a list of series, each with an optional `name` and either `values` or, for scatter, `points`. |
| `labels` | The category names along the bottom. For non-scatter charts, every series needs one value per label when labels are given. |
| `title` | A heading drawn above the chart. |
| `alt` | The sentence a screen reader reads, used instead of the title or generated summary. |
| `x`, `y` | An axis: `label`, `min`, `max`, `ticks` (2 to 20), `format` (`number`, `percent` or `date`). `min` must be below `max`. |
| `legend` | `auto` (the default), `top`, `bottom` or `none`. |
| `height` | A whole number from 120 to 800. The default is 240. The width is the width of the note. |
| `stacked` | `true` stacks bars or areas. It is an error on any other type. |

## One example for each type

````
```rg-chart
type: line
title: Weight
labels: [Mon, Tue, Wed]
y: { min: 60, max: 80 }
series:
  - name: kg
    values: [71, 70.5, 70]
```
````

````
```rg-chart
type: pie
labels: [Work, Home, Study]
series:
  - name: Hours
    values: [50, 30, 20]
```
````

````
```rg-chart
type: scatter
x: { label: Hours }
y: { label: Score }
series:
  - name: Class A
    points: [[1, 52], [2, 61], [3, 70]]
```
````

## Limits and mistakes

- The block may be at most 16 KB and hold at most 5,000 values in all.
- A pie chart takes exactly one series, with no negative values and a sum above zero.
- `points` is only for scatter charts; a scatter series needs `points`.
- When something is wrong, the block shows what is wrong, the line and column, and your text, so you can fix it. The rest of the note is not affected.

## How it is drawn

The chart is an SVG picture, as wide as the note and as tall as its `height`. The card shows it in proportion and never taller than its 480-unit limit. While it draws you see "Drawing…"; a chart that is being redrawn keeps the old picture, marked "Refreshing…". Print draws a chart as vectors.

## Screen readers

A chart is announced by its `alt` text, or by its `title`, or by a generated summary such as "Chart: bar, 1 series, 3 points".
