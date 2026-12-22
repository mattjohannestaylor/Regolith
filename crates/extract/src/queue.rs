//! The extraction queue and its content-hash cache (REQ-OCR-1 to REQ-OCR-4).
//!
//! A job reads from a snapshot of the queue's settings and cache (`Shared`) and returns what it produced
//! (`Finished`). Only the queue writes its own state. That is what lets `run_batch` run several jobs at once
//! (REQ-OCR-3, configurable concurrency) without locks: a worker never touches the queue.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use regolith_markdown_vault_core::VaultPath;

use crate::contract::{
    Backends, ExtractError, ExtractOptions, Extractor, JobEvent, JobId, JobOutcome, Priority,
    Progress, SkipReason, SourceKind, TextSource,
};

struct Job {
    id: JobId,
    path: VaultPath,
    kind: SourceKind,
    priority: Priority,
    seq: u64,
    cancelled: bool,
    /// D358: the path's generation when this job was queued or superseded. A job that finishes
    /// after a newer enqueue for the same path must not publish its older text.
    generation: u64,
}

pub(crate) struct Queue {
    options: ExtractOptions,
    backends: Backends,
    jobs: Vec<Job>,
    next_id: u64,
    next_seq: u64,
    paused: bool,
    progress: Progress,
    texts: HashMap<VaultPath, String>,
    memory_cache: HashMap<String, String>,
    /// Latest enqueue generation per path (D358).
    generations: HashMap<VaultPath, u64>,
    next_generation: u64,
}

/// What a job may read, copied out of the queue so that workers can run without it.
struct Shared {
    options: ExtractOptions,
    backends: Backends,
    memory: HashMap<String, String>,
}

/// The result of one job: its outcome, the text it produced (when it produced one), and a cache entry the queue
/// should keep in memory (when there is no cache folder).
struct Finished {
    outcome: JobOutcome,
    text: Option<String>,
    memory_entry: Option<(String, String)>,
}

/// Evict oldest cache files until the directory is within `cap` bytes (Media 2). Best-effort:
/// an unreadable directory or a failed removal is tolerated (a job whose entry vanished simply
/// recomputes; one that could not be deleted is retried next construction). Runs at queue
/// construction — once per vault open in production wiring.
fn prune_cache(dir: &Path, cap: u64) {
    // Never through a link: it would delete files the cache did not write (D360).
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let ours = entry
            .path()
            .extension()
            .is_some_and(|e| e == "txt" || e == "tmp");
        if !meta.is_file() || !ours {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((modified, meta.len(), entry.path()));
    }
    let mut remaining: u64 = files.iter().map(|f| f.1).sum();
    if remaining <= cap {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, size, path) in files {
        if remaining <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            remaining -= size;
        }
    }
}

pub(crate) fn create(
    options: ExtractOptions,
    backends: Backends,
) -> Result<Box<dyn Extractor>, ExtractError> {
    if options.cache_max_bytes > 0
        && let Some(dir) = &options.cache_dir
    {
        prune_cache(dir, options.cache_max_bytes);
    }
    Ok(Box::new(Queue {
        options,
        backends,
        jobs: Vec::new(),
        next_id: 1,
        next_seq: 0,
        paused: false,
        progress: Progress::default(),
        texts: HashMap::new(),
        memory_cache: HashMap::new(),
        generations: HashMap::new(),
        next_generation: 1,
    }))
}

