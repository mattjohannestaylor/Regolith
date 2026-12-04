# PROGRESS — plan to finish Regolith on Linux

This file holds **only unfinished work and the orders driving it**. Completed work, decisions and
measurements live in `CHANGELOG.md`; do not copy them back here. A finished item is deleted from this
file when its `CHANGELOG.md` entry lands.

**Platform scope:** Linux only (Fedora 44 KDE, Wayland and X11, the reference machine). Windows and
macOS work is listed in §5 as blocked so it is not silently dropped; the owner's order is Linux first.
macOS is not a supported platform (D107).

## Owner orders in force

**2026-12-03 (audit and one-command verification):**

> "basically check their work"; "we want a test suite we don't have to rely on you manually exercising.
> We should have it run ONCE and check every bit of functionality to validate the app"; "feel free to
> recommend architectural changes"; "the entire codebase is within your scope today including the gpu
> access and run authority"; "if something is clearly wrong i dont need to decide on it"; "only ask me
> for major architectural input or decisions without a clear correct choice". Do not assume decision
> attribution is correct: owner decisions need a quote and date, agent decisions say `(agent)`.

**2026-12-04 (performance; D220, D222):**

> "it's a 200 megabyte lean rust application it ABSOLUTELY DOES NOT NEED --RELEASE to run well on a mid
> range gaming pc"; "all actions need a record and a latency measurement"; "we shouldn't have to
> decrease the test coverage… why isn't this shit blazingly fast?"; "This should be milliseconds per
> task here"; "You missed entire per-line rebuilds so were definitely missing something else"; "Dont
> compromise test coverage yes the functionality is time limited" (70 scenarios / 74 assertions stay).

**2026-12-04 (D224):**

> "why not fix everything then run it... Finish the work."

**2026-12-04 (this plan):**

> "list the unfinished work and create a plan in progress.md to finish it all" — "for the linux buid".

The order below is the order of work. No item is closed by a document edit; each needs its test or
measurement, and the gate runs once after a phase, not after every step.

## Where the build stands

- Last full gate: `Logs/20261204-133946/verification.md` — **PASS, 269.1 s**, 1553 passed, 4 pending
  stubs, 0 real failures, 0 build errors; XTEST 190.8 s, Wayland 15.9 s, headless screenshots 21.6 s.
- App actions: 204 actions, median 0.1 ms, p95 3.4 ms; 97–104 fps while painting. 50k-file vault ready
  in 96–131 ms; RSS 347 MB.
- Harness: 70 scenarios / 74 assertions, `--pace 0.25`, per-scenario `timings.json`; every scenario and
  every clickable control passes `check_ui_coverage.py` and `inventory_controls.py`.
- These are the floors. Nothing above may regress while closing the items below.

## 1. Performance: the two measured costs, and dev-build speed

The point of the whole exercise: full speed from a `cargo run` build, not `--release`.

### 1.1 Editor layout: one full shape per edit, not four

**Evidence (CONFIRMED).** GPUI calls `EditorElement::request_layout`'s measure closure four times per
edit — widths `None`, `0 px`, `732 px`, `712 px` — and the closure runs `shape_document` over the whole
note each time (`crates/editor-engine/src/element.rs:118`, `shape_document` at `:2741`). Measured on a
10,000-line note with `REGOLITH_SHAPE_DEBUG=1`: 24.2 ms at `None`, 24.2 ms at `0 px`, 14.1 ms and
14.6 ms at the two definite widths on the first frame, settling to ~6–7 ms each once caches are warm.
That is up to ~24 ms per keystroke in a dev build at 10k lines; ~2.4 ms at 1,000 lines. The work runs
after `render()` returns, so the app's own `build avg` frame metric never saw it (D222).

**Work.**

- [ ] 1.1a Do not shape on the intrinsic probes. `available.width` of `MinContent`/`MaxContent` or a
  definite width of zero cannot change the painted layout: the element's own width is `relative(1.)`, so
  it comes from the parent, and prepaint always shapes at the real bounds width. Answer those passes
  with the previous measured size (`known`) and leave `ShapeMemo` untouched.
- [ ] 1.1b Add a per-editor shaped-document memo keyed by `(content_gen, wrap_width, caret_row,
  selection, font_size, band, folded headings, diagnostics generation)`. A repeat of the same key
  (hover, selection repaint, the two definite passes at the same width) returns the previous
  `ShapedDoc` instead of re-walking every line. Async raster arrival (image, math, mermaid, embed) must
  bump the key so a new bitmap still reflows its lines — do not cache past that.
