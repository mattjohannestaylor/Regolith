//! Digests of every fixture, so reproducibility can be checked across machines and toolchains.
//!
//! `regolith-fixtures digests --write` records them in `fixtures/DIGESTS.txt`. The test below then
//! fails if any generator's output changes, which is what "seeded and reproducible" means in practice.
//! A deliberate change to a generator means regenerating the file and reviewing the diff.

use crate::a11y::walkthrough_text;
use crate::golden::{Image, encode_png};
use crate::hash::fnv1a64;
use crate::images::{manifest, manifest_text, render};
use crate::notes::{f1, f2, f3};
use crate::roundtrip::{corpus_digest, fixtures_dir, generate_script, load_corpus, script_text};
use crate::scripts::mixed_script_note;
use crate::vaultgen::VaultSpec;

/// Path of the committed digest file.
pub fn digest_file() -> std::path::PathBuf {
    fixtures_dir().join("DIGESTS.txt")
}

/// Name and digest of every fixture for `seed`.
pub fn digests(seed: u64) -> std::io::Result<Vec<(String, u64)>> {
    let mut out: Vec<(String, u64)> = vec![
        ("f1".to_string(), fnv1a64(f1(seed).text.as_bytes())),
        ("f2".to_string(), fnv1a64(f2(seed).text.as_bytes())),
        ("f3".to_string(), fnv1a64(f3(seed).text.as_bytes())),
        (
            "f4".to_string(),
            fnv1a64(mixed_script_note(seed, 60).as_bytes()),
        ),
        (
            "f5-manifest".to_string(),
            fnv1a64(manifest_text(seed).as_bytes()),
        ),
    ];
    for entry in manifest(seed) {
        if let Some(bytes) = render(seed, &entry) {
            out.push((format!("f5-{}", entry.file_name), fnv1a64(&bytes)));
        }
    }
    let corpus = load_corpus()?;
    out.push(("f6-corpus".to_string(), corpus_digest(&corpus)));
    if let Some(file) = corpus.iter().find(|f| f.name == "05-lists-tasks.md") {
        let text = String::from_utf8_lossy(&file.bytes).into_owned();
        let script = generate_script(seed, &text, 1000);
        out.push((
            "f6-edits-05-lists-tasks".to_string(),
            fnv1a64(script_text(&script).as_bytes()),
        ));
    }
    out.push(("f7".to_string(), fnv1a64(walkthrough_text().as_bytes())));
    let mut canvas = Image::new(120, 80, [20, 22, 26, 255]);
    canvas.stroke_rect(4, 4, 112, 72, [200, 200, 200, 255]);
    canvas.fill_rect(10, 10, 40, 12, [90, 160, 255, 255]);
    canvas.hline(10, 30, 100, [120, 120, 120, 255]);
    out.push((
        "golden-canvas-png".to_string(),
        fnv1a64(&encode_png(&canvas)),
    ));
    let mut vault: Vec<u8> = Vec::new();
    for file in VaultSpec::new(seed, 200).files() {
        vault.extend_from_slice(file.path.as_bytes());
        vault.push(0);
        vault.extend_from_slice(&file.bytes);
    }
    out.push(("vault-200".to_string(), fnv1a64(&vault)));
    Ok(out)
}

/// The digest file contents for `seed`.
pub fn digest_report(seed: u64) -> std::io::Result<String> {
    let mut s =
        String::from("# regolith-markdown-testkit fixture digests (FNV-1a 64). Regenerate with:\n");
    s.push_str(
        "#   cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- digests --write\n",
    );
    s.push_str(&format!("# seed=0x{seed:016x}\n"));
    for (name, digest) in digests(seed)? {
        s.push_str(&format!("{name}\t{digest:016x}\n"));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DEFAULT_SEED;

    #[test]
    fn digests_are_stable_within_a_process() {
        assert_eq!(
            digest_report(DEFAULT_SEED).expect("report"),
            digest_report(DEFAULT_SEED).expect("report")
        );
    }

    #[test]
    fn a_different_seed_changes_the_seeded_digests() {
        let a = digests(1).expect("digests");
        let b = digests(2).expect("digests");
        let get = |v: &Vec<(String, u64)>, n: &str| v.iter().find(|(k, _)| k == n).map(|(_, d)| *d);
        assert_ne!(get(&a, "f1"), get(&b, "f1"));
        assert_ne!(get(&a, "f4"), get(&b, "f4"));
        assert_ne!(get(&a, "f5-manifest"), get(&b, "f5-manifest"));
        // The walkthrough and the committed corpus do not depend on the seed.
        assert_eq!(get(&a, "f7"), get(&b, "f7"));
        assert_eq!(get(&a, "f6-corpus"), get(&b, "f6-corpus"));
    }

    #[test]
    fn committed_digests_match_what_the_generators_produce() {
        let path = digest_file();
        let committed = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "{} does not exist yet. Record the digests once and commit the file:\n  \
                 cargo run -p regolith-markdown-testkit --bin regolith-fixtures -- digests --write",
                path.display()
            )
        });
        let actual = digest_report(DEFAULT_SEED).expect("report");
        let norm = |s: &str| {
            s.lines()
                .map(|l| l.trim_end().to_string())
                .collect::<Vec<String>>()
                .join("\n")
        };
        assert_eq!(
            norm(&committed),
            norm(&actual),
            "a generator's output changed; if that was intended, regenerate DIGESTS.txt"
        );
    }
}
