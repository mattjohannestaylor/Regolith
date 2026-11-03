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
