# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

### 0.4.1 visual fixes (owner, 2026-12-08)

Four of the five FAIL rows in `docs/contributor/visual-review.md`. The fifth (CJK weight) is accepted as
a deviation in D264 and needs no work. Each item ends with a green `cargo xtask verify` (not `--headless`)
and its review row flipped to PASS; a layout move that touches a reference image names it in CHANGELOG.

1. **Picker status line** — `crates/app-ui/src/window/picker.rs:519` builds the status div without
   `TypeRole::Caption`, so it keeps the old larger text after D261. The pane's rows already use the role
   (`picker.rs:345`, `359`, `410`). Add it, then flip the vault-picker row.
2. **Table header wraps mid-word** — `test-vault/notes/Tables.md:13` (`| Left | Centre | Right |`) draws
   "Centr / e". Cause is UNKNOWN: `table_column_widths` (`crates/editor-engine/src/tables.rs:1003`)
   measures the header bold plus `TABLE_CELL_PAD * 2` and floors at 48 px, so the measured width and the
   width the cell wraps at disagree somewhere. Find the mismatch; do not widen the fixture to hide it.
   The `toolbar-table.png` reference must be regenerated if the layout moves.
3. **PDF (SURF-6)** — the view opens at 100 % (`crates/app-ui/src/pdfview.rs`; the header renders
   `window/pdf.rs:1040-1050`). Add the plan's fit-width default on open, the page-number box and the
   fit-page button; Fit width already reaches the view (`catalog.rs:164`). The PDF XTEST scenario clicks
   page coordinates, so its anchors must be re-measured.
4. **Image editor (SURF-7)** — `crates/app-ui/src/window/media.rs:280` hardcodes `scale: 1.0`. The status
   bar already reports the percentage from `e.scale` (`window.rs:5744`, `statusbar.rs:87`), so read the
   review row against the plan before adding a second readout: the missing part is the fit default and
   whatever zoom control the plan names. Re-measure the image-editor scenario's anchors.

No version bump for these: D157 puts the release in the owner's hands.

## Remaining release items

- **AppImage**: `packaging/linux/appimage.sh` assembles the AppDir; `appimagetool` is not installed in this
  container and downloading it was refused. Run the script where the tool exists.
- **REL-5**: the owner's run on the reference machine — fresh state folder → picker, reopen, Dolphin
  double-click, log location.
- **Tarball**: `/workspace/tmp` is empty, so the 0.4.1 tarball is gone. Rebuild with
  `cargo build --release --bin regolith` then `bash packaging/linux/tarball.sh target/release 0.4.1`.
- `docs/contributor/visual-review.md` is the evidence record for the owner's D155 pass; it is not a sign-off.
