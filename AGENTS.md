# AGENTS.md

## DON'T FUCKING TOUCH THIS DOCUMENT WITHOUT MY EXPLICIT APPROVAL LLM!

## User toggles

## Using this file

Read this file in full before starting any task and again before each new handoff. Rules change only on explicit owner instruction: propose the exact wording in chat and apply it only after approval. Temporary instructions go only in "User toggles" at the top, written only by the owner; a toggle overrides any standing rule it contradicts. This file holds standing rules only; current work goes in `PROGRESS.md`.

## Specs and questions

Follow the current handoff or design document to the letter. Do not deviate without the owner's explicit approval. Answer a direct question promptly, directly and thoroughly, from checked facts, never guesses. When the owner must decide something, explain it without jargon and give the options, your recommendation, the reasoning and the evidence.

## Rules

2. Never weaken a test to make it pass; ask the owner.
3. Check the licence before adding a dependency (rule 7). `scripts/check_arch.py` checks names, edges and licences.
4. Never add a path that parses a note and serializes it back (P2).
7. A new dependency needs a license check and a reason recorded in the current version changelog.
8. If reality contradicts the spec, record the evidence in the current version changelog and ask the owner before deviating. Don't stop while work remains unfinished.
9. Documentation (`README.md`, `packaging/linux/README.md`, `docs/user/`, `docs/code_documentation/`) describes current behaviour and usage only. Checks run or not run, verified/not-verified claims, commands, and session/release evidence go only in `docs/changelogs/<version>_changelog.md`.
10. Test Suites and Validation should run on GitHub Actions unless directed otherwise.
11. Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. The harness, screenshot, bench and corpus suites are exempt and keep descriptive names: `crates/app-ui/tests/x11_capture.rs` and `wayland_capture.rs` (they drive the real window and assert on its log), `crates/app-ui/tests/screenshots.rs` (golden captures), `crates/app-ui/tests/gui_bench.rs` and any `*_bench` file, and the corpus runners (`crates/pdf-core/tests/hayro_corpus.rs` and `pdfium_corpus.rs`, `crates/render-diagrams/tests/mermaid_corpus.rs`, and the OCR corpus test in `crates/media/tests/acceptance.rs`); unit tests inside `src/` are likewise outside this rule, which covers the `tests/` acceptance suites. Never `#[ignore]` or weaken one; if one looks wrong, use your brain, THEN ask the owner if necessary.
12. Temporary files go in `/workspace/tmp`, never `/tmp`. This is a Podman VM: `/workspace` is the only folder shared with the owner's machine, so scratch scripts, downloaded tools and throwaway outputs must be placed in `/workspace/tmp` (create it if needed) where the owner can inspect it. Export `TMPDIR=/workspace/tmp` for commands whose children use the system temp folder. Clean up scratch files afterwards. Nothing there counts as evidence.

## Work Loop

Write all of a tasks/handoffs/instruction's code first, then:

1. Format the touched packages.
2. Bump the version and lock entries.
3. Write the `docs/changelogs/<version>_changelog.md` entry.
4. Commit as `<version> - <name>`.
5. Push and run the manual Tests workflow on GitHub Actions; fix any failure and rerun (rule 10).
6. Update `PROGRESS.md` and move ALL finished work to the changelog entry. That's the durable record!
7. PROGRESS.md should be empty after all your work is complete unless otherwise directed.

## Code and builds

- Build the dev profile. Never make a release build without explicit owner authorization.
- Fix the code to pass checks. Do not change the toolchain, dependencies or lint settings unless a concrete change requires it. Check library APIs against the exact version in `Cargo.lock`.
- Do not fork or vendor third-party code without explicit owner approval.
- Run `cargo fmt --check` on touched packages after formatting. Keep `target/`; do not clean it without a reason.
- Call behaviour "implemented" only when verified in source. Comments and docs describe current behaviour.

## Release tarball layout

The release tarball is a portable, self-contained install directory. Do not add, move, rename or drop files without owner approval.

