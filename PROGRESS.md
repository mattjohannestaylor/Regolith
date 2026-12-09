# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

- **MENU-2 (rest)** (owner, 2026-12-09): the six View function submenus and their existing commands shipped (D274). What is still open, each needing a decision before code:
  1. **Open… rows need a file picker.** None exists: the vault picker is a portal *folder* chooser (`crates/app-ui/src/window/picker.rs`), so `menu.pdf_open`, `menu.mermaid_open`, `menu.excalidraw_open` and `menu.drawio_open` (and opening an existing Draw.io file) cannot be menu rows yet. Decision to take: the XDG portal `FileChooser` vs a gpui list over the vault plus a path box. Respect the vault-root containment `open_pdf` assumes or explicitly allow an outside file.
  2. **Print on a PDF tab.** File → Print is still note-only and silently does nothing on a PDF (`print_note` returns at `crates/app-ui/src/window.rs:3230`). Decision: print the PDF's current bytes through the same portal flow, or disable/grey the row on a PDF tab so it stops lying.
  3. **Mermaid edit rows.** Add node, add edge, delete node, direction, edit source, properties, apply source and rename node are toolbar-only; each needs its inline closure extracted into a method the way the PDF and graph rows were (`crates/app-ui/src/window/diagram.rs:615-718`, `846-882`). Low risk, mechanical.
  4. **Graph "whole vault" toggle** (`toggle_local` only toggles; `show_local_graph` sets local) and separate rows for the text/tag filter boxes; the four filter toggles and the filter row already shipped.
  5. **Canvas persistence.** Cards and arrows are in memory only (`crates/app-ui/src/window/state.rs:977`), so there is no save/open-existing row. Decide the file format and whether it lives in the vault.
  6. **Surface-aware enabling.** Every function row is listed in every state and is a no-op when its tab is closed (like the toolbar). Decide whether rows should grey out with a reason instead; that needs a per-row enabled predicate in `menu_row`, which the menu table does not have yet.
  7. **The moved rows now cost two clicks** (View → Graph → Graph). The owner's design chose this; if it reads badly, the alternative is duplicating a one-click row with a second id, which the inventory gate accepts but the palette then lists twice.

- **REL-5**: the owner's run on the reference machine — fresh state folder → picker, reopen, Dolphin double-click, log location.
- **REL-6**: no release artifact is built or replaced until the owner approves the next release; the 0.4.2 tarball in `/workspace/release/` stays as it is. The owner runs the release build. The owner asked for `cargo clean` on 2026-12-09 (`target/` had reached about 40 GB); it deletes only the build cache, never `Logs/` or the release folder, and the next build is cold.
- `docs/contributor/visual-review.md` is the evidence record for the owner's D155 pass; it is not a sign-off.
