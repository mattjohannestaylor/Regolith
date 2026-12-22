# Regolith's changes

This is a local copy of `ratex-gpui` 0.4.2, the visual formula editor behind Insert → Blocks → Formula editor (D360).

- Upstream: https://github.com/packetThrower/ratex-gpui, commit `b38d3969f2942bd0cd140a8e026e5db82f451b5d` (`.cargo_vcs_info.json`).
- Crates.io archive SHA-256: `13717f7472d81a4a434e8d8e7d38da3652573167f823f2e760cf1c2a32512296`.
- Licence: MIT; the unchanged upstream `LICENSE` is retained. `README.md` and `API.md` are upstream's and describe upstream.

Why a copy: upstream draws with `ratex-render` and `ratex-svg`, which look for fonts on the computer and bring a second rasterizer. Regolith already draws formulas with its own backend, and the editor and the note must show the same picture.

## Changes

- `Cargo.toml` is written by hand: no `ratex-render`, `ratex-svg` or `image`, no example. The original is `Cargo.toml.orig`.
- `src/render.rs` holds only the types. The host gives the editor a function that draws (`Draw`).
- `src/editor/view.rs`: a docked layout for a dialog (`MathEditor::docked`), with a scrolling formula area that follows the caret and the symbols under it; the events `Changed`, `Submit` and `Cancel`; `root`, `set_root`, `insert_row`, `selected_row`, `select_all`, `undo_redo` and `typing_command` for the host; Delete, Home and End; a name and a tooltip on every symbol button.
- `src/editor/cursor.rs`: `insert_all` and `delete`; Backspace at the start of an empty structure removes it, so one upstream unit test puts the caret before the fraction another way.
- `src/editor/input.rs`: a typed `/` puts the term before the caret over the line, so `a/b` is a over b; upstream left it in front of an empty fraction, and its unit test for that is changed. A character typed over a selection replaces it (`view.rs`).
