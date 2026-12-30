# PROGRESS — open work

## Validation and AppImage runtime pin fix

- `80fb6f3` passed all four workflows (`Tests 52667539972`, tarball `52667542513`, AppImage `52667544904`, Windows `52667547513`) with `publish_release=false`; exact job IDs and key log lines are in `docs/changelogs/0.5.13_changelog.md`. While inspecting the AppImage build log it was found that pinned appimagetool 1.9.1 ignored `APPIMAGETOOL_RUNTIME_FILE` and downloaded the `continuous` runtime; `packaging/linux/appimage.sh` now passes `--runtime-file "$APPIMAGETOOL_RUNTIME_FILE"` explicitly, with `packaging/linux/check_packages.py` enforcing it and `packaging/linux/README.md` documenting it.
- Local verification: `Logs/20261230-034835/` built a test AppImage with pinned appimagetool 1.9.1 and the pinned runtime file with no runtime download and exit 0; `Logs/20261230-034842/` ran `packaging/linux/check_packages.py` with `124 checks passed, 0 failed`.
- Next: commit and push this fix, dispatch fresh Tests and three channel Release runs with `publish_release=false` on the new commit, inspect every job and artifact test suite, record the exact run/job IDs and key log lines in `docs/changelogs/0.5.13_changelog.md`, then clear this file.

## Release gate

- Keep `publish_release` off. The 0.5.13 version bump, release build/publish and final release verification happen only after the owner's explicit release instruction.
