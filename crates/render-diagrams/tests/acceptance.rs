//! Acceptance tests for `render-diagrams` (task G0-6), written from the specification: REQ-DGM-1
//! to 4. The fidelity corpus (REQ-DGM-5) needs a real backend and the owner's diagrams, so it stays
//! pending.
//!
//! The tests use a fake backend (below) that records its calls, can be slow, and can fail with a
//! line and column, so they test the service and not any real renderer. `new_service`,
//! `cache_key` and `snippets` are `todo!()` until Gate 1 task B10, so every test fails until then
//! and must pass unedited afterwards. Results arrive through `poll`, which never blocks; the tests
//! poll with a bound of five seconds.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use regolith_markdown_render_diagrams::{
    DiagramService, DiagramSource, ErrorKind, RenderError, RenderEvent, RenderRequest, Rendered,
    Renderer, ServiceOptions, Theme, cache_key, new_service, snippets,
};
use regolith_markdown_testkit::tempdir::TempDir;

struct Fake {
    calls: Arc<AtomicUsize>,
    delay_ms: u64,
}

impl Renderer for Fake {
    fn name(&self) -> String {
        "fake 1.0".to_string()
    }

    fn render_mermaid(&self, source: &str, theme: &Theme) -> Result<Rendered, RenderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.delay_ms));
        if let Some(offset) = source.find("BAD") {
            let line = source[..offset].matches('\n').count() as u32 + 1;
            let column = (offset - source[..offset].rfind('\n').map_or(0, |i| i + 1)) as u32 + 1;
            return Err(RenderError {
                kind: ErrorKind::Syntax,
                message: "unexpected token".to_string(),
                line: Some(line),
                column: Some(column),
            });
        }
        Ok(Rendered {
            svg: format!(
                "<svg fill=\"{}\"><title>{}</title></svg>",
                theme.foreground, theme.id
            ),
            width: 100.0,
            height: 50.0,
            baseline: None,
        })
    }

    fn render_math(
        &self,
        tex: &str,
        display: bool,
        theme: &Theme,
    ) -> Result<Rendered, RenderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Rendered {
            svg: format!(
                "<svg fill=\"{}\"><title>{tex}</title></svg>",
                theme.foreground
            ),
            width: 20.0,
            height: 12.0,
            baseline: if display { None } else { Some(9.0) },
        })
    }
}

fn light() -> Theme {
    Theme {
        id: "light".to_string(),
        foreground: "#111111".to_string(),
        background: "#ffffff".to_string(),
    }
}

fn dark() -> Theme {
    Theme {
        id: "dark".to_string(),
        foreground: "#eeeeee".to_string(),
        background: "#101010".to_string(),
    }
}

fn mermaid(text: &str) -> DiagramSource {
    DiagramSource::Mermaid(text.to_string())
}

fn service(delay_ms: u64, options: ServiceOptions) -> (Box<dyn DiagramService>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let backend = Arc::new(Fake {
        calls: calls.clone(),
        delay_ms,
    });
    (new_service(backend, options), calls)
}

