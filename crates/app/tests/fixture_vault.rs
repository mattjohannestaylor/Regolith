//! D266: the repository's fixture vault is opened as a copy, never in place.
//!
//! `cargo run --bin regolith -- test_vaults/test_vault_primary` used to hand the committed folder to the window, and the
//! editor autosaves, so a note typed in that session landed in a tracked file. Every test here saves
//! into the opened vault and then compares the fixture's bytes with what was committed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regolith_markdown_app_ui::fixture;
use regolith_markdown_testkit::tempdir::{TempDir, tree_digest};

/// A Regolith source tree holding a fixture vault: `Cargo.toml` and `crates/` beside a
/// `test_vaults/test_vault_primary/` whose README carries the marker.
fn source_tree(label: &str) -> (TempDir, PathBuf) {
    let repo = TempDir::new(label).expect("temp dir");
    repo.write("Cargo.toml", b"[workspace]\nmembers = []\n")
        .expect("workspace manifest");
    repo.write("crates/app/Cargo.toml", b"[package]\nname = \"x\"\n")
        .expect("crate manifest");
    repo.write(
        "test_vaults/test_vault_primary/README.md",
        b"# Regolith test vault\n\nA fixture for the tests.\n",
    )
    .expect("marker");
    repo.write(
        "test_vaults/test_vault_primary/Welcome.md",
        b"# Welcome\n\nCommitted.\n",
    )
    .expect("note");
    repo.write("test_vaults/test_vault_primary/notes/One.md", b"# One\n")
        .expect("nested note");
    // A saved layout from an earlier manual session: it must not follow the copy.
    repo.write(
        "test_vaults/test_vault_primary/.regolith/state.toml",
        b"[window]\n",
    )
    .expect("layout");
    let root = repo.path().join("test_vaults/test_vault_primary");
    (repo, root)
}

#[test]
fn req_vault_6_the_repository_test_vault_is_opened_as_a_copy() {
    let (_repo, root) = source_tree("fixture-copy");
    let base = TempDir::new("fixture-copy-base").expect("temp dir");

    assert!(
        fixture::is_repository_fixture(&root),
        "the source tree's fixture vault is the fixture"
    );
    let copy = fixture::open_path(&root, base.path()).expect("a copy");
    assert_ne!(copy, root, "the fixture itself is not the vault that opens");
    assert!(copy.is_dir(), "{} is the copy", copy.display());
    assert_eq!(
        std::fs::read(copy.join("Welcome.md")).expect("copied note"),
        std::fs::read(root.join("Welcome.md")).expect("source note")
    );
    assert!(
        copy.join("notes/One.md").is_file(),
        "nested folders are copied"
    );
    assert!(
        !copy.join(".regolith").exists(),
        "a saved layout must not decide the copied session"
    );
    assert!(
        !fixture::is_repository_fixture(&copy),
        "the copy is not itself a fixture, or every launch would copy again"
    );
}

#[test]
fn req_vault_7_a_save_in_the_opened_vault_leaves_the_repository_copy_untouched() {
    let (_repo, root) = source_tree("fixture-save");
    let base = TempDir::new("fixture-save-base").expect("temp dir");
    let before = tree_digest(&root).expect("digest");

    let opened = fixture::open_path(&root, base.path()).expect("a copy");
    std::fs::write(
        opened.join("Welcome.md"),
        b"# Welcome\n\nTyped into the window and autosaved.\n",
    )
    .expect("save into the copy");
    std::fs::write(opened.join("notes/New.md"), b"# New\n").expect("a new note");

    assert_eq!(
        tree_digest(&root).expect("digest"),
        before,
        "the committed vault changed: a save reached the repository copy"
    );
    assert_eq!(
        std::fs::read(root.join("Welcome.md")).expect("source note"),
        b"# Welcome\n\nCommitted.\n",
        "the original note is what git holds"
    );
    assert!(
        !root.join("notes/New.md").exists(),
        "a new note lands in the copy only"
    );
    assert_eq!(
        std::fs::read(opened.join("Welcome.md")).expect("saved copy"),
        b"# Welcome\n\nTyped into the window and autosaved.\n"
    );
}

