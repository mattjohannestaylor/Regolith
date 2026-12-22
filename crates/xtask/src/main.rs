//! Repository tasks, run as `cargo xtask <task>` (see `.cargo/config.toml`).
//!
//! `cargo xtask logged COMMAND [ARGS...]` runs COMMAND and keeps its whole output in a log file, in `Logs/`
//! at the repository root (or in `REGOLITH_LOG_DIR`). This replaces `scripts/logged.sh`.
//!
//! Every log starts with a header that says how the run was made: the command, the working directory, the
//! start time (UTC), the host, rustc and cargo versions, the toolchain, the git commit and the number of
//! changed paths, a fingerprint of `Cargo.lock`, and the `RUST*`/`CARGO*` environment. Then comes the
//! command's output, and the exit code. The command's stdout and stderr are the two ends of one pipe, so the log holds
//! its lines in the order it wrote them (before 0.3.34 they were two pipes read by two threads, and which line reached
//! the log first was a race). The price is that the log, and the terminal echo, cannot tell the two streams apart.
//!
//! The task has no dependencies (standard library only). It shells out only to the tools it reports on
//! (`rustc`, `cargo`, `rustup`, `git`), never through a shell.
//!
//! Each run has its own folder, `Logs/<run>/`, and every command in the run writes its log there. The run's name is
//! the `REGOLITH_RUN` timestamp the block sets; a command run on its own is a run of its own. Only the newest
//! `KEEP_RUNS` development run folders are kept, and separately only the newest `KEEP_VERIFICATION_RUNS`
//! verification runs (so development logging cannot evict gate evidence): when a new run starts, the older
//! ones are deleted whole. The application's own logs (`regolith-*.log`) are not touched. `logged` pins
//! the child's `REGOLITH_LOG_DIR` to its run folder — for xtask itself the variable names the base
//! folder, for the app and the harnesses the exact folder.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

mod verify;

/// What to do when the gate is interrupted (D221). Without this, killing `cargo xtask verify` killed
/// only cargo: xtask and its whole tree — the test binary, sway, the app — kept running with nothing
/// attached to them, which looked exactly like a hung gate.
#[cfg(unix)]
mod signals {
    use std::os::raw::{c_int, c_ulong};
    use std::sync::atomic::{AtomicI32, Ordering};

    const SIGHUP: c_int = 1;
    const SIGINT: c_int = 2;
    const SIGKILL: c_int = 9;
    const SIGTERM: c_int = 15;
    const PR_SET_PDEATHSIG: c_int = 1;

    unsafe extern "C" {
        fn kill(pid: c_int, signal: c_int) -> c_int;
        fn signal(number: c_int, handler: extern "C" fn(c_int)) -> usize;
        fn prctl(option: c_int, ...) -> c_int;
        fn nanosleep(request: *const Timespec, remaining: *mut Timespec) -> c_int;
        fn _exit(status: c_int) -> !;
    }

    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: i64,
    }

    /// The process group of the step currently running, or 0. Written by the spawning thread, read
    /// by the handler; only the group is touched, so nothing here allocates or locks.
    static ACTIVE_GROUP: AtomicI32 = AtomicI32::new(0);

    extern "C" fn on_signal(_number: c_int) {
        let group = ACTIVE_GROUP.load(Ordering::SeqCst);
        if group > 0 {
            unsafe {
                kill(-group, SIGTERM);
                // Give the step a moment to shut its own children down (sway and the app write
                // their logs on the way out), then make sure nothing survives.
                let grace = Timespec {
                    seconds: 2,
                    nanoseconds: 0,
                };
                nanosleep(&grace, std::ptr::null_mut());
                kill(-group, SIGKILL);
            }
        }
        unsafe { _exit(130) }
    }

    /// Whether `pid` still exists. `kill(pid, 0)` signals nothing: it only reports whether the
    /// process is there (a process we may not signal counts as alive).
    pub fn pid_alive(pid: i32) -> bool {
        if pid <= 0 {
            return false;
        }
        let code = unsafe { kill(pid, 0) };
        if code == 0 {
            return true;
        }
        // EPERM: the process exists but belongs to another user.
        std::io::Error::last_os_error().raw_os_error() == Some(1)
    }

    /// Take SIGTERM, SIGINT and SIGHUP and turn them into "kill the active step group, then exit".
    pub fn install() {
        for number in [SIGTERM, SIGINT, SIGHUP] {
            unsafe {
                signal(number, on_signal);
            }
        }
    }

    /// Die with our parent: `cargo xtask verify` is a child of cargo, and cargo does not forward a
    /// signal it receives. With this, killing cargo SIGTERMs xtask, whose handler cleans up (D221).
    pub fn die_with_parent() {
        unsafe {
            prctl(PR_SET_PDEATHSIG, SIGTERM as c_ulong);
        }
    }

    /// Make a spawned step die with xtask even if xtask is SIGKILLed and its handler never runs.
    pub fn die_with_xtask() -> std::io::Result<()> {
        let code = unsafe { prctl(PR_SET_PDEATHSIG, SIGTERM as c_ulong) };
        if code == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    pub fn watch_group(pid: u32) {
        ACTIVE_GROUP.store(pid as i32, Ordering::SeqCst);
    }

    pub fn forget_group() {
        ACTIVE_GROUP.store(0, Ordering::SeqCst);
    }
}

