# PROGRESS — open work

Finished 0.6.0 work and evidence are recorded in `docs/changelogs/0.6.0_changelog.md`; finished 0.6.1 work and validation evidence go in `docs/changelogs/0.6.1_changelog.md`.

## Active validation (0.6.1)

- The post-0.6.0 fixes and five-shard release runner are folded into the single versioned `0.6.1` commit; `scripts/x11_capture.py` verifies portal destination typing through `xclip` readback and retries the click/type until the full path is present.
- Push the rewritten `main`, then dispatch the manual Tests workflow and one Release run per channel (`platforms=tarball`, `platforms=appimage`, `platforms=windows`, `publish_release=false`).
- Confirm all five shards per channel launch and pass, fix any genuine failure on GitHub Actions, and do not publish a GitHub Release.

## Remaining tasks

1. **Finish validation:** record the 0.6.1 run IDs, job/shard results and pass/fail evidence in `docs/changelogs/0.6.1_changelog.md`.
2. **Collect artifacts:** download `Regolith-0.6.1-x86_64.tar.gz`, `Regolith-0.6.1-x86_64-AppImage.zip` and `Regolith-0.6.1-x86_64-Windows.zip` into `/workspace/testthese/`, verify their checksums, and record them in `docs/changelogs/0.6.1_changelog.md`. Clear finished items from this file.

## Pending under owner hold

- Manual testing of the fresh dev window for the 0.6.x fixes: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar and full-width Find/Replace row.
- The toolbar one-row report still needs a fresh-window check at the owner's viewport/scale with runtime evidence (launch log `start` line executable path plus screenshot).
- Keep `publish_release=false`; release publishing and final release verification wait for the owner's explicit authorization.