```text
Regolith-<version>-x86_64/
├── Regolith
├── README.md
├── LICENSE.md
├── DEPENDENCIES.md
├── Bin
│   ├── libpdfium.so
│   └── share
│       └── icons
│           └── hicolor
│               ├── 128x128
│               │   └── apps
│               │       └── regolith.png
│               ├── 16x16
│               │   └── apps
│               │       └── regolith.png
│               ├── 24x24
│               │   └── apps
│               │       └── regolith.png
│               ├── 256x256
│               │   └── apps
│               │       └── regolith.png
│               ├── 32x32
│               │   └── apps
│               │       └── regolith.png
│               ├── 48x48
│               │   └── apps
│               │       └── regolith.png
│               ├── 512x512
│               │   └── apps
│               │       └── regolith.png
│               ├── 64x64
│               │   └── apps
│               │       └── regolith.png
│               └── scalable
│                   └── apps
│                       └── regolith.svg
└── Data
    ├── Cache
    ├── Logs
    ├── Models
    ├── State
    └── settings.toml
```

`LICENSE.md` is the single licence document: the repository's AGPL-3.0-or-later, PDFium and CommitMono licences with the generated third-party notices included. `Regolith` is the application binary. `Bin/` is the fixed installation payload (`libpdfium.so` and the icons under `share/icons/hicolor`); the application never writes there. `Data/` is the only writable folder: it holds `Logs/`, `Models/`, `Cache/`, `State/` and `settings.toml`, and nothing is written outside the install directory. Deleting `Data/` leaves a valid install; the next launch recreates the fresh `Data/` skeleton and behaves like a fresh extraction. Vaults are ordinary folders on the user's system; a test vault opens as a temporary copy under `Data/Cache/test-vaults` and is deleted when closed. The tarball layout is produced and verified by `packaging/linux/tarball.sh`.

## Tests

Tests prove the running app by driving it as a user does and checking what it drew, logged and saved. Each case has a control differing only in what the deliverable adds. A pass through a fallback, stub or disabled feature is a failure. Waits key on published state, not sleeps. A new test needs an approved handoff or owner approval; coverage required by `scripts/check_ui_coverage.py` counts as approved. A failure is "pre-existing" only when the version changelog records it with the key log lines and an owner or ticket. Test and judge the window at 1920x1080 first; a narrower window is a second check.

Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. A small set of `acceptance_pending.rs` stubs still fail on purpose because their interface (a real OCR engine, cross-platform path tests, measured performance budgets) is not yet present; they are named in the test files themselves. They are never weakened or ignored to make a run green. When a contract lands, the real test is written in `acceptance.rs` and the stub is deleted.

## Scope and honesty

Check the owner's rulings in the changelog and approved handoffs before asking or building. Do only the authorized task. Fix small unowned leftovers; list larger unrelated defects in `PROGRESS.md` as work to do. Never invent data, fixtures or results. For missing dependencies, use an explicit unavailable state.

## Blockers

List only real blockers. Keep those needing an owner decision, credential or access. Build missing prerequisites that are yours to build, fix what is clearly broken, and name the later handoff for anything deferred.

## Project files

- **`PROGRESS.md` is the working file, not a record.** It holds current work, owner questions and blockers. Finished work moves out of it.
- **`docs/changelogs/<version>_changelog.md` is the record.** `docs/changelogs/` holds one file per version. The current version's file is the permanent decision, finding and check history for that version: decisions, findings and their key evidence lines are written in the same turn, and it lists checks run and not run. There is no root changelog file.
- **Docs layout.** `docs/code_documentation/` holds the contracts (`interfaces/`) and current code documentation; `docs/changelogs/` holds the per-version changelogs; `docs/user/` holds user documentation. Update affected docs with every change.

## Checkout safety

Inspect a checkout before changing it. Copy or overwrite files one by one, or exclude every gitignored path. Delete only by explicit path.

## Agents

