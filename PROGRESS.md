# PROGRESS — open work

Completed 0.6.0–0.6.4 work and validation, the 0.6.5 owner-report implementations, their subagent report reviews, the adversarial audit follow-ups and the runs through `52997711762` are recorded in `docs/changelogs/` (current version: `docs/changelogs/0.6.5_changelog.md`). All finished 0.6.5 owner-report checklists were moved out of this file into that changelog.

## Current validation and handoff

- [ ] Tests run `53006852075` on `32464612` is in progress (`Logs/github-actions-53006852075.log` when complete; watcher status in `/workspace/tmp/run53006852075.status`). It was dispatched after the run `52997711762` XTEST fixes (`card-2` y `265`, draw.io shapes-menu D234 pointer log) and refresh of the six `fixtures/visual-reference/x11/` images.
- [ ] If the run is green: record the final run, QC and evidence in `docs/changelogs/0.6.5_changelog.md`; clear this section; dispatch the manual Release workflow (`platforms=both`, `publish_release=false`); download the three 0.6.5 artifacts; replace the old 0.6.4 entries in `/workspace/testthese` with `Regolith-0.6.5-x86_64-Tarball.tar.gz`, `Regolith-0.6.5-x86_64-AppImage.zip`, `Regolith-0.6.5-x86_64-Windows.zip` and their `.sha256` sidecars; verify checksums with `(cd /workspace/testthese && sha256sum -c -- *.sha256)`; delete the watchdog automation; remove `/workspace/tmp` scratch. Then tell the owner the complete test suite passed and the three archives are ready for testing.
- [ ] If the run fails: diagnose from the downloaded job log/artifact, fix, commit/push and rerun. Watch the `context-print` portal race that failed once in `52997711762` (`retrying lost portal click: home-context-print`, then empty clipboard read) while `print` and `print-pdf` passed.

## Open follow-ups

- [ ] Owner verification on Fedora 45 KDE Wayland of the AppImage desktop/icon registration: after the first launch an already-open KDE session may need a restart, `kbuildsycoca6 --noincremental` or a relogin. Static checks and smoke tests are recorded in the 0.6.5 changelog; the packaged AppImage is tested in the 0.6.5 Release workflow.
- [ ] Narrow-window top row at 900x720 with UI scale 1.25: the menu row appears clipped after DRAW.IO with the save/folder icons on a second line (observed in run `52997711762` screenshots; not one of the owner reports; decide whether this is intended wrapping or needs a fix).
- [ ] Outline follow-ups noted in 0.6.5: the H1–H6 toggles scroll with the Outline body rather than staying fixed in the panel header (`window/sidebar.rs`), and persistence is user-global `settings.toml` rather than per-window state.

## Owner manual fresh-window QC (still open)

Still open for the owner in a fresh window: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
