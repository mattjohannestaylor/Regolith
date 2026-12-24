#!/usr/bin/env python3
"""Fetch the two `ocrs` models Regolith's OCR uses (REQ-OCR-2).

The models are data, not code: about 12 MB together, published by the `ocrs` project under
CC-BY-SA-4.0 (see `fixtures/ocr/README.md`). They are not in this repository, so this script
downloads them once, checks the SHA-256 the repository has tested, and puts them where the app
looks without any settings edit:

    $REGOLITH_DATA_DIR/Models, else $XDG_STATE_HOME/regolith/Models
    (or ~/.local/state/regolith/Models)

    python3 scripts/fetch_ocr_models.py              # download or verify the default folder
    python3 scripts/fetch_ocr_models.py --check      # verify only, never download
    python3 scripts/fetch_ocr_models.py --dest DIR   # install elsewhere (print the env for it)
    python3 scripts/fetch_ocr_models.py --print-env  # just print the two environment exports

A file that is already present is checked and left alone, so a second run is cheap. A file whose
hash does not match is never used: it is reported and, with `--force`, downloaded again. The
checksums pin the exact bytes this repository was tested with; they are not a signature.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import sys
import tempfile
import urllib.request

# The two files the upstream project publishes for the engine (ocrs/examples/download-models.sh).
# The SHA-256 values were measured when REQ-OCR-2's real test first read a fixture here.
MODELS: dict[str, str] = {
    "text-detection.onnx": "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
    "text-recognition.onnx": "86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5",
}
BASE_URL = "https://ocrs-models.s3-accelerate.amazonaws.com/"


def models_dir(env: dict[str, str] | None = None) -> pathlib.Path | None:
    """The app's fixed Models folder: `REGOLITH_DATA_DIR/Models` when set, else the debug data
    root's `Models` folder from XDG_STATE_HOME or HOME. `None` when none is set."""
    env = os.environ if env is None else env
    data = env.get("REGOLITH_DATA_DIR")
    if data:
        return pathlib.Path(data) / "Models"
    state = env.get("XDG_STATE_HOME")
    if state:
        return pathlib.Path(state) / "regolith" / "Models"
    home = env.get("HOME")
    if home:
        return pathlib.Path(home) / ".local" / "state" / "regolith" / "Models"
    return None


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def matches(path: pathlib.Path, expected: str) -> bool:
    """True when `path` is a readable file whose SHA-256 is exactly `expected`."""
    return path.is_file() and sha256(path) == expected


def download(url: str, target: pathlib.Path, opener=urllib.request.urlopen) -> None:
    """Download `url` to `target` through a temporary file in the same folder, so a short transfer
    never leaves a half-written model where the app could load it."""
    target.parent.mkdir(parents=True, exist_ok=True)
    with opener(url) as response, tempfile.NamedTemporaryFile(
        dir=target.parent, delete=False, suffix=".part"
    ) as handle:
        temporary = pathlib.Path(handle.name)
        try:
            while True:
                block = response.read(1024 * 1024)
                if not block:
                    break
                handle.write(block)
        except BaseException:
            handle.close()
            temporary.unlink(missing_ok=True)
            raise
    temporary.replace(target)


def install(dest: pathlib.Path, check_only: bool, force: bool, opener=urllib.request.urlopen) -> int:
    """Make `dest` hold both models. Returns 0 when both are present and correct, 1 otherwise."""
    problems = 0
    for name, expected in MODELS.items():
        target = dest / name
        if matches(target, expected):
            print(f"ok       {target}")
            continue
        if target.exists() and not force:
            print(
                f"BAD HASH {target}: it is not the file this repository was tested with",
                file=sys.stderr,
            )
            print("         re-run with --force to download it again", file=sys.stderr)
            problems += 1
            continue
        if check_only:
            print(f"MISSING  {target}", file=sys.stderr)
            problems += 1
            continue
        print(f"fetching {BASE_URL}{name}")
        try:
            download(BASE_URL + name, target, opener)
        except Exception as error:  # network failures are reported, not traced
            print(f"FAILED   {target}: {error}", file=sys.stderr)
            problems += 1
            continue
        if matches(target, expected):
            print(f"ok       {target}")
        else:
            print(
                f"BAD HASH {target}: the download is not the file this repository was tested with",
                file=sys.stderr,
            )
            target.unlink(missing_ok=True)
            problems += 1
    return 0 if problems == 0 else 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--dest", help="folder to install into (default: the app's model folder)")
    parser.add_argument("--check", action="store_true", help="verify only; never download")
    parser.add_argument(
        "--force", action="store_true", help="replace a file whose hash does not match"
    )
    parser.add_argument("--print-env", action="store_true", help="print the environment exports")
    args = parser.parse_args(argv)

    dest = pathlib.Path(args.dest).expanduser() if args.dest else models_dir()
    if dest is None:
        print("no HOME or XDG_STATE_HOME: pass --dest", file=sys.stderr)
        return 2
    if args.print_env:
        print(f'export REGOLITH_OCR_DET="{dest / "text-detection.onnx"}"')
        print(f'export REGOLITH_OCR_REC="{dest / "text-recognition.onnx"}"')
        return 0
    status = install(dest, args.check, args.force)
    if status == 0 and args.dest:
        print("the app looks in its own folder; pass these exports to use this one instead:")
        print(f'export REGOLITH_OCR_DET="{dest / "text-detection.onnx"}"')
        print(f'export REGOLITH_OCR_REC="{dest / "text-recognition.onnx"}"')
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
