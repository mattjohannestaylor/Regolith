//! The layout file `.regolith/state.toml` (REQ-WIN-6): a flat, deterministic TOML subset.
//!
//! ```text
//! [[window]]
//! geometry = "x,y,width,height,maximized"
//! sidebar = "outline"
//! files_width = 260.0
//! files_collapsed = false
//! outline_width = 260.0
//! outline_collapsed = false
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
//! ```
//!
//! A tab's legacy `folds = "4-9;20-31"` byte-range key (written by older versions) is still read
//! and ignored, like any key this version does not know; it is no longer written.
//!
//! Keys and tables from a newer version are ignored; text that is not this subset is an error.

use regolith_markdown_editor_core::{EditorMode, Selection};
use regolith_markdown_vault_core::VaultPath;

use crate::contract::{
    CalloutFold, DEFAULT_PANEL_WIDTH, Geometry, NoteFolds, PaneLayout, PaneNode, SplitDirection,
    TabLayout, VaultLayout, WindowLayout, WorkspaceError,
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
            out.push_str(&format!(
                "kind = \"split\"\ndirection = \"{d}\"\nratio = {ratio:?}\n"
            ));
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
        if let Some(tab) = &w.sidebar {
            out.push_str(&format!("sidebar = {}\n", quote(tab)));
        }
        // D277: the side panes' widths and rails, always written so a restored window opens the same.
        out.push_str(&format!("files_width = {:?}\n", w.files_width));
        out.push_str(&format!("files_collapsed = {}\n", w.files_collapsed));
        out.push_str(&format!("outline_width = {:?}\n", w.outline_width));
        out.push_str(&format!("outline_collapsed = {}\n", w.outline_collapsed));
        write_node(&w.root, &mut out);
    }
    for note in &layout.note_folds {
        if note.headings.is_empty() && note.callouts.is_empty() {
            continue;
        }
        out.push_str("\n[[fold]]\n");
        out.push_str(&format!("path = {}\n", quote(note.path.as_str())));
        if !note.headings.is_empty() {
            let headings: Vec<String> = note.headings.iter().map(|h| quote(h)).collect();
            out.push_str(&format!("headings = [{}]\n", headings.join(", ")));
        }
        if !note.callouts.is_empty() {
            // `c` for collapsed, `o` for open, then the key: the order of the list is kept.
            let items: Vec<String> = note
                .callouts
                .iter()
                .map(|c| quote(&format!("{}{}", if c.collapsed { 'c' } else { 'o' }, c.key)))
                .collect();
            out.push_str(&format!("callouts = [{}]\n", items.join(", ")));
        }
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

/// A list of quoted strings, `["a", "b\\"c"]`, as `quote` writes them. A trailing comma is accepted.
fn unquote_list(v: &str) -> Result<Vec<String>, WorkspaceError> {
    let v = v.trim();
    let inner = v
        .strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .ok_or_else(|| err(format!("a list was expected, found {v}")))?
        .trim();
    let mut items = Vec::new();
    let mut rest = inner;
    while !rest.is_empty() {
        let body = rest
            .strip_prefix('"')
            .ok_or_else(|| err("a string was expected in a list"))?;
        let mut end = None;
        let mut escaped = false;
        for (i, c) in body.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                end = Some(i);
                break;
            }
        }
        let end = end.ok_or_else(|| err("an unclosed string in a list"))?;
        items.push(unquote(&format!("\"{}\"", &body[..end]))?);
        rest = body[end + 1..].trim_start();
        if rest.is_empty() {
            break;
        }
        rest = rest
            .strip_prefix(',')
            .ok_or_else(|| err("a comma was expected in a list"))?
            .trim_start();
    }
    Ok(items)
}

#[derive(Default)]
struct RawFold {
    path: Option<String>,
    headings: Vec<String>,
    callouts: Vec<String>,
}

#[derive(Default)]
struct RawTab {
    path: Option<String>,
    mode: Option<String>,
    selections: String,
    scroll: f32,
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
    sidebar: Option<String>,
    files_width: Option<f32>,
    files_collapsed: Option<bool>,
    outline_width: Option<f32>,
    outline_collapsed: Option<bool>,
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
    // Values the writer cannot produce sanitize instead of rejecting the whole layout
    // (Vault D9-layout, owner option B): an out-of-range or negative width/height becomes
    // 0, which the window-open positivity gate already turns into centered bounds.
    Ok(Geometry {
        x: i32::try_from(n(0)?).unwrap_or(0),
        y: i32::try_from(n(1)?).unwrap_or(0),
        width: u32::try_from(n(2)?).unwrap_or(0),
        height: u32::try_from(n(3)?).unwrap_or(0),
        maximized: p[4].trim() == "true",
    })
}

