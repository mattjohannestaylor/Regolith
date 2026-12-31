# Windows portable release

The Windows 11 x86_64 release is a portable zip whose staged folder mirrors the Linux tarball exactly, except that the executable is `Regolith.exe` and the bundled PDFium library is `Bin/pdfium.dll`. The archive name is `Regolith-<version>-x86_64-Windows.zip`, matching the Linux pattern `Regolith-<version>-<arch>-Tarball.tar.gz` with a `-Windows` suffix like the AppImage's `-AppImage` suffix. Its default local output is `releases/Windows/<version>/Regolith-<version>-x86_64-Windows.zip` with a matching `.sha256` beside it (the gitignored local staging folder).

## Layout

The archive contains one top-level folder, `Regolith-<version>-x86_64-Windows/`, with exactly six top-level items:

```
Regolith-<version>-x86_64-Windows/
├── Regolith.exe          the application binary
├── README.md
├── LICENSE.md            the single licence document: AGPL, PDFium, CommitMono and generated third-party notices
├── DEPENDENCIES.md
├── Bin/                  fixed installation payload; the application never writes here
│   ├── pdfium.dll        the Windows x86_64 PDFium library (pdfium-render loads pdfium.dll)
│   └── share/icons/hicolor/  all eight PNG sizes and the scalable SVG
└── Data/                 the only writable folder
    ├── Logs/
    ├── Models/
    ├── Cache/
    ├── State/
    └── settings.toml     empty on a fresh extraction
```

`Data/` is the fresh-install skeleton only. Deleting it leaves a valid install; the next launch recreates the skeleton. The icons live under `Bin/share/icons/hicolor` with the same eight PNG sizes and scalable SVG as the Linux tarball. `Bin/pdfium.dll` is the name the Windows dynamic loader uses (`libloading::library_filename("pdfium")` in `pdfium-render`), and `crates/pdf-core/src/pdfium_backend.rs` looks in `<exe folder>/Bin` before the executable folder.

## Files in this directory

| File | Purpose |
| --- | --- |
| `package_release.py` | stages the portable folder (validating the workspace version, documents, `Cargo.lock` stamp and PDFium pin), verifies its layout and byte-for-byte documents, writes a reproducible zip and `.sha256`, and verifies an existing archive with `--verify` (checksum, member order/names/timestamps, extracted layout, document bytes against the repository copies and the DLL pin; it does not recompute the `Cargo.lock` stamp or check `Cargo.lock` workspace versions) |
| `check_packages.py` | stdlib-only static check of these files and `.github/workflows/release.yml`; `--print-version` prints the validated workspace version for the workflow |
| `pdfium.sha256` | the SHA-256 of the tested Windows x86_64 `pdfium.dll` (one `<hash>  pdfium.dll` line) |
| `README.md` | this file |

## Local build (Windows 11 x64)

Prerequisites are Rust 1.100.1 (the pinned toolchain in `rust-toolchain.toml`; `Cargo.toml` requires Rust 1.94 or newer), Python 3, Visual Studio C++ build tools with the Windows 10/11 SDK (including `rc.exe` for the embedded app icon resource and `fxc.exe`), and one SVG renderer for `scripts/gen_icons.py`: ImageMagick's `magick`, `rsvg-convert`, Inkscape or `cairosvg`. The icons are generated, not committed, so run `scripts/gen_icons.py` before building. `crates/app/build.rs` builds the embedded ICON resource from `packaging/windows/regolith.ico` when that file exists or otherwise from the generated PNGs under `packaging/linux/icons/hicolor`; when `rc.exe` is missing it warns and embeds no icon. Put `pdfium.dll` from the pinned `pdfium-win-x64.tgz` in the binary directory or point `REGOLITH_PDFIUM_LIB` at it; `REGOLITH_PDFIUM_LICENSE` can override the PDFium licence source checked at `fixtures/pdf-corpus/PDFIUM-LICENSE.txt`. Nothing is downloaded by the packaging script. `REGOLITH_PDFIUM_UNTESTED=1` allows a different DLL, and `REGOLITH_WINDOWS_KEEP=1` keeps the staging folder.

```powershell
python scripts/gen_icons.py
cargo build --release --bin regolith --features window --locked
$env:REGOLITH_PDFIUM_LIB = "C:\path\to\pdfium.dll"
python packaging/windows/package_release.py target/release 0.6.4
python packaging/windows/package_release.py --verify releases/Windows/0.6.4/Regolith-0.6.4-x86_64-Windows.zip --version 0.6.4
```

`package_release.py` refuses a version that is not `MAJOR.MINOR.PATCH`, does not match the workspace version in `Cargo.toml`, or has no matching `Cargo.lock` stamp in `LICENSE.md` (staging runs these document checks). It also refuses missing icons, documents or licence sources, a DLL whose name or SHA-256 does not match `pdfium.sha256` (unless `REGOLITH_PDFIUM_UNTESTED=1`), and any layout with missing or extra members. `--verify` re-checks the checksum, archive member set/order/timestamps, extracted layout, document bytes against the current repository copies and the DLL pin, but does not run the `Cargo.lock` stamp or workspace-version checks.

## CI release

`.github/workflows/release.yml` remains manual (`workflow_dispatch`) with a `platforms` choice input (`both`, `linux`, `windows`, `tarball`, `appimage`, default `both`) and the `publish_release` input defaulting to false. Each release channel has its own build/package job and five concurrent artifact-test shard jobs on their own runners: `windows_build` and the five `windows_tests` matrix shards on `windows-latest` (x64), alongside `tarball_build`/`tarball_tests` and `appimage_build`/`appimage_tests` on `ubuntu-24.04`. The channels run in parallel and never share a compile runner or container; selecting `linux` skips the Windows jobs, `windows` skips the Linux jobs, and `tarball` or `appimage` runs only that one Linux channel. All three channels are 3 builds plus 15 test shards = 18 concurrent jobs, under the 20-job Free-plan limit. `windows_build` runs with `contents: read`, the same full-SHA action pins and the same Rust 1.100.1 toolchain pin as the Linux jobs. It:

