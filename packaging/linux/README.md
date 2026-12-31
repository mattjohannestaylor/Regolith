# Linux packages

`regolith.desktop` is the desktop entry every Linux package installs. Its `Icon=regolith` matches the icons that
`scripts/gen_icons.py` makes from the logo, `assets/icon/regolith.svg` (REQ-VIS-7c). The generator writes these PNG
sizes into `hicolor/<size>x<size>/apps/regolith.png` — **16, 24, 32, 48, 64, 128, 256, 512** — plus
`hicolor/scalable/apps/regolith.svg`. The generated files are not committed.

This directory holds:

| File | Purpose |
| --- | --- |
| `regolith.desktop` | the desktop entry shipped by every format |
| `build_deb.sh` | builds a Debian/Ubuntu `.deb` from an already built binary directory |
| `regolith.spec` | rpm spec: builds the binary from source and installs the same layout |
| `appimage.sh` | assembles a self-contained AppDir and calls `appimagetool` (AppRun points `REGOLITH_DATA_DIR` at `Data/` beside the AppImage and registers the desktop entry and icons under `XDG_DATA_HOME`) |
| `appimage_release.sh` | writes the versioned portable AppImage release zip (`Regolith-<version>-<arch>-AppImage.zip`) holding `Regolith.AppImage`, its `.sha256`, the docs and `Data/` |
| `tarball.sh` | writes the portable binary `.tar.gz` (`Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/`, `Data/`) |
| `flake.nix` | `nix develop` shell and a `nix build .#regolith` package |
| `ci_release.sh` | builds and verifies one Linux release channel (`FORMAT=tarball` or `FORMAT=appimage`) inside the pinned Ubuntu 22.04 container; called by that channel's build job in `.github/workflows/release.yml` |
| `check_packages.py` | stdlib-only self-check of these files (no Rust or package tools needed); it also runs `packaging/windows/check_packages.py` |

**The shipped formats are the binary tarball and the AppImage release** (owner, 2026-12-28; D201 originally made the tarball the only one), plus the Windows 11 portable zip built by the Windows release job from `packaging/windows/` (`Regolith-<version>-x86_64-Windows.zip`, with `Regolith.exe` and `Bin/pdfium.dll` in place of the Linux binary and library; see `packaging/windows/README.md`). All bundle PDFium and keep everything inside one portable directory with a writable `Data/` folder (`Logs/`, `Models/`, `Cache/`, `State/`, `settings.toml`); deleting `Data/` leaves a valid install whose next launch recreates the fresh skeleton. The binary tarball's top level is `Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` (`libpdfium.so` and the icons under `share/icons/hicolor`) and `Data/`. The AppImage release has `Regolith.AppImage` (self-contained: binary, PDFium, desktop entry, icons, licences), its `.sha256`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md` and `Data/` inside `Regolith-<version>-<arch>-AppImage/`. The short inner name leaves room for deep launch paths when KDE KIO names the transient systemd unit after the executable path; the outer folder and zip stay versioned. The deb, rpm and Nix files stay as extra recipes and are still checked, but they are not built for a release. Flatpak is optional in spec 11.2 and is not started.

Local release builds stage their output under the repository's gitignored `releases/` folder, one subfolder per format and version: `releases/Tarball/<version>/Regolith-<version>-<arch>-Tarball.tar.gz` (with `.sha256`), `releases/AppImage/<version>/Regolith-<version>-<arch>-AppImage.zip` (with `.sha256`) and, on Windows, `releases/Windows/<version>/Regolith-<version>-x86_64-Windows.zip` (with `.sha256`). This folder is optional staging only, is not committed, and is recreated automatically by `tarball.sh`, `appimage_release.sh` or `packaging/windows/package_release.py` when you run a local build. CI release builds run on GitHub Actions and upload their archives and checksums as workflow artifacts; enabling `publish_release` also creates a GitHub Release tagged `v<version>` from those artifacts. Local `releases/` output is not uploaded automatically.

## Release builds