fn build_tree(nodes: &[RawNode], at: &mut usize) -> Result<PaneNode, WorkspaceError> {
    let n = nodes
        .get(*at)
        .ok_or_else(|| err("the pane tree ends too soon"))?;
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
                tabs.push(TabLayout {
                    path: VaultPath::new(path).map_err(|e| err(format!("{e:?}")))?,
                    mode,
                    selections,
                    scroll: t.scroll,
                });
            }
            Ok(PaneNode::Leaf(PaneLayout {
                tabs,
                active: n.active,
            }))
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
        Fold,
        Other,
    }
    let mut windows: Vec<RawWindow> = Vec::new();
    let mut raw_folds: Vec<RawFold> = Vec::new();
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
                    windows
                        .last_mut()
                        .ok_or_else(|| err("a node outside a window"))?
                        .nodes
                        .push(RawNode::default());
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
                "[[fold]]" => {
                    raw_folds.push(RawFold::default());
                    In::Fold
                }
                l if l.starts_with("[[")
                    && l.ends_with("]]")
                    && !l.starts_with("[[[")
                    && l.len() > 4 =>
                {
                    In::Other
                }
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
                    windows.last_mut().ok_or_else(|| err("no window"))?.geometry =
                        Some(parse_geometry(value)?);
                } else if key == "sidebar" {
                    windows.last_mut().ok_or_else(|| err("no window"))?.sidebar =
                        Some(unquote(value)?);
                } else if key == "files_width" {
                    // A non-finite saved width becomes the default at build (Vault
                    // D9-layout option B), like the restore-time clamp already does.
                    let w: f32 = value.parse().map_err(|_| err("bad files width"))?;
                    windows
                        .last_mut()
                        .ok_or_else(|| err("no window"))?
                        .files_width = w.is_finite().then_some(w);
                } else if key == "files_collapsed" {
                    windows
                        .last_mut()
                        .ok_or_else(|| err("no window"))?
                        .files_collapsed =
                        Some(value.parse().map_err(|_| err("bad files collapsed"))?);
                } else if key == "outline_width" {
                    let w: f32 = value.parse().map_err(|_| err("bad outline width"))?;
                    windows
                        .last_mut()
                        .ok_or_else(|| err("no window"))?
                        .outline_width = w.is_finite().then_some(w);
                } else if key == "outline_collapsed" {
                    windows
                        .last_mut()
                        .ok_or_else(|| err("no window"))?
                        .outline_collapsed =
                        Some(value.parse().map_err(|_| err("bad outline collapsed"))?);
                }
            }
            In::Node => {
                let n = windows
                    .last_mut()
                    .and_then(|w| w.nodes.last_mut())
                    .ok_or_else(|| err("no node"))?;
                match key {
                    "kind" => n.kind = unquote(value)?,
                    "direction" => n.direction = unquote(value)?,
                    // Non-finite becomes the downstream clamp's own default (0.5); a
                    // finite out-of-range ratio keeps the use-site clamp's policy.
                    "ratio" => {
                        let r: f32 = value.parse().map_err(|_| err("bad ratio"))?;
                        n.ratio = if r.is_finite() { r } else { 0.5 };
                    }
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
                // A legacy tab `folds =` byte-range key falls into the ignored arm below, so
                // files written by older versions still read; it is no longer written.
                match key {
                    "path" => t.path = Some(unquote(value)?),
                    "mode" => t.mode = Some(unquote(value)?),
                    "selections" => t.selections = unquote(value)?,
                    // Scroll goes straight to the scroll handle at restore, so a
                    // non-finite or negative saved value becomes the top (Vault D9-layout).
                    "scroll" => {
                        let s: f32 = value.parse().map_err(|_| err("bad scroll"))?;
                        t.scroll = if s.is_finite() && s >= 0.0 { s } else { 0.0 };
                    }
                    _ => {}
                }
            }
            In::Fold => {
                let f = raw_folds.last_mut().ok_or_else(|| err("no fold"))?;
                match key {
                    "path" => f.path = Some(unquote(value)?),
                    "headings" => f.headings = unquote_list(value)?,
                    "callouts" => f.callouts = unquote_list(value)?,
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
            sidebar: w.sidebar.clone(),
            files_width: w.files_width.unwrap_or(DEFAULT_PANEL_WIDTH),
            files_collapsed: w.files_collapsed.unwrap_or(false),
            outline_width: w.outline_width.unwrap_or(DEFAULT_PANEL_WIDTH),
            outline_collapsed: w.outline_collapsed.unwrap_or(false),
        });
    }
    for f in raw_folds {
        let path = f.path.ok_or_else(|| err("a fold needs a path"))?;
        let mut callouts = Vec::new();
        for item in &f.callouts {
            let (collapsed, key) = if let Some(k) = item.strip_prefix('c') {
                (true, k)
            } else if let Some(k) = item.strip_prefix('o') {
                (false, k)
            } else {
                return Err(err("a callout entry starts with c or o"));
            };
            callouts.push(CalloutFold {
                key: key.to_string(),
                collapsed,
            });
        }
        out.note_folds.push(NoteFolds {
            path: VaultPath::new(&path).map_err(|e| err(format!("{e:?}")))?,
            headings: f.headings,
            callouts,
        });
    }
    Ok(out)
}

