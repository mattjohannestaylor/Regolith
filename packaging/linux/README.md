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
| `appimage.sh` | **retired (D269)**: assembles an AppDir and calls `appimagetool`; kept for reference, not shipped |
| `tarball.sh` | writes the relocatable `.tar.gz` with the binary and `libpdfium.so` side by side |
| `flake.nix` | `nix develop` shell and a `nix build .#regolith` package |
| `check_packages.py` | stdlib-only self-check of these files (no Rust or package tools needed) |

**The tarball is the only format shipped for now** (D201, D269), with PDFium bundled. The deb, rpm and Nix files stay as extra recipes and are still checked, but they are not built for a release. AppImage is retired: the owner dropped it after reading what the format actually is, so `appimage.sh` stays in the tree as reference only and is not built or shipped. Flatpak is optional in spec 11.2 and is not started — it is the format to look at if a single-file or sandboxed bundle is ever wanted.

## Prerequisites

Common (run all commands from the repository root):

- Rust 1.94 or newer (`rust-version` in `Cargo.toml`) and cargo.
- `python3`, plus one SVG renderer for `gen_icons.py`: `rsvg-convert` (librsvg), Inkscape, `cairosvg`, or ImageMagick.
- Network access for `gen_notices.py`, which generates `THIRD_PARTY_NOTICES.md` (a `GITHUB_TOKEN` helps if GitHub
  rate-limits it). Neither the icons nor the notices are committed.
- A PDFium shared library. **Nothing here downloads it.** Get a release from
  <https://github.com/bblanchon/pdfium-binaries/releases>, for example
  `pdfium-linux-x64.tgz`; unpack it and take `lib/libpdfium.so`. Its licence file is already in this repository at
  `fixtures/pdf-corpus/PDFIUM-LICENSE.txt` (BSD-3-Clause and Apache-2.0); if your PDFium build ships its own LICENSE,
  point `REGOLITH_PDFIUM_LICENSE` at it. `build_deb.sh` and `tarball.sh` compare the library with
  `pdfium.sha256`, the one the tests ran with, and refuse another; `REGOLITH_PDFIUM_UNTESTED=1` allows it
  (needed for aarch64, which has no tested library yet).

Per format: `dpkg`/`dpkg-deb` for deb; `rpm-build`, `librsvg2-tools` and `pkgconf-pkg-config` for rpm; Nix with flakes enabled for the flake. The tarball needs only `tar` and `sha256sum`. (`appimagetool` is not needed: AppImage is retired, D269.)

The application enables its `window` feature by default (D183; see `crates/app/Cargo.toml`). Prepare it once:

```
cargo build --release --bin regolith
python3 scripts/gen_icons.py
python3 scripts/gen_notices.py
```

## deb

```
bash packaging/linux/build_deb.sh target/release 0.5.1 /tmp/regolith_0.5.1_amd64.deb
sudo dpkg -i /tmp/regolith_0.5.1_amd64.deb
sudo dpkg -r regolith
```

The first argument is the directory holding `regolith`; the second is the version; the third (optional) is the output
file, which defaults to `./regolith_VERSION_ARCH.deb`. Architecture comes from `dpkg --print-architecture`. The script
uses a private `mktemp` staging directory removed by an `EXIT` trap, so it is safe to rerun. It fails early with a
useful message when the binary, icons, notices or PDFium library are missing.

Installed layout: `/usr/bin/regolith`, `/usr/bin/libpdfium.so` (a symlink), all eight PNG sizes and the scalable SVG
under `/usr/share/icons/hicolor`, the desktop entry in `/usr/share/applications`, the GPL text as
`/usr/share/doc/regolith/copyright`, `LICENSE-CommitMono.txt` and `THIRD_PARTY_NOTICES.md` beside it, and
`/usr/lib/regolith/libpdfium.so` plus `PDFIUM-LICENSE.txt`. The symlink exists because the loader
(`crates/pdf-core/src/pdfium_backend.rs`) checks the executable's own directory for `libpdfium.so`; this keeps the real
binary at `/usr/bin/regolith` without a wrapper. Maintainer fields can be overridden with `DEBFULLNAME` and
`DEBEMAIL`.

## rpm

```
mkdir -p "$HOME/rpmbuild/SOURCES"
tar -czf "$HOME/rpmbuild/SOURCES/regolith-0.5.1.tar.gz" \
    --exclude=.git --exclude=target --exclude=Logs \
    --transform='s,^,regolith-0.5.1/,' .
cp /path/to/libpdfium.so "$HOME/rpmbuild/SOURCES/libpdfium.so"
rpmbuild -ba packaging/linux/regolith.spec
sudo rpm -i "$HOME/rpmbuild/RPMS/$(uname -m)/regolith-0.5.1-1."*.rpm
sudo rpm -e regolith
```

The spec builds with `cargo build --release --bin regolith --features window`, runs `gen_icons.py` during
`%build`, and installs the same layout as the deb (using `%{_libdir}`-independent literal `/usr/lib/regolith` so the
loader symlink path matches). `THIRD_PARTY_NOTICES.md` must be in the source tarball; the spec fails in `%build` if it
is not. `ExclusiveArch` is `x86_64` and `aarch64`: supply a PDFium library for the matching architecture. `%post` and
`%postun` refresh the desktop and icon caches.

