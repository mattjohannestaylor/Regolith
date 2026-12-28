# extract contract

Requirements: REQ-OCR-1 to 4, D7, D8. Code: `crates/extract/src/contract.rs`.
Tests: `crates/extract/tests/acceptance.rs` (with fake backends).

## What it is

Turns PDFs and images into text for the `extracted` search field. It does not decode, render or
recognize anything itself: `OcrEngine`, `PdfReader`, `ImageDecoder` and `FileSource` are **backends**
handed in at creation, so engines are interchangeable (REQ-OCR-2) and the queue, the cache and the
failure rules are testable with fakes. `extract` depends only on `vault-core`, so the application wires
`pdf-core` and `media` in as backends. The API is synchronous plus job handles: `enqueue` returns at
once, `run_next` runs one job on the calling thread; the application drives it from a low-priority worker.

## Decisions `[A]`

- **OCR is off until the user opts in and picks a language** (REQ-OCR-3); a job that needs OCR is then
  `Skipped(OcrDisabled)`. **A PDF's own text layer is read either way**, because it costs almost nothing.
- Pages of a PDF are joined with a line feed. Mixed PDFs use the text layer for typed pages and OCR for scanned ones.
- **The cache is keyed by content hash, and the engine name is part of the key**, so a different engine
  redoes the work. The key also carries the cache-format version (`extract-v1`), the PDF backend's name
  and a digest of the OCR model files, so an engine or model upgrade redoes the work instead of serving
  stale text. The cache lives in the caller's `cache_dir` (the application passes
  `<Data>/Cache/vault-caches/<key>/extract`; the CLI uses `.regolith/cache/extract`); without one,
  nothing is written.
  Image extraction covers PNG, JPEG and JPEG XL; WebP, GIF, BMP, AVIF and SVG are unsupported per file.
- **Order**: opened files first, then the rest, in order of enqueueing. Cancelled jobs are reported by
  `run_next` in queue order without doing any work.
- **Failures are per file** (REQ-OCR-4): a damaged image or PDF, or a missing file, fails alone.
- Release scope is Latin-script languages (D8); `word_recall` is the metric for the fixture threshold.

## What the tests exercise

Text layer without OCR; scanned pages and images through OCR; cache hit across a restart under another
name; engine swap; opt-in rules; priority; pause, resume, cancel and progress; failure isolation.

## Not covered

Recall of real fixtures against real engines (including accented French and German, the open question
of REQ-OCR-2) and the CPU budget: pending, they need the engines and a benchmark.
