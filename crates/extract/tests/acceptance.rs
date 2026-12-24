//! Acceptance tests for `extract` (task G0-6), written from the specification: REQ-OCR-1 to 4.
//!
//! The tests use fake backends (a fake engine, PDF reader, image decoder and file source defined
//! below), so they test the queue, the cache and the failure rules and not any real engine.
//! `new_extractor` is `todo!()` until Gate 1 task B5, so every test fails until then and must pass
//! unedited afterwards. Recall of real fixtures against real engines (the other half of the
//! acceptance paragraph) waits for the engines and stays pending.
//!
//! Fake conventions: an image file's bytes are the text the fake engine "recognizes"; a PDF is
//! `PDF:` followed by pages separated by `|`, and a page starting with `SCAN:` has no text layer
//! and renders to an image holding the rest as its text. `[A]` pages of a PDF are joined with a
//! line feed.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use regolith_markdown_extract::{
    Backends, ExtractError, ExtractOptions, Extractor, FileSource, ImageDecoder, JobEvent,
    JobOutcome, OcrEngine, OcrImage, PdfReader, Priority, SkipReason, SourceKind, TextSource,
    new_extractor,
};
use regolith_markdown_testkit::tempdir::TempDir;
use regolith_markdown_vault_core::VaultPath;

struct FakeOcr {
    name: &'static str,
    calls: Arc<AtomicUsize>,
    upper: bool,
}

impl OcrEngine for FakeOcr {
    fn name(&self) -> String {
        self.name.to_string()
    }
    fn languages(&self) -> Vec<String> {
        vec!["en".to_string(), "fr".to_string()]
    }
    fn recognize(&self, image: &OcrImage, _languages: &[String]) -> Result<String, ExtractError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let text = String::from_utf8_lossy(&image.gray).to_string();
        Ok(if self.upper {
            text.to_uppercase()
        } else {
            text
        })
    }
}

struct FakePdf;

fn pages(pdf: &[u8]) -> Result<Vec<&[u8]>, ExtractError> {
    match pdf.strip_prefix(b"PDF:") {
        Some(body) => Ok(body.split(|b| *b == b'|').collect()),
        None => Err(ExtractError::Unsupported("not a PDF".to_string())),
    }
}

impl PdfReader for FakePdf {
    fn name(&self) -> String {
        "fake-pdf".to_string()
    }
    fn text_layer(&self, pdf: &[u8]) -> Result<Vec<String>, ExtractError> {
        Ok(pages(pdf)?
            .into_iter()
            .map(|p| {
                if p.starts_with(b"SCAN:") {
                    String::new()
                } else {
                    String::from_utf8_lossy(p).to_string()
                }
            })
            .collect())
    }
    fn render_page(&self, pdf: &[u8], page: usize, _dpi: u32) -> Result<OcrImage, ExtractError> {
        let all = pages(pdf)?;
        let text = all
            .get(page)
            .and_then(|p| p.strip_prefix(b"SCAN:"))
            .ok_or_else(|| ExtractError::Unsupported("no such scanned page".to_string()))?;
        Ok(OcrImage {
            width: text.len() as u32,
            height: 1,
            gray: text.to_vec(),
        })
    }
}

struct FakeImages;

impl ImageDecoder for FakeImages {
    fn decode(&self, bytes: &[u8]) -> Result<OcrImage, ExtractError> {
        if bytes == b"BROKEN" {
            return Err(ExtractError::Unsupported("damaged image".to_string()));
        }
        Ok(OcrImage {
            width: bytes.len() as u32,
            height: 1,
            gray: bytes.to_vec(),
        })
    }
}

struct Files(HashMap<String, Vec<u8>>);

impl FileSource for Files {
    fn read(&self, path: &VaultPath) -> Result<Vec<u8>, ExtractError> {
        self.0
            .get(path.as_str())
            .cloned()
            .ok_or_else(|| ExtractError::Io(format!("{} is missing", path.as_str())))
    }
}

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a valid vault path")
}

