//! Acceptance tests for `pdf-core` (task G0-6), written from the specification: REQ-PDF-1 (page
//! virtualization, fit modes, selection and search rectangles), REQ-PDF-3 to 8, and the acceptance
//! paragraph of 6.8: selection and search map to correct rectangles, annotation round trip, link
//! format golden tests.
//!
//! Everything is `todo!()` until Gate 1 task B11, so every test fails until then and must pass
//! unedited afterwards. Rendering comparison against a reference renderer, the 1,000-page budget and
//! the viewer itself need a backend and a window, and stay pending (`acceptance_pending.rs`).
//! `[A]` marks expectations where the specification is silent; they are listed in
//! `docs/code_documentation/interfaces/pdf-core.md`.

use regolith_markdown_pdf_core::{
    Annotation, AnnotationKind, FitMode, PageImage, PageKey, PageLink, PdfError, PdfLink, RectF,
    TextRun, annotations_from_json, annotations_to_json, caret_at_point, find_in_text_layer,
    fit_zoom, format_pdf_link, group_references_by_page, link_at_point, new_page_cache,
    next_annotation_id, parse_pdf_link, quote_with_backlink, selected_text, selection_rects,
    sidecar_path, visible_pages,
};

// ---- REQ-PDF-1: virtualization, fit, text-layer geometry ---------------------------------------------

#[test]
fn req_pdf_1_only_pages_near_the_viewport_are_asked_for() {
    let ten = vec![100.0_f32; 10];
    assert_eq!(
        visible_pages(&ten, 10.0, 250.0, 200.0, 0),
        2..5,
        "pages 2, 3 and 4 touch 250..450"
    );
    assert_eq!(
        visible_pages(&ten, 10.0, 250.0, 200.0, 1),
        1..6,
        "one page of overscan each side"
    );
    assert_eq!(
        visible_pages(&ten, 10.0, 0.0, 150.0, 2),
        0..4,
        "clamped at the start"
    );
    assert_eq!(
        visible_pages(&ten, 10.0, 900.0, 400.0, 3),
        5..10,
        "clamped at the end"
    );
    let thousand = vec![800.0_f32; 1_000];
    let range = visible_pages(&thousand, 10.0, 50_000.0, 900.0, 2);
    assert_eq!(range, 59..65);
    assert!(
        range.len() <= 10,
        "the cost follows the viewport, not the 1,000 pages"
    );
}

#[test]
fn req_pdf_1_fit_modes_scale_a_page_to_the_viewport() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert!(close(
        fit_zoom(612.0, 792.0, 800.0, 600.0, FitMode::Width),
        800.0 / 612.0
    ));
    assert!(
        close(
            fit_zoom(612.0, 792.0, 800.0, 600.0, FitMode::Page),
            600.0 / 792.0
        ),
        "the page fits whole: the smaller ratio wins"
    );
    assert!(close(
        fit_zoom(612.0, 792.0, 400.0, 2000.0, FitMode::Page),
        400.0 / 612.0
    ));
}

fn run(text: &str, x: f32, y: f32, width: f32) -> TextRun {
    TextRun {
        text: text.to_string(),
        rect: RectF {
            x,
            y,
            width,
            height: 12.0,
        },
        ends: Vec::new(),
    }
}

fn layer() -> Vec<TextRun> {
    // 10 points per character in both runs.
    vec![
        run("hello world", 10.0, 0.0, 110.0),
        run("foo bar", 10.0, 20.0, 70.0),
        run("Hello", 10.0, 40.0, 50.0),
    ]
}

#[test]
fn req_pdf_1_a_selection_maps_to_one_rectangle_per_run_touched() {
    let runs = layer();
    assert_eq!(
        selection_rects(&runs, 6..11),
        vec![RectF {
            x: 70.0,
            y: 0.0,
            width: 50.0,
            height: 12.0
        }],
        "\"world\""
    );
    assert_eq!(
        selection_rects(&runs, 6..14),
        vec![
            RectF {
                x: 70.0,
                y: 0.0,
                width: 50.0,
                height: 12.0
            },
            RectF {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 12.0
            }
        ],
        "\"world\" and the start of the next run"
    );
    assert_eq!(
        selection_rects(&runs, 0..11),
        vec![runs[0].rect],
        "a whole run is its own rectangle"
    );
    assert!(selection_rects(&runs, 3..3).is_empty());
    #[allow(clippy::reversed_empty_ranges)]
    let reversed = selection_rects(&runs, 5..2);
    assert!(reversed.is_empty());
}

