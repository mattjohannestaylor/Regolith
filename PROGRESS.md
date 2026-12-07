# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

### Linux release (ticket `/workspace/regolithlinuxreleaseticket.md`, plan `/workspace/regolith-linux-release-implementation.md`, 2026-12-05)

The full Linux release is being implemented now, in the plan's phase order. Each phase is a
shippable commit set that ends with a green `cargo xtask verify` gate. Nothing below is finished
until its gate is recorded in `CHANGELOG.md` and here.

- **Phase 1** — named anchors (QA-3, D249). **Green**: full gate `Logs/20261207-065926/verification.md`
  on `022085b` PASS (the tree that also holds Phase 2), 1588 passed, 3 pending stubs, 0 real failures,
  XTEST 83/83, Wayland pass. The earlier standalone run on `40b2432` failed only on missing tools
  (rustfmt, clippy, cargo-deny, OCR models), all since installed.
- **Phase 2** — vault start-up, picker, recents, ignore file (VAULT-1…7, REL-1, TB-6; D250–D252). **Green**,
  same gate. Closed: VAULT-1, VAULT-2, VAULT-3, VAULT-4 (Files header; Phase 6 moves it), VAULT-5,
  VAULT-6, VAULT-7, REL-1, TB-6. Looked at:
  - `x11-screenshots-picker-empty/picker-shown.png`: menu bar, logo, Open/Create, "No recent vaults
    yet.", status "Choose a vault to begin"; no toolbar, tabs, tree or editor.
  - `x11-screenshots-picker-choose/picker-row-missing.png`: one selected row with "· not found",
    date 2026-11-28, remove button with its × icon, status "That folder is not there any more".
  - `x11-screenshots-vault-recent-menu/recent-listed.png`: Vault menu with RECENT caption, the
    other vault with elided path and "Yesterday 09:00", separator, Switch vault….
  - `x11-screenshots-vault-switch/switch-picker.png`: "← Back to <vault>", two rows dated
    "Today 12:00" and "Yesterday 09:00".
  - Not verified: REL-1 from a real KDE menu launch (Phase 11, owner's machine).
  - Deviations recorded in CHANGELOG: a hidden placeholder tab behind the picker (rule 8); Reveal via
    the portal, not `xdg-open` (REQ-OFF-1). Gate findings fixed on the way: layout save off the
    click path (4 s freeze), graph cache copied into XTEST scenarios, watcher not restarted on vault
    switch.
- Environment for this container (not project changes): `/workspace/tmp/bin` (an `ld` symlink) on
  PATH, sway in `~/.local/share/regolith-sway`, xdotool and PDFium under `/workspace/tmp`; see
  `/workspace/tmp/gate-env.sh`.
- **Phase 3** — CommitMono root, note-font setting, type roles, border tokens, 260 px panels (VIS-1, VIS-3, VIS-5; D253–D254). **Green**: gate `Logs/20261207-091702/verification.md` on `b7e45fe` PASS, 1592 passed, 3 pending stubs, 0 real failures, XTEST 84/84. Closed VIS-1, VIS-3, VIS-5; SURF-5's detached edges fixed at the root (labels and grouping remain for Phase 9). Looked at:
  - `save-button/00-before.png` (and every later capture): menus, tree, tabs, toolbar labels and editor are CommitMono (the slashed-free 0 and the single-storey g of CommitMono in "Rich blocks", "2026"; was a proportional sans).
  - `settings-font/note-serif.png`: with System serif the note body is serif, the chrome stays CommitMono.
  - Right panel 260 px measured in the PNGs: x 1018→1278 on a note, PDF, Mermaid, image editor and the graph (it used to vanish on the graph).
  - `graph-controls/map-view.png`: every link ends on its node.
  - Not met yet: the toolbar's 7 px group label keeps one `text_size(px(` (allowed until Phase 5).
  - Process finds recorded in CHANGELOG: press receipt in the capture phase (D234 strengthened), serde_json advisory.
- **Phases 4–7** — one component set and its ban check (D255), the grouped formatting toolbar (D256),
  one 32 px top row (D257), floating overlays (D258); closes VIS-2, VIS-4, VIS-6, MENU-1, SURF-15,
  TB-1…5, HDR-1, VAULT-4, OVL-1. **Green**: gate `Logs/20261207-132250/verification.md` on `3d8a1ce`
  PASS, 1599 passed, 3 pending stubs, 0 real failures, XTEST 85/85, Wayland pass. Two earlier gate
  runs failed only in the XTEST layer; their finds are fixed and in CHANGELOG (floating layers let
  presses through to the tree and editor; the vault switch under four shards). Looked at:
  - `toolbar-overflow/overflow-open.png`: HISTORY/TEXT/HEADING/TABLE groups with labels, the `…`
    overflow listing LISTS and BLOCKS with icons right-aligned.
  - `graph-controls/graph-canvas.png`, `graph-local-controls/local-shown.png`: VIEW/FILTER and
    LOCAL groups as toggle buttons, Less disabled at depth 1.
  - `pdf-tools/find-bar.png`: PAGE/ZOOM/DOCUMENT groups; the find bar under the edit row.
  - `overlay-click/switch-shown.png`: 640 px panel over a dimmed window, Esc keycap, two-line rows.
  - `context-menu/outline-context-menu.png`, `image-editor/text-selected.png`, Settings, Trash,
    Templates, History, Mermaid, canvas, Excalidraw and draw.io pages under the new top row.
  - Seen, left for later phases: the alignment table wraps "Centre" mid-word (Phase 9/10); mixed
    one- and two-line row heights in the switcher (Phase 9); chart and HTML text in a fallback face
    and CJK names drawn lighter (Phase 8, ED-5/ED-6, diagnosed).
- **Phase 8** — live-preview fixes (ED-1…8; D259). **Green**: gate `Logs/20261207-142333/verification.md` on
  `b2e9064` PASS, 1606 passed, 3 pending stubs, 0 real failures, XTEST 86/86 (new `properties-card`). Closed
  ED-1…ED-8 (ED-7's fold triangle and ED-3's tooltip wording are recorded deviations; ED-8 needed no
  change). Looked at:
  - `properties-card/card-closed.png`, `card-open.png`, `properties-raw.png`: the card closed with its
    summary, open with key/value rows, and the raw YAML after a click; the caret opens past it.
  - `properties-card/broken-tooltip.png`: "Does not exist yet" muted with a dashed underline; the alias
    link reads "the meeting"; the web link has no angle brackets.
  - `callouts/settle-collapsed.png`: tinted box, 3 px blue bar, info icon, title, chevron at the right.
  - `save-button/00-before.png`: chart and HTML card in CommitMono; "A safe HTML block with a link."
  - The tree's `日本語のノート.md`: kana and kanji in the text colour (peak pixel measured equal to
    Latin rows); the variable CJK face is thin.
