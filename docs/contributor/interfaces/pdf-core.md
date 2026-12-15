# pdf-core contract

Requirements: REQ-PDF-1 to 8, D7, D14, D32. Code: `crates/pdf-core/src/contract.rs`.
Tests: `crates/pdf-core/tests/acceptance.rs`.

## What it is

What a PDF viewer needs that is not drawing: the backend trait (`PdfBackend`, `PdfDocument`; hayro
first, PDFium as the alternative, REQ-PDF-2), the page cache, page virtualization and zoom arithmetic,
text-layer geometry for selection and search, the annotation sidecar, link syntax, and quotes with
backlinks. No workspace dependencies. The PDF itself is never modified. Reading and rendering
(`page_size`, `render`, `text_layer`, `links`, outline targets, `PageKey`) use 0-based pages;
editing (rotate, delete, crop, annotate, flatten, page copy, `Annotation::page`) uses 1-based pages
as the edit contract (D180, D358). Geometry is in points with the origin at the top left.

## Decisions `[A]`

- **Virtualization** returns the pages that touch the viewport plus overscan, clamped; its cost follows
  the viewport, not the page count.
- **Text-layer geometry**: characters are spread evenly along a run; a selection gives one rectangle per
  run touched; search is case-insensitive and a match does not span runs.
- **Links**: `[[file.pdf#page=3]]`, `![[...]]`, `[[file.pdf#annot=<id>|label]]`. **PDF++ links import the page
  and ignore `selection=`** (REQ-PDF-7). A page that is not a positive number is ignored.
- **Quote** (REQ-PDF-5): blockquote, blank line, `[[file.pdf#annot=<id>|<stem>, p. N]]`, line break.
- **Annotations**: the sidecar is `<pdf>.annotations.json` next to the PDF; ids are `a<number>` and never
  reused while a larger one exists; the JSON is versioned, deterministic and plain; a damaged or newer
  file is an error, never silent loss.
- **Reasons for failure** are sentences; the system-viewer offer is made for everything except a password prompt.
- **Cache** is bounded in bytes of pixels, least recently used out first; an oversized page is not stored.

## What the tests exercise

Virtualization ranges (including 1,000 pages), fit modes, selection and search rectangles, link
parsing and writing, quotes, grouping by page, sidecar path, ids, JSON round trip and damage, the LRU cache.

## Not covered (pending)

Render comparison with a reference renderer over the corpus, the 1,000-page budget, and everything that
needs a backend or a window (outline, thumbnails, password prompt).
