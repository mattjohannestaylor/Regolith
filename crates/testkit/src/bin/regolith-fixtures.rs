//! `regolith-fixtures`: write the generated fixtures (F1 to F7) to disk, or record their digests.
//!
//! ```text
//! regolith-fixtures list
//! regolith-fixtures generate [--seed N] [--out DIR] [f1 f2 f3 f4 f5 f6 f7 | all]
//! regolith-fixtures digests [--seed N] [--write]
//! ```
//!
//! Output goes to `fixtures/generated/` by default, which git ignores. Nothing generated is committed.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use regolith_markdown_testkit::DEFAULT_SEED;
use regolith_markdown_testkit::a11y::walkthrough_text;
use regolith_markdown_testkit::digest::{digest_file, digest_report};
use regolith_markdown_testkit::images::{manifest, manifest_text, render};
use regolith_markdown_testkit::notes::{f1, f2, f3};
use regolith_markdown_testkit::roundtrip::{
    fixtures_dir, generate_script, load_corpus, script_text,
};
use regolith_markdown_testkit::scripts::mixed_script_note;
use regolith_markdown_testkit::vaultgen::VaultSpec;

const USAGE: &str = "usage:
  regolith-fixtures list
  regolith-fixtures generate [--seed N] [--out DIR] [--notes N] [f1 f2 f3 f4 f5 f6 f7 vault | all]
  regolith-fixtures digests [--seed N] [--write]
The seed is decimal or 0x-prefixed hex. The default seed is 0x5245474f4c495448.";

fn parse_seed(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    println!("wrote {} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn generate(seed: u64, out: &Path, notes: usize, which: &[String]) -> std::io::Result<()> {
    let want = |name: &str| which.is_empty() || which.iter().any(|w| w == "all" || w == name);
    if want("f1") {
        write(&out.join("f1.md"), f1(seed).text.as_bytes())?;
    }
    if want("f2") {
        write(&out.join("f2.md"), f2(seed).text.as_bytes())?;
    }
    if want("f3") {
        write(&out.join("f3.md"), f3(seed).text.as_bytes())?;
    }
    if want("f4") {
        write(&out.join("f4.md"), mixed_script_note(seed, 60).as_bytes())?;
    }
    if want("f5") {
        let dir = out.join("f5");
        write(&dir.join("manifest.tsv"), manifest_text(seed).as_bytes())?;
        for entry in manifest(seed) {
            match render(seed, &entry) {
                Some(bytes) => write(&dir.join(&entry.file_name), &bytes)?,
                None => println!(
                    "skipped {} (no encoder for {:?} yet, see D44)",
                    entry.file_name, entry.format
                ),
            }
        }
    }
    if want("f6") {
        for file in load_corpus()? {
            if let Ok(text) = std::str::from_utf8(&file.bytes) {
                let script = generate_script(seed, text, 1000);
                write(
                    &out.join("f6").join(format!("{}.edits.txt", file.name)),
                    script_text(&script).as_bytes(),
                )?;
            }
        }
    }
    if want("f7") {
        write(&out.join("f7.md"), walkthrough_text().as_bytes())?;
    }
    // A vault can be large, so it is written only when asked for by name.
    if which.iter().any(|w| w == "vault") {
        let spec = VaultSpec::new(seed, notes);
        let written = spec.write_to(&out.join("vault"))?;
        println!(
            "wrote {} files of a {}-note vault under {}",
            written,
            notes,
            out.join("vault").display()
        );
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let command = args.first().map(String::as_str).unwrap_or("");
    let mut seed = DEFAULT_SEED;
    let mut out: PathBuf = fixtures_dir().join("generated");
    let mut write_digests = false;
    let mut which: Vec<String> = Vec::new();
    let mut notes = 1_000usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                i += 1;
                let value = args.get(i).ok_or("--seed needs a value")?;
                seed = parse_seed(value).ok_or_else(|| format!("bad seed {value:?}"))?;
            }
            "--out" => {
                i += 1;
                out = PathBuf::from(args.get(i).ok_or("--out needs a value")?);
            }
            "--notes" => {
                i += 1;
                let value = args.get(i).ok_or("--notes needs a value")?;
                notes = value
                    .parse()
                    .map_err(|_| format!("bad note count {value:?}"))?;
            }
            "--write" => write_digests = true,
            other => which.push(other.to_string()),
        }
        i += 1;
    }
    if command == "generate" {
        for name in &which {
            if !matches!(
                name.as_str(),
                "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "vault" | "all"
            ) {
                return Err(format!(
                    "unknown fixture {name:?} (want f1 f2 f3 f4 f5 f6 f7 vault or all)"
                ));
            }
        }
    }
    match command {
        "list" => {
            println!(
                "f1  generated note, 50 KB\nf2  generated note, 1 MB\nf3  generated note, 5 MB\nvault  synthetic vault (--notes N, default 1000; named explicitly, not part of all)"
            );
            println!(
                "f4  mixed-script note\nf5  image manifest, PNG and SVG files\nf6  seeded edit scripts for the committed corpus\nf7  accessibility walkthrough"
            );
            Ok(())
        }
        "generate" => generate(seed, &out, notes, &which).map_err(|e| e.to_string()),
        "digests" => {
            let report = digest_report(seed).map_err(|e| e.to_string())?;
            if write_digests {
                let path = digest_file();
                std::fs::write(&path, report.as_bytes()).map_err(|e| e.to_string())?;
                println!("wrote {}", path.display());
            } else {
                print!("{report}");
            }
            Ok(())
        }
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
