//! The PDFium backend (D120, REQ-PDF-2): the PDF engine inside Chrome, through the `pdfium-render` crate.
//!
//! PDFium draws pages and also gives what hayro cannot: the text of a page with its position, the outline, the links
//! and password-protected files. The library itself (`libpdfium.so` on Linux, `pdfium.dll` on Windows) is not
//! part of the crate and is loaded when the backend is created, from the first of these that works:
//!
//! 1. the file named by the environment variable `REGOLITH_PDFIUM`;
//! 2. the Unix package folders (`/usr/lib/regolith`, `/usr/lib64/regolith`);
//! 3. the program's portable `Bin` folder (`<exe folder>/Bin/libpdfium.so` on Linux,
//!    `<exe folder>/Bin/pdfium.dll` on Windows), then the folder the program is in;
//! 4. the `../lib` folder beside the program (a package that keeps libraries there);
//! 5. the system's library folders on Unix. Windows has no system PDFium package, and loading a bare
//!    `pdfium.dll` there would let the current folder's DLL win, so Windows uses only explicit paths.
//!
//! When none of them works, [`PdfiumBackend::new`] says why. PDFium is required (D159): the program tells the
//! person that it is broken for PDFs and does not silently use a backend with fewer features.
//!
//! Pages are numbered from 0 here, as everywhere in this crate's documents. Rectangles come out with the origin at
//! the top left, in points, as the contract says; PDFium's own origin is the bottom left.

use std::path::PathBuf;
use std::sync::OnceLock;

use pdfium_render::prelude::{
    PdfBookmark, PdfColor, PdfFormField, PdfFormFieldCommon, PdfPageAnnotationCommon,
    PdfPageRenderRotation, PdfPoints, PdfRect, PdfRenderConfig, Pdfium, PdfiumError,
    PdfiumInternalError,
};

use crate::contract::{
    NewPdfAnnotation, OutlineItem, PageImage, PageLink, PdfAnnotationKind,
    PdfAttachment as ContractAttachment, PdfBackend, PdfDocument, PdfError, PdfFormFieldValue,
    RectF, TextRun,
};

/// The deepest outline level that is read, so a damaged file with a loop in its outline cannot run for ever.
const MAX_OUTLINE_DEPTH: u8 = 16;

/// The most outline items read in one document. Depth bounds a child loop, but a cycle through
/// sibling links (`/Next` pointing backwards) stays at one depth; this bounds the total walk —
/// and the memory of the result — whatever the links do. Far above any real outline.
const MAX_OUTLINE_ITEMS: usize = 100_000;

/// The largest side, in pixels, one page render may target. The hayro backend refuses more
/// (its addressing is 16-bit); PDFium is refused the same here, so a page with an enormous
/// MediaBox cannot ask for a bitmap of tens of gigabytes at any zoom.
const MAX_SIDE: f32 = 65_535.0;

/// The most pixels one page is drawn with: 256 MB of RGBA. A larger page is drawn at the zoom that
/// fits and looks softer, instead of asking for gigabytes (C6).
const MAX_PIXELS: f32 = 67_108_864.0;

/// The zoom a page of this size is really drawn at.
fn drawable_zoom(width: f32, height: f32, zoom: f32) -> f32 {
    let pixels = f64::from(width) * f64::from(height) * f64::from(zoom) * f64::from(zoom);
    if pixels > f64::from(MAX_PIXELS) {
        zoom * (f64::from(MAX_PIXELS) / pixels).sqrt() as f32
    } else {
        zoom
    }
}

/// The loaded library, or the reason it could not be loaded. The library is loaded once for the whole program.
static LIBRARY: OnceLock<Result<Pdfium, String>> = OnceLock::new();

fn library_candidates() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    library_candidates_from(
        std::env::var_os("REGOLITH_PDFIUM").map(PathBuf::from),
        exe.as_deref().and_then(std::path::Path::parent),
    )
}

