# PROGRESS — open work

Completed 0.6.0–0.6.2 work and validation, and the 0.6.3 implementation, CI-fix commits and check history, are recorded in `docs/changelogs/` (current version: `docs/changelogs/0.6.3_changelog.md`).

## 0.6.3 validation and artifacts (authorised by owner 2026-12-31)

- [ ] Monitor Tests workflow run `52883767205` on `ba53d176`; if any real check fails, fix, commit, push and rerun on GitHub Actions until all real checks pass. Validation runs on GitHub Actions only (rule 10); `publish_release=false`, no GitHub Release.
- [ ] Run the Release workflow for the Linux tarball, AppImage and Windows channels with `publish_release=false`, fix/rerun until their artifact suites pass, and download the finished artifacts for owner QC. Record run IDs, artifact names and SHA-256 checksums in `docs/changelogs/0.6.3_changelog.md`.
- [ ] Fold the final validation and artifact record into `docs/changelogs/0.6.3_changelog.md`, clear this file, and commit/push the record.
- [ ] Keep the manual fresh-window QC items open for the owner: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
