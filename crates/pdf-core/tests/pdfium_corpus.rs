//! REQ-PDF-1: the shipped PDFium backend over `fixtures/pdf-corpus`.
//!
//! Two tests:
//!
//! * every corpus file opens and draws page 1, or fails with a stated reason, never a panic;
//!   `pdfium-baseline.txt` records what each did, so a file that drew before and stops drawing fails;
//! * a representative set (text, forms, annotations, a big table, a scanned photo, a linearised file,
//!   generated math, generated CJK and a 400-page document) is rendered at 144 dpi and compared with
//!   Poppler's `pdftoppm`, a reference renderer that is not ours, with a pixel threshold.
//!
//! Both need the PDFium library (`REGOLITH_PDFIUM` or the usual candidates) and the second needs
//! `pdftoppm`; without them the test prints NOT RUN and returns, never that it passed. Run with
//! `cargo test -p regolith-markdown-pdf-core --features pdfium --test pdfium_corpus -- --nocapture`.
#![cfg(feature = "pdfium")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use regolith_markdown_pdf_core::{PdfBackend, PdfiumBackend};
use regolith_markdown_testkit::tempdir::scratch_root;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pdf-corpus")
}

fn variant(debug: &str) -> String {
    debug
        .split(['(', ' ', '{'])
        .next()
        .unwrap_or(debug)
        .to_string()
}

/// What the backend did with one corpus file, as a stable short string for the baseline.
fn outcome(backend: &PdfiumBackend, bytes: &[u8]) -> String {
    match backend.open(bytes, None) {
        Err(e) => format!("error:open:{}", variant(&format!("{e:?}"))),
        Ok(doc) => {
            if doc.page_count() == 0 {
                return "ok:no pages".to_string();
            }
            // The outline walk runs too: a damaged file must fail with a reason there, not
            // hang or grow without bound on a circular bookmark chain.
            let _ = doc.outline();
            match doc.render(0, 0.5) {
                Ok(image) if image.rgba.len() == (image.width * image.height * 4) as usize => {
                    "ok".to_string()
                }
                Ok(_) => "error:render:wrong buffer size".to_string(),
                Err(e) => format!("error:render:{}", variant(&format!("{e:?}"))),
            }
        }
    }
}

#[test]
fn req_pdf_1_every_corpus_file_draws_or_fails_with_a_reason_in_pdfium() {
    let Ok(backend) = PdfiumBackend::new() else {
        println!("NOT RUN: the PDFium library is not available (set REGOLITH_PDFIUM)");
        return;
    };
    let dir = corpus();
    let mut files: Vec<String> = fs::read_dir(&dir)
        .expect("corpus folder")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".pdf"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 100,
        "the corpus is there: {} files",
        files.len()
    );

    let mut now: BTreeMap<String, String> = BTreeMap::new();
    for name in &files {
        let bytes = fs::read(dir.join(name)).expect("file");
        now.insert(name.clone(), outcome(&backend, &bytes));
    }
    let ok = now.values().filter(|v| v.starts_with("ok")).count();
    println!(
        "REQ-PDF-1 (pdfium): {} files, {ok} draw, {} fail with a reason",
        files.len(),
        files.len() - ok
    );

    let baseline_path = dir.join("pdfium-baseline.txt");
    let table = |m: &BTreeMap<String, String>| {
        let mut out =
            String::from("# What PDFium did with each corpus file when this was accepted.\n");
        for (k, v) in m {
            out.push_str(&format!("{k}\t{v}\n"));
        }
        out
    };
    if std::env::var_os("REGOLITH_UPDATE_BASELINE").is_some() || !baseline_path.exists() {
        fs::write(&baseline_path, table(&now)).expect("write baseline");
        println!("baseline written to {}; commit it", baseline_path.display());
        return;
    }
    let before: BTreeMap<String, String> = fs::read_to_string(&baseline_path)
        .expect("baseline")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let regressions: Vec<String> = now
        .iter()
        .filter(|(k, v)| {
            before.get(*k).is_some_and(|b| b.starts_with("ok")) && !v.starts_with("ok")
        })
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    let added: Vec<&String> = now.keys().filter(|k| !before.contains_key(*k)).collect();
    assert!(
        regressions.is_empty(),
        "files that used to draw and no longer do: {regressions:#?}"
    );
    assert!(
        added.is_empty(),
        "new corpus files have no baseline entry: {added:?}; run with REGOLITH_UPDATE_BASELINE=1"
    );
}

