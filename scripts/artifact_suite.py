#!/usr/bin/env python3
"""Run the real-window XTEST suite against a compiled release artifact's executable.

Owner decision, 2026-12-29/30: each release channel owns its own compile, package and end-user test
suite on its own runners. Each release test channel runs five separate concurrent artifact-test
shards (`--shards 5 --shard 0..4`) on five runners, with the channel's build job running alongside
them. This runner unpacks one channel's archive (the portable tarball or the AppImage release zip),
checks its shipped layout and checksum, runs the channel's portable smoke on that extracted package
on shard 0 (`scripts/release_smoke.py --install` for the tarball, `scripts/appimage_smoke.py
--package` for the AppImage), installs optional OCR models into the artifact's `Data/Models`, then
creates an isolation wrapper that keeps the harness's per-scenario data root while forcing the
artifact to load its own bundled PDFium. It runs the same `crates/app-ui/tests/x11_capture.rs`
suite that the development checkout runs, restricted to this shard's disjoint scenario slice.
Because the wrapper is `REGOLITH_APP_BIN`, every scenario launches the shipped executable, not
`target/debug/regolith`.

Usage:

    python3 scripts/artifact_suite.py --kind tarball \
        --artifact dist/tarball/Regolith-0.6.5-x86_64-Tarball.tar.gz \
        --ocr-models /path/to/models --shards 5 --shard 0
    python3 scripts/artifact_suite.py --kind appimage \
        --artifact dist/appimage/Regolith-0.6.5-x86_64-AppImage.zip --shards 5 --shard 1

The scenario screenshots and app logs stay under `--log-dir` (default
`Logs/artifact-<kind>-shard-<shard>`), which the workflow uploads per shard. `--staging` names the
scratch folder (default: a fresh folder under REGOLITH_TMP or the system temp); it is removed at
the end unless `--keep` is set.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import appimage_smoke as ais  # noqa: E402
import release_smoke as rs  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
OCR_MODELS = ("text-detection.onnx", "text-recognition.onnx")
# Scenarios that share a Rust test (they are asserted together in x11_capture.rs) must land on the
# same shard so that test still sees every file it checks. `every_inventoried_control...` covers
# many scenarios and filters its own groups per shard.
COUPLED_SCENARIOS = (
    ("appearance-all", "graph-views"),
    ("daily", "weekly"),
    ("menu-note-rest", "weekly"),
    ("formatting", "insert-files"),
    ("query-open", "query-toggle"),
    ("split", "tabs-controls"),
    ("history", "settings-menu", "vault"),
    ("settings-scale-text", "settings-scale-ui"),
    (
        "reference-main",
        "reference-picker",
        "reference-search",
        "reference-settings",
        "reference-sidebar",
        "reference-toolbar",
    ),
)


def scenario_groups(
    names: list[str],
    coupled: tuple[tuple[str, ...], ...] = COUPLED_SCENARIOS,
) -> list[tuple[str, ...]]:
    """Group scenarios that a single Rust test asserts together, keeping every name once."""
    parent = {name: name for name in names}

    def find(name: str) -> str:
        while parent[name] != name:
            parent[name] = parent[parent[name]]
            name = parent[name]
        return name

    def union(left: str, right: str) -> None:
        left_root, right_root = find(left), find(right)
        if left_root != right_root:
            parent[right_root] = left_root

    for group in coupled:
        present = [name for name in group if name in parent]
        for name in present[1:]:
            union(present[0], name)
    buckets: dict[str, list[str]] = {}
    for name in names:
        buckets.setdefault(find(name), []).append(name)
    return [tuple(sorted(bucket)) for bucket in buckets.values()]


def shard_scenarios(
    names: list[str],
    shards: int,
    index: int,
    costs: dict[str, float] | None = None,
    coupled: tuple[tuple[str, ...], ...] = COUPLED_SCENARIOS,
) -> list[str]:
    """The disjoint scenario slice for shard `index` of `shards` (coupled groups stay together).

    Groups are dealt longest-first to the least-loaded shard, like `x11_capture.shard_names`, so
    the five Release runners finish together. Without explicit `costs`, each scenario costs 1.
    """
    if shards < 1:
        raise ValueError("--shards must be at least 1")
    if not 0 <= index < shards:
        raise ValueError(f"--shard {index} is outside 0..{shards - 1}")
    weights = {name: (costs or {}).get(name, 1.0) for name in names}
    groups = scenario_groups(names, coupled)
    ordered = sorted(
        groups,
        key=lambda group: (-sum(weights[name] for name in group), group),
    )
    load = [0.0] * shards
    mine: list[str] = []
    for group in ordered:
        target = min(range(shards), key=lambda slot: (load[slot], slot))
        load[target] += sum(weights[name] for name in group)
        if target == index:
            mine.extend(group)
    return sorted(mine)


def scenario_costs(names: list[str]) -> dict[str, float]:
    """Action counts from x11_capture.py's SCENARIOS table, used to balance the five shards."""
    sys.path.insert(0, str(ROOT / "scripts"))
    import x11_capture  # noqa: PLC0415

    return {name: float(len(x11_capture.SCENARIOS[name])) for name in names}


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_checksum(path: pathlib.Path) -> None:
    """Verify the `.sha256` beside an artifact: `<64 hex>  <file name>\\n`, LF, no BOM."""
    checksum = path.with_name(path.name + ".sha256")
    if not checksum.is_file():
        raise RuntimeError(f"checksum file is missing: {checksum}")
    actual = sha256_file(path)
    expected = f"{actual}  {path.name}\n".encode("ascii")
    written = checksum.read_bytes()
    if written != expected:
        raise RuntimeError(
            f"{checksum} does not match {path}: expected {expected!r}, found {written!r}"
        )


