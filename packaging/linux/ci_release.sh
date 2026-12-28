#!/usr/bin/env bash
# Build, verify and smoke-test the Linux release archives inside the pinned Ubuntu 22.04 CI container.
# This script is run by .github/workflows/release.yml with docker; it is not a substitute for the
# local release route documented in packaging/linux/README.md.
#
# Required environment:
#   VERSION                       workspace version from Cargo.toml/Cargo.lock
#   REGOLITH_RUSTUP_URL           pinned rustup-init URL for x86_64-unknown-linux-gnu
#   REGOLITH_RUSTUP_SHA256        checksum of that installer
#   REGOLITH_PDFIUM_URL           pinned PDFium release archive URL
#   REGOLITH_PDFIUM_TGZ_SHA256    checksum of that archive
#   REGOLITH_APPIMAGETOOL_URL     pinned appimagetool AppImage URL
#   REGOLITH_APPIMAGETOOL_SHA256  checksum of that AppImage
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

SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-900}"
[[ "$SMOKE_TIMEOUT" =~ ^[0-9]+$ ]] || die "SMOKE_TIMEOUT must be an integer number of seconds"
TARBALL_STAGE=""
cleanup() {
    local status=$?
    trap - EXIT
    if [[ -n "$TARBALL_STAGE" ]]; then
        rm -rf -- "$TARBALL_STAGE"
    fi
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

for name in VERSION REGOLITH_RUSTUP_URL REGOLITH_RUSTUP_SHA256 \
    REGOLITH_PDFIUM_URL REGOLITH_PDFIUM_TGZ_SHA256 \
    REGOLITH_APPIMAGETOOL_URL REGOLITH_APPIMAGETOOL_SHA256; do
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

printf 'ci_release.sh: building Regolith %s on %s with glibc %s\n' \
    "$VERSION" "$PRETTY_NAME" "$(ldd --version | head -n 1)"

apt-get update
apt-get install -y --no-install-recommends \
    build-essential ca-certificates cmake curl fontconfig fonts-dejavu-core git \
    grim imagemagick libegl1 libegl-mesa0 libfontconfig-dev libfreetype-dev \
    libgl1 libgl1-mesa-dri libgles2 libglx-mesa0 libvulkan-dev libvulkan1 \
    libwayland-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    librsvg2-bin mesa-vulkan-drivers ninja-build passwd pkg-config python3 python3-tomli sway \
    unzip util-linux xauth xclip xdotool xvfb xwayland xz-utils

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
install -d -m 0755 "$ASSETS/pdfium" "$ASSETS/appimagetool"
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

APPIMAGETOOL_APPIMAGE="$ASSETS/appimagetool/appimagetool-x86_64.AppImage"
curl --fail --location --retry 3 --retry-delay 2 --output "$APPIMAGETOOL_APPIMAGE" "$REGOLITH_APPIMAGETOOL_URL"
printf '%s  %s\n' "$REGOLITH_APPIMAGETOOL_SHA256" "$APPIMAGETOOL_APPIMAGE" | sha256sum -c -
chmod 0755 "$APPIMAGETOOL_APPIMAGE"
(cd "$ASSETS/appimagetool" && ./appimagetool-x86_64.AppImage --appimage-extract >/dev/null)
cat > /usr/local/bin/appimagetool <<'SH'
#!/bin/sh
exec /opt/regolith-ci/appimagetool/squashfs-root/AppRun "$@"
SH
chmod 0755 /usr/local/bin/appimagetool
appimagetool --version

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
bash packaging/linux/tarball.sh target/release "$VERSION"
bash packaging/linux/appimage_release.sh target/release "$VERSION"

TARBALL="releases/Tarball/$VERSION/Regolith-${VERSION}-${ARCH}.tar.gz"
APPIMAGE_ZIP="releases/AppImage/$VERSION/Regolith-${VERSION}-${ARCH}-AppImage.zip"
(cd "releases/Tarball/$VERSION" && sha256sum -c -- "Regolith-${VERSION}-${ARCH}.tar.gz.sha256")
(cd "releases/AppImage/$VERSION" && sha256sum -c -- "Regolith-${VERSION}-${ARCH}-AppImage.zip.sha256")

# The real-window smoke runs unprivileged so sway/Xwayland get a normal user session.
if ! id regolith-smoke >/dev/null 2>&1; then
    useradd --create-home --shell /bin/bash regolith-smoke
fi
SMOKE_HOME="$(getent passwd regolith-smoke | cut -d: -f6)"
SMOKE_UID="$(id -u regolith-smoke)"
SMOKE_GID="$(id -g regolith-smoke)"
[[ -d "$SMOKE_HOME" ]] || install -d -m 0700 -o "$SMOKE_UID" -g "$SMOKE_GID" "$SMOKE_HOME"

# The unprivileged headless sway/Xwayland smoke needs a writable X11 socket directory and
# software rendering with no input devices in the container.
mkdir -p /tmp/.X11-unix
chmod 1777 /tmp/.X11-unix
WLR_RENDERER="${WLR_RENDERER:-pixman}"
WLR_LIBINPUT_NO_DEVICES="${WLR_LIBINPUT_NO_DEVICES:-1}"

echo "ci_release.sh: release-smoke the portable tarball"
TARBALL_STAGE="$(mktemp -d /tmp/regolith-tarball-smoke.XXXXXX)"
tar -xzf "$TARBALL" -C "$TARBALL_STAGE"
chown -R "$SMOKE_UID:$SMOKE_GID" "$TARBALL_STAGE"
PKG="Regolith-${VERSION}-${ARCH}"
runuser -u regolith-smoke -- env \
    HOME="$SMOKE_HOME" PATH="$PATH" TMPDIR=/tmp PYTHONDONTWRITEBYTECODE=1 \
    WLR_RENDERER="$WLR_RENDERER" WLR_LIBINPUT_NO_DEVICES="$WLR_LIBINPUT_NO_DEVICES" \
    timeout --kill-after=10s "${SMOKE_TIMEOUT}s" python3 scripts/release_smoke.py \
        --install "$TARBALL_STAGE/$PKG"
rm -rf -- "$TARBALL_STAGE"
TARBALL_STAGE=""

echo "ci_release.sh: release-smoke the portable AppImage"
runuser -u regolith-smoke -- env \
    HOME="$SMOKE_HOME" PATH="$PATH" TMPDIR=/tmp PYTHONDONTWRITEBYTECODE=1 \
    WLR_RENDERER="$WLR_RENDERER" WLR_LIBINPUT_NO_DEVICES="$WLR_LIBINPUT_NO_DEVICES" \
    timeout --kill-after=10s "${SMOKE_TIMEOUT}s" python3 - "$ROOT" "$APPIMAGE_ZIP" "$VERSION" "$ARCH" <<'PY'
import hashlib
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

repo = pathlib.Path(sys.argv[1]).resolve()
zip_path = pathlib.Path(sys.argv[2]).resolve()
version = sys.argv[3]
arch = sys.argv[4]
sys.path.insert(0, str(repo / "scripts"))
import release_smoke as rs

scratch = pathlib.Path(tempfile.mkdtemp(prefix="regolith-appimage-smoke-", dir="/tmp"))
try:
    with zipfile.ZipFile(zip_path) as archive:
        for info in archive.infolist():
            target = (scratch / info.filename).resolve()
            if target != scratch.resolve() and scratch.resolve() not in target.parents:
                raise RuntimeError(f"archive member escapes the extraction folder: {info.filename}")
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with archive.open(info) as source, target.open("wb") as dest:
                    shutil.copyfileobj(source, dest)
            mode = (info.external_attr >> 16) & 0o7777
            if mode:
                target.chmod(mode)

    package = scratch / f"Regolith-{version}-{arch}-AppImage"
    app = package / f"Regolith-{version}-{arch}.AppImage"
    top = sorted(entry.name for entry in scratch.iterdir())
    if top != [package.name]:
        raise RuntimeError(f"AppImage archive must contain only {package.name}, found {top}")
    expected_top = sorted(
        [app.name, f"{app.name}.sha256", "README.md", "LICENSE.md", "DEPENDENCIES.md", "Data"]
    )
    actual_top = sorted(entry.name for entry in package.iterdir())
    if actual_top != expected_top:
        raise RuntimeError(f"AppImage package top level is {actual_top}, expected {expected_top}")
    if not app.is_file() or not os.access(app, os.X_OK):
        raise RuntimeError(f"AppImage missing or not executable: {app}")
    for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
        if not (package / name).is_file():
            raise RuntimeError(f"AppImage release is missing {name}")
    checksum_line = (package / f"{app.name}.sha256").read_text(encoding="utf-8").strip()
    expected_digest = hashlib.sha256(app.read_bytes()).hexdigest()
    if checksum_line.split() != [expected_digest, app.name]:
        raise RuntimeError(
            f"AppImage checksum file {checksum_line!r} does not match "
            f"{expected_digest}  {app.name}"
        )
    data = package / "Data"
    expected_data = ["Cache", "Logs", "Models", "State", "settings.toml"]
    actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
    if actual_data != expected_data:
        raise RuntimeError(f"AppImage Data/ entries are {actual_data}, expected {expected_data}")
    for name in ("Cache", "Logs", "Models", "State"):
        if not (data / name).is_dir():
            raise RuntimeError(f"AppImage Data/{name} is not a folder")
    if (data / "settings.toml").read_text(encoding="utf-8") != "":
        raise RuntimeError("AppImage Data/settings.toml is not empty")

    guards = rs.make_guards(scratch / "guards")
    base_env = dict(os.environ)
    base_env["APPIMAGE_EXTRACT_AND_RUN"] = "1"
    xvfb = shutil.which("Xvfb") or "/usr/sbin/Xvfb"
    xdotool = shutil.which("xdotool")
    if not xdotool:
        raise RuntimeError("xdotool is missing")

    def run_test_vault(label):
        log_dir = data / "Logs"
        output_path = scratch / f"appimage-app-{label}.log"
        with output_path.open("w", encoding="utf-8") as output:
            process = subprocess.Popen(
                [str(app), "--test-vault"], cwd=guards["cwd"], env=env,
                stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                start_new_session=True,
            )
            try:
                rs.wait_for(
                    lambda: "opened a copy of the test vault at" in rs.log_text(log_dir)
                    and "vault    opened," in rs.log_text(log_dir),
                    40,
                    f"the embedded test vault to open from --test-vault ({label})",
                )
                text = rs.log_text(log_dir)
                copy = rs.parse_copy_path(text, "opened a copy of the test vault at ", package)
                rs.assert_same_fixture(copy, rs.ROOT / "test_vaults" / "test_vault_primary")
                rs.wait_for(
                    lambda: bool(
                        rs.run_xdotool(
                            xdotool, ["search", "--onlyvisible", "--pid", str(process.pid)], env
                        ).stdout.strip()
                    ),
                    20,
                    f"the --test-vault window ({label})",
                )
                time.sleep(1.0)
                rs.send_key(xdotool, process.pid, "ctrl+alt+q", log_dir, env, "vault    closed", 20)
                rs.wait_for(
                    lambda: "deleted temporary test vault copy at" in rs.log_text(log_dir),
                    20,
                    f"the temporary test-vault copy to be deleted on close ({label})",
                )
                deleted = rs.parse_copy_path(
                    rs.log_text(log_dir), "deleted temporary test vault copy at ", package
                )
                if deleted != copy:
                    raise RuntimeError(f"closed {deleted}, but the opened copy was {copy}")
                rs.wait_for(lambda: not copy.exists(), 10, "the deleted test-vault folder to vanish")
                if rs.test_vault_entries(package):
                    raise RuntimeError(
                        f"the closed test vault left {rs.test_vault_entries(package)} under test-vaults"
                    )
                rs.send_key(xdotool, process.pid, "ctrl+q", log_dir, env, "command  quit", 15)
                try:
                    code = process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    raise RuntimeError(f"the AppImage did not quit after Ctrl+Q ({label})") from None
                if code != 0:
                    raise RuntimeError(
                        f"the AppImage exited {code} after Quit ({label}); see {output_path}"
                    )
                rs.wait_for(
                    lambda: "exit     code 0" in rs.log_text(log_dir),
                    5,
                    f"the exit line in Data/Logs ({label})",
                )
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)

    with rs.Xvfb(xvfb, scratch / "xvfb.log") as display:
        env = rs.app_env(base_env, guards, display.display)
        expected = f"Regolith {version}"
        version_run = subprocess.run(
            [str(app), "--version"], cwd=guards["cwd"], env=env,
            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60, check=False,
        )
        if version_run.returncode != 0 or version_run.stdout.strip() != expected:
            raise RuntimeError(
                f"AppImage --version exited {version_run.returncode} with {version_run.stdout!r} "
                f"(stderr {version_run.stderr!r}), expected {expected!r}"
            )
        print(f"appimage smoke: --version -> {version_run.stdout.strip()}", flush=True)

        run_test_vault("first")
        shutil.rmtree(data)
        if data.exists():
            raise RuntimeError("could not delete Data/ before the fresh-start AppImage launch")
        run_test_vault("fresh-data")
        actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
        if actual_data != expected_data:
            raise RuntimeError(
                f"after deleting Data/ and launching again, Data/ entries are {actual_data}, "
                f"expected {expected_data}"
            )
        for name in ("Cache", "Logs", "Models", "State"):
            if not (data / name).is_dir():
                raise RuntimeError(f"the recreated Data/{name} folder is missing")
        if (data / "settings.toml").read_text(encoding="utf-8") != "":
            raise RuntimeError("the recreated Data/settings.toml is not empty")

    other_guards = {key: value for key, value in guards.items() if key != "tmp"}
    outside = rs.outside_entries(other_guards)
    if outside:
        raise RuntimeError(f"the AppImage wrote outside its Data folder: {outside[:20]}")
    unexpected_tmp = sorted(
        entry.name for entry in guards["tmp"].iterdir()
        if not entry.name.startswith("appimage_extracted_")
    )
    if unexpected_tmp:
        raise RuntimeError(
            f"the AppImage left unexpected temporary files: {unexpected_tmp[:20]}"
        )
    print(
        "appimage smoke: PASS (self-contained AppImage, fresh Data beside it, "
        "deleting Data/ and launching recreates the fresh skeleton, embedded test vault "
        "open/close, no writes outside Data)",
        flush=True,
    )
finally:
    shutil.rmtree(scratch, ignore_errors=True)
PY

printf 'ci_release.sh: built %s and %s\n' "$TARBALL" "$APPIMAGE_ZIP"
