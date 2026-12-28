//! Acceptance tests for `media` (task G0-6), written from the specification: REQ-IMG-1 to 3,
//! REQ-DRAW-2 to 4 (detection) and the pixel operations behind REQ-IMG-4, from the acceptance
//! paragraph of 6.7: golden outputs for the pipeline with size tolerances, dedupe, batch planning,
//! link updates, image-editor operations, draw.io detection fixtures.
//!
//! Everything is `todo!()` until Gate 1 task B9, so every test fails until then and must pass
//! unedited afterwards. What needs a real decoder or renderer stays pending (JPEG EXIF fixtures,
//! lossy encoders, SVG goldens, annotation tools, thumbnails, applying a batch): see
//! `acceptance_pending.rs`. The pipeline tests use PNG files from the testkit generator.
//! `[A]` marks expectations where the specification is silent; they are listed in
//! `docs/code_documentation/interfaces/media.md`.

use regolith_markdown_media::{
    Axis, BatchItem, BatchOp, ImageClass, IngestOptions, LinkStyle, MediaError, MediaKind,
    NameContext, Raster, RasterFormat, Rect, StoragePolicy, attachment_path, classify_image,
    content_hash, crop, detect_kind, expand_name, find_duplicate, fixed_aspect_rect, flip,
    image_link, ingest, plan_batch, resize, rotate90, set_link_width, target_size,
};
use regolith_markdown_testkit::golden::{
    GoldenOutcome, GoldenStore, Image as GoldenImage, Tolerance,
};
use regolith_markdown_testkit::images::encode_png_gray;

// Items added for D89 (lossless WebP, editor operations, golden images) and D148 (JPEG XL output).
use regolith_markdown_media::{
    Annotation, EditSession, apply_annotations, decode_jpeg_raster, decode_png, encode_png,
    rasterize_svg, rotate_free, run_batch,
};
#[cfg(feature = "jpegxl")]
use regolith_markdown_media::{
    LOSSLESS_QUALITY, decode_jpegxl, encode_jpegxl, is_jxl, normalize_photo,
};

// ---- detection (REQ-DRAW-2 to 4, REQ-IMG-1 step 1) --------------------------------------------------

fn padded(head: &[u8]) -> Vec<u8> {
    let mut v = head.to_vec();
    v.resize(head.len() + 32, 0);
    v
}

