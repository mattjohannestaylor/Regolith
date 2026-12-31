# PROGRESS — open work

Completed 0.6.0–0.6.5 implementation and the complete green Tests run `53006852075` are recorded in `docs/changelogs/` (current version: `docs/changelogs/0.6.5_changelog.md`).

## Current handoff

- [ ] Dispatch the manual Release workflow (`platforms=both`, `publish_release=false`) for 0.6.5, wait for all Linux tarball, AppImage and Windows build/artifact-test jobs, download the three archives, replace the old 0.6.4 entries in `/workspace/testthese` with `Regolith-0.6.5-x86_64-Tarball.tar.gz`, `Regolith-0.6.5-x86_64-AppImage.zip`, `Regolith-0.6.5-x86_64-Windows.zip` and their `.sha256` sidecars, verify with `(cd /workspace/testthese && sha256sum -c -- *.sha256)`, record the Release run/checksums in the changelog, remove `/workspace/tmp` scratch and tell the owner the complete test suite passed and the three archives are ready for testing.

## Open follow-ups

- [ ] Owner verification on Fedora 45 KDE Wayland of the AppImage desktop/icon registration: after the first launch an already-open KDE session may need a restart, `kbuildsycoca6 --noincremental` or a relogin. Static checks and smoke tests are recorded in the 0.6.5 changelog; the packaged AppImage is tested in the 0.6.5 Release workflow.
- [ ] Narrow-window top row at 900x720 with UI scale 1.25: the menu row appears clipped after DRAW.IO with the save/folder icons on a second line (observed in run `52997711762` screenshots; not one of the owner reports; decide whether this is intended wrapping or needs a fix).
- [ ] Outline follow-ups noted in 0.6.5: the H1–H6 toggles scroll with the Outline body rather than staying fixed in the panel header (`window/sidebar.rs`), and persistence is user-global `settings.toml` rather than per-window state.

## Owner manual fresh-window QC (still open)

Still open for the owner in a fresh window: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