#[test]
fn req_pdf_1_a_selection_follows_the_real_widths_of_the_letters() {
    // "will": a wide letter and three narrow ones.
    let mut word = run("will", 10.0, 0.0, 24.0);
    word.ends = vec![25.0, 28.0, 31.0, 34.0];
    let runs = vec![word];
    let of = |range| {
        let rects = selection_rects(&runs, range);
        (rects[0].x, rects[0].width)
    };
    assert_eq!(of(0..1), (10.0, 15.0), "the w");
    assert_eq!(of(1..3), (25.0, 6.0), "the i and the first l");
    assert_eq!(of(0..4), (10.0, 24.0));
    // The nearer edge of the letter under the pointer.
    for (x, caret) in [
        (5.0, 0),
        (17.0, 0),
        (18.0, 1),
        (26.0, 1),
        (27.0, 2),
        (99.0, 4),
    ] {
        assert_eq!(caret_at_point(&runs, x, 5.0), Some(caret), "at {x}");
    }
}

#[test]
fn req_pdf_1_search_finds_every_occurrence_ignoring_case_and_not_across_runs() {
    let runs = layer();
    assert_eq!(
        find_in_text_layer(&runs, "hello"),
        vec![0..5, 18..23],
        "text is \"hello worldfoo barHello\""
    );
    assert_eq!(find_in_text_layer(&runs, "O W"), vec![4..7]);
    assert!(
        find_in_text_layer(&runs, "worldfoo").is_empty(),
        "[A] a match does not span runs"
    );
    assert!(
        find_in_text_layer(&runs, "").is_empty(),
        "an empty query matches nothing"
    );
    // The found ranges feed the selection rectangles.
    let hit = find_in_text_layer(&runs, "bar").remove(0);
    assert_eq!(
        selection_rects(&runs, hit),
        vec![RectF {
            x: 50.0,
            y: 20.0,
            width: 30.0,
            height: 12.0
        }]
    );
}

// ---- REQ-PDF-3 and REQ-PDF-7: links ------------------------------------------------------------------------

fn link(
    file: &str,
    page: Option<u32>,
    annot: Option<&str>,
    label: Option<&str>,
    embed: bool,
) -> PdfLink {
    PdfLink {
        file: file.to_string(),
        page,
        annot: annot.map(str::to_string),
        label: label.map(str::to_string),
        embed,
    }
}

#[test]
fn req_pdf_3_links_and_embeds_to_a_page_are_parsed_and_written() {
    assert_eq!(
        parse_pdf_link("[[file.pdf#page=3]]"),
        Some(link("file.pdf", Some(3), None, None, false))
    );
    assert_eq!(
        parse_pdf_link("![[file.pdf#page=3]]"),
        Some(link("file.pdf", Some(3), None, None, true))
    );
    assert_eq!(
        parse_pdf_link("[[docs/file.pdf]]"),
        Some(link("docs/file.pdf", None, None, None, false))
    );
    assert_eq!(
        parse_pdf_link("[[file.pdf#page=3|read this]]"),
        Some(link("file.pdf", Some(3), None, Some("read this"), false))
    );
    assert_eq!(format_pdf_link("file.pdf", 3, false), "[[file.pdf#page=3]]");
    assert_eq!(
        format_pdf_link("docs/file.pdf", 12, true),
        "![[docs/file.pdf#page=12]]"
    );
    for text in [
        "[[note.md#page=3]]",
        "plain text",
        "[file](file.pdf)",
        "[[file.pdf",
    ] {
        assert_eq!(parse_pdf_link(text), None, "{text}");
    }
    let written = format_pdf_link("a b.pdf", 2, false);
    assert_eq!(
        parse_pdf_link(&written),
        Some(link("a b.pdf", Some(2), None, None, false)),
        "what is written reads back"
    );
}

#[test]
fn req_pdf_3_a_bad_page_is_ignored_and_the_link_still_points_at_the_file() {
    for text in [
        "[[file.pdf#page=abc]]",
        "[[file.pdf#page=0]]",
        "[[file.pdf#page=-2]]",
        "[[file.pdf#page=]]",
    ] {
        assert_eq!(
            parse_pdf_link(text),
            Some(link("file.pdf", None, None, None, false)),
            "{text}"
        );
    }
}

