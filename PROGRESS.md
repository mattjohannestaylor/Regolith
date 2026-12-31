# PROGRESS — open work

Completed 0.6.0–0.6.5 implementation and the complete green Tests run `53006852075` are recorded in `docs/changelogs/` (current version: `docs/changelogs/0.6.5_changelog.md`).

## Current handoff

- [ ] Release run `53014731979` on `b304edab` failed the AppImage portable smoke because appimagetool stamps `X-AppImage-Version=0.6.5` on the AppDir root desktop entry; fixed in `6403eeb1` (`appimage_smoke.py` accepts only that version stamp on the root copy, `AppRun` reads the shipped `usr/share/applications/regolith.desktop`, tests/docs updated).
- [ ] Tests run `53019090168` on `6403eeb1` and Release run `53019092964` on `6403eeb1` (`platforms=both`, `publish_release=false`) are in progress (`Logs/github-actions-53019090168.log` and `Logs/github-actions-53019092964.log` when complete; watcher status in `/workspace/tmp/run53019090168.status` and `/workspace/tmp/run53019092964.status`).
- [ ] When both runs are green: download the three archives (`tarball-0.6.5`, `appimage-0.6.5`, `windows-0.6.5`), replace the old 0.6.4 entries in `/workspace/testthese` with `Regolith-0.6.5-x86_64-Tarball.tar.gz`, `Regolith-0.6.5-x86_64-AppImage.zip`, `Regolith-0.6.5-x86_64-Windows.zip` and their `.sha256` sidecars, verify with `(cd /workspace/testthese && sha256sum -c -- *.sha256)`, record both runs/checksums in `docs/changelogs/0.6.5_changelog.md`, clear the handoff items from PROGRESS, delete the watchdog automations, remove `/workspace/tmp` scratch and tell the owner the complete test suite passed and the three archives are ready for testing.

## Open follow-ups

- [ ] Owner verification on Fedora 45 KDE Wayland of the AppImage desktop/icon registration: after the first launch an already-open KDE session may need a restart, `kbuildsycoca6 --noincremental` or a relogin. Static checks and smoke tests are recorded in the 0.6.5 changelog; the packaged AppImage is tested in the 0.6.5 Release workflow.
- [ ] Narrow-window top row at 900x720 with UI scale 1.25: the menu row appears clipped after DRAW.IO with the save/folder icons on a second line (observed in run `52997711762` screenshots; not one of the owner reports; decide whether this is intended wrapping or needs a fix).
- [ ] Outline follow-ups noted in 0.6.5: the H1–H6 toggles scroll with the Outline body rather than staying fixed in the panel header (`window/sidebar.rs`), and persistence is user-global `settings.toml` rather than per-window state.

## Owner manual fresh-window QC (still open)

Still open for the owner in a fresh window: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
