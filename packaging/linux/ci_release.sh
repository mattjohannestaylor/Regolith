#!/usr/bin/env bash
# Build and package one Linux release channel inside the pinned Ubuntu 22.04 CI container.
# This script is run by .github/workflows/release.yml with docker; each channel has its own build
# job and runner. It is not a substitute for the local release route documented in
# packaging/linux/README.md.
#
# Required environment:
#   FORMAT                        release channel to build: tarball or appimage
#   VERSION                       workspace version from Cargo.toml/Cargo.lock
#   REGOLITH_RUSTUP_URL           pinned rustup-init URL for x86_64-unknown-linux-gnu
#   REGOLITH_RUSTUP_SHA256        checksum of that installer
#   REGOLITH_PDFIUM_URL           pinned PDFium release archive URL
#   REGOLITH_PDFIUM_TGZ_SHA256    checksum of that archive
#   REGOLITH_APPIMAGETOOL_URL     pinned appimagetool AppImage URL (appimage channel only)
#   REGOLITH_APPIMAGETOOL_SHA256  checksum of that AppImage (appimage channel only)
#   REGOLITH_APPIMAGE_RUNTIME_URL    pinned type2-runtime URL (appimage channel only)
#   REGOLITH_APPIMAGE_RUNTIME_SHA256 checksum of that runtime (appimage channel only)
# Optional: HOST_UID, HOST_GID (chown the generated ignored outputs before the container exits).
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
cd "$ROOT"

export DEBIAN_FRONTEND=noninteractive
export PYTHONDONTWRITEBYTECODE=1

die() { printf 'ci_release.sh: %s\n' "$*" >&2; exit 1; }

cleanup() {
    local status=$?
    trap - EXIT
    # Make the ignored outputs owned by the host runner again on success or failure.
    if [[ "${HOST_UID:-}" =~ ^[0-9]+$ && "${HOST_GID:-}" =~ ^[0-9]+$ ]]; then
        local path
        for path in target releases packaging/linux/icons; do
            if [[ -e "$path" ]]; then
                chown -R "$HOST_UID:$HOST_GID" "$path" || true
            fi
        done
    fi
    exit "$status"
}
trap cleanup EXIT

FORMAT="${FORMAT:-}"
case "$FORMAT" in
    tarball|appimage) ;;
    *) die "FORMAT must be tarball or appimage (found '${FORMAT:-}')" ;;
esac

# /etc/os-release below sets VERSION to the distro release, so keep the requested release version
# in its own variable and never use `$VERSION` after sourcing it.
RELEASE_VERSION="${VERSION:-}"

required_env=(RELEASE_VERSION REGOLITH_RUSTUP_URL REGOLITH_RUSTUP_SHA256 \
    REGOLITH_PDFIUM_URL REGOLITH_PDFIUM_TGZ_SHA256)
if [[ "$FORMAT" == "appimage" ]]; then
    required_env+=(REGOLITH_APPIMAGETOOL_URL REGOLITH_APPIMAGETOOL_SHA256 \
        REGOLITH_APPIMAGE_RUNTIME_URL REGOLITH_APPIMAGE_RUNTIME_SHA256)
fi
for name in "${required_env[@]}"; do
    [[ -n "${!name:-}" ]] || die "$name must be set"
done

# shellcheck disable=SC1091
. /etc/os-release
[[ "${ID:-}" == "ubuntu" && "${VERSION_ID:-}" == "22.04" ]] \
    || die "this release build must run on Ubuntu 22.04 (found ${PRETTY_NAME:-unknown})"

ARCH="$(uname -m)"
[[ "$ARCH" == "x86_64" ]] || die "the pinned release inputs are x86_64 only (found $ARCH)"

if [[ "$(id -u)" != "0" ]]; then
    die "run this script as root inside the Ubuntu 22.04 container"
fi

printf 'ci_release.sh: building Regolith %s %s on %s with glibc %s\n' \
    "$RELEASE_VERSION" "$FORMAT" "$PRETTY_NAME" "$(ldd --version | head -n 1)"

apt-get update
apt-get install -y --no-install-recommends \
    build-essential ca-certificates cmake curl file fontconfig fonts-dejavu-core git \
    imagemagick libegl1 libegl-mesa0 libfontconfig-dev libfreetype-dev \
    libgl1 libgl1-mesa-dri libgles2 libglx-mesa0 libvulkan-dev libvulkan1 \
    libwayland-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    librsvg2-bin mesa-vulkan-drivers ninja-build pkg-config python3 python3-tomli \
    unzip xz-utils

# Rust 1.100.1, matching rust-toolchain.toml. The rustup installer is pinned and checksummed too.
export RUSTUP_HOME=/opt/rustup
export CARGO_HOME=/opt/cargo
export PATH="$CARGO_HOME/bin:$PATH"
RUSTUP_INIT=/tmp/rustup-init
curl --fail --location --retry 3 --retry-delay 2 --output "$RUSTUP_INIT" "$REGOLITH_RUSTUP_URL"
printf '%s  %s\n' "$REGOLITH_RUSTUP_SHA256" "$RUSTUP_INIT" | sha256sum -c -
chmod 0755 "$RUSTUP_INIT"
"$RUSTUP_INIT" -y --no-modify-path --profile default --default-toolchain 1.100.1
rm -f "$RUSTUP_INIT"
rustc --version
cargo --version

