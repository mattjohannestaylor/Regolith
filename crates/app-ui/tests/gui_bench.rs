//! Benchmark the real window: a few edits, clicks and one load of each file type (D248).
//!
//! This is a benchmark, not an acceptance test, so it has no `req_` name: no requirement names a
//! number for a GUI-driven run. It checks the budgets that already exist (`REQ-ED-9`'s keystroke
//! table) against the application's own `perf` records, and the structural rule that an edit
//! shapes once instead of rebuilding the document for every line.
//!
//! `scripts/gui_bench.py` drives the window through the XTEST harness (`scripts/x11_capture.py`),
//! so it needs the same tools the real-window suite does. It runs only when asked, like the other
//! benchmarks:
//!
//! ```text
//! cargo build --bin regolith
//! REGOLITH_BENCH=1 cargo test -p regolith-markdown-app-ui --features x11-capture \
//!     --test gui_bench -- --nocapture
//! ```
//!
//! In release the keystroke budget is the 16 ms of the table; a debug build is allowed the 20x
//! factor the other benchmarks use. The report is written to `Logs/<run>/gui-bench/`.
#![cfg(feature = "x11-capture")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn the_real_window_shapes_once_per_edit_and_loads_every_file_type_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "GUI benchmark skipped: set REGOLITH_BENCH=1 and build the window binary \
             (cargo build --bin regolith)"
        );
        return;
    }
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first: cargo build --bin regolith (or set REGOLITH_APP_BIN); \
         looked at {}",
        app.display()
    );
    // One meaning for `REGOLITH_LOG_DIR` (audit F5/D356): pinned to the exact run folder by
    // `cargo xtask logged` and the verify gate (used as-is plus the subfolder); only with no
    // pin does the run name join the repo `Logs/` folder.
    let out = match std::env::var_os("REGOLITH_LOG_DIR").filter(|d| !d.is_empty()) {
        Some(logs) => PathBuf::from(logs).join("gui-bench"),
        None => {
            let run = std::env::var("REGOLITH_RUN")
                .ok()
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| "unlogged".to_string());
            root.join("Logs").join(run).join("gui-bench")
        }
    };

    let mut args: Vec<OsString> = vec![
        root.join("scripts/gui_bench.py").into_os_string(),
        "--out".into(),
        out.clone().into_os_string(),
        "--app".into(),
        app.clone().into_os_string(),
        "--vault".into(),
        root.join("test_vaults")
            .join("test_vault_primary")
            .into_os_string(),
    ];
    if let Some(pdfium) = std::env::var_os("REGOLITH_PDFIUM").filter(|path| !path.is_empty()) {
        args.push("--pdfium".into());
        args.push(pdfium);
    }
    let run = Command::new("python3")
        .args(args)
        .current_dir(&root)
        .output()
        .expect("run the GUI benchmark");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    println!("{stdout}{stderr}");
    assert!(
        out.join("bench.json").is_file(),
        "the GUI benchmark wrote no report in {}; install sway, grim and xdotool \
         (scripts/install_headless_sway.sh)",
        out.display()
    );
    assert!(
        run.status.success(),
        "the GUI benchmark found a regression; read {} and {}",
        out.join("bench.md").display(),
        out.join("bench.json").display()
    );
}