**Tests and the release build are two separate manual levers.** **Actions → Tests → Run workflow** (`.github/workflows/ci.yml`) runs chunked Linux jobs for formatting/clippy/check, static gates and Python tests, workspace and window unit tests, PDFium/hayro backends, diagram backends, headless goldens, the XTEST real-window suite with runtime control inventory, and the Wayland capture, without building or packaging a release. It also has a `windows` job on `windows-latest` that installs Rust 1.100.1, downloads and checks the pinned Windows PDFium, runs the workspace check (`--all-targets --all-features`) and targeted Windows platform/offline-path/PDFium/window-library tests, builds `Regolith.exe`, and drives that compiled debug executable through `scripts/windows_runtime_smoke.py --app` (real test-vault window, keyboard-created and saved note, clean close and quit, fresh `Data/` recreation, no writes outside `Data/`). The Linux Tests jobs run cargo-built tests and harnesses against the debug binary and do not package release artifacts. **Actions → Release → Run workflow** builds, packages and tests the release artifacts. Nothing runs on push or pull request.

**Manual CI is the primary release build, with one compile/build/package job and five concurrent artifact-test shard jobs per channel (18 jobs for all three channels, within the 20-job Free-plan limit).** Run **Actions → Release → Run workflow** on `main` (`.github/workflows/release.yml`). Choose `platforms`: `both` (default) runs all three channels; `linux` runs both Linux channels; `windows` runs only the Windows channel; `tarball` or `appimage` runs one Linux channel alone. For channel work, dispatch one Release run per channel so their separate concurrency groups run in parallel. Every channel owns a separate build job and five separate artifact-test shard jobs on their own runners, and the channels run in parallel without sharing a compile runner or container: `tarball_build` and the five `tarball_tests` matrix shards (`ubuntu-24.04`), `appimage_build` and the five `appimage_tests` shards (`ubuntu-24.04`), and `windows_build` and the five `windows_tests` shards (`windows-latest`). The workflow takes the version from `Cargo.toml`, checks `Cargo.lock`, the licence stamp and the Python packaging checkers; each Linux build job runs `packaging/linux/ci_release.sh` for its single `FORMAT` inside a pinned `ubuntu:22.04` container (glibc 2.35). Inside the container it downloads the pinned checksum-verified rustup installer, installs Rust 1.100.1, verifies the binary requires no `GLIBC_` symbol newer than `2.35`, downloads the pinned checksum-verified PDFium archive (and `appimagetool` plus the pinned type2 runtime for the AppImage channel), generates the icons, builds that channel's archive, and checks its `.sha256`. Each Linux test shard downloads only its own channel's artifact and runs `scripts/artifact_suite.py --shards 5 --shard N`: it verifies the checksum and shipped layout, runs that channel's portable smoke on the extracted package on shard 0 (`scripts/release_smoke.py --install` for the tarball, `scripts/appimage_smoke.py --package` for the AppImage), installs the optional OCR models into the artifact's `Data/Models`, and runs its disjoint fifth of the real-window XTEST suite plus that slice's runtime control inventory against the shipped executable (not `target/debug/regolith`). The Windows build job downloads the pinned checksum-verified `chromium/8193` Windows x64 PDFium archive, verifies `pdfium.dll` against `packaging/windows/pdfium.sha256`, runs the workspace check and targeted Windows tests, builds `Regolith.exe`, packages `Regolith-<version>-x86_64-Windows.zip`, and verifies its layout and checksum. The five Windows test shards each verify the downloaded archive and run `scripts/windows_runtime_smoke.py --zip --shards 5 --shard N`: shards 0-3 check the start contract, real window frame, saved note and vault close/delete; shard 4 runs the full first and fresh-Data launches, clean quit, fresh `Data/` skeleton and no writes outside `Data/`. Each build job uploads its channel artifact (`tarball-<version>`, `appimage-<version>`, `windows-<version>`); each test shard uploads its logs under a shard-suffixed artifact name. Leave `publish_release` off for downloadable artifacts only; enable it on `main` to create a GitHub Release tagged `v<version>` only after the build and all five test shards for every selected channel succeed.

**Local compilation is the backup route for Matt's system** (and for offline work) when the manual CI release is unavailable. The commands in the sections below build the same archives locally (into the gitignored `releases/` staging folder or an explicit output path); they do not require GitHub Actions.

