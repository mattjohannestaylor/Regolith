# Contributor documentation

- `crate-graph.toml`: the allowed dependency edges and licenses per crate. Generated from section 4.2 of the architecture document and enforced by `scripts/check_arch.py`.
- `gate0-checklist.md`: the Gate 0 tasks from section 8.5.
- `interfaces/`: one contract per crate boundary (G0-5, 5 of 18 so far). Each is a compiling sketch in `crates/<crate>/src/contract.rs` plus prose here.
- `invariants-and-acceptance.md`: where each `AC-` and `INV-` ID stands, which have a named test and what the rest need. Written by hand.
- `vault-safety.md`: everything the application can write, rename or delete in a vault, what starts it, and the tests that hold it to that (REQ-VLT-17).
- `visual-review.md`: the D213 visual contract (dark only, crimson palette, measured contrast), the surface-by-surface verdicts with capture paths, and the defects fixed in the first pass. The D155 owner review is separate.
