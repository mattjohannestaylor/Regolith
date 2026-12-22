//! The production backends of the extract queue (Media-8): pdf-core reads PDFs, media
//! decodes images, the vault folder itself is the file source, and `ocrs` is the engine
//! when its models load.
//!
//! Every backend here is a leaf function over bytes. None of them may call back into the
//! session, the index or the `FsSource`: the extract worker thread holds the extractor
//! lock while a job runs, and a callback would deadlock on that non-reentrant mutex.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use regolith_markdown_extract::{
    Backends, ExtractError, ExtractOptions, Extractor, FileSource, ImageDecoder, OcrEngine,
    OcrImage, OcrsEngine, PdfReader, SourceKind, new_extractor,
};
use regolith_markdown_media::{
    Raster, decode_jpeg_raster, decode_jpegxl, decode_png, is_jxl, stays_inside,
};
use regolith_markdown_pdf_core::{PdfBackend, PdfDocument, PdfiumBackend};
use regolith_markdown_vault_core::{MAX_ATTACHMENT_BYTES, VaultPath, read_regular};

use crate::contract::ExtractSettings;

/// Reads vault files straight from the folder, mirroring `FsSource::read`. It never goes
/// through a `Vault` or `Session` handle: there is none to be had from inside the index,
/// and a callback would deadlock on the extractor lock (see the module doc).
struct RootFileSource {
    root: PathBuf,
}

impl FileSource for RootFileSource {
    fn read(&self, path: &VaultPath) -> Result<Vec<u8>, ExtractError> {
        read_regular(&self.root.join(path.as_str()), MAX_ATTACHMENT_BYTES)
            .map_err(|e| ExtractError::Io(format!("{}: {e}", path.as_str())))
    }
}

/// pdf-core's PDFium backend behind the extract `PdfReader` trait. There is no hayro
/// fallback: hayro cannot produce a text layer, and a missing PDFium library is a per-file
/// `Unsupported`, never a silently different backend (D159).
struct PdfReaderAdapter {
    backend: Option<Arc<dyn PdfBackend>>,
    /// The backend's name for the cache key; a fixed label when there is no backend, so
    /// entries from a library-less period never collide with real ones.
    label: String,
}

impl PdfReaderAdapter {
    fn new() -> PdfReaderAdapter {
        match PdfiumBackend::new() {
            Ok(backend) => {
                let backend: Arc<dyn PdfBackend> = Arc::new(backend);
                let label = backend.name();
                PdfReaderAdapter {
                    backend: Some(backend),
                    label,
                }
            }
            Err(_) => PdfReaderAdapter {
                backend: None,
                label: "pdfium-unavailable".to_string(),
            },
        }
    }

    /// Open one document for one call: a `PdfDocument` is only `Send`, not `Sync`, so the
    /// adapter holds the backend and opens fresh, the shape hayro uses per page.
    fn open(&self, pdf: &[u8]) -> Result<Box<dyn PdfDocument>, ExtractError> {
        let Some(backend) = &self.backend else {
            return Err(ExtractError::Unsupported(
                "the PDF library is not available".to_string(),
            ));
        };
        backend
            .open(pdf, None)
            .map_err(|e| ExtractError::Unsupported(format!("{e:?}")))
    }
}

impl PdfReader for PdfReaderAdapter {
    fn name(&self) -> String {
        self.label.clone()
    }