/// Poll until `n` events have arrived, for at most five seconds.
fn collect(s: &mut dyn DiagramService, n: usize) -> Vec<RenderEvent> {
    let start = Instant::now();
    let mut all = Vec::new();
    while all.len() < n && start.elapsed() < Duration::from_secs(5) {
        all.extend(s.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(all.len(), n, "timed out waiting for {n} results");
    all
}

#[test]
fn req_dgm_2_a_request_returns_at_once_and_the_result_arrives_later() {
    let (mut s, calls) = service(300, ServiceOptions::default());
    let started = Instant::now();
    let ticket = s.request(RenderRequest {
        source: mermaid("graph TD; A-->B"),
        theme: light(),
    });
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "rendering happens off the calling thread: {:?}",
        started.elapsed()
    );
    assert!(s.poll().is_empty(), "nothing is ready yet");
    let events = collect(&mut *s, 1);
    assert_eq!(events[0].ticket, ticket);
    assert_eq!(events[0].theme_id, "light");
    let rendered = events[0].result.as_ref().expect("rendered");
    assert!(
        rendered.svg.starts_with("<svg"),
        "vector output, not a bitmap (REQ-DGM-1)"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn req_dgm_2_results_are_cached_by_content_and_theme() {
    let (mut s, calls) = service(0, ServiceOptions::default());
    let source = mermaid("graph TD; A-->B");
    s.request(RenderRequest {
        source: source.clone(),
        theme: light(),
    });
    collect(&mut *s, 1);
    assert!(s.cached(&source, &light()).is_some());
    assert!(
        s.cached(&source, &dark()).is_none(),
        "another theme is another entry"
    );
    assert!(
        s.cached(&mermaid("graph TD; A-->C"), &light()).is_none(),
        "another source is another entry"
    );
    s.request(RenderRequest {
        source: source.clone(),
        theme: light(),
    });
    let again = collect(&mut *s, 1);
    assert!(again[0].result.is_ok());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the second request was a cache hit"
    );
    s.request(RenderRequest {
        source,
        theme: dark(),
    });
    collect(&mut *s, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "a new theme renders again");
    let stats = s.stats();
    assert_eq!((stats.renders, stats.cache_hits, stats.failures), (2, 1, 0));
}

#[test]
fn req_dgm_2_the_cache_survives_a_restart_and_holds_only_svg_text() {
    let dir = TempDir::new("diagram-cache").expect("temp dir");
    let options = ServiceOptions {
        cache_dir: Some(dir.path().to_path_buf()),
        ..ServiceOptions::default()
    };
    let source = mermaid("graph TD; A-->B");
    let (mut first, _) = service(0, options.clone());
    first.request(RenderRequest {
        source: source.clone(),
        theme: light(),
    });
    collect(&mut *first, 1);
    let files = dir.list().expect("list");
    assert!(
        !files.is_empty() && files.iter().all(|f| f.ends_with(".svg")),
        "[A] SVG text and nothing else (REQ-DGM-1): {files:?}"
    );
    let (mut second, calls) = service(0, options);
    second.request(RenderRequest {
        source,
        theme: light(),
    });
    collect(&mut *second, 1);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a new process finds the result on disk"
    );
}

#[test]
fn req_dgm_2_a_theme_change_renders_every_known_diagram_again() {
    let (mut s, calls) = service(0, ServiceOptions::default());
    for text in ["graph TD; A-->B", "pie title Pets\n\"Dogs\": 3"] {
        s.request(RenderRequest {
            source: mermaid(text),
            theme: light(),
        });
    }
    collect(&mut *s, 2);
    s.request(RenderRequest {
        source: mermaid("graph TD; A-->B"),
        theme: light(),
    });
    collect(&mut *s, 1);
    let tickets = s.theme_changed(&dark());
    assert_eq!(
        tickets.len(),
        2,
        "each distinct source once, however often it was asked for"
    );
    let events = collect(&mut *s, 2);
    assert!(events.iter().all(|e| e.theme_id == "dark"));
    let mut got: Vec<u64> = events.iter().map(|e| e.ticket.0).collect();
    let mut want: Vec<u64> = tickets.iter().map(|t| t.0).collect();
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(
        got, want,
        "the events answer the tickets theme_changed returned"
    );
    assert!(
        events
            .iter()
            .all(|e| e.result.as_ref().is_ok_and(|r| r.svg.contains("#eeeeee"))),
        "the new colors are used"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[test]
fn req_dgm_2_a_slow_backend_times_out_and_the_service_stays_usable() {
    let (mut s, _) = service(
        400,
        ServiceOptions {
            timeout_ms: 40,
            ..ServiceOptions::default()
        },
    );
    s.request(RenderRequest {
        source: mermaid("graph TD; A-->B"),
        theme: light(),
    });
    let events = collect(&mut *s, 1);
    let err = events[0].result.as_ref().expect_err("timed out");
    assert_eq!(err.kind, ErrorKind::Timeout);
    assert!(
        s.cached(&mermaid("graph TD; A-->B"), &light()).is_none(),
        "a failure is not cached as a success"
    );
    assert_eq!(s.stats().failures, 1);
}

#[test]
fn req_dgm_2_an_error_carries_line_column_and_the_raw_source() {
    let (mut s, _) = service(0, ServiceOptions::default());
    let text = "graph TD\n  A --> BAD(\n  B --> C";
    s.request(RenderRequest {
        source: mermaid(text),
        theme: light(),
    });
    let events = collect(&mut *s, 1);
    let err = events[0].result.as_ref().expect_err("a syntax error");
    assert_eq!(
        (err.kind, err.line, err.column),
        (ErrorKind::Syntax, Some(2), Some(9))
    );
    assert!(!err.message.is_empty());
    assert_eq!(
        events[0].source,
        mermaid(text),
        "the raw source comes back with the error"
    );
}

#[test]
fn req_dgm_4_inline_math_has_a_baseline_display_math_does_not_and_color_follows_the_theme() {
    let (mut s, _) = service(0, ServiceOptions::default());
    let inline = DiagramSource::Math {
        tex: "x^2".to_string(),
        display: false,
    };
    let block = DiagramSource::Math {
        tex: "\\int_0^1 x\\,dx".to_string(),
        display: true,
    };
    s.request(RenderRequest {
        source: inline,
        theme: light(),
    });
    s.request(RenderRequest {
        source: block,
        theme: dark(),
    });
    let events = collect(&mut *s, 2);
    let by_theme = |id: &str| {
        events
            .iter()
            .find(|e| e.theme_id == id)
            .and_then(|e| e.result.as_ref().ok())
            .expect("a result")
    };
    assert_eq!(
        by_theme("light").baseline,
        Some(9.0),
        "an inline box lines up with the text around it"
    );
    assert_eq!(by_theme("dark").baseline, None);
    assert!(by_theme("light").svg.contains("#111111") && by_theme("dark").svg.contains("#eeeeee"));
}

#[test]
fn req_dgm_2_the_cache_key_depends_on_source_theme_and_backend() {
    let a = cache_key(&mermaid("graph TD; A-->B"), &light(), "fake 1.0");
    assert_eq!(a.len(), 16);
    assert!(
        a.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    );
    assert_eq!(
        a,
        cache_key(&mermaid("graph TD; A-->B"), &light(), "fake 1.0")
    );
    assert_ne!(
        a,
        cache_key(&mermaid("graph TD; A-->C"), &light(), "fake 1.0")
    );
    assert_ne!(
        a,
        cache_key(&mermaid("graph TD; A-->B"), &dark(), "fake 1.0")
    );
    assert_ne!(
        a,
        cache_key(&mermaid("graph TD; A-->B"), &light(), "fake 1.1"),
        "an upgraded backend re-renders"
    );
    let inline = cache_key(
        &DiagramSource::Math {
            tex: "x".to_string(),
            display: false,
        },
        &light(),
        "fake 1.0",
    );
    let block = cache_key(
        &DiagramSource::Math {
            tex: "x".to_string(),
            display: true,
        },
        &light(),
        "fake 1.0",
    );
    assert_ne!(inline, block, "inline and display math differ");
}

#[test]
fn req_dgm_3_the_palette_has_a_starter_for_each_major_diagram_type() {
    let palette = snippets();
    let expected = [
        ("Flowchart", "flowchart"),
        ("Sequence", "sequenceDiagram"),
        ("Class", "classDiagram"),
        ("State", "stateDiagram"),
        ("Entity-relationship", "erDiagram"),
        ("Gantt", "gantt"),
        ("Pie", "pie"),
        ("User journey", "journey"),
        ("Git graph", "gitGraph"),
        ("Mindmap", "mindmap"),
        ("Timeline", "timeline"),
    ];
    assert_eq!(palette.len(), expected.len());
    for (snippet, (name, keyword)) in palette.iter().zip(expected) {
        assert_eq!(snippet.name, name);
        assert!(
            snippet.starter.trim_start().starts_with(keyword),
            "{name} starts with {keyword}: {:?}",
            snippet.starter
        );
        assert!(
            snippet.starter.lines().count() >= 2 && snippet.starter.len() < 400,
            "{name} is a small, real starter"
        );
    }
}

// ---- REQ-DGM-1: the picture of a diagram, in memory (0.2.28) ---------------------------------------

#[test]
fn req_dgm_1_a_diagram_is_rasterized_in_memory_at_its_shown_size() {
    use regolith_markdown_render_diagrams::{Rendered, display_size, rasterize_for_display};
    // A plain SVG stands in for a rendered diagram, so this runs without the Mermaid backend.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect x="0" y="0" width="40" height="20" fill="#2a6fdb"/></svg>"##;
    let r = Rendered {
        svg: svg.to_string(),
        width: 40.0,
        height: 20.0,
        baseline: None,
    };
    assert_eq!(
        display_size(&r, 2.0),
        Some((80, 40)),
        "shown at twice its size"
    );
    assert_eq!(display_size(&r, 0.0), None, "a zero scale is refused");
    assert_eq!(display_size(&r, f32::NAN), None, "a NaN scale is refused");
    let picture = rasterize_for_display(&r, 2.0).expect("the picture is made");
    assert_eq!((picture.width, picture.height), (80, 40));
    assert_eq!(
        picture.pixel(40, 20),
        [42, 111, 219, 255],
        "the fill is drawn at the shown size"
    );
}
