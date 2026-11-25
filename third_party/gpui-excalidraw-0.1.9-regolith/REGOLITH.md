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
  as evidence for the font.

## Only functional change (D184 / REQ-OFF-1)

`src/ui/editor.rs::render_welcome` no longer renders the `wl-signup` row. Its click handler spawned
`xdg-open https://excalidraw.com`, which violates Regolith's zero-network rule. The 23-line row was deleted;
the local Open, Help and Collaboration rows remain. The editor, scene model, tools, history, serialization,
exporters, icons and fonts are otherwise unchanged.

`req_off_1_excalidraw_welcome_has_no_sign_up_or_url_opener` in `crates/app-ui/tests/acceptance.rs` guards
this patch. The existing real-editor acceptance test and XTEST scenarios continue to exercise D161/D179.
