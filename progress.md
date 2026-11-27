# GUI review readiness — live plan and remaining work

## Owner order 2026-11-27 (READ FIRST — QC plan for a working, fully exercised app)

> "YOU HAVE TO ACTUALLY TEST EVERYTHING. STOP FUCKING THIS BASIC QC TASK UP. UPDATE PROGRESS.MD WITH A
> COMPREHENSIVE PLAN TO MAKE SURE YOUR SHIT ACTUALLY WORKS INCLUDING EXERCISING EVERY SINGLE BUTTON IN
> THE APPLICATION."

Nothing below this line counts as evidence until the command was run in this session and its real output was read.
No test may be skipped, ignored or weakened to make a run green. A `NOT RUN` result stays `NOT RUN`.

### Stop-the-line facts right now

- The `xtask` panic on the owner's machine (`repo_root()` looking for the container's path) is fixed in
  `crates/xtask/src/main.rs`: workspace discovery is now at run time. Verified with a unit test and by running a
  binary compiled at `/workspace/Regolith_Repo` from a copy at another path.
- The next failure is CONFIRMED from the owner's build output: `gpui-excalidraw` generated
  `target/debug/build/*/out/icons_generated.rs` with 140 literal `include_str!("/workspace/Regolith_Repo/...")`
  paths, so a copy on another machine cannot compile. `third_party/gpui-excalidraw-0.1.9-regolith/build.rs` now emits
  `concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icons/", <file>)`, resolved on the machine that compiles the crate.
  **CONFIRMED fixed**: `cargo check -p gpui-excalidraw` exits 0 and the regenerated source uses `env!`. The whole
  source tree was copied to `/workspace/tmp/portable-repo` (a different path, no `target/`) and, with a fresh target
  dir, both `cargo check -p gpui-excalidraw` (exit 0) and `cargo check --bin regolith` (exit 0) succeeded from that
  copy. The container's `/usr/bin/ld` is a dangling symlink; a shim to `/usr/bin/ld.bfd` in `/workspace/tmp/bin`
  was needed for the vendored JPEG XL build, so the block below runs with that shim on PATH.
- Historical: the D192 toolbar work ended green (68/0 real-window tests, 1530 passed headless, clean tree
  `4549be1`), and D195 (`6d1c666`) changed the docs to `--bin regolith`. A green run before these portability fixes
  is not evidence that the current tree builds on the owner's machine.

### Phase 0 — no absolute path may survive a copy (blocking)

1. `rg -n 'CARGO_MANIFEST_DIR|/workspace/Regolith_Repo' --glob '!target/**' --glob '!Logs/**'` over the whole
   repository. Every remaining compile-time path in a build script or generated source must be justified in writing
   or changed to a runtime/compile-time-on-the-target lookup.
2. Scan generated files after a build: `rg -l '/workspace/Regolith_Repo' target/debug/build/**/out/*`. Any hit is a
   bug, not a caching nuisance.
3. Read the regenerated `icons_generated.rs` and confirm every line uses `env!("CARGO_MANIFEST_DIR")`.
4. Copy the repo (source only, no `target/`, no `Logs/`) into `/workspace/tmp/portable-repo`, build there with its
   own target dir, and run `cargo xtask logged cargo run --bin regolith -- <test-vault>` from that copy. The app
   must start, draw a real window and write its log under that copy. Attach the log and a screenshot.
5. Repeat step 4 with the owner's exact command from the repo root. Only then is the build path called fixed.

### Phase 1 — verification block on a clean, committed tree

Run the full block in `AGENTS.md` through `cargo xtask logged` with one `REGOLITH_RUN`, after `cargo fmt --all` and a
commit, so every log records the same commit and `dirty: 0`. The gate is: both clippy runs, both checks,
`check_arch.py`, `check-licenses.sh`, headless screenshots, both Python suites exit 0; `test_summary.py` reports
0 real failures and 0 build errors; the six external-resource stubs stay pending. Report the real numbers, not
expected ones.

