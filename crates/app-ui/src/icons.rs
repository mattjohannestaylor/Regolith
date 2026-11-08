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
    Icon {
        name: "file",
        path: "M 4 2 H 9.5 L 12 4.5 V 14 H 4 Z",
        glyph: "\u{b7}",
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
];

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
