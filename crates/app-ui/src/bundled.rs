//! The font that ships with the app (D125): Inter 4.1, SIL Open Font License 1.1 (`assets/fonts/LICENSE-Inter.txt`).
//!
//! Two things make the window and the pictures it draws use it:
//!
//! - [`register_fonts`] adds the four faces to the window's text system, so the interface and the notes use Inter
//!   whether or not the computer has it. The font stack in `fonts.rs` already names Inter first.
//! - [`BundledAssets`] is the application's asset source. GPUI draws SVG (the chart, `rg-html` and `rg-svg` blocks)
//!   with its own font database and loads exactly two bundled font files from the asset source, at fixed paths made for
//!   other fonts. Inter is served at both. The renderer takes the family name from the font data and not from the
//!   path, so the pictures find `Inter` Regular and `Inter` Bold; Inter Italic and Bold Italic in a picture come from
//!   the system if it has them. This is a workaround for what GPUI offers, and it is one place to change.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::{App, AssetSource, Result, SharedString};
use regolith_markdown_pdf_core::{
    FontFile, KrillaFonts, KrillaWriter, MinimalPdfWriter, PdfWriter,
};

pub(crate) const REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
pub(crate) const BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");
pub(crate) const ITALIC: &[u8] = include_bytes!("../assets/fonts/Inter-Italic.ttf");
pub(crate) const BOLD_ITALIC: &[u8] = include_bytes!("../assets/fonts/Inter-BoldItalic.ttf");

/// The path GPUI's SVG renderer loads its proportional font from.
const SVG_SANS_PATH: &str = "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf";
/// The path GPUI's SVG renderer loads its monospace font from. Inter Bold is served here so the pictures have a bold.
const SVG_MONO_PATH: &str = "fonts/lilex/Lilex-Regular.ttf";

/// Adds Inter to the window's text system.
pub(crate) fn register_fonts(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(REGULAR),
        Cow::Borrowed(BOLD),
        Cow::Borrowed(ITALIC),
        Cow::Borrowed(BOLD_ITALIC),
    ])
}

/// The application's asset source: Inter, at the two paths GPUI's SVG renderer loads fonts from.
pub(crate) struct BundledAssets;

impl AssetSource for BundledAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // D161: the Excalidraw editor draws its chrome from icons bundled with gpui-excalidraw.
        // They are served here as well, so the window still has one asset source.
        gpui_excalidraw::ui::icons::IconAssets.load_with(path, |p| {
            Ok(match p {
                SVG_SANS_PATH => Some(Cow::Borrowed(REGULAR)),
                SVG_MONO_PATH => Some(Cow::Borrowed(BOLD)),
                _ => None,
            })
        })
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_excalidraw::ui::icons::IconAssets.list_with(path, |_| Ok(Vec::new()))
    }
}

/// Font files that cover what Inter does not, best first, looked for in the system's font folders (D126): Chinese,
/// Japanese and Korean, then wide-coverage Latin, Greek and Cyrillic with symbols.
const FALLBACK_NAMES: &[&str] = &[
    "NotoSansCJK-Regular.ttc",
    "NotoSansCJKjp-Regular.otf",
    "NotoSansJP-Regular.ttf",
    "DroidSansFallbackFull.ttf",
    "DejaVuSans.ttf",
    "NotoSansSymbols2-Regular.ttf",
];
/// Font files for code, best first.
const MONO_NAMES: &[&str] = &[
    "DejaVuSansMono.ttf",
    "LiberationMono-Regular.ttf",
    "NotoSansMono-Regular.ttf",
];

/// The first file called `name` in `dir` or in a folder below it, at most `depth` levels down.
fn find_file(dir: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0
                && let Some(found) = find_file(&path, name, depth - 1)
            {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

/// The first of `names` that is in a system font folder.
fn find_font(names: &[&str]) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut folders = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Some(home) = home {
        folders.push(home.join(".local/share/fonts"));
        folders.push(home.join(".fonts"));
    }
    names
        .iter()
        .find_map(|name| folders.iter().find_map(|folder| find_file(folder, name, 5)))
}

fn read_font(path: PathBuf) -> Option<FontFile> {
    std::fs::read(path)
        .ok()
        .map(|bytes| FontFile::new(bytes, 0))
}

/// The writer the print pipeline uses (D126): krilla with Inter, and the system's fonts for what Inter lacks. When krilla
/// cannot start with those fonts it tries again with Inter alone, and when that fails too it is the minimal writer, which
/// draws the standard fonts and Western European text only. The Print command calls this (REQ-CMD-6).
pub(crate) fn print_writer() -> Box<dyn PdfWriter> {
    let inter = |bytes: &[u8]| FontFile::new(bytes.to_vec(), 0);
    let fonts = KrillaFonts {
        regular: inter(REGULAR),
        bold: inter(BOLD),
        italic: inter(ITALIC),
        bold_italic: inter(BOLD_ITALIC),
        mono: find_font(MONO_NAMES).and_then(read_font),
        fallback: FALLBACK_NAMES
            .iter()
            .filter_map(|name| find_font(&[*name]).and_then(read_font))
            .collect(),
    };
    if let Ok(writer) = KrillaWriter::new(fonts.clone()) {
        return Box::new(writer);
    }
    let inter_only = KrillaFonts {
        mono: None,
        fallback: Vec::new(),
        ..fonts
    };
    match KrillaWriter::new(inter_only) {
        Ok(writer) => Box::new(writer),
        Err(_) => Box::new(MinimalPdfWriter),
    }
}
