# Reading of the editor requirements against the code (step I)

Method: each requirement's text is checked against the code paths that could violate it, not only against test names.
Verdicts: **holds** (the code path was read and does what the text says, with the test noted), **holds, untested** (the
code was read; no test covers that part), **not implemented** (the behaviour is absent from the window).

## REQ-ED-3: opening, viewing, scrolling and mode switching never modify bytes on disk

Every write of a note in the window was found by searching `vault.save`, `fs::write` and `write_atomic`:

- `window.rs` task toggle (user clicks a task checkbox): a user edit, not a view.
- `window.rs` SaveNote action and the save button: explicit user saves.
- `window.rs` `schedule_autosave`: runs only when `dirty` is set.
- `window.rs` `open_note`: saves the previous note only when `dirty` is set.

Verdict per clause:

- Opening: **holds**. The workspace digest test `req_vlt_8_opening_indexing_and_browsing_leave_the_vault_tree_unchanged`
  compares the vault's files before and after opening and indexing.
- Viewing: **holds**. `editor-core` `req_ed_3_viewing_never_changes_the_text_or_the_version` checks the text and version.
- Scrolling: **holds, untested**. No write call is reachable from scroll handling.
- Mode switching: **not implemented** in the window. The window has no editing-mode switch; `EditorMode` exists in
  `editor-core` but is not reachable from the UI. The clause cannot be violated until the switch exists.

Change made in this step: the SaveNote action called `save()` even on a clean note, rewriting identical bytes and
touching the modification time. It now saves only when `dirty` is set, and logs otherwise.

## REQ-ED-1: live preview is the default; source and reading modes exist; switching preserves caret, selection, scroll and undo

- Verdict: **not implemented** in the window. No mode switch appears in `window.rs`. `editor-core` has the modes and the
  decorations for them; the window does not expose them. This is the largest editor gap found by this reading.

## REQ-ED-2: the buffer is the source of truth; no edit path reserializes a parsed tree

- Verdict: **holds**. Searched editor, transform and app code for reserialisation (`reserial`, `to_markdown`,
  `render_markdown`, `serialize`, `to_source`). The only hit is `md-transforms/src/paste.rs` `to_markdown`, which turns
  pasted table rows into new text: an input transform, not a rewrite of the note's parsed tree.
- Test: `editor-core` `req_ed_2_the_text_is_exactly_what_was_opened`.

## REQ-ED-6: every widget edit maps to a source edit on exactly the intended byte ranges

- Verdict for the **task checkbox**: **holds**. `toggle_task_bytes` (`app-ui/src/blockviews.rs`) first checks a hash of
  the task's line (`verified_toggle`), so an edit against a changed line is refused, and then splices only the edit's
  byte range into the text.
- Tests: `editor-core` `req_ed_6_toggling_a_task_replaces_exactly_the_status_character` and
  `req_ed_6_a_toggle_is_one_undo_step`; `app-ui` acceptance tests for `toggle_task_bytes`.
- Not read: other widget edits (table cells, callouts). Their verdict is open.

## REQ-ED-10: spell-check through the operating system; ignores code and URLs

- Verdict: **tests named, code not read**. `editor-ui` `req_ed_10_code_urls_and_link_destinations_are_not_checked_but_link_text_is`,
  `req_ed_10_frontmatter_math_and_wikilink_targets_are_skipped` and `req_ed_10_a_clean_document_has_no_issues` exist.
  The operating-system spell service is not checked here (it needs the platform).

## REQ-ED-12: find and replace within a note; replace-all is one undo step

- Verdict: **holds**. `editor.rs` `replace_all` builds one `Transaction` holding every match and applies it once, so it
  is one undo step. It refuses in reading mode.
- Test: `editor-core` `req_ed_12_replace_all_is_one_undo_step`.

## REQ-ED-13: folding of headings, list items and callouts; fold state in `state.toml`, never in the note

- Verdict: **storage holds, folding not in the window**. `workspace/src/layout.rs` writes each tab's folds to
  `.regolith/state.toml`. `editor-core` `req_ed_13_folds_are_kept_beside_the_note_and_never_change_it` checks the note
  is unchanged. But nothing in `app-ui` calls `set_folds` or reads folds, so a user cannot fold a heading. Not
  implemented in the window.

## Not yet read in this reading

