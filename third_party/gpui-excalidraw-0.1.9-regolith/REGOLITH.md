# Regolith offline patch

This is a local copy of `gpui-excalidraw` 0.1.9, pinned by `crates/app-ui/Cargo.toml` so the standalone
Excalidraw tab remains the real upstream editor required by D161 and D179.

- Upstream VCS commit: `2641e1b9c00b51e5e8329094a7d88cd1223ed630` (`.cargo_vcs_info.json`).
- Crates.io archive SHA-256: `9f1263a9ed4ac326e959a5c8eb1b11de7116e8f618963e0b49d167cb5ce5d7f2`
  (the value recorded for the registry package in `Cargo.lock` before this path dependency).
- Licence: MIT; the unchanged upstream `LICENSE` is retained.
- Font licences: `Virgil-Regular.ttf` carries the SIL Open Font License 1.1 in its name-table metadata.
  Excalifont is independently licensed under the same SIL Open Font License 1.1. The bundled TTF's name
  table omits the licence fields, but its copyright, family, version and identifier match the official
  Excalidraw source's generated metadata comment at
  `packages/excalidraw/fonts/Excalifont/index.ts`, which contains the copyright and full OFL text. That notice
  is retained beside the font as `assets/fonts/LICENSE-Excalifont.txt`; the crate's MIT licence is not used
  as evidence for the font. Virgil's notice, from its name table, is `assets/fonts/LICENSE-Virgil.txt`.

## Build change

`build.rs` names the icons through `CARGO_MANIFEST_DIR` when the generated code is compiled, instead of writing absolute
paths, so a copied build cache still works on another machine. The icons are the same.

Compared with the crates.io archive on 2026-12-22 (D360): apart from this file and the two font licences, nothing else differs.

## Functional changes

### No sign-up link (D184 / REQ-OFF-1)

`src/ui/editor.rs::render_welcome` no longer renders the `wl-signup` row. Its click handler spawned
`xdg-open https://excalidraw.com`, which violates Regolith's zero-network rule. The 23-line row was deleted;
the local Open, Help and Collaboration rows remain. The editor, scene model, tools, history, serialization,
exporters, icons and fonts are otherwise unchanged by this.

`req_off_1_excalidraw_welcome_has_no_sign_up_or_url_opener` in `crates/app-ui/tests/acceptance.rs` guards
this patch. The existing real-editor acceptance test and XTEST scenarios continue to exercise D161/D179.

### Colours in the dark theme (D360)

`src/ui/canvas.rs` and `src/ui/editor.rs`: with the dark theme the canvas shows every colour of the drawing through the filter
the web editor uses (`dark_mode_color`, which this crate had for exports only). Before, the default line colour `#1e1e1e` was
drawn as it is on `#121212`, so new shapes and most files made elsewhere could not be seen. `export_background` gives the
paper of the file and not the dark theme's, for the same reason. The opacity of a shape applies to its lines too. The file keeps
its colours.

### The keyboard stays in the host's box (D367)

`src/ui/editor.rs`: upstream takes the keyboard on every draw, which is right for a window of its own. In Regolith a box opened
over the drawing (Go to note, search, Settings, a rename) lost the keyboard at once, and the typed letters became tools and
strokes in the drawing. `set_keyboard_elsewhere` tells the editor that a box of the window has the keyboard; while it is set
the editor does not take it. A click on the drawing still does.

### Pictures in an export stay inside the file (D360)

`src/render/export.rs` writes a picture's `dataURL` into the SVG only when it is a `data:image/` address. Upstream writes any
text, so a drawing could make an export read a local file or name a remote address.
