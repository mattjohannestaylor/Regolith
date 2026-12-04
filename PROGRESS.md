# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

2. **Big-vault figures.** Re-run the 118k-file startup `list_files` number and the 50k-file
   external-change number on the D224/D225 tree. These answer the "still open" lines in the D221
   changelog entry.

3. **`req_img_4` — image text annotation.** In `crates/media`: place, select, move and style text on an
   image with the bundled outline font; add the golden image beside `tests/golden/img/editor_annotations_v2.png`;
   make Replace write a snapshot before it overwrites. Wire the XTEST click in
   `crates/app-ui/tests/x11_capture.rs`, retire the stub in `crates/media/tests/acceptance_pending.rs`
   (three deliberate stubs remain). Done when the golden matches with `CI=1` and the window scenario
   passes.

4. **First Settings group on the shared component seam.** `gpui_kit::component::Theme` is imported and
   `sync_kit_theme` runs (`window.rs:351`), but no Regolith surface uses a kit component yet. Move one
   Settings group first, with Regolith tokens, not a wholesale replacement. Done when the settings XTESTs
   pass, the capture looks like Regolith, and `scripts/inventory_controls.py` is unchanged.

5. **Rest of Settings and the appearance bar**, only after item 4 holds.

6. **One theme.** Colour, spacing, radius, type scale and motion in one `Theme` mapped into gpui-kit;
   CommitMono; contrast tests kept; no hard-coded colours left in `window.rs`.

7. **Remaining surfaces, accessibility and `editor-ui`.** Migrate in descending risk, each behind its
   XTEST scenario; label and role through the layer so screen readers can announce every string; finish
   `editor-ui` as the paint/IME/accessibility seam.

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

- Full gate `Logs/20261204-170436/verification.md` on `7caf92e`: **PASS**, 1555 passed, 4 pending
  stubs, 0 real failures, 0 build errors; 71/71 scenarios, 75/75 assertions; XTEST 190.0 s,
  Wayland 15.7 s, headless screenshots 15.9 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms.