REQ-ED-4 (fonts), REQ-ED-5 (reveal rules), REQ-ED-7 (IME, bidi, graphemes, emoji, CJK), REQ-ED-8 (accessibility, keyboard,
high contrast, reduced motion), REQ-ED-11 (undo coalescing), REQ-ED-14 (large files: the decorations part is covered in
0.2.24; the budget is the owner's run).

## Gaps this reading found, in order of weight

1. REQ-ED-1: no editing modes in the window (live preview, source, reading).
2. REQ-ED-13: no folding in the window, though the storage is there.
3. REQ-ED-6: widget edits other than the task checkbox are not yet read.

## Correction and findings from the third-party editor (0.2.41)

- **The zorite-editor source is present** at `crates/editor-engine`. Earlier notes in this
  archive said it was missing. That was wrong, and those notes are corrected here.
- **The window's editor is `regolith_markdown_editor_engine::EditorState`**, not `editor-ui`. The window never calls the modes of
  `editor-core`.
- **REQ-ED-1 is blocked by a design decision, not by wiring.** The third-party editor is a live-preview (WYSIWYG)
  editor. Its API has no source mode and no reading mode (`API.md` mentions "edit mode" only). Source and reading modes
  would have to be built on top of it: for example, source mode turns off the decorations, and reading mode makes the
  buffer read-only and draws the document. That needs an owner decision on how far each mode goes.
- **REQ-BLK-17 (block provider) is possible.** `EditorState::set_block_provider(provider)` takes a closure from
  `(kind, source, width)` to an optional `(AnyView, height)`. The adapter has to create GPUI views inside that closure,
  which needs a `Context`. Not written in this release: it cannot be compiled or tested here, so it should be done with
  the build in front of us.

## Updates (0.2.42)

- **REQ-BLK-17 (block provider): the adapter exists in the code.** `window.rs` installs `set_block_provider` on the
  editor (the closure looks up a drawn card by its request id), and card entities are stored in `block_views` when they
  are created. My earlier notes listed this as open; that was wrong. It is written, not compiled, not run.
- **REQ-ED-1 (editing modes): partly built.** Live preview is the default (the editor starts with its styling on).
  Source mode is built: ctrl-alt-m cycles the modes, and source turns the inline styling off through
  `clear_markdown_style`. Reading mode is not built: the editor has no read-only editing. The decision and the route
  for it are D91 in `DECISIONS.md`. Not checked: that caret, selection, scroll and undo survive a mode switch in the
  running app; the editor-core tests cover the model, not the window.

## REQ-ED-13 update (0.2.43)

- The editor's heading folds are kept only for the editor's lifetime and had no public API. A second vendored patch,
  `crates/editor-engine/patches/regolith-fold-state.patch`, adds `folded_headings()` and `set_folded_headings()`. It was checked:
  pristine + both patches reproduces the vendored source exactly.
- **Not done:** the window does not yet save and restore heading folds in `.regolith/state.toml`. The layout file stores
  folds as byte ranges, which is the wrong key for heading folds; it needs a heading-keyed entry.
- **Finding, not fixed:** callout folds (`> [!note]-` / `+`) work by changing the marker in the note's own text. A
  callout fold therefore writes into the note, which breaks REQ-ED-13's rule that fold state never lives in the note.
  Fixing it means changing how callouts are folded, which is a decision for the owner.
- List-item folds: not built in the editor, so not in the window.

## Callouts and folds after 0.2.44 (D92, D93, D94)

- **Callout fold state is not in the note.** The chevron sets the host's state for the callout (`callout_folds`).
  The note's `-`/`+` marker is only the default, changed by the explicit "set default fold" command (ctrl-alt-c to
  collapse, ctrl-alt-o to open). Clicking a chevron therefore never edits the note.
- **Key.** A callout is keyed by its header line without the fold character, so changing the default does not change
  its key.
- **Limitation (accepted).** Two callouts with the same header line share a key, so they fold together. Stored states
  for removed callouts stay in `state.toml` until the user changes them.
- **Where the state lives.** `.regolith/state.toml`, per note, beside the heading folds, and excluded from git (D94).
- **Saved when.** On note switch, on save and when the window closes (D93). Quitting without closing the window is not
  covered.
- **Reading mode.** Folding works in reading mode; the note cannot be changed there.

Verdict for REQ-ED-13 after 0.2.44: heading and callout folds are kept beside the note. Built and written, not compiled
or run in the window.