fn backends(
    files: &[(&str, &[u8])],
    name: &'static str,
    upper: bool,
) -> (Backends, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let map = files
        .iter()
        .map(|(p, b)| (p.to_string(), b.to_vec()))
        .collect();
    let b = Backends {
        ocr: Arc::new(FakeOcr {
            name,
            calls: calls.clone(),
            upper,
        }),
        pdf: Arc::new(FakePdf),
        images: Arc::new(FakeImages),
        files: Arc::new(Files(map)),
    };
    (b, calls)
}

fn on() -> ExtractOptions {
    ExtractOptions {
        ocr_enabled: true,
        languages: vec!["en".to_string()],
        ..ExtractOptions::default()
    }
}

fn run_all(x: &mut dyn Extractor) -> Vec<JobEvent> {
    let mut out = Vec::new();
    while let Some(ev) = x.run_next() {
        out.push(ev);
    }
    out
}

fn only(events: Vec<JobEvent>) -> JobEvent {
    assert_eq!(events.len(), 1, "{events:?}");
    events.into_iter().next().expect("one event")
}

#[test]
fn req_ocr_1_a_pdf_text_layer_is_read_without_ocr_even_when_ocr_is_off() {
    let (b, calls) = backends(&[("a.pdf", b"PDF:page one|page two")], "alpha", false);
    let mut x = new_extractor(ExtractOptions::default(), b).expect("extractor");
    x.enqueue(&vp("a.pdf"), SourceKind::Pdf, Priority::Background);
    assert_eq!(
        only(run_all(&mut *x)).outcome,
        JobOutcome::Done(TextSource::TextLayer)
    );
    assert_eq!(x.text(&vp("a.pdf")), Some("page one\npage two".to_string()));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the fast path never calls the engine"
    );
}

#[test]
fn req_ocr_1_scanned_pages_and_images_are_recognized() {
    let (b, calls) = backends(
        &[
            ("mixed.pdf", b"PDF:SCAN:hello scan|typed page"),
            ("pic.png", b"quick brown fox"),
        ],
        "alpha",
        false,
    );
    let mut x = new_extractor(on(), b).expect("extractor");
    x.enqueue(&vp("mixed.pdf"), SourceKind::Pdf, Priority::Background);
    x.enqueue(&vp("pic.png"), SourceKind::Image, Priority::Background);
    let events = run_all(&mut *x);
    assert!(
        events
            .iter()
            .all(|e| e.outcome == JobOutcome::Done(TextSource::Ocr)),
        "{events:?}"
    );
    assert_eq!(
        x.text(&vp("mixed.pdf")),
        Some("hello scan\ntyped page".to_string()),
        "OCR for the scanned page, the layer for the other"
    );
    assert_eq!(x.text(&vp("pic.png")), Some("quick brown fox".to_string()));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "one scanned page, one image"
    );
}

#[test]
fn req_ocr_1_results_are_cached_by_content_hash_and_a_hit_skips_the_work() {
    let cache = TempDir::new("extract-cache").expect("temp dir");
    let options = ExtractOptions {
        cache_dir: Some(cache.path().to_path_buf()),
        ..on()
    };
    let (b, calls) = backends(
        &[
            ("one.png", b"same words"),
            ("copy/two.png", b"same words"),
            ("three.png", b"other words"),
        ],
        "alpha",
        false,
    );
    let mut x = new_extractor(options.clone(), b).expect("extractor");
    x.enqueue(&vp("one.png"), SourceKind::Image, Priority::Background);
    assert_eq!(
        only(run_all(&mut *x)).outcome,
        JobOutcome::Done(TextSource::Ocr)
    );
    assert!(
        !cache.list().expect("list").is_empty(),
        "the result is stored in the cache directory"
    );
    // A new process, the same bytes under another name: a hit.
    let (b2, calls2) = backends(
        &[
            ("one.png", b"same words"),
            ("copy/two.png", b"same words"),
            ("three.png", b"other words"),
        ],
        "alpha",
        false,
    );
    let mut y = new_extractor(options, b2).expect("extractor");
    y.enqueue(&vp("copy/two.png"), SourceKind::Image, Priority::Background);
    assert_eq!(
        only(run_all(&mut *y)).outcome,
        JobOutcome::Done(TextSource::Cache),
        "keyed by content, not by name"
    );
    assert_eq!(y.text(&vp("copy/two.png")), Some("same words".to_string()));
    y.enqueue(&vp("three.png"), SourceKind::Image, Priority::Background);
    assert_eq!(
        only(run_all(&mut *y)).outcome,
        JobOutcome::Done(TextSource::Ocr),
        "changed content is new work"
    );
    assert_eq!(
        (calls.load(Ordering::SeqCst), calls2.load(Ordering::SeqCst)),
        (1, 1)
    );
}