const USAGE: &str = "usage: cargo xtask logged COMMAND [ARGS...]\n       cargo xtask verify [--headless] [--no-wayland] [--list] [--pdfium PATH]\n  e.g.  cargo xtask logged cargo test --workspace --no-fail-fast\n        cargo xtask verify";

/// How many development runs are kept, counted in run folders. When a new run starts, the oldest runs beyond this
/// number are deleted.
const KEEP_RUNS: usize = 5;

/// How many verification runs (folders with a `verification.md`) are kept. They are capped separately because a
/// green gate is release evidence: development logging must not be able to evict it (2026-12-03 incident).
const KEEP_VERIFICATION_RUNS: usize = 3;

fn main() -> ExitCode {
    #[cfg(unix)]
    {
        signals::install();
        signals::die_with_parent();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((task, rest)) if task == "logged" && !rest.is_empty() => run_logged(rest),
        Some((task, rest)) if task == "verify" => verify::run(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Walk up to the nearest workspace manifest. Kept pure so it can be tested without touching the tree.
fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        let manifest = dir.join("Cargo.toml");
        if let Ok(text) = fs::read_to_string(&manifest)
            && text.lines().any(|line| line.trim() == "[workspace]")
        {
            return Some(dir.to_path_buf());
        }
    }
    None
}

/// The repository root: discover it at run time. `env!("CARGO_MANIFEST_DIR")` is baked in when the
/// task is compiled, so a repository copied out of the container keeps a binary that looks for the
/// container's path and panics on the owner's machine (2026-11-27).
fn repo_root_from(cwd: &Path) -> Result<PathBuf, String> {
    find_workspace_root(cwd)
        .ok_or_else(|| format!("no workspace root found above {}", cwd.display()))
}

fn repo_root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|error| format!("the current directory: {error}"))?;
    repo_root_from(&cwd)
}