#[test]
fn req_vault_8_each_open_makes_a_fresh_temporary_copy_that_closing_deletes() {
    let (_repo, root) = source_tree("fixture-temporary");
    let base = TempDir::new("fixture-temporary-base").expect("temp dir");

    let first = fixture::open_path(&root, base.path()).expect("first open");
    assert!(
        fixture::is_fixture_copy_at(&first, base.path()),
        "the temporary copy lives under the application cache folder"
    );
    std::fs::write(first.join("Welcome.md"), b"# Welcome\n\nEdited.\n").expect("edit");
    let second = fixture::open_path(&root, base.path()).expect("second open");
    assert_ne!(first, second, "each open makes its own temporary copy");
    assert_eq!(
        std::fs::read(second.join("Welcome.md")).expect("second copy"),
        b"# Welcome\n\nCommitted.\n",
        "a fresh copy starts from the committed fixture, never a permanent copy"
    );
    assert_eq!(
        std::fs::read(root.join("Welcome.md")).expect("source note"),
        b"# Welcome\n\nCommitted.\n"
    );

    // Closing the vault deletes the temporary copy; an ordinary vault is never deleted.
    assert!(fixture::remove_copy_at(&first, base.path()).expect("delete first copy"));
    assert!(!first.exists(), "the closed vault's copy is deleted");
    assert!(fixture::remove_copy_at(&second, base.path()).expect("delete second copy"));
    assert!(!second.exists(), "the closed vault's copy is deleted");
    assert!(
        !fixture::remove_copy_at(&root, base.path()).expect("not a copy"),
        "the repository's fixture folder is not a temporary copy"
    );
    assert!(root.is_dir(), "the repository's fixture stays");
}

#[test]
fn req_vault_9_any_other_vault_is_opened_in_place() {
    let base = TempDir::new("fixture-other-base").expect("temp dir");

    // A folder with the fixture path outside a source tree, even with the marker: not the fixture.
    let loose = TempDir::new("fixture-other-loose").expect("temp dir");
    loose
        .write(
            "test_vaults/test_vault_primary/README.md",
            b"# Regolith test vault\n",
        )
        .expect("marker");
    let loose = loose.path().join("test_vaults/test_vault_primary");
    assert!(!fixture::is_repository_fixture(&loose));
    assert_eq!(
        fixture::open_path(&loose, base.path()).expect("in place"),
        loose
    );

    // A source tree's fixture folder without the marker (an older checkout): not the fixture either.
    let repo = TempDir::new("fixture-other-tree").expect("temp dir");
    repo.write("Cargo.toml", b"[workspace]\n")
        .expect("manifest");
    repo.write("crates/app/x", b"").expect("crates");
    repo.write(
        "test_vaults/test_vault_primary/README.md",
        b"# Something else\n",
    )
    .expect("readme");
    let unmarked = repo.path().join("test_vaults/test_vault_primary");
    assert!(!fixture::is_repository_fixture(&unmarked));
    assert_eq!(
        fixture::open_path(&unmarked, base.path()).expect("in place"),
        unmarked
    );
}

#[test]
fn req_vault_10_a_note_argument_follows_the_copy() {
    let (_repo, root) = source_tree("fixture-note");
    let base = TempDir::new("fixture-note-base").expect("temp dir");
    let copy = fixture::open_path(&root, base.path()).expect("a copy");
    let note = root.join("notes/One.md");

    assert_eq!(
        fixture::map_note(Some(&note), &root, &copy),
        Some(copy.join("notes/One.md")),
        "the launch note is opened from the copy, not from the committed file"
    );
    let outside = Path::new("/elsewhere/Note.md");
    assert_eq!(
        fixture::map_note(Some(outside), &root, &copy),
        Some(outside.to_path_buf()),
        "a note outside the vault is left for the caller's own check"
    );
}