#[test]
fn req_ocr_2_extract_cache_is_pruned_to_the_cap_oldest_first() {
    // Media 2: at construction the cache is evicted oldest-first down to the cap; cap 0 never prunes.
    let cache = TempDir::new("extract-prune").expect("temp dir");
    for (i, name) in ["a.txt", "b.txt", "c.txt"].iter().enumerate() {
        let path = cache.path().join(name);
        std::fs::write(&path, vec![b'x'; 100]).expect("seed cache entry");
        let modified = std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_secs(1_700_000_000 + i as u64 * 100);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open entry");
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .expect("set mtime");
    }
    let (b, _calls) = backends(&[], "alpha", false);
    let capped = ExtractOptions {
        cache_dir: Some(cache.path().to_path_buf()),
        cache_max_bytes: 150,
        ..on()
    };
    let _x = new_extractor(capped, b).expect("extractor");
    assert!(
        !cache.path().join("a.txt").exists(),
        "the oldest entry is evicted first"
    );
    assert!(
        !cache.path().join("b.txt").exists(),
        "eviction continues until within the cap"
    );
    assert!(
        cache.path().join("c.txt").exists(),
        "the newest entry survives"
    );

    std::fs::write(cache.path().join("a.txt"), vec![b'x'; 100]).expect("reseed");
    let (b, _calls) = backends(&[], "alpha", false);
    let uncapped = ExtractOptions {
        cache_dir: Some(cache.path().to_path_buf()),
        cache_max_bytes: 0,
        ..on()
    };
    let _y = new_extractor(uncapped, b).expect("extractor");
    assert!(
        cache.path().join("a.txt").exists(),
        "a zero cap never prunes"
    );
    assert!(cache.path().join("c.txt").exists());
}

