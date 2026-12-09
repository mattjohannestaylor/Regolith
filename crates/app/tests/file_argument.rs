//! D250 / VAULT-6 / D279 / REQ-WIN-12: a file argument inside a marker vault opens that vault and
//! focuses the file; a Markdown file with no marker above it is a loose file.

use std::path::{Path, PathBuf};

use regolith_markdown_app::{LaunchTarget, launch_target, vault_marker_for_file};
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
        vault_marker_for_file(&file, Some(&home_path)),
        Some(home_path.join("notes"))
    );
    let target = launch_target(&file, Some(&home_path)).expect("a local file");
    assert_eq!(
        target,
        LaunchTarget::Vault {
            root: home_path.join("notes"),
            note: Some(file)
        }
    );
}

#[test]
fn req_vault_file_2_an_obsidian_marker_counts_too() {
    let home = TempDir::new("file-arg-obsidian").expect("temp dir");
    home.write("vault/.obsidian/app.json", b"{}")
        .expect("marker");
    home.write("vault/sub/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    assert_eq!(
        vault_marker_for_file(&home_path.join("vault/sub/n.md"), Some(&home_path)),
        Some(home_path.join("vault"))
    );
}

#[test]
fn req_vault_file_3_a_markdown_file_with_no_marker_is_a_loose_file() {
    let home = TempDir::new("file-arg-plain").expect("temp dir");
    home.write("docs/plain/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    let file = home_path.join("docs/plain/n.md");
    assert_eq!(vault_marker_for_file(&file, Some(&home_path)), None);
    assert_eq!(
        launch_target(&file, Some(&home_path)).expect("a local file"),
        LaunchTarget::LooseFile(file),
        "no marker means no vault: the file is a loose tab (REQ-WIN-12)"
    );
}

#[test]
fn req_vault_file_4_a_marker_in_home_does_not_make_a_vault() {
    let home = TempDir::new("file-arg-home-marker").expect("temp dir");
    home.write(".regolith/state.toml", b"")
        .expect("a marker in home itself");
    home.write("Documents/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    let file = home_path.join("Documents/n.md");
    assert_eq!(
        vault_marker_for_file(&file, Some(&home_path)),
        None,
        "a marker in $HOME must not make $HOME the vault"
    );
    assert_eq!(
        launch_target(&file, Some(&home_path)).expect("a local file"),
        LaunchTarget::LooseFile(file)
    );
}

#[test]
fn req_vault_file_5_a_folder_argument_is_the_vault_itself() {
    let dir = TempDir::new("file-arg-folder").expect("temp dir");
    dir.write("a.md", b"a\n").expect("note");
    let target = launch_target(dir.path(), None).expect("a local folder");
    assert_eq!(
        target,
        LaunchTarget::Vault {
            root: canonical(dir.path()),
            note: None
        }
    );
    assert!(launch_target(Path::new("//server/share/n.md"), None).is_err());
}

#[test]
fn req_vault_file_6_a_file_inside_a_marker_vault_is_still_a_vault_note() {
    // A vault opened by folder has no marker in the folder in some setups, but a marker above the
    // file always wins: the file is a vault note, never a loose tab.
    let home = TempDir::new("file-arg-deep").expect("temp dir");
    home.write("vault/.regolith/state.toml", b"")
        .expect("marker");
    home.write("vault/deep/dir/n.md", b"n\n").expect("note");
    let home_path = canonical(home.path());
    let file = home_path.join("vault/deep/dir/n.md");
    assert_eq!(
        launch_target(&file, Some(&home_path)).expect("a local file"),
        LaunchTarget::Vault {
            root: home_path.join("vault"),
            note: Some(file)
        }
    );
}
