# PROGRESS — open work

## 1.1 integration and validation

- Commit and push the integrated 1.1 working tree (manifest stays 0.5.12 per owner ruling) and dispatch the manual **Tests** workflow (`.github/workflows/ci.yml`) on GitHub Actions.
- Collect the workflow result for every job (lint, static checks, workspace tests, Windows compile/tests, PDF backends, diagram tests, screenshots, real-window XTEST/control inventory, Wayland capture); fix failures and record the evidence in `docs/changelogs/0.5.13_changelog.md`.
- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