#[test]
fn req_ocr_2_engines_are_interchangeable_and_a_different_engine_redoes_the_work() {
    let cache = TempDir::new("extract-cache").expect("temp dir");
    let options = ExtractOptions {
        cache_dir: Some(cache.path().to_path_buf()),
        ..on()
    };
    let (b1, _) = backends(&[("pic.png", b"some text")], "alpha", false);
    let mut x = new_extractor(options.clone(), b1).expect("extractor");
    x.enqueue(&vp("pic.png"), SourceKind::Image, Priority::Background);
    run_all(&mut *x);
    assert_eq!(x.text(&vp("pic.png")), Some("some text".to_string()));
    let (b2, calls) = backends(&[("pic.png", b"some text")], "beta", true);
    let mut y = new_extractor(options, b2).expect("extractor");
    y.enqueue(&vp("pic.png"), SourceKind::Image, Priority::Background);
    assert_eq!(
        only(run_all(&mut *y)).outcome,
        JobOutcome::Done(TextSource::Ocr),
        "[A] the engine name is part of the cache key"
    );
    assert_eq!(y.text(&vp("pic.png")), Some("SOME TEXT".to_string()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn req_ocr_3_ocr_is_off_until_the_user_opts_in_and_picks_a_language() {
    for (label, options, expected) in [
        (
            "default",
            ExtractOptions::default(),
            JobOutcome::Skipped(SkipReason::OcrDisabled),
        ),
        (
            "enabled without a language",
            ExtractOptions {
                ocr_enabled: true,
                ..ExtractOptions::default()
            },
            JobOutcome::Skipped(SkipReason::OcrDisabled),
        ),
        (
            "a language without opting in",
            ExtractOptions {
                languages: vec!["en".to_string()],
                ..ExtractOptions::default()
            },
            JobOutcome::Skipped(SkipReason::OcrDisabled),
        ),
        ("opted in", on(), JobOutcome::Done(TextSource::Ocr)),
    ] {
        let (b, calls) = backends(&[("pic.png", b"words")], "alpha", false);
        let mut x = new_extractor(options, b).expect("extractor");
        x.enqueue(&vp("pic.png"), SourceKind::Image, Priority::Background);
        assert_eq!(only(run_all(&mut *x)).outcome, expected, "{label}");
        let expected_calls = usize::from(label == "opted in");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            expected_calls,
            "{label}: the engine runs only when opted in"
        );
    }
}

#[test]
fn req_ocr_3_files_the_user_opened_run_first() {
    let files: Vec<(String, Vec<u8>)> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|n| (format!("{n}.png"), n.as_bytes().to_vec()))
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let (b, _) = backends(&refs, "alpha", false);
    let mut x = new_extractor(on(), b).expect("extractor");
    for n in ["a", "b", "c"] {
        x.enqueue(
            &vp(&format!("{n}.png")),
            SourceKind::Image,
            Priority::Background,
        );
    }
    x.prioritize(&vp("c.png"));
    let order: Vec<String> = run_all(&mut *x)
        .iter()
        .map(|e| e.path.as_str().to_string())
        .collect();
    assert_eq!(
        order,
        ["c.png", "a.png", "b.png"],
        "opened first, then the rest in order"
    );
    x.enqueue(&vp("d.png"), SourceKind::Image, Priority::Background);
    x.enqueue(&vp("e.png"), SourceKind::Image, Priority::Opened);
    let order: Vec<String> = run_all(&mut *x)
        .iter()
        .map(|e| e.path.as_str().to_string())
        .collect();
    assert_eq!(order, ["e.png", "d.png"]);
}

#[test]
fn req_ocr_3_the_queue_pauses_resumes_cancels_and_reports_progress() {
    let (b, calls) = backends(
        &[
            ("a.png", b"a"),
            ("b.png", b"b"),
            ("c.png", b"c"),
            ("d.png", b"d"),
            ("e.png", b"e"),
        ],
        "alpha",
        false,
    );
    let mut x = new_extractor(on(), b).expect("extractor");
    let ids: Vec<_> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|n| {
            x.enqueue(
                &vp(&format!("{n}.png")),
                SourceKind::Image,
                Priority::Background,
            )
        })
        .collect();
    assert_eq!(x.progress().queued, 5);
    x.pause();
    assert!(x.run_next().is_none(), "a paused queue starts nothing");
    assert!(x.progress().paused && x.progress().queued == 5);
    x.resume();
    assert_eq!(
        x.run_next().map(|e| e.outcome),
        Some(JobOutcome::Done(TextSource::Ocr))
    );
    x.cancel(ids[1]);
    assert_eq!(x.progress().cancelled, 1, "counted at once");
    let events = run_all_until(&mut *x, 2);
    assert_eq!(
        events[0].outcome,
        JobOutcome::Cancelled,
        "reported in queue order, without work"
    );
    assert_eq!(events[1].path, vp("c.png"));
    x.cancel_all();
    assert_eq!(
        run_all(&mut *x)
            .iter()
            .filter(|e| e.outcome == JobOutcome::Cancelled)
            .count(),
        2
    );
    assert!(x.run_next().is_none());
    let p = x.progress();
    assert_eq!((p.queued, p.done, p.cancelled), (0, 2, 3));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "cancelled jobs never reached the engine"
    );
}

fn run_all_until(x: &mut dyn Extractor, n: usize) -> Vec<JobEvent> {
    (0..n).filter_map(|_| x.run_next()).collect()
}

