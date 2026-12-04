# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

Nothing open. Items 7–15 are closed:

- 7, 8, 9, 12, 15 — done and verified in D235–D246 (accessibility on every surface, the duplicate
  scan, the 1280×720 and 1920×1080 review, the one command registry, the pinned test clock).
- 14 — done: the window is twelve modules under `src/window/`, `window.rs` is 5,671 lines, and the
  static scanners read the whole module (D247).
- 13 — declined by the owner (see below).

## Do not do (owner-dispositioned)

- **Runtime control manifest (item 13): the owner does not need it (2026-12-04).** The click suite
  already asserts the app's own log marker for every click, so a stale coordinate fails the test
  instead of passing silently; the manifest would only replace measured points with
  layout-following ones and add clicks at sizes other than 1280×720. GPUI exposes no rectangle by
  `ElementId` (`Window::hitboxes`/`inspector_hitboxes` are `pub(crate)`, `Hitbox` is unexported), so
  it would also need a GPUI patch or 116 probe divs plus a manifest file for the driver. Not worth
  that cost for a robustness upgrade. See D247.
- Package install/uninstall testing (item 16): not ours.
- A 14-day daily-driver review (item 18): not specified by the owner.
- Blocked items that need Windows, other hosts or the owner's desktop (item 19): not in-progress work;
  they do not belong in this file.

## Floors — nothing below may regress

- Full gate `Logs/20261204-213752/verification.md` on `be7314d`: **PASS**, 1571 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 199.8 s, Wayland 15.8 s, headless screenshots 62.1 s.
- (previous) Full gate `Logs/20261204-200923/verification.md` on `8eb3d66`: **PASS**, 1568 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 202.9 s 75/75, Wayland 21.1 s.
- (previous) Full gate `Logs/20261204-182907/verification.md` on `b5cbc9f`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 204.2 s, Wayland 15.7 s.
- (previous) Full gate `Logs/20261204-174332/verification.md` on `395efa5`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 206.4 s, Wayland 20.8 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build. Re-measured after the
  split on `be7314d`: 9 edits, one shape each, median 6.5 ms (max 10.6 ms); first frame 9 ms.
- GUI benchmark (`scripts/gui_bench.py`, D248; run with `REGOLITH_BENCH=1`): 50 edits shape once
  each, shape median 0.5 ms (rich note) / 5.7 ms (60-line note); the 2,000-note vault is 5.6 ms,
  so typing does not rescan the vault; every file type loads, `slow 0`, 122.7 s.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms. Gate `perf` lines on `be7314d`: frame build
  avg 0.2–2.0 ms, `slow 0` against the 16 ms budget, rss 241–271 MB.
