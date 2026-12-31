//! Icons as path data (REQ-VIS-4, HC-9): vector only, drawn at any scale, each with the text glyph
//! that stands in where text reads as clearly.

/// One icon on a 16 by 16 grid. The path uses absolute `M`, `L`, `H`, `V`, `C` and `Z`, with every
/// command and number separated by a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Icon {
    /// Stable name.
    pub name: &'static str,
    /// Path data.
    pub path: &'static str,
    /// The text-first stand-in.
    pub glyph: &'static str,
}

/// The side of the icon grid.
pub const ICON_GRID: f32 = 16.0;

/// Every icon.
pub const ICONS: &[Icon] = &[
    Icon {
        name: "minus",
        path: "M 3 8 H 13",
        glyph: "\u{2212}",
    },
    Icon {
        name: "rotate-left",
        path: "M 3 8 C 3 10.8 5.2 13 8 13 C 10.8 13 13 10.8 13 8 C 13 5.2 10.8 3 8 3 C 6.2 3 4.6 4 3.7 5.4 M 3.5 2.5 V 5.6 H 6.6",
        glyph: "\u{21ba}",
    },
    Icon {
        name: "rotate-right",
        path: "M 13 8 C 13 10.8 10.8 13 8 13 C 5.2 13 3 10.8 3 8 C 3 5.2 5.2 3 8 3 C 9.8 3 11.4 4 12.3 5.4 M 12.5 2.5 V 5.6 H 9.4",
        glyph: "\u{21bb}",
    },
    Icon {
        name: "flip-h",
        path: "M 8 2 V 14 M 6 4 L 2 12 H 6 Z M 10 4 L 14 12 H 10 Z",
        glyph: "\u{21c4}",
    },
    Icon {
        name: "flip-v",
        path: "M 2 8 H 14 M 4 6 L 12 2 V 6 Z M 4 10 L 12 14 V 10 Z",
        glyph: "\u{21c5}",
    },
    Icon {
        name: "shrink",
        path: "M 2 2 L 6.5 6.5 M 6.5 3 V 6.5 H 3 M 14 14 L 9.5 9.5 M 9.5 13 V 9.5 H 13",
        glyph: "\u{bd}",
    },
    Icon {
        name: "enlarge",
        path: "M 7 7 L 2.5 2.5 M 2.5 6 V 2.5 H 6 M 9 9 L 13.5 13.5 M 13.5 10 V 13.5 H 10",
        glyph: "2\u{d7}",
    },
    Icon {
        name: "line",
        path: "M 3 13 L 13 3",
        glyph: "/",
    },
    Icon {
        name: "rectangle",
        path: "M 2.5 4 H 13.5 V 12 H 2.5 Z",
        glyph: "\u{25ad}",
    },
    Icon {
        name: "ellipse",
        path: "M 8 4 C 11.5 4 14 5.8 14 8 C 14 10.2 11.5 12 8 12 C 4.5 12 2 10.2 2 8 C 2 5.8 4.5 4 8 4 Z",
        glyph: "\u{2b2d}",
    },
    Icon {
        name: "pen",
        path: "M 3 13 L 4 9.5 L 11 2.5 L 13.5 5 L 6.5 12 Z M 9.5 4 L 12 6.5",
        glyph: "\u{270e}",
    },
    Icon {
        name: "marker",
        path: "M 8 2 C 11.3 2 14 4.7 14 8 C 14 11.3 11.3 14 8 14 C 4.7 14 2 11.3 2 8 C 2 4.7 4.7 2 8 2 Z M 6.8 6.2 L 8.3 5 V 11",
        glyph: "\u{2460}",
    },
    Icon {
        name: "text",
        path: "M 3 3.5 H 13 M 8 3.5 V 13 M 3 3.5 V 5.5 M 13 3.5 V 5.5 M 6.5 13 H 9.5",
        glyph: "T",
    },
    Icon {
        name: "soften",
        path: "M 8 2 C 10 5 12 7 12 9.8 C 12 12.2 10.2 14 8 14 C 5.8 14 4 12.2 4 9.8 C 4 7 6 5 8 2 Z",
        glyph: "\u{25cc}",
    },
    Icon {
        name: "pixelate",
        path: "M 2.5 2.5 H 6.5 V 6.5 H 2.5 Z M 9.5 2.5 H 13.5 V 6.5 H 9.5 Z M 2.5 9.5 H 6.5 V 13.5 H 2.5 Z M 9.5 9.5 H 13.5 V 13.5 H 9.5 Z",
        glyph: "\u{25a6}",
    },
    Icon {
        name: "fit-width",
        path: "M 2 3 V 13 M 14 3 V 13 M 4.5 8 H 11.5 M 6.5 6 L 4.5 8 L 6.5 10 M 9.5 6 L 11.5 8 L 9.5 10",
        glyph: "\u{2194}",
    },
    Icon {
        name: "fit-page",
        path: "M 4 2 H 12 V 14 H 4 Z M 8 4.5 V 11.5 M 6.3 6 L 8 4.5 L 9.7 6 M 6.3 10 L 8 11.5 L 9.7 10",
        glyph: "\u{2195}",
    },
    Icon {
        name: "close",
        path: "M 3 3 L 13 13 M 13 3 L 3 13",
        glyph: "\u{d7}",
    },
    Icon {
        name: "plus",
        path: "M 8 3 V 13 M 3 8 H 13",
        glyph: "+",
    },
    Icon {
        name: "chevron-right",
        path: "M 6 3 L 11 8 L 6 13",
        glyph: "\u{25b8}",
    },
    Icon {
        name: "chevron-left",
        path: "M 10 3 L 5 8 L 10 13",
        glyph: "\u{25c2}",
    },
    Icon {
        name: "chevron-down",
        path: "M 3 6 L 8 11 L 13 6",
        glyph: "\u{25be}",
    },
    Icon {
        name: "search",
        path: "M 7 2.5 C 9.5 2.5 11.5 4.5 11.5 7 C 11.5 9.5 9.5 11.5 7 11.5 C 4.5 11.5 2.5 9.5 2.5 7 C 2.5 4.5 4.5 2.5 7 2.5 Z M 10.5 10.5 L 14 14",
        glyph: "/",
    },
    Icon {
        name: "check",
        path: "M 3 8.5 L 6.5 12 L 13 4",
        glyph: "\u{2713}",
    },
    Icon {
        name: "menu",
        path: "M 2 4 H 14 M 2 8 H 14 M 2 12 H 14",
        glyph: "\u{2261}",
    },
    Icon {
        name: "folder",
        path: "M 2 4 H 6.5 L 8 6 H 14 V 13 H 2 Z",
        glyph: "\u{25a4}",
    },
    // The top-row save controls: a circular clock arrow for Autosave, a save bolt for Instant
    // save and a floppy disk for Save.
    Icon {
        name: "autosave",
        path: "M 13.5 8 C 13.5 11 11 13.5 8 13.5 C 5 13.5 2.5 11 2.5 8 C 2.5 5 5 2.5 8 2.5 C 10 2.5 11.7 3.5 12.8 5 M 13 2.5 V 5.2 H 10.3 M 8 5 V 8.5 L 10.5 10",
        glyph: "\u{21bb}",
    },
    Icon {
        name: "instant-save",
        path: "M 9 1.5 L 3.5 9 H 7.5 L 6.5 14.5 L 13 7 H 8.5 Z",
        glyph: "\u{26a1}",
    },
    Icon {
        name: "save",
        path: "M 2.5 2.5 H 10.5 L 13.5 5.5 V 13.5 H 2.5 Z M 5 2.5 V 5.5 H 10 V 2.5 M 5 9 H 11 V 13.5 H 5 Z",
        glyph: "\u{1f4be}",
    },
    Icon {
        name: "file",
        path: "M 4 2 H 9.5 L 12 4.5 V 14 H 4 Z",
        glyph: "\u{b7}",
    },
    Icon {
        name: "file-plus",
        path: "M 12 8 V 4.5 L 9.5 2 H 4 V 14 H 8 M 12 10 V 15 M 9.5 12.5 H 14.5",
        glyph: "+",
    },
    Icon {
        name: "folder-plus",
        path: "M 14 9 V 6 H 8 L 6.5 4 H 2 V 13 H 8 M 12 10 V 15 M 9.5 12.5 H 14.5",
        glyph: "+",
    },
    Icon {
        name: "graph",
        path: "M 4 4 L 12 6 L 8 12 Z",
        glyph: "\u{25c7}",
    },
    Icon {
        name: "settings",
        path: "M 2 5 H 14 M 2 11 H 14 M 6 3 V 7 M 10 9 V 13",
        glyph: "\u{2699}",
    },
    Icon {
        name: "more",
        path: "M 3 8 H 3.5 M 8 8 H 8.5 M 12.5 8 H 13",
        glyph: "\u{2026}",
    },
    // D192: the compact formatting row. Every icon is hand-drawn vector data on the same grid,
    // with a text stand-in where a letter reads better than a picture (H1, B, $, ...).
    Icon {
        name: "undo",
        path: "M 6 4 L 2 8 L 6 12 M 2 8 H 10 C 13 8 14 10 14 13",
        glyph: "\u{21b6}",
    },
    Icon {
        name: "redo",
        path: "M 10 4 L 14 8 L 10 12 M 14 8 H 6 C 3 8 2 10 2 13",
        glyph: "\u{21b7}",
    },
    Icon {
        name: "clear",
        path: "M 3 11 L 10 4 L 14 8 L 8 14 H 4 Z M 7 14 H 14",
        glyph: "\u{d7}",
    },
    Icon {
        name: "bold",
        path: "M 4 3 H 9 C 12 3 13 5 12 7 C 13 9 12 12 9 12 H 4 Z M 7 3 V 12",
        glyph: "B",
    },
    Icon {
        name: "italic",
        path: "M 6 3 H 12 M 4 13 H 10 M 9 3 L 7 13",
        glyph: "I",
    },
    Icon {
        name: "strike",
        path: "M 4 4 H 12 M 4 12 H 12 M 8 2 V 14",
        glyph: "S",
    },
    Icon {
        name: "underline",
        path: "M 4 3 V 9 C 4 12 12 12 12 9 V 3 M 3 14 H 13",
        glyph: "U",
    },
    Icon {
        name: "highlight",
        path: "M 3 10 L 9 4 L 13 8 L 7 14 Z M 2 15 H 14 M 5 8 L 8 11",
        glyph: "==",
    },
    Icon {
        name: "code",
        path: "M 6 4 L 2 8 L 6 12 M 10 4 L 14 8 L 10 12",
        glyph: "`",
    },
    Icon {
        name: "fence",
        path: "M 3 3 H 13 V 13 H 3 Z M 6 6 L 4 8 L 6 10 M 10 6 L 12 8 L 10 10",
        glyph: "{}",
    },
    Icon {
        name: "link",
        path: "M 7 9 L 9 7 M 5 7 L 3 9 C 2 10 2 12 3 13 C 4 14 6 14 7 13 L 9 11 M 11 9 L 13 7 C 14 6 14 4 13 3 C 12 2 10 2 9 3 L 7 5",
        glyph: "\u{1f517}",
    },
    Icon {
        name: "wikilink",
        path: "M 2 4 H 6 V 12 H 2 Z M 10 4 H 14 V 12 H 10 Z M 7 8 H 9",
        glyph: "[[]]",
    },
    Icon {
        name: "image",
        path: "M 2 3 H 14 V 13 H 2 Z M 2 10 L 6 6 L 9 9 L 11 7 L 14 10",
        glyph: "\u{25a0}",
    },
    Icon {
        name: "footnote",
        path: "M 2 12 H 9 M 11 3 L 12 2 V 7 M 11 7 H 13",
        glyph: "[^]",
    },
    Icon {
        name: "heading",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H",
    },
    // D223: each level is its own icon so H1–H6 are told apart on the row instead of six identical
    // "H" boxes. The level is the text stand-in; the path stays the plain H for any stroked use.
    Icon {
        name: "heading-1",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H1",
    },
    Icon {
        name: "heading-2",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H2",
    },
    Icon {
        name: "heading-3",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H3",
    },
    Icon {
        name: "heading-4",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H4",
    },
    Icon {
        name: "heading-5",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H5",
    },
    Icon {
        name: "heading-6",
        path: "M 2 3 V 13 M 8 3 V 13 M 2 8 H 8",
        glyph: "H6",
    },
    Icon {
        name: "paragraph",
        path: "M 5 13 C 8 11 8 5 10 3 M 10 3 C 12 5 12 9 10 11 C 9 12 7 12 6 11",
        glyph: "\u{b6}",
    },
    Icon {
        name: "bullet",
        path: "M 3 4 H 3.5 M 3 8 H 3.5 M 3 12 H 3.5 M 6 4 H 14 M 6 8 H 14 M 6 12 H 14",
        glyph: "\u{2022}",
    },
    Icon {
        name: "numbered",
        path: "M 2 3 L 3 2 V 5 M 2 7 H 4 L 2 9.5 H 4 M 2 11 H 4 L 3 12.5 L 4 14 H 2 M 6 4 H 14 M 6 8 H 14 M 6 12 H 14",
        glyph: "1.",
    },
    Icon {
        name: "task",
        path: "M 2 4 H 6 V 8 H 2 Z M 9 5 H 14 M 9 9 H 14 M 3 11 L 5 13 L 8 9",
        glyph: "\u{2611}",
    },
    Icon {
        name: "outline",
        path: "M 3 4 H 13 M 5 8 H 13 M 7 12 H 13",
        glyph: "\u{2261}",
    },
    Icon {
        name: "tag",
        path: "M 2 2 H 8 L 14 8 L 8 14 L 2 8 Z M 5 5 V 5.2",
        glyph: "#",
    },
    Icon {
        name: "properties",
        path: "M 3 4 V 4.2 M 6 4 H 13 M 3 8 V 8.2 M 6 8 H 13 M 3 12 V 12.2 M 6 12 H 13",
        glyph: "\u{2630}",
    },
    Icon {
        name: "history",
        path: "M 8 2 C 11.3 2 14 4.7 14 8 C 14 11.3 11.3 14 8 14 C 4.7 14 2 11.3 2 8 C 2 4.7 4.7 2 8 2 Z M 8 5 V 8 L 10.5 10",
        glyph: "\u{21ba}",
    },
    Icon {
        name: "info",
        path: "M 8 2 C 11.3 2 14 4.7 14 8 C 14 11.3 11.3 14 8 14 C 4.7 14 2 11.3 2 8 C 2 4.7 4.7 2 8 2 Z M 8 7.5 V 11 M 8 5 V 5.2",
        glyph: "\u{2139}",
    },
    Icon {
        name: "warning",
        path: "M 8 2 L 14.5 13.5 H 1.5 Z M 8 6.5 V 9.5 M 8 11.5 V 11.7",
        glyph: "!",
    },
    Icon {
        name: "quote",
        path: "M 4 4 H 8 V 8 H 4 Z M 9 4 H 13 V 8 H 9 Z M 4 12 H 13",
        glyph: "\u{201c}",
    },
    Icon {
        name: "callout",
        path: "M 2 3 H 14 V 13 H 2 Z M 8 6 V 9 M 8 11 H 8.5",
        glyph: "!",
    },
    Icon {
        name: "divider",
        path: "M 2 8 H 14",
        glyph: "\u{2014}",
    },
    Icon {
        name: "indent",
        path: "M 6 4 H 14 M 6 8 H 14 M 6 12 H 14 M 2 6 L 5 8 L 2 10 Z",
        glyph: "\u{2192}",
    },
    Icon {
        name: "outdent",
        path: "M 6 4 H 14 M 6 8 H 14 M 6 12 H 14 M 5 6 L 2 8 L 5 10 Z",
        glyph: "\u{2190}",
    },
    Icon {
        name: "math",
        path: "M 12 3 H 4 L 9 8 L 4 13 H 12",
        glyph: "$",
    },
    Icon {
        name: "formula",
        path: "M 1 9 L 3 8 L 5 14 L 8 2 H 15 M 9 7 L 14 13 M 14 7 L 9 13",
        glyph: "\u{221a}x",
    },
    Icon {
        name: "math-block",
        path: "M 1 1 H 15 V 15 H 1 Z M 12 4 H 4 L 8 8 L 4 12 H 12",
        glyph: "$$",
    },
    Icon {
        name: "table",
        path: "M 2 3 H 14 V 13 H 2 Z M 2 7 H 14 M 2 10 H 14 M 6 3 V 13 M 10 3 V 13",
        glyph: "\u{25a6}",
    },
    Icon {
        name: "row-above",
        path: "M 2 6 H 14 V 13 H 2 Z M 2 9 H 14 M 8 2 V 5 M 6 4 L 8 2 L 10 4",
        glyph: "\u{2191}",
    },
    Icon {
        name: "row-below",
        path: "M 2 3 H 14 V 10 H 2 Z M 2 6 H 14 M 8 11 V 14 M 6 12 L 8 14 L 10 12",
        glyph: "\u{2193}",
    },
    Icon {
        name: "col-left",
        path: "M 6 3 H 14 V 13 H 6 Z M 10 3 V 13 M 5 6 L 3 8 L 5 10",
        glyph: "\u{2190}",
    },
    Icon {
        name: "col-right",
        path: "M 2 3 H 10 V 13 H 2 Z M 6 3 V 13 M 11 6 L 13 8 L 11 10",
        glyph: "\u{2192}",
    },
    Icon {
        name: "delete-row",
        path: "M 2 4 H 14 V 9 H 2 Z M 2 6 H 14 M 11 12 L 13 14 M 13 12 L 11 14",
        glyph: "\u{2715}",
    },
    Icon {
        name: "delete-col",
        path: "M 4 2 H 9 V 14 H 4 Z M 6 2 V 14 M 11 11 L 14 14 M 14 11 L 11 14",
        glyph: "\u{2715}",
    },
    Icon {
        name: "convert-table",
        path: "M 2 4 H 8 V 10 H 2 Z M 9 7 H 14 M 12 4 L 15 7 L 12 10",
        glyph: "\u{21c4}",
    },
    Icon {
        name: "chart",
        path: "M 2 13 V 9 H 5 V 13 M 7 13 V 5 H 10 V 13 M 12 13 V 7 H 15 V 13",
        glyph: "\u{1f4ca}",
    },
    Icon {
        name: "query",
        path: "M 3 4 H 13 V 12 H 3 Z M 6 7 H 10 M 6 9 H 9",
        glyph: "?",
    },
    Icon {
        name: "shape",
        path: "M 8 2 L 14 8 L 8 14 L 2 8 Z",
        glyph: "\u{25c7}",
    },
    // D223: an SVG block is a vector drawing, not a generic shape: a curve with two control nodes.
    Icon {
        name: "vector",
        path: "M 1 11 H 3 V 13 H 1 Z M 10 2 H 12 V 4 H 10 Z M 2 12 C 3 7 6 4 11 3",
        glyph: "\u{2b1a}",
    },
    Icon {
        name: "html",
        path: "M 5 5 L 2 8 L 5 11 M 11 5 L 14 8 L 11 11 M 9 3 L 7 13",
        glyph: "<>",
    },
    Icon {
        name: "date",
        path: "M 2 4 H 14 V 14 H 2 Z M 2 7 H 14 M 5 2 V 5 M 11 2 V 5",
        glyph: "\u{1f4c5}",
    },
    // D192 follow-up: the table operations that existed in md-transforms but had no button.
    Icon {
        name: "move-row-up",
        path: "M 3 6 L 8 2 L 13 6 M 2 9 H 14 M 2 13 H 14",
        glyph: "\u{2191}",
    },
    Icon {
        name: "move-row-down",
        path: "M 3 10 L 8 14 L 13 10 M 2 3 H 14 M 2 7 H 14",
        glyph: "\u{2193}",
    },
    Icon {
        name: "move-col-left",
        path: "M 6 3 L 2 8 L 6 13 M 9 2 V 14 M 13 2 V 14",
        glyph: "\u{2190}",
    },
    Icon {
        name: "move-col-right",
        path: "M 10 3 L 14 8 L 10 13 M 3 2 V 14 M 7 2 V 14",
        glyph: "\u{2192}",
    },
    Icon {
        name: "align-none",
        path: "M 3 4 H 13 M 3 8 H 13 M 3 12 H 13",
        glyph: "\u{2261}",
    },
    Icon {
        name: "align-left",
        path: "M 2 4 H 13 M 2 8 H 9 M 2 12 H 13",
        glyph: "\u{2261}",
    },
    Icon {
        name: "align-center",
        path: "M 2 4 H 14 M 5 8 H 11 M 2 12 H 14",
        glyph: "\u{2261}",
    },
    Icon {
        name: "align-right",
        path: "M 3 4 H 14 M 7 8 H 14 M 3 12 H 14",
        glyph: "\u{2261}",
    },
    Icon {
        name: "sort-asc",
        path: "M 4 3 V 13 M 2 11 L 4 13 L 6 11 M 9 4 H 14 M 9 8 H 13 M 9 12 H 12",
        glyph: "A\u{2193}",
    },
    Icon {
        name: "sort-desc",
        path: "M 4 13 V 3 M 2 5 L 4 3 L 6 5 M 9 4 H 12 M 9 8 H 13 M 9 12 H 14",
        glyph: "A\u{2191}",
    },
    Icon {
        name: "table-format",
        path: "M 10 2 L 14 6 L 12 8 L 9 5 M 9 5 L 3 11 L 2 14 L 5 13 L 11 7",
        glyph: "\u{2699}",
    },
    // The Insert group (0.5.4).
    Icon {
        name: "pdf",
        path: "M 4 2 H 9.5 L 12.5 5 V 14 H 4 Z M 9.5 2 V 5 H 12.5 M 6 8 H 10.5 M 6 11 H 10.5",
        glyph: "P",
    },
    Icon {
        name: "flow",
        path: "M 5.5 2 H 10.5 V 5.5 H 5.5 Z M 1.5 10.5 H 6.5 V 14 H 1.5 Z M 9.5 10.5 H 14.5 V 14 H 9.5 Z M 8 5.5 V 8 M 4 10.5 V 8 H 12 V 10.5",
        glyph: "\u{2442}",
    },
    Icon {
        name: "boxes",
        path: "M 2 2 H 8 V 7 H 2 Z M 8 9 H 14 V 14 H 8 Z M 5 7 V 11.5 H 8",
        glyph: "\u{25a3}",
    },
    Icon {
        name: "board",
        path: "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 4 5 H 7.5 V 8 H 4 Z M 9 8.5 H 12 V 11 H 9 Z",
        glyph: "\u{25a6}",
    },
    Icon {
        name: "attach",
        path: "M 12.5 7 L 7.5 12 C 6 13.5 3.8 13.5 2.8 12.2 C 1.8 11 2 9.4 3.2 8.2 L 8.5 3 C 9.6 2 11.2 2 12 3 C 12.8 4 12.7 5.2 11.8 6.1 L 6.8 11 C 6.2 11.6 5.4 11.5 5 11 C 4.6 10.5 4.7 9.9 5.2 9.4 L 9.8 4.8",
        glyph: "\u{1f4ce}",
    },
    Icon {
        name: "chevron-up",
        path: "M 4 10 L 8 6 L 12 10",
        glyph: "\u{25b4}",
    },
];

