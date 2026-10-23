//! `regolith-markdown-app`: Binary.
//!
//! Requirements: all. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D9).
//!
//! `regolith [FOLDER] [--dark]` opens the window on a folder (the current folder by default). The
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
    let root: PathBuf = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().expect("the current folder is readable"));
    let dark = args.iter().any(|a| a == "--dark");

    #[cfg(feature = "window")]
    regolith_markdown_app_ui::run_window(regolith_markdown_app_ui::LaunchOptions {
        vault_root: root,
        dark,
    });

    #[cfg(not(feature = "window"))]
    println!(
        "Regolith {} was built without the window. Rebuild with `--features window` to open {}.",
        env!("CARGO_PKG_VERSION"),
        root.display()
    );
}
