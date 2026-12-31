#!/usr/bin/env bash
# Assemble a Regolith AppImage from an already built binary directory (owner order 2026-11-23, DOD-9;
# brought back by the owner on 2026-12-28).
#
# The AppImage carries the binary, PDFium, the desktop entry, the icons and the licences. Its writable
# `Data/` folder lives beside the AppImage file (the AppRun sets `REGOLITH_DATA_DIR` to it), because the
# mounted AppImage is read-only. `packaging/linux/appimage_release.sh` stages that portable release.
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Usage (from the repository root):
#
#     python3 scripts/gen_icons.py
#     python3 scripts/gen_notices.py
#     REGOLITH_PDFIUM_LIB=/path/to/libpdfium.so \
#         packaging/linux/appimage.sh target/release 0.6.5 [output.AppImage]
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
  VERSION   release version argument; the default output Regolith.AppImage is not versioned
  OUTPUT    output .AppImage (default ./Regolith.AppImage)
Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, REGOLITH_PDFIUM_UNTESTED, APPIMAGE_KEEP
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

OUT="${3:-$PWD/Regolith.AppImage}"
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
    "$HERE/regolith.desktop" \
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
# appimagetool requires an icon named after the desktop entry's Icon= at the AppDir root, not only
# in usr/share/icons/hicolor; it aborts when the root icon is missing.
install -Dm 0644 \
    "$ICONS/hicolor/256x256/apps/regolith.png" \
    "$APPDIR/regolith.png"
for size in "${SIZES[@]}"; do
    install -Dm 0644 \
        "$ICONS/hicolor/${size}x${size}/apps/regolith.png" \
        "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/regolith.png"
done
install -Dm 0644 \
    "$ICONS/hicolor/scalable/apps/regolith.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps/regolith.svg"

install -Dm 0644 "$ROOT/LICENSE.md" "$APPDIR/usr/share/doc/regolith/copyright"
install -Dm 0644 "$ROOT/README.md" "$APPDIR/usr/share/doc/regolith/README.md"
install -Dm 0644 "$ROOT/DEPENDENCIES.md" "$APPDIR/usr/share/doc/regolith/DEPENDENCIES.md"
install -Dm 0644 "$ROOT/crates/app-ui/assets/fonts/LICENSE-CommitMono.txt" "$APPDIR/usr/share/doc/regolith/LICENSE-CommitMono.txt"

# AppRun exports the library path because the binary is in usr/bin and the bundled library is in
# usr/lib/regolith; pdfium_backend.rs checks REGOLITH_PDFIUM before the directory of the executable.
# The mounted AppImage is read-only, so the writable Data folder sits beside the AppImage file;
# REGOLITH_DATA_DIR points the app's one data root at it (and is overridable).
#
# AppRun also registers the desktop entry and icons in the user's XDG data directory before starting
# the app, because KWin on Wayland matches the window's app_id (`regolith`) to `regolith.desktop`
# under XDG_DATA_HOME/applications and resolves `Icon=regolith` from XDG_DATA_HOME/icons/hicolor;
# an AppImage's bundled copies live only in the read-only mount where the desktop never looks.
# The user desktop entry is built from the shipped usr/share/applications copy (the AppDir root copy
# carries appimagetool's X-AppImage-Version stamp), rewrites Exec= to the quoted absolute AppImage path
# and Icon= to regolith; writes are atomic, idempotent and best-effort so a read-only home still
# launches the app.
cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export REGOLITH_PDFIUM="${REGOLITH_PDFIUM:-$HERE/usr/lib/regolith/libpdfium.so}"
if [ -z "${REGOLITH_DATA_DIR:-}" ]; then
    if [ -n "${APPIMAGE:-}" ]; then
        REGOLITH_DATA_DIR="$(dirname "$APPIMAGE")/Data"
    else
        REGOLITH_DATA_DIR="$HERE/usr/bin/Data"
    fi
    export REGOLITH_DATA_DIR
fi

# Quote one argument for a Desktop Entry Exec= value (Desktop Entry Specification, "The Exec key"):
# wrap it in double quotes and escape backslash, double quote, backtick and dollar for both the Exec
# quoting rule and the string-value rule, and double % so it is not a field code.
appimage_desktop_exec_quote() {
    _quote_rest="$1"
    _quote_out='"'
    while [ -n "$_quote_rest" ]; do
        _quote_char=${_quote_rest%"${_quote_rest#?}"}
        _quote_rest=${_quote_rest#?}
        case "$_quote_char" in
            '\') _quote_out="${_quote_out}"'\\\\' ;;
            '"') _quote_out="${_quote_out}"'\\"' ;;
            '`') _quote_out="${_quote_out}"'\\`' ;;
            '$') _quote_out="${_quote_out}"'\\$' ;;
            '%') _quote_out="${_quote_out}"'%%' ;;
            *) _quote_out="${_quote_out}${_quote_char}" ;;
        esac
    done
    _quote_out="${_quote_out}\""
    printf '%s' "$_quote_out"
}