#[test]
fn req_img_1_raster_formats_are_recognized_by_content_not_by_name() {
    let cases: Vec<(&str, Vec<u8>, MediaKind)> = vec![
        (
            "a.png",
            padded(b"\x89PNG\r\n\x1a\n"),
            MediaKind::Raster(RasterFormat::Png),
        ),
        (
            "weird.dat",
            padded(b"\x89PNG\r\n\x1a\n"),
            MediaKind::Raster(RasterFormat::Png),
        ),
        (
            "photo.png",
            padded(&[0xFF, 0xD8, 0xFF, 0xE0]),
            MediaKind::Raster(RasterFormat::Jpeg),
        ),
        (
            "a.gif",
            padded(b"GIF89a"),
            MediaKind::Raster(RasterFormat::Gif),
        ),
        ("a.bmp", padded(b"BM"), MediaKind::Raster(RasterFormat::Bmp)),
        (
            "a.tif",
            padded(b"II*\0"),
            MediaKind::Raster(RasterFormat::Tiff),
        ),
        (
            "b.tif",
            padded(b"MM\0*"),
            MediaKind::Raster(RasterFormat::Tiff),
        ),
        (
            "a.webp",
            padded(b"RIFF\0\0\0\0WEBPVP8 "),
            MediaKind::Raster(RasterFormat::WebP),
        ),
        (
            "a.avif",
            padded(b"\0\0\0\x1cftypavif\0\0\0\0avifmif1"),
            MediaKind::Raster(RasterFormat::Avif),
        ),
        (
            "a.heic",
            padded(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"),
            MediaKind::Unknown,
        ),
    ];
    for (name, bytes, expected) in cases {
        assert_eq!(detect_kind(name, &bytes), expected, "{name}");
    }
}

#[test]
fn req_draw_1_svg_is_recognized_by_content() {
    for (label, text) in [
        (
            "bare",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>",
        ),
        (
            "xml declaration",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        ),
        (
            "leading whitespace",
            "\n  \t<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        ),
        (
            "byte order mark",
            "\u{feff}<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        ),
    ] {
        assert_eq!(
            detect_kind("figure.svg", text.as_bytes()),
            MediaKind::Svg,
            "{label}"
        );
        assert_eq!(
            detect_kind("no-extension", text.as_bytes()),
            MediaKind::Svg,
            "{label}: content wins over the name"
        );
    }
}

#[test]
fn req_draw_2_a_drawio_svg_is_found_by_the_attribute_on_the_root_element() {
    let escaped = "<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"&lt;mxfile host=&quot;app.diagrams.net&quot;&gt;&lt;diagram/&gt;&lt;/mxfile&gt;\" width=\"10\"><g/></svg>";
    let plain = "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" content='&lt;mxfile&gt;&lt;diagram/&gt;&lt;/mxfile&gt;'><g/></svg>";
    let other_content = "<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"hello\"><g/></svg>";
    let on_a_child =
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><g content=\"&lt;mxfile&gt;\"/></svg>";
    assert_eq!(
        detect_kind("flow.drawio.svg", escaped.as_bytes()),
        MediaKind::DrawioSvg
    );
    assert_eq!(
        detect_kind("flow.svg", plain.as_bytes()),
        MediaKind::DrawioSvg
    );
    assert_eq!(
        detect_kind("flow.svg", other_content.as_bytes()),
        MediaKind::Svg,
        "a content attribute that is not a diagram"
    );
    assert_eq!(
        detect_kind("flow.svg", on_a_child.as_bytes()),
        MediaKind::Svg,
        "only the root element counts"
    );
}

#[test]
fn req_draw_3_a_raw_drawio_file_is_known_by_its_extension() {
    assert_eq!(
        detect_kind("diagram.drawio", b"<mxfile/>"),
        MediaKind::DrawioRaw
    );
    assert_eq!(
        detect_kind("Diagram.DRAWIO", b"anything"),
        MediaKind::DrawioRaw,
        "case is ignored"
    );
}

#[test]
fn req_draw_4_audio_video_and_unknown_files_are_known_by_extension() {
    let junk = b"not decoded";
    for (name, expected) in [
        ("Song.MP3", MediaKind::Audio),
        ("a.wav", MediaKind::Audio),
        ("a.ogg", MediaKind::Audio),
        ("a.flac", MediaKind::Audio),
        ("a.m4a", MediaKind::Audio),
        ("clip.mp4", MediaKind::Video),
        ("a.webm", MediaKind::Video),
        ("a.mov", MediaKind::Video),
        ("a.mkv", MediaKind::Video),
        ("doc.pdf", MediaKind::Pdf),
        ("thing.bin", MediaKind::Unknown),
        ("no-extension", MediaKind::Unknown),
    ] {
        assert_eq!(detect_kind(name, junk), expected, "{name}");
    }
    assert_eq!(
        detect_kind("noext", b"%PDF-1.7\n"),
        MediaKind::Pdf,
        "[A] a PDF is also recognized by its header"
    );
}

// ---- sizes, classes, names, places, links ----------------------------------------------------------

#[test]
// D178: this helper sizes display and cached copies only; saved images are never resized to it.
fn req_img_1_the_target_size_keeps_the_aspect_and_never_enlarges() {
    assert_eq!(target_size(4000, 3000, 2560), (2560, 1920));
    assert_eq!(target_size(3000, 4000, 2560), (1920, 2560));
    assert_eq!(
        target_size(2000, 1000, 2560),
        (2000, 1000),
        "never upscaled"
    );
    assert_eq!(
        target_size(2560, 100, 2560),
        (2560, 100),
        "already at the limit"
    );
    assert_eq!(
        target_size(5000, 1, 2560),
        (2560, 1),
        "no side drops below 1"
    );
    assert_eq!(target_size(1, 5000, 2560), (1, 2560));
}

#[test]
fn req_img_1_flat_images_are_told_from_photographs() {
    let flat = Raster::from_fn(64, 64, |x, y| {
        if (x / 8 + y / 8) % 2 == 0 {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 255]
        }
    });
    let photo = Raster::from_fn(64, 64, |x, y| {
        [(x * 4) as u8, (y * 4) as u8, ((x * y) % 256) as u8, 255]
    });
    assert_eq!(classify_image(&flat), ImageClass::Flat);
    assert_eq!(
        classify_image(&photo),
        ImageClass::Photo,
        "4,096 different colors"
    );
}

fn name_with(template: &str) -> String {
    let fd = |f: &str| -> String {
        if f == "YYYY-MM-DD" {
            "2026-10-15".to_string()
        } else {
            format!("<{f}>")
        }
    };
    let ctx = NameContext {
        note: "My Note",
        original: "IMG_001",
        ext: "webp",
        hash: "0123456789abcdef",
        n: 3,
        format_date: &fd,
    };
    expand_name(template, &ctx)
}

#[test]
fn req_img_1_name_templates_expand_every_variable() {
    assert_eq!(name_with("{note-slug}-{n}.{ext}"), "my-note-3.webp");
    assert_eq!(name_with("{note}_{hash8}.{ext}"), "My Note_01234567.webp");
    assert_eq!(
        name_with("{date}-{original}.{ext}"),
        "2026-10-15-IMG_001.webp"
    );
    assert_eq!(
        name_with("{date:HHmmss}.{ext}"),
        "<HHmmss>.webp",
        "the format goes to the date formatter"
    );
    assert_eq!(
        name_with("{unknown}-{n}"),
        "{unknown}-3",
        "unknown variables stay as written"
    );
    assert_eq!(name_with("plain.png"), "plain.png");
}

#[test]
fn req_img_1_names_never_hold_characters_a_file_cannot() {
    let fd = |f: &str| f.to_string();
    let ctx = NameContext {
        note: "a/b: c?",
        original: "",
        ext: "png",
        hash: "0123456789abcdef",
        n: 1,
        format_date: &fd,
    };
    assert_eq!(
        expand_name("{note}.{ext}", &ctx),
        "a-b- c-.png",
        "[A] / \\ : * ? \" < > | become -"
    );
    let ctx = NameContext {
        note: "  Hello, World!! 2026 ",
        original: "",
        ext: "png",
        hash: "0123456789abcdef",
        n: 1,
        format_date: &fd,
    };
    assert_eq!(expand_name("{note-slug}", &ctx), "hello-world-2026");
}

#[test]
fn req_img_1_attachments_are_stored_by_policy() {
    use StoragePolicy::*;
    for (policy, note, expected) in [
        (
            VaultFolder("attachments".to_string()),
            "notes/a.md",
            "attachments/x.webp",
        ),
        (VaultFolder(String::new()), "notes/a.md", "x.webp"),
        (NextToNote, "notes/a.md", "notes/x.webp"),
        (NextToNote, "a.md", "x.webp"),
        (PerNoteSubfolder, "notes/a.md", "notes/a/x.webp"),
        (PerNoteSubfolder, "a.md", "a/x.webp"),
        (
            NoteSubfolder("img".to_string()),
            "notes/a.md",
            "notes/img/x.webp",
        ),
        (NoteSubfolder("img".to_string()), "a.md", "img/x.webp"),
    ] {
        assert_eq!(
            attachment_path(&policy, note, "x.webp"),
            expected,
            "{policy:?} for {note}"
        );
    }
}

#[test]
fn req_img_1_links_follow_the_vault_style() {
    assert_eq!(
        image_link(LinkStyle::Wikilink, "a.webp", "", None),
        "![[a.webp]]"
    );
    assert_eq!(
        image_link(LinkStyle::Wikilink, "a.webp", "ignored", Some(300)),
        "![[a.webp|300]]"
    );
    assert_eq!(
        image_link(LinkStyle::Markdown, "img/a b.webp", "A photo", None),
        "![A photo](img/a%20b.webp)"
    );
    assert_eq!(
        image_link(LinkStyle::Markdown, "img/a b.webp", "A photo", Some(300)),
        "![A photo|300](img/a%20b.webp)"
    );
    assert_eq!(
        image_link(LinkStyle::Markdown, "x.png", "", None),
        "![](x.png)"
    );
    assert_eq!(
        image_link(LinkStyle::Markdown, "x.png", "", Some(300)),
        "![|300](x.png)"
    );
}

#[test]
fn req_img_3_resizing_writes_the_size_into_the_link_text() {
    for (link, expected) in [
        ("![[a.webp]]", "![[a.webp|300]]"),
        ("![[a.webp|120]]", "![[a.webp|300]]"),
        ("![[a.webp|120x80]]", "![[a.webp|300]]"),
        ("![[a.webp|my alt]]", "![[a.webp|my alt|300]]"),
        ("![[a.webp|my alt|120]]", "![[a.webp|my alt|300]]"),
        ("![alt](p.png)", "![alt|300](p.png)"),
        ("![alt|10](p.png)", "![alt|300](p.png)"),
        ("![](p.png)", "![|300](p.png)"),
    ] {
        assert_eq!(
            set_link_width(link, 300).as_deref(),
            Some(expected),
            "{link}"
        );
    }
    for not_an_image in ["[[a]]", "plain text", "[x](y.png)", ""] {
        assert_eq!(set_link_width(not_an_image, 300), None, "{not_an_image:?}");
    }
}

#[test]
fn req_img_1_equal_content_has_equal_hashes_and_is_offered_for_reuse() {
    let h = content_hash(b"some image bytes");
    assert_eq!(h.len(), 16);
    assert!(
        h.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "lowercase hex: {h}"
    );
    assert_eq!(h, content_hash(b"some image bytes"));
    assert_ne!(h, content_hash(b"some image bytes."));
    assert_eq!(content_hash(b"").len(), 16);
    let existing = vec![
        ("a/1.png".to_string(), "h1".to_string()),
        ("a/2.png".to_string(), h.clone()),
        ("b/3.png".to_string(), h.clone()),
    ];
    assert_eq!(
        find_duplicate(&existing, &h),
        Some("a/2.png"),
        "the first one"
    );
    assert_eq!(find_duplicate(&existing, "nothing"), None);
}

// ---- the pipeline -------------------------------------------------------------------------------------

fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "the output is a PNG");
    (
        u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
        u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
    )
}

fn checkerboard(width: u32, height: u32) -> Vec<u8> {
    encode_png_gray(width, height, |x, y| {
        if (x / 50 + y / 50) % 2 == 0 { 0 } else { 255 }
    })
}

#[test]
fn req_img_1_a_large_image_keeps_its_full_saved_resolution() {
    // D178: the owner forbids destructive resizing. `max_long_edge` is a display setting only;
    // ingest must never shrink the saved bytes. The window may render a smaller copy.
    let input = checkerboard(2000, 1500);
    let out = ingest(
        &input,
        &IngestOptions {
            max_long_edge: 1000,
            ..IngestOptions::default()
        },
    )
    .expect("ingest");
    assert_eq!(out.kind, MediaKind::Raster(RasterFormat::Png));
    assert_eq!(
        out.format,
        Some(RasterFormat::Png),
        "a flat image stays lossless"
    );
    assert_eq!(
        (out.width, out.height),
        (2000, 1500),
        "the saved image keeps every pixel of the original"
    );
    assert_eq!(
        png_size(&out.bytes),
        (2000, 1500),
        "the stored file has the full resolution"
    );
    assert!(!out.resized, "ingest never resizes destructively (D178)");
    assert_eq!(
        out.hash,
        content_hash(&input),
        "the hash is of the original, so the same paste is found again"
    );
}

#[test]
fn req_img_1_a_small_image_is_never_enlarged() {
    let input = checkerboard(200, 100);
    let out = ingest(&input, &IngestOptions::default()).expect("ingest");
    assert_eq!((out.width, out.height, out.resized), (200, 100, false));
    assert_eq!(png_size(&out.bytes), (200, 100));
}

