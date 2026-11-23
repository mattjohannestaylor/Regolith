//! The print PDF writer on krilla (D126, owner decision 2026-11-16): fonts embedded as real fonts, so text in any
//! script prints, and the layout's own shapes drawn as vectors.
//!
//! The writer is given the font files it draws with ([`KrillaFonts`]): the four faces of the proportional font (Inter,
//! which ships with the app), an optional monospace face for code, and a list of fallback faces for characters the main
//! face lacks (Chinese, Japanese, Korean, symbols, emoji). A run of text is split where the face changes, and each part
//! is drawn with the first face that has its characters, as krilla itself does no fallback. The text of a part is
//! shaped by krilla (kerning, ligatures, right-to-left), and the next part starts where the last one ended, by the
//! advance widths of the face.
//!
//! Everything but the drawing itself is plain code and is tested without a font: [`split_runs`] and the advance
//! arithmetic. The drawing is written against krilla 0.8.2's documented API and has not been run.

use std::sync::Arc;

use krilla::color::rgb;
use krilla::document::Document;
use krilla::geom::{PathBuilder, Point};
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::text::{Font, TextDirection};
use ttf_parser::Face;

use crate::writer::{PathSeg, PdfFont, PdfOp, PdfPage, PdfRgb, PdfWriteError, PdfWriter};

/// One font file, and which font of it to use (a `.ttc` collection holds several; a `.ttf` holds one, index 0).
#[derive(Clone, Debug)]
pub struct FontFile {
    pub data: Arc<Vec<u8>>,
    pub index: u32,
}

impl FontFile {
    pub fn new(data: Vec<u8>, index: u32) -> FontFile {
        FontFile {
            data: Arc::new(data),
            index,
        }
    }
}

/// The font files the writer draws with.
#[derive(Clone, Debug)]
pub struct KrillaFonts {
    pub regular: FontFile,
    pub bold: FontFile,
    pub italic: FontFile,
    pub bold_italic: FontFile,
    /// The face for code. When there is none, code is drawn in the regular face.
    pub mono: Option<FontFile>,
    /// Faces tried in order for a character the main face lacks.
    pub fallback: Vec<FontFile>,
}

/// The krilla writer.
#[derive(Clone, Debug)]
pub struct KrillaWriter {
    fonts: KrillaFonts,
}

impl KrillaWriter {
    /// A writer drawing with `fonts`. Fails, saying which file, when a font file cannot be read.
    pub fn new(fonts: KrillaFonts) -> Result<KrillaWriter, String> {
        let writer = KrillaWriter { fonts };
        // The check ends its borrow of the writer before the writer is returned.
        let check = writer.load().map(|_| ());
        check.map(|()| writer)
    }

    /// The font files in the order the drawing indexes them: the five styles (regular, bold, italic, bold italic,
    /// code), then the fallbacks.
    fn files(&self) -> Vec<&FontFile> {
        let f = &self.fonts;
        let mut files = vec![&f.regular, &f.bold, &f.italic, &f.bold_italic];
        files.push(f.mono.as_ref().unwrap_or(&f.regular));
        files.extend(f.fallback.iter());
        files
    }

    fn load(&self) -> Result<Vec<Loaded<'_>>, String> {
        self.files()
            .into_iter()
            .enumerate()
            .map(|(position, file)| {
                let face = Face::parse(file.data.as_slice(), file.index)
                    .map_err(|e| format!("font {position} could not be read: {e}"))?;
                let font = Font::new(file.data.clone().into(), file.index)
                    .ok_or_else(|| format!("font {position} cannot be embedded"))?;
                Ok(Loaded {
                    upem: f32::from(face.units_per_em()),
                    face,
                    font,
                })
            })
            .collect()
    }
}

struct Loaded<'a> {
    face: Face<'a>,
    font: Font,
    upem: f32,
}

impl Loaded<'_> {
    fn has(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }

    /// The width of `text` at `size`, by the advance widths of the face (no kerning).
    fn width(&self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| {
                self.face
                    .glyph_index(c)
                    .and_then(|glyph| self.face.glyph_hor_advance(glyph))
                    .map_or(0.0, |advance| f32::from(advance) * size / self.upem)
            })
            .sum()
    }
}

/// The index, among the five styles, of the face a standard face maps to.
fn style_index(font: PdfFont) -> usize {
    match font {
        PdfFont::Helvetica => 0,
        PdfFont::HelveticaBold => 1,
        PdfFont::HelveticaOblique => 2,
        PdfFont::HelveticaBoldOblique => 3,
        PdfFont::Courier => 4,
    }
}

/// Splits `text` into parts, each with the face that draws it: the first of `primary` and then the fallbacks
/// (`styles..count`, in order) that has the character. A character no face has stays with the primary face, which draws
/// its missing-glyph box, and so does whitespace, so a space never splits a run. Returns `(face, part)` pairs.
pub(crate) fn split_runs(
    text: &str,
    primary: usize,
    count: usize,
    first_fallback: usize,
    covers: impl Fn(usize, char) -> bool,
) -> Vec<(usize, String)> {
    let mut parts: Vec<(usize, String)> = Vec::new();
    let mut current = primary;
    for c in text.chars() {
        let face = if c.is_whitespace() {
            // Whitespace stays with the face before it, so it does not split a run.
            current
        } else if covers(primary, c) {
            primary
        } else {
            (first_fallback..count)
                .find(|&i| covers(i, c))
                .unwrap_or(primary)
        };
        let same_face = parts.last().is_some_and(|(last, _)| *last == face);
        if same_face {
            if let Some(last) = parts.last_mut() {
                last.1.push(c);
            }
        } else {
            parts.push((face, c.to_string()));
        }
        current = face;
    }
    parts
}