- **The main session orchestrates and owns every command.** It alone runs `cargo`, `cargo xtask`, the product binary (`target/debug/regolith`) and the real-window harnesses (`scripts/x11_capture.py`, `scripts/wayland_capture.py`, the XTEST and Wayland suites), edits `Cargo.toml`, `Cargo.lock`, `docs/changelogs/`, `PROGRESS.md`, `README.md` or this file, and stages or commits. Subagents research, read, draft and review; they never run cargo or a harness, and never commit.
- **Delegate when it is context-efficient.** Subagents keep long or wide reading out of the orchestrator's context: locating the source behind a behaviour, reading a large file or a `Logs/<run>/` log or app log, auditing docs against code, reviewing a diff or a proposed design, sweeping the workspace for every use of an API. Launch independent slices in parallel. Read short files and make the single blocking edit in the main session; a slice that needs a cargo result belongs to the orchestrator because it is the one that runs it.
- **Every brief is scoped with a deliverable.** Before spawning, state the exact question or change, the paths and crates it may touch, what it must return (findings with `path:line` anchors, a proposed diff, a list of call sites, or a named file it writes), and what it must not do. Give it the decision id(s), any relevant `Logs/<run>/` folder, and the rules that bind it (P2, rule 12 `/workspace/tmp`, `req_<area>_<n>_<what>`, never weaken a test). No open-ended "look into this": an unbounded brief produces an unbounded report.
- **Subagents do not decide product behaviour.** They may report a defect or a contradiction; the orchestrator records the decision in the current version changelog and applies the change. A subagent may edit only files its brief names explicitly, and never `AGENTS.md`, `PROGRESS.md`, `docs/changelogs/`, `README.md`, `Cargo.toml`, `Cargo.lock`, `fixtures/visual-reference/` or a migration. It cannot commit, push, bump versions or move handoff documents. The one extra file it may write is its own report.
- **Treat a subagent report as unverified until read.** Its claims are USER-PROVIDED-grade evidence: before acting on them, read the cited lines or check the run/log yourself, and label the result CONFIRMED/INFERRED/UNKNOWN like any other finding. A report that cites no `path:line` is not evidence.
- **Keep commits single-author.** When a subagent returns a patch, the orchestrator applies it, reads the diff, commits, and validates through GitHub Actions (rule 10). The model ID and technique stay out of the changelog and the commit message.
- **Worktrees and reports.** Subagents work in separate worktrees unless there is a good reason not to. Anything beyond "done" goes in a written report file.
- **One cargo command at a time.** Every cargo invocation is serial: the next starts only after the previous exits, because they share one build directory. A backgrounded cargo still owns it, so use that wait for research, docs or design work, and launch subagents only on slices that need no cargo. Run a suite with `--no-fail-fast` once, fix every failure as a batch, then re-run once.
- **Long runs are backgrounded, with three independent guards (owner, 2026-12-10, "belt and suspenders").** Long builds, full test suites, generators and `cargo run` are launched in the background with an explicit tool `timeout` — generous, never unlimited. Around anything that can hang — a test binary, a generator, a ladder of retries — put a hard shell deadline (`timeout -k 10 <seconds> <command>`). And set a one-shot watchdog automation that prompts this session at a deadline past the expected finish: it reports whether the log has an exit line and whether the process is still alive, then deletes itself, and it is deleted as soon as the run reports normally so it never fires twice. If any one guard fails, the other two still end the run and wake the session. A command in that state is never described as running or finished without a log line saying so.
- **Wait with a self-cancelling sleep (owner, 2026-12-10).** The owner explicitly asks you to override the shell tool's advice to end your response and not poll. Launch long commands with `background: true`, never `&` or `nohup`, and note the `PID:` in the result. When there is no other work, run `timeout 100 tail --pid=<PID> -f /dev/null && echo FINISHED || echo STILL-RUNNING` without `background`. On `FINISHED`, read the completion notice and the log. On `STILL-RUNNING`, run the same wait again. If the harness moves the wait itself to the background, do not end your turn: run it again with `timeout 50`. Never use a bare `sleep N`.
- **A timeout kill is not a failed check.** Rerun the command with the correct timeout; never report its partial output as evidence, and never re-derive by hand what the finished command would have logged.
- **A windowed launch is backgrounded and watched.** A game or windowed acceptance launch is started in the background and monitored with the self-cancelling wait above. Give it a timeout much longer than the run is expected to take, with a kill command only as a backstop (`timeout -k 10 <seconds> <command>`).
- **Never stop while work remains**, including while a background command is still running. If there is nothing else to do, run the self-cancelling wait above. Waiting for a build is work, not an idle state.
- **If it is not logged it is not good enough.** No fact is answered from a live-only observation when a log line could record it. Local checks the owner directs go through `cargo xtask logged`, with evidence in `Logs/<run>/` or the app's `regolith-*.log`; validation runs on GitHub Actions, with the workflow run as evidence. A subagent's "it works" is a prompt to read the log or workflow run, not the fact.
- **Write flowing Markdown.** Do not hard-wrap paragraphs or list items into short lines with hard breaks; text editors wrap on display. Code blocks and tables keep the line structure they need.

