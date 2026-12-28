//! A real-window capture in a headless sway compositor (D54 revoked, 2026-11-22; rule 6: look at the
//! rendering, do not just assert it). Opt in with `--features wayland-capture`; the normal workspace
//! test suite stays headless. Run it after building the window binary:
//!
//! ```text
//! cargo build -p regolith-markdown-app --features window
//! cargo test -p regolith-markdown-app-ui --features wayland-capture --test wayland_capture -- --nocapture
//! ```
//!
//! `scripts/install_headless_sway.sh` installs sway locally without root. grim, wtype and (for the
//! colour counts) ImageMagick's `identify` come from the distribution. The pictures and the app and
//! sway logs are written to `Logs/<run>/wayland-screenshots/`; open them to see what the window drew.
#![cfg(feature = "wayland-capture")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    // One meaning for `REGOLITH_LOG_DIR` (audit F5/D356): `cargo xtask logged` and the verify
    // gate pin it to the exact run folder (used as-is plus the subfolder); only with no pin
    // does the run name join the repo `Logs/` folder.
    if let Some(logs) = std::env::var_os("REGOLITH_LOG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(logs).join("wayland-screenshots");
    }
    let run = std::env::var("REGOLITH_RUN")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "unlogged".to_string());
    root().join("Logs").join(run).join("wayland-screenshots")
}

#[test]
fn headless_sway_capture_shows_the_window_and_a_key_changes_it() {
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first: cargo build -p regolith-markdown-app --features window \
         (or set REGOLITH_APP_BIN); looked at {}",
        app.display()
    );
    let out = out_dir();
    let run = Command::new("python3")
        .args([
            root.join("scripts/wayland_capture.py").as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--vault".as_ref(),
            root.join("test_vaults")
                .join("test_vault_primary")
                .as_os_str(),
            "--app".as_ref(),
            app.as_os_str(),
        ])
        .current_dir(&root)
        .output()
        .expect("run the Wayland capture harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    println!("{stdout}{stderr}");
    assert!(
        run.status.success(),
        "the headless capture failed. Install sway with scripts/install_headless_sway.sh and \
         install grim and wtype from the distribution."
    );

    let names = [
        "01-note.png",
        "02-formatting.png",
        "03-search.png",
        "04-palette.png",
        "05-slash-menu.png",
        "06-graph.png",
    ];
    let read = |name: &str| {
        let path = out.join(name);
        assert!(path.is_file(), "{} was not captured", path.display());
        let bytes = std::fs::read(&path).expect("read the PNG");
        assert!(
            bytes.len() > 2000,
            "{} is {} bytes: the output was probably blank",
            path.display(),
            bytes.len()
        );
        bytes
    };
    for name in names {
        read(name);
    }

    // A key really reached the app: the formatting bar changed the screen and the window logged
    // the resolved action.
    assert_ne!(
        read("01-note.png"),
        read("02-formatting.png"),
        "ctrl-alt-b did not change what was on screen"
    );
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains("ToggleFormatting")),
        "the app log has no resolved ToggleFormatting action; the virtual keyboard did not reach the window"
    );
    assert!(
        out.join("sway.log").is_file(),
        "the sway compositor's log was not kept with the pictures"
    );
    assert!(
        out.join("manifest.json").is_file(),
        "the capture manifest was not written"
    );
}
