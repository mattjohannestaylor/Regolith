//! `cargo xtask verify`: one command, one verdict (REQ-QC-3, owner QC order 2026-12-03).
//!
//! Runs the complete verification matrix in one `Logs/<run>/` folder and writes
//! `verification.md` plus `verification.json`. This file is the one authority for the step list:
//! `AGENTS.md` points at `--list` instead of copying it, because the copy drifted (it omitted the
//! real-window suites while this ran them).
//!
//! The headless workspace test is allowed to exit 101: the deliberately failing stubs in
//! `acceptance_pending.rs` make that the expected result. Its gate is `scripts/test_summary.py`,
//! which separates the stubs from real failures and build errors. Every other step must exit 0.
//!
//! `--headless` skips the window layers and reports the run as incomplete; it is for iterating on
//! the headless crates, not for calling the app validated. Exit codes (Shell D6, owner option C):
//! 0 only for a complete validated pass, 1 for a failed or blocked step or an unwritten report,
//! and 2 for a run that passed everything it ran but is incomplete — the same code usage errors
//! use, since both mean nothing was validated. `--list` runs nothing and exits 0.
//!
//! `--list` prints the steps this checkout would run, with the same flags and preflights, and runs
//! nothing. `AGENTS.md` points at it instead of copying the list, so the two cannot drift.

use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use super::{
    KEEP_RUNS, capture, copy_lines, iso, prune_old_runs, repo_root, run_name, spawn_with_env,
    stamp, unix_now, wait_code, write_header,
};

const USAGE: &str =
    "usage: cargo xtask verify [--headless] [--no-wayland] [--list] [--release] [--pdfium PATH]

  --headless        run only the headless matrix (the window is NOT validated)
  --no-wayland      skip the Wayland capture layer
  --list            print the steps this checkout would run and exit (nothing is run)
  --release         a release gate: the tree must be clean and no stub may remain
  --pdfium PATH     libpdfium.so for the PDF tests (or set REGOLITH_PDFIUM)
  exit codes:       0 complete validated pass, 1 failure, 2 incomplete pass or usage error";

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Pass,
    Fail,
    Info,
    Skip,
    Blocked,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Info => "INFO",
            Status::Skip => "SKIP",
            Status::Blocked => "BLOCKED",
        }
    }

    fn json(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Info => "info",
            Status::Skip => "skip",
            Status::Blocked => "blocked",
        }
    }
}

struct Step {
    name: String,
    status: Status,
    code: Option<i32>,
    seconds: f64,
    log: Option<PathBuf>,
    note: String,
}

struct Options {
    headless: bool,
    wayland: bool,
    list: bool,
    release: bool,
    pdfium: Option<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Options {
            headless: false,
            wayland: true,
            list: false,
            release: false,
            pdfium: None,
        };
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--headless" => options.headless = true,
                "--no-wayland" => options.wayland = false,
                "--list" => options.list = true,
                "--release" => options.release = true,
                "--pdfium" => {
                    let value = rest.next().ok_or("--pdfium needs a path")?;
                    options.pdfium = Some(PathBuf::from(value));
                }
                "--help" | "-h" => return Err(String::new()),
                other if other.starts_with("--pdfium=") => {
                    options.pdfium = Some(PathBuf::from(other.trim_start_matches("--pdfium=")));
                }
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(options)
    }
}

struct Harness {
    root: PathBuf,
    dir: PathBuf,
    shared_env: Vec<(String, String)>,
    index: usize,
    steps: Vec<Step>,
    summary_line: Option<String>,
    pending_line: Option<String>,
    /// Print the step instead of running it (`--list`).
    dry: bool,
}

