//! Repository tasks, run as `cargo xtask <task>` (see `.cargo/config.toml`).
//!
//! `cargo xtask logged COMMAND [ARGS...]` runs COMMAND and keeps its whole output in a log file, in `Logs/`
//! at the repository root (or in `REGOLITH_LOG_DIR`). This replaces `scripts/logged.sh`.
//!
//! Every log starts with a header that says how the run was made: the command, the working directory, the
//! start time (UTC), the host, rustc and cargo versions, the toolchain, the git commit and the number of
//! changed paths, a fingerprint of `Cargo.lock`, and the `RUST*`/`CARGO*` environment. Then comes the
//! command's output, stdout and stderr together in the order they arrive, and the exit code.
//!
//! The task has no dependencies (standard library only). It shells out only to the tools it reports on
//! (`rustc`, `cargo`, `rustup`, `git`), never through a shell.
//!
//! Each run has its own folder, `Logs/<run>/`, and every command in the run writes its log there. The run's name is
//! the `REGOLITH_RUN` timestamp the block sets; a command run on its own is a run of its own. Only the newest
//! `KEEP_RUNS` run folders are kept: when a new run starts, the older ones are deleted whole. The application's own
//! logs (`regolith-*.log`) are not touched.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: cargo xtask logged COMMAND [ARGS...]\n  e.g.  cargo xtask logged cargo test --workspace --no-fail-fast";

/// How many runs are kept, counted in run folders. When a new run starts, the oldest runs beyond this number are deleted.
const KEEP_RUNS: usize = 5;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((task, rest)) if task == "logged" && !rest.is_empty() => run_logged(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The repository root: this crate lives in `crates/xtask`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("the repository root exists")
}

fn run_logged(cmd: &[String]) -> ExitCode {
    let root = repo_root();
    let base = std::env::var_os("REGOLITH_LOG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("Logs"));
    let now = unix_now();
    let log_dir = base.join(run_name(now));
    if let Err(e) = fs::create_dir_all(&log_dir) {
        eprintln!("xtask: cannot create {}: {e}", log_dir.display());
        return ExitCode::from(1);
    }
    let log_path = log_dir.join(format!("{}_{}.log", stamp(now), name_of(cmd)));
    let mut file = match File::create(&log_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("xtask: cannot create {}: {e}", log_path.display());
            return ExitCode::from(1);
        }
    };
    if let Err(e) = write_header(&mut file, &root, cmd, &log_path, now) {
        eprintln!("xtask: cannot write {}: {e}", log_path.display());
        return ExitCode::from(1);
    }

    match prune_old_runs(&base, KEEP_RUNS) {
        Ok(deleted) => {
            for run in deleted {
                eprintln!("xtask: deleted old run {run} (keeping the newest {KEEP_RUNS})");
            }
        }
        Err(e) => eprintln!("xtask: could not clean up old runs in {}: {e}", base.display()),
    }

    let mut child = match spawn(cmd) {
        Ok(child) => child,
        Err(e) => {
            let _ = writeln!(file, "# spawn failed: {e}");
            let _ = writeln!(file, "# exit:     127");
            eprintln!("xtask: cannot run {}: {e}", cmd[0]);
            eprintln!("log written to: {}", log_path.display());
            return ExitCode::from(127);
        }
    };
    let log = Arc::new(Mutex::new(file));
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let readers = [
        pump_stdout(stdout, Arc::clone(&log)),
        pump_stderr(stderr, Arc::clone(&log)),
    ];
    for reader in readers {
        let _ = reader.join();
    }
    let code = wait_code(&mut child);

    if let Ok(mut f) = log.lock() {
        let _ = writeln!(f, "{}", "-".repeat(70));
        let _ = writeln!(f, "# exit:     {code}");
        let _ = writeln!(f, "# finished: {}", iso(unix_now()));
    }
    eprintln!("log written to: {}", log_path.display());
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Start the command with the settings the logs assume: plain text, and a backtrace on panic unless the
/// caller set one.
fn spawn(cmd: &[String]) -> io::Result<Child> {
    let backtrace = std::env::var("RUST_BACKTRACE").unwrap_or_else(|_| "1".to_string());
    Command::new(&cmd[0])
        .args(&cmd[1..])
        .env("CARGO_TERM_COLOR", "never")
        .env("RUST_BACKTRACE", backtrace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn wait_code(child: &mut Child) -> i32 {
    match child.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("xtask: waiting for the command failed: {e}");
            1
        }
    }
}

fn pump_stdout(reader: ChildStdout, log: Arc<Mutex<File>>) -> JoinHandle<()> {
    thread::spawn(move || copy_lines(BufReader::new(reader), &log, false))
}

fn pump_stderr(reader: ChildStderr, log: Arc<Mutex<File>>) -> JoinHandle<()> {
    thread::spawn(move || copy_lines(BufReader::new(reader), &log, true))
}

/// Copy a stream line by line to the terminal (stderr or stdout) and to the log. Bytes that are not UTF-8
/// are shown with replacement characters rather than stopping the copy.
fn copy_lines<R: BufRead>(mut reader: R, log: &Mutex<File>, to_stderr: bool) {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        let line = text.trim_end_matches(['\n', '\r']);
        if let Ok(mut f) = log.lock() {
            let _ = writeln!(f, "{line}");
        }
        if to_stderr {
            let _ = writeln!(io::stderr(), "{line}");
        } else {
            let _ = writeln!(io::stdout(), "{line}");
        }
    }
}