fn paint(color: PdfRgb) -> krilla::paint::Paint {
    rgb::Color::new(color.r, color.g, color.b).into()
}

impl PdfWriter for KrillaWriter {
    fn name(&self) -> String {
        "krilla-0.8".to_string()
    }

    fn write(&self, pages: &[PdfPage], title: &str) -> Result<Vec<u8>, PdfWriteError> {
        if pages.is_empty() {
            return Err(PdfWriteError::NoPages);
        }
        if pages.iter().any(|p| {
            !(p.width.is_finite() && p.width > 0.0 && p.height.is_finite() && p.height > 0.0)
        }) {
            return Err(PdfWriteError::BadPageSize);
        }
        let loaded = self.load().map_err(PdfWriteError::Backend)?;
        let first_fallback = 5;
        let mut document = Document::new();
        document.set_metadata(Metadata::new().title(title.to_string()));
        for page in pages {
            let settings =
                PageSettings::from_wh(page.width, page.height).ok_or(PdfWriteError::BadPageSize)?;
            let mut krilla_page = document.start_page_with(settings);
            let mut surface = krilla_page.surface();
            for op in &page.ops {
                match op {
                    PdfOp::Path { segs, fill, stroke } => {
                        let mut builder = PathBuilder::new();
                        for seg in segs {
                            match *seg {
                                PathSeg::Move(x, y) => builder.move_to(x, y),
                                PathSeg::Line(x, y) => builder.line_to(x, y),
                                PathSeg::Curve(x1, y1, x2, y2, x, y) => {
                                    builder.cubic_to(x1, y1, x2, y2, x, y);
                                }
                                PathSeg::Close => builder.close(),
                            }
                        }
                        let Some(path) = builder.finish() else {
                            continue;
                        };
                        surface.set_fill(fill.map(|color| Fill {
                            paint: paint(color),
                            ..Fill::default()
                        }));
                        surface.set_stroke(stroke.map(|(color, width)| Stroke {
                            paint: paint(color),
                            width,
                            ..Stroke::default()
                        }));
                        surface.draw_path(&path);
                    }
                    PdfOp::Text {
                        x,
                        y,
                        size,
                        font,
                        color,
                        text,
                    } => {
                        surface.set_fill(Some(Fill {
                            paint: paint(*color),
                            ..Fill::default()
                        }));
                        surface.set_stroke(None);
                        let mut at = *x;
                        let parts = split_runs(
                            text,
                            style_index(*font),
                            loaded.len(),
                            first_fallback,
                            |i, c| loaded[i].has(c),
                        );
                        for (face, part) in parts {
                            surface.draw_text(
                                Point::from_xy(at, *y),
                                loaded[face].font.clone(),
                                *size,
                                &part,
                                false,
                                TextDirection::Auto,
                            );
                            at += loaded[face].width(&part, *size);
                        }
                    }
                }
            }
            surface.finish();
            krilla_page.finish();
        }
        document
            .finish()
            .map_err(|error| PdfWriteError::Backend(format!("{error:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Face 0 has ASCII; face 5 has kana; face 6 has emoji.
    fn covers(face: usize, c: char) -> bool {
        match face {
            0..=4 => c.is_ascii(),
            5 => ('\u{3040}'..='\u{30FF}').contains(&c),
            6 => ('\u{1F300}'..='\u{1FAFF}').contains(&c),
            _ => false,
        }
    }

    #[test]
    fn text_the_main_face_covers_is_one_part() {
        assert_eq!(
            split_runs("hello world", 0, 7, 5, covers),
            vec![(0, "hello world".to_string())]
        );
    }

    #[test]
    fn a_character_the_main_face_lacks_goes_to_the_first_fallback_that_has_it() {
        let parts = split_runs("go テスト now 😀!", 0, 7, 5, covers);
        assert_eq!(
            parts,
            vec![
                (0, "go ".to_string()),
                (5, "テスト ".to_string()),
                (0, "now ".to_string()),
                (6, "😀".to_string()),
                (0, "!".to_string()),
            ],
            "whitespace stays with the face before it"
        );
    }

    #[test]
    fn a_character_no_face_has_stays_with_the_main_face() {
        assert_eq!(
            split_runs("a\u{0301}", 0, 7, 5, covers),
            vec![(0, "a\u{0301}".to_string())],
            "a combining mark that no face has is drawn by the main face, in the same part"
        );
    }

    #[test]
    fn the_bold_and_the_code_style_pick_their_own_face_as_the_main_one() {
        assert_eq!(style_index(PdfFont::Helvetica), 0);
        assert_eq!(style_index(PdfFont::HelveticaBold), 1);
        assert_eq!(style_index(PdfFont::HelveticaOblique), 2);
        assert_eq!(style_index(PdfFont::HelveticaBoldOblique), 3);
        assert_eq!(style_index(PdfFont::Courier), 4);
        assert_eq!(
            split_runs("bold", 1, 7, 5, covers),
            vec![(1, "bold".to_string())]
        );
    }

    #[test]
    fn an_empty_text_has_no_parts() {
        assert!(split_runs("", 0, 7, 5, covers).is_empty());
    }
}