- [ ] 1.1c Make the prepaint memo hit: prepaint drops the measure's `ShapeMemo` when its width differs
  by even one pixel (`element.rs:355`), which is a fifth full pass per frame. Confirm the final measure
  pass and `bounds.size.width` agree; if the 732/712 pair is padding plus a scrollbar, shape only at the
  width the element will actually paint at.
- Test first: an editor-engine test that a second measure with identical inputs does not reshape (a
  counter through `REGOLITH_SHAPE_DEBUG` output or a test-only shape count), and that a raster
  generation bump does. Measure with `/workspace/tmp/perfprobe.py` at 1k / 5k / 10k lines.
- **Done when:** an edit costs at most one full-document shape; typing at 10k lines stays under 8 ms per
  keystroke in a dev build; the headless capture and the editor XTEST scenarios are pixel-identical.

### 1.2 Dev-build code generation

**Evidence (CONFIRMED).** Root `Cargo.toml`: `[profile.dev] opt-level = 1` and
`[profile.dev.package."*"] opt-level = 3`. Dependencies are optimized; the workspace's own hot crates —
`editor-engine` (line shaping, layout), `markdown-syntax` (run building), `index` (scan) — are not.

- [ ] 1.2a Raise `opt-level` for the hot workspace crates only, leaving the rest at 1 for debuggability
  (start: `[profile.dev.package.regolith-markdown-editor-engine]` and
  `[profile.dev.package.regolith-markdown-syntax]`). Measure 1.1's probe before and after; keep it only
  if it buys real milliseconds.
- **Done when:** the 10k-line typing probe meets the 60 fps budget from a plain `cargo build`, with no
  `--release` anywhere in the story.

### 1.3 Kill the one real gate flake

- [ ] `req_off_1_a_failed_clone_into_an_existing_empty_directory_leaves_it_empty` failed once with
  `Io("Text file busy (os error 26)")` and passed alone: a forked child inherits a just-written fixture
  script's fd (ETXTBSY). Write fixture scripts to a temporary name and `rename` them into place, or retry
  the spawn on ETXTBSY, in `crates/vcs/tests/offline.rs`'s `marker_program`. Run the offline suite twice.
- **Done when:** the offline suite passes repeatedly with no ETXTBSY retry observed.

### 1.4 Benchmarks and budgets on this machine

- [ ] Run the `REGOLITH_BENCH=1` set in release and record the numbers: REQ-ED-9 search, quick switcher,
  index build and file change (50k notes, `crates/index/tests/acceptance.rs`), REQ-ED-9 git status
  (`crates/vcs/tests/acceptance.rs`), REQ-ED-14 (`crates/editor-core/tests/acceptance.rs`). These are the
  budgets the withdrawn stubs (D176/D152) replaced with measurements; they still have to be run.
- [ ] Re-run the 118k-file startup `list_files` figure and the 50k-file external-change figure after
  1.1/1.2 and the D224 index change, so the CHANGELOG's D221 "still open" claims are answered with
  numbers.
- **Done when:** every benchmark in the set has a number on this machine and a pass/fail against the
  section 7.5 budget it names.

## 2. Close the Linux-reachable feature gaps

### 2.1 `req_img_4`: image text annotation and Replace snapshot

- [ ] Draw text on an image with the bundled outline font (place, select, move, style), add the golden
  image beside `tests/golden/img/editor_annotations_v2.png`, and make Replace write a snapshot before it
  overwrites. Add the XTEST click that exercises it and retire the stub in
  `crates/media/tests/acceptance_pending.rs` (three deliberate stubs remain).
- **Done when:** the golden matches with `CI=1`, the window scenario passes, and the stub is deleted.

### 2.2 Component token layer (D209; owner-approved)

- [ ] A.2 First real surface on `gpui_kit::component` with Regolith tokens: one Settings group, never a
  wholesale replacement (the status-bar trial was reverted for being one line too tall and clipping a
  diagram). Acceptance: the settings XTESTs still pass, the capture shows the Regolith look, no control
  id changes without `scripts/inventory_controls.py`.
- [ ] A.2b Only after A.2: the rest of Settings and the appearance bar.
- [ ] A.3 One `Theme` (colour, spacing, radius, type scale, motion) mapped into gpui-kit; CommitMono;
  contrast tests kept; no hard-coded colours in `window.rs`. `sync_kit_theme` exists but no kit component
  consumes it yet.
- [ ] A.4 Migrate the remaining surfaces in descending risk, each behind its XTEST scenario.
- [ ] A.5 Accessibility: label and role through the layer; every visible string read; a test that a
  button exposes its label. The editor text tree stays A.6.
