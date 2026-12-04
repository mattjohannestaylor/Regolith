# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

13. **Runtime control manifest — BLOCKED on a GPUI API decision.** Each render should register
    `(id, rect, enabled)` in a test-only map so the XTEST harness clicks the rectangle the app
    reported instead of a coordinate typed into the test.
    - What is missing: GPUI has no public way to read an element's rectangle by `ElementId`.
      `Window::hitboxes` and `Window::inspector_hitboxes` are `pub(crate)` in the pinned
      `gpui-pre-0.3.9`, and the `Hitbox` type is not exported (`crates/.../gpui-pre-0.3.9/src/window.rs`,
      `struct Hitbox`, field `hitboxes`). `Div::on_children_prepainted` reports only a div's direct
      children, so it cannot key bounds by control id without wrapping every control in a probe div
      and writing the manifest to a file the Python driver reads.
    - Decision needed: patch/vendor GPUI to expose hitboxes, or accept the probe-div harness. Both
      change a dependency, so they need the owner's licence/vendoring call before code.
    - Not fakeable: an inventory generated from layout constants would not be the rendered rect the
      test clicked, which is the point of the item.

14. **Split `crates/app-ui/src/window.rs`** (over 13,000 lines), so the split moves less duplicated
    machinery. Landed: the headless capture rig is now `crates/app-ui/src/window/capture.rs` (D245);
    `window.rs` keeps a gated `mod capture` and its re-exports. Remaining: the settings page and
    appearance bar, the menus, the PDF surface and the graph, plus generalising the static scanners
    (`tests/acceptance.rs::window_source`, `scripts/inventory_controls.py`,
    `scripts/inventory_buttons.py`) to read every `src/window/*.rs`.

## Do not do (owner-dispositioned)

- Package install/uninstall testing (item 16): not ours.
- A 14-day daily-driver review (item 18): not specified by the owner.
- Blocked items that need Windows, other hosts or the owner's desktop (item 19): not in-progress work;
  they do not belong in this file.

## Floors — nothing below may regress

- Full gate `Logs/20261204-210700/verification.md` on `02c28ff`: 1571 passed, 3 pending stubs, 0 real
  failures, 0 build errors in every test step; the run is INCOMPLETE because `cargo fmt --check`
  failed on one wrap in `tests/acceptance.rs` (fixed after the run, see the next floor).
- Full gate `Logs/20261204-200923/verification.md` on `8eb3d66`: **PASS**, 1568 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 202.9 s 75/75, Wayland 21.1 s.
- (previous) Full gate `Logs/20261204-182907/verification.md` on `b5cbc9f`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 204.2 s, Wayland 15.7 s.
- (previous) Full gate `Logs/20261204-174332/verification.md` on `395efa5`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 206.4 s, Wayland 20.8 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms.
