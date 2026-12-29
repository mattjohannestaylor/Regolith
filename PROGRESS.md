# PROGRESS — open work

## Validation of compiled artifact suites and per-channel release pipeline

- Local fixes from the first fresh runs and all three per-channel reviews are finished and recorded in `docs/changelogs/0.5.13_changelog.md` (base clippy lints, Windows `ashpd` target gating, AppImage AppDir root icon, pinned type2 runtime, AppImage child-PID/private-TMPDIR runtime isolation, Windows runtime-smoke AF_UNIX path budget, artifact-suite early-failure log capture, single-channel `tarball`/`appimage` dispatch choices). Commit and push the fixes, then dispatch three separate Release runs (`platforms=windows`, `platforms=tarball`, `platforms=appimage`, `publish_release=false`) and a fresh Tests run as needed.
- Inspect every job and artifact from those runs, record the evidence in `docs/changelogs/0.5.13_changelog.md`, and clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