fn run_logged(cmd: &[String]) -> ExitCode {
    let root = match repo_root() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("xtask: {message}");
            return ExitCode::from(2);
        }
    };
    // For xtask itself `REGOLITH_LOG_DIR` is the base folder run folders are created in. For the
    // child it is pinned below to this run's exact folder — the one meaning the app and the
    // harnesses give it — so a plain `cargo xtask logged cargo run` keeps the app's own
    // `regolith-*.log` inside the run folder instead of loose at the `Logs/` root (audit F5,
    // D356). `verify` already pins its children the same way.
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
    // Keep a concurrent `prune_old_runs` (from another `cargo xtask logged`, or from a gate) from
    // deleting this folder while the command is still writing to it.
    let _active = ActiveRun::mark(&log_dir);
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
        Err(e) => eprintln!(
            "xtask: could not clean up old runs in {}: {e}",
            base.display()
        ),
    }

    let (mut child, output) = match spawn_with_env(
        cmd,
        &[(
            "REGOLITH_LOG_DIR".to_string(),
            log_dir.to_string_lossy().into_owned(),
        )],
        &[],
    ) {
        Ok(started) => started,
        Err(e) => {
            if let Err(error) = writeln!(file, "# spawn failed: {e}")
                .and_then(|()| writeln!(file, "# exit:     127"))
            {
                eprintln!("xtask: cannot write {}: {error}", log_path.display());
            }
            eprintln!("xtask: cannot run {}: {e}", cmd[0]);
            eprintln!("log written to: {}", log_path.display());
            return ExitCode::from(127);
        }
    };
    // One pipe carries both of the command's streams, so reading it gives the lines in the order the command wrote them.
    let copy_result = copy_lines(BufReader::new(output), &mut file, &mut io::stdout());
    let code = wait_code(&mut child);

    let trailer = writeln!(file, "{}", "-".repeat(70))
        .and_then(|()| writeln!(file, "# exit:     {code}"))
        .and_then(|()| writeln!(file, "# finished: {}", iso(unix_now())));
    // A log that could not be written in full is a failed run however the command
    // itself did (audit D6): the log is the evidence, and the header/create paths
    // above already fail the same way. The child has been reaped either way.
    if let Err(error) = copy_result.and(trailer) {
        eprintln!("xtask: cannot write {}: {error}", log_path.display());
        return ExitCode::from(1);
    }
    eprintln!("log written to: {}", log_path.display());
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Start the command with the settings the logs assume: plain text, and a backtrace on panic unless the caller set one.
///
/// Its stdout and stderr are the same pipe (`std::io::pipe`, stable since Rust 1.87, on Unix and on Windows alike). The
/// operating system then keeps the order of the writes, which two pipes read by two threads did not: cargo's stderr lines
/// were spliced into a test binary's output in a different place in every run. Returns the child and the read end.
#[cfg(test)]
fn spawn(cmd: &[String]) -> io::Result<(Child, io::PipeReader)> {
    spawn_with_env(cmd, &[], &[])
}

/// [`spawn`] with extra environment variables, used by `cargo xtask verify` to keep every child in
/// the same run folder and to pass an explicitly chosen PDFium library.
fn spawn_with_env(
    cmd: &[String],
    envs: &[(String, String)],
    without: &[&str],
) -> io::Result<(Child, io::PipeReader)> {
    let backtrace = std::env::var("RUST_BACKTRACE").unwrap_or_else(|_| "1".to_string());
    let (reader, writer) = io::pipe()?;
    let mut command = Command::new(&cmd[0]);
    command.args(&cmd[1..]);
    for name in without {
        command.env_remove(name);
    }
    command
        .env("CARGO_TERM_COLOR", "never")
        .env("RUST_BACKTRACE", backtrace)
        .envs(envs.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    // A step runs in its own process group so interrupting the gate can kill the whole tree at
    // once, and asks to be SIGTERMed if xtask dies (D221). Windows has neither.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        unsafe {
            command.pre_exec(signals::die_with_xtask);
        }
    }
    let child = command.spawn()?;
    // The command holds this process's copies of the write end until it is dropped, and the reader sees the end of the
    // output only when the last copy is closed: without this the copy below would wait for ever.
    drop(command);
    #[cfg(unix)]
    signals::watch_group(child.id());
    Ok((child, reader))
}

fn wait_code(child: &mut Child) -> i32 {
    let status = child.wait();
    #[cfg(unix)]
    signals::forget_group();
    match status {
        Ok(status) => status.code().unwrap_or_else(|| signal_exit_code(&status)),
        Err(e) => {
            eprintln!("xtask: waiting for the command failed: {e}");
            1
        }
    }
}

/// The code for a child that died by signal, where there is no exit code: the
/// shell's own `128 + signal`, so the log's `# exit:` line and the verify report
/// distinguish a SIGKILL/SIGSEGV from an ordinary exit 1 (audit D6). Without a
/// signal (and off Unix, where this cannot be asked) the fallback stays 1.
#[cfg(unix)]
fn signal_exit_code(status: &ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.signal().map_or(1, |signal| 128 + signal)
}

/// The non-Unix fallback: no portable way to ask how a child died.
#[cfg(not(unix))]
fn signal_exit_code(_status: &ExitStatus) -> i32 {
    1
}

