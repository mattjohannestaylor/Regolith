//! The command line: parsing and the four commands. Uses the cores only; never writes a note.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regolith_markdown_editor_core::open_editor;
use regolith_markdown_index::{
    Index, IndexError, IndexOptions, SearchOptions, open_index, parse_query,
};
use regolith_markdown_vault_core::{path_is_ignored, validate_vault_root};
use regolith_markdown_workspace::{
    ExtractFinished, ExtractSettings, Extractor, FsSource, build_extractor,
};

use crate::contract::{Command, Invocation, Output, UsageError};

pub(crate) fn usage() -> String {
    "usage: regolith-cli [--json] <command> <vault> [arguments]\n\
     \n\
     commands:\n\
     \x20 reindex <vault>                        rebuild the index and its cache\n\
     \x20 search <vault> <words...> [--limit N]  print the paths of matching notes, best first\n\
     \x20 lint <vault>                           report links that point nowhere\n\
     \x20 roundtrip-check <vault>                check that opening and saving changes no byte\n\
     \x20 help                                   print this text\n\
     \n\
     options:\n\
     \x20 --json      machine-readable output\n\
     \x20 --version   print the version\n\
     \n\
     exit codes: 0 success, 1 something to report, 2 usage error, 3 the command could not run\n"
        .to_string()
}

fn err(message: impl Into<String>) -> UsageError {
    UsageError {
        message: message.into(),
    }
}

pub(crate) fn parse(args: &[String]) -> Result<Invocation, UsageError> {
    let json = args.iter().any(|a| a == "--json");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--json").collect();
    let Some(first) = rest.first() else {
        return Err(err("no command given"));
    };
    let command = match first.as_str() {
        "help" | "--help" | "-h" => Command::Help,
        "--version" | "-V" => Command::Version,
        name @ ("reindex" | "lint" | "roundtrip-check") => {
            let vault = rest
                .get(1)
                .ok_or_else(|| err(format!("{name} needs a vault folder")))?;
            if rest.len() > 2 {
                return Err(err(format!(
                    "{name} takes only a vault folder, not {:?}",
                    rest[2]
                )));
            }
            let vault = PathBuf::from(vault.as_str());
            match name {
                "reindex" => Command::Reindex { vault },
                "lint" => Command::Lint { vault },
                _ => Command::RoundtripCheck { vault },
            }
        }
        "search" => {
            let vault = rest
                .get(1)
                .ok_or_else(|| err("search needs a vault folder"))?;
            let mut words: Vec<&str> = Vec::new();
            let mut limit = 50usize;
            let mut i = 2;
            while i < rest.len() {
                if rest[i] == "--limit" {
                    let value = rest
                        .get(i + 1)
                        .ok_or_else(|| err("--limit needs a number"))?;
                    limit = value
                        .parse()
                        .map_err(|_| err(format!("--limit needs a number, not {value:?}")))?;
                    i += 2;
                } else {
                    words.push(rest[i].as_str());
                    i += 1;
                }
            }
            if words.is_empty() {
                return Err(err("search needs something to search for"));
            }
            Command::Search {
                vault: PathBuf::from(vault.as_str()),
                query: words.join(" "),
                limit,
            }
        }
        other => return Err(err(format!("unknown command {other:?}"))),
    };
    Ok(Invocation { command, json })
}

/// An opened CLI index with its extract worker's finished list and queue (when the
/// command asked for extraction), for [`settle_extraction`]. The extractor is
/// optional: `lint` never asks for one, and `search` only builds one for a local
/// vault root, so a non-local search cannot write or prune the vault's extract
/// cache (D352 review m2/m4). `build_extractor` may also answer `None`; that
/// degrades to the same extractorless index instead of panicking.
type CliIndex = (
    Box<dyn Index>,
    Arc<Mutex<Vec<ExtractFinished>>>,
    Option<Arc<Mutex<Box<dyn Extractor>>>>,
    Option<String>,
);