1. checks `Cargo.toml`, `Cargo.lock`, the `LICENSE.md` stamp and all static packaging checks with `python packaging/windows/check_packages.py --print-version`;
2. keeps the main-only publish guard (`publish_release` requires `refs/heads/main`);
3. downloads the pinned `chromium/8193` `pdfium-win-x64.tgz` and verifies its archive SHA-256 and the extracted `bin/pdfium.dll` against `packaging/windows/pdfium.sha256`;
4. verifies an SVG renderer, generates the icons, runs the workspace check (`cargo check --workspace --all-targets --all-features --locked`) and the targeted Windows platform/offline-path/PDFium/window-library tests;
5. builds `cargo build --release --bin regolith --features window --locked`, packages `Regolith-<version>-x86_64-Windows.zip`, and verifies the archive layout and checksum;
6. uploads the `windows-<version>` Actions artifact (`overwrite: true`, 30-day retention).

The separate `windows_tests` matrix runs five concurrent shards (`shard: [0, 1, 2, 3, 4]`); each downloads that artifact, verifies the zip with `package_release.py --verify` and its SHA-256, and runs `python scripts/windows_runtime_smoke.py --zip "$zip" --log-dir "Logs/windows-runtime-<shard>" --shards 5 --shard <shard>`. Shards 0-3 check the start contract, real window frame, saved note, and vault close/delete respectively; shard 4 runs the full first and fresh-Data launches and checks clean quit, fresh `Data/` skeleton and no outside writes. The runtime smoke extracts the portable zip into a folder whose path has spaces, launches the shipped `Regolith.exe` with the embedded `--test-vault` from an empty working folder under guarded `HOME`/`USERPROFILE`/`APPDATA`/`LOCALAPPDATA`/`TEMP` folders, and requires:

- the app log's `start` record to name the extracted `Regolith.exe`, the empty working folder and `["--test-vault"]`, with `os windows` and `arch x86_64`;
- the temporary test-vault copy under `Data/Cache/test-vaults` to match `test_vaults/test_vault_primary` byte for byte;
- a real top-level window with a non-blank, varied captured frame (a real-window capture saved under `--log-dir`);
- real keyboard input to create `Untitled.md` (`Ctrl+N`), type text into the editor, and reach the debounced save (or `Ctrl+S`), with the saved file on disk containing the typed text;
- `Ctrl+Alt+Q` to close the vault and delete the temporary copy, and `Ctrl+Q` to quit with exit code 0 and the `exit     code 0` log line;
- deleting `Data/` and launching again to recreate the fresh `Cache/`, `Logs/`, `Models/`, `State/` and empty `settings.toml` skeleton;
- no writes under the guarded home/temp/working folders, and the fixed install payload outside `Data/` to stay unchanged.

Each test shard uploads its copied app logs and window screenshots as `windows-tests-logs-<version>-<shard>` (`Logs/windows-runtime-<shard>`). The Tests workflow (`.github/workflows/ci.yml`) has a `windows` job that compiles the workspace and runs the targeted Windows tests, builds `target/debug/regolith.exe`, and runs the full runtime smoke unchanged with `--app target/debug/regolith.exe --log-dir Logs/windows-runtime` against a sandbox `Data/` folder; its logs upload as `windows-runtime-logs`.

When `publish_release` is true, the `publish` job needs the build and test jobs of every selected channel, downloads only the selected platform's artifacts, re-checks their `.sha256` files, and publishes those assets in the `v<version>` GitHub Release: the Linux tarball for `both`, `linux` or `tarball`, the AppImage for `both`, `linux` or `appimage`, and `Regolith-<version>-x86_64-Windows.zip` with its `.sha256` for `both` or `windows`.

## Local constraints and verification

- This repository's Linux container cannot build or run the Windows executable; the Windows GitHub Actions runner is the build, smoke and runtime-test route. A local Windows 11 x64 machine with MSVC build tools is the local equivalent; the same `scripts/windows_runtime_smoke.py --app` or `--zip` runs there.
- The Windows artifact test job drives the shipped executable's real window, editor keys, save, vault close, quit, fresh-`Data/` relaunch and no-outside-writes checks. Manual Windows 11 desktop checks still cover print, PDF rendering, IME/mixed DPI and single-instance desktop handoff; the smoke copies the test-vault fixture and checks the app log and disk state.
- The zip is reproducible (sorted member names, fixed 1980-01-01 timestamps, fixed Unix modes) and keeps text documents byte-for-byte (no BOM or CRLF rewriting during copy). `Data/settings.toml` is checked to be zero bytes. Member names use only forward slashes and are rejected if they contain `..`, a drive prefix or a backslash.
- The release is portable and unsigned: it has no installer or code-signing certificate. The executable carries an embedded icon resource when `crates/app/build.rs` finds `rc.exe` and the icon PNGs (or `packaging/windows/regolith.ico`); when `rc.exe` is unavailable the build warns and the executable falls back to the generic system icon. `packaging/windows` owns the archive layout; the archive also depends on the icons generated by `scripts/gen_icons.py` and the executable resource from `crates/app/build.rs`. The root `README.md` and `DEPENDENCIES.md` document the Windows layout and build dependencies.
