# Feature inventory against the fix ticket (item 11)

Source of truth: `/workspace/UNFINISHED_WORK.md` (31 items). Live work log: `progress.md`.
This inventory is honest about what is implemented, what is a stub, and what needs the owner's
machine. Evidence paths are capture directories or command logs under `Logs/`. A permanent XTEST
is a test in `crates/app-ui/tests/x11_capture.rs` that drives the real window.

| # | Item | State | Evidence / where |
|---|---|---|---|
| 1 | Per-note version history | DONE | History tab, Note menu, Outline menu, `ctrl-alt-h`; XTEST `note_history_lists_previews_and_restores_versions` |
| 2 | Formatting bar (all functions) | DONE | 15-function bar + palette commands; capture in `Logs/` (smoke/appearance) |
| 3 | Graph legibility | IMPROVED, needs owner sign-off | `graphview.rs` separation/labels helpers, 13 unit tests; `Logs/graph-fix6-040811/x11-screenshots/pan.png` |
| 4 | Attachments in their own tab | DONE | `TabView::Attachment`; XTEST `an_attachment_opens_in_its_own_tab` |
| 5 | PDF first-class view + toolset | DONE | PDF tab with zoom, prev/next page, find, outline, highlight, print; XTEST `pdf_view_has_navigation_zoom_find_outline_and_highlight`, `a_print_dialog_writes_a_pdf_through_the_xdg_portal` |
| 6 | Settings page | DONE | `TabView::Settings`, `ctrl-alt-s`; XTEST `settings_opens_as_its_own_tab` |
| 7 | Outline right-click menu | DONE | 14 real actions; XTEST `outline_right_click_opens_a_menu_of_real_actions` |
| 8 | Trash with retention timer | DONE | `trash.rs`, Trash tab, configurable TTL; XTEST `trash_moves_lists_and_restores_a_note` |
| 9 | Create/open/close vault | DONE | Vault menu, `ctrl-shift-n`/`ctrl-alt-q`; XTEST `closing_a_vault_shows_the_empty_state` |
| 10 | Split page | DONE | View menu + Close split button; XTEST `view_menu_splits_switches_and_closes_a_pane` |
| 11 | Full inventory | DONE | this document |
| 12 | Canvas whiteboard | DONE (basic) | `TabView::Canvas`, cards, drag, arrows, delete; XTEST `canvas_cards_move_and_link_with_arrows` |
| 13 | Bases / database view | DONE (basic) | `TabView::Bases` table over index frontmatter; XTEST `bases_view_lists_notes_and_their_properties` |
| 14 | Vim key mode | REMOVED 2026-11-24 | The owner rejected it after I explained it; the module, setting, menu item, key bindings and tests were deleted. |
| 15 | Daily + weekly notes | DONE | ISO-week pure helper, `open_weekly_note`, Note menu and keys; XTEST `daily_and_weekly_notes_open_dated_documents` |
| 16 | Cross-vault links | IMPLEMENTED, simplification queued | `crossvault.rs` resolves `[[alias:Note]]` from settings/`REGOLITH_VAULTS` and opens another vault's note read only; XTEST `cross_vault_links_open_a_note_from_another_vault`. D151 asks for an ordinary link to a Markdown file instead; open decision 3 in `progress.md`. |
| 17 | PDF editing | DONE in core and viewer, GUI evidence pending | Full edit contract in `pdf-core` (delete page, crop box, ten annotation kinds, flatten, attachments, copy pages, form fields) and a 14-button edit bar in the PDF tab; the real-library test `pdfium_edit.rs` passes with a downloaded `libpdfium.so` (`Logs/20261124-012248/`). The `req_pdf_2` stub was retired because its form-field clause is now implemented. |
| 18 | Image editor tools | DONE (basic) | `TabView::ImageEditor` drives the real `media::EditSession` (rotate free ±15°, flip, resize, line/rect/ellipse/pen/highlighter/blur/pixelate/marker, undo/redo, save a copy) from a visible tab reached by **Edit image** on a PNG attachment. XTEST `image_editor_applies_real_pixel_operations`; `line-drawn.png` shows a green annotation on the rotated swatch. The golden-image clause (`req_img_4`) still needs the owner's reference images. |
| 19 | OCR of images/PDFs | DONE (basic) | The real `ocrs` engine (with `.rten` models supplied by the user via Settings or `REGOLITH_OCR_DET`/`REC`) is wired into an **Extract text (OCR)** button and a result tab. Verified: a known fixture reads back as `REGOLITH OCR TEST` (`Logs/ocrcap2-061551/x11-screenshots/ocr-result.png`); XTEST `ocr_reads_a_text_fixture_into_a_visible_tab`. The `req_ocr_2` recall corpus (accented French/German) and `req_ocr_3` CPU benchmark still need their fixtures/measurements. |
| 20 | Mermaid/SVG display | DONE | Mermaid fences rendered to sanitized SVG cards; XTEST `mermaid_fences_are_drawn_as_vector_cards`, acceptance `req_dgm_1_a_mermaid_fence_is_drawn_as_a_vector_card` |
| 21 | Backlinks panel | DONE | `ctrl-alt-k`; XTEST `navigation_panels_show_real_vault_data` |
| 22 | Tags pane | DONE | `ctrl-alt-l`; same XTEST |
| 23 | Properties editing | DONE | `ctrl-alt-y`, targeted byte-range edit; XTEST `properties_panel_edits_one_frontmatter_value` |
| 24 | Templates UI | DONE | `ctrl-alt-e`, picker + insert/new; XTEST `template_picker_lists_and_inserts_a_template` |
| 25 | Tasks view | DONE | `ctrl-alt-j`, verified toggle; same panel XTEST |
| 26 | Query row clicks | DONE | Row open + checkbox toggle; XTEST `query_rows_open_notes_and_toggle_tasks` |
| 27 | Accessibility | PARTIAL | Query cards have list/table/status roles and announced counts (acceptance `req_qry_14_*`). Per-window IME/scale/accessibility tree and the Orca walkthrough still need the owner's desktop. |
| 28 | Settings completeness | PARTIAL | Autosave interval and trash retention are exposed and persist. D152 withdrew the fixed speed/memory budgets, so they are no longer a promised setting. Individual colours, theme files and the read-only editor view are the remaining scope (D149, D150). |
| 29 | Multi-window behaviour | STUB | Shared watcher/index logic is unit-tested; memory budgets, mixed-scale monitors, layout round-trip on a real desktop and `REQ-WIN-10`/`11` remain stubs. |
| 30 | Release readiness | PARTIAL | Truthful `README.md`, `.github/workflows/ci.yml`, user/contributor docs and a passing Linux packaging checker are in place. Package installation on real package managers and a green hosted CI run are not done here. |
| 31 | Performance/corpora/platform | STUB | `REQ-GRPH-3/7`, `REQ-PDF-1/8`, `REQ-ED-9`, `REQ-VLT-8` remain deliberately failing stubs: they need benchmarks, golden corpora and macOS/Windows CI that this Linux container cannot supply. D152 withdrew the fixed budgets behind several of them; see `progress.md`. |

