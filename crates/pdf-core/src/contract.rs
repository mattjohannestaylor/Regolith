//! The `pdf-core` interface contract (task G0-5; REQ-PDF-1 to REQ-PDF-8, D7, D14, D32). A compiling
//! sketch; prose and rationale are in `docs/code_documentation/interfaces/pdf-core.md`.
//!
//! `pdf-core` has no workspace dependencies (section 4.2). It holds what a PDF viewer needs that is
//! not drawing: the backend trait (REQ-PDF-2), the page cache (REQ-PDF-8), page virtualization and
//! zoom arithmetic (REQ-PDF-1), text-layer geometry for selection and search, the annotation sidecar
//! (REQ-PDF-4), link syntax (REQ-PDF-3, REQ-PDF-7) and quotes with backlinks (REQ-PDF-5, REQ-PDF-6).
//! Editing (item 17, D160) is behind the same trait: a backend that cannot change a document answers
//! `Unsupported`; PDFium can edit and write a copy with `save_bytes`. Page numbering follows each
//! method's contract: reading and rendering (`page_size`, `render`, `text_layer`, `links`, outline
//! targets, `PageKey`) are 0-based, while editing (rotate, delete, crop, annotate, flatten, page
//! copy, and `Annotation::page`) is 1-based. Geometry is in PDF points with the origin at the top
//! left `[A]`.

use std::ops::Range;

/// A rectangle in points.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    /// Left.
    pub x: f32,
    /// Top.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// Why a PDF could not be used (REQ-PDF-1: a clear reason).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfError {
    /// A password is needed.
    PasswordRequired,
    /// The password given is wrong.
    WrongPassword,
    /// The file is damaged.
    Damaged(String),
    /// A feature of the file is not supported by the backend.
    Unsupported(String),
}

impl PdfError {
    /// A plain-language reason for the user (REQ-PDF-1).
    pub fn reason(&self) -> String {
        match self {
            PdfError::PasswordRequired => {
                "This PDF is protected. Enter its password to open it.".to_string()
            }
            PdfError::WrongPassword => "That password is not correct.".to_string(),
            PdfError::Damaged(d) => format!("This PDF is damaged and cannot be read ({d})."),
            PdfError::Unsupported(d) => {
                format!("This PDF uses a feature that is not supported yet ({d}).")
            }
        }
    }

    /// Whether to offer "open in system viewer" next to the reason: for failures other than a
    /// password prompt.
    pub fn offer_system_viewer(&self) -> bool {
        !matches!(self, PdfError::PasswordRequired | PdfError::WrongPassword)
    }
}

/// A rendered page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, RGBA.
    pub rgba: Vec<u8>,
}

/// A run of text in the text layer with the box it occupies.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// The text.
    pub text: String,
    /// Where it is.
    pub rect: RectF,
    /// Where each character ends, from left to right on the page, one entry per character. Empty when the
    /// document does not say: the characters are then taken to be equally wide.
    pub ends: Vec<f32>,
}

/// An outline (bookmark) entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineItem {
    /// The title.
    pub title: String,
    /// The page it points to, 0-based.
    pub page: u32,
    /// Nesting depth, 0 at the top.
    pub depth: u8,
}

/// A link on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum PageLink {
    /// To a page of this document.
    Internal {
        /// Where the link is.
        rect: RectF,
        /// The target page, 0-based.
        page: u32,
    },
    /// To a web address.
    External {
        /// Where the link is.
        rect: RectF,
        /// The URL.
        url: String,
    },
}

/// A kind of annotation a backend can create (item 17, D160). These are PDF annotations in the file
/// itself, not the sidecar highlights in [`Annotation`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfAnnotationKind {
    /// A text box drawn on the page.
    FreeText,
    /// A highlight over text.
    Highlight,
    /// A freehand ink stroke.
    Ink,
    /// A rectangle.
    Square,
    /// A stamp.
    Stamp,
    /// A strikeout over text.
    Strikeout,
    /// An underline under text.
    Underline,
    /// A text note (an icon with a popup).
    Text,
    /// A link to a web address.
    Link,
    /// A popup note.
    Popup,
}

/// What to add to a page. `rect` is in points from the top left, as everywhere in this crate.
#[derive(Clone, Debug, PartialEq)]
pub struct NewPdfAnnotation {
    /// The 1-based page.
    pub page: u32,
    /// What kind of annotation to create.
    pub kind: PdfAnnotationKind,
    /// Where it goes.
    pub rect: RectF,
    /// Text for the annotation, when it has any.
    pub text: Option<String>,
    /// An RGB colour, when the annotation has one.
    pub color: Option<(u8, u8, u8)>,
    /// A URI for a link annotation.
    pub link: Option<String>,
}