/// One representative file per kind of content. Single page, except `hello_world_2_pages`, where page
/// 1 is rendered in both renderers.
const REFERENCE_SET: &[&str] = &[
    "hello_world.pdf",
    "hello_world_2_pages.pdf",
    "cropped_text.pdf",
    "font_weight.pdf",
    "latin_extended.pdf",
    "annotation_highlight_square_with_ap.pdf",
    "form_object_with_text.pdf",
    "bigtable_mini.pdf",
    "scanned-phototest.pdf",
    "black.pdf",
    "click_form.pdf",
    "feature_linearized_loading.pdf",
    // The generated content fixtures (SOURCES.md): math, CJK and a many-page document.
    "math-formulae.pdf",
    "cjk.pdf",
    "large-400-pages.pdf",
];

/// A binary PPM (P6) image: `width * height * 3` bytes after the header.
struct Ppm {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

/// Parse a binary PPM. `pdftoppm` writes one by default; it is a tiny format and needs no decoder crate.
fn parse_ppm(bytes: &[u8]) -> Option<Ppm> {
    let mut fields: Vec<&[u8]> = Vec::new();
    let mut pos = 0;
    while fields.len() < 4 && pos < bytes.len() {
        // Skip whitespace and `#` comments between header fields.
        while pos < bytes.len() && (bytes[pos].is_ascii_whitespace() || bytes[pos] == b'#') {
            if bytes[pos] == b'#' {
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
            }
            pos += 1;
        }
        let start = pos;
        while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        fields.push(&bytes[start..pos]);
    }
    if fields.len() != 4 || fields[0] != b"P6" {
        return None;
    }
    let width: usize = std::str::from_utf8(fields[1]).ok()?.parse().ok()?;
    let height: usize = std::str::from_utf8(fields[2]).ok()?.parse().ok()?;
    let maxval: usize = std::str::from_utf8(fields[3]).ok()?.parse().ok()?;
    if maxval != 255 {
        return None;
    }
    pos += 1; // one whitespace byte after the maxval
    let expected = width * height * 3;
    let rgb = bytes.get(pos..pos + expected)?.to_vec();
    Some(Ppm { width, height, rgb })
}

/// The overlap of two images when `a` is compared with `b` shifted by `(dx, dy)`, in pixels.
fn overlap(
    a_width: usize,
    a_height: usize,
    b_width: usize,
    b_height: usize,
    dx: i32,
    dy: i32,
) -> Option<(usize, usize, usize, usize)> {
    let x0 = (-dx).max(0) as usize;
    let y0 = (-dy).max(0) as usize;
    let x1 = (b_width as i32 - dx).min(a_width as i32);
    let y1 = (b_height as i32 - dy).min(a_height as i32);
    if x1 <= x0 as i32 || y1 <= y0 as i32 {
        return None;
    }
    Some((x0, y0, x1 as usize, y1 as usize))
}

/// Compare the overlap of two images at a shift: mean absolute channel difference (0 to 255) and the
/// share of pixels where any channel differs by more than 64.
#[allow(clippy::too_many_arguments)]
fn difference(
    a: &[u8],
    a_width: usize,
    a_height: usize,
    b: &[u8],
    b_width: usize,
    b_height: usize,
    dx: i32,
    dy: i32,
) -> Option<(f64, f64)> {
    let (x0, y0, x1, y1) = overlap(a_width, a_height, b_width, b_height, dx, dy)?;
    let pixels = (x1 - x0) * (y1 - y0);
    let mut total = 0u64;
    let mut different = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * a_width + x;
            let j = (y as i32 + dy) as usize * b_width + (x as i32 + dx) as usize;
            let mut worst = 0u8;
            for c in 0..3 {
                let delta = (a[i * 4 + c] as i32 - b[j * 3 + c] as i32).unsigned_abs() as u8;
                total += delta as u64;
                worst = worst.max(delta);
            }
            if worst > 64 {
                different += 1;
            }
        }
    }
    Some((
        total as f64 / (pixels * 3) as f64,
        different as f64 / pixels as f64,
    ))
}

