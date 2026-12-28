# media contract

Requirements: REQ-IMG-1 to 5, REQ-DRAW-1 to 4. Code: `crates/media/src/contract.rs`.
Tests: `crates/media/tests/acceptance.rs`.

## What it is

Plain data and pure functions around images: what a file is, where an ingested image goes and what it
is called, link text and drag-resize, pixel operations for the image editor, the ingest pipeline, and the
plan for a batch run. No workspace dependencies; it reads and writes no files, with one exception:
the thumbnail cache (REQ-IMG-5) writes small PNG copies under its cache directory (the application
passes `<Data>/Cache/vault-caches/<key>`; the value is that cache directory, not a hard-coded vault
path), built from PNG, JPEG, JPEG XL and WebP sources, and app-ui draws them in its file-tree rows.
`workspace` takes the snapshot, writes and rewrites links (REQ-WIN-8).

## Decisions `[A]`

- **Detection**: raster formats and SVG by content (a JPEG named `.png` is a JPEG); audio, video,
  `.drawio` and PDF by extension; a PDF also by header; HEIC is `Unknown` (as in Obsidian). A draw.io SVG
  has a `content` attribute on the **root** element that holds an `mxfile` (REQ-DRAW-2 `[U]`).
- **Pipeline**: D178 — saved images keep their full resolution; the long edge default 2560 applies to
  *rendered and cached* copies only (never upscaled there). Flat raster images stay PNG, raster photographs
  become JPEG XL; SVG passes through byte for byte and is never rasterized for photo output (D173); the hash
  is of the original bytes.
- **Names**: `{note}`, `{note-slug}`, `{date}`, `{date:FORMAT}` (formatted by a callback), `{n}`, `{hash8}`,
  `{original}`, `{ext}`; unknown variables stay; characters a file name cannot hold become `-`.
- **Storage**: vault folder, next to the note, a subfolder named like the note, or a named subfolder.
- **Links**: wikilink `![[a.webp|300]]`, markdown `![alt|300](path)` with `%20` for spaces; resizing
  replaces a trailing size (`300` or `300x200`) and keeps an alias.
- **Batch plan**: files already in the target format and non-raster files are skipped with a reason; a
  taken name gets `-1`, `-2`; extensions become lowercase.
- Rotation is clockwise in quarter turns; a fixed-aspect crop is the largest centered rectangle, sides
  rounded down.

## What the tests exercise

Detection tables; display sizes; flat versus photo; name templates; storage; links and resizing; hashes and
reuse; ingest of generated PNGs (full-resolution storage, small image, SVG, refusal); batch plans that keep
the full resolution; crop, rotate, flip, resize and aspect crop on tiny bitmaps with exact pixels when the
user asks for it explicitly.

## Not covered (pending)

EXIF orientation and location stripping (needs JPEG fixtures), lossy encoders, SVG render goldens
(resvg), annotation tools and free rotation, applying a batch. Thumbnails (REQ-IMG-5) are covered:
the cache is tested here and app-ui wires it into the file tree.

## PNG output (0.1.3, D53)

PNG is written with an adaptive row filter (smallest sum of absolute values per row) and LZ77 with the fixed
Huffman code. It is lossless and valid, and a round trip through the decoder in this crate is tested. JPEG, WebP
and lossy encoding are not written.