impl VaultLayout {
    /// The folded headings stored for `note` (REQ-ED-13); empty when none are stored.
    pub fn folded_headings(&self, note: &VaultPath) -> &[String] {
        match self.note_folds.iter().find(|f| &f.path == note) {
            Some(f) => f.headings.as_slice(),
            None => &[],
        }
    }

    /// The callout states stored for `note` (D92); empty when none are stored.
    pub fn callout_folds(&self, note: &VaultPath) -> &[CalloutFold] {
        match self.note_folds.iter().find(|f| &f.path == note) {
            Some(f) => f.callouts.as_slice(),
            None => &[],
        }
    }

    /// Store `headings` as the folded headings of `note` (REQ-ED-13). Each heading is trimmed; empty headings and
    /// repeats are dropped, the first kept. A note left with no folds loses its entry.
    pub fn set_folded_headings(&mut self, note: &VaultPath, headings: Vec<String>) {
        let mut kept: Vec<String> = Vec::new();
        for h in headings {
            let h = h.trim().to_string();
            if !h.is_empty() && !kept.contains(&h) {
                kept.push(h);
            }
        }
        self.note_entry(note).headings = kept;
        self.prune(note);
    }

    /// Store `callouts` as the callout states of `note` (D92). An empty key is dropped and a repeated key keeps its
    /// first state. A note left with no folds loses its entry.
    pub fn set_callout_folds(&mut self, note: &VaultPath, callouts: Vec<CalloutFold>) {
        let mut kept: Vec<CalloutFold> = Vec::new();
        for c in callouts {
            let key = c.key.trim().to_string();
            if !key.is_empty() && !kept.iter().any(|k| k.key == key) {
                kept.push(CalloutFold {
                    key,
                    collapsed: c.collapsed,
                });
            }
        }
        self.note_entry(note).callouts = kept;
        self.prune(note);
    }

    fn note_entry(&mut self, note: &VaultPath) -> &mut NoteFolds {
        let index = match self.note_folds.iter().position(|f| &f.path == note) {
            Some(i) => i,
            None => {
                self.note_folds.push(NoteFolds {
                    path: note.clone(),
                    headings: Vec::new(),
                    callouts: Vec::new(),
                });
                self.note_folds.len() - 1
            }
        };
        &mut self.note_folds[index]
    }

    fn prune(&mut self, note: &VaultPath) {
        self.note_folds
            .retain(|f| &f.path != note || !(f.headings.is_empty() && f.callouts.is_empty()));
    }
}

#[cfg(test)]
mod d260_tests {
    use super::*;

