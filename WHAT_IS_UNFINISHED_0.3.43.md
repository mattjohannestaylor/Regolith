# What is unfinished in this zip (0.3.43, written 2026-11-17)

**Superseded by 0.4.0 (2026-11-22).** This was a snapshot of work in progress; see `CHANGELOG.md` and
`UNFINISHED_WORK.md` for the current state. D54 was revoked and the five builds below were compiled and tested here.

This is a snapshot of the working tree, taken while the work was still in progress. **Nothing in 0.3.43 has been compiled or
run.** Expect compile errors, and read the logs of the first run before trusting anything below.

`UNFINISHED_WORK.md` in this folder is the full ordered plan (14 sections). This file is the short, honest version of where
the code stands.

## What was actually run

Only these ran, in a sandbox with no Rust toolchain:

- The Python unit tests: `scripts/test_gen_notices.py` (20), `test_gen_icons.py` (3), `test_gen_inter_widths.py` (3),
  `test_check_licenses.py`, `test_test_summary.py`. All passed.
- `scripts/gen_notices.py`'s lookup logic, against the real 82 crates that stopped 0.3.39 (72 fetched from repositories, 10
  use the standard text, none unresolved).
- `scripts/gen_icons.py` (with `cairosvg`; the output was looked at) and `scripts/gen_inter_widths.py` (with `fontTools`).

Everything in Rust is unrun. 0.3.40 is the last version whose clippy, `cargo check` and `cargo test` logs you have.

## The five builds: written, unverified

Each was written from the published source of its dependency (in `/tmp` on the authoring side, not in the repo) and from code in
this repository that already compiles against the same GPUI. The notes say where I would look first if it does not compile.

1. **Text box** (`crates/app-ui/src/textbox.rs`, `oneline.rs`). The window's own `EditorState` with `capture_action` listeners
   on `Newline`, `Dismiss`, `Up`, `Down`. Unverified: that `Dismiss` is what Escape sends, and that capture-phase listeners
   on a wrapper run before the editor's own. Used only by the PDF Find bar.
2. **PDFium** (`crates/pdf-core/src/pdfium_backend.rs`; `pdfview.rs`; the PDF pane in `window.rs`). Page indexes are `i32`
   (`c_int`) in `pdfium-render` 0.9.5; I got that wrong once and corrected it, so check the other types too. Needs
   `libpdfium.so` (see `UNFINISHED_WORK.md` 1.2); falls back to hayro without it. Known weaknesses: search reads every page
   on the interface thread (a large PDF will stall the window); text segments from PDFium are assumed to have evenly spaced
   characters; the Find bar, selection overlays and mouse handlers in `window.rs` are the largest block of unrun UI code
   in the release.
3. **Screen-reader connection point** (`crates/editor-engine/src/a11y.rs`, the render hook in `lib.rs`,
   `patches/regolith-a11y.patch`, `editor-ui` `access_text`, `RootView::a11y_provider` in `window.rs`). Unverified: that
   `.id(...).role(...).a11y_synthetic_children(...)` on the editor's root behaves (the root now has an id), and that the
   runs/selection AccessKit gets are accepted. The runs have no bounds.
4. **Inter font** (`crates/app-ui/assets/fonts/`, `bundled.rs`, `crates/render-diagrams/src/inter_widths.rs`, `html.rs`,
   `printing.rs` `wrap`). Unverified: that `add_fonts` and the asset-source trick (Inter served at two fixed paths GPUI's SVG
   renderer loads) work on this Linux build. Italic text inside a picture still depends on the system. HTML layout numbers
   changed, so any test or screenshot that depended on the old widths may move.
5. **krilla print writer** (`crates/pdf-core/src/krilla_writer.rs`, `print_writer` in `bundled.rs`). Written against
   krilla 0.8.2's documented API. **Nothing calls it**: there is no print command in the window (REQ-CMD-6), and
   `print_writer` carries `#[allow(dead_code)]` for that reason.

New dependencies, not yet in `Cargo.lock`: `pdfium-render` 0.9, `krilla` 0.8 (feature `simple-text`), `ttf-parser` 0.25.
`check-licenses.sh` will judge them. The window feature enables all three through `crates/app-ui/Cargo.toml`.

## Not built at all

- Window screens for the search panel, quick switcher, command palette, formatting toolbar, selection bubble and `/` menu
  (only their models exist).
- A print command.
- PDF: highlighting a selection as an annotation (sidecar file), an outline panel.
- Graph text and tag filters (the text box exists now).
- The user colour selector (scope undecided), and the `auto` theme (follow the system).
- Linux packages (AppImage, deb, rpm, Nix flake); PDFium's library and license file are not in the repo.
- Everything in `UNFINISHED_WORK.md` sections 4 to 13: editor engine checks, measurements, manual checks, accessibility
  verification, the 22 untested acceptance criteria, the 16 requirement stubs, documentation, CI, Gate 0, release gates.

## Decisions still waiting for you

- **2.1** What the colour selector does: choose among the built-in themes, edit individual colors, or set one accent colour
  (recommended: themes plus an accent colour).
- **2.2** The 17 assumptions A1 to A17 (listed in `UNFINISHED_WORK.md`): keep as written, or change.
- **1.12** Whether the theme choice is remembered between runs (your answer was cut off), D113 to D115, and D131 to D135.

## How to start

Extract into a fresh folder (this zip deletes nothing, but a fresh folder avoids stale files; `scripts/check_traceability.py`
and `docs/contributor/traceability.md` were removed in 0.3.40, so `git rm` them if your tree still has them). Then use the
block from `AGENTS.md`, with the `REGOLITH_RUN` line third:

```
git add -A
git commit -m "0.3.43"
export REGOLITH_RUN="$(date -u +%Y%m%d-%H%M%S)"
cargo xtask logged cargo fmt --all
cargo xtask logged cargo clippy --fix --workspace --all-targets --allow-dirty --allow-staged
cargo xtask logged cargo clippy --fix --workspace --all-targets --all-features --allow-dirty --allow-staged
cargo xtask logged cargo fmt --all
git add -A
git commit -m "0.3.43 rustfmt and Cargo.lock"
cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings
cargo xtask logged cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo xtask logged cargo test --workspace --no-fail-fast
cargo xtask logged cargo check --workspace
cargo xtask logged cargo check --workspace --all-features
cargo xtask logged python3 scripts/check_arch.py
cargo xtask logged scripts/check-licenses.sh
cargo xtask logged cargo test -p regolith-markdown-app-ui --features screenshots --test screenshots -- --nocapture
cargo xtask logged python3 -m unittest scripts/test_gen_notices.py
cargo xtask logged python3 -m unittest scripts/test_gen_icons.py
cargo xtask logged python3 -m unittest scripts/test_gen_inter_widths.py
cargo xtask logged python3 scripts/gen_inter_widths.py --check
cargo xtask logged python3 scripts/gen_icons.py
cargo xtask logged python3 scripts/gen_notices.py
```

The clippy runs with `--all-features` and the screenshot run are where compile errors in the window, PDFium, krilla and
engine code will show first. The default-feature runs do not build any of the five builds.
