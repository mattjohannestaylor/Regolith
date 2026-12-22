//! The application's own log: one file per run, in a `logs` folder, written as things happen.
//!
//! It records what the window cannot show you: every keystroke that reaches the app and the action it
//! resolved to (or that it resolved to none), every click that does something, every open, save and
//! error, and a panic with its place. Typed characters are never recorded, only that one was typed, so
//! the log never holds the text of a note. A line is flushed as it is written, so a crash leaves the log
//! complete up to the last event.
//!
//! Where: the binary chooses (`--log-dir`, then `REGOLITH_LOG_DIR`, then — in debug builds only — the `Logs`
//! folder in the repository root; see `crates/app/src/main.rs`). Only when none applies, [`default_log_dir`]
//! gives the platform's state folder: `<state>/regolith/logs` on Linux (`$XDG_STATE_HOME` or
//! `~/.local/state`), `%LOCALAPPDATA%\Regolith\logs` on Windows, `~/Library/Application Support/Regolith/logs`
//! on macOS. The newest [`KEEP_RUNS`] files are kept. [`AppLog::open_degraded`] never refuses to run: when the
//! chosen folder cannot be opened it falls back to the temp folder, and then to a stderr sink, recording what
//! happened either way (audit F8).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, TryLockError};

use jiff::Zoned;

/// How many run logs are kept; older ones are deleted when a new run starts.
pub const KEEP_RUNS: usize = 20;

/// The name of this computer, as the user knows it: what a conflict copy says it came from.
///
/// - Linux: the kernel's host name (`/proc/sys/kernel/hostname`), else `/etc/hostname`, else `$HOSTNAME` or `$HOST`.
///   `$HOSTNAME` alone is not enough: bash sets it without exporting it, so a program started from a menu, a launcher or
///   a service never sees it, and every conflict copy said "this device".
/// - Windows: `%COMPUTERNAME%`.
///
/// Anything else that is not set gives "this device".
pub fn device_name() -> String {
    device_name_from(
        cfg!(windows),
        &|path| std::fs::read_to_string(path).ok(),
        &|name| std::env::var(name).ok(),
    )
}

/// [`device_name`] with the file reads and the environment passed in, so that both systems are tested on any system.
pub(crate) fn device_name_from(
    windows: bool,
    read: &dyn Fn(&str) -> Option<String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> String {
    let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let found = if windows {
        clean(env("COMPUTERNAME"))
    } else {
        clean(read("/proc/sys/kernel/hostname"))
            .or_else(|| clean(read("/etc/hostname")))
            .or_else(|| clean(env("HOSTNAME")))
            .or_else(|| clean(env("HOST")))
    };
    found.unwrap_or_else(|| "this device".to_string())
}

/// One run's log file. `file` is `None` only for the degraded stderr sink
/// ([`AppLog::open_degraded`]'s last resort): events then go to stderr, so the run
/// still leaves a record wherever stderr is captured, but no file exists.
#[derive(Debug)]
pub struct AppLog {
    path: PathBuf,
    file: Mutex<Option<File>>,
    /// True only for the stderr sink: `path` then names a file that does not exist, so the
    /// panic fallback must deliver to stderr instead of appending to it (D356 review).
    sink: bool,
}

#[cfg(target_os = "windows")]
pub(crate) fn state_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Regolith"))
}

#[cfg(target_os = "macos")]
pub(crate) fn state_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library")
            .join("Application Support")
            .join("Regolith")
    })
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(crate) fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d).join("regolith"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h)
                    .join(".local")
                    .join("state")
                    .join("regolith")
            })
        })
}

/// The folder for previews and texts made from the files of the vault at `root` (owner, 2026-12-22, D360). It is in the
/// state folder and not in the vault, so a vault from somebody else cannot bring its own. Without a state folder it
/// is the vault, as before.
pub(crate) fn vault_cache_dir(root: &Path) -> PathBuf {
    let Some(state) = user_settings_path().and_then(|p| p.parent().map(Path::to_path_buf)) else {
        return root.to_path_buf();
    };
    let dir = regolith_markdown_workspace::vault_cache_dir(&state, root);
    // The caches below check each folder they make; the first one has to be there.
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The user's settings file (REQ-SET-1): `settings.toml` in the state folder. `None` when there is no state folder.
pub fn user_settings_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("settings.toml"))
}

/// The folder for optional data files the app looks for by itself, currently the OCR models. It is separate
/// from the settings file so that `scripts/fetch_ocr_models.py` can fill it without editing settings.
pub fn models_dir() -> Option<PathBuf> {
    state_dir().map(|d| d.join("models"))
}