/// Copy the command's output line by line to the log and to `echo`, in the order it arrives. Bytes that are not UTF-8
/// are shown with replacement characters rather than stopping the copy; a last line with no newline is kept.
/// A failure to write the log is reported (the first one, after the pipe is drained
/// so the command is never left blocked on a full one: audit D6); a failure to echo
/// to the terminal is not, as before. Callers fail the run on the error, as the log
/// is the evidence the run exists to produce. A reader error is recorded in the log
/// as `# output read failed:` instead of looking like a clean EOF, so a truncated
/// capture cannot pass for a complete one (audit F10); the child's exit code still
/// decides the run's verdict.
fn copy_lines<R: BufRead, L: Write, E: Write>(
    mut reader: R,
    log: &mut L,
    echo: &mut E,
) -> io::Result<()> {
    let mut buf = Vec::new();
    let mut failure: Option<io::Error> = None;
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Err(error) => {
                if failure.is_none()
                    && let Err(write_error) = writeln!(log, "# output read failed: {error}")
                {
                    failure = Some(write_error);
                }
                break;
            }
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        let line = text.trim_end_matches(['\n', '\r']);
        if failure.is_none()
            && let Err(error) = writeln!(log, "{line}")
        {
            failure = Some(error);
        }
        let _ = writeln!(echo, "{line}");
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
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

/// The operating system's kernel version, for the log header. Linux: the kernel's own file, then `uname -r`; Windows: the
/// version number `ver` prints (`10.0.22631.4460`); anywhere else `uname -r`.
fn kernel_release() -> String {
    let found = if cfg!(windows) {
        capture(Command::new("cmd").args(["/C", "ver"])).and_then(|text| windows_version(&text))
    } else {
        fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| capture(Command::new("uname").arg("-r")))
    };
    found.unwrap_or_else(|| "unknown".to_string())
}

