//! REQ-PDF-1, REQ-PDF-2: every PDF of `fixtures/pdf-corpus` (PDFium's own test files, some of them
//! deliberately broken, and one scanned page) opens and draws, or fails with a stated reason. It never panics
//! and never hangs. Run with
//! `cargo test -p regolith-markdown-pdf-core --features hayro --test hayro_corpus -- --nocapture`.
//!
//! `baseline.txt` holds `NAME<TAB>ok` or `NAME<TAB>error:Reason` per file; a file that drew before and does
//! not now fails. The first run writes the baseline; `REGOLITH_UPDATE_BASELINE=1` rewrites it. What this does
//! not do: compare pixels with a reference renderer, which needs one.
#![cfg(feature = "hayro")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use regolith_markdown_pdf_core::{HayroBackend, PdfBackend};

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

fn outcome(bytes: &[u8]) -> String {
    match HayroBackend.open(bytes, None) {
        Err(e) => format!("error:open:{}", variant(&format!("{e:?}"))),
        Ok(doc) => {
            if doc.page_count() == 0 {
                return "ok:no pages".to_string();
            }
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
fn req_pdf_1_every_corpus_file_draws_or_fails_with_a_reason() {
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
        now.insert(name.clone(), outcome(&bytes));
    }
    let ok = now.values().filter(|v| v.starts_with("ok")).count();
    println!(
        "REQ-PDF-1: {} files, {ok} draw, {} fail with a reason",
        files.len(),
        files.len() - ok
    );

    let baseline_path = dir.join("baseline.txt");
    let render_table = |m: &BTreeMap<String, String>| {
        let mut out =
            String::from("# What the renderer did with each corpus file when this was accepted.\n");
        for (k, v) in m {
            out.push_str(&format!("{k}\t{v}\n"));
        }
        out
    };
    if std::env::var_os("REGOLITH_UPDATE_BASELINE").is_some() || !baseline_path.exists() {
        fs::write(&baseline_path, render_table(&now)).expect("write baseline");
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
    assert!(
        regressions.is_empty(),
        "files that used to draw and no longer do: {regressions:#?}"
    );
}

#[test]
fn req_pdf_1_a_scanned_page_is_an_image_and_draws_with_ink_on_paper() {
    let bytes = fs::read(corpus().join("scanned-phototest.pdf")).expect("the scanned page");
    let doc = HayroBackend.open(&bytes, None).expect("opens");
    assert_eq!(doc.page_count(), 1);
    let page = doc.render(0, 1.0).expect("draws");
    let dark = page.rgba.chunks(4).filter(|p| p[0] < 100).count();
    let light = page.rgba.chunks(4).filter(|p| p[0] > 200).count();
    assert!(dark > 500 && light > 500, "ink {dark}, paper {light}");
}
