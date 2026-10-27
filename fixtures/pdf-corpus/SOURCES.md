# PDF test corpus

241 small PDFs (each 20 KB or less) from PDFium's own test resources: rendering, annotations, bookmarks,
damaged and unusual files. Several are deliberately broken, so the right result for them is a clear error.

- Source: https://github.com/chromium/pdfium, commit `a84323421e94f484faca52dd9d027934eba42ab8`, folder `testing/resources/`
- Licence: BSD-3-Clause, The PDFium Authors (`PDFIUM-LICENSE.txt`)
- `scanned-phototest.pdf` is made here: the OCR image `phototest.png` as the only content of a one-page PDF, to stand
  for a scanned document.
- Used by `crates/pdf-core/tests/hayro_corpus.rs` (needs `--features hayro`): every file opens and renders or fails
  with a stated reason, never a panic, and `baseline.txt` records the outcome of each (REQ-PDF-1, REQ-PDF-2).