#[test]
fn req_pdf_7_pdfpp_links_import_the_page_and_ignore_the_selection() {
    assert_eq!(
        parse_pdf_link("[[file.pdf#page=3&selection=1,0,2,5&color=yellow]]"),
        Some(link("file.pdf", Some(3), None, None, false)),
        "text-item indices cannot be reproduced by another renderer"
    );
    assert_eq!(
        parse_pdf_link("[[file.pdf#page=7&selection=0,1,0,9|a quote]]"),
        Some(link("file.pdf", Some(7), None, Some("a quote"), false))
    );
    assert_eq!(
        parse_pdf_link("[[file.pdf#selection=1,0,2,5]]"),
        Some(link("file.pdf", None, None, None, false))
    );
}

// ---- REQ-PDF-5 and REQ-PDF-6: quotes and the side panel ---------------------------------------------------------

#[test]
fn req_pdf_5_a_quote_is_a_blockquote_with_a_backlink_to_the_annotation() {
    let q = quote_with_backlink("line one\nline two", "docs/Paper.pdf", 3, "a12");
    assert_eq!(
        q,
        "> line one\n> line two\n\n[[docs/Paper.pdf#annot=a12|Paper, p. 3]]\n"
    );
    let again = parse_pdf_link("[[docs/Paper.pdf#annot=a12|Paper, p. 3]]")
        .expect("the backlink is a PDF link");
    assert_eq!(
        (again.annot.as_deref(), again.label.as_deref(), again.page),
        (Some("a12"), Some("Paper, p. 3"), None)
    );
    assert_eq!(
        quote_with_backlink("one line", "file.pdf", 1, "a1"),
        "> one line\n\n[[file.pdf#annot=a1|file, p. 1]]\n"
    );
}

#[test]
fn req_pdf_6_referencing_notes_are_grouped_by_page() {
    let refs = vec![
        (
            "n2.md".to_string(),
            link("f.pdf", Some(3), None, None, false),
        ),
        (
            "n1.md".to_string(),
            link("f.pdf", Some(3), None, None, true),
        ),
        (
            "n1.md".to_string(),
            link("f.pdf", Some(3), Some("a1"), None, false),
        ),
        ("n3.md".to_string(), link("f.pdf", None, None, None, false)),
        (
            "n4.md".to_string(),
            link("f.pdf", Some(1), None, None, false),
        ),
    ];
    assert_eq!(
        group_references_by_page(&refs),
        vec![
            (None, vec!["n3.md".to_string()]),
            (Some(1), vec!["n4.md".to_string()]),
            (Some(3), vec!["n1.md".to_string(), "n2.md".to_string()]),
        ],
        "[A] links that name no page come first; each note once per group, sorted"
    );
    assert!(group_references_by_page(&[]).is_empty());
}

// ---- REQ-PDF-4: annotations ----------------------------------------------------------------------------------------

fn annotation(id: &str) -> Annotation {
    Annotation {
        id: id.to_string(),
        page: 1,
        kind: AnnotationKind::AreaHighlight {
            rect: RectF {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            },
        },
        color: "yellow".to_string(),
        note: None,
        quote: None,
    }
}

#[test]
fn req_pdf_4_the_sidecar_sits_next_to_the_pdf() {
    assert_eq!(sidecar_path("docs/a.pdf"), "docs/a.pdf.annotations.json");
    assert_eq!(sidecar_path("a.pdf"), "a.pdf.annotations.json");
}

#[test]
fn req_pdf_4_annotation_ids_are_never_reused_while_a_larger_one_exists() {
    assert_eq!(next_annotation_id(&[]), "a1");
    assert_eq!(next_annotation_id(&[annotation("a3")]), "a4");
    assert_eq!(
        next_annotation_id(&[
            annotation("a1"),
            annotation("a7"),
            annotation("x9"),
            annotation("a")
        ]),
        "a8",
        "ids of other forms are ignored"
    );
}

#[test]
fn req_pdf_4_annotations_survive_a_round_trip_through_the_sidecar() {
    let annotations = vec![
        Annotation {
            id: "a1".to_string(),
            page: 3,
            kind: AnnotationKind::TextHighlight {
                rects: vec![
                    RectF {
                        x: 72.5,
                        y: 100.25,
                        width: 200.0,
                        height: 12.0,
                    },
                    RectF {
                        x: 72.5,
                        y: 114.0,
                        width: 80.5,
                        height: 12.0,
                    },
                ],
            },
            color: "#ffee00".to_string(),
            note: Some(
                "check this: \"quoted\", back\\slash,\nnew line, and \u{e9}\u{4e2d}".to_string(),
            ),
            quote: Some("the highlighted words".to_string()),
        },
        annotation("a2"),
    ];
    let json = annotations_to_json(&annotations);
    assert!(
        json.contains("a1") && json.contains("a2"),
        "ids are plain text a person can read"
    );
    assert_eq!(
        annotations_to_json(&annotations),
        json,
        "deterministic, so the file does not churn in git"
    );
    assert_eq!(annotations_from_json(&json), Ok(annotations));
    assert_eq!(annotations_from_json(&annotations_to_json(&[])), Ok(vec![]));
}