#[test]
fn req_img_1_svg_passes_through_byte_for_byte() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><circle r=\"4\"/></svg>".to_vec();
    let out = ingest(&svg, &IngestOptions::default()).expect("ingest");
    assert_eq!(
        (out.kind, out.format, out.width, out.height),
        (MediaKind::Svg, None, 0, 0)
    );
    assert_eq!(out.bytes, svg);
}

#[test]
fn req_img_1_unsupported_and_damaged_input_is_refused_with_a_reason() {
    let heic = padded(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic");
    assert!(
        matches!(
            ingest(&heic, &IngestOptions::default()),
            Err(MediaError::Unsupported(_))
        ),
        "HEIC is not supported"
    );
    let damaged = padded(b"\x89PNG\r\n\x1a\ngarbage garbage");
    assert!(matches!(
        ingest(&damaged, &IngestOptions::default()),
        Err(MediaError::Decode(_))
    ));
}

// ---- batch planning (REQ-IMG-2) -------------------------------------------------------------------------

fn items(paths: &[&str]) -> Vec<BatchItem> {
    paths
        .iter()
        .map(|p| BatchItem {
            path: p.to_string(),
        })
        .collect()
}

#[test]
fn req_img_2_a_conversion_plan_lists_renames_and_avoids_collisions() {
    let paths = [
        "a/photo.png",
        "a/pic.webp",
        "b/shot.JPG",
        "c/x.png",
        "c/x.jpg",
        "notes/readme.md",
        "icon.svg",
    ];
    let mut existing: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    existing.push("a/photo.webp".to_string());
    let plan = plan_batch(
        &items(&paths),
        &existing,
        &BatchOp::Convert(RasterFormat::WebP),
    );
    let steps: Vec<(&str, Option<&str>)> = plan
        .steps
        .iter()
        .map(|s| (s.path.as_str(), s.new_path.as_deref()))
        .collect();
    assert_eq!(
        steps,
        vec![
            ("a/photo.png", Some("a/photo-1.webp")),
            ("b/shot.JPG", Some("b/shot.webp")),
            ("c/x.png", Some("c/x.webp")),
            ("c/x.jpg", Some("c/x-1.webp")),
        ],
        "[A] a taken name gets -1, -2 before the extension; extensions are lowercase"
    );
    let skipped: Vec<&str> = plan.skipped.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        skipped,
        vec!["a/pic.webp", "notes/readme.md", "icon.svg"],
        "already WebP, not an image, SVG"
    );
    assert!(
        plan.skipped.iter().all(|(_, reason)| !reason.is_empty()),
        "every skip says why"
    );
}

#[test]
fn req_img_2_a_compression_plan_names_the_jpeg_xl_output() {
    let paths = ["a.png", "b.jpeg", "c.svg", "d.md"];
    let mut existing: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    existing.push("b.jxl".to_string());
    let plan = plan_batch(
        &items(&paths),
        &existing,
        &BatchOp::Compress { quality: 70 },
    );
    assert_eq!(
        plan.steps
            .iter()
            .map(|s| (s.path.as_str(), s.new_path.clone()))
            .collect::<Vec<_>>(),
        // D148: a compressed photograph is written as JPEG XL, so its name changes; a taken `.jxl`
        // gets the usual -1 suffix. Lossless formats keep their names.
        vec![("a.png", None), ("b.jpeg", Some("b-1.jxl".to_string()))]
    );
    assert_eq!(plan.skipped.len(), 2);
}

#[cfg(feature = "jpegxl")]
#[test]
fn req_img_2_compressing_a_jpeg_writes_a_renamed_jpeg_xl() {
    let paths = ["photo.jpg"];
    let existing = vec!["photo.jpg".to_string()];
    let op = BatchOp::Compress { quality: 90 };
    let plan = plan_batch(&items(&paths), &existing, &op);
    let photo = gradient_jpeg(16, 12);
    let run = run_batch(&plan, &op, |p| (p == "photo.jpg").then(|| photo.clone()));
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.done.len(), 1);
    assert_eq!(run.done[0].write_to, "photo.jxl");
    assert!(
        is_jxl(&run.done[0].bytes),
        "the bytes are JPEG XL, not JPEG"
    );
    let img = decode_jpegxl(&run.done[0].bytes).expect("the output decodes");
    assert_eq!((img.width, img.height), (16, 12));
}

#[test]
fn req_img_2_batch_compression_keeps_the_full_resolution() {
    // D178: a batch never shrinks a saved image either. The display size is a separate concern.
    let photo = checkerboard(300, 200);
    let plan = plan_batch(
        &items(&["large.png"]),
        &[],
        &BatchOp::Compress { quality: 82 },
    );
    let run = run_batch(&plan, &BatchOp::Compress { quality: 82 }, |p| {
        (p == "large.png").then(|| photo.clone())
    });
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.done.len(), 1);
    let out = decode_png(&run.done[0].bytes).expect("a PNG comes out");
    assert_eq!((out.width, out.height), (300, 200));
}

#[test]
fn req_img_2_svg_is_never_rasterized_or_written_as_jpeg_xl() {
    // D173: JPEG XL is for raster photographs only. A vector file is not a photo; changing it into
    // pixels would destroy what makes it a vector. The batch planner must skip it with that reason.
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"4\" height=\"4\"/></svg>";
    let plan = plan_batch(
        &items(&["figure.svg"]),
        &[],
        &BatchOp::Compress { quality: 90 },
    );
    assert!(plan.steps.is_empty(), "a vector file is not converted");
    assert_eq!(plan.skipped.len(), 1);
    assert!(
        plan.skipped[0].1.contains("vector"),
        "the reason says why: {:?}",
        plan.skipped[0]
    );

    let out = ingest(svg.as_bytes(), &IngestOptions::default()).expect("ingest the SVG");
    assert_eq!(out.kind, MediaKind::Svg);
    assert_eq!(out.format, None, "no raster format is assigned to an SVG");
    assert_eq!(out.bytes, svg.as_bytes(), "the vector bytes are untouched");
}

#[test]
fn req_img_2_converting_to_the_format_a_file_already_has_does_nothing() {
    let existing = vec!["a.jpeg".to_string()];
    let plan = plan_batch(
        &items(&["a.jpeg"]),
        &existing,
        &BatchOp::Convert(RasterFormat::Jpeg),
    );
    assert!(plan.steps.is_empty(), "a .jpeg is already a JPEG");
    assert_eq!(plan.skipped.len(), 1);
}

// ---- image editor pixel operations (REQ-IMG-4) -------------------------------------------------------------

fn numbered(width: u32, height: u32) -> Raster {
    Raster::from_fn(width, height, |x, y| [(y * width + x) as u8, 0, 0, 255])
}

fn ids(r: &Raster) -> Vec<u8> {
    (0..r.height)
        .flat_map(|y| (0..r.width).map(move |x| (x, y)))
        .map(|(x, y)| r.pixel(x, y)[0])
        .collect()
}

#[test]
fn req_img_4_rotation_turns_clockwise_in_quarter_turns() {
    let r = numbered(3, 2); // 0 1 2 / 3 4 5
    let once = rotate90(&r, 1);
    assert_eq!((once.width, once.height), (2, 3));
    assert_eq!(ids(&once), vec![3, 0, 4, 1, 5, 2]);
    let twice = rotate90(&r, 2);
    assert_eq!(
        (twice.width, twice.height, ids(&twice)),
        (3, 2, vec![5, 4, 3, 2, 1, 0])
    );
    assert_eq!(ids(&rotate90(&r, 3)), vec![2, 5, 1, 4, 0, 3]);
    assert_eq!(rotate90(&r, 4), r, "four quarter turns are the identity");
    assert_eq!(rotate90(&r, 5), once, "the count wraps");
    assert_eq!(rotate90(&r, 0), r);
}