- [ ] A.6 Finish `editor-ui` as the real seam (paint model, IME bridge, accessibility tree).
- [ ] A.7 Delete the hand-built duplicates the layer replaces; update the control inventory; gate green.
- [ ] A.8 Optional GPUI/kit 0.12 upgrade, only if a documented need appears.

### 2.3 Visual review and guidance images

Source and findings: `docs/contributor/visual-review.md`. D155 sign-off is the owner's (§5).

- [ ] B.1 Capture matrix: every surface at 1280x720 and 1920x1080, deterministic startup, contact sheets.
- [ ] B.2 Written checklist per surface: grid, hierarchy, truncation, AA contrast, states, icon
  consistency, density, the D181 visual language.
- [ ] B.3 Review every surface, log numbered defects with capture paths and control ids, fix the clear
  ones, list the judgement calls (graph label collisions at high zoom, Excalidraw chrome contrast
  1.26:1) for the owner.
- [ ] C.7 Guidance-image redesign, remaining surfaces: search field, sidebar sections, backlinks and
  metadata tabs — design choices, so they go to the owner with captures.

### 2.4 Reconcile the settings row

- [ ] `docs/contributor/feature_inventory.md` item 28 says "the read-only editor view is the remaining
  scope (D149)", but the D149 row says DONE and the XTEST `the_editor_reaches_the_read_only_mode_by_key`
  passes. Read the code, then either close item 28 or name what is actually missing. Do not change the
  document's claims without checking the code.

### 2.5 Architecture recommendations that pay for themselves now

- [ ] One command registry owning id, label, icon, key binding, enabled predicate and handler; derive the
  inventory from it instead of hand-kept tables.
- [ ] Runtime control manifest: each render registers `(id, rect, enabled)` in a test-only map, so the
  harness clicks a rectangle the app reported instead of a hard-coded coordinate.
- [ ] Split `crates/app-ui/src/window.rs` (over 13,000 lines) after the registry and manifest land.
- [ ] Fixed test clock, so date-named tests stop parsing today's date.

## 3. Verification

- [ ] 3.1 One `cargo xtask verify` after §1 and §2 land, with the D222 harness in place. It must repeat
  **269 s or better**, 70/70 scenarios, 74/74 assertions, 0 real failures, no coverage reduction. If a
  step is slower than before, the `timings.json` says which scenario and which phase.
- [ ] 3.2 Record the run and the benchmark numbers in `CHANGELOG.md` at the next release entry (the gate
  record belongs there, not here).

## 4. Release gate on Linux

- [ ] 4.1 Package install and uninstall on real package managers (the packaging checker already passes).
- [ ] 4.2 The reference-machine checks that need a desktop: focused-window Wayland input on the KDE
  session, mixed-scale monitors, real package installs (§5).
- [ ] 4.3 14-day daily-driver review, then release-mode budgets on the reference machine.

## 5. Blocked: needs the owner's machine or a decision (not Linux code work)

- [ ] `req_ocr_2` — the `ocrs` model is Latin-English only; accented French measured 0.25 recall,
  German 0.17, both emitting `?`. Needs a multilingual model or a second engine; English is exact and
  covered. Owner decision.
- [ ] `req_vlt_8` — case-insensitive/normalizing file systems, long Windows paths and AC-VLT-5 (CI on
  macOS/Windows). Needs those hosts.
- [ ] `req_win_11` — per-window IME/scale/accessibility tree, multi-window memory, mixed-scale monitors
  and the manual window-restore matrix. Needs the Windows/desktop environment; Linux-first order applies.
- [ ] G0-2, G0-3, G0-7, G0-8, G0-9, G0-10 — toolchain and CI on the reference machine, reference-machine
  evidence file, budget confirmations, D17 default, real-corpus checks, Gate 0 exit sign-off.
  (`docs/contributor/gate0-checklist.md`.)
- [ ] E.1 D155 whole-app visual review and sign-off; E.2 graph legibility sign-off.
- [ ] E.3 Windows 11 runtime; E.4 package-manager install/uninstall; E.5 14-day daily-driver review;
  E.6 decision provenance D145–D184 and hosted CI (deferred under D146).

Deliberate stubs, never weakened, never `#[ignore]`d, NOT RUN rather than pass when their resource is
absent: `req_ocr_2`, `req_img_4`, `req_vlt_8`, `req_win_11`. §2.1 retires `req_img_4`; three remain.

## Decision attribution

Every `CHANGELOG.md` decision says `(owner, date)` only with an exact quote or a source the owner can
re-read; everything else says `(agent, date)`. Owner orders belong here with the quote; finished work
and its measurements belong in `CHANGELOG.md`.