/// A file attached to a PDF (item 17, D160).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfAttachment {
    /// The name shown in the PDF viewer.
    pub name: String,
    /// The attached bytes.
    pub bytes: Vec<u8>,
}

/// A form field and its value, for editing text and checkbox fields (item 17, D160).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfFormFieldValue {
    /// The field's name.
    pub name: String,
    /// Its value: text for a text field, "true" or "false" for a checkbox.
    pub value: String,
}

/// An open document (REQ-PDF-1).
pub trait PdfDocument: Send {
    /// Number of pages.
    fn page_count(&self) -> usize;

    /// A page's size in points.
    /// The size of 0-based `page`, or `None` when it does not exist.
    fn page_size(&self, page: u32) -> Option<(f32, f32)>;

    /// Render 0-based `page` at `zoom` (1.0 is 72 dpi).
    fn render(&self, page: u32, zoom: f32) -> Result<PageImage, PdfError>;

    /// The text layer of 0-based `page`, in reading order.
    fn text_layer(&self, page: u32) -> Result<Vec<TextRun>, PdfError>;

    /// The outline, flattened in document order; targets are 0-based.
    fn outline(&self) -> Vec<OutlineItem>;

    /// The links of 0-based `page`; internal targets are 0-based.
    fn links(&self, page: u32) -> Vec<PageLink>;

    /// Rotate a 1-based page by `degrees` (a multiple of 90) and keep the change in the open document. The default
    /// is `Unsupported`: editing needs a backend that can change a page and write the file back (item 17).
    fn rotate_page(&mut self, _page: u32, _degrees: i32) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot edit pages".to_string(),
        ))
    }

    /// The edited document as PDF bytes, for writing a copy to the vault. The default is `Unsupported`.
    fn save_bytes(&self) -> Result<Vec<u8>, PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot save an edited PDF".to_string(),
        ))
    }

    /// Delete a 1-based page. The default is `Unsupported`.
    fn delete_page(&mut self, _page: u32) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot delete pages".to_string(),
        ))
    }

    /// Set the crop box of a 1-based page, in points from the top left. The default is `Unsupported`.
    fn set_crop_box(&mut self, _page: u32, _rect: RectF) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot change the crop box".to_string(),
        ))
    }

    /// Add an annotation and return its 0-based index on the page. The default is `Unsupported`.
    fn add_annotation(&mut self, _spec: &NewPdfAnnotation) -> Result<u32, PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot add annotations".to_string(),
        ))
    }

    /// The number of annotations on a 1-based page. The default is zero.
    fn annotation_count(&self, _page: u32) -> usize {
        0
    }

    /// Delete a 0-based annotation from a 1-based page. The default is `Unsupported`.
    fn delete_annotation(&mut self, _page: u32, _index: u32) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot delete annotations".to_string(),
        ))
    }

    /// Flatten the annotations of a 1-based page into its content. The default is `Unsupported`.
    fn flatten_annotations(&mut self, _page: u32) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot flatten annotations".to_string(),
        ))
    }

    /// Attach a file to the document. The default is `Unsupported`.
    fn add_attachment(&mut self, _name: &str, _bytes: &[u8]) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot add attachments".to_string(),
        ))
    }

    /// Delete a 0-based attachment. The default is `Unsupported`.
    fn delete_attachment(&mut self, _index: u32) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot delete attachments".to_string(),
        ))
    }

    /// The files attached to the document. The default is empty.
    fn attachments(&self) -> Vec<PdfAttachment> {
        Vec::new()
    }

    /// Copy 1-based pages from another PDF to the end of this one. The default is `Unsupported`.
    fn copy_pages_from(
        &mut self,
        _other: &[u8],
        _password: Option<&str>,
        _pages: &[u32],
    ) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot copy pages".to_string(),
        ))
    }

    /// The editable form fields of the document, with their current values. The default is empty.
    fn form_field_values(&self) -> Vec<PdfFormFieldValue> {
        Vec::new()
    }

    /// Set a form field's value: text for a text field, "true" or "false" for a checkbox. The default
    /// is `Unsupported`.
    fn set_form_field_value(&mut self, _name: &str, _value: &str) -> Result<(), PdfError> {
        Err(PdfError::Unsupported(
            "this backend cannot edit form fields".to_string(),
        ))
    }
}

/// A rendering backend behind a trait (REQ-PDF-2, D7): hayro first, PDFium as the alternative.
pub trait PdfBackend: Send + Sync {
    /// A stable name and version.
    fn name(&self) -> String;