## Step I, item 3: REQ-ED-4, ED-5, ED-6 (widgets), ED-7, ED-8, ED-11 (0.2.44)

Read against the requirement text and the code that would violate it. Verdicts use the words in the reading-verdicts
key: holds, holds but untested, partly implemented, not implemented, not checkable here.

- **REQ-ED-11 (undo): partly implemented, fixed in 0.2.44 (holds after the fix, untested in the window).** The
  specification says typing coalesces by word. The window edits through the vendored editor, whose `record_edit`
  merged every run of single-grapheme inserts into one step, so a whole sentence undid in one step. The model in
  `editor-core` already had the word rule (`req_ed_11_typing_coalesces_by_word`), and that test does not reach the
  window. Fixed by the fifth vendored patch `regolith-word-undo.patch`: a word that starts after whitespace opens a
  new step, the same rule as the model. Formatting commands are one step and need no change; `req_ed_11_a_formatting_command...`
  is the model test. Not checked in the running app.
- **REQ-ED-7 (IME, bidi, graphemes, emoji, CJK): holds for the parts read.** Composition goes through
  `replace_and_mark_text_in_range`, which is guarded for read-only. Backspace and delete step by grapheme cluster
  (`previous_boundary` and `next_boundary` use `grapheme_indices`), and `record_edit` counts graphemes. Bidi is
  handled by the editor's RTL rows, not read here. Note: `previous_boundary` scans the whole document on every call,
  so a large note makes each keystroke slower. That is a budget question (REQ-ED-9), not a correctness gap.
- **REQ-ED-8 (accessibility): not implemented in the window.** The `editor-ui` tests
  (`req_ed_8_the_screen_reader_reads_what_is_shown_with_roles`, and the two caret and selection tests) check a model,
  not a platform tree. ZG2 says the editor has no accessibility code, and this stays true: GPUI's AccessKit tree is not
  connected to the editor's text, caret or selection. Gap, to log as **ED-8-GAP-1**. Reduced motion is honoured
  (`motion_duration_ms`, which returns zero when `appearance.reduced_motion` is set; holds). High contrast is a theme
  kind with a contrast check (`theme.rs`, WCAG ratio); whether the editor applies it to every colour was not read.
- **REQ-ED-4 (fonts): holds for code, partly read for prose.** Code blocks use the settings' monospace family and fall
  back to `monospace` (window, the editor's code font path). The prose face is not traced in this reading. The
  `editor-ui` test `req_ed_4_code_is_monospace_and_prose_is_proportional` checks the model.
- **REQ-ED-5 (reveal rules): holds by the model tests; the vendored reveal code is not read.** Thirteen reveal tests in
  `editor-core` cover rules R1 to R5, including that reveal never changes the buffer (`req_ed_5_r5_...`). The vendored
  editor has its own reveal logic in `lib.rs` and `element.rs`, which the window uses. That logic is not checked here,
  so the verdict is **not checkable here** for the window.
- **REQ-ED-6 (widget edits): holds for the code-language picker and the task checkbox; the rest not read.** The
  language picker replaces exactly the fence line, keeping its indent (`set_code_lang`). The task checkbox replaces
  one status character (`req_ed_6_toggling_a_task_replaces_exactly_the_status_character`). Image resize (`commit_image_resize`)
  and the table operations (`tables.rs`) are not read. Callout folds no longer edit the note (0.2.44, D92).

### Gaps logged from this item

| ID | Requirement | Gap | Next step |
|---|---|---|---|
| ED-8-GAP-1 | REQ-ED-8 | No screen-reader tree for the editor's text, caret or selection (ZG2). | Build the tree on the GPUI AccessKit API after the stage 1 smoke test. Needs the verified `accesskit` 0.24.1 source. |
| ED-11-GAP-1 | REQ-ED-11 | Fixed in 0.2.44, not yet run in the window. | Owner runs the window test in the bake-off. |
| ED-5-GAP-1 | REQ-ED-5 | Vendored reveal code not read against R1 to R5. | Read `element.rs` reveal paths in a later pass. |
| ED-6-GAP-1 | REQ-ED-6 | Image resize and table operations not read. | Read `commit_image_resize` and `tables.rs` writers. |
| ED-7-GAP-1 | REQ-ED-9 (budget) | `previous_boundary` is O(document) per call. | Cache grapheme boundaries or scan from the caret. |