## Facts to keep in mind

- Name: Regolith. Crates are `regolith-markdown-<crate>`; directories under `crates/` are short (D29).
- Licences: every crate is AGPL-3.0-or-later (D102, D369). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`.
- Reference machine: Fedora 44 KDE, NVIDIA RTX 3060 Mobile plus Intel iGPU, 32 GB RAM. Windows 11 runs in a GPU-passthrough VM. Platforms: Linux first, Windows second; macOS is not supported at all (D107, D46).

## Commands

Test suites and validation run on GitHub Actions through the manual Tests workflow (`.github/workflows/ci.yml`) unless the owner directs otherwise (rule 10). Local cargo commands are only for development work the owner directs, logged with `cargo xtask logged`. `cargo xtask verify` remains the release gate when run:

```
cargo xtask verify
```

It runs the whole matrix in one `Logs/<run>/` folder — the headless checks plus a window build and the real-window XTEST and Wayland suites — and writes `verification.md` and `verification.json`. It exits 0 only when there are no real failures and no blocked layer; a passing but incomplete run exits 2 (failure is 1; D324). `--headless` skips the window and reports the run INCOMPLETE; `--no-wayland` skips only that layer; `--pdfium PATH` names `libpdfium.so` (otherwise `REGOLITH_PDFIUM`, the repository root, `target/debug/` or `../tmp/lib/` is used; without it that layer is reported blocked and the run fails, it is not skipped). `--release` additionally demands a clean tree and no remaining stubs, builds the release binary, and runs `scripts/release_smoke.py` (the portable install from a long host path and an empty working folder: `--test-vault`, File -> Open/Close test vault, log location, temporary copy deletion, and no writes outside `Data/`). Never treat a headless pass as a validated app.

`cargo xtask verify --list` prints the exact steps this checkout would run, in order, with the same flags and preflights (`--headless`, `--no-wayland`, `--pdfium`, the window tools and PDFium); it runs nothing. **That list is the authority — do not copy it into this file.** A copy drifts: the block that used to sit here omitted the real-window suites while `verify` ran them, so a green read of it proved nothing about the window. It also runs every step with default and all features, since the window, PDFium and engine code is only built with `--all-features`.

To run one step on its own during development, prefix it with `cargo xtask logged` so its output is kept in `Logs/` (see Logging below); `verify` already logs every step it runs.

The PDFium corpus step (`crates/pdf-core/tests/pdfium_corpus.rs`) opens and draws every file in `fixtures/pdf-corpus` with the shipped backend and compares a representative set with Poppler's `pdftoppm` (that half prints NOT RUN when `pdftoppm` is absent). It needs `libpdfium.so` like the window does; `verify` skips it only when the PDFium preflight failed.

The OCR tests run for real when the `ocrs` models are installed: `python3 scripts/fetch_ocr_models.py` puts them in the app's model folder (about 12 MB, CC-BY-SA-4.0, not in the repository). Without them those tests print NOT RUN and the OCR stub stays; they never report a pass.

`scripts/check_ui_coverage.py` is the completeness gate for the real-window suite: the Python and Rust scenario lists must match, every scenario must be referenced by a test assertion, and every formatting button must have a measured click. It also runs `scripts/inventory_controls.py`, which requires every clickable control in `window.rs` (buttons, tabs, rows, toolbar entries) to be clicked by a named scenario with a log marker the Rust suite asserts, or to carry a written reason for not being run; add a control without its click and the gate fails. Add a control or scenario without its test and the gate fails. `scripts/test_summary.py` separates the pending stubs from real failures and build errors, and exits 0 only when there are no real failures and no build errors. With no path it reads the newest cargo-test log in `Logs/`; pass a path to choose another. Expected: "REAL failures: 0" and "build errors: 0"; the pending count is the number of stubs. Golden harness, benchmarks and fuzzing: see `fuzz/README.md`.

### Seeing the real window in this container (opt-in, D137)

`docs/code_documentation/` describes both harnesses. In short: the Wayland harness (`wayland_capture`) draws in a headless sway session; the XTEST harness (`x11_capture.py`, D138) adds pointer input via Xwayland and is the one that produces the clickable-evidence PNGs under `Logs/`. Neither weakens a test; both are opt-in features so the normal workspace suite stays headless.

The normal suite uses GPUI's headless harness. To *see* and *drive* the real window, run a headless sway compositor:

```
bash scripts/install_headless_sway.sh          # once, no root: unpacks sway into ~/.local/share
cargo xtask logged cargo build --bin regolith --features window
cargo xtask logged cargo test -p regolith-markdown-app-ui --features wayland-capture --test wayland_capture -- --nocapture
```

This needs `grim`, `wtype` and ImageMagick's `identify` from the distribution. It writes PNGs, the app log, the sway log and `manifest.json` to `Logs/<run>/wayland-screenshots/`. Open a PNG to check what the window drew; the test only asserts that it drew, that keys changed it and that the app logged the action. For a custom session (e.g. a different vault or key sequence) use `python3 scripts/wayland_capture.py --help`. Never weaken this test to make it pass.

The Wayland harness cannot deliver pointer events to GPUI here (no `/dev/uinput`; a `zwlr_virtual_pointer_v1` client and `wlrctl` both failed). To click the mouse controls, use the XTEST harness (D138): it enables sway's Xwayland, runs the app on GPUI's X11 backend and drives it with `xdotool`, writing to `Logs/<run>/x11-screenshots/`.

```
dnf install xdotool grim                         # once, from the distribution
export XDOTOOL_BIN=/usr/bin/xdotool
cargo xtask logged cargo test -p regolith-markdown-app-ui --features x11-capture --test x11_capture -- --nocapture
```

For other pointer sequences use `python3 scripts/x11_capture.py --help` (scenarios: smoke, appearance, tree, graph, pdf, editing, callouts, print), and set `--pdfium /path/to/libpdfium.so` to open the sample PDF. `--scenario print` implies `--portal`, starts a private D-Bus session plus the system's `xdg-desktop-portal(-gtk)` after Xwayland is up, and drives the real GTK folder chooser; pass `--dest DIR` to choose where the PDF lands. Scratch files go in `/workspace/tmp` (rule 12). Function keys arrive as `alt-fN` under Xwayland, so rename is not automated. A plain `xdotool key Return` reaches the editor as Newline; hold the key (`keydown`/`keyup`) to submit a text-box row. The XTEST tests also guard D139 (editor keys are registered after the app's global bindings so `ctrl-c` in a note copies from the editor) and D140 (Print writes a real PDF through the portal).

Never launch on `WAYLAND_DISPLAY=wayland-1`, the owner's desktop: `unset WAYLAND_DISPLAY DISPLAY` before cargo, the app or a harness, because `wayland-1`, `:0` and `:1` belong to the owner's desktop, and never open windows or take captures there. Use the headless harnesses, and confirm from the log which display and graphics adapter were used. The capture harness draws in software, so a gate run is no proof for the GPU.

### Container environment

- The GitHub Actions PAT and the SSH push key are in `.git/` and are gitignored; they are never committed or pushed.
- In this container `/etc/alternatives/ld` is missing, so prepend `/workspace/tmp/ldbin` (`ld -> /usr/bin/ld.bfd`) to `PATH` for cargo; set `REGOLITH_PDFIUM` to a local `libpdfium.so` (for example `Bin/libpdfium.so` from an extracted portable release, or `lib/libpdfium.so` from the pinned PDFium archive).
- Headless sway is installed under `~/.local/share/regolith-sway/usr/bin/sway` for real-window tests.
- The Linux release ships both the self-contained AppImage and the binary tarball; the Windows release ships a portable zip.
- **Older-glibc release builds** (glibc 2.36 for Debian 12/13) run in a Debian 12 bookworm amd64 rootfs unpacked from the Docker Hub `debian:bookworm` layers under `/workspace/tmp/debian-bookworm/rootfs`, because this container's seccomp blocks `chroot` (rootless Podman fails applying layers with `chroot ... operation not permitted`, and has no subuid ranges). Run the rootfs with `unshare -r /usr/sbin/bwrap`, binding the rootfs at `/`, `/proc`, `/dev`, a tmpfs `/dev/shm`, `/etc/resolv.conf`, `/home/agent/.cargo` at `/root/.cargo`, `/home/agent/.rustup` at `/root/.rustup`, the repo at the same path, and `/workspace/tmp/debian12-target` at `/build/target`; clear the environment and set `HOME=/root`, `PATH=/root/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, `CARGO_HOME=/root/.cargo`, `RUSTUP_HOME=/root/.rustup`, `CARGO_TARGET_DIR=/build/target`, `TMPDIR=/tmp`. The host `rustc 1.100.1` needs only glibc 2.17, so it runs in the rootfs. Install `gcc g++ make cmake pkg-config libc6-dev ca-certificates curl xz-utils libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev libvulkan-dev` with `apt-get -o APT::Sandbox::User=root install` (the `_apt` user's `setgroups`/`seteuid` fail in the user namespace), run `cargo build --release --bin regolith --features window --locked` inside, verify `readelf --version-info` shows no `GLIBC_` version above 2.36, then package with the normal host `tarball.sh`/`appimage_release.sh` pointing at `/workspace/tmp/debian12-target/release` and rerun the release smokes. The rootfs and helper script are scratch under `/workspace/tmp` and can be recreated; clean them up after use.

## Logging (every cargo, rustc, rustfmt, clippy and script run)

All cargo and rust commands and all script runs that check the code are recorded in `Logs/` at the repo root, through `cargo xtask logged`. Example: `cargo xtask logged cargo clippy -p <crate> --lib --locked`, or `cargo xtask logged python3 scripts/check_arch.py` for a script. The task is `crates/xtask` (standard library only). Each log begins with the command, the working directory, rustc and cargo versions, the git commit and the number of changed paths, and ends with the exit code. A failure is reported by sending the log file. Logs are not committed. `cargo xtask logged` writes each log into a run folder, `Logs/<run>/`. Set `export REGOLITH_RUN="$(date -u +%Y%m%d-%H%M%S)"` once at the start of a block so its commands share one run folder; a command run on its own is a run of its own. Only the newest five development run folders are kept, and separately only the newest three verification runs (`KEEP_RUNS` / `KEEP_VERIFICATION_RUNS` in `crates/xtask/src/main.rs`), so development logging cannot evict gate evidence; when a new run starts, the older ones are deleted whole. Because old run folders are deleted, copy the key lines of any result you rely on into the current version changelog in the same turn; a log path alone is not a record. The application's own logs (`regolith-*.log`) are not touched by this. `cargo xtask logged` pins the child's `REGOLITH_LOG_DIR` to its run folder, so an app run under it keeps its own `regolith-*.log` inside the run folder; for xtask itself the variable names the base folder run folders are created in, and for the app it names the exact log folder.

### The working tree after a run

For a handoff, format only the touched packages; `cargo fmt --all` is for release runs. Formatting reformats code and the first cargo build writes `Cargo.lock` in cargo's own form, so run formatting first and commit the formatted tree before validation. Then each staged change matches the pushed tree that GitHub Actions validates. Local logs are not committed.

### Version bumps

1. Major versions get the first version number updated.
2. Releases get the second version number updated.
3. Dev commits and incremental versions not user releases get the 3rd version number bumped.
