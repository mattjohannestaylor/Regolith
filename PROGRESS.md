# PROGRESS — open work

## Validation of compiled artifact suites and per-channel release pipeline

- Commit and push the working-tree fixes, new smoke/artifact scripts, per-channel release workflow, checkers and docs; dispatch the manual **Tests** and **Release** (`platforms=both`, `publish_release=false`) workflows; inspect every Linux and Windows job and the downloaded artifacts; record the results in `docs/changelogs/0.5.13_changelog.md`; clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
