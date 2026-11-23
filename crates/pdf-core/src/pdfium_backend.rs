//! The PDFium backend (D120, REQ-PDF-2): the PDF engine inside Chrome, through the `pdfium-render` crate.
//!
//! PDFium draws pages and also gives what hayro cannot: the text of a page with its position, the outline, the links
//! and password-protected files. The library itself (`libpdfium.so` on Linux) is not part of the crate and is loaded
//! when the backend is created, from the first of these that works:
//!
//! 1. the file named by the environment variable `REGOLITH_PDFIUM`;
//! 2. the folder the program is in;
//! 3. the current folder;
//! 4. the system's library folders.
//!
//! When none of them works, [`PdfiumBackend::new`] says why and the program uses the hayro backend instead.
//!
//! Pages are numbered from 0 here, as everywhere in this crate's documents. Rectangles come out with the origin at
//! the top left, in points, as the contract says; PDFium's own origin is the bottom left.

use std::path::PathBuf;
use std::sync::OnceLock;

use pdfium_render::prelude::{
    PdfBookmark, PdfColor, PdfPageRenderRotation, PdfRect, PdfRenderConfig, Pdfium, PdfiumError,
    PdfiumInternalError,
};

use crate::contract::{
    OutlineItem, PageImage, PageLink, PdfBackend, PdfDocument, PdfError, RectF, TextRun,
};

/// The deepest outline level that is read, so a damaged file with a loop in its outline cannot run for ever.
const MAX_OUTLINE_DEPTH: u8 = 16;

/// The loaded library, or the reason it could not be loaded. The library is loaded once for the whole program.
static LIBRARY: OnceLock<Result<Pdfium, String>> = OnceLock::new();

fn library_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(path) = std::env::var_os("REGOLITH_PDFIUM") {
        out.push(PathBuf::from(path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(Pdfium::pdfium_platform_library_name_at_path(dir));
    }
    out.push(Pdfium::pdfium_platform_library_name_at_path("./"));
    out
}

fn load_library() -> Result<Pdfium, String> {
    let mut tried = Vec::new();
    for candidate in library_candidates() {
        match Pdfium::bind_to_library(&candidate) {
            Ok(bindings) => return Ok(Pdfium::new(bindings)),
            Err(error) => tried.push(format!("{}: {error}", candidate.display())),
        }
    }
    match Pdfium::bind_to_system_library() {
        Ok(bindings) => Ok(Pdfium::new(bindings)),
        Err(error) => {
            tried.push(format!("the system's libraries: {error}"));
            Err(format!(
                "the PDFium library was not found ({})",
                tried.join("; ")
            ))
        }
    }
}

fn library() -> Result<&'static Pdfium, PdfError> {
    match LIBRARY.get_or_init(load_library) {
        Ok(pdfium) => Ok(pdfium),
        Err(reason) => Err(PdfError::Unsupported(reason.clone())),
    }
}

/// The PDFium backend. Create it with [`PdfiumBackend::new`], which loads the library.
pub struct PdfiumBackend;

impl PdfiumBackend {
    /// Loads the PDFium library. `Err` carries the reason it could not be loaded, for the log and for the person.
    pub fn new() -> Result<Self, String> {
        match LIBRARY.get_or_init(load_library) {
            Ok(_) => Ok(PdfiumBackend),
            Err(reason) => Err(reason.clone()),
        }
    }
}

/// What a PDFium error means to the contract: a password is asked for when there was none, and was wrong when there
/// was one.
pub(crate) fn map_error(error: &PdfiumError, had_password: bool) -> PdfError {
    match error {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            if had_password {
                PdfError::WrongPassword
            } else {
                PdfError::PasswordRequired
            }
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
            PdfError::Unsupported("the security handler of this file is not supported".to_string())
        }
        other => PdfError::Damaged(other.to_string()),
    }
}

fn damaged(error: PdfiumError) -> PdfError {
    PdfError::Damaged(error.to_string())
}

/// A PDFium rectangle (bottom-left origin) as a contract rectangle (top-left origin), in points.
pub(crate) fn to_rect(rect: PdfRect, page_height: f32) -> RectF {
    let left = rect.left().value;
    let right = rect.right().value;
    let top = rect.top().value;
    let bottom = rect.bottom().value;
    RectF {
        x: left.min(right),
        y: page_height - top.max(bottom),
        width: (right - left).abs(),
        height: (top - bottom).abs(),
    }
}

impl PdfBackend for PdfiumBackend {
    fn name(&self) -> String {
        "pdfium".to_string()
    }

