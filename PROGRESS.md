> **OWNER INSTRUCTION (verbatim, 2026-12-24):** alright here is what were going to do. forget the selectable models folder. The install dir should look like this. LICENSE.md, Regolith, and /Data. 3 top level items. INSIDE the /Data folder we should have /Logs, /Models, /Cache, /State, settings.toml, and any other necessary data needed to operate this application. This install directory needs to be portable and self contained. NOTHING outside that folder structure on the system. NOTHING. When opening the test vault it should create a TEMPORARY copy in one of those folders wherever you want but when that vault is closed in regolith it gets deleted since it's just a test vault. There are no permenant vault copies vaults are folder locations on the users system.

# PROGRESS — open work

## Current work (2026-12-24): portable self-contained install directory

Owner directive (verbatim above): install directory has exactly three top-level items: `LICENSE.md`, `Regolith`, `/Data`. Inside `/Data`: `/Logs`, `/Models`, `/Cache`, `/State`, `settings.toml`, and any other data needed to operate the app. Nothing may be written outside that folder. Test vault opens as a temporary copy under `/Data` and is deleted when that vault is closed in Regolith; no permanent vault copies. Keep AppImage (self-contained); AppImage and Windows release come after the tarball is fixed and rebuilt.

Status: complete for the tarball release and committed on `main` (D362 in `CHANGELOG.md`). Implementation done; targeted fmt, clippy, test and script checks pass; release build finished clean with no warnings; `Regolith-0.5.2-x86_64.tar.gz` rebuilt (SHA-256 `4f2799d7cf5d6e2204a788836a94abf31d36a2b3e026ac0e631c0741e889158f`, 40 members, top level exactly `Data`, `LICENSE.md`, `Regolith`). Final Xvfb smoke run from the unpacked archive with isolated empty `HOME`/`XDG_*`/`TMPDIR` folders outside the install stayed alive until timeout, logged the vault picker in `Data/Logs`, placed single-instance files in `Data/State/run`, and put Mesa shader cache + NVIDIA GLCache in `Data/Cache`; every isolated outside folder stayed empty. Not run: `cargo xtask verify` and the real-window XTEST/Wayland suites (headless sway installed; suites not run). AppImage and the Windows release are deferred until after this tarball; AGENTS.md stays unchanged until the owner answers the question below.

### Owner question: approve updating AGENTS.md's release tarball layout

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

Completed work and decisions are in `CHANGELOG.md`; only still-open items are kept here. This file is the working memory of the running overhaul: read it first after a compaction.

## Owner instruction (verbatim, 2026-12-22)

> I'm pulling your frontier intelligence into this project. Treat EVERYTHING adversarially. This was done by dumber hy4, deepseek 1014, and a little deepseek
> 1214. The problem is the
> UI work isn't great which is largely where you come in. You're going to do a comprehensive audit of the entire application focusing on the UI, test suite,
> backend functionality, and ops especially library safety. You have full architect and coding authority here and full gpu access. Do literally whatever you
> need to do. The goal is to make this the best application to do this kind of markdown work and beat obsidian. Be thorough. Update progress.md with this instruction, then lay out your plan in progress.md so you have a long term
> structure to work through and keep it updated as your working memory so it survives compaction. Be thorough and visually QC your work. Ensure test coverage
> etc etc. Sounds good?

Ground rules the owner sent with it (verbatim):

> No subagents if you can help it ongoign but you may dispatch 5 initial auditing sonnet subagents to do that first bulk audit input since there's a LOT of code to check here. Please put my instructions at the top of PROGRESS.md verbatum and keep it updated as it's your working memory between compactions. Your whole plan and checklist should go in there so you have something to ground yourself as you're running largely unattended overnight. Any actual owner decisions without a clear correct answer (most are clearly correct one way and dont need my input then) please pick your recommended default and queue them in PROGRESS.md for us to review tomorrow when this is finished.

(The first paste of the prompt described a Python/Slint/Iced app. The owner confirmed it was meant for another repository; nothing from it applies here.)

Added by the owner mid-run (verbatim):

> you as opus will probably want to do a second qc pass over the UI as well since that's the major issue i see. Missing buttons, incomplete menus, bad styling and position etc. then compare with the subagent so there's two sets of eyes.
Later messages of the owner on 2026-12-22 (verbatim, in order):

