//! `regolith-markdown-app`: Binary.
//!
//! Requirements: all. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! `regolith [FOLDER] [--dark] [--new-window] [--log-dir DIR]` opens the window on a folder (the current folder by default).
//! Every run writes its own log file (keys, actions, clicks, opens, saves, errors) to the `Logs` folder in
//! the repository root (see `repo_logs`); the path is printed when the window opens. The
//! window is the default build (D183): `cargo run -p regolith-markdown-app`. An explicitly headless
//! binary remains available with `--no-default-features` for library/test builds (INV-ARCH-1).

use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(feature = "window")]
use std::path::Path;

/// The `Logs` folder at the root of the source tree this binary was built from, if that tree is still
/// there. A binary that has left its source tree (an installed one) gets `None` and logs to the
/// platform's state folder instead.
#[cfg(feature = "window")]
fn repo_logs() -> Option<PathBuf> {
    let repo = regolith_markdown_vault_core::canonical_path(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."),
    )
    .ok()?;
    (repo.join("Cargo.toml").is_file() && repo.join("crates").is_dir()).then(|| repo.join("Logs"))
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
    // `regolith [FOLDER] [--dark] [--log-dir DIR]`
    let mut root: Option<PathBuf> = None;
    let mut dark = false;
    let mut log_dir: Option<PathBuf> = None;
    let mut new_window = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--dark" => dark = true,
            "--new-window" => new_window = true,
            "--log-dir" => log_dir = rest.next().map(PathBuf::from),
            other if !other.starts_with("--") && root.is_none() => {
                root = Some(PathBuf::from(other))
            }
            _ => {}
        }
    }
    let root: PathBuf =
        root.unwrap_or_else(|| std::env::current_dir().expect("the current folder is readable"));
    let root = match regolith_markdown_app::local_vault_root(&root) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("regolith: refusing a non-local vault root ({error:?})");
            return ExitCode::FAILURE;
        }
    };
    // Where this run's log goes: --log-dir, then REGOLITH_LOG_DIR, then `Logs` in the repository root,
    // then the platform's state folder (chosen inside the window crate).
    #[cfg(feature = "window")]
    let log_dir = log_dir
        .or_else(|| {
            std::env::var_os("REGOLITH_LOG_DIR")
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
        })
        .or_else(repo_logs);

    // One instance per user (REQ-WIN-4): a second launch hands its request to the running one and ends here. The
    // endpoint is an OS local socket, so nothing is written into the vault. IPC errors fail closed (D186).
    #[cfg(feature = "window")]
    let mut instance = None;
    #[cfg(feature = "window")]
    let handoff = {
        use regolith_markdown_app::start_instance;
        use regolith_markdown_workspace::{InstanceOptions, LaunchRequest, default_runtime_dir};
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "user".to_string());
        // A directory no other user can open: the lock file holds the secret that lets a program send this instance a
        // request. The system's runtime directory on Linux, the profile on Windows (never the shared `/tmp`).
        let options = InstanceOptions {
            runtime_dir: default_runtime_dir(&user),
            user,
        };
        let request = LaunchRequest {
            vault: Some(
                regolith_markdown_vault_core::canonical_path(&root)
                    .unwrap_or_else(|_| root.clone()),
            ),
            new_window,
        };
        start_instance(&options, &request, |primary| instance = primary)
    };
    #[cfg(feature = "window")]
    match handoff {
        Ok(false) => return ExitCode::SUCCESS,
        Ok(true) => {}
        Err(error) => {
            eprintln!(
                "regolith: single-instance handoff unavailable ({error:?}); refusing to start a second instance"
            );
            return ExitCode::FAILURE;
        }
    }

    // The saved mode (light, dark or auto) and the system appearance decide the start theme in the
    // window; `--dark` forces dark for this run without changing the saved choice (D112, REQ-SET-2).
    #[cfg(feature = "window")]
    regolith_markdown_app_ui::run_window(
        regolith_markdown_app_ui::LaunchOptions {
            vault_root: root,
            dark,
            force_dark: dark,
            theme_override: None,
            log_dir,
        },
        instance,
    );

    #[cfg(not(feature = "window"))]
    println!(
        "Regolith {} was built without the window. Run `cargo run -p regolith-markdown-app` to open {}.",
        env!("CARGO_PKG_VERSION"),
        root.display()
    );
    ExitCode::SUCCESS
}
