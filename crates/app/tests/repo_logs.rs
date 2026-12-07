//! REL-3 (D263): a binary logs into its source tree's `Logs/` only while that tree is there.

use regolith_markdown_app::repo_logs_at;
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
}
