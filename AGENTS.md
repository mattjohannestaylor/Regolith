**Continuing earlier work? Read `HANDOFF.md` first.** It says what exists, what is unverified, and what to do next.

# Running Rust here

D54 (never run Rust in the agent's sandbox) is **revoked** by the owner on 2026-11-22. This machine has a Rust
toolchain, cargo and the crate cache, so the agent runs `cargo`, `rustc`, `rustfmt`, `clippy`, `cargo-deny` and every
check itself, and fixes what the output shows. This includes `scripts/check_arch.py` (calls `cargo metadata`) and
`scripts/check-licenses.sh` (calls `cargo deny`).

- Run the checks in Commands below after every change that can affect them. Keep logs through `cargo xtask logged`.
- Report only what a command actually printed. Never claim a build, test, clippy or licence result without the output.
- Do not weaken a test, an acceptance stub or a check to make a run green. Fix the code instead.
- Historical "written, not compiled (D54)" notes in `CHANGELOG.md` and `HANDOFF.md` describe the old
  sandbox rule; they are records, not instructions. The decision itself is in the 0.4.0 changelog entry.

# Project context

Read ARCHITECTURE_AND_DESIGN.md first. It is the specification.

## Rules
1. Work from requirement IDs. Every change names the IDs it advances.
2. Write acceptance tests first. Never weaken a test to make it pass; ask the owner.
3. GPUI is a dependency wherever it is needed; there is no layering rule for GUI or GPU crates (D102). Check the licence before adding a dependency (rule 7). `scripts/check_arch.py` checks names, edges and licences.
4. Never add a path that parses a note and serializes it back (P2).
5. Never write to a note the user did not edit (INV-NOWRITE).
6. Use the headless harness to look at rendering. Attach evidence to any claim that UI works.
7. A new dependency needs a license check and a reason recorded in CHANGELOG.md.
8. If reality contradicts the spec, stop and record a decision before continuing.
9. Stop-the-line conditions are in section 8.3.
10. Run the Rust commands and checks locally and report their real output (D54 revoked 2026-11-22).
11. Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. Never `#[ignore]` or weaken one; if one looks wrong, ask the owner. Stubs live in `acceptance_pending.rs` and fail on purpose; when a contract exists, write the real test in `acceptance.rs` and delete the stub.
12. Temporary files go in `/workspace/tmp`, never `/tmp`. This is a Podman VM: `/workspace` is the only folder shared with the owner's machine, so scratch scripts, downloaded tools and throwaway outputs must be placed in `/workspace/tmp` (create it if needed) where the owner can inspect them.

## Facts to keep in mind
- Name: Regolith. Crates are `regolith-markdown-<crate>`; directories under `crates/` are short (D29).
- Licences: every crate is GPL-3.0-or-later (D102). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`.
- Visual language: terminal-inspired, flat, never Material Design. Vector-only UI; raster only for vault images, PDF pages and caches of them (HC-8, HC-9, 6.14).
- Engine: `crates/editor-engine` (zorite-editor 0.11.2 with the Regolith patches, hard-forked in D102) on GPUI is the provisional choice (D1, D2). Its known gaps are ZG1 to ZG6 in section 5.12.
- Reference machine: Fedora 44 KDE, NVIDIA RTX 3060 Mobile plus Intel iGPU, 32 GB RAM. Windows 11 runs in a GPU-passthrough VM. Platforms: Linux first, Windows second; macOS is not supported at all (D107, D46).

## Commands
Run every cargo and script command through `cargo xtask logged`, so its output is kept in `Logs/` (see Logging below).
The full block (default and all features; the window, PDFium and engine code is only built with `--all-features`):
```
cargo xtask logged cargo fmt --all
cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings
cargo xtask logged cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo xtask logged cargo test --workspace --no-fail-fast
cargo xtask logged cargo check --workspace
cargo xtask logged cargo check --workspace --all-features
cargo xtask logged python3 scripts/check_arch.py
cargo xtask logged scripts/check-licenses.sh
cargo xtask logged cargo test -p regolith-markdown-app-ui --all-features --test screenshots -- --nocapture
cargo xtask logged python3 scripts/test_summary.py
python3 scripts/test_test_summary.py
python3 -m unittest discover -s scripts -p 'test_*.py'
```
`scripts/test_summary.py` separates the pending stubs from real failures and build errors, and exits 0 only when there
are no real failures and no build errors. With no path it reads the newest cargo-test log in `Logs/`; pass a path to
choose another. Expected: "REAL failures: 0" and "build errors: 0"; the pending count is the number of stubs.
Golden harness, benchmarks and fuzzing: see `fuzz/README.md`.

### Seeing the real window in this container (opt-in, D137)

The normal suite uses GPUI's headless harness. To *see* and *drive* the real window, run a headless sway compositor:

```
bash scripts/install_headless_sway.sh          # once, no root: unpacks sway into ~/.local/share
cargo build -p regolith-markdown-app --features window
cargo xtask logged cargo test -p regolith-markdown-app-ui --features wayland-capture --test wayland_capture -- --nocapture
```

This needs `grim`, `wtype` and ImageMagick's `identify` from the distribution. It writes PNGs, the app log, the
sway log and `manifest.json` to `Logs/<run>/wayland-screenshots/`. Open a PNG to check what the window drew; the
test only asserts that it drew, that keys changed it and that the app logged the action. For a custom session (e.g.
a different vault or key sequence) use `python3 scripts/wayland_capture.py --help`. Never weaken this test to make it
pass.

The Wayland harness cannot deliver pointer events to GPUI here (no `/dev/uinput`; a `zwlr_virtual_pointer_v1`
client and `wlrctl` both failed). To click the mouse controls, use the XTEST harness (D138): it enables sway's
Xwayland, runs the app on GPUI's X11 backend and drives it with `xdotool`, writing to
`Logs/<run>/x11-screenshots/`.

```
dnf install xdotool grim                         # once, from the distribution
export XDOTOOL_BIN=/usr/bin/xdotool
cargo xtask logged cargo test -p regolith-markdown-app-ui --features x11-capture --test x11_capture -- --nocapture
```

For other pointer sequences use `python3 scripts/x11_capture.py --help` (scenarios: smoke, appearance, tree, graph,
pdf, editing, callouts, print), and set `--pdfium /path/to/libpdfium.so` to open the sample PDF. `--scenario print` implies
`--portal`, starts a private D-Bus session plus the system's `xdg-desktop-portal(-gtk)` after Xwayland is up, and
drives the real GTK folder chooser; pass `--dest DIR` to choose where the PDF lands. Scratch files go in
`/workspace/tmp` (rule 12). Function keys arrive as `alt-fN` under Xwayland, so rename is not automated. A plain
`xdotool key Return` reaches the editor as Newline; hold the key (`keydown`/`keyup`) to submit a text-box row. The
XTEST tests also guard D139 (editor keys are registered after the app's global bindings so `ctrl-c` in a note copies
from the editor) and D140 (Print writes a real PDF through the portal).

## Current gate
Gate 0 (foundations), in progress. See section 8.5 and docs/contributor/gate0-checklist.md.

## Logging (every cargo, rustc, rustfmt, clippy and script run)

All cargo and rust commands and all script runs that check the code are recorded in `Logs/` at the repo root,
through `cargo xtask logged`. Example: `cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings`,
or `cargo xtask logged python3 scripts/check_arch.py` for a script. The task is `crates/xtask` (standard library only).
Each log begins with the command, the working directory, rustc and cargo versions, the git commit and the number of
changed paths, and ends with the exit code. A failure is reported by sending the log file. Logs are not committed.
`cargo xtask logged` writes each log into a run folder, `Logs/<run>/`. Set
`export REGOLITH_RUN="$(date -u +%Y%m%d-%H%M%S)"` once at the start of a block so its commands share one run folder;
a command run on its own is a run of its own. Only the newest five run folders are kept (`KEEP_RUNS` in
`crates/xtask/src/main.rs`); when a new run starts, the older ones are deleted whole. The application's own logs
(`regolith-*.log`) are not touched by this.

### The working tree after a run

`cargo fmt --all` reformats code and the first cargo build writes `Cargo.lock` in cargo's own form, so run formatting
first and commit the formatted tree before the checks. Then each log's `git:` line names the tree that was tested and
`dirty:` reads 0. Logs are not committed.

### Version bumps

A release bumps the version in `Cargo.toml`, every `regolith-markdown-*` entry in `Cargo.lock`, the README status
heading, the HANDOFF version line and `CHANGELOG.md`. When a run's logs show a failure, fix it in the same release:
read every log first, apply every fix, and record what the logs verify and what is still unknown.
