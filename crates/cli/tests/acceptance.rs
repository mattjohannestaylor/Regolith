//! Contract-level tests for `cli` (task G0-6). The CLI has no requirement IDs; its tests are named
//! `req_cli_<n>_<what>` and check what P9, INV-ARCH-1, INV-NOWRITE and R17 promise: a headless way in, never a
//! write to a note, and a byte-exact round trip check.
//!
//! `parse_args`, `run`, `run_args` and `usage_text` are `todo!()` until Gate 1 task B15, so every test
//! fails until then and must pass unedited afterwards. The output formats are `[A]`: the specification
//! lists the commands but not what they print; they are listed in `docs/code_documentation/interfaces/cli.md`.
//! There is no `export` command (D50); `export` on the command line is a usage error.

use std::path::{Path, PathBuf};

use regolith_markdown_cli::{Command, Invocation, parse_args, run_args, usage_text};
use regolith_markdown_testkit::tempdir::TempDir;

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

fn parsed(parts: &[&str]) -> Invocation {
    parse_args(&args(parts)).expect("a valid command line")
}

fn vault_with(files: &[(&str, &[u8])]) -> TempDir {
    let dir = TempDir::new("cli-vault").expect("temp dir");
    for (path, bytes) in files {
        dir.write(path, bytes).expect("write a fixture file");
    }
    dir
}

fn p(dir: &TempDir) -> String {
    dir.path().to_string_lossy().to_string()
}

/// Every file outside `.regolith/` with its bytes: what must never change.
fn notes_snapshot(dir: &TempDir) -> Vec<(String, Vec<u8>)> {
    dir.list()
        .expect("list")
        .into_iter()
        .filter(|f| !f.starts_with(".regolith") && dir.path().join(f).is_file())
        .map(|f| {
            let bytes = dir.read(&f).expect("read");
            (f, bytes)
        })
        .collect()
}

// ---- the command line ---------------------------------------------------------------------------------------

#[test]
fn req_cli_1_every_command_is_parsed() {
    assert_eq!(
        parsed(&["reindex", "/v"]),
        Invocation {
            command: Command::Reindex {
                vault: PathBuf::from("/v")
            },
            json: false
        }
    );
    assert_eq!(
        parsed(&["--json", "search", "/v", "zebra", "stripes", "--limit", "5"]),
        Invocation {
            command: Command::Search {
                vault: PathBuf::from("/v"),
                query: "zebra stripes".to_string(),
                limit: 5
            },
            json: true
        }
    );
    assert_eq!(
        parsed(&["search", "/v", "a"]),
        Invocation {
            command: Command::Search {
                vault: PathBuf::from("/v"),
                query: "a".to_string(),
                limit: 50
            },
            json: false
        },
        "the default limit"
    );
    assert_eq!(
        parsed(&["lint", "/v", "--json"]),
        Invocation {
            command: Command::Lint {
                vault: PathBuf::from("/v")
            },
            json: true
        },
        "--json may come last"
    );
    assert_eq!(
        parsed(&["roundtrip-check", "/v"]).command,
        Command::RoundtripCheck {
            vault: PathBuf::from("/v")
        }
    );
    for help in [&["help"][..], &["--help"], &["-h"]] {
        assert_eq!(parsed(help).command, Command::Help, "{help:?}");
    }
    for version in [&["--version"][..], &["-V"]] {
        assert_eq!(parsed(version).command, Command::Version, "{version:?}");
    }
}

#[test]
fn req_cli_2_a_bad_command_line_is_a_usage_error_with_a_reason() {
    for bad in [
        &[][..],
        &["bogus"],
        &["reindex"],
        &["search", "/v"],
        &["search", "/v", "q", "--limit", "abc"],
        &["search", "/v", "q", "--limit"],
        &["export", "/v", "/out"],
        &["lint", "/v", "extra"],
    ] {
        let err = parse_args(&args(bad)).expect_err("a usage error");
        assert!(!err.message.is_empty(), "{bad:?}");
    }
}

