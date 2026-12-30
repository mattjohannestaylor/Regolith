# PROGRESS — open work

## Validation of the portal and Windows guard fix round

- Local fixes ready for commit: `crates/app-ui/src/recents.rs` (test-scoped `PathBuf`), `scripts/windows_runtime_smoke.py` and its tests (standard empty Windows profile skeleton seeded and baselined so only new writes fail), and `scripts/x11_capture.py` with its tests (portal chooser region receipts and retries for Home, Ctrl+L, Return and Select; Home receipt uses the Select button; Return receipt accepts portal close or a change in the Select-button or folder-list region, clear of the sidebar tooltip).
- `b57631c` was pushed and its four runs were cancelled while the builds were still running because the Return receipt was widened to the Select-button region before artifact tests started; those runs are superseded and not validation evidence.
- Local development evidence: `Logs/20261230-025637/` ran 245 script tests OK; `Logs/20261230-025947/` ran 43 targeted script tests OK; `Logs/20261230-025955/` completed the five portal scenarios (`picker-portal`, `print`, `print-pdf`, `theme-portal`, `vault-portal`) with exit 0. Details are in `docs/changelogs/0.5.13_changelog.md` under `c24ba76`.
- Next: commit and push this final harness edit, dispatch fresh Tests and three channel Release runs with `publish_release=false`, inspect every job and artifact test suite, record the run and job IDs plus key log lines in the changelog, then clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
