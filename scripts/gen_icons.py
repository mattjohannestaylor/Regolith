#!/usr/bin/env python3
"""Make the application icons from the one vector source (REQ-VIS-7c, DOD-9; D118).

    cargo xtask logged python3 scripts/gen_icons.py [--out DIR]

The source is `assets/icon/regolith.svg`. The script writes the PNG sizes the Linux icon theme expects, in the layout
the packages install, and copies the SVG as the scalable icon:

    DIR/hicolor/<size>x<size>/apps/regolith.png
    DIR/hicolor/scalable/apps/regolith.svg

`DIR` is `packaging/linux/icons` unless `--out` says otherwise. The generated files are not committed. The PNGs are
drawn by the first of these that is installed: `rsvg-convert`, `inkscape`, the `cairosvg` Python module, ImageMagick.
On Windows `magick` is preferred, and a bare `convert` is used only after `convert --version` proves it is ImageMagick
(Windows ships an unrelated `convert.exe` in System32). Written, not run by the authoring session (D54), except the SVG,
which was drawn with `cairosvg` and looked at.
"""

import argparse
import pathlib
import shutil
import subprocess
import sys

SIZES = (16, 24, 32, 48, 64, 128, 256, 512)
NAME = "regolith"
SOURCE = pathlib.Path("assets/icon/regolith.svg")


def outputs(out_dir: pathlib.Path) -> list[tuple[int, pathlib.Path]]:
    """(size, file) for every PNG, in size order."""
    return [(s, out_dir / "hicolor" / f"{s}x{s}" / "apps" / f"{NAME}.png") for s in SIZES]


def scalable_path(out_dir: pathlib.Path) -> pathlib.Path:
    return out_dir / "hicolor" / "scalable" / "apps" / f"{NAME}.svg"


def command(tool: str, source: pathlib.Path, size: int, target: pathlib.Path) -> list[str]:
    """The command line that draws `source` at `size` pixels into `target`, for one of the command-line tools."""
    if tool == "rsvg-convert":
        return ["rsvg-convert", "-w", str(size), "-h", str(size), "-o", str(target), str(source)]
    if tool == "inkscape":
        return ["inkscape", str(source), "-w", str(size), "-h", str(size), "-o", str(target)]
    if tool in ("magick", "convert"):
        return [tool, "-background", "none", "-density", "384", str(source), "-resize", f"{size}x{size}", str(target)]
    raise ValueError(f"unknown tool {tool}")


def is_imagemagick(tool, runner=None):
    """Whether running `tool --version` reports ImageMagick (not Windows' System32 convert.exe)."""
    run = subprocess.run if runner is None else runner
    try:
        result = run([tool, "--version"], capture_output=True, text=True, timeout=15)
    except (OSError, subprocess.SubprocessError):
        return False
    output = (result.stdout or "") + (result.stderr or "")
    return result.returncode == 0 and "ImageMagick" in output


def find_tool(platform=None, which=None, runner=None):
    """The first available way to draw an SVG: a command name, "cairosvg" for the Python module, or None."""
    platform = sys.platform if platform is None else platform
    which = shutil.which if which is None else which
    runner = subprocess.run if runner is None else runner
    if platform.startswith("win"):
        for tool in ("magick", "rsvg-convert", "inkscape"):
            if which(tool):
                return tool
        try:
            import cairosvg  # noqa: F401

            return "cairosvg"
        except ImportError:
            pass
        convert = which("convert")
        if convert and is_imagemagick(convert, runner):
            return "convert"
        return None
    for tool in ("rsvg-convert", "inkscape"):
        if which(tool):
            return tool
    try:
        import cairosvg  # noqa: F401

        return "cairosvg"
    except ImportError:
        pass
    if which("magick"):
        return "magick"
    convert = which("convert")
    if convert and is_imagemagick(convert, runner):
        return "convert"
    return None


def draw(tool: str, source: pathlib.Path, size: int, target: pathlib.Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    if tool == "cairosvg":
        import cairosvg

        cairosvg.svg2png(url=str(source), write_to=str(target), output_width=size, output_height=size)
        return
    run = subprocess.run(command(tool, source, size, target), capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"{tool} failed for {size}x{size}:\n{run.stderr}")


def main(argv) -> int:
    root = pathlib.Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=pathlib.Path, default=root / "packaging" / "linux" / "icons")
    args = parser.parse_args(argv)
    source = root / SOURCE
    if not source.is_file():
        print(f"the icon source {SOURCE} is missing")
        return 1
    tool = find_tool()
    if tool is None:
        print("no way to draw an SVG: install librsvg (rsvg-convert), Inkscape, ImageMagick or `pip install cairosvg`")
        return 1
    for size, target in outputs(args.out):
        draw(tool, source, size, target)
    svg = scalable_path(args.out)
    svg.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, svg)
    print(f"wrote {len(SIZES)} PNG sizes and the scalable SVG to {args.out} using {tool}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
