# Visual review

D155 makes the whole-app review a single owner pass at the end. This file is the agent's record of
what was looked at, what was found, and what was fixed first, so that pass starts from evidence
instead of a fresh audit. A verdict here is a reading of real captures; it is not the owner's
sign-off and does not replace D155.

## Contract

D213 (owner, 2026-12-03) fixes the visual direction:

- **Dark only.** There is no light theme, no auto mode and no separate high-contrast switch. The one
  shipped theme is `dark`, kind `HighContrast`.
- **Crimson is the identity and the interaction colour.** Ground `#070203`, surface `#17070b`, text
  `#e9edf1`, muted `#c9bdc1`, accent `#ff2b3b`, border `#8a5a62`, selection `#3d080f`, link `#ffb3b3`,
  error `#ff8a8a`, focus ring `#ffe0d6` (the selection token was darkened from `#7a0f1f` in D358 so text,
  muted text, links and errors clear 7:1 on selected rows).
- **Other colours mean something.** Green `#5ffa68` is success/yes only; amber `#ffd166` warns; blue
  `#8ecbff` informs; charts use a red ramp rather than a green one.
- **Terminal language.** CommitMono, flat surfaces, 2 px corners (D233), 1px borders, one accent. Menus
  and dropdowns have no drop shadow. Filled primary actions use a deep tint of the accent
  (`#6a1219`) with the theme's own text colour (`#e9edf1`).
- **Contrast is measured, not eyeballed.** `theme.rs` rejects a theme whose text, muted text, link or
  error is under 7:1 against the ground, the surface or an opaque selection, or whose
  accent/border/focus ring is under 3:1 against the ground or the surface. Translucent selection tokens
  are skipped for the selection check because they composite over the surface.

Measured on the shipped palette: text 17.52:1, muted 11.32:1, link 12.12:1, error 9.08:1,
accent 5.55:1, border 3.65:1, focus ring 16.57:1, text on the accent fill 10.42:1. On the `#3d080f`
selection: text 14.39:1, muted 9.30:1, link 9.96:1, error 7.46:1, accent 4.56:1. On the `#17070b`
surface: text 16.66:1, muted 10.76:1, link 11.53:1, error 8.64:1.

### Solid controls (D366, 0.5.4)

The owner asked whether controls should be a solid colour so that they stand out from text on the same background. They now do, and every button keeps a hard visible outlined border at rest and on hover:

| Ground | Colour | What stands on it |
|---|---|---|
| Page | `#070203` | The note, a picture, a board: what the user made |
| Chrome | `#330b11` | Rows that hold controls: menu row, formatting bar, tab strip, panel headers, page toolbars, status bar |
| Control | `#57383e` | A button at rest; `#6e555b` under the pointer |
| Red fill | the accent's deep tint | "On", or the one main action. Nothing else is solid red |

Measured: text on chrome 14.91:1, muted text on chrome 9.64:1, text on a button 8.75:1 and under the pointer 5.73:1. A button's fill against chrome is 1.71:1, so shape and spacing carry it as well as colour. Unit tests in `window/components.rs` pin the `look()` border tokens. Every plain button variant (`Secondary`, `Ghost`, `Toggle`, `Icon`) uses the 1 px `border_strong` outline at rest and on hover, and a closed menu-bar title uses the same `border_strong` outline; the primary, danger and on-toggle states use their own state colour (`accent`/`error`). The solid fills replace the earlier fill-less outlined buttons of the "terminal language" above; CommitMono, flat surfaces, small corners and the one accent stay.

## The size to look at

1920x1080 is the size that counts (owner, 2026-12-25, D368). Test and judge every surface there first. The XTEST and Wayland harnesses open their window at 1920x1080, and their click positions and the reference images are measured at that size. The one exception is `toolbar-overflow`, which is about a window with too little room and runs at 900x720 with UI scale 1.25 (`SMALL_SIZE`/`SMALL_WINDOW` in `scripts/x11_capture.py`). Check a narrower window as a second step, when a change can run out of room.

## Surfaces and verdicts

Headless captures are layout evidence only, not visual sign-off.