#[test]
fn req_ocr_4_a_failing_file_does_not_block_the_rest() {
    let (b, _) = backends(
        &[
            ("bad.png", b"BROKEN"),
            ("good.png", b"fine words"),
            ("bad.pdf", b"!!corrupt"),
        ],
        "alpha",
        false,
    );
    let mut x = new_extractor(on(), b).expect("extractor");
    x.enqueue(&vp("bad.png"), SourceKind::Image, Priority::Background);
    x.enqueue(&vp("good.png"), SourceKind::Image, Priority::Background);
    x.enqueue(&vp("bad.pdf"), SourceKind::Pdf, Priority::Background);
    x.enqueue(&vp("missing.png"), SourceKind::Image, Priority::Background);
    let events = run_all(&mut *x);
    assert!(
        matches!(
            events[0].outcome,
            JobOutcome::Failed(ExtractError::Unsupported(_))
        ),
        "{events:?}"
    );
    assert_eq!(
        events[1].outcome,
        JobOutcome::Done(TextSource::Ocr),
        "the good file after the bad one"
    );
    assert!(matches!(events[2].outcome, JobOutcome::Failed(_)));
    assert!(matches!(
        events[3].outcome,
        JobOutcome::Failed(ExtractError::Io(_))
    ));
    assert_eq!(x.text(&vp("bad.png")), None);
    assert_eq!(x.text(&vp("good.png")), Some("fine words".to_string()));
    let p = x.progress();
    assert_eq!((p.failed, p.done, p.queued), (3, 1, 0));
}

// ---- REQ-OCR-2: the ocrs engine (D90) ---------------------------------------------------------------

#[test]
fn req_ocr_2_missing_models_are_named_before_any_text_is_read() {
    // The loader checks the files first, so a user who has not put the models in place is told where they go.
    let missing = std::path::Path::new("/nonexistent/regolith-test/detection.rten");
    let err = match regolith_markdown_extract::OcrsEngine::load(missing, missing) {
        Ok(_) => panic!("loading without models must fail"),
        Err(e) => e,
    };
    match err {
        regolith_markdown_extract::ExtractError::Io(msg) => {
            assert!(msg.contains("detection model"), "names the model: {msg}");
            assert!(
                msg.contains("/nonexistent/regolith-test/detection.rten"),
                "names the path: {msg}"
            );
        }
        other => panic!("expected an Io error naming the file, got {other:?}"),
    }
}

/// The two OCR models: `REGOLITH_OCR_*` when set, otherwise the folder
/// `scripts/fetch_ocr_models.py` installs them into (`$XDG_STATE_HOME/regolith/Models` or
/// `~/.local/state/regolith/Models`). The app reads the same two places.
fn ocr_models() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    if let (Some(det), Some(rec)) = (
        std::env::var_os("REGOLITH_OCR_DET"),
        std::env::var_os("REGOLITH_OCR_REC"),
    ) {
        return Some((det.into(), rec.into()));
    }
    let state = match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::PathBuf::from(std::env::var_os("HOME")?)
            .join(".local")
            .join("state"),
    };
    let models = state.join("regolith").join("Models");
    let det = models.join("text-detection.onnx");
    let rec = models.join("text-recognition.onnx");
    (det.is_file() && rec.is_file()).then_some((det, rec))
}

#[test]
fn req_ocr_2_harness_reads_fixture_text_when_models_are_given() {
    // The models are 12 MB of CC-BY-SA data, so they are not in the repository:
    // `python3 scripts/fetch_ocr_models.py` installs them. Without them this test reports that it was
    // skipped, never that it passed.
    let Some((det, rec)) = ocr_models() else {
        println!(
            "REQ-OCR-2 harness skipped: install the models with `python3 scripts/fetch_ocr_models.py`"
        );
        return;
    };
    let engine = regolith_markdown_extract::OcrsEngine::load(
        std::path::Path::new(&det),
        std::path::Path::new(&rec),
    )
    .expect("the models load");
    // A high-contrast fixture with known text: check word recall, not an exact string (the recognizer's
    // punctuation and casing are not specified). The blank-image expectation was wrong for a neural engine:
    // it can produce a stray character on an empty page, which says nothing about recognition quality.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let gray = std::fs::read(root.join("fixtures/ocr/hello.gray")).expect("read the OCR fixture");
    assert_eq!(
        gray.len(),
        900 * 220,
        "the fixture is a 900x220 grayscale image"
    );
    let image = regolith_markdown_extract::OcrImage {
        width: 900,
        height: 220,
        gray,
    };
    let text =
        regolith_markdown_extract::OcrEngine::recognize(&engine, &image, &["en".to_string()])
            .expect("the fixture is recognized");
    println!("OCR fixture read: {text:?}");
    let recall = regolith_markdown_extract::word_recall("REGOLITH OCR TEST", &text);
    assert!(recall >= 0.66, "word recall {recall:.2} on {text:?}");
}