> /workspace/tmp should be your temp folder for anything not /tmp

> present all decisions with a no jargon explanation now for me to override if necessary

> 3 permission given. all other suggestions good and approved.

> and you know what if we have LaTeX support lets make sure we have an equation/math input editor option yes? There are some simple rust libraries available look online.

> make sure you're keeping progress.md up to date.

> stop at the next convenient moment and update progress.md moving all finished work to the changelog entry.

> continue

## State: FINISHED and merged into `main` (owner, 2026-12-23: "yeah we should have the single main branch ready to go.")

- **All work is in `CHANGELOG.md`, version 0.5.0, decision D360.** `main` was moved forward to the head of `overhaul-2026-12-22` (`c7c8494`). Not pushed: the repository has no remote.
- **Full gate on `9c90e4d`** (the last commit that changes the app): exit 0, 2117 passed, 3 approved stubs, 0 failures, 0 blocked. Evidence: `Logs/20261223-000212/`, and `verification.md` in `/workspace/tmp/audit-2026-12-22/`.
- **Release package for testing:** `/workspace/release/Regolith-0.5.0-x86_64.tar.gz` with its `.sha256`. Unpacked and used in a private display (formula, PDF, vault search, draw.io): no error in its logs. Packed again from `main`: byte for byte the same. Built on Fedora 45, needs glibc 2.44 or newer. In this container `/etc/alternatives/ld` is missing, so a release build needs a folder with a link `ld` to `/usr/bin/ld.bfd` in front of `PATH`.
- The earlier text of this file, with every finding and its anchors, is `/workspace/tmp/audit-2026-12-22/PROGRESS.before-move.md`; the audit reports are in the same folder.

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

## Owner decisions

All fifteen questions are answered and built (D360), and the branch is merged (Q15).

## Incidents (tell the owner again in the final summary)

- About 12:52 UTC, my mistake: `x11_capture.py --update-references --out ...` deleted the parent folder of `--out` and emptied `/workspace/tmp/audit-2026-12-22/`. Nothing outside it was touched. The reports were restored from the session transcripts; the logs `tests2`, `tests4` and `tests5` and old captures are lost. The script is fixed and tested.
- During gate 2, a print test wrote `Welcome.pdf` into a new folder under `/home/agent/kspace/`. It held only that file and was removed; the harness now has a home folder of its own. Earlier harness runs also added entries to the "Recent" list of file dialogs in that home, which are not cleaned.

## How to work here

- `unset WAYLAND_DISPLAY DISPLAY` before cargo, the app or a harness: `wayland-1`, `:0` and `:1` belong to the owner's desktop. Never open windows or take captures there.
- One cargo command at a time, through `cargo xtask logged`; `REGOLITH_PDFIUM=/workspace/tmp/lib/libpdfium.so`.
- The scripts, builds and worktrees of the overhaul are deleted. `/workspace/tmp/audit-2026-12-22/` keeps the reports, the last gate log and `notices.py` (runs `gen_notices.py` without the project's name in its requests).
- Everything temporary goes in `/workspace/tmp`. The capture harness draws in software, so a gate run is no proof for the GPU.

## Not covered by any audit so far

`editor-engine` bidi, a11y, `syntax.rs` and most of `element.rs`; a 1 MB single line; `editor-core` display, decor and regex; `md-syntax/yaml.rs`; `app-ui/src/sync.rs`; most of `window/diagram.rs` and `window/state.rs`; `workspace/src/instance.rs`; index query code; the later parts of `vcs/src/git.rs`; Windows behaviour; most acceptance-test bodies; `testkit`; `xtask/src/main.rs`; `media` ops, edit and batch; `blocks` query spec, data and schema; most of `render-diagrams`; `printing.rs`, `blockviews.rs`, `embed.rs`, `sidebar.rs` and `graph.rs` in full; `docs/user`; GPUI and the other third-party sources.

## Open items carried over from before this run

- Owner D155 visual review and sign-off, including the recorded judgement calls in `docs/contributor/visual-review.md` (duplicated note name in header/tab, 55-icon formatting bar density).
- Desktop-only checks this container cannot run: the Orca screen-reader walkthrough, fractional scaling on the owner's Fedora desktop, and Windows.