    #[test]
    fn d260_the_sidebar_tab_round_trips_and_old_files_still_read() {
        let mut layout = VaultLayout {
            windows: vec![WindowLayout {
                geometry: None,
                root: PaneNode::Leaf(PaneLayout {
                    tabs: vec![],
                    active: 0,
                }),
                sidebar: None,
                files_width: DEFAULT_PANEL_WIDTH,
                files_collapsed: false,
                outline_width: DEFAULT_PANEL_WIDTH,
                outline_collapsed: false,
            }],
            note_folds: vec![],
        };
        // A file written before D260 has no `sidebar` line and still reads, with no tab chosen.
        let old = to_toml(&layout);
        assert!(!old.contains("sidebar"));
        assert_eq!(from_toml(&old).expect("read").windows[0].sidebar, None);
        layout.windows[0].sidebar = Some("backlinks".to_string());
        let again = from_toml(&to_toml(&layout)).expect("read back");
        assert_eq!(again.windows[0].sidebar.as_deref(), Some("backlinks"));
    }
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
                sidebar: None,
                files_width: DEFAULT_PANEL_WIDTH,
                files_collapsed: false,
                outline_width: DEFAULT_PANEL_WIDTH,
                outline_collapsed: false,
            }],
            note_folds: vec![],
        };
        assert_eq!(from_toml(&to_toml(&layout)), Ok(layout));
    }

    #[test]
    fn d277_panel_widths_round_trip_and_old_files_get_the_default() {
        let mut layout = VaultLayout {
            windows: vec![WindowLayout {
                geometry: None,
                root: PaneNode::Leaf(PaneLayout {
                    tabs: vec![],
                    active: 0,
                }),
                sidebar: None,
                files_width: DEFAULT_PANEL_WIDTH,
                files_collapsed: false,
                outline_width: DEFAULT_PANEL_WIDTH,
                outline_collapsed: false,
            }],
            note_folds: vec![],
        };
        // A file written before D277 has none of the four lines and reads with the defaults.
        let old = "[[window]]\n\n[[node]]\nkind = \"leaf\"\nactive = 0\n";
        let read = from_toml(old).expect("an old file reads");
        assert_eq!(read.windows[0].files_width, DEFAULT_PANEL_WIDTH);
        assert!(!read.windows[0].files_collapsed);
        assert_eq!(read.windows[0].outline_width, DEFAULT_PANEL_WIDTH);
        assert!(!read.windows[0].outline_collapsed);
        // The four values survive a write and read.
        layout.windows[0].files_width = 340.0;
        layout.windows[0].files_collapsed = true;
        layout.windows[0].outline_width = 410.0;
        layout.windows[0].outline_collapsed = true;
        let text = to_toml(&layout);
        let back = from_toml(&text).expect("read back");
        assert_eq!(back, layout);
        assert_eq!(
            (back.windows[0].files_width, back.windows[0].files_collapsed),
            (340.0, true)
        );
        assert_eq!(
            (
                back.windows[0].outline_width,
                back.windows[0].outline_collapsed
            ),
            (410.0, true)
        );
        // A known key with a value of the wrong type is an error, never a silent default.
        let bad = text.replace("files_width = 340.0", "files_width = wide");
        assert!(matches!(from_toml(&bad), Err(WorkspaceError::Layout(_))));
        let bad = text.replace("outline_collapsed = true", "outline_collapsed = maybe");
        assert!(matches!(from_toml(&bad), Err(WorkspaceError::Layout(_))));
    }

    #[test]
    fn heading_folds_round_trip_with_awkward_text() {
        // Headings may hold quotes, backslashes, separators and brackets. The list is written with the same escapes
        // as a string, so none of them can end the value early (REQ-ED-13).
        let note = VaultPath::new("notes/a b.md").unwrap();
        let headings = vec![
            "## Plans; \"quoted\" = 1, [x]".to_string(),
            "# back\\slash".to_string(),
            "### tail # with hash".to_string(),
        ];
        let mut layout = VaultLayout::default();
        layout.set_folded_headings(&note, headings.clone());
        let text = to_toml(&layout);
        let back = from_toml(&text).unwrap();
        assert_eq!(back, layout);
        assert_eq!(back.folded_headings(&note), &headings[..]);
        assert_eq!(to_toml(&back), text, "the same layout gives the same text");
    }

    #[test]
    fn heading_folds_round_trip_and_a_legacy_byte_fold_key_is_ignored() {
        // Replaces `heading_folds_sit_beside_byte_range_folds` (D7): the byte-range fold field is
        // deleted, so what remains to pin is that keyed heading folds still round-trip (REQ-ED-13)
        // and that a tab's legacy `folds =` key still reads and is ignored.
        let note = VaultPath::new("a.md").unwrap();
        let mut layout = VaultLayout {
            windows: vec![WindowLayout {
                geometry: None,
                root: PaneNode::Leaf(PaneLayout {
                    tabs: vec![TabLayout {
                        path: note.clone(),
                        mode: EditorMode::LivePreview,
                        selections: vec![],
                        scroll: 0.5,
                    }],
                    active: 0,
                }),
                sidebar: None,
                files_width: DEFAULT_PANEL_WIDTH,
                files_collapsed: false,
                outline_width: DEFAULT_PANEL_WIDTH,
                outline_collapsed: false,
            }],
            note_folds: vec![],
        };
        layout.set_folded_headings(&note, vec!["## Intro".to_string()]);
        let text = to_toml(&layout);
        assert!(
            !text.contains("folds ="),
            "byte-range folds are no longer written: {text}"
        );
        let back = from_toml(&text).unwrap();
        assert_eq!(back, layout);
        assert_eq!(back.folded_headings(&note), &["## Intro".to_string()][..]);
        // A file written by an older version carries the byte-range key on the tab: it still
        // reads, the key changes nothing, and rewriting drops it.
        let legacy = text.replace("scroll = 0.5\n", "scroll = 0.5\nfolds = \"4-9;20-31\"\n");
        assert!(
            legacy.contains("folds = \"4-9;20-31\""),
            "the legacy key is present"
        );
        let read = from_toml(&legacy).unwrap();
        assert_eq!(read, layout, "the legacy key is ignored");
        assert_eq!(to_toml(&read), text, "rewriting drops the legacy key");
    }

    #[test]
    fn callout_states_round_trip_in_order_with_awkward_keys() {
        let note = VaultPath::new("a.md").unwrap();
        let mut layout = VaultLayout::default();
        layout.set_callout_folds(
            &note,
            vec![
                CalloutFold {
                    key: "> [!NOTE] a; \"b\" = c".to_string(),
                    collapsed: true,
                },
                CalloutFold {
                    key: "> [!TIP] o, [x]".to_string(),
                    collapsed: false,
                },
                CalloutFold {
                    key: "> [!NOTE] a; \"b\" = c".to_string(),
                    collapsed: false,
                },
            ],
        );
        assert_eq!(
            layout.callout_folds(&note).len(),
            2,
            "a repeated key keeps its first state"
        );
        let back = from_toml(&to_toml(&layout)).unwrap();
        assert_eq!(back, layout);
        assert!(back.callout_folds(&note)[0].collapsed);
        assert!(!back.callout_folds(&note)[1].collapsed);
    }

    #[test]
    fn a_fold_table_without_a_path_or_with_a_bad_list_is_an_error() {
        assert!(from_toml("[[fold]]\nheadings = [\"## a\"]\n").is_err());
        assert!(from_toml("[[fold]]\npath = \"a.md\"\nheadings = nope\n").is_err());
        assert!(from_toml("[[fold]]\npath = \"a.md\"\nheadings = [\"unclosed]\n").is_err());
        let ok = from_toml("[[fold]]\npath = \"a.md\"\nheadings = [\"## a\", ]\n").unwrap();
        assert_eq!(
            ok.folded_headings(&VaultPath::new("a.md").unwrap()),
            &["## a".to_string()][..]
        );
    }

    #[test]
    fn damaged_values_sanitize_per_field_instead_of_discarding_the_layout() {
        // Vault D9-layout (owner option B): values the writer cannot produce are
        // normalized in place; structural errors alone reject the file.
        let text = "\
[[window]]\ngeometry = \"9999999999,-5,-40,-1,false\"\nfiles_width = NaN\nfiles_collapsed = false\noutline_width = inf\noutline_collapsed = false\n\n[[node]]\nkind = \"split\"\ndirection = \"horizontal\"\nratio = NaN\n\n[[node]]\nkind = \"leaf\"\nactive = 0\n\n[[tab]]\npath = \"a.md\"\nmode = \"live\"\nselections = \"\"\nscroll = -12.5\n\n[[node]]\nkind = \"leaf\"\nactive = 0\n";
        let layout = from_toml(text).expect("one damaged layout still parses");
        let window = &layout.windows[0];
        assert_eq!(
            window.geometry,
            Some(Geometry {
                x: 0,
                y: -5,
                width: 0,
                height: 0,
                maximized: false,
            }),
            "out-of-range and negative dimensions become 0 instead of wrapping"
        );
        assert_eq!(window.files_width, DEFAULT_PANEL_WIDTH);
        assert_eq!(window.outline_width, DEFAULT_PANEL_WIDTH);
        let PaneNode::Split { ratio, first, .. } = &window.root else {
            panic!("the split survives");
        };
        assert_eq!(*ratio, 0.5, "a NaN ratio takes the clamp's default");
        let PaneNode::Leaf(pane) = &**first else {
            panic!("the first leaf survives");
        };
        assert_eq!(
            pane.tabs[0].scroll, 0.0,
            "a negative scroll becomes the top"
        );

        let infinite = text
            .replace("ratio = NaN", "ratio = inf")
            .replace("scroll = -12.5", "scroll = inf");
        let layout = from_toml(&infinite).expect("infinite values sanitize the same way");
        let PaneNode::Split { ratio, first, .. } = &layout.windows[0].root else {
            panic!("the split survives");
        };
        assert_eq!(*ratio, 0.5);
        let PaneNode::Leaf(pane) = &**first else {
            panic!("the first leaf survives");
        };
        assert_eq!(pane.tabs[0].scroll, 0.0);
    }
}
