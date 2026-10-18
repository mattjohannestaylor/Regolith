//! Acceptance tests for `app-ui` (task G0-6), written from the specification: REQ-CMD-2 (what the
//! surfaces list), REQ-GRPH-5, 6 and 8 (the scene and its list equivalent), REQ-PERF-1 (adapter
//! choice), and REQ-VIS-2, 4, 5 and 6 as scripted checks.
//!
//! Everything is `todo!()` until Gate 1 task B14, so every test fails until then and must pass
//! unedited afterwards. What needs a window (REQ-VIS-1 and 3, REQ-VIS-7, REQ-WIN-11, REQ-FOLD-2,
//! the drawing itself, pan and zoom) stays pending (`acceptance_pending.rs`). `[A]` marks
//! expectations where the specification is silent; they are listed in
//! `docs/contributor/interfaces/app-ui.md`.

use std::collections::BTreeSet;
use std::path::Path;

use regolith_markdown_app_model::{
    CommandSpec, Context, EnabledWhen, Rgba, Surface, Theme, ThemeKind, builtin_themes, new_keymap,
    new_registry,
};
use regolith_markdown_app_ui::{
    AdapterInfo, AdapterKind, ToolbarConfig, ToolbarItem, audit_visual_constraints, bubble_visible,
    choose_adapter, graph_list_view, graph_scene, missing_palette_tokens, node_radius, slash_items,
    toolbar_items,
};
use regolith_markdown_editor_core::EditorMode;
use regolith_markdown_graph::{Edge, EdgeKind, GraphData, Node, NodeKind, Point, Positions};
use regolith_markdown_testkit::tempdir::TempDir;

// ---- REQ-CMD-2: toolbar, bubble, slash menu ---------------------------------------------------------

fn spec(id: &str, label: &str, binding: Option<&str>, requires: &[&str]) -> CommandSpec {
    CommandSpec {
        id: id.to_string(),
        label: label.to_string(),
        default_binding: binding.map(str::to_string),
        enabled_when: EnabledWhen {
            requires: requires.iter().map(|s| s.to_string()).collect(),
            excludes: vec![],
        },
    }
}

fn registry_with(specs: &[CommandSpec]) -> Box<dyn regolith_markdown_app_model::Registry> {
    let mut registry = new_registry();
    for s in specs {
        registry
            .register(s.clone(), Box::new(|_: Surface| {}))
            .expect("register");
    }
    registry
}