- **Phase 9** — right sidebar, surfaces, status bar (SURF-1…14, VIS-7; D260–D261). **Green**: gate
  `Logs/20261207-155022/verification.md` on `d77fb58` PASS, 1623 passed, 3 pending stubs, 0 real failures,
  XTEST 87/87 (new `sidebar`). Three earlier runs failed only on harness anchors the new layout moved, a
  doc comment that tripped REQ-OFF-1's source scan, and an unformatted test file; all fixed. Looked at:
  `sidebar/tab-properties.png` (key column, values, card closed above), `sidebar/tab-backlinks.png`
  (snippets with the linked term in accent), `panel-controls/task-toggled.png` (checkboxes, toggled in
  place, no template task), `bases/sorted.png` (table, sort arrow), `trash/settle.png`,
  `templates/selected.png`, `attachment/attachment-handed-off.png`, `settings-controls/vault-section-shown.png`,
  `canvas/canvas-empty.png`, `mermaid-editor/mermaid-source-box.png`, `graph-controls/map-view.png`, and the
  status bar (dot + word, `Ln 6, Col 1 · 100 words`) on every note capture.
  - Open from this phase (recorded in CHANGELOG): SURF-6 PDF fit-width default, page box and fit-page;
    SURF-7 image editor fit default and zoom %; the save dot on canvas/image/Mermaid tabs.
