//! REL-3 (D263): a binary logs into its source tree's `Logs/` only while that tree is there, and a
//! shipped binary logs beside itself (owner, 2026-12-23).

use regolith_markdown_app::{exe_logs_at, repo_logs_at};
use regolith_markdown_testkit::tempdir::TempDir;

#[test]
fn req_rel_3_a_binary_whose_source_tree_is_gone_has_no_repo_logs() {
    let gone = TempDir::new("rel3-gone").expect("temp dir");
    // The manifest folder of a crate two levels down in a tree that holds no Cargo.toml or crates/.
    let manifest = gone.path().join("crates").join("app");
    assert_eq!(
        repo_logs_at(&manifest),
        None,
        "a missing tree falls back to the state folder"
    );

    let tree = TempDir::new("rel3-tree").expect("temp dir");
    tree.write("Cargo.toml", b"[workspace]\n").expect("write");
    tree.write("crates/app/Cargo.toml", b"[package]\n")
        .expect("write");
    let logs =
        repo_logs_at(&tree.path().join("crates").join("app")).expect("a real tree has Logs/");
    assert!(logs.ends_with("Logs"), "{}", logs.display());

    // Owner, 2026-12-23: a release binary keeps its log beside itself, in the application folder
    // the binary was unpacked into, not in a hidden state folder on the system.
    let app = TempDir::new("rel3-exe").expect("temp dir");
    let exe = app.path().join("regolith");
    std::fs::write(&exe, b"").expect("write");
    let beside = exe_logs_at(&exe).expect("a writable application folder gets Logs/");
    assert_eq!(beside, app.path().join("Logs"));
    assert!(beside.is_dir(), "{}", beside.display());
    // A folder that cannot hold it (a read-only system install) falls back to the state folder.
    let blocked = app.path().join("blocked");
    std::fs::write(&blocked, b"").expect("write");
    assert_eq!(exe_logs_at(&blocked.join("regolith")), None);
}
