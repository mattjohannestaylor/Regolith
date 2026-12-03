# PDF test corpus

242 small PDFs (each 20 KB or less) from PDFium's own test resources: rendering, annotations, bookmarks,
damaged and unusual files. Several are deliberately broken, so the right result for them is a clear error.

- Source: https://github.com/chromium/pdfium, commit `a84323421e94f484faca52dd9d027934eba42ab8`, folder `testing/resources/`
- Licence: BSD-3-Clause, The PDFium Authors (`PDFIUM-LICENSE.txt`)
- `scanned-phototest.pdf` is made here: the OCR image `phototest.png` as the only content of a one-page PDF, to stand
  for a scanned document.
- Used by `crates/pdf-core/tests/hayro_corpus.rs` (needs `--features hayro`): every file opens and renders or fails
  with a stated reason, never a panic, and `baseline.txt` records the outcome of each (REQ-PDF-1, REQ-PDF-2).

## Generated content fixtures (2026-12-03)

Three files close the math-heavy, CJK and large clauses of REQ-PDF-1. They are generated here, not copied
from another corpus, by `generate-content-fixtures.py`:

- `math-formulae.pdf`: one A4 page of real equations typeset with matplotlib's mathtext (matplotlib
  3.10.8). DejaVu Sans is subsetted and embedded as Type 42 (Bitstream Vera licence).
- `cjk.pdf`: Chinese and Japanese paragraphs. Droid Sans Fallback is subsetted and embedded as Type 42
  (Apache-2.0). The font covers CJK only, so the page's own footnote is set in DejaVu.
- `large-400-pages.pdf`: 400 A4 pages, each with text and a vector figure; DejaVu Sans embedded.

The fonts' notices are in `FONT-NOTICES.txt`. Regenerating needs matplotlib and the two system fonts; the
script is documentation and is not run by the build or the gate.

## Edited for the outline test

`bookmarks.pdf` is the PDFium resource with one same-length edit: the `Open Middle Descendant`
bookmark's `/Dest` points at page object `4 0 R` instead of `3 0 R`, so it lands on page 2. The xref
offsets are unchanged and the hayro baseline still records `ok`; the change lets the XTEST prove a
real page jump instead of clicking a bookmark for the page already on screen.