### Phase 2 — inventory every button before claiming coverage

1. Add `scripts/inventory_buttons.py` (pure, unit-tested) that derives a button inventory from the code, not from
   memory: the 55 entries of `FORMAT_BUTTONS`, every `command(...)`/menu row, the grouped PDF toolbar and its
   dropdowns, the diagram and image-editor toolbars, the canvas controls, the settings controls, tabs/panes/split
   controls, the side panels, overlays, status bar, context-menu rows and the save button. Each entry gets a stable
   id and the app-log marker its click should produce.
2. Write the acceptance test **first**: `req_vis_5_every_declared_button_is_exercised_by_a_real_click` in
   `crates/app-ui/tests/`. It reads the inventory and the XTEST scenario definitions and fails for any button with
   no click action and no log assertion. Never weaken it; when a button cannot be clicked, add the click.
3. Print the uncovered list and turn it into work items. Do not call the UI "fully exercised" while the list is
   non-empty.

### Phase 3 — exercise every button in the real window

1. Extend `scripts/x11_capture.py` scenarios until every inventoried button has a real `xdotool` click and the Rust
   XTEST test asserts its marker. Coordinates come from an actual 1280x720 capture, never from guessing; re-measure
   after any layout change. Use `REGOLITH_X11_SCENARIOS` for fast targeted reruns (added in D193), then run the full
   serialized suite.
2. Keep the two harness guarantees already earned: wait for a painted frame before the first click/capture, and pin
   the startup note in every copied vault. A scenario that starts on a black frame or the wrong note is a harness
   failure, not a test result.
3. Gate: zero black `00-before` captures, zero silent-click retries left unresolved, full suite green with every
   button click logged. Curate the log, the manifest and at least one screenshot per surface under
   `Logs/review/features/offline-ipc/`, and record a `status.txt` with the commands and real results.

### Phase 4 — record and hand over

1. Add a decision to `CHANGELOG.md` naming the requirement IDs each fix advances; update `HANDOFF.md` and this file
   with what is verified, what is NOT RUN, and what needs the owner.
2. Commit the explicit paths, leave a clean tree, never push. External-only work (Windows 11, hosted CI, real
   corpora, OCR models, golden images, the 14-day driver review, whole-app visual review D155) stays listed as the
   owner's, not silently marked done.

## Owner order 2026-11-26 (historical — superseded by the plan above)

> "next thing to fix is the editing toolbar... it's missing SO MANY FUNCTIONS... tables... most of markdown
> formatting... insert options etc etc. We don't want massive text buttons that's not how editors work. We want to
> AVOID the problem obsidian has with so many sub menus. We want a ROW OF DOZENS OF SMALL ICON BUTTONS ACROSS THAT
> SINGLE ROW for all the functionality markdown can do... many more closer buttons with mouseover labels not full
> text only symbols." Reference: `/workspace/Screenshot_20261125_220823.png`.

**Plan (D192):**
1. Write acceptance tests first: a pure toolbar model with dozens of *direct* icon buttons (no submenu rows),
   one tooltip label per button, and coverage of tables, H1–H6, links, wikilinks, images, footnotes, inline/block
   math, code, callouts, quotes, lists, underline, highlight, strike, clear formatting and undo/redo.
2. Extend `icons.rs` with the vector paths; render one compact, non-wrapping row with hover tooltips and only
   symbols on the buttons.
3. Wire each button through `md-transforms` (`apply_to_str`) so it performs the real markdown operation, not
   ad-hoc text insertion.
4. Re-derive the XTEST formatting coordinates and extend the click test to every button; inspect real-window
   screenshots to confirm the row and a tooltip.
5. Run the full verification block and the serialized real-window suite, curate evidence, commit, leave a clean
   tree, and never push.

