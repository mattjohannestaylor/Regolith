**Continuing earlier work? Read `HANDOFF.md` first.** It says what exists, what is unverified, and what to do next.

# Standing instruction: do not run Rust or cargo

**Do not run `cargo`, `rustc`, `rustfmt`, `clippy`, `rustdoc`, `cargo-deny` or any Rust build, test or lint command in the agent's sandbox, ever. The owner decided this on 2026-10-21 (D54); an approval in one conversation is not a standing exception.** Running them wastes a large number of tokens. The owner runs them on their own machine and reports the results.

This also covers anything that calls them. `scripts/check_arch.py` runs `cargo metadata` and `scripts/check-licenses.sh` (which runs `scripts/check_licenses.py`, the one that works on Windows) runs `cargo deny`, so both count. Do not install a Rust toolchain or fetch crates to work around the rule.

Your job is the code, the tests and the architecture. Write them carefully by reading and reasoning, then hand the owner the exact commands to run (see Commands below) and wait for the output.

- Approval is per request. "Go ahead and run the tests" approves that run, not later ones.
- Never claim code compiles, passes tests or is clippy-clean unless the owner has pasted a result that shows it. Say "written, not compiled" and mark it [U] (unverified) in documents.
- Reading files, editing files, and running non-Rust tools (grep, python scripts that do not call cargo, zip, diff) are fine.
- If you cannot tell whether a command invokes Rust, ask first.

# Project context

Read ARCHITECTURE_AND_DESIGN.md first. It is the specification.

## Rules
1. Work from requirement IDs. Every change names the IDs it advances.
2. Write acceptance tests first. Never weaken a test to make it pass; ask the owner.
3. GPUI is a dependency wherever it is needed; there is no layering rule for GUI or GPU crates (D102). Check the licence before adding a dependency (rule 7). `scripts/check_arch.py` checks names, edges and licences.
4. Never add a path that parses a note and serializes it back (P2).
5. Never write to a note the user did not edit (INV-NOWRITE).
6. Use the headless harness to look at rendering. Attach evidence to any claim that UI works.
7. A new dependency needs a license check and a reason recorded in DECISIONS.md.
8. If reality contradicts the spec, stop and record a decision before continuing.
9. Stop-the-line conditions are in section 8.3.
10. Never run Rust or cargo commands in the agent's sandbox (see the standing instruction at the top, D54).
11. Acceptance tests are named `req_<area>_<n>_<what>` in `crates/<crate>/tests/`. Never `#[ignore]` or weaken one; if one looks wrong, ask the owner. Stubs live in `acceptance_pending.rs` and fail on purpose; when a contract exists, write the real test in `acceptance.rs` and delete the stub. Run `python3 scripts/check_traceability.py` after any change to tests or to requirement IDs (it does not use Rust, so you may run it).

## Facts to keep in mind
- Name: Regolith. Crates are `regolith-markdown-<crate>`; directories under `crates/` are short (D29).
- Licences: every crate is GPL-3.0-or-later (D102). Forked MIT code keeps its notices in `crates/editor-engine/licenses/`.
- Visual language: terminal-inspired, flat, never Material Design. Vector-only UI; raster only for vault images, PDF pages and caches of them (HC-8, HC-9, 6.14).
- Engine: `crates/editor-engine` (zorite-editor 0.11.2 with the Regolith patches, hard-forked in D102) on GPUI is the provisional choice (D1, D2). Its known gaps are ZG1 to ZG6 in section 5.12.
- Reference machine: Fedora 44 KDE, NVIDIA RTX 3060 Mobile plus Intel iGPU, 32 GB RAM. Windows 11 runs in a GPU-passthrough VM. Platforms: Linux first, Windows second; macOS is not supported at all (D107, D46).

