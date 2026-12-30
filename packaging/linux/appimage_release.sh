#!/usr/bin/env bash
# Assemble the portable Regolith AppImage release (owner, 2026-12-28): one relocatable directory
# `Regolith-<version>-<arch>-AppImage/` whose self-contained AppImage is named `Regolith.AppImage`
# (binary, PDFium, desktop entry, icons and licences) and whose top level also holds `README.md`,
# `LICENSE.md`, `DEPENDENCIES.md` and the writable `Data/` folder (`Logs/`, `Models/`, `Cache/`,
# `State/` and `settings.toml`). The AppImage's AppRun points `REGOLITH_DATA_DIR` at that `Data/`
# folder beside the AppImage. Deleting `Data/` leaves a valid release; the next launch recreates
# the skeleton. The short inner name leaves room for deep launch paths under KDE KIO's systemd
# transient-unit naming (systemd caps unit names at 255 characters).
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Usage (from the repository root):
#
#     python3 scripts/gen_icons.py
#     python3 scripts/gen_notices.py
#     REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
#         packaging/linux/appimage_release.sh target/release 0.6.1 [output.zip]
#
# The default output is `releases/AppImage/<version>/Regolith-<version>-<arch>-AppImage.zip` at
# the repository root (gitignored).
#
# `appimage.sh` verifies the PDFium pin (`packaging/linux/pdfium.sha256`) and the Cargo.lock sha256
# stamp in `LICENSE.md`; `REGOLITH_PDFIUM_UNTESTED=1` allows an untested library as in `tarball.sh`.
# The archive is a reproducible zip (sorted names, fixed timestamps, Unix modes); a `.sha256`
# file is written next to it. Set APPIMAGE_RELEASE_KEEP=1 to keep the staging directory.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"

die() { printf 'appimage_release.sh: %s\n' "$*" >&2; exit 1; }
usage() {
    cat >&2 <<'USAGE'
Usage: appimage_release.sh BIN_DIR VERSION [OUTPUT.zip]
  BIN_DIR   directory holding the built `regolith` binary (and optionally libpdfium.so)
  VERSION   version used in the package folder and archive names
  OUTPUT    output archive (default releases/AppImage/VERSION/Regolith-VERSION-ARCH-AppImage.zip)
Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, REGOLITH_PDFIUM_UNTESTED,
             APPIMAGE_RELEASE_KEEP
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
    *) die "unsupported machine architecture '$(uname -m)' for an AppImage release" ;;
esac

