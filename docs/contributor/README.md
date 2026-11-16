# Contributor documentation

- `crate-graph.toml`: the allowed dependency edges and licenses per crate. Generated from section 4.2 of the architecture document and enforced by `scripts/check_arch.py`.
- `gate0-checklist.md`: the Gate 0 tasks from section 8.5.
- `interfaces/`: one contract per crate boundary (G0-5, 5 of 18 so far). Each is a compiling sketch in `crates/<crate>/src/contract.rs` plus prose here.
- `invariants-and-acceptance.md`: where each `AC-` and `INV-` ID stands, which have a named test and what the rest need. Written by hand.