## Prerequisites

Common (run all commands from the repository root):

- Rust 1.94 or newer (`rust-version` in `Cargo.toml`) and cargo.
- `python3`, plus one SVG renderer for `gen_icons.py`: `rsvg-convert` (librsvg), Inkscape, `cairosvg`, or ImageMagick.
- Network access for `gen_notices.py`, which regenerates the third-party notices section of `LICENSE.md` (a
  `GITHUB_TOKEN` helps if GitHub rate-limits it). The icons are not committed; `LICENSE.md` is.
- A PDFium shared library. **The local packaging scripts (`build_deb.sh`, `tarball.sh`, `appimage.sh` and
  `appimage_release.sh`) download nothing**; the manual CI release (`.github/workflows/release.yml`) downloads the
  pinned `chromium/8193` archive and verifies both its checksum and `packaging/linux/pdfium.sha256`. For a local build,
  get a release from <https://github.com/bblanchon/pdfium-binaries/releases>, for example `pdfium-linux-x64.tgz`;
  unpack it and take `lib/libpdfium.so`. Its licence file is already in this repository at
  `fixtures/pdf-corpus/PDFIUM-LICENSE.txt` (BSD-3-Clause and Apache-2.0); if your PDFium build ships its own LICENSE,
  point `REGOLITH_PDFIUM_LICENSE` at it. `build_deb.sh`, `tarball.sh`, `appimage.sh` and (through it)
  `appimage_release.sh` compare the library with `pdfium.sha256`, the one the tests ran with, and refuse
  another; `REGOLITH_PDFIUM_UNTESTED=1` allows it (needed for aarch64, which has no tested library yet).

Per format: `dpkg`/`dpkg-deb` for deb; `rpm-build`, `librsvg2-tools` and `pkgconf-pkg-config` for rpm; Nix with flakes enabled for the flake. The tarball needs only `tar` and `sha256sum`. The AppImage needs `appimagetool` on `PATH` (the scripts do not download it).

The application enables its `window` feature by default (D183; see `crates/app/Cargo.toml`). Prepare it once:

```
cargo build --release --bin regolith
python3 scripts/gen_icons.py
python3 scripts/gen_notices.py
```

## deb

```
bash packaging/linux/build_deb.sh target/release 0.6.5 /tmp/regolith_0.6.5_amd64.deb
sudo dpkg -i /tmp/regolith_0.6.5_amd64.deb
sudo dpkg -r regolith
```

The first argument is the directory holding `regolith`; the second is the version; the third (optional) is the output
file, which defaults to `./regolith_VERSION_ARCH.deb`. Architecture comes from `dpkg --print-architecture`. The script
uses a private `mktemp` staging directory removed by an `EXIT` trap, so it is safe to rerun. It fails early with a
useful message when the binary, icons, licence document or PDFium library are missing.

Installed layout: `/usr/bin/regolith`, `/usr/bin/libpdfium.so` (a symlink), all eight PNG sizes and the scalable SVG
under `/usr/share/icons/hicolor`, the desktop entry in `/usr/share/applications`, the combined `LICENSE.md` as
`/usr/share/doc/regolith/copyright`, `LICENSE-CommitMono.txt` beside it, and
`/usr/lib/regolith/libpdfium.so` plus `PDFIUM-LICENSE.txt`. The symlink exists because the loader
(`crates/pdf-core/src/pdfium_backend.rs`) checks the executable's own directory for `libpdfium.so`; this keeps the real
binary at `/usr/bin/regolith` without a wrapper. Maintainer fields can be overridden with `DEBFULLNAME` and
`DEBEMAIL`.

## rpm

```
mkdir -p "$HOME/rpmbuild/SOURCES"
tar -czf "$HOME/rpmbuild/SOURCES/regolith-0.6.5.tar.gz" \
    --exclude=.git --exclude=target --exclude=Logs \
    --transform='s,^,regolith-0.6.5/,' .
cp /path/to/libpdfium.so "$HOME/rpmbuild/SOURCES/libpdfium.so"
rpmbuild -ba packaging/linux/regolith.spec
sudo rpm -i "$HOME/rpmbuild/RPMS/$(uname -m)/regolith-0.6.5-1."*.rpm
sudo rpm -e regolith
```