#[test]
fn req_vault_12_the_fixture_vault_and_its_copy_are_recognised_for_the_default_exclusion() {
    // D357: a no-argument launch must never reopen the fixture vault by default, so the default
    // selection recognises both the committed vault and its copies — and nothing else.
    let (repo, root) = source_tree("fixture-default");
    let base = TempDir::new("fixture-default-base").expect("temp dir");
    let copy = fixture::open_path(&root, base.path()).expect("a copy");

    assert!(fixture::is_fixture_vault(&root), "the committed vault");
    assert!(
        fixture::is_fixture_copy_at(&copy, base.path()),
        "its copy under the copies base"
    );
    assert!(
        !fixture::is_fixture_copy_at(&copy, repo.path()),
        "the same folder under any other parent is not a copy"
    );

    // An ordinary vault is never the fixture vault, even when it shares the name and marker.
    let other = TempDir::new("fixture-default-other").expect("temp dir");
    other
        .write(
            "test_vaults/test_vault_primary/README.md",
            b"# Regolith test vault\n",
        )
        .expect("marker");
    let other_root = other.path().join("test_vaults/test_vault_primary");
    assert!(
        !fixture::is_fixture_vault(&other_root),
        "a user's own folder with the fixture name stays an ordinary vault"
    );
    assert!(
        !fixture::is_fixture_copy_at(&other_root, base.path()),
        "and it is not a copy either"
    );
}

