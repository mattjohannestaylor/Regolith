# GUI review readiness — live plan and remaining work

## Owner order 2026-12-03 (CURRENT — read this first)

> "basically check their work"; "we want a test suite we don't have to rely on you manually exercising.
> We should have it run ONCE and check every bit of functionality to validate the app"; "feel free to
> recommend architectural changes"; "the entire codebase is within your scope today including the gpu
> access and run authority"; "if something is clearly wrong i dont need to decide on it"; "only ask me
> for major architectural input or decisions without a clear correct choice"; and: do not assume the
> previous agent attributed decisions correctly — they were caught both marking their own decisions as
> the owner's and not marking the owner's instructions as the owner's.

**The task for this session is therefore:**

1. Audit the previous agent's work (the 2026-11-27 plan, its claims, and the tree it left) rather than
   trusting it. Record every claim as CONFIRMED / INFERRED / NOT RUN and never upgrade a label.
2. Replace "the agent manually clicks around and says it works" with a **single command** that runs the
   whole verification matrix and produces one machine-readable pass/fail report. The command must fail
   on any real failure; deliberate external-resource stubs stay reported as NOT RUN.
3. Enforce completeness structurally: every declared UI control and every real-window scenario must be
   tied to a click and an assertion by a checked script, so a new control cannot silently escape.
4. Fix anything that is clearly wrong without asking. Ask only about major architecture choices with
   no obviously correct answer.
5. Treat all decision attribution as suspect until checked. Owner decisions need a quote and date;
   agent decisions must say "(agent)". A quote in `progress.md` is not proof that a later `CHANGELOG.md`
   decision was the owner's, and vice versa.

**Session audit status (updated as work lands; this list is the live truth, not the sections below):**

- 2026-12-04 CONFIRMED (D222): the XTEST cost is the harness's fixed waits, not the app's work. A new
  per-scenario `timings.json` shows where the seconds go. The three scenarios measured went
  `appearance-all` 10.5 → 4.7 s, `formatting` 77.2 → 33.4 s, `image-editor` 116.3 → 41.1 s after four
  fixes (GraphicsMagick colour counting, no 5 s retry after a plain `wait`, `--pace 0.25` restored in the
  Rust harness, 0.5 s readiness instead of 2 s). All 55 formatting buttons still click and log. The full
  gate has not been rerun with these changes.
- 2026-12-04 CONFIRMED (D222): the editor reshapes the whole note on every layout pass — 10,100 lines in
  855.7 ms cold and 21–34 ms per pass — after `render()` returns, which is why the app's 0.2 ms `build`
  metric never showed it. `REGOLITH_SHAPE_DEBUG=1` logs it. **Open:** a layout memo/incremental layout.
- 2026-12-04 CONFIRMED (D222): one external file change on a 50k-file vault costs 81 ms because
  `IndexImpl::update` relinks the whole vault. **Open:** incremental relinking.
- 2026-12-04 DONE (D223): the formatting toolbar has 7 px uppercase group labels (`HISTORY`, `TEXT`,
  `HEADINGS`, `LISTS`, `TABLE`, `BLOCKS`), 21.6 px buttons (+20%) and 15.6 px icons, at the same 31 px bar
  height so no pane moves. H1–H6 are now distinct, `highlight` is a drawn marker and the SVG block icon is
  a vector curve. The formatting XTEST was remeasured; 55/55 buttons click and log.
- 2026-12-04 CONFIRMED: the 40-minute gate was not hung; killing `cargo xtask verify` killed only cargo and left
  `target/debug/xtask` running its tree. Fixed (D221): every step runs in its own process group with
  `PR_SET_PDEATHSIG`, and xtask's SIGTERM/SIGINT/SIGHUP handler SIGTERMs the active group, waits 2 s, SIGKILLs
  it and exits. Killing a real `verify --headless` mid-build left no cargo, rustc or xtask process.
- 2026-12-04 CONFIRMED: the XTEST suite was 1279 s of the 1530 s warm gate because 70 scenarios ran serially.
  It now runs as four parallel shards with a claimed display each and cost-balanced slices: **368 s**, all 74
  assertions pass (`Logs/20261204-112400`). Round-robin shards measured 450 s; the balance came from dealing
  scenarios longest-first by action count (r = 0.97 with time). A scenario now fails by name after its 240 s
  budget instead of leaving the gate silent. The whole warm gate is now **480 s, OVERALL: PASS** (1547 passed,
  4 pending stubs, 0 real failures, 0 build errors; `Logs/20261204-113313`), down from 1530 s.
- 2026-12-04 OPEN: a cold gate still compiles three feature graphs (~15 min); the ~1 s startup `list_files` on
  118k files; a focused-window frame-rate run on the owner's KDE session; Windows parity for D220.

- 2026-12-03 CONFIRMED: the previous session left three untracked, non-working files from Phase 2:
  `scripts/inventory_buttons.py`, `scripts/test_inventory_buttons.py` and an acceptance test misnamed
  `req_vis_5_*`. The inventory read a `fixtures/button_inventory.json` that does not exist, its Python
  test errored (`KeyError: 'action'`), and the Rust test failed because the script did not exist when it
  ran. `REQ-VIS-5` is the palette requirement, not button coverage. All three were replaced: the
  inventory now derives the 55 formatting buttons and their clicks from the sources, its 5 Python tests
  pass, and `req_qc_1_every_formatting_button_has_a_click` passes as a cargo test.
- 2026-12-03 CONFIRMED: D196's Excalidraw path fix was not exercised in this tree's `target/` cache: the
  cached `icons_generated.rs` still held the owner's `/home/matt/...` paths and cargo considered the
  crate fresh. After `cargo clean -p gpui-excalidraw`, the regenerated file uses
  `concat!(env!("CARGO_MANIFEST_DIR"), ...)` and `cargo check -p regolith-markdown-app-ui --features
  window` exits 0. The fix is real; the "verified on the current tree" claim was not.
- 2026-12-03 CONFIRMED: the documented full block in `AGENTS.md` does **not** include the real-window
  XTEST suite or the Wayland suite, so a green block says nothing about the window. The current HEAD
  (`039b561`) has never had a clean-tree block at all: the last one ran on `6d1c666` with two dirty
  paths, before D196 was committed.