/// The folder the logs go to when nothing else is said.
pub fn default_log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("REGOLITH_LOG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    state_dir()
        .unwrap_or_else(|| std::env::temp_dir().join("regolith"))
        .join("logs")
}

fn civil_now() -> (String, String) {
    let z = Zoned::now();
    let dt = z.datetime();
    let day = format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day());
    let time = format!(
        "{:02}:{:02}:{:02}.{:03}",
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.subsec_nanosecond() / 1_000_000
    );
    (day, time)
}

/// The chronological key for a log filename (D358): the timestamp stem and the numeric same-second
/// suffix (0 for the unsuffixed file).
fn log_sort_key(path: &Path) -> (String, u64) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let stem = name
        .strip_prefix("regolith-")
        .and_then(|s| s.strip_suffix(".log"))
        .unwrap_or(name);
    if let Some((base, suffix)) = stem.rsplit_once('-')
        && let Ok(n) = suffix.parse::<u64>()
    {
        return (base.to_string(), n);
    }
    (stem.to_string(), 0)
}

/// Delete the oldest `regolith-*.log` files in `dir` until at most `keep` remain; returns how many were
/// deleted, so the new run's log can say that older evidence was pruned instead of it vanishing quietly (F9).
fn prune(dir: &Path, keep: usize) -> io::Result<usize> {
    let mut logs: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("regolith-") && n.ends_with(".log"))
        })
        .collect();
    // D358: order by timestamp and then numeric suffix, not raw filename: '-' sorts before '.',
    // so a lexicographic sort would treat `...-2.log` as older than `....log` and `-10` before `-2`.
    logs.sort_by_key(|p| log_sort_key(p));
    let mut deleted = 0;
    while logs.len() > keep {
        let oldest = logs.remove(0);
        if fs::remove_file(&oldest).is_ok() {
            deleted += 1;
        }
    }
    Ok(deleted)
}

impl AppLog {
    /// Start this run's log in `dir` (created if missing), after trimming old runs. The file is named
    /// `regolith-YYYY-MM-DD_HHMMSS.log`, with `-2`, `-3`... if two runs start in the same second.
    pub fn open(dir: &Path) -> io::Result<AppLog> {
        fs::create_dir_all(dir)?;
        let pruned = prune(dir, KEEP_RUNS.saturating_sub(1))?;
        let (day, time) = civil_now();
        let stem = format!("regolith-{day}_{}", time[..8].replace(':', ""));
        let mut last_error = None;
        for n in 0..100 {
            let name = if n == 0 {
                format!("{stem}.log")
            } else {
                format!("{stem}-{}.log", n + 1)
            };
            let path = dir.join(name);
            match OpenOptions::new().create_new(true).append(true).open(&path) {
                Ok(file) => {
                    let log = AppLog {
                        path,
                        file: Mutex::new(Some(file)),
                        sink: false,
                    };
                    log.event("start", &start_detail());
                    if pruned > 0 {
                        log.event(
                            "log",
                            &format!(
                                "pruned {pruned} old run log(s), keeping the newest {KEEP_RUNS}"
                            ),
                        );
                    }
                    return Ok(log);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last_error = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::other("no free log file name")))
    }

    /// [`AppLog::open`] that never refuses to run (audit F8): when `dir` cannot be opened, the log falls
    /// back to the temp folder's `regolith/logs`, and when that fails too it becomes a stderr sink whose
    /// `path()` still names the intended file (so Settings shows the folder the user meant). Each fallback
    /// is recorded in the log that survives, and the stderr sink announces itself on stderr.
    pub fn open_degraded(dir: &Path) -> AppLog {
        match AppLog::open(dir) {
            Ok(log) => log,
            Err(first) => {
                let fallback = std::env::temp_dir().join("regolith").join("logs");
                // When the chosen folder already IS the temp fallback (no state dir exists, or
                // the user passed that very path), retrying it would just prune a second time
                // and name the same path twice (D356 review): go straight to the sink.
                let second = if fallback == dir {
                    Err(first.to_string())
                } else {
                    AppLog::open(&fallback).map_err(|e| e.to_string())
                };
                match second {
                    Ok(log) => {
                        log.event(
                            "error",
                            &format!(
                                "could not open the log in {} ({first}); logging to {} instead",
                                dir.display(),
                                fallback.display()
                            ),
                        );
                        log
                    }
                    Err(second) => {
                        if fallback == dir {
                            eprintln!(
                                "regolith: could not open the log in {} ({first}); logging to stderr",
                                dir.display()
                            );
                        } else {
                            eprintln!(
                                "regolith: could not open the log in {} ({first}) or in {} ({second}); logging to stderr",
                                dir.display(),
                                fallback.display()
                            );
                        }
                        AppLog {
                            path: dir.join("regolith-unavailable.log"),
                            file: Mutex::new(None),
                            sink: true,
                        }
                    }
                }
            }
        }
    }

    /// Where this run's log is (for the stderr sink, where the log was meant to be).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one line: the time, a short kind and the detail. A newline in the detail is written as
    /// `\n` so a line is always one event. Never fails the caller; a write error goes to stderr.
    pub fn event(&self, kind: &str, detail: &str) {
        let line = event_line(kind, detail);
        match self.file.lock() {
            Ok(mut file) => match file.as_mut() {
                Some(file) => {
                    if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush()) {
                        eprintln!("regolith: could not write the log: {e}");
                    }
                }
                // The degraded stderr sink: the line goes where a captured stderr can still keep it.
                None => eprint!("{line}"),
            },
            Err(_) => eprintln!("regolith: the log is locked by a failed writer"),
        }
    }

