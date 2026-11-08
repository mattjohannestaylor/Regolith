//! REQ-DGM-5: the official Mermaid examples, rendered by the real backend and compared with what the
//! renderer did when the baseline was last accepted. Run with
//! `cargo test -p regolith-markdown-render-diagrams --features mermaid --test mermaid_corpus -- --nocapture`.
//!
//! `fixtures/mermaid-official/baseline.txt` holds one line per example, `NAME<TAB>ok` or `NAME<TAB>error:Kind`.
//! A regression (ok before, an error now) fails. An example that now renders is reported; accept it with
//! `REGOLITH_UPDATE_BASELINE=1`. With no baseline file the first run writes one. `tags.txt` holds the human
//! judgement per example (`acceptable`, `differs` or `unreviewed`); every example must have a tag. The SVG of
//! each example is written to the target folder (`dgm-5/`) so it can be looked at.
#![cfg(feature = "mermaid")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use regolith_markdown_render_diagrams::{MermaidBackend, Renderer, Theme};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mermaid-official")
}

fn read_table(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
}

#[test]
fn req_dgm_5_the_official_examples_render_as_they_did_when_last_accepted() {
    let dir = corpus();
    let theme = Theme {
        id: "light".to_string(),
        foreground: "#1a1a1a".to_string(),
        background: "#ffffff".to_string(),
    };
    let svg_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dgm-5");
    fs::create_dir_all(&svg_dir).expect("output folder");

    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("corpus folder")
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension().is_some_and(|x| x == "mmd"))
                .then(|| p.file_stem().expect("stem").to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    assert!(
        names.len() >= 400,
        "the corpus is there: {} examples",
        names.len()
    );

    let mut now: BTreeMap<String, String> = BTreeMap::new();
    for name in &names {
        let source = fs::read_to_string(dir.join(format!("{name}.mmd"))).expect("example");
        let outcome = match MermaidBackend.render_mermaid(&source, &theme) {
            Ok(rendered) => {
                fs::write(svg_dir.join(format!("{name}.svg")), &rendered.svg).expect("write svg");
                "ok".to_string()
            }
            Err(e) => format!("error:{:?}", e.kind),
        };
        now.insert(name.clone(), outcome);
    }

    // Every example carries a human tag, and no tag names a missing example.
    let tags = read_table(&dir.join("tags.txt"));
    let missing: Vec<&String> = names.iter().filter(|n| !tags.contains_key(*n)).collect();
    let stray: Vec<&String> = tags.keys().filter(|k| !now.contains_key(*k)).collect();
    assert!(
        missing.is_empty() && stray.is_empty(),
        "tags.txt out of step: missing {missing:?}, stray {stray:?}"
    );
    for (name, tag) in &tags {
        assert!(
            matches!(tag.as_str(), "acceptable" | "differs" | "unreviewed"),
            "{name}: bad tag {tag:?}"
        );
    }

    let ok = now.values().filter(|v| *v == "ok").count();
    let unreviewed = tags.values().filter(|t| *t == "unreviewed").count();
    println!(
        "REQ-DGM-5: {} examples, {ok} render, {} do not, {unreviewed} unreviewed",
        names.len(),
        names.len() - ok
    );

    let baseline_path = dir.join("baseline.txt");
    let render_table = |m: &BTreeMap<String, String>| {
        let mut out = String::from(
            "# What the renderer did with each official example when this was accepted.\n",
        );
        for (k, v) in m {
            out.push_str(&format!("{k}\t{v}\n"));
        }
        out
    };
    let update = std::env::var_os("REGOLITH_UPDATE_BASELINE").is_some();
    if update || !baseline_path.exists() {
        fs::write(&baseline_path, render_table(&now)).expect("write baseline");
        println!("baseline written to {}; commit it", baseline_path.display());
        return;
    }
    let before = read_table(&baseline_path);
    let regressions: Vec<String> = now
        .iter()
        .filter(|(k, v)| before.get(*k).is_some_and(|b| b == "ok") && **v != "ok")
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    let improved: Vec<&String> = now
        .iter()
        .filter(|(k, v)| **v == "ok" && before.get(*k).is_some_and(|b| b != "ok"))
        .map(|(k, _)| k)
        .collect();
    if !improved.is_empty() {
        println!(
            "{} examples render now that did not; accept with REGOLITH_UPDATE_BASELINE=1: {improved:?}",
            improved.len()
        );
    }
    assert!(
        regressions.is_empty(),
        "examples that used to render and no longer do: {regressions:#?}"
    );
}