#[test]
fn req_pdf_4_a_damaged_or_newer_sidecar_is_an_error_not_a_silent_loss() {
    assert!(matches!(
        annotations_from_json("{ not json"),
        Err(PdfError::Damaged(_))
    ));
    assert!(matches!(
        annotations_from_json(""),
        Err(PdfError::Damaged(_))
    ));
    assert!(matches!(
        annotations_from_json("{\"version\": 99, \"annotations\": []}"),
        Err(PdfError::Unsupported(_))
    ));
    assert_eq!(
        annotations_from_json("{\"version\": 1, \"annotations\": [], \"from_the_future\": true}"),
        Ok(vec![]),
        "unknown fields are ignored"
    );
}

// ---- REQ-PDF-8: the page cache ---------------------------------------------------------------------------------------

fn image(bytes: usize) -> PageImage {
    PageImage {
        width: (bytes / 4) as u32,
        height: 1,
        rgba: vec![0; bytes],
    }
}

fn key(page: u32) -> PageKey {
    PageKey {
        page,
        zoom_percent: 100,
    }
}

#[test]
fn req_pdf_8_the_cache_is_bounded_and_drops_the_least_recently_used_page() {
    let mut cache = new_page_cache(1_000);
    assert!(cache.is_empty());
    for page in 1..=10 {
        cache.put(key(page), image(100));
    }
    assert_eq!((cache.len(), cache.bytes()), (10, 1_000));
    cache.put(key(11), image(100));
    assert!(
        !cache.contains(key(1)) && cache.contains(key(11)),
        "page 1 was the least recently used"
    );
    assert!(
        cache.get(key(2)).is_some(),
        "reading page 2 makes it recent"
    );
    cache.put(key(12), image(100));
    assert!(!cache.contains(key(3)), "so page 3 goes next");
    assert!(cache.contains(key(2)) && cache.contains(key(4)));
    assert!(cache.bytes() <= 1_000 && cache.len() == 10);
}

#[test]
fn req_pdf_8_replacing_a_page_is_counted_by_its_new_size_and_an_oversized_page_is_refused() {
    let mut cache = new_page_cache(1_000);
    for page in 1..=10 {
        cache.put(key(page), image(100));
    }
    cache.put(key(11), image(100));
    cache.get(key(2));
    cache.put(key(12), image(100));
    cache.put(key(4), image(300));
    assert_eq!(
        cache.bytes(),
        1_000,
        "evicted from the old end until it fits: 5 and 6 went"
    );
    assert!(!cache.contains(key(5)) && !cache.contains(key(6)) && cache.contains(key(7)));
    assert_eq!(cache.len(), 8);
    cache.put(key(99), image(2_000));
    assert!(
        !cache.contains(key(99)),
        "a page bigger than the whole bound is not stored"
    );
    assert_eq!(cache.bytes(), 1_000, "and nothing was evicted for it");
}

#[test]
fn req_pdf_8_the_same_page_at_two_zooms_is_two_entries() {
    let mut cache = new_page_cache(1_000);
    cache.put(
        PageKey {
            page: 1,
            zoom_percent: 100,
        },
        image(100),
    );
    cache.put(
        PageKey {
            page: 1,
            zoom_percent: 150,
        },
        image(225),
    );
    assert_eq!(cache.len(), 2);
    assert!(
        cache.contains(PageKey {
            page: 1,
            zoom_percent: 100
        }) && cache.contains(PageKey {
            page: 1,
            zoom_percent: 150
        })
    );
}

// ---- REQ-PDF-2: the rendering backend sits behind a trait (0.2.30) ---------------------------------

/// A second backend, written only against the trait. It shows that the app may hold any backend as
/// `Box<dyn PdfBackend>` and that a backend which asks for a password says so through the same errors.
struct FakeBackend;

struct FakeDocument {
    pages: u32,
}

