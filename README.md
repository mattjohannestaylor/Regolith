# Regolith

A native, local-first markdown vault in Rust, inspired by Obsidian. Plain `.md` files in a folder, live-preview editing, links, tasks, search, git-backed history, PDFs and images. No web view. Terminal-inspired look, vector-only interface.

**Status: Gate 0 (foundations). There is no application yet.** Rich blocks and query blocks (section 6.18) are written as a library (`crates/blocks`) and are not wired into the window yet; see `HANDOFF.md`. This repository holds the specification, the decision log, the crate skeleton and the checks that keep the design honest.

## Platforms
Linux is the first target (Wayland and X11), developed and tested on Fedora 44 KDE. Windows 11 is the second
target and is not promised for the first release. **macOS is not supported at all**: it is not built, tested or
packaged, and no issue about it is a commitment. The code stays portable, so a macOS user can build from source
at their own risk (D107, D48, D46).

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
scripts/                     check_arch.py, check-licenses.sh
deny.toml  license and advisory policy (untested)
.github/workflows/ci.yml     CI (untested until first push)
```

## Build
Needs Rust 1.85 or newer (`rust-version` in `Cargo.toml`; developed with 1.91).
```
cargo check --workspace
cargo test --workspace --lib          # unit tests: should pass
python3 scripts/check_arch.py
```
The acceptance tests (`cargo test --workspace --tests --no-fail-fast`) **fail on purpose** at Gate 0: each names a requirement and fails until the code for it exists.
Version 0.1.2 compiled and its tests ran on rustc 1.92 (checked once on Linux). Version 0.1.5 has had two cargo runs (manifest error fixed in 0.1.4; the first compile errors in `media` and `editor-core` fixed in 0.1.5); nothing else in it has been through `cargo check`, `cargo test` or `cargo fmt`:  Clippy and CI have not been run yet, so expect a first round of lint findings. The acceptance tests fail on purpose until the Gate 1 implementations exist.

## Licensing
- Every crate in this workspace is GPL-3.0-or-later (`LICENSE-GPL-3.0-or-later`), per D102.
- Code forked from zorite-editor, zorite-markdown and gpui-bidi (MIT, Will Lehnertz) keeps its MIT notices in
  `crates/editor-engine/licenses/`.
## Status (0.3.40)

Repository tasks are a Rust crate: `cargo xtask logged COMMAND` keeps a log of any command in `Logs/` (see
`crates/xtask`). The authoring sessions do not run cargo (D54); the owner's logs are the only check.

The owner's last logged run is on 0.3.36 (2026-11-14): 1277 tests passed, 16 requirement stubs failing on purpose, no real
failures, formatting, `cargo check`, clippy with `-D warnings` (both feature sets), the architecture check, the licence
check and both screenshot tests clean, and the log in order. Blocks are drawn in the window's own colors: in the dark
pictures the chart, the HTML block, the query text and the table read on the dark page. One flaw showed: an SVG shape with
no fill was black on dark; 0.3.37 gives it the text color and has not been run. 0.3.38 was compiled and tested by the owner: clippy and `cargo check` pass, and the tests pass apart from the 16 stubs and one
test of the theme switch, fixed in 0.3.39. The rest of 0.3.38 (saved task views, the theme switch, closed-note card drops, the
row fix) has not been run on screen. 0.3.39 was run for the licence check, the screenshot tests and the notices tests, which pass; `gen_notices.py` stops on 82 crates that ship no license file. 0.3.40 removes the traceability check and has not been run. The third-party notices come from `scripts/gen_notices.py`, which the owner runs. The editor hook is a vendored, patched
`crates/editor-engine`: zorite-editor 0.11.2 with the Regolith patches, hard-forked into the workspace (D102); see its README.md.