#[test]
fn req_img_4_flips_mirror_one_axis() {
    let r = numbered(3, 2);
    assert_eq!(ids(&flip(&r, Axis::Horizontal)), vec![2, 1, 0, 5, 4, 3]);
    assert_eq!(ids(&flip(&r, Axis::Vertical)), vec![3, 4, 5, 0, 1, 2]);
    assert_eq!(
        flip(&flip(&r, Axis::Horizontal), Axis::Vertical),
        rotate90(&r, 2),
        "both flips are a half turn"
    );
}

#[test]
fn req_img_4_crop_cuts_a_rectangle_and_refuses_one_that_leaves_the_image() {
    let r = numbered(3, 2);
    let cut = crop(
        &r,
        Rect {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        },
    )
    .expect("crop");
    assert_eq!((cut.width, cut.height, ids(&cut)), (2, 2, vec![1, 2, 4, 5]));
    assert_eq!(
        crop(
            &r,
            Rect {
                x: 0,
                y: 0,
                width: 3,
                height: 2
            }
        )
        .expect("the whole image"),
        r
    );
    for bad in [
        Rect {
            x: 2,
            y: 0,
            width: 2,
            height: 1,
        },
        Rect {
            x: 0,
            y: 1,
            width: 1,
            height: 2,
        },
        Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 1,
        },
    ] {
        assert_eq!(crop(&r, bad), Err(MediaError::OutOfBounds), "{bad:?}");
    }
}

#[test]
fn req_img_4_resize_gives_the_exact_size_and_keeps_a_solid_color_solid() {
    let solid = Raster::from_fn(4, 4, |_, _| [9, 8, 7, 255]);
    let small = resize(&solid, 2, 3);
    assert_eq!((small.width, small.height), (2, 3));
    assert!((0..3).all(|y| (0..2).all(|x| small.pixel(x, y) == [9, 8, 7, 255])));
    let up = resize(&solid, 9, 9);
    assert_eq!((up.width, up.height), (9, 9));
    let floor = resize(&solid, 0, 0);
    assert_eq!(
        (floor.width, floor.height),
        (1, 1),
        "at least one pixel each way"
    );
}

#[test]
fn req_img_4_a_fixed_aspect_crop_is_the_largest_centered_rectangle() {
    assert_eq!(
        fixed_aspect_rect(1000, 600, 1, 1),
        Rect {
            x: 200,
            y: 0,
            width: 600,
            height: 600
        }
    );
    assert_eq!(
        fixed_aspect_rect(600, 1000, 16, 9),
        Rect {
            x: 0,
            y: 331,
            width: 600,
            height: 337
        }
    );
    assert_eq!(
        fixed_aspect_rect(1000, 600, 16, 9),
        Rect {
            x: 0,
            y: 19,
            width: 1000,
            height: 562
        }
    );
    assert_eq!(
        fixed_aspect_rect(100, 100, 1, 1),
        Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100
        }
    );
}

// ---- REQ-IMG-5: thumbnails are cached under .regolith/cache/ ------------------------------------------

#[test]
fn req_img_5_thumbnails_are_made_once_cached_by_content_and_never_enlarged() {
    use regolith_markdown_media::{
        Raster, ThumbnailCache, content_hash, encode_png, thumbnail_rel_path,
    };
    use regolith_markdown_testkit::tempdir::TempDir;
    let dir = TempDir::new("thumbs").expect("tempdir");
    let cache = ThumbnailCache::new(dir.path());
    let big = Raster::from_fn(200, 100, |x, y| [(x % 256) as u8, (y % 256) as u8, 40, 255]);
    let source = encode_png(&big);
    let path = cache.get_or_create(&source, 50).expect("thumbnail");
    let rel = thumbnail_rel_path(&content_hash(&source), 50);
    assert!(
        rel.starts_with(".regolith/cache/"),
        "the cache lives under .regolith/cache/"
    );
    assert_eq!(path, dir.path().join(&rel));
    let made = std::fs::read(&path).expect("file");
    let thumb = regolith_markdown_media::decode_png(&made).expect("png");
    assert_eq!(
        (thumb.width, thumb.height),
        (50, 25),
        "the long edge is 50 and the aspect is kept"
    );
    // A second call serves the file without making it again.
    std::fs::write(&path, &made).expect("same bytes");
    let again = cache.get_or_create(&source, 50).expect("cached");
    assert_eq!(again, path);
    // A changed image has its own thumbnail; the old one is not served for it.
    let changed = encode_png(&Raster::from_fn(200, 100, |_, _| [1, 2, 3, 255]));
    assert_ne!(cache.path_for(&changed, 50), path);
    // Small images are never enlarged.
    let tiny = encode_png(&Raster::from_fn(10, 10, |_, _| [9, 9, 9, 255]));
    let t = cache.get_or_create(&tiny, 50).expect("tiny");
    let t = regolith_markdown_media::decode_png(&std::fs::read(t).expect("file")).expect("png");
    assert_eq!((t.width, t.height), (10, 10));
    // Eviction is prune_to_cap's job (oldest-first within the cap), covered by
    // req_img_5_cache_is_pruned_to_the_cap_oldest_first below; the live-set prune API
    // it replaced had no production caller and was deleted (D350).
    assert!(path.is_file());
    // Anything that is not an image is refused, and nothing is written for it.
    assert!(cache.get_or_create(b"not an image", 50).is_err());
}

#[test]
fn req_img_5_jpeg_and_jpeg_xl_and_webp_sources_get_thumbnails() {
    use regolith_markdown_media::{Raster, ThumbnailCache, decode_png};
    use regolith_markdown_testkit::tempdir::TempDir;
    let dir = TempDir::new("thumbs-formats").expect("tempdir");
    let cache = ThumbnailCache::new(dir.path());
    let thumb_size = |source: &[u8], max_side: u32, what: &str| {
        let path = cache.get_or_create(source, max_side).expect(what);
        let thumb =
            decode_png(&std::fs::read(&path).expect("thumbnail file")).expect("thumbnail decodes");
        (thumb.width, thumb.height)
    };
    // JPEG: decoded through decode_jpeg_raster, so EXIF orientation turns the pixels; an oriented
    // 40x20 photo thumbnails to a portrait (10, 20), where a raw decode would give (20, 10).
    assert_eq!(
        thumb_size(&gradient_jpeg(40, 20), 20, "jpeg thumbnail"),
        (20, 10)
    );
    // The same photo with an EXIF orientation of 6 (rotate 90 degrees clockwise), built inline:
    // a little-endian TIFF holding only the orientation tag, in an APP1 segment after SOI.
    let mut tiff = b"II".to_vec();
    tiff.extend(42u16.to_le_bytes());
    tiff.extend(8u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x0112u16.to_le_bytes());
    tiff.extend(3u16.to_le_bytes());
    tiff.extend(1u32.to_le_bytes());
    tiff.extend(6u16.to_le_bytes());
    tiff.extend([0, 0]);
    tiff.extend(0u32.to_le_bytes());
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend(tiff);
    let jpeg = gradient_jpeg(40, 20);
    let mut oriented = vec![0xFF, 0xD8, 0xFF, 0xE1];
    oriented.extend(((payload.len() + 2) as u16).to_be_bytes());
    oriented.extend(payload);
    oriented.extend(&jpeg[2..]);
    assert_eq!(
        thumb_size(&oriented, 20, "oriented jpeg thumbnail"),
        (10, 20),
        "EXIF orientation 6 turns the thumbnail portrait, it does not lie sideways"
    );
    // JPEG XL: encoded by the crate's own encoder, decoded back by the dispatch. The encoder
    // exists without the feature (it refuses there), so this branch is runtime-gated instead.
    if cfg!(feature = "jpegxl") {
        let jxl_source = regolith_markdown_media::encode_jpegxl(
            &Raster::from_fn(40, 20, |x, y| [(x * 6) as u8, (y * 12) as u8, 40, 255]),
            regolith_markdown_media::LOSSLESS_QUALITY,
        )
        .expect("encode jpeg xl");
        assert!(regolith_markdown_media::is_jxl(&jxl_source));
        assert_eq!(thumb_size(&jxl_source, 20, "jpeg xl thumbnail"), (20, 10));
    }
    // WebP: built by the crate's own lossless batch encoder, decoded by the dispatch.
    let flat = Raster::from_fn(40, 20, |x, y| [(x * 6) as u8, (y * 12) as u8, 40, 255]);
    let webp = convert_one("flat.png", encode_png(&flat), RasterFormat::WebP);
    assert_eq!(thumb_size(&webp, 20, "webp thumbnail"), (20, 10));
}