# Pinned release inputs. The scripts intentionally do not download these themselves.
ASSETS=/opt/regolith-ci
install -d -m 0755 "$ASSETS/pdfium"
PDFIUM_TGZ="$ASSETS/pdfium/pdfium-linux-x64.tgz"
curl --fail --location --retry 3 --retry-delay 2 --output "$PDFIUM_TGZ" "$REGOLITH_PDFIUM_URL"
printf '%s  %s\n' "$REGOLITH_PDFIUM_TGZ_SHA256" "$PDFIUM_TGZ" | sha256sum -c -
tar -xzf "$PDFIUM_TGZ" -C "$ASSETS/pdfium" lib/libpdfium.so
PINNED_PDFIUM="$(awk '$2 == "libpdfium.so" { print $1 }' packaging/linux/pdfium.sha256)"
ACTUAL_PDFIUM="$(sha256sum "$ASSETS/pdfium/lib/libpdfium.so" | cut -d ' ' -f 1)"
[[ "$ACTUAL_PDFIUM" == "$PINNED_PDFIUM" ]] \
    || die "extracted libpdfium.so sha256 $ACTUAL_PDFIUM does not match packaging/linux/pdfium.sha256 ($PINNED_PDFIUM)"
REGOLITH_PDFIUM_LIB="$ASSETS/pdfium/lib/libpdfium.so"
export REGOLITH_PDFIUM_LIB

if [[ "$FORMAT" == "appimage" ]]; then
    install -d -m 0755 "$ASSETS/appimagetool"
    APPIMAGETOOL_APPIMAGE="$ASSETS/appimagetool/appimagetool-x86_64.AppImage"
    curl --fail --location --retry 3 --retry-delay 2 --output "$APPIMAGETOOL_APPIMAGE" "$REGOLITH_APPIMAGETOOL_URL"
    printf '%s  %s\n' "$REGOLITH_APPIMAGETOOL_SHA256" "$APPIMAGETOOL_APPIMAGE" | sha256sum -c -
    chmod 0755 "$APPIMAGETOOL_APPIMAGE"
    (cd "$ASSETS/appimagetool" && ./appimagetool-x86_64.AppImage --appimage-extract >/dev/null)
    APPIMAGE_RUNTIME_FILE="$ASSETS/appimagetool/runtime-x86_64"
    curl --fail --location --retry 3 --retry-delay 2 --output "$APPIMAGE_RUNTIME_FILE" "$REGOLITH_APPIMAGE_RUNTIME_URL"
    printf '%s  %s\n' "$REGOLITH_APPIMAGE_RUNTIME_SHA256" "$APPIMAGE_RUNTIME_FILE" | sha256sum -c -
    chmod 0755 "$APPIMAGE_RUNTIME_FILE"
    export APPIMAGETOOL_RUNTIME_FILE="$APPIMAGE_RUNTIME_FILE"
    cat > /usr/local/bin/appimagetool <<'SH'
#!/bin/sh
exec /opt/regolith-ci/appimagetool/squashfs-root/AppRun "$@"
SH
    chmod 0755 /usr/local/bin/appimagetool
    appimagetool --version
fi

cargo build --release --bin regolith --features window --locked

# The binary must not demand a newer glibc than the pinned container's GLIBC 2.35.
python3 - <<'PY'
import re
import subprocess
import sys

output = subprocess.check_output(
    ["readelf", "--version-info", "target/release/regolith"], text=True
)
versions = sorted(
    {tuple(int(part) for part in match.split("."))
     for match in re.findall(r"GLIBC_(\d+(?:\.\d+)+)", output)}
)
if not versions:
    sys.exit("readelf found no GLIBC symbol versions in target/release/regolith")
highest = ".".join(str(part) for part in versions[-1])
print(f"highest required GLIBC symbol version: {highest}")
if versions[-1] > (2, 35):
    sys.exit(f"release binary requires GLIBC_{highest}, newer than the Ubuntu 22.04 target GLIBC_2.35")
PY

python3 scripts/gen_icons.py

made=""
if [[ "$FORMAT" == "tarball" ]]; then
    bash packaging/linux/tarball.sh target/release "$RELEASE_VERSION"
    tarball="releases/Tarball/$RELEASE_VERSION/Regolith-${RELEASE_VERSION}-${ARCH}-Tarball.tar.gz"
    (cd "releases/Tarball/$RELEASE_VERSION" && sha256sum -c -- "Regolith-${RELEASE_VERSION}-${ARCH}-Tarball.tar.gz.sha256")
    made="$tarball"
else
    bash packaging/linux/appimage_release.sh target/release "$RELEASE_VERSION"
    appimage_zip="releases/AppImage/$RELEASE_VERSION/Regolith-${RELEASE_VERSION}-${ARCH}-AppImage.zip"
    (cd "releases/AppImage/$RELEASE_VERSION" && sha256sum -c -- "Regolith-${RELEASE_VERSION}-${ARCH}-AppImage.zip.sha256")
    made="$appimage_zip"
fi

printf 'ci_release.sh: built %s\n' "$made"