#[test]
fn req_ocr_2_ocrs_engine_name_carries_version_and_model_digest() {
    // Same NOT RUN rule as the harness test above: without the models there is no engine to name.
    let Some((det, rec)) = ocr_models() else {
        println!("REQ-OCR-2 engine-name check skipped: no OCR models installed");
        return;
    };
    let first = regolith_markdown_extract::OcrsEngine::load(
        std::path::Path::new(&det),
        std::path::Path::new(&rec),
    )
    .expect("the models load");
    let name = regolith_markdown_extract::OcrEngine::name(&first);
    assert!(
        name.contains("ocrs/0.13.1+rten/0.26.0+m"),
        "the name carries the pinned engine versions and a model digest: {name}"
    );
    let second = regolith_markdown_extract::OcrsEngine::load(
        std::path::Path::new(&det),
        std::path::Path::new(&rec),
    )
    .expect("the models load again");
    assert_eq!(
        regolith_markdown_extract::OcrEngine::name(&second),
        name,
        "the same model files give the same name"
    );
}

// ---- REQ-OCR-3: configurable concurrency (0.2.26) ---------------------------------------------------

/// An OCR engine that holds each call until `wanted` calls are in flight together, so a test can see that the
/// batch really runs them at the same time. It gives up after two seconds so a broken build cannot hang the test.
struct RendezvousOcr {
    in_flight: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    wanted: usize,
}

impl OcrEngine for RendezvousOcr {
    fn name(&self) -> String {
        "rendezvous".to_string()
    }
    fn languages(&self) -> Vec<String> {
        vec!["en".to_string()]
    }
    fn recognize(&self, image: &OcrImage, _languages: &[String]) -> Result<String, ExtractError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        let started = std::time::Instant::now();
        while self.in_flight.load(Ordering::SeqCst) < self.wanted
            && started.elapsed() < std::time::Duration::from_secs(2)
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        Ok(String::from_utf8_lossy(&image.gray).to_string())
    }
}

#[test]
fn req_ocr_3_concurrency_runs_several_jobs_at_once() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let map: HashMap<String, Vec<u8>> = names
        .iter()
        .map(|n| (format!("{n}.png"), n.as_bytes().to_vec()))
        .collect();
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let mut opts = on();
    opts.concurrency = 3;
    let backends = Backends {
        ocr: Arc::new(RendezvousOcr {
            in_flight: in_flight.clone(),
            peak: peak.clone(),
            wanted: 3,
        }),
        pdf: Arc::new(FakePdf),
        images: Arc::new(FakeImages),
        files: Arc::new(Files(map)),
    };
    let mut x = new_extractor(opts, backends).expect("extractor");
    for n in names {
        x.enqueue(
            &vp(&format!("{n}.png")),
            SourceKind::Image,
            Priority::Background,
        );
    }
    let first = x.run_batch();
    assert_eq!(first.len(), 3, "a batch of three runs three jobs");
    assert_eq!(
        peak.load(Ordering::SeqCst),
        3,
        "the three ran at the same time"
    );
    assert!(
        first
            .iter()
            .all(|e| matches!(e.outcome, JobOutcome::Done(TextSource::Ocr)))
    );
    let rest = x.run_batch();
    assert_eq!(rest.len(), 3, "the rest follow in the next batch");
    assert_eq!(x.progress().done, 6, "all six are done");
}