impl regolith_markdown_pdf_core::PdfDocument for FakeDocument {
    fn page_count(&self) -> usize {
        self.pages as usize
    }
    fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        (page < self.pages).then_some((612.0, 792.0))
    }
    fn render(&self, page: u32, zoom: f32) -> Result<PageImage, PdfError> {
        if page >= self.pages {
            return Err(PdfError::Damaged(format!(
                "page {page} is not in the document"
            )));
        }
        let (w, h) = ((612.0 * zoom).round() as u32, (792.0 * zoom).round() as u32);
        Ok(PageImage {
            width: w,
            height: h,
            rgba: vec![255; (w * h * 4) as usize],
        })
    }
    fn text_layer(&self, _page: u32) -> Result<Vec<TextRun>, PdfError> {
        Ok(Vec::new())
    }
    fn outline(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
        Vec::new()
    }
    fn links(&self, _page: u32) -> Vec<regolith_markdown_pdf_core::PageLink> {
        Vec::new()
    }
}

impl regolith_markdown_pdf_core::PdfBackend for FakeBackend {
    fn name(&self) -> String {
        "fake 1.0".to_string()
    }
    fn open(
        &self,
        bytes: &[u8],
        password: Option<&str>,
    ) -> Result<Box<dyn regolith_markdown_pdf_core::PdfDocument>, PdfError> {
        if bytes.is_empty() {
            return Err(PdfError::Damaged("no bytes".to_string()));
        }
        if bytes.starts_with(b"LOCKED") && password.is_none() {
            return Err(PdfError::PasswordRequired);
        }
        Ok(Box::new(FakeDocument { pages: 3 }))
    }
}

#[test]
fn req_pdf_2_a_backend_is_chosen_behind_the_trait() {
    use regolith_markdown_pdf_core::{PdfBackend, PdfDocument};
    // The app holds the backend as a trait object, so swapping one for another changes nothing else.
    let backend: Box<dyn PdfBackend> = Box::new(FakeBackend);
    assert_eq!(backend.name(), "fake 1.0");
    let doc: Box<dyn PdfDocument> = backend.open(b"%PDF", None).expect("opens");
    assert_eq!(doc.page_count(), 3);
    assert_eq!(doc.page_size(0), Some((612.0, 792.0)));
    assert_eq!(
        doc.page_size(9),
        None,
        "a page that is not there has no size"
    );
    let picture = doc.render(1, 2.0).expect("renders at zoom 2");
    assert_eq!((picture.width, picture.height), (1224, 1584));
    assert!(
        doc.render(3, 1.0).is_err(),
        "a page past the end is an error, not a panic"
    );
    assert!(matches!(backend.open(b"", None), Err(PdfError::Damaged(_))));
    assert!(matches!(
        backend.open(b"LOCKED", None),
        Err(PdfError::PasswordRequired)
    ));
    assert!(
        backend.open(b"LOCKED", Some("pw")).is_ok(),
        "the password opens it"
    );
}

// ---- REQ-PDF-2: a point, a selection and a link on a page ---------------------------------------------

#[test]
fn req_pdf_2_a_a_point_maps_to_the_nearest_caret_position_in_the_text_layer() {
    let layer = layer(); // 10 points a character: "hello world" 10..120 at y 0, "foo bar" 10..80 at y 20, "Hello" at y 40
    assert_eq!(caret_at_point(&layer, 10.0, 5.0), Some(0));
    assert_eq!(
        caret_at_point(&layer, 52.0, 5.0),
        Some(4),
        "4.2 characters in rounds down"
    );
    assert_eq!(
        caret_at_point(&layer, 58.0, 5.0),
        Some(5),
        "4.8 characters in rounds up"
    );
    assert_eq!(
        caret_at_point(&layer, 500.0, 5.0),
        Some(11),
        "past the end of the line"
    );
    assert_eq!(
        caret_at_point(&layer, -50.0, 5.0),
        Some(0),
        "before the start of the line"
    );
    assert_eq!(
        caret_at_point(&layer, 30.0, 25.0),
        Some(11 + 2),
        "the second run starts at offset 11"
    );
    assert_eq!(
        caret_at_point(&layer, 30.0, 14.0),
        Some(2),
        "between lines: the nearer one, here the first"
    );
    assert_eq!(
        caret_at_point(&layer, 30.0, 17.0),
        Some(11 + 2),
        "and here the second"
    );
    assert_eq!(
        caret_at_point(&[], 10.0, 10.0),
        None,
        "a page with no text has no caret"
    );
}

