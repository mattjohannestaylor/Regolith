# PROGRESS — open work

## Validation and AppImage runtime pin fix

- `80fb6f3` passed all four workflows (`Tests 52667539972`, tarball `52667542513`, AppImage `52667544904`, Windows `52667547513`) with `publish_release=false`; exact job IDs and key log lines are in `docs/changelogs/0.5.13_changelog.md`. While inspecting the AppImage build log it was found that pinned appimagetool 1.9.1 ignored `APPIMAGETOOL_RUNTIME_FILE` and downloaded the `continuous` runtime; `packaging/linux/appimage.sh` now passes `--runtime-file "$APPIMAGETOOL_RUNTIME_FILE"` explicitly, with `packaging/linux/check_packages.py` enforcing it and `packaging/linux/README.md` documenting it.
- Local verification: `Logs/20261230-034835/` built a test AppImage with pinned appimagetool 1.9.1 and the pinned runtime file with no runtime download and exit 0; `Logs/20261230-034842/` ran `packaging/linux/check_packages.py` with `124 checks passed, 0 failed`.
- Fix committed and pushed as `4d54bd2` (`0.5.12 - Pass the pinned AppImage runtime file explicitly`). Dispatched fresh runs on `main`: Tests `52673999378`; tarball `52674002080`; AppImage `52674005473`; Windows `52674007833` (`publish_release=false`).
- At dispatch: Tests jobs are `163011789358` (format/clippy/check), `163011789502` (diagram corpus), `163011789584` (Windows compile/targeted tests), `163011789600` (PDFium/hayro), `163011789611` (headless goldens), `163011789616` (workspace/window tests), `163011789667` (static gates/packaging/Python), `163011789673` (real-window XTEST/control runtime), `163011789774` (Wayland capture). Release build jobs are `163011797776` (tarball), `163011809693` (AppImage), `163011818060` (Windows), with each channel's artifact tests job to follow.
- Next: inspect every job and artifact test suite for these runs, fix any failure, record exact run/job IDs and key log lines in `docs/changelogs/0.5.13_changelog.md`, then clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