/// Open the CLI index over the workspace `FsSource` (D352), so the vault's ignore
/// rules apply exactly as in the app — `.regolithignore` included, where the CLI's
/// old local walk honoured neither. With `with_extractor`, the source carries the
/// production extractor at default settings (OCR off: PDF text layers index, images
/// are skipped) feeding `<root>/.regolith/cache/extract`; without it, extraction is
/// off entirely.
fn open_cli_index(
    root: &Path,
    cache_dir: Option<PathBuf>,
    with_extractor: bool,
) -> Result<CliIndex, IndexError> {
    let extractor = if with_extractor {
        build_extractor(
            root,
            &root.join(".regolith/cache/extract"),
            &ExtractSettings::default(),
        )
    } else {
        None
    };
    let source = FsSource::new(root.to_path_buf(), Vec::new(), extractor);
    let finished = source.finished.clone();
    let extractor = source.extractor.clone();
    let mut index = open_index(Box::new(source), &IndexOptions { cache_dir })?;
    let open_notice = index.take_open_notice();
    Ok((index, finished, extractor, open_notice))
}

/// Wait (bounded) for the extract worker to catch up, reconciling on each batch of
/// finished jobs so their text lands in the index — the CLI has no pump tick, so a
/// command settles explicitly before it answers (D352). Returns whether it settled:
/// past the 10 s deadline it reports `false` (and the caller notes it on stderr)
/// rather than failing the command or silently answering from a partial index
/// (D352 review m3). With no extractor there is nothing to settle.
fn settle_extraction(
    index: &mut dyn Index,
    finished: &Arc<Mutex<Vec<ExtractFinished>>>,
    extractor: &Option<Arc<Mutex<Box<dyn Extractor>>>>,
) -> Result<(bool, Vec<String>), IndexError> {
    let Some(extractor) = extractor else {
        return Ok((true, Vec::new()));
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last_count: Option<usize> = None;
    let mut handled = 0usize;
    let mut failures: Vec<String> = Vec::new();
    loop {
        let drained: Vec<ExtractFinished> = finished
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .drain(..)
            .collect();
        if !drained.is_empty() {
            for record in drained {
                handled += 1;
                if let ExtractFinished::Failed(path, message) = record {
                    failures.push(format!("{path}: {message}"));
                }
            }
            // Reconcile after every record, including Failed and Skipped, so a path whose new
            // version produced no text clears the old text from the index (D358).
            index.reconcile()?;
            last_count = None;
            continue;
        }
        // Try-lock for the same reason as the session bridge (review M1): the worker
        // holds the queue lock across a job, and a blocking read here could overrun
        // the deadline below behind one long job. Contention reads as "still queued".
        let progress = match extractor.try_lock() {
            Ok(extractor) => Some(extractor.progress()),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                Some(poisoned.into_inner().progress())
            }
        };
        let (queued, count) = match progress {
            Some(progress) => (
                progress.queued,
                progress.done
                    + progress.from_cache
                    + progress.skipped
                    + progress.failed
                    + progress.cancelled,
            ),
            None => (1, last_count.unwrap_or(0)),
        };
        // The worker updates the queue counters just before pushing its record, so a stable
        // count is not settled until every completed job's record has been drained and
        // reconciled (D358). Cancelled jobs record nothing and are excluded from `expected`.
        let expected_done = match progress {
            Some(progress) => {
                progress.done + progress.from_cache + progress.skipped + progress.failed
            }
            None => 0,
        };
        if queued == 0 && last_count == Some(count) && handled >= expected_done {
            return Ok((true, failures));
        }
        last_count = Some(count);
        if Instant::now() >= deadline {
            return Ok((false, failures));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The stderr notes for extraction: an unsettled worker (D352 review m3) and any per-file
/// failures the settle loop saw (D358).
fn settle_note(settled: bool, failures: &[String]) -> String {
    let mut out = String::new();
    if !settled {
        out.push_str(
            "regolith-cli: extraction did not settle within 10s; results may be incomplete\n",
        );
    }
    for failure in failures {
        out.push_str(&format!("regolith-cli: extraction failed: {failure}\n"));
    }
    out
}

/// Prepend a corrupt-cache notice to a command's stderr, if the index discarded one (D358).
fn open_notice_note(notice: Option<&str>, rest: &str) -> String {
    let mut out = String::new();
    if let Some(notice) = notice {
        out.push_str(&format!(
            "regolith-cli: index cache discarded and will be rebuilt: {notice}\n"
        ));
    }
    out.push_str(rest);
    out
}

/// Every file of the vault that the vault itself would list: (path, size, mtime), sorted.
fn walk(root: &Path) -> Vec<(String, u64, i128)> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = vec![String::new()];
    while let Some(dir) = stack.pop() {
        let abs = if dir.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&dir)
        };
        let Ok(entries) = std::fs::read_dir(&abs) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            if path_is_ignored(&rel, &[]) {
                continue;
            }
            // symlink_metadata, like the vault's own walk: a link to a directory is a file entry
            // here, never a folder to recurse into (which would walk out of the vault, and a
            // link cycle would walk for ever).
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(rel);
            } else {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos() as i128);
                out.push((rel, meta.len(), mtime));
            }
        }
    }
    out.sort();
    out
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fail(message: String, exit: i32) -> Output {
    Output {
        stdout: String::new(),
        stderr: format!("regolith-cli: {message}\n"),
        exit,
    }
}