#[test]
fn req_img_5_thumbnail_paths_carry_the_format_segment() {
    use regolith_markdown_media::{ThumbnailCache, content_hash, thumbnail_rel_path};
    use regolith_markdown_testkit::tempdir::TempDir;
    let hash = content_hash(b"some source bytes");
    let rel = thumbnail_rel_path(&hash, 48);
    assert!(
        rel.starts_with(".regolith/cache/thumbnails/thumb-v1/48/"),
        "the format segment leads the size bucket: {rel}"
    );
    assert_eq!(
        rel,
        format!(
            ".regolith/cache/thumbnails/thumb-v1/48/{}/{hash}.png",
            &hash[..2]
        )
    );
    let dir = TempDir::new("thumbs-segment").expect("tempdir");
    assert_eq!(
        ThumbnailCache::new(dir.path()).path_for(b"some source bytes", 48),
        dir.path().join(&rel),
        "path_for goes through thumbnail_rel_path"
    );
}

#[test]
fn req_img_5_cache_is_pruned_to_the_cap_oldest_first() {
    use regolith_markdown_media::ThumbnailCache;
    use regolith_markdown_testkit::tempdir::TempDir;
    let dir = TempDir::new("thumbs-cap").expect("tempdir");
    let cache = ThumbnailCache::new(dir.path());
    // Seed the nested tree directly, oldest first, like the extract cap test seeds its cache.
    let shard = dir.path().join(".regolith/cache/thumbnails/thumb-v1/48/aa");
    std::fs::create_dir_all(&shard).expect("cache shard");
    for (i, name) in ["old.png", "mid.png", "new.png"].iter().enumerate() {
        let path = shard.join(name);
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
    cache.prune_to_cap(150);
    assert!(
        !shard.join("old.png").exists(),
        "the oldest entry goes first"
    );
    assert!(
        !shard.join("mid.png").exists(),
        "eviction continues until within the cap"
    );
    assert!(shard.join("new.png").exists(), "the newest entry survives");
    // A zero cap is unbounded: nothing is evicted however large the tree grows.
    std::fs::write(shard.join("old.png"), vec![b'x'; 100]).expect("reseed");
    cache.prune_to_cap(0);
    assert!(shard.join("old.png").exists(), "a zero cap never prunes");
    assert!(shard.join("new.png").exists());
}

#[test]
fn req_img_5_an_unsupported_or_damaged_source_writes_nothing() {
    use regolith_markdown_media::{Raster, ThumbnailCache, ThumbnailError};
    use regolith_markdown_testkit::tempdir::TempDir;
    let dir = TempDir::new("thumbs-refused").expect("tempdir");
    let cache = ThumbnailCache::new(dir.path());
    // GIF has no thumbnail decoder: refused, however well-formed its header.
    let gif: &[u8] = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
    assert!(cache.get_or_create(gif, 48).is_err(), "GIF is refused");
    // A truncated PNG is damaged: refused by the decoder.
    let mut damaged = encode_png(&Raster::from_fn(4, 4, |_, _| [1, 2, 3, 255]));
    damaged.truncate(24);
    assert!(
        cache.get_or_create(&damaged, 48).is_err(),
        "damaged PNG is refused"
    );
    // A PNG header claiming more pixels than the budget is refused before decoding, by name.
    let mut huge = encode_png(&Raster::from_fn(4, 4, |_, _| [1, 2, 3, 255]));
    huge[16..20].copy_from_slice(&20_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&20_000u32.to_be_bytes());
    assert!(
        matches!(
            cache.get_or_create(&huge, 48),
            Err(ThumbnailError::Media(MediaError::Decode(reason))) if reason.contains("pixel budget")
        ),
        "an over-budget header is refused by the pixel budget"
    );
    // Nothing was written for any of them: no entry and no temp left anywhere in the cache.
    fn files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                files_under(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut left = Vec::new();
    files_under(dir.path(), &mut left);
    assert!(left.is_empty(), "refused sources write nothing: {left:?}");
}

// ---- the OCR test images (fixtures/ocr-corpus, from the Tesseract project; D8, REQ-OCR-2) -----------------

#[test]
fn the_ocr_corpus_images_decode_and_their_known_text_is_there() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ocr-corpus");
    for (image, truth) in [
        ("phototest.png", Some("phototest.truth.txt")),
        ("eurotext.png", Some("eurotext.truth.txt")),
        ("HelloGoogle.png", None),
    ] {
        let bytes = std::fs::read(dir.join(image)).expect("image");
        let raster = regolith_markdown_media::decode_png(&bytes).expect("decodes");
        assert!(
            raster.width >= 200 && raster.height >= 100,
            "{image}: {}x{}",
            raster.width,
            raster.height
        );
        let ink = raster.rgba.chunks(4).filter(|p| p[0] < 100).count();
        let paper = raster.rgba.chunks(4).filter(|p| p[0] > 200).count();
        assert!(
            ink > 200 && paper > 200,
            "{image}: ink {ink}, paper {paper}"
        );
        if let Some(truth) = truth {
            let text = std::fs::read_to_string(dir.join(truth)).expect("truth text");
            assert!(
                text.split_whitespace().count() >= 20,
                "{truth} holds real text"
            );
        }
    }
}

// ---- REQ-DRAW-1: SVG through resvg (D88) ----------------------------------------------------------------

#[test]
fn req_draw_1_a_simple_svg_rasterises_to_the_requested_size_and_colour() {
    use regolith_markdown_media::rasterize_svg;
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="#ff0000"/></svg>"##;
    let r = rasterize_svg(svg, 20, 20).expect("a valid SVG renders");
    assert_eq!((r.width, r.height), (20, 20));
    let centre: usize = (10 * 20 + 10) * 4;
    assert_eq!(
        &r.rgba[centre..centre + 4],
        &[255, 0, 0, 255],
        "the filled rectangle is red and opaque"
    );
    assert!(
        rasterize_svg(b"not an svg", 4, 4).is_err(),
        "damaged input is an error, not a blank image"
    );
    assert!(
        rasterize_svg(svg, 0, 4).is_err(),
        "an empty frame is out of bounds"
    );
}

#[test]
fn req_draw_1_a_cyclic_use_svg_is_a_decode_error_not_a_hang() {
    use regolith_markdown_media::rasterize_svg;
    // Item 7 investigation (usvg 0.49, the expander behind `rasterize_svg`): a direct
    // self-reference is skipped, an indirect ancestor cycle is detected, and a clean
    // two-id cycle (a uses b, b uses a) runs into usvg's depth cap and surfaces as a
    // `Decode` error. Either way it terminates — this test would hang, not fail, if a
    // future usvg removed the guard. No Regolith-side cycle guard is added.
    let cyclic = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><g id="a"><use href="#b"/></g><g id="b"><use href="#a"/></g><rect x="0" y="0" width="10" height="10" fill="#ff0000"/></svg>"##;
    assert!(
        matches!(rasterize_svg(cyclic, 10, 10), Err(MediaError::Decode(_))),
        "a cyclic <use> is a decode error, not a hang"
    );
    // A direct self-reference is skipped by usvg and the rest of the drawing renders.
    let self_ref = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><g id="g"><use href="#g"/><rect x="0" y="0" width="10" height="10" fill="#ff0000"/></g></svg>"##;
    let r = rasterize_svg(self_ref, 10, 10).expect("a self-referencing <use> is skipped");
    assert_eq!((r.width, r.height), (10, 10));
}

// ---- REQ-IMG-1 step 2: EXIF orientation applied, location removed (D88) -----------------------------------

/// A JPEG of a left-to-right, top-to-bottom gradient. Red grows with x.
fn gradient_jpeg(width: u32, height: u32) -> Vec<u8> {
    use image::codecs::jpeg::JpegEncoder;
    use image::{DynamicImage, Rgb, RgbImage};
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x * 40) as u8, (y * 40) as u8, 0])
    }));
    let mut out = Vec::new();
    JpegEncoder::new(&mut out)
        .encode_image(&img)
        .expect("encode the test photo");
    out
}