## AppImage (retired, D269)

**Do not build this for a release.** The owner dropped the format on 2026-12-09 after reading what an
AppImage actually is; the tarball is the shipped bundle. The script remains below as reference.

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/appimage.sh target/release 0.5.1
```

The script builds `AppDir/usr/bin`, `AppDir/usr/share/applications`, `AppDir/usr/share/icons/hicolor`,
`AppDir/usr/lib/regolith`, the licences under `AppDir/usr/share/doc/regolith`, and an `AppRun` that exports
`REGOLITH_PDFIUM=$APPDIR/usr/lib/regolith/libpdfium.so` before execing the binary. `.DirIcon` points at the 256-pixel
PNG. It then calls `appimagetool "$APPDIR" "$OUT"` when that tool is on `PATH`; otherwise it prints how to obtain it
and exits 1 without writing an AppImage. Set `APPIMAGE_KEEP=1` to keep the staging AppDir for inspection; otherwise it
is removed on exit. Output defaults to `./Regolith-0.5.1-<arch>.AppImage`. AppImage files install by running them, so
there is no system uninstall step; delete the file (and any desktop integration made by your AppImage launcher).

## tarball

```
REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
    bash packaging/linux/tarball.sh target/release 0.5.1
```

The archive holds one top-level directory, `Regolith-0.5.1-<arch>/`, with `regolith` and `libpdfium.so` **side by
side** (the loader checks the executable's directory), the licences and `README.txt` under `Licenses/`, and all eight
PNG sizes plus the SVG under `share/icons/hicolor` (the exact layout is pinned in `AGENTS.md`). `README.txt` repeats
the run steps and where the logs go. The script verifies that `regolith`, `libpdfium.so`, `Licenses/PDFIUM-LICENSE.txt`
and the other licence files are in the archive before reporting success, and writes `<archive>.sha256` beside it. The
archive is reproducible (sorted members, zero owner, fixed timestamp); set `TARBALL_KEEP=1` to keep the staging
directory. Output defaults to `./Regolith-0.5.1-<arch>.tar.gz`.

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

- **GPL-3.0-or-later** (`LICENSE-GPL-3.0-or-later`): deb/AppImage install it as `copyright`; rpm/Nix keep the original
  name in the doc directory.
- **CommitMono, OFL-1.1** (`crates/app-ui/assets/fonts/LICENSE-CommitMono.txt`): the one font the binary embeds
  (`crates/app-ui/src/bundled.rs`); installed as `LICENSE-CommitMono.txt` in
  `/usr/share/doc/regolith` by deb, rpm and AppImage, and in `$out/share/doc/regolith` by Nix.
- **PDFium, BSD-3-Clause and Apache-2.0**: the library is installed into `/usr/lib/regolith/libpdfium.so` (deb, rpm,
  AppImage) together with `PDFIUM-LICENSE.txt` from `fixtures/pdf-corpus`. Nix does not bundle either file.
- **Third-party notices** (`THIRD_PARTY_NOTICES.md`, generated by `scripts/gen_notices.py`): installed into the doc
  directory by deb, rpm and AppImage; Nix copies it only when it is present in the source.

The loader's search order is `REGOLITH_PDFIUM`, the directory of the executable, the executable's `../lib` directory,
the current directory, then the system's libraries. deb and rpm use a symlink next to `/usr/bin/regolith`, the AppImage
uses `AppRun`, and Nix uses the environment variable, so each reaches the bundled or user-supplied library without
changing system library paths. The `../lib` entry supports a package that keeps the library one level above the
binary.

The shipped distribution format is **the tarball**, with PDFium bundled (D201, D269). The deb, rpm and Nix files stay as extra recipes that are not built for a release, and AppImage is retired. `tarball.sh` puts `libpdfium.so` next to the binary, which is where the loader looks, and copies the licences into `Licenses/`; it refuses to run without the library.

## What is verified, and what is not

Verified in the authoring sandbox (static checks only):

```
python3 packaging/linux/check_packages.py     # 80 checks passed, 0 failed
bash -n packaging/linux/build_deb.sh packaging/linux/appimage.sh
rpmspec -P packaging/linux/regolith.spec      # exit 0
```

`check_packages.py` imports `scripts/gen_icons.py` to read its real `SIZES`, checks that each script and the spec list
exactly those sizes, checks the desktop icon name against the generator, and checks that every licence name and the
loader names are present. It does not run cargo or any package builder.

**Not verified here:** no cargo build was run for this deliverable; `dpkg-deb`, `appimagetool` and Nix are not
installed in this sandbox, so no `.deb`, rpm or AppImage was built and no package was installed or uninstalled on a
real system (DOD-9 and /workspace/UNFINISHED_WORK.md 12.7 remain open). The Nix expression was reviewed but not evaluated, and the
GPUI system-library set in the flake and the Debian `Depends` line need checking with `ldd` on the target distribution.
The rpm spec was parsed with `rpmspec -P` but not built.