The spec builds with `cargo build --release --bin regolith --features window`, runs `gen_icons.py` during
`%build`, and installs the same layout as the deb (using `%{_libdir}`-independent literal `/usr/lib/regolith` so the
loader symlink path matches). `LICENSE.md` must be in the source tarball with the generated notices matching
`Cargo.lock`; the spec fails in `%build` if it is missing or out of date. `ExclusiveArch` is `x86_64` and `aarch64`:
supply a PDFium library for the matching architecture. `%post` and `%postun` refresh the desktop and icon caches.

## AppImage

The AppImage is self-contained: the binary, PDFium (`usr/lib/regolith/libpdfium.so`), the desktop entry, the
icons and the licences are inside the one `.AppImage` file. An AppImage mounts read-only, so its writable
`Data/` folder lives beside the AppImage file. `AppRun` sets `REGOLITH_DATA_DIR` to `$(dirname "$APPIMAGE")/Data`
(overridable by setting `REGOLITH_DATA_DIR`) and `REGOLITH_PDFIUM` to the bundled library; the next launch
recreates the fresh `Data/` skeleton if it was deleted.

`AppRun` also registers the desktop entry and icons with the user's XDG data directory before it starts the
app, so the window, taskbar and launcher show the Regolith icon without an AppImage integration tool. On KDE
Plasma Wayland, KWin looks up the window's `app_id` (`regolith`, set in `crates/app-ui/src/window.rs`) as
`<app_id>.desktop` in `$XDG_DATA_HOME/applications` or the system application directories and resolves its
`Icon=` from the icon theme; the bundled entry and icons inside the read-only mount are not seen there, so a
bare AppImage falls back to the generic Wayland "W" icon. `AppRun` writes
`${XDG_DATA_HOME:-$HOME/.local/share}/applications/regolith.desktop` from the shipped
`AppDir/usr/share/applications/regolith.desktop` (appimagetool stamps its `X-AppImage-Version=` key only on
the AppDir root copy) with `Exec=` rewritten to the quoted
absolute path of the running AppImage plus `%F` and `Icon=regolith`, and copies the eight hicolor PNG sizes
plus the scalable SVG from the AppDir into `${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor`. A relative or
empty `XDG_DATA_HOME` falls back to `$HOME/.local/share` as the XDG base-directory spec requires; both the
AppImage path and the script handle spaces and the desktop-entry `Exec=` escapes. Writes use a temporary file
and rename in the target directory, skip files whose bytes already match, and only print a warning and carry
on when the data directory cannot be created or written (for example a read-only home). Multiple launches
install the same bytes, and the last launched AppImage path wins if two copies are started from different
locations. KWin reads the icon when a window is created, so already-open windows keep their previous icon until
the app is started again; if Plasma's service or icon cache is stale, run `kbuildsycoca6 --noincremental` or
log out and back in. The registration is user-level state outside the portable folder: to remove it, delete
`~/.local/share/applications/regolith.desktop` and the `regolith.png`/`regolith.svg` files under
`~/.local/share/icons/hicolor`, along with the AppImage and its `Data/` folder.