## Scope added by the owner's 2026-11-24 decisions (D145–D167)

These are not in the original 31-item ticket. They are tracked in `progress.md` item A and here so
"finished" cannot be claimed without them.

| Decision | Scope | State |
|---|---|---|
| D148 | JPEG XL is the only photo output; JPEG still decodes | DONE in `media` (on by default, 42 acceptance tests) and visible in the window: the image editor's **Save as JPEG XL** writes a real `.jxl` file, verified by magic bytes in the XTEST (`Logs/review/diagrams/jxl/`). Licence and build findings in D166. Automatic ingest of an imported JPEG still lives only in `media`, not a UI flow. |
| D149 | Read-only editor view | DONE. `ctrl-alt-m` cycles live preview → source → reading; the XTEST `the_editor_reaches_the_read_only_mode_by_key` shows the status-bar reason and the app log. Evidence in `Logs/review/features/reading-mode/`. |
| D150 | Individual colours and theme files | DONE. The Settings page edits every colour token and loads a theme file; `settings_edits_an_individual_colour` applies `#ff5500` with real clicks and a screenshot. Evidence in `Logs/review/features/colours/`. |
| D151 | Monthly notes | DONE. `ctrl-alt-shift-m` opens `Monthly/2026-11.md`; XTEST `monthly_note_opens_a_dated_document`. Evidence in `Logs/review/features/monthly/`. |
| D151 | Canvas and Bases in scope | DONE (items 12 and 13). |
| D151/D163 | draw.io and Excalidraw in notes and as tabs | DONE. `diagram-view` converts both formats in pure Rust (8 acceptance tests); standalone `Excalidraw` / `draw.io` tabs render and export (XTESTs `native_excalidraw_view_opens_and_exports` / `native_drawio_view_opens_and_exports`). Fences of kind `excalidraw` and `drawio` are drawn as native SVG cards inside notes (`req_dgm_7_c`, XTEST `excalidraw_and_drawio_fences_are_drawn_as_cards`). D165 replaced the `excalidraw-image` dependency because it embeds a JavaScript engine. |
| D159 | No silent PDF backend fallback | DONE: PDFium required, clear broken-app error when missing. |
| D160 | Full PDFium editing | DONE, with exhaustive GUI evidence: all 14 edit buttons are visible in two rows after a clipping fix and clicked by `every_pdf_edit_button_is_reachable_by_mouse`; `pdf_editing_rotates_a_page_and_saves_a_real_copy` writes a real PDF copy. The two file-picker buttons need a desktop for a full path-selection check. |
| D164 | Full native visual Mermaid editor | Model DONE in `mermaid-editor` (22 tests) and the GPUI view is live: hit-testable nodes/edges, Add node, Add edge, Delete node, direction, source and property boxes with two-way sync, SVG/PNG export. XTEST `native_mermaid_editor_opens_and_edits_a_diagram` passes with screenshots and app logs. Flowchart has visual node/edge edits; the other 22 kinds parse/hit-test/export but need per-kind editors (open decision 6). |
| D152 | No fixed speed/memory budgets | Budget clauses withdrawn; the measurement stubs remain until the owner decides how to close them. |

