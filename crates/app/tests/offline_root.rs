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
}