- 2026-12-03 CONFIRMED: the XTEST suite drifted. `scripts/x11_capture.py` declares 72 scenarios; the Rust
  runner passed only 67 to the harness, and five Python-only scenarios (`coords`, `appearance`, `tree`,
  `graph`, `query`) never ran. Two of the 67 (`smoke`, `pdf`) had no assertion. All seven were removed
  or replaced; the Python and Rust lists now match and a coverage script enforces it.
- 2026-12-03 CONFIRMED: decision attribution in the recent entries is not uniformly wrong: D185–D196 are
  marked `(agent)`, and D180–D184 carry direct owner quotes. D145–D184 cite question numbers or item
  numbers whose transcript is not in the repository, so their provenance is **UNVERIFIED**, not proven
  wrong. The rule above now applies to every new entry.
- 2026-12-03 CONFIRMED: `cargo xtask verify --headless` now runs the whole headless matrix and writes
  `verification.md` plus `verification.json`. Result on the working tree: **1533 passed, 6 pending
  stubs, 0 real failures, 0 build errors**; both clippy runs, both checks, architecture, the headless
  screenshots, UI coverage and the Python suites pass. This is explicitly INCOMPLETE without the
  window. The first run through the gate found three real `pdfium_edit` failures (the library was
  present at `/workspace/tmp/lib` but neither the environment nor the test fallback pointed at it) and
  a yanked `pin-project-lite 0.2.17`; the test discovery is now centralized and the crate is updated
  to 0.2.19, after which `cargo deny` reports advisories, bans, licences and sources ok.
- 2026-12-03 owner decisions: D159 stands (no fallback PDF backend; package PDFium instead, D200),
  and the distribution formats are AppImage plus a tarball with PDFium bundled (D201; corrected from
  Flatpak in the same exchange).
- 2026-12-03 CONFIRMED: the full gate passed on a clean tree. `cargo xtask verify` on commit `273a3c2`
  (0 changed paths) reported `overall: PASS`, `complete: true`, and **1534 passed, 6 pending stubs,
  0 real failures, 0 build errors**. Every layer passed: fmt, both clippy runs, both checks, workspace
  tests, test classification, architecture, licences, headless screenshots, UI coverage, packaging,
  Python tests, window build, XTEST (**68/68**) and Wayland (1/1). Report:
  `Logs/20261203-075437/verification.md` and `verification.json`. The six pending stubs are the
  external-resource clauses listed below; they are NOT RUN, not passing.
- 2026-12-03 CONFIRMED: a debug-binary AppImage and tarball were assembled with the real 7.5 MB
  notices and `libpdfium.so`, and each packaged tree opened `pages.pdf` through XTEST with no external
  `REGOLITH_PDFIUM`. These are packaging smoke tests, **not release candidates**: a release build and
  a run on the owner's desktop have not been done, and the owner asked that exporting release
  candidates wait until development/QC is finished.
- 2026-12-03 CONFIRMED: every one of the 34 rows in the six top-level menus is now clicked by a
  real mouse in the XTEST suite: the four missing groups got `menu-edit-rest` (Rename, Insert
  block), `menu-views-rest` (Backlinks, Tags, Tasks, Canvas, Mermaid, Excalidraw, draw.io),
  `menu-note-rest` (Move note to trash, Trash, this week's note), `vault-portal` (Open vault and
  New vault drive the real portal folder chooser), and the print scenario now uses File → Print
  instead of the key. Menu rows log their stable catalog id (`menu item menu.new_tab`) rather than
  English text, so tests no longer break on wording. `scripts/inventory_buttons.py` reads the 34
  rows from `menu_definitions()`, requires each in a named scenario and in a Rust assertion, and
  fails on a new row with no click; the Python coverage tests cover the new checks. All 69
  scenarios were exercised in isolation while building this (edit 11.7 s, views 29.7 s, note
  14.9 s, vault portal 37.2 s, PDF menu find 15.4 s, menu print 22.1 s, all passed).
- 2026-12-03 CONFIRMED: the full gate passed again on the clean tree at `d09ee13` (0 changed paths)
  after the menu-row work: `overall: PASS`, complete, **1534 passed, 6 pending stubs, 0 real failures,
  0 build errors**, XTEST **72/72** and Wayland 1/1; every other layer passed. Report:
  `Logs/20261203-085907/verification.md`. The first attempt failed two XTEST tests for real: a click
  was judged silent before the app had painted (the retry toggled the menu shut) and `ctrl-c` was
  read from the clipboard before the app owned the selection. Both were harness faults, fixed in
  `scripts/x11_capture.py` by re-reading the log and pixels on every attempt and by retrying the
  clipboard read; the assertions were not weakened.
