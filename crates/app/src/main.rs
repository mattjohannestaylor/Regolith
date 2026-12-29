//! `regolith-markdown-app`: Binary.
//!
//! Requirements: all. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! `regolith [FOLDER|FILE] [--dark] [--new-window] [--log-dir DIR]` opens that vault (a file opens the vault
//! that holds it, with the file active), otherwise the last vault, otherwise the vault picker (D250). The
//! current folder is never opened unless it is named, for example as `.`.
//! Every run writes its own log file (keys, actions, clicks, opens, saves, errors). A debug build logs to
//! the `Logs` folder in the repository root (see `repo_logs`); a release build logs to `<Data>/Logs`, which is
//! `Data/Logs` beside its executable or under `REGOLITH_DATA_DIR` when that override is set (owner, 2026-12-24;
//! AppImage, 2026-12-28).
//! Nothing is written outside that folder: when `Data/Logs` cannot be opened the log becomes a stderr sink
//! rather than falling back to a system folder. A shipped binary's log home never depends on the builder's
//! tree (audit F4, D356). The
//! launch order is deliberate (D356, adversarial review): the vault root is validated first (REQ-OFF-1,
//! before IPC or logging I/O), then the single-instance handoff decides — a forwarded launch creates no
//! log file and prunes nothing — and only a primary opens its log, before the window, so every refusal
//! from there on is recorded in it; startup failures exit non-zero. Its path is printed at start-up. The
//! window is the default build (D183): `cargo run -p regolith-markdown-app`. An explicitly headless
//! binary remains available with `--no-default-features` for library/test builds (INV-ARCH-1).

// The release window build on Windows is a GUI program: it must not open a console window when
// launched from Explorer. Debug builds and the headless binary keep the console for stderr.
#![cfg_attr(
    all(windows, feature = "window", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(all(feature = "window", debug_assertions))]
use std::path::Path;
#[cfg(feature = "window")]
use std::sync::Arc;

#[cfg(feature = "window")]
use regolith_markdown_app_ui::AppLog;