/// An EXIF block: a little-endian TIFF with the orientation, and optionally a GPS pointer to a latitude
/// reference, which is where a location lives.
#[cfg(feature = "jpegxl")]
fn exif_block(orientation: u16, with_gps: bool) -> Vec<u8> {
    let mut t: Vec<u8> = b"II".to_vec();
    t.extend(42u16.to_le_bytes());
    t.extend(8u32.to_le_bytes());
    let entries: u16 = if with_gps { 2 } else { 1 };
    t.extend(entries.to_le_bytes());
    // Orientation: tag 0x0112, SHORT, count 1, value in the first two bytes of the field.
    t.extend(0x0112u16.to_le_bytes());
    t.extend(3u16.to_le_bytes());
    t.extend(1u32.to_le_bytes());
    t.extend(orientation.to_le_bytes());
    t.extend([0, 0]);
    let gps_offset = 8 + 2 + 12 * entries as u32 + 4;
    if with_gps {
        // GPS IFD pointer: tag 0x8825, LONG, count 1.
        t.extend(0x8825u16.to_le_bytes());
        t.extend(4u16.to_le_bytes());
        t.extend(1u32.to_le_bytes());
        t.extend(gps_offset.to_le_bytes());
    }
    t.extend(0u32.to_le_bytes()); // no next IFD
    if with_gps {
        // GPS IFD: GPSLatitudeRef = "N", ASCII, count 2, value inline.
        t.extend(1u16.to_le_bytes());
        t.extend(0x0001u16.to_le_bytes());
        t.extend(2u16.to_le_bytes());
        t.extend(2u32.to_le_bytes());
        t.extend(b"N\0\0\0");
        t.extend(0u32.to_le_bytes());
    }
    let mut out = b"Exif\0\0".to_vec();
    out.extend(t);
    out
}

/// Inserts an APP1 segment with `payload` right after the start-of-image marker.
#[cfg(feature = "jpegxl")]
fn with_app1(jpeg: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend(((payload.len() + 2) as u16).to_be_bytes());
    out.extend(payload);
    out.extend(&jpeg[2..]);
    out
}

#[cfg(feature = "jpegxl")]
#[test]
fn req_img_1_exif_orientation_is_applied_and_location_is_stripped_from_jpeg_xl_output() {
    use regolith_markdown_media::{jpeg_exif_orientation, strip_metadata};
    let (w, h) = (4u32, 2u32);
    for orientation in 1..=8u16 {
        let src = with_app1(&gradient_jpeg(w, h), &exif_block(orientation, true));
        assert_eq!(
            jpeg_exif_orientation(&src),
            Some(orientation),
            "the test photo carries its orientation"
        );
        // D148: the JPEG is read, but what comes out is JPEG XL — never another JPEG.
        let out = normalize_photo(&src, 95).expect("a photo with orientation normalizes");
        assert!(
            is_jxl(&out),
            "orientation {orientation}: the output is JPEG XL"
        );
        let img = decode_jpegxl(&out).expect("the JPEG XL decodes");
        let (ew, eh) = if orientation >= 5 { (h, w) } else { (w, h) };
        assert_eq!(
            (img.width, img.height),
            (ew, eh),
            "orientation {orientation} turns the pixels"
        );
        assert_eq!(
            jpeg_exif_orientation(&out),
            None,
            "orientation {orientation}: a JPEG XL file carries no EXIF tag"
        );
        assert!(
            !out.windows(4).any(|x| x == b"Exif"),
            "orientation {orientation}: no EXIF block is left"
        );
        assert!(
            !out.windows(2).any(|x| x == [0xFF, 0xE1]),
            "orientation {orientation}: no APP1 segment is left"
        );
        assert!(
            !out.windows(11).any(|x| x == b"GPSLatitude"),
            "orientation {orientation}: no GPS block is left"
        );
    }
    // 180 degrees: the top-left of the output is the bottom-right of the input. Red there is 3 * 40.
    let src = with_app1(&gradient_jpeg(w, h), &exif_block(3, false));
    let out = decode_jpegxl(&normalize_photo(&src, 95).expect("normalize")).expect("decode");
    let red = out.pixel(0, 0)[0] as i32;
    assert!(
        (red - 120).abs() < 40,
        "the top-left pixel moved: red {red}, want about 120"
    );
    // Metadata stripping alone still works on a JPEG that the caller keeps as input.
    let stripped = strip_metadata(&src).expect("a JPEG");
    assert!(!stripped.windows(4).any(|x| x == b"Exif"));
    assert!(image::load_from_memory(&stripped).is_ok());
}

#[test]
fn req_img_1_ordinary_jpeg_output_is_removed_but_jpeg_input_still_decodes() {
    // D148: no caller can ask the encoder for a JPEG file any more. The refusal is a real error, not
    // a silent fallback to another format.
    let jpeg = gradient_jpeg(4, 4);
    // The plan works by extension, so use a .png name for the plan and give it JPEG bytes: the
    // decoder sniffs the content. Converting .jpg to .jpg would be skipped as "already JPEG".
    let items = [BatchItem {
        path: "photo.png".to_string(),
    }];
    let existing = vec!["photo.png".to_string()];
    let op = BatchOp::Convert(RasterFormat::Jpeg);
    let plan = plan_batch(&items, &existing, &op);
    let run = run_batch(&plan, &op, |p| (p == "photo.png").then(|| jpeg.clone()));
    assert_eq!(run.done.len(), 0, "no JPEG is written");
    assert_eq!(run.failed.len(), 1);
    assert!(
        format!("{:?}", run.failed[0].1).contains("JPEG output was removed by D148"),
        "the reason names the decision: {:?}",
        run.failed[0]
    );
    // JPEG input stays readable: detection and decoding are unchanged.
    assert_eq!(
        detect_kind("photo.png", &jpeg),
        MediaKind::Raster(RasterFormat::Jpeg),
        "a JPEG named .png is still recognized by its bytes"
    );
    let decoded = decode_jpeg_raster(&jpeg).expect("JPEG still decodes");
    assert_eq!((decoded.width, decoded.height), (4, 4));
}

// ---- REQ-IMG-2: a batch run does exactly its dry run (D88) ----------------------------------------------

#[test]
fn req_img_2_a_batch_run_does_exactly_the_steps_of_its_dry_run() {
    use regolith_markdown_media::{BatchItem, BatchOp, RasterFormat, plan_batch, run_batch};
    let photo = gradient_jpeg(8, 8);
    let items: Vec<BatchItem> = ["a/photo.jpg", "b/notes.md", "c/pic.jpeg"]
        .iter()
        .map(|p| BatchItem {
            path: p.to_string(),
        })
        .collect();
    let existing: Vec<String> = ["a/photo.jpg", "b/notes.md", "c/pic.jpeg", "a/photo.png"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    let op = BatchOp::Convert(RasterFormat::Png);
    let plan = plan_batch(&items, &existing, &op);
    let run = run_batch(&plan, &op, |_| Some(photo.clone()));
    assert!(run.failed.is_empty(), "every step ran: {:?}", run.failed);
    assert_eq!(
        run.done.len(),
        plan.steps.len(),
        "one result per planned step"
    );
    for (out, step) in run.done.iter().zip(&plan.steps) {
        assert_eq!(out.path, step.path, "the result is for the planned file");
        assert_eq!(
            out.write_to,
            step.new_path.clone().unwrap_or_else(|| step.path.clone())
        );
        assert_eq!(
            &out.bytes[..4],
            &[0x89, b'P', b'N', b'G'],
            "the output is a PNG"
        );
    }
    assert!(
        run.done.iter().all(|o| o.path != "b/notes.md"),
        "a note is not a raster: the plan skips it"
    );
    assert!(
        plan.steps
            .iter()
            .all(|s| s.new_path.as_deref() != Some("a/photo.png")),
        "the plan does not write over a taken name"
    );
}

// ---- REQ-IMG-1: encoding by policy (D89) ------------------------------------------------------------

/// A deterministic photograph: a smooth gradient with a little noise, so it is neither flat colour nor
/// random. The noise comes from a fixed linear congruential generator, so every run sees the same pixels.
#[cfg(feature = "jpegxl")]
fn photo_fixture(w: u32, h: u32) -> Raster {
    let mut state: u32 = 0x9e37_79b9;
    let noise: Vec<i32> = (0..w * h)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 29) as i32 - 4
        })
        .collect();
    Raster::from_fn(w, h, |x, y| {
        let n = noise[(y * w + x) as usize];
        let r = (x * 255 / w) as i32 + n;
        let g = (y * 255 / h) as i32 + n;
        let b = ((x + y) * 127 / (w + h)) as i32 + n;
        [
            r.clamp(0, 255) as u8,
            g.clamp(0, 255) as u8,
            b.clamp(0, 255) as u8,
            255,
        ]
    })
}