- 2026-12-03 CONFIRMED: every clickable control in `window.rs` (105 of them: header buttons, tabs,
  panes, tree/outline rows, settings rows, the appearance bar, history, trash, attachments, panels,
  templates, properties, the diagram toolbar, canvas, the graph, the PDF viewer and edit bar, the
  image editor's 18 buttons, the image-edit helper, and the merge-conflict bar) is now clicked by a
  named XTEST scenario and leaves a log marker the Rust suite asserts. `scripts/inventory_controls.py`
  reads the ids out of the source, fails on a control with no click or no assertion, and
  `--logs <run>` checks every marker against a real run. Adding that coverage found and fixed two
  real bugs and one unexercised path:
  - the merge-conflict bar's third button ("Save mine as a copy") was pushed off the right edge at
    1280px and could not be clicked at all; the message now wraps and the buttons keep their size.
    A new `conflict` scenario types into a note, writes the file from outside, and clicks all three
    choices; each logs the `ConflictChoice` it carried out.
  - Previous page, Next page and the PDF page-edit action used `visible().start`, which is the
    overscanned first visible page, so on page 2 Previous did nothing and page edits could act on
    page 1. `PdfView::current_page()` now returns the page at the viewport top; a unit test covers it.
  - settings colour token/apply, Load theme file (through the real portal file chooser), the
    attachment pane's Edit image, the diagram source editor and property-row selection were previously
    unobservable (no success log) or unclicked; they now log and are asserted.
- 2026-12-03 CONFIRMED: `cargo xtask verify --list` now prints the steps the gate would run in this
  checkout, with the same flags and preflights, and runs nothing (`crates/xtask/src/verify.rs`,
  `dry`). `AGENTS.md` no longer carries a hand-kept copy of the command block; that copy is why the
  file changed in four of nine commits today and it had already drifted (the old block omitted the
  XTEST and Wayland suites while the gate ran them). `scripts/test_agents_commands.py` fails if the
  block is copied back or the pointer is dropped (D207).
- 2026-12-03 CONFIRMED: the third full gate (clean `6ede3a4`) failed for a real reason and only one: XTEST
  `every_inventoried_control_is_reached_in_its_scenario` looked for `no models configured` in the `ocr`
  scenario. The models are installed here now, so the click worked and logged `ocr read 17 characters`
  instead — the assertion depended on an optional resource being absent. Everything else passed: 16 of 17
  steps, workspace **1537 passed, 5 pending stubs, 0 real failures, 0 build errors**, Wayland 1/1, and the
  new PDFium corpus step on its first gate run. Fixed under D208: `run_ocr` logs `ocr run <path>` before any
  configuration-dependent work and the suite asserts that line; the successful read keeps its own test.
  The numbers above are from the run's console output; its folder `Logs/20261203-105149/` was later pruned by
  `xtask logged` runs, which keep only the newest five. Workstream 0 fixes that retention hole.
- 2026-12-03 CONFIRMED: the fourth full gate passed on the clean tree at `2927ce8` (0 changed paths):
  `overall: PASS`, complete, all 17 steps, **1537 passed, 5 pending stubs, 0 real failures, 0 build
  errors**, XTEST **76/76**, Wayland 1/1. Report and screenshots: `Logs/20261203-112005/` (the durable
  retention rule in D210 now protects it from later development logging).
- 2026-12-03 CONFIRMED: the sixth full gate on the clean tree at `d945b44` (0 changed paths) had
  **1540 passed, 5 pending stubs, 0 real failures, 0 build errors**; 16 of 17 steps passed and XTEST
  ran 73 passed / 1 failed. The failure was `ocr_reads_a_text_fixture_into_a_visible_tab`: the app
  logged `ocr run attachments/hello.png` and the scenario's fixed `wait:12` expired before the result.
  Measured directly, loading the two ONNX models and reading the fixture took 11.2 s, so the test had
  under a second of margin and no code was involved. Fixed with a new `waitlog:MARKER|TIMEOUT` harness
  action that polls the app log for the asserted line (90 s ceiling); the targeted OCR test then passed
  in 19.6 s. Report: `Logs/20261203-151448/verification.md`. (REQ-QC-4, REQ-OCR-1.)
- 2026-12-03 CONFIRMED: the seventh full gate passed on the clean tree at `485f2dc` (0 changed paths):
  `overall: PASS`, complete, all 18 steps, **1540 passed, 4 pending stubs, 0 real failures, 0 build
  errors**, XTEST **74/74**, Wayland 1/1, PDFium corpus 245 files. Report and screenshots:
  `Logs/20261203-155953/verification.md`. This run carried D214–D216: the 110-control inventory, the
  OCR result wait, and the three PDF content fixtures with the retired stub.
- 2026-12-03 CONFIRMED: the final full gate passed on the clean tree at `09b36fb` (0 changed
  paths): `overall: PASS`, complete, all 18 steps, **1540 passed, 4 pending stubs, 0 real
  failures, 0 build errors**, XTEST **74/74**, Wayland 1/1. Report and screenshots:
  `Logs/20261203-182534/verification.md`. This run carries D217 (capture retry), D218 (outline-jump
  layout fix and effect assertions) and D219 (portal start order); the ninth and tenth runs each
  failed one harness step before those fixes.
- 2026-12-03 CONFIRMED: the eighth full gate passed on the clean tree at `2671548` (0 changed
  paths): `overall: PASS`, complete, all 18 steps, **1540 passed, 4 pending stubs, 0 real failures,
  0 build errors**, XTEST **74/74**, Wayland 1/1, PDFium corpus 245 files. Report and screenshots:
  `Logs/20261203-163223/verification.md`. It carries the labelled graph list and map-only preview
  band on top of D214–D216.
- 2026-12-03 CONFIRMED: reviewing the seventh run's captures found an eighteenth defect: the graph
  list still reserved the map's 88 px hover-preview band (a blank gap above the first row), printed the
  degree and linked-note columns without headings, and the rows container reused the List button's
  `graph-list` element id. Fixed: the preview is map-only, the list has a `Note · Links · Linked
  notes` header in muted text, the container id is `graph-list-rows`, and the first row moved from
  y 298 to 240 with the scenario's click. The targeted scenario passed
  (`Logs/20261203-163028/`).
- 2026-12-03 CONFIRMED: the eighth gate's `graph-list-row` captures were stale. The app logged
  `graph list view` and answered the row click, but `list-view.png`, `list-shown.png` and
  `graph-row.png` were byte-identical to the map frame; only the next capture showed the opened note.
  The log assertions passed, so the test did not fail, but the pictures were not evidence of the
  state they named. The harness now re-captures while the log has grown and the picture has not
  changed (5 s ceiling, warning), and `graph_list_rows_are_clickable` requires the list frame to
  differ from the map and the row-click frame from the list. The targeted graph scenarios pass and
  show the labelled list (`Logs/20261203-170633/`). (REQ-QC-4, REQ-GRPH-5.)
- 2026-12-03 CONFIRMED: the ninth gate failed its print test because the private portals raced.
  `xdg-desktop-portal` activated the GTK backend through the session bus before the harness's own
  backend (with `DISPLAY`) had registered; the activated copy logged `Failed to open X11 display`,
  the chooser never mapped, and the scenario typed the path into the app. The harness now starts
  the GTK backend first, waits for `org.freedesktop.impl.portal.desktop.gtk` with `gdbus`, starts
  the front-end and waits for `org.freedesktop.portal.Desktop`; `waitwin:NAME|TIMEOUT` waits for
  the chooser window instead of sleeping. Print, theme and vault portal tests pass when targeted
  (`Logs/20261203-175254/`, `Logs/20261203-175320/`, `Logs/20261203-175342/`); the Python harness
  test lists the new verb so the check does not fail on it. (D219, REQ-QC-4.)
- 2026-12-03 CONFIRMED: two XTEST scenarios asserted the command marker, not the effect.
  `pdf-outline-click` clicked a bookmark for the page already on screen (its descendant now points
  at page 2), and that honest click exposed a real rendering bug: the overscan page above the
  viewport was laid out at y 0, so the header said `Page 2 of 2` while page 1 filled the screen.
  The page stack is now laid out inside the scroll container and shifted up by
  `scroll_top - page_top(visible.start)`, so the container clips the overscan page; the capture shows
  `Page2` with the toolbar intact (`Logs/20261203-171648/`). `keys-more` pressed `ctrl-alt-g` on the
  reopened Untitled tab, where the app refused with "needs an open note"; the scenario now selects
  the note tab and the test requires "local scope around the open note", forbids the refusal, and
  requires a changed frame (`Logs/20261203-171149/`). (REQ-PDF-1, REQ-GRPH-2, REQ-QC-4.)
- 2026-12-03 CONFIRMED: the control inventory had a structural hole. It only saw an `.id()` when the
  `.on_click()` was the next property, so ten real controls were outside REQ-QC-4: the top menu labels,
  overlay rows, all 55 formatting buttons, sidebar file rows, graph nodes, tab titles, canvas cards, the
  unfocused pane, the split divider and the Outline right-click row. The scan now follows the element
  chain to its first `.on_click`/`.on_mouse_down` at the same indentation, which also enumerates C.6's
  press-only surfaces. Inventory: **110 controls, 110 clicked, 0 not run**; checked against a real run,
  every marker is present except the conflict line already fixed at `d945b44`. (REQ-QC-4, C.6.)
- 2026-12-03 CONFIRMED: REQ-PDF-1's missing fixtures are now generated and tested. `math-formulae.pdf`
  (nine equations, mathtext), `cjk.pdf` (Chinese and Japanese; Droid Sans Fallback embedded under
  Apache-2.0) and `large-400-pages.pdf` (400 A4 pages) join the corpus with their generator and font
  notices. PDFium: **245 files, 214 draw, 31 fail with a reason**; the Poppler comparison passes on the
  three at 0.85, 0.68 and 0.93 mean channel difference (limit 5). Hayro's baseline is 215 draw / 30
  fail. The `req_pdf_1` stub is retired, so the pending stubs are **four**. (REQ-PDF-1.)
- 2026-12-03 CONFIRMED: A.2's first surface was tried and reverted, not shipped. Replacing the status
  bar's `div` with `gpui_kit::component::status_bar::StatusBar` (plus `sync_kit_theme`, which maps
  `Palette` into the kit theme) compiles and passes the `appearance-all` XTEST scenario, but the kit
  bar's line box is taller than the hand-built one. The shift moves the note viewport enough to reveal
  the top 8 px of the note's diagram (the black circle + line in `blocks/Rich blocks.md`) at the bottom
  edge, which reads as a stray dark dome (`Logs/20261203-115054/x11-screenshots-appearance-all/00-before.png`,
  x 589–614, y 683–690). The circle is real note content, confirmed against
  `Logs/20261203-112005/20261203-112005/screenshots/blocks__Rich blocks.md.png`; it is not a kit
  rendering bug and not a regression. The status bar is back to its original markup. `sync_kit_theme`
  stays as A.3 groundwork, but no kit component consumes it yet, so it is unvalidated. No control id
  and no XTEST coordinate changed. Next A.2 surface: the Settings page's theme/autosave rows, heights
  pinned to the current measurements.