    /// Open a document, with a password if one is needed.
    fn open(&self, bytes: &[u8], password: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError>;
}

// ---- page virtualization and zoom (REQ-PDF-1, REQ-PDF-8) -------------------------------------------

/// The pages to have ready for continuous scroll: every page that touches the viewport, plus
/// `overscan` pages on each side, as a half-open range of 0-based indices. `page_heights` are the
/// pages' heights at the current zoom; pages are separated by `gap`. The cost depends on the
/// viewport, not on the page count. Pure.
pub fn visible_pages(
    page_heights: &[f32],
    gap: f32,
    scroll_top: f32,
    viewport_height: f32,
    overscan: usize,
) -> Range<usize> {
    crate::logic::visible(page_heights, gap, scroll_top, viewport_height, overscan)
}

/// How to fit a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    /// The page width fills the viewport width.
    Width,
    /// The whole page is visible.
    Page,
}

/// The zoom that fits a page of `page_width` by `page_height` points into the viewport (pixels per
/// point). Pure.
pub fn fit_zoom(
    page_width: f32,
    page_height: f32,
    viewport_width: f32,
    viewport_height: f32,
    mode: FitMode,
) -> f32 {
    crate::logic::fit(
        page_width,
        page_height,
        viewport_width,
        viewport_height,
        mode,
    )
}

/// Identifies a rendered page in the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageKey {
    /// The page, 0-based (as `render` and `PageImage` use).
    pub page: u32,
    /// The zoom in percent (zoom 1.5 is 150), so keys compare exactly.
    pub zoom_percent: u32,
}

/// A bounded cache of rendered pages, least recently used out first (REQ-PDF-8). The bound is in
/// bytes of pixel data.
pub trait PageCache {
    /// Store a page. Replaces an entry with the same key. Evicts least recently used entries until
    /// the total is within the bound. A page larger than the whole bound is not stored.
    fn put(&mut self, key: PageKey, image: PageImage);

    /// Look a page up and mark it most recently used.
    fn get(&mut self, key: PageKey) -> Option<&PageImage>;

    /// Whether a page is cached, without touching its recency.
    fn contains(&self, key: PageKey) -> bool;

    /// Bytes of pixel data held.
    fn bytes(&self) -> usize;

    /// Number of pages held.
    fn len(&self) -> usize;

    /// Whether the cache is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Create a cache that holds at most `capacity_bytes` of pixel data.
pub fn new_page_cache(capacity_bytes: usize) -> Box<dyn PageCache> {
    crate::logic::new_cache(capacity_bytes)
}

// ---- text-layer geometry (REQ-PDF-1) -----------------------------------------------------------------

/// The rectangles of a selection, by character offsets into the concatenated text of `runs` (offsets
/// count characters, not bytes). One rectangle per run touched, narrowed to the selected characters
/// of that run. Empty or reversed ranges give nothing. Pure.
pub fn selection_rects(runs: &[TextRun], range: Range<usize>) -> Vec<RectF> {
    crate::logic::selection(runs, range)
}

/// Every occurrence of `query` in the concatenated text of `runs`, as character ranges. Case is
/// ignored. A match does not span runs `[A]`. Pure.
pub fn find_in_text_layer(runs: &[TextRun], query: &str) -> Vec<Range<usize>> {
    crate::logic::find(runs, query)
}

/// The caret position nearest to a point of a page (REQ-PDF-2): a character offset into the concatenated texts of the
/// runs, for a point in points from the top left. `None` when the page has no text.
pub fn caret_at_point(runs: &[TextRun], x: f32, y: f32) -> Option<usize> {
    crate::logic::caret_at(runs, x, y)
}

/// The text of a character range of the runs, as it is copied (REQ-PDF-2): line breaks between lines, spaces between
/// runs on one line.
pub fn selected_text(runs: &[TextRun], range: Range<usize>) -> String {
    crate::logic::selected_text(runs, range)
}

/// The link whose rectangle holds a point of a page, in points from the top left (REQ-PDF-2).
pub fn link_at_point(links: &[PageLink], x: f32, y: f32) -> Option<&PageLink> {
    crate::logic::link_at(links, x, y)
}

// ---- links (REQ-PDF-3, REQ-PDF-7) -------------------------------------------------------------------

/// A link to a PDF written in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfLink {
    /// The file as written, such as `docs/file.pdf`.
    pub file: String,
    /// The page, 1-based.
    pub page: Option<u32>,
    /// An annotation id from `#annot=`.
    pub annot: Option<String>,
    /// The display text after `|`.
    pub label: Option<String>,
    /// It is an embed (`![[...]]`).
    pub embed: bool,
}