D262 (QA-1, QA-2): every verdict below reads a real 1280x720 X11 capture from the gate run
`Logs/20261207-155022/` (`x11-screenshots-<scenario>/<file>.png`), against the Linux release plan's spec for that
surface (CommitMono, the D254 type roles and border tokens, the D255 components). PASS means the capture matches the
spec; a difference is a FAIL with the difference written out; ACCEPTED means the owner has accepted that difference
as a deviation and the decision is named in the row. The six surfaces with committed reference images
(`fixtures/visual-reference/x11/`) are also checked pixel by pixel on every gate (QA-4).

| Surface | Verdict | Closes | Evidence |
|---|---|---|---|
| Top row (menus, square save icon buttons, vault folder button) | PASS | HDR-1, VAULT-4 | The row starts with the fifteen menus (File, Edit, Find, Insert, View, Graph, PDF, Mermaid, Excalidraw, draw.io, Canvas, Bases, Note, Vault, Settings) with no brand mark, and right-aligns four square `Size::Bar` icon buttons: Autosave (`autosave`, clock arrow), Instant save (`instant-save`, bolt), Save (`save`, floppy disk) and the vault folder; the active note's title stays in the tab strip and the window title, and the controls wrap to a second line on a narrow window. |
| Formatting toolbar | PASS (D358 re-check) | TB-1…TB-5 | Fresh captures `Logs/20261215-214659/x11-screenshots-formatting/format-h1.png` and `x11-screenshots-toolbar-overflow/overflow-open.png`: the grouped 62-button row and its `»` overflow menu draw from the shifted top row; Reading mode hides the bar through `formatting_bar_visible` (`crates/app-ui/src/shortcuts.rs:25`), shown by the fresh `x11-screenshots-reading-mode/reading-shown.png` capture and covered by the `reading-mode` XTEST. |
| Menus and dropdowns | PASS (D358 re-check) | MENU-1 | Fresh captures `Logs/20261215-214659/x11-screenshots-graph-controls/graph-menu.png` and `x11-screenshots-menu-rows/`: the dynamic Graph menu has its own title, 26 px rows, disabled rows, minimum width and clipped content, with the checked toggle slot in the toggle menus; hover-close is covered by `menus_close_after_the_pointer_leaves_them`. |
| Search / switcher / palette / slash overlays | PASS | OVL-1 | reference `search-overlay.png`, `overlay-click/switch-shown.png`: 640 px panel over a dimmed window, Esc keycap, query match in the link colour (D358, was accent) |
| Note: properties card, links, callouts | PASS | ED-1, ED-2, ED-3, ED-4, ED-7 | `properties-card/card-closed.png`, `card-open.png`, `broken-tooltip.png`, `callouts/settle-collapsed.png`: card closed with summary, alias-only link, muted dashed unresolved link, tinted callout with icon and right chevron, autolink without brackets |
| Note: chart and HTML card | PASS | ED-5 | `save-button/00-before.png`: CommitMono titles, axes and card text; "A safe HTML block with a link." keeps its spaces |
| CJK file and note names | ACCEPTED as a deviation (D264) | ED-6 | `sidebar/tab-properties.png`: kana and kanji share the text colour (peak pixel equal to Latin rows); the installed Noto Sans CJK is the variable face and draws visibly thinner than CommitMono. The owner accepted the weight difference on 2026-12-08 (D264); no font is bundled |
| Note: tables | PASS | — | reference `toolbar-table.png` (regenerated in D267): the Alignment table draws "Centre" on one line in its own column, `Left`/`Centre`/`Right` headers each wider than their word; `notes__Tables.md.dark.png` of the headless capture shows the same |
| Right sidebar | PASS | SURF-2, SURF-10, SURF-11, SURF-14 | reference `sidebar-backlinks.png`, `sidebar/tab-properties.png`, `tab-history.png`, `sidebar/no-note.png`: five icon tabs, header, plain snippets with the term in the link colour (D358, was accent), key column, "No note selected" off a note |
| Version history pane and turn-on card | PASS | — | `history/history-page.png`, `history/saves-shown.png`, `history-version.png`, `history-ask/card-shown.png`, `history-ask-decline/history-page.png`: versions listed newest first with `version` rows and a preview panel, Show recent saves and Pin in the pane header, a 440 px centred card with Turn on and Not now over the note, and the pane's own Turn on version history in the no-repository empty state |
| Status bar | PASS | VIS-7 | `editing/settle-typed.png`: `● Unsaved`, the tab's message, `Ln 1, Col 4 · 77 words`; empty on Trash and Settings |
| Tasks | PASS | SURF-3 | `panel-controls/task-toggled.png`: checkbox rows, `note · line N`, no template task |
| Frontmatter Index | PASS | SURF-4 | `frontmatter-index/sorted.png`: table with Note and one column per key, empty cells, sort arrow |
| Templates | PASS | SURF-1 | `templates/selected.png`: Daily and Meeting rows, both actions in the title row, disabled until a row is chosen |
| Trash | PASS | — | `trash/settle.png`: "deleted 7 Dec 2026, 14:55", per-row Restore and Delete forever, Empty trash in the title row |
| Graph | PASS (D358 follow-up) | SURF-5 | `graph-controls/map-view.png`: VIEW/FILTER/LOCAL groups as toggles, every edge on its nodes, no label over another label or a node. D358 follow-up draws each label on a rounded surface-coloured backing with 4 px reserved padding (`crates/app-ui/src/window/graph.rs`), visible in `Logs/20261215-214659/screenshots/surfaces-125-1280x720/surface-graph.dark.png`; the label-overlap placement still omits crowded labels |
| PDF | PASS | SURF-6 | `pdf-tools/fit-width.png`, `fit-page.png` of `Logs/20261208-214014/` (D265): PAGE is Previous page · `1 / 2` box · Next page, ZOOM is Zoom out · % · Zoom in · Fit width · Fit page, and the file opens fitted to the pane's width with 16 px margins (`362%` at 1280x720 with both sidebars); the page box takes a typed number and Enter jumps |
| Image editor | PASS | SURF-7 | `image-editor/double.png` of `Logs/20261208-214014/` (D265): the tool rows match; `swatch.png 98x98 400%`, the fitted zoom capped at 400 % with the same percentage in the status bar (`98 × 98 · 400%`), and a drag lands where the pointer is |
| Mermaid editor | PASS | SURF-8 | `mermaid-editor/mermaid-source-box.png`: arrowheads at the target ends, the board fills the pane, the sidebar stays |
| Canvas | PASS | SURF-9 | `canvas/canvas-empty.png`: 24 px dot grid and the centred hint |
| Attachment | PASS | SURF-13 | `attachment/attachment-handed-off.png`: `288 B · SVG image`, Open with default app and Reveal in file manager, SVG scaled to its box |
| Settings | PASS | SURF-12 | reference `settings-top.png`, `settings-controls/vault-section-shown.png`: section links, retention in words, wrapped Help |
| Vault picker | PASS | VAULT-1…VAULT-5 | reference `vault-picker.png` (regenerated in D265): Back button, logo, Open/Create, recents with dates; the status line "Choose a vault to begin" is the main window's 24 px Caption bar (D261), not the old larger text |

