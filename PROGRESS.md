# PROGRESS — open work

## Validation and portal typing fix

- `4d54bd2` passed tarball (`52674002080`), AppImage (`52674005473`) and Windows (`52674007833`) release runs and eight of nine Tests jobs (`52673999378`); the Tests XTEST job (`163011789673`) failed `context-print` because the portal path was typed before GTK focused the location entry (screenshots `location-context-print` and `destination-typed-context-print` both 11647 colours, Return then had nothing to accept). `scripts/x11_capture.py` now clicks the location entry (`PORTAL_LOCATION_ENTRY_POINT = (700, 160)`) and sends `ctrl+a` before typing a portal path; `scripts/test_x11_capture.py` checks the point lies inside `PORTAL_LOCATION_REGION`.
- Local checks: `Logs/20261230-044229/` ran 34 `test_x11_capture` tests OK; `Logs/20261230-044234/` completed all six portal scenarios (`context-print`, `picker-portal`, `print`, `print-pdf`, `theme-portal`, `vault-portal`) with exit 0; `Logs/20261230-044410/` completed `context-print` and `theme-portal` with exit 0.
- Fix committed and pushed as `6da0612` (`0.5.12 - Focus the portal location entry before typing`). Dispatched fresh runs on `main`: Tests `52681312169`; tarball `52681314969`; AppImage `52681317618`; Windows `52681320104` (`publish_release=false`).
- At dispatch: Tests jobs are `163035824063` (PDFium/hayro), `163035824267` (Wayland capture), `163035824276` (diagram corpus), `163035824297` (workspace/window tests), `163035824362` (format/clippy/check), `163035824398` (Windows compile/targeted tests), `163035824485` (headless goldens), `163035824552` (real-window XTEST/control runtime), `163035825503` (static gates/packaging/Python). Release build jobs are `163035832827` (tarball), `163035840981` (AppImage), `163035850346` (Windows), with each channel's artifact tests job to follow.
- Next: inspect every job and artifact test suite for these runs, fix any failure, record exact run/job IDs and key log lines in `docs/changelogs/0.5.13_changelog.md`, then clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
