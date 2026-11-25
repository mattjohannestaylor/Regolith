//! REQ-OFF-1 / D186: local-only path checks shared by Git and cross-vault note links.

use std::path::Path;

use regolith_markdown_vault_core::path_is_local;

#[test]
fn req_off_1_network_and_device_path_spellings_are_rejected_on_every_platform() {
    for path in [
        r"\\server\share\repo",
        r"\\?\UNC\server\share\repo",
        r"\??\UNC\server\share\repo",
        "//server/share/repo",
    ] {
        assert!(
            !path_is_local(Path::new(path)),
            "network path accepted: {path}"
        );
    }
    assert!(path_is_local(Path::new("relative/repo")));
}
