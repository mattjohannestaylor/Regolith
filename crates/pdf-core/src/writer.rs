//! Writing PDF (REQ-CMD-6, REQ-BLK-14, D69 writer part, DEFAULTED to the minimal writer here).
//!
//! The print pipeline of `app-ui` lays a note out into [`PdfPage`]s of vector operations: filled
//! and stroked paths and text in the standard 14 fonts. [`PdfWriter`] turns those pages into PDF
//! bytes. [`MinimalPdfWriter`] is the default. It is written in this crate with no dependency, so
//! the output is deterministic, uncompressed and easy to inspect, and it is limited to what the
//! print pipeline needs: the Latin text of WinAnsi, filled and stroked paths, and the four standard
//! faces of Helvetica and Courier. Text outside WinAnsi is written as `?`. A later writer (typst or
//! krilla, bake-off E-PRINT) can replace it behind the same trait.
//!
//! Coordinates are in points from the top left of the page, as the layout produces them; the writer
//! flips them to the PDF's bottom-left origin. Nothing here reads files or opens the network.
//!
//! Written, not compiled (D54).

use std::fmt::Write as _;

/// An RGB color with components from 0 to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdfRgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

/// One segment of a path, in points from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSeg {
    /// Start a subpath.
    Move(f32, f32),
    /// A straight segment.
    Line(f32, f32),
    /// A cubic curve through two control points to an end point.
    Curve(f32, f32, f32, f32, f32, f32),
    /// Close the subpath.
    Close,
}

/// The standard faces the writer uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfFont {
    /// Helvetica.
    Helvetica,
    /// Helvetica-Bold.
    HelveticaBold,
    /// Helvetica-Oblique.
    HelveticaOblique,
    /// Helvetica-BoldOblique.
    HelveticaBoldOblique,
    /// Courier.
    Courier,
}

impl PdfFont {
    fn index(self) -> usize {
        match self {
            PdfFont::Helvetica => 0,
            PdfFont::HelveticaBold => 1,
            PdfFont::HelveticaOblique => 2,
            PdfFont::HelveticaBoldOblique => 3,
            PdfFont::Courier => 4,
        }
    }

    fn base_name(self) -> &'static str {
        match self {
            PdfFont::Helvetica => "Helvetica",
            PdfFont::HelveticaBold => "Helvetica-Bold",
            PdfFont::HelveticaOblique => "Helvetica-Oblique",
            PdfFont::HelveticaBoldOblique => "Helvetica-BoldOblique",
            PdfFont::Courier => "Courier",
        }
    }

    const ALL: [PdfFont; 5] = [
        PdfFont::Helvetica,
        PdfFont::HelveticaBold,
        PdfFont::HelveticaOblique,
        PdfFont::HelveticaBoldOblique,
        PdfFont::Courier,
    ];
}

/// One drawing operation on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum PdfOp {
    /// A path, filled, stroked, or both. At least one of `fill` and `stroke` should be set.
    Path {
        /// The segments.
        segs: Vec<PathSeg>,
        /// Fill color, if filled.
        fill: Option<PdfRgb>,
        /// Stroke color and width, if stroked.
        stroke: Option<(PdfRgb, f32)>,
    },
    /// A run of text on its baseline.
    Text {
        /// Left edge.
        x: f32,
        /// Baseline, from the top.
        y: f32,
        /// Font size in points.
        size: f32,
        /// Face.
        font: PdfFont,
        /// Color.
        color: PdfRgb,
        /// The text.
        text: String,
    },
}

/// One page: its size in points and what is drawn on it.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPage {
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
    /// Operations, in paint order.
    pub ops: Vec<PdfOp>,
}

/// Why a document could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfWriteError {
    /// There is nothing to write.
    NoPages,
    /// A page has a size that is not a positive, finite number.
    BadPageSize,
    /// The writer's engine failed, for a reason it gives (a font that cannot be read, an error while writing).
    Backend(String),
}

/// Turns pages into PDF bytes (D69). Implementations must be pure and deterministic.
pub trait PdfWriter: Send + Sync {
    /// A stable name and version.
    fn name(&self) -> String;

    /// Write the pages with a document title.
    fn write(&self, pages: &[PdfPage], title: &str) -> Result<Vec<u8>, PdfWriteError>;
}

/// The default writer (D69 writer part, DEFAULTED): uncompressed, standard fonts, WinAnsi text.
#[derive(Clone, Copy, Debug, Default)]
pub struct MinimalPdfWriter;

impl PdfWriter for MinimalPdfWriter {
    fn name(&self) -> String {
        "minimal-pdf-1".to_string()
    }

    fn write(&self, pages: &[PdfPage], title: &str) -> Result<Vec<u8>, PdfWriteError> {
        write_pdf(pages, title)
    }
}