    /// Append one line without ever blocking (the panic hook's path, audit D7):
    /// when another writer holds the lock, the line goes through a freshly opened
    /// append handle instead of blocking — a panic inside the writer that holds the
    /// lock cannot deadlock on itself before the previous hook reports the crash,
    /// and the line is no longer dropped (audit F6). Returns `false` only when the
    /// fallback append also fails; the stderr sink always "delivers" to stderr.
    fn try_event(&self, kind: &str, detail: &str) -> bool {
        let line = event_line(kind, detail);
        match self.file.try_lock() {
            Ok(mut file) => match file.as_mut() {
                Some(file) => {
                    if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush()) {
                        eprintln!("regolith: could not write the log: {e}");
                    }
                    true
                }
                None => {
                    eprint!("{line}");
                    true
                }
            },
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) if self.sink => {
                // The sink's path names a file that does not exist; appending must never
                // create it (or land panic lines in an unrelated file). Stderr is the sink.
                eprint!("{line}");
                true
            }
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) => {
                match OpenOptions::new().append(true).open(&self.path) {
                    Ok(mut file) => {
                        if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush())
                        {
                            eprintln!("regolith: could not write the log: {e}");
                            false
                        } else {
                            true
                        }
                    }
                    Err(e) => {
                        eprintln!("regolith: could not write the log: {e}");
                        false
                    }
                }
            }
        }
    }
}

/// One log line: the time, a short kind and the detail, with newlines in the detail
/// written as `\n` so a line is always one event.
fn event_line(kind: &str, detail: &str) -> String {
    let (day, time) = civil_now();
    let detail = detail.replace('\r', "\\r").replace('\n', "\\n");
    format!("{day} {time} {kind:<8} {detail}\n")
}

/// The lines a panic writes: the report first, then one `bt` line per backtrace
/// frame line (audit F6). The backtrace is force-captured, so a shipped binary
/// records one in the log even when nobody set `RUST_BACKTRACE` (setting it from
/// `main` would need `unsafe` env mutation on edition 2024; capturing here is the
/// same guarantee without it).
fn panic_lines(info: &str, backtrace: &str) -> Vec<String> {
    let mut lines = vec![info.to_string()];
    lines.extend(
        backtrace
            .lines()
            .map(|line| format!("bt {line}"))
            .collect::<Vec<_>>(),
    );
    lines
}

/// Make a panic land in the log (with its place and a backtrace) before the process reports it.
/// The log write never blocks (audit D7): a panic in the thread holding the log
/// lock would deadlock on `event`'s blocking lock and the previous hook — the
/// actual crash report — would never run. Under contention the line goes through
/// a fresh append handle instead (audit F6, see `try_event`).
pub fn install_panic_hook(log: Arc<AppLog>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        for line in panic_lines(&info.to_string(), &backtrace.to_string()) {
            log.try_event("PANIC", &line);
        }
        previous(info);
    }));
}

/// The `start` line's detail (audit F7): enough to identify the exact build a log
/// came from — version, pid, OS/arch, the executable and the working directory it
/// was launched from, and (on Linux) the kernel release. No git commit is embedded
/// in the binary (there is no build script), so exe + cwd + version is the
/// fingerprint a shipped bug report can offer.
fn start_detail() -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let kernel = kernel_release();
    format!(
        "regolith {} pid {} os {} arch {}{} exe {exe} cwd {cwd} args {:?}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        if kernel.is_empty() {
            String::new()
        } else {
            format!(" kernel {kernel}")
        },
        std::env::args().skip(1).collect::<Vec<_>>()
    )
}

#[cfg(target_os = "linux")]
fn kernel_release() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
fn kernel_release() -> String {
    String::new()
}

