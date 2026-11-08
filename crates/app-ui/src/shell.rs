//! The parts of the shell that are plain functions over models: toolbar, bubble, slash menu, graph
//! scene and list view, adapter choice, theme palette check and the visual-constraint audit.

use std::collections::HashMap;
use std::path::Path;

use regolith_markdown_app_model::{
    Context, Keymap, PaletteItem, Registry, Rgba, Theme, chord_text,
};
use regolith_markdown_editor_core::EditorMode;
use regolith_markdown_graph::{GraphData, NodeKind, Point, Positions};

use crate::contract::{
    AdapterInfo, AdapterKind, GraphListRow, GraphScene, SceneCircle, SceneLabel, SceneLine,
    ToolbarConfig, ToolbarItem, Violation,
};

pub(crate) fn toolbar(
    config: &ToolbarConfig,
    registry: &dyn Registry,
    keymap: &dyn Keymap,
    ctx: &Context,
) -> Vec<ToolbarItem> {
    let mut out: Vec<ToolbarItem> = Vec::new();
    for id in &config.items {
        let item = if id == "|" {
            if matches!(out.last(), None | Some(ToolbarItem::Separator)) {
                continue;
            }
            ToolbarItem::Separator
        } else {
            let Some(spec) = registry.get(id) else {
                continue;
            };
            ToolbarItem::Command {
                id: spec.id.clone(),
                label: spec.label.clone(),
                shortcut: keymap.binding(&spec.id).map(|c| chord_text(&c)),
                enabled: registry.is_enabled(&spec.id, ctx),
            }
        };
        out.push(item);
    }
    while matches!(out.last(), Some(ToolbarItem::Separator)) {
        out.pop();
    }
    out
}

pub(crate) fn bubble(selection_is_empty: bool, mode: EditorMode, pointer_down: bool) -> bool {
    !selection_is_empty && !pointer_down && mode != EditorMode::Reading
}

pub(crate) fn slash(
    query: &str,
    registry: &dyn Registry,
    keymap: &dyn Keymap,
    ctx: &Context,
) -> Vec<PaletteItem> {
    registry
        .palette(query, ctx, keymap)
        .into_iter()
        .filter(|i| i.id.starts_with("block."))
        .collect()
}

pub(crate) fn radius(degree: usize) -> f32 {
    4.0 + 1.5 * (degree as f32).sqrt()
}

fn token(theme: &Theme, name: &str) -> Rgba {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| *c)
        .unwrap_or(Rgba {
            r: 128,
            g: 128,
            b: 128,
            a: 255,
        })
}

fn degrees(data: &GraphData) -> HashMap<&str, usize> {
    let known: std::collections::HashSet<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut d: HashMap<&str, usize> = HashMap::new();
    for e in &data.edges {
        if known.contains(e.from.as_str()) && known.contains(e.to.as_str()) {
            *d.entry(e.from.as_str()).or_default() += 1;
            *d.entry(e.to.as_str()).or_default() += 1;
        }
    }
    d
}

pub(crate) fn scene(
    data: &GraphData,
    positions: &Positions,
    theme: &Theme,
    hovered: Option<&str>,
    active: Option<&str>,
) -> GraphScene {
    let (text, muted, link, border, accent) = (
        token(theme, "text"),
        token(theme, "text-muted"),
        token(theme, "link"),
        token(theme, "border"),
        token(theme, "accent"),
    );
    let at: HashMap<&str, Point> = positions.iter().map(|(id, p)| (id.as_str(), *p)).collect();
    let degree = degrees(data);
    let near: std::collections::HashSet<&str> = match hovered {
        Some(h) => std::iter::once(h)
            .chain(data.edges.iter().filter_map(|e| {
                if e.from == h {
                    Some(e.to.as_str())
                } else if e.to == h {
                    Some(e.from.as_str())
                } else {
                    None
                }
            }))
            .collect(),
        None => std::collections::HashSet::new(),
    };
    let mut out = GraphScene::default();
    for n in &data.nodes {
        let Some(&center) = at.get(n.id.as_str()) else {
            continue;
        };
        let base = match n.kind {
            NodeKind::Note => text,
            NodeKind::Attachment | NodeKind::Ghost => muted,
            NodeKind::Tag => link,
        };
        let fill = if active == Some(n.id.as_str()) {
            accent
        } else if hovered.is_some() && !near.contains(n.id.as_str()) {
            border
        } else {
            base
        };
        let r = radius(degree.get(n.id.as_str()).copied().unwrap_or(0));
        out.circles.push(SceneCircle {
            id: n.id.clone(),
            center,
            radius: r,
            fill,
        });
        out.labels.push(SceneLabel {
            at: Point {
                x: center.x,
                y: center.y + r + 12.0,
            },
            text: n.label.clone(),
            color: if hovered.is_some() && !near.contains(n.id.as_str()) {
                muted
            } else {
                text
            },
        });
    }
    for e in &data.edges {
        let (Some(&from), Some(&to)) = (at.get(e.from.as_str()), at.get(e.to.as_str())) else {
            continue;
        };
        let lit = hovered.is_some_and(|h| e.from == h || e.to == h);
        out.lines.push(SceneLine {
            from,
            to,
            color: if lit { accent } else { border },
        });
    }
    out
}