    fn text_layer(&self, pdf: &[u8]) -> Result<Vec<String>, ExtractError> {
        let doc = self.open(pdf)?;
        let mut pages = Vec::with_capacity(doc.page_count());
        for page in 0..doc.page_count() as u32 {
            let runs = doc
                .text_layer(page)
                .map_err(|e| ExtractError::Unsupported(format!("{e:?}")))?;
            pages.push(
                runs.iter()
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        Ok(pages)
    }

    fn render_page(&self, pdf: &[u8], page: usize, dpi: u32) -> Result<OcrImage, ExtractError> {
        let page = u32::try_from(page)
            .map_err(|_| ExtractError::Unsupported("no such page".to_string()))?;
        let doc = self.open(pdf)?;
        // pdf-core renders at a zoom where 1.0 is 72 dpi.
        let image = doc
            .render(page, dpi as f32 / 72.0)
            .map_err(|e| ExtractError::Unsupported(format!("{e:?}")))?;
        Ok(gray_from_rgba(&image.rgba, image.width, image.height))
    }
}

/// RGBA to grayscale with the Rec. 601 weights the live OCR path uses (`window/media.rs`):
/// `(77R + 150G + 29B) / 256`, alpha ignored (PDFium renders on opaque white).
fn gray_from_rgba(rgba: &[u8], width: u32, height: u32) -> OcrImage {
    let mut gray = Vec::with_capacity(rgba.len() / 4);
    for px in rgba.as_chunks::<4>().0 {
        gray.push(
            ((u32::from(px[0]) * 77 + u32::from(px[1]) * 150 + u32::from(px[2]) * 29) / 256) as u8,
        );
    }
    OcrImage {
        width,
        height,
        gray,
    }
}

fn gray_from_raster(raster: &Raster) -> OcrImage {
    gray_from_rgba(&raster.rgba, raster.width, raster.height)
}

/// Media's decoders behind the extract `ImageDecoder` trait, dispatched on content magic:
/// JPEG XL, PNG, then JPEG. Media has no WebP, GIF, BMP or AVIF raster decoder and SVG is
/// out of scope for this slice, so those are `Unsupported` per file (Media-8 decision 6).
struct ImageDecoderAdapter;

impl ImageDecoder for ImageDecoderAdapter {
    fn decode(&self, bytes: &[u8]) -> Result<OcrImage, ExtractError> {
        let raster = if is_jxl(bytes) {
            decode_jpegxl(bytes)
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            decode_png(bytes)
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            decode_jpeg_raster(bytes)
        } else {
            return Err(ExtractError::Unsupported(
                "the image format is not supported for extraction".to_string(),
            ));
        };
        let raster = raster.map_err(|e| ExtractError::Unsupported(format!("{e:?}")))?;
        Ok(gray_from_raster(&raster))
    }
}

/// The engine stand-in when OCR is enabled but its models are not loaded. `build_extractor`
/// also forces OCR off in that case, so this is unreachable in practice; it exists because
/// `Backends::ocr` cannot be empty, and its name never collides with a real engine's.
struct UnavailableOcr;

impl OcrEngine for UnavailableOcr {
    fn name(&self) -> String {
        "unavailable".to_string()
    }

    fn languages(&self) -> Vec<String> {
        Vec::new()
    }

    fn recognize(&self, _image: &OcrImage, _languages: &[String]) -> Result<String, ExtractError> {
        Err(ExtractError::Engine(
            "OCR models are not loaded".to_string(),
        ))
    }
}

/// The extract kind of a vault path, by extension (case-insensitive): PDFs and the raster
/// formats the image adapter decodes. Everything else — WebP, GIF, BMP, AVIF and SVG
/// included — is not enqueued at all; the index still asks, and gets `Ok(None)` without
/// any work being queued.
pub(crate) fn source_kind(path: &str) -> Option<SourceKind> {
    let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "pdf" => Some(SourceKind::Pdf),
        "png" | "jpg" | "jpeg" | "jxl" => Some(SourceKind::Image),
        _ => None,
    }
}

/// Build the production extractor for one vault: the queue over the real backends, with
/// its cache in `cache_dir`. OCR loads only when the settings enable it and both model
/// paths are present; a failed load substitutes [`UnavailableOcr`] and forces OCR off,
/// so PDF text layers keep working on a model-less install. `None` only if the queue
/// itself refuses construction, which it does not today.
pub fn build_extractor(
    root: &Path,
    cache_dir: &Path,
    settings: &ExtractSettings,
) -> Option<Box<dyn Extractor>> {
    let pdf = PdfReaderAdapter::new();
    let mut ocr_enabled = settings.ocr_enabled;
    let mut languages = settings.languages.clone();
    let ocr: Arc<dyn OcrEngine> = match (&settings.detection_model, &settings.recognition_model) {
        (Some(det), Some(rec)) if settings.ocr_enabled => match OcrsEngine::load(det, rec) {
            Ok(engine) => {
                if languages.is_empty() {
                    languages = engine.languages();
                }
                Arc::new(engine) as Arc<dyn OcrEngine>
            }
            Err(_) => {
                ocr_enabled = false;
                Arc::new(UnavailableOcr) as Arc<dyn OcrEngine>
            }
        },
        _ => Arc::new(UnavailableOcr) as Arc<dyn OcrEngine>,
    };
    // A cache folder that is a link would send the size prune into somebody else's files (D360): in the vault no part
    // of its path may be one, and in the state folder, which the person's own links may lead to, not the folder itself.
    // Without a folder the queue keeps its results in memory.
    let base = if cache_dir.starts_with(root) {
        root
    } else {
        cache_dir.parent().unwrap_or(cache_dir)
    };
    let options = ExtractOptions {
        ocr_enabled,
        languages,
        concurrency: 1,
        cache_dir: stays_inside(base, cache_dir).then(|| cache_dir.to_path_buf()),
        render_dpi: 200,
        cache_max_bytes: settings.cache_max_bytes,
    };
    let backends = Backends {
        ocr,
        pdf: Arc::new(pdf),
        images: Arc::new(ImageDecoderAdapter),
        files: Arc::new(RootFileSource {
            root: root.to_path_buf(),
        }),
    };
    new_extractor(options, backends).ok()
}
