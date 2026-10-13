//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_grph_1_pending() {
    pending(
        "REQ-GRPH-1",
        r##"**Global graph.** Nodes are notes. Optional node kinds: attachments, tags, and unresolved links (as ghost nodes). Edges are resolved links, with the link kind (wikilink, markdown, embed) available for filtering. Filters: text query, path or folder glob, tags, orphans on or off, attachments on or off, unresolved on or off. Color groups defined by query. Settings are stored in `.regolith/config.toml` (tracked).  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_2_pending() {
    pending(
        "REQ-GRPH-2",
        r##"**Local graph.** For the active note: depth 1 to N (default 1), direction (incoming, outgoing, both), follows the active note or can be pinned. Available as a pane and as a command.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_3_pending() {
    pending(
        "REQ-GRPH-3",
        r##"Layout is force-directed, runs off the UI thread in the `graph` crate, is cancellable, and is deterministic for a given graph and seed. Repulsion uses a spatial approximation (Barnes-Hut or equivalent); no per-tick O(n squared) work at scale. The simulation stops when it settles. A settled graph causes no redraws and no CPU use (INV-PERF idle CPU).  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_4_pending() {
    pending(
        "REQ-GRPH-4",
        r##"Link changes update the layout incrementally from the previous positions. Nodes do not jump or reshuffle.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}

#[test]
fn req_grph_7_pending() {
    pending(
        "REQ-GRPH-7",
        r##"Scale `[A]`: for a vault of 10,000 notes and 50,000 links, the first frame appears from a cached layout (derived data under `.regolith/cache/`, disposable) within the budget in 7.5, then refines in the background. Above a configurable node count the default view applies a filter or hides ghost and attachment nodes, and says so, instead of drawing an unreadable mass.  ACCEPTANCE: Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph."##,
    );
}
