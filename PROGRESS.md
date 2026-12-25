# PROGRESS — open work

## Current work: 0.5.5, 1920x1080 first

Owner, 2026-12-25, verbatim: "the real important ratio / size is 1080p" and "lets make sure the 1920x1080 preview is the default one to test and examine going forward. not sure if we need to update documentation, code, or someting else?"

- [x] F1 Look at the main screens at 1920x1080. Found and fixed: Escape left a menu open while a note had the keyboard; the end of a note was cut off when a card arrived between measuring and drawing; Settings kept its 620 px in a window with room for more; a PDF page action could take the page before the one shown.
- [x] F2 The real-window harnesses (XTEST and Wayland) run at 1920x1080 by default: every fixed click position measured again, reference images made again and looked at. A scenario that is about a narrow window says so and keeps 1280x720.
- [x] F3 Docs name 1920x1080 as the size to test and look at. `AGENTS.md` needs the owner's approval: propose the wording in chat.
- [ ] F4 Version 0.5.5, changelog, full gate, commit. A new release build needs the owner's word.

## Open findings

- [ ] X1 Seen once: keys handled about 4 s late right after the quick switcher opened. Five repeats gave 13 to 119 ms. Cause unknown.
- [ ] X2 Harness, each seen once in 0.5.4 with the cause unknown: `appearance-all` lost one click under six parallel sessions; the headless sway could not bind its IPC socket in the Wayland step (six repeats passed).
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
- [ ] Small: a stray separator before a wrapped toolbar group; the rows of Backlinks and Tags are all built at once; the PDF find bar has larger text; image editing has no undo limit check; crate comments and `deny.toml` still name the design document that is not in the repository.
- [ ] Not yet looked at live: mouse side buttons, unsaved diagrams and pictures at closing (D23), dropping files, scales above 125 %, notes of other vaults, Tags panel, picture editor with JPEG and WebP.

## How to work here

- `unset WAYLAND_DISPLAY DISPLAY` before cargo, the app or a harness: `wayland-1`, `:0` and `:1` belong to the owner's desktop. Never open windows or take captures there.
- One cargo command at a time, through `cargo xtask logged`. In this container `/etc/alternatives/ld` is missing, so prepend `/workspace/tmp/ldbin` (`ld -> /usr/bin/ld.bfd`) to `PATH` for cargo; set `REGOLITH_PDFIUM` to the `Data/libpdfium.so` of the newest folder in `/workspace/release/`.
- Headless sway is installed under `~/.local/share/regolith-sway/usr/bin/sway` for real-window tests; never use the owner's displays.
- Everything temporary goes in `/workspace/tmp`. The capture harness draws in software, so a gate run is no proof for the GPU.
- AppImage and the Windows release are deferred until after the tarball; keep AppImage self-contained.

## Not covered by any audit so far

`editor-engine` bidi, a11y, `syntax.rs` and most of `element.rs`; a 1 MB single line; `editor-core` display, decor and regex; `md-syntax/yaml.rs`; `app-ui/src/sync.rs`; most of `window/diagram.rs` and `window/state.rs`; `workspace/src/instance.rs`; index query code; the later parts of `vcs/src/git.rs`; Windows behaviour; most acceptance-test bodies; `testkit`; `xtask/src/main.rs`; `media` ops, edit and batch; `blocks` query spec, data and schema; most of `render-diagrams`; `printing.rs`, `blockviews.rs`, `embed.rs`, `sidebar.rs` and `graph.rs` in full; `docs/user`; GPUI and the other third-party sources.

## Open items carried over from before this run

- Owner D155 visual review and sign-off, including the recorded judgement calls in `docs/contributor/visual-review.md` (duplicated note name in header/tab, 55-icon formatting bar density).
- Desktop-only checks this container cannot run: the Orca screen-reader walkthrough, fractional scaling on the owner's Fedora desktop, and Windows.
