# Interface: `blocks` (section 6.18)

This describes the crate as it was written on 2026-11-02 (version 0.2.0). Written, not compiled: names may
change when the owner's first build reports errors. Where this file and the specification differ, the
specification wins; the differences are decisions D72 to D75 in `docs/changelogs/0.2.4_changelog.md`.

The crate depends on `md-syntax`, `index`, `tasks` and `render-diagrams`. It runs no code of the note, opens no
network connection, reads no file and writes none (P12, INV-BLK-1); a test scans its sources for the std modules
that would allow it.

## What lives where

| Piece | Crate and module |
|---|---|
| YAML subset: `parse_yaml`, `Yaml`, `YamlValue`, `YamlEntry`, `YamlError`, `YAML_MAX_BYTES`, `YAML_MAX_DEPTH` | `md-syntax::yaml` |
| Registry and discovery: `BLOCK_KINDS`, `block_kind`, `block_info`, `is_unknown_rg_kind`, `fence_info`, `find_blocks`, `block_source`, `line_start`, `FoundBlock` | `md-syntax::registry` |
| Charts: `parse_chart`, `chart_from_yaml`, `ChartSpec`, `ChartTheme`, `render_chart`, `ChartSvg`, `summary`, `nice_step` | `blocks::chart` |
| Sanitizers: `sanitize_html`, `sanitize_svg`, `sanitize_svg_image`, `SanitizeReport`, `verify_html_output`, `verify_svg_output`, `filter_style` | `blocks::sanitize` |
| Queries: `parse_query`, `Query`, `evaluate`, `QueryResult`, `QueryData`, `IndexData`, `MemoryData`, `Clock`, `Budget` | `blocks::query` |
| One call per block, cache key and cache, print placement, starters, refresh plan | `blocks::block` (re-exported at the root) |
| Index accessors: `Index::version`, `Index::notes`, `NoteInfo`, `TextPattern`, `fold_text` | `index` |
| `WidgetKind::Block(kind)` | `editor-core` |
| `block_insert_commands`, `block_insert_text` | `app-ui` |

## The one call

```rust
pub fn render_block(kind: &str, source: &str, ctx: &RenderContext<'_>) -> BlockOutput;

pub struct RenderContext<'a> {
    pub theme: &'a ChartTheme,       // colors and font; its id is part of the cache key
    pub width: u32,
    pub data: Option<&'a dyn QueryData>,
    pub clock: Clock,                // one reading per render (REQ-QRY-4)
    pub budget: Budget,              // scan and time limits of a query
    pub cancel: &'a AtomicBool,
}

pub enum BlockOutput {
    Chart(ChartSvg),                                   // rg-chart
    Svg { svg: String, report: SanitizeReport, alt: String },   // rg-svg
    Html(SanitizedHtml),                               // rg-html: a tree and its canonical text
    Query(Box<QueryOutput>),                           // rg-query: typed rows, and the drawn chart of view: chart
    Error(BlockFailure),                               // kind, BlockError { line, col, message }, the source
}
```

`BlockOutput::alt()` is the text alternative; `BlockOutput::removed()` is the count to show with the block.
`mermaid` is not drawn here; it is an `Error` from this call and goes to the diagram service.
The closed block registry (`BLOCK_KINDS`) has six kinds: `mermaid`, `rg-svg`, `rg-html`, `rg-chart`,
`rg-query` and `base`. A `base` fence is recognised by `md-syntax` as a block kind, and `app-ui`
evaluates it with `regolith-markdown-base` into a query card (`blockviews::base_block_output`);
`blocks` itself only renders the converted query output and does not render the Base YAML directly.
Query data maps frontmatter `PropertyValue::TypedList` items to display text so typed lists
from notes appear as list cells.

## Caching (REQ-BLK-3)

`BlockKey::new(kind, source, theme_id, width)` plus `.with_query(index_version, today)` for queries.
`BlockCache::lookup` answers `Fresh`, `Stale` (same kind and source, another theme, width, version or day: keep
showing it with a "refreshing" mark) or `Miss`. Widths are bucketed to multiples of 32 (`width_bucket`).
`RefreshPlan` says when queries are evaluated again: 250 ms after the last change of the index, and when the date
changes (REQ-QRY-9). `DEFAULT_BLOCK_TIMEOUT` is 2 s; the render service that applies it is not written.

## The query language, as implemented

Keys: `from where sort group limit columns view chart title alt empty`. Sources: `notes tasks links tags headings
view:<name>`. Fields are in `query::schema` (`NOTE_FIELDS` and the others) and in 6.18.7. Operators: `is not in
not_in contains starts_with ends_with matches lt lte gt gte between before after exists empty`. Combinators:
`and`, `or`, `not`. `evaluate` returns `Result<QueryResult, BlockError>`; the only error is a `view:<name>` that is
not saved. Details the specification left open are in D73.

`QueryResult` carries typed rows in groups (`ResultGroup`, `ResultRow`, `Cell`, `RowTarget`), the column headings,
`total`, `shown`, `truncated`, `partial`, `canceled`, a one-line `notice`, `alt` and `announcement`. A task row's
`RowTarget::Task` holds the `IndexedTask`; the checkbox calls `tasks::verified_toggle` on the file as just read
(REQ-TASK-6). Nothing in `blocks` writes.

## Not written

The render service (off-thread, timeout, placeholder), the fenced-block provider hook of zorite-editor (WP 8,
REQ-BLK-17), the HTML layout backend (WP 10, D67), the print pipeline (WP 12, D69), the settings
`blocks.timeout_ms` and `blocks.query.limit_default`, and the window parts of the pending stubs in
`crates/blocks/tests/acceptance_pending.rs`.

## Added in 0.2.1 (written, not compiled)

- `blocks::service`: `RenderService` (submit, poll with a timeout, cancel, panic isolation) and `BlockRenderer`
  (`want`, `pump`, `display` returning `Display::{Ready, Refreshing, Placeholder}`, `cancel_all`). D76.
- `BlockOutput::badge()` (the removal count, REQ-BLK-8) and `BlockOutput::role()` (the accessibility role, REQ-BLK-13, REQ-QRY-14).
- `blocks::layout_html` and `blocks::document_of`: the sanitized tree laid out by `render-diagrams::html::OwnLayout` (D78).
- `render-diagrams::html`: `HtmlRenderer`, `OwnLayout`, `HtmlDocument`, `DrawOp`, `HtmlLayout::svg()`.
- `pdf-core::writer`: `PdfWriter`, `MinimalPdfWriter`, `PdfOp`, `PdfPage` (D79).
- `app-ui::printing`: `print_document`, `PrintInput`, `PrintOptions`, `input_of_block`, `svg_drawing`, `PrintSink`,
  `FileSink`, `PortalSink` (D80). `app-ui::blockviews`: `BlockViews` and `CardState` (headless; the window draws the cards).