/// Run a one-file batch on `bytes` named `name`, converting to `target`, and return the output bytes.
/// Conversions to JPEG use the batch's fixed quality.
fn convert_one(name: &str, bytes: Vec<u8>, target: RasterFormat) -> Vec<u8> {
    let items = [BatchItem {
        path: name.to_string(),
    }];
    let existing = vec![name.to_string()];
    let op = BatchOp::Convert(target);
    let plan = plan_batch(&items, &existing, &op);
    let run = run_batch(&plan, &op, |p| (p == name).then(|| bytes.clone()));
    assert!(run.failed.is_empty(), "the batch failed: {:?}", run.failed);
    assert_eq!(run.done.len(), 1, "one file was converted");
    run.done[0].bytes.clone()
}

#[cfg(feature = "jpegxl")]
#[test]
fn req_img_1_photographs_become_lossy_jpeg_xl_within_the_size_tolerance() {
    // D148: the lossy output is JPEG XL. The size tolerance [A] is: a photograph becomes JPEG XL at
    // most 75% of its PNG size, and a lower quality is never larger than a higher one.
    let photo = photo_fixture(160, 120);
    let png = encode_png(&photo);
    let jxl = convert_one("photo.png", png.clone(), RasterFormat::JpegXl);
    assert!(
        jxl.len() * 100 <= png.len() * 75,
        "the JPEG XL is {} bytes, the PNG {} bytes; allowed: 75%",
        jxl.len(),
        png.len()
    );
    assert!(
        is_jxl(&jxl),
        "the output is a JPEG XL codestream or container"
    );
    let lower = encode_jpegxl(&photo, 40).expect("the same photo encodes at quality 40");
    assert!(
        lower.len() <= jxl.len(),
        "quality 40 ({} bytes) is not larger than the batch's quality ({} bytes)",
        lower.len(),
        jxl.len()
    );
}

#[cfg(feature = "jpegxl")]
#[test]
fn req_img_1_jpeg_xl_lossless_round_trips_every_pixel() {
    // D148: lossless JPEG XL is one of the two forms the app writes. Quality 100 maps to libjxl
    // distance 0, which must give the pixels back exactly, including alpha.
    let raster = Raster::from_fn(37, 29, |x, y| {
        [
            (x * 7) as u8,
            (y * 9) as u8,
            ((x ^ y) * 3) as u8,
            (x + y) as u8,
        ]
    });
    let encoded = encode_jpegxl(&raster, LOSSLESS_QUALITY).expect("lossless JPEG XL");
    assert!(is_jxl(&encoded));
    let back = decode_jpegxl(&encoded).expect("the lossless file decodes");
    assert_eq!(back, raster, "every RGBA pixel round-trips exactly");
}

#[cfg(feature = "jpegxl")]
#[test]
fn req_img_1_a_jpeg_photo_ingests_as_jpeg_xl_without_its_location() {
    // D148: ingest writes photographs as JPEG XL, applies the orientation and drops the metadata.
    let src = with_app1(&gradient_jpeg(8, 4), &exif_block(6, true));
    let out = ingest(
        &src,
        &IngestOptions {
            lossy_quality: 90,
            ..IngestOptions::default()
        },
    )
    .expect("ingest");
    assert_eq!(
        out.kind,
        MediaKind::Raster(RasterFormat::Jpeg),
        "the input was a JPEG"
    );
    assert_eq!(
        out.format,
        Some(RasterFormat::JpegXl),
        "the output is JPEG XL"
    );
    assert!(is_jxl(&out.bytes), "the bytes really are JPEG XL");
    assert!(out.orientation_applied && out.stripped_location);
    let img = decode_jpegxl(&out.bytes).expect("the output decodes");
    assert_eq!((img.width, img.height, out.width, out.height), (4, 8, 4, 8));
    assert!(!out.bytes.windows(4).any(|x| x == b"Exif"));
}

#[test]
fn req_img_1_flat_images_stay_lossless_as_webp() {
    // A flat screenshot-like image goes PNG to WebP to PNG and comes back with the same pixels.
    let flat = Raster::from_fn(64, 48, |x, y| {
        if (x / 8 + y / 8) % 2 == 0 {
            [255, 255, 255, 255]
        } else {
            [30, 90, 200, 255]
        }
    });
    let webp = convert_one("flat.png", encode_png(&flat), RasterFormat::WebP);
    assert!(
        webp.len() >= 12 && &webp[0..4] == b"RIFF" && &webp[8..12] == b"WEBP",
        "the output is a WebP container"
    );
    let back = convert_one("flat.webp", webp, RasterFormat::Png);
    let decoded = decode_png(&back).expect("a PNG the crate wrote decodes");
    assert_eq!(
        decoded, flat,
        "WebP is lossless here: the pixels round-trip exactly"
    );
}

// ---- REQ-IMG-4: editor operations (D89) -------------------------------------------------------------

