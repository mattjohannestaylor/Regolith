//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_lnk_3_pending() {
    pending(
        "REQ-LNK-3",
        r##"Backlinks show context snippets. Unlinked mentions use multi-pattern matching over titles and aliases, excluding already-linked spans and code, and can be converted to links in one click.  ACCEPTANCE: Golden tests of resolution over a fixture vault including ambiguity, aliases, Unicode, and nested headings; property tests that rename-with-update leaves every previously-resolving link resolving to the same target."##,
    );
}

#[test]
fn req_srch_1_pending() {
    pending(
        "REQ-SRCH-1",
        r##"A full-text index, stored in `.regolith/cache/`, rebuildable at any time. `[V]` HelixNotes and VaultCore use Tantivy for this; Zorite uses SQLite FTS5 with a trigram index. See D5.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_2_pending() {
    pending(
        "REQ-SRCH-2",
        r##"Fields: path, title, aliases, headings, tags, properties, body (markers stripped), code (lower weight), extracted text (6.9), outgoing links, kind, folder, mtime.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_3_pending() {
    pending(
        "REQ-SRCH-3",
        r##"Ranking: BM25 with field boosts (title above aliases above headings above body above code). Small tie-break boosts for recency and incoming links.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_4_pending() {
    pending(
        "REQ-SRCH-4",
        r##"Typo tolerance by term length: terms under 4 characters exact; 4 to 7 allow one edit; 8 or more allow two. Prefix matching on the last term for as-you-type. Fuzzy hits score below exact hits.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_5_pending() {
    pending(
        "REQ-SRCH-5",
        r##"Query syntax: quoted phrases, `-term`, and filters `tag:`, `path:`, `file:`, `prop:key=value`, `in:heading`, `is:task`, `kind:`.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_6_pending() {
    pending(
        "REQ-SRCH-6",
        r##"Results grouped by note, with up to three highlighted snippets and a jump to the exact location. Keyboard-driven, with a preview pane.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_7_pending() {
    pending(
        "REQ-SRCH-7",
        r##"Incremental updates from the watcher; startup reconciles by fingerprint. Commits are batched for near-real-time visibility.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_8_pending() {
    pending(
        "REQ-SRCH-8",
        r##"CJK works: n-gram tokenization at minimum; a dictionary tokenizer is optional. No stemming by default; optional per language.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_9_pending() {
    pending(
        "REQ-SRCH-9",
        r##"A secondary exact and regex mode streams over files in parallel, for punctuation, code and phrases that tokenization breaks.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_10_pending() {
    pending(
        "REQ-SRCH-10",
        r##"Quick switcher: a separate in-memory fuzzy matcher over filename, title, aliases and headings, with recency and frequency boosts. `[V]` The nucleo crate (0.5.0, MPL-2.0) is the likely matcher; see 11.1 for the license handling.  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_srch_11_pending() {
    pending(
        "REQ-SRCH-11",
        r##"Metadata (links, tags, tasks, properties, file table) lives in a small embedded database next to the text index (D5).  ACCEPTANCE: AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second."##,
    );
}

#[test]
fn req_vlt_10_pending() {
    pending(
        "REQ-VLT-10",
        r##"50,000 notes: startup uses persisted metadata and does not read every file. A background reconcile catches changes made while the app was closed.  ACCEPTANCE: AC-VLT-1: hash the vault tree before and after open, index, browse and mode-switch; identical. AC-VLT-2: fault injection kills the process at each step of the save protocol; the file is always entirely old or entirely new. AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI and ends with a consistent index. AC-VLT-4: rename matrix over link styles, case-insensitive pairs and Unicode names. AC-VLT-5: CI runs the path tests on macOS and Windows."##,
    );
}
