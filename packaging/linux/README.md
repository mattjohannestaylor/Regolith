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
| `appimage.sh` | assembles an AppDir and calls `appimagetool`; kept for its later self-contained build (owner, 2026-12-24) |
| `tarball.sh` | writes the portable `.tar.gz` (`Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/`, `Data/`) |
| `flake.nix` | `nix develop` shell and a `nix build .#regolith` package |
| `check_packages.py` | stdlib-only self-check of these files (no Rust or package tools needed) |

**The tarball is the only format shipped for now** (D201), with PDFium bundled and everything inside one portable directory: top-level `Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` and `Data/`. `Bin/` is the fixed installation payload (`libpdfium.so` and the icons under `share/icons/hicolor`); `Data/` is the only writable folder (`Logs/`, `Models/`, `Cache/`, `State/` and `settings.toml`). Deleting `Data/` leaves a valid install: the next launch recreates the fresh skeleton. The deb, rpm and Nix files stay as extra recipes and are still checked, but they are not built for a release. The owner kept AppImage on 2026-12-24 because it can also be self-contained; its self-contained build and the Windows release come later, so `appimage.sh` is kept and not built for this tarball-first release. Flatpak is optional in spec 11.2 and is not started.

## Prerequisites

Common (run all commands from the repository root):

- Rust 1.94 or newer (`rust-version` in `Cargo.toml`) and cargo.
- `python3`, plus one SVG renderer for `gen_icons.py`: `rsvg-convert` (librsvg), Inkscape, `cairosvg`, or ImageMagick.
- Network access for `gen_notices.py`, which regenerates the third-party notices section of `LICENSE.md` (a
  `GITHUB_TOKEN` helps if GitHub rate-limits it). The icons are not committed; `LICENSE.md` is.
- A PDFium shared library. **Nothing here downloads it.** Get a release from
  <https://github.com/bblanchon/pdfium-binaries/releases>, for example
  `pdfium-linux-x64.tgz`; unpack it and take `lib/libpdfium.so`. Its licence file is already in this repository at
  `fixtures/pdf-corpus/PDFIUM-LICENSE.txt` (BSD-3-Clause and Apache-2.0); if your PDFium build ships its own LICENSE,
  point `REGOLITH_PDFIUM_LICENSE` at it. `build_deb.sh` and `tarball.sh` compare the library with
  `pdfium.sha256`, the one the tests ran with, and refuse another; `REGOLITH_PDFIUM_UNTESTED=1` allows it
  (needed for aarch64, which has no tested library yet).

Per format: `dpkg`/`dpkg-deb` for deb; `rpm-build`, `librsvg2-tools` and `pkgconf-pkg-config` for rpm; Nix with flakes enabled for the flake. The tarball needs only `tar` and `sha256sum`. AppImage is kept for its later self-contained build (owner, 2026-12-24) and needs `appimagetool` on `PATH` when that build runs.

The application enables its `window` feature by default (D183; see `crates/app/Cargo.toml`). Prepare it once:

```
cargo build --release --bin regolith
python3 scripts/gen_icons.py
python3 scripts/gen_notices.py
```

## deb

```
bash packaging/linux/build_deb.sh target/release 0.5.7 /tmp/regolith_0.5.7_amd64.deb
sudo dpkg -i /tmp/regolith_0.5.7_amd64.deb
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
tar -czf "$HOME/rpmbuild/SOURCES/regolith-0.5.7.tar.gz" \
    --exclude=.git --exclude=target --exclude=Logs \
    --transform='s,^,regolith-0.5.7/,' .
cp /path/to/libpdfium.so "$HOME/rpmbuild/SOURCES/libpdfium.so"
rpmbuild -ba packaging/linux/regolith.spec
sudo rpm -i "$HOME/rpmbuild/RPMS/$(uname -m)/regolith-0.5.7-1."*.rpm
sudo rpm -e regolith
```

The spec builds with `cargo build --release --bin regolith --features window`, runs `gen_icons.py` during
`%build`, and installs the same layout as the deb (using `%{_libdir}`-independent literal `/usr/lib/regolith` so the
loader symlink path matches). `LICENSE.md` must be in the source tarball with the generated notices matching
`Cargo.lock`; the spec fails in `%build` if it is missing or out of date. `ExclusiveArch` is `x86_64` and `aarch64`:
supply a PDFium library for the matching architecture. `%post` and `%postun` refresh the desktop and icon caches.

## AppImage (kept for later, owner 2026-12-24)

**Not built for this tarball-first release.** The owner kept AppImage because it can also be a
self-contained bundle; its self-contained layout is planned after the tarball. The script remains
below for that later work.

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/appimage.sh target/release 0.5.7
```

The script builds `AppDir/usr/bin`, `AppDir/usr/share/applications`, `AppDir/usr/share/icons/hicolor`,
`AppDir/usr/lib/regolith`, the licences under `AppDir/usr/share/doc/regolith`, and an `AppRun` that exports
`REGOLITH_PDFIUM=$APPDIR/usr/lib/regolith/libpdfium.so` before execing the binary. `.DirIcon` points at the 256-pixel
PNG. It then calls `appimagetool "$APPDIR" "$OUT"` when that tool is on `PATH`; otherwise it prints how to obtain it
and exits 1 without writing an AppImage. Set `APPIMAGE_KEEP=1` to keep the staging AppDir for inspection; otherwise it
is removed on exit. Output defaults to `./Regolith-0.5.7-<arch>.AppImage`. AppImage files install by running them, so
there is no system uninstall step; delete the file (and any desktop integration made by your AppImage launcher).

## tarball

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/tarball.sh target/release 0.5.7
```