def safe_member_target(root: pathlib.Path, name: str) -> pathlib.Path:
    """Reject absolute, drive-prefixed, backslash and parent-escaping archive member names."""
    cleaned = name.rstrip("/")
    if not cleaned or "\\" in cleaned or cleaned.startswith("/"):
        raise RuntimeError(f"unsafe archive member name {name!r}")
    first = cleaned.split("/", 1)[0]
    if ":" in first:
        raise RuntimeError(f"unsafe archive member name {name!r}")
    parts = cleaned.split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise RuntimeError(f"unsafe archive member name {name!r}")
    target = (root / pathlib.Path(*parts)).resolve()
    resolved_root = root.resolve()
    if target != resolved_root and resolved_root not in target.parents:
        raise RuntimeError(f"archive member escapes the extraction folder: {name!r}")
    return target


def extract_tarball(artifact: pathlib.Path, dest: pathlib.Path) -> pathlib.Path:
    """Extract the portable tarball into `dest` and return its single top-level install folder."""
    dest.mkdir(parents=True, exist_ok=False)
    with tarfile.open(artifact, "r:gz") as archive:
        members = archive.getmembers()
        if not members:
            raise RuntimeError(f"the tarball is empty: {artifact}")
        tops = {member.name.split("/", 1)[0] for member in members}
        if len(tops) != 1:
            raise RuntimeError(f"the tarball must have one top-level folder, found {sorted(tops)}")
        for member in members:
            target = safe_member_target(dest, member.name)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                target.chmod((member.mode & 0o7777) or 0o755)
            elif member.isfile():
                target.parent.mkdir(parents=True, exist_ok=True)
                source = archive.extractfile(member)
                if source is None:
                    raise RuntimeError(f"cannot read tarball member {member.name}")
                with source, target.open("wb") as output:
                    shutil.copyfileobj(source, output)
                target.chmod((member.mode & 0o7777) or 0o644)
            else:
                raise RuntimeError(f"the tarball holds a link or special member: {member.name}")
    top = dest / tops.pop()
    if not top.is_dir():
        raise RuntimeError(f"the tarball top level is not a folder: {top}")
    return top