/// The same comparison over `block` by `block` averages. Downsampling by a small block first keeps
/// two rasterisers' different antialiasing and image resampling from reading as a content difference,
/// while a missing, misplaced or wrongly coloured element still moves a block average.
#[allow(clippy::too_many_arguments)]
fn block_difference(
    a: &[u8],
    a_width: usize,
    a_height: usize,
    b: &[u8],
    b_width: usize,
    b_height: usize,
    dx: i32,
    dy: i32,
    block: usize,
) -> Option<(f64, f64)> {
    let (x0, y0, x1, y1) = overlap(a_width, a_height, b_width, b_height, dx, dy)?;
    let width = x1 - x0;
    let height = y1 - y0;
    if block == 0 || width < block || height < block {
        return None;
    }
    let blocks_x = width / block;
    let blocks_y = height / block;
    let mut total = 0.0f64;
    let mut different = 0usize;
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let mut sum = [0u64; 3];
            for y in y0 + by * block..y0 + (by + 1) * block {
                for x in x0 + bx * block..x0 + (bx + 1) * block {
                    let i = y * a_width + x;
                    let j = (y as i32 + dy) as usize * b_width + (x as i32 + dx) as usize;
                    for c in 0..3 {
                        sum[c] += (a[i * 4 + c] as i32 - b[j * 3 + c] as i32).unsigned_abs() as u64;
                    }
                }
            }
            let mean = sum.map(|s| s as f64 / (block * block) as f64);
            total += mean[0] + mean[1] + mean[2];
            if mean.iter().any(|&m| m > 24.0) {
                different += 1;
            }
        }
    }
    let blocks = blocks_x * blocks_y;
    Some((
        total / (blocks * 3) as f64,
        different as f64 / blocks as f64,
    ))
}

/// The best of the nine shifts within one pixel. Two rasterisers place a crop box or an image on a
/// slightly different pixel edge; a one-pixel registration difference is not a content difference,
/// while a missing or misplaced element still shows at every shift.
#[allow(clippy::type_complexity)]
fn aligned(
    a: &[u8],
    a_width: usize,
    a_height: usize,
    b: &[u8],
    b_width: usize,
    b_height: usize,
) -> ((f64, f64), (f64, f64), i32, i32) {
    let mut best = (f64::MAX, 0.0, 0, 0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            if let Some((mean, different)) =
                block_difference(a, a_width, a_height, b, b_width, b_height, dx, dy, 4)
                && mean < best.0
            {
                best = (mean, different, dx, dy);
            }
        }
    }
    let (_, _, dx, dy) = best;
    let pixels =
        difference(a, a_width, a_height, b, b_width, b_height, dx, dy).unwrap_or((f64::MAX, 1.0));
    (pixels, (best.0, best.1), dx, dy)
}

