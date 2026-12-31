# PROGRESS — open work

Finished 0.6.0, 0.6.1 and 0.6.2 work and validation evidence are in their changelog files. The completed 0.6.3 code, fixture, coverage, documentation and version-bump work is recorded in `docs/changelogs/0.6.3_changelog.md`.

## 0.6.3 validation (authorised by owner 2026-12-31)

- [ ] Commit as `0.6.3 - ...`, push to `origin/main`, and run the manual GitHub Actions Tests workflow with `publish_release=false` until all real checks pass; fix and rerun failures as needed. Validation runs on GitHub Actions (rule 10); do not publish a release.
- [ ] Record the workflow run result in `docs/changelogs/0.6.3_changelog.md`, clear this file, and commit the record.
- [ ] Download the finished 0.6.3 build artifacts (tarball, AppImage and Windows zip) for owner QC once all tests pass; do not publish a GitHub Release.
- [ ] Keep the existing manual fresh-window checks open for QC: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar, and the toolbar one-row viewport/scale check with launch log and screenshot evidence.