#[test]
fn req_cmd_2_the_toolbar_lists_configured_commands_with_state_and_shortcuts() {
    let specs = vec![
        spec("format.bold", "Bold", Some("Mod+B"), &["editor.focused"]),
        spec(
            "format.italic",
            "Italic",
            Some("Mod+I"),
            &["editor.focused"],
        ),
        spec("format.link", "Link", None, &["selection.nonempty"]),
    ];
    let registry = registry_with(&specs);
    let keymap = new_keymap(&specs, &[]);
    let ctx = Context::with(&["editor.focused"]);
    let config = ToolbarConfig {
        items: [
            "|",
            "format.bold",
            "|",
            "|",
            "format.link",
            "nope.command",
            "|",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    };
    let items = toolbar_items(&config, &*registry, &*keymap, &ctx);
    assert_eq!(
        items,
        vec![
            ToolbarItem::Command {
                id: "format.bold".to_string(),
                label: "Bold".to_string(),
                shortcut: Some("Ctrl+B".to_string()),
                enabled: true
            },
            ToolbarItem::Separator,
            ToolbarItem::Command {
                id: "format.link".to_string(),
                label: "Link".to_string(),
                shortcut: None,
                enabled: false
            },
        ],
        "unknown ids are left out; leading, doubled and trailing separators collapse"
    );
}

#[test]
fn req_cmd_2_the_bubble_shows_for_a_finished_selection_where_formatting_is_possible() {
    assert!(bubble_visible(false, EditorMode::LivePreview, false));
    assert!(bubble_visible(false, EditorMode::Source, false));
    assert!(
        !bubble_visible(true, EditorMode::LivePreview, false),
        "nothing selected"
    );
    assert!(
        !bubble_visible(false, EditorMode::LivePreview, true),
        "still dragging the selection"
    );
    assert!(
        !bubble_visible(false, EditorMode::Reading, false),
        "nothing can be formatted in Reading mode"
    );
}

#[test]
fn req_cmd_2_the_slash_menu_offers_enabled_block_commands_matching_what_was_typed() {
    let specs = vec![
        spec("block.heading2", "Heading 2", None, &[]),
        spec("block.heading1", "Heading 1", None, &[]),
        spec("block.quote", "Quote", None, &[]),
        spec("block.table", "Table", None, &["table.allowed"]),
        spec("format.bold", "Bold", Some("Mod+B"), &[]),
    ];
    let registry = registry_with(&specs);
    let keymap = new_keymap(&specs, &[]);
    let ctx = Context::default();
    let labels = |q: &str| {
        slash_items(q, &*registry, &*keymap, &ctx)
            .into_iter()
            .map(|i| i.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(""),
        vec!["Heading 1", "Heading 2", "Quote"],
        "block commands only, enabled only, sorted by label"
    );
    assert_eq!(
        labels("HEAD"),
        vec!["Heading 1", "Heading 2"],
        "case is ignored"
    );
    assert!(
        labels("bold").is_empty(),
        "inline formatting is not a block"
    );
    let with_table = slash_items(
        "tab",
        &*registry,
        &*keymap,
        &Context::with(&["table.allowed"]),
    );
    assert_eq!(with_table.len(), 1);
}

// ---- REQ-GRPH-5, 6, 8: the graph scene and its list view ---------------------------------------------------------

fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

const TEXT: Rgba = Rgba {
    r: 200,
    g: 200,
    b: 200,
    a: 255,
};
const MUTED: Rgba = Rgba {
    r: 120,
    g: 120,
    b: 120,
    a: 255,
};
const LINK: Rgba = Rgba {
    r: 0,
    g: 120,
    b: 255,
    a: 255,
};
const BORDER: Rgba = Rgba {
    r: 60,
    g: 60,
    b: 60,
    a: 255,
};
const ACCENT: Rgba = Rgba {
    r: 255,
    g: 160,
    b: 0,
    a: 255,
};

fn theme() -> Theme {
    let colors: Vec<(String, Rgba)> = [
        ("background", rgb(10, 10, 10)),
        ("surface", rgb(20, 20, 20)),
        ("text", TEXT),
        ("text-muted", MUTED),
        ("accent", ACCENT),
        ("border", BORDER),
        ("selection", rgb(30, 60, 90)),
        ("link", LINK),
        ("error", rgb(255, 0, 0)),
        ("focus-ring", rgb(0, 255, 255)),
    ]
    .iter()
    .map(|(n, c)| (n.to_string(), *c))
    .collect();
    Theme {
        id: "t".to_string(),
        kind: ThemeKind::Dark,
        colors,
        type_scale: vec![11.0, 13.0, 15.0, 18.0, 24.0],
        spacing_scale: vec![2.0, 4.0, 8.0, 16.0, 32.0],
        code_theme: "x".to_string(),
    }
}

fn node(id: &str, label: &str, kind: NodeKind) -> Node {
    Node {
        id: id.to_string(),
        kind,
        label: label.to_string(),
        tags: vec![],
    }
}

fn edge(from: &str, to: &str) -> Edge {
    Edge {
        from: from.to_string(),
        to: to.to_string(),
        kind: EdgeKind::Wikilink,
    }
}

fn sample() -> (GraphData, Positions) {
    let data = GraphData {
        nodes: vec![
            node("a.md", "Alpha", NodeKind::Note),
            node("b.md", "Beta", NodeKind::Note),
            node("c.md", "Gamma", NodeKind::Note),
            node("img.png", "img", NodeKind::Attachment),
            node("#t", "t", NodeKind::Tag),
            node("?g", "ghost", NodeKind::Ghost),
        ],
        edges: vec![
            edge("a.md", "b.md"),
            edge("b.md", "c.md"),
            edge("a.md", "img.png"),
            edge("a.md", "#t"),
            edge("c.md", "?g"),
        ],
    };
    // The ghost has no position yet.
    let positions: Positions = [
        ("a.md", 0.0, 0.0),
        ("b.md", 30.0, 0.0),
        ("c.md", 60.0, 10.0),
        ("img.png", -30.0, 5.0),
        ("#t", 0.0, -30.0),
    ]
    .iter()
    .map(|(id, x, y)| (id.to_string(), Point { x: *x, y: *y }))
    .collect();
    (data, positions)
}

fn fills(scene: &regolith_markdown_app_ui::GraphScene) -> Vec<(String, Rgba)> {
    scene
        .circles
        .iter()
        .map(|c| (c.id.clone(), c.fill))
        .collect()
}

#[test]
fn req_grph_5_the_scene_is_circles_lines_and_labels_in_theme_colors() {
    let (data, positions) = sample();
    let t = theme();
    let scene = graph_scene(&data, &positions, &t, None, None);
    assert_eq!(
        fills(&scene),
        vec![
            ("a.md".to_string(), TEXT),
            ("b.md".to_string(), TEXT),
            ("c.md".to_string(), TEXT),
            ("img.png".to_string(), MUTED),
            ("#t".to_string(), LINK)
        ],
        "notes text, attachments muted, tags link; the ghost has no position, so no circle"
    );
    assert_eq!(scene.lines.len(), 4, "the edge to the ghost has no line");
    assert!(scene.lines.iter().all(|l| l.color == BORDER));
    assert_eq!(scene.labels.len(), 5);
    let palette: BTreeSet<(u8, u8, u8, u8)> =
        t.colors.iter().map(|(_, c)| (c.r, c.g, c.b, c.a)).collect();
    let used = scene
        .circles
        .iter()
        .map(|c| c.fill)
        .chain(scene.lines.iter().map(|l| l.color))
        .chain(scene.labels.iter().map(|l| l.color));
    for c in used {
        assert!(
            palette.contains(&(c.r, c.g, c.b, c.a)),
            "{c:?} is not a color of the theme (REQ-VIS-5)"
        );
    }
    let a = scene.circles.iter().find(|c| c.id == "a.md").expect("a.md");
    assert_eq!(a.radius, node_radius(3), "radius follows the degree");
    assert_eq!(a.center, Point { x: 0.0, y: 0.0 });
    let active = graph_scene(&data, &positions, &t, None, Some("b.md"));
    assert_eq!(
        fills(&active)[1],
        ("b.md".to_string(), ACCENT),
        "the active note is the accent color"
    );
}

#[test]
fn req_grph_6_hovering_a_node_highlights_its_edges_and_dims_the_rest() {
    let (data, positions) = sample();
    let scene = graph_scene(&data, &positions, &theme(), Some("a.md"), None);
    let color_of = |from: Point, to: Point| {
        scene
            .lines
            .iter()
            .find(|l| (l.from == from && l.to == to) || (l.from == to && l.to == from))
            .expect("line")
            .color
    };
    let p = |id: &str| positions.iter().find(|(i, _)| i == id).expect("position").1;
    assert_eq!(color_of(p("a.md"), p("b.md")), ACCENT);
    assert_eq!(color_of(p("a.md"), p("img.png")), ACCENT);
    assert_eq!(color_of(p("a.md"), p("#t")), ACCENT);
    assert_eq!(
        color_of(p("b.md"), p("c.md")),
        BORDER,
        "an edge away from the hovered node is dimmed"
    );
    let fills = fills(&scene);
    let fill = |id: &str| fills.iter().find(|(i, _)| i == id).expect("circle").1;
    assert_eq!(
        (fill("a.md"), fill("b.md"), fill("img.png"), fill("#t")),
        (TEXT, TEXT, MUTED, LINK),
        "the node and its neighbors keep their colors"
    );
    assert_eq!(fill("c.md"), BORDER, "everything else is dimmed");
}

#[test]
fn req_grph_8_the_list_view_has_the_same_nodes_degrees_and_neighbors() {
    let data = GraphData {
        nodes: vec![
            node("a.md", "Alpha", NodeKind::Note),
            node("b.md", "Beta", NodeKind::Note),
            node("c.md", "Gamma", NodeKind::Note),
            node("d.md", "Delta", NodeKind::Note),
        ],
        edges: vec![
            edge("a.md", "b.md"),
            edge("c.md", "a.md"),
            edge("b.md", "c.md"),
            edge("a.md", "unknown.md"),
        ],
    };
    let rows = graph_list_view(&data);
    assert_eq!(
        rows.iter()
            .map(|r| (r.label.as_str(), r.degree))
            .collect::<Vec<_>>(),
        vec![("Alpha", 2), ("Beta", 2), ("Gamma", 2), ("Delta", 0)],
        "most connected first, then by label; the edge to an unknown node does not count"
    );
    assert_eq!(
        rows[0].neighbors,
        vec!["b.md".to_string(), "c.md".to_string()]
    );
    assert_eq!(
        rows[1].neighbors,
        vec!["a.md".to_string(), "c.md".to_string()]
    );
    assert!(rows[3].neighbors.is_empty());
    assert_eq!(rows.len(), data.nodes.len());
    assert_eq!(
        rows.iter().map(|r| r.degree).sum::<usize>(),
        2 * 3,
        "every edge is counted at both ends"
    );
}

#[test]
fn req_grph_5_node_size_grows_with_the_degree() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(
        close(node_radius(0), 4.0) && close(node_radius(4), 7.0) && close(node_radius(16), 10.0)
    );
    assert!(node_radius(1) < node_radius(2));
}

// ---- REQ-PERF-1: the adapter ---------------------------------------------------------------------------------------

fn adapter(name: &str, kind: AdapterKind) -> AdapterInfo {
    AdapterInfo {
        name: name.to_string(),
        kind,
    }
}

#[test]
fn req_perf_1_the_low_power_adapter_is_chosen() {
    use AdapterKind::*;
    assert_eq!(
        choose_adapter(&[
            adapter("llvmpipe", Cpu),
            adapter("RTX", Discrete),
            adapter("iGPU", Integrated),
            adapter("virtio", Virtual)
        ]),
        Some(2)
    );
    assert_eq!(
        choose_adapter(&[adapter("A", Discrete), adapter("B", Discrete)]),
        Some(0),
        "the first of the best kind"
    );
    assert_eq!(
        choose_adapter(&[adapter("i1", Integrated), adapter("i2", Integrated)]),
        Some(0)
    );
    assert_eq!(
        choose_adapter(&[adapter("llvmpipe", Cpu), adapter("virtio", Virtual)]),
        Some(1),
        "hardware before software"
    );
    assert_eq!(
        choose_adapter(&[adapter("mystery", Other), adapter("llvmpipe", Cpu)]),
        Some(0)
    );
    assert_eq!(choose_adapter(&[]), None);
}

// ---- REQ-VIS-5: the palette ------------------------------------------------------------------------------------------

#[test]
fn req_vis_5_a_theme_without_the_terminal_palette_is_told_what_it_lacks() {
    let mut t = theme();
    let mut expected: Vec<String> = vec!["cursor".to_string()];
    expected.extend((0..16).map(|i| format!("ansi-{i}")));
    assert_eq!(missing_palette_tokens(&t), expected);
    t.colors.push(("cursor".to_string(), TEXT));
    for i in 0..16 {
        if i != 3 {
            t.colors.push((format!("ansi-{i}"), MUTED));
        }
    }
    assert_eq!(missing_palette_tokens(&t), vec!["ansi-3".to_string()]);
}

#[test]
fn req_vis_5_the_shipped_themes_have_the_terminal_palette() {
    for t in builtin_themes() {
        assert!(
            missing_palette_tokens(&t).is_empty(),
            "{} lacks {:?}",
            t.id,
            missing_palette_tokens(&t)
        );
    }
}

// ---- REQ-VIS-2, 4, 6: the audit ------------------------------------------------------------------------------------------

fn violations(root: &Path) -> Vec<(String, String)> {
    audit_visual_constraints(root)
        .into_iter()
        .map(|v| (v.rule, v.path))
        .collect()
}

#[test]
fn req_vis_2_4_6_the_audit_finds_material_dependencies_raster_assets_and_effects() {
    let dir = TempDir::new("audit").expect("temp dir");
    for (path, content) in [
        (
            "crates/app-ui/Cargo.toml",
            "[package]\nname = \"x\"\n[dependencies]\nmaterial-ui = \"1\"\nserde = \"1\"\n",
        ),
        ("crates/app-ui/assets/icon.PNG", "x"),
        (
            "crates/app-ui/src/lib.rs",
            "// a gradient in a comment is fine\nfn f() {\n    let s = drop_shadow(1);\n    let r = Ripple::new();\n}\n",
        ),
        ("crates/app-ui/tests/skip.rs", "fn t() { blur(); }\n"),
        ("crates/editor-ui/src/lib.rs", "fn ok() {}\n"),
        ("crates/vault-core/src/lib.rs", "fn g() { gradient(); }\n"),
        ("assets/logo.webp", "x"),
        ("docs/x.rs", "fn d() { backdrop(); }\n"),
    ] {
        dir.write(path, content.as_bytes())
            .expect("write a fixture file");
    }
    let found = audit_visual_constraints(dir.path());
    assert_eq!(
        violations(dir.path()),
        vec![
            (
                "REQ-VIS-2".to_string(),
                "crates/app-ui/Cargo.toml".to_string()
            ),
            (
                "REQ-VIS-2".to_string(),
                "crates/app-ui/src/lib.rs".to_string()
            ),
            ("REQ-VIS-4".to_string(), "assets/logo.webp".to_string()),
            (
                "REQ-VIS-4".to_string(),
                "crates/app-ui/assets/icon.PNG".to_string()
            ),
            (
                "REQ-VIS-6".to_string(),
                "crates/app-ui/src/lib.rs".to_string()
            ),
        ],
        "comments, tests, docs and other crates are not audited"
    );
    assert!(
        found.iter().all(|v| !v.detail.is_empty()),
        "each finding says what it found"
    );
}

#[test]
fn req_vis_2_4_6_this_repository_passes_its_own_audit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    assert_eq!(
        audit_visual_constraints(&root),
        vec![],
        "no Material dependency, no raster asset, no blur, shadow or gradient effect"
    );
}