- 2026-12-03 CONFIRMED (visual baseline, B.3 in progress): the fourth gate's captures show these
  findings; all pre-date the D209 code. Numbered, with evidence:
  1. The Settings tab still shows `Ln 1, Col 1 · 0 bytes` in the status bar; there is no editor open.
     `x11-screenshots-settings-controls/settings-open.png`.
  2. The primary action is a rounded violet pill (fill `#d8c0fd` sampled at 1280×720) while every
     other surface is square, and its violet label on that fill is visibly low contrast; the exact
     ratio is measured in B.2. `x11-screenshots-appearance-all/00-before.png`, x≈1218–1275 y≈72–102.
  3. Judgement call for the owner: the open note's name appears twice — in the app header
     (`Regolith  Rich blocks.md`) and again in the tab. `screenshots/blocks__Rich blocks.md.png`. A
     single-window app may want the header to carry the name, so this is not changed unilaterally.
  4. Block chrome is inconsistent: the chart and diagram cards use rounded corners and drop shadows,
     the HTML block uses a square 1px border. That breaks the flat terminal language. Same screenshot.
  5. The Settings page's vault/log paths wrap across 3–4 full-width lines and dominate the page; the
     page overflows at 720p with no visible scrollbar or continuation cue.
     `x11-screenshots-settings-controls/settings-open.png` and `settings-scrolled.png`.
  6. Judgement call for the owner: the appearance bar and the 55-icon formatting row are extremely
     dense; swatches and labels are small targets. Functionally clicked, visually hard to scan.
     `x11-screenshots-appearance-all/appearance-open.png`.
- 2026-12-03 CONFIRMED at the crate level, real-window pass in flight (D213 implementation): the app is
  dark only. `crates/app-model/src/theme.rs` ships one `dark` theme of kind `HighContrast` with the
  crimson palette and refuses a `light` token file; `validate` holds text/muted/link/error to 7:1 and
  accent/border/focus to 3:1. The mode, contrast and per-colour controls and the `ToggleTheme` action
  are gone; the Appearance bar is a read-only summary with a Settings shortcut, and Settings keeps
  theme-file load/reset, autosave and retention. Save is a square deep-red fill with cream text
  (11.16:1); menus are square without shadows; charts use a crimson ramp; long paths are elided on one
  line; an empty search no longer prints each path twice. Passing here: app-model 12 + 29,
  app-ui lib **150**, app-ui acceptance **115**, blocks 108 + 46. The full real-window suite passed
  **74/74** on the dark build (`Logs/20261203-125419/`). The visual pass then fixed more: the graph's
  clipped outline (hidden on a graph tab; header clicks re-measured +56 px), invisible `currentColor`
  SVG attachments, the debug tool name in the image editor, the status bar naming every non-editor
  surface, destructive menu rows in the error colour, PDF page edges, readable placeholders and the
  one-line restore label. The full gate is running; this bullet is not yet a gate result.
- OPEN: visual-regression goldens, release-mode gating of the stubs, the four external resources, a
  real window run on the owner's desktop, and the architecture recommendations below. Anything not
  marked CONFIRMED above is still NOT RUN. (The structural inventory now covers every clickable and
  press-only control in `window.rs`, including the split divider, tab title, canvas card, unfocused
  pane and Outline right-click row; see D214.)