fn fnv(bytes: &[u8], basis: u64) -> u64 {
    let mut h = basis;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The cache entry format version, part of every cache key. Bump it when the entry format
/// changes, so old files are orphaned rather than misread; they are derived data, and the
/// index reconcile refreshes its own copy when the key changes.
pub(crate) const CACHE_FORMAT: &str = "extract-v1";

/// A 128-bit content digest, as hex.
pub(crate) fn digest(parts: &[&[u8]]) -> String {
    let (mut a, mut b) = (0xcbf2_9ce4_8422_2325u64, 0x84222325_cbf29ce4u64);
    for p in parts {
        a = fnv(p, a);
        b = fnv(p, b);
        a = fnv(&[0xff], a);
        b = fnv(&[0xfe], b);
    }
    format!("{a:016x}{b:016x}")
}

fn ocr_active(options: &ExtractOptions) -> bool {
    options.ocr_enabled && !options.languages.is_empty()
}

fn cache_file(options: &ExtractOptions, key: &str) -> Option<PathBuf> {
    options
        .cache_dir
        .as_ref()
        .map(|d| d.join(format!("{key}.txt")))
}

fn cache_get(shared: &Shared, key: &str) -> Option<String> {
    if let Some(t) = shared.memory.get(key) {
        return Some(t.clone());
    }
    let file = cache_file(&shared.options, key)?;
    std::fs::read_to_string(file).ok()
}

/// A counter so that two workers writing the same key never share a temporary file name.
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Store a result on disk when there is a cache folder, atomically: write a temporary file, then rename it.
/// Without a cache folder the entry is returned, to be kept in memory by the queue.
fn cache_put(options: &ExtractOptions, key: &str, text: &str) -> Option<(String, String)> {
    let Some(file) = cache_file(options, key) else {
        return Some((key.to_string(), text.to_string()));
    };
    if let Some(dir) = file.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{key}.{n}.tmp"));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
    None
}

fn engine_key(
    options: &ExtractOptions,
    backends: &Backends,
    bytes: &[u8],
    kind: SourceKind,
) -> String {
    let langs = options.languages.join(",");
    let engine = backends.ocr.name();
    let pdf = backends.pdf.name();
    let flags = format!("{kind:?}:{}:{}", ocr_active(options), options.render_dpi);
    digest(&[
        bytes,
        CACHE_FORMAT.as_bytes(),
        engine.as_bytes(),
        pdf.as_bytes(),
        langs.as_bytes(),
        flags.as_bytes(),
    ])
}

/// Run one job against a snapshot. Reads and recognizes; writes only the cache file, and only through an atomic
/// rename, so it is safe to call from several threads at once.
fn process(shared: &Shared, job: &Job) -> Finished {
    let fail = |outcome: JobOutcome| Finished {
        outcome,
        text: None,
        memory_entry: None,
    };
    let options = &shared.options;
    let backends = &shared.backends;
    if job.kind == SourceKind::Image && !ocr_active(options) {
        return fail(JobOutcome::Skipped(SkipReason::OcrDisabled));
    }
    // A missing PDF library is a supported configuration, not a per-file failure:
    // skip quietly instead of failing every PDF at every vault open (D352 review m1).
    if job.kind == SourceKind::Pdf && backends.pdf.name() == "pdfium-unavailable" {
        return fail(JobOutcome::Skipped(SkipReason::BackendUnavailable));
    }
    let bytes = match backends.files.read(&job.path) {
        Ok(b) => b,
        Err(e) => return fail(JobOutcome::Failed(e)),
    };
    let key = engine_key(options, backends, &bytes, job.kind);
    if let Some(text) = cache_get(shared, &key) {
        return Finished {
            outcome: JobOutcome::Done(TextSource::Cache),
            text: Some(text),
            memory_entry: None,
        };
    }
    let langs = options.languages.clone();
    let result: Result<(String, TextSource), ExtractError> = match job.kind {
        SourceKind::Image => backends
            .images
            .decode(&bytes)
            .and_then(|img| backends.ocr.recognize(&img, &langs))
            .map(|t| (t, TextSource::Ocr)),
        SourceKind::Pdf => (|| {
            let layer = backends.pdf.text_layer(&bytes)?;
            let mut used_ocr = false;
            let mut pages: Vec<String> = Vec::with_capacity(layer.len());
            for (i, text) in layer.into_iter().enumerate() {
                if text.trim().is_empty() && ocr_active(options) {
                    let img = backends.pdf.render_page(&bytes, i, options.render_dpi)?;
                    pages.push(backends.ocr.recognize(&img, &langs)?);
                    used_ocr = true;
                } else {
                    pages.push(text);
                }
            }
            Ok((
                pages.join("\n"),
                if used_ocr {
                    TextSource::Ocr
                } else {
                    TextSource::TextLayer
                },
            ))
        })(),
    };
    match result {
        Ok((text, source)) => {
            let memory_entry = cache_put(options, &key, &text);
            Finished {
                outcome: JobOutcome::Done(source),
                text: Some(text),
                memory_entry,
            }
        }
        Err(e) => fail(JobOutcome::Failed(e)),
    }
}

impl Queue {
    fn shared(&self) -> Shared {
        Shared {
            options: self.options.clone(),
            backends: self.backends.clone(),
            memory: self.memory_cache.clone(),
        }
    }

    /// Remove and return the job that runs next: the highest priority, then the one queued first.
    fn take_next(&mut self) -> Option<Job> {
        let at = self
            .jobs
            .iter()
            .enumerate()
            .min_by_key(|(_, j)| (std::cmp::Reverse(j.priority), j.seq))
            .map(|(i, _)| i)?;
        Some(self.jobs.remove(at))
    }

    /// Record a finished job: its text, its memory cache entry and the progress counts. Returns the outcome.
    /// A result from a superseded generation is not published as the path's text (D358).
    fn apply(&mut self, job: &Job, finished: Finished) -> JobOutcome {
        if let Some((key, text)) = finished.memory_entry {
            self.memory_cache.insert(key, text);
        }
        let done = matches!(finished.outcome, JobOutcome::Done(_));
        let current = self.generations.get(&job.path).copied() == Some(job.generation);
        if let (true, true, Some(text)) = (done, current, finished.text) {
            self.texts.insert(job.path.clone(), text);
        }
        match &finished.outcome {
            JobOutcome::Done(TextSource::Cache) => self.progress.from_cache += 1,
            JobOutcome::Done(_) => self.progress.done += 1,
            JobOutcome::Skipped(_) => self.progress.skipped += 1,
            JobOutcome::Failed(_) => self.progress.failed += 1,
            JobOutcome::Cancelled => {}
        }
        finished.outcome
    }
}

impl Extractor for Queue {
    fn enqueue(&mut self, path: &VaultPath, kind: SourceKind, priority: Priority) -> JobId {
        // D358: a new enqueue means the caller saw a new file version. Drop the old text right
        // away and advance the path's generation so an in-flight older job cannot publish it.
        let generation = self.next_generation;
        self.next_generation += 1;
        self.generations.insert(path.clone(), generation);
        self.texts.remove(path);
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|j| &j.path == path && !j.cancelled)
        {
            job.priority = job.priority.max(priority);
            job.generation = generation;
            return job.id;
        }
        let id = JobId(self.next_id);
        self.next_id += 1;
        let seq = self.next_seq;
        self.next_seq += 1;
        self.jobs.push(Job {
            id,
            path: path.clone(),
            kind,
            priority,
            seq,
            cancelled: false,
            generation,
        });
        self.progress.queued += 1;
        id
    }

    fn prioritize(&mut self, path: &VaultPath) {
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| &j.path == path && !j.cancelled)
        {
            job.priority = Priority::Opened;
        }
    }

    fn run_next(&mut self) -> Option<JobEvent> {
        if self.paused {
            return None;
        }
        let job = self.take_next()?;
        let outcome = if job.cancelled {
            JobOutcome::Cancelled
        } else {
            self.progress.queued -= 1;
            let shared = self.shared();
            // A panicking backend is a failed job, as in `run_batch`; it must not unwind
            // through the caller and take the driving thread with it.
            let finished =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process(&shared, &job)))
                    .unwrap_or_else(|_| Finished {
                        outcome: JobOutcome::Failed(ExtractError::Engine(
                            "extraction failed unexpectedly".to_string(),
                        )),
                        text: None,
                        memory_entry: None,
                    });
            self.apply(&job, finished)
        };
        Some(JobEvent {
            id: job.id,
            path: job.path,
            outcome,
        })
    }

    fn run_batch(&mut self) -> Vec<JobEvent> {
        if self.paused {
            return Vec::new();
        }
        let slots = self.options.concurrency.max(1);
        let mut events = Vec::new();
        let mut picked: Vec<Job> = Vec::new();
        while picked.len() < slots {
            let Some(job) = self.take_next() else { break };
            if job.cancelled {
                events.push(JobEvent {
                    id: job.id,
                    path: job.path,
                    outcome: JobOutcome::Cancelled,
                });
                continue;
            }
            self.progress.queued -= 1;
            picked.push(job);
        }
        if picked.is_empty() {
            return events;
        }
        let shared = self.shared();
        let finished: Vec<Finished> = std::thread::scope(|scope| {
            let handles: Vec<_> = picked
                .iter()
                .map(|job| {
                    let shared = &shared;
                    scope.spawn(move || process(shared, job))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join().unwrap_or_else(|_| Finished {
                        outcome: JobOutcome::Failed(ExtractError::Engine(
                            "extraction failed unexpectedly".to_string(),
                        )),
                        text: None,
                        memory_entry: None,
                    })
                })
                .collect()
        });
        for (job, done) in picked.into_iter().zip(finished) {
            let outcome = self.apply(&job, done);
            events.push(JobEvent {
                id: job.id,
                path: job.path,
                outcome,
            });
        }
        events
    }

    fn pause(&mut self) {
        self.paused = true;
        self.progress.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.progress.paused = false;
    }

    fn cancel(&mut self, id: JobId) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id && !j.cancelled) {
            job.cancelled = true;
            self.progress.queued -= 1;
            self.progress.cancelled += 1;
        }
    }

    fn cancel_all(&mut self) {
        for job in self.jobs.iter_mut().filter(|j| !j.cancelled) {
            job.cancelled = true;
            self.progress.queued -= 1;
            self.progress.cancelled += 1;
        }
    }

    fn progress(&self) -> Progress {
        self.progress
    }

    fn text(&self, path: &VaultPath) -> Option<String> {
        self.texts.get(path).cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::contract::{FileSource, ImageDecoder, OcrEngine, OcrImage, PdfReader};

    use super::*;

    #[test]
    fn digests_depend_on_every_part() {
        assert_ne!(digest(&[b"a", b"bc"]), digest(&[b"ab", b"c"]));
        assert_eq!(digest(&[b"x"]), digest(&[b"x"]));
    }

    struct FakeOcr(&'static str);

    impl OcrEngine for FakeOcr {
        fn name(&self) -> String {
            self.0.to_string()
        }
        fn languages(&self) -> Vec<String> {
            vec!["en".to_string()]
        }
        fn recognize(
            &self,
            _image: &OcrImage,
            _languages: &[String],
        ) -> Result<String, ExtractError> {
            Ok(String::new())
        }
    }

    struct FakePdf(&'static str);

    impl PdfReader for FakePdf {
        fn name(&self) -> String {
            self.0.to_string()
        }
        fn text_layer(&self, _pdf: &[u8]) -> Result<Vec<String>, ExtractError> {
            Ok(Vec::new())
        }
        fn render_page(
            &self,
            _pdf: &[u8],
            _page: usize,
            _dpi: u32,
        ) -> Result<OcrImage, ExtractError> {
            Err(ExtractError::Unsupported("unused".to_string()))
        }
    }

    struct FakeImages;

    impl ImageDecoder for FakeImages {
        fn decode(&self, _bytes: &[u8]) -> Result<OcrImage, ExtractError> {
            Err(ExtractError::Unsupported("unused".to_string()))
        }
    }

    struct FakeFiles;

    impl FileSource for FakeFiles {
        fn read(&self, _path: &VaultPath) -> Result<Vec<u8>, ExtractError> {
            Err(ExtractError::Io("unused".to_string()))
        }
    }

    fn fake_backends(pdf_name: &'static str) -> Backends {
        Backends {
            ocr: Arc::new(FakeOcr("fake-ocr")),
            pdf: Arc::new(FakePdf(pdf_name)),
            images: Arc::new(FakeImages),
            files: Arc::new(FakeFiles),
        }
    }

    #[test]
    fn cache_keys_carry_the_format_and_pdf_backend_segments() {
        let options = ExtractOptions::default();
        let backends = fake_backends("fake-pdfium");
        let key = engine_key(&options, &backends, b"bytes", SourceKind::Pdf);
        // Default options: OCR inactive, no languages, 200 dpi. The format segment is part of
        // the digest, so a format bump orphans old entries instead of misreading them.
        let expected = digest(&[
            b"bytes",
            CACHE_FORMAT.as_bytes(),
            b"fake-ocr",
            b"fake-pdfium",
            b"",
            b"Pdf:false:200",
        ]);
        assert_eq!(key, expected);
        let other = fake_backends("other-pdf");
        assert_ne!(
            engine_key(&options, &other, b"bytes", SourceKind::Pdf),
            key,
            "a different PDF backend is a different key"
        );
    }
}