**Status: complete and verified (2026-11-26).** The row has **55 direct icon buttons** — no submenus, catalog
tooltips, 47 buttons on real `md-transforms` commands (the other eight are undo/redo, underline, the date and four
block inserts). The 11 table buttons that were still missing after the first pass (move row/column, four alignments,
sort asc/desc, format table) were added after the owner asked "aren't we missing toolbar buttons then?". The bar keeps
its original 30px height so coordinates below it do not move. D193 closed out verification: the full serialized real-
window suite passes **68 passed, 0 failed** and the final headless block is green on the same tree.

**Verified:** acceptance tests written first and passing; headless block green on this tree — 1530 passed,
6 pending stubs, 0 real failures, 0 build errors; both clippy runs, both checks, architecture, licences,
headless screenshots and both Python suites green. A real 1280x720 X11 window showed all 55 icons, the
"Insert today's date" tooltip, and 55 `click formatting <id>` log lines at measured coordinates.

**Closed out by D193:** the first full rerun on the 55-button tree was 62 passed / 6 failed; all six began with a
black first capture, and the earlier green run had none. Xwayland maps the window before GPUI's first frame, so a
fixed startup sleep is not readiness. The harness now waits for the note-mode log marker and a painted frame before
the first capture or click, and `REGOLITH_X11_SCENARIOS` can re-run a subset. `test_summary.py` now picks the newest
log by write time rather than path. No assertion was weakened. The six scenarios passed on targeted rerun, then the
full suite passed **68 passed, 0 failed** in 1059 s with zero black starts. Final block: 1530 passed, 6 pending stubs,
0 real failures, 0 build errors; all other checks green. Evidence: `Logs/review/features/offline-ipc/d192-final/`;
the earlier failed runs are copied to `Logs/review/features/offline-ipc/d192-prior-runs/` (logs are not committed).
D194 made the captured vault's startup note deterministic: the source vault's mutable `state.toml` had opened the
wrong note in four scenarios of a clean-tree rerun; each copy now gets a fixed layout before its scenario runs. A
targeted rerun of those four passed in 53 s. Earlier harness faults fixed, never by weakening a test: scaled startup
wait, uncalled `focus_app`, retried silent right-clicks, stale context-menu coordinates.

## Finished work

D182–D191 (XTEST batching, the 66k-file tree and maximize fixes, adaptive polling, perf log lines, OS file
notifications, the watcher feedback-loop fix) and every earlier decision are recorded in `CHANGELOG.md` under
Unreleased. Verification evidence is curated under `Logs/review/features/offline-ipc/` and
`Logs/review/features/commitmono/`. Final green block for D191: 1527 passed, 6 pending stubs, 0 real failures,
0 build errors; real-window XTEST 68 passed, 0 failed; idle CPU 0.6% on 66,001 files. Logs are not committed.

## Remaining work (besides the toolbar)

1. **D155 — whole-app visual review** at a real window; the only gate on review-readiness; needs the owner.
2. **Windows 11 runtime verification** — AF_UNIX handoff, Git CLI, UNC/mapped/reparse vault roots. Not possible
   in this container.
3. **Six pending stubs** needing external resources: `req_ocr_2` (ocrs multilingual models), `req_draw_1` and
   `req_img_4` (golden images), `req_pdf_1` (reference PDF corpus), `req_vlt_8` (sanitized real vault),
   `req_win_11` (Windows 11). OCR prints `NOT RUN` without the models — a skip, not a pass.
4. **Hosted CI** — deferred by the owner under D146 until after release.
5. **Real-desktop IME, scale and mixed-DPI** checks.
6. **Package install/uninstall** verification.
7. **14-day daily-driver review.**
8. **Release-mode performance budgets** on the reference machine.
9. **The rest of the guidance-image redesign** (search field, sidebar navigation sections, backlinks/metadata
   tabs, metadata chips). The toolbar row is D192; the other surfaces still need their own decisions and
   re-derived XTEST coordinates.
