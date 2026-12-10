//! The thumbnail cache (REQ-IMG-5, REQ-VIS-7 b): small copies of vault images under
//! `.regolith/cache/`, named by the content hash of the source. A changed image has a new hash and so
//! a new thumbnail; the old one is never served for it. Thumbnails are PNG until the codecs exist.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::contract::{MediaError, Raster, content_hash, resize, target_size};
use crate::png;

/// Encode a raster as PNG (lossless; filtered and compressed, D53).
pub fn encode_png(raster: &Raster) -> Vec<u8> {
    png::encode(raster)
}

/// Decode a PNG of any colour type and bit depth except interlaced images.
pub fn decode_png(bytes: &[u8]) -> Result<Raster, MediaError> {
    png::decode(bytes)
}

/// Where thumbnails live, relative to the vault root.
pub const THUMBNAIL_DIR: &str = ".regolith/cache/thumbnails";

/// The cache path, relative to the vault root, of the thumbnail of a source with this content hash
/// and a long edge of `max_side`: `.regolith/cache/thumbnails/<max_side>/<first two>/<hash>.png`.
pub fn thumbnail_rel_path(source_hash: &str, max_side: u32) -> String {
    let shard = source_hash.get(..2).unwrap_or("00");
    format!("{THUMBNAIL_DIR}/{max_side}/{shard}/{source_hash}.png")
}

/// Why a thumbnail could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbnailError {
    /// The source could not be read as an image.
    Media(MediaError),
    /// The cache could not be written.
    Io(String),
}

/// A thumbnail cache for one vault.
#[derive(Clone, Debug)]
pub struct ThumbnailCache {
    root: PathBuf,
}

impl ThumbnailCache {
    /// A cache under `vault_root`.
    pub fn new(vault_root: &Path) -> ThumbnailCache {
        ThumbnailCache {
            root: vault_root.to_path_buf(),
        }
    }

    /// Where the thumbnail of `source` would be.
    pub fn path_for(&self, source: &[u8], max_side: u32) -> PathBuf {
        self.root
            .join(thumbnail_rel_path(&content_hash(source), max_side))
    }

    /// The thumbnail of `source` with a long edge of at most `max_side` (never enlarged): from the
    /// cache if it is there, otherwise made and stored. The file is written whole under a temporary
    /// name and renamed into place.
    pub fn get_or_create(&self, source: &[u8], max_side: u32) -> Result<PathBuf, ThumbnailError> {
        let path = self.path_for(source, max_side);
        if path.is_file() {
            return Ok(path);
        }
        let raster = png::decode(source).map_err(ThumbnailError::Media)?;
        let (w, h) = target_size(raster.width, raster.height, max_side);
        let small = if (w, h) == (raster.width, raster.height) {
            raster
        } else {
            resize(&raster, w, h)
        };
        let bytes = png::encode(&small);
        let io_err = |e: io::Error| ThumbnailError::Io(e.to_string());
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io_err)?;
        }
        let tmp = path.with_extension("png.tmp");
        fs::write(&tmp, &bytes).map_err(io_err)?;
        fs::rename(&tmp, &path).map_err(io_err)?;
        Ok(path)
    }

    /// Delete thumbnails whose source hash is not in `live`. Returns how many files went. The cache is
    /// derived data, so this never touches anything outside it.
    pub fn prune(&self, live: &BTreeSet<String>) -> io::Result<usize> {
        let base = self.root.join(THUMBNAIL_DIR);
        let mut removed = 0usize;
        fn walk(dir: &Path, live: &BTreeSet<String>, removed: &mut usize) -> io::Result<()> {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                // `file_type` does not follow symlinks: a link planted in the cache must not
                // lead the walk outside it, deleting somebody else's files.
                if entry.file_type()?.is_dir() {
                    walk(&path, live, removed)?;
                } else if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                    && !live.contains(stem)
                {
                    fs::remove_file(&path)?;
                    *removed += 1;
                }
            }
            Ok(())
        }
        if base.is_dir() {
            walk(&base, live, &mut removed)?;
        }
        Ok(removed)
    }
}
