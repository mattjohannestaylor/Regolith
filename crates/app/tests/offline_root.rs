//! REQ-OFF-1 / D184: selecting a vault never grants a network-location exception.

use std::path::Path;

use regolith_markdown_app::local_vault_root;
use regolith_markdown_workspace::WorkspaceError;

#[test]
fn req_off_1_cli_validates_root_before_canonicalization_ipc_or_window() {
    let error = local_vault_root(Path::new("//server/share/repo"))
        .expect_err("a network root must be refused");
    assert!(
        matches!(error, WorkspaceError::InvalidSetting(_)),
        "{error:?}"
    );

    let source = include_str!("../src/main.rs");
    let main = source.split_once("fn main() -> ExitCode").expect("main").1;
    let validation = main
        .find("local_vault_root(&root)")
        .expect("root validation");
    let canonical = main
        .find("canonical_path(&root)")
        .expect("IPC canonicalization");
    let ipc = main
        .find("start_instance(&options")
        .expect("single-instance acquisition");
    let window = main.find("run_window").expect("window startup");
    assert!(validation < canonical && canonical < ipc && ipc < window);
    // D356: logging I/O also opens only after validation and the handoff — `early_log` (the
    // call site in `main`, on the primary path) comes after the single-instance acquisition
    // and before the window, so a network log folder can never be touched by a launch whose
    // vault root is refused, and a forwarded launch opens no log at all.
    let log_open = main.find("early_log(log_dir").expect("log open");
    assert!(
        validation < log_open && ipc < log_open && log_open < window,
        "the log must open after validation and the handoff, before the window"
    );
}
