#!/usr/bin/env bash
# Assemble a Regolith AppImage from an already built binary directory (/workspace/UNFINISHED_WORK.md 3.7, DOD-9).
#
# KEPT FOR LATER (owner, 2026-12-24): the owner kept AppImage because it can also be self-contained;
# the tarball is shipped first, and this script gets its self-contained layout later.
# `packaging/linux/check_packages.py` still syntax-checks it so it does not rot, but nothing in the
# tarball release path calls it.
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Usage (from the repository root):
#
#     python3 scripts/gen_icons.py
#     python3 scripts/gen_notices.py
#     REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
#         packaging/linux/appimage.sh target/release 0.5.7 [output.AppImage]
#
# Nothing is downloaded. Put libpdfium.so in the binary directory or set REGOLITH_PDFIUM_LIB;
# REGOLITH_PDFIUM_LICENSE overrides the licence file copied from fixtures/pdf-corpus.
# appimagetool is called only when it is on PATH; the AppDir is still assembled otherwise.
# Set APPIMAGE_KEEP=1 to keep the staging directory for inspection.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
ICONS="$HERE/icons"

# Keep in sync with SIZES in scripts/gen_icons.py; packaging/linux/check_packages.py enforces that.
SIZES=(16 24 32 48 64 128 256 512)

die() { printf 'appimage.sh: %s\n' "$*" >&2; exit 1; }
usage() {
    cat >&2 <<'USAGE'
Usage: appimage.sh BIN_DIR VERSION [OUTPUT.AppImage]
  BIN_DIR   directory holding the built `regolith` binary (and optionally libpdfium.so)
  VERSION   version used in the AppImage file name
  OUTPUT    output .AppImage (default ./Regolith-VERSION-ARCH.AppImage)
Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, APPIMAGE_KEEP
USAGE
}

if (( $# < 2 || $# > 3 )); then
    usage
    exit 2
fi
BIN_DIR="$1"
VERSION="$2"

# AppImage file names use the machine architecture, not Debian's names.
case "$(uname -m)" in
    x86_64|aarch64) ARCH="$(uname -m)" ;;
    *) die "unsupported machine architecture '$(uname -m)' for an AppImage" ;;
esac

OUT="${3:-$PWD/Regolith-${VERSION}-${ARCH}.AppImage}"
case "$OUT" in
    /*) ;;
    *) OUT="$PWD/$OUT" ;;
esac

PDFIUM_LIB="${REGOLITH_PDFIUM_LIB:-$BIN_DIR/libpdfium.so}"
PDFIUM_LICENSE="${REGOLITH_PDFIUM_LICENSE:-$ROOT/fixtures/pdf-corpus/PDFIUM-LICENSE.txt}"

[[ -d "$BIN_DIR" ]] || die "binary directory '$BIN_DIR' does not exist"
[[ -x "$BIN_DIR/regolith" ]] || die "expected an executable '$BIN_DIR/regolith'"
[[ -f "$PDFIUM_LIB" ]] || die "PDFium library '$PDFIUM_LIB' is missing; put libpdfium.so in BIN_DIR or set REGOLITH_PDFIUM_LIB (see README.md)"
[[ "$(basename -- "$PDFIUM_LIB")" == "libpdfium.so" ]] || die "the library must be named libpdfium.so"

for required in \
    "$HERE/regolith.desktop" \
    "$ROOT/LICENSE.md" \
    "$ROOT/crates/app-ui/assets/fonts/LICENSE-CommitMono.txt" \
    "$PDFIUM_LICENSE"
do
    [[ -f "$required" ]] || die "required file '$required' is missing; see packaging/linux/README.md"
done
# The notices name the exact crates, so they must come from this Cargo.lock (scripts/gen_notices.py writes the line).
LOCK="$(sha256sum -- "$ROOT/Cargo.lock" | cut -d ' ' -f 1)"
grep -qF -- "Cargo.lock sha256: $LOCK" "$ROOT/LICENSE.md" \
    || die "the notices in LICENSE.md were made for another Cargo.lock; run: python3 scripts/gen_notices.py"
for size in "${SIZES[@]}"; do
    [[ -f "$ICONS/hicolor/${size}x${size}/apps/regolith.png" ]] || die "missing ${size}x${size} icon; run: python3 scripts/gen_icons.py"
done
[[ -f "$ICONS/hicolor/scalable/apps/regolith.svg" ]] || die "missing scalable icon; run: python3 scripts/gen_icons.py"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/regolith-appimage.XXXXXX")"
cleanup() {
    if [[ "${APPIMAGE_KEEP:-0}" == "1" ]]; then
        printf 'kept AppDir at %s\n' "$STAGE/AppDir"
    else
        rm -rf -- "$STAGE"
    fi
}
trap cleanup EXIT
APPDIR="$STAGE/AppDir"

install -d -m 0755 \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/lib/regolith" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/doc/regolith"

install -Dm 0755 "$BIN_DIR/regolith" "$APPDIR/usr/bin/regolith"
install -Dm 0755 "$PDFIUM_LIB" "$APPDIR/usr/lib/regolith/libpdfium.so"
install -Dm 0644 "$PDFIUM_LICENSE" "$APPDIR/usr/lib/regolith/PDFIUM-LICENSE.txt"

install -Dm 0644 "$HERE/regolith.desktop" "$APPDIR/usr/share/applications/regolith.desktop"
# appimagetool looks for the entry at the AppDir root; without this copy it aborts with
# "Desktop file not found" even though the staged tree is complete (found 2026-12-03).
install -Dm 0644 "$HERE/regolith.desktop" "$APPDIR/regolith.desktop"
for size in "${SIZES[@]}"; do
    install -Dm 0644 \
        "$ICONS/hicolor/${size}x${size}/apps/regolith.png" \
        "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/regolith.png"
done
install -Dm 0644 \
    "$ICONS/hicolor/scalable/apps/regolith.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps/regolith.svg"

install -Dm 0644 "$ROOT/LICENSE.md" "$APPDIR/usr/share/doc/regolith/copyright"
install -Dm 0644 "$ROOT/crates/app-ui/assets/fonts/LICENSE-CommitMono.txt" "$APPDIR/usr/share/doc/regolith/LICENSE-CommitMono.txt"

# AppRun exports the library path because the binary is in usr/bin and the bundled library is in
# usr/lib/regolith; pdfium_backend.rs checks REGOLITH_PDFIUM before the directory of the executable.
cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export REGOLITH_PDFIUM="$HERE/usr/lib/regolith/libpdfium.so"
exec "$HERE/usr/bin/regolith" "$@"
APPRUN
chmod 0755 "$APPDIR/AppRun"
ln -s usr/share/icons/hicolor/256x256/apps/regolith.png "$APPDIR/.DirIcon"

if command -v appimagetool >/dev/null 2>&1; then
    appimagetool "$APPDIR" "$OUT"
    printf 'wrote %s\n' "$OUT"
else
    cat >&2 <<'NO_TOOL'
appimagetool was not found on PATH, so no AppImage was written.
The AppDir is complete and was removed with the staging directory. To finish:
  - download appimagetool from https://github.com/AppImage/AppImageKit/releases, or
  - install it with your package manager, then rerun this script.
Set APPIMAGE_KEEP=1 to keep the AppDir for inspection.
NO_TOOL
    exit 1
fi