- **Phase 10** — QA: visual review on X11, reference images (QA-1, QA-2, QA-4; D262). **Green**: gate
  `Logs/20261207-161012/verification.md` on `3be594e` PASS, 1623 passed, 3 pending stubs, 0 real failures,
  XTEST 88/88 including `reference_captures_match_the_committed_images` (six references, five at 0 differing
  pixels, the picker at about 1,200 of the 4,608 allowed). One earlier run failed on the templates scenario
  pressing New note before the button redrew enabled; the scenario now settles first. The verdict table in
  `docs/contributor/visual-review.md` names an X11 capture for every row; five rows are FAIL with the
  difference written out (CJK weight, the "Centr/e" table column, SURF-6, SURF-7, the picker status line).
- **Phase 11** — Linux release 0.4.1: packaging, AppImage and tarball (REL-2…5; D263). **Green**: final gate on
  the release commit `aa38981`: `Logs/20261207-164344/verification.md` PASS, 1625 passed, 3 pending stubs, 0 real
  failures, XTEST 88/88, Wayland pass, 0 changed paths. Built `Regolith-0.4.1-x86_64.tar.gz` (+ `.sha256`) from the
  release binary with PDFium, the CommitMono and PDFium licences and a regenerated `THIRD_PARTY_NOTICES.md`
  (872 crates); the extracted binary prints `Regolith 0.4.1`. Written to `/workspace/tmp/release/`, not committed.
  - Not done here: the AppImage file. `appimage.sh` assembles the AppDir, but `appimagetool` is not installed in
    this container and downloading it was refused; it has to be run where the tool exists.
  - REL-5 is the owner's run on the reference machine (fresh state folder → picker; reopen; Dolphin double-click;
    log location).
  - `cargo xtask logged` keeps only the newest five run folders, so the earlier phase gate folders named above are
    gone from `Logs/`; their results are recorded here and in CHANGELOG.

Previous queue, now closed:

Items 7–15 are closed:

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

- Full gate `Logs/20261204-220533/verification.md` on `9d628dd`: **PASS**, 1571 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 201.6 s, Wayland 15.7 s, headless screenshots 52.8 s.
- (previous) Full gate `Logs/20261204-213752/verification.md` on `be7314d`: **PASS**, 1571 passed,
  3 pending stubs, 0 real failures, 0 build errors; XTEST 199.8 s, Wayland 15.8 s.
- (previous) Full gate `Logs/20261204-200923/verification.md` on `8eb3d66`: **PASS**, 1568 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 202.9 s 75/75, Wayland 21.1 s.
- (previous) Full gate `Logs/20261204-182907/verification.md` on `b5cbc9f`: **PASS**, 1566 passed, 3 pending
  stubs, 0 real failures, 0 build errors; XTEST 204.2 s, Wayland 15.7 s.
- Editor: one shape per edit, ~6 ms per keystroke at 10k lines in a dev build. Re-measured after the
  split on `be7314d`: 9 edits, one shape each, median 6.5 ms (max 10.6 ms); first frame 9 ms.
- GUI benchmark (`scripts/gui_bench.py`, D248; run with `REGOLITH_BENCH=1`): 50 edits shape once
  each, shape median 0.5 ms (rich note) / 5.7 ms (60-line note); the 2,000-note vault is 5.6 ms,
  so typing does not rescan the vault; every file type loads, `slow 0`, 122.7 s.
- Actions: 204 measured, median 0.1 ms, p95 3.4 ms. Gate `perf` lines on `be7314d`: frame build
  avg 0.2–2.0 ms, `slow 0` against the 16 ms budget, rss 241–271 MB.
