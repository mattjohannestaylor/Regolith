//! The slow half of a save, done ahead of it (D360, U62).
//!
//! Writing a file and flushing it to the disk can take a second on a busy disk, and the window
//! stands still for as long. A [`Stager`] does that part on another thread, into the temporary
//! file the save would have made itself. The save then takes the finished file instead of writing
//! one, and only when the bytes are the same; every check a save makes stays in the save.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::contract::{FileSystem, VaultError};
use crate::vault_impl::io_err;

/// Where a save's temporary file goes. It can be sent to another thread.
pub struct Stager {
    fs: Arc<dyn FileSystem>,
    dir: PathBuf,
    stem: String,
    /// The file that is there now, if there is one.
    over: Option<PathBuf>,
}

impl Stager {
    pub(crate) fn new(
        fs: Arc<dyn FileSystem>,
        dir: PathBuf,
        stem: String,
        over: Option<PathBuf>,
    ) -> Self {
        Stager {
            fs,
            dir,
            stem,
            over,
        }
    }

    /// Write `bytes` and flush them to the disk. The target is not touched.
    pub fn write(self, bytes: Vec<u8>) -> Result<Staged, VaultError> {
        let temp = self
            .fs
            .create_temp_file(&self.dir, &self.stem)
            .map_err(io_err)?;
        let staged = Staged {
            fs: self.fs,
            dir: self.dir,
            stem: self.stem,
            bytes,
            temp: Some(temp),
        };
        if let Some(temp) = &staged.temp {
            if let Some(over) = &self.over {
                staged.fs.inherit(over, temp);
            }
            staged
                .fs
                .write_all(temp, &staged.bytes)
                .and_then(|()| staged.fs.sync_file(temp))
                .map_err(io_err)?;
        }
        Ok(staged)
    }
}

/// A finished temporary file. It is removed again when no save takes it.
pub struct Staged {
    fs: Arc<dyn FileSystem>,
    dir: PathBuf,
    stem: String,
    bytes: Vec<u8>,
    temp: Option<PathBuf>,
}

impl Staged {
    pub(crate) fn is_for(&self, dir: &Path, stem: &str) -> bool {
        self.dir == dir && self.stem == stem
    }

    pub(crate) fn same_file(&self, other: &Staged) -> bool {
        self.is_for(&other.dir, &other.stem)
    }

    /// The finished file, when it holds exactly `bytes`.
    pub(crate) fn take(mut self, bytes: &[u8]) -> Option<PathBuf> {
        if self.bytes == bytes {
            self.temp.take()
        } else {
            None
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(temp) = self.temp.take() {
            let _ = self.fs.remove_file(&temp);
        }
    }
}
