//! The font that ships with the app (D125, D181): CommitMonoV143, SIL Open Font License 1.1
//! (`assets/fonts/LICENSE-CommitMono.txt`). The six static faces 400/500/700 regular and italic are
//! used, 500 for ordinary text (D365); the variable font's default instance is too light for interface text and its family name
//! differs from the static cuts.
//!
//! Two things make the window and the pictures it draws use it:
//!
//! - [`register_fonts`] adds the six faces to the window's text system, so the interface and the notes use
//!   CommitMono whether or not the computer has it. The stacks in `fonts.rs` name it first.
//! - [`BundledAssets`] is the application's asset source. GPUI draws SVG (the chart, `rg-html` and `rg-svg` blocks)
//!   with its own font database and loads exactly two bundled font files from the asset source, at fixed paths made for
//!   other fonts. CommitMono is served at both. The renderer takes the family name from the font data and not from the
//!   path, so the pictures find `CommitMono` Medium and Bold; italic faces come from the system if it needs them.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::{App, AssetSource, Result, SharedString};
use regolith_markdown_pdf_core::{
    FontFile, KrillaFonts, KrillaWriter, MinimalPdfWriter, PdfWriter,
};

pub(crate) const REGULAR: &[u8] = include_bytes!("../assets/fonts/CommitMono-Regular.otf");
/// The weight the window and the notes are drawn in (D365): 400 is too thin for light text on a dark ground.
pub(crate) const MEDIUM: &[u8] = include_bytes!("../assets/fonts/CommitMono-Medium.otf");
pub(crate) const MEDIUM_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/CommitMono-MediumItalic.otf");
pub(crate) const BOLD: &[u8] = include_bytes!("../assets/fonts/CommitMono-Bold.otf");
pub(crate) const ITALIC: &[u8] = include_bytes!("../assets/fonts/CommitMono-Italic.otf");
pub(crate) const BOLD_ITALIC: &[u8] = include_bytes!("../assets/fonts/CommitMono-BoldItalic.otf");

/// Where the editor's callout icons are served (ED-4): `<prefix><icon name>.svg`, drawn from `icons.rs`.
pub(crate) const ICON_PREFIX: &str = "regolith-icons/";

/// The path GPUI's SVG renderer loads its proportional font from.
const SVG_SANS_PATH: &str = "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf";
/// The path GPUI's SVG renderer loads its monospace font from; CommitMono Bold is served here.
const SVG_MONO_PATH: &str = "fonts/lilex/Lilex-Regular.ttf";

/// Adds CommitMono to the window's text system.
pub(crate) fn register_fonts(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(REGULAR),
        Cow::Borrowed(MEDIUM),
        Cow::Borrowed(BOLD),
        Cow::Borrowed(ITALIC),
        Cow::Borrowed(MEDIUM_ITALIC),
        Cow::Borrowed(BOLD_ITALIC),
    ])
}

/// The application's asset source: CommitMono, at the two paths GPUI's SVG renderer loads fonts from.
pub(crate) struct BundledAssets;

impl AssetSource for BundledAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // D161: the Excalidraw editor draws its chrome from icons bundled with gpui-excalidraw.
        // They are served here as well, so the window still has one asset source.
        gpui_excalidraw::ui::icons::IconAssets.load_with(path, |p| {
            Ok(match p {
                SVG_SANS_PATH => Some(Cow::Borrowed(MEDIUM)),
                SVG_MONO_PATH => Some(Cow::Borrowed(BOLD)),
                _ => p
                    .strip_prefix(ICON_PREFIX)
                    .and_then(|n| n.strip_suffix(".svg"))
                    .and_then(|n| crate::icons::icon_svg(n, 0xffffff))
                    .map(|svg| Cow::Owned(svg.into_bytes())),
            })
        })
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_excalidraw::ui::icons::IconAssets.list_with(path, |_| Ok(Vec::new()))
    }
}

