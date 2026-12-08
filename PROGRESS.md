# PROGRESS — open work

This is the only record of unfinished work; the file survives compaction, so it is the plan. Every
item below is being coded now or is next in line. Finished work and measurements go to `CHANGELOG.md`.

## Work queue, in order

- **AppImage**: `packaging/linux/appimage.sh` assembles the AppDir; `appimagetool` is not installed in this
  container and downloading it was refused. Run the script where the tool exists.
- **REL-5**: the owner's run on the reference machine — fresh state folder → picker, reopen, Dolphin
  double-click, log location.
- **Tarball**: `/workspace/tmp` is empty, so the 0.4.1 tarball is gone. Rebuild with
  `cargo build --release --bin regolith` then `bash packaging/linux/tarball.sh target/release 0.4.1`.
- `docs/contributor/visual-review.md` is the evidence record for the owner's D155 pass; it is not a sign-off.
