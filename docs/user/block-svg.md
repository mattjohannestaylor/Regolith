# SVG block

An SVG block draws a vector drawing that you write or paste. The drawing is cleaned first: scripts, animation, links out and anything else that could run or fetch something are removed, and the block says how many parts were removed. Other editors show the text as code.

Insert one from the slash menu (`Ctrl+Alt+I`, or **Insert → Insert block**, then **SVG drawing**), or type it:

````
```rg-svg
<svg viewBox="0 0 120 40" xmlns="http://www.w3.org/2000/svg">
  <circle cx="20" cy="20" r="14"/>
  <path d="M50 20 H110" stroke="currentColor"/>
</svg>
```
````

## What is kept

Only these elements are drawn: `svg`, `g`, `defs`, `title`, `desc`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `text`, `tspan`, `textPath`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `mask`, `pattern`, `symbol`, `use`, `marker` and `image`. Each has a fixed list of attributes it may carry.

- A reference (`href`) may point only at something in the same drawing (`#id`). The exception is `image`, which may name a relative image path without `..` (png, jpg, jpeg, webp or gif, not svg) or hold a small inline image (up to 512 KB, 4 MB for the whole block).
- Scripts, `foreignObject`, animation (`animate`, `animateMotion`, `animateTransform`, `set`), `style` elements and links (`a`) are removed together with what is inside them. Any other element not in the list above is removed the same way.
- At most 64 `use` elements, 2,000 elements in all, 32 levels deep, and 16 KB of source.

## What you see

A shape with no `fill` is drawn in your theme's text colour, not in SVG's default black, which cannot be seen on a dark page. Say `fill="none"` or give a colour to draw it otherwise; a shape with a fill of its own always keeps it.

Nothing is repaired into something else: a part that is not allowed is simply not drawn, and the block shows a badge that counts what was removed. The drawing is shown in proportion, at most as large as it declares itself (its `width` and `height`, or its `viewBox`), shrunk to the width of the note, and never taller than the 480-unit card limit.

## Printing

Print draws the SVG as vectors. A feature the printer cannot draw, such as a gradient or a transform on a group, is left out; the app log records the count.

## Screen readers

Put a `<title>` directly inside the `<svg>` element. That text is the drawing's description. Without one, the description is generated: "Drawing: SVG, 7 elements". A `<desc>` is kept in the source but is not used as the description.