#[test]
fn req_pdf_2_b_selected_text_has_line_breaks_between_lines_and_spaces_within_one() {
    let layer = layer();
    assert_eq!(selected_text(&layer, 6..11), "world");
    assert_eq!(
        selected_text(&layer, 6..14),
        "world\nfoo",
        "across two lines"
    );
    assert_eq!(selected_text(&layer, 3..3), "", "an empty range");
    let one_line = vec![run("ab", 0.0, 0.0, 20.0), run("cd", 30.0, 0.0, 20.0)];
    assert_eq!(
        selected_text(&one_line, 0..4),
        "ab cd",
        "two runs on one line"
    );
}

#[test]
fn req_pdf_2_c_a_click_finds_the_link_whose_rectangle_it_is_in() {
    let links = vec![
        PageLink::Internal {
            rect: RectF {
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 20.0,
            },
            page: 3,
        },
        PageLink::External {
            rect: RectF {
                x: 100.0,
                y: 10.0,
                width: 40.0,
                height: 10.0,
            },
            url: "https://example.org".to_string(),
        },
    ];
    assert!(matches!(
        link_at_point(&links, 20.0, 15.0),
        Some(PageLink::Internal { page: 3, .. })
    ));
    assert!(matches!(
        link_at_point(&links, 110.0, 12.0),
        Some(PageLink::External { .. })
    ));
    assert!(link_at_point(&links, 0.0, 0.0).is_none());
    assert!(link_at_point(&[], 20.0, 15.0).is_none());
}

// ---- REQ-PDF-2: page editing over the backend trait (item 17) -----------------------------------------------