pub(crate) fn list_view(data: &GraphData) -> Vec<GraphListRow> {
    let known: std::collections::HashSet<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut rows: Vec<GraphListRow> = data
        .nodes
        .iter()
        .map(|n| {
            let mut neighbors: Vec<String> = Vec::new();
            let mut degree = 0;
            for e in &data.edges {
                if !known.contains(e.from.as_str()) || !known.contains(e.to.as_str()) {
                    continue;
                }
                let other = if e.from == n.id {
                    Some(&e.to)
                } else if e.to == n.id {
                    Some(&e.from)
                } else {
                    None
                };
                if let Some(o) = other {
                    degree += 1;
                    if !neighbors.contains(o) {
                        neighbors.push(o.clone());
                    }
                }
            }
            GraphListRow {
                id: n.id.clone(),
                label: n.label.clone(),
                kind: n.kind,
                degree,
                neighbors,
            }
        })
        .collect();
    rows.sort_by(|a, b| b.degree.cmp(&a.degree).then_with(|| a.label.cmp(&b.label)));
    rows
}

pub(crate) fn adapter(adapters: &[AdapterInfo]) -> Option<usize> {
    let rank = |k: AdapterKind| match k {
        AdapterKind::Integrated => 0,
        AdapterKind::Discrete => 1,
        AdapterKind::Other => 2,
        AdapterKind::Virtual => 3,
        AdapterKind::Cpu => 4,
    };
    adapters
        .iter()
        .enumerate()
        .min_by_key(|(i, a)| (rank(a.kind), *i))
        .map(|(i, _)| i)
}

pub(crate) fn missing_tokens(theme: &Theme) -> Vec<String> {
    let mut wanted: Vec<String> = vec!["cursor".to_string()];
    wanted.extend((0..16).map(|i| format!("ansi-{i}")));
    wanted
        .into_iter()
        .filter(|w| !theme.colors.iter().any(|(n, _)| n == w))
        .collect()
}

// The audit looks for words that this very file must not spell out, so the word lists are put
// together from pieces at run time.
fn words(parts: &[&[&str]]) -> Vec<String> {
    parts.iter().map(|p| p.concat()).collect()
}

fn strip_comments(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for raw in source.lines() {
        let mut line = String::new();
        let mut rest = raw;
        loop {
            if in_block {
                match rest.find("*/") {
                    Some(i) => {
                        in_block = false;
                        rest = &rest[i + 2..];
                    }
                    None => break,
                }
            } else {
                let line_comment = rest.find("//");
                let block = rest.find("/*");
                match (line_comment, block) {
                    (Some(l), Some(b)) if b < l => {
                        line.push_str(&rest[..b]);
                        in_block = true;
                        rest = &rest[b + 2..];
                    }
                    (Some(l), _) => {
                        line.push_str(&rest[..l]);
                        break;
                    }
                    (None, Some(b)) => {
                        line.push_str(&rest[..b]);
                        in_block = true;
                        rest = &rest[b + 2..];
                    }
                    (None, None) => {
                        line.push_str(rest);
                        break;
                    }
                }
            }
        }
        out.push(line);
    }
    out
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if matches!(
                name.as_str(),
                "tests" | "target" | "docs" | ".git" | "node_modules"
            ) {
                continue;
            }
            walk(&path, root, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
}

pub(crate) fn audit(root: &Path) -> Vec<Violation> {
    let rule2 = words(&[&["rip", "ple"], &["eleva", "tion"], &["ink_", "effect"]]);
    let rule6 = words(&[
        &["bl", "ur"],
        &["back", "drop"],
        &["drop_", "shadow"],
        &["box_", "shadow"],
        &["gradi", "ent"],
    ]);
    let mut files: Vec<String> = Vec::new();
    for dir in ["crates/app-ui", "crates/editor-ui", "crates/app", "assets"] {
        walk(&root.join(dir), root, &mut files);
    }
    let mut found: Vec<Violation> = Vec::new();
    let raster = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "icns"];
    for rel in files {
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        if raster.contains(&ext.as_str()) {
            found.push(Violation {
                rule: "REQ-VIS-4".to_string(),
                path: rel.clone(),
                detail: format!("a .{ext} file where graphics must be vector"),
            });
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&rel)) else {
            continue;
        };
        if rel.ends_with("/Cargo.toml") {
            let mut in_deps = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') {
                    in_deps = t.contains("dependencies");
                } else if in_deps {
                    let name = t.split('=').next().unwrap_or("").trim();
                    if name
                        .to_ascii_lowercase()
                        .contains(&["mate", "rial"].concat())
                    {
                        found.push(Violation {
                            rule: "REQ-VIS-2".to_string(),
                            path: rel.clone(),
                            detail: format!("a dependency named {name}"),
                        });
                    }
                }
            }
        } else if rel.ends_with(".rs") {
            let code = strip_comments(&text).join("\n").to_ascii_lowercase();
            for (rule, list) in [("REQ-VIS-2", &rule2), ("REQ-VIS-6", &rule6)] {
                for w in list {
                    if code.contains(w.as_str()) {
                        found.push(Violation {
                            rule: rule.to_string(),
                            path: rel.clone(),
                            detail: format!("the source mentions {w}"),
                        });
                    }
                }
            }
            if code.contains(&["mate", "rial"].concat())
                && !found.iter().any(|v| v.rule == "REQ-VIS-2" && v.path == rel)
            {
                found.push(Violation {
                    rule: "REQ-VIS-2".to_string(),
                    path: rel.clone(),
                    detail: "the source mentions a component of the excluded design system"
                        .to_string(),
                });
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_not_code() {
        let lines = strip_comments("a // b\nc /* d\n e */ f\n");
        assert_eq!(lines[0].trim(), "a");
        assert_eq!(lines[1].trim(), "c");
        assert_eq!(lines[2].trim(), "f");
    }

    #[test]
    fn the_radius_grows_with_the_square_root_of_the_degree() {
        assert!((radius(4) - 7.0).abs() < 1e-5);
    }
}