def extract_zip(artifact: pathlib.Path, dest: pathlib.Path) -> pathlib.Path:
    """Extract a release zip safely, keeping unix modes, and return its single package folder."""
    dest.mkdir(parents=True, exist_ok=False)
    with zipfile.ZipFile(artifact) as archive:
        infos = archive.infolist()
        if not infos:
            raise RuntimeError(f"the zip is empty: {artifact}")
        tops = {info.filename.rstrip("/").split("/", 1)[0] for info in infos}
        if len(tops) != 1:
            raise RuntimeError(f"the zip must have one top-level folder, found {sorted(tops)}")
        for info in infos:
            target = safe_member_target(dest, info.filename)
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with archive.open(info) as source, target.open("wb") as output:
                    shutil.copyfileobj(source, output)
            mode = (info.external_attr >> 16) & 0o7777
            if mode:
                target.chmod(mode)
    top = dest / tops.pop()
    if not top.is_dir():
        raise RuntimeError(f"the zip top level is not a folder: {top}")
    return top


def verify_tarball_layout(package: pathlib.Path, version: str) -> None:
    expected_name = f"Regolith-{version}-{os.uname().machine}-Tarball"
    if package.name != expected_name:
        raise RuntimeError(f"tarball folder is {package.name}, expected {expected_name}")
    problems = rs.stage_problems(package)
    if problems:
        raise RuntimeError(f"tarball layout is wrong: {problems}")


def verify_appimage_layout(package: pathlib.Path, version: str) -> None:
    ais.verify_package(package, version, os.uname().machine)


def write_wrapper(path: pathlib.Path, executable: pathlib.Path, kind: str) -> None:
    """Write the launcher `REGOLITH_APP_BIN` points at.

    The harness gives every scenario a fresh `XDG_STATE_HOME` containing its seeded
    `regolith/settings.toml`; pointing `REGOLITH_DATA_DIR` at that folder lets the shipped binary
    use the same per-scenario data root the debug binary uses. The AppImage wrapper also isolates
    `TMPDIR` and `XDG_DATA_HOME` under that per-scenario folder so AppRun's desktop-entry and icon
    registration is tested without writing into the runner's home. `REGOLITH_PDFIUM` is removed
    so the tarball loads `Bin/libpdfium.so` and the AppImage loads its bundled library, not a CI
    copy.
    """
    lines = [
        "#!/bin/sh",
        f"# Generated by scripts/artifact_suite.py for the {kind} release channel.",
        "set -eu",
        "unset REGOLITH_PDFIUM REGOLITH_PDFIUM_LIB",
        'export REGOLITH_DATA_DIR="${XDG_STATE_HOME:?}/regolith"',
    ]
    if kind == "appimage":
        lines.extend(
            [
                'mkdir -p "${XDG_STATE_HOME:?}/appimage-tmp"',
                'export TMPDIR="${XDG_STATE_HOME:?}/appimage-tmp"',
                'export XDG_DATA_HOME="${XDG_STATE_HOME:?}/appimage-xdg-data"',
                'mkdir -p "${XDG_DATA_HOME:?}"',
                "export APPIMAGE_EXTRACT_AND_RUN=1",
            ]
        )
    lines.append(f'exec {shlex.quote(str(executable))} "$@"')
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    path.chmod(0o755)


def install_ocr_models(package: pathlib.Path, models_dir: pathlib.Path | None) -> tuple[pathlib.Path, pathlib.Path] | None:
    """Copy the two OCR models into the artifact's own Data/Models folder when supplied."""
    if models_dir is None:
        return None
    target = package / "Data" / "Models"
    target.mkdir(parents=True, exist_ok=True)
    for name in OCR_MODELS:
        source = models_dir / name
        if not source.is_file():
            raise RuntimeError(f"OCR model is missing: {source}")
        shutil.copy2(source, target / name)
    return target / OCR_MODELS[0], target / OCR_MODELS[1]


def portable_smoke_command(kind: str, package: pathlib.Path) -> list[str]:
    """The channel's portable user-facing smoke command for an unpacked artifact package."""
    if kind == "tarball":
        return [
            sys.executable,
            str(ROOT / "scripts" / "release_smoke.py"),
            "--install",
            str(package),
        ]
    if kind == "appimage":
        return [
            sys.executable,
            str(ROOT / "scripts" / "appimage_smoke.py"),
            "--package",
            str(package),
        ]
    raise RuntimeError(f"unknown artifact kind {kind!r}")


