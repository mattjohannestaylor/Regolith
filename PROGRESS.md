# PROGRESS — open work

## Validation of compiled artifact suites and per-channel release pipeline

- The local fixes from the `7eb961a` failures and all three per-channel reviews are finished and recorded in `docs/changelogs/0.5.13_changelog.md` (base clippy lints, Windows `ashpd` target gating, AppImage root icon and staging name, pinned type2 runtime, AppImage child-PID/private-TMPDIR runtime isolation, Windows runtime-smoke AF_UNIX path budget, artifact-suite log capture, tarball smoke harness short temp path, RustSec advisory lock update, workspace-wide clippy cleanup, and the `FsSource` extract-worker `worker_wake` race fix). Commit and push them, then dispatch three separate Release runs (`platforms=windows`, `platforms=tarball`, `platforms=appimage`, `publish_release=false`) and a fresh Tests run.
- Inspect every job and artifact from those fresh runs, record the evidence in `docs/changelogs/0.5.13_changelog.md`, and clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