/// Editing is a contract method, not a PDFium call in the window: a backend that cannot edit says `Unsupported`,
/// and one that can rotate and save round-trips the bytes without the UI knowing which backend it has.
#[test]
fn req_pdf_2_page_editing_sits_behind_the_backend_trait() {
    use regolith_markdown_pdf_core::{PdfBackend, PdfDocument, PdfError};

    struct ReadOnly;
    impl PdfBackend for ReadOnly {
        fn name(&self) -> String {
            "read-only".into()
        }
        fn open(&self, _: &[u8], _: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError> {
            Ok(Box::new(ReadOnlyDoc))
        }
    }
    struct ReadOnlyDoc;
    impl PdfDocument for ReadOnlyDoc {
        fn page_count(&self) -> usize {
            1
        }
        fn page_size(&self, _: u32) -> Option<(f32, f32)> {
            Some((200.0, 200.0))
        }
        fn render(
            &self,
            _: u32,
            _: f32,
        ) -> Result<regolith_markdown_pdf_core::PageImage, PdfError> {
            Err(PdfError::Unsupported("no renderer".into()))
        }
        fn text_layer(&self, _: u32) -> Result<Vec<regolith_markdown_pdf_core::TextRun>, PdfError> {
            Ok(Vec::new())
        }
        fn outline(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
            Vec::new()
        }
        fn links(&self, _: u32) -> Vec<regolith_markdown_pdf_core::PageLink> {
            Vec::new()
        }
    }
    let read_only: Box<dyn PdfBackend> = Box::new(ReadOnly);
    let mut doc = read_only.open(b"%PDF-1.7", None).expect("opens");
    assert!(matches!(
        doc.rotate_page(0, 90),
        Err(PdfError::Unsupported(_))
    ));
    assert!(matches!(doc.save_bytes(), Err(PdfError::Unsupported(_))));

    struct Editable;
    impl PdfDocument for Editable {
        fn page_count(&self) -> usize {
            1
        }
        fn page_size(&self, _: u32) -> Option<(f32, f32)> {
            Some((200.0, 200.0))
        }
        fn render(
            &self,
            _: u32,
            _: f32,
        ) -> Result<regolith_markdown_pdf_core::PageImage, PdfError> {
            Err(PdfError::Unsupported("no renderer".into()))
        }
        fn text_layer(&self, _: u32) -> Result<Vec<regolith_markdown_pdf_core::TextRun>, PdfError> {
            Ok(Vec::new())
        }
        fn outline(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
            Vec::new()
        }
        fn links(&self, _: u32) -> Vec<regolith_markdown_pdf_core::PageLink> {
            Vec::new()
        }
        fn rotate_page(&mut self, page: u32, degrees: i32) -> Result<(), PdfError> {
            assert_eq!((page, degrees), (0, 90));
            Ok(())
        }
        fn save_bytes(&self) -> Result<Vec<u8>, PdfError> {
            Ok(b"%PDF-1.7 edited".to_vec())
        }
    }
    let mut editable: Box<dyn PdfDocument> = Box::new(Editable);
    editable.rotate_page(0, 90).expect("rotates");
    assert_eq!(editable.save_bytes().unwrap(), b"%PDF-1.7 edited");
}

/// Item 17, D160: every editing operation is behind the trait, and a backend that cannot do one
/// says so rather than pretending. This test needs no PDF library.
#[test]
fn req_pdf_2_every_edit_operation_sits_behind_the_backend_trait() {
    use regolith_markdown_pdf_core::{
        NewPdfAnnotation, PdfAnnotationKind, PdfAttachment, PdfBackend, PdfDocument, PdfError,
        PdfFormFieldValue, RectF,
    };

    struct Minimal;
    impl PdfBackend for Minimal {
        fn name(&self) -> String {
            "minimal".into()
        }
        fn open(&self, _: &[u8], _: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError> {
            Ok(Box::new(MinimalDoc))
        }
    }
    struct MinimalDoc;
    impl PdfDocument for MinimalDoc {
        fn page_count(&self) -> usize {
            1
        }
        fn page_size(&self, _: u32) -> Option<(f32, f32)> {
            Some((200.0, 200.0))
        }
        fn render(
            &self,
            _: u32,
            _: f32,
        ) -> Result<regolith_markdown_pdf_core::PageImage, PdfError> {
            Err(PdfError::Unsupported("no renderer".into()))
        }
        fn text_layer(&self, _: u32) -> Result<Vec<regolith_markdown_pdf_core::TextRun>, PdfError> {
            Ok(Vec::new())
        }
        fn outline(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
            Vec::new()
        }
        fn links(&self, _: u32) -> Vec<regolith_markdown_pdf_core::PageLink> {
            Vec::new()
        }
    }
    let minimal: Box<dyn PdfBackend> = Box::new(Minimal);
    let mut doc = minimal.open(b"%PDF-1.7", None).expect("opens");
    assert!(matches!(doc.delete_page(0), Err(PdfError::Unsupported(_))));
    assert!(matches!(
        doc.set_crop_box(0, RectF::default()),
        Err(PdfError::Unsupported(_))
    ));
    assert!(matches!(
        doc.add_annotation(&NewPdfAnnotation {
            page: 1,
            kind: PdfAnnotationKind::Highlight,
            rect: RectF::default(),
            text: None,
            color: None,
            link: None,
        }),
        Err(PdfError::Unsupported(_))
    ));
    assert_eq!(doc.annotation_count(0), 0);
    assert!(matches!(
        doc.delete_annotation(1, 0),
        Err(PdfError::Unsupported(_))
    ));
    assert!(matches!(
        doc.flatten_annotations(1),
        Err(PdfError::Unsupported(_))
    ));
    assert!(matches!(
        doc.add_attachment("a.txt", b"a"),
        Err(PdfError::Unsupported(_))
    ));
    assert!(matches!(
        doc.delete_attachment(0),
        Err(PdfError::Unsupported(_))
    ));
    assert!(doc.attachments().is_empty());
    assert!(matches!(
        doc.copy_pages_from(b"%PDF-1.7", None, &[1]),
        Err(PdfError::Unsupported(_))
    ));
    assert!(doc.form_field_values().is_empty());
    assert!(matches!(
        doc.set_form_field_value("name", "value"),
        Err(PdfError::Unsupported(_))
    ));

    struct Full;
    impl PdfDocument for Full {
        fn page_count(&self) -> usize {
            2
        }
        fn page_size(&self, _: u32) -> Option<(f32, f32)> {
            Some((200.0, 200.0))
        }
        fn render(
            &self,
            _: u32,
            _: f32,
        ) -> Result<regolith_markdown_pdf_core::PageImage, PdfError> {
            Err(PdfError::Unsupported("no renderer".into()))
        }
        fn text_layer(&self, _: u32) -> Result<Vec<regolith_markdown_pdf_core::TextRun>, PdfError> {
            Ok(Vec::new())
        }
        fn outline(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
            Vec::new()
        }
        fn links(&self, _: u32) -> Vec<regolith_markdown_pdf_core::PageLink> {
            Vec::new()
        }
        fn delete_page(&mut self, page: u32) -> Result<(), PdfError> {
            assert_eq!(page, 1);
            Ok(())
        }
        fn set_crop_box(&mut self, page: u32, rect: RectF) -> Result<(), PdfError> {
            assert_eq!((page, rect.width), (1, 100.0));
            Ok(())
        }
        fn add_annotation(&mut self, spec: &NewPdfAnnotation) -> Result<u32, PdfError> {
            assert_eq!(spec.kind, PdfAnnotationKind::FreeText);
            Ok(3)
        }
        fn annotation_count(&self, page: u32) -> usize {
            assert_eq!(page, 1);
            4
        }
        fn delete_annotation(&mut self, page: u32, index: u32) -> Result<(), PdfError> {
            assert_eq!((page, index), (1, 3));
            Ok(())
        }
        fn flatten_annotations(&mut self, page: u32) -> Result<(), PdfError> {
            assert_eq!(page, 1);
            Ok(())
        }
        fn add_attachment(&mut self, name: &str, bytes: &[u8]) -> Result<(), PdfError> {
            assert_eq!((name, bytes), ("a.txt", b"a".as_slice()));
            Ok(())
        }
        fn delete_attachment(&mut self, index: u32) -> Result<(), PdfError> {
            assert_eq!(index, 0);
            Ok(())
        }
        fn attachments(&self) -> Vec<PdfAttachment> {
            vec![PdfAttachment {
                name: "a.txt".into(),
                bytes: b"a".to_vec(),
            }]
        }
        fn copy_pages_from(
            &mut self,
            other: &[u8],
            password: Option<&str>,
            pages: &[u32],
        ) -> Result<(), PdfError> {
            assert_eq!(other, b"%PDF-1.7");
            assert_eq!(password, None);
            assert_eq!(pages, &[1]);
            Ok(())
        }
        fn form_field_values(&self) -> Vec<PdfFormFieldValue> {
            vec![PdfFormFieldValue {
                name: "name".into(),
                value: "old".into(),
            }]
        }
        fn set_form_field_value(&mut self, name: &str, value: &str) -> Result<(), PdfError> {
            assert_eq!((name, value), ("name", "new"));
            Ok(())
        }
    }
    let mut full: Box<dyn PdfDocument> = Box::new(Full);
    full.delete_page(1).expect("deletes");
    full.set_crop_box(
        1,
        RectF {
            width: 100.0,
            ..RectF::default()
        },
    )
    .expect("crops");
    let spec = NewPdfAnnotation {
        page: 1,
        kind: PdfAnnotationKind::FreeText,
        rect: RectF::default(),
        text: Some("hello".into()),
        color: Some((255, 0, 0)),
        link: None,
    };
    assert_eq!(full.add_annotation(&spec).expect("adds"), 3);
    assert_eq!(full.annotation_count(1), 4);
    full.delete_annotation(1, 3).expect("deletes");
    full.flatten_annotations(1).expect("flattens");
    full.add_attachment("a.txt", b"a").expect("attaches");
    full.delete_attachment(0).expect("detaches");
    assert_eq!(full.attachments()[0].name, "a.txt");
    full.copy_pages_from(b"%PDF-1.7", None, &[1])
        .expect("copies");
    assert_eq!(full.form_field_values()[0].value, "old");
    full.set_form_field_value("name", "new").expect("sets");
}

// ---- REQ-PDF-8: measurement only, no budget (D152, D176) --------------------------------------------------------

#[test]
fn req_pdf_8_virtualization_and_page_cache_arithmetic_is_measured_without_a_budget() {
    use std::time::Instant;

    // Headless arithmetic only: scrolling a real 1,000-page PDF needs a backend and a window.
    let heights = vec![800.0_f32; 1_000];
    let capacity = 8 * 1024 * 1024usize;
    let mut cache = new_page_cache(capacity);
    const STEPS: u32 = 200;
    let mut visible_total = 0usize;
    let start = Instant::now();
    for step in 0..STEPS {
        let range = visible_pages(&heights, 10.0, step as f32 * 5_000.0, 900.0, 2);
        assert!(range.start <= range.end && range.end <= 1_000);
        visible_total += range.len();
        for page in range {
            cache.put(key(page as u32 + 1), image(64 * 1024));
        }
        let _ = cache.get(key(step + 1));
    }
    let elapsed = start.elapsed();
    let us_per_step = elapsed.as_secs_f64() * 1.0e6 / f64::from(STEPS);
    println!(
        "REQ-PDF-8 measured: 1,000 pages, {STEPS} scroll steps, {visible_total} visible-page puts in {:.3}ms ({us_per_step:.1}us/step); cache holds {} pages / {} bytes of {capacity}; no threshold is asserted",
        elapsed.as_secs_f64() * 1.0e3,
        cache.len(),
        cache.bytes()
    );
    assert!(
        cache.bytes() <= capacity,
        "capacity is a contract invariant, not a budget"
    );
    assert!(!cache.is_empty() && visible_total > 0);
    assert!(us_per_step.is_finite() && us_per_step > 0.0);
}