    fn open(&self, bytes: &[u8], password: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError> {
        let pdfium = library()?;
        let document = pdfium
            .load_pdf_from_byte_vec(bytes.to_vec(), password)
            .map_err(|error| map_error(&error, password.is_some()))?;
        let count = document.pages().len();
        let mut sizes = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for index in 0..count {
            let rect = document.pages().page_size(index).map_err(damaged)?;
            sizes.push((rect.width().value, rect.height().value));
        }
        Ok(Box::new(PdfiumDocument { document, sizes }))
    }
}

struct PdfiumDocument {
    document: pdfium_render::prelude::PdfDocument<'static>,
    /// Page sizes in points, at 100 %.
    sizes: Vec<(f32, f32)>,
}

impl PdfiumDocument {
    /// PDFium's index of a 0-based page, with the page's size in points, when the page exists.
    fn locate(&self, page: u32) -> Option<(i32, f32, f32)> {
        let index = i32::try_from(page).ok()?;
        let (width, height) = *self.sizes.get(usize::try_from(page).ok()?)?;
        Some((index, width, height))
    }
}

/// The 0-based page a bookmark points at, by its destination or by a go-to action.
fn bookmark_page(bookmark: &PdfBookmark<'_>) -> Option<u32> {
    if let Some(index) = bookmark
        .destination()
        .and_then(|destination| destination.page_index().ok())
    {
        return u32::try_from(index).ok();
    }
    let action = bookmark.action()?;
    let local = action.as_local_destination_action()?;
    let destination = local.destination().ok()?;
    u32::try_from(destination.page_index().ok()?).ok()
}

fn walk_outline(first: Option<PdfBookmark<'_>>, depth: u8, out: &mut Vec<OutlineItem>) {
    if depth > MAX_OUTLINE_DEPTH {
        return;
    }
    let mut current = first;
    while let Some(bookmark) = current {
        if let (Some(title), Some(page)) = (bookmark.title(), bookmark_page(&bookmark)) {
            out.push(OutlineItem { title, page, depth });
        }
        walk_outline(bookmark.first_child(), depth.saturating_add(1), out);
        current = bookmark.next_sibling();
    }
}

impl PdfDocument for PdfiumDocument {
    fn page_count(&self) -> usize {
        self.sizes.len()
    }

    fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        self.sizes.get(usize::try_from(page).ok()?).copied()
    }

    fn render(&self, page: u32, zoom: f32) -> Result<PageImage, PdfError> {
        let (index, width, height) = self
            .locate(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let zoom = zoom.max(0.01);
        let target_width = ((width * zoom).round() as i32).max(1);
        let target_height = ((height * zoom).round() as i32).max(1);
        let page = self.document.pages().get(index).map_err(damaged)?;
        let config = PdfRenderConfig::new()
            .set_target_size(target_width, target_height)
            .set_clear_color(PdfColor::WHITE)
            .render_form_data(true);
        let bitmap = page.render_with_config(&config).map_err(damaged)?;
        Ok(PageImage {
            width: u32::try_from(bitmap.width()).unwrap_or(0),
            height: u32::try_from(bitmap.height()).unwrap_or(0),
            rgba: bitmap.as_rgba_bytes(),
        })
    }

    fn text_layer(&self, page: u32) -> Result<Vec<TextRun>, PdfError> {
        let (index, _, height) = self
            .locate(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let page = self.document.pages().get(index).map_err(damaged)?;
        let text = page.text().map_err(damaged)?;
        let mut runs = Vec::new();
        for segment in text.segments().iter() {
            let content = segment.text();
            if content.trim().is_empty() {
                continue;
            }
            runs.push(TextRun {
                text: content,
                rect: to_rect(segment.bounds(), height),
            });
        }
        Ok(runs)
    }

    /// Item 17: rotate a page by a quarter turn. PDFium keeps the change in its document; the page size is read
    /// again so later renders use the new orientation. Call `save_bytes` to write the edited file.
    fn rotate_page(&mut self, page: u32, degrees: i32) -> Result<(), PdfError> {
        let (index, _, _) = self
            .locate(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let turns = ((degrees / 90).rem_euclid(4)) as u8;
        let rotation = match turns {
            0 => PdfPageRenderRotation::None,
            1 => PdfPageRenderRotation::Degrees90,
            2 => PdfPageRenderRotation::Degrees180,
            _ => PdfPageRenderRotation::Degrees270,
        };
        let mut pdf_page = self.document.pages().get(index).map_err(damaged)?;
        pdf_page.set_rotation(rotation);
        drop(pdf_page);
        let rect = self.document.pages().page_size(index).map_err(damaged)?;
        self.sizes[usize::try_from(page).unwrap_or(0)] = (rect.width().value, rect.height().value);
        Ok(())
    }

    fn save_bytes(&self) -> Result<Vec<u8>, PdfError> {
        self.document.save_to_bytes().map_err(damaged)
    }

    fn outline(&self) -> Vec<OutlineItem> {
        let mut out = Vec::new();
        walk_outline(self.document.bookmarks().root(), 0, &mut out);
        out
    }

    fn links(&self, page: u32) -> Vec<PageLink> {
        let mut out = Vec::new();
        let Some((index, _, height)) = self.locate(page) else {
            return out;
        };
        let Ok(page) = self.document.pages().get(index) else {
            return out;
        };
        for link in page.links().iter() {
            let Ok(rect) = link.rect() else {
                continue;
            };
            let rect = to_rect(rect, height);
            let internal = link
                .destination()
                .and_then(|destination| destination.page_index().ok())
                .or_else(|| {
                    let action = link.action()?;
                    let local = action.as_local_destination_action()?;
                    local.destination().ok()?.page_index().ok()
                });
            if let Some(target) = internal.and_then(|index| u32::try_from(index).ok()) {
                out.push(PageLink::Internal { rect, page: target });
                continue;
            }
            if let Some(action) = link.action()
                && let Some(uri) = action.as_uri_action()
                && let Ok(url) = uri.uri()
            {
                out.push(PageLink::External { rect, url });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_pdf_2_d_a_password_error_asks_for_one_or_says_the_one_given_was_wrong() {
        let error = PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError);
        assert!(matches!(
            map_error(&error, false),
            PdfError::PasswordRequired
        ));
        assert!(matches!(map_error(&error, true), PdfError::WrongPassword));
        let security = PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError);
        assert!(matches!(
            map_error(&security, false),
            PdfError::Unsupported(_)
        ));
        let format = PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FormatError);
        assert!(matches!(map_error(&format, false), PdfError::Damaged(_)));
    }
}
