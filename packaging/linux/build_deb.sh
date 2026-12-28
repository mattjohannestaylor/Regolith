#!/usr/bin/env bash
# Build a Regolith .deb from an already built binary directory (/workspace/UNFINISHED_WORK.md 3.7, DOD-9).
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Usage (from the repository root, after `cargo build --release --bin regolith --features window`):
#
#     python3 scripts/gen_icons.py
#     python3 scripts/gen_notices.py                     # generates THIRD_PARTY_NOTICES.md
#     REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
#         packaging/linux/build_deb.sh target/release 0.4.1 [output.deb]
#
# Nothing is downloaded. PDFium's shared library must be supplied: either put `libpdfium.so` in the binary
# directory or set REGOLITH_PDFIUM_LIB. Set REGOLITH_PDFIUM_LICENSE to override the licence file shipped
# with your PDFium build; the default is the copy in fixtures/pdf-corpus, which holds both BSD-3-Clause
# and Apache-2.0. Override the control file's maintainer with DEBFULLNAME and DEBEMAIL.
#
# The icons and notices are generated and are not committed, so this script requires them to exist first.
# Staging happens in a private mktemp directory that is always removed, so rerunning is safe.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
ICONS="$HERE/icons"

# Keep in sync with SIZES in scripts/gen_icons.py; packaging/linux/check_packages.py enforces that.
SIZES=(16 24 32 48 64 128 256 512)

die() { printf 'build_deb.sh: %s\n' "$*" >&2; exit 1; }
usage() {
    cat >&2 <<'USAGE'
Usage: build_deb.sh BIN_DIR VERSION [OUTPUT.deb]
  BIN_DIR   directory holding the built `regolith` binary (and optionally libpdfium.so)
  VERSION   package version, e.g. 0.4.1
  OUTPUT    output .deb (default ./regolith_VERSION_ARCH.deb)
Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, DEBFULLNAME, DEBEMAIL
USAGE
}

if (( $# < 2 || $# > 3 )); then
    usage
    exit 2
fi
BIN_DIR="$1"
VERSION="$2"

if ! command -v dpkg >/dev/null 2>&1 || ! command -v dpkg-deb >/dev/null 2>&1; then
    die "dpkg and dpkg-deb are required (install the dpkg package)"
fi

# Debian's own architecture names, not uname's: dpkg-deb records this in DEBIAN/control.
ARCH="$(dpkg --print-architecture)"
case "$ARCH" in
    amd64|i386|arm64|armhf|riscv64) ;;
    *) die "unsupported Debian architecture '$ARCH'; add it here and supply a matching libpdfium.so" ;;
esac

