# PROGRESS — open work

## Validation of the `c24ba76` fix round

- Local fixes ready for commit: `crates/app-ui/src/recents.rs` (test-scoped `PathBuf`), `scripts/windows_runtime_smoke.py` and its tests (standard empty Windows profile skeleton seeded and baselined so only new writes fail), and `scripts/x11_capture.py` with its tests (portal chooser region receipts and retries for Home, Ctrl+L, Return and Select).
- Local development evidence: `Logs/20261230-025637/` ran 245 script tests OK; `Logs/20261230-024948/` ran `context-print` to completion; `Logs/20261230-025239/` completed the five portal scenarios (`picker-portal`, `print`, `print-pdf`, `theme-portal`, `vault-portal`) with exit 0. Details are in `docs/changelogs/0.5.13_changelog.md` under `c24ba76`.
- Next: commit and push this fix batch (`0.5.12 - Fix portal chooser receipts and Windows profile guards`), dispatch fresh Tests and three channel Release runs with `publish_release=false`, inspect every job and artifact test suite, record the run and job IDs plus key log lines in the changelog, then clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