impl Harness {
    fn run_step(
        &mut self,
        name: &str,
        cmd: Vec<String>,
        env: &[(String, String)],
        informational: bool,
    ) -> PathBuf {
        self.index += 1;
        let now = unix_now();
        let log_path = self.dir.join(format!(
            "{:02}_{}_{}",
            self.index,
            stamp(now),
            sanitize(name)
        ));
        if self.dry {
            let env_note = if env.is_empty() {
                String::new()
            } else {
                format!(
                    " (env {})",
                    env.iter()
                        .map(|(key, value)| format!("{key}={value}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            };
            println!("{:02}. {name}: {}{env_note}", self.index, cmd.join(" "));
            self.steps.push(Step {
                name: name.to_string(),
                status: Status::Info,
                code: None,
                seconds: 0.0,
                log: None,
                note: "planned, not run".to_string(),
            });
            return PathBuf::from("<log of this step>");
        }
        let mut file = match File::create(&log_path) {
            Ok(file) => file,
            Err(error) => {
                self.steps.push(Step {
                    name: name.to_string(),
                    status: Status::Fail,
                    code: None,
                    seconds: 0.0,
                    log: None,
                    note: format!("cannot create {}: {error}", log_path.display()),
                });
                return log_path;
            }
        };
        if let Err(error) = write_header(&mut file, &self.root, &cmd, &log_path, now) {
            // Audit D6: a log that cannot be written fails the step, as a log that
            // cannot be created above already does, instead of running on blind.
            self.steps.push(Step {
                name: name.to_string(),
                status: Status::Fail,
                code: None,
                seconds: 0.0,
                log: None,
                note: format!("cannot write {}: {error}", log_path.display()),
            });
            return log_path;
        }
        let combined: Vec<(String, String)> =
            self.shared_env.iter().chain(env.iter()).cloned().collect();
        let start = Instant::now();
        // Audit D6: a failure to write this step's log fails the step below,
        // however the command itself did; the log is the evidence it ran.
        let mut log_error: Option<String> = None;
        let code = match spawn_with_env(&cmd, &combined, NOT_INHERITED) {
            Ok((mut child, output)) => {
                if let Err(error) =
                    copy_lines(BufReader::new(output), &mut file, &mut std::io::stdout())
                {
                    log_error = Some(format!("cannot write {}: {error}", log_path.display()));
                }
                wait_code(&mut child)
            }
            Err(error) => {
                let _ = writeln!(file, "# spawn failed: {error}");
                -1
            }
        };
        let seconds = start.elapsed().as_secs_f64();
        let trailer = writeln!(file, "{}", "-".repeat(70))
            .and_then(|()| writeln!(file, "# exit:     {code}"))
            .and_then(|()| writeln!(file, "# finished: {}", iso(unix_now())));
        if let Err(error) = trailer
            && log_error.is_none()
        {
            log_error = Some(format!("cannot write {}: {error}", log_path.display()));
        }
        let mut status = if informational {
            if code == 0 || code == 101 {
                Status::Info
            } else {
                Status::Fail
            }
        } else if code == 0 {
            Status::Pass
        } else {
            Status::Fail
        };
        let mut note = if informational && code == 101 {
            "exit 101 is expected for the pending stubs; test_summary.py is the gate".to_string()
        } else {
            String::new()
        };
        if let Some(error) = log_error {
            status = Status::Fail;
            if note.is_empty() {
                note = error;
            } else {
                note = format!("{note}; {error}");
            }
        }
        self.steps.push(Step {
            name: name.to_string(),
            status,
            code: Some(code),
            seconds,
            log: Some(log_path.clone()),
            note: note.clone(),
        });
        let detail = if note.is_empty() {
            String::new()
        } else {
            format!(" — {note}")
        };
        println!(
            "[{}] {name} ({seconds:.1}s){detail} log: {}",
            status.word().to_lowercase(),
            log_path.display()
        );
        log_path
    }

    fn skip(&mut self, name: &str, note: &str) {
        self.steps.push(Step {
            name: name.to_string(),
            status: Status::Skip,
            code: None,
            seconds: 0.0,
            log: None,
            note: note.to_string(),
        });
        println!("[skip] {name} — {note}");
    }

    fn blocked(&mut self, name: &str, note: &str) {
        self.steps.push(Step {
            name: name.to_string(),
            status: Status::Blocked,
            code: None,
            seconds: 0.0,
            log: None,
            note: note.to_string(),
        });
        println!("[blocked] {name} — {note}");
    }

    /// A gate condition that is not a command: pass or fail it from the evidence already collected.
    fn verdict(&mut self, name: &str, ok: bool, note: &str) {
        self.steps.push(Step {
            name: name.to_string(),
            status: if ok { Status::Pass } else { Status::Fail },
            code: None,
            seconds: 0.0,
            log: None,
            note: note.to_string(),
        });
        let word = if ok { "pass" } else { "fail" };
        println!("[{word}] {name} — {note}");
    }
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn cmd(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

fn py(script: &str) -> Vec<String> {
    vec!["python3".to_string(), script.to_string()]
}

fn find_tool(name: &str, env_key: &str) -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(env_key).filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(search) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&search) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if name == "sway" || name == "swaymsg" {
        let home = std::env::var_os("HOME")?;
        let candidate = PathBuf::from(home)
            .join(".local/share/regolith-sway/usr/bin")
            .join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// The PDFium library the PDF tests load. Explicit choices win; `../tmp/lib/libpdfium.so` is the
/// scratch convention from AGENTS.md rule 12, so a container run needs no extra flag. A machine
/// without it reports BLOCKED instead of three unexplained failures.
fn find_pdfium(root: &Path, options: &Options) -> Option<PathBuf> {
    // An explicit choice wins outright: a `--pdfium` (or `REGOLITH_PDFIUM`) naming a missing
    // file is a blocked preflight, not a silent fall-through to some other library on disk.
    if let Some(path) = &options.pdfium {
        return path.is_file().then(|| path.clone());
    }
    if let Some(value) = std::env::var_os("REGOLITH_PDFIUM").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(value);
        return path.is_file().then_some(path);
    }
    let candidates = [
        Some(root.join("libpdfium.so")),
        Some(root.join("target/debug/libpdfium.so")),
        Some(root.join("../tmp/lib/libpdfium.so")),
        Some(root.join("../tmp/libpdfium.so")),
    ];
    candidates.into_iter().flatten().find(|path| path.is_file())
}

/// Whether the optional OCR models (`scripts/fetch_ocr_models.py`) are installed for the XTEST run.
fn ocr_models_installed() -> bool {
    let files = |dir: &Path| {
        dir.join("text-detection.onnx").is_file() && dir.join("text-recognition.onnx").is_file()
    };
    if let (Some(det), Some(rec)) = (
        std::env::var_os("REGOLITH_OCR_DET"),
        std::env::var_os("REGOLITH_OCR_REC"),
    ) {
        return Path::new(&det).is_file() && Path::new(&rec).is_file();
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/state")));
    state.is_some_and(|root| files(&root.join("regolith").join("Models")))
}

fn window_blockers(options: &Options) -> Vec<String> {
    let mut missing = Vec::new();
    for (tool, env_key) in [
        ("sway", "SWAY_BIN"),
        ("swaymsg", "SWAYMSG_BIN"),
        ("xdotool", "XDOTOOL_BIN"),
        ("grim", "GRIM_BIN"),
        ("xclip", "XCLIP_BIN"),
    ] {
        if find_tool(tool, env_key).is_none() {
            missing.push(format!(
                "{tool} is not installed or {env_key} is unset (scripts/install_headless_sway.sh; dnf install grim xdotool)"
            ));
        }
    }
    if options.wayland && find_tool("wtype", "WTYPE_BIN").is_none() {
        missing.push("wtype is not installed (dnf install wtype)".to_string());
    }
    if options.release && find_tool("Xvfb", "XVFB_BIN").is_none() {
        missing.push(
            "Xvfb is not installed or XVFB_BIN is unset (dnf install xorg-x11-server-Xvfb)"
                .to_string(),
        );
    }
    missing
}

fn git_state(root: &Path) -> (String, usize) {
    let commit = capture(
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["rev-parse", "HEAD"]),
    )
    .unwrap_or_else(|| "unknown".to_string());
    let dirty = capture(
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["status", "--porcelain"]),
    )
    .map_or(0, |text| text.lines().count());
    (commit.trim().to_string(), dirty)
}

/// The acceptance requirement IDs approved to remain pending in the default gate.
const ALLOWED_PENDING: &[&str] = &["REQ-OCR-2", "REQ-VLT-8", "REQ-WIN-11"];

/// The pending requirement IDs from `scripts/test_summary.py`'s line, e.g.
/// `pending requirements: REQ-OCR-2 REQ-VLT-8 REQ-WIN-11`.
fn pending_requirements(line: &str) -> Option<Vec<String>> {
    let rest = line.trim().strip_prefix("pending requirements:")?;
    let ids: Vec<String> = rest
        .split_whitespace()
        .filter(|id| *id != "(none)")
        .map(str::to_string)
        .collect();
    Some(ids)
}

/// The pending-stub count from `scripts/test_summary.py`'s summary line, e.g.
/// `passed: 1537   pending stubs: 5   REAL failures: 0   build errors: 0`.
fn pending_stubs(line: &str) -> Option<usize> {
    line.split("pending stubs:")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn json_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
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
    out
}

/// The environment every gate step inherits (Shell D6, owner option B): the run's log
/// folder, the PDFium library when the preflight found one, and `CI=1` so a missing golden
/// fails the gate instead of being created from the image under test (`GoldenStore::new`
/// auto-creates missing goldens only outside CI). Direct `cargo test` keeps that workflow;
/// the gate never manufactures a reference. An explicit `REGOLITH_UPDATE_GOLDENS=1` in the
/// parent environment still rewrites goldens, as before — it is the owner's opt-in.
fn shared_gate_env(run: &str, dir: &Path, pdfium: Option<&Path>) -> Vec<(String, String)> {
    let mut env = vec![
        ("REGOLITH_RUN".to_string(), run.to_string()),
        (
            "REGOLITH_LOG_DIR".to_string(),
            dir.to_string_lossy().into_owned(),
        ),
        ("CI".to_string(), "1".to_string()),
    ];
    if let Some(path) = pdfium {
        env.push((
            "REGOLITH_PDFIUM".to_string(),
            path.to_string_lossy().into_owned(),
        ));
        // The gate found the library, so the compile-time check must pass too; a build that cannot
        // see it is a real failure here, not a warning that the release can ignore.
        env.push(("REGOLITH_REQUIRE_PDFIUM".to_string(), "1".to_string()));
    }
    env
}

/// Variables of a developer's shell that would make a step test something other than this checkout:
/// another binary, a pretended system, or an overwritten baseline (T9).
const NOT_INHERITED: &[&str] = &[
    "REGOLITH_APP_BIN",
    "REGOLITH_FAKE_UNIX",
    "REGOLITH_FRAME_STRESS",
    "REGOLITH_SHAPE_DEBUG",
    "REGOLITH_UPDATE_BASELINE",
    "REGOLITH_UPDATE_GOLDEN",
    "REGOLITH_VAULTS",
];

pub fn run(args: &[String]) -> ExitCode {
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(message) => {
            if message.is_empty() {
                println!("{USAGE}");
                return ExitCode::from(0);
            }
            eprintln!("xtask verify: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    if options.release && options.headless {
        eprintln!("xtask verify: --release cannot be combined with --headless");
        return ExitCode::from(2);
    }

    let root = match repo_root() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("xtask verify: {message}");
            return ExitCode::from(2);
        }
    };
    let log_base = std::env::var_os("REGOLITH_LOG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("Logs"));
    let now = unix_now();
    let run = run_name(now);
    let dir = log_base.join(&run);
    // `--list` is read-only: no run folder, no pruning, no report. It builds the same plan as a real
    // run, with the same flags and preflights, so the printed steps are what would actually run.
    let _active = if options.list {
        None
    } else {
        if let Err(error) = fs::create_dir_all(&dir) {
            eprintln!("xtask verify: cannot create {}: {error}", dir.display());
            return ExitCode::from(1);
        }
        // A parallel `cargo xtask logged` prunes old runs; this marker keeps it away from the gate
        // while it is still writing screenshots and reports into this folder.
        let active = match super::ActiveRun::mark(&dir) {
            Ok(active) => Some(active),
            Err(error) => {
                eprintln!(
                    "xtask verify: cannot mark {} active: {error}",
                    dir.display()
                );
                None
            }
        };
        if let Ok(deleted) = prune_old_runs(&log_base, KEEP_RUNS) {
            for old in deleted {
                eprintln!("xtask: deleted old run {old} (keeping the newest {KEEP_RUNS})");
            }
        }
        active
    };
    let (commit, dirty) = git_state(&root);
    if options.list {
        println!(
            "cargo xtask verify — plan at {commit} ({dirty} changed path(s)); nothing is run:"
        );
    } else {
        println!("cargo xtask verify — run {run}");
        println!("git {commit}, {dirty} changed path(s)");
        println!("logs: {}", dir.display());
    }

    let pdfium = find_pdfium(&root, &options);
    let shared_env = shared_gate_env(&run, &dir, pdfium.as_deref());
    let mut harness = Harness {
        root: root.clone(),
        dir: dir.clone(),
        shared_env,
        index: 0,
        steps: Vec::new(),
        summary_line: None,
        pending_line: None,
        dry: options.list,
    };

    if pdfium.is_none() {
        harness.blocked(
            "PDFium preflight",
            "no libpdfium.so: pass --pdfium PATH, set REGOLITH_PDFIUM, or put it in ../tmp/lib; the PDF tests cannot run",
        );
    }
    if options.release {
        // D146: the checks run locally. A release build must come from a committed tree, and Logs/ is ignored.
        harness.run_step(
            "working tree clean",
            py("scripts/check_tree_clean.py"),
            &[],
            false,
        );
    }
    harness.run_step(
        "fmt check",
        cmd(&["cargo", "fmt", "--all", "--", "--check"]),
        &[],
        false,
    );
    harness.run_step(
        "clippy default",
        cmd(&[
            "cargo",
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
        &[],
        false,
    );
    harness.run_step(
        "clippy all features",
        cmd(&[
            "cargo",
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ]),
        &[],
        false,
    );
    harness.run_step(
        "check default",
        cmd(&["cargo", "check", "--workspace"]),
        &[],
        false,
    );
    harness.run_step(
        "check all features",
        cmd(&["cargo", "check", "--workspace", "--all-features"]),
        &[],
        false,
    );
    // T13: the pure-Rust PDF backend is off by default, so the workspace run compiles its tests to nothing.
    harness.run_step(
        "hayro backend tests",
        cmd(&[
            "cargo",
            "test",
            "-p",
            "regolith-markdown-pdf-core",
            "--features",
            "hayro",
            "--test",
            "hayro_backend",
            "--test",
            "hayro_corpus",
        ]),
        &[],
        false,
    );
    let test_log = harness.run_step(
        "workspace tests",
        cmd(&["cargo", "test", "--workspace", "--no-fail-fast"]),
        &[],
        true,
    );
    // The window's modules are compiled only with this feature, and so are their unit tests (D360).
    harness.run_step(
        "window unit tests",
        cmd(&[
            "cargo",
            "test",
            "-p",
            "regolith-markdown-app-ui",
            "--features",
            "window",
            "--lib",
        ]),
        &[],
        false,
    );
    // T5: a deleted or renamed acceptance test, or a second stub behind an approved id, shows here.
    harness.run_step("test list", py("scripts/check_test_list.py"), &[], false);
    // T4: without the models the OCR tests print NOT RUN and pass, so the run is not complete.
    if !ocr_models_installed() {
        harness.skip(
            "OCR tests",
            "the ocrs models are not installed; run scripts/fetch_ocr_models.py",
        );
    }
    // T9: rewritten references agree with the build under test by definition.
    if std::env::var_os("REGOLITH_UPDATE_GOLDENS").is_some_and(|v| v == "1") {
        harness.skip(
            "reference images",
            "REGOLITH_UPDATE_GOLDENS=1 rewrote them, so they were not compared",
        );
    }
    let summary_log = harness.run_step(
        "test classification",
        vec![
            "python3".to_string(),
            "scripts/test_summary.py".to_string(),
            test_log.to_string_lossy().into_owned(),
            "--allowed-pending".to_string(),
            ALLOWED_PENDING.join(","),
        ],
        &[],
        false,
    );
    if pdfium.is_some() {
        // The shipped backend over PDFium's own 242-file corpus, plus a pixel comparison with Poppler
        // where Poppler is installed. The workspace tests run it only with --all-features, and the
        // release gate must exercise the backend the release actually ships.
        harness.run_step(
            "PDFium corpus",
            cmd(&[
                "cargo",
                "test",
                "-p",
                "regolith-markdown-pdf-core",
                "--features",
                "pdfium",
                "--test",
                "pdfium_corpus",
                "--",
                "--nocapture",
            ]),
            &[],
            false,
        );
    } else {
        harness.skip("PDFium corpus", "blocked by the PDFium preflight");
    }
    if let Ok(text) = fs::read_to_string(&summary_log) {
        harness.summary_line = text
            .lines()
            .find(|line| line.starts_with("passed:"))
            .map(str::to_string);
        harness.pending_line = text
            .lines()
            .find(|line| line.starts_with("pending requirements:"))
            .map(str::to_string);
    }
    // D358: only the three approved acceptance stubs may remain in the default gate. Any new
    // `ACCEPTANCE PENDING` stub fails here even though `test_summary.py` classifies it as pending.
    if options.list {
        harness.skip(
            "pending allowlist",
            "planned verdict: only REQ-OCR-2, REQ-VLT-8 and REQ-WIN-11 may remain pending",
        );
    } else {
        match harness
            .pending_line
            .as_deref()
            .and_then(pending_requirements)
        {
            None => harness.verdict(
                "pending allowlist",
                false,
                "test_summary.py printed no pending-requirements line",
            ),
            Some(ids) => {
                let extra: Vec<&String> = ids
                    .iter()
                    .filter(|id| !ALLOWED_PENDING.contains(&id.as_str()))
                    .collect();
                if extra.is_empty() {
                    harness.verdict(
                        "pending allowlist",
                        true,
                        "only the approved OCR/VLT/WIN acceptance stubs remain",
                    );
                } else {
                    harness.verdict(
                        "pending allowlist",
                        false,
                        &format!(
                            "unapproved pending requirement(s): {}",
                            extra
                                .iter()
                                .map(|id| id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                }
            }
        }
    }
    if options.release {
        if options.list {
            harness.skip(
                "no pending stubs",
                "planned verdict: pass only if test_summary.py reports 0 pending stubs",
            );
        } else {
            let pending = harness.summary_line.as_deref().and_then(pending_stubs);
            match pending {
                Some(0) => harness.verdict(
                    "no pending stubs",
                    true,
                    "a release cannot ship while an acceptance clause is unverified",
                ),
                Some(count) => harness.verdict(
                    "no pending stubs",
                    false,
                    &format!("{count} acceptance stub(s) remain; a release gate fails on them"),
                ),
                None => harness.verdict(
                    "no pending stubs",
                    false,
                    "test_summary.py printed no pending-stub count",
                ),
            }
        }
    }
    harness.run_step("architecture", py("scripts/check_arch.py"), &[], false);
    // P2: no duplicate items inside a module or an impl block. It has no dependencies and takes under a second.
    harness.run_step(
        "duplicate items",
        py("scripts/check_duplicates.py"),
        &[],
        false,
    );
    harness.run_step("licences", cmd(&["scripts/check-licenses.sh"]), &[], false);
    harness.run_step(
        "headless screenshots",
        cmd(&[
            "cargo",
            "test",
            "-p",
            "regolith-markdown-app-ui",
            "--all-features",
            "--test",
            "screenshots",
            "--",
            "--nocapture",
        ]),
        &[],
        false,
    );
    harness.run_step(
        "ui coverage",
        py("scripts/check_ui_coverage.py"),
        &[],
        false,
    );
    harness.run_step(
        "packaging",
        py("packaging/linux/check_packages.py"),
        &[],
        false,
    );
    harness.run_step(
        "python tests",
        cmd(&[
            "python3",
            "-m",
            "unittest",
            "discover",
            "-s",
            "scripts",
            "-p",
            "test_*.py",
        ]),
        &[],
        false,
    );

    if options.headless {
        harness.skip(
            "window build + XTEST",
            "--headless was given; the window is NOT validated",
        );
        harness.skip(
            "Wayland capture",
            "--headless was given; the window is NOT validated",
        );
    } else {
        let blockers = window_blockers(&options);
        if blockers.is_empty() {
            harness.run_step(
                "window build",
                cmd(&["cargo", "build", "--bin", "regolith"]),
                &[],
                false,
            );
            let release_built = if options.release {
                harness.run_step(
                    "release build",
                    cmd(&[
                        "cargo",
                        "build",
                        "--release",
                        "--bin",
                        "regolith",
                        "--locked",
                    ]),
                    &[],
                    false,
                );
                options.list
                    || harness
                        .steps
                        .last()
                        .is_some_and(|step| step.status == Status::Pass)
            } else {
                false
            };
            harness.run_step(
                "XTEST real window",
                cmd(&[
                    "cargo",
                    "test",
                    "-p",
                    "regolith-markdown-app-ui",
                    "--features",
                    "x11-capture",
                    "--test",
                    "x11_capture",
                    "--",
                    "--nocapture",
                ]),
                &[],
                false,
            );
            // D358: the runtime half of the control inventory: every mapped control's marker must
            // appear in its scenario's real app log from this run. Without OCR models the `ocr`
            // scenario is skipped by the suite, so its one control is explicitly NOT RUN here.
            let mut runtime_check = py("scripts/inventory_controls.py");
            runtime_check.push("--logs".to_string());
            runtime_check.push(dir.to_string_lossy().into_owned());
            if !ocr_models_installed() {
                runtime_check.push("--not-run".to_string());
                runtime_check.push("ocr".to_string());
            }
            harness.run_step("ui control runtime", runtime_check, &[], false);
            if options.release {
                if !release_built {
                    harness.skip("release smoke", "the release build did not succeed");
                } else if let Some(lib) = &pdfium {
                    let mut release_smoke = py("scripts/release_smoke.py");
                    release_smoke.push("--app".to_string());
                    release_smoke.push("target/release/regolith".to_string());
                    release_smoke.push("--pdfium".to_string());
                    release_smoke.push(lib.to_string_lossy().into_owned());
                    harness.run_step("release smoke", release_smoke, &[], false);
                } else {
                    harness.blocked("release smoke", "blocked by the PDFium preflight");
                }
            }
            if options.wayland {
                harness.run_step(
                    "Wayland capture",
                    cmd(&[
                        "cargo",
                        "test",
                        "-p",
                        "regolith-markdown-app-ui",
                        "--features",
                        "wayland-capture",
                        "--test",
                        "wayland_capture",
                        "--",
                        "--nocapture",
                    ]),
                    &[],
                    false,
                );
            } else {
                harness.skip("Wayland capture", "--no-wayland was given");
            }
        } else {
            harness.blocked("window preflight", &blockers.join("; "));
            harness.skip("window build + XTEST", "blocked by the window preflight");
            if options.release {
                harness.skip("release build + smoke", "blocked by the window preflight");
            }
            harness.skip("Wayland capture", "blocked by the window preflight");
        }
    }

    if options.list {
        return ExitCode::from(0);
    }

    let failed = harness
        .steps
        .iter()
        .any(|step| matches!(step.status, Status::Fail | Status::Blocked));
    let skipped = harness
        .steps
        .iter()
        .filter(|step| step.status == Status::Skip)
        .count();
    let overall = if failed { "FAIL" } else { "PASS" };
    let complete = !options.headless && skipped == 0;
    println!();
    println!(
        "{:<26} {:<8} {:>4} {:>7}  log",
        "step", "status", "exit", "seconds"
    );
    for step in &harness.steps {
        println!(
            "{:<26} {:<8} {:>4} {:>7.1}  {}",
            step.name,
            step.status.word(),
            step.code.map_or("-".to_string(), |code| code.to_string()),
            step.seconds,
            step.log
                .as_ref()
                .map_or(String::new(), |path| path.display().to_string())
        );
        if !step.note.is_empty() {
            println!("  note: {}", step.note);
        }
    }
    println!();
    if let Some(line) = &harness.summary_line {
        println!("{line}");
    }
    println!(
        "OVERALL: {overall}{}",
        if complete { "" } else { " (INCOMPLETE)" }
    );

    let report_path = dir.join("verification.md");
    let json_path = dir.join("verification.json");
    let mut report = String::new();
    report.push_str(&format!("# Regolith verification — {run}\n\n"));
    report.push_str(&format!("- git: `{commit}` ({dirty} changed path(s))\n"));
    report.push_str(&format!(
        "- headless: {}\n",
        if options.headless { "yes" } else { "no" }
    ));
    report.push_str(&format!("- overall: **{overall}**\n"));
    if !complete {
        report.push_str("- **INCOMPLETE**: at least one layer was skipped or blocked.\n");
    }
    if let Some(line) = &harness.summary_line {
        report.push_str(&format!("- tests: `{line}`\n"));
    }
    report.push_str("\n| step | status | exit | seconds | log |\n|---|---|---:|---:|---|\n");
    for step in &harness.steps {
        report.push_str(&format!(
            "| {} | {} | {} | {:.1} | {} |\n",
            step.name,
            step.status.word(),
            step.code.map_or("-".to_string(), |code| code.to_string()),
            step.seconds,
            step.log
                .as_ref()
                .map_or(String::new(), |path| path.display().to_string())
        ));
        if !step.note.is_empty() {
            report.push_str(&format!("| | note | | | {} |\n", step.note));
        }
    }
    let report_written = fs::write(&report_path, report);
    if let Err(error) = &report_written {
        eprintln!(
            "xtask verify: cannot write {}: {error}",
            report_path.display()
        );
    }

    let mut json = String::from("{\n");
    json.push_str(&format!("  \"run\": \"{}\",\n", json_escape(&run)));
    json.push_str(&format!("  \"commit\": \"{}\",\n", json_escape(&commit)));
    json.push_str(&format!("  \"dirty\": {dirty},\n"));
    json.push_str(&format!("  \"headless\": {},\n", options.headless));
    json.push_str(&format!("  \"complete\": {complete},\n"));
    json.push_str(&format!("  \"overall\": \"{}\",\n", overall.to_lowercase()));
    if let Some(line) = &harness.summary_line {
        json.push_str(&format!("  \"tests\": \"{}\",\n", json_escape(line)));
    }
    json.push_str("  \"steps\": [\n");
    for (index, step) in harness.steps.iter().enumerate() {
        json.push_str("    {");
        json.push_str(&format!(
            "\"name\": \"{}\", \"status\": \"{}\", \"exit\": {}, \"seconds\": {:.3}, \"log\": \"{}\", \"note\": \"{}\"",
            json_escape(&step.name),
            step.status.json(),
            step.code.map_or("null".to_string(), |code| code.to_string()),
            step.seconds,
            step.log
                .as_ref()
                .map_or(String::new(), |path| json_escape(&path.display().to_string())),
            json_escape(&step.note)
        ));
        json.push('}');
        if index + 1 != harness.steps.len() {
            json.push(',');
        }
        json.push('\n');
    }
    json.push_str("  ]\n}\n");
    let json_written = fs::write(&json_path, json);
    if let Err(error) = &json_written {
        eprintln!(
            "xtask verify: cannot write {}: {error}",
            json_path.display()
        );
    }
    println!("report: {}", report_path.display());
    println!("json:   {}", json_path.display());

    gate_exit(
        failed,
        complete,
        report_written.is_ok() && json_written.is_ok(),
    )
}

/// The gate's exit code (Shell D6, owner option C): 0 only for a complete validated pass;
/// 1 for a failed or blocked step or an unwritten report; 2 for a run that passed everything
/// it ran but is incomplete — the same code usage errors use, since both mean nothing was
/// validated. In practice incompleteness without a blocked step only comes from the deliberate
/// `--headless` / `--no-wayland` skips, because a default run's blocked layers already fail.
fn gate_exit(failed: bool, complete: bool, writes_ok: bool) -> ExitCode {
    if failed || !writes_ok {
        ExitCode::from(1)
    } else if !complete {
        ExitCode::from(2)
    } else {
        ExitCode::from(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pending_requirement_line_is_read_and_allowlisted() {
        assert_eq!(
            pending_requirements("pending requirements: REQ-OCR-2 REQ-VLT-8 REQ-WIN-11"),
            Some(vec![
                "REQ-OCR-2".to_string(),
                "REQ-VLT-8".to_string(),
                "REQ-WIN-11".to_string()
            ])
        );
        assert_eq!(
            pending_requirements("pending requirements: (none)"),
            Some(Vec::new())
        );
        assert_eq!(pending_requirements("passed: 1"), None);
        assert!(ALLOWED_PENDING.contains(&"REQ-OCR-2"));
        assert!(ALLOWED_PENDING.contains(&"REQ-VLT-8"));
        assert!(ALLOWED_PENDING.contains(&"REQ-WIN-11"));
        assert_eq!(ALLOWED_PENDING.len(), 3);
    }

    #[test]
    fn the_pending_count_is_read_from_the_summary_line() {
        assert_eq!(
            pending_stubs("passed: 1537   pending stubs: 5   REAL failures: 0   build errors: 0"),
            Some(5)
        );
        assert_eq!(
            pending_stubs("passed: 10   pending stubs: 0   REAL failures: 0   build errors: 0"),
            Some(0)
        );
        assert_eq!(pending_stubs("passed: 10"), None);
        assert_eq!(pending_stubs("passummary"), None);
    }

    #[test]
    fn a_complete_pass_exits_0_an_incomplete_pass_exits_2_and_a_failure_exits_1() {
        // Shell D6 (owner option C): the three states stay distinguishable by exit code.
        assert_eq!(gate_exit(false, true, true), ExitCode::from(0));
        assert_eq!(gate_exit(false, false, true), ExitCode::from(2));
        assert_eq!(gate_exit(true, true, true), ExitCode::from(1));
        assert_eq!(gate_exit(true, false, true), ExitCode::from(1));
        assert_eq!(gate_exit(false, true, false), ExitCode::from(1));
        assert_eq!(gate_exit(false, false, false), ExitCode::from(1));
    }

    #[test]
    fn the_gate_environment_sets_ci_so_a_missing_golden_fails_the_gate() {
        // Shell D6 (owner option B): every gate step runs with CI=1, so the golden store
        // refuses to create a missing reference under the gate; the run folder and the
        // found PDFium library ride along as before.
        let dir = Path::new("/tmp/logs/run1");
        let env = shared_gate_env("run1", dir, None);
        assert!(env.iter().any(|(k, v)| k == "CI" && v == "1"), "{env:?}");
        assert!(env.iter().any(|(k, v)| k == "REGOLITH_RUN" && v == "run1"));
        assert!(
            env.iter()
                .any(|(k, v)| k == "REGOLITH_LOG_DIR" && v == "/tmp/logs/run1")
        );
        assert!(!env.iter().any(|(k, _)| k == "REGOLITH_PDFIUM"));
        let env = shared_gate_env("run1", dir, Some(Path::new("/lib/libpdfium.so")));
        assert!(env.iter().any(|(k, v)| k == "CI" && v == "1"));
        assert!(
            env.iter()
                .any(|(k, v)| k == "REGOLITH_PDFIUM" && v == "/lib/libpdfium.so")
        );
        assert!(
            env.iter()
                .any(|(k, v)| k == "REGOLITH_REQUIRE_PDFIUM" && v == "1")
        );
    }

    #[test]
    fn an_explicit_pdfium_path_wins_and_a_missing_one_is_not_a_fallback() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
        let options = |pdfium: PathBuf| Options {
            headless: false,
            wayland: true,
            list: false,
            release: false,
            pdfium: Some(pdfium),
        };
        let existing = root.join("Cargo.toml");
        assert_eq!(
            find_pdfium(&root, &options(existing.clone())),
            Some(existing)
        );
        assert_eq!(
            find_pdfium(
                &root,
                &options(PathBuf::from("/nonexistent/regolith-libpdfium.so"))
            ),
            None,
            "a missing explicit --pdfium blocks the preflight instead of using another library"
        );
    }
}
