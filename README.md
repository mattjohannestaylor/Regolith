# Regolith

A native, local-first markdown vault in Rust, inspired by Obsidian. Plain `.md` files in a folder, live-preview editing, links, tasks, search, git-backed history, PDFs and images. No web view. Terminal-inspired look, vector-only interface.

**Status: Gate 0 (foundations). There is no application yet.** This repository holds the specification, the decision log, the crate skeleton and the checks that keep the design honest.

## Read this first
1. `ARCHITECTURE_AND_DESIGN.md`: the specification. Section 8.5 is the roadmap and the next steps.
2. `DECISIONS.md`: every open, defaulted and decided question.
3. `docs/contributor/gate0-checklist.md`: what remains before building starts.

## Layout
```
ARCHITECTURE_AND_DESIGN.md   the specification
DECISIONS.md                 decision log (mirrors section 10)
AGENTS.md                    context file for people and coding tools
crates/                      20 crates (directory names are short; packages are regolith-markdown-<name>)
fixtures/                    test inputs (commonmark, gfm, obsidian, pathological, clipboard, mermaid, pdf, vaults)
docs/                        bakeoff/ evidence/ user/ contributor/
scripts/                     check_arch.py, check-licenses.sh
deny.toml, deny-strict.toml  license and advisory policy (untested)
.github/workflows/ci.yml     CI (untested until first push)
```

## Build
Needs Rust 1.85 or newer (`rust-version` in `Cargo.toml`; developed with 1.91).
```
cargo check --workspace
cargo test --workspace
python3 scripts/check_arch.py
```

## Licensing
- `app`, `app-ui`, `editor-ui`: GPL-3.0-or-later (`LICENSE-GPL-3.0-or-later`).
- All other crates: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
- The copyright holder in `LICENSE-MIT` is a placeholder, "The Regolith contributors". Replace it before the first public release.

See section 11.1 of the specification for the rules behind the split.