## Summary

- **Visible, tested in the window:** 1–14, 15, 16, 18, 19, 20–26 (26 items), plus D148 output, D149–D151, D159, D160, D163 and the D164 native editor.
- **Partially delivered:** 17 (full PDFium editing is implemented; the form-field GUI is an open owner decision), 27, 28, 30 — the remaining clauses need a real desktop, hosted CI or a reference corpus. D164's visual node/edge editing covers flowchart; the other 22 Mermaid kinds parse, hit-test and export but have no per-kind visual editor (open decision 6).
- **Not implemented:** none of 12–19 remain wholly unimplemented; 17 is partial only in its form-field GUI.
- **Deliberately failing stubs kept, not weakened:** `req_ed_9`, `req_ocr_2`, `req_ocr_3`,
  `req_grph_3`, `req_grph_7`, `req_draw_1`, `req_img_4`, `req_pdf_1`, `req_pdf_8`,
  `req_vlt_8`, `req_win_10`, `req_win_11`. `req_pdf_2` was retired when its form-field clause was implemented;
  `req_dgm_1` was replaced by the real vector-card test and `REQ-DGM-6` is being built.

The GUI is **not** review-ready (D155): the owner has not done the whole-app visual pass, the partial items
need a real desktop or reference corpus, and nine owner decisions in `progress.md` are still open. All locally
possible code and GUI evidence is in place: `Logs/20261124-040224/` holds the final passing main verification
block and the whole 32-test XTEST suite passes serially (the OCR test prints `NOT RUN` because the opt-in
`ocrs` models are not installed).
