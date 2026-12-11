//! Windows runtime checks for the private IPC directory policy (REQ-OFF-1, REQ-WIN-4e, D186).
//!
//! These compile only on Windows. They are real runtime assertions, not pending stubs; the source-level
//! policy assertion also runs on Linux in the workspace acceptance suite.

#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use regolith_markdown_platform::{
    create_private_directory, path_is_local, reapply_and_verify_private_directory,
};

/// Where scratch directories go: `$REGOLITH_TMP` when set and non-empty (rule 12, as in
/// `regolith-markdown-testkit`), otherwise the system temp directory. This crate has no testkit
/// dev-dependency, so the small copy lives here, as it does in `xtask`'s tests.
fn scratch_root() -> PathBuf {
    match std::env::var_os("REGOLITH_TMP") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::temp_dir(),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let base = scratch_root();
        std::fs::create_dir_all(&base).expect("scratch root");
        let path = base.join(format!(
            "regolith-platform-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn req_off_1_windows_new_ipc_directory_is_private_and_accepts_child_files() {
    let scratch = Scratch::new("new");
    let dir = scratch.0.join("run");
    create_private_directory(&dir).expect("create the final directory with its private DACL");
    reapply_and_verify_private_directory(&dir).expect("read back the stored owner and DACL");
    assert!(path_is_local(&dir));
    std::fs::write(dir.join("instance.lock"), b"local\nsecret\n").expect("private child file");
    assert_eq!(
        std::fs::read(dir.join("instance.lock")).expect("read private child file"),
        b"local\nsecret\n"
    );
}

#[test]
fn req_off_1_windows_existing_ipc_directory_is_hardened_before_use() {
    let scratch = Scratch::new("existing");
    let dir = scratch.0.join("run");
    std::fs::create_dir(&dir).expect("pre-existing inherited directory");
    reapply_and_verify_private_directory(&dir).expect("replace and verify the inherited DACL");
    std::fs::write(dir.join("instance.acquire"), b"").expect("write only after verification");
    assert!(dir.join("instance.acquire").is_file());
}

#[test]
fn req_off_1_windows_verbatim_local_drive_root_is_accepted() {
    let scratch = Scratch::new("verbatim-local");
    let canonical = std::fs::canonicalize(&scratch.0).expect("canonical local directory");
    assert!(
        canonical.to_string_lossy().starts_with(r"\\?\"),
        "Windows canonicalize returns a verbatim local drive path: {}",
        canonical.display()
    );
    assert!(path_is_local(&canonical), "a fixed verbatim drive is local");
}

#[test]
fn req_off_1_windows_ipc_directory_refuses_a_junction() {
    let scratch = Scratch::new("junction");
    let target = scratch.0.join("target");
    let junction = scratch.0.join("run");
    std::fs::create_dir(&target).expect("junction target");
    // Directory junctions do not require Developer Mode or elevation, unlike directory symlinks.
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&target)
        .status()
        .expect("create a directory junction");
    assert!(status.success(), "mklink /J must create the test junction");
    assert!(
        !path_is_local(&junction),
        "a junction is not a local fixed path"
    );
    assert!(
        !path_is_local(&scratch.0.join("missing").join("..").join("run")),
        "a missing component followed by .. must not hide a later junction"
    );
    assert!(
        create_private_directory(&junction).is_err(),
        "a reparse point must be refused before its ACL is changed"
    );
    assert!(
        reapply_and_verify_private_directory(&junction).is_err(),
        "hardening must also refuse a reparse point"
    );
    assert!(target.is_dir(), "refusal leaves the junction target alone");
    std::fs::remove_dir(&junction).expect("remove the junction itself");
}
