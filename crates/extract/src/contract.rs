//! The `extract` interface contract (task G0-5; REQ-OCR-1 to REQ-OCR-4, D7, D8). A compiling
//! sketch; prose and rationale are in `docs/code_documentation/interfaces/extract.md`.
//!
//! `extract` turns PDFs and images into text for the `extracted` search field (6.3, 6.9). It does
//! not decode images, render PDF pages or recognize text itself: those are **backends** handed in at
//! creation (`OcrEngine`, `PdfReader`, `ImageDecoder`, `FileSource`), so the engines are
//! interchangeable (REQ-OCR-2) and the queue, the cache and the failure rules are testable with
//! fakes. `extract` depends only on `vault-core` (section 4.2) and so cannot use `pdf-core` or
//! `media`; the application wires their implementations in as backends.
//!
//! The API is synchronous plus job handles (4.3): `enqueue` returns at once, `run_next` runs one job
//! on the calling thread. The application drives it from a low-priority worker.

use std::path::PathBuf;
use std::sync::Arc;

use regolith_markdown_vault_core::VaultPath;

/// Why an extraction step failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtractError {
    /// OCR is switched off (the default) or no language is chosen (REQ-OCR-3).
    Disabled,
    /// The file could not be read.
    Io(String),
    /// The file is damaged or of a kind no backend handles.
    Unsupported(String),
    /// The engine failed on this input.
    Engine(String),
    /// The job was cancelled.
    Cancelled,
}

/// An image ready for recognition: 8-bit grayscale, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height` gray values.
    pub gray: Vec<u8>,
}

/// A text recognition engine (REQ-OCR-2). Implementations: `ocrs` first, Tesseract as the fallback
/// (D7, D8). Release scope is Latin-script languages.
pub trait OcrEngine: Send + Sync {
    /// A short stable name such as `ocrs`. Part of the cache key, so changing engine re-runs work.
    fn name(&self) -> String;

    /// The languages it can recognize, as BCP-47 primary tags (`en`, `fr`, `de`).
    fn languages(&self) -> Vec<String>;

    /// Recognize the text in `image` for `languages`.
    fn recognize(&self, image: &OcrImage, languages: &[String]) -> Result<String, ExtractError>;
}

/// Reads PDFs (a backend; `pdf-core` provides the real one in the application).
pub trait PdfReader: Send + Sync {
    /// A short stable name for the backend (for example `pdfium`). Part of the cache key, so
    /// changing backend re-runs the work, as with the OCR engine's name.
    fn name(&self) -> String;

    /// The text layer, one string per page. A scanned page gives an empty string.
    fn text_layer(&self, pdf: &[u8]) -> Result<Vec<String>, ExtractError>;

    /// Render one page (0-based) at about `dpi` as grayscale, for OCR.
    fn render_page(&self, pdf: &[u8], page: usize, dpi: u32) -> Result<OcrImage, ExtractError>;
}

/// Decodes image files (a backend; `media` provides the real one in the application).
pub trait ImageDecoder: Send + Sync {
    /// Decode PNG, JPEG or JPEG XL bytes to grayscale. Every other raster format (WebP, GIF, BMP,
    /// AVIF) and SVG is `Unsupported` per file: the `media` crate has no raster decoder for them
    /// (Media-8 decision 6).
    fn decode(&self, bytes: &[u8]) -> Result<OcrImage, ExtractError>;
}

/// Reads vault files (a backend; the application adapts the vault).
pub trait FileSource: Send + Sync {
    /// The exact bytes of a file.
    fn read(&self, path: &VaultPath) -> Result<Vec<u8>, ExtractError>;
}

/// The backends of one extractor.
#[derive(Clone)]
pub struct Backends {
    /// Text recognition.
    pub ocr: Arc<dyn OcrEngine>,
    /// PDF reading.
    pub pdf: Arc<dyn PdfReader>,
    /// Image decoding.
    pub images: Arc<dyn ImageDecoder>,
    /// File access.
    pub files: Arc<dyn FileSource>,
}

/// The default on-disk extract-cache size cap (Media 2, owner decision 2026-12-11: a user
/// setting, 200 MB to start). The application exposes it as `extract.cache_max_mb`; `0` in
/// `ExtractOptions::cache_max_bytes` means unbounded.
pub const DEFAULT_CACHE_MAX_BYTES: u64 = 200 * 1024 * 1024;

/// Settings (REQ-OCR-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractOptions {
    /// OCR on or off. **Off by default** until the user opts in and picks languages. The cheap text
    /// layer of a PDF is read either way `[A]`.
    pub ocr_enabled: bool,
    /// The languages to recognize (BCP-47 primary tags). Empty means OCR does not run.
    pub languages: Vec<String>,
    /// How many jobs the application may run at once. The queue itself runs one per `run_next`.
    pub concurrency: usize,
    /// Where results are cached by content hash (`.regolith/cache/extract`). `None` keeps the cache
    /// in memory and writes nothing (REQ-OCR-1).
    pub cache_dir: Option<PathBuf>,
    /// Resolution for rendering scanned PDF pages. Default 200.
    pub render_dpi: u32,
    /// Largest total size of the cache files in `cache_dir`, in bytes (Media 2). At
    /// construction, entries older than the cap allows are evicted oldest-first. `0` means
    /// unbounded. Default 200 MB (`DEFAULT_CACHE_MAX_BYTES`).
    pub cache_max_bytes: u64,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        ExtractOptions {
            ocr_enabled: false,
            languages: Vec::new(),
            concurrency: 1,
            cache_dir: None,
            render_dpi: 200,
            cache_max_bytes: DEFAULT_CACHE_MAX_BYTES,
        }
    }
}

