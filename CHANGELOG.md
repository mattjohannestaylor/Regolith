# Changelog

Notable changes to Regolith. The version is `[workspace.package] version` in `Cargo.toml`. Before 0.2.2 the
per-version record is `HANDOFF.md` and `DECISIONS.md`; this file starts there and links back to them.

## 0.2.5 - 2026-11-03

Repository tasks move from shell scripts to a Rust task. The run logs keep the same contents.

### Added

- `crates/xtask` (`regolith-markdown-xtask`, binary `xtask`): `cargo xtask logged COMMAND [ARGS...]` runs a command
  and keeps its whole output in `Logs/` (or `REGOLITH_LOG_DIR`). The header records the command, working directory,
  UTC start time, host, rustc, cargo, toolchain, git commit, changed-path count, a `Cargo.lock` fingerprint and the
  `RUST*`/`CARGO*` environment. Standard library only: no dependencies, no licence check needed. Unit tests cover the
  date arithmetic and the log-name rule.
- `.cargo/config.toml`: the `xtask` alias (`run --quiet --package regolith-markdown-xtask --`).
- `docs/contributor/crate-graph.toml`: the `xtask` entry, which `scripts/check_arch.py` requires for every workspace crate.

### Removed

- `scripts/logged.sh` and `scripts/rlog.sh`, replaced by `cargo xtask logged`.

### Changed

- `Lock fingerprint`: the header now gives `Cargo.lock` as FNV-1a 64-bit, not SHA-256 as the shell script did. SHA-256
  needs a hashing crate, which needs a licence check and a `DECISIONS.md` entry; that is a separate decision.
- `AGENTS.md` (Logging section), `.gitignore` comment and the POST-COMPILE CHECKLIST in `HANDOFF.md` name the xtask.
- Version 0.2.4 to 0.2.5: `Cargo.toml`, the 22 workspace entries in `Cargo.lock` (21 bumped, plus the new `xtask` package with
  no dependencies), the README status and this file.

### Not changed

- The app's own log (`crates/app-ui/src/applog.rs`) is unrelated and unchanged.
- The diagnostic line in `instance.rs` (0.2.4) is unchanged.

### Verification

Written, not compiled, not run (D54). The first owner build of the xtask failed with five type errors in `capture` (a
`&mut Command` passed where `Command` was expected); fixed in this version, before any run. The `cargo xtask` alias
was accepted by cargo (the failure was in compiling the xtask). The xtask's own unit tests are unverified.
`ARCHITECTURE_AND_DESIGN.md` is not in this archive, so its section 4.2 still lacks `xtask`; `check_arch.py` will
compare against `crate-graph.toml`, which now lists it. See `HANDOFF.md`, section 0.2.5.

## 0.2.4 - 2026-11-02

Diagnostics for the intermittent `req_win_4_a_second_launch_is_handed_to_the_running_instance` failure. 0.2.3 is what the
owner ran; this release only adds output, it does not change which instance wins.

### Added

- `workspace`: when a launch finds a lock file but does not hand over to a live instance, it prints one `regolith:`
  line on stderr with the PID, port and OS error (for a refused port, the stale-lock case). No change to which
  instance wins. Written to make the cause of `req_win_4` visible in the next run.

### Changed

- Version 0.2.3 to 0.2.4: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, `HANDOFF.md` (new section "0.2.4") and this file.

### Verification

Written, not compiled, not run (D54). The cause of `req_win_4` is not yet known. See `HANDOFF.md`, section 0.2.4, for
the commands and what to look for in the log.

## 0.2.3 - 2026-11-02

First version after the owner's second full test run (`cargo test --workspace --no-fail-fast` on 0.2.2: 947 passed,
23 Gate 0 stubs, 1 real failure). The owner's run on 0.2.3 (948 passed, 23 stubs, the same 1 real failure) is
recorded in `HANDOFF.md`, section 0.2.3. The diagnostics added after that run are in 0.2.4.

### Fixed