/// The `Logs` folder at the root of the source tree this binary was built from, if that tree is still
/// there — debug builds only (audit F4, D356). Gating on `debug_assertions` means a release binary made
/// on a machine whose builder tree still exists (the owner's own tarball testing) never logs to the
/// builder's `Logs/`.
#[cfg(all(feature = "window", debug_assertions))]
fn repo_logs() -> Option<PathBuf> {
    regolith_markdown_app::repo_logs_at(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// Where this run's log goes when neither `--log-dir` nor `REGOLITH_LOG_DIR` names a folder.
#[cfg(all(feature = "window", debug_assertions))]
fn launch_logs() -> Option<PathBuf> {
    repo_logs()
}

/// Where this run's log goes when neither `--log-dir` nor `REGOLITH_LOG_DIR` names a folder.
/// The release log lives in `<Data>/Logs`: `Data/Logs` beside the executable for a portable install,
/// or `$REGOLITH_DATA_DIR/Logs` when the AppImage or an override moves the data root beside the archive.
#[cfg(all(feature = "window", not(debug_assertions)))]
fn launch_logs() -> Option<PathBuf> {
    regolith_markdown_app_ui::logs_dir()
}

/// Open this primary run's log after the vault validation and single-instance handoff have decided
/// (audit F1 as corrected by the D356 adversarial review), install the panic hook on it, and route the
/// library crates' durability warnings into it (audit F2). Opening only here means a forwarded launch
/// creates no log file and prunes nothing (repeated double-clicks cannot evict the primary's still-open
/// log), and vault validation stays ahead of all logging I/O (REQ-OFF-1). From this call on, a refusal
/// is written to the log and exits non-zero instead of leaving a desktop user with a stderr line nobody
/// sees and exit 0. `explicit` is the resolved `--log-dir` chain.
#[cfg(feature = "window")]
fn early_log(explicit: Option<PathBuf>) -> Arc<AppLog> {
    let dir = explicit
        .or_else(|| {
            std::env::var_os("REGOLITH_LOG_DIR")
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
        })
        .or_else(launch_logs)
        .unwrap_or_else(regolith_markdown_app_ui::default_log_dir);
    let log = Arc::new(AppLog::open_degraded(&dir));
    regolith_markdown_app_ui::install_panic_hook(Arc::clone(&log));
    let sink_log = Arc::clone(&log);
    regolith_markdown_vault_core::warn::install(move |message| {
        sink_log.event("error", message);
    });
    eprintln!("regolith: log {}", log.path().display());
    log
}

/// Record a launch refusal in the log (with the run's exit line) and fail. The caller keeps its
/// stderr line, so terminal and captured launches read exactly as before (audit F1, D356).
#[cfg(feature = "window")]
fn refuse(log: &Arc<AppLog>, detail: &str) -> ExitCode {
    log.event("error", detail);
    log.event("exit", "code 1");
    ExitCode::FAILURE
}

/// Point the XDG cache root and the temporary folder at `<Data>/Cache` before any library starts a
/// thread (owner, 2026-12-24: nothing is written outside the portable install directory). Mesa,
/// NVIDIA's GLCache, fontconfig and standard temporary files otherwise write to `$HOME/.cache` or
/// `/tmp`; on Windows the CRT and standard library use `TMP`/`TEMP`, so both are pointed at the
/// same folder there. Inside the app they stay in the one data folder. Also rebuilds the fresh
/// `Data/` skeleton when the folder was deleted (owner, 2026-12-28). `REGOLITH_DATA_DIR` overrides
/// the root just as it does for the app's own state.
fn localise_libraries() {
    let Some(data) = regolith_markdown_app_ui::ensure_data_layout() else {
        return;
    };
    let cache = data.join("Cache");
    // SAFETY: called first in `main`, before any thread or library starts, so no other thread can
    // read or write the environment concurrently.
    unsafe {
        std::env::set_var("XDG_CACHE_HOME", &cache);
        std::env::set_var("TMPDIR", &cache);
        std::env::set_var("TMP", &cache);
        std::env::set_var("TEMP", &cache);
    }
}

/// The user's home folder: `HOME` on Unix, and on Windows `HOME` when a launcher or Git Bash set
/// it, else `USERPROFILE` (or `HOMEDRIVE` + `HOMEPATH`). `None` when no home is set.
fn home_dir() -> Option<PathBuf> {
    let from_env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let raw = from_env("HOME").or_else(|| {
        if cfg!(windows) {
            from_env("USERPROFILE").or_else(|| {
                let drive = from_env("HOMEDRIVE")?;
                let path = from_env("HOMEPATH")?;
                let mut joined = std::ffi::OsString::from(drive);
                joined.push(path);
                Some(joined)
            })
        } else {
            None
        }
    })?;
    regolith_markdown_vault_core::canonical_path(&PathBuf::from(raw)).ok()
}

// Without the window the flags are parsed and then ignored (the headless binary only prints a message), so
// `dark` and `log_dir` are assigned and never read there.
#[cfg_attr(
    not(feature = "window"),
    allow(unused_variables, unused_imports, unused_assignments)
)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("Regolith {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    localise_libraries();
    // `regolith [FOLDER|FILE...] [--dark] [--new-window] [--log-dir DIR]`. `%F` in the desktop entry
    // passes every selected file, so positionals are collected rather than only the first (D279).
    // An unknown `--` flag or a `--log-dir` with no path is a usage error, not a silent launch
    // that differs from what was asked for (audit D4).
    let parsed = match regolith_markdown_app::parse_launch_args(&args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("regolith: {error}");
            eprintln!("usage: regolith [FOLDER|FILE...] [--dark] [--new-window] [--log-dir DIR]");
            // Audit F1, narrowed by review: a usage error is recorded only when the user named a
            // log folder explicitly (the parser keeps the last `--log-dir`, so the scan does too);
            // a bare typo or `--help` creates and prunes nothing — stderr plus exit 2 already
            // tells that story to whoever can see stderr.
            #[cfg(feature = "window")]
            if let Some(at) = args.iter().rposition(|a| a == "--log-dir")
                && let Some(dir) = args.get(at + 1)
            {
                let log = early_log(Some(PathBuf::from(dir)));
                log.event("error", &error);
                log.event("exit", "code 2");
            }
            return ExitCode::from(2);
        }
    };
    let regolith_markdown_app::LaunchArgs {
        positionals,
        dark,
        new_window,
        log_dir,
        test_vault,
    } = parsed;
    // D357: `--test-vault` is the hidden developer option for the built-in fixture vault. It is
    // absent from the usage line above on purpose; the fixture is embedded in the binary
    // (crates/app-ui/build.rs) and the window opens a temporary copy under
    // `<Data>/Cache/test-vaults` anywhere, with no fixture folder beside the launch folder
    // (owner bug fix, 2026-12-24). A bare launch still never defaults to the fixture vault.
    // Where this run's log goes: --log-dir, then REGOLITH_LOG_DIR, then `Logs` (the source tree's for a
    // debug build, `Data/Logs` beside the executable for a release build; owner, 2026-12-24), then
    // `<Data>/Logs`. Resolving it is pure path computation; the log itself opens only after validation
    // and the handoff below (D356 review).
    #[cfg(feature = "window")]
    let log_dir = log_dir
        .or_else(|| {
            std::env::var_os("REGOLITH_LOG_DIR")
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
        })
        .or_else(launch_logs);
    // D250: no argument means no root here; the window reopens the newest recent vault or shows the
    // picker. A file argument names its vault and the note to focus. A file with no vault marker is a
    // loose file (D279, REQ-WIN-12): open in the running window, not as a new vault.
    let home = home_dir();
    let mut note: Option<PathBuf> = None;
    let mut loose = false;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut root: Option<PathBuf> = match positionals.split_first() {
        None => None,
        Some((arg, rest)) => match regolith_markdown_app::launch_target(arg, home.as_deref()) {
            Ok(regolith_markdown_app::LaunchTarget::Vault { root, note: file }) => {
                note = file;
                files = rest.to_vec();
                match regolith_markdown_app::local_vault_root(&root) {
                    Ok(root) => Some(root),
                    Err(error) => {
                        // Pre-log by design (REQ-OFF-1: validation before logging I/O); the
                        // non-zero exit is the F1 fix for this refusal (D356 review).
                        eprintln!("regolith: refusing a non-local vault root ({error:?})");
                        return ExitCode::FAILURE;
                    }
                }
            }
            Ok(regolith_markdown_app::LaunchTarget::LooseFile(file)) => {
                loose = true;
                files.push(file);
                files.extend(rest.iter().cloned());
                None
            }
            Err(error) => {
                // Pre-log by design (REQ-OFF-1: validation before logging I/O); the
                // non-zero exit is the F1 fix for this refusal (D356 review).
                eprintln!("regolith: refusing a non-local vault root ({error:?})");
                return ExitCode::FAILURE;
            }
        },
    };

    // One instance per user (REQ-WIN-4): a second launch hands its request to the running one and ends here. The
    // endpoint is an OS local socket, so nothing is written into the vault. IPC errors fail closed (D186).
    #[cfg(feature = "window")]
    let mut instance = None;
    #[cfg(feature = "window")]
    let handoff = {
        use regolith_markdown_app::start_instance;
        use regolith_markdown_workspace::{InstanceOptions, LaunchRequest};
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "user".to_string());
        // The single-instance socket and secret live in `Data/State/run` inside the application's one
        // data folder (owner, 2026-12-24: nothing outside it). The directory is private to this user;
        // without a data folder the launch refuses rather than falling back to a system temp folder.
        let Some(data_dir) = regolith_markdown_app_ui::data_dir() else {
            eprintln!("regolith: no application data folder; refusing to start");
            return ExitCode::FAILURE;
        };
        let options = InstanceOptions {
            runtime_dir: data_dir.join("State").join("run"),
            user,
        };
        let mut vault: Option<PathBuf> = None;
        if let Some(root) = root.clone() {
            vault = Some(
                regolith_markdown_vault_core::canonical_path(&root)
                    .unwrap_or_else(|_| root.clone()),
            );
        }
        let request = LaunchRequest {
            vault,
            new_window,
            note: note.clone(),
            loose,
            files: files.clone(),
            test_vault,
        };
        start_instance(&options, &request, |primary| instance = primary)
    };
    #[cfg(feature = "window")]
    let log = match handoff {
        // A forwarded launch creates no log file and prunes nothing: repeated double-clicks
        // against the running instance must not evict the primary's still-open log (D356
        // review finding 1). The primary logs the handled request itself.
        Ok(false) => return ExitCode::SUCCESS,
        Ok(true) => {
            // Primary from here on: open the log before any further refusal can happen.
            let log = early_log(log_dir.clone());
            // D279: with no instance running, a loose file keeps today's behaviour — its parent
            // folder becomes the vault and the note opens there. A loose tab needs a running window;
            // making the picker non-exclusive is a follow-up.
            if loose && !files.is_empty() {
                let first = files.remove(0);
                note = Some(first.clone());
                let parent = first
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_else(|| first.clone());
                root = match regolith_markdown_app::local_vault_root(&parent) {
                    Ok(root) => Some(root),
                    Err(error) => {
                        eprintln!("regolith: refusing a non-local vault root ({error:?})");
                        return refuse(
                            &log,
                            &format!("refusing a non-local vault root ({error:?})"),
                        );
                    }
                };
            }
            log
        }
        Err(error) => {
            // Pre-log (no primary was acquired, so no log may be opened); stderr plus the
            // non-zero exit carries it (D356 review).
            eprintln!(
                "regolith: single-instance handoff unavailable ({error:?}); refusing to start a second instance"
            );
            return ExitCode::FAILURE;
        }
    };

    // D213: the app is dark only, so the saved mode and the system appearance no longer choose the
    // theme. `--dark` is still accepted so old launch commands do not break.
    #[cfg(feature = "window")]
    {
        let code = regolith_markdown_app_ui::run_window(
            regolith_markdown_app_ui::LaunchOptions {
                vault_root: root,
                open_note: note,
                open_notes: files,
                dark,
                force_dark: dark,
                theme_override: None,
                ui_scale: None,
                test_vault,
            },
            instance,
            Arc::clone(&log),
        );
        // Audit F7: an exit line, so a clean quit, a kill and a crash no longer share a tail.
        let number = if code == ExitCode::SUCCESS { 0 } else { 1 };
        log.event("exit", &format!("code {number}"));
        code
    }

    #[cfg(not(feature = "window"))]
    {
        println!(
            "Regolith {} was built without the window. Run `cargo run -p regolith-markdown-app` to open {}.",
            env!("CARGO_PKG_VERSION"),
            root.as_deref()
                .map_or_else(|| "a vault".to_string(), |r| r.display().to_string())
        );
        ExitCode::SUCCESS
    }
}
