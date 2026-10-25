//! `regolith-markdown-app`: Binary.
//!
//! Requirements: all. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D9).
//!
//! `regolith [FOLDER] [--dark] [--log-dir DIR]` opens the window on a folder (the current folder by default).
//! Every run writes its own log file (keys, actions, clicks, opens, saves, errors) to a `logs` folder: see
//! `crates/app-ui/src/applog.rs` for where; the path is printed when the window opens. The
//! window is an opt-in build: `cargo run -p regolith-markdown-app --features window`. Without that
//! feature the binary is headless, so the test suite needs no graphics libraries (INV-ARCH-1).

use std::path::PathBuf;

#[cfg_attr(not(feature = "window"), allow(unused_variables))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("Regolith {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // `regolith [FOLDER] [--dark] [--log-dir DIR]`
    let mut root: Option<PathBuf> = None;
    let mut dark = false;
    let mut log_dir: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--dark" => dark = true,
            "--log-dir" => log_dir = rest.next().map(PathBuf::from),
            other if !other.starts_with("--") && root.is_none() => root = Some(PathBuf::from(other)),
            _ => {}
        }
    }
    let root: PathBuf = root.unwrap_or_else(|| std::env::current_dir().expect("the current folder is readable"));

    #[cfg(feature = "window")]
    regolith_markdown_app_ui::run_window(regolith_markdown_app_ui::LaunchOptions {
        vault_root: root,
        dark,
        log_dir,
    });

    #[cfg(not(feature = "window"))]
    println!(
        "Regolith {} was built without the window. Rebuild with `--features window` to open {}.",
        env!("CARGO_PKG_VERSION"),
        root.display()
    );
}
