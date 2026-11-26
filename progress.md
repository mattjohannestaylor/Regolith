# GUI review readiness — live plan and remaining work

## Owner order 2026-11-26 (READ FIRST — current task)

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
