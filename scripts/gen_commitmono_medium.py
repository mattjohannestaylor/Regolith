#!/usr/bin/env python3
"""Make the bundled CommitMono 500 cuts from upstream's own 500 cuts (0.5.4, P7).

    python3 scripts/gen_commitmono_medium.py --upstream DIR [--check]

The bundled 400 and 700 files are the owner's export from commitmono.com: upstream's drawings, 560 units
wide instead of 600, with some letters replaced by the alternates the owner chose. That export has no
500. This script reads which upstream glyph each bundled 400 glyph is, and by how much it is moved, and
applies the same choice to upstream's 500. No outline is interpolated or invented: a glyph that has no
upstream twin stops the script.

DIR holds four files of https://github.com/eigilnikolajsen/commit-mono, `src/fonts/fontlab/`:
CommitMonoV143-{400,500}{Regular,Italic}.otf, checked against the digests below. Needs fontTools.
"""

import argparse
import hashlib
import io
import pathlib
import sys

FONTS = pathlib.Path(__file__).resolve().parent.parent / "crates/app-ui/assets/fonts"
UPSTREAM_SHA256 = {
    "400Regular": "04fdcd6c5db353f8f420bcbaf0bc1e2058f639f6c65a933b7c51e53987ae902e",
    "400Italic": "b5dcd09d8bcb695b9a7510a702bc5f04d591c008e248e3fcd354b28da3e0ab8d",
    "500Regular": "27db35e61ee9dd4cb3ad89ecfd059622296c7d7be9a5aebb7cad7b8290119d3c",
    "500Italic": "6f63ce3556e5b3a8c4c6a588ce7d34e99704312e53a489e95f3191b5187d9809",
}
# Our file for each slope: the 400 cut that is read, the 500 cut that is written.
SLOPES = {"Regular": ("CommitMono-Regular.otf", "CommitMono-Medium.otf"),
          "Italic": ("CommitMono-Italic.otf", "CommitMono-MediumItalic.otf")}


def drawing(glyphs, name):
    from fontTools.pens.recordingPen import DecomposingRecordingPen
    pen = DecomposingRecordingPen(glyphs)
    glyphs[name].draw(pen)
    return pen.value


def offset(ours, theirs):
    """How far `ours` is moved right of `theirs`, or None when they are different drawings."""
    if [(op, len(pts)) for op, pts in ours] != [(op, len(pts)) for op, pts in theirs]:
        return None
    moves = {(a[0] - b[0], a[1] - b[1])
             for (_, p), (_, q) in zip(ours, theirs) for a, b in zip(p, q)}
    if not moves:
        return 0
    if len(moves) == 1 and next(iter(moves))[1] == 0:
        return next(iter(moves))[0]
    return None


def twins(ours, theirs):
    """For every glyph of our 400: the upstream 400 glyph it is, and its move."""
    mine, up = ours.getGlyphSet(), theirs.getGlyphSet()
    up_drawings = {name: drawing(up, name) for name in theirs.getGlyphOrder()}
    found, missing = {}, []
    for name in ours.getGlyphOrder():
        shape = drawing(mine, name)
        same = offset(shape, up_drawings[name]) if name in up_drawings else None
        if same is not None:
            found[name] = (name, same)
            continue
        stem = name.split(".")[0]
        # An alternate of the same letter first, then any glyph.
        order = sorted(up_drawings, key=lambda n: (n.split(".")[0] != stem, n))
        for other in order:
            move = offset(shape, up_drawings[other])
            if move is not None and shape:
                found[name] = (other, move)
                break
        else:
            missing.append(name)
    return found, missing


def make(upstream, slope):
    from fontTools.misc.transform import Offset
    from fontTools.pens.t2CharStringPen import T2CharStringPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTFont

    # The dates in the file stay the source's, so the same input gives the same bytes.
    font = TTFont(FONTS / SLOPES[slope][0], recalcTimestamp=False)
    up400 = TTFont(upstream / f"CommitMonoV143-400{slope}.otf")
    up500 = TTFont(upstream / f"CommitMonoV143-500{slope}.otf")
    found, missing = twins(font, up400)
    if missing:
        raise SystemExit(f"{slope}: no upstream twin for {len(missing)} glyphs: {missing[:20]}")
    glyphs500 = up500.getGlyphSet()
    top = font["CFF "].cff.topDictIndex[0]
    for name, (source, move) in found.items():
        width = font["hmtx"][name][0]
        pen = T2CharStringPen(width - top.Private.nominalWidthX, glyphs500)
        glyphs500[source].draw(TransformPen(pen, Offset(move, 0)))
        old = top.CharStrings[name]
        top.CharStrings[name] = pen.getCharString(private=old.private, globalSubrs=old.globalSubrs)
    label = f"500{slope}"
    for record in font["name"].names:
        text = record.toUnicode()
        if f"400{slope}" in text:
            record.string = text.replace(f"400{slope}", label)
    top.Weight = "Medium"
    font["CFF "].cff.fontNames[0] = f"CommitMono-{label}"
    for key in ("FullName",):
        if hasattr(top, key):
            setattr(top, key, f"CommitMono {label}")
    font["OS/2"].usWeightClass = 500
    out = io.BytesIO()
    font.save(out)
    swapped = {n: s for n, (s, _) in found.items() if n != s}
    return out.getvalue(), swapped


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--upstream", type=pathlib.Path, required=True)
    parser.add_argument("--check", action="store_true", help="compare with the committed files, write nothing")
    args = parser.parse_args()
    for cut, digest in UPSTREAM_SHA256.items():
        path = args.upstream / f"CommitMonoV143-{cut}.otf"
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise SystemExit(f"{path} is not the file this script was written for")
    failed = False
    for slope, (_, target) in SLOPES.items():
        data, swapped = make(args.upstream, slope)
        if args.check:
            same = (FONTS / target).read_bytes() == data
            failed |= not same
            print(f"{target}: {'up to date' if same else 'DIFFERS'}")
        else:
            (FONTS / target).write_bytes(data)
            print(f"wrote {target}, {len(data)} bytes, {len(swapped)} glyphs use the owner's alternates")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
