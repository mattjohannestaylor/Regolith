# PROGRESS — work still in progress

This file holds **only unfinished work and the orders driving it**. Completed work, decisions and
measurements live in `CHANGELOG.md`; do not copy them back here. A finished item is deleted from this
file when its `CHANGELOG.md` entry lands.

**Platform scope:** Linux (Fedora 44 KDE, Wayland and X11, the reference machine). Windows and macOS
work is listed in §4 as blocked so it is not silently dropped; the owner's order is Linux first.
macOS is not a supported platform (D107).

## Owner orders in force

**2026-12-03 (audit and one-command verification):**

> "basically check their work"; "we want a test suite we don't have to rely on you manually exercising.
> We should have it run ONCE and check every bit of functionality to validate the app"; "feel free to
> recommend architectural changes"; "the entire codebase is within your scope today including the gpu
> access and run authority"; "if something is clearly wrong i dont need to decide on it"; "only ask me
> for major architectural input or decisions without a clear correct choice". Do not assume decision
> attribution is correct: owner decisions need a quote and date, agent decisions say `(agent)`.

**2026-12-04 (performance; D220, D222, D225):**

> "it's a 200 megabyte lean rust application it ABSOLUTELY DOES NOT NEED --RELEASE to run well on a mid
> range gaming pc"; "all actions need a record and a latency measurement"; "we shouldn't have to
> decrease the test coverage… why isn't this shit blazingly fast?"; "This should be milliseconds per
> task here"; "You missed entire per-line rebuilds so were definitely missing something else"; "Dont
> compromise test coverage yes the functionality is time limited" (70 scenarios / 74 assertions stay).

**2026-12-04 (D224):**

> "why not fix everything then run it... Finish the work."

**2026-12-04 (this file):**

> "list the unfinished work and create a plan in progress.md to finish it all" — "for the linux buid";
> "all the gates and tests run at the fucking end code your shit NOW"; "stop wasting hours breaking shit
> into tiny meaningless slices"; "one commit".

## Where the build stands

- Full gate on the D225 tree: `Logs/20261204-144623/verification.md` — **PASS, 255.4 s**, 1554 passed,
  4 pending stubs, 0 real failures, 0 build errors; 70/70 scenarios, 74/74 assertions; XTEST 188.9 s,
  Wayland 15.7 s, headless screenshots 16.9 s. (The first run after the profile change took 500 s
  because it recompiled the workspace; every step that regressed was compile-bound and is back to its
  floor warm.)
- Editor shaping (D225): the measure pass now answers taffy's intrinsic/0 px probes from the last
  measure and caches the definite-width answer, so an edit shapes the note **once** instead of four to
  eight times. 10,000-line dev-build probe: **~6 ms per keystroke**, down from 4 × 6–24 ms; the first
  frame is 26 + 23 + 14 ms instead of 65 + 65 + 40 + 40 ms.
- App actions: 204 actions, median 0.1 ms, p95 3.4 ms. 50k-file vault ready in 96–131 ms; RSS 347 MB.
- Harness: 70 scenarios / 74 assertions, `--pace 0.25`, per-scenario `timings.json`; every scenario and
  every clickable control passes `check_ui_coverage.py` and `inventory_controls.py`.
- These are the floors. Nothing above may regress while closing the items below.

## 1. Benchmarks, budgets and the gate record

- [ ] Run the `REGOLITH_BENCH=1` set in release and record the numbers: REQ-ED-9 search, quick switcher,
  index build and file change (50k notes, `crates/index/tests/acceptance.rs`), REQ-ED-9 git status
  (`crates/vcs/tests/acceptance.rs`), REQ-ED-14 (`crates/editor-core/tests/acceptance.rs`). Pass/fail
  against the section 7.5 budget each one names.
- [ ] Re-run the 118k-file startup `list_files` figure and the 50k-file external-change figure after
  D224, D225 and the dev `opt-level` change, so the CHANGELOG's D221 "still open" claims are answered
  with numbers.
The gate itself is green (see above). It is re-run once more before release, after §2 lands: it must
stay at **255 s or better**, 70/70 scenarios, 74/74 assertions, 0 real failures, no coverage
reduction. If a step is slower, `timings.json` says which scenario and phase.

## 2. Close the Linux-reachable feature gaps

### 2.1 `req_img_4`: image text annotation and Replace snapshot

- [ ] Draw text on an image with the bundled outline font (place, select, move, style), add the golden
  image beside `tests/golden/img/editor_annotations_v2.png`, and make Replace write a snapshot before
  it overwrites. Add the XTEST click that exercises it and retire the stub in
  `crates/media/tests/acceptance_pending.rs` (three deliberate stubs remain).
- **Done when:** the golden matches with `CI=1`, the window scenario passes, and the stub is deleted.

### 2.2 Component token layer (D209; owner-approved)

- [ ] First real surface on `gpui_kit::component` with Regolith tokens: one Settings group, never a
  wholesale replacement. Acceptance: the settings XTESTs still pass, the capture shows the Regolith
  look, no control id changes without `scripts/inventory_controls.py`.
- [ ] Only then the rest of Settings and the appearance bar.
- [ ] One `Theme` (colour, spacing, radius, type scale, motion) mapped into gpui-kit; CommitMono;
  contrast tests kept; no hard-coded colours in `window.rs`.
- [ ] Migrate the remaining surfaces in descending risk, each behind its XTEST scenario; label and role
  through the layer; finish `editor-ui` as the real seam (paint model, IME bridge, accessibility tree);
  delete the hand-built duplicates; update the control inventory.

### 2.3 Visual review and guidance images

Source and findings: `docs/contributor/visual-review.md`. D155 sign-off is the owner's (§4).

- [ ] Capture matrix: every surface at 1280x720 and 1920x1080, deterministic startup, contact sheets;
  written checklist per surface (grid, hierarchy, truncation, AA contrast, states, icon consistency,
  density, the D181 visual language); review every surface, log numbered defects with capture paths
  and control ids, fix the clear ones, list the judgement calls for the owner.
- [ ] Guidance-image redesign for the search field, sidebar sections, backlinks and metadata tabs —
  design choices, so they go to the owner with captures.

### 2.4 Reconcile the settings row

- [ ] `docs/contributor/feature_inventory.md` item 28 says "the read-only editor view is the remaining
  scope (D149)", but the D149 row says DONE and the XTEST `the_editor_reaches_the_read_only_mode_by_key`
  passes. Read the code, then either close item 28 or name what is actually missing. Do not change the
  document's claims without checking the code.

### 2.5 Architecture recommendations that pay for themselves

- [ ] One command registry owning id, label, icon, key binding, enabled predicate and handler; derive
  the inventory from it instead of hand-kept tables.
- [ ] Runtime control manifest: each render registers `(id, rect, enabled)` in a test-only map, so the
  harness clicks a rectangle the app reported instead of a hard-coded coordinate.
- [ ] Split `crates/app-ui/src/window.rs` (over 13,000 lines) after the registry and manifest land.
- [ ] Fixed test clock, so date-named tests stop parsing today's date.

## 3. Release gate on Linux

- [ ] Package install and uninstall on real package managers (the packaging checker already passes).
- [ ] The reference-machine checks that need a desktop: focused-window Wayland input on the KDE
  session, mixed-scale monitors, real package installs (§4).
- [ ] 14-day daily-driver review, then release-mode budgets on the reference machine.

## 4. Blocked: needs the owner's machine or a decision (not Linux code work)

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
