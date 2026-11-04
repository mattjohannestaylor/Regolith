# Golden images for `regolith-markdown-media`

These PNG files are the expected output of the image editor (`req_img_4_*` in `tests/acceptance.rs`) and of the SVG
rasteriser (`req_draw_1_svg_golden_scene_is_pixel_stable`). The comparison is `testkit::golden` with
`Tolerance::SMALL` (channels within 2, at most 0.1% of pixels outside that, mean delta E under 0.05).

## Status

**Not generated yet.** The agent cannot run the code (D54), so these files do not exist in the archive. Until
they are generated, the golden tests fail with `golden ... is missing`. That is the intended state: a missing
golden is a failure, not a pass.

## How to generate them (owner, on the reference machine)

```
REGOLITH_UPDATE_GOLDENS=1 cargo xtask logged cargo test -p regolith-markdown-media --test acceptance req_img_4_
REGOLITH_UPDATE_GOLDENS=1 cargo xtask logged cargo test -p regolith-markdown-media --test acceptance req_draw_1_svg_golden
```

Then open each new PNG and check it by eye before committing it:

- `img/editor_annotations.png`: a red rectangle, a green ellipse, a black line, a white pen stroke, a translucent
  yellow highlight, a blurred square, a pixelated strip along the bottom, and a blue marker numbered 12.
- `img/free_rotation_30.png`: a checkerboard turned 30 degrees, on a transparent background, with the corners
  transparent.
- `svg/shapes_160x120.png`: a blue rectangle, an amber circle, a green path with a dark outline, and a dashed red
  line.

Then run the tests again without the variable. They must pass. Commit the PNGs only after the eye check. The
`golden-failures/` folder (ignored by git) holds the actual and diff images when a comparison fails.

## Why these tests can fail on another machine

resvg and the editor's float maths are deterministic in one build, but a different CPU or a different compiler can
change a rounding in the last bit. Such a change is inside `Tolerance::SMALL`. A larger difference is a real change
in behaviour or in the rasteriser, and it must be explained, not papered over with a new golden.