## Approved plan 2026-12-03 (D209): finish the GUI

Scope: every item still open, ordered so each step is verifiable and a green gate always means something. A box is
ticked only with the command and output or the screenshot that proves it. Anything that needs the owner's desktop
says so instead of being claimed.

### Workstream 0 — make the verification record survive (do first)

The third gate's evidence folder was pruned by later `xtask logged` runs (only the newest five run folders are kept,
and the `.active` marker protects a folder only while the gate is running). The numbers survive in `CHANGELOG.md`, the
screenshots and `verification.md` do not.

- [x] 0.1 `prune_old_runs` never deletes a folder that contains `verification.md`; verification runs are capped
  separately (newest three), so a release record cannot be evicted by development logging.
- [x] 0.2 A unit test proves a verification folder survives five later `xtask logged` runs, and a dev folder does not.
- [ ] 0.3 The next full gate writes the durable record; `HANDOFF.md` and `CHANGELOG.md` cite the surviving folder.

### Workstream A — the component/token layer on GPUI (D209, owner-approved)

Reasons and evidence are in `CHANGELOG.md` under D209. In short: stay on GPUI + zorite; adopt `gpui-component` instead
of hand-building 60 components; `gpui-component` 0.12 needs `gpui-pre =0.3.15`, we pin `=0.3.9`, so the GPUI family
must move together.

**Upstream facts checked 2026-12-03 (before this plan was accepted):**

- **Correction to the first draft of this plan:** there *is* a drop-in component release. `gpui-kit` and
  `gpui-component` **0.7.3** pin `gpui-pre =0.3.9` — the exact snapshot this tree runs — and `Cargo.lock` already
  contains `gpui-component 0.7.3`, `gpui-base 0.7.3` and `gpui-kit 0.7.3` (pulled in by `gpui-excalidraw`). The
  component library is therefore **already available** through the existing `gpui-kit 0.7` dependency; no GPUI
  bump is needed to start. Sources: <https://crates.io/api/v1/crates/gpui-component/0.7.3/dependencies> and
  `Cargo.lock`.
- Newer releases move the pin: 0.8.1 needs `=0.3.10`, 0.9.1 needs `=0.3.12`, 0.12.0 needs `=0.3.15` (2026-11-30).
  `gpui-kit` 0.12 re-exports GPUI, base, component and assets and defaults to the `gpui-pre` backend; moving to it
  is a separate, optional upgrade (A.8), not a prerequisite.
- `gpui-excalidraw` 0.1.9 (MIT, 2026-10-25) depends on `gpui-kit ^0.7`; it already works with the 0.7.3 layer this
  plan starts on. It only becomes a blocker if A.8 moves to `gpui-kit 0.12`, at which point the vendored copy at
  `third_party/gpui-excalidraw-0.1.9-regolith` must be bumped and fixed.
- GPUI Kit 0.12 documents the APIs this plan relies on: semantic theme tokens and `Theme::update`, bundled-font
  registration, AccessKit roles/names/states/actions, `ElementSnapshot` UI tests and `a11y_synthetic_children` for
  custom text nodes. Sources: <https://gpui-kit.com/docs/accessibility>, <https://gpui-kit.com/docs/fonts>,
  <https://gpui-kit.com/docs/style>. A.3 and A.5 are therefore implementable with documented calls, not guesses.
