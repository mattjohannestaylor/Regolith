# Remaining work after 0.4.0

0.4.0 is built and checked in this environment (D54 was revoked by the owner on 2026-11-22). This file lists what
is left. It used to have 13 sections; the code items in section 3 (text-box screens, PDF annotations, print command,
graph filters, colour selector, `auto` theme and Linux packages) and the 0.3.43 run are done and removed. Work that
needs a person, a machine, a corpus or a separate host stays here; nothing in it is claimed as verified.

`ARCHITECTURE_AND_DESIGN.md` is kept outside the repository. References such as DOD-5, D95 or 7.5 point into that
document and into `DECISIONS.md`.

## 1. Checks that need the running window (after the local checks)

A full GUI audit is in `progress.md`. It found and fixed four rendering/harness defects (blank graph canvas, clipped
graph toolbar, overlay left over the graph, unreliable key delivery). For pointer-only controls D138 adds an XTEST
harness (`scripts/x11_capture.py`): sway runs with Xwayland, GPUI uses its X11 backend and `xdotool` clicks land in the
window. It has now exercised the Appearance bar, file-tree clicks, graph filters/pan/zoom/List/Local and PDF text
selection; see `progress.md` C3–C9 and `Logs/review/` 24–44. D139 fixed a real defect found there: `ctrl-c` in a note
was stolen by the global PDF-copy binding; editing, autosave, undo/redo and clipboard are now inspected. D140 starts a
private D-Bus session plus the XDG portals inside the session, so Print's folder dialog and the written A4 PDF are
inspected too. A held Return makes quick-switcher Enter and slash-menu block insertion repeatable, and an Outline click
in another note scrolls to the chosen heading, paste restores copied text, and the two callout fold keys change the
marker and the render. Still **not inspected**: the copied PDF selection's text, input methods, rename (`F2` arrives
as `alt-f2` under Xwayland), a PDF link click and a password-protected PDF. None of these is claimed verified.

Since 0.4.0 a headless sway harness (D137) *can* show and drive the real window in this container: run
`bash scripts/install_headless_sway.sh`, build with `--features window` and use
`cargo test -p regolith-markdown-app-ui --features wayland-capture --test wayland_capture -- --nocapture`. On
2026-11-22 it captured the note, dark/light theme, formatting toolbar, search, palette, slash menu and graph, and a
developer looked at the PNGs in `Logs/wayland-test-20261122-210523/wayland-screenshots/`. That is opt-in developer
inspection, not the person-at-window verification below: PDFium pages, mouse drags, clipboard and the Appearance bar
were subsequently exercised with the D138 XTEST harness and the D140 portal harness, but no input method or
desktop-appearance change was exercised. The items below stay open until done on a real desktop with the owner.

- **1.1** Partly done: `libpdfium.so` (bblanchon/pdfium-binaries chromium/8165) was downloaded outside the repo and the
  sample PDF page rendered with PDFium — `Logs/review/22-pdf-page.png`, `23-pdf-find.png`. XTEST also confirmed the
  toolbar, a text search with no matches, the empty outline and mouse-drag text selection with `ctrl-c`
  (`Logs/review/31-pdf-outline.png`, `32-pdf-text-selection.png`). Still needs a person: a search with real hits,
  the copied clipboard contents, links, a password prompt, and the hayro fallback when the library is moved away.
- **1.2** Select text in a PDF, click Highlight, and confirm the rectangle and the sidecar
  (`file.pdf.annotations.json`); remove it and confirm the sidecar shrinks. Open the Outline panel and click an entry.
- **1.3** `ctrl-shift-f`, `ctrl-p`, `ctrl-shift-p`, `ctrl-alt-i` and `ctrl-alt-b`: each bar takes typing, paste and an
  input method; Up and Down walk the rows; Escape closes. A search hit jumps to the exact text. XTEST has now verified
  Enter opening the quick switcher's chosen note and inserting a slash-menu block (`Logs/review/42-`, `43-`), but paste,
  input methods, row walking and Escape still need a person.
- **1.4** The Appearance bar: Light, Dark, Auto, accent swatches and Default. With Auto, change the desktop between
  light and dark while the window is open; blocks and PDF pages follow. `--dark` still forces dark for one run and does
  not change the saved choice.
- **1.5** `ctrl-alt-p` writes a PDF to the chosen folder (the dialog, the written A4 PDF and the app log are verified
  in `Logs/printxtest-233241/`). Still needs a person: check Latin text, Japanese and emoji in the printed result.
- **1.6** `ctrl-alt-t` still switches light and dark. A query with `from: view:Name` finds `.regolith/views/Name.toml`
  and updates when it changes. Closing a tab does not blank a block another tab shows.
- **1.7** Clicking a `[TOC]` heading jumps to it and clicking a query row opens its note. A task checkbox in a query
  card toggles the task in the note. A card's "Refreshing" mark shows after an edit.

## 2. Owner decisions still open

- **2.1** Assumptions A1 to A17 in the old plan (left out of the first release: Canvas, Bases, Vim keys, weekly notes,
  cross-vault links, PDF editing, Windows 10; behaviour and speed budgets). Keep or change each one.
- **2.2** D118 was defaulted to themes plus an accent colour (D136). The owner may still ask for arbitrary colours or
  user theme files. Performance budgets A14 to A17 are estimates, not measurements.

## 3. Measurements, fuzzing and corpora

