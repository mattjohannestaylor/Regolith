# PROGRESS — open work

Finished 0.6.0 work and evidence are recorded in `docs/changelogs/0.6.0_changelog.md`.

## Pending under owner hold

- Manual testing of the fresh dev window for the 0.6.0 fixes: inline diagram insertion/editing, File → New filetypes, AppImage deep-path launch and `Regolith.AppImage` naming, git detection with an empty/unset `PATH`, File/Insert/View menus and Save As, wrapped two-row toolbar and full-width Find/Replace row.
- The toolbar one-row report still needs a fresh-window check at the owner's viewport/scale with runtime evidence (launch log `start` line executable path plus screenshot).
- Do not run test suites, `cargo test`, real-window harnesses, script checks or GitHub Actions until the owner lifts the hold; dev-build compilation only.
- Update stale test/script anchors when the hold lifts: `crates/app-ui/src/contract.rs` old row unit tests, `crates/app-ui/tests/toolbar_mode_acceptance.rs`, `scripts/x11_capture.py` toolbar/menu coordinates and `scripts/inventory_buttons.py` old menu rows.

## Release gate

- Keep `publish_release` off. Manual testing, release build/publish and final release verification wait until the owner explicitly lifts the test hold and authorizes the release.
