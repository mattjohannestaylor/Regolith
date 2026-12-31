#!/usr/bin/env bash
# Assemble the portable Regolith tarball (D201; layout owner, 2026-12-28): one relocatable directory
# whose top level is exactly `Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` and
# `Data/`. `Bin/` is the fixed installation payload (`libpdfium.so` and the icons under
# `share/icons/hicolor`); `Data/` is the only writable folder (`Logs/`, `Models/`, `Cache/`, `State/`
# and `settings.toml`). Nothing is stored outside the install directory, and deleting `Data/` leaves
# a valid install whose next launch recreates the fresh skeleton.
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Usage (from the repository root):
#
#     python3 scripts/gen_icons.py
#     python3 scripts/gen_notices.py
#     REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
#         packaging/linux/tarball.sh target/release 0.6.5 [output.tar.gz]
#
# The default output is `releases/Tarball/<version>/Regolith-<version>-<arch>-Tarball.tar.gz` at the
# repository root (gitignored).
#
# Nothing is downloaded. Put libpdfium.so in the binary directory or set REGOLITH_PDFIUM_LIB;
# REGOLITH_PDFIUM_LICENSE overrides the licence file copied from fixtures/pdf-corpus.
# The archive is reproducible: sorted names, no owner, a fixed timestamp. A `.sha256` file is
# written next to it. Set TARBALL_KEEP=1 to keep the staging directory for inspection.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
ICONS="$HERE/icons"

# Keep in sync with SIZES in scripts/gen_icons.py; packaging/linux/check_packages.py enforces that.
SIZES=(16 24 32 48 64 128 256 512)

die() { printf 'tarball.sh: %s\n' "$*" >&2; exit 1; }
usage() {
    cat >&2 <<'USAGE'
Usage: tarball.sh BIN_DIR VERSION [OUTPUT.tar.gz]
  BIN_DIR   directory holding the built `regolith` binary (and optionally libpdfium.so)
  VERSION   version used in the archive name
  OUTPUT    output archive (default releases/Tarball/VERSION/Regolith-VERSION-ARCH-Tarball.tar.gz)
Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, TARBALL_KEEP
USAGE
}

if (( $# < 2 || $# > 3 )); then
    usage
    exit 2
fi
BIN_DIR="$1"
VERSION="$2"

case "$(uname -m)" in
    x86_64|aarch64) ARCH="$(uname -m)" ;;
    *) die "unsupported machine architecture '$(uname -m)' for a tarball" ;;
esac

PKG="Regolith-${VERSION}-${ARCH}-Tarball"
OUT="${3:-$ROOT/releases/Tarball/$VERSION/${PKG}.tar.gz}"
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
PINNED="$(awk '$2 == "libpdfium.so" { print $1 }' "$HERE/pdfium.sha256")"
FOUND="$(sha256sum -- "$PDFIUM_LIB" | cut -d ' ' -f 1)"
if [[ "$FOUND" != "$PINNED" && "${REGOLITH_PDFIUM_UNTESTED:-0}" != "1" ]]; then
    die "'$PDFIUM_LIB' is not the PDFium this repository was tested with (sha256 $FOUND, expected $PINNED in packaging/linux/pdfium.sha256); set REGOLITH_PDFIUM_UNTESTED=1 to package it anyway"
fi

for required in \
    "$ROOT/LICENSE.md" \
    "$ROOT/README.md" \
    "$ROOT/DEPENDENCIES.md" \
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

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/regolith-tarball.XXXXXX")"
cleanup() {
    if [[ "${TARBALL_KEEP:-0}" == "1" ]]; then
        printf 'kept staging directory at %s\n' "$STAGE/$PKG"
    else
        rm -rf -- "$STAGE"
    fi
}
trap cleanup EXIT

# Exactly six top-level items (layout owner, 2026-12-28): Regolith, README.md, LICENSE.md,
# DEPENDENCIES.md, Bin/ and Data/.
install -Dm 0755 "$BIN_DIR/regolith" "$STAGE/$PKG/Regolith"
install -Dm 0644 "$ROOT/README.md" "$STAGE/$PKG/README.md"

