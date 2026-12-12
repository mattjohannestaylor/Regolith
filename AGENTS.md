# AGENTS.md

## DONT FUCKING TOUCH THIS DOCUMENT WITHOUT MY EXPLICITE APPROVAL

## Rules

2. Never weaken a test to make it pass; ask the owner.
3. Check the licence before adding a dependency (rule 7). `scripts/check_arch.py` checks names, edges and licences.
4. Never add a path that parses a note and serializes it back (P2).
7. A new dependency needs a license check and a reason recorded in CHANGELOG.md.
8. If reality contradicts the spec, stop and record a decision before continuing.
10. Run the Rust commands and checks locally and report their real output (D54 revoked 2026-11-22).
11. Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. The harness, screenshot, bench and corpus suites are exempt and keep descriptive names: `crates/app-ui/tests/x11_capture.rs` and `wayland_capture.rs` (they drive the real window and assert on its log), `crates/app-ui/tests/screenshots.rs` (golden captures), `crates/app-ui/tests/gui_bench.rs` and any `*_bench` file, and the corpus runners (`crates/pdf-core/tests/hayro_corpus.rs` and `pdfium_corpus.rs`, `crates/render-diagrams/tests/mermaid_corpus.rs`, and the OCR corpus test in `crates/media/tests/acceptance.rs`); unit tests inside `src/` are likewise outside this rule, which covers the `tests/` acceptance suites. Never `#[ignore]` or weaken one; if one looks wrong, use your brain, THEN ask the owner if necessary.
12. Temporary files go in `/workspace/tmp`, never `/tmp`. This is a Podman VM: `/workspace` is the only folder shared with the owner's machine, so scratch scripts, downloaded tools and throwaway outputs must be placed in `/workspace/tmp` (create it if needed) where the owner can inspect them.

## Agents