Build the portable release (the zip contains `Regolith-0.6.5-<arch>-AppImage/` with `Regolith.AppImage`, its
`.sha256`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md` and `Data/`):

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/appimage_release.sh target/release 0.6.5
```

To build only the `Regolith.AppImage` file:

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/appimage.sh target/release 0.6.5
```

Both scripts check PDFium against `pdfium.sha256` and the `Cargo.lock` stamp in `LICENSE.md`;
`REGOLITH_PDFIUM_UNTESTED=1` allows another library. `appimage.sh` builds `AppDir/usr/bin`,
`AppDir/usr/share/applications`, `AppDir/usr/share/icons/hicolor`, `AppDir/usr/lib/regolith`, the licences and
docs under `AppDir/usr/share/doc/regolith`, and `AppRun`; the 256-pixel PNG is also copied to `AppDir/regolith.png` because `appimagetool` requires the `Icon=` image at the AppDir root, and `.DirIcon` points at the 256-pixel PNG. It calls
`appimagetool --runtime-file "$APPIMAGETOOL_RUNTIME_FILE" "$APPDIR" "$OUT"` when both `appimagetool` and
`APPIMAGETOOL_RUNTIME_FILE` are set (the explicit flag is required because appimagetool 1.9.1 does not read the
environment variable), or `appimagetool "$APPDIR" "$OUT"` when no runtime file is named; otherwise it prints how to
obtain appimagetool and exits 1 without writing an AppImage. Set `APPIMAGE_KEEP=1` to keep the staging AppDir for inspection; otherwise it is
removed on exit. `appimage.sh` output defaults to `./Regolith.AppImage`; the release script
`appimage_release.sh` defaults to `releases/AppImage/0.6.5/Regolith-0.6.5-<arch>-AppImage.zip` and writes a
matching `.sha256`; set `APPIMAGE_RELEASE_KEEP=1` to keep the staging directory. AppImage files install by running them, so there is no system uninstall step; delete the
file, its `Data/` folder and the desktop entry/icons `AppRun` registered under `$XDG_DATA_HOME` (or
`~/.local/share`).

## tarball

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/tarball.sh target/release 0.6.5
```

`tarball.sh` defaults to `releases/Tarball/0.6.5/Regolith-0.6.5-<arch>-Tarball.tar.gz` and writes a matching
`.sha256`. The archive holds one top-level directory, `Regolith-0.6.5-<arch>-Tarball/`, with exactly six top-level items:

```
Regolith-0.6.5-x86_64-Tarball/
├── Regolith              the application binary
├── README.md
├── LICENSE.md            the single licence document: AGPL, PDFium, CommitMono and generated third-party notices
├── DEPENDENCIES.md
├── Bin/                  fixed installation payload; the application never writes here
│   ├── libpdfium.so
│   └── share/icons/hicolor/  all eight PNG sizes and the scalable SVG
└── Data/                 the only writable folder
    ├── Logs/             run logs
    ├── Models/           optional OCR models (text-detection.onnx, text-recognition.onnx)
    ├── Cache/            derived caches, VCS temporary indexes, temporary test-vault copies, print scratch
    ├── State/            recent vaults, dictionaries, user words, custom theme, single-instance socket
    └── settings.toml
```

After the release build, run the portable-layout smoke (the release gate does this too):

```
python3 scripts/release_smoke.py --app target/release/regolith --pdfium /path/to/libpdfium.so
```

It stages the six-item layout outside the repository under a path longer than the AF_UNIX socket limit, runs the
release binary from an empty working folder with isolated `HOME`/`XDG_*`/`TMPDIR`, and checks `--version`, CLI
`--test-vault`, deleting `Data/` and launching again so the fresh skeleton is recreated, the real-window File -> Open
test vault / Close test vault rows, the temporary copy's deletion, the log under `Data/Logs`, and that nothing is
written outside `Data/`. With `--install DIR` it copies an extracted release install directory into that staging area
instead of building one from `--app`/`--pdfium`. The tarball artifact test job runs it with `--install` on the
extracted tarball (through `scripts/artifact_suite.py`), so the shipped files themselves are exercised, and then runs
the full real-window XTEST suite against the shipped executable across five concurrent shard runners. The AppImage
artifact test shards do the same with `scripts/appimage_smoke.py --package` and the AppImage release zip.

The install directory is portable and self-contained: the application writes nothing outside `Data/`, keeps its log
in `Data/Logs`, and loads `Bin/libpdfium.so` from beside the executable. `Regolith` takes the same arguments as the
development binary (`./Regolith [FILE]`; `--log-dir` still overrides the log folder). The script checks that the top
level is exactly `Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` and `Data/`, that the `Bin/` payload,
the `Data/` folders, `settings.toml` and every icon are present, and that `LICENSE.md` carries the AGPL, PDFium,
CommitMono and third-party notices before reporting success, and it writes `<archive>.sha256` beside it. The archive is
reproducible (sorted members, zero owner, fixed timestamp); set `TARBALL_KEEP=1` to keep the staging directory. Output
defaults to `./Regolith-0.6.5-<arch>-Tarball.tar.gz`.

## Nix

```
nix develop
nix build .#regolith
REGOLITH_PDFIUM=/path/to/libpdfium.so ./result/bin/regolith
```

The package builds with `rustPlatform.buildRustPackage` and the `window` feature, generates the icons in `preBuild`,
and installs the desktop entry, all icon sizes and the licences. `doCheck` is off because the Gate 0 acceptance stubs
fail on purpose. The devShell carries cargo, rustfmt, clippy, the icon and package tools and the window's system
libraries.

**PDFium is not fetched or bundled by the flake.** Set `REGOLITH_PDFIUM` at run time, as above. Without it the app
is broken for PDFs and shows the reason (D159); it does **not** fall back to hayro. A private derivative can pass
`pdfiumLib = /path/to/store-dir;` to `mkRegolith` to wrap the binary with that variable (the wrapper assumes
`lib/libpdfium.so` inside that path). `buildInputs` lists the Wayland, X11, fontconfig, FreeType and Vulkan
libraries the GPUI window build links against; adjust that list for your nixpkgs or platform if linking needs
another library.

## Licences and PDFium in each format

- **Combined licence document** (`LICENSE.md`): the single root licence file carries AGPL-3.0-or-later, PDFium and
  CommitMono together with the generated third-party notices and the `Cargo.lock` stamp. The tarball, Windows zip and
  AppImage release ship it at top level beside `Data/`; the AppImage also carries it as
  `/usr/share/doc/regolith/copyright`; deb installs it as `/usr/share/doc/regolith/copyright`; rpm and Nix install it
  as `LICENSE.md` in their doc directory.
- **CommitMono, OFL-1.1** (`crates/app-ui/assets/fonts/LICENSE-CommitMono.txt`): the one font the binary embeds
  (`crates/app-ui/src/bundled.rs`); installed as `LICENSE-CommitMono.txt` in
  `/usr/share/doc/regolith` by deb, rpm and AppImage, and in `$out/share/doc/regolith` by Nix.
- **PDFium, BSD-3-Clause and Apache-2.0**: the library is installed into `/usr/lib/regolith/libpdfium.so` (deb, rpm,
  AppImage) together with `PDFIUM-LICENSE.txt` from `fixtures/pdf-corpus`; the Windows zip ships `Bin/pdfium.dll`
  under the same combined licence document. Nix does not bundle either file.
- **Third-party notices**: the generated section at the end of `LICENSE.md`, written by `scripts/gen_notices.py` and
  stamped with the `Cargo.lock` sha256; every package that installs `LICENSE.md` carries it inside the licence
  document.

The loader's search order is `REGOLITH_PDFIUM`, `/usr/lib/regolith`, `/usr/lib64/regolith`, `<executable folder>/Bin`,
the directory of the executable, its `../lib` directory, then the system's libraries (the current folder is never a
candidate); on Windows the platform library name is `pdfium.dll`. deb and rpm use a symlink next to
`/usr/bin/regolith`, the tarball keeps `libpdfium.so` in `Bin/`, the Windows zip keeps `pdfium.dll` in `Bin/`, the
AppImage uses `AppRun`, and Nix uses the environment variable, so each reaches the bundled or user-supplied library
without changing system library paths. The `../lib` entry supports a package that keeps the library one level above the
binary.

The shipped distribution formats are **the binary tarball, the AppImage release and the Windows portable zip**, with
PDFium bundled in all three (owner, 2026-12-28). The deb, rpm and Nix files stay as extra recipes that are not built for
a release. `tarball.sh` puts the binary at `Regolith`, `libpdfium.so` in `Bin/`, and the combined licence document in
top-level `LICENSE.md`; `appimage_release.sh` puts the self-contained `Regolith.AppImage` plus the docs and `Data/` in
`Regolith-<version>-<arch>-AppImage/`; `packaging/windows/package_release.py` puts `Regolith.exe`, `pdfium.dll` in
`Bin/` and the same docs and `Data/` in `Regolith-<version>-x86_64-Windows.zip`. All refuse to run without the library.