#[test]
fn req_ocr_3_a_batch_of_one_runs_one_job_and_a_pause_runs_none() {
    let map: HashMap<String, Vec<u8>> = [
        ("a.png".to_string(), b"a".to_vec()),
        ("b.png".to_string(), b"b".to_vec()),
    ]
    .into_iter()
    .collect();
    let mut opts = on();
    opts.concurrency = 1;
    let backends = Backends {
        ocr: Arc::new(FakeOcr {
            name: "alpha",
            calls: Arc::new(AtomicUsize::new(0)),
            upper: false,
        }),
        pdf: Arc::new(FakePdf),
        images: Arc::new(FakeImages),
        files: Arc::new(Files(map)),
    };
    let mut x = new_extractor(opts, backends).expect("extractor");
    x.enqueue(&vp("a.png"), SourceKind::Image, Priority::Background);
    x.enqueue(&vp("b.png"), SourceKind::Image, Priority::Background);
    x.pause();
    assert!(x.run_batch().is_empty(), "a paused queue starts nothing");
    x.resume();
    assert_eq!(x.run_batch().len(), 1, "one slot, one job");
}

// ---- REQ-OCR-3: measurement only, no budget (D152, D176) --------------------------------------------------------

#[test]
fn req_ocr_3_fake_backend_queue_throughput_is_measured_without_a_budget() {
    use std::time::Instant;

    // The real OCR CPU cost cannot be measured here: no `.rten` recognition models are installed.
    // This records the honest headless proxy — queue throughput with the fake engine — and says so.
    const JOBS: usize = 60;
    let files: Vec<(String, Vec<u8>)> = (0..JOBS)
        .map(|i| (format!("f{i:03}.png"), format!("word{i}").into_bytes()))
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let (b, calls) = backends(&refs, "measure", false);
    let mut opts = on();
    opts.concurrency = 3;
    let mut x = new_extractor(opts, b).expect("extractor");
    for (path, _) in &files {
        x.enqueue(&vp(path), SourceKind::Image, Priority::Background);
    }
    let start = Instant::now();
    let mut events = Vec::new();
    while events.len() < JOBS {
        let batch = x.run_batch();
        assert!(!batch.is_empty(), "the queue drains");
        events.extend(batch);
    }
    let elapsed = start.elapsed();
    let jobs_per_s = JOBS as f64 / elapsed.as_secs_f64();
    let engine_calls = calls.load(Ordering::SeqCst);
    println!(
        "REQ-OCR-3 measured: {JOBS} fake-OCR image jobs at concurrency 3 in {:.3}s => {jobs_per_s:.0} jobs/s; progress={:?}; engine calls={engine_calls}; no threshold is asserted (queue cost, not OCR CPU)",
        elapsed.as_secs_f64(),
        x.progress()
    );
    assert_eq!(events.len(), JOBS);
    assert!(
        events
            .iter()
            .all(|e| matches!(e.outcome, JobOutcome::Done(TextSource::Ocr)))
    );
    assert_eq!(x.progress().done, JOBS);
    assert_eq!(engine_calls, JOBS);
    assert!(jobs_per_s.is_finite() && jobs_per_s > 0.0);
}

#[cfg(unix)]
#[test]
fn req_ocr_2_the_extract_cache_never_prunes_through_a_link_or_other_peoples_files() {
    let dir = TempDir::new("extract-link").expect("temp dir");
    let mine = dir.path().join("mine");
    std::fs::create_dir_all(&mine).expect("folder");
    std::fs::write(mine.join("letter.txt"), vec![b'x'; 100]).expect("a file");
    let link = dir.path().join("cache");
    std::os::unix::fs::symlink(&mine, &link).expect("the planted link");
    let capped = |folder: &std::path::Path| ExtractOptions {
        cache_dir: Some(folder.to_path_buf()),
        cache_max_bytes: 1,
        ..on()
    };
    let (b, _calls) = backends(&[], "alpha", false);
    let _x = new_extractor(capped(&link), b).expect("extractor");
    assert!(mine.join("letter.txt").exists(), "deleted through the link");
    std::fs::write(mine.join("photo.jpg"), vec![b'x'; 100]).expect("a file");
    let (b, _calls) = backends(&[], "alpha", false);
    let _y = new_extractor(capped(&mine), b).expect("extractor");
    assert!(mine.join("photo.jpg").exists(), "not a cache file");
}