/// Font files that cover what CommitMono does not, best first, looked for in the system's font
/// folders (D126): Chinese, Japanese and Korean, then wide-coverage Latin, Greek and Cyrillic with
/// symbols.
const FALLBACK_NAMES: &[&str] = &[
    "NotoSansCJK-Regular.ttc",
    "NotoSansCJKjp-Regular.otf",
    "NotoSansJP-Regular.ttf",
    "DroidSansFallbackFull.ttf",
    "DejaVuSans.ttf",
    "NotoSansSymbols2-Regular.ttf",
];

/// Windows ships its own CJK and wide-coverage faces instead of the Unix Noto/DejaVu files above, so
/// a printed note with Japanese, Chinese, Korean or symbols still finds a face that has them.
#[cfg(windows)]
const PLATFORM_FALLBACK_NAMES: &[&str] = &[
    "msyh.ttc",
    "YuGothM.ttc",
    "malgun.ttf",
    "simsun.ttc",
    "segoeui.ttf",
    "seguisym.ttf",
    "arial.ttf",
];

#[cfg(not(windows))]
const PLATFORM_FALLBACK_NAMES: &[&str] = &[];

/// Whether `file_name` is the font file `name`; Windows file names compare without case.
fn font_file_matches(file_name: &std::ffi::OsStr, name: &str) -> bool {
    #[cfg(windows)]
    {
        file_name
            .to_str()
            .is_some_and(|found| found.eq_ignore_ascii_case(name))
    }
    #[cfg(not(windows))]
    {
        file_name == std::ffi::OsStr::new(name)
    }
}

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
        } else if path
            .file_name()
            .is_some_and(|file_name| font_file_matches(file_name, name))
        {
            return Some(path);
        }
    }
    None
}

/// The folders holding installed system fonts for the print fallback search.
fn system_font_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    #[cfg(not(windows))]
    {
        folders.push(PathBuf::from("/usr/share/fonts"));
        folders.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            folders.push(home.join(".local/share/fonts"));
            folders.push(home.join(".fonts"));
        }
    }
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        folders.push(windir.join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
            folders.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()) {
            folders.push(
                PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    folders
}

/// The first of `names` that is in a system font folder.
fn find_font(names: &[&str]) -> Option<PathBuf> {
    let folders = system_font_folders();
    names
        .iter()
        .find_map(|name| folders.iter().find_map(|folder| find_file(folder, name, 5)))
}

fn read_font(path: PathBuf) -> Option<FontFile> {
    std::fs::read(path)
        .ok()
        .map(|bytes| FontFile::new(bytes, 0))
}

/// The writer the print pipeline uses (D126, D181): krilla with CommitMono, and the system's fonts
/// for what it lacks. When krilla cannot start with those fonts it tries again with CommitMono
/// alone, and when that fails too it is the minimal writer, which draws the standard PDF fonts.
pub(crate) fn print_writer() -> Box<dyn PdfWriter> {
    let face = |bytes: &[u8]| FontFile::new(bytes.to_vec(), 0);
    let fonts = KrillaFonts {
        regular: face(REGULAR),
        bold: face(BOLD),
        italic: face(ITALIC),
        bold_italic: face(BOLD_ITALIC),
        mono: Some(face(REGULAR)),
        fallback: FALLBACK_NAMES
            .iter()
            .chain(PLATFORM_FALLBACK_NAMES.iter())
            .filter_map(|name| find_font(&[*name]).and_then(read_font))
            .collect(),
    };
    if let Ok(writer) = KrillaWriter::new(fonts.clone()) {
        return Box::new(writer);
    }
    let bundled_only = KrillaFonts {
        fallback: Vec::new(),
        ..fonts
    };
    match KrillaWriter::new(bundled_only) {
        Ok(writer) => Box::new(writer),
        Err(_) => Box::new(MinimalPdfWriter),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_faces_come_from_commitmono_v143() {
        for (name, bytes) in [
            ("regular", REGULAR),
            ("medium", MEDIUM),
            ("medium italic", MEDIUM_ITALIC),
            ("bold", BOLD),
            ("italic", ITALIC),
            ("bold italic", BOLD_ITALIC),
        ] {
            let text = String::from_utf8_lossy(bytes);
            assert!(
                text.contains("CommitMono"),
                "the {name} face does not name CommitMono"
            );
        }
    }
}