# Install a file atomically, skipping the write (and leaving the mtime alone) when it is unchanged.
appimage_install_file() {
    _install_src="$1"
    _install_dest="$2"
    if [ -f "$_install_dest" ] && cmp -s "$_install_src" "$_install_dest" 2>/dev/null; then
        return 0
    fi
    _install_dir="$(dirname "$_install_dest")"
    mkdir -p "$_install_dir" 2>/dev/null || return 1
    _install_tmp="$_install_dest.tmp.$$"
    if cp "$_install_src" "$_install_tmp" 2>/dev/null \
        && chmod 0644 "$_install_tmp" 2>/dev/null \
        && mv -f "$_install_tmp" "$_install_dest" 2>/dev/null; then
        return 0
    fi
    rm -f "$_install_tmp" 2>/dev/null
    return 1
}

appimage_register_desktop() {
    _reg_data_home="${XDG_DATA_HOME:-}"
    case "$_reg_data_home" in
        /*) ;;
        *)
            _reg_home="${HOME:-}"
            case "$_reg_home" in
                /*) _reg_data_home="$_reg_home/.local/share" ;;
                *)
                    printf 'AppRun: HOME is not set; skipping desktop registration\n' >&2
                    return 0
                    ;;
            esac
            ;;
    esac
    _reg_source_desktop="$HERE/usr/share/applications/regolith.desktop"
    if [ ! -f "$_reg_source_desktop" ]; then
        printf 'AppRun: %s is missing; skipping desktop registration\n' "$_reg_source_desktop" >&2
        return 0
    fi
    _reg_appimage="${APPIMAGE:-}"
    if [ -z "$_reg_appimage" ]; then
        _reg_appimage="$(readlink -f "$0")"
    fi
    case "$_reg_appimage" in
        /*) ;;
        *) _reg_appimage="$(pwd)/$_reg_appimage" ;;
    esac
    _reg_exec="$(appimage_desktop_exec_quote "$_reg_appimage")"
    _reg_apps_dir="$_reg_data_home/applications"
    _reg_desktop="$_reg_apps_dir/regolith.desktop"
    if mkdir -p "$_reg_apps_dir" 2>/dev/null; then
        _reg_tmp="$_reg_apps_dir/.regolith.desktop.tmp.$$"
        if {
            while IFS= read -r _reg_line || [ -n "$_reg_line" ]; do
                case "$_reg_line" in
                    Exec=*) printf 'Exec=%s %%F\n' "$_reg_exec" ;;
                    Icon=*) printf 'Icon=regolith\n' ;;
                    *) printf '%s\n' "$_reg_line" ;;
                esac
            done < "$_reg_source_desktop"
        } 2>/dev/null > "$_reg_tmp"; then
            if [ -f "$_reg_desktop" ] && cmp -s "$_reg_tmp" "$_reg_desktop" 2>/dev/null; then
                rm -f "$_reg_tmp" 2>/dev/null
            elif chmod 0644 "$_reg_tmp" 2>/dev/null \
                && mv -f "$_reg_tmp" "$_reg_desktop" 2>/dev/null; then
                :
            else
                rm -f "$_reg_tmp" 2>/dev/null
                printf 'AppRun: could not write %s\n' "$_reg_desktop" >&2
            fi
        else
            rm -f "$_reg_tmp" 2>/dev/null
            printf 'AppRun: could not write %s\n' "$_reg_desktop" >&2
        fi
    else
        printf 'AppRun: could not create %s; desktop icon may be unavailable\n' "$_reg_apps_dir" >&2
    fi
    _reg_icons_src="$HERE/usr/share/icons/hicolor"
    _reg_icons_dest="$_reg_data_home/icons/hicolor"
    if [ -d "$_reg_icons_src" ]; then
        _reg_icons_failed=0
        for size in 16 24 32 48 64 128 256 512; do
            _reg_icon="$_reg_icons_src/${size}x${size}/apps/regolith.png"
            if [ -f "$_reg_icon" ]; then
                appimage_install_file "$_reg_icon" \
                    "$_reg_icons_dest/${size}x${size}/apps/regolith.png" || _reg_icons_failed=1
            fi
        done
        _reg_icon="$_reg_icons_src/scalable/apps/regolith.svg"
        if [ -f "$_reg_icon" ]; then
            appimage_install_file "$_reg_icon" \
                "$_reg_icons_dest/scalable/apps/regolith.svg" || _reg_icons_failed=1
        fi
        if [ "$_reg_icons_failed" != "0" ]; then
            printf 'AppRun: could not install the Regolith icons under %s\n' "$_reg_icons_dest" >&2
        fi
    fi
}
appimage_register_desktop

exec "$HERE/usr/bin/regolith" "$@"
APPRUN
chmod 0755 "$APPDIR/AppRun"
ln -s usr/share/icons/hicolor/256x256/apps/regolith.png "$APPDIR/.DirIcon"

if command -v appimagetool >/dev/null 2>&1; then
    # appimagetool 1.9.1 does not read APPIMAGETOOL_RUNTIME_FILE (newer builds do), so pass the
    # pinned runtime explicitly; otherwise it downloads whatever `continuous` serves right now.
    if [[ -n "${APPIMAGETOOL_RUNTIME_FILE:-}" ]]; then
        [[ -f "$APPIMAGETOOL_RUNTIME_FILE" ]] \
            || die "APPIMAGETOOL_RUNTIME_FILE '$APPIMAGETOOL_RUNTIME_FILE' does not exist"
        appimagetool --runtime-file "$APPIMAGETOOL_RUNTIME_FILE" "$APPDIR" "$OUT"
    else
        appimagetool "$APPDIR" "$OUT"
    fi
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
