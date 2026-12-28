# HTML block

An HTML block draws simple formatted text: headings, paragraphs, lists, tables, quotes and the like. Only a safe subset is kept. Other editors show the text as code.

Insert one from the slash menu (`Ctrl+Alt+I`, or **Insert → Insert block**, then **HTML block**), or type it:

````
```rg-html
<div style="padding: 8px; border: 1px solid var(--rg-border)">
  <strong>A safe HTML block</strong> with a <a href="#end">link</a>.
</div>
```
````

## What is kept

- **Elements**: `div`, `span`, `p`, `br`, `hr`, `h1` to `h6`, `ul`, `ol`, `li`, `dl`, `dt`, `dd`, `table`, `caption`, `colgroup`, `col`, `thead`, `tbody`, `tfoot`, `tr`, `th`, `td`, `strong`, `b`, `em`, `i`, `u`, `s`, `code`, `kbd`, `samp`, `pre`, `blockquote`, `sub`, `sup`, `small`, `mark`, `abbr`, `a`, `img`, `figure`, `figcaption`, `details` and `summary`.
- **Attributes**: `title`, `lang`, `dir`, `id` and `style` on any element; `colspan`, `rowspan` and `scope` on cells; `start` and `reversed` on `ol`; `href` on `a`; `src`, `alt`, `width` and `height` on `img`; `open` on `details`.
- **Links** may name `#anchor`, a path in your vault, or `http`, `https` or `mailto`. Anything else loses its `href`. Regolith never opens or fetches a web/email address from an HTML block.
- **Images** may name a vault-relative image file or hold a small inline image; a web address is never fetched. The block draws an image as its `[alt]` text.
- **Styles** are a fixed list of properties, each with a fixed kind of value (colours, lengths, borders, font weight and so on). A colour may be one of your theme's: `var(--rg-bg)`, `var(--rg-fg)`, `var(--rg-muted)`, `var(--rg-accent)` or `var(--rg-border)`. A declaration that does not match is removed whole.

## What is removed

A script, a style sheet, a frame, an object, a form and its controls, an `svg` or `math` element, audio, video, a `canvas` and a few more are removed together with what is inside them. Event handlers (`onclick` and the like) and unsafe addresses are removed. A block over 64 KB, 2,000 elements or 32 levels deep is an error.

The block shows a badge that counts what was removed. Nothing is repaired into something else.

## How it is drawn

The sanitized text is laid out to the width of the note and drawn as a picture. The block is as tall as that layout, up to the 480-unit card limit. Print draws it as styled text.

## Screen readers

An HTML block is announced as "Formatted text block", and its text is read as a document.
