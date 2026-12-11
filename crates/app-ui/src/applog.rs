//! The application's own log: one file per run, in a `logs` folder, written as things happen.
//!
//! It records what the window cannot show you: every keystroke that reaches the app and the action it
//! resolved to (or that it resolved to none), every click that does something, every open, save and
//! error, and a panic with its place. Typed characters are never recorded, only that one was typed, so
//! the log never holds the text of a note. A line is flushed as it is written, so a crash leaves the log
//! complete up to the last event.
//!
//! Where: the binary chooses (`--log-dir`, then `REGOLITH_LOG_DIR`, then the `Logs` folder in the repository
//! root; see `crates/app/src/main.rs`). Only when none applies, [`default_log_dir`] gives the platform's state
//! folder: `<state>/regolith/logs` on Linux (`$XDG_STATE_HOME` or `~/.local/state`),
//! `%LOCALAPPDATA%\Regolith\logs` on Windows, `~/Library/Application Support/Regolith/logs` on macOS. The
//! newest [`KEEP_RUNS`] files are kept.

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

/// One run's log file.
#[derive(Debug)]
pub struct AppLog {
    path: PathBuf,
    file: Mutex<File>,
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

/// Delete the oldest `regolith-*.log` files in `dir` until at most `keep` remain.
fn prune(dir: &Path, keep: usize) -> io::Result<()> {
    let mut logs: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("regolith-") && n.ends_with(".log"))
        })
        .collect();
    logs.sort();
    while logs.len() > keep {
        let oldest = logs.remove(0);
        let _ = fs::remove_file(oldest);
    }
    Ok(())
}

impl AppLog {
    /// Start this run's log in `dir` (created if missing), after trimming old runs. The file is named
    /// `regolith-YYYY-MM-DD_HHMMSS.log`, with `-2`, `-3`... if two runs start in the same second.
    pub fn open(dir: &Path) -> io::Result<AppLog> {
        fs::create_dir_all(dir)?;
        prune(dir, KEEP_RUNS.saturating_sub(1))?;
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
                        file: Mutex::new(file),
                    };
                    log.event(
                        "start",
                        &format!(
                            "regolith {} pid {} args {:?}",
                            env!("CARGO_PKG_VERSION"),
                            std::process::id(),
                            std::env::args().skip(1).collect::<Vec<_>>()
                        ),
                    );
                    return Ok(log);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last_error = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::other("no free log file name")))
    }

    /// Where this run's log is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one line: the time, a short kind and the detail. A newline in the detail is written as
    /// `\n` so a line is always one event. Never fails the caller; a write error goes to stderr.
    pub fn event(&self, kind: &str, detail: &str) {
        let line = event_line(kind, detail);
        match self.file.lock() {
            Ok(mut file) => {
                if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush()) {
                    eprintln!("regolith: could not write the log: {e}");
                }
            }
            Err(_) => eprintln!("regolith: the log is locked by a failed writer"),
        }
    }

    /// Append one line without ever blocking (the panic hook's path, audit D7):
    /// returns `false` and skips the line when another writer holds the lock, so a
    /// panic inside the writer that holds it cannot deadlock on itself before the
    /// previous hook reports the crash. A poisoned lock is reported like `event`.
    fn try_event(&self, kind: &str, detail: &str) -> bool {
        match self.file.try_lock() {
            Ok(mut file) => {
                let line = event_line(kind, detail);
                if let Err(e) = file.write_all(line.as_bytes()).and_then(|()| file.flush()) {
                    eprintln!("regolith: could not write the log: {e}");
                }
                true
            }
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Poisoned(_)) => {
                eprintln!("regolith: the log is locked by a failed writer");
                false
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

/// Make a panic land in the log (with its place) before the process reports it.
/// The log write never blocks (audit D7): a panic in the thread holding the log
/// lock would deadlock on `event`'s blocking lock and the previous hook — the
/// actual crash report — would never run, so the PANIC line is skipped instead.
pub fn install_panic_hook(log: Arc<AppLog>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log.try_event("PANIC", &info.to_string());
        previous(info);
    }));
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
    fn the_panic_path_skips_the_line_instead_of_blocking_on_the_log_lock() {
        let dir = TempDir::new("applog-panic-lock").expect("temp dir");
        let log = AppLog::open(dir.path()).expect("opens");
        // Hold the lock as a writer mid-write would: the panic path must skip
        // its line at once, never block on the same non-reentrant Mutex (D7).
        let guard = log.file.lock().expect("the writer's lock");
        assert!(
            !log.try_event("PANIC", "held"),
            "a contended lock skips the line"
        );
        drop(guard);
        assert!(log.try_event("PANIC", "free"), "a free lock takes the line");
        let text = fs::read_to_string(log.path()).expect("readable");
        assert!(text.contains("free") && !text.contains("held"), "{text}");
    }
}
