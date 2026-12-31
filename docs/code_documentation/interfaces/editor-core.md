# editor-core contract

Requirements: REQ-ED-1, 2, 3, 5, 6, 11, 12, 13; reveal rules R1 to R5 (5.5); INV-ED-1 to INV-ED-5.
Code: `crates/editor-core/src/contract.rs`. Tests: `crates/editor-core/tests/acceptance.rs`.

## What it is

The headless editor: buffer, syntax, selections, reveal state, overlays and the display map, kept
consistent. No window, no GPU. `editor-ui` drives it; the acceptance tests of 5.13 drive it too.
If an existing engine is adopted (D1), this contract is what its adapter must do observably, and
the same tests apply (5.11). If the engine decision changes, the contract stays and the adapter changes.

## Shape

- `Decoration { range, kind, priority, source }` with the kinds of 5.5 (mark, conceal, line style,
  inline widget, block widget, fold, gutter). Overlays from other subsystems use the same type.
- `DisplayMap`: display lines made of segments (text, substitution, inline box, concealed, block
  slot) that **tile** the source without gaps. Positions are a display line and a column counted in
  grapheme clusters of the displayed text; geometry (pixels, hit testing) belongs to the adapter.
- `Editor`: `apply`, `execute(Command)`, `toggle_task`, `undo/redo`, `selections`, `set_composition`,
  `set_overlay`, `decorations`, `display_map`, `copy`, `find`, `replace_all`, `folds`.
- `concealed_ranges` is a small implemented helper for tests and callers.

## Decisions

- **Reveal rules as tested.** Inline: an element is revealed when an endpoint of a selection is
  inside it or touches its boundary; so a caret at 2 or 10 reveals `a **bold** b` (element 2..10),
  a caret at 1 or 11 does not. Select-all reveals only elements at its endpoints. Block markers
  (`# `, `> `) are revealed when the caret is on their line; a blockquote or callout section's
  markers reveal when a selection endpoint is anywhere inside the section. An unrevealed bullet
  shows a glyph and an unrevealed task box is a checkbox widget. Block widgets (table, math, Mermaid,
  image and the registered block fences such as `base`) show their output while the caret is outside
  and swap to source when it enters (R3). During IME
  composition the reveal state is frozen (R4). Revealing never changes the buffer or the version (R5).
- **Modes.** `LivePreview` is the default. `Source` conceals nothing. `Reading` is read-only
  (`EditorError::ReadOnly`). Switching keeps selections and history and never edits the text.
- **Widget edits go through `toggle_task`** `[A]`: it replaces exactly the status character. A space
  becomes `x`; `x` or `X` becomes a space; any other status becomes `x`. One undo step.
- **A fold is the range that is hidden** (the body under a heading), kept beside the note
  (`state.toml`), never in it, and not an undoable edit (REQ-ED-13).
- **Purity (INV-ED-5).** Decorations and the display map depend only on text, selections, mode,
  composition flag and overlays. A test reaches the same state by two routes and compares.
- Undo grouping (REQ-ED-11) is the buffer's typing rule, observed through the editor.

## Not in this contract yet

Layout, scrolling, hit testing, font handling, IME and bidi caret movement: all `editor-ui`
(REQ-ED-4, 7, 8, 9, 10). Their tests are pending stubs.

## Changed by D49 (while writing `workspace`)

The contract re-exports the `text-buffer` types that appear in its signatures (`Transaction`, `Applied`,
`Selection`, `Version`, `Origin`, `OpenError` and the rest), so crates that may depend on `editor-core` but
not on `text-buffer` can name them. The `Editor` trait gains `to_bytes`, `is_dirty`, `mark_saved` and
`reload`, which a document needs to save exact bytes, know whether it is dirty and reload from disk
(REQ-VLT-5), and there is a constructor `open_editor(bytes)`.

## Smart typing and paste (0.1.3, D51)

`Editor::type_key(Key)` returns `Ok(None)` when the key has no smart meaning at the caret or a composition is
active. `Editor::paste(payload, mode, options)` replaces the primary selection as one undo step. `PasteMode::Smart`
asks `convert_paste` (a URL over a selection, spreadsheet data, HTML); `SmartConfirmed` is the same after the user
confirmed a large conversion; `Plain` inserts `text/plain` untouched and never consults conversion (REQ-XLS-3).
