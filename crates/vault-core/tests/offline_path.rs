//! REQ-OFF-1 / D186: local-only path checks shared by Git and cross-vault note links.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use regolith_markdown_testkit::tempdir::{TempDir, tree_digest};
use regolith_markdown_vault_core::{VaultOptions, open_vault, path_is_local, validate_vault_root};

#[test]
fn req_off_1_network_and_device_path_spellings_are_rejected_on_every_platform() {
    for path in [
        r"\\server\share\repo",
        r"\\?\UNC\server\share\repo",
        r"\??\UNC\server\share\repo",
        r"\\.\C:\repo",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\repo",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\repo",
        "//server/share/repo",
    ] {
        assert!(
            !path_is_local(Path::new(path)),
            "network path accepted: {path}"
        );
    }
    assert!(path_is_local(Path::new("relative/repo")));
}

#[test]
fn req_off_1_validate_vault_root_anchors_relative_paths_without_canonicalizing() {
    let relative = PathBuf::from(format!("regolith-missing-vault-{}", std::process::id()));
    let anchored = validate_vault_root(&relative).expect("a missing local descendant is valid");
    assert_eq!(
        anchored,
        std::env::current_dir().expect("cwd").join(&relative)
    );
    assert!(anchored.is_absolute());
    assert!(
        !anchored.exists(),
        "validation must not create or canonicalize the vault"
    );
}

#[test]
fn req_off_1_validate_vault_root_rejects_non_local_roots() {
    let error = validate_vault_root(Path::new("//server/share/repo"))
        .expect_err("a network root must be refused");
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

#[cfg(windows)]
#[test]
fn req_off_1_windows_validate_vault_root_accepts_verbatim_local_drives() {
    let vault = TempDir::new("offline-root-verbatim").expect("temp dir");
    let canonical = std::fs::canonicalize(vault.path()).expect("canonical local directory");
    assert!(canonical.to_string_lossy().starts_with(r"\\?\"));
    assert_eq!(
        validate_vault_root(&canonical).expect("local verbatim drive"),
        canonical
    );
}

#[cfg(unix)]
#[test]
fn req_off_1_unix_unc_like_spelling_is_refused_even_when_it_names_the_local_fixture() {
    let vault = TempDir::new("offline-root-double-slash").expect("temp dir");
    std::fs::write(vault.path().join("note.md"), b"# Local fixture\n").expect("fixture note");
    let before = tree_digest(vault.path()).expect("digest");
    let absolute = vault.path().to_str().expect("UTF-8 fixture path");
    let misleading = PathBuf::from(format!("//{absolute}"));
    assert!(
        misleading.exists(),
        "the same local fixture is reachable through // on Unix"
    );
    let error = validate_vault_root(&misleading).expect_err("UNC-like spelling must be refused");
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert!(
        open_vault(&misleading, &VaultOptions::default()).is_err(),
        "the real-disk vault boundary must enforce the same policy"
    );
    assert_eq!(tree_digest(vault.path()).expect("digest"), before);
}
