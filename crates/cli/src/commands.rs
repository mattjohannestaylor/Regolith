//! The command line: parsing and the four commands. Uses the cores only; never writes a note.

use std::path::{Path, PathBuf};

use regolith_markdown_editor_core::open_editor;
use regolith_markdown_index::{
    IndexError, IndexOptions, IndexSource, SearchOptions, SourceFile, open_index, parse_query,
};
use regolith_markdown_vault_core::{path_is_ignored, validate_vault_root};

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

struct FsSource {
    root: PathBuf,
}

impl IndexSource for FsSource {
    fn files(&self) -> Result<Vec<SourceFile>, IndexError> {
        Ok(walk(&self.root)
            .into_iter()
            .map(|(path, size, mtime_ns)| SourceFile {
                path,
                size,
                mtime_ns,
            })
            .collect())
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, IndexError> {
        std::fs::read(self.root.join(path)).map_err(|e| IndexError::Source(e.to_string()))
    }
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
            // The one CLI command that writes into the vault gates locality like the app
            // (Shell D4, owner option B): a non-local root is refused before any cache
            // write, REQ-OFF-1. The read-only commands below keep accepting any path the
            // terminal user names.
            let root = match validate_vault_root(vault) {
                Ok(root) => root,
                Err(e) => return fail(format!("{}: {e}", vault.display()), 3),
            };
            if let Err(o) = check_vault(&root) {
                return o;
            }
            let options = IndexOptions {
                cache_dir: Some(root.join(".regolith").join("cache")),
            };
            let result = open_index(Box::new(FsSource { root }), &options)
                .and_then(|mut index| index.rebuild().map(|_| index.file_count()));
            match result {
                Ok(n) => Output {
                    stdout: if json {
                        format!("{{\"indexed\":{n}}}\n")
                    } else {
                        format!("indexed {n} files\n")
                    },
                    stderr: String::new(),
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
            let result = open_index(
                Box::new(FsSource {
                    root: vault.clone(),
                }),
                &IndexOptions { cache_dir: None },
            )
            .and_then(|mut index| {
                index.reconcile()?;
                index.search(
                    &parse_query(query),
                    &SearchOptions {
                        limit: *limit,
                        ..SearchOptions::default()
                    },
                )
            });
            match result {
                Ok(hits) => {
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
                        stderr: String::new(),
                    }
                }
                Err(e) => fail(format!("{e:?}"), 3),
            }
        }
        Command::Lint { vault } => {
            if let Err(o) = check_vault(vault) {
                return o;
            }
            let result = open_index(
                Box::new(FsSource {
                    root: vault.clone(),
                }),
                &IndexOptions { cache_dir: None },
            )
            .and_then(|mut index| {
                index.reconcile()?;
                Ok(index.unresolved_links())
            });
            match result {
                Ok(rows) => {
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
                        stderr: String::new(),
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