# The single license document already carries the AGPL, PDFium, CommitMono and generated
# third-party notices.
install -Dm 0644 "$ROOT/LICENSE.md" "$STAGE/$PKG/LICENSE.md"
install -Dm 0644 "$ROOT/DEPENDENCIES.md" "$STAGE/$PKG/DEPENDENCIES.md"

# Fixed installation payload.
install -Dm 0755 "$PDFIUM_LIB" "$STAGE/$PKG/Bin/libpdfium.so"
for size in "${SIZES[@]}"; do
    install -Dm 0644 \
        "$ICONS/hicolor/${size}x${size}/apps/regolith.png" \
        "$STAGE/$PKG/Bin/share/icons/hicolor/${size}x${size}/apps/regolith.png"
done
install -Dm 0644 \
    "$ICONS/hicolor/scalable/apps/regolith.svg" \
    "$STAGE/$PKG/Bin/share/icons/hicolor/scalable/apps/regolith.svg"

# Writable user state: the fresh-install skeleton only.
install -d -m 0755 "$STAGE/$PKG/Data/Logs" "$STAGE/$PKG/Data/Models" \
    "$STAGE/$PKG/Data/Cache" "$STAGE/$PKG/Data/State"
: > "$STAGE/$PKG/Data/settings.toml"
chmod 0644 "$STAGE/$PKG/Data/settings.toml"

# Reproducible archive: sorted member names, zero owner, fixed timestamp. `gzip -n` keeps the
# gzip header free of the build time and file name (GNU tar passes -n through GZIP).
mkdir -p -- "$(dirname -- "$OUT")"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
    -C "$STAGE" -czf "$OUT" "$PKG"

# The archive is only useful if the layout is right, so prove it. The top level must be exactly
# Regolith, README.md, LICENSE.md, DEPENDENCIES.md, Bin/ and Data/, with the fixed payload under Bin/
# and only the writable skeleton under Data/.
members="$(tar -tzf "$OUT")"
top="$(printf '%s\n' "$members" | sed -n "s|^$PKG/||p" | sed '/^$/d' | cut -d/ -f1 | sort -u | tr '\n' ' ')"
[[ "$top" == "Bin DEPENDENCIES.md Data LICENSE.md README.md Regolith " ]] \
    || die "the archive top level must be exactly Bin, DEPENDENCIES.md, Data, LICENSE.md, README.md and Regolith (found: $top)"
for member in "$PKG/LICENSE.md" "$PKG/README.md" "$PKG/DEPENDENCIES.md" "$PKG/Regolith" \
    "$PKG/Bin/" "$PKG/Bin/libpdfium.so" \
    "$PKG/Data/" "$PKG/Data/settings.toml" "$PKG/Data/Logs/" "$PKG/Data/Models/" \
    "$PKG/Data/Cache/" "$PKG/Data/State/"; do
    grep -qxF -- "$member" <<<"$members" || die "the archive is missing $member"
done
for size in "${SIZES[@]}"; do
    member="$PKG/Bin/share/icons/hicolor/${size}x${size}/apps/regolith.png"
    grep -qxF -- "$member" <<<"$members" || die "the archive is missing $member"
done
member="$PKG/Bin/share/icons/hicolor/scalable/apps/regolith.svg"
grep -qxF -- "$member" <<<"$members" || die "the archive is missing $member"
for text in \
    "The GNU Affero General Public License" \
    "PDFium (BSD-3-Clause and Apache-2.0)" \
    "CommitMono (SIL Open Font License 1.1)" \
    "Third-party notices"
do
    grep -qF -- "$text" "$STAGE/$PKG/LICENSE.md" \
        || die "LICENSE.md does not contain '$text'"
done

# The name alone, so that `sha256sum -c` works wherever the two files are copied.
(cd -- "$(dirname -- "$OUT")" && sha256sum -- "$(basename -- "$OUT")") > "$OUT.sha256"
printf 'wrote %s\n' "$OUT"
printf 'wrote %s\n' "$OUT.sha256"