- **The main session orchestrates and owns every command.** It alone runs `cargo`, `cargo xtask`, the product binary (`target/debug/regolith`) and the real-window harnesses (`scripts/x11_capture.py`, `scripts/wayland_capture.py`, the XTEST and Wayland suites), edits `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`, `PROGRESS.md`, `README.md` or this file, and stages or commits. Subagents research, read, draft and review; they never run cargo or a harness, and never commit.
- **Delegate when it is context-efficient.** Subagents keep long or wide reading out of the orchestrator's context: locating the source behind a behaviour, reading a large file or a `Logs/<run>/` log or app log, auditing docs against code, reviewing a diff or a proposed design, sweeping the workspace for every use of an API. Launch independent slices in parallel. Read short files and make the single blocking edit in the main session; a slice that needs a cargo result belongs to the orchestrator because it is the one that runs it.
- **Every brief is scoped with a deliverable.** Before spawning, state the exact question or change, the paths and crates it may touch, what it must return (findings with `path:line` anchors, a proposed diff, a list of call sites, or a named file it writes), and what it must not do. Give it the decision id(s), any relevant `Logs/<run>/` folder, and the rules that bind it (P2, rule 12 `/workspace/tmp`, `req_<area>_<n>_<what>`, never weaken a test). No open-ended "look into this": an unbounded brief produces an unbounded report.
- **Subagents do not decide product behaviour.** They may report a defect or a contradiction; the orchestrator records the decision in `CHANGELOG.md` and applies the change. A subagent may edit only files its brief names explicitly, and never `AGENTS.md`, `PROGRESS.md`, `CHANGELOG.md`, `README.md`, `Cargo.toml`, `Cargo.lock`, `fixtures/visual-reference/` or a migration. It cannot commit.
- **Treat a subagent report as unverified until read.** Its claims are USER-PROVIDED-grade evidence: before acting on them, read the cited lines or run the command yourself, and label the result CONFIRMED/INFERRED/UNKNOWN like any other finding. A report that cites no `path:line` is not evidence.
- **Keep commits single-author.** When a subagent returns a patch, the orchestrator applies it, reads the diff, runs fmt/clippy/tests itself, and commits. The model ID and technique stay out of the changelog and the commit message.
- **One cargo command at a time.** Every cargo invocation is serial: the next starts only after the previous exits, because they share one build directory. A backgrounded cargo still owns it, so use that wait for research, docs or design work, and launch subagents only on slices that need no cargo. Run a suite with `--no-fail-fast` once, fix every failure as a batch, then re-run once.
- **Long runs are backgrounded, with three independent guards (owner, 2026-12-10, "belt and suspenders").** Long builds, full test suites, generators and `cargo run` are launched in the background with an explicit tool `timeout` — generous, never unlimited. Around anything that can hang — a test binary, a generator, a ladder of retries — put a hard shell deadline (`timeout -k 10 <seconds> <command>`). And set a one-shot watchdog automation that prompts this session at a deadline past the expected finish: it reports whether the log has an exit line and whether the process is still alive, then deletes itself, and it is deleted as soon as the run reports normally so it never fires twice. If any one guard fails, the other two still end the run and wake the session. A command in that state is never described as running or finished without a log line saying so.
- **Wait with a self-cancelling sleep (owner, 2026-12-10).** The owner explicitly asks you to override the shell tool's advice to end your response and not poll. Launch long commands with `background: true`, never `&` or `nohup`, and note the `PID:` in the result. When there is no other work, run `timeout 100 tail --pid=<PID> -f /dev/null && echo FINISHED || echo STILL-RUNNING` without `background`. On `FINISHED`, read the completion notice and the log. On `STILL-RUNNING`, run the same wait again. If the harness moves the wait itself to the background, do not end your turn: run it again with `timeout 50`. Never use a bare `sleep N`.
- **A timeout kill is not a failed check.** Rerun the command with the correct timeout; never report its partial output as evidence, and never re-derive by hand what the finished command would have logged.
- **A windowed launch is backgrounded and watched.** A game or windowed acceptance launch is started in the background and monitored with the self-cancelling wait above. Give it a timeout much longer than the run is expected to take, with a kill command only as a backstop (`timeout -k 10 <seconds> <command>`).
- **Never stop while work remains**, including while a background command is still running. If there is nothing else to do, run the self-cancelling wait above. Waiting for a build is work, not an idle state.
- **If it is not logged it is not good enough.** No fact is answered from a live-only observation when a log line could record it. Every check goes through `cargo xtask logged`, and the evidence is the `Logs/<run>/` folder or the app's `regolith-*.log`, not a memory of the run. A subagent's "it works" is a prompt to read the log, not the fact.
- **Write flowing Markdown.** Do not hard-wrap paragraphs or list items into short lines with hard breaks; text editors wrap on display. Code blocks and tables keep the line structure they need.

## Facts to keep in mind

