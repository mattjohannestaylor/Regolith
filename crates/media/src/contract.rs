//! The `media` interface contract (task G0-5; REQ-IMG-1 to REQ-IMG-5, REQ-DRAW-1 to REQ-DRAW-4).
//! A compiling sketch; prose and rationale are in `docs/contributor/interfaces/media.md`.
//!
//! `media` has no workspace dependencies (section 4.2), so everything here is plain data and pure
//! functions: detecting what a file is, planning where an ingested image goes and what it is called,
//! building and resizing image links, pixel operations for the image editor, and the ingest pipeline
//! itself. It reads and writes no files: the application hands it bytes and gets bytes back, and
//! `workspace` does the snapshot, the write and the link rewrite (REQ-WIN-8).
//!
//! What is not here, because it needs a real decoder, renderer or window and so cannot be tested
//! yet: EXIF orientation and location stripping on JPEG, lossy encoders, SVG rendering (REQ-DRAW-1,
//! resvg), the image-editor annotation tools, thumbnail files, and batch application. Those have
//! pending acceptance tests.

/// Raster formats the pipeline decodes (REQ-IMG-1, D38). HEIC is not supported, as in Obsidian.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RasterFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// WebP.
    WebP,
    /// GIF.
    Gif,
    /// TIFF.
    Tiff,
    /// BMP.
    Bmp,
    /// AVIF (decode only, D38).
    Avif,
}

impl RasterFormat {
    /// The file extension without a dot, lowercase.
    pub fn extension(self) -> &'static str {
        match self {
            RasterFormat::Png => "png",
            RasterFormat::Jpeg => "jpg",
            RasterFormat::WebP => "webp",
            RasterFormat::Gif => "gif",
            RasterFormat::Tiff => "tiff",
            RasterFormat::Bmp => "bmp",
            RasterFormat::Avif => "avif",
        }
    }
}

/// What a file is, for choosing a viewer (REQ-DRAW-2 to REQ-DRAW-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// A raster image.
    Raster(RasterFormat),
    /// A plain SVG.
    Svg,
    /// An SVG that embeds a draw.io diagram (REQ-DRAW-2).
    DrawioSvg,
    /// A raw `.drawio` file: a file card with "open externally" (REQ-DRAW-3).
    DrawioRaw,
    /// A PDF.
    Pdf,
    /// Audio: a file card (REQ-DRAW-4).
    Audio,
    /// Video: a file card (REQ-DRAW-4).
    Video,
    /// Anything else: a file card (REQ-DRAW-4).
    Unknown,
}

/// Why a media operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    /// The format is not supported (HEIC, for one).
    Unsupported(String),
    /// The bytes are damaged.
    Decode(String),
    /// Encoding failed.
    Encode(String),
    /// A rectangle lies outside the image or is empty.
    OutOfBounds,
}

/// Decide what a file is. Raster formats and SVG are recognized by content, so a JPEG named
/// `photo.png` is a JPEG `[A]`; audio, video, `.drawio`, PDF and the rest by extension (case
/// ignored). An SVG whose root element carries a `content` attribute that holds a draw.io diagram
/// (`mxfile`, plain or XML-escaped) is `DrawioSvg`; `content` anywhere else, or holding something
/// else, does not count (REQ-DRAW-2 `[U]`). HEIC is `Unknown`.
///
/// Not implemented yet: Gate 1 task B9.
pub fn detect_kind(file_name: &str, bytes: &[u8]) -> MediaKind {
    let _ = (file_name, bytes);
    todo!("B9: media (Gate 1, section 8.5)")
}

// ---- sizes and policy ------------------------------------------------------------------------------

/// The size after the resize step (REQ-IMG-1 step 3): the long edge becomes `max_long_edge`, the
/// aspect ratio is kept, nothing is ever enlarged, and no side drops below 1. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn target_size(width: u32, height: u32, max_long_edge: u32) -> (u32, u32) {
    let _ = (width, height, max_long_edge);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// What an image looks like to the encoder policy (REQ-IMG-1 step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageClass {
    /// Few distinct colors, such as a screenshot: stays lossless.
    Flat,
    /// Many distinct colors, such as a photograph: lossy WebP or JPEG.
    Photo,
}

/// An 8-bit RGBA bitmap, row by row, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Raster {
    /// A raster from pixel data, `None` if the length is not `width * height * 4`.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Raster> {
        if rgba.len() == (width as usize) * (height as usize) * 4 {
            Some(Raster {
                width,
                height,
                rgba,
            })
        } else {
            None
        }
    }

    /// A raster whose pixel at `(x, y)` is `f(x, y)`.
    pub fn from_fn(width: u32, height: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Raster {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&f(x, y));
            }
        }
        Raster {
            width,
            height,
            rgba,
        }
    }

    /// The pixel at `(x, y)`. Panics outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// Flat or photo, by counting distinct colors: at most 1,024 is `Flat` `[A]`. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn classify_image(raster: &Raster) -> ImageClass {
    let _ = raster;
    todo!("B9: media (Gate 1, section 8.5)")
}