## Commands (for the owner to run, not the agent)
Run every cargo and script command through `cargo xtask logged`, so its output is kept in `Logs/` (see Logging below).
Run them in this order and send back the output or the log paths that each run prints (`log written to: ...`):
```
cargo xtask logged cargo check --workspace
cargo xtask logged cargo test --workspace --no-fail-fast
cargo xtask logged python3 scripts/test_summary.py
cargo xtask logged cargo fmt --all --check
cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings
cargo xtask logged python3 scripts/check_arch.py
cargo xtask logged scripts/check-licenses.sh
```
One test run covers unit and acceptance tests. `scripts/test_summary.py` separates the pending stubs (expected at Gate 0)
from real failures and build errors, and exits 0 only when there are no real failures and no build errors. With no path
it reads the newest cargo-test log in `Logs/`; pass a path to choose another. Expected at Gate 0: "REAL failures: 0"
and "build errors: 0"; the pending count is the number of stubs.

Checks the agent may run, because they do not use Rust:
```
python3 scripts/check_traceability.py          # every REQ ID has a named test; the table is current
python3 scripts/check_traceability.py --write  # regenerate docs/contributor/traceability.md
python3 scripts/test_test_summary.py           # tests of the test-log classifier, no cargo needed
```
Golden harness, benchmarks and fuzzing: not set up yet (Gate 1).

## Current gate
Gate 0 (foundations), in progress. See section 8.5 and docs/contributor/gate0-checklist.md.

## Logging (every cargo, rustc, rustfmt, clippy and script run)

All cargo and rust commands and all script runs that check the code are recorded in `Logs/` at the repo root,
through `cargo xtask logged`. Example: `cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings`,
or `cargo xtask logged python3 scripts/check_arch.py` for a script. The task is `crates/xtask` (standard library only).
Each log begins with the command, the working directory, rustc and cargo versions, the git commit and the number of
changed paths, and ends with the exit code. A failure is reported by sending the log file. Logs are not committed.
`cargo xtask logged` writes each log into a run folder, `Logs/<run>/`. The run is the `REGOLITH_RUN` timestamp that the
owner's command block sets on its third line (`export REGOLITH_RUN="$(date -u +%Y%m%d-%H%M%S)"`); a command run on its own
is a run of its own. Only the newest five run folders are kept (`KEEP_RUNS` in `crates/xtask/src/main.rs`); when a new run
starts, the older ones are deleted whole. The application's own logs (`regolith-*.log`) are not touched by this.

## Owner's logs (standing rule, 2026-11-10)

Every command block the agent gives the owner starts with `git add -A` and then `git commit -m "<version>"`, with the
version being the release the block tests. The third line is the `export REGOLITH_RUN` line.

### The working tree after a run (2026-11-14)

After a run `git status` shows modified tracked files. This is not `.gitignore` (it hides untracked files; these are tracked).
Two things in the run rewrite them: the first command, `cargo fmt --all`, reformats the code the agent wrote without rustfmt
(D54), and the first `cargo xtask` build writes `Cargo.lock` in cargo's own form (the lock hash in the first log's header is
not the hash of the lock the agent shipped). So a block, after the three lines above, commits the result right after
`cargo fmt --all` (`git add -A`, then `git commit -m "<version> rustfmt and Cargo.lock"`), and every later command runs on a
clean tree: the `git:` line of its log then names the tree that was tested, and `dirty:` reads 0.

To end the churn at its source the owner sends the repository zip made *after* a run (without `target/` and `Logs/`) with the
logs. The agent takes that tree as the base of the next release, formatted and with `Cargo.lock` as cargo wrote it, and
applies its changes on top; it bumps the 23 workspace versions of `Cargo.lock` and changes nothing else in it.

When the owner sends back a `Logs/` folder or zip, the agent reads every log first. Then it makes a patch release with every fix the logs show applied: the version bumped in `Cargo.toml`, the 23 `regolith-markdown-*` entries of `Cargo.lock`, the README status heading and the HANDOFF version line; a `CHANGELOG.md` entry that says what changed, what the logs verify (only what they show), and what is not known; and a repacked repository zip. No log is ignored, and no fix waits for a separate request.
