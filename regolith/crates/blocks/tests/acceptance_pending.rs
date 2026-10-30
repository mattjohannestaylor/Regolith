//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_blk_1_pending() {
    pending(
        "REQ-BLK-1",
        r##"A fenced block whose info string starts with a registered kind (mermaid, rg-svg, rg-html, rg-chart, rg-query) is a block, at any container depth. Any other fence, including html, svg, query and unknown rg-* kinds, stays code. The note's bytes are never changed by recognizing or drawing a block. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_2_pending() {
    pending(
        "REQ-BLK-2",
        r##"Reveal follows R3: with no selection endpoint inside the block, the editor shows the drawn output; with the caret or an endpoint inside, it shows the source. Output and results are never written into the note (INV-NOWRITE, INV-BLK-1). Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_3_pending() {
    pending(
        "REQ-BLK-3",
        r##"Blocks are drawn off the UI thread through the render service of 6.10: a request returns at once, the result arrives later, results are cached by (kind, content hash, theme, width bucket, and for queries the index version and the date), a slow block times out (default 2 s, a setting) and cancels, and a stale result stays visible with a "refreshing" mark until the new one arrives. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_4_pending() {
    pending(
        "REQ-BLK-4",
        r##"Block output is vector: SVG text or a vector scene (HC-9, D31). A decoded bitmap may exist in memory while a block is on screen or being printed (D57). Nothing bitmap is stored in the cache, in the note or in the vault. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_5_pending() {
    pending(
        "REQ-BLK-5",
        r##"The registry is closed (D20). There are no user-defined kinds, no includes, no imports, no expressions that call code, and no templating inside a block. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_6_pending() {
    pending(
        "REQ-BLK-6",
        r##"A block's source is untrusted input. Limits: 16 KB for rg-chart, rg-query and rg-svg, 64 KB for rg-html, nesting depth 32, 2,000 elements for HTML, 5,000 data points for a chart. A block over its limit shows an error and draws nothing. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_7_pending() {
    pending(
        "REQ-BLK-7",
        r##"A block never touches the network. It reads no file except images in the vault that a block names, and data: images within the limits of 6.18.4. External http, https and mailto links are drawn as links and open in the system handler only on a user click, showing the address first. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_8_pending() {
    pending(
        "REQ-BLK-8",
        r##"rg-html is sanitized against the allowlist of 6.18.4 before it is laid out. Disallowed elements, attributes, CSS properties and URL schemes are removed, never repaired into something else, and the block shows a count of what was removed. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_9_pending() {
    pending(
        "REQ-BLK-9",
        r##"rg-svg is sanitized against 6.18.5 before it is drawn: no scripts, no animation, no foreignObject, no external references. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_10_pending() {
    pending(
        "REQ-BLK-10",
        r##"rg-chart takes the YAML of 6.18.6 and produces a deterministic SVG: the same input and theme give the same bytes. Colors come from the theme's terminal palette (REQ-VIS-5). Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_11_pending() {
    pending(
        "REQ-BLK-11",
        r##"The YAML used by blocks is the strict subset of 6.18.6: block and flow collections, plain and quoted scalars, comments. Anchors, aliases, tags, merge keys, multiple documents, tab indentation, duplicate keys, depth over 8 and size over 16 KB are errors with a line and column. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_12_pending() {
    pending(
        "REQ-BLK-12",
        r##"Every block that fails shows its error where the block would be: a message, the line and column, and the source, so the user can fix it without leaving the note. A failing block never stops the note from opening or editing. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_13_pending() {
    pending(
        "REQ-BLK-13",
        r##"Every block has a text alternative for assistive technology: a title or alt key if given, otherwise a generated summary ("Chart: bar, 3 series, 12 points"). Query results are exposed as a list or a table with roles, not as a picture. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_14_pending() {
    pending(
        "REQ-BLK-14",
        r##"Printing draws blocks at print size with the same renderers (D69). A block that fits on a page is not split; a wider one is scaled to the page width. rg-html may be a bitmap at print resolution (D57); charts, SVG and diagrams stay vector. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_15_pending() {
    pending(
        "REQ-BLK-15",
        r##"The parsers and sanitizers of blocks (YAML subset, SVG, HTML, query, chart) never panic and finish in bounded time on any input. They are fuzzed, and they are property-tested against the invariants of 6.18.8. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_16_pending() {
    pending(
        "REQ-BLK-16",
        r##"The slash menu offers each block kind with a small valid starter (like REQ-DGM-3), and a command "Insert block" exists for each kind. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_blk_17_pending() {
    pending(
        "REQ-BLK-17",
        r##"The editor engine adapter exposes a **fenced-block provider** hook (D68): given the kind and source, the width and the theme, it returns a view and its height, or None to leave the fence as code. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_1_pending() {
    pending(
        "REQ-QRY-1",
        r##"A fenced block rg-query holds a query in the YAML subset (REQ-BLK-11). The keys are from where sort group limit columns view chart title alt empty; an unknown key is an error naming the closest known key; from is required. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_2_pending() {
    pending(
        "REQ-QRY-2",
        r##"The sources are notes, tasks, links, tags, headings and view:<name>, with the fields of 6.18.7. A field that does not exist for the source, or a value of the wrong type for a field, is an error at the key, with the line and column. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_3_pending() {
    pending(
        "REQ-QRY-3",
        r##"where accepts a bare value or {op: value} with the operators is not in not_in contains starts_with ends_with matches lt lte gt gte between before after exists empty, combined by and, or and not. Text comparison folds case and Unicode normalization. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_4_pending() {
    pending(
        "REQ-QRY-4",
        r##"Date values accept ISO dates and the relative forms of 6.18.7, resolved once per evaluation in the local time zone, with the week start of the locale. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_5_pending() {
    pending(
        "REQ-QRY-5",
        r##"sort is stable with ascending and descending keys and missing values last; group takes one field or a date bucket; the aggregates are count, sum, min, max, avg and nothing else. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_6_pending() {
    pending(
        "REQ-QRY-6",
        r##"The views are list, table, count, chart and tasks. A truncated result says how much was shown out of how much. An empty result shows the empty text or a default sentence. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_7_pending() {
    pending(
        "REQ-QRY-7",
        r##"limit defaults to 200 and cannot exceed 5,000. An evaluation that exceeds its scan or time budget returns a partial result and says so. Evaluation is cancelable and never blocks the UI thread. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_8_pending() {
    pending(
        "REQ-QRY-8",
        r##"A query result is a pure function of the query text, the index version and the clock reading. The same inputs give the same rows in the same order. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_9_pending() {
    pending(
        "REQ-QRY-9",
        r##"Results update when the index changes (debounced 250 ms) and when the date changes, without the user doing anything and without writing to the note. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_10_pending() {
    pending(
        "REQ-QRY-10",
        r##"Clicking a row opens its note at the right place. In tasks view the checkbox toggles the task by the verified edit of REQ-TASK-6; no other action in a block writes. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_11_pending() {
    pending(
        "REQ-QRY-11",
        r##"from: view:<name> uses a saved task view (REQ-TASK-5) as the filter, so the saved views panel and the query block share one engine. A missing view is an error that lists the saved views. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_12_pending() {
    pending(
        "REQ-QRY-12",
        r##"A query reads only the index. It reads no note body at evaluation, no file, no network, and it cannot reach any value outside the fields of its source. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_13_pending() {
    pending(
        "REQ-QRY-13",
        r##"The query parser and evaluator agree with a naive reference implementation on generated vaults and generated queries (differential test), and never panic or exceed their budgets on any input. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_14_pending() {
    pending(
        "REQ-QRY-14",
        r##"Query results are exposed to assistive technology as a list or a table with roles, with the row and column counts announced. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}