// ---- names, places and links -----------------------------------------------------------------------

/// Values for the name template (REQ-IMG-1 step 5).
pub struct NameContext<'a> {
    /// The note the image is pasted into, file name without extension: `{note}`.
    pub note: &'a str,
    /// The original file name without extension, empty for a paste: `{original}`.
    pub original: &'a str,
    /// The final extension without a dot: `{ext}`.
    pub ext: &'a str,
    /// The hash of the content, hex: `{hash8}` is its first eight characters.
    pub hash: &'a str,
    /// A counter for uniqueness: `{n}`.
    pub n: u32,
    /// Formats the current local date for `{date:FORMAT}`; `{date}` calls it with `YYYY-MM-DD`.
    pub format_date: &'a dyn Fn(&str) -> String,
}

/// Expand a name template (REQ-IMG-1 step 5). Variables: `{note}`, `{note-slug}` (lowercase, every
/// run of characters that are not letters or digits becomes one `-`, no leading or trailing `-`),
/// `{date}`, `{date:FORMAT}`, `{n}`, `{hash8}`, `{original}`, `{ext}`. Unknown `{...}` stays as written.
/// Characters a file name cannot hold (`/ \ : * ? " < > |`) in the result become `-` `[A]`. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn expand_name(template: &str, ctx: &NameContext<'_>) -> String {
    let _ = (template, ctx);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Where attachments go (REQ-IMG-1 step 6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoragePolicy {
    /// One vault folder for all attachments.
    VaultFolder(String),
    /// In the note's own folder.
    NextToNote,
    /// In a folder named like the note, inside the note's folder `[A]`.
    PerNoteSubfolder,
    /// In this subfolder of the note's folder.
    NoteSubfolder(String),
}

/// The vault path of an attachment called `file_name` for the note at `note_path` under `policy`
/// (`/`-separated, no leading slash; no empty segment when the folder is the vault root). Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn attachment_path(policy: &StoragePolicy, note_path: &str, file_name: &str) -> String {
    let _ = (policy, note_path, file_name);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Link style, per vault setting (REQ-IMG-1 step 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStyle {
    /// `![[name]]`.
    Wikilink,
    /// `![alt](path)`.
    Markdown,
}

/// The link text for an image (REQ-IMG-1 step 8, REQ-IMG-3, D15). Wikilink: `![[target]]` or
/// `![[target|300]]`. Markdown: `![alt](target)` or `![alt|300](target)`, with spaces in `target`
/// written `%20` `[A]`. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn image_link(style: LinkStyle, target: &str, alt: &str, width: Option<u32>) -> String {
    let _ = (style, target, alt, width);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Set the display width in an existing image link (REQ-IMG-3, drag-resize). A trailing size
/// suffix is replaced; otherwise one is added. A wikilink `![[a.webp|my alt|120]]` keeps its alias.
/// `None` when `link` is not an image link. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn set_link_width(link: &str, width: u32) -> Option<String> {
    let _ = (link, width);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// A stable hash of content as 16 lowercase hex characters (64 bits): the same bytes always give the
/// same text; used for `{hash8}` and for deduplication (REQ-IMG-1 step 7). Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn content_hash(bytes: &[u8]) -> String {
    let _ = bytes;
    todo!("B9: media (Gate 1, section 8.5)")
}

/// The path of an existing attachment with the same hash, to offer reuse instead of a copy
/// (REQ-IMG-1 step 7). `existing` is (path, hash) pairs. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn find_duplicate<'a>(existing: &'a [(String, String)], hash: &str) -> Option<&'a str> {
    let _ = (existing, hash);
    todo!("B9: media (Gate 1, section 8.5)")
}

// ---- the ingest pipeline ----------------------------------------------------------------------------

/// Pipeline settings (REQ-IMG-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestOptions {
    /// Longest side after resizing. Default 2560.
    pub max_long_edge: u32,
    /// Quality for lossy output, 1 to 100. Default 82.
    pub lossy_quality: u8,
    /// Remove location metadata. Default `true`.
    pub strip_location: bool,
}

impl Default for IngestOptions {
    fn default() -> Self {
        IngestOptions {
            max_long_edge: 2560,
            lossy_quality: 82,
            strip_location: true,
        }
    }
}