fn write_header(
    file: &mut File,
    root: &Path,
    cmd: &[String],
    log_path: &Path,
    now: i64,
) -> io::Result<()> {
    writeln!(file, "# command:  {}", cmd.join(" "))?;
    let cwd = std::env::current_dir().map_or_else(|_| "?".to_string(), |d| d.display().to_string());
    writeln!(file, "# cwd:      {cwd}")?;
    writeln!(file, "# started:  {}", iso(now))?;
    writeln!(
        file,
        "# host:     {} {} {}",
        std::env::consts::OS,
        kernel_release(),
        std::env::consts::ARCH
    )?;
    if let Some(v) = capture(Command::new("rustc").arg("--version")) {
        writeln!(file, "# rustc:    {v}")?;
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    if let Some(v) = capture(Command::new(&cargo).arg("--version")) {
        writeln!(file, "# cargo:    {v}")?;
    }
    let toolchain = capture(Command::new("rustup").args(["show", "active-toolchain"]))
        .and_then(|s| s.lines().next().map(str::to_string));
    if let Some(t) = toolchain {
        writeln!(file, "# toolchain: {t}")?;
    }
    match capture(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["rev-parse", "HEAD"]),
    ) {
        Some(commit) => {
            let changed = capture(
                Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(["status", "--porcelain"]),
            )
            .map_or(0, |s| s.lines().count());
            writeln!(file, "# git:      {commit}")?;
            writeln!(file, "# dirty:    {changed} changed path(s)")?;
        }
        None => writeln!(
            file,
            "# git:      none (no repository at {})",
            root.display()
        )?,
    }
    match fs::read(root.join("Cargo.lock")) {
        Ok(bytes) => writeln!(file, "# Cargo.lock: {:016x} (fnv1a64)", fnv1a64(&bytes))?,
        Err(_) => writeln!(file, "# Cargo.lock: none")?,
    }
    writeln!(file, "# env (RUST*/CARGO*/RUSTFLAGS):")?;
    let mut vars: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| k.starts_with("RUST") || k.starts_with("CARGO"))
        .collect();
    vars.sort();
    for (k, v) in vars {
        writeln!(file, "#   {k}={v}")?;
    }
    writeln!(file, "#   CARGO_TERM_COLOR=never (set for the command)")?;
    writeln!(file, "#   RUST_BACKTRACE (set for the command, default 1)")?;
    writeln!(file, "# tool:     cargo xtask logged (crates/xtask)")?;
    writeln!(file, "# log:      {}", log_path.display())?;
    writeln!(file, "{}", "-".repeat(70))
}

/// Run a tool and return its trimmed standard output, or `None` if it cannot be run or fails.
fn capture(cmd: &mut Command) -> Option<String> {
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn kernel_release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

/// The log file name, from the command: words joined by `_`, limited to letters, digits and `_ . = -`,
/// at most 60 characters. Same rule as the old shell script.
fn name_of(cmd: &[String]) -> String {
    let mut out = String::new();
    let mut last_was_underscore = false;
    for c in cmd.join("_").chars() {
        let c = if c == ' ' || c == '/' { '_' } else { c };
        if c == '_' {
            if last_was_underscore {
                continue;
            }
            last_was_underscore = true;
        } else {
            last_was_underscore = false;
        }
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '=' | '-') {
            out.push(c);
        }
    }
    out.chars().take(60).collect()
}

/// `YYYYMMDD-HHMMSS`: fifteen characters, a dash after the eighth, digits everywhere else.
fn is_stamp(s: &str) -> bool {
    s.len() == 15
        && s.bytes()
            .enumerate()
            .all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
}

/// The name of the run a command belongs to: the `REGOLITH_RUN` value the block set, when it is a timestamp.
/// Otherwise the command's own timestamp, so a command run on its own is a run of its own.
fn run_name(now: i64) -> String {
    match std::env::var("REGOLITH_RUN") {
        Ok(v) if is_stamp(v.trim()) => v.trim().to_string(),
        _ => stamp(now),
    }
}