The archive holds one top-level directory, `Regolith-0.5.7-<arch>/`, with exactly six top-level items:

```
Regolith-0.5.7-x86_64/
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
written outside `Data/`.

The install directory is portable and self-contained: the application writes nothing outside `Data/`, keeps its log
in `Data/Logs`, and loads `Bin/libpdfium.so` from beside the executable. `Regolith` takes the same arguments as the
development binary (`./Regolith [FILE]`; `--log-dir` still overrides the log folder). The script checks that the top
level is exactly `Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` and `Data/`, that the `Bin/` payload,
the `Data/` folders, `settings.toml` and every icon are present, and that `LICENSE.md` carries the AGPL, PDFium,
CommitMono and third-party notices before reporting success, and it writes `<archive>.sha256` beside it. The archive is
reproducible (sorted members, zero owner, fixed timestamp); set `TARBALL_KEEP=1` to keep the staging directory. Output
defaults to `./Regolith-0.5.7-<arch>.tar.gz`.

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
`lib/libpdfium.so` inside that path). The
exact set of GPUI linkage libraries in `buildInputs` is a best effort and has not been verified by a Nix build here.

## Licences and PDFium in each format

- **Combined licence document** (`LICENSE.md`): the single root licence file carries AGPL-3.0-or-later, PDFium and
  CommitMono together with the generated third-party notices and the `Cargo.lock` stamp. The tarball ships it at top
  level; deb and AppImage install it as `/usr/share/doc/regolith/copyright`; rpm and Nix install it as `LICENSE.md`
  in their doc directory.
- **CommitMono, OFL-1.1** (`crates/app-ui/assets/fonts/LICENSE-CommitMono.txt`): the one font the binary embeds
  (`crates/app-ui/src/bundled.rs`); installed as `LICENSE-CommitMono.txt` in
  `/usr/share/doc/regolith` by deb, rpm and AppImage, and in `$out/share/doc/regolith` by Nix.
- **PDFium, BSD-3-Clause and Apache-2.0**: the library is installed into `/usr/lib/regolith/libpdfium.so` (deb, rpm,
  AppImage) together with `PDFIUM-LICENSE.txt` from `fixtures/pdf-corpus`. Nix does not bundle either file.
- **Third-party notices**: the generated section at the end of `LICENSE.md`, written by `scripts/gen_notices.py` and
  stamped with the `Cargo.lock` sha256; every package that installs `LICENSE.md` carries it inside the licence
  document.

The loader's search order is `REGOLITH_PDFIUM`, `/usr/lib/regolith`, `/usr/lib64/regolith`, `<executable folder>/Bin`,
the directory of the executable, its `../lib` directory, then the system's libraries (the current folder is never a
candidate). deb and rpm use a symlink next to `/usr/bin/regolith`, the tarball keeps `libpdfium.so` in `Bin/`, the
AppImage uses `AppRun`, and Nix uses the environment variable, so each reaches the bundled or user-supplied library
without changing system library paths. The `../lib` entry supports a package that keeps the library one level above the
binary.

The shipped distribution format is **the tarball**, with PDFium bundled (D201). The deb, rpm and Nix files stay as extra recipes that are not built for a release; AppImage is kept for a later self-contained build. `tarball.sh` puts the binary at `Regolith`, `libpdfium.so` in `Bin/`, and the combined licence document in top-level `LICENSE.md`; it refuses to run without the library.

## What is verified, and what is not

Verified in the authoring sandbox (static checks only):

```
python3 packaging/linux/check_packages.py     # 84 checks passed, 0 failed
bash -n packaging/linux/build_deb.sh packaging/linux/appimage.sh
rpmspec -P packaging/linux/regolith.spec      # exit 0
```

`check_packages.py` imports `scripts/gen_icons.py` to read its real `SIZES`, checks that each script and the spec list
exactly those sizes, checks the desktop icon name against the generator, and checks that every licence name and the
loader names are present. It does not run cargo or any package builder.

**Not verified here:** no cargo build was run for this deliverable; `dpkg-deb`, `appimagetool` and Nix are not
installed in this sandbox, so no `.deb`, rpm or AppImage was built and no package was installed or uninstalled on a
real system (DOD-9 and item 12.7 of the owner's 2026-11-23 ticket remain open). The Nix expression was reviewed but not evaluated, and the
GPUI system-library set in the flake and the Debian `Depends` line need checking with `ldd` on the target distribution.
The rpm spec was parsed with `rpmspec -P` but not built.
