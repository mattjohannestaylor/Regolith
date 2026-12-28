#!/usr/bin/env python3
"""Compare XTEST captures with the committed reference images (QA-4, D262).

    cargo xtask logged python3 scripts/compare_references.py [--captures DIR] [--references DIR]

Each reference `fixtures/visual-reference/x11/<name>.png` names the capture it is compared with in
`REFERENCES` below: a scenario's output folder and a capture inside it. The comparison is ImageMagick's
count of pixels whose largest colour-channel difference is over 3 % (ImageMagick's difference image, thresholded;
ImageMagick 7.1's `compare -metric AE` reports a weighted figure, not this count). A capture fails when
more than 0.5 % of its pixels differ (10,368 of 1920 x 1080); the difference image is written beside the
capture as `<capture>.diff.png`. A missing reference or capture is a failure, never a skip.

Output, one line per reference: `OK <name> <pixels>`, `DIFFERENT <name> <pixels> > <limit>`,
`MISSING_REFERENCE <name>` or `MISSING_CAPTURE <name> <path>`; then `REFERENCES OK` or
`REFERENCES FAILED: <n> problem(s)`. Exit 0 only when every reference matches.

The references are regenerated with `python3 scripts/x11_capture.py --update-references`, which needs a
CHANGELOG line naming the change that moved them. `vault-picker` additionally masks the three
recent-vault path lines before comparing (MASK_BANDS below, D317): they render the random
scratch path, whose prefix is not part of the surface being compared.
"""

import argparse
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
REFERENCE_DIR = ROOT / "fixtures" / "visual-reference" / "x11"
# The share of pixels that may differ (0.5 %) and the per-pixel tolerance.
LIMIT_SHARE = 0.005
FUZZ = "3%"
# reference name -> (scenario, capture file inside x11-screenshots-<scenario>/)
REFERENCES = {
    "main-window": ("reference-main", "main.png"),
    "toolbar-table": ("reference-toolbar", "table-caret.png"),
    "settings-top": ("reference-settings", "settings-top.png"),
    "vault-picker": ("reference-picker", "picker-recents.png"),
    "search-overlay": ("reference-search", "search-meet.png"),
    "sidebar-backlinks": ("reference-sidebar", "backlinks.png"),
}

# Pixel rows (y0, y1 inclusive) blanked on both images before comparing: the vault-picker's
# recent-vault path lines render the random scratch path, so a scratch-root change (D317:
# system temp instead of /workspace/tmp) shifted 5,734 glyph pixels past the 0.5 % limit while
# the surface stayed identical. Measured on that capture: the three path lines occupy
# y414-426, y458-470 and y502-514; the bands pad them by 2 px. Vault names, dates and layout
# above and below the lines are still compared.
MASK_BANDS = {
    "vault-picker": [(412, 428), (456, 472), (500, 516)],
}


def magick_command() -> str:
    """ImageMagick's command name: `magick` on version 7, `convert` on version 6
    (the one Ubuntu 24.04 ships). Both accept the same options used here."""
    for name in ("magick", "convert"):
        found = shutil.which(name)
        if found:
            return found
    raise RuntimeError("ImageMagick is required (`magick` or `convert` was not found on PATH)")


def image_size(path: pathlib.Path) -> tuple[int, int]:
    out = subprocess.run(
        ["identify", "-format", "%w %h", str(path)], capture_output=True, text=True, check=True
    ).stdout.split()
    return int(out[0]), int(out[1])


def _masked_copy(source: pathlib.Path, bands: list[tuple[int, int]], out: pathlib.Path) -> pathlib.Path:
    """A copy of `source` with the given pixel rows painted black, for MASK_BANDS comparisons."""
    draws: list[str] = []
    for y0, y1 in bands:
        draws += ["-fill", "black", "-draw", f"rectangle 0,{y0} 100000,{y1}"]
    subprocess.run([magick_command(), str(source), *draws, str(out)], check=True)
    return out


def differing_pixels(reference: pathlib.Path, capture: pathlib.Path, diff: pathlib.Path,
                     bands: list[tuple[int, int]] | None = None) -> int:
    """How many pixels differ by more than `FUZZ` in any colour channel. `compare` also writes the difference
    image for a person to look at; it exits 1 when the images differ, which is not an error. With `bands`
    (MASK_BANDS), both images are masked first, so the written difference image is of the masked pair."""
    if bands:
        with tempfile.TemporaryDirectory(prefix="compare-references-") as td:
            root = pathlib.Path(td)
            return differing_pixels(
                _masked_copy(reference, bands, root / "reference.png"),
                _masked_copy(capture, bands, root / "capture.png"),
                diff,
            )
    shown = subprocess.run(
        ["compare", "-fuzz", FUZZ, str(reference), str(capture), str(diff)],
        capture_output=True,
        text=True,
    )
    if shown.returncode not in (0, 1):
        raise RuntimeError(f"compare failed on {capture}: {shown.stderr.strip()}")
    counted = subprocess.run(
        [magick_command(), str(reference), str(capture), "-compose", "difference", "-composite",
         "-separate", "-evaluate-sequence", "max", "-threshold", FUZZ,
         "-format", "%[fx:round(mean*w*h)]", "info:"],
        capture_output=True,
        text=True,
        check=True,
    )
    return int(counted.stdout.strip())


def check(captures: pathlib.Path, references: pathlib.Path, table=None) -> list[str]:
    """One line per reference, problems first-class. `captures` holds the `x11-screenshots-*` folders."""
    lines = []
    for name, (scenario, file) in sorted((table or REFERENCES).items()):
        reference = references / f"{name}.png"
        capture = captures / f"x11-screenshots-{scenario}" / file
        if not reference.is_file():
            lines.append(f"MISSING_REFERENCE {name}")
            continue
        if not capture.is_file():
            lines.append(f"MISSING_CAPTURE {name} {capture}")
            continue
        w, h = image_size(reference)
        limit = int(w * h * LIMIT_SHARE)
        diff = capture.with_suffix(".diff.png")
        pixels = differing_pixels(reference, capture, diff, MASK_BANDS.get(name))
        if pixels > limit:
            lines.append(f"DIFFERENT {name} {pixels} > {limit}")
        else:
            lines.append(f"OK {name} {pixels}")
    return lines


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--captures", type=pathlib.Path, required=True,
                        help="the folder holding the x11-screenshots-<scenario> folders")
    parser.add_argument("--references", type=pathlib.Path, default=REFERENCE_DIR)
    args = parser.parse_args()
    lines = check(args.captures, args.references)
    for line in lines:
        print(line)
    problems = [line for line in lines if not line.startswith("OK ")]
    if problems:
        print(f"REFERENCES FAILED: {len(problems)} problem(s)")
        return 1
    print("REFERENCES OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
