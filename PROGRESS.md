# PROGRESS — open work

Completed 0.6.0–0.6.5 implementation and validation, the final green Tests run `53019090168` and Release run `53019092964` on `6403eeb1`, the 0.6.5 archives in `/workspace/testthese` (verified with `sha256sum -c`) and the full finished-work record are in `docs/changelogs/0.6.5_changelog.md`. Only open follow-ups and owner QC remain here.

## Open follow-ups

- [ ] Owner verification on Fedora 45 KDE Wayland of the AppImage desktop/icon registration: the 0.6.5 AppImage passed its registration smoke under an isolated `XDG_DATA_HOME`, but an already-open KDE session may need a restart, `kbuildsycoca6 --noincremental` or a relogin after the first launch.
- [ ] Narrow-window top row at 900x720 with UI scale 1.25: the menu row appears clipped after DRAW.IO with the save/folder icons on a second line (observed in run `52997711762` screenshots; not one of the owner reports; decide whether this is intended wrapping or needs a fix).
- [ ] Outline follow-ups noted in 0.6.5: the H1–H6 toggles scroll with the Outline body rather than staying fixed in the panel header (`window/sidebar.rs`), and persistence is user-global `settings.toml` rather than per-window state.

## Owner manual fresh-window QC (still open)

Still open for the owner in a fresh window: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
