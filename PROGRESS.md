# PROGRESS — open work

## Validation of the `2b9ae52` fix round

- Local fixes and checks for the `2b9ae52` failures are recorded in `docs/changelogs/0.5.13_changelog.md`: Windows-only unit-test path assumptions (`oneoff`, `recents`, `trash`, `window`), the sway capture background and the stale XTEST anchors for the fixed two-row toolbar. Commit and push them, then dispatch a fresh manual Tests run and three separate Release runs (`platforms=windows`, `platforms=tarball`, `platforms=appimage`, `publish_release=false`).
- Inspect every job and artifact from those fresh runs, record the run/job IDs and evidence in `docs/changelogs/0.5.13_changelog.md`, and clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