/// The version number in what `ver` prints, `Microsoft Windows [Version 10.0.22631.4460]`. It takes the number inside the
/// brackets rather than the word before it, which a localized Windows translates.
fn windows_version(text: &str) -> Option<String> {
    let inside = text.split('[').nth(1)?.split(']').next()?;
    let start = inside.find(|c: char| c.is_ascii_digit())?;
    let version: String = inside[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    (!version.is_empty()).then_some(version)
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
        && s.bytes().enumerate().all(|(i, b)| {
            if i == 8 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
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
/// A run folder that is still being written. `prune_old_runs` never deletes a folder carrying this
/// marker, so a long `cargo xtask verify` and a concurrent `cargo xtask logged` cannot erase each
/// other's logs (observed 2026-12-03: a parallel logged run deleted the gate's folder mid-XTEST and
/// turned 67 passing window assertions into missing-file failures).
struct ActiveRun {
    marker: PathBuf,
}

impl ActiveRun {
    fn mark(dir: &Path) -> io::Result<Self> {
        // One marker per writer: two runs sharing a folder (a `REGOLITH_RUN` block run by two
        // shells at once) must not overwrite each other's marker, or the first to finish would
        // drop the protection the second still needs.
        let marker = dir.join(format!(".active-{}", std::process::id()));
        fs::write(&marker, std::process::id().to_string())?;
        Ok(Self { marker })
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.marker);
    }
}

/// Whether a run's `.active` marker was left by a process that no longer exists. A marker names the
/// writer's pid; a gate or `logged` run that was SIGKILLed (or whose container died) never reaches
/// `Drop`, so its folder was skipped by every later prune and the run count grew past `KEEP_RUNS`
/// (2026-12-04: four dead markers kept four stale runs alive). A marker we cannot read or parse is
/// treated as live: deleting a folder that is still being written loses a real log.
#[cfg(unix)]
fn stale_active_marker(marker: &Path) -> bool {
    let Ok(text) = fs::read_to_string(marker) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<i32>() else {
        return false;
    };
    !signals::pid_alive(pid)
}

/// Without a portable pid check, keep the old conservative behaviour.
#[cfg(not(unix))]
fn stale_active_marker(_marker: &Path) -> bool {
    false
}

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
    let (verification, development): (Vec<String>, Vec<String>) = runs
        .into_iter()
        .partition(|run| base.join(run).join("verification.md").is_file());
    let excess_development = development.len().saturating_sub(keep);
    let excess_verification = verification.len().saturating_sub(KEEP_VERIFICATION_RUNS);
    let mut doomed: Vec<String> = development[..excess_development]
        .iter()
        .chain(&verification[..excess_verification])
        .cloned()
        .collect();
    doomed.sort();
    let mut deleted = Vec::new();
    for run in doomed {
        let folder = base.join(&run);
        if folder.is_dir() {
            let mut markers = Vec::new();
            if let Ok(entries) = fs::read_dir(&folder) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().starts_with(".active") {
                        markers.push(entry.path());
                    }
                }
            }
            // Any marker naming a live writer (or one that cannot be read) keeps the folder.
            if markers.iter().any(|m| !stale_active_marker(m)) {
                continue;
            }
            // Every writer is gone; the markers are what kept this folder alive.
            for marker in &markers {
                let _ = fs::remove_file(marker);
            }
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

    /// Where scratch folders go: `$REGOLITH_TMP` when set and non-empty (rule 12, as in
    /// `scripts/x11_capture.py`), otherwise the system temp directory.
    fn scratch_root() -> PathBuf {
        match std::env::var_os("REGOLITH_TMP") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => std::env::temp_dir(),
        }
    }

    #[test]
    fn the_workspace_root_is_found_from_a_nested_directory() {
        let xtask_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = xtask_dir
            .join("../..")
            .canonicalize()
            .expect("the repository root exists");
        assert_eq!(find_workspace_root(xtask_dir), Some(root.clone()));
        assert_eq!(find_workspace_root(&xtask_dir.join("src")), Some(root));
    }

    /// F14 (D349): from outside any checkout the root lookup is an error the callers map
    /// to exit 2, not a panic; from inside this crate it finds this repository's root.
    #[test]
    fn repo_root_from_errors_without_a_workspace_above_the_start() {
        // The filesystem root, deterministically: its only ancestor is itself, and
        // no checkout has a workspace manifest there. (A scratch folder was used
        // before, but `$REGOLITH_TMP` can point inside this very repository, which
        // made the "outside" path find the workspace and the test fail.)
        let refused = repo_root_from(Path::new("/"));
        let message = refused.expect_err("no workspace above a scratch folder");
        assert!(
            message.contains("no workspace root found above"),
            "{message}"
        );
        let xtask_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = xtask_dir
            .join("../..")
            .canonicalize()
            .expect("the repository root exists");
        assert_eq!(repo_root_from(xtask_dir), Ok(root));
    }

    #[test]
    fn pruning_keeps_an_active_run_and_deletes_an_idle_one() {
        let base = scratch_root().join(format!(
            "regolith-xtask-prune-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        for name in ["20260101-000001", "20260101-000002", "20260101-000003"] {
            fs::create_dir_all(base.join(name)).unwrap();
            fs::write(base.join(name).join("log"), name).unwrap();
        }
        fs::write(base.join("20260101-000001/.active"), "test").unwrap();
        let deleted = prune_old_runs(&base, 1).unwrap();
        assert!(
            base.join("20260101-000001").is_dir(),
            "a run still being written must survive pruning"
        );
        assert!(
            !base.join("20260101-000002").is_dir(),
            "an idle old run is deleted"
        );
        assert!(
            base.join("20260101-000003").is_dir(),
            "the newest run survives"
        );
        assert_eq!(deleted, vec!["20260101-000002".to_string()]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_verification_run_is_not_pruned_by_later_development_runs() {
        let base = scratch_root().join(format!(
            "regolith-xtask-verify-keep-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let gate = "20260101-000001";
        fs::create_dir_all(base.join(gate)).unwrap();
        fs::write(base.join(gate).join("verification.md"), "# gate").unwrap();
        for n in 2..9 {
            let run = format!("20260101-00000{n}");
            fs::create_dir_all(base.join(&run)).unwrap();
            fs::write(base.join(&run).join("log"), "dev").unwrap();
        }
        prune_old_runs(&base, 5).unwrap();
        assert!(
            base.join(gate).join("verification.md").is_file(),
            "a gate's record survives eight later development runs"
        );
        // More than KEEP_VERIFICATION_RUNS gates: only the newest are kept.
        for n in 10..15 {
            let run = format!("20260102-0000{n}");
            fs::create_dir_all(base.join(&run)).unwrap();
            fs::write(base.join(&run).join("verification.md"), "# gate").unwrap();
        }
        prune_old_runs(&base, 5).unwrap();
        let gates = fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("verification.md").is_file())
            .count();
        assert_eq!(
            gates, KEEP_VERIFICATION_RUNS,
            "verification folders are capped, oldest first"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_dead_run_marker_does_not_protect_a_folder_forever() {
        let base = scratch_root().join(format!(
            "regolith-xtask-dead-marker-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        for name in ["20260101-000001", "20260101-000002", "20260101-000003"] {
            fs::create_dir_all(base.join(name)).unwrap();
            fs::write(base.join(name).join("log"), name).unwrap();
        }
        // A killed run leaves its pid behind; that pid is gone now.
        fs::write(base.join("20260101-000001/.active"), i32::MAX.to_string()).unwrap();
        // A live writer (this test process) must still be protected.
        fs::write(
            base.join("20260101-000002/.active"),
            std::process::id().to_string(),
        )
        .unwrap();
        let deleted = prune_old_runs(&base, 1).unwrap();
        assert!(
            !base.join("20260101-000001").is_dir(),
            "a marker naming a dead pid must not keep an old run forever"
        );
        assert!(
            base.join("20260101-000002").is_dir(),
            "a marker naming a live pid still protects its run"
        );
        assert!(base.join("20260101-000003").is_dir());
        assert_eq!(deleted, vec!["20260101-000001".to_string()]);
        let _ = fs::remove_dir_all(&base);
    }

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
        let base = scratch_root().join(format!("xtask-prune-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create the test folder");
        for n in 0..7 {
            let run = format!("20261110-22000{n}");
            let folder = base.join(&run);
            fs::create_dir_all(&folder).expect("create a run folder");
            for command in ["cargo_fmt", "cargo_test"] {
                fs::write(folder.join(format!("{run}_{command}.log")), "output")
                    .expect("write a log");
            }
        }
        fs::write(
            base.join("20260101-000000_old.log"),
            "a loose log from before run folders",
        )
        .expect("write a loose log");
        fs::write(base.join("regolith-2026-11-10_170541.log"), "app log")
            .expect("write an app log");
        fs::create_dir_all(base.join("notes")).expect("create a folder that is not a run");

        let deleted = prune_old_runs(&base, 5).expect("prune");

        assert_eq!(
            deleted,
            ["20260101-000000", "20261110-220000", "20261110-220001"]
        );
        assert!(
            !base.join("20261110-220000").exists(),
            "a deleted run is deleted whole"
        );
        assert!(
            !base.join("20260101-000000_old.log").exists(),
            "a loose log of a deleted run goes too"
        );
        assert!(
            base.join("20261110-220002")
                .join("20261110-220002_cargo_fmt.log")
                .exists()
        );
        assert!(
            base.join("20261110-220006")
                .join("20261110-220006_cargo_test.log")
                .exists()
        );
        assert!(
            base.join("regolith-2026-11-10_170541.log").exists(),
            "the application's logs are not runs"
        );
        assert!(
            base.join("notes").exists(),
            "a folder that is not a run is not touched"
        );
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

    #[test]
    fn lines_go_to_the_log_and_the_echo_with_their_endings_normalised() {
        let (mut log, mut echo) = (Vec::new(), Vec::new());
        copy_lines(&b"one\r\ntwo\nthree"[..], &mut log, &mut echo).expect("both writes work");
        assert_eq!(String::from_utf8(log).expect("utf-8"), "one\ntwo\nthree\n");
        assert_eq!(String::from_utf8(echo).expect("utf-8"), "one\ntwo\nthree\n");
    }

    #[test]
    fn bytes_that_are_not_utf8_do_not_stop_the_copy() {
        let (mut log, mut echo) = (Vec::new(), Vec::new());
        copy_lines(&b"a\xffb\nc\n"[..], &mut log, &mut echo).expect("both writes work");
        assert_eq!(String::from_utf8(log).expect("utf-8"), "a\u{fffd}b\nc\n");
    }

    /// A reader that yields one line and then fails, standing in for a broken pipe (audit F10).
    struct FailingReader {
        served: bool,
    }

    impl io::Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.served {
                return Err(io::Error::other("pipe broke"));
            }
            self.served = true;
            let bytes = b"one\n";
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
    }

    impl BufRead for FailingReader {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.served {
                return Err(io::Error::other("pipe broke"));
            }
            self.served = true;
            Ok(b"one\n")
        }

        fn consume(&mut self, _amt: usize) {}
    }

    #[test]
    fn a_read_failure_is_recorded_in_the_log_instead_of_looking_like_eof() {
        let (mut log, mut echo) = (Vec::new(), Vec::new());
        copy_lines(FailingReader { served: false }, &mut log, &mut echo)
            .expect("the line and the failure note are written");
        let text = String::from_utf8(log).expect("utf-8");
        assert!(text.starts_with("one\n"), "the good line is kept: {text}");
        assert!(
            text.contains("# output read failed: pipe broke"),
            "the truncation is marked, not silent: {text}"
        );
    }

    /// A writer that refuses everything, standing in for a full disk (audit D6).
    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("no room"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_log_write_failure_is_reported_and_the_echo_still_gets_every_line() {
        let mut echo = Vec::new();
        let result = copy_lines(&b"one\ntwo\nthree"[..], &mut FailingWriter, &mut echo);
        assert!(result.is_err(), "the caller must hear that the log failed");
        assert_eq!(
            String::from_utf8(echo).expect("utf-8"),
            "one\ntwo\nthree\n",
            "the pipe is drained to the echo even when the log fails"
        );
    }

    #[test]
    fn an_echo_write_failure_is_not_the_log_s_failure() {
        let mut log = Vec::new();
        copy_lines(&b"one\ntwo\n"[..], &mut log, &mut FailingWriter)
            .expect("only the log matters to the caller");
        assert_eq!(String::from_utf8(log).expect("utf-8"), "one\ntwo\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_child_killed_by_a_signal_reports_128_plus_the_signal() {
        let cmd = vec![
            "sh".to_string(),
            "-c".to_string(),
            "kill -TERM $$".to_string(),
        ];
        let (mut child, _output) = spawn(&cmd).expect("the command starts");
        assert_eq!(
            wait_code(&mut child),
            128 + 15,
            "SIGTERM is reported as itself, not as a plain exit 1"
        );
    }

    /// A command that writes `pairs` lines to stdout, each followed by a line to stderr.
    fn interleaving_command(pairs: usize) -> Vec<String> {
        if cfg!(windows) {
            let steps: Vec<String> = (1..=pairs)
                .flat_map(|i| [format!("echo out{i}"), format!("echo err{i} 1>&2")])
                .collect();
            vec!["cmd".into(), "/C".into(), steps.join("& ")]
        } else {
            let script = format!(
                "i=1; while [ $i -le {pairs} ]; do echo out$i; echo err$i >&2; i=$((i+1)); done"
            );
            vec!["sh".into(), "-c".into(), script]
        }
    }

    /// Run `cmd` through `spawn` and return the lines the log would hold. Fails if the output does not end within ten
    /// seconds, which is what a copy of the write end still open in this process looks like.
    fn logged_lines(cmd: &[String]) -> Vec<String> {
        let (mut child, output) = spawn(cmd).expect("the command starts");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut log = Vec::new();
            copy_lines(BufReader::new(output), &mut log, &mut io::sink()).expect("the log works");
            let _ = sender.send(log);
        });
        let log = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the output ended: this process holds no copy of the write end");
        child.wait().expect("the command ends");
        String::from_utf8_lossy(&log)
            .lines()
            .map(|l| l.trim_end().to_string())
            .collect()
    }

    #[test]
    fn what_a_command_writes_to_stdout_and_to_stderr_is_logged_in_the_order_it_was_written() {
        let expected: Vec<String> = (1..=20)
            .flat_map(|i| [format!("out{i}"), format!("err{i}")])
            .collect();
        // The same command several times: with two pipes and two threads the order differed from run to run.
        for _ in 0..5 {
            assert_eq!(logged_lines(&interleaving_command(20)), expected);
        }
    }

    #[test]
    fn the_windows_version_is_the_number_in_the_brackets_in_any_language() {
        for (text, want) in [
            (
                "\r\nMicrosoft Windows [Version 10.0.22631.4460]\r\n",
                "10.0.22631.4460",
            ),
            (
                "Microsoft Windows [version 10.0.19045.3803]",
                "10.0.19045.3803",
            ),
            ("Microsoft Windows [Versione 11.0.26100.1]", "11.0.26100.1"),
        ] {
            assert_eq!(windows_version(text).as_deref(), Some(want), "{text}");
        }
        assert_eq!(windows_version("no brackets here"), None);
        assert_eq!(windows_version("[no digits]"), None);
    }

    #[test]
    fn this_system_has_a_kernel_release_to_put_in_a_log() {
        assert!(!kernel_release().is_empty());
    }
}