/// What kind of file a job reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// A PDF.
    Pdf,
    /// A raster image.
    Image,
}

/// Queue priority (REQ-OCR-3): files the user opened first, then the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Everything else.
    Background,
    /// A file the user opened.
    Opened,
}

/// A job handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JobId(pub u64);

/// Where a result came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// The PDF's own text layer.
    TextLayer,
    /// Recognized by the OCR engine.
    Ocr,
    /// Taken from the cache: no work was done (REQ-OCR-1).
    Cache,
}

/// Why a job did nothing and is not a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The file needs OCR and OCR is off or has no language (REQ-OCR-3).
    OcrDisabled,
    /// The backend this kind needs is not available at all (e.g. the PDF library is
    /// missing on this install): a supported configuration, not a per-file failure.
    BackendUnavailable,
}

/// How a job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    /// Text was produced (possibly empty).
    Done(TextSource),
    /// Nothing to do.
    Skipped(SkipReason),
    /// It failed; the rest of the queue is unaffected (REQ-OCR-4).
    Failed(ExtractError),
    /// It was cancelled before it ran.
    Cancelled,
}

/// An event from running one job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobEvent {
    /// The job.
    pub id: JobId,
    /// Its file.
    pub path: VaultPath,
    /// How it ended.
    pub outcome: JobOutcome,
}

/// Progress for the status service (REQ-OCR-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Progress {
    /// Waiting.
    pub queued: usize,
    /// Finished with text.
    pub done: usize,
    /// Finished from the cache.
    pub from_cache: usize,
    /// Skipped.
    pub skipped: usize,
    /// Failed.
    pub failed: usize,
    /// Cancelled.
    pub cancelled: usize,
    /// The queue is paused.
    pub paused: bool,
}

/// The extraction queue and cache. `Send` so an owner can hold one behind a mutex inside a
/// `Send + Sync` source: the methods take `&mut self`, so interior mutability is the owner's.
pub trait Extractor: Send {
    /// Add a job. Enqueuing a path that already waits only raises its priority. Returns at once.
    fn enqueue(&mut self, path: &VaultPath, kind: SourceKind, priority: Priority) -> JobId;

    /// Raise a queued file to `Opened` because the user opened it (REQ-OCR-3).
    fn prioritize(&mut self, path: &VaultPath);

    /// Run the next job on this thread and report it. Jobs run by priority, then in the order they
    /// were enqueued. `None` when the queue is empty or paused.
    fn run_next(&mut self) -> Option<JobEvent>;

    /// Run up to `ExtractOptions::concurrency` of the highest priority jobs at once (REQ-OCR-3). Returns their
    /// events, cancelled jobs included; empty when paused or when nothing is queued. The default runs one job.
    fn run_batch(&mut self) -> Vec<JobEvent> {
        self.run_next().into_iter().collect()
    }

    /// Stop starting jobs. A running job finishes.
    fn pause(&mut self);

    /// Start again.
    fn resume(&mut self);

    /// Cancel one queued job. `run_next` reports it as `Cancelled`, in queue order, without doing any
    /// work; `progress` counts it as cancelled at once.
    fn cancel(&mut self, id: JobId);

    /// Cancel every queued job.
    fn cancel_all(&mut self);

    /// Counts for the progress display.
    fn progress(&self) -> Progress;

    /// The text last produced for `path`, from this run or from the cache.
    fn text(&self, path: &VaultPath) -> Option<String>;
}

/// Create an extractor. Writes nothing until a job completes, and then only inside `cache_dir`.
pub fn new_extractor(
    options: ExtractOptions,
    backends: Backends,
) -> Result<Box<dyn Extractor>, ExtractError> {
    crate::queue::create(options, backends)
}

/// Word recall of `actual` against `expected`: the share of the words of `expected` that occur in
/// `actual`, case-folded, in `[0, 1]`. 1.0 when `expected` has no words. The metric of the OCR
/// acceptance criterion (fixture recall threshold). Pure.
pub fn word_recall(expected: &str, actual: &str) -> f64 {
    let words =
        |s: &str| -> Vec<String> { s.split_whitespace().map(|w| w.to_lowercase()).collect() };
    let want = words(expected);
    if want.is_empty() {
        return 1.0;
    }
    let mut have = words(actual);
    let mut hit = 0usize;
    for w in &want {
        if let Some(i) = have.iter().position(|h| h == w) {
            have.swap_remove(i);
            hit += 1;
        }
    }
    hit as f64 / want.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_is_off_by_default() {
        let o = ExtractOptions::default();
        assert!(!o.ocr_enabled && o.languages.is_empty());
        assert_eq!(o.concurrency, 1);
    }

    #[test]
    fn opened_files_sort_above_background() {
        assert!(Priority::Opened > Priority::Background);
    }

    #[test]
    fn recall_counts_words_once_and_ignores_case() {
        assert_eq!(word_recall("the cat sat", "The CAT sat down"), 1.0);
        assert_eq!(word_recall("the the cat", "the cat"), 2.0 / 3.0);
        assert_eq!(word_recall("", "anything"), 1.0);
        assert_eq!(word_recall("alpha beta", ""), 0.0);
    }
}
