//! The hayro backend (D7): pure-Rust PDF rendering. Compiled with the `hayro` feature. Written against
//! the published API of hayro 0.6 (`Pdf`, `render`, `RenderSettings`, `RenderCache`), not compiled.
//!
//! What it does: open, page count and sizes, rendering at any zoom on an opaque white page. What it
//! does not do `[A]`: hayro renders; it has no text layer, outline or link extraction, so
//! `text_layer` answers `Unsupported`, and `outline` and `links` are empty. Search, selection and
//! outline need another source. Passwords (REQ-PDF-1): an encrypted file with no password answers
//! `PasswordRequired`; a password that does not open it answers `WrongPassword`. A password given for a file that
//! is not encrypted is ignored.

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings, render};

use crate::contract::{
    OutlineItem, PageImage, PageLink, PdfBackend, PdfDocument, PdfError, TextRun,
};

/// The backend's name and the pinned release, part of any cache key.
const BACKEND_NAME: &str = "hayro 0.6";

/// hayro addresses pixels with 16 bits, so a page cannot be rendered larger than this on a side.
const MAX_SIDE: f32 = 65_535.0;

/// Renders PDFs with hayro.
#[derive(Clone, Copy, Debug, Default)]
pub struct HayroBackend;

struct HayroDocument {
    data: Arc<Vec<u8>>,
    /// The password the file was opened with, if any. Parsing again for each page needs it too.
    password: Option<String>,
    sizes: Vec<(f32, f32)>,
}

/// Run `f`; if the renderer panics on a damaged file, answer `Damaged` instead of taking the app down.
fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, PdfError>) -> Result<T, PdfError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(PdfError::Damaged(format!(
            "the renderer failed while {what}"
        )))
    })
}

/// Parse the file, with the password if one was given. A failure that is about encryption is a missing password
/// when none was given (`PasswordRequired`) and a wrong one when it was (`WrongPassword`).
fn parse(data: &Arc<Vec<u8>>, password: Option<&str>) -> Result<Pdf, PdfError> {
    let parsed = match password {
        Some(pw) => Pdf::new_with_password(data.clone(), pw),
        None => Pdf::new(data.clone()),
    };
    parsed.map_err(|e| open_error(&format!("{e:?}"), password.is_some()))
}

fn open_error(detail: &str, password_given: bool) -> PdfError {
    let lower = detail.to_lowercase();
    if lower.contains("decrypt") || lower.contains("password") || lower.contains("encrypt") {
        if password_given {
            PdfError::WrongPassword
        } else {
            PdfError::PasswordRequired
        }
    } else {
        PdfError::Damaged(detail.to_string())
    }
}

impl PdfBackend for HayroBackend {
    fn name(&self) -> String {
        BACKEND_NAME.to_string()
    }

    fn open(&self, bytes: &[u8], password: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError> {
        let data = Arc::new(bytes.to_vec());
        let sizes = guarded("opening the file", || {
            let pdf = parse(&data, password)?;
            Ok(pdf
                .pages()
                .iter()
                .map(|page| page.render_dimensions())
                .collect::<Vec<(f32, f32)>>())
        })?;
        Ok(Box::new(HayroDocument {
            data,
            password: password.map(str::to_string),
            sizes,
        }))
    }
}

impl PdfDocument for HayroDocument {
    fn page_count(&self) -> usize {
        self.sizes.len()
    }

    fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        self.sizes.get(page as usize).copied()
    }

    fn render(&self, page: u32, zoom: f32) -> Result<PageImage, PdfError> {
        let (w, h) = self
            .page_size(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        if !(zoom.is_finite() && zoom > 0.0) {
            return Err(PdfError::Unsupported(
                "a zoom that is not a positive number".to_string(),
            ));
        }
        if w * zoom > MAX_SIDE || h * zoom > MAX_SIDE {
            return Err(PdfError::Unsupported(
                "a page this large at this zoom".to_string(),
            ));
        }
        // The document is parsed again for each page: `Pdf` is not known to be `Send`, and this
        // keeps `PdfDocument: Send` true. Parsing is small next to rendering `[A]`.
        guarded("drawing the page", || {
            let pdf = parse(&self.data, self.password.as_deref())?;
            let pages = pdf.pages();
            let target = pages
                .get(page as usize)
                .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
            let cache = RenderCache::new();
            let settings = RenderSettings {
                x_scale: zoom,
                y_scale: zoom,
                bg_color: WHITE,
                ..Default::default()
            };
            let pixmap = render(target, &cache, &InterpreterSettings::default(), &settings);
            Ok(PageImage {
                width: u32::from(pixmap.width()),
                height: u32::from(pixmap.height()),
                // The page is drawn on an opaque base, so premultiplied and straight alpha are the same.
                rgba: pixmap.data_as_u8_slice().to_vec(),
            })
        })
    }

    fn text_layer(&self, _page: u32) -> Result<Vec<TextRun>, PdfError> {
        Err(PdfError::Unsupported(
            "selecting and searching text".to_string(),
        ))
    }

    fn outline(&self) -> Vec<OutlineItem> {
        Vec::new()
    }

    fn links(&self, _page: u32) -> Vec<PageLink> {
        Vec::new()
    }
}
