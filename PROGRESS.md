# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

**The gate runs once, at the end of the ticket** (owner, 2026-12-10): items are coded and their targeted tests run as they land; `cargo xtask verify` is the last step, not a per-item ritual.

## Work queue, in order

- **Canvas rework** — active; `/workspace/canvasreworkticket.md` is the authority (FIXED, owner). The MENU-2 items 1, 2, 3, 4, 6 and 7 and TOOLBAR-SAVE (D281–D287) are finished and shipped; item 5 moved into this ticket. **C1 is done** (`49a770c` document type; the per-tab board and drawn surface with `req_canvas_1_a_board_opens_per_tab_and_draws_its_nodes` and the `canvas-file` XTEST scenario, which passes and whose capture shows the cards and edge). Known follow-ups from C1, all belonging to later phases: edges paint under a group's background (C6 z-order); Add card on an opened file can overlap an existing node because it uses the next grid slot (C2/C4); pan and zoom are not implemented (still C1's read-only claim, so the doc says so); the tree route itself is covered through the same `open_attachment` as the saved-layout route, not by a tree click. **C2 (editing text and file cards) is next:** move/resize/delete through the document, per-tab undo (Q9), the floating text editor with the formatting bar (Q3), save by the save setting (Q10) with the dirty dot and the conflict path.

- **REL-5**: the owner's run on the reference machine — fresh state folder → picker, reopen, Dolphin double-click, log location.
- **REL-6**: no release artifact is built or replaced until the owner approves the next release; the 0.4.2 tarball in `/workspace/release/` stays as it is. The owner runs the release build. The owner asked for `cargo clean` on 2026-12-09 (`target/` had reached about 40 GB); it deletes only the build cache, never `Logs/` or the release folder, and the next build is cold.
- `docs/contributor/visual-review.md` is the evidence record for the owner's D155 pass; it is not a sign-off.

## Owner answers (2026-12-10)

Q1–Q11 were presented with their options and recommendations and answered in one sitting. The canvas answers are written into `/workspace/canvasreworkticket.md`; the save answers are recorded in `CHANGELOG.md` (D284, D286). Kept here so the decisions survive compaction:

- **Q1 b** — Canvas with no board open asks for a name ("Canvas" prefilled) and creates the `.canvas` at the vault root. A board is a normal file in the vault tree, named and stored like any other.
- **Q2 a** — each tab owns its board, like any other file: two boards can be open and are independent.
- **Q3** — a text card keeps its Markdown **inline in the file** (the spec's `text` node; storing it as a separate `.md` file would break Obsidian interop, which the owner caught). It renders through the Markdown renderer, and double-clicking it opens a floating editor with the formatting bar; closing writes the text back. No editor nested inside the zoomed board. **Spike done 2026-12-10:** feasible with one adapter, because the format helpers reach the note through `RootView::editor()` (`window.rs:696`) and the session (`apply_transform_command`, `:3906`); the card editor is a second `Entity<EditorState>` whose transforms run directly on its text, then the node is written on close. No second tab and no fallback needed.
- **Q4 c** — full groups now: create, label, resize, background image/style, and groups inside groups.
- **Q5 a** — a link card shows its URL and opens it in the browser.
- **Q6 a, plus full coverage** — keep unknown nodes and fields untouched on save, *and* implement every JSON Canvas 1.0 node type and field Obsidian writes, so "unknown" should be rare rather than expected.
- **Q7 c + a** — a rename inside the app rewrites the card paths in every board that points at the file; a change made outside the app leaves the card broken, showing its old path with a locate action.
- **Q8 a** — the embed is read-only, pans and zooms, double-click opens the board's tab; `![[Board.canvas|480]]` sets the width and 320 px is the default height.
- **Q9 a** — per-tab undo for structural changes (add, move, resize, delete, edges).
- **Q10** — the board saves by the autosave setting: manual Save, the Autosave interval, or Instant save, whichever is on.
- **Q11 a** — autosave on by default, in the top row; shipped as D286.