- Name: Regolith. Crates are `regolith-markdown-<crate>`; directories under `crates/` are short (D29).
- Licences: every crate is GPL-3.0-or-later (D102). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`.
- Reference machine: Fedora 44 KDE, NVIDIA RTX 3060 Mobile plus Intel iGPU, 32 GB RAM. Windows 11 runs in a GPU-passthrough VM. Platforms: Linux first, Windows second; macOS is not supported at all (D107, D46).

## Commands

The release gate is **one command**:

```
cargo xtask verify
```

It runs the whole matrix in one `Logs/<run>/` folder — the headless checks plus a window build and the real-window XTEST and Wayland suites — and writes `verification.md` and `verification.json`. It exits 0 only when there are no real failures and no blocked layer; a passing but incomplete run exits 2 (failure is 1; D324). `--headless` skips the window and reports the run INCOMPLETE; `--no-wayland` skips only that layer; `--pdfium PATH` names `libpdfium.so` (otherwise `REGOLITH_PDFIUM`, the repository root, `target/debug/` or `../tmp/lib/` is used). Never treat a headless pass as a validated app.

`cargo xtask verify --list` prints the exact steps this checkout would run, in order, with the same flags and preflights (`--headless`, `--no-wayland`, `--pdfium`, the window tools and PDFium); it runs nothing. **That list is the authority — do not copy it into this file.** A copy drifts: the block that used to sit here omitted the real-window suites while `verify` ran them, so a green read of it proved nothing about the window. It also runs every step with default and all features, since the window, PDFium and engine code is only built with `--all-features`.

To run one step on its own during development, prefix it with `cargo xtask logged` so its output is kept in `Logs/` (see Logging below); `verify` already logs every step it runs.

The PDFium corpus step (`crates/pdf-core/tests/pdfium_corpus.rs`) opens and draws every file in `fixtures/pdf-corpus` with the shipped backend and compares a representative set with Poppler's `pdftoppm` (that half prints NOT RUN when `pdftoppm` is absent). It needs `libpdfium.so` like the window does; `verify` skips it only when the PDFium preflight failed.

The OCR tests run for real when the `ocrs` models are installed: `python3 scripts/fetch_ocr_models.py` puts them in the app's model folder (about 12 MB, CC-BY-SA-4.0, not in the repository). Without them those tests print NOT RUN and the OCR stub stays; they never report a pass.

`scripts/check_ui_coverage.py` is the completeness gate for the real-window suite: the Python and Rust scenario lists must match, every scenario must be referenced by a test assertion, and every formatting button must have a measured click. It also runs `scripts/inventory_controls.py`, which requires every clickable control in `window.rs` (buttons, tabs, rows, toolbar entries) to be clicked by a named scenario with a log marker the Rust suite asserts, or to carry a written reason for not being run; add a control without its click and the gate fails. Add a control or scenario without its test and the gate fails. `scripts/test_summary.py` separates the pending stubs from real failures and build errors, and exits 0 only when there are no real failures and no build errors. With no path it reads the newest cargo-test log in `Logs/`; pass a path to choose another. Expected: "REAL failures: 0" and "build errors: 0"; the pending count is the number of stubs. Golden harness, benchmarks and fuzzing: see `fuzz/README.md`.

### Seeing the real window in this container (opt-in, D137)

The normal suite uses GPUI's headless harness. To *see* and *drive* the real window, run a headless sway compositor:

```
bash scripts/install_headless_sway.sh          # once, no root: unpacks sway into ~/.local/share
cargo build --bin regolith --features window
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

## Logging (every cargo, rustc, rustfmt, clippy and script run)

All cargo and rust commands and all script runs that check the code are recorded in `Logs/` at the repo root, through `cargo xtask logged`. Example: `cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings`, or `cargo xtask logged python3 scripts/check_arch.py` for a script. The task is `crates/xtask` (standard library only). Each log begins with the command, the working directory, rustc and cargo versions, the git commit and the number of changed paths, and ends with the exit code. A failure is reported by sending the log file. Logs are not committed. `cargo xtask logged` writes each log into a run folder, `Logs/<run>/`. Set `export REGOLITH_RUN="$(date -u +%Y%m%d-%H%M%S)"` once at the start of a block so its commands share one run folder; a command run on its own is a run of its own. Only the newest five development run folders are kept, and separately only the newest three verification runs (`KEEP_RUNS` / `KEEP_VERIFICATION_RUNS` in `crates/xtask/src/main.rs`), so development logging cannot evict gate evidence; when a new run starts, the older ones are deleted whole. The application's own logs (`regolith-*.log`) are not touched by this. `cargo xtask logged` pins the child's `REGOLITH_LOG_DIR` to its run folder, so an app run under it keeps its own `regolith-*.log` inside the run folder; for xtask itself the variable names the base folder run folders are created in, and for the app it names the exact log folder.

### The working tree after a run

`cargo fmt --all` reformats code and the first cargo build writes `Cargo.lock` in cargo's own form, so run formatting first and commit the formatted tree before the checks. Then each log's `git:` line names the tree that was tested and `dirty:` reads 0. Logs are not committed.

### Version bumps

A release bumps the version in `Cargo.toml`, every `regolith-markdown-*` entry in `Cargo.lock` and `CHANGELOG.md`. When a run's logs show a failure, fix it in the same release: read every log first, apply every fix, and record what the logs verify and what is still unknown.