fn check_vault(vault: &Path) -> Result<(), Output> {
    if vault.is_dir() {
        Ok(())
    } else {
        Err(fail(format!("{} is not a folder", vault.display()), 3))
    }
}

pub(crate) fn run(inv: &Invocation) -> Output {
    let json = inv.json;
    match &inv.command {
        Command::Help => Output {
            stdout: usage(),
            stderr: String::new(),
            exit: 0,
        },
        Command::Version => Output {
            stdout: format!("regolith-cli {}\n", env!("CARGO_PKG_VERSION")),
            stderr: String::new(),
            exit: 0,
        },
        Command::Reindex { vault } => {
            // Reindex gates locality like the app (Shell D4, owner option B): a
            // non-local root is refused before any cache write, REQ-OFF-1. A local
            // `search` may populate the extract cache (below), so it gates its
            // extractor the same way instead of refusing to run; `lint` never
            // extracts.
            let root = match validate_vault_root(vault) {
                Ok(root) => root,
                Err(e) => return fail(format!("{}: {e}", vault.display()), 3),
            };
            if let Err(o) = check_vault(&root) {
                return o;
            }
            let result = open_cli_index(&root, Some(root.join(".regolith").join("cache")), true)
                .and_then(|(mut index, finished, extractor, notice)| {
                    index.rebuild()?;
                    let (settled, failures) =
                        settle_extraction(&mut *index, &finished, &extractor)?;
                    Ok((index.file_count(), settled, failures, notice))
                });
            match result {
                Ok((n, settled, failures, notice)) => Output {
                    stdout: if json {
                        format!("{{\"indexed\":{n}}}\n")
                    } else {
                        format!("indexed {n} files\n")
                    },
                    stderr: open_notice_note(notice.as_deref(), &settle_note(settled, &failures)),
                    exit: 0,
                },
                Err(e) => fail(format!("{e:?}"), 3),
            }
        }
        Command::Search {
            vault,
            query,
            limit,
        } => {
            if let Err(o) = check_vault(vault) {
                return o;
            }
            // Extraction writes (and prunes) the vault's extract cache, so search
            // builds an extractor only for a local root; a non-local vault is still
            // searched, just without extracted text (D352 review m2).
            let with_extractor = validate_vault_root(vault).is_ok();
            let result = open_cli_index(vault, None, with_extractor).and_then(
                |(mut index, finished, extractor, notice)| {
                    index.reconcile()?;
                    let (settled, failures) =
                        settle_extraction(&mut *index, &finished, &extractor)?;
                    let hits = index.search(
                        &parse_query(query),
                        &SearchOptions {
                            limit: *limit,
                            ..SearchOptions::default()
                        },
                    )?;
                    Ok((hits, settled, failures, notice))
                },
            );
            match result {
                Ok((hits, settled, failures, notice)) => {
                    let mut stdout = String::new();
                    for h in hits.iter().take(*limit) {
                        if json {
                            stdout.push_str(&format!("{{\"path\":{}}}\n", json_string(&h.path)));
                        } else {
                            stdout.push_str(&h.path);
                            stdout.push('\n');
                        }
                    }
                    Output {
                        exit: i32::from(hits.is_empty()),
                        stdout,
                        stderr: open_notice_note(
                            notice.as_deref(),
                            &settle_note(settled, &failures),
                        ),
                    }
                }
                Err(e) => fail(format!("{e:?}"), 3),
            }
        }
        Command::Lint { vault } => {
            if let Err(o) = check_vault(vault) {
                return o;
            }
            // Lint answers from note links only, so it opens extractorless: no
            // worker, no cache writes, nothing to settle at exit.
            let result =
                open_cli_index(vault, None, false).and_then(|(mut index, _f, _e, notice)| {
                    index.reconcile()?;
                    Ok((index.unresolved_links(), notice))
                });
            match result {
                Ok((rows, notice)) => {
                    let mut lines: Vec<(String, String)> = rows
                        .into_iter()
                        .map(|r| (r.source, r.target_text))
                        .collect();
                    lines.sort();
                    let mut stdout = String::new();
                    for (path, target) in &lines {
                        if json {
                            stdout.push_str(&format!(
                                "{{\"path\":{},\"message\":{}}}\n",
                                json_string(path),
                                json_string(&format!("unresolved link [[{target}]]"))
                            ));
                        } else {
                            stdout.push_str(&format!("{path}: unresolved link [[{target}]]\n"));
                        }
                    }
                    Output {
                        exit: i32::from(!lines.is_empty()),
                        stdout,
                        stderr: open_notice_note(notice.as_deref(), ""),
                    }
                }
                Err(e) => fail(format!("{e:?}"), 3),
            }
        }
        Command::RoundtripCheck { vault } => {
            if let Err(o) = check_vault(vault) {
                return o;
            }
            let mut stdout = String::new();
            let mut problems = 0;
            let mut checked = 0;
            for (path, _, _) in walk(vault) {
                if !path.to_lowercase().ends_with(".md") {
                    continue;
                }
                let Ok(bytes) = std::fs::read(vault.join(&path)) else {
                    return fail(format!("cannot read {path}"), 3);
                };
                checked += 1;
                let message = if std::str::from_utf8(&bytes).is_err() {
                    Some("not valid UTF-8")
                } else {
                    match open_editor(&bytes) {
                        Ok(e) if e.to_bytes() == bytes => None,
                        _ => Some("round trip differs"),
                    }
                };
                if let Some(m) = message {
                    problems += 1;
                    if json {
                        stdout.push_str(&format!(
                            "{{\"path\":{},\"message\":{}}}\n",
                            json_string(&path),
                            json_string(m)
                        ));
                    } else {
                        stdout.push_str(&format!("{path}: {m}\n"));
                    }
                }
            }
            if json {
                stdout.push_str(&format!("{{\"checked\":{checked}}}\n"));
            } else {
                stdout.push_str(&format!("checked {checked} notes\n"));
            }
            Output {
                stdout,
                stderr: String::new(),
                exit: i32::from(problems > 0),
            }
        }
    }
}

pub(crate) fn run_args(args: &[String]) -> Output {
    match parse(args) {
        Ok(inv) => run(&inv),
        Err(e) => Output {
            stdout: String::new(),
            stderr: format!("regolith-cli: {}\n\n{}", e.message, usage()),
            exit: 2,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    #[test]
    fn the_usage_text_has_no_export_command() {
        assert!(!usage().contains("export"));
        assert!(usage().contains("roundtrip-check"));
    }

    #[test]
    fn a_search_line_is_parsed_with_its_limit() {
        let inv = parse(&args(&["search", "/v", "a", "b", "--limit", "3"])).expect("valid");
        assert_eq!(
            inv.command,
            Command::Search {
                vault: PathBuf::from("/v"),
                query: "a b".to_string(),
                limit: 3
            }
        );
        assert!(parse(&args(&["search", "/v", "q", "--limit"])).is_err());
    }
}