/// The files and folders under the fixture vault tree, skipping the local runtime folders that are
/// never part of the fixture (`.regolith` and `.git`).
fn fixture_tree(root: &Path) -> (Vec<String>, BTreeMap<String, Vec<u8>>) {
    fn walk(
        root: &Path,
        dir: &Path,
        dirs: &mut Vec<String>,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(dir).expect("read fixture folder") {
            let entry = entry.expect("fixture entry");
            let name = entry.file_name();
            if name == ".regolith" || name == ".git" {
                continue;
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .expect("under fixture root")
                .to_string_lossy()
                .replace('\\', "/");
            let kind = entry.file_type().expect("fixture file type");
            if kind.is_dir() {
                dirs.push(rel);
                walk(root, &path, dirs, files);
            } else {
                files.insert(rel, std::fs::read(&path).expect("read fixture file"));
            }
        }
    }
    let mut dirs = Vec::new();
    let mut files = BTreeMap::new();
    walk(root, root, &mut dirs, &mut files);
    dirs.sort();
    (dirs, files)
}

#[test]
fn req_vault_16_the_test_vault_contains_every_standalone_filetype() {
    // The fixture is the manual QC vault and the source of the built-in copy; every standalone
    // filetype the File menu and folder New submenu create has a sample here, in both copies.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test_vaults/test_vault_primary");
    let (_, repo_files) = fixture_tree(&repo);
    let base = TempDir::new("fixture-filetypes-base").expect("temp dir");
    let copy = fixture::open_builtin_path(base.path()).expect("a built-in copy");
    let (_, copy_files) = fixture_tree(&copy);

    for extension in [
        "md",
        "mermaid",
        "mmd",
        "drawio",
        "excalidraw",
        "canvas",
        "base",
        "pdf",
        "json",
        "txt",
    ] {
        let suffix = format!(".{extension}");
        assert!(
            repo_files
                .keys()
                .any(|path| path.to_ascii_lowercase().ends_with(&suffix)),
            "the committed test vault has no .{extension} sample"
        );
        assert!(
            copy_files
                .keys()
                .any(|path| path.to_ascii_lowercase().ends_with(&suffix)),
            "the built-in test vault copy has no .{extension} sample"
        );
    }
    // The eight new samples live under notes/ so the top-level tree anchors stay unchanged.
    for path in [
        "notes/Sample.mermaid",
        "notes/Legacy.mmd",
        "notes/Sample.drawio",
        "notes/Sample.excalidraw",
        "notes/Sample.canvas",
        "notes/Sample.base",
        "notes/Sample.json",
        "notes/Sample.txt",
    ] {
        assert!(
            repo_files.contains_key(path),
            "missing fixture sample {path}"
        );
        assert!(
            copy_files.contains_key(path),
            "the built-in copy is missing fixture sample {path}"
        );
    }
    assert!(
        fixture::remove_copy_at(&copy, base.path()).expect("delete the temporary copy"),
        "the temporary copy is recognised for deletion"
    );
}

#[test]
fn req_vault_14_the_built_in_test_vault_opens_without_a_folder_beside_the_binary() {
    // Owner bug report, 2026-12-24: a shipped install has no source checkout and no fixture
    // folder beside the executable. The fixture embedded in the binary must produce the same
    // temporary copy the repository folder does, and closing it must delete that copy.
    let base = TempDir::new("fixture-builtin-base").expect("temp dir");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test_vaults/test_vault_primary");
    let (repo_dirs, repo_files) = fixture_tree(&repo);
    assert!(
        repo_files.contains_key("Welcome.md"),
        "the committed test vault is the fixture source"
    );

    let copy = fixture::open_builtin_path(base.path()).expect("a built-in copy");
    assert_ne!(copy, repo, "the built-in copy is not the repository folder");
    assert!(
        fixture::is_fixture_copy_at(&copy, base.path()),
        "the built-in copy lives under the copies base with the temporary-copy name"
    );
    assert!(
        !fixture::is_repository_fixture(&copy),
        "the copy is not itself a repository fixture, or opening it would copy again"
    );
    assert!(
        !copy.join(".regolith").exists(),
        "a saved layout from a developer session must not follow the built-in copy"
    );
    let (copy_dirs, copy_files) = fixture_tree(&copy);
    assert_eq!(
        copy_dirs, repo_dirs,
        "the built-in folder tree matches test_vaults/test_vault_primary/"
    );
    assert_eq!(
        copy_files.keys().collect::<Vec<_>>(),
        repo_files.keys().collect::<Vec<_>>(),
        "the built-in file list matches test_vaults/test_vault_primary/"
    );
    for (path, bytes) in &repo_files {
        assert_eq!(
            copy_files.get(path),
            Some(bytes),
            "the built-in copy of {path} differs from the committed test vault"
        );
    }

    // Editing the copy never reaches the committed fixture, and each open starts fresh.
    std::fs::write(copy.join("Welcome.md"), b"# Edited built-in copy\n").expect("edit copy");
    let fresh = fixture::open_builtin_path(base.path()).expect("another built-in copy");
    assert_ne!(copy, fresh, "each open makes a fresh temporary copy");
    assert_eq!(
        std::fs::read(fresh.join("Welcome.md")).expect("fresh welcome"),
        repo_files
            .get("Welcome.md")
            .expect("committed welcome")
            .as_slice()
    );
    assert_eq!(
        std::fs::read(repo.join("Welcome.md")).expect("committed welcome"),
        repo_files
            .get("Welcome.md")
            .expect("committed welcome")
            .as_slice(),
        "the committed test vault was not modified"
    );

    assert!(
        fixture::remove_copy_at(&copy, base.path()).expect("delete first copy"),
        "the temporary built-in copy is recognised for deletion"
    );
    assert!(
        !copy.exists(),
        "closing the built-in test vault deletes its copy"
    );
    assert!(
        fixture::remove_copy_at(&fresh, base.path()).expect("delete second copy"),
        "every temporary built-in copy is recognised for deletion"
    );
    assert!(!fresh.exists());
    assert!(
        !fixture::remove_copy_at(&repo, base.path()).expect("not a copy"),
        "the repository's fixture vault folder is never deleted"
    );
    assert!(repo.is_dir());
}