/// Parse `[[file.pdf#page=3]]`, `![[file.pdf#page=3]]` and `[[file.pdf#annot=<id>|label]]`. Other
/// fragment parts such as PDF++'s `selection=` and `color=` are ignored; only the page counts
/// (REQ-PDF-7). A page that is not a positive number is ignored. `None` if the target is not a PDF
/// or the text is not a wikilink. Pure.
pub fn parse_pdf_link(text: &str) -> Option<PdfLink> {
    crate::logic::parse_link(text)
}

/// Write a link to a page: `[[file.pdf#page=3]]`, or `![[file.pdf#page=3]]` for an embed. Pure.
pub fn format_pdf_link(file: &str, page: u32, embed: bool) -> String {
    crate::logic::format_link(file, page, embed)
}

/// "Copy selection as a quote" (REQ-PDF-5): a blockquote of `text` (each line prefixed `> `), a blank
/// line, and the link `[[file.pdf#annot=<id>|<stem>, p. <page>]]`, then a line break `[A]`. `file` is
/// the vault path; the label uses the file name without its extension. Pure.
pub fn quote_with_backlink(text: &str, file: &str, page: u32, annotation_id: &str) -> String {
    crate::logic::quote_text(text, file, page, annotation_id)
}

/// The side panel (REQ-PDF-6): notes that reference a PDF, grouped by page. `references` are
/// (note path, link) pairs already filtered to this PDF. Groups come in page order with links that
/// name no page first (`None`); notes within a group are sorted and appear once. Pure.
pub fn group_references_by_page(
    references: &[(String, PdfLink)],
) -> Vec<(Option<u32>, Vec<String>)> {
    crate::logic::group(references)
}

// ---- annotations (REQ-PDF-4) ----------------------------------------------------------------------

/// What an annotation marks.
#[derive(Clone, Debug, PartialEq)]
pub enum AnnotationKind {
    /// Selected text: one rectangle per line.
    TextHighlight {
        /// The rectangles.
        rects: Vec<RectF>,
    },
    /// An area.
    AreaHighlight {
        /// The rectangle.
        rect: RectF,
    },
}

/// A highlight with an optional note. The id is stable: it is what links refer to (D14).
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    /// The stable id, such as `a12`.
    pub id: String,
    /// The page, 1-based.
    pub page: u32,
    /// What it marks.
    pub kind: AnnotationKind,
    /// The color name or hex.
    pub color: String,
    /// The user's note.
    pub note: Option<String>,
    /// The highlighted text, kept so a quote survives a renderer change.
    pub quote: Option<String>,
}

/// The sidecar path for a PDF: the PDF's path plus `.annotations.json`, next to it (D14) `[A]`. The
/// PDF itself is never modified. Pure.
pub fn sidecar_path(pdf_path: &str) -> String {
    format!("{pdf_path}.annotations.json")
}

/// The next unused annotation id: `a` followed by one more than the largest number among ids of that
/// form. Ids of other forms are ignored; a deleted id is not reused while a larger one exists. Pure.
pub fn next_annotation_id(existing: &[Annotation]) -> String {
    crate::logic::next_id(existing)
}

/// Write the sidecar as JSON: plain, versioned, deterministic (same input, same text), annotations
/// in the order given. The top level is an object with `version` (the number 1) and `annotations` (an
/// array), so a person can read and repair it (D14).
pub fn annotations_to_json(annotations: &[Annotation]) -> String {
    crate::logic::to_json(annotations)
}

/// Read a sidecar. Damaged text or an unknown version is an error, never a panic and never a silent
/// loss; fields this version does not know are ignored.
pub fn annotations_from_json(text: &str) -> Result<Vec<Annotation>, PdfError> {
    crate::logic::from_json(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_prompt_is_not_a_failure_that_offers_the_system_viewer() {
        assert!(!PdfError::PasswordRequired.offer_system_viewer());
        assert!(!PdfError::WrongPassword.offer_system_viewer());
        assert!(PdfError::Damaged("x".to_string()).offer_system_viewer());
        assert!(PdfError::Unsupported("x".to_string()).offer_system_viewer());
    }

    #[test]
    fn every_reason_is_a_sentence() {
        for e in [
            PdfError::PasswordRequired,
            PdfError::WrongPassword,
            PdfError::Damaged("bad xref".to_string()),
            PdfError::Unsupported("JBIG2".to_string()),
        ] {
            let r = e.reason();
            assert!(r.ends_with('.') && r.len() > 20, "{r}");
        }
    }
}
