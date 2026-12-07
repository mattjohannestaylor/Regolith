//! D250 / VAULT-6: a file argument opens the vault that holds it and focuses the file.

use std::path::{Path, PathBuf};

use regolith_markdown_app::{launch_target, vault_for_file};
use regolith_markdown_testkit::tempdir::TempDir;

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).expect("canonical")
}

#[test]
fn req_vault_file_1_a_marker_folder_above_the_file_is_the_vault() {
    let home = TempDir::new("file-arg-home").expect("temp dir");
    home.write("notes/.regolith/state.toml", b"")
        .expect("marker");
    home.write("notes/projects/a/x.md", b"# x\n").expect("note");
    let home_path = canonical(home.path());
    let file = home_path.join("notes/projects/a/x.md");
    assert_eq!(
        vault_for_file(&file, Some(&home_path)),
        home_path.join("notes")
    );
    let (vault, note) = launch_target(&file, Some(&home_path)).expect("a local file");
    assert_eq!(vault, home_path.join("notes"));
    assert_eq!(note, Some(file));
}

#[test]
fn req_vault_file_2_an_obsidian_marker_counts_too() {
    let home = TempDir::new("file-arg-obsidian").expect("temp dir");
    home.write("vault/.obsidian/app.json", b"{}")
        .expect("marker");
    home.write("vault/sub/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    assert_eq!(
        vault_for_file(&home_path.join("vault/sub/n.md"), Some(&home_path)),
        home_path.join("vault")
    );
}

#[test]
fn req_vault_file_3_without_a_marker_the_parent_folder_is_the_vault() {
    let home = TempDir::new("file-arg-plain").expect("temp dir");
    home.write("docs/plain/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    assert_eq!(
        vault_for_file(&home_path.join("docs/plain/n.md"), Some(&home_path)),
        home_path.join("docs/plain")
    );
}

#[test]
fn req_vault_file_4_the_home_folder_is_never_chosen_by_a_marker() {
    let home = TempDir::new("file-arg-home-marker").expect("temp dir");
    home.write(".regolith/state.toml", b"")
        .expect("a marker in home itself");
    home.write("Documents/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    assert_eq!(
        vault_for_file(&home_path.join("Documents/n.md"), Some(&home_path)),
        home_path.join("Documents"),
        "a marker in $HOME must not make $HOME the vault"
    );
}

#[test]
fn req_vault_file_5_a_folder_argument_is_the_vault_itself() {
    let dir = TempDir::new("file-arg-folder").expect("temp dir");
    dir.write("a.md", b"a\n").expect("note");
    let (vault, note) = launch_target(dir.path(), None).expect("a local folder");
    assert_eq!(canonical(&vault), canonical(dir.path()));
    assert_eq!(note, None);
    assert!(launch_target(Path::new("//server/share/n.md"), None).is_err());
}