## 1920x1080 pass (D242, item 9)

This pass was made while the live XTEST suite still ran at 1280x720; since D368 it runs at 1920x1080.
For the wider pass the headless harness opens each surface through the window's own methods, so no
coordinate is invented. `every_surface_is_drawn_at_both_reference_sizes`
(`crates/app-ui/tests/screenshots.rs`) runs all fifteen surfaces at 1280x720 and 1920x1080 and
three width-sensitive pages at 1920. Evidence: `Logs/20261204-204640/screenshots/`, contact sheets
`surfaces-1280x720-contact-sheet.png` and `surfaces-1920x1080-contact-sheet.png` (a `montage` of the
`surface-*.dark.png` files). The D358 follow-up adds `surfaces_and_pages_render_at_ui_scale_125`
(`Logs/20261215-214659/screenshots/surfaces-125-1280x720/` and `surfaces-125-1920x1080/`, plus
`pages-1920x1080-125/`): at 125 % the formatting row overflows through the `»` menu, the Settings
card scrolls inside its 620 px cap, the graph labels keep their backing and the 1920 pages draw
without clipping.

| Surface | Verdict | Evidence |
|---|---|---|
| Editor, prose and headings | PASS | `surface-editor.dark.png`; the text measure stays readable and the outline keeps its 245 px column |
| Settings | PASS after the width fix | `surface-settings.dark.png`; the page is capped at 1020 px and centred, so Help lines are about 110 characters instead of 150; the 1280 layout and every measured Settings click are unchanged |
| Graph (map) | PASS for chrome and label backing; the final label taste call is the owner's D155 sign-off | `surface-graph.dark.png`; the 960x640 map stays centred as designed, the toolbar fits, and the empty right band is the fixed map surface. D358's label placement omits a label when it would overlap another label or circle; the follow-up paints a rounded surface-coloured backing under each label with reserved padding (`surface-graph.dark.png` of `surfaces-125-1280x720/`) |
| History / Trash / Templates | PASS, empty states | `surface-history.dark.png`, `surface-trash.dark.png`, `surface-templates.dark.png`; each names its state; the vault has no git history, no trash and only the two template files. D268's grouped list and timeline are checked in a real window instead: `x11-screenshots-history/saves-listed.png` shows the day header above the saves, and `timeline-drawn.png` the day bands, ticks and the selected version |
| Properties / Backlinks / Canvas | PASS | `surface-properties.dark.png`, `surface-backlinks.dark.png`, `surface-canvas.dark.png`; rows and the empty canvas keep their left alignment and do not stretch |
| Attachment | PASS | `surface-attachment.dark.png`; the SVG is centred on the page and visible on the dark ground |
| PDF | PASS after the error fix | `surface-pdf.dark.png` (with `REGOLITH_PDFIUM`); the page is centred in the pane, the outline is left-aligned, and a missing-engine reason now wraps instead of running off the right edge |
| Top menu | PASS | `surface-menu.dark.png`; the dropdown is flat, square and 1 px bordered at the wider size |
| Command palette | PASS | `surface-palette.dark.png`; the 512 px left panel and its selected row are unchanged |
| Mermaid editor | PASS | `surface-diagram.dark.png`; the board is content-sized (640x420 for the sample) and the toolbar fits |
| Pages at 1920 | PASS | `pages-1920x1080/blocks__Rich blocks.md.dark.png`, `notes__Tables.md.dark.png`, `日本語のノート.md.dark.png`; chart, table and CJK text draw without clipping |