/// Where PDFium is looked for, in order (REL-4): the `REGOLITH_PDFIUM` path, on Unix the folders the rpm
/// and deb packages install it in (`/usr/lib/regolith`, `/usr/lib64/regolith`), the portable tarball's
/// `<exe folder>/Bin` folder (`pdfium.dll` on Windows), the executable's folder and `../lib` beside it
/// (the AppImage). The current folder is deliberately not a candidate: loading a library the launch
/// directory happens to hold would run whatever that folder contains. On Unix the system's own search
/// comes after all of them; Windows uses only these explicit paths.
fn library_candidates_from(
    env: Option<PathBuf>,
    exe_dir: Option<&std::path::Path>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(path) = env {
        out.push(path);
    }
    #[cfg(not(windows))]
    {
        for dir in ["/usr/lib/regolith/", "/usr/lib64/regolith/"] {
            out.push(Pdfium::pdfium_platform_library_name_at_path(dir));
        }
    }
    if let Some(dir) = exe_dir {
        // The portable tarball keeps the library in `<exe folder>/Bin` (owner, 2026-12-28).
        out.push(Pdfium::pdfium_platform_library_name_at_path(
            &dir.join("Bin"),
        ));
        out.push(Pdfium::pdfium_platform_library_name_at_path(dir));
        // A package may keep the library one level up in `lib` (for example /usr/bin with
        // /usr/lib); the AppImage puts it next to the binary instead.
        out.push(Pdfium::pdfium_platform_library_name_at_path(
            &dir.join("../lib"),
        ));
    }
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
    #[cfg(not(windows))]
    {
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
    #[cfg(windows)]
    {
        Err(format!(
            "the PDFium library was not found ({})",
            tried.join("; ")
        ))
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

/// Bad input can panic the renderer; that is an error to show, not a crash. Run `f`; if it panics on a
/// damaged file, answer `Damaged` instead of taking the app down (the hayro backend's shape).
fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, PdfError>) -> Result<T, PdfError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(PdfError::Damaged(format!(
            "the renderer failed while {what}"
        )))
    })
}

/// Run `f` for the bare-`Vec` entry points (`outline`, `links`, `attachments`, `form_field_values`),
/// whose contract has no error channel:
/// on a panic, answer empty (the shape the hayro backend gives for the outline and links it does not
/// support) rather than unwinding through the caller.
fn guarded_vec<T>(f: impl FnOnce() -> Vec<T>) -> Vec<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_default()
}

/// A contract rectangle (top-left origin) as a PDFium rectangle (bottom-left origin), in points.
fn to_pdf_rect(rect: RectF, page_height: f32) -> PdfRect {
    PdfRect::new(
        PdfPoints::new(page_height - rect.y - rect.height),
        PdfPoints::new(rect.x),
        PdfPoints::new(page_height - rect.y),
        PdfPoints::new(rect.x + rect.width),
    )
}

/// Sets the common properties of a new annotation. Each creator returns a different concrete type,
/// so this is shared through the common trait.
fn configure_annotation<T: PdfPageAnnotationCommon>(
    mut annotation: T,
    spec: &NewPdfAnnotation,
    bounds: PdfRect,
) -> Result<(), PdfiumError> {
    annotation.set_bounds(bounds)?;
    if let Some(text) = &spec.text {
        annotation.set_contents(text)?;
    }
    if let Some((r, g, b)) = spec.color {
        let color = PdfColor::new(r, g, b, 255);
        annotation.set_stroke_color(color)?;
        annotation.set_fill_color(color)?;
    }
    Ok(())
}

