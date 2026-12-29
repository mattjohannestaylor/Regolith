# render-diagrams contract

Requirements: REQ-DGM-1 to 4 (REQ-DGM-5, the fidelity corpus, is pending). Code:
`crates/render-diagrams/src/contract.rs`. Tests: `crates/render-diagrams/tests/acceptance.rs`.

## What it is

A **service around a backend**. The backend (`Renderer`: Mermaid and math to SVG) is replaceable (D11);
the service does what the requirements ask of any backend: render off the calling thread, cache by
content and theme, enforce a timeout, and report errors with line, column and the raw source. No
workspace dependencies. The cache holds SVG text only; a pre-rendered bitmap of a diagram is not
allowed (REQ-DGM-1, HC-9).

## Decisions `[A]`

- **Requests return at once**; results come from `poll`, which never blocks. A cache hit completes
  without calling the backend.
- **The cache key** is the source, the theme id and the backend name and version, so a theme change or
  a backend upgrade re-renders. On disk it is one `.svg` file per key.
- **`theme_changed`** re-requests each distinct source asked for so far, in first-request order.
- **A failure is never cached as a success**; a timeout is `ErrorKind::Timeout` and leaves the service usable.
- **Inline math has a baseline**; display math has none. Glyph color follows the theme (REQ-DGM-4).
- **The math backend** (`math_backend.rs`, feature `math`, D360) is RaTeX 0.1.16, a TeX parser and layout in plain Rust with KaTeX's metrics and fonts. It writes a formula as one SVG of filled paths, so no font is looked up where it is drawn. The source is capped at 20,000 bytes, a letter without a glyph is an error, and an error has the line and column of the source. `MATH_EM` is the size of one em in a `Rendered` formula and `MATH_PAD_EM` the room around it.
- **The palette** (REQ-DGM-3) has eleven starters in a fixed order: flowchart, sequence, class, state,
  entity-relationship, gantt, pie, user journey, git graph, mindmap, timeline.

The native Mermaid editor's parser model, capabilities, structured views, form conversion and
byte-preserving edits live in `crates/mermaid-editor` and are described in `mermaid-editor.md`; this
crate remains the render/cache/timeout service used for notes and printing.

## What the tests exercise

Non-blocking request; cache by content and theme; cache surviving a restart and holding SVG only;
theme change; timeout; error with position and source; math baseline and color; cache keys; palette. `tests/math_backend.rs` draws real formulas with the math backend.

## Not covered

Fidelity of any real renderer against the reference (REQ-DGM-5; the owner's diagrams are an input) and
syntax highlighting of diagram source.
