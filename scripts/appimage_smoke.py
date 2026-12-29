#!/usr/bin/env python3
"""Exercise the portable AppImage release package as a user runs it.

The AppImage release zip unpacks to `Regolith-<version>-<arch>-AppImage/` with the self-contained
`.AppImage`, its `.sha256`, the three documents and a fresh `Data/` folder. The AppImage mounts
read-only, so `AppRun` points the application's data root at that `Data/` folder beside it. This
smoke checks that layout and checksum, stages a copy under a long path outside the repository, and
runs the shipped AppImage under a private Xvfb with isolated HOME/XDG/TMPDIR guards:

  * `--version` answers with the workspace version;
  * `--test-vault` opens the embedded fixture as a byte-identical temporary copy under
    `Data/Cache/test-vaults`, writes its log under `Data/Logs`, deletes the copy on Close vault and
    exits 0 on Quit;
  * deleting `Data/` before the second launch recreates the fresh `Cache/`, `Logs/`, `Models/`,
    `State/` and empty `settings.toml` skeleton;
  * the AppImage writes nothing outside `Data/`, and its fixed package files are unchanged.

Usage:

    python3 scripts/appimage_smoke.py --package /path/to/Regolith-0.5.12-x86_64-AppImage

The pure layout checks are tested by `scripts/test_appimage_smoke.py`.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import release_smoke as rs  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
EXPECTED_DATA = ["Cache", "Logs", "Models", "State", "settings.toml"]


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_layout_problems(
    package: pathlib.Path, version: str, arch: str | None = None
) -> tuple[pathlib.Path, list[str]]:
    """Return the expected AppImage path and every way the package differs from its layout."""
    arch = os.uname().machine if arch is None else arch
    expected_name = f"Regolith-{version}-{arch}-AppImage"
    app = package / f"Regolith-{version}-{arch}.AppImage"
    problems: list[str] = []
    if package.name != expected_name:
        problems.append(f"package folder is {package.name}, expected {expected_name}")
    if not package.is_dir():
        problems.append(f"{package} is not a directory")
        return app, problems
    expected_top = sorted(
        [app.name, f"{app.name}.sha256", "README.md", "LICENSE.md", "DEPENDENCIES.md", "Data"]
    )
    actual_top = sorted(entry.name for entry in package.iterdir())
    if actual_top != expected_top:
        problems.append(f"top level is {actual_top}, expected {expected_top}")
    if not app.is_file():
        problems.append(f"{app.name} is missing")
    elif not os.access(app, os.X_OK):
        problems.append(f"{app.name} is not executable")
    for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
        if not (package / name).is_file():
            problems.append(f"{name} is missing")
    checksum = package / f"{app.name}.sha256"
    if app.is_file() and checksum.is_file():
        checksum_line = checksum.read_text(encoding="utf-8").strip()
        expected_digest = sha256_file(app)
        if checksum_line.split() != [expected_digest, app.name]:
            problems.append(
                f"checksum file {checksum_line!r} does not match {expected_digest}  {app.name}"
            )
    elif not checksum.is_file():
        problems.append(f"{checksum.name} is missing")
    data = package / "Data"
    actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
    if actual_data != EXPECTED_DATA:
        problems.append(f"Data/ entries are {actual_data}, expected {EXPECTED_DATA}")
    else:
        for name in ("Cache", "Logs", "Models", "State"):
            if not (data / name).is_dir():
                problems.append(f"Data/{name} is not a folder")
        settings = data / "settings.toml"
        if not settings.is_file():
            problems.append("Data/settings.toml is not a file")
        elif settings.read_text(encoding="utf-8") != "":
            problems.append("Data/settings.toml is not empty")
    return app, problems


def verify_package(package: pathlib.Path, version: str, arch: str | None = None) -> pathlib.Path:
    """Verify every fixed item of an AppImage package and return its `.AppImage` path."""
    app, problems = package_layout_problems(package, version, arch)
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    return app


def stage_package(
    source: pathlib.Path,
    dest: pathlib.Path,
    version: str | None = None,
    arch: str | None = None,
) -> pathlib.Path:
    """Copy a verified AppImage package to a fresh staging directory, preserving modes."""
    version = rs.workspace_version() if version is None else version
    problems = package_layout_problems(source, version, arch)[1]
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    if dest.exists():
        raise RuntimeError(f"the AppImage staging folder already exists: {dest}")
    shutil.copytree(source, dest, symlinks=True)
    return dest


def unexpected_tmp_entries(tmp_dir: pathlib.Path) -> list[str]:
    """AppImage extract-and-run scratch is expected; anything else in the guard temp is not."""
    if not tmp_dir.is_dir():
        return []
    return sorted(
        entry.name
        for entry in tmp_dir.iterdir()
        if not entry.name.startswith("appimage_extracted_")
    )


def run_smoke(package: pathlib.Path, base_env: dict[str, str], scratch: pathlib.Path) -> None:
    version = rs.workspace_version()
    app, problems = package_layout_problems(package, version)
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    staged_root = rs.stage_root(scratch) / "appimage-install"
    staged = stage_package(package, staged_root / package.name)
    staged_app, problems = package_layout_problems(staged, version)
    if problems:
        raise RuntimeError("staged AppImage package is wrong: " + "; ".join(problems))
    data = staged / "Data"
    guards = rs.make_guards(scratch / "guards")
    env_base = dict(base_env)
    env_base["APPIMAGE_EXTRACT_AND_RUN"] = "1"
    xvfb = rs.resolve_tool(base_env, "XVFB_BIN", "Xvfb") or "/usr/sbin/Xvfb"
    xdotool = rs.resolve_tool(base_env, "XDOTOOL_BIN", "xdotool")
    if not xdotool:
        raise RuntimeError("xdotool is missing")

    def run_test_vault(label: str, env: dict[str, str]) -> None:
        log_dir = data / "Logs"
        output_path = scratch / f"appimage-app-{label}.log"
        launch_tmp = pathlib.Path(
            tempfile.mkdtemp(prefix="appimage_extracted_", dir=guards["tmp"])
        )
        launch_env = dict(env)
        launch_env.update(TMPDIR=str(launch_tmp), TMP=str(launch_tmp), TEMP=str(launch_tmp))
        with output_path.open("w", encoding="utf-8") as output:
            process = subprocess.Popen(
                [str(staged_app), "--test-vault"],
                cwd=guards["cwd"],
                env=launch_env,
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=subprocess.STDOUT,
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
                copy = rs.parse_copy_path(text, "opened a copy of the test vault at ", staged)
                rs.assert_same_fixture(copy, ROOT / "test_vaults" / "test_vault_primary")
                rs.wait_for(
                    lambda: bool(rs.window_ids(xdotool, process.pid, launch_env)),
                    20,
                    f"the --test-vault window ({label})",
                )
                time.sleep(1.0)
                rs.send_key(
                    xdotool,
                    process.pid,
                    "ctrl+alt+q",
                    log_dir,
                    launch_env,
                    "vault    closed",
                    20,
                )
                rs.wait_for(
                    lambda: "deleted temporary test vault copy at" in rs.log_text(log_dir),
                    20,
                    f"the temporary test-vault copy to be deleted on close ({label})",
                )
                deleted = rs.parse_copy_path(
                    rs.log_text(log_dir), "deleted temporary test vault copy at ", staged
                )
                if deleted != copy:
                    raise RuntimeError(f"closed {deleted}, but the opened copy was {copy}")
                rs.wait_for(lambda: not copy.exists(), 10, "the deleted test-vault folder to vanish")
                if rs.test_vault_entries(staged):
                    raise RuntimeError(
                        f"the closed test vault left {rs.test_vault_entries(staged)} under test-vaults"
                    )
                rs.send_key(
                    xdotool, process.pid, "ctrl+q", log_dir, launch_env, "command  quit", 15
                )
                try:
                    code = process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    raise RuntimeError(
                        f"the AppImage did not quit after Ctrl+Q ({label})"
                    ) from None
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
                    try:
                        os.killpg(process.pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        try:
                            os.killpg(process.pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                        process.wait(timeout=5)
                shutil.rmtree(launch_tmp, ignore_errors=True)

    with rs.Xvfb(xvfb, scratch / "xvfb.log") as display:
        env = rs.app_env(env_base, guards, display.display)
        expected = f"Regolith {version}"
        version_run = subprocess.run(
            [str(staged_app), "--version"],
            cwd=guards["cwd"],
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        if version_run.returncode != 0 or version_run.stdout.strip() != expected:
            raise RuntimeError(
                f"AppImage --version exited {version_run.returncode} with {version_run.stdout!r} "
                f"(stderr {version_run.stderr!r}), expected {expected!r}"
            )
        print(f"appimage smoke: --version -> {version_run.stdout.strip()}", flush=True)

        run_test_vault("first", env)
        shutil.rmtree(data)
        if data.exists():
            raise RuntimeError("could not delete Data/ before the fresh-start AppImage launch")
        run_test_vault("fresh-data", env)
        actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
        if actual_data != EXPECTED_DATA:
            raise RuntimeError(
                f"after deleting Data/ and launching again, Data/ entries are {actual_data}, "
                f"expected {EXPECTED_DATA}"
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
    unexpected_tmp = unexpected_tmp_entries(guards["tmp"])
    if unexpected_tmp:
        raise RuntimeError(
            f"the AppImage left unexpected temporary files: {unexpected_tmp[:20]}"
        )
    staged_app, problems = package_layout_problems(staged, version)
    if problems:
        raise RuntimeError(
            "the AppImage package changed while it ran: " + "; ".join(problems)
        )
    print(
        "appimage smoke: PASS (self-contained AppImage, fresh Data beside it, "
        "deleting Data/ and launching recreates the fresh skeleton, embedded test vault "
        "open/close, no writes outside Data)",
        flush=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--package",
        required=True,
        help="unpacked Regolith-<version>-<arch>-AppImage release folder",
    )
    parser.add_argument("--keep", action="store_true", help="keep scratch folders for inspection")
    args = parser.parse_args()
    package = pathlib.Path(args.package).resolve()
    if not package.is_dir():
        print(f"appimage smoke: the package folder is missing: {package}", file=sys.stderr)
        return 1
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    scratch = pathlib.Path(
        tempfile.mkdtemp(prefix="regolith-appimage-smoke-", dir=TMP_ROOT)
    ).resolve()
    succeeded = False
    try:
        run_smoke(package, dict(os.environ), scratch)
        succeeded = True
        return 0
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"appimage smoke: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if args.keep or not succeeded:
            print(f"appimage smoke: scratch kept at {scratch}", file=sys.stderr)
        else:
            shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