/// Map a character to its WinAnsi (Windows-1252 / PDF WinAnsiEncoding) code, or `?` when
/// it has none (D358). C1 control characters U+0080..U+009F are not printable WinAnsi glyphs
/// and map to `?`, while the printable characters in 0x80..0x9F map to their codes.
pub fn winansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u8,
        // 0x80..0x9F printable Windows-1252 / WinAnsi characters.
        '\u{20ac}' => 0x80, // €
        '\u{201a}' => 0x82, // ‚
        '\u{0192}' => 0x83, // ƒ
        '\u{201e}' => 0x84, // „
        '\u{2026}' => 0x85, // …
        '\u{2020}' => 0x86, // †
        '\u{2021}' => 0x87, // ‡
        '\u{02c6}' => 0x88, // ˆ
        '\u{2030}' => 0x89, // ‰
        '\u{0160}' => 0x8a, // Š
        '\u{2039}' => 0x8b, // ‹
        '\u{0152}' => 0x8c, // Œ
        '\u{017d}' => 0x8e, // Ž
        '\u{2018}' => 0x91, // ‘
        '\u{2019}' => 0x92, // ’
        '\u{201c}' => 0x93, // “
        '\u{201d}' => 0x94, // ”
        '\u{2022}' => 0x95, // •
        '\u{2013}' => 0x96, // –
        '\u{2014}' => 0x97, // —
        '\u{02dc}' => 0x98, // ˜
        '\u{2122}' => 0x99, // ™
        '\u{0161}' => 0x9a, // š
        '\u{203a}' => 0x9b, // ›
        '\u{0153}' => 0x9c, // œ
        '\u{017e}' => 0x9e, // ž
        '\u{0178}' => 0x9f, // Ÿ
        _ => b'?',
    }
}

