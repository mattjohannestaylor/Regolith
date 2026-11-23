#!/usr/bin/env bash
# Install sway for the headless Wayland capture harness without root (D54 revoked, 2026-11-22).
#
#   bash scripts/install_headless_sway.sh
#
# Downloads the distribution's sway RPM into a cache, unpacks it with rpm2cpio/cpio into
# $XDG_DATA_HOME/regolith-sway (or ~/.local/share/regolith-sway) and does not touch the system.
# `scripts/wayland_capture.py` finds the binary there when sway is not on PATH. grim, wtype and
# ImageMagick's identify come from the distribution and are checked but not installed here.
set -euo pipefail

DEST="${XDG_DATA_HOME:-$HOME/.local/share}/regolith-sway"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/regolith-sway-rpms"
SWAY_BIN="$DEST/usr/bin/sway"

if [[ -x "$SWAY_BIN" ]]; then
    echo "sway is already installed at $SWAY_BIN ($("$SWAY_BIN" --version 2>&1 | head -1))"
else
    for tool in dnf rpm2cpio cpio; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "missing $tool: install the distribution's dnf, rpm2cpio and cpio" >&2
            exit 1
        fi
    done
    mkdir -p "$CACHE" "$DEST"
    echo "downloading sway into $CACHE"
    (cd "$CACHE" && dnf download sway)
    rpm=$(find "$CACHE" -maxdepth 1 -name 'sway-*.rpm' -print -quit)
    if [[ -z "$rpm" ]]; then
        echo "dnf download did not produce a sway RPM" >&2
        exit 1
    fi
    echo "unpacking $(basename "$rpm") into $DEST"
    rpm2cpio "$rpm" | cpio -idm --quiet --directory "$DEST"
fi

for tool in grim wtype identify; do
    if command -v "$tool" >/dev/null 2>&1; then
        echo "found $tool: $(command -v "$tool")"
    else
        echo "WARNING: $tool is not on PATH; install it from the distribution" >&2
    fi
done

echo "ready: SWAY_BIN=$SWAY_BIN"
