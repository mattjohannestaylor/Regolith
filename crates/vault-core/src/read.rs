//! Reading a vault file that somebody else may have made (D360).

use std::io::{Error, ErrorKind, Read, Result};
use std::path::Path;

/// The largest attachment that is read into memory whole.
pub const MAX_ATTACHMENT_BYTES: u64 = 1024 * 1024 * 1024;

/// Read a file whole, refusing anything that is not an ordinary file or is larger than `max`. A vault
/// entry can be a link to a device or a pipe, which would otherwise fill the memory or never return.
pub fn read_regular(path: &Path, max: u64) -> Result<Vec<u8>> {
    let check = |meta: &std::fs::Metadata| {
        if !meta.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "not an ordinary file"));
        }
        if meta.len() > max {
            return Err(Error::new(
                ErrorKind::FileTooLarge,
                format!("larger than {} MB", max / (1024 * 1024)),
            ));
        }
        Ok(meta.len())
    };
    // Before opening too: opening a pipe waits for its other end.
    check(&std::fs::metadata(path)?)?;
    let file = std::fs::File::open(path)?;
    let len = check(&file.metadata()?)?;
    let mut bytes = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::new(ErrorKind::FileTooLarge, "the file is growing"));
    }
    Ok(bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    #[test]
    fn devices_folders_and_oversized_files_are_refused() {
        let dir = TempDir::new("read_regular").expect("temp dir");
        dir.write("a.txt", b"hello").expect("write");
        let at = |name: &str| dir.path().join(name);
        std::os::unix::fs::symlink("/dev/zero", at("zero.png")).expect("link");
        std::os::unix::fs::symlink("a.txt", at("link.txt")).expect("link");
        assert_eq!(read_regular(&at("a.txt"), 5).expect("read"), b"hello");
        assert_eq!(read_regular(&at("link.txt"), 5).expect("read"), b"hello");
        assert!(read_regular(&at("a.txt"), 4).is_err());
        assert!(read_regular(&at("zero.png"), 1000).is_err());
        assert!(read_regular(dir.path(), 1000).is_err());
    }
}
