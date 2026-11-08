//! Printing (REQ-CMD-6, D50): the page layout model, the print colors and the command. Pure; the
//! window code hands the pages to the system print dialog, so "Print to PDF" comes for free.

use std::ops::Range;

use regolith_markdown_app_model::{CommandSpec, EnabledWhen, Rgba};

/// The command id.
pub const PRINT_COMMAND_ID: &str = "file.print";
/// The default binding. The palette is `Mod+Shift+P`; this does not clash with it.
pub const PRINT_BINDING: &str = "Mod+Alt+P";

/// The Print command: enabled while a note is open.
pub fn print_command_spec() -> CommandSpec {
    CommandSpec {
        id: PRINT_COMMAND_ID.to_string(),
        label: "Print".to_string(),
        default_binding: Some(PRINT_BINDING.to_string()),
        enabled_when: EnabledWhen {
            requires: vec!["note.open".to_string()],
            excludes: Vec::new(),
        },
    }
}

/// Colors for paper: light, whatever the current theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintPalette {
    /// Paper.
    pub background: Rgba,
    /// Body text.
    pub text: Rgba,
    /// Rules and table borders.
    pub rule: Rgba,
    /// Links.
    pub link: Rgba,
    /// Code background.
    pub code_background: Rgba,
}

/// The print palette.
pub fn print_palette() -> PrintPalette {
    let c = |r, g, b| Rgba { r, g, b, a: 255 };
    PrintPalette {
        background: c(255, 255, 255),
        text: c(26, 26, 26),
        rule: c(136, 136, 136),
        link: c(26, 77, 143),
        code_background: c(242, 242, 242),
    }
}

/// What a block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintKind {
    /// A heading: kept with the start of what follows.
    Heading,
    /// A paragraph.
    Paragraph,
    /// A list item.
    ListItem,
    /// One table row: never split.
    TableRow,
    /// An image: never split.
    Image,
    /// A rendered diagram: never split.
    Diagram,
    /// A code block.
    Code,
}

/// A block to place: the height of each of its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintBlock {
    /// What it is.
    pub kind: PrintKind,
    /// The height of each line. An image or diagram is one tall line.
    pub line_heights: Vec<f32>,
    /// Whether a page break may fall between two of its lines.
    pub splittable: bool,
}

impl PrintBlock {
    /// A block; images, diagrams and table rows are not splittable.
    pub fn new(kind: PrintKind, line_heights: Vec<f32>) -> PrintBlock {
        let splittable = !matches!(
            kind,
            PrintKind::TableRow | PrintKind::Image | PrintKind::Diagram
        );
        PrintBlock {
            kind,
            line_heights,
            splittable,
        }
    }

    fn total(&self) -> f32 {
        self.line_heights.iter().sum()
    }

    fn first_unit(&self) -> f32 {
        if self.splittable {
            self.line_heights.first().copied().unwrap_or(0.0)
        } else {
            self.total()
        }
    }
}

/// The paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintSetup {
    /// Page height.
    pub page_height: f32,
    /// Top margin.
    pub margin_top: f32,
    /// Bottom margin.
    pub margin_bottom: f32,
}

impl PrintSetup {
    /// The height available for content.
    pub fn usable(&self) -> f32 {
        (self.page_height - self.margin_top - self.margin_bottom).max(1.0)
    }
}

/// A run of lines of one block on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedLines {
    /// Index into the blocks.
    pub block: usize,
    /// Which lines.
    pub lines: Range<usize>,
}

/// One page.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// What is on it, in order.
    pub items: Vec<PlacedLines>,
    /// Height used.
    pub used: f32,
    /// A single block taller than a page sits alone and overflows `[A]`.
    pub overflow: bool,
}

impl Page {
    fn empty() -> Page {
        Page {
            items: Vec::new(),
            used: 0.0,
            overflow: false,
        }
    }
}

fn flush(pages: &mut Vec<Page>, current: &mut Page) {
    if !current.items.is_empty() {
        pages.push(std::mem::replace(current, Page::empty()));
    }
}

/// Lay blocks out on pages. A line is never split across pages; an image, diagram or table row moves
/// whole to the next page if it does not fit; a heading is never left alone at the foot of a page
/// when the block after it could start there.
pub fn paginate(blocks: &[PrintBlock], setup: &PrintSetup) -> Vec<Page> {
    let usable = setup.usable();
    let mut pages: Vec<Page> = Vec::new();
    let mut cur = Page::empty();
    for (i, b) in blocks.iter().enumerate() {
        if b.line_heights.is_empty() {
            continue;
        }
        if b.kind == PrintKind::Heading {
            // A run of headings stays together with the first line of what follows it.
            let mut need = 0.0;
            let mut j = i;
            while j < blocks.len() && blocks[j].kind == PrintKind::Heading {
                need += blocks[j].total();
                j += 1;
            }
            if let Some(next) = blocks.get(j) {
                need += next.first_unit();
            }
            if cur.used + need > usable && !cur.items.is_empty() {
                flush(&mut pages, &mut cur);
            }
        }
        if !b.splittable {
            let h = b.total();
            if cur.used + h > usable && !cur.items.is_empty() {
                flush(&mut pages, &mut cur);
            }
            if h > usable {
                cur.overflow = true;
            }
            cur.items.push(PlacedLines {
                block: i,
                lines: 0..b.line_heights.len(),
            });
            cur.used += h;
            continue;
        }
        for (li, &lh) in b.line_heights.iter().enumerate() {
            if cur.used + lh > usable && !cur.items.is_empty() {
                flush(&mut pages, &mut cur);
            }
            match cur.items.last_mut() {
                Some(last) if last.block == i && last.lines.end == li => last.lines.end = li + 1,
                _ => cur.items.push(PlacedLines {
                    block: i,
                    lines: li..li + 1,
                }),
            }
            cur.used += lh;
        }
    }
    flush(&mut pages, &mut cur);
    pages
}
