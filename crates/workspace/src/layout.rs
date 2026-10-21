//! The layout file `.regolith/state.toml` (REQ-WIN-6): a flat, deterministic TOML subset.
//!
//! ```text
//! [[window]]
//! geometry = "x,y,width,height,maximized"
//!
//! [[node]]            nodes of the pane tree in pre-order: a split is followed by its two children
//! kind = "split"
//! direction = "horizontal"
//! ratio = 0.25
//!
//! [[node]]
//! kind = "leaf"
//! active = 1
//!
//! [[tab]]             tabs belong to the leaf before them
//! path = "a.md"
//! mode = "live"
//! selections = "3:5;7:7"
//! scroll = 0.5
//! folds = "4-9;20-31"
//! ```
//! Keys and tables from a newer version are ignored; text that is not this subset is an error.

use regolith_markdown_editor_core::{EditorMode, Selection};
use regolith_markdown_vault_core::VaultPath;

use crate::contract::{
    Geometry, PaneLayout, PaneNode, SplitDirection, TabLayout, VaultLayout, WindowLayout,
    WorkspaceError,
};

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn mode_name(m: EditorMode) -> &'static str {
    match m {
        EditorMode::LivePreview => "live",
        EditorMode::Source => "source",
        EditorMode::Reading => "reading",
    }
}

fn write_node(node: &PaneNode, out: &mut String) {
    out.push_str("\n[[node]]\n");
    match node {
        PaneNode::Leaf(pane) => {
            out.push_str(&format!("kind = \"leaf\"\nactive = {}\n", pane.active));
            for tab in &pane.tabs {
                out.push_str("\n[[tab]]\n");
                out.push_str(&format!("path = {}\n", quote(tab.path.as_str())));
                out.push_str(&format!("mode = \"{}\"\n", mode_name(tab.mode)));
                let sels: Vec<String> = tab
                    .selections
                    .iter()
                    .map(|s| format!("{}:{}", s.anchor, s.head))
                    .collect();
                out.push_str(&format!("selections = \"{}\"\n", sels.join(";")));
                out.push_str(&format!("scroll = {:?}\n", tab.scroll));
                let folds: Vec<String> = tab.folds.iter().map(|f| format!("{}-{}", f.start, f.end)).collect();
                out.push_str(&format!("folds = \"{}\"\n", folds.join(";")));
            }
        }
        PaneNode::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let d = match direction {
                SplitDirection::Horizontal => "horizontal",
                SplitDirection::Vertical => "vertical",
            };
            out.push_str(&format!("kind = \"split\"\ndirection = \"{d}\"\nratio = {ratio:?}\n"));
            write_node(first, out);
            write_node(second, out);
        }
    }
}

/// Write a layout. The same layout always gives the same text.
pub(crate) fn to_toml(layout: &VaultLayout) -> String {
    let mut out = String::from("# Regolith window layout. Written by the application.\n");
    for w in &layout.windows {
        out.push_str("\n[[window]]\n");
        if let Some(g) = w.geometry {
            out.push_str(&format!(
                "geometry = \"{},{},{},{},{}\"\n",
                g.x, g.y, g.width, g.height, g.maximized
            ));
        }
        write_node(&w.root, &mut out);
    }
    out
}

fn err(msg: impl Into<String>) -> WorkspaceError {
    WorkspaceError::Layout(msg.into())
}

fn unquote(v: &str) -> Result<String, WorkspaceError> {
    let v = v.trim();
    let inner = v
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .ok_or_else(|| err(format!("a string was expected, found {v}")))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(match chars.next() {
                Some('n') => '\n',
                Some('"') => '"',
                Some('\\') => '\\',
                _ => return Err(err("unknown escape")),
            });
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

#[derive(Default)]
struct RawTab {
    path: Option<String>,
    mode: Option<String>,
    selections: String,
    scroll: f32,
    folds: String,
}

#[derive(Default)]
struct RawNode {
    kind: String,
    direction: String,
    ratio: f32,
    active: usize,
    tabs: Vec<RawTab>,
}

#[derive(Default)]
struct RawWindow {
    geometry: Option<Geometry>,
    nodes: Vec<RawNode>,
}

fn parse_geometry(v: &str) -> Result<Geometry, WorkspaceError> {
    let s = unquote(v)?;
    let p: Vec<&str> = s.split(',').collect();
    if p.len() != 5 {
        return Err(err("geometry needs five numbers"));
    }
    let n = |i: usize| -> Result<i64, WorkspaceError> {
        p[i].trim().parse().map_err(|_| err("bad geometry number"))
    };
    Ok(Geometry {
        x: n(0)? as i32,
        y: n(1)? as i32,
        width: n(2)? as u32,
        height: n(3)? as u32,
        maximized: p[4].trim() == "true",
    })
}

fn build_tree(nodes: &[RawNode], at: &mut usize) -> Result<PaneNode, WorkspaceError> {
    let n = nodes.get(*at).ok_or_else(|| err("the pane tree ends too soon"))?;
    *at += 1;
    match n.kind.as_str() {
        "leaf" => {
            let mut tabs = Vec::new();
            for t in &n.tabs {
                let path = t.path.as_deref().ok_or_else(|| err("a tab needs a path"))?;
                let mode = match t.mode.as_deref() {
                    Some("source") => EditorMode::Source,
                    Some("reading") => EditorMode::Reading,
                    _ => EditorMode::LivePreview,
                };
                let selections = t
                    .selections
                    .split(';')
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        let (a, h) = s.split_once(':').ok_or_else(|| err("bad selection"))?;
                        Ok(Selection {
                            anchor: a.parse().map_err(|_| err("bad selection"))?,
                            head: h.parse().map_err(|_| err("bad selection"))?,
                        })
                    })
                    .collect::<Result<Vec<_>, WorkspaceError>>()?;
                let folds = t
                    .folds
                    .split(';')
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        let (a, b) = s.split_once('-').ok_or_else(|| err("bad fold"))?;
                        Ok(a.parse().map_err(|_| err("bad fold"))?..b.parse().map_err(|_| err("bad fold"))?)
                    })
                    .collect::<Result<Vec<_>, WorkspaceError>>()?;
                tabs.push(TabLayout {
                    path: VaultPath::new(path).map_err(|e| err(format!("{e:?}")))?,
                    mode,
                    selections,
                    scroll: t.scroll,
                    folds,
                });
            }
            Ok(PaneNode::Leaf(PaneLayout { tabs, active: n.active }))
        }
        "split" => {
            let direction = match n.direction.as_str() {
                "horizontal" => SplitDirection::Horizontal,
                "vertical" => SplitDirection::Vertical,
                other => return Err(err(format!("unknown split direction {other}"))),
            };
            let first = build_tree(nodes, at)?;
            let second = build_tree(nodes, at)?;
            Ok(PaneNode::Split {
                direction,
                ratio: n.ratio,
                first: Box::new(first),
                second: Box::new(second),
            })
        }
        other => Err(err(format!("unknown node kind {other:?}"))),
    }
}