def run_portable_smoke(kind: str, package: pathlib.Path, log_dir: pathlib.Path) -> None:
    """Run the portable layout/CLI/real-window smoke on its own copy of the extracted package.

    Output goes to `<log_dir>/portable-smoke.log` as well as the console, and the smoke's scratch
    folder lives under `<log_dir>/portable-smoke` so a failed smoke's kept staging and app logs are
    uploaded with the artifact test logs rather than lost in the runner's temporary folder.
    """
    command = portable_smoke_command(kind, package)
    log_dir.mkdir(parents=True, exist_ok=True)
    log_path = log_dir / "portable-smoke.log"
    smoke_scratch = log_dir / "portable-smoke"
    smoke_scratch.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["REGOLITH_TMP"] = str(smoke_scratch)
    print(
        f"artifact suite: running the portable {kind} smoke against {package} "
        f"(log: {log_path})",
        flush=True,
    )
    try:
        result = subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=1200,
            check=False,
        )
    except subprocess.TimeoutExpired as error:
        output = error.output or ""
        if isinstance(output, bytes):
            output = output.decode("utf-8", errors="replace")
        log_path.write_text(
            output + f"\nartifact suite: the portable {kind} smoke timed out after 1200s\n",
            encoding="utf-8",
        )
        print(output, end="", flush=True)
        raise RuntimeError(
            f"the portable {kind} smoke timed out after 1200s; see {log_path}"
        ) from error
    output = result.stdout or ""
    log_path.write_text(output, encoding="utf-8")
    print(output, end="", flush=True)
    if result.returncode != 0:
        raise RuntimeError(
            f"the portable {kind} smoke exited {result.returncode}; see {log_path}"
        )


def prepare_artifact(
    kind: str,
    artifact: pathlib.Path,
    staging: pathlib.Path,
    version: str,
) -> dict[str, object]:
    verify_checksum(artifact)
    extracted = staging / "extracted"
    if kind == "tarball":
        package = extract_tarball(artifact, extracted)
        verify_tarball_layout(package, version)
        executable = package / "Regolith"
        pdfium_marker = package / "Bin" / "libpdfium.so"
    elif kind == "appimage":
        package = extract_zip(artifact, extracted)
        verify_appimage_layout(package, version)
        executable = ais.verify_package(package, version, os.uname().machine)
        pdfium_marker = executable
    else:
        raise RuntimeError(f"unknown artifact kind {kind!r}")
    wrapper = staging / f"{kind}-app-wrapper.sh"
    write_wrapper(wrapper, executable, kind)
    return {
        "package": package,
        "executable": executable,
        "wrapper": wrapper,
        "pdfium_marker": pdfium_marker,
        "models": None,
    }