#[test]
fn req_cli_3_help_and_version_print_and_succeed() {
    let help = run_args(&args(&["--help"]));
    assert_eq!(help.exit, 0);
    for word in ["reindex", "search", "lint", "roundtrip-check"] {
        assert!(help.stdout.contains(word), "usage names {word}");
    }
    assert!(
        !help.stdout.contains("export"),
        "there is no export command (D50)"
    );
    assert_eq!(help.stdout, usage_text());
    let version = run_args(&args(&["--version"]));
    assert_eq!(
        (version.exit, version.stdout),
        (0, format!("regolith-cli {}\n", env!("CARGO_PKG_VERSION")))
    );
}

#[test]
fn req_cli_4_a_usage_error_exits_2_and_a_missing_vault_exits_3() {
    let usage = run_args(&args(&["bogus"]));
    assert_eq!((usage.exit, usage.stdout.as_str()), (2, ""));
    assert!(
        usage.stderr.contains("bogus") && usage.stderr.contains("reindex"),
        "the reason and the usage text: {}",
        usage.stderr
    );
    let missing = run_args(&args(&["lint", "/no/such/vault/at/all"]));
    assert_eq!(missing.exit, 3);
    assert!(!missing.stderr.is_empty() && missing.stdout.is_empty());
    let export = run_args(&args(&["export", "/v", "/out"]));
    assert_eq!(
        export.exit, 2,
        "there is no export command (D50), so it is a usage error"
    );
}

// ---- the commands ------------------------------------------------------------------------------------------------

#[test]
fn req_cli_5_search_prints_the_paths_of_the_hits() {
    let dir = vault_with(&[
        ("one.md", b"mentions zebra here\n"),
        ("two.md", b"nothing to see\n"),
    ]);
    let hit = run_args(&args(&["search", &p(&dir), "zebra"]));
    assert_eq!(
        (hit.exit, hit.stdout.as_str(), hit.stderr.as_str()),
        (0, "one.md\n", "")
    );
    let json = run_args(&args(&["--json", "search", &p(&dir), "zebra"]));
    assert_eq!(
        (json.exit, json.stdout.as_str()),
        (0, "{\"path\":\"one.md\"}\n")
    );
    let none = run_args(&args(&["search", &p(&dir), "quokka"]));
    assert_eq!(
        (none.exit, none.stdout.as_str()),
        (1, ""),
        "[A] no hit is exit 1, like grep"
    );
    let limited = vault_with(&[
        ("a.md", b"zebra\n"),
        ("b.md", b"zebra\n"),
        ("c.md", b"zebra\n"),
    ]);
    let two = run_args(&args(&["search", &p(&limited), "zebra", "--limit", "2"]));
    assert_eq!(two.stdout.lines().count(), 2, "at most the limit");
}

#[test]
fn req_cli_6_lint_reports_links_that_point_nowhere() {
    let dir = vault_with(&[
        ("a.md", b"[[Missing]] and [[b]]\n"),
        ("b.md", b"fine\n"),
        ("c.md", b"[[Other gone]]\n"),
    ]);
    let out = run_args(&args(&["lint", &p(&dir)]));
    assert_eq!(out.exit, 1);
    assert_eq!(
        out.stdout, "a.md: unresolved link [[Missing]]\nc.md: unresolved link [[Other gone]]\n",
        "sorted by path"
    );
    let clean = vault_with(&[("a.md", b"[[b]]\n"), ("b.md", b"fine\n")]);
    let ok = run_args(&args(&["lint", &p(&clean)]));
    assert_eq!((ok.exit, ok.stdout.as_str()), (0, ""));
}

#[test]
fn req_cli_7_the_round_trip_check_proves_open_then_save_changes_no_byte() {
    let dir = vault_with(&[
        ("plain.md", b"# T\n\ntext\n"),
        ("crlf.md", b"x\r\ny\r\n"),
        ("bom.md", "\u{feff}# T\n".as_bytes()),
    ]);
    let out = run_args(&args(&["roundtrip-check", &p(&dir)]));
    assert_eq!(
        (out.exit, out.stdout.as_str()),
        (0, "checked 3 notes\n"),
        "line endings and the byte order mark survive"
    );
    let with_bad = vault_with(&[("ok.md", b"fine\n"), ("bad.md", &[0xff, 0xfe, 0x00, 0x41])]);
    let out = run_args(&args(&["roundtrip-check", &p(&with_bad)]));
    assert_eq!(
        (out.exit, out.stdout.as_str()),
        (1, "bad.md: not valid UTF-8\nchecked 2 notes\n")
    );
}