/// A PDF string literal for WinAnsi text, with `(`, `)` and `\` escaped.
pub fn pdf_string(text: &str) -> String {
    let mut out = String::from("(");
    for c in text.chars() {
        let b = winansi(c);
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out.push(')');
    out
}

fn num(v: f32) -> String {
    if v.is_finite() {
        format!("{v:.3}")
    } else {
        "0".to_string()
    }
}

fn rgb(c: PdfRgb) -> String {
    format!(
        "{:.4} {:.4} {:.4}",
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0
    )
}

/// The content stream of one page. Coordinates are flipped from the top-left origin.
fn content(page: &PdfPage) -> String {
    let h = page.height;
    let y = |v: f32| num(h - v);
    let mut s = String::new();
    for op in &page.ops {
        match op {
            PdfOp::Path { segs, fill, stroke } => {
                for seg in segs {
                    match *seg {
                        PathSeg::Move(x, v) => {
                            let _ = write!(s, "{} {} m ", num(x), y(v));
                        }
                        PathSeg::Line(x, v) => {
                            let _ = write!(s, "{} {} l ", num(x), y(v));
                        }
                        PathSeg::Curve(x1, v1, x2, v2, x3, v3) => {
                            let _ = write!(
                                s,
                                "{} {} {} {} {} {} c ",
                                num(x1),
                                y(v1),
                                num(x2),
                                y(v2),
                                num(x3),
                                y(v3)
                            );
                        }
                        PathSeg::Close => s.push_str("h "),
                    }
                }
                if let Some(c) = fill {
                    let _ = write!(s, "{} rg ", rgb(*c));
                }
                if let Some((c, w)) = stroke {
                    let _ = write!(s, "{} RG {} w ", rgb(*c), num(*w));
                }
                s.push_str(match (fill.is_some(), stroke.is_some()) {
                    (true, true) => "B\n",
                    (true, false) => "f\n",
                    (false, true) => "S\n",
                    (false, false) => "n\n",
                });
            }
            PdfOp::Text {
                x,
                y: baseline,
                size,
                font,
                color,
                text,
            } => {
                let _ = writeln!(
                    s,
                    "BT /F{} {} Tf {} rg {} {} Td {} Tj ET",
                    font.index() + 1,
                    num(*size),
                    rgb(*color),
                    num(*x),
                    y(*baseline),
                    pdf_string(text)
                );
            }
        }
    }
    s
}

fn write_pdf(pages: &[PdfPage], title: &str) -> Result<Vec<u8>, PdfWriteError> {
    if pages.is_empty() {
        return Err(PdfWriteError::NoPages);
    }
    if pages
        .iter()
        .any(|p| !(p.width.is_finite() && p.height.is_finite() && p.width > 0.0 && p.height > 0.0))
    {
        return Err(PdfWriteError::BadPageSize);
    }
    // Object numbers: 1 catalog, 2 page tree, 3 info, 4..8 fonts, then a page and a content stream per page.
    const CATALOG: usize = 1;
    const PAGES: usize = 2;
    const INFO: usize = 3;
    const FONT0: usize = 4;
    let first_page = FONT0 + PdfFont::ALL.len();
    let mut objects: Vec<String> = Vec::new();
    objects.push(format!("<< /Type /Catalog /Pages {PAGES} 0 R >>"));
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", first_page + 2 * i))
        .collect();
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        pages.len()
    ));
    objects.push(format!(
        "<< /Title {} /Producer (Regolith) >>",
        pdf_string(title)
    ));
    let font_refs: String = PdfFont::ALL
        .iter()
        .enumerate()
        .map(|(i, _)| format!("/F{} {} 0 R", i + 1, FONT0 + i))
        .collect::<Vec<_>>()
        .join(" ");
    for f in PdfFont::ALL {
        objects.push(format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
            f.base_name()
        ));
    }
    debug_assert_eq!(objects.len(), first_page - 1);
    for (i, page) in pages.iter().enumerate() {
        let content_obj = first_page + 2 * i + 1;
        objects.push(format!(
            "<< /Type /Page /Parent {PAGES} 0 R /MediaBox [0 0 {} {}] /Resources << /Font << {font_refs} >> >> /Contents {content_obj} 0 R >>",
            num(page.width),
            num(page.height)
        ));
        let body = content(page);
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            body.len(),
            body
        ));
    }
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, body).as_bytes());
    }
    let xref_at = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {CATALOG} 0 R /Info {INFO} 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(ops: Vec<PdfOp>) -> PdfPage {
        PdfPage {
            width: 595.0,
            height: 842.0,
            ops,
        }
    }

    #[test]
    fn text_maps_to_winansi_and_escapes_delimiters() {
        assert_eq!(winansi('A'), b'A');
        assert_eq!(winansi('é'), 0xe9);
        assert_eq!(winansi('\u{2022}'), 0x95);
        assert_eq!(winansi('€'), 0x80);
        assert_eq!(winansi('“'), 0x93);
        assert_eq!(winansi('\u{0080}'), b'?', "C1 controls are not glyphs");
        assert_eq!(winansi('中'), b'?');
        assert_eq!(pdf_string("a(b)\\c"), "(a\\(b\\)\\\\c)");
        assert_eq!(pdf_string("x\u{1}"), "(x?)", "control characters become ?");
    }

    #[test]
    fn a_document_has_a_valid_skeleton_and_offsets() {
        // The file is binary (the header carries high bytes), so the offsets are checked on bytes, not text.
        let bytes = MinimalPdfWriter
            .write(
                &[page(vec![PdfOp::Text {
                    x: 72.0,
                    y: 100.0,
                    size: 12.0,
                    font: PdfFont::Helvetica,
                    color: PdfRgb { r: 0, g: 0, b: 0 },
                    text: "Hello".into(),
                }])],
                "Doc",
            )
            .expect("write");
        let find = |needle: &[u8]| {
            bytes
                .windows(needle.len())
                .rposition(|w| w == needle)
                .expect("present")
        };
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.starts_with("%PDF-1.4"));
        assert!(
            text.contains("/Type /Catalog")
                && text.contains("/Count 1")
                && text.contains("/MediaBox [0 0 595.000 842.000]")
        );
        assert!(text.contains("(Hello) Tj"));
        assert!(text.ends_with("%%EOF\n"));
        let sx = find(b"startxref\n") + "startxref\n".len();
        let digits: String = bytes[sx..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .map(|b| *b as char)
            .collect();
        let xref_at: usize = digits.parse().expect("offset");
        assert!(
            bytes[xref_at..].starts_with(b"xref\n"),
            "startxref points at the xref table"
        );
        // Each entry of the table points at "n 0 obj".
        let table = &bytes[xref_at..];
        for line in table.split(|b| *b == b'\n').skip(3).take(8) {
            let off: usize = std::str::from_utf8(&line[..10])
                .expect("ascii")
                .parse()
                .expect("offset");
            let rest = std::str::from_utf8(&bytes[off..]).expect("ascii header");
            assert_eq!(rest.split_whitespace().nth(2), Some("obj"), "{rest:.20}");
        }
    }

    #[test]
    fn paths_fill_stroke_and_flip_the_y_axis() {
        let p = page(vec![PdfOp::Path {
            segs: vec![
                PathSeg::Move(10.0, 10.0),
                PathSeg::Line(20.0, 10.0),
                PathSeg::Close,
            ],
            fill: Some(PdfRgb { r: 255, g: 0, b: 0 }),
            stroke: Some((PdfRgb { r: 0, g: 0, b: 0 }, 1.0)),
        }]);
        let s = content(&p);
        assert!(s.contains("10.000 832.000 m"), "{s}");
        assert!(s.contains("B\n"));
        assert!(s.contains("1.0000 0.0000 0.0000 rg"));
    }

    #[test]
    fn nothing_to_write_and_bad_sizes_are_errors() {
        assert_eq!(
            MinimalPdfWriter.write(&[], "x"),
            Err(PdfWriteError::NoPages)
        );
        let bad = PdfPage {
            width: 0.0,
            height: 10.0,
            ops: Vec::new(),
        };
        assert_eq!(
            MinimalPdfWriter.write(&[bad], "x"),
            Err(PdfWriteError::BadPageSize)
        );
    }
}