- **3.1** Run the performance, fuzz and invariant suites; record the numbers, including memory with 1, 2 and 5 windows,
  graph layout cost, a 10,000-note graph's first frame, a 1,000-page PDF and OCR CPU while the UI stays responsive.
- **3.2** Measure the query index copy on the interface thread with a large vault, including when a view file changes.
- **3.3** Confirm or change each budget (A14 to A17) and record the change (DOD-3).
- **3.4** Confirm that idle and typing leave the discrete GPU in its low-power state, and that forcing the discrete GPU
  and software rendering both work (AC-PERF-1, AC-PERF-2).
- **3.5** Run the PDF and OCR engines over `fixtures/pdf-corpus` and `fixtures/ocr-corpus` (D62), and record what works
  in `docs/evidence/d7-pdf/` and `docs/evidence/d8-ocr/`.
- **3.6** Run a fuzz/soak job for at least 24 hours with no invariant violation (DOD-2).

## 4. Editor engine checks

- **4.1** Byte-exact test of a file after a real save from the editor (D59); `req_buf_2b` covers typing, not a save.
- **4.2** Check that `$$` is not rewritten on a real save (ZG1).
- **4.3** Typing with an input method (Japanese, Chinese, Korean, a dead-key layout) on Wayland and X11 (DOD-5).

## 5. Tests and goldens still open

- **5.1** The 16 requirement stubs still fail on purpose: REQ-DRAW-1 and REQ-IMG-4 (goldens); REQ-ED-9, REQ-OCR-3,
  REQ-GRPH-3, REQ-GRPH-7, REQ-PDF-8 and REQ-WIN-10 (benchmarks); REQ-QRY-10b, REQ-QRY-14b and REQ-WIN-11 (running
  window); REQ-OCR-2 and REQ-PDF-1 (corpora); REQ-PDF-2 (PDFium); REQ-DGM-1 (stub text predates D57); REQ-VLT-8
  (Windows). Write the real test and delete the stub when its contract exists; never weaken one.
- **5.2** Add the chart golden reference image (0.3.28's screenshot is a candidate); until then those tests check nothing.
- **5.3** Acceptance criteria and invariants whose wording is in the specification but not named in a test: AC-BLK-1,
  AC-BLK-4, AC-ED-4, AC-ED-6, AC-ED-9, AC-ED-10, AC-GIT-4, AC-GIT-5, AC-QRY-2, AC-SRCH-1, AC-SRCH-2, AC-SRCH-3,
  AC-SRCH-5, AC-VIS-2, AC-VIS-3, AC-VIS-4, INV-ED-6, INV-HTML, INV-INDEX, INV-QRY-1, INV-WIN-1 and INV-WIN-2.
  Confirm AC-ED-5 and the test side of AC-ED-7. Write AC-ED-8 against the editor's accessibility tree once 6.1 is done.
- **5.4** Test the accessibility adapters on Linux and do the Orca walkthrough in
  `docs/contributor/screen-reader-walkthrough.md`, including the block one (AC-BLK-5, AC-ED-8).

## 6. Manual checks on other systems

- **6.1** Linux Wayland and X11 on Fedora 44 KDE; scale factors 100, 150 and 200 and mixed-DPI monitors.
- **6.2** Windows 11: per-OS code, several windows and vaults, a Windows screen reader, the VM checks, the installer and
  code signing (REQ-VLT-8, AC-VLT-5, R18). macOS is not supported (D107).
- **6.3** Keyboard-only run of every feature, touchpad and mouse, high contrast, reduced motion, and a long note.
- **6.4** Data safety by hand: kill the process mid-edit and mid-save, unplug a network drive, fill the disk.
- **6.5** Check D109's card line height of 30 with Inter bundled, and whether icons must be vector is stricter than the
  toolkit allows for custom chrome (R21). Check block pictures above a 2x scale factor.
- **6.6** Compare Mermaid and math output with the reference renderer (REQ-DGM-5, R13).

## 7. Documentation and CI

- **7.1** Read the user guide pages against the running window and write user docs for the rest of the app (`docs/user`
  holds only the block pages, DOD-10).
- **7.2** Pick a repository host and restore `.github/workflows/ci.yml` (README names it, the archive does not contain it).
- **7.3** Get a CI run green: formatting, clippy with warnings denied, licence and advisory checks, tests, the
  architecture check, headless goldens, release builds, and nightly fuzz, soak and benchmarks with thresholds (7.8).
- **7.4** Install and uninstall the deb, rpm, AppImage and Nix package on Linux (DOD-9). The packaging scripts in this
  repository were checked by `packaging/linux/check_packages.py`, not run against a package manager.

## 8. Gate 0 and release gates

- **8.1** Confirm or change D109, update `docs/contributor/gate0-checklist.md`, and record the Gate 0 exit review in
  `DECISIONS.md` once sections 1 to 7 are done.
- **8.2** Cross-feature integration (Gate 3): a rename updates links, search and snapshots together.
- **8.3** The owner's real vault (private, never committed) and at least two public Obsidian-style vaults: no panics,
  no writes on open, parse within budget, identical round trip, reviewed fidelity (DOD-6).
- **8.4** Bug bash (Gate 4), then use it as the only daily driver for at least 14 days with no data loss and no open P1
  bug (DOD-7).
- **8.5** Licence audit and third-party notices checked (DOD-8), then release (Gate 5), with every DOD item met.