/// Compare a raster with a golden image (PNG under `tests/golden/`). A golden that does not exist yet is created from
/// the raster (look at it before committing it); one that exists and differs fails the test and is never overwritten.
/// A deliberate change of the expected image is made by giving it a new name (`..._v2`) in the same commit.
fn golden_check(name: &str, raster: &Raster) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let store = GoldenStore::new(&dir);
    let image = GoldenImage {
        width: raster.width,
        height: raster.height,
        rgba: raster.rgba.clone(),
    };
    match store.check(name, &image, &Tolerance::SMALL) {
        Ok(GoldenOutcome::Matched) => {}
        Ok(GoldenOutcome::Created(path) | GoldenOutcome::Updated(path)) => {
            eprintln!(
                "golden written: {} (look at it before committing it)",
                path.display()
            );
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn req_img_4_a_quarter_turn_given_as_an_angle_is_the_exact_quarter_turn() {
    let r = Raster::from_fn(3, 2, |x, y| [x as u8, y as u8, 7, 255]);
    assert_eq!(rotate_free(&r, 90.0, [0; 4]), rotate90(&r, 1));
    assert_eq!(rotate_free(&r, 270.0, [0; 4]), rotate90(&r, 3));
    assert_eq!(rotate_free(&r, -90.0, [0; 4]), rotate90(&r, 3));
}

#[test]
fn req_img_4_undo_and_redo_restore_each_step_and_a_new_change_clears_redo() {
    let base = Raster::from_fn(4, 4, |x, _| [x as u8 * 60, 0, 0, 255]);
    let mut s = EditSession::new(base.clone());
    s.flip(Axis::Horizontal);
    let flipped = s.current().clone();
    s.annotate(&[Annotation::Marker {
        center: (2.0, 2.0),
        number: 3,
        radius: 2.0,
        color: [0, 0, 255, 255],
    }]);
    let marked = s.current().clone();
    assert!(s.undo());
    assert_eq!(s.current(), &flipped, "undo goes back one step");
    assert!(s.redo());
    assert_eq!(s.current(), &marked, "redo goes forward one step");
    assert!(s.undo());
    s.resize(2, 2);
    assert!(
        !s.can_redo(),
        "a new change after an undo clears the redo steps"
    );
    assert!(s.undo(), "the resize can be undone");
    assert_eq!(
        s.current(),
        &flipped,
        "and that goes back to the flipped image"
    );
    assert!(s.undo());
    assert_eq!(s.current(), &base, "the start is restored");
}

#[test]
fn req_img_4_editor_annotations_are_pixel_stable() {
    // Golden: tests/golden/img/editor_annotations_v2.png (v1 showed the two-digit marker spilling out of its disc; see
    // CHANGELOG 0.3.3).
    let base = Raster::from_fn(120, 90, |x, y| [(x * 2) as u8, (y * 2) as u8, 128, 255]);
    let scene = apply_annotations(
        &base,
        &[
            Annotation::Rectangle {
                rect: Rect {
                    x: 6,
                    y: 6,
                    width: 40,
                    height: 24,
                },
                width: 2.0,
                color: [220, 30, 30, 255],
            },
            Annotation::Ellipse {
                rect: Rect {
                    x: 56,
                    y: 6,
                    width: 40,
                    height: 24,
                },
                width: 2.0,
                color: [30, 160, 30, 255],
            },
            Annotation::Line {
                from: (6.5, 40.5),
                to: (110.5, 40.5),
                width: 3.0,
                color: [0, 0, 0, 255],
            },
            Annotation::Pen {
                points: vec![(10.0, 60.0), (30.0, 50.0), (50.0, 70.0), (70.0, 55.0)],
                width: 2.0,
                color: [255, 255, 255, 255],
            },
            Annotation::Highlighter {
                points: vec![(60.0, 75.0), (110.0, 75.0)],
                width: 8.0,
                color: [255, 230, 0, 110],
            },
            Annotation::Blur {
                rect: Rect {
                    x: 90,
                    y: 50,
                    width: 20,
                    height: 20,
                },
                radius: 3,
            },
            Annotation::Pixelate {
                rect: Rect {
                    x: 0,
                    y: 80,
                    width: 30,
                    height: 10,
                },
                block: 4,
            },
            Annotation::Marker {
                center: (100.0, 20.0),
                number: 12,
                radius: 9.0,
                color: [20, 20, 200, 255],
            },
        ],
    );
    golden_check("img/editor_annotations_v2", &scene);
}

#[test]
fn req_img_4_text_annotation_is_pixel_stable() {
    // Golden: tests/golden/img/text_annotation.png. The face is compiled in (D231), so the image
    // cannot change with the fonts installed on the machine.
    let base = Raster::from_fn(200, 80, |x, y| [40 + x as u8 / 2, 40 + y as u8, 80, 255]);
    let scene = apply_annotations(
        &base,
        &[
            Annotation::Text {
                at: (8.0, 28.0),
                text: "Regolith 1.0".to_string(),
                size: 22.0,
                color: [255, 255, 255, 255],
            },
            Annotation::Text {
                at: (8.0, 58.0),
                text: "Small label".to_string(),
                size: 14.0,
                color: [255, 220, 0, 255],
            },
            Annotation::Text {
                at: (120.0, 62.0),
                text: "42".to_string(),
                size: 28.0,
                color: [0, 0, 0, 160],
            },
        ],
    );
    golden_check("img/text_annotation", &scene);
}

#[test]
fn req_img_4_free_rotation_is_pixel_stable() {
    // Golden: tests/golden/img/free_rotation_30.png.
    let src = Raster::from_fn(40, 30, |x, y| {
        if (x / 5 + y / 5) % 2 == 0 {
            [250, 250, 250, 255]
        } else {
            [10, 40, 90, 255]
        }
    });
    golden_check(
        "img/free_rotation_30",
        &rotate_free(&src, 30.0, [255, 255, 255, 0]),
    );
}

// ---- REQ-DRAW-1: SVG golden images (D89, step C of the 0.2.18 brief) -------------------------------

/// A drawing with rectangles, a circle, a filled and stroked path, and a dashed line. No text: text
/// needs fonts, and the golden must not depend on the machine's fonts.
const GOLDEN_SVG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60" viewBox="0 0 80 60">
<rect x="4" y="4" width="32" height="20" fill="#2a6fdb"/>
<circle cx="56" cy="16" r="12" fill="#e0a000"/>
<path d="M4 56 L24 36 L36 48 L48 30 L76 56 Z" fill="#3c9a3c" stroke="#103010" stroke-width="2"/>
<line x1="4" y1="44" x2="76" y2="44" stroke="#c02020" stroke-width="1.5" stroke-dasharray="3 2"/>
</svg>"##;

#[test]
fn req_draw_1_the_drawing_keeps_its_colours_at_two_sizes() {
    // The centre of the blue rectangle is the same colour at 1x and at 2x: scaling changes the size of the
    // drawing, not its colours. The centres are well inside the shape, so antialiasing does not reach them.
    let small = rasterize_svg(GOLDEN_SVG, 80, 60).expect("the drawing renders at 80 by 60");
    let large = rasterize_svg(GOLDEN_SVG, 160, 120).expect("the drawing renders at 160 by 120");
    assert_eq!(small.pixel(20, 14), [42, 111, 219, 255], "blue at 1x");
    assert_eq!(large.pixel(40, 28), [42, 111, 219, 255], "blue at 2x");
    assert_eq!(
        large.pixel(112, 32),
        [224, 160, 0, 255],
        "the circle's centre is amber at 2x"
    );
}

#[test]
fn req_draw_1_svg_golden_scene_is_pixel_stable() {
    // Golden: tests/golden/svg/shapes_160x120.png. See tests/golden/README.md for how it is made.
    let r = rasterize_svg(GOLDEN_SVG, 160, 120).expect("the drawing renders at 160 by 120");
    golden_check("svg/shapes_160x120", &r);
}

#[cfg(unix)]
#[test]
fn req_img_5_a_cache_folder_that_is_a_link_is_never_pruned_or_written() {
    use regolith_markdown_media::ThumbnailCache;
    use regolith_markdown_testkit::tempdir::TempDir;
    // Each part of the path can be the link: a vault from somebody else decides that.
    for linked in [
        ".regolith",
        ".regolith/cache",
        ".regolith/cache/thumbnails",
        ".regolith/cache/thumbnails/thumb-v1",
    ] {
        let dir = TempDir::new("thumbs-link").expect("tempdir");
        let vault = dir.path().join("vault");
        let mine = dir.path().join("my pictures");
        let deep = mine.join("cache/thumbnails/thumb-v1");
        std::fs::create_dir_all(&deep).expect("the user's folder");
        for folder in [
            &mine,
            &mine.join("cache"),
            &mine.join("cache/thumbnails"),
            &deep,
        ] {
            std::fs::write(folder.join("holiday.png"), vec![b'x'; 100]).expect("a picture");
        }
        let link = vault.join(linked);
        std::fs::create_dir_all(link.parent().expect("parent")).expect("vault");
        std::os::unix::fs::symlink(&mine, &link).expect("the planted link");
        let cache = ThumbnailCache::new(&vault);
        let before = regolith_markdown_testkit::tempdir::tree_digest(&mine).expect("digest");
        cache.prune_to_cap(1);
        let raster = regolith_markdown_media::Raster {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        };
        let stored = cache.get_or_create_raster("aabb", &raster, 48);
        let after = regolith_markdown_testkit::tempdir::tree_digest(&mine).expect("digest");
        if linked.ends_with("thumb-v1") {
            // Below the pruned folder a link is an entry, and entries are never followed.
            assert_eq!(before, after, "{linked}: files outside the vault changed");
            continue;
        }
        assert!(stored.is_err(), "{linked}: wrote through the link");
        assert_eq!(before, after, "{linked}: files outside the vault changed");
    }
}
