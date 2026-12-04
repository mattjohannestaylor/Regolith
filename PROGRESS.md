# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Being coded now — whole-library text search

**Owner order (2026-12-04):** "did we add whole library text search?" — "add it. update progress.md
with that additional task."

The index and the `ctrl-shift-f` overlay already searched every note's body (`index::search`,
`window.rs:11052`); the missing piece was end-to-end proof that the wired overlay searches a note
other than the open one. The `search-vault-text` XTEST scenario now types `Attendees` (body text only
in `notes/Meeting notes.md`) while `blocks/Rich blocks.md` is open, asserts that note is the hit and
opens, and the test passes. D227 in `CHANGELOG.md` records the captures. Remove this item once the
full gate passes.

## Work queue, in order

1. **Benchmarks.** Run the `REGOLITH_BENCH=1` tests in release and record a number plus pass/fail against
   the budget each names: `crates/index/tests/acceptance.rs` (REQ-ED-9 search, quick switcher, index
   build, file change on 50k notes), `crates/vcs/tests/acceptance.rs` (REQ-ED-9 git status),
   `crates/editor-core/tests/acceptance.rs` (REQ-ED-14). Numbers go in `CHANGELOG.md`.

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

11. **Settings row 28.** `docs/contributor/feature_inventory.md:37` says the read-only editor view is the
    remaining scope, but row D149 says DONE and `the_editor_reaches_the_read_only_mode_by_key`
    (`crates/app-ui/tests/x11_capture.rs:1627`) passes. Read the code path
    (`set_read_only` at `window.rs:1466` and `:2401`), then close the row or name what is missing.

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

- Full gate `Logs/20261204-144623/verification.md`: **PASS, 255.4 s**, 1554 passed, 4 pending stubs, 0
  real failures, 0 build errors; 70/70 scenarios, 74/74 assertions; XTEST 188.9 s, Wayland 15.7 s,
  headless screenshots 16.9 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms.
