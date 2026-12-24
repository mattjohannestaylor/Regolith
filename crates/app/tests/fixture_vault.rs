//! D266: the repository's fixture vault is opened as a copy, never in place.
//!
//! `cargo run --bin regolith -- test-vault` used to hand the committed folder to the window, and the
//! editor autosaves, so a note typed in that session landed in a tracked file. Every test here saves
//! into the opened vault and then compares the fixture's bytes with what was committed.

use std::path::{Path, PathBuf};

use regolith_markdown_app_ui::fixture;
use regolith_markdown_testkit::tempdir::{TempDir, tree_digest};

/// A Regolith source tree holding a fixture vault: `Cargo.toml` and `crates/` beside a
/// `test-vault/` whose README carries the marker.
fn source_tree(label: &str) -> (TempDir, PathBuf) {
    let repo = TempDir::new(label).expect("temp dir");
    repo.write("Cargo.toml", b"[workspace]\nmembers = []\n")
        .expect("workspace manifest");
    repo.write("crates/app/Cargo.toml", b"[package]\nname = \"x\"\n")
        .expect("crate manifest");
    repo.write(
        "test-vault/README.md",
        b"# Regolith test vault\n\nA fixture for the tests.\n",
    )
    .expect("marker");
    repo.write("test-vault/Welcome.md", b"# Welcome\n\nCommitted.\n")
        .expect("note");
    repo.write("test-vault/notes/One.md", b"# One\n")
        .expect("nested note");
    // A saved layout from an earlier manual session: it must not follow the copy.
    repo.write("test-vault/.regolith/state.toml", b"[window]\n")
        .expect("layout");
    let root = repo.path().join("test-vault");
    (repo, root)
}

#[test]
fn req_vault_6_the_repository_test_vault_is_opened_as_a_copy() {
    let (_repo, root) = source_tree("fixture-copy");
    let base = TempDir::new("fixture-copy-base").expect("temp dir");

    assert!(
        fixture::is_repository_fixture(&root),
        "the source tree's test-vault is the fixture"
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

    // A folder named test-vault outside a source tree, even with the marker: not the fixture.
    let loose = TempDir::new("fixture-other-loose").expect("temp dir");
    loose
        .write("test-vault/README.md", b"# Regolith test vault\n")
        .expect("marker");
    let loose = loose.path().join("test-vault");
    assert!(!fixture::is_repository_fixture(&loose));
    assert_eq!(
        fixture::open_path(&loose, base.path()).expect("in place"),
        loose
    );

    // A source tree's test-vault without the marker (an older checkout): not the fixture either.
    let repo = TempDir::new("fixture-other-tree").expect("temp dir");
    repo.write("Cargo.toml", b"[workspace]\n")
        .expect("manifest");
    repo.write("crates/app/x", b"").expect("crates");
    repo.write("test-vault/README.md", b"# Something else\n")
        .expect("readme");
    let unmarked = repo.path().join("test-vault");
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
        .write("test-vault/README.md", b"# Regolith test vault\n")
        .expect("marker");
    let other_root = other.path().join("test-vault");
    assert!(
        !fixture::is_fixture_vault(&other_root),
        "a user's own test-vault folder stays an ordinary vault"
    );
    assert!(
        !fixture::is_fixture_copy_at(&other_root, base.path()),
        "and it is not a copy either"
    );
}
