//! Extended attributes of a file that a save replaces (D360, D18). A save makes a new file and moves
//! it over the old one, so tags, comments and access lists would be lost with the old file.

use std::path::Path;

use rustix::fs::{XattrFlags, getxattr, listxattr, removexattr, setxattr};

/// The access list, as Linux keeps it.
const ACCESS_LIST: &str = "system.posix_acl_access";

/// The kernel's limits for one value and for a list of names.
const MOST: usize = 65_536;

/// Whether a save carries this attribute over. Checksums and capabilities of the old content
/// (`security.ima`, `security.capability`) must not end up on the new one.
fn carried(name: &str) -> bool {
    name.starts_with("user.") || name == ACCESS_LIST || name == "security.selinux"
}

fn names(path: &Path) -> Vec<String> {
    let mut list = vec![0u8; MOST];
    let Ok(len) = listxattr(path, list.as_mut_slice()) else {
        return Vec::new();
    };
    list[..len]
        .split(|b| *b == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
        .filter(|name| carried(name))
        .map(str::to_string)
        .collect()
}

/// Copy what [`carried`] allows. A file system without attributes, or one that refuses some, leaves
/// those out.
pub(crate) fn copy(from: &Path, to: &Path) {
    let wanted = names(from);
    let mut value = vec![0u8; MOST];
    for name in &wanted {
        if let Ok(len) = getxattr(from, name.as_str(), value.as_mut_slice()) {
            let _ = setxattr(to, name.as_str(), &value[..len], XattrFlags::empty());
        }
    }
    // The folder may give every new file an access list that the old file did not have.
    if !wanted.iter().any(|name| name == ACCESS_LIST) {
        let _ = removexattr(to, ACCESS_LIST);
    }
}

#[cfg(test)]
mod tests {
    use super::carried;

    #[test]
    fn labels_and_access_lists_are_carried_and_checks_of_the_old_content_are_not() {
        for name in [
            "user.xdg.tags",
            "system.posix_acl_access",
            "security.selinux",
        ] {
            assert!(carried(name), "{name}");
        }
        for name in [
            "security.capability",
            "security.ima",
            "trusted.x",
            "system.other",
        ] {
            assert!(!carried(name), "{name}");
        }
    }
}
