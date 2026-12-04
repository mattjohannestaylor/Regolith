# PROGRESS — work still in progress

This file holds **only unfinished work and the orders driving it**. Completed work, decisions and
measurements live in `CHANGELOG.md`; do not copy them back here. A finished item is deleted from this
file when its `CHANGELOG.md` entry lands.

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

Fix the two costs D222 measured and left open **before** the next gate run. The gate runs once, after
both fixes.

**2026-12-04 (naming):**

> "progress.md should be PROGRESS.md all readme .md files are full caps always."

`progress.md` is `PROGRESS.md` (renamed with `git mv`). `HANDOFF.md` was deleted by owner order; the
rule that told sessions to read it first is gone from `AGENTS.md`, and live references in `README.md`
and `docs/` point at `CHANGELOG.md` instead. Dated historical mentions inside `CHANGELOG.md` are left
as written history.

## In progress now

1. **Editor layout memo (D224, from D222).** `EditorElement::request_layout` calls `shape_document` for
   the whole note on every layout pass. CONFIRMED on a 10,100-line note: 855.7 ms cold, then 21–34 ms
   per pass, after `render()` returns, so the app's `build avg 0.2 ms` never saw it. `REGOLITH_SHAPE_DEBUG=1`
   logs each pass. Reuse the shaped document when its inputs are unchanged; keep async raster arrival
   correct (a new image/math/mermaid raster must still invalidate the affected lines).
2. **Incremental index relinking (D224, from D222).** One external file change on a 50k-file vault costs
   81 ms because `IndexImpl::update` calls `relink()` for the whole vault and rewrites the index every
   32 changes (`crates/index/src/engine.rs:604-609`). Write the acceptance test first.
3. **Run the full gate once** (`cargo xtask verify`) after 1 and 2, with the D222 harness changes
   (commit `55fc9c7`) already in. Record the real numbers in `CHANGELOG.md`, not here.

## Verified baseline (do not regress)

- Full gate, warm, D221/D222 harness: `Logs/20261204-113313/verification.md` — **479.87 s**, 1547 passed,
  4 pending stubs, 0 real failures, XTEST 70/70 scenarios and 74/74 assertions. This folder is durable
  (verification runs are pruned separately from dev runs).
- XTEST cost per scenario is harness waits, not app work: measured `appearance-all` 10.5 → 4.7 s,
  `formatting` 77.2 → 33.4 s, `image-editor` 116.3 → 41.1 s; every scenario writes `timings.json`.
- App actions are sub-millisecond: 204 actions, median 0.1 ms, p95 3.4 ms, max 7.4 ms; 97–104 fps while
  painting. A 50k-file vault is ready in 96–131 ms; RSS 347 MB.
- Formatting toolbar (D223): 55/55 buttons click and log; 70 scenarios / 110 controls pass
  `check_ui_coverage.py`.

## Open code work

### Component token layer on GPUI (D209, owner-approved)

Reasons and the 0.7.3/0.12 version facts are in `CHANGELOG.md` under D209.

- [ ] A.2 First real surface on `gpui_kit::component` with Regolith tokens: start with one Settings group,
  never a wholesale replacement. The status-bar trial was reverted (one line too tall, clipped diagram).
  Acceptance: the settings XTESTs still pass, the capture shows the Regolith look, no control id changed
  without `scripts/inventory_controls.py`.
- [ ] A.2b Only after A.2: the rest of Settings and the appearance bar.
- [ ] A.3 Token layer: one `Theme` (colour, spacing, radius, type scale, motion) mapped into gpui-kit;
  CommitMono; contrast tests kept; no hard-coded colours in `window.rs`. `sync_kit_theme` exists but no
  kit component consumes it yet.
- [ ] A.4 Migrate the remaining surfaces in descending risk, each behind its XTEST scenario.
- [ ] A.5 Accessibility: label and role through the layer; every visible string read; a test that a
  button exposes its label. The editor text tree stays A.6.
- [ ] A.6 Finish `editor-ui` as the real seam (paint model, IME bridge, accessibility tree).
- [ ] A.7 Delete the hand-built duplicates the layer replaces; update the control inventory; gate green.
- [ ] A.8 Optional GPUI/kit 0.12 upgrade, only if a documented need appears.

### Visual review

Source and findings: `docs/contributor/visual-review.md`. D155 sign-off is the owner's (E.1).

- [ ] B.1 Capture matrix: every surface at 1280x720 and 1920x1080, deterministic startup, contact sheets.
- [ ] B.2 Written checklist per surface (grid, hierarchy, truncation, AA contrast, states, icon
  consistency, density, the D181 visual language).
- [ ] B.3 Review every surface, log numbered defects with capture paths and control ids, fix the clear
  ones, list judgement calls for the owner.

### Code and fixture gaps

- [ ] C.1 `req_img_4`: image-editor text annotation (bundled font, draw/select/move) and Replace taking a
  snapshot; golden image and an XTEST click; then retire the stub.
- [ ] C.2 `req_ocr_2`: `ocrs` is Latin-only upstream with no accented model. Keep the stub until upstream
  ships one, or train a model / add a second engine — a decision for the owner. English stays exact.
- [ ] C.7 Guidance-image redesign, remaining surfaces: search field, sidebar sections, backlinks/metadata
  tabs. Design choices, so they go to the owner with captures.

### Architecture recommendations (still open)

- One command registry owning id, label, icon, key binding, enabled predicate and handler; derive the
  inventory from it instead of hand-kept tables.
- Runtime control manifest: each render registers `(id, rect, enabled)` for a test-only map, so the
  harness clicks a rectangle the app reported instead of a hard-coded coordinate.
- Split `crates/app-ui/src/window.rs` (over 13,000 lines) after the registry and manifest land.
- Fixed test clock, so date-named tests stop parsing today's date.
- `cargo xtask verify --release` treats every pending stub as a failure (exists; keep it that way).

## Owner / external work

- [ ] E.1 D155 whole-app visual review and sign-off; E.2 graph legibility sign-off.
- [ ] E.3 Windows 11 runtime: AF_UNIX handoff, Git CLI, UNC/mapped/reparse roots, mixed-scale monitors,
  IME (`req_vlt_8`, `req_win_11`).
- [ ] E.4 Package install/uninstall on real package managers; no release export before E.1.
- [ ] E.5 14-day daily-driver review; release-mode performance budgets on the reference machine.
- [ ] E.6 Decision provenance D145–D184; hosted CI (deferred under D146).

Four deliberate stubs stay, never weakened: `req_ocr_2`, `req_img_4`, `req_vlt_8`, `req_win_11`.
They report NOT RUN when their resource is absent, never a pass.

## Decision attribution

Every `CHANGELOG.md` decision says `(owner, date)` only with an exact quote or a source the owner can
re-read; everything else says `(agent, date)`. Owner orders belong here with the quote; finished work
and its measurements belong in `CHANGELOG.md`.