/// Icons whose letter reads better on the row than a stroked picture.
pub const GLYPH_ONLY_ICONS: &[&str] = &[
    "bold",
    "italic",
    "strike",
    "underline",
    "heading",
    "heading-1",
    "heading-2",
    "heading-3",
    "heading-4",
    "heading-5",
    "heading-6",
    "paragraph",
];

/// Whether the button draws its text stand-in rather than a stroked icon.
pub fn is_glyph_only(name: &str) -> bool {
    GLYPH_ONLY_ICONS.contains(&name)
}

/// An SVG data document for the icon, tinted with `color` (`0xRRGGBB`). Vector only (HC-8).
pub fn icon_svg(name: &str, color: u32) -> Option<String> {
    let icon = icon(name)?;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"#{color:06x}\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{}\"/></svg>",
        icon.path
    ))
}

/// The icon called `name`.
pub fn icon(name: &str) -> Option<&'static Icon> {
    ICONS.iter().find(|i| i.name == name)
}

/// One step of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSeg {
    /// Start a new subpath.
    Move(f32, f32),
    /// A straight line.
    Line(f32, f32),
    /// A cubic curve: two control points and the end.
    Cubic([f32; 6]),
    /// Close the subpath.
    Close,
}

/// Parse path data.
pub fn parse_path(d: &str) -> Result<Vec<PathSeg>, String> {
    let tokens: Vec<&str> = d.split_whitespace().collect();
    let mut i = 0usize;
    let mut cx = 0f32;
    let mut cy = 0f32;
    let mut out = Vec::new();
    let num = |i: &mut usize| -> Result<f32, String> {
        let t = tokens
            .get(*i)
            .ok_or_else(|| "a number is missing".to_string())?;
        *i += 1;
        t.parse::<f32>()
            .map_err(|_| format!("`{t}` is not a number"))
    };
    while i < tokens.len() {
        let command = tokens[i];
        i += 1;
        match command {
            "M" => {
                cx = num(&mut i)?;
                cy = num(&mut i)?;
                out.push(PathSeg::Move(cx, cy));
            }
            "L" => {
                cx = num(&mut i)?;
                cy = num(&mut i)?;
                out.push(PathSeg::Line(cx, cy));
            }
            "H" => {
                cx = num(&mut i)?;
                out.push(PathSeg::Line(cx, cy));
            }
            "V" => {
                cy = num(&mut i)?;
                out.push(PathSeg::Line(cx, cy));
            }
            "C" => {
                let mut v = [0f32; 6];
                for slot in &mut v {
                    *slot = num(&mut i)?;
                }
                cx = v[4];
                cy = v[5];
                out.push(PathSeg::Cubic(v));
            }
            "Z" => out.push(PathSeg::Close),
            other => return Err(format!("unknown path command `{other}`")),
        }
    }
    Ok(out)
}