/// Read a layout.
pub(crate) fn from_toml(text: &str) -> Result<VaultLayout, WorkspaceError> {
    #[derive(PartialEq)]
    enum In {
        Top,
        Window,
        Node,
        Tab,
        Other,
    }
    let mut windows: Vec<RawWindow> = Vec::new();
    let mut state = In::Top;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            state = match line {
                "[[window]]" => {
                    windows.push(RawWindow::default());
                    In::Window
                }
                "[[node]]" => {
                    windows.last_mut().ok_or_else(|| err("a node outside a window"))?.nodes.push(RawNode::default());
                    In::Node
                }
                "[[tab]]" => {
                    let node = windows
                        .last_mut()
                        .and_then(|w| w.nodes.last_mut())
                        .ok_or_else(|| err("a tab outside a node"))?;
                    node.tabs.push(RawTab::default());
                    In::Tab
                }
                l if l.starts_with("[[") && l.ends_with("]]") && !l.starts_with("[[[") && l.len() > 4 => In::Other,
                other => return Err(err(format!("cannot read the line {other:?}"))),
            };
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| err(format!("cannot read the line {line:?}")))?;
        let (key, value) = (key.trim(), value.trim());
        match state {
            In::Window => {
                if key == "geometry" {
                    windows.last_mut().ok_or_else(|| err("no window"))?.geometry = Some(parse_geometry(value)?);
                }
            }
            In::Node => {
                let n = windows.last_mut().and_then(|w| w.nodes.last_mut()).ok_or_else(|| err("no node"))?;
                match key {
                    "kind" => n.kind = unquote(value)?,
                    "direction" => n.direction = unquote(value)?,
                    "ratio" => n.ratio = value.parse().map_err(|_| err("bad ratio"))?,
                    "active" => n.active = value.parse().map_err(|_| err("bad active"))?,
                    _ => {}
                }
            }
            In::Tab => {
                let t = windows
                    .last_mut()
                    .and_then(|w| w.nodes.last_mut())
                    .and_then(|n| n.tabs.last_mut())
                    .ok_or_else(|| err("no tab"))?;
                match key {
                    "path" => t.path = Some(unquote(value)?),
                    "mode" => t.mode = Some(unquote(value)?),
                    "selections" => t.selections = unquote(value)?,
                    "scroll" => t.scroll = value.parse().map_err(|_| err("bad scroll"))?,
                    "folds" => t.folds = unquote(value)?,
                    _ => {}
                }
            }
            In::Top | In::Other => {}
        }
    }
    let mut out = VaultLayout::default();
    for w in &windows {
        let mut at = 0;
        let root = build_tree(&w.nodes, &mut at)?;
        out.windows.push(WindowLayout {
            geometry: w.geometry,
            root,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_damaged_text() {
        assert_eq!(from_toml(""), Ok(VaultLayout::default()));
        assert!(from_toml("[[[ not toml").is_err());
        assert_eq!(from_toml("future = 1\n"), Ok(VaultLayout::default()));
    }

    #[test]
    fn a_simple_layout_round_trips() {
        let layout = VaultLayout {
            windows: vec![WindowLayout {
                geometry: None,
                root: PaneNode::Leaf(PaneLayout {
                    tabs: vec![],
                    active: 0,
                }),
            }],
        };
        assert_eq!(from_toml(&to_toml(&layout)), Ok(layout));
    }
}
