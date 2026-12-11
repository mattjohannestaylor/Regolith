# Golden images for `regolith-markdown-media`

These PNG files are the expected output of the image editor (`req_img_4_*` in `tests/acceptance.rs`) and of the SVG
rasteriser (`req_draw_1_svg_golden_scene_is_pixel_stable`). The comparison is `testkit::golden` with
`Tolerance::SMALL` (channels within 2, at most 0.1% of pixels outside that, mean delta E under 0.05).

## How they are made and kept

Nobody generates them by hand. When a test runs and its golden file does not exist (or is not a readable PNG), the
test writes the image it produced as the new golden and passes, and prints `golden written: <path>`. Look at the new
file once, then commit it. When the `CI` environment variable is set, a missing golden is a failure instead — and
`cargo xtask verify` sets `CI=1` for its steps, so the gate is strict the same way even on a developer machine.

A golden that exists and differs from what the code now draws is a failure, and it is never overwritten: the test
writes the actual and diff images to `golden-failures/` (ignored by git) and says how many pixels differ. If the
tests regenerated a golden whenever it differed, a bug would rewrite its own reference and pass.

When the expected image changes on purpose, give the golden a new name in the same commit (`editor_annotations_v2`,
then `_v3`, and so on) and remove the old file. The new file is created by the first run, and the diff in git shows
the change for review. `REGOLITH_UPDATE_GOLDENS=1` still rewrites every golden a run touches, for the owner's use.

## What each image must show (the eye check when one is created)

- `img/editor_annotations_v2.png`: a red rectangle, a green ellipse, a black line, a white pen stroke, a translucent
  yellow highlight, a blurred square, a pixelated strip along the bottom, and a blue marker numbered 12 with both
  digits inside the disc. (`editor_annotations.png`, the first version, showed the 12 spilling out of the marker.)
- `img/free_rotation_30.png`: a checkerboard turned 30 degrees clockwise, on a transparent background, with the
  corners transparent.
- `img/text_annotation.png`: three labels in the bundled CommitMono face — "Regolith 1.0" in white at 22 px,
  "Small label" in yellow at 14 px below it, and "42" in translucent black at 28 px at the right — on a colourful
  gradient, each anti-aliased against it.
- `svg/shapes_160x120.png`: a blue rectangle, an amber circle, a green path with a dark outline, and a dashed red
  line.

## Why these tests can fail on another machine

resvg and the editor's float maths are deterministic in one build, but a different CPU or a different compiler can
change a rounding in the last bit. Such a change is inside `Tolerance::SMALL`. A larger difference is a real change
in behaviour or in the rasteriser, and it must be explained, not papered over with a new golden.
