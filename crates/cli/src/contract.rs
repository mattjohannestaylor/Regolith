//! The `cli` interface contract (task G0-5; INV-ARCH-1, P9, R17). A compiling sketch; prose and
//! rationale are in `docs/contributor/interfaces/cli.md`.
//!
//! The command line exists because the core is a library (P9): a headless way to rebuild the index,
//! search, check a vault for broken links, and prove that opening and saving a note changes no byte.
//! It has no requirement IDs of its own; its tests are contract-level (named `cli_...`). It uses the
//! cores only, never a window, and it never writes a note (INV-NOWRITE): the only thing it writes
//! is derived data under the vault's `.regolith/cache/`. There is no export command (D50): the notes
//! are already plain Markdown, and paper and PDF are the print function's job.
//!
//! Grammar: `regolith-cli [--json] <command> <vault> [arguments]`. `--json` may appear anywhere.
//! Exit codes: 0 success, 1 the command ran and found something to report (no search hit, a lint
//! problem, a round-trip difference) `[A]`, 2 usage error, 3 the command could not run (no such
//! vault, unreadable files).

use std::path::PathBuf;

/// What to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Print the usage text.
    Help,
    /// Print the version.
    Version,
    /// Rebuild the index and its cache (`.regolith/cache/`). Prints `indexed N files`.
    Reindex {
        /// The vault.
        vault: PathBuf,
    },
    /// Search the vault. One line per hit, the note's vault path (`--json`: `{"path":"..."}`), best
    /// first. Exit 1 when there are no hits `[A]`.
    Search {
        /// The vault.
        vault: PathBuf,
        /// The query: every word after the vault, joined by spaces.
        query: String,
        /// At most this many hits. Default 50 `[A]`.
        limit: usize,
    },
    /// Report links that point nowhere, one line each, `path: unresolved link [[target]]`, sorted by
    /// path then target. Exit 1 if there are any.
    Lint {
        /// The vault.
        vault: PathBuf,
    },
    /// Open and save every note in memory and compare bytes (R17, REQ-ED-2): a note that comes back
    /// different is reported as `path: round trip differs`, one that is not UTF-8 as
    /// `path: not valid UTF-8`. Always ends with `checked N notes`. Exit 1 if any note was reported.
    RoundtripCheck {
        /// The vault.
        vault: PathBuf,
    },
}

/// A parsed command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    /// The command.
    pub command: Command,
    /// Machine-readable output.
    pub json: bool,
}

/// A command line that could not be understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError {
    /// What is wrong, in a sentence.
    pub message: String,
}

/// What a run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// For standard output. Every line ends with a line feed.
    pub stdout: String,
    /// For standard error.
    pub stderr: String,
    /// The exit code.
    pub exit: i32,
}

/// The usage text: names every command. Pure.
///
/// Not implemented yet: Gate 1 task B15.
pub fn usage_text() -> String {
    todo!("B15: cli (Gate 1, section 8.5)")
}

/// Read a command line (without the program name). `help`, `--help` and `-h` give `Help`;
/// `--version` and `-V` give `Version`. No arguments at all is a usage error. Pure.
///
/// Not implemented yet: Gate 1 task B15.
pub fn parse_args(args: &[String]) -> Result<Invocation, UsageError> {
    let _ = args;
    todo!("B15: cli (Gate 1, section 8.5)")
}

/// Run a parsed command line.
///
/// Not implemented yet: Gate 1 task B15.
pub fn run(invocation: &Invocation) -> Output {
    let _ = invocation;
    todo!("B15: cli (Gate 1, section 8.5)")
}

/// Parse and run: a usage error becomes exit 2 with the message and the usage text on standard
/// error. This is all `main` does.
///
/// Not implemented yet: Gate 1 task B15.
pub fn run_args(args: &[String]) -> Output {
    let _ = args;
    todo!("B15: cli (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invocation_is_plain_data() {
        let a = Invocation {
            command: Command::Help,
            json: false,
        };
        assert_eq!(a.clone(), a);
    }
}
