//! REQ-WIN-4 / D186: an IPC failure must never turn into a second primary instance.

use std::sync::atomic::{AtomicUsize, Ordering};

use regolith_markdown_app::start_instance;
use regolith_markdown_testkit::tempdir::TempDir;
use regolith_markdown_workspace::{InstanceOptions, LaunchRequest, WorkspaceError, endpoint_name};

#[test]
fn req_win_4_ipc_errors_never_start_a_second_primary() {
    let runtime = TempDir::new("app-runtime-invalid-lock").expect("temp dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(runtime.path(), std::fs::Permissions::from_mode(0o700))
            .expect("private runtime directory");
    }
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "startup-test".to_string(),
    };
    let lock = runtime
        .path()
        .join(format!("{}.lock", endpoint_name("startup-test")));
    std::fs::write(&lock, "malformed\n").expect("malformed lock");
    let starts = AtomicUsize::new(0);
    let result = start_instance(
        &options,
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
        |_| {
            starts.fetch_add(1, Ordering::SeqCst);
        },
    );
    assert!(matches!(result, Err(WorkspaceError::Ipc(_))), "{result:?}");
    assert_eq!(starts.load(Ordering::SeqCst), 0, "no window may start");
    assert_eq!(
        std::fs::read_to_string(&lock).expect("lock left untouched"),
        "malformed\n"
    );
    assert!(!lock.with_extension("sock").exists());
}
