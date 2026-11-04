# Regolith

A native, local-first markdown vault in Rust, inspired by Obsidian. Plain `.md` files in a folder, live-preview editing, links, tasks, search, git-backed history, PDFs and images. No web view. Terminal-inspired look, vector-only interface.

**Status: Gate 0 (foundations). There is no application yet.** Rich blocks and query blocks (section 6.18) are written as a library (`crates/blocks`) and are not wired into the window yet; see `HANDOFF.md`. This repository holds the specification, the decision log, the crate skeleton and the checks that keep the design honest.

## Read this first
1. `ARCHITECTURE_AND_DESIGN.md`: the specification. Section 8.5 is the roadmap and the next steps.
2. `DECISIONS.md`: every open, defaulted and decided question.
3. `docs/contributor/gate0-checklist.md`: what remains before building starts.

## Layout
```
ARCHITECTURE_AND_DESIGN.md   the specification
DECISIONS.md                 decision log (mirrors section 10)
AGENTS.md                    context file for people and coding tools
crates/                      21 crates (directory names are short; packages are regolith-markdown-<name>)
fixtures/                    test inputs; f6-roundtrip/ is the committed corpus, the rest is generated (see fixtures/README.md)
docs/                        bakeoff/ evidence/ user/ contributor/
scripts/                     check_arch.py, check_traceability.py, check-licenses.sh
deny.toml, deny-strict.toml  license and advisory policy (untested)
.github/workflows/ci.yml     CI (untested until first push)
```

## Build
Needs Rust 1.85 or newer (`rust-version` in `Cargo.toml`; developed with 1.91).
```
cargo check --workspace
cargo test --workspace --lib          # unit tests: should pass
python3 scripts/check_arch.py
python3 scripts/check_traceability.py
```
The acceptance tests (`cargo test --workspace --tests --no-fail-fast`) **fail on purpose** at Gate 0: each names a requirement and fails until the code for it exists. `docs/contributor/traceability.md` lists them.
Version 0.1.2 compiled and its tests ran on rustc 1.92 (checked once on Linux). Version 0.1.5 has had two cargo runs (manifest error fixed in 0.1.4; the first compile errors in `media` and `editor-core` fixed in 0.1.5); nothing else in it has been through `cargo check`, `cargo test` or `cargo fmt`:  Clippy and CI have not been run yet, so expect a first round of lint findings. The acceptance tests fail on purpose until the Gate 1 implementations exist.

## Licensing
- `app`, `app-ui`, `editor-ui`: GPL-3.0-or-later (`LICENSE-GPL-3.0-or-later`).
- All other crates: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
- The copyright holder in `LICENSE-MIT` is a placeholder, "The Regolith contributors". Replace it before the first public release.

See section 11.1 of the specification for the rules behind the split.

Work in progress: see `HANDOFF.md` for the state of Gate 0 and what to do next.

## Status (0.2.31)

Repository tasks are a Rust crate now: `cargo xtask logged COMMAND` keeps a log of any command in `Logs/` (see
`crates/xtask`). The shell scripts it replaces are removed. Written, not compiled, not run.


Rich blocks (charts, sanitized SVG and HTML, query blocks) are written for the window, the print pipeline and the
block cards. The owner's `cargo test --workspace --no-fail-fast` on 0.2.3 (2026-11-02) ran 948 tests to a pass, 23
Gate 0 stubs that fail on purpose, and one real failure: `req_win_4_a_second_launch_is_handed_to_the_running_instance`.
That test passes when run alone and fails in the full run; its cause is not yet known. The 0.2.3 change to the
handoff did not fix it. 0.2.4 adds a stderr diagnostic line to the handoff (not yet run). The headless `app` warnings were fixed, but the owner's clippy run did not enforce
`-D warnings`. The window build (`--features window`) and the rest of the checklist at the top of `HANDOFF.md` are
not reported yet. The authoring sessions did not run cargo (D54). The editor hook is a vendored, patched
zorite-editor 0.11.2 under `third_party/`; see `third_party/README.md`.