PKG="Regolith-${VERSION}-${ARCH}-AppImage"
# KDE KIO names a launched AppImage's transient systemd unit after its full escaped path, and
# systemd caps unit names at 255 bytes. Keeping the inner file's name short leaves room for a deep
# home or sync folder; the outer folder and zip stay versioned.
APPIMG="Regolith.AppImage"
OUT="${3:-$ROOT/releases/AppImage/$VERSION/${PKG}.zip}"
case "$OUT" in
    /*) ;;
    *) OUT="$PWD/$OUT" ;;
esac

for required in "$ROOT/LICENSE.md" "$ROOT/README.md" "$ROOT/DEPENDENCIES.md"; do
    [[ -f "$required" ]] || die "required file '$required' is missing; see packaging/linux/README.md"
done
LOCK="$(sha256sum -- "$ROOT/Cargo.lock" | cut -d ' ' -f 1)"
grep -qF -- "Cargo.lock sha256: $LOCK" "$ROOT/LICENSE.md" \
    || die "the notices in LICENSE.md were made for another Cargo.lock; run: python3 scripts/gen_notices.py"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/regolith-appimage-release.XXXXXX")"
cleanup() {
    if [[ "${APPIMAGE_RELEASE_KEEP:-0}" == "1" ]]; then
        printf 'kept staging directory at %s\n' "$STAGE/$PKG"
    else
        rm -rf -- "$STAGE"
    fi
}
trap cleanup EXIT

install -d -m 0755 "$STAGE/$PKG"
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}" \
    bash "$HERE/appimage.sh" "$BIN_DIR" "$VERSION" "$STAGE/$PKG/$APPIMG"
chmod 0755 "$STAGE/$PKG/$APPIMG"
(cd -- "$STAGE/$PKG" && sha256sum -- "$APPIMG") > "$STAGE/$PKG/$APPIMG.sha256"

install -Dm 0644 "$ROOT/README.md" "$STAGE/$PKG/README.md"
install -Dm 0644 "$ROOT/LICENSE.md" "$STAGE/$PKG/LICENSE.md"
install -Dm 0644 "$ROOT/DEPENDENCIES.md" "$STAGE/$PKG/DEPENDENCIES.md"

# Writable user state: the fresh-install skeleton only.
install -d -m 0755 "$STAGE/$PKG/Data/Logs" "$STAGE/$PKG/Data/Models" \
    "$STAGE/$PKG/Data/Cache" "$STAGE/$PKG/Data/State"
: > "$STAGE/$PKG/Data/settings.toml"
chmod 0644 "$STAGE/$PKG/Data/settings.toml"

mkdir -p -- "$(dirname -- "$OUT")"
python3 - "$STAGE" "$PKG" "$OUT" <<'PY'
import os, stat, sys, zipfile

stage, pkg, out = sys.argv[1:4]
base = os.path.join(stage, pkg)

def add(zf, path, arc):
    st = os.lstat(path)
    if stat.S_ISDIR(st.st_mode):
        arc = arc.rstrip("/") + "/"
    info = zipfile.ZipInfo(arc, date_time=(1980, 1, 1, 0, 0, 0))
    info.create_system = 3
    if stat.S_ISDIR(st.st_mode):
        info.external_attr = (stat.S_IFDIR | (st.st_mode & 0o7777)) << 16 | 0x10
        zf.writestr(info, b"")
    else:
        info.external_attr = (stat.S_IFREG | (st.st_mode & 0o7777)) << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        with open(path, "rb") as handle:
            zf.writestr(info, handle.read(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)

with zipfile.ZipFile(out, "w") as zf:
    add(zf, base, pkg)
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames.sort()
        filenames.sort()
        for name in dirnames:
            path = os.path.join(dirpath, name)
            add(zf, path, os.path.relpath(path, stage).replace(os.sep, "/"))
        for name in filenames:
            path = os.path.join(dirpath, name)
            add(zf, path, os.path.relpath(path, stage).replace(os.sep, "/"))
PY

members="$(python3 - "$OUT" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as zf:
    print("\n".join(zf.namelist()))
PY
)"
top="$(printf '%s\n' "$members" | sed -n "s|^$PKG/||p" | sed '/^$/d' | cut -d/ -f1 | sort -u | tr '\n' ' ')"
[[ "$top" == "DEPENDENCIES.md Data LICENSE.md README.md $APPIMG $APPIMG.sha256 " ]] \
    || die "the archive top level must be exactly DEPENDENCIES.md, Data, LICENSE.md, README.md, $APPIMG and $APPIMG.sha256 (found: $top)"
for member in "$PKG/LICENSE.md" "$PKG/README.md" "$PKG/DEPENDENCIES.md" "$PKG/$APPIMG" \
    "$PKG/$APPIMG.sha256" "$PKG/Data/" "$PKG/Data/settings.toml" "$PKG/Data/Logs/" \
    "$PKG/Data/Models/" "$PKG/Data/Cache/" "$PKG/Data/State/"; do
    grep -qxF -- "$member" <<<"$members" || die "the archive is missing $member"
done
if ! python3 - "$OUT" "$PKG/$APPIMG" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as zf:
    info = zf.getinfo(sys.argv[2])
    mode = info.external_attr >> 16
    raise SystemExit(0 if mode & 0o111 else 1)
PY
then
    die "the AppImage in the archive is not executable"
fi
for text in \
    "The GNU Affero General Public License" \
    "PDFium (BSD-3-Clause and Apache-2.0)" \
    "CommitMono (SIL Open Font License 1.1)" \
    "Third-party notices"
do
    grep -qF -- "$text" "$STAGE/$PKG/LICENSE.md" \
        || die "LICENSE.md does not contain '$text'"
done
(cd -- "$STAGE/$PKG" && sha256sum -c --quiet -- "$APPIMG.sha256") \
    || die "the AppImage checksum does not match"

(cd -- "$(dirname -- "$OUT")" && sha256sum -- "$(basename -- "$OUT")") > "$OUT.sha256"
printf 'wrote %s\n' "$OUT"
printf 'wrote %s\n' "$OUT.sha256"
