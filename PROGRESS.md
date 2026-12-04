# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

7. **Remaining surfaces, accessibility and `editor-ui`.** The menu bar, its dropdowns, the file tree,
   the Outline and the history/trash/panel/template/property lists announce their role, name and state
   (D235). Still to do, each behind its XTEST scenario: the tab strip, the formatting bar, the graph,
   the PDF toolbar, the diagram/canvas/image-editor toolbars and the conflict bar; then every remaining
   clickable control's label, and `editor-ui` as the paint/IME/accessibility seam (the live engine
   keeps IME preedit as marked text in the buffer, which `editor-ui`'s session says it does not — decide
   and record it before changing Japanese input).

8. **Delete the old hand-built duplicates** the layer replaces and update the control inventory.

9. **Capture and review every surface.** 1280×720 and 1920×1080, deterministic startup, contact sheets;
   a written checklist per surface (grid, hierarchy, truncation, AA contrast, states, icon consistency,
   density); fix the clear defects, and write the judgement calls down with capture paths and control
   ids. This is the item that was skipped: the UI was built without anyone looking at it.

12. **One command registry.** id, label, icon, key binding, enabled predicate and handler in one place;
    the inventory and the menus derive from it instead of hand-kept tables.

13. **Runtime control manifest.** Each render registers `(id, rect, enabled)` in a test-only map; the
    XTEST harness clicks the rectangle the app reported, not a coordinate typed into the test.

14. **Split `crates/app-ui/src/window.rs`** (over 13,000 lines) after 12 and 13 land, so the split moves
    less duplicated machinery.

15. **Fixed test clock.** Date-named tests stop reading today's date; `blocks::query::Clock` already
    exists as the seam.

## Do not do (owner-dispositioned)

- Package install/uninstall testing (item 16): not ours.
- A 14-day daily-driver review (item 18): not specified by the owner.
- Blocked items that need Windows, other hosts or the owner's desktop (item 19): not in-progress work;
  they do not belong in this file.

## Floors — nothing below may regress

- Full gate `Logs/20261204-200923/verification.md` on `8eb3d66`: **PASS**, 1568 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 202.9 s 75/75, Wayland 21.1 s.
- (previous) Full gate `Logs/20261204-182907/verification.md` on `b5cbc9f`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 204.2 s, Wayland 15.7 s.
- (previous) Full gate `Logs/20261204-174332/verification.md` on `395efa5`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 206.4 s, Wayland 20.8 s.
- (previous) Full gate `Logs/20261204-171343/verification.md` on `16c744e`: **PASS**, 1557 passed, 4 pending
  stubs, 0 real failures, 0 build errors; XTEST 186.9 s, Wayland 15.7 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms.