- `app`: three warnings in the headless build (`unused import: Path`, and `dark` and `log_dir` assigned but never
  read). `Path` is now imported only with `--features window`, and `unused_assignments` joins the existing `cfg_attr`
  allow on `main`. No behaviour change.

### Attempted, not effective

- `workspace`: `req_win_4_a_second_launch_is_handed_to_the_running_instance` still fails in the full workspace run
  (owner log 2026-11-02 21:55). `acquire` now retries the lock-file connect up to 5 times (see `forward()` in
  `instance.rs`). This was a guess at the cause, and it did not change the result. The same test passes when run
  alone (`-- req_win_4`, 4 of 4). Not yet identified.

### Added

- `workspace`: unit test `an_unreadable_lock_file_is_replaced_by_a_new_instance`, which passed in the owner's run.

### Changed

- Version 0.2.2 to 0.2.3: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, `HANDOFF.md` (new section "0.2.3") and this file.

### Not changed

- The 23 tests in the 11 `acceptance_pending` targets still fail. They are the Gate 0 stubs and fail on purpose until
  the code they stand for exists (`AGENTS.md`, rule 11).

### Verification

Owner-run on 0.2.3 (`Logs_1.zip`): `cargo check --workspace --all-targets --locked` passed. The targeted
`req_win_4` run passed 4 of 4. `cargo test --workspace --no-fail-fast` failed on `req_win_4` (plus the 23 stubs, as
expected). The clippy run did not enforce `-D warnings`: its recorded command is `-D warnings7`. It reported warnings
across the workspace, including some in `instance.rs` that predate 0.2.3. See `HANDOFF.md`, section 0.2.3.

## 0.2.2 - 2026-11-02

First version after the owner's first full test run (`cargo test --workspace --no-fail-fast` on 0.2.1; 12 targets
failed: 11 Gate 0 stub targets and one real failure).

### Fixed

- `blocks`: `req_blk_15b_a_non_ascii_image_source_never_panics_and_is_dropped` failed on `<img src="éééé">` with
  "kept an image with no safe source: `<img/>`". The test was wrong, not the sanitizer. REQ-BLK-8 and 6.18.4 remove a
  disallowed *attribute* and keep the element (the same rule `req_blk_7_*` already pins for `http:`, `//` and `file:`
  sources), and its fourth input, `ééé.png`, is a legal vault-relative path that must be kept. The test now expects
  `<img/>` with `report.urls == 1` for `éééé`, `dataé:x` and `データ:x`, and `<img src="ééé.png"/>` with
  `report.urls == 0`; it still checks that nothing panics and that the output passes `verify_html_output`.
  **No production code changed.** Recorded in `DECISIONS.md` ("Corrections to tests"); the owner is asked to confirm.
- `docs/contributor/traceability.md` was already out of date at 0.2.1 (`scripts/check_traceability.py` failed on the
  delivered tree because two existing tests were missing from the table). Regenerated; the check passes.

### Changed

- Version 0.2.1 to 0.2.2: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, and `HANDOFF.md` (new section "0.2.2").

### Not changed

- The 23 tests in the 11 `acceptance_pending` targets still fail. They are the Gate 0 stubs and fail on purpose until
  the code they stand for exists (`AGENTS.md`, rule 11).

### Verification

Written, not compiled, not run (D54: the authoring sessions do not run cargo). `scripts/check_traceability.py` was run
and passes. Expected on the owner's machine: `cargo test -p regolith-markdown-blocks --test acceptance` gives 43 passed,
and `cargo test --workspace --no-fail-fast` fails only the 23 stubs. See `HANDOFF.md`, section 0.2.2, for the commands.

## 0.2.1

Blocks (charts, sanitized SVG and HTML, query blocks), the zorite-editor hook, printing and block views. See
`HANDOFF.md` section 0.2.1, `DECISIONS.md` D76 to D86 and `ARCHITECTURE_AND_DESIGN.md` 6.18.13.