What the pass found and changed:

1. **Settings Help lines ran 150 characters wide.** Capped and centred at 1020 px, the 1280 centre
   width, so the 1280 picture and measured clicks are identical (`surface-settings.dark.png` before
   and after; the page starts at x 292 in both).
2. **A PDF failure reason ran past the right edge.** It now wraps in a column under the message
   (`surface-pdf.dark.png` with the engine absent, before the fix).
3. **The capture accumulated tabs, not the app.** One tab per surface pushed the tab strip wider than
   the window and moved centred content off-centre. The capture closes every tab but the active one
   after each surface; the app's own tab behaviour is unchanged.
4. **No new owner judgement calls.** The graph label collisions, the 62-icon formatting row, the
   repeated note name and the embedded Excalidraw palette remain as recorded above.

The 125 % pass is a headless scale pass; fractional scaling on the owner's real Fedora desktop,
Windows, and the Orca screen-reader walkthrough remain part of D155.

## What is still open for D155

- Owner review of the whole app and sign-off (the only review gate).
- The two judgement calls above: the duplicated note name in the header and active tab, and the
  62-icon formatting bar density.
- Desktop-only checks: the Orca screen-reader walkthrough, fractional scaling on the owner's Fedora
  desktop, and Windows.

Fixed in D358 and its follow-up and no longer open: the formatting bar hides in Reading mode; the
top row, formatting-toolbar and menu captures have fresh PASS verdicts; graph labels carry a
surface-coloured backing (`crates/app-ui/src/window/graph.rs`); the embedded Excalidraw card has a
white backing with an acceptance regression test (`req_dgm_6_excalidraw_svg_has_a_white_backing`)
and the standalone editor follows the dark theme (`scene.set_theme(Theme::Dark)`); custom controls
take keyboard tab stops with a cream focus ring, verified by
`every_surface_tabs_through_its_controls_with_a_visible_focus_ring`; the 1920x1080 and 125 % scale
pass is automated; selected rows use the darker `#3d080f` selection with 7:1 text; and
menu/overlay/context-menu geometry clips and scales instead of overflowing.