#[test]
fn req_cli_8_reindex_writes_only_derived_data_under_the_cache_folder() {
    let dir = vault_with(&[
        ("a.md", b"# A\n[[b]]\n"),
        ("b.md", b"# B\n"),
        ("c.md", b"# C\n"),
    ]);
    let before = notes_snapshot(&dir);
    let out = run_args(&args(&["reindex", &p(&dir)]));
    assert_eq!((out.exit, out.stdout.as_str()), (0, "indexed 3 files\n"));
    assert_eq!(
        notes_snapshot(&dir),
        before,
        "INV-NOWRITE: no note was touched"
    );
    assert!(
        dir.list()
            .expect("list")
            .iter()
            .any(|f| f.starts_with(".regolith/cache/")),
        "[A] the derived index is stored in .regolith/cache/"
    );
}

#[test]
fn req_cli_9_no_command_ever_writes_to_a_note() {
    let files: Vec<(&str, &[u8])> = vec![
        ("a.md", b"[[Missing]] zebra\r\n"),
        ("b.md", b"\xef\xbb\xbfplain\n"),
        ("sub/c.md", b"# C\n"),
    ];
    for command in [
        &["lint"][..],
        &["search"],
        &["roundtrip-check"],
        &["reindex"],
    ] {
        let dir = vault_with(&files);
        let before = notes_snapshot(&dir);
        let mut line: Vec<String> = vec![command[0].to_string(), p(&dir)];
        if command[0] == "search" {
            line.push("zebra".to_string());
        }
        run_args(&line);
        assert_eq!(
            notes_snapshot(&dir),
            before,
            "{} left every note exactly as it was",
            command[0]
        );
    }
}

#[cfg(unix)]
#[test]
fn req_cli_10_a_symlinked_folder_outside_the_vault_is_not_walked() {
    let outside = vault_with(&[("secret.md", b"# Outside\n")]);
    let dir = vault_with(&[("inside.md", b"# Inside\n")]);
    std::os::unix::fs::symlink(outside.path(), dir.path().join("linked")).expect("symlink");
    let out = run_args(&args(&["roundtrip-check", &p(&dir)]));
    assert_eq!(
        (out.exit, out.stdout.as_str()),
        (0, "checked 1 notes\n"),
        "the vault's own walk does not recurse through a linked folder"
    );
}

#[test]
fn req_cli_11_reindex_refuses_a_nonlocal_vault_but_a_readonly_command_does_not() {
    // Shell D4 (owner option B): `reindex` is the one CLI command that writes into the
    // vault, so it refuses a non-local root (REQ-OFF-1) before any cache write; the
    // read-only commands keep accepting any path the terminal user names.
    let network = r"\\server\share\vault";
    let out = run_args(&args(&["reindex", network]));
    assert_eq!(out.exit, 3);
    assert!(out.stdout.is_empty(), "nothing was indexed: {}", out.stdout);
    assert!(
        out.stderr.contains("local"),
        "the refusal names locality, not a missing folder: {}",
        out.stderr
    );
    // The same spelling under a read-only command gets only the ordinary folder check:
    // no locality refusal, so a deliberately mounted vault stays readable headlessly.
    let lint = run_args(&args(&["lint", network]));
    assert_eq!(lint.exit, 3);
    assert!(
        lint.stderr.contains("is not a folder") && !lint.stderr.contains("local"),
        "lint sees no such folder here, but it is not locality-gated: {}",
        lint.stderr
    );
}

#[test]
fn req_cli_12_search_finds_pdf_text_layer() {
    // D352: the CLI indexes through the workspace FsSource with its extractor, so a
    // PDF's text layer is searchable headlessly (OCR stays off by default). Needs the
    // PDFium library, like the workspace's own adapter test; without it, NOT RUN.
    if let Err(reason) = regolith_markdown_pdf_core::PdfiumBackend::new() {
        println!("REQ-CLI-12 skipped: {reason}");
        return;
    }
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pdf-corpus/hello_world.pdf");
    let bytes = std::fs::read(&fixture).expect("read the hello_world fixture");
    let dir = vault_with(&[("hello_world.pdf", &bytes)]);
    let out = run_args(&args(&["search", &p(&dir), "goodbye"]));
    assert_eq!(out.exit, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("hello_world.pdf"),
        "the PDF text layer is found: {}",
        out.stdout
    );
}