- `ocrs` is **Latin-only by design** and its README says more languages are planned (issue #8); there is no published
  accented/multilingual model. `req_ocr_2` is therefore blocked upstream, not merely missing a download. Sources:
  <https://github.com/robertknight/ocrs#language-support>, <https://github.com/robertknight/ocrs/issues/247>.
- Slint's current release is 1.19.1 (2026-11-24), GPLv3 option, but its `TextEdit` remains a plain multi-line field
  (<https://docs.rs/crate/slint/latest>, <https://docs.slint.dev/latest/docs/slint/reference/std-widgets/views/textedit/>).
  D209 stands: no framework move.
- The PDF.js test corpus is Apache-2.0 and is a viable source for the missing math/CJK/large fixtures
  (<https://github.com/mozilla/pdf.js/tree/master/test/pdfs>); each chosen file must be opened and checked before it
  is committed, and its provenance recorded.

- [x] A.1 Confirm the layer is present: `gpui-kit 0.7.3` / `gpui-component 0.7.3` are already in `Cargo.lock`,
  pinned to `gpui-pre 0.3.9`. The 2026-12-03 docs check above established this; no bump is needed to start. A.8 is the
  optional move to 0.12.
- [ ] A.2 First real surface: use `gpui_kit::component` primitives with Regolith tokens for one complete surface —
  start with the status bar and one settings group, not a wholesale replacement — and capture it in the real window.
  Acceptance: the XTEST settings tests still pass, the screenshot shows the Regolith look (not the library's default),
  and no control id changed without `scripts/inventory_controls.py` being updated.
  **Status-bar trial 2026-12-03: reverted.** The kit bar is one line box taller and exposes the clipped note diagram at
  the viewport edge; the audit entry above has the evidence. Continue with the Settings theme/autosave rows, pinning
  every height to the values the current XTEST coordinates were measured against, then re-derive those coordinates if
  the row height must change.
- [ ] A.2b Only after A.2: move the rest of the Settings page and the appearance bar onto the layer.
- [ ] A.3 Token layer: one `Theme` value (colour tokens, spacing, radius, type scale, motion) mapped into gpui-kit's
  theme; CommitMono applied; AA/AAA contrast tests kept; no hard-coded colours in `window.rs`.
  **Started 2026-12-03:** `sync_kit_theme` in `window.rs` maps the `Palette` fields the app has (background, surface,
  text, muted, accent, border, link, error, status/title/tab) into kit `ThemeColor` and sets CommitMono. It runs at
  startup and on every theme change, but no kit component renders on it yet, so it is unvalidated. Extend it to the
  spacing/radius/type scale only when A.2's first component consumes them.
- [ ] A.4 Migrate the remaining surfaces in descending risk, each behind its existing XTEST scenario: shell/menu bar,
  toolbars, settings rows, panels and lists, dialogs/overlays, PDF/image/graph toolbars, status bar.
- [ ] A.5 Accessibility: every control's label and role through the layer; `text!` for every visible string that must
  be read; a test that a button exposes a label. The editor's text tree stays a separate item (A.6) and is never
  claimed as done by this.
- [ ] A.6 Finish `editor-ui` as the real seam: paint model, IME bridge, accessibility tree (it currently exports only
  `syntax_style`, 43 lines). This is what makes the engine replaceable and is required for screen-reader text (ZG2).
- [ ] A.7 Delete the hand-built duplicates the layer replaces; update `scripts/inventory_controls.py` and the 105-control
  mapping; the gate must stay green.
- [ ] A.8 Optional upgrade, only if a documented need appears: move GPUI, kit and component to the 0.3.15/0.12 set,
  including the vendored Excalidraw editor; record the API breaks and run the whole gate. It is not required for the
  layer, the visual review or accessibility, because 0.7.3 already documents AccessKit, test snapshots and theme
  tokens (<https://gpui-kit.com/versions/v0.7.3/docs/accessibility>, <https://gpui-kit.com/versions/v0.7.3/component/theme>).

### Workstream B — full visual review of the GUI

- [ ] B.1 Capture matrix: every surface (note, tabs/split, menus, command palette, search, graph, PDF viewer and edit
  bar, image editor, settings, appearance, history, trash, attachments, backlinks/tags/tasks, properties, templates,
  canvas, bases, mermaid/excalidraw/drawio, conflict bar, print, empty state) at 1280x720 and 1920x1080, in dark, light
  and high contrast; deterministic startup; contact sheets so a whole group can be judged at once.
- [ ] B.2 Written checklist per surface: alignment to the spacing grid, hierarchy, truncation/overflow, contrast (AA
  measured, not eyeballed), hover/focus/disabled/selected states, empty/error/loading states, icon consistency, density,
  and the D181 terminal visual language.
- [ ] B.3 Review every surface and log numbered defects with the screenshot path and, where a click is involved, the
  control id. Fix the clearly wrong ones in the same pass (the owner's standing order); list the judgement calls for the
  owner instead of deciding them. **First pass 2026-12-03:** six numbered findings — four clear defects
  (status-bar context on Settings, the Save pill, inconsistent block chrome, wrapped Settings paths) and two judgement
  calls (the duplicated filename, the dense bar/toolbar) — are in the session audit list at the top of this file. Four
  are fixed under D213 (status-bar context, Save pill, block chrome/no menu shadows, wrapped paths); the two judgement
  calls stay. A seventh finding, the graph list view clipping its header and squeezing the outline, is logged for D155
  because fixing it moves every measured graph coordinate. `docs/contributor/visual-review.md` now carries the first
  pass and the resolution list; it is not the final matrix (B.5).
- [x] B.4 `docs/contributor/visual-review.md`: one verdict per surface, the defect list and its resolution, and what is
  left for D155. Goldens are added only after a surface passes, so the current defects are not frozen in.
  Twenty-one findings are recorded with captures and fixes; the D155 items are listed at the end.
- [x] B.5 Re-run the matrix after the fixes and attach the final contact sheets. The final gate re-ran the
  headless and XTEST captures on `09b36fb` (`Logs/20261203-182534/`).

### Workstream C — the remaining code and fixture gaps

- [ ] C.1 `req_img_4`: add the image editor's text annotation (bundle a font, draw, select, move) and make Replace take
  a snapshot; golden image and an XTEST click through `inventory_controls.py`; retire the stub when both exist.
- [ ] C.2 `req_ocr_2`: upstream `ocrs` is Latin-only with no accented model; there is nothing to download. Options, in
  order: (a) keep the stub and say so in the release notes until upstream ships a model (no code risk), (b) train a
  model with `ocrs-models` (dataset and training time, needs a decision), (c) add a second OCR engine for accented
  languages (new dependency and licence). The plan is (a) today, with (b)/(c) put to the owner. English stays exact.
- [x] C.3 `req_pdf_1`: three generated fixtures now cover math, CJK and a large document:
  `math-formulae.pdf`, `cjk.pdf` (Droid Sans Fallback embedded under Apache-2.0) and
  `large-400-pages.pdf`, with `fixtures/pdf-corpus/generate-content-fixtures.py` and `FONT-NOTICES.txt`
  as provenance. PDFium draws all three (245 files, 214 draw, 31 fail with a reason) and the Poppler
  comparison passes at 0.85, 0.68 and 0.93 mean channel difference; the hayro baseline is 215/30. The
  `req_pdf_1` stub is deleted. (D215.)
- [x] C.4 `scripts/check_duplicates.py` reports legal `const _: () = assert!(...)` as duplicates (3 false positives:
  `crates/vcs/src/git.rs:66-67`, `crates/workspace/src/instance.rs:465-473`). Fix it to skip `_` names, add tests, and
  make it a gate step so P2 is enforced.
- [x] C.5 `cargo xtask verify --release`: treats every stub as a failure and runs `scripts/check_tree_clean.py`, so a
  release cannot be cut from a dirty tree or with unverified clauses. Use it for packaging, not for development.
- [x] C.6 Press-only surfaces are inventoried. The scan follows the element chain to its first
  `.on_click`/`.on_mouse_down`, so the split divider, tab title, canvas card, unfocused pane and Outline
  right-click row are enumerated with their scenarios and asserted markers; the count went from 100 to
  **110 controls**. (D214.)
- [ ] C.7 The guidance-image redesign's remaining surfaces (search field, sidebar navigation sections,
  backlinks/metadata tabs): **investigated 2026-12-03.** The current state is written up in
  `docs/contributor/visual-review.md` under D155, with one capture per surface: the search field is a
  plain input with no icon/scope/hint, the sidebar has no section headings, Backlinks keeps raw
  `[[wikilink]]` text in its snippet, and frontmatter is a text block rather than metadata chips. Each
  is a design choice, not a clear defect, so they are put to the owner with the screenshots instead of
  guessed.

### Workstream D — verification and records

- [x] D.1 `cargo xtask verify` green on a clean tree, complete (window + Wayland), with the durable folder from 0.3.
  Final run on `09b36fb`: `overall: PASS`, 1540 passed, 4 pending stubs, XTEST 74/74, Wayland 1/1
  (`Logs/20261203-182534/verification.md`).
- [x] D.2 Update `HANDOFF.md`, `README.md`, `docs/contributor/feature_inventory.md` and
  `docs/contributor/verification.md` with the real numbers, the five-to-four stub count, and the layer's state.
  Done on 2026-12-03; the live sections now say four stubs and name `req_pdf_1` as retired.
- [x] D.3 Decisions recorded: D209 (layer, owner-approved), D210 (durable gate record and `--release` gate), D211
  (P2 duplicate check), D212 (0.7.3 layer, no GPUI bump), D213 (dark-only visual contract), D214 (press-surface
  inventory), D215 (PDF content fixtures, `req_pdf_1` retired), D216 (OCR result wait), D217 (XTEST
  capture retry) and D218 (outline jump and local-graph effect assertions) and D219 (portal start
  order and chooser wait) are in `CHANGELOG.md`.
  The image-annotation change (C.1, `req_img_4`) has not landed, so nothing is recorded for it yet.

### Workstream E — owner-only, cannot be done here

- [ ] E.1 D155 whole-app visual review and sign-off (the only review gate).
- [ ] E.2 Graph legibility sign-off (feature inventory item 3).
- [ ] E.3 Windows 11 runtime: AF_UNIX handoff, Git CLI, UNC/mapped/reparse roots, mixed-scale monitors, IME
  (`req_vlt_8`, `req_win_11`).
- [ ] E.4 Package install/uninstall on real package managers; AppImage and tarball export only after E.1 and the owner
  says development is finished (D198, D201).
- [ ] E.5 14-day daily-driver review; release-mode performance budgets on the reference machine.
- [ ] E.6 Decision provenance D145-D184, and hosted CI (deferred by D146).

### Order

0 -> A.1/A.2 (decision point) -> B.1 with A.3-A.5 running alongside -> C.4/C.5 (small, protect the gate) -> B.2-B.5 ->
C.1/C.6/C.7 -> C.2/C.3 (external resources) -> D -> E. A full gate runs after each workstream that changes code; the
final one is D.1.

### Revised automation plan (2026-12-03, replaces the manual phases below)

The 2026-11-27 phases assumed an agent would measure coordinates, click around and curate evidence by
hand. That is replaced by layers that a single command runs. The old phases stay below as history.

| Layer | What it proves | Where | Gate |
|---|---|---|---|
| L1 unit / pure | logic, parsers, state machines | `cargo test --workspace` | failures fail |
| L2 headless acceptance | contracts, files on disk, window-independent wiring | `crates/*/tests/acceptance*.rs`, `scripts/` | failures fail |
| L3 headless rendering | the app draws the real surfaces, no compositor | `tests/screenshots.rs` | failures fail |
| L4 real window | actual mouse/keyboard hit-testing and app-log effects | `tests/x11_capture.rs`, `tests/wayland_capture.rs` | failures fail |
| L5 external | accented OCR, text annotation and Replace snapshot, Windows filesystems and mixed DPI | four pending stubs | BLOCKED, never silently skipped |

**Done in this session**

1. `cargo xtask verify` (REQ-QC-3) runs L1–L4 in one `Logs/<run>/`, writes `verification.md` and
   `verification.json`, and gates on `test_summary.py` for the deliberate stubs (four today).
2. `scripts/check_ui_coverage.py` (REQ-QC-2) makes scenario drift and unclicked formatting buttons a
   build failure, not a review note.
3. The formatting row's 55 buttons are tied to measured clicks and log assertions (REQ-QC-1).
4. Packaging is executable, not just written: `gen_notices.py` now survives concurrent lookups of
   one URL (unique temp files), and `appimage.sh` puts the desktop entry at the AppDir root, which
   `appimagetool` requires. A debug-binary AppImage and tarball were built with the real 7.5 MB
   notices; both packaged trees opened `pages.pdf` through XTEST with no external
   `REGOLITH_PDFIUM`, proving the bundled library is found. A release build and the owner's desktop
   are still untested.
5. The second full window run exposed three assertions that were not reliable: a month name baked
   into `menu-rows-more`, the oldest test reading filenames from a deleted scenario, and a harness
   retry that toggled an open menu shut. All three are fixed; the click retry now requires both the
   log and the pixels around the pointer to be unchanged.
6. The third full window run passed on the clean tree: `cargo xtask verify` on `273a3c2` reported
   `overall: PASS`, complete, 1534 passed / 6 pending stubs / 0 real failures / 0 build errors,
   XTEST 68/68 and Wayland 1/1 (`Logs/20261203-075437/`). The gate is now the release gate.
7. Every top-menu row is now a measured click, not a per-scenario note: 34 rows, including the two
   Vault rows through the real portal folder chooser and File → Print through the same portal. A
   static inventory reads the rows from `menu_definitions()` and fails the build if a new row has
   no click or no Rust assertion. Menu rows log their catalog ids, so wording changes no longer
   break tests.
8. Every clickable control in the window is now tied to a real click by `scripts/inventory_controls.py`
   (REQ-QC-4): 105 ids from `window.rs` and the image toolbar's helper call sites, each with a named
   scenario and an asserted log marker, and `--logs <run>` checks the markers against a real run.
   Coverage was extended where it was missing (colour tokens and Apply colour, Load theme file through
   the portal, Edit image, the diagram source editor, property rows, the merge-conflict bar). Doing
   this found three real problems: the conflict bar pushed its third button off-screen at 1280px;
   Previous page / Next page / page edits used the overscanned first visible page; and several
   actions had no success log, so nothing could prove they ran. All three are fixed.

**Still open, in order**

1. ~~Run the full gate on a clean tree and fix every real failure it reports.~~ Done 2026-12-03:
   `cargo xtask verify` passed on `273a3c2` (1534 passed, 6 stubs, 0 real failures, 0 build errors;
   XTEST 68/68, Wayland 1/1). The six stubs stay NOT RUN because their resources are external.
2. ~~Extend the structural inventory beyond the formatting row and the six top-level menus.~~ Done
   2026-12-03: every clickable control is inventoried and clicked (`scripts/inventory_controls.py`).
   The remaining surface is drag-only (the split divider) and is asserted by screenshot in
   `divider-drag`.
3. Make the six external stubs executable where the owner can supply the resources, and keep them
   BLOCKED (not passing) everywhere else.
4. Finish the packages on the owner's machine: build release, run `gen_icons.py` and
   `gen_notices.py`, then `appimage.sh` and `tarball.sh`. Both formats are assembled and smoke-tested
   here with a debug binary; `appimagetool` is not installed in the container, so the AppImage was
   built with the downloaded continuous tool and `APPIMAGE_EXTRACT_AND_RUN=1`. **Do not export
   release candidates until the owner says development/QC is finished.**
5. Add visual regression on the captures that matter (a curated golden per surface with a tolerance;
   the current tests check that a PNG is not blank, which is weaker).

**Recommended architecture changes (for stability and maintainability)**

- **One command registry.** Today `FORMAT_BUTTONS`, the menus, the palette, the PDF toolbar and the
  shortcuts each carry their own id/handler table. Make one registry own id, label, icon, key binding,
  enabled predicate and handler; render all surfaces from it. The static inventory then derives from
  the registry instead of a hand-kept list, and a command cannot be reachable in one surface and
  missing in another.
- **Runtime control manifest instead of measured coordinates.** Have each render register
  `(control id, rectangle, enabled)` in a test-only map, exposed over the existing private Unix socket
  when a test mode is on. The harness reads the rectangle and clicks its centre with XTEST. Layout
  changes can no longer silently move a click onto another control, and every visible control can be
  enumerated at run time. This is the single largest maintainability win for the GUI suite.
- **Split `crates/app-ui/src/window.rs`.** It is over 13,000 lines and mixes menu, toolbar, panels,
  PDF, graph, tabs and dispatch. Extract feature modules with their own tests; do it after the registry
  and manifest, so the move is mechanical.
- **Fixed test clock.** Daily/weekly/monthly/date tests currently parse today's date. A test-only clock
  makes exact filenames and labels assertable and removes midnight flakiness.
- **Release mode for the gate.** `cargo xtask verify --release` should treat the six pending stubs as a
  failure, so a release cannot be cut while externally unverified clauses remain.

**Decision provenance rule (2026-12-03)**

Every `CHANGELOG.md` decision says `(owner, date)` only with an exact quote or a source the owner can
re-read; everything else says `(agent, date)`. Record owner orders in `progress.md` with the quote, and
never infer that a decision was the owner's from the fact that it was implemented. D145–D184 are
**UNVERIFIED provenance** because the transcript is not in the repository; D185–D196 are agent
decisions and are labelled correctly. If the owner says a labelled decision is wrong, change the label
and say why in the same entry.

## Owner order 2026-11-27 (historical — retained for the record)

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

Run the full block through `cargo xtask logged` with one `REGOLITH_RUN`, after `cargo fmt --all` and a
commit, so every log records the same commit and `dirty: 0`. (Superseded 2026-12-03: `cargo xtask verify` is the
gate and `cargo xtask verify --list` prints its steps, D207.) The gate is: both clippy runs, both checks,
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
3. **Four pending stubs**: `req_ocr_2` (accented French/German; needs a multilingual model), `req_img_4` (a text
   annotation tool and Replace taking a snapshot; the other tools have goldens), `req_vlt_8` (a sanitized real vault),
   `req_win_11` (Windows 11 and mixed-scale monitors). The OCR and golden tests print `NOT RUN` only when the
   optional resource is absent — a skip, never a pass. `req_pdf_1` was retired on 2026-12-03 with the generated math,
   CJK and 400-page fixtures (D215).
4. **Hosted CI** — deferred by the owner under D146 until after release.
5. **Real-desktop IME, scale and mixed-DPI** checks.
6. **Package install/uninstall** verification.
7. **14-day daily-driver review.**
8. **Release-mode performance budgets** on the reference machine.
9. **The rest of the guidance-image redesign** (search field, sidebar navigation sections, backlinks/metadata
   tabs, metadata chips). The toolbar row is D192; the other surfaces still need their own decisions and
   re-derived XTEST coordinates.

## 2026-12-04 — D220: the window measures itself

**Owner's report:** the app ran at about 1 fps on the owner's desktop; the run was `cargo run --bin regolith`
(a dev build), with the repository itself as the vault (118k files including `target/` and `Logs/`), and the app
log contained only `perf vault ready` and `perf safety vault scan` — nothing about frames, input, memory, actions
or tooltips.

**Done:**
- `crates/app-ui/src/perf.rs`: frame pacing (`FrameStats`), hover show/hide trace (`HoverTrace`), per-action timer
  (`ActionTimer`), RSS from `/proc/self/status` (Linux; other platforms omit it). Unit tests and the acceptance test
  `req_perf_2_the_window_records_frames_input_memory_and_tooltip_times`.
- Window wiring: `perf window` every 10 s (frames, active-time fps, build avg/max, gap max, input max, slow frames,
  budget, RSS), `perf frame N` per slow frame, `perf first frame after N ms`, `perf action …` per command/save/open/
  edit, `perf tooltip show/hide`, and `perf file list`/`perf tree`/`perf watch`/`perf tick`.
- Fixes the lines found: (1) the app's own log folder is excluded from the OS watcher — with `Logs/` inside the
  vault, every log line re-listed the vault and rebuilt the tree (102 ms/keystroke vs 44 ms with logs outside);
  (2) a file change updates the file list in place instead of calling `list_files` (an 800–1000 ms walk on 118k
  files that ran on every autosave); (3) the note's headings are parsed once per document version; (4) dev profile
  now `opt-level = 1` with dependencies at `opt-level = 3` so a dev build is usable.

**Evidence (debug binary, headless sway, repository as vault, logs in the vault):** 55/55 characters at
44.4 ms/char (wtype's 40 ms cadence), 40.4 fps while drawing, build avg 1.6 ms, max 129 ms (first frame),
input→frame max 0 ms; idle windows report `0 frames`. X11 XTEST on all 55 formatting buttons: 55 tooltip shows at
504–517 ms and hides at 410–424 ms after the pointer left; 55 `action command …` records. Logs:
`Logs/20261204-021522/` and `/workspace/tmp/x11-format/app-log/`.

**Still open (owner work / next sessions):** first frame builds the tree in ~129 ms and startup `list_files`
takes ~1 s on 118k files; RSS grew 610→615 MB over ~20 s idle; the 1 fps on the owner's KDE session is not
reproduced here — the next `perf window`/`perf frame` lines from that session will localize it (build vs present);
Windows parity for the instrumentation; the full `cargo xtask verify` gate was not run for this change (the
targeted app-ui tests, clippy and architecture check pass).
