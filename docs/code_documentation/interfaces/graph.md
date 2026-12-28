# graph contract

Requirements: REQ-GRPH-1 to 4 and 7 (the headless parts of 6.16). Code: `crates/graph/src/contract.rs`.
Tests: `crates/graph/tests/acceptance.rs`.

## What it is

A graph model from a node list and an edge list (the application builds them from `index`), filters,
local-graph extraction, a force-directed layout that is deterministic and cancellable, and hit testing.
No workspace dependencies; it never touches a note. Drawing, pan, zoom and the list view are `app-ui`.
Node ids are strings by convention: a vault path for notes and attachments, `#name` for tags, `?target`
for unresolved links.

## Decisions `[A]`

- **Filters apply in a fixed order** (kinds, text, path, tags, edges, orphans) and keep input order.
  Text matches the label, ignoring case; the path prefix and tag filters apply to notes (and, for
  paths, attachments); a tag filter keeps notes with **any** of the tags.
- **Local graph** (GRPH-2): breadth first to a depth, following a direction, with every edge between
  the nodes found; depth 0 is the centre; an unknown centre is empty.
- **Layout is deterministic** for a graph, options and seed, bit for bit. A settled layout does no work:
  `step` returns `settled` with zero movement, so a caller that stops redrawing uses no CPU.
- **Incremental updates keep positions** (GRPH-4): unchanged nodes do not move at the moment of the
  update; new nodes start within two edge lengths of a neighbour.
- **The cache is text** (`positions_to_text`), exact for numbers and tolerant of damage: a cache is a hint.
- Pinned nodes do not move in steps; `hit_test` returns the nearest node within a radius, ties to the earlier.

## What the tests exercise

Filters against a naive reference on seeded random graphs; local graphs against a breadth-first
reference; determinism and seed sensitivity; settling and cancellation; clusters form; incremental
update; pin and hit test; cache round trip and first frame from cache.

## Not covered

Cost per step at 10,000 and 50,000 nodes (the spatial approximation is a benchmark) and the first-frame
budget; both are pending.
