# Acceptance criteria and invariants: where each stands

`traceability.md` is generated, and for each `AC-` and `INV-` ID it lists the crates whose test files *mention* the ID. A mention is not proof. This page says, ID by ID, what is behind it.

The specification (`ARCHITECTURE_AND_DESIGN.md`) is kept outside the repository, so the repository holds the wording of only some IDs, in code comments. An ID is marked here as having a named test only when the repository itself says what the ID means and an existing test checks exactly that. No test is written for an ID whose wording nobody here can read: a test written for a guess would pass without proving anything.

## Named in 0.3.28

These six IDs already had a test that checks them. The test now carries the ID in a comment, which is what the generated table looks for.

| ID | Test | Crate |
|---|---|---|
| AC-VIS-1 | `req_vis_1_no_raster_file_exists_outside_the_allowlist`. `scripts/check_raster.py` makes the same check. | app-ui |
| INV-ATOMIC | `req_vlt_3_a_crash_at_every_step_of_a_save_leaves_the_file_entirely_old_or_entirely_new` | vault-core |
| INV-ED-2 | `inv_ed_1_offsets_inside_a_concealed_range_snap_to_its_edges_by_affinity`, which asserts `is_caret_valid` is false inside the range | editor-core |
| INV-ED-3 | `inv_ed_3_copy_yields_exactly_the_buffer_bytes` | editor-core |
| INV-ED-4 | `inv_ed_4_display_lines_tile_the_source_without_gaps` | editor-core |
| INV-PERF | `req_grph_3_a_settled_layout_does_no_work_and_moves_nothing` | graph |

## Mentioned before 0.3.28

36 IDs were already mentioned in the tests of a crate. This page does not re-judge them: AC-BLK-2 (blocks); AC-BLK-3 (blocks); AC-DAILY-1 (workspace); AC-ED-1 (text-buffer); AC-ED-2 (editor-core); AC-ED-3 (editor-core); AC-GIT-1 (vcs); AC-GIT-2 (vcs); AC-GIT-3 (vcs); AC-QRY-1 (blocks); AC-QRY-3 (blocks); AC-QRY-4 (blocks); AC-QRY-5 (blocks); AC-SRCH-4 (index); AC-VLT-1 (vault-core, workspace); AC-VLT-2 (vault-core); AC-VLT-3 (vault-core); AC-VLT-4 (vault-core); AC-VLT-5 (vault-core); AC-WIN-1 (app-ui, workspace); AC-WIN-2 (app-ui, workspace); AC-WIN-3 (app-ui, workspace); AC-WIN-4 (app-ui, workspace); AC-WIN-5 (app-ui, workspace); AC-WIN-6 (app-ui, workspace); INV-ARCH-1 (cli, editor-core); INV-BLK-1 (blocks); INV-BLK-2 (blocks); INV-ED-1 (editor-core); INV-ED-5 (editor-core); INV-GIT-1 (vcs); INV-NOWRITE (cli, vault-core, workspace); INV-RT (editor-core, md-transforms, tasks, text-buffer); INV-RT-1 (editor-core, text-buffer); INV-RT-2 (text-buffer); INV-RT-3 (md-transforms, tasks).

## Not covered yet

| ID | What is missing |
|---|---|
| AC-BLK-1 | No wording in the repository. Needs the specification text. |
| AC-BLK-4 | No wording in the repository. Needs the specification text. |
| AC-BLK-5 | Manual: the screen-reader walkthrough for blocks (`docs/contributor/screen-reader-walkthrough.md`, 7.3). Needs a person with a screen reader. |
| AC-ED-4 | No wording in the repository. Needs the specification text. |
| AC-ED-5 | Hint: the smart-typing keys (`crates/md-transforms/src/contract.rs`, REQ-TBL-2, REQ-TBL-3). The `req_cmd_3_smart_*` tests are the likely cover; not confirmed against the wording. |
| AC-ED-6 | No wording in the repository. Needs the specification text. |
| AC-ED-7 | Hint: the 1 MB and 5 MB budgets (CHANGELOG 0.4.x). `req_ed_14_a_5_mb_note_opens_and_edits_within_budget` is the likely cover; the budget itself needs the reference machine (owner task). |
| AC-ED-8 | Hint: the fixed accessibility walkthrough in `crates/testkit/src/a11y.rs` (5.12, E6). The walkthrough data exists; a test that runs it against the editor's accessibility tree is not written, and the tree itself is not built (UNFINISHED_WORK 3). |
| AC-ED-9 | Hint: the image fixtures in `crates/testkit/src/images.rs` (E9). Needs the specification text. |
| AC-ED-10 | No wording in the repository. Needs the specification text. |
| AC-GIT-4 | No wording in the repository. Needs the specification text. |
| AC-GIT-5 | No wording in the repository. Needs the specification text. |
| AC-PERF-1 | Performance: needs the reference machine and its measured budgets (owner task). |
| AC-PERF-2 | Performance: needs the reference machine and its measured budgets (owner task). |
| AC-QRY-2 | No wording in the repository. Needs the specification text. |
| AC-SRCH-1 | No wording in the repository. Needs the specification text. |
| AC-SRCH-2 | No wording in the repository. Needs the specification text. |
| AC-SRCH-3 | No wording in the repository. Needs the specification text. |
| AC-SRCH-5 | No wording in the repository. Needs the specification text. |
| AC-VIS-2 | Hint: the visual-material audit (`req_vis_2_4_6_*`). Needs the specification text to confirm. |
| AC-VIS-3 | No wording in the repository. Needs the specification text. |
| AC-VIS-4 | Hint: icons are vector (`req_vis_4_icons_are_vector_path_data_with_a_text_stand_in`); whether custom chrome may be stricter than the toolkit allows is open (UNFINISHED_WORK 3). Needs the specification text. |
| INV-ED-6 | Named in `crates/editor-core/src/contract.rs` as one of INV-ED-1 to INV-ED-6; its wording is not in the repository. Needs the specification text. |
| INV-HTML | No wording in the repository. Needs the specification text. |
| INV-INDEX | No wording in the repository. Needs the specification text. |
| INV-QRY-1 | No wording in the repository. Needs the specification text. |
| INV-WIN-1 | No wording in the repository. Needs the specification text. |
| INV-WIN-2 | No wording in the repository. Needs the specification text. |

## What closes these

- **The specification text** closes 22 of the 28 IDs above, the ones whose row says "Needs the specification text". Put `ARCHITECTURE_AND_DESIGN.md` beside the repository (`scripts/check_traceability.py` already looks there), or send the acceptance and invariant tables, and a test for each can be written the way the REQ tests are.
- **The owner** closes the ones that need a person or the reference machine: the screen-reader walkthrough (AC-BLK-5) and the measured budgets (AC-PERF-1, AC-PERF-2, and the budget side of AC-ED-7).
- **Code that does not exist yet** closes AC-ED-8: the editor has no accessibility tree of its own (UNFINISHED_WORK, section 3).
