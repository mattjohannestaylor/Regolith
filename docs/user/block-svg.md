# SVG block

An SVG block draws a vector drawing that you write or paste. The drawing is cleaned first: scripts, animation, links out
and anything else that could run or fetch something are removed, and the block says how many parts were removed. Other
editors show the text as code.

Insert one from the slash menu (`/svg`), or type it:

````
```rg-svg
<svg viewBox="0 0 120 40" xmlns="http://www.w3.org/2000/svg">
  <circle cx="20" cy="20" r="14"/>
  <path d="M50 20 H110" stroke="currentColor"/>
</svg>
```
````

## What is kept

Only these elements are drawn: `svg`, `g`, `defs`, `title`, `desc`, `path`, `rect`, `circle`, `ellipse`, `line`,
`polyline`, `polygon`, `text`, `tspan`, `textPath`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `mask`,
`pattern`, `symbol`, `use` and `marker`, and `image`. Each has a fixed list of attributes it may carry.

- A reference (`href`) may point only at something in the same drawing (`#id`). The exception is `image`, which may
  name an image file of your vault (png, jpg, webp, gif or svg) or hold a small image inline (up to 512 KB, 4 MB for the
  whole block).
- Scripts, `foreignObject`, animation (`animate`, `animateMotion`, `animateTransform`, `set`), `style` elements and
  links (`a`) are removed together with what is inside them. Any other element not in the list above is removed the same
  way.
- At most 64 `use` elements, 2,000 elements in all, 32 levels deep, and 16 KB of text.

## What you see

A shape with no `fill` is drawn in your theme's text color, not in SVG's default black, which cannot be seen on a dark
page. Say `fill="none"` or give a color to draw it otherwise; a shape with a fill of its own always keeps it.

Nothing is repaired into something else: a part that is not allowed is simply not drawn, and the block shows a badge that
counts what was removed. The drawing is shown in proportion, at most as large as it declares itself (its `width` and
`height`, or its `viewBox`), and shrunk to the width of the note.

## Printing

Print draws the SVG as vectors. A feature the printer cannot draw, such as a gradient or a transform on a group, is left
out and reported after printing.

## Screen readers

Put a `<title>` directly inside the `<svg>` element. That text is the drawing's description. Without one, the
description is generated: "Drawing: SVG, 7 elements". A `<desc>` is drawn like any other element but is not read as the
description.