def run_suite(
    prepared: dict[str, object],
    log_dir: pathlib.Path,
    shards: int,
    shard: int,
    scenarios: str | None,
) -> None:
    log_dir.mkdir(parents=True, exist_ok=True)
    if scenarios:
        names = [name.strip() for name in scenarios.split(",") if name.strip()]
    else:
        sys.path.insert(0, str(ROOT / "scripts"))
        import x11_capture  # noqa: PLC0415

        names = sorted(x11_capture.SCENARIOS)
    costs = scenario_costs(names)
    mine = shard_scenarios(names, shards, shard, costs)
    env = dict(os.environ)
    for key in (
        "REGOLITH_PDFIUM",
        "REGOLITH_PDFIUM_LIB",
        "REGOLITH_DATA_DIR",
        "REGOLITH_APP_BIN",
        "REGOLITH_X11_SCENARIOS",
    ):
        env.pop(key, None)
    env["REGOLITH_APP_BIN"] = str(prepared["wrapper"])
    # The x11_capture tests only require REGOLITH_PDFIUM to be non-empty before they run their PDF
    # cases; the wrapper unsets it before launching the artifact so the shipped library is loaded.
    env["REGOLITH_PDFIUM"] = str(prepared["pdfium_marker"])
    env["REGOLITH_LOG_DIR"] = str(log_dir)
    # The five shards are separate GitHub runners now; one inner x11_capture process per runner.
    env["REGOLITH_X11_SHARDS"] = "1"
    env["REGOLITH_X11_SCENARIOS"] = ",".join(mine)
    models = prepared.get("models")
    if models:
        det, rec = models  # type: ignore[misc]
        env["REGOLITH_OCR_DET"] = str(det)
        env["REGOLITH_OCR_REC"] = str(rec)
    print(
        f"artifact suite: driving {prepared['executable']} through the real-window XTEST suite "
        f"(shard {shard + 1}/{shards}, {len(mine)} scenario(s))",
        flush=True,
    )
    result = subprocess.run(
        [
            "cargo",
            "test",
            "-p",
            "regolith-markdown-app-ui",
            "--features",
            "x11-capture",
            "--test",
            "x11_capture",
            "--locked",
            "--",
            "--nocapture",
        ],
        cwd=ROOT,
        env=env,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"the real-window XTEST suite exited {result.returncode} against the artifact; "
            f"logs are under {log_dir}"
        )
    inventory = subprocess.run(
        [
            sys.executable,
            str(ROOT / "scripts" / "inventory_controls.py"),
            "--logs",
            str(log_dir),
            "--scenarios",
            ",".join(mine),
        ],
        cwd=ROOT,
        env=env,
        check=False,
    )
    if inventory.returncode != 0:
        raise RuntimeError(
            f"the runtime control inventory failed against the artifact (exit {inventory.returncode})"
        )
    print(f"artifact suite: PASS shard {shard + 1}/{shards} against {prepared['executable']}",
          flush=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--kind", choices=("tarball", "appimage"), required=True)
    parser.add_argument("--artifact", required=True, help="release archive to test")
    parser.add_argument("--staging", default=None, help="scratch folder for extraction")
    parser.add_argument("--log-dir", default=None, help="where scenario logs/screenshots go")
    parser.add_argument("--ocr-models", default=None, help="folder holding the two OCR models")
    parser.add_argument("--shards", type=int, default=1, help="number of cross-runner XTEST shards")
    parser.add_argument("--shard", type=int, default=0, help="which shard this runner is, 0-based")
    parser.add_argument("--scenarios", default=None, help="comma-separated scenario subset (dev)")
    parser.add_argument("--keep", action="store_true", help="keep the extraction staging folder")
    args = parser.parse_args()
    if args.shards < 1:
        parser.error("--shards must be at least 1")
    if not 0 <= args.shard < args.shards:
        parser.error(f"--shard must be in 0..{args.shards - 1}")

    artifact = pathlib.Path(args.artifact).resolve()
    if not artifact.is_file():
        print(f"artifact suite: the artifact is missing: {artifact}", file=sys.stderr)
        return 1
    version = rs.workspace_version()
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    staging = (
        pathlib.Path(args.staging).resolve()
        if args.staging
        else pathlib.Path(
            tempfile.mkdtemp(prefix=f"regolith-{args.kind}-suite-", dir=TMP_ROOT)
        ).resolve()
    )
    if staging.exists():
        if args.staging:
            raise RuntimeError(f"the staging folder already exists: {staging}")
        staging.mkdir(parents=True, exist_ok=True)
    log_dir = (
        pathlib.Path(args.log_dir).resolve()
        if args.log_dir
        else ROOT / "Logs" / f"artifact-{args.kind}-shard-{args.shard}"
    )
    models_dir = pathlib.Path(args.ocr_models).resolve() if args.ocr_models else None
    if log_dir.exists():
        shutil.rmtree(log_dir)
    log_dir.mkdir(parents=True)
    try:
        prepared = prepare_artifact(args.kind, artifact, staging, version)
        print(
            f"artifact suite: {artifact.name} extracted to {prepared['package']} "
            f"(version {version})",
            flush=True,
        )
        if args.shard == 0:
            run_portable_smoke(args.kind, prepared["package"], log_dir)  # type: ignore[arg-type]
        else:
            print(
                f"artifact suite: shard {args.shard + 1}/{args.shards} skips the portable "
                "smoke (shard 0 runs it)",
                flush=True,
            )
        prepared["models"] = install_ocr_models(prepared["package"], models_dir)  # type: ignore[arg-type]
        run_suite(prepared, log_dir, args.shards, args.shard, args.scenarios)
        return 0
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"artifact suite: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if args.keep:
            print(f"artifact suite: kept staging at {staging}", file=sys.stderr)
        else:
            shutil.rmtree(staging, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