/// What the pipeline produced (steps 1 to 4, and the hash of step 7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingested {
    /// The kind of the input. SVG passes through unchanged.
    pub kind: MediaKind,
    /// The bytes to store.
    pub bytes: Vec<u8>,
    /// Final width in pixels, 0 for SVG.
    pub width: u32,
    /// Final height in pixels, 0 for SVG.
    pub height: u32,
    /// The format of `bytes`, `None` for SVG.
    pub format: Option<RasterFormat>,
    /// Hash of the original input bytes (see [`content_hash`]), so the same paste is found again.
    pub hash: String,
    /// The image was made smaller.
    pub resized: bool,
    /// Location metadata was removed.
    pub stripped_location: bool,
    /// An EXIF orientation was applied to the pixels.
    pub orientation_applied: bool,
}

/// Run decode, orientation, resize and encode on one input (REQ-IMG-1). Flat images stay lossless
/// (PNG); photographs become lossy WebP or JPEG. SVG is returned byte for byte. Unsupported formats
/// (HEIC) are `Unsupported`; damaged input is `Decode`.
///
/// Not implemented yet: Gate 1 task B9.
pub fn ingest(bytes: &[u8], options: &IngestOptions) -> Result<Ingested, MediaError> {
    let _ = (bytes, options);
    todo!("B9: media (Gate 1, section 8.5)")
}

// ---- batch tools (planning only) ---------------------------------------------------------------------

/// One existing image for a batch run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchItem {
    /// Its vault path.
    pub path: String,
}

/// A batch operation (REQ-IMG-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchOp {
    /// Convert raster images to this format. Other kinds are left alone.
    Convert(RasterFormat),
    /// Re-encode at a lower quality in place; names do not change.
    Compress {
        /// Quality, 1 to 100.
        quality: u8,
    },
}

/// One step of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchStep {
    /// The file.
    pub path: String,
    /// Its new path, `None` when the name does not change. A change means links must be updated
    /// (REQ-IMG-2).
    pub new_path: Option<String>,
}

/// What a batch would do: the dry-run list (REQ-IMG-2).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BatchPlan {
    /// The files that will be rewritten, in input order.
    pub steps: Vec<BatchStep>,
    /// Files left alone, with the reason.
    pub skipped: Vec<(String, String)>,
}

/// Plan a batch: which files change, to what names. Files already in the target format, and
/// non-raster files, are skipped. A new name that is taken (by an existing file or by an earlier
/// step) gets `-1`, `-2`, and so on before the extension `[A]`. Extensions are lowercase. `existing`
/// lists every path in the vault, so collisions are found. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn plan_batch(items: &[BatchItem], existing: &[String], op: &BatchOp) -> BatchPlan {
    let _ = (items, existing, op);
    todo!("B9: media (Gate 1, section 8.5)")
}

// ---- image editor pixel operations (REQ-IMG-4) ---------------------------------------------------

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub x: u32,
    /// Top.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// A flip axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Mirror left to right.
    Horizontal,
    /// Mirror top to bottom.
    Vertical,
}

/// Cut out a rectangle. `OutOfBounds` if it is empty or leaves the image. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn crop(raster: &Raster, rect: Rect) -> Result<Raster, MediaError> {
    let _ = (raster, rect);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Rotate clockwise by `quarter_turns` times 90 degrees (any number; it wraps at 4). Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn rotate90(raster: &Raster, quarter_turns: u32) -> Raster {
    let _ = (raster, quarter_turns);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Mirror the image. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn flip(raster: &Raster, axis: Axis) -> Raster {
    let _ = (raster, axis);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// Scale to exactly `width` by `height` (at least 1 each). The filter is the implementation's
/// choice; a solid-color image stays solid. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn resize(raster: &Raster, width: u32, height: u32) -> Raster {
    let _ = (raster, width, height);
    todo!("B9: media (Gate 1, section 8.5)")
}

/// The largest centered rectangle of a `ratio_w : ratio_h` aspect inside `width` by `height`
/// (fixed-aspect crop). Sides are rounded down; ties favor the left and top. Pure.
///
/// Not implemented yet: Gate 1 task B9.
pub fn fixed_aspect_rect(width: u32, height: u32, ratio_w: u32, ratio_h: u32) -> Rect {
    let _ = (width, height, ratio_w, ratio_h);
    todo!("B9: media (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_lowercase_without_a_dot() {
        assert_eq!(RasterFormat::Jpeg.extension(), "jpg");
        assert_eq!(RasterFormat::WebP.extension(), "webp");
    }

    #[test]
    fn a_raster_checks_its_length_and_finds_pixels() {
        assert!(Raster::new(2, 2, vec![0; 15]).is_none());
        let r = Raster::from_fn(2, 1, |x, _| [x as u8, 0, 0, 255]);
        assert_eq!(r.pixel(1, 0), [1, 0, 0, 255]);
        assert_eq!(Raster::new(2, 1, r.rgba.clone()), Some(r));
    }

    #[test]
    fn ingest_defaults_follow_the_spec() {
        let o = IngestOptions::default();
        assert_eq!((o.max_long_edge, o.strip_location), (2560, true));
    }
}