#[test]
fn req_pdf_1_pdfium_render_matches_the_reference_renderer_on_a_representative_set() {
    let Ok(backend) = PdfiumBackend::new() else {
        println!("NOT RUN: the PDFium library is not available (set REGOLITH_PDFIUM)");
        return;
    };
    if Command::new("pdftoppm").arg("-v").output().is_err() {
        println!("NOT RUN: pdftoppm (Poppler) is not installed, so there is no reference renderer");
        return;
    }
    let dir = corpus();
    let scratch = scratch_root().join(format!("regolith-pdf-ref-{}", std::process::id()));
    fs::create_dir_all(&scratch).expect("scratch folder");
    let mut failures: Vec<String> = Vec::new();
    for name in REFERENCE_SET {
        let path = dir.join(name);
        let bytes = fs::read(&path).expect("corpus file");
        let doc = match backend.open(&bytes, None) {
            Ok(doc) => doc,
            Err(e) => {
                failures.push(format!("{name}: our backend did not open it: {e:?}"));
                continue;
            }
        };
        let (width, height) = doc.page_size(0).expect("page size");
        // 144 dpi: an exact multiple of the 72 dpi page unit, so both rasterisers land on the
        // same grid, and the scanned page's embedded 150 dpi JPEG is close to native.
        let ours = doc.render(0, 2.0).expect("our render");
        let out = scratch.join(name.trim_end_matches(".pdf"));
        // Render the reference at exactly our pixel size: a one-pixel size difference resamples the
        // whole page and hides the comparison behind resampling noise (seen on the scanned page).
        let status = Command::new("pdftoppm")
            .args(["-f", "1", "-l", "1", "-singlefile", "-cropbox"])
            .args(["-scale-to-x", &ours.width.to_string()])
            .args(["-scale-to-y", &ours.height.to_string()])
            .arg(&path)
            .arg(&out)
            .status()
            .expect("run pdftoppm");
        if !status.success() {
            failures.push(format!("{name}: pdftoppm failed"));
            continue;
        }
        let reference = match fs::read(out.with_extension("ppm"))
            .ok()
            .as_deref()
            .and_then(parse_ppm)
        {
            Some(ppm) => ppm,
            None => {
                failures.push(format!("{name}: pdftoppm wrote no readable PPM"));
                continue;
            }
        };
        // The two renderers round the page size independently, so compare the common area.
        let w = (ours.width as usize).min(reference.width);
        let h = (ours.height as usize).min(reference.height);
        if w == 0
            || h == 0
            || ours.width.abs_diff(reference.width as u32) > 1
            || ours.height.abs_diff(reference.height as u32) > 1
        {
            failures.push(format!(
                "{name}: sizes differ ({width}x{height} points; ours {}x{}, reference {}x{})",
                ours.width, ours.height, reference.width, reference.height
            ));
            continue;
        }
        if let Some(dir) = std::env::var_os("REGOLITH_PDF_REF_DUMP") {
            let dir = PathBuf::from(dir);
            fs::create_dir_all(&dir).expect("dump folder");
            fs::write(
                dir.join(format!("{name}.ours.png")),
                regolith_markdown_testkit::golden::encode_png(
                    &regolith_markdown_testkit::golden::Image {
                        width: ours.width,
                        height: ours.height,
                        rgba: ours.rgba.clone(),
                    },
                ),
            )
            .expect("write our render");
            let mut rgba = Vec::with_capacity(reference.width * reference.height * 4);
            for pixel in reference.rgb.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            fs::write(
                dir.join(format!("{name}.reference.png")),
                regolith_markdown_testkit::golden::encode_png(
                    &regolith_markdown_testkit::golden::Image {
                        width: reference.width as u32,
                        height: reference.height as u32,
                        rgba,
                    },
                ),
            )
            .expect("write the reference render");
        }
        // A photographed page is decoded and resampled differently by the two rasterisers, so it
        // gets a wider threshold than a vector page; both still catch a blank or misplaced page.
        let (mean_limit, block_limit) = if *name == "scanned-phototest.pdf" {
            (9.0, 0.16)
        } else {
            (5.0, 0.08)
        };
        let ((mean, different), (block_mean, block_different), dx, dy) = aligned(
            &ours.rgba,
            ours.width as usize,
            ours.height as usize,
            &reference.rgb,
            reference.width,
            reference.height,
        );
        println!(
            "{name}: mean channel difference {mean:.2} ({block_mean:.2} over 4x4 blocks), \
             {:.2}% of pixels differ by more than 64 ({:.2}% of blocks over 24), best shift {dx},{dy}",
            different * 100.0,
            block_different * 100.0
        );
        if block_mean > mean_limit || block_different > block_limit {
            failures.push(format!(
                "{name}: 4x4 block mean difference {block_mean:.2} (limit {mean_limit}), \
                 {:.1}% of blocks differ (limit {:.0}%)",
                block_different * 100.0,
                block_limit * 100.0
            ));
        }
    }
    let _ = fs::remove_dir_all(&scratch);
    assert!(
        failures.is_empty(),
        "the render comparison failed: {failures:#?}"
    );
}