/// A keystroke as the log writes it. A plain typed character is not written, only that one was typed;
/// anything with a modifier, and every named key (enter, backspace, arrows...), is.
pub fn describe_key(
    key: &str,
    control: bool,
    alt: bool,
    platform: bool,
    function: bool,
    unparsed: &str,
) -> String {
    if !(control || alt || platform || function) && key.chars().count() == 1 {
        "(a character)".to_string()
    } else {
        unparsed.to_string()
    }
}

#[cfg(test)]
mod device_name_tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn linux_asks_the_kernel_first_and_trims_the_newline() {
        let read =
            |path: &str| (path == "/proc/sys/kernel/hostname").then(|| "fedora-box\n".to_string());
        assert_eq!(device_name_from(false, &read, &none), "fedora-box");
    }

    #[test]
    fn linux_falls_back_to_etc_hostname_then_the_environment() {
        let etc = |path: &str| (path == "/etc/hostname").then(|| "from-etc\n".to_string());
        assert_eq!(device_name_from(false, &etc, &none), "from-etc");
        let env = |name: &str| (name == "HOSTNAME").then(|| "from-env".to_string());
        assert_eq!(device_name_from(false, &none, &env), "from-env");
        let host = |name: &str| (name == "HOST").then(|| "from-host".to_string());
        assert_eq!(device_name_from(false, &none, &host), "from-host");
    }

    #[test]
    fn an_empty_name_is_no_name() {
        let blank = |_: &str| Some("  \n".to_string());
        assert_eq!(device_name_from(false, &blank, &blank), "this device");
    }

    #[test]
    fn windows_uses_its_computer_name_and_ignores_unix_files() {
        let env = |name: &str| (name == "COMPUTERNAME").then(|| "DESKTOP-7K2".to_string());
        let read = |_: &str| Some("not-used".to_string());
        assert_eq!(device_name_from(true, &read, &env), "DESKTOP-7K2");
        assert_eq!(device_name_from(true, &read, &none), "this device");
    }
}

#[cfg(test)]
mod panic_path_tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    #[test]
    fn the_panic_path_never_blocks_on_the_log_lock_and_no_longer_drops_the_line() {
        let dir = TempDir::new("applog-panic-lock").expect("temp dir");
        let log = AppLog::open(dir.path()).expect("opens");
        // Hold the lock as a writer mid-write would: the panic path must not
        // block on the same non-reentrant Mutex (D7), and since audit F6 it must
        // not drop the line either — it appends through a fresh handle.
        let guard = log.file.lock().expect("the writer's lock");
        assert!(
            log.try_event("PANIC", "held"),
            "a contended lock still takes the line, via the fallback append"
        );
        drop(guard);
        assert!(log.try_event("PANIC", "free"), "a free lock takes the line");
        let text = fs::read_to_string(log.path()).expect("readable");
        assert!(text.contains("held") && text.contains("free"), "{text}");
    }

    #[test]
    fn panic_lines_put_the_report_first_then_one_bt_line_per_frame() {
        let lines = panic_lines("boom at src/x.rs:1", "stack:\n   0: f\n   1: g");
        assert_eq!(lines[0], "boom at src/x.rs:1");
        assert_eq!(lines[1], "bt stack:");
        assert_eq!(lines[2], "bt    0: f");
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn the_stderr_sink_delivers_without_a_file_and_names_the_intended_folder() {
        // The degraded sink `open_degraded` builds when neither the chosen folder
        // nor the temp fallback can be opened (audit F8): events go to stderr,
        // `try_event` still reports delivery, and no file appears.
        let dir = TempDir::new("applog-degraded").expect("temp dir");
        let path = dir.path().join("logs").join("regolith-unavailable.log");
        let sink = AppLog {
            path: path.clone(),
            file: Mutex::new(None),
            sink: true,
        };
        sink.event("error", "the app runs without a log file");
        assert!(sink.try_event("PANIC", "to stderr"), "the sink delivers");
        // Contended too (D356 review): the fallback must stay on stderr and must not
        // create the nonexistent file its path names.
        let guard = sink.file.lock().expect("the writer's lock");
        assert!(
            sink.try_event("PANIC", "contended"),
            "the sink still delivers"
        );
        drop(guard);
        assert!(!path.exists(), "the sink creates no file");
        assert_eq!(sink.path().parent(), path.parent());
    }

    #[test]
    fn the_start_line_carries_the_build_fingerprint() {
        let dir = TempDir::new("applog-start").expect("temp dir");
        let log = AppLog::open(dir.path()).expect("opens");
        let text = fs::read_to_string(log.path()).expect("readable");
        for needle in ["start", "pid", "os ", "arch ", "exe ", "cwd ", "args"] {
            assert!(text.contains(needle), "start line lacks {needle:?}: {text}");
        }
    }
}