/// The run an entry of the log folder belongs to, if it is one. A run folder is a directory named with a
/// timestamp. Before run folders existed, each run's logs sat loose in the folder, as `YYYYMMDD-HHMMSS_<command>.log`;
/// those count as runs too, so they are retired like any other.
fn run_of_entry(name: &str, is_dir: bool) -> Option<&str> {
    if is_dir {
        return is_stamp(name).then_some(name);
    }
    let stamp = name.get(..15)?;
    let rest = &name[15..];
    (is_stamp(stamp) && rest.starts_with('_') && rest.ends_with(".log")).then_some(stamp)
}

/// Keep the newest `keep` runs in `base` and delete the rest, whole: the run folder and any loose logs of that run.
/// Other entries, such as the application's own logs, are not touched. Returns the runs deleted, oldest first.
fn prune_old_runs(base: &Path, keep: usize) -> io::Result<Vec<String>> {
    let mut runs: Vec<String> = Vec::new();
    for entry in fs::read_dir(base)?.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if let Some(run) = run_of_entry(&name, is_dir) {
            runs.push(run.to_string());
        }
    }
    runs.sort();
    runs.dedup();
    let excess = runs.len().saturating_sub(keep);
    let mut deleted = Vec::new();
    for run in runs.drain(..excess) {
        let folder = base.join(&run);
        if folder.is_dir() {
            fs::remove_dir_all(&folder)?;
        }
        for entry in fs::read_dir(base)?.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if !is_dir && run_of_entry(&name, false) == Some(run.as_str()) {
                fs::remove_file(entry.path())?;
            }
        }
        deleted.push(run);
    }
    Ok(deleted)
}

/// A fingerprint of a file, FNV-1a 64-bit. Not a cryptographic hash: it only tells two logs apart.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Civil date (year, month, day) from days since 1970-01-01 (Howard Hinnant's algorithm, proleptic Gregorian).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// (year, month, day, hour, minute, second) in UTC.
fn parts(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}

/// `YYYY-MM-DDTHH:MM:SS+00:00`
fn iso(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}+00:00")
}

/// `YYYYMMDD-HHMMSS` in UTC, for file names.
fn stamp(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(secs);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_match_known_days() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(10_957), (2000, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29), "2000 is a leap year");
        assert_eq!(civil(11_017), (2000, 3, 1));
    }

    #[test]
    fn iso_and_stamp_use_utc() {
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00+00:00");
        assert_eq!(stamp(951_782_400 + 3_723), "20000229-010203");
    }

    #[test]
    fn only_timestamps_name_a_run() {
        assert!(is_stamp("20261110-221943"));
        assert!(!is_stamp("20261110_221943"));
        assert!(!is_stamp("2026111X-221943"));
        assert!(!is_stamp("20261110-221943_cargo"));
        assert!(!is_stamp("regolith-2026-11-10"));
    }

    #[test]
    fn the_oldest_runs_are_deleted_whole_and_the_newest_are_kept() {
        let base = std::env::temp_dir().join(format!("xtask-prune-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create the test folder");
        for n in 0..7 {
            let run = format!("20261110-22000{n}");
            let folder = base.join(&run);
            fs::create_dir_all(&folder).expect("create a run folder");
            for command in ["cargo_fmt", "cargo_test"] {
                fs::write(folder.join(format!("{run}_{command}.log")), "output").expect("write a log");
            }
        }
        fs::write(base.join("20260101-000000_old.log"), "a loose log from before run folders")
            .expect("write a loose log");
        fs::write(base.join("regolith-2026-11-10_170541.log"), "app log").expect("write an app log");
        fs::create_dir_all(base.join("notes")).expect("create a folder that is not a run");

        let deleted = prune_old_runs(&base, 5).expect("prune");

        assert_eq!(deleted, ["20260101-000000", "20261110-220000", "20261110-220001"]);
        assert!(!base.join("20261110-220000").exists(), "a deleted run is deleted whole");
        assert!(!base.join("20260101-000000_old.log").exists(), "a loose log of a deleted run goes too");
        assert!(base.join("20261110-220002").join("20261110-220002_cargo_fmt.log").exists());
        assert!(base.join("20261110-220006").join("20261110-220006_cargo_test.log").exists());
        assert!(base.join("regolith-2026-11-10_170541.log").exists(), "the application's logs are not runs");
        assert!(base.join("notes").exists(), "a folder that is not a run is not touched");
        fs::remove_dir_all(&base).expect("remove the test folder");
    }

    #[test]
    fn names_keep_only_safe_characters() {
        let cmd: Vec<String> = [
            "cargo",
            "test",
            "--workspace",
            "--no-fail-fast",
            "a/b c",
            "x:y",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            name_of(&cmd),
            "cargo_test_--workspace_--no-fail-fast_a_b_c_xy"
        );
        let long: Vec<String> = vec!["q".repeat(200)];
        assert_eq!(name_of(&long).len(), 60);
    }
}
