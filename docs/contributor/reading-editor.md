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
