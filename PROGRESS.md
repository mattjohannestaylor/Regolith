# PROGRESS — open work

## Owner question: approve updating AGENTS.md's release tarball layout

`AGENTS.md` still pins the old `Licenses/` + `share/` layout and cannot be edited without the owner's explicit approval. **Proposed exact replacement for the `## Release tarball layout` section** (everything from that heading through the closing code fence and nothing else):

````markdown
## Release tarball layout

The release tarball is a portable, self-contained install directory. Do not add, move, rename or drop files without owner approval.

```text
Regolith-<version>-x86_64/
├── LICENSE.md
├── Regolith
└── Data
    ├── Cache
    ├── Logs
    ├── Models
    ├── State
    ├── libpdfium.so
    ├── settings.toml
    └── share
        └── icons
            └── hicolor
                ├── 128x128
                │   └── apps
                │       └── regolith.png
                ├── 16x16
                │   └── apps
                │       └── regolith.png
                ├── 24x24
                │   └── apps
                │       └── regolith.png
                ├── 256x256
                │   └── apps
                │       └── regolith.png
                ├── 32x32
                │   └── apps
                │       └── regolith.png
                ├── 48x48
                │   └── apps
                │       └── regolith.png
                ├── 512x512
                │   └── apps
                │       └── regolith.png
                ├── 64x64
                │   └── apps
                │       └── regolith.png
                └── scalable
                    └── apps
                        └── regolith.svg
```

`LICENSE.md` is the repository's combined GPL-3.0-or-later, PDFium and CommitMono licence with `THIRD_PARTY_NOTICES.md` appended. `Regolith` is the application binary. The application keeps everything it needs and writes inside this folder: `Data/` holds `Logs/`, `Models/`, `Cache/`, `State/`, `settings.toml`, `libpdfium.so` and the icons, and nothing is written outside the install directory. Vaults are ordinary folders on the user's system; a test vault opens as a temporary copy under `Data/Cache/test-vaults` and is deleted when closed. The tarball layout is produced and verified by `packaging/linux/tarball.sh`.
````

Answer: approve / edit / leave as is. Until then `AGENTS.md` remains unchanged and the packaging README notes the conflict. Debug builds keep the platform state root (`$XDG_STATE_HOME/regolith` on Linux) for development and tests, with `REGOLITH_DATA_DIR` as the override; release builds use `<executable folder>/Data`.

## Open findings

- [ ] X1 Seen once: keys handled about 4 s late right after the quick switcher opened. Five repeats gave 13 to 119 ms. Cause unknown.
- [ ] D8 rest: link rename has no journal; a crash between the link edits and the move leaves links to the new name.
- [ ] D15 rest: `gc --auto` runs on the user's repository (git starts it itself).
- [ ] D18 rest: a save still separates hard links.
- [ ] C6 rest: all attachments of a PDF are unpacked at once.
- [ ] E16 rest: lazy continuation (`> quote`, then a line without `>`) is a paragraph of its own in the editor and in print.
- [ ] E18 rest: the parse and the shape list cover the whole note at each key: about 30 ms at 1 MB, 60 to 120 ms with 8,700 headings.
- [ ] E22 structural: three markdown recognisers (`md-syntax`, the engine, `md-transforms`) can disagree.
- [ ] E23 rest, missing against Obsidian: vim mode, several carets, folding of code.
- [ ] U37 rest: a column chooser for Bases. U31: the first zoom of a PDF.
- [ ] U46: some English texts are not in the message catalog; no user sees a difference while there is one language.
- [ ] U62 rest: a save by key and the first save of a note still wait for the disk on the window's thread.
- [ ] U71 structural: per-tab state is mirrored on the window and moved by hand; the split is proposed in `1-ui.md`.
- [ ] T6 rest: the corrected CI file has never run, because no remote is set.
- [ ] T8: about 16 acceptance functions assert on source text.
- [ ] T14 rest: the gate passes with a dirty tree (it names the number of paths); fuzz targets need a nightly toolchain and are not run.
- [ ] T17: `req_ocr_5_a_failed_extraction_surfaces_as_one_operation_failed_event` fails instead of saying NOT RUN without `REGOLITH_PDFIUM`. The gate sets it.
- [ ] Small: a stray separator before a wrapped toolbar group; the rows of Backlinks and Tags are all built at once; the PDF find bar has larger text; image editing has no undo limit check; crate comments and `deny.toml` still name the design document that is not in the repository; AGENTS.md was not changed.
- [ ] Not yet looked at live: mouse side buttons, unsaved diagrams and pictures at closing (D23), dropping files, scales above 125 %, notes of other vaults, Tags panel, picture editor with JPEG and WebP.

## Blocker awaiting owner decision

- `AGENTS.md` `Release tarball layout` section approval (exact wording above).
- `scripts/check-licenses.sh` now fails on three unmaintained transitive dependency advisories (`chrono` 0.4.45 RUSTSEC-2026-0543, `instant` 0.1.13 RUSTSEC-2024-0384, `rustls-pemfile` 2.2.0 RUSTSEC-2025-0134, all reached through gpui/gpui-pre; no safe upgrade exists). Bans, licences and sources pass, and none is a vulnerability. Decide whether to accept them as ignores in `deny.toml` (with reasons beside the existing unmaintained notices) or change the toolkit; not ignored without approval. Evidence: `Logs/20261224-233200/20261224-233654_scripts_check-licenses.sh.log` and 0.5.3 D363 in `CHANGELOG.md`.

## How to work here

- `unset WAYLAND_DISPLAY DISPLAY` before cargo, the app or a harness: `wayland-1`, `:0` and `:1` belong to the owner's desktop. Never open windows or take captures there.
- One cargo command at a time, through `cargo xtask logged`. In this container `/etc/alternatives/ld` is missing, so prepend `/workspace/tmp/ldbin` (`ld -> /usr/bin/ld.bfd`) to `PATH` for cargo; set `REGOLITH_PDFIUM=/workspace/release/Regolith-0.5.1-x86_64/libpdfium.so`.
- Headless sway is installed under `~/.local/share/regolith-sway/usr/bin/sway` for real-window tests; never use the owner's displays.
- Everything temporary goes in `/workspace/tmp`. The capture harness draws in software, so a gate run is no proof for the GPU.
- AppImage and the Windows release are deferred until after the tarball; keep AppImage self-contained.

## Not covered by any audit so far

`editor-engine` bidi, a11y, `syntax.rs` and most of `element.rs`; a 1 MB single line; `editor-core` display, decor and regex; `md-syntax/yaml.rs`; `app-ui/src/sync.rs`; most of `window/diagram.rs` and `window/state.rs`; `workspace/src/instance.rs`; index query code; the later parts of `vcs/src/git.rs`; Windows behaviour; most acceptance-test bodies; `testkit`; `xtask/src/main.rs`; `media` ops, edit and batch; `blocks` query spec, data and schema; most of `render-diagrams`; `printing.rs`, `blockviews.rs`, `embed.rs`, `sidebar.rs` and `graph.rs` in full; `docs/user`; GPUI and the other third-party sources.

## Open items carried over from before this run

- Owner D155 visual review and sign-off, including the recorded judgement calls in `docs/contributor/visual-review.md` (duplicated note name in header/tab, 55-icon formatting bar density).
- Desktop-only checks this container cannot run: the Orca screen-reader walkthrough, fractional scaling on the owner's Fedora desktop, and Windows.