OUT="${3:-$PWD/regolith_${VERSION}_${ARCH}.deb}"
case "$OUT" in
    /*) ;;
    *) OUT="$PWD/$OUT" ;;
esac

PDFIUM_LIB="${REGOLITH_PDFIUM_LIB:-$BIN_DIR/libpdfium.so}"
PDFIUM_LICENSE="${REGOLITH_PDFIUM_LICENSE:-$ROOT/fixtures/pdf-corpus/PDFIUM-LICENSE.txt}"

[[ -d "$BIN_DIR" ]] || die "binary directory '$BIN_DIR' does not exist"
[[ -x "$BIN_DIR/regolith" ]] || die "expected an executable '$BIN_DIR/regolith'"
[[ -f "$PDFIUM_LIB" ]] || die "PDFium library '$PDFIUM_LIB' is missing; put libpdfium.so in BIN_DIR or set REGOLITH_PDFIUM_LIB (see README.md)"
[[ "$(basename -- "$PDFIUM_LIB")" == "libpdfium.so" ]] || die "the library must be named libpdfium.so (crates/pdf-core/src/pdfium_backend.rs looks for that name)"
PINNED="$(awk '$2 == "libpdfium.so" { print $1 }' "$HERE/pdfium.sha256")"
FOUND="$(sha256sum -- "$PDFIUM_LIB" | cut -d ' ' -f 1)"
if [[ "$FOUND" != "$PINNED" && "${REGOLITH_PDFIUM_UNTESTED:-0}" != "1" ]]; then
    die "'$PDFIUM_LIB' is not the PDFium this repository was tested with (sha256 $FOUND, expected $PINNED in packaging/linux/pdfium.sha256); set REGOLITH_PDFIUM_UNTESTED=1 to package it anyway"
fi

for required in \
    "$HERE/regolith.desktop" \
    "$ROOT/LICENSE-AGPL-3.0-or-later" \
    "$ROOT/crates/app-ui/assets/fonts/LICENSE-CommitMono.txt" \
    "$ROOT/THIRD_PARTY_NOTICES.md" \
    "$PDFIUM_LICENSE"
do
    [[ -f "$required" ]] || die "required file '$required' is missing; see packaging/linux/README.md for how to generate it"
done
# The notices name the exact crates, so they must come from this Cargo.lock (scripts/gen_notices.py writes the line).
LOCK="$(sha256sum -- "$ROOT/Cargo.lock" | cut -d ' ' -f 1)"
grep -qF -- "Cargo.lock sha256: $LOCK" "$ROOT/THIRD_PARTY_NOTICES.md" \
    || die "THIRD_PARTY_NOTICES.md was made for another Cargo.lock; run: python3 scripts/gen_notices.py"
for size in "${SIZES[@]}"; do
    [[ -f "$ICONS/hicolor/${size}x${size}/apps/regolith.png" ]] || die "missing ${size}x${size} icon; run: python3 scripts/gen_icons.py"
done
[[ -f "$ICONS/hicolor/scalable/apps/regolith.svg" ]] || die "missing scalable icon; run: python3 scripts/gen_icons.py"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/regolith-deb.XXXXXX")"
cleanup() { rm -rf -- "$STAGE"; }
trap cleanup EXIT
PKG="$STAGE/regolith_${VERSION}_${ARCH}"

install -d -m 0755 \
    "$PKG/DEBIAN" \
    "$PKG/usr/bin" \
    "$PKG/usr/lib/regolith" \
    "$PKG/usr/share/applications" \
    "$PKG/usr/share/doc/regolith"

# The binary stays at /usr/bin/regolith. The loader in pdfium_backend.rs looks for libpdfium.so next to
# the executable, so a symlink there makes the bundled library work without a wrapper or a global env var.
install -Dm 0755 "$BIN_DIR/regolith" "$PKG/usr/bin/regolith"
ln -s /usr/lib/regolith/libpdfium.so "$PKG/usr/bin/libpdfium.so"
install -Dm 0755 "$PDFIUM_LIB" "$PKG/usr/lib/regolith/libpdfium.so"
install -Dm 0644 "$PDFIUM_LICENSE" "$PKG/usr/lib/regolith/PDFIUM-LICENSE.txt"

install -Dm 0644 "$HERE/regolith.desktop" "$PKG/usr/share/applications/regolith.desktop"
for size in "${SIZES[@]}"; do
    install -Dm 0644 \
        "$ICONS/hicolor/${size}x${size}/apps/regolith.png" \
        "$PKG/usr/share/icons/hicolor/${size}x${size}/apps/regolith.png"
done
install -Dm 0644 \
    "$ICONS/hicolor/scalable/apps/regolith.svg" \
    "$PKG/usr/share/icons/hicolor/scalable/apps/regolith.svg"

# Debian puts the package licence in `copyright`; the other notices keep their own names.
install -Dm 0644 "$ROOT/LICENSE-AGPL-3.0-or-later" "$PKG/usr/share/doc/regolith/copyright"
install -Dm 0644 "$ROOT/crates/app-ui/assets/fonts/LICENSE-CommitMono.txt" "$PKG/usr/share/doc/regolith/LICENSE-CommitMono.txt"
install -Dm 0644 "$ROOT/THIRD_PARTY_NOTICES.md" "$PKG/usr/share/doc/regolith/THIRD_PARTY_NOTICES.md"

INSTALLED_SIZE="$(du -sk "$PKG" | cut -f1)"
# Keep the Depends line in step with the GPUI window backends actually linked; check with `ldd` on the
# target distribution before shipping. The control file is written last so Installed-Size is complete.
cat > "$PKG/DEBIAN/control" <<EOF
Package: regolith
Version: $VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Depends: libc6 (>= 2.31), libfontconfig1, libfreetype6, libxkbcommon0, libwayland-client0, libx11-6
Installed-Size: $INSTALLED_SIZE
Maintainer: ${DEBFULLNAME:-Blended Sigmoid} <${DEBEMAIL:-regolith@localhost}>
Description: a local-first Markdown notebook with live blocks
 Regolith keeps plain .md files in a folder and adds live-preview editing,
 links, tasks, search, git-backed history, PDFs and images, with a
 terminal-inspired, vector-only interface.
X-License: AGPL-3.0-or-later (app), OFL-1.1 (CommitMono), BSD-3-Clause/Apache-2.0 (PDFium)
EOF

dpkg-deb --root-owner-group --build "$PKG" "$OUT"
printf 'wrote %s\n' "$OUT"
