//! The thumbnail cache (REQ-IMG-5, REQ-VIS-7 b): small copies of vault images under
//! `.regolith/cache/`, named by the content hash of the source. A changed image has a new hash and so
//! a new thumbnail; the old one is never served for it. Thumbnails are stored as PNG whatever the
//! source format: PNG, JPEG, JPEG XL and WebP decode into a raster, and anything else fails with
//! nothing written.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::contract::{MediaError, MediaKind, Raster, content_hash, resize, target_size};
use crate::{jxl, ops, photo::decode_jpeg_raster, png};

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

/// The leading path segment of every thumbnail entry. Entries are self-describing PNGs named by
/// content hash, so a format change orphans the old generation by moving to a new segment rather
/// than changing what a file means (bump this then, not the hash).
pub const THUMBNAIL_FORMAT_SEGMENT: &str = "thumb-v1";

/// The cache path, relative to the vault root, of the thumbnail of a source with this content hash
/// and a long edge of `max_side`:
/// `.regolith/cache/thumbnails/thumb-v1/<max_side>/<first two>/<hash>.png`.
pub fn thumbnail_rel_path(source_hash: &str, max_side: u32) -> String {
    let shard = source_hash.get(..2).unwrap_or("00");
    format!("{THUMBNAIL_DIR}/{THUMBNAIL_FORMAT_SEGMENT}/{max_side}/{shard}/{source_hash}.png")
}

/// Why a thumbnail could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbnailError {
    /// The source could not be read as an image.
    Media(MediaError),
    /// The cache could not be written.
    Io(String),
}

/// Decode one source image for a thumbnail, dispatching on content magic: PNG, JPEG (with its EXIF
/// orientation applied, never raw), JPEG XL and WebP. SVG, GIF, BMP, AVIF and TIFF have no decoder
/// here and are `Unsupported`. A source whose header already declares more pixels than the PNG
/// decoder's ceiling (`png::MAX_PIXELS`) is refused before any decoder runs, for the formats
/// whose headers can be read without decoding; the rest fall through to their decoder's behaviour.
fn decode_thumbnail(bytes: &[u8]) -> Result<Raster, MediaError> {
    if let MediaKind::Raster(format) = ops::detect("", bytes)
        && let Some((width, height)) = ops::header_size(format, bytes)
        && u64::from(width) * u64::from(height) > png::MAX_PIXELS
    {
        return Err(MediaError::Decode(format!(
            "image dimensions {width}x{height} exceed the thumbnail pixel budget"
        )));
    }
    if jxl::is_jxl(bytes) {
        jxl::decode_jpegxl(bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png::decode(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg_raster(bytes)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        crate::batch::decode_webp(bytes)
    } else {
        Err(MediaError::Unsupported(
            "thumbnails are made only from PNG, JPEG, WebP and JPEG XL images".into(),
        ))
    }
}

/// A counter so that two producers writing the same key never share a temporary file name (the
/// extract cache's sequenced temp, `crates/extract/src/queue.rs`).
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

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
    /// cache if it is there, otherwise decoded (PNG, JPEG, JPEG XL or WebP), resized, encoded as
    /// PNG and stored. The file is written whole under a unique temporary name in the same folder
    /// and renamed into place, so a concurrent producer of the same key cannot share the temp.
    pub fn get_or_create(&self, source: &[u8], max_side: u32) -> Result<PathBuf, ThumbnailError> {
        let path = self.path_for(source, max_side);
        if path.is_file() {
            return Ok(path);
        }
        let raster = decode_thumbnail(source).map_err(ThumbnailError::Media)?;
        self.store(&path, &raster, max_side)
    }

    /// The thumbnail at `max_side` of an already-decoded `raster` whose source bytes hash to
    /// `source_hash`: from the cache if it is there, otherwise resized, encoded as PNG and stored
    /// under the same scheme as [`ThumbnailCache::get_or_create`]. For sources this crate cannot
    /// decode from bytes — a PDF's first page, rendered by the caller at thumbnail size.
    pub fn get_or_create_raster(
        &self,
        source_hash: &str,
        raster: &Raster,
        max_side: u32,
    ) -> Result<PathBuf, ThumbnailError> {
        let path = self.root.join(thumbnail_rel_path(source_hash, max_side));
        if path.is_file() {
            return Ok(path);
        }
        self.store(&path, raster, max_side)
    }

    /// Resize `raster` to a long edge of at most `max_side` (never enlarged), encode it as PNG and
    /// store it at `path` atomically.
    fn store(
        &self,
        path: &Path,
        raster: &Raster,
        max_side: u32,
    ) -> Result<PathBuf, ThumbnailError> {
        let (w, h) = target_size(raster.width, raster.height, max_side);
        let bytes = if (w, h) == (raster.width, raster.height) {
            png::encode(raster)
        } else {
            png::encode(&resize(raster, w, h))
        };
        let io_err = |e: io::Error| ThumbnailError::Io(e.to_string());
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(io_err)?;
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("thumb");
        let tmp = dir.join(format!(".{stem}.{n}.tmp"));
        fs::write(&tmp, &bytes).map_err(io_err)?;
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(io_err(e));
        }
        Ok(path.to_path_buf())
    }

    /// Evict oldest cache files until the nested cache tree is within `max_bytes`, oldest mtime
    /// first. `0` means unbounded. Best-effort, like the extract cache's cap prune: an unreadable
    /// folder or a failed removal is tolerated (a missing entry is simply made again). Runs once
    /// when the cache is constructed at vault open in production wiring, never per thumbnail.
    pub fn prune_to_cap(&self, max_bytes: u64) {
        if max_bytes == 0 || self.root.as_os_str().is_empty() {
            return;
        }
        let base = self.root.join(THUMBNAIL_DIR);
        fn collect(dir: &Path, out: &mut Vec<(SystemTime, u64, PathBuf)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                // `file_type` does not follow symlinks: a link planted in the cache must not
                // lead the walk outside it, deleting somebody else's files (as in `prune`).
                if file_type.is_dir() {
                    collect(&path, out);
                } else if file_type.is_file()
                    && let Ok(meta) = entry.metadata()
                {
                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    out.push((modified, meta.len(), path));
                }
            }
        }
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        collect(&base, &mut files);
        let mut remaining: u64 = files
            .iter()
            .map(|f| f.1)
            .fold(0u64, |acc, size| acc.saturating_add(size));
        if remaining <= max_bytes {
            return;
        }
        files.sort_by_key(|f| f.0);
        for (_, size, path) in files {
            if remaining <= max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                remaining = remaining.saturating_sub(size);
            }
        }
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