/// The value of a form field, when the high-level API can read it (item 17, D160).
fn field_value(field: &PdfFormField<'_>) -> Option<String> {
    match field {
        PdfFormField::Text(text) => text.value(),
        PdfFormField::Checkbox(checkbox) => checkbox.is_checked().ok().map(|v| v.to_string()),
        _ => None,
    }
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
        let (document, sizes) = guarded("opening the file", || {
            let document = pdfium
                .load_pdf_from_byte_vec(bytes.to_vec(), password)
                .map_err(|error| map_error(&error, password.is_some()))?;
            let count = document.pages().len();
            let mut sizes = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            for index in 0..count {
                let rect = document.pages().page_size(index).map_err(damaged)?;
                sizes.push((rect.width().value, rect.height().value));
            }
            Ok((document, sizes))
        })?;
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

    /// The PDFium index of a **1-based edit page**. The `PdfDocument` contract makes every edit method
    /// (rotate, delete, crop, annotate, flatten) 1-based, while rendering, text and links stay 0-based.
    /// Page 0 is not a valid edit page.
    fn locate_edit(&self, page: u32) -> Option<(i32, f32, f32)> {
        self.locate(page.checked_sub(1)?)
    }

    /// Read the page sizes again after an edit that changes the page count or a page's rotation.
    fn refresh_sizes(&mut self) -> Result<(), PdfError> {
        let count = self.document.pages().len();
        let mut sizes = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for index in 0..count {
            let rect = self.document.pages().page_size(index).map_err(damaged)?;
            sizes.push((rect.width().value, rect.height().value));
        }
        self.sizes = sizes;
        Ok(())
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

fn walk_outline(
    first: Option<PdfBookmark<'_>>,
    depth: u8,
    out: &mut Vec<OutlineItem>,
    remaining: &mut usize,
) {
    if depth > MAX_OUTLINE_DEPTH {
        return;
    }
    let mut current = first;
    while let Some(bookmark) = current {
        if *remaining == 0 {
            return;
        }
        *remaining -= 1;
        if let (Some(title), Some(page)) = (bookmark.title(), bookmark_page(&bookmark)) {
            out.push(OutlineItem { title, page, depth });
        }
        walk_outline(
            bookmark.first_child(),
            depth.saturating_add(1),
            out,
            remaining,
        );
        if *remaining == 0 {
            return;
        }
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
        if !zoom.is_finite() {
            return Err(PdfError::Unsupported(
                "a zoom that is not a finite number".to_string(),
            ));
        }
        let zoom = zoom.max(0.01);
        let scaled_width = width * zoom;
        let scaled_height = height * zoom;
        if !scaled_width.is_finite()
            || !scaled_height.is_finite()
            || scaled_width > MAX_SIDE
            || scaled_height > MAX_SIDE
        {
            return Err(PdfError::Unsupported(
                "a page this large at this zoom".to_string(),
            ));
        }
        let zoom = drawable_zoom(width, height, zoom);
        let target_width = ((width * zoom).round() as i32).max(1);
        let target_height = ((height * zoom).round() as i32).max(1);
        guarded("drawing the page", || {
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
        })
    }

    fn text_layer(&self, page: u32) -> Result<Vec<TextRun>, PdfError> {
        let (index, _, height) = self
            .locate(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        guarded("reading the text layer", || {
            let page = self.document.pages().get(index).map_err(damaged)?;
            let text = page.text().map_err(damaged)?;
            // Every character of the page with its left and right edge; `None` for one PDFium adds between words.
            let letters: Vec<(char, Option<(f32, f32)>)> = text
                .chars()
                .iter()
                .filter_map(|letter| {
                    let edges = letter
                        .loose_bounds()
                        .ok()
                        .map(|r| (r.left().value, r.right().value))
                        .filter(|(left, right)| right > left);
                    Some((letter.unicode_char()?, edges))
                })
                .collect();
            let mut next_letter = 0usize;
            let mut runs = Vec::new();
            for segment in text.segments().iter() {
                let content = segment.text();
                if content.trim().is_empty() {
                    continue;
                }
                let rect = to_rect(segment.bounds(), height);
                let ends = letter_ends(&content, &letters, &mut next_letter, rect.x + rect.width);
                runs.push(TextRun {
                    text: content,
                    rect,
                    ends,
                });
            }
            Ok(runs)
        })
    }

    /// Item 17: rotate a page by a quarter turn. PDFium keeps the change in its document; the page size is read
    /// again so later renders use the new orientation. Call `save_bytes` to write the edited file.
    fn rotate_page(&mut self, page: u32, degrees: i32) -> Result<(), PdfError> {
        if degrees % 90 != 0 {
            return Err(PdfError::Unsupported(format!(
                "rotation of {degrees} degrees is not a multiple of 90"
            )));
        }
        let (index, _, _) = self
            .locate_edit(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let turns = ((degrees / 90).rem_euclid(4)) as u8;
        let rotation = match turns {
            0 => PdfPageRenderRotation::None,
            1 => PdfPageRenderRotation::Degrees90,
            2 => PdfPageRenderRotation::Degrees180,
            _ => PdfPageRenderRotation::Degrees270,
        };
        guarded("rotating the page", || {
            let mut pdf_page = self.document.pages().get(index).map_err(damaged)?;
            pdf_page.set_rotation(rotation);
            drop(pdf_page);
            let rect = self.document.pages().page_size(index).map_err(damaged)?;
            self.sizes[usize::try_from(index).unwrap_or(0)] =
                (rect.width().value, rect.height().value);
            Ok(())
        })
    }

    fn save_bytes(&self) -> Result<Vec<u8>, PdfError> {
        guarded("writing the edited PDF", || {
            self.document.save_to_bytes().map_err(damaged)
        })
    }

    fn delete_page(&mut self, page: u32) -> Result<(), PdfError> {
        let (index, _, _) = self
            .locate_edit(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        guarded("deleting the page", || {
            let pdf_page = self.document.pages_mut().get(index).map_err(damaged)?;
            pdf_page.delete().map_err(damaged)?;
            self.refresh_sizes()
        })
    }

    fn set_crop_box(&mut self, page: u32, rect: RectF) -> Result<(), PdfError> {
        let (index, _, height) = self
            .locate_edit(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let pdf_rect = to_pdf_rect(rect, height);
        guarded("setting the crop box", || {
            let mut pdf_page = self.document.pages_mut().get(index).map_err(damaged)?;
            pdf_page
                .boundaries_mut()
                .set_crop(pdf_rect)
                .map_err(damaged)
        })
    }

    fn add_annotation(&mut self, spec: &NewPdfAnnotation) -> Result<u32, PdfError> {
        let (index, _, height) = self
            .locate_edit(spec.page)
            .ok_or_else(|| PdfError::Damaged(format!("page {} does not exist", spec.page)))?;
        let bounds = to_pdf_rect(spec.rect, height);
        let text = spec.text.as_deref().unwrap_or("");
        guarded("adding the annotation", || {
            let mut pdf_page = self.document.pages_mut().get(index).map_err(damaged)?;
            let annotations = pdf_page.annotations_mut();
            match spec.kind {
                PdfAnnotationKind::FreeText => configure_annotation(
                    annotations
                        .create_free_text_annotation(text)
                        .map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Highlight => configure_annotation(
                    annotations.create_highlight_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Ink => configure_annotation(
                    annotations.create_ink_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Square => configure_annotation(
                    annotations.create_square_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Stamp => configure_annotation(
                    annotations.create_stamp_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Strikeout => configure_annotation(
                    annotations.create_strikeout_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Underline => configure_annotation(
                    annotations.create_underline_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Text => configure_annotation(
                    annotations.create_text_annotation(text).map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Link => configure_annotation(
                    annotations
                        .create_link_annotation(spec.link.as_deref().unwrap_or(""))
                        .map_err(damaged)?,
                    spec,
                    bounds,
                ),
                PdfAnnotationKind::Popup => configure_annotation(
                    annotations.create_popup_annotation().map_err(damaged)?,
                    spec,
                    bounds,
                ),
            }
            .map_err(damaged)?;
            Ok(u32::try_from(annotations.len().saturating_sub(1)).unwrap_or(u32::MAX))
        })
    }

    fn annotation_count(&self, page: u32) -> usize {
        let Some((index, _, _)) = self.locate_edit(page) else {
            return 0;
        };
        guarded("counting annotations", || {
            Ok(self
                .document
                .pages()
                .get(index)
                .map(|p| p.annotations().len())
                .unwrap_or(0))
        })
        .unwrap_or(0)
    }

    fn delete_annotation(&mut self, page: u32, index: u32) -> Result<(), PdfError> {
        let (page_index, _, _) = self
            .locate_edit(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        let annotation_index = usize::try_from(index)
            .map_err(|_| PdfError::Damaged("annotation index is too large".to_string()))?;
        guarded("deleting the annotation", || {
            let mut pdf_page = self.document.pages_mut().get(page_index).map_err(damaged)?;
            let annotations = pdf_page.annotations_mut();
            let annotation = annotations.get(annotation_index).map_err(damaged)?;
            annotations.delete_annotation(annotation).map_err(damaged)
        })
    }

    fn flatten_annotations(&mut self, page: u32) -> Result<(), PdfError> {
        let (index, _, _) = self
            .locate_edit(page)
            .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?;
        guarded("flattening the annotations", || {
            let mut pdf_page = self.document.pages_mut().get(index).map_err(damaged)?;
            pdf_page.flatten().map_err(damaged)
        })
    }

    fn add_attachment(&mut self, name: &str, bytes: &[u8]) -> Result<(), PdfError> {
        guarded("adding the attachment", || {
            self.document
                .attachments_mut()
                .create_attachment_from_bytes(name, bytes)
                .map(|_| ())
                .map_err(damaged)
        })
    }

    fn delete_attachment(&mut self, index: u32) -> Result<(), PdfError> {
        let i = u16::try_from(index)
            .map_err(|_| PdfError::Damaged("attachment index is too large".to_string()))?;
        guarded("deleting the attachment", || {
            self.document
                .attachments_mut()
                .delete_at_index(i)
                .map_err(damaged)
        })
    }

    fn attachments(&self) -> Vec<ContractAttachment> {
        guarded_vec(|| {
            let mut out = Vec::new();
            for attachment in self.document.attachments().iter() {
                if let Ok(bytes) = attachment.save_to_bytes() {
                    out.push(ContractAttachment {
                        name: attachment.name(),
                        bytes,
                    });
                }
            }
            out
        })
    }

    fn copy_pages_from(
        &mut self,
        other: &[u8],
        password: Option<&str>,
        pages: &[u32],
    ) -> Result<(), PdfError> {
        let pdfium = library()?;
        guarded("copying pages", || {
            let source = pdfium
                .load_pdf_from_byte_vec(other.to_vec(), password)
                .map_err(|error| map_error(&error, password.is_some()))?;
            for page in pages {
                // Edit pages are 1-based throughout this trait; page 0 has no page to copy and is
                // refused rather than quietly copying the first page (`saturating_sub`).
                let source_index = i32::try_from(
                    page.checked_sub(1)
                        .ok_or_else(|| PdfError::Damaged(format!("page {page} does not exist")))?,
                )
                .map_err(|_| PdfError::Damaged("page index is too large".to_string()))?;
                let destination = self.document.pages().len();
                self.document
                    .pages_mut()
                    .copy_page_from_document(&source, source_index, destination)
                    .map_err(damaged)?;
            }
            self.refresh_sizes()
        })
    }

    fn form_field_values(&self) -> Vec<PdfFormFieldValue> {
        guarded_vec(|| {
            let mut out = Vec::new();
            for page_index in 0..self.document.pages().len() {
                let Ok(page) = self.document.pages().get(page_index) else {
                    continue;
                };
                for annotation in page.annotations().iter() {
                    if let Some(field) = annotation.as_form_field()
                        && let Some(name) = field.name()
                    {
                        out.push(PdfFormFieldValue {
                            name,
                            value: field_value(field).unwrap_or_default(),
                        });
                    }
                }
            }
            out
        })
    }

    fn set_form_field_value(&mut self, name: &str, value: &str) -> Result<(), PdfError> {
        let wanted = name.to_string();
        guarded("setting the form field", || {
            for page_index in 0..self.document.pages().len() {
                let Ok(mut page) = self.document.pages_mut().get(page_index) else {
                    continue;
                };
                for annotation_index in 0..page.annotations().len() {
                    let Ok(mut annotation) = page.annotations_mut().get(annotation_index) else {
                        continue;
                    };
                    let Some(field) = annotation.as_form_field_mut() else {
                        continue;
                    };
                    if field.name().as_deref() != Some(wanted.as_str()) {
                        continue;
                    }
                    match field {
                        PdfFormField::Text(text) => {
                            text.set_value(value).map_err(damaged)?;
                            return Ok(());
                        }
                        PdfFormField::Checkbox(checkbox) => {
                            // Anything but a recognised spelling is an error, never a silent
                            // uncheck: a mistyped value must not clear the box behind the caller's back.
                            let checked = match value.to_ascii_lowercase().as_str() {
                                "true" | "1" | "yes" | "on" => true,
                                "false" | "0" | "no" | "off" | "" => false,
                                other => {
                                    return Err(PdfError::Unsupported(format!(
                                        "a checkbox value must be true or false, not '{other}'"
                                    )));
                                }
                            };
                            checkbox.set_checked(checked).map_err(damaged)?;
                            return Ok(());
                        }
                        _ => continue,
                    }
                }
            }
            Err(PdfError::Damaged(format!("no editable field named {name}")))
        })
    }

    fn outline(&self) -> Vec<OutlineItem> {
        guarded_vec(|| {
            let mut out = Vec::new();
            let mut remaining = MAX_OUTLINE_ITEMS;
            walk_outline(
                self.document.bookmarks().root(),
                0,
                &mut out,
                &mut remaining,
            );
            out
        })
    }

    fn links(&self, page: u32) -> Vec<PageLink> {
        guarded_vec(|| {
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
        })
    }
}

/// How many characters of the page are looked at for the next one of a run: the page also holds line breaks and
/// characters that belong to no run.
const LETTER_SEARCH: usize = 64;

/// Where each character of a run ends. The runs follow the order of the page's characters, so each is looked for
/// after the one before it, from `next` on. Empty when a character is not found, or when the text does not go
/// from left to right.
fn letter_ends(
    text: &str,
    letters: &[(char, Option<(f32, f32)>)],
    next: &mut usize,
    right: f32,
) -> Vec<f32> {
    let mut found = Vec::new();
    let mut at = *next;
    for c in text.chars() {
        let Some(step) = letters
            .iter()
            .skip(at)
            .take(LETTER_SEARCH)
            .position(|(letter, _)| *letter == c)
        else {
            return Vec::new();
        };
        at += step;
        found.push(letters[at].1);
        at += 1;
    }
    *next = at;
    let mut ends = vec![right; found.len()];
    let mut following = right;
    for (end, edges) in ends.iter_mut().zip(&found).rev() {
        // A space PDFium adds reaches to the next character.
        *end = edges.map_or(following, |(_, right)| right);
        following = edges.map_or(following, |(left, _)| left);
    }
    if ends.windows(2).any(|pair| pair[1] < pair[0]) {
        return Vec::new();
    }
    ends
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_huge_page_is_drawn_smaller_and_an_ordinary_one_as_asked() {
        use super::{MAX_PIXELS, drawable_zoom};
        assert_eq!(drawable_zoom(595.0, 842.0, 4.0), 4.0);
        let zoom = drawable_zoom(14_400.0, 14_400.0, 4.0);
        let pixels = 14_400.0 * zoom * 14_400.0 * zoom;
        assert!(pixels <= MAX_PIXELS * 1.001 && pixels > MAX_PIXELS * 0.99);
    }

    #[test]
    fn rel4_the_package_folders_come_after_the_variable_and_before_the_binary_folder() {
        let got = super::library_candidates_from(
            Some(PathBuf::from("/opt/x/libpdfium.so")),
            Some(std::path::Path::new("/app/bin")),
        );
        let names: Vec<String> = got.iter().map(|p| p.display().to_string()).collect();
        assert_eq!(names[0], "/opt/x/libpdfium.so");
        let first_binary_candidate = if cfg!(windows) {
            1
        } else {
            assert!(names[1].starts_with("/usr/lib/regolith/"), "{names:?}");
            assert!(names[2].starts_with("/usr/lib64/regolith/"), "{names:?}");
            3
        };
        let bin_dir = format!("/app/bin{}Bin", std::path::MAIN_SEPARATOR);
        assert!(
            names[first_binary_candidate].starts_with(&bin_dir),
            "{names:?}"
        );
        let platform_name = Pdfium::pdfium_platform_library_name();
        assert_eq!(
            got[first_binary_candidate].file_name(),
            Some(platform_name.as_os_str()),
            "the portable payload uses the platform library name"
        );
        assert!(
            names[first_binary_candidate + 1].starts_with("/app/bin"),
            "{names:?}"
        );
        // The current folder is not a candidate (a library dropped in the launch directory must not
        // be loaded); the last candidate is the executable's `../lib` folder.
        assert_eq!(names.len(), first_binary_candidate + 3, "{names:?}");
        assert!(names.iter().all(|n| !n.starts_with("./")), "{names:?}");
        assert!(
            names
                .last()
                .is_some_and(|n| n.starts_with("/app/bin") && n.contains("..")),
            "{names:?}"
        );
        // Without the variable the package folders come first on Unix; Windows has no package
        // folders and starts with no candidates when there is no executable folder.
        let bare = super::library_candidates_from(None, None);
        if cfg!(windows) {
            assert!(bare.is_empty(), "{bare:?}");
        } else {
            assert!(bare[0].starts_with("/usr/lib/regolith/"), "{bare:?}");
        }
    }

    #[test]
    fn the_platform_library_name_matches_the_loader() {
        let expected: &str = if cfg!(windows) {
            "pdfium.dll"
        } else {
            "libpdfium.so"
        };
        assert_eq!(
            Pdfium::pdfium_platform_library_name(),
            std::ffi::OsString::from(expected)
        );
    }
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

    /// D346: the guard every pdfium entry point now runs under (the edit methods joined the
    /// read path): a panicking closure answers `Damaged` naming the operation instead of
    /// unwinding through the window handler; a returned error or value passes through
    /// untouched, and the bare-`Vec` twin answers empty. No library needed — the mechanism is
    /// what is pinned here; the real-library edit round-trips are `req_pdf_2/3/4` in
    /// `tests/pdfium_edit.rs` (gate-only, they need the shared library).
    #[test]
    fn req_pdf_9_a_panicking_renderer_closure_answers_damaged_instead_of_unwinding() {
        let panicked: Result<(), PdfError> =
            super::guarded("writing the edited PDF", || panic!("damaged file"));
        assert!(
            matches!(&panicked, Err(PdfError::Damaged(msg)) if msg.contains("writing the edited PDF")),
            "{panicked:?}"
        );
        let answered: Result<u32, PdfError> = super::guarded("adding the annotation", || Ok(7));
        assert_eq!(answered.unwrap(), 7, "a returned value passes through");
        let refused: Result<(), PdfError> = super::guarded("setting the form field", || {
            Err(PdfError::Unsupported("nope".to_string()))
        });
        assert!(
            matches!(refused, Err(PdfError::Unsupported(_))),
            "a returned error passes through untouched: {refused:?}"
        );
        let empty: Vec<u32> = super::guarded_vec(|| panic!("damaged file"));
        assert!(
            empty.is_empty(),
            "the bare-Vec twin answers empty on a panic"
        );
        let full: Vec<u32> = super::guarded_vec(|| vec![1, 2]);
        assert_eq!(full, vec![1, 2], "and passes a returned Vec through");
    }
}
