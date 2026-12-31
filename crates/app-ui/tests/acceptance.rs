//! Acceptance tests for `app-ui` (task G0-6), written from the specification: REQ-CMD-2 (what the
//! surfaces list), REQ-GRPH-5, 6 and 8 (the scene and its list equivalent), REQ-PERF-1 (adapter
//! choice), and REQ-VIS-2, 4, 5 and 6 as scripted checks.
//!
//! Everything is `todo!()` until Gate 1 task B14, so every test fails until then and must pass
//! unedited afterwards. What needs a window (REQ-VIS-1 and 3, REQ-VIS-7, REQ-WIN-11, REQ-FOLD-2,
//! the drawing itself, pan and zoom) stays pending (`acceptance_pending.rs`). `[A]` marks
//! expectations where the specification is silent; they are listed in
//! `docs/code_documentation/interfaces/app-ui.md`.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use regolith_markdown_app_model::{
    CommandSpec, Context, EnabledWhen, Rgba, Surface, Theme, ThemeKind, builtin_themes, new_keymap,
    new_registry,
};
use regolith_markdown_app_ui::blockviews::{
    BlockColors, BlockViews, CELL_SEPARATOR, CardRow, drawn_blocks_in, header_cells, join_cells,
    saved_views_from,
};
use regolith_markdown_app_ui::{
    AdapterInfo, AdapterKind, ToolbarConfig, ToolbarItem, audit_visual_constraints,
    block_insert_commands, block_insert_text, bubble_visible, choose_adapter, graph_list_view,
    graph_scene, missing_palette_tokens, node_radius, slash_items, toolbar_items,
};
use regolith_markdown_app_ui::{
    ScaleSettings, TEXT_SCALE_KEY, UI_SCALE_KEY, one_line, save_theme_choice_at, saved_theme_at,
    scale_in, settings_with_scale, settings_with_theme, starts_dark, theme_setting,
};
use regolith_markdown_editor_core::EditorMode;
use regolith_markdown_graph::{Edge, EdgeKind, GraphData, Node, NodeKind, Point, Positions};
use regolith_markdown_testkit::tempdir::{TempDir, scratch_root};
use regolith_markdown_workspace::SavedViewFile;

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
fn req_cmd_2_a_single_row_of_icon_buttons_covers_markdown_formatting() {
    let buttons = regolith_markdown_app_ui::format_buttons();
    assert!(
        buttons.len() >= 50,
        "a row of dozens of buttons, not a small toolbar"
    );
    let ids: BTreeSet<_> = buttons.iter().map(|b| b.id).collect();
    assert_eq!(ids.len(), buttons.len(), "no duplicate commands in the row");
    let catalog = regolith_markdown_app_ui::english_catalog();
    let icon_names: BTreeSet<_> = regolith_markdown_app_ui::ICONS
        .iter()
        .map(|i| i.name)
        .collect();
    for b in buttons {
        assert!(
            icon_names.contains(b.icon),
            "missing vector icon {}",
            b.icon
        );
        assert!(
            catalog.messages.iter().any(|(id, _)| id == b.label_key),
            "button {} needs a hover label in the catalog",
            b.id
        );
        assert!(
            b.group != "submenu",
            "every button is direct: no nested menus"
        );
    }
    for required in [
        "format.table",
        "format.table_row_above",
        "format.table_col_right",
        "format.convert_table",
        "format.table_move_row_up",
        "format.table_move_row_down",
        "format.table_move_col_left",
        "format.table_move_col_right",
        "format.table_align_none",
        "format.table_align_left",
        "format.table_align_center",
        "format.table_align_right",
        "format.table_sort_asc",
        "format.table_sort_desc",
        "format.table_format",
        "format.h1",
        "format.h6",
        "format.paragraph",
        "format.link",
        "format.wikilink",
        "format.image",
        "format.footnote",
        "format.math",
        "format.math_block",
        "format.highlight",
        "format.underline",
        "format.clear",
        "format.undo",
        "format.redo",
        "block.chart",
        "insert.pdf",
        "insert.mermaid",
        "insert.excalidraw",
        "insert.drawio",
        "insert.canvas",
        "insert.file",
    ] {
        assert!(ids.contains(required), "the row is missing {required}");
    }
}

#[test]
fn req_cmd_2_the_toolbar_groups_have_labels_and_a_quarter_larger_box() {
    use regolith_markdown_app_ui::{
        FORMAT_BAR_BUTTON_SIZE, FORMAT_BAR_HEIGHT, FORMAT_BAR_ICON_SIZE, FORMAT_BAR_ROW_HEIGHT,
        FORMAT_BUTTON_SIZE, FORMAT_ICON_SIZE, ICONS, english_catalog, format_buttons,
        format_groups,
    };

    // D366 (owner, 2026-12-25: "increase all those sizes by 25%") supersedes D256's 26 px box and
    // 16 px icon. The shared two-row bar is then reduced by exactly 25 % (owner, 2026-12-29).
    assert!((FORMAT_BUTTON_SIZE - 26.0 * 1.25).abs() < 0.01);
    assert!((FORMAT_ICON_SIZE - 16.0 * 1.25).abs() < 0.01);
    assert!((FORMAT_BAR_BUTTON_SIZE - FORMAT_BUTTON_SIZE * 0.75).abs() < 0.01);
    assert!((FORMAT_BAR_ICON_SIZE - FORMAT_ICON_SIZE * 0.75).abs() < 0.01);
    assert!((FORMAT_BAR_ROW_HEIGHT - 48.25 * 0.75).abs() < 0.01);
    assert!((FORMAT_BAR_HEIGHT - 108.5 * 0.75).abs() < 0.01);

    let buttons = format_buttons();
    let groups = format_groups();
    let catalog = english_catalog();
    let ordered: Vec<&str> = groups.iter().map(|g| g.id).collect();
    let mut used: Vec<&str> = Vec::new();
    for b in buttons {
        if used.last() != Some(&b.group) {
            assert!(
                !used.contains(&b.group),
                "group {} is split into two runs",
                b.group
            );
            used.push(b.group);
        }
    }
    assert_eq!(
        used, ordered,
        "every group is labelled, in the order it is drawn"
    );
    for g in groups {
        assert!(
            catalog.messages.iter().any(|(id, _)| id == g.label_key),
            "group {} needs a label in the catalog",
            g.id
        );
    }

    // H1 to H6 used to share one "H" glyph, so six boxes looked identical.
    let glyph = |id: &str| {
        let icon_name = buttons
            .iter()
            .find(|b| b.id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .icon;
        ICONS
            .iter()
            .find(|i| i.name == icon_name)
            .unwrap_or_else(|| panic!("missing icon {icon_name}"))
            .glyph
    };
    let headings: BTreeSet<_> = [
        "format.h1",
        "format.h2",
        "format.h3",
        "format.h4",
        "format.h5",
        "format.h6",
    ]
    .iter()
    .map(|id| glyph(id))
    .collect();
    assert_eq!(headings.len(), 6, "H1 to H6 must be told apart on the row");
}

#[test]
fn req_cmd_2_every_format_button_runs_a_real_markdown_operation() {
    use regolith_markdown_text_buffer::Selection;
    use regolith_markdown_transforms::apply_to_str;

    const TABLE: &str = "| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";
    let buttons = regolith_markdown_app_ui::format_buttons();
    let mut transformed = 0;
    for b in buttons {
        if let Some(command) = regolith_markdown_app_ui::format_button_command(b.id) {
            // Table commands need a table; the conversion button needs a delimited block. Everything
            // else acts on ordinary prose. Each is a real command, run on a context it applies to.
            let (source, selection) = if b.id == "format.convert_table" {
                ("a\tb\n1\t2", Selection { anchor: 0, head: 7 })
            } else if b.id.starts_with("format.table_") {
                (TABLE, Selection::caret(20)) // the `1` in the first body row
            } else {
                ("alpha\n", Selection::caret(5))
            };
            let (text, _) = apply_to_str(&command, source, selection)
                .unwrap_or_else(|e| panic!("{} failed: {e:?}", b.id));
            assert!(!text.is_empty(), "{} produced an empty note", b.id);
            transformed += 1;
        }
    }
    assert!(
        transformed >= 34,
        "most buttons run an md-transforms command"
    );
    // A table button really writes a table, rather than a literal snippet of text.
    let command = regolith_markdown_app_ui::format_button_command("format.table").expect("table");
    let (text, _) = apply_to_str(&command, "", Selection::caret(0)).expect("table insert");
    assert!(
        text.contains("| ---"),
        "an inserted table has a delimiter row: {text:?}"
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
        radius: 0.0,
        motion_ms: vec![120.0, 180.0, 280.0],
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

#[test]
fn req_vis_5_the_shipped_theme_stays_valid_and_is_tinted() {
    // D181: the Obsidian/TUI restyle keeps WCAG contrast and makes surfaces distinct.
    for t in builtin_themes() {
        assert!(
            regolith_markdown_app_model::validate_theme(&t).is_empty(),
            "{} is invalid: {:?}",
            t.id,
            regolith_markdown_app_model::validate_theme(&t)
        );
    }
    let color = |t: &regolith_markdown_app_model::Theme, name: &str| {
        t.colors
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| (c.r, c.g, c.b))
            .unwrap()
    };
    for t in builtin_themes() {
        assert_ne!(
            color(&t, "background"),
            color(&t, "surface"),
            "{} needs a distinct surface to read as layered",
            t.id
        );
    }
    let (r, g, b) = color(&builtin_themes()[0], "background");
    assert!(
        r.max(g).saturating_sub(r.min(g)) >= 3 || b.saturating_sub(r) >= 3,
        "the dark theme must be tinted, not a neutral grey: #{r:02x}{g:02x}{b:02x}"
    );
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

// ---- REQ-TOC-1, REQ-FOLD-2, REQ-CMD-6, REQ-VIS-1/3/4/6/7, REQ-SET-3: the models behind the window ----

use regolith_markdown_app_model::{Value, default_settings, parse_chord};
use regolith_markdown_app_ui::{
    DEFAULT_OUTLINE_MAX_LEVEL, FileTreeState, ICON_GRID, ICONS, MAX_MOTION_MS, PRINT_BINDING,
    PathSeg, PrintBlock, PrintKind, PrintSetup, RowKind, TreeAction, audit_hardcoded_ui_strings,
    build_outline, clamp_outline_level, code_font_stack, current_section, heading_count, icon,
    is_raster_path, line_length_chars, motion_duration_ms, outline_max_level_in, outline_rows,
    outline_rows_up_to, paginate, parse_allowlist, parse_path, print_command_spec, print_palette,
    prose_font_stack, raster_allowed, settings_with_outline_max_level, toggle_collapsed,
    ui_font_stack,
};
use regolith_markdown_syntax::scan;
use regolith_markdown_vault_core::VaultPath;

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

const OUTLINE_NOTE: &str = "# A\ntext\n## B\nmore\n### C\n## D\n# E\nend\n";

#[test]
fn req_toc_1_headings_form_a_tree_with_sections_and_jump_targets() {
    let o = build_outline(&scan(OUTLINE_NOTE).headings, OUTLINE_NOTE.len());
    assert_eq!(o.nodes.len(), 2);
    let a = &o.nodes[0];
    assert_eq!((a.text.as_str(), a.level, a.children.len()), ("A", 1, 2));
    assert_eq!(a.children[0].text, "B");
    assert_eq!(a.children[0].children[0].text, "C");
    assert_eq!(a.children[1].text, "D");
    assert_eq!(o.nodes[1].text, "E");
    let at = |needle: &str| OUTLINE_NOTE.find(needle).expect("in the note");
    assert_eq!(
        a.children[0].offset,
        at("## B"),
        "a click jumps to the heading line"
    );
    assert_eq!(
        a.end,
        at("# E"),
        "a section ends where the next one of its level starts"
    );
    assert_eq!(a.children[0].end, at("## D"));
    assert_eq!(o.nodes[1].end, OUTLINE_NOTE.len());
    // A skipped level still nests.
    let skip = "# A\n### C\n";
    let o = build_outline(&scan(skip).headings, skip.len());
    assert_eq!((o.nodes.len(), o.nodes[0].children.len()), (1, 1));
}

#[test]
fn req_toc_2_the_outline_displays_rendered_heading_text() {
    // Md 2 (owner option C): outline rows draw the rendered plain text, while the
    // scanner's raw heading text — the identity links and queries compare — is unchanged.
    let note = "# **Bold** plans\nSee [the guide](other.md) later\n## `code` &amp; more\n";
    let scanned = scan(note);
    assert_eq!(scanned.headings[0].text, "**Bold** plans");
    let o = build_outline(&scanned.headings, note.len());
    assert_eq!(o.nodes.len(), 1);
    assert_eq!(o.nodes[0].text, "Bold plans");
    assert_eq!(o.nodes[0].children[0].text, "code & more");
}

#[test]
fn req_toc_3_the_outline_headings_come_from_the_session_snapshot() {
    // Md 9b: the window outlines a note from its session editor's maintained snapshot
    // instead of scanning the text again, so the snapshot headings — and the outline built
    // from them — are exactly the scan's for the editor's current text.
    use regolith_markdown_syntax::headings_of_snapshot;

    let note = "# **Bold** plans\nSee [the guide](other.md) later\n## `code` &amp; more\n";
    let (_state, _vault, mut ws, id) = d260_session(&[("notes/a.md", note)]);
    let session = ws.session_mut(id).expect("session");
    let doc = session
        .open_document(&VaultPath::new("notes/a.md").expect("path"))
        .expect("open the note");
    let editor = session.editor(doc).expect("the session editor");
    let text = editor.text();
    let syntax = editor.syntax();
    assert_eq!(text, note);
    let headings = headings_of_snapshot(&text, &*syntax);
    assert_eq!(headings, scan(&text).headings);
    assert_eq!(
        build_outline(&headings, text.len()),
        build_outline(&scan(&text).headings, text.len())
    );

    // A CRLF note: the snapshot ranges are session offsets, so the window rewrites them into
    // editor offsets through the tab's CrMap before the outline/TOC consumers see them (Md 9b).
    use regolith_markdown_app_ui::sync::{CrMap, editor_text, heading_ranges_to_editor};
    let crlf = "# A\r\ntext\r\n## B\r\n";
    let (_state, _vault, mut ws, id) = d260_session(&[("notes/a.md", crlf)]);
    let session = ws.session_mut(id).expect("session");
    let doc = session
        .open_document(&VaultPath::new("notes/a.md").expect("path"))
        .expect("open the note");
    let editor = session.editor(doc).expect("the session editor");
    let text = editor.text();
    let syntax = editor.syntax();
    assert_eq!(text, crlf);
    let mut headings = headings_of_snapshot(&text, &*syntax);
    assert_eq!(headings, scan(&text).headings, "session coordinates");
    let map = CrMap::from_session_text(&text);
    heading_ranges_to_editor(&mut headings, &map);
    let view = editor_text(&text);
    let scanned = scan(&view).headings;
    assert_eq!(headings, scanned, "editor coordinates after the rewrite");
    assert_eq!(
        build_outline(&headings, view.len()),
        build_outline(&scanned, view.len())
    );
    for h in &headings {
        assert_eq!(
            &view[h.range.clone()],
            if h.level == 1 { "# A" } else { "## B" }
        );
    }
}

#[test]
fn req_toc_1_the_current_section_follows_the_caret() {
    let o = build_outline(&scan(OUTLINE_NOTE).headings, OUTLINE_NOTE.len());
    let at = |needle: &str| OUTLINE_NOTE.find(needle).expect("in the note");
    assert_eq!(current_section(&o, at("text")), Some(vec![0]));
    assert_eq!(current_section(&o, at("more")), Some(vec![0, 0]));
    assert_eq!(current_section(&o, at("### C") + 2), Some(vec![0, 0, 0]));
    assert_eq!(current_section(&o, at("end")), Some(vec![1]));
    assert_eq!(current_section(&o, OUTLINE_NOTE.len()), Some(vec![1]));
    let intro = "intro\n# A\n";
    let o = build_outline(&scan(intro).headings, intro.len());
    assert_eq!(current_section(&o, 0), None, "before the first heading");
}

#[test]
fn req_toc_1_the_tree_collapses_and_the_collapsed_node_carries_the_highlight() {
    let o = build_outline(&scan(OUTLINE_NOTE).headings, OUTLINE_NOTE.len());
    let in_c = OUTLINE_NOTE.find("### C").expect("heading") + 2;
    let mut collapsed = BTreeSet::new();
    let open = outline_rows(&o, &collapsed, in_c);
    assert_eq!(
        open.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["A", "B", "C", "D", "E"]
    );
    assert_eq!(
        open.iter()
            .filter(|r| r.current)
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        ["C"]
    );
    assert_eq!(open[2].depth, 2);
    toggle_collapsed(&mut collapsed, &[0]);
    let rows = outline_rows(&o, &collapsed, in_c);
    assert_eq!(
        rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["A", "E"]
    );
    assert!(
        rows[0].collapsed && rows[0].has_children && rows[0].current,
        "A stands for the hidden C"
    );
    toggle_collapsed(&mut collapsed, &[0]);
    assert!(collapsed.is_empty());
    toggle_collapsed(&mut collapsed, &[0, 0]);
    let rows = outline_rows(&o, &collapsed, in_c);
    assert_eq!(
        rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["A", "B", "D", "E"]
    );
    assert!(rows[1].current, "B is collapsed over the caret's section");
}

#[test]
fn req_toc_4_the_outline_shows_only_headings_up_to_the_chosen_level() {
    let note = "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\n## Seven\n# Eight\n";
    let o = build_outline(&scan(note).headings, note.len());
    assert_eq!(heading_count(&o), 8);
    let caret = note.find("#### Four").expect("Four") + 2;
    let collapsed = BTreeSet::new();
    let all = outline_rows(&o, &collapsed, caret);
    assert_eq!(
        all,
        outline_rows_up_to(&o, &collapsed, caret, DEFAULT_OUTLINE_MAX_LEVEL),
        "the default shows every heading level"
    );
    assert_eq!(all.len(), 8);
    let expected: [(u8, &[&str], &str); 6] = [
        (1, &["One", "Eight"], "One"),
        (2, &["One", "Two", "Seven", "Eight"], "Two"),
        (3, &["One", "Two", "Three", "Seven", "Eight"], "Three"),
        (
            4,
            &["One", "Two", "Three", "Four", "Seven", "Eight"],
            "Four",
        ),
        (
            5,
            &["One", "Two", "Three", "Four", "Five", "Seven", "Eight"],
            "Four",
        ),
        (
            6,
            &[
                "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight",
            ],
            "Four",
        ),
    ];
    for (level, texts, marked) in expected {
        let rows = outline_rows_up_to(&o, &collapsed, caret, level);
        assert_eq!(
            rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
            texts.to_vec(),
            "H{level} shows levels 1 through {level}"
        );
        assert_eq!(
            rows.iter()
                .filter(|r| r.current)
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            vec![marked],
            "a hidden deeper heading marks its deepest visible parent at H{level}"
        );
    }
    // Visible rows keep the full tree's paths, so folding, jumps and the context menu act on
    // the same node whichever levels are shown.
    let rows3 = outline_rows_up_to(&o, &collapsed, caret, 3);
    assert_eq!(rows3[0].path, vec![0]);
    assert_eq!(rows3[1].path, vec![0, 0]);
    assert_eq!(rows3[2].path, vec![0, 0, 0]);
    assert_eq!(rows3[1].jump_to, note.find("## Two").expect("Two"));
    assert!(rows3[0].has_children, "Two and Seven are visible children");
    assert!(rows3[1].has_children, "Two's child Three is visible at H3");
    assert!(!rows3[2].has_children, "Three's child Four is hidden at H3");
    let rows1 = outline_rows_up_to(&o, &collapsed, caret, 1);
    assert!(
        rows1.iter().all(|r| !r.has_children && !r.collapsed),
        "no chevron opens hidden levels"
    );
    // Folding a visible row hides its visible subtree; its stored collapsed path is unchanged.
    let mut folded = BTreeSet::new();
    toggle_collapsed(&mut folded, &rows3[0].path);
    let rows = outline_rows_up_to(&o, &folded, caret, 3);
    assert_eq!(
        rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["One", "Eight"]
    );
    assert!(
        rows[0].collapsed && rows[0].current,
        "One stands for the visible Three hidden under it"
    );
    // A note whose first heading is deeper than the chosen maximum shows no rows at all.
    let deep = "## Two\n### Three\n";
    let o = build_outline(&scan(deep).headings, deep.len());
    assert!(outline_rows_up_to(&o, &BTreeSet::new(), 0, 1).is_empty());
    assert_eq!(clamp_outline_level(0), 1);
    assert_eq!(clamp_outline_level(9), 6);
}

#[test]
fn req_toc_5_the_outline_maximum_level_setting_round_trips() {
    assert_eq!(outline_max_level_in(""), DEFAULT_OUTLINE_MAX_LEVEL);
    assert_eq!(outline_max_level_in("outline.max_level = 4\n"), 4);
    assert_eq!(outline_max_level_in("outline.max_level = 0\n"), 1);
    assert_eq!(outline_max_level_in("outline.max_level = 99\n"), 6);
    assert_eq!(outline_max_level_in("outline.max_level = \"three\"\n"), 6);
    assert_eq!(outline_max_level_in("not = [valid\n"), 6);
    let existing =
        "# keep this comment\neditor.autosave_ms = 5000\n[appearance]\ntheme = \"dark\"\n";
    let text = settings_with_outline_max_level(existing, 3).expect("writes the setting");
    assert!(text.contains("# keep this comment"), "{text}");
    assert!(text.contains("editor.autosave_ms = 5000"), "{text}");
    assert!(text.contains("theme = \"dark\""), "{text}");
    assert_eq!(outline_max_level_in(&text), 3);
    assert!(
        settings_with_outline_max_level("not = [valid\n", 3).is_err(),
        "a damaged settings file is never overwritten"
    );
    let clamped =
        settings_with_outline_max_level("editor.autosave_ms = 5000\n", 9).expect("clamps");
    assert_eq!(outline_max_level_in(&clamped), 6);
}

#[test]
fn req_toc_6_the_outline_level_controls_are_wired_to_the_window() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let window = std::fs::read_to_string(root.join("window.rs")).expect("window source");
    let view = std::fs::read_to_string(root.join("window/view.rs")).expect("view source");
    let choose = fn_body(&window, "choose_outline_max_level");
    for expected in [
        "self.outline_max_level = level",
        "outline_rows_up_to(outline, &self.collapsed, caret, level)",
        "\"outline max level H{level}\"",
        "\"showing {shown} of {total} headings up to H{level}\"",
        "save_outline_max_level(level)",
        "self.outline_current = None",
    ] {
        assert!(
            choose.contains(expected),
            "choose_outline_max_level: {expected}"
        );
    }
    for expected in [
        "(\"outline-level\", level - 1)",
        "Content::Label(format!(\"H{level}\"))",
        "Variant::Toggle",
        "ButtonState::on(active).tip(hint)",
        ".aria_toggled(",
        "outline_rows_up_to(outline, &self.collapsed, caret, self.outline_max_level)",
        "outline.empty_filtered",
        "outline.max_level_hint",
    ] {
        assert!(view.contains(expected), "outline controls: {expected}");
    }
}

fn vault_paths(list: &[&str]) -> Vec<VaultPath> {
    list.iter()
        .map(|p| VaultPath::new(p).expect("path"))
        .collect()
}

#[test]
fn req_fold_2_clicking_a_folder_opens_its_page_without_collapsing_it() {
    let files = vault_paths(&["notes/index.md", "notes/a.md", "other/b.md", "z.md"]);
    let mut tree = FileTreeState::default();
    tree.expanded.insert("notes".to_string());
    let action = tree.click_folder("notes", &files);
    assert_eq!(
        action,
        TreeAction::OpenFolderPage("notes/index.md".to_string())
    );
    assert!(tree.expanded.contains("notes"), "an open folder stays open");
    tree.expanded.clear();
    tree.click_folder("notes", &files);
    assert!(tree.expanded.contains("notes"), "a closed folder opens");
    assert_eq!(tree.click_chevron("notes"), TreeAction::None);
    assert!(!tree.expanded.contains("notes"), "the chevron toggles");
    tree.click_chevron("notes");
    assert!(tree.expanded.contains("notes"));
    // No page: nothing to open, so a click toggles.
    assert_eq!(tree.click_folder("other", &files), TreeAction::None);
    assert!(tree.expanded.contains("other"));
    tree.click_folder("other", &files);
    assert!(!tree.expanded.contains("other"));
    assert_eq!(
        tree.click_file("z.md"),
        TreeAction::OpenFile("z.md".to_string())
    );
}

#[test]
fn req_fold_2_the_folder_page_can_be_hidden_from_the_file_list() {
    let files = vault_paths(&[
        "notes/index.md",
        "notes/b.md",
        "notes/A.md",
        "other/x.md",
        "z.md",
    ]);
    let mut tree = FileTreeState::default();
    tree.expanded.insert("notes".to_string());
    let names = |t: &FileTreeState| {
        t.rows(&files)
            .into_iter()
            .map(|r| (r.depth, r.name))
            .collect::<Vec<_>>()
    };
    let strings = |v: &[(usize, &str)]| {
        v.iter()
            .map(|(d, n)| (*d, n.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&tree),
        strings(&[
            (0, "notes"),
            (1, "A.md"),
            (1, "b.md"),
            (1, "index.md"),
            (0, "other"),
            (0, "z.md")
        ]),
        "folders first, then files, without regard to case"
    );
    tree.hide_folder_pages = true;
    assert_eq!(
        names(&tree),
        strings(&[
            (0, "notes"),
            (1, "A.md"),
            (1, "b.md"),
            (0, "other"),
            (0, "z.md")
        ])
    );
    let rows = tree.rows(&files);
    assert_eq!(
        rows[0].kind,
        RowKind::Folder {
            expanded: true,
            page: Some("notes/index.md".to_string())
        }
    );
}

#[test]
fn req_fold_4_a_large_vault_builds_the_tree_in_one_pass() {
    // The reviewed vault has 66,686 files. The old row builder rescanned every file for every
    // folder and called `folder_page` (four more scans) per folder, so one frame could stall for
    // seconds. This is the same shape: 300 folders, 45,000 notes, all expanded.
    let mut names = vec!["README.md".to_string()];
    let mut expanded = vec!["notes".to_string()];
    for folder in 0..300 {
        let dir = format!("notes/f{folder:03}");
        expanded.push(dir.clone());
        names.push(format!("{dir}/index.md"));
        for note in 0..150 {
            names.push(format!("{dir}/n{note:03}.md"));
        }
    }
    let files: Vec<VaultPath> = names
        .iter()
        .map(|p| VaultPath::new(p).expect("path"))
        .collect();
    let mut tree = FileTreeState::default();
    tree.expanded.extend(expanded);
    let started = std::time::Instant::now();
    let rows = tree.rows(&files);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(3),
        "building the tree took {elapsed:?}; it must not rescan the vault per folder (D188)"
    );
    assert_eq!(rows.len(), 45_602, "every file and folder is still there");
    assert!(
        rows.iter().any(|r| {
            r.path == "notes/f000"
                && matches!(&r.kind, RowKind::Folder { page: Some(p), .. } if p == "notes/f000/index.md")
        }),
        "folder pages are still found without a full-vault scan"
    );
}

#[test]
fn req_cmd_6_print_has_a_command_a_binding_that_does_not_clash_and_light_paper_colors() {
    let spec = print_command_spec();
    assert_eq!(spec.default_binding.as_deref(), Some(PRINT_BINDING));
    assert!(parse_chord(PRINT_BINDING).is_ok());
    assert_ne!(
        parse_chord(PRINT_BINDING).expect("chord"),
        parse_chord("Mod+Shift+P").expect("chord"),
        "the palette keeps its chord"
    );
    let mut registry = new_registry();
    assert!(registry.register(spec.clone(), Box::new(|_| {})).is_ok());
    assert!(
        !registry.is_enabled(&spec.id, &Context::with(&[])),
        "no note, no print"
    );
    assert!(registry.is_enabled(&spec.id, &Context::with(&["note.open"])));
    let p = print_palette();
    assert!(
        p.background.r >= 250 && p.background.g >= 250 && p.background.b >= 250,
        "paper is light"
    );
    assert!(regolith_markdown_app_model::contrast_ratio(p.text, p.background) >= 7.0);
}

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn random_blocks(rng: &mut Lcg) -> Vec<PrintBlock> {
    let count = 1 + rng.below(40) as usize;
    (0..count)
        .map(|_| match rng.below(6) {
            0 => PrintBlock::new(PrintKind::Heading, vec![24.0]),
            1 => PrintBlock::new(PrintKind::Paragraph, vec![14.0; 1 + rng.below(12) as usize]),
            2 => PrintBlock::new(PrintKind::ListItem, vec![14.0; 1 + rng.below(3) as usize]),
            3 => PrintBlock::new(PrintKind::TableRow, vec![18.0]),
            4 => PrintBlock::new(PrintKind::Image, vec![60.0 + rng.below(140) as f32]),
            _ => PrintBlock::new(PrintKind::Code, vec![12.0; 1 + rng.below(30) as usize]),
        })
        .collect()
}

#[test]
fn req_cmd_6_pages_never_split_a_line_and_keep_headings_with_what_follows() {
    let setup = PrintSetup {
        page_height: 600.0,
        margin_top: 40.0,
        margin_bottom: 40.0,
    };
    let mut rng = Lcg(7);
    for round in 0..300 {
        let blocks = random_blocks(&mut rng);
        let pages = paginate(&blocks, &setup);
        let mut placed: Vec<(usize, usize)> = Vec::new();
        for page in &pages {
            assert!(!page.items.is_empty(), "round {round}: no empty page");
            let used: f32 = page
                .items
                .iter()
                .map(|it| {
                    blocks[it.block].line_heights[it.lines.clone()]
                        .iter()
                        .sum::<f32>()
                })
                .sum();
            assert!(
                used <= setup.usable() + 0.001 || page.overflow,
                "round {round}: a page overflows"
            );
            for it in &page.items {
                for l in it.lines.clone() {
                    placed.push((it.block, l));
                }
            }
            let last = page.items.last().expect("not empty");
            let is_final_block = last.block + 1 == blocks.len();
            if blocks[last.block].kind == PrintKind::Heading && !is_final_block {
                panic!("round {round}: a heading is alone at the foot of a page");
            }
        }
        let expected: Vec<(usize, usize)> = blocks
            .iter()
            .enumerate()
            .flat_map(|(i, b)| (0..b.line_heights.len()).map(move |l| (i, l)))
            .collect();
        assert_eq!(
            placed, expected,
            "round {round}: every line appears once, in order"
        );
    }
}

#[test]
fn req_cmd_6_an_image_that_does_not_fit_moves_whole_and_a_huge_one_sits_alone() {
    let setup = PrintSetup {
        page_height: 300.0,
        margin_top: 20.0,
        margin_bottom: 20.0,
    };
    let blocks = vec![
        PrintBlock::new(PrintKind::Paragraph, vec![14.0; 15]),
        PrintBlock::new(PrintKind::Image, vec![120.0]),
        PrintBlock::new(PrintKind::Image, vec![900.0]),
    ];
    let pages = paginate(&blocks, &setup);
    assert_eq!(pages.len(), 3);
    assert_eq!(
        pages[1].items[0].block, 1,
        "the image starts a page instead of being cut"
    );
    assert!(pages[2].overflow && pages[2].items.len() == 1);
}

// AC-VIS-1 (the same check as `scripts/check_raster.py`): no raster file exists under the crates outside the allowlist.
#[test]
fn req_vis_1_no_raster_file_exists_outside_the_allowlist() {
    let root = repo_root();
    let allow = parse_allowlist(
        &std::fs::read_to_string(root.join("scripts/raster-allowlist.txt")).unwrap_or_default(),
    );
    fn walk(dir: &Path, root: &Path, allow: &[String], bad: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == "target" || n == ".git") {
                    continue;
                }
                walk(&p, root, allow, bad);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !raster_allowed(&rel, allow) {
                    bad.push(rel);
                }
            }
        }
    }
    let mut bad = Vec::new();
    for top in ["crates", "assets"] {
        walk(&root.join(top), &root, &allow, &mut bad);
    }
    assert!(
        bad.is_empty(),
        "raster files outside the allowlist: {bad:?}"
    );
    assert!(
        root.join("scripts/check_raster.py").exists(),
        "the CI check exists"
    );
}

#[test]
fn req_vis_7_raster_is_allowed_only_in_caches_and_on_the_allowlist() {
    let allow = parse_allowlist(
        "# comment\nassets/icons/app.ico  # the Windows icon\n\nassets/generated/\n",
    );
    assert_eq!(
        allow,
        vec![
            "assets/icons/app.ico".to_string(),
            "assets/generated/".to_string()
        ]
    );
    assert!(
        is_raster_path("a/b.PNG")
            && is_raster_path("x.webp")
            && !is_raster_path("x.svg")
            && !is_raster_path("png")
    );
    assert!(
        raster_allowed(".regolith/cache/thumbs/ab.png", &allow),
        "derived thumbnails"
    );
    assert!(raster_allowed("assets/icons/app.ico", &allow));
    assert!(raster_allowed("assets/generated/x/y.png", &allow));
    assert!(
        raster_allowed("crates/app/src/main.rs", &allow),
        "not a raster file"
    );
    assert!(
        !raster_allowed("assets/logo.png", &allow),
        "a hand-made bitmap is refused"
    );
    assert!(!raster_allowed("crates/app-ui/icons/close.png", &allow));
}

#[test]
fn req_vis_4_icons_are_vector_path_data_with_a_text_stand_in() {
    assert!(ICONS.len() >= 10);
    let mut names = BTreeSet::new();
    for ic in ICONS {
        assert!(names.insert(ic.name), "unique name {}", ic.name);
        assert!(!ic.glyph.is_empty(), "{} has a text glyph", ic.name);
        let segs = parse_path(ic.path).unwrap_or_else(|e| panic!("{}: {e}", ic.name));
        assert!(
            matches!(segs.first(), Some(PathSeg::Move(..))),
            "{} starts with a move",
            ic.name
        );
        for seg in segs {
            let points: Vec<f32> = match seg {
                PathSeg::Move(x, y) | PathSeg::Line(x, y) => vec![x, y],
                PathSeg::Cubic(v) => v.to_vec(),
                PathSeg::Close => vec![],
            };
            assert!(
                points.iter().all(|p| (0.0..=ICON_GRID).contains(p)),
                "{} stays on the grid",
                ic.name
            );
        }
    }
    assert!(icon("close").is_some() && icon("nope").is_none());
    assert!(parse_path("M 1 1 Q 2 2").is_err() && parse_path("L 1").is_err());
}

// `MAX_MOTION_MS <= 250` is checked on a constant on purpose: the test is the record of REQ-VIS-6.
#[allow(clippy::assertions_on_constants)]
#[test]
fn req_vis_6_motion_is_short_and_off_when_reduced() {
    assert_eq!(motion_duration_ms(150, false), 150);
    assert_eq!(motion_duration_ms(5000, false), MAX_MOTION_MS);
    assert_eq!(
        motion_duration_ms(150, true),
        0,
        "reduced motion means none"
    );
    assert!(MAX_MOTION_MS <= 250, "short");
    let defaults = default_settings();
    assert_eq!(
        defaults.get("appearance.reduced_motion"),
        Some(Value::Bool(false))
    );
}

#[test]
fn req_vis_3_commitmono_is_the_bundled_default_for_ui_prose_and_code() {
    // D181 supersedes the old proportional default: the whole app ships with CommitMonoV143.
    let stack = ui_font_stack("");
    assert_eq!(stack[0], "CommitMono", "the interface default: {stack:?}");
    assert_eq!(prose_font_stack("")[0], "CommitMono");
    assert_eq!(code_font_stack("")[0], "CommitMono");
    // The three settings remain independent, so a user can still override any one of them.
    assert_eq!(ui_font_stack("JetBrains Mono")[0], "JetBrains Mono");
    assert_eq!(prose_font_stack("Charter")[0], "Charter");
    assert_eq!(code_font_stack("DejaVu Sans Mono")[0], "DejaVu Sans Mono");
    assert_eq!(ui_font_stack("")[1], "Noto Sans");
    let mut doc = default_settings();
    assert_eq!(
        doc.get("fonts.ui"),
        Some(Value::Str(String::new())),
        "empty means the system default"
    );
    doc.set("fonts.prose", Value::Str("Charter".to_string()));
    assert_eq!(doc.get("fonts.ui"), Some(Value::Str(String::new())));
    assert_eq!(doc.get("fonts.code"), Some(Value::Str(String::new())));
    assert_eq!(
        doc.get("fonts.prose"),
        Some(Value::Str("Charter".to_string()))
    );
}

#[test]
fn req_set_3_the_readable_line_length_has_a_default_a_limit_and_an_off_switch() {
    assert_eq!(
        default_settings().get("editor.line_length"),
        Some(Value::Int(80))
    );
    assert_eq!(line_length_chars(80), Some(80));
    assert_eq!(line_length_chars(0), None);
    assert_eq!(line_length_chars(-5), None);
    assert_eq!(line_length_chars(9000), Some(400));
}

#[test]
fn req_set_3_window_code_has_no_hard_coded_interface_strings() {
    assert_eq!(audit_hardcoded_ui_strings(&repo_root()), vec![]);
    let dir = TempDir::new("i18n").expect("tempdir");
    let src = dir.path().join("crates/app-ui/src");
    std::fs::create_dir_all(&src).expect("mkdir");
    std::fs::write(
        src.join("bad.rs"),
        "fn f() {\n    div().child(\"Hello\");\n    div().child(msg(\"x\")); \n    div().child(\"ok\"); // i18n-ok: a glyph\n}\n",
    )
    .expect("write");
    let found = audit_hardcoded_ui_strings(dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "crates/app-ui/src/bad.rs");
}

/// The window's code: `window.rs` and every file of `window/`, each with its name (T1).
fn window_sources() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("window.rs")];
    for entry in std::fs::read_dir(src.join("window")).expect("window folder") {
        files.push(entry.expect("entry").path());
    }
    files.sort();
    assert!(files.len() > 5, "{files:?}");
    files
        .into_iter()
        .map(|file| {
            let name = file
                .strip_prefix(&src)
                .expect("in src")
                .display()
                .to_string();
            let text = std::fs::read_to_string(&file).expect("window source");
            // A module's own unit tests are not window code.
            let code = text
                .split("\n#[cfg(test)]\nmod ")
                .next()
                .unwrap_or_default();
            (name, code.to_string())
        })
        .collect()
}

#[test]
fn req_set_2_window_chrome_draws_only_theme_colours() {
    // D233/item 6: every colour the window draws comes from the theme's tokens. Packed hex passed
    // to `rgb`/`rgba`/`hsla` and quoted `#rrggbb`/`#rrggbbaa` strings are the two ways a literal
    // colour can appear in `window.rs`; both are refused here so a new surface cannot bypass the
    // theme. (Colours inside a generated document are content, not chrome, and are built from the
    // palette as well.)
    let sources = window_sources();
    let mut offenders = Vec::new();
    for (file, n, line) in sources
        .iter()
        .flat_map(|(file, text)| text.lines().enumerate().map(move |(n, l)| (file, n, l)))
    {
        let code = line.split("//").next().unwrap_or("");
        for marker in ["rgb(0x", "rgba(0x", "hsla(0x"] {
            if code.contains(marker) {
                offenders.push(format!("{file}:{}: {marker} in {:?}", n + 1, line.trim()));
            }
        }
        let mut rest = code;
        while let Some(at) = rest.find("\"#") {
            let after = &rest[at + 2..];
            let digits = after.chars().take_while(char::is_ascii_hexdigit).count();
            if (digits == 6 || digits == 8) && after[digits..].starts_with('"') {
                offenders.push(format!(
                    "{file}:{}: colour literal in {:?}",
                    n + 1,
                    line.trim()
                ));
                break;
            }
            rest = &after[digits..];
        }
    }
    assert!(
        offenders.is_empty(),
        "the window must draw theme colours:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn req_tpl_5_the_picker_uses_the_quick_switcher_matcher() {
    use regolith_markdown_app_ui::template_choices;
    use regolith_markdown_index::switch_match_score;
    let templates: Vec<String> = [
        "Templates/Meeting notes.md",
        "Templates/Daily.md",
        "Templates/weekly review.md",
    ]
    .iter()
    .map(|t| t.to_string())
    .collect();
    let all = template_choices(&templates, "");
    assert_eq!(
        all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Daily", "Meeting notes", "weekly review"],
        "an empty query lists everything by name"
    );
    let hits = template_choices(&templates, "mtg");
    assert_eq!(
        hits.len(),
        1,
        "a subsequence match, as the quick switcher does it"
    );
    assert_eq!(hits[0].path, "Templates/Meeting notes.md");
    assert_eq!(
        Some(hits[0].score),
        switch_match_score("mtg", "Meeting notes"),
        "the very same matcher"
    );
    assert!(template_choices(&templates, "zzz").is_empty());
    let day = template_choices(&templates, "DAI");
    assert_eq!(day[0].name, "Daily", "case does not matter");
}

#[test]
fn req_tpl_5_dates_come_from_the_local_time_zone() {
    use regolith_markdown_app_ui::{civil_from_zoned, local_now};
    let at = |hours: i8| {
        let tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(hours));
        jiff::Timestamp::from_second(0)
            .expect("timestamp")
            .to_zoned(tz)
    };
    let tokyo = civil_from_zoned(&at(9));
    assert_eq!(
        (
            tokyo.date.year,
            tokyo.date.month,
            tokyo.date.day,
            tokyo.hour,
            tokyo.minute
        ),
        (1970, 1, 1, 9, 0)
    );
    let new_york = civil_from_zoned(&at(-5));
    assert_eq!(
        (
            new_york.date.year,
            new_york.date.month,
            new_york.date.day,
            new_york.hour
        ),
        (1969, 12, 31, 19),
        "the same instant is the previous evening west of Greenwich"
    );
    let now = local_now();
    assert!((1..=12).contains(&now.date.month) && (1..=31).contains(&now.date.day));
    assert!(now.hour < 24 && now.minute < 60 && now.second < 60);
}

#[test]
fn req_set_4_the_window_uses_only_messages_the_catalog_has() {
    use regolith_markdown_app_model::{lookup, pseudo_localize};
    let catalog = regolith_markdown_app_ui::english_catalog();
    let mut ids: Vec<&str> = catalog.messages.iter().map(|(id, _)| id.as_str()).collect();
    let sorted = {
        let mut copy = ids.clone();
        copy.sort();
        copy
    };
    assert_eq!(ids, sorted, "the catalog is sorted by id");
    ids.dedup();
    assert_eq!(ids.len(), catalog.messages.len(), "no id twice");
    let source: String = window_sources().into_iter().map(|(_, text)| text).collect();
    let mut used: Vec<String> = Vec::new();
    for marker in ["msg(\"", "msgf(\"", "lookup(&catalog, \""] {
        for (at, _) in source.match_indices(marker) {
            let rest = &source[at + marker.len()..];
            used.push(rest[..rest.find('"').expect("closing quote")].to_string());
        }
    }
    assert!(
        used.len() >= 10,
        "the scan finds the window's messages: {used:?}"
    );
    for id in &used {
        assert!(
            lookup(&catalog, id).is_some(),
            "the window asks for `{id}`, which the catalog lacks"
        );
    }
    let pseudo = pseudo_localize(&catalog);
    assert_eq!(pseudo.messages.len(), catalog.messages.len());
    assert!(
        pseudo
            .messages
            .iter()
            .all(|(_, text)| text.starts_with('[') && text.ends_with(']')),
        "the pseudo-locale wraps every message"
    );
}

// ---- the application's own log: one file per run -------------------------------------------------------

#[test]
fn req_log_1_writes_one_flushed_line_per_event_in_a_logs_folder() {
    use regolith_markdown_app_ui::AppLog;
    let dir = TempDir::new("applog").expect("tempdir");
    let logs = dir.path().join("deep").join("logs");
    let log = AppLog::open(&logs).expect("opens and creates the folder");
    let name = log
        .path()
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("regolith-") && name.ends_with(".log"),
        "{name}"
    );
    log.event("key", "ctrl-s");
    log.event("save", "two\nlines");
    // Read while the log is still open: every line is on disk as it is written.
    let text = std::fs::read_to_string(log.path()).expect("readable");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "the start line and two events: {text}");
    assert!(lines[0].contains("start"), "{}", lines[0]);
    assert!(
        lines[1].contains("key") && lines[1].ends_with("ctrl-s"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].ends_with("two\\nlines"),
        "a newline never splits an event: {}",
        lines[2]
    );
}

#[test]
fn req_log_2_keeps_the_newest_runs_and_never_overwrites_a_file() {
    use regolith_markdown_app_ui::{AppLog, KEEP_RUNS};
    let dir = TempDir::new("applog-prune").expect("tempdir");
    for n in 1..=25 {
        std::fs::write(
            dir.path()
                .join(format!("regolith-2026-01-01_0000{n:02}.log")),
            "old\n",
        )
        .expect("write");
    }
    std::fs::write(dir.path().join("notes.txt"), "not a log\n").expect("write");
    let first = AppLog::open(dir.path()).expect("opens");
    let second = AppLog::open(dir.path()).expect("opens again in the same second");
    assert_ne!(first.path(), second.path(), "two runs never share a file");
    let logs: Vec<String> = std::fs::read_dir(dir.path())
        .expect("list")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("regolith-") && n.ends_with(".log"))
        .collect();
    assert!(
        logs.len() <= KEEP_RUNS + 1,
        "old runs are trimmed: {} files",
        logs.len()
    );
    assert!(
        !logs.iter().any(|n| n.ends_with("_000001.log")),
        "the oldest run is gone"
    );
    assert!(
        logs.iter().any(|n| n.ends_with("_000025.log")),
        "recent runs stay"
    );
    assert!(
        dir.path().join("notes.txt").exists(),
        "files that are not logs are never touched"
    );
}

#[test]
fn req_log_2_same_second_suffixes_prune_in_numeric_order() {
    use regolith_markdown_app_ui::{AppLog, KEEP_RUNS};
    let dir = TempDir::new("applog-suffix-prune").expect("tempdir");
    // 25 runs from one second: the unsuffixed file is the oldest and `-25` the newest. A raw
    // filename sort reads `...-25.log` as older than `....log` and prunes the wrong files (D358).
    for n in 0..25u32 {
        let name = if n == 0 {
            "regolith-2026-12-31_235959.log".to_string()
        } else {
            format!("regolith-2026-12-31_235959-{}.log", n + 1)
        };
        std::fs::write(dir.path().join(name), "same second\n").expect("write");
    }
    let _log = AppLog::open(dir.path()).expect("opens");
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .expect("list")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("regolith-") && n.ends_with(".log"))
        .collect();
    assert!(names.len() <= KEEP_RUNS, "{} files", names.len());
    assert!(
        !names.iter().any(|n| n == "regolith-2026-12-31_235959.log"),
        "the unsuffixed same-second file is the oldest and goes first: {names:?}"
    );
    assert!(
        names.iter().any(|n| n.ends_with("235959-25.log")),
        "newest same-second suffix stays: {names:?}"
    );
}

#[test]
fn req_log_3_never_records_what_is_typed() {
    use regolith_markdown_app_ui::describe_key;
    assert_eq!(
        describe_key("a", false, false, false, false, "a"),
        "(a character)"
    );
    assert_eq!(
        describe_key("A", false, false, false, false, "shift-a"),
        "(a character)"
    );
    assert_eq!(
        describe_key("s", true, false, false, false, "ctrl-s"),
        "ctrl-s"
    );
    assert_eq!(
        describe_key("s", false, false, true, false, "cmd-s"),
        "cmd-s"
    );
    assert_eq!(
        describe_key("enter", false, false, false, false, "enter"),
        "enter"
    );
    assert_eq!(
        describe_key("backspace", false, false, false, false, "backspace"),
        "backspace"
    );
}

#[test]
fn req_log_4_default_folder_is_called_logs() {
    let dir = regolith_markdown_app_ui::default_log_dir();
    assert!(
        dir.file_name().is_some_and(|n| n == "Logs")
            || std::env::var_os("REGOLITH_LOG_DIR").is_some(),
        "{dir:?}"
    );
}

// ---- REQ-BLK-16: every kind of rich block can be inserted from the slash menu and by a command -------------

#[test]
fn req_blk_16_the_slash_menu_and_the_insert_commands_offer_each_block_kind_with_a_valid_starter() {
    let mut specs = block_insert_commands();
    specs.push(spec("block.quote", "Quote", None, &[]));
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
        vec!["Chart", "HTML block", "Query", "Quote", "SVG drawing"]
    );
    assert_eq!(labels("chart"), vec!["Chart"]);
    assert_eq!(labels("svg"), vec!["SVG drawing"]);
    // Each command inserts a fenced starter that is a block of its kind and renders without an error.
    let theme = regolith_markdown_blocks::chart::ChartTheme::default();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let data = regolith_markdown_blocks::query::MemoryData::default();
    let ctx = regolith_markdown_blocks::RenderContext {
        query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
        theme: &theme,
        width: 600,
        data: Some(&data),
        clock: regolith_markdown_blocks::query::Clock::from_unix(
            1_790_000_000,
            0,
            regolith_markdown_tasks::Weekday::Monday,
        ),
        budget: regolith_markdown_blocks::query::Budget::scan_only(1000),
        cancel: &cancel,
    };
    for (id, kind) in [
        ("block.chart", "rg-chart"),
        ("block.query", "rg-query"),
        ("block.svg", "rg-svg"),
        ("block.html", "rg-html"),
    ] {
        let text = block_insert_text(id).expect("an insert command");
        assert!(
            text.starts_with(&format!("```{kind}\n")) && text.ends_with("```\n"),
            "{id}"
        );
        let body = &text[text.find('\n').expect("fence") + 1..text.len() - 4];
        let out = regolith_markdown_blocks::render_block(kind, body, &ctx);
        assert!(
            !matches!(out, regolith_markdown_blocks::BlockOutput::Error(_)),
            "{id}: {out:?}"
        );
        assert_eq!(regolith_markdown_syntax::block_kind(kind), Some(kind));
    }
    assert_eq!(block_insert_text("block.quote"), None);
}

// ---- 6.18.10 printing and 6.18.12 WP 8 block views (written, not compiled; D54) -----------------------------

fn print_theme() -> regolith_markdown_render_diagrams::Theme {
    regolith_markdown_render_diagrams::Theme {
        id: "light".into(),
        foreground: "#111111".into(),
        background: "#ffffff".into(),
    }
}

fn text_ops(pages: &[regolith_markdown_pdf_core::PdfPage]) -> Vec<(f32, f32)> {
    use regolith_markdown_pdf_core::PdfOp;
    pages
        .iter()
        .flat_map(|p| p.ops.iter())
        .filter_map(|op| {
            if let PdfOp::Text { x, y, .. } = op {
                Some((*x, *y))
            } else {
                None
            }
        })
        .collect()
}

fn path_points(pages: &[regolith_markdown_pdf_core::PdfPage]) -> Vec<(f32, f32)> {
    use regolith_markdown_pdf_core::{PathSeg, PdfOp};
    let mut out = Vec::new();
    for p in pages {
        for op in &p.ops {
            if let PdfOp::Path { segs, .. } = op {
                for seg in segs {
                    match *seg {
                        PathSeg::Move(x, y) | PathSeg::Line(x, y) => out.push((x, y)),
                        PathSeg::Curve(_, _, _, _, x, y) => out.push((x, y)),
                        PathSeg::Close => {}
                    }
                }
            }
        }
    }
    out
}

#[test]
fn req_cmd_6_a_a_note_prints_to_a_valid_pdf_with_text_and_drawings() {
    use regolith_markdown_app_ui::PrintKind;
    use regolith_markdown_app_ui::printing::input_of_block;
    use regolith_markdown_app_ui::printing::{PrintInput, PrintOptions, print_document};
    use regolith_markdown_blocks::BlockOutput;
    use regolith_markdown_blocks::sanitize::sanitize_html;
    use regolith_markdown_pdf_core::MinimalPdfWriter;
    let theme = print_theme();
    let html = BlockOutput::Html(sanitize_html("<p>Formatted <b>block</b></p>").expect("sanitize"));
    let items = vec![
        PrintInput::Paragraph {
            kind: PrintKind::Heading,
            text: "A heading".into(),
            size: 18.0,
        },
        PrintInput::Paragraph {
            kind: PrintKind::Paragraph,
            text: "word ".repeat(40),
            size: 11.0,
        },
        input_of_block(&html, 480.0, &theme).expect("html prints"),
    ];
    let result =
        print_document(&items, &PrintOptions::a4("Note"), &MinimalPdfWriter).expect("print");
    assert!(result.bytes.starts_with(b"%PDF-1.4"));
    assert!(result.bytes.ends_with(b"%%EOF\n"));
    assert_eq!(result.pages.len(), 1, "a short note is one page");
    assert!(result.notes.is_empty());
}

#[test]
fn req_blk_14_a_a_long_note_paginates_and_each_line_stays_inside_the_margins() {
    use regolith_markdown_app_ui::PrintKind;
    use regolith_markdown_app_ui::printing::{PrintInput, PrintOptions, print_document};
    use regolith_markdown_pdf_core::MinimalPdfWriter;
    let items = vec![PrintInput::Paragraph {
        kind: PrintKind::Paragraph,
        text: "lorem ipsum dolor sit amet ".repeat(300),
        size: 11.0,
    }];
    let opts = PrintOptions::a4("Long");
    let result = print_document(&items, &opts, &MinimalPdfWriter).expect("print");
    assert!(result.pages.len() >= 2, "{} pages", result.pages.len());
    for (x, y) in text_ops(&result.pages) {
        assert!(
            x >= opts.margin - 0.01
                && y >= opts.margin - 0.01
                && y <= opts.page_height - opts.margin + 0.01,
            "({x}, {y})"
        );
    }
}

#[test]
fn req_blk_14_b_a_drawing_wider_than_the_page_is_scaled_to_the_text_width_and_not_split() {
    use regolith_markdown_app_ui::printing::{PrintInput, PrintOptions, print_document};
    use regolith_markdown_pdf_core::{MinimalPdfWriter, PathSeg, PdfOp, PdfRgb};
    let ops = vec![PdfOp::Path {
        segs: vec![
            PathSeg::Move(0.0, 0.0),
            PathSeg::Line(2000.0, 0.0),
            PathSeg::Line(2000.0, 100.0),
            PathSeg::Close,
        ],
        fill: Some(PdfRgb { r: 0, g: 0, b: 0 }),
        stroke: None,
    }];
    let items = vec![PrintInput::Drawing {
        width: 2000.0,
        height: 100.0,
        ops,
        unsupported: 0,
    }];
    let opts = PrintOptions::a4("Wide");
    let result = print_document(&items, &opts, &MinimalPdfWriter).expect("print");
    assert_eq!(
        result.pages.len(),
        1,
        "a block that fits a page is not split"
    );
    let usable = opts.page_width - 2.0 * opts.margin;
    for (x, _) in path_points(&result.pages) {
        assert!(
            x >= opts.margin - 0.01 && x <= opts.margin + usable + 0.01,
            "x = {x} is outside the text width"
        );
    }
    assert!(
        result.notes.iter().any(|n| n.contains("scaled")),
        "{:?}",
        result.notes
    );
}

#[test]
fn req_blk_14_c_svg_maps_to_vectors_and_elements_it_cannot_draw_are_counted() {
    use regolith_markdown_app_ui::printing::svg_drawing;
    let svg = "<svg viewBox=\"0 0 100 100\" width=\"100\" height=\"100\"><rect x=\"10\" y=\"20\" width=\"30\" height=\"10\" fill=\"#ff0000\"/><use href=\"#x\"/></svg>";
    let d = svg_drawing(svg, &print_theme()).expect("svg");
    assert_eq!((d.width, d.height), (100.0, 100.0));
    assert!(d.unsupported >= 1, "the use element is counted, not drawn");
    let first = d.ops.iter().find_map(|op| {
        if let regolith_markdown_pdf_core::PdfOp::Path { segs, .. } = op {
            segs.first().copied()
        } else {
            None
        }
    });
    assert_eq!(
        first,
        Some(regolith_markdown_pdf_core::PathSeg::Move(10.0, 20.0)),
        "user units map to points"
    );
}

#[test]
fn req_blk_14_d_rg_html_prints_as_vector_text_with_its_faces() {
    use regolith_markdown_app_ui::printing::input_of_block;
    use regolith_markdown_blocks::BlockOutput;
    use regolith_markdown_blocks::sanitize::sanitize_html;
    use regolith_markdown_pdf_core::{PdfFont, PdfOp};
    let out = BlockOutput::Html(sanitize_html("<p>Plain <b>bold</b> words</p>").expect("sanitize"));
    let Some(regolith_markdown_app_ui::printing::PrintInput::Drawing { ops, .. }) =
        input_of_block(&out, 400.0, &print_theme())
    else {
        panic!("html is a drawing");
    };
    let fonts: Vec<PdfFont> = ops
        .iter()
        .filter_map(|op| {
            if let PdfOp::Text { font, .. } = op {
                Some(*font)
            } else {
                None
            }
        })
        .collect();
    assert!(fonts.contains(&PdfFont::HelveticaBold), "{fonts:?}");
    assert!(fonts.contains(&PdfFont::Helvetica));
}

#[test]
fn req_cmd_6_b_nothing_to_print_is_an_error_and_the_portal_says_it_is_not_wired() {
    use regolith_markdown_app_ui::printing::{
        PortalSink, PrintError, PrintOptions, PrintSink, print_document,
    };
    use regolith_markdown_pdf_core::MinimalPdfWriter;
    assert_eq!(
        print_document(&[], &PrintOptions::a4("x"), &MinimalPdfWriter),
        Err(PrintError::Empty)
    );
    // Owner, 2026-12-22: with the portal built in, this line would open the real print window.
    if cfg!(not(feature = "print-portal")) {
        let err = PortalSink.deliver(b"%PDF", "x").expect_err("not wired");
        assert!(err.contains("not in this build"), "{err}");
    }
}

#[test]
fn req_cmd_6_c_a_file_sink_writes_a_named_pdf() {
    use regolith_markdown_app_ui::printing::{FileSink, PrintSink};
    let dir = scratch_root().join(format!("regolith-print-test-{}", std::process::id()));
    let sink = FileSink { dir: dir.clone() };
    let path = sink
        .deliver(b"%PDF-1.4\n%%EOF\n", "My note: part 1")
        .expect("write");
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("My_note__part_1.pdf")
    );
    assert!(std::fs::read(&path).expect("read").starts_with(b"%PDF"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn req_blk_17_a_only_the_drawn_kinds_get_views_and_a_view_appears_when_its_drawing_is_done() {
    use regolith_markdown_app_ui::blockviews::{BlockViews, is_drawn_kind};
    use std::time::{Duration, Instant};
    // Mermaid is now a drawn kind (item 20): its fence is rendered by the diagram service to a sanitized SVG
    // card, covered by `req_dgm_1_a_mermaid_fence_is_drawn_as_a_vector_card`. Only `python` stays as source text.
    assert!(is_drawn_kind("rg-query") && is_drawn_kind("mermaid") && !is_drawn_kind("python"));
    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    let id = views
        .request("rg-html", "<p>hi</p><script>x()</script>", 480)
        .expect("drawn kind");
    assert_eq!(
        views.take_new_requests().len(),
        1,
        "the drawing starts once"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut changed = Vec::new();
    while changed.is_empty() && Instant::now() < deadline {
        changed = views.pump(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(changed, vec![id.clone()]);
    let card = views.card(&id).expect("card");
    assert!(card.ready && card.role == "document");
    assert!(
        card.badge.as_deref().is_some_and(|b| b.contains("Removed")),
        "{card:?}"
    );
}

// ---- 6.18.12 WP 9 and the [TOC] widget (written, not compiled; D54) -----------------------------------------

#[test]
fn req_toc_1_a_the_outline_card_lists_every_heading_and_each_row_jumps_to_its_heading() {
    use regolith_markdown_app_ui::blockviews::{BlockViews, CardAction};
    use regolith_markdown_blocks::TocEntry;
    use std::time::Duration;
    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    views.set_outline(vec![
        TocEntry {
            level: 1,
            text: "Intro".into(),
            offset: 0,
        },
        TocEntry {
            level: 2,
            text: "Detail".into(),
            offset: 40,
        },
    ]);
    let id = views.request("toc", "", 600).expect("the outline is drawn");
    views.take_new_requests();
    let card = views.card(&id).expect("card");
    assert!(card.ready, "an outline needs no drawing");
    assert_eq!(card.rows.len(), 2);
    assert_eq!(card.rows[1].open, Some(CardAction::Jump(40)));
}

#[test]
fn req_qry_10c_a_row_of_a_query_card_has_an_open_action_for_its_note() {
    use regolith_markdown_app_ui::blockviews::{CardAction, CardState};
    use regolith_markdown_blocks::chart::ChartTheme;
    use regolith_markdown_blocks::query::{Budget, Clock, MemoryData, NoteRow};
    use regolith_markdown_blocks::{RenderContext, render_block};
    use regolith_markdown_tasks::Weekday;
    let note = NoteRow {
        path: "a.md".into(),
        name: "a.md".into(),
        folder: String::new(),
        title: "A".into(),
        ext: "md".into(),
        modified_secs: 1_790_000_000,
        size: 10,
        tags: Vec::new(),
        aliases: Vec::new(),
        props: Vec::new(),
        links_out: 0,
        links_in: 0,
        orphan: false,
        headings: 0,
        open_tasks: 0,
        unresolved_links: 0,
        words: 3,
    };
    let data = MemoryData {
        version: 1,
        notes: vec![note],
        ..Default::default()
    };
    let theme = ChartTheme::default();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let ctx = RenderContext {
        query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
        theme: &theme,
        width: 600,
        data: Some(&data),
        clock: Clock::from_unix(1_790_000_000, 0, Weekday::Monday),
        budget: Budget::scan_only(1000),
        cancel: &cancel,
    };
    let out = render_block("rg-query", "from: notes\nview: list\n", &ctx);
    let card = CardState::of(&out, false, 600, 220.0);
    let row = card.rows.first().expect("one row for the one note");
    assert!(matches!(row.open, Some(CardAction::Open(_))), "{row:?}");
    assert!(row.cells.iter().any(|c| c.contains('a')), "{row:?}");
    assert!(row.toggle.is_none(), "a note row has no checkbox");
}

#[test]
fn req_task_6b_a_task_toggle_changes_only_its_line_and_refuses_a_line_that_changed() {
    use regolith_markdown_app_ui::blockviews::toggle_task_bytes;
    use regolith_markdown_tasks::{Date, IndexedTask, parse_task_line};
    let today = Date {
        year: 2026,
        month: 11,
        day: 2,
    };
    let task = parse_task_line("- [ ] write it").expect("a task line");
    let indexed = IndexedTask {
        path: "a.md".into(),
        line: 1,
        line_start: 5,
        text: "- [ ] write it".into(),
        task,
    };
    let out =
        toggle_task_bytes(b"# A\n- [ ] write it\n- [ ] keep\n", &indexed, today).expect("toggled");
    let text = String::from_utf8(out).expect("utf8");
    assert!(
        text.contains("- [x] write it") && text.contains("- [ ] keep"),
        "{text}"
    );
    assert!(toggle_task_bytes(b"# A\n- [ ] changed\n", &indexed, today).is_err());
}

#[test]
fn req_blk_10d_an_html_block_is_a_picture_of_its_layout_and_its_removals_are_badged() {
    use regolith_markdown_app_ui::blockviews::BlockViews;
    use std::time::{Duration, Instant};
    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    let id = views
        .request(
            "rg-html",
            "<h2>Status</h2><p>ok</p><script>x()</script>",
            480,
        )
        .expect("drawn");
    views.take_new_requests();
    let deadline = Instant::now() + Duration::from_secs(10);
    while views.card(&id).is_some_and(|c| !c.ready) && Instant::now() < deadline {
        views.pump(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    let card = views.card(&id).expect("card");
    assert!(
        card.picture
            .as_deref()
            .is_some_and(|s| s.contains("Status") && !s.contains("x()"))
    );
    assert!(card.badge.is_some());
}

// ---- REQ-GRPH-4 to 8: interaction (0.2.21, graphnav.rs) ----------------------------------------------

fn nav_node(id: &str) -> Node {
    Node {
        id: id.to_string(),
        kind: NodeKind::Note,
        label: id.to_string(),
        tags: Vec::new(),
    }
}

fn nav_edge(from: &str, to: &str) -> Edge {
    Edge {
        from: from.to_string(),
        to: to.to_string(),
        kind: EdgeKind::Wikilink,
    }
}

#[test]
fn req_grph_5_only_visible_nodes_and_edges_are_drawn_and_labels_fade_with_zoom() {
    use regolith_markdown_app_ui::{label_alpha, segment_may_be_visible, visible_indices};
    let points = [(10.0, 10.0), (-400.0, 10.0), (50.0, 50.0), (900.0, 900.0)];
    assert_eq!(visible_indices(&points, 100.0, 100.0, 4.0), vec![0, 2]);
    assert!(
        segment_may_be_visible((-40.0, 50.0), (140.0, 50.0), 100.0, 100.0, 0.0),
        "an edge that crosses the view is kept"
    );
    assert!(!segment_may_be_visible(
        (-80.0, -80.0),
        (-20.0, -20.0),
        100.0,
        100.0,
        0.0
    ));
    assert_eq!(label_alpha(0.5), 0.0, "labels are hidden when zoomed out");
    assert_eq!(label_alpha(2.0), 1.0, "labels are shown when zoomed in");
}

#[test]
fn req_grph_6_zooming_keeps_the_point_under_the_pointer_and_a_click_picks_the_nearest_node() {
    use regolith_markdown_app_ui::{ClickAction, Viewport, click_action, node_at};
    let (w, h) = (400.0, 300.0);
    let mut v = Viewport::default();
    v.pan(25.0, -10.0);
    let under = v.to_map(220.0, 130.0, w, h);
    v.zoom_at(1.5, 220.0, 130.0, w, h);
    let now = v.to_screen(under.0, under.1, w, h);
    assert!((now.0 - 220.0).abs() < 1e-3 && (now.1 - 130.0).abs() < 1e-3);
    let points = [(100.0, 100.0), (106.0, 100.0)];
    let radii = [5.0, 5.0];
    assert_eq!(node_at(&points, &radii, 105.0, 100.0, 0.0), Some(1));
    assert_eq!(node_at(&points, &radii, 300.0, 20.0, 2.0), None);
    assert_eq!(click_action(false, false, false), ClickAction::Open);
    assert_eq!(
        click_action(true, false, false),
        ClickAction::NewTab,
        "command opens a new tab"
    );
    assert_eq!(
        click_action(false, true, false),
        ClickAction::Split,
        "shift opens a split"
    );
    assert_eq!(
        click_action(false, false, true),
        ClickAction::NewWindow,
        "alt opens a window"
    );
}

#[test]
fn req_grph_8_keyboard_steps_move_only_between_connected_nodes() {
    use regolith_markdown_app_ui::{connected_ids, node_description, step_connected};
    let data = GraphData {
        nodes: vec![
            nav_node("a.md"),
            nav_node("b.md"),
            nav_node("c.md"),
            nav_node("d.md"),
        ],
        edges: vec![nav_edge("a.md", "c.md"), nav_edge("d.md", "a.md")],
    };
    let around_a = connected_ids(&data, "a.md");
    assert_eq!(around_a, vec!["c.md".to_string(), "d.md".to_string()]);
    let mut focus: Option<String> = None;
    let mut visited = Vec::new();
    for _ in 0..3 {
        focus = step_connected(&around_a, focus.as_deref(), 1);
        visited.push(focus.clone().expect("a neighbour"));
    }
    assert_eq!(
        visited,
        vec!["c.md", "d.md", "c.md"],
        "steps go round the connected nodes only"
    );
    assert!(
        !visited.iter().any(|v| v == "b.md"),
        "an unconnected node is never focused"
    );
    assert_eq!(
        node_description("{name}, {n} links", "Ideas", 2),
        "Ideas, 2 links",
        "the accessible name carries the degree"
    );
}

#[test]
fn req_grph_4_a_position_only_change_needs_no_new_layout_and_node_changes_are_listed() {
    use regolith_markdown_app_ui::{node_changes, same_structure};
    let old = GraphData {
        nodes: vec![nav_node("a.md"), nav_node("b.md")],
        edges: vec![nav_edge("a.md", "b.md")],
    };
    let mut renamed = old.clone();
    renamed.nodes[1].label = "Bee".to_string();
    assert!(
        same_structure(&old, &renamed),
        "a label change does not move any node"
    );
    let grown = GraphData {
        nodes: vec![nav_node("a.md"), nav_node("b.md"), nav_node("c.md")],
        edges: vec![nav_edge("a.md", "b.md"), nav_edge("c.md", "a.md")],
    };
    assert!(!same_structure(&old, &grown));
    let changes = node_changes(&old, &grown);
    assert_eq!(
        changes.added,
        vec!["c.md".to_string()],
        "only the new note needs a place"
    );
    assert!(changes.removed.is_empty());
}

#[test]
fn req_grph_7_the_cached_layout_key_is_stable_and_lives_under_the_cache_folder() {
    use regolith_markdown_app_ui::{layout_cache_key, layout_cache_rel_path};
    let a = GraphData {
        nodes: vec![nav_node("a.md"), nav_node("b.md")],
        edges: vec![nav_edge("a.md", "b.md")],
    };
    let b = GraphData {
        nodes: vec![nav_node("b.md"), nav_node("a.md")],
        edges: vec![nav_edge("a.md", "b.md")],
    };
    let key = layout_cache_key(&a);
    assert_eq!(
        key,
        layout_cache_key(&b),
        "the order the notes came in does not matter"
    );
    let path = layout_cache_rel_path(&key);
    assert_eq!(
        path,
        format!("graph/{key}.positions"),
        "the cache is derived data under the application's Cache folder: {path}"
    );
    assert!(
        !path.contains(".regolith"),
        "never written inside the vault"
    );
}

// ---- REQ-TPL-5: daylight saving (0.2.27) -------------------------------------------------------------

#[test]
fn req_tpl_5_the_civil_date_survives_a_daylight_saving_change() {
    use jiff::{ToSpan, civil::DateTime, tz::TimeZone};
    use regolith_markdown_app_ui::civil_from_zoned;
    // The bundled or system time-zone database is needed here (jiff's default features provide one).
    let tz = TimeZone::get("America/New_York").expect("a New York time zone");
    // Spring forward: on 8 March 2026 the clock goes from 02:00 straight to 03:00.
    let before: DateTime = "2026-03-08T01:59:59".parse().expect("a local time");
    let z = before
        .to_zoned(tz.clone())
        .expect("a local time that exists");
    let after = z.checked_add(1.second()).expect("one second later");
    let c = civil_from_zoned(&after);
    assert_eq!(
        (c.date.year, c.date.month, c.date.day, c.hour, c.minute),
        (2026, 3, 8, 3, 0),
        "the clock skips 02:00 that day"
    );
    // A local time inside the skipped hour resolves forward, and keeps its date.
    let gap: DateTime = "2026-03-08T02:30:00".parse().expect("a local time");
    let gz = gap
        .to_zoned(tz.clone())
        .expect("a time in the gap resolves");
    assert_eq!(
        civil_from_zoned(&gz).date.day,
        8,
        "the date is not moved by the gap"
    );
    // A daily note is a calendar day, not 24 hours: noon on 7 March plus one day is noon on 8 March, even
    // though 8 March is only 23 hours long.
    let noon: DateTime = "2026-03-07T12:00:00".parse().expect("a local time");
    let next = noon.checked_add(1.day()).expect("one day later");
    assert_eq!(next.to_string(), "2026-03-08T12:00:00");
    let next_zoned = next.to_zoned(tz).expect("resolves");
    let nc = civil_from_zoned(&next_zoned);
    assert_eq!(
        (nc.date.day, nc.hour),
        (8, 12),
        "the daily note keeps its date and time"
    );
}

// ---- REQ-GRPH-1, REQ-GRPH-6, REQ-GRPH-7: graph filters, hover preview, the large-graph default (0.2.45) ---------

fn filter_graph(ids: &[(&str, NodeKind)]) -> GraphData {
    GraphData {
        nodes: ids
            .iter()
            .map(|(id, kind)| Node {
                id: id.to_string(),
                kind: *kind,
                label: id.to_string(),
                tags: Vec::new(),
            })
            .collect(),
        edges: Vec::new(),
    }
}

#[test]
fn req_grph_1_the_filter_controls_map_onto_the_graph_filter_and_the_folder_keeps_its_notes() {
    use regolith_markdown_app_ui::graphfilter::{FilterState, folder_prefix_of, shown_graph};
    let state = FilterState {
        folder: folder_prefix_of("notes/a.md"),
        ..FilterState::new()
    };
    assert_eq!(
        state.folder.as_deref(),
        Some("notes/"),
        "this folder keeps the open note's folder"
    );
    let data = filter_graph(&[
        ("notes/a.md", NodeKind::Note),
        ("other/b.md", NodeKind::Note),
    ]);
    let (shown, notice) = shown_graph(&data, 2, &state, regolith_markdown_graph::LARGE_GRAPH_NODES);
    let ids: Vec<&str> = shown.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["notes/a.md"], "only the folder's notes remain");
    assert!(notice.is_none());
    assert_eq!(
        folder_prefix_of("root.md"),
        None,
        "a root note offers no folder filter"
    );
}

#[test]
fn req_grph_6_the_hover_preview_is_bounded_and_skips_frontmatter() {
    use regolith_markdown_app_ui::graphfilter::preview_excerpt;
    let note =
        "---\ntags: [x]\n---\n# Title\n\nline one\nline two\nline three\nline four\nline five\n";
    let preview = preview_excerpt(note, 4, 200);
    assert_eq!(
        preview, "# Title\nline one\nline two\nline three",
        "frontmatter skipped, four lines kept"
    );
    assert!(
        !preview.contains("tags"),
        "the frontmatter never shows in the preview"
    );
    let long = "word ".repeat(100);
    let bounded = preview_excerpt(&long, 4, 200);
    assert!(
        bounded.chars().count() <= 200,
        "the excerpt is bounded in characters"
    );
}

#[test]
fn req_grph_7_a_large_graph_turns_off_the_optional_kinds_and_says_so() {
    use regolith_markdown_app_ui::graphfilter::{FilterState, shown_graph};
    let data = filter_graph(&[
        ("a.md", NodeKind::Note),
        ("pic.png", NodeKind::Attachment),
        ("ghost", NodeKind::Ghost),
    ]);
    let state = FilterState {
        attachments: true,
        unresolved: true,
        ..FilterState::new()
    };
    let (shown, notice) = shown_graph(&data, 20, &state, 10);
    let notice = notice.expect("above the threshold the default applies, and the view says so");
    assert_eq!((notice.nodes, notice.threshold), (20, 10));
    assert!(notice.hidden.contains(&"attachment") && notice.hidden.contains(&"ghost"));
    let ids: Vec<&str> = shown.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["a.md"],
        "the attachment and the ghost are off above the threshold"
    );
    let (_, small) = shown_graph(&data, 5, &state, 10);
    assert!(
        small.is_none(),
        "at or below the threshold nothing changes and there is no notice"
    );
}

// ---- REQ-PDF-1, REQ-PDF-2: the PDF viewer over the pdf-core trait (0.2.46) -----------------------------------------

use regolith_markdown_app_ui::pdfview::{PdfFailure, PdfView, dark_invert};
use regolith_markdown_pdf_core::{
    OutlineItem, PageImage, PageLink, PdfBackend, PdfDocument, PdfError, RectF, TextRun,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A stand-in backend: the bytes choose the behaviour, so no real PDF is needed (REQ-PDF-2: the viewer knows only
/// the trait). `renders` counts the page renders the document has done.
struct FakeBackend {
    renders: Arc<AtomicUsize>,
    text: bool,
}

struct FakeDoc {
    renders: Arc<AtomicUsize>,
    text: bool,
}

impl PdfBackend for FakeBackend {
    fn name(&self) -> String {
        "fake".to_string()
    }
    fn open(&self, bytes: &[u8], password: Option<&str>) -> Result<Box<dyn PdfDocument>, PdfError> {
        if bytes.starts_with(b"%LOCKED") {
            return match password {
                None => Err(PdfError::PasswordRequired),
                Some("open") => Ok(Box::new(FakeDoc {
                    renders: self.renders.clone(),
                    text: self.text,
                })),
                Some(_) => Err(PdfError::WrongPassword),
            };
        }
        if bytes.starts_with(b"%BROKEN") {
            return Err(PdfError::Damaged("no cross-reference table".to_string()));
        }
        Ok(Box::new(FakeDoc {
            renders: self.renders.clone(),
            text: self.text,
        }))
    }
}

impl PdfDocument for FakeDoc {
    fn page_count(&self) -> usize {
        3
    }
    fn page_size(&self, _page: u32) -> Option<(f32, f32)> {
        Some((600.0, 800.0))
    }
    fn render(&self, _page: u32, zoom: f32) -> Result<PageImage, PdfError> {
        self.renders.fetch_add(1, Ordering::SeqCst);
        let (w, h) = ((600.0 * zoom) as u32, (800.0 * zoom) as u32);
        Ok(PageImage {
            width: w,
            height: h,
            rgba: vec![200; (w * h * 4) as usize],
        })
    }
    fn text_layer(&self, _page: u32) -> Result<Vec<TextRun>, PdfError> {
        if self.text {
            Ok(Vec::new())
        } else {
            Err(PdfError::Unsupported(
                "selecting and searching text".to_string(),
            ))
        }
    }
    fn outline(&self) -> Vec<OutlineItem> {
        Vec::new()
    }
    fn links(&self, _page: u32) -> Vec<PageLink> {
        Vec::new()
    }
}

fn fake_backend() -> (FakeBackend, Arc<AtomicUsize>) {
    let renders = Arc::new(AtomicUsize::new(0));
    (
        FakeBackend {
            renders: renders.clone(),
            text: false,
        },
        renders,
    )
}

#[test]
fn req_pdf_2_the_viewer_opens_a_document_only_through_the_backend_trait() {
    let (backend, _) = fake_backend();
    let view = PdfView::open(&backend, b"%PDF plain", None);
    assert_eq!(
        view.page_count(),
        3,
        "the pages come from the document the backend returned"
    );
    assert!(view.failure().is_none());
}

#[test]
fn req_pdf_1_the_current_page_ignores_the_drawing_overscan() {
    let (backend, _) = fake_backend();
    let mut view = PdfView::open(&backend, b"%PDF plain", None);
    view.set_viewport(600.0, 500.0);
    assert_eq!(view.current_page(), 0);
    let top = view.page_top(1);
    let delta = top - view.scroll_top();
    view.scroll_by(delta);
    assert_eq!(
        view.current_page(),
        1,
        "the page at the viewport top, not the overscanned page above it"
    );
    assert_eq!(view.visible().start, 0, "the overscan still draws page 1");
    assert_eq!(
        view.editing_page(),
        1,
        "a page edit acts on the page the person is looking at"
    );

    // 0.5.5: in a window so tall that the end of the document is reached early, page 1 is a sliver at the top. The
    // page shown whole is the current one, and a jump to the last page is not undone by where the scrolling stopped.
    let page = view.page_top(1);
    view.set_viewport(600.0, view.total_height() - page * 0.9);
    view.scroll_by(10_000.0);
    assert!(
        view.scroll_top() < page,
        "a sliver of page 1 is still shown"
    );
    assert_eq!(view.current_page(), 1);
    view.go_to_page(2);
    assert_eq!((view.current_page(), view.editing_page()), (2, 2));
    view.go_to_page(1);
    assert_eq!(view.current_page(), 1);
    view.scroll_by(-10_000.0);
    assert_eq!(view.current_page(), 0, "scrolling ends the jump");
}

#[test]
fn req_pdf_1_continuous_scroll_draws_only_the_visible_pages_and_renders_each_once() {
    let (backend, renders) = fake_backend();
    let mut view = PdfView::open(&backend, b"%PDF plain", None);
    view.set_viewport(600.0, 500.0);
    assert_eq!(
        view.visible(),
        0..2,
        "the first screen and one page of overscan"
    );
    view.scroll_by(10_000.0);
    assert!(
        view.scroll_top() <= view.total_height(),
        "scrolling stays within the document"
    );
    let shown = view.visible();
    assert!(
        shown.end == 3 && shown.start >= 1,
        "the last pages are the ones shown at the bottom"
    );
    view.page_bitmap(2).expect("page 3 renders");
    view.page_bitmap(2)
        .expect("and comes from the cache the second time");
    assert_eq!(
        renders.load(Ordering::SeqCst),
        1,
        "one render for one page at one zoom"
    );
}

#[test]
fn req_pdf_1_zoom_is_clamped_and_fit_uses_the_viewport() {
    let (backend, _) = fake_backend();
    let mut view = PdfView::open(&backend, b"%PDF plain", None);
    for _ in 0..50 {
        view.zoom_in();
    }
    assert_eq!(
        view.zoom(),
        regolith_markdown_app_ui::pdfview::MAX_ZOOM,
        "zoom stops at the largest value"
    );
    view.set_zoom(0.0);
    assert_eq!(view.zoom(), regolith_markdown_app_ui::pdfview::MIN_ZOOM);
    view.set_viewport(300.0, 800.0);
    view.fit(0, regolith_markdown_pdf_core::FitMode::Width);
    // SURF-6 (D265): a fitted page keeps a 16 px margin on each side, so a 600 pt page in a
    // 300 px viewport fits into 268 px, not 300.
    let expected = (300.0 - 2.0 * regolith_markdown_app_ui::pdfview::PAGE_MARGIN) / 600.0;
    assert!(
        (view.zoom() - expected).abs() < 1e-6,
        "a 600 pt page fitted to the 268 px between the margins is {expected}, got {}",
        view.zoom()
    );
    // Fit page takes the smaller of the two ratios, inside the same margins: a tall viewport
    // fits the page's height.
    view.set_viewport(1000.0, 800.0);
    view.fit(0, regolith_markdown_pdf_core::FitMode::Page);
    let by_height = (800.0 - 2.0 * regolith_markdown_app_ui::pdfview::PAGE_MARGIN) / 800.0;
    assert!(
        (view.zoom() - by_height).abs() < 1e-6,
        "the whole page fits by height inside the margins, got {}",
        view.zoom()
    );
    // In a narrow viewport the width is the binding side, exactly as fit width.
    view.set_viewport(300.0, 800.0);
    view.fit(0, regolith_markdown_pdf_core::FitMode::Page);
    assert!(
        (view.zoom() - expected).abs() < 1e-6,
        "fit page in a narrow pane is limited by the width, got {}",
        view.zoom()
    );
}

#[test]
fn req_pdf_1_a_locked_file_asks_for_a_password_and_a_wrong_one_says_so() {
    let (backend, _) = fake_backend();
    let asked = PdfView::open(&backend, b"%LOCKED", None);
    assert_eq!(asked.failure(), Some(&PdfFailure::PasswordRequired));
    let wrong = PdfView::open(&backend, b"%LOCKED", Some("guess"));
    assert_eq!(wrong.failure(), Some(&PdfFailure::WrongPassword));
    let right = PdfView::open(&backend, b"%LOCKED", Some("open"));
    assert!(
        right.failure().is_none(),
        "the right password opens the document"
    );
}

/// D159: a missing PDFium library is a broken app with a clear reason, never a silent switch to a
/// backend with fewer features.
#[test]
fn req_pdf_1_a_missing_backend_is_a_clear_broken_app_error() {
    let view = PdfView::broken("the PDFium library was not found");
    match view.failure() {
        Some(PdfFailure::BackendMissing { reason }) => {
            assert!(reason.contains("broken"), "{reason}");
            assert!(
                reason.contains("the PDFium library was not found"),
                "{reason}"
            );
            assert!(reason.contains("cannot be opened"), "{reason}");
        }
        other => panic!("expected a missing-backend failure, got {other:?}"),
    }
    assert_eq!(
        view.page_count(),
        0,
        "no file is opened without the backend"
    );
    assert!(view.save_bytes().is_err(), "there is nothing to save");
}

#[test]
fn req_pdf_1_a_damaged_file_gives_a_reason_and_offers_the_system_viewer() {
    let (backend, _) = fake_backend();
    let view = PdfView::open(&backend, b"%BROKEN", None);
    match view.failure() {
        Some(PdfFailure::Failed {
            reason,
            system_viewer,
        }) => {
            assert!(
                reason.contains("damaged"),
                "the reason is a sentence for the user: {reason}"
            );
            assert!(
                *system_viewer,
                "a failure other than a password offers the system viewer"
            );
        }
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn req_pdf_1_dark_mode_inverts_colours_and_keeps_transparency() {
    let inverted = dark_invert(&[0, 128, 255, 90, 10, 20, 30, 0]);
    assert_eq!(inverted, vec![255, 127, 0, 90, 245, 235, 225, 0]);
    assert_eq!(
        dark_invert(&[1, 2, 3, 4, 5]).len(),
        4,
        "a trailing partial pixel is dropped"
    );
}

#[test]
fn req_pdf_1_the_outline_and_text_layer_say_so_when_the_backend_cannot_supply_them() {
    let (backend, _) = fake_backend();
    let view = PdfView::open(&backend, b"%PDF plain", None);
    assert!(
        view.outline_items().is_empty(),
        "no outline from this backend"
    );
    let reason = view
        .text_unavailable()
        .expect("the text layer is unavailable here");
    assert!(
        reason.contains("not supported"),
        "the reason names the limit: {reason}"
    );
}

// ---- REQ-WIN-11: the window's scale factor reaches the page raster (0.2.47) ---------------------------------------

#[test]
fn req_win_11_pdf_pages_are_rasterised_at_the_window_scale_factor_and_keep_their_logical_size() {
    let (backend, _) = fake_backend();
    let mut view = PdfView::open(&backend, b"%PDF plain", None);
    view.set_device_scale(2.0);
    let sharp = view.page_bitmap(0).expect("page 0 renders");
    assert_eq!(
        sharp.width, 1200,
        "a 600 pt page at zoom 1 on a 2x window has 1200 pixels"
    );
    assert!(
        (view.zoom() - 1.0).abs() < 1e-6,
        "the zoom stays logical; only the raster is scaled"
    );
    view.set_device_scale(1.0);
    let plain = view.page_bitmap(0).expect("page 0 renders again at 1x");
    assert_eq!(
        plain.width, 600,
        "a new scale is a new raster, not the cached 2x picture"
    );
    view.set_device_scale(100.0);
    assert_eq!(view.device_scale(), 4.0, "the scale is clamped");
}

// ---- REQ-WIN-5: the window's tab, split and window commands, headless ----
//
// The window methods need a window, but each command is a thin call over pure parts: the tab list, the pane model and
// the sync layer. These tests run the same sequences the commands run, over those parts (D99, D101).

#[test]
fn req_win_5_tab_commands_close_to_a_neighbour_reopen_in_order_and_move_between_lists() {
    use regolith_markdown_app_ui::tabs::TabList;
    // A window's tab bar: three notes, the middle one active.
    let mut tabs: TabList<&str> = TabList::new();
    let a = tabs.open("a.md");
    let b = tabs.open("b.md");
    let c = tabs.open("c.md");
    tabs.activate(b);
    // Close the active tab: the neighbour that now sits there is active; it can be reopened.
    assert!(tabs.close(b));
    assert_eq!(tabs.active().map(|t| t.id), Some(c));
    assert_eq!(tabs.closed_count(), 1);
    assert!(!tabs.close(b), "a closed tab cannot be closed again");
    // Reopen: the tab comes back and is active.
    let again = tabs.reopen_closed().expect("a closed tab");
    assert_eq!(tabs.active().map(|t| t.id), Some(again));
    assert_eq!(tabs.get(again), Some(&"b.md"));
    // Reorder, as a tab drag does.
    assert!(tabs.move_to(a, 2));
    let order: Vec<&str> = tabs.tabs().iter().map(|t| t.payload).collect();
    assert_eq!(order.len(), 3);
    assert_eq!(order.last(), Some(&"a.md"));
    // Move a tab to another window's list: taken without being recorded as closed, adopted and active there.
    let mut other: TabList<&str> = TabList::new();
    let closed_before = tabs.closed_count();
    let taken = tabs.take(c).expect("an open tab");
    assert_eq!(tabs.closed_count(), closed_before);
    let moved = other.adopt(taken.payload);
    assert_eq!(other.active().map(|t| t.id), Some(moved));
    assert_eq!(other.get(moved), Some(&"c.md"));
    assert_eq!(tabs.len(), 2);
}

#[test]
fn req_win_5_closing_the_last_tab_shows_the_start_surface_not_a_new_note() {
    let source = window_source();
    let close = fn_body(&source, "close_tab");
    assert!(
        close.contains("self.show_start("),
        "the last close shows the start surface"
    );
    assert!(
        !close.contains("self.add_tab("),
        "the last close must not open a note"
    );
    let closable = fn_body(&source, "closable_tab");
    assert!(
        closable.contains("TabView::Start"),
        "the standing start tab is not closable"
    );
    let start = fn_body(&source, "show_start");
    assert!(
        start.contains("view: TabView::Start"),
        "the standing tab has its own view"
    );
}

#[test]
fn req_win_5_closing_a_split_joins_the_panes_and_keeps_the_active_tab() {
    use regolith_markdown_app_ui::tabs::TabList;
    let mut first: TabList<&str> = TabList::new();
    first.open("a.md");
    let a2 = first.open("b.md");
    first.activate(a2);
    let mut second: TabList<&str> = TabList::new();
    second.open("c.md");
    let c2 = second.open("d.md");
    second.activate(c2);
    let kept = first
        .merge_from(&mut second)
        .expect("the second pane had an active tab");
    let order: Vec<&str> = first.tabs().iter().map(|t| t.payload).collect();
    assert_eq!(order, ["a.md", "b.md", "c.md", "d.md"]);
    assert!(second.is_empty());
    assert_eq!(first.active().map(|t| t.id), Some(kept));
    assert_eq!(first.get(kept), Some(&"d.md"));
}

#[test]
fn req_win_5_a_layout_with_a_split_survives_the_save_and_load_conversion() {
    use regolith_markdown_app_ui::panes::{
        Panes, clamp_ratio, from_node, ratio_from_drag, to_window_layout,
    };
    use regolith_markdown_vault_core::VaultPath;
    use regolith_markdown_workspace::{PaneLayout, SplitDirection, TabLayout};
    let tab = |p: &str| TabLayout {
        path: VaultPath::new(p).expect("a valid path"),
        mode: EditorMode::LivePreview,
        selections: Vec::new(),
        scroll: 0.0,
    };
    // The user splits, then drags the divider to a third of the column.
    let ratio = ratio_from_drag(0.5, -200.0, 1200.0);
    assert!((ratio - (0.5 - 200.0 / 1200.0)).abs() < 1e-6);
    let panes = Panes {
        first: PaneLayout {
            tabs: vec![tab("a.md"), tab("b.md")],
            active: 1,
        },
        second: Some((
            SplitDirection::Horizontal,
            ratio,
            PaneLayout {
                tabs: vec![tab("c.md")],
                active: 0,
            },
        )),
    };
    let saved = to_window_layout(&panes, None);
    let restored = from_node(&saved.root);
    assert_eq!(restored.first.tabs.len(), 2);
    assert_eq!(restored.first.active, 1);
    let (direction, got, second) = restored.second.expect("the split comes back");
    assert_eq!(direction, SplitDirection::Horizontal);
    assert_eq!(got, clamp_ratio(ratio));
    assert_eq!(second.tabs.len(), 1);
}

#[test]
fn req_win_5_the_side_panes_resize_and_clamp_to_the_window() {
    use regolith_markdown_app_ui::panes::{
        DEFAULT_PANEL_PX, MAX_PANEL_PX, MIN_PANEL_PX, clamp_panel_width, panel_width_from_drag,
    };
    // The default is the old fixed 260 px, so an untouched window draws exactly as it did.
    assert_eq!(DEFAULT_PANEL_PX, 260.0);
    // A drag widens or narrows the pane, and the four sides clamp at the limits.
    assert_eq!(panel_width_from_drag(260.0, 80.0, 1280.0), 340.0);
    assert_eq!(panel_width_from_drag(260.0, -80.0, 1280.0), 180.0);
    assert_eq!(
        panel_width_from_drag(260.0, 1000.0, 1280.0),
        448.0,
        "the 35 % cap holds"
    );
    assert_eq!(
        panel_width_from_drag(260.0, 1000.0, 1600.0),
        MAX_PANEL_PX,
        "the upper limit holds before the share cap does"
    );
    assert_eq!(
        panel_width_from_drag(260.0, -1000.0, 1280.0),
        MIN_PANEL_PX,
        "the lower limit holds"
    );
    // No pane takes more than 35 % of the window, and a narrow window still lays both out.
    assert_eq!(clamp_panel_width(400.0, 900.0), 315.0);
    assert_eq!(clamp_panel_width(400.0, 400.0), 140.0);
}

#[test]
fn req_win_5_a_collapsed_pane_keeps_its_width_and_its_sidebar_tab() {
    // D277: collapsing only flips the flag. The width it comes back to and the sidebar's active tab are stored
    // elsewhere and must not be touched by collapse or expand.
    let source = window_source();
    let collapse = fn_body(&source, "collapse_pane");
    assert!(collapse.contains("self.files_collapsed = true"));
    assert!(collapse.contains("self.outline_collapsed = true"));
    for kept in ["files_width", "outline_width", "sidebar_tab"] {
        assert!(
            !collapse.contains(kept),
            "collapse_pane must not change {kept}"
        );
    }
    let expand = fn_body(&source, "expand_pane");
    assert!(expand.contains("self.files_collapsed = false"));
    assert!(expand.contains("self.outline_collapsed = false"));
    for kept in ["files_width", "outline_width", "sidebar_tab"] {
        assert!(!expand.contains(kept), "expand_pane must not change {kept}");
    }
    // Both are saved with the window, so a restart brings the same pane back.
    assert!(fn_body(&source, "save_layout").contains("self.layout_to_save("));
    let save = fn_body(&source, "layout_to_save");
    assert!(save.contains("layout.files_width = self.files_width"));
    assert!(save.contains("layout.outline_collapsed = self.outline_collapsed"));
    let restore = fn_body(&source, "apply_layout_inner");
    assert!(restore.contains("panes::clamp_panel_width(layout.files_width"));
    assert!(restore.contains("self.outline_collapsed = layout.outline_collapsed"));
}

#[test]
fn req_win_5_an_edit_in_one_view_reaches_the_other_view_of_the_note_exactly() {
    use regolith_markdown_app_ui::sync::{
        CrMap, applied_to_editor_edits, editor_text, edits_to_transaction,
    };
    use regolith_markdown_editor_core::{Applied, EditDelta, Selection, Version};
    // Two panes show one CRLF note. The user types a line break and a letter in the first.
    let session = "one\r\ntwo\r\n";
    let map = CrMap::from_session_text(session);
    let tx = edits_to_transaction(
        &[(3..3, "\n".to_string()), (4..4, "x".to_string())],
        &map,
        vec![Selection::caret(3)],
        (5, 5),
        false,
    )
    .expect("a transaction");
    // The session text after the transaction: the break is a CRLF, nothing else changed.
    let mut after = String::new();
    let mut at = 0;
    for c in &tx.changes {
        after.push_str(&session[at..c.range.start]);
        after.push_str(&c.insert);
        at = c.range.end;
    }
    after.push_str(&session[at..]);
    assert_eq!(after, "one\r\nx\r\ntwo\r\n");
    // The second view gets the same change as edits on its LF text.
    let applied = Applied {
        old_version: Version(0),
        new_version: Version(1),
        deltas: tx
            .changes
            .iter()
            .map(|c| EditDelta {
                range: c.range.clone(),
                new_len: c.insert.len(),
            })
            .collect(),
        selection: Vec::new(),
    };
    let edits = applied_to_editor_edits(&applied, &map, &after).expect("edits");
    let mut other_view = editor_text(session);
    for (range, text) in &edits {
        other_view.replace_range(range.clone(), text);
    }
    assert_eq!(other_view, editor_text(&after));
}

// ---- query refresh and card size (0.3.28; written, not compiled, D54) ---------------------------------------

#[test]
fn req_qry_9c_a_query_card_reads_a_copy_of_the_index_and_is_drawn_again_when_the_index_changes() {
    use regolith_markdown_app_ui::blockviews::{BlockViews, CardState, QUERY_KIND, ROW_HEIGHT};
    use regolith_markdown_blocks::query::{MemoryData, NoteRow};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    let note = |path: &str| NoteRow {
        path: path.into(),
        name: path.trim_end_matches(".md").into(),
        folder: String::new(),
        title: path.into(),
        ext: "md".into(),
        modified_secs: 1_790_000_000,
        size: 10,
        tags: Vec::new(),
        aliases: Vec::new(),
        props: Vec::new(),
        links_out: 0,
        links_in: 0,
        orphan: false,
        headings: 0,
        open_tasks: 0,
        unresolved_links: 0,
        words: 3,
    };
    let index = |version: u64, paths: &[&str]| {
        Arc::new(MemoryData {
            version,
            notes: paths.iter().map(|p| note(p)).collect(),
            ..Default::default()
        })
    };
    let wait_for_rows = |views: &mut BlockViews, id: &str, rows: usize| -> CardState {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            views.pump(Instant::now());
            if let Some(card) = views.card(id)
                && card.rows.len() == rows
                && !card.refreshing
            {
                return card.clone();
            }
            assert!(
                Instant::now() < deadline,
                "the card never showed {rows} rows"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };

    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    let id = views
        .request(
            QUERY_KIND,
            "from: notes\nview: table\ncolumns: [name]\n",
            600,
        )
        .expect("a query is drawn in place");
    assert!(views.wants_data(), "a page with a query asks for the index");
    views.take_new_requests();

    // REQ-QRY-9: with no copy of the index the window is told to make one at once; then only 250 ms after the last
    // change of the index, once.
    assert!(views.index_due(1, 0));
    views.set_data(Some(index(1, &["a.md", "b.md"])));
    views.sync_queries();
    assert!(!views.index_due(1, 100), "nothing changed");
    assert!(!views.index_due(2, 1_000), "the index changed just now");
    assert!(views.index_due(2, 1_250), "250 ms after the last change");
    assert!(!views.index_due(2, 1_300), "once");

    let two = wait_for_rows(&mut views, &id, 2);
    // The index changed: a copy with one more note draws the card again, and the card is one row taller.
    views.set_data(Some(index(2, &["a.md", "b.md", "c.md"])));
    views.sync_queries();
    let three = wait_for_rows(&mut views, &id, 3);
    assert_eq!(three.height - two.height, ROW_HEIGHT);
    assert_eq!(views.data_version(), Some(2));
}

#[test]
fn req_blk_10e_a_picture_card_is_as_tall_as_its_picture_and_a_chart_is_drawn_in_ink_that_shows_on_the_page()
 {
    use regolith_markdown_app_ui::blockviews::{
        BlockViews, CARD_PAD, chart_theme, picture_box, picture_height, svg_size,
    };
    use std::time::{Duration, Instant};
    let mut views = BlockViews::new("dark", Duration::from_secs(30), 16);
    for kind in ["rg-chart", "rg-svg"] {
        let source = regolith_markdown_blocks::starter(kind).expect("every kind has a starter");
        let id = views.request(kind, source, 600).expect("drawn in place");
        views.take_new_requests();
        let deadline = Instant::now() + Duration::from_secs(10);
        while views.card(&id).is_some_and(|c| !c.ready) && Instant::now() < deadline {
            views.pump(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
        let card = views.card(&id).expect("card");
        let picture = card.picture.as_deref().expect("a picture");
        let size = svg_size(picture);
        assert!(size.is_some(), "{kind}: a picture declares its size");
        assert_eq!(card.height, CARD_PAD + picture_height(600, size), "{kind}");
        assert_eq!(picture_box(card), picture_height(600, size), "{kind}");
        if kind == "rg-chart" {
            assert!(
                picture.contains("#e9edf1"),
                "the dark page needs the crimson theme's light ink"
            );
        }
    }
    assert_eq!(chart_theme("dark").foreground, "#e9edf1");
}

// ---- REQ-QRY-6, REQ-BLK-1, REQ-BLK-3, REQ-TASK-5 and REQ-SET-2 in the window's block views ----------------

fn block(kind: &str, source: &str) -> (String, String) {
    (kind.to_string(), source.to_string())
}

#[test]
fn req_qry_6_b_an_empty_cell_leaves_no_gap_between_separators() {
    assert_eq!(join_cells(&["a", "", "b"]), format!("a{CELL_SEPARATOR}b"));
    assert_eq!(join_cells(&["", "x", " "]), "x");
    assert_eq!(join_cells(&["", ""]), "");
    assert_eq!(join_cells::<&str>(&[]), "");
}

#[test]
fn req_blk_1_c_the_blocks_of_a_note_are_found_the_way_the_editor_asks_for_them() {
    let note = "```rg-chart\ntype: bar\n```\n```rust\nfn x() {}\n```\n```rg-svg\r\n<svg/>\r\n```\n";
    let found = drawn_blocks_in(note);
    assert_eq!(found.len(), 2, "rust stays code: {found:?}");
    assert!(found.contains(&block("rg-chart", "type: bar")));
    assert!(found.contains(&block("rg-svg", "<svg/>")));
}

#[test]
fn req_blk_1_d_only_the_same_fence_closes_a_drawn_block() {
    let note = "~~~rg-chart\ntype: bar\n```\n~~~\n````md\n```rg-svg\n<svg/>\n```\n````\n````rg-svg\n<b/>\n````\n";
    let found = drawn_blocks_in(note);
    assert!(
        found.contains(&block("rg-chart", "type: bar\n```")),
        "{found:?}"
    );
    assert!(found.contains(&block("rg-svg", "<b/>")), "{found:?}");
    assert_eq!(found.len(), 2, "a block shown inside another is its text");
}

#[test]
fn req_blk_3_c_a_closed_note_drops_only_the_cards_no_open_note_draws() {
    let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
    let shared = v.request("rg-chart", "type: bar", 600).expect("drawn");
    let shared_narrow = v.request("rg-chart", "type: bar", 300).expect("drawn");
    let only_closed = v.request("rg-chart", "type: line", 600).expect("drawn");
    v.take_new_requests();
    assert!(v.card(&only_closed).is_some());
    // The closed note drew both charts; the open note still draws `type: bar` at some width.
    let closed = drawn_blocks_in("```rg-chart\ntype: bar\n```\n```rg-chart\ntype: line\n```\n");
    let kept = drawn_blocks_in("```rg-chart\ntype: bar\n```\n");
    assert_eq!(v.drop_unused(&closed, &kept), 1);
    assert!(
        v.card(&only_closed).is_none(),
        "the card of a closed block is dropped"
    );
    assert!(
        v.card(&shared).is_some(),
        "a block an open note draws keeps its card"
    );
    assert!(v.card(&shared_narrow).is_some(), "at every width");
}

#[test]
fn req_set_2_b_a_theme_switch_draws_the_blocks_again_in_the_new_colors() {
    let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
    let id = v.request("rg-chart", "type: bar", 600).expect("drawn");
    v.take_new_requests();
    assert!(v.card(&id).is_some());
    v.set_theme(
        "dark",
        BlockColors::from_rgb("dark", 0x0000_0000, 0x00ff_ffff, 0x0088_8888, 0x0033_3333),
    );
    assert!(v.card(&id).is_none(), "the old cards are dropped");
    let before = v.pending();
    assert_eq!(
        v.request("rg-chart", "type: bar", 600).as_deref(),
        Some(id.as_str())
    );
    assert_eq!(
        v.pending(),
        before + 1,
        "the same block is queued again under the new theme; the draw in the old colors still counts as in flight"
    );
    // Switching to the theme that is already set changes nothing.
    v.take_new_requests();
    v.set_theme("dark", BlockColors::from_rgb("dark", 0, 0, 0, 0));
    assert!(v.card(&id).is_some());
    // A new text size or thickness keeps the theme but drops the window's views: the cards go with them, and the
    // block is asked for again as a new one.
    v.drop_cards();
    assert!(v.card(&id).is_none());
    v.request("rg-chart", "type: bar", 600).expect("drawn");
    assert_eq!(v.take_new_requests().len(), 1, "the block gets a new view");
}

#[test]
fn req_task_5_b_saved_views_are_read_and_a_bad_one_is_left_out() {
    let good = SavedViewFile {
        name: "week".to_string(),
        text: "limit = 5\n".to_string(),
    };
    let bad = SavedViewFile {
        name: "broken".to_string(),
        text: "this = [is not valid toml".to_string(),
    };
    let (views, stamp) = saved_views_from(&[good.clone(), bad.clone()]);
    assert_eq!(
        views.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        vec!["week"]
    );
    assert_eq!(views[0].limit, Some(5));
    let (_, again) = saved_views_from(&[good.clone(), bad]);
    assert_eq!(stamp, again, "the same files give the same stamp");
    let edited = SavedViewFile {
        name: "week".to_string(),
        text: "limit = 6\n".to_string(),
    };
    assert_ne!(
        stamp,
        saved_views_from(&[edited]).1,
        "an edit changes the stamp"
    );
}

fn card_row(cells: &[&str]) -> CardRow {
    CardRow {
        cells: cells.iter().map(|c| (*c).to_string()).collect(),
        open: None,
        toggle: None,
        done: false,
    }
}

#[test]
fn req_qry_6_c_a_header_names_only_the_columns_the_rows_show() {
    let columns: Vec<String> = ["text", "due", "priority", "name"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let none_have_priority = vec![
        card_row(&["Draft", "2026-10-25", "", "Alpha"]),
        card_row(&["Review", "", "", "Notes"]),
    ];
    assert_eq!(
        header_cells(&columns, &none_have_priority),
        vec!["text", "due", "name"]
    );
    let one_has_priority = vec![
        card_row(&["a", "", "high", "b"]),
        card_row(&["c", "d", "", "e"]),
    ];
    assert_eq!(header_cells(&columns, &one_has_priority).len(), 4);
    assert_eq!(
        header_cells(&columns, &[]).len(),
        4,
        "with no rows every column is named"
    );
}

#[test]
fn req_set_2_c_the_chosen_theme_is_kept_in_the_settings_text_and_everything_else_stays() {
    let existing = "[appearance]\nui_scale = 1.5\n\n[custom]\nkeep = \"me\"\n";
    let text = settings_with_theme(existing, true).expect("the text parses");
    assert_eq!(theme_setting(&text).as_deref(), Some("dark"));
    assert!(text.contains("ui_scale"), "{text}");
    assert!(
        text.contains("keep = \"me\""),
        "a key this version does not know is kept: {text}"
    );
    let light = settings_with_theme(&text, false).expect("the text parses");
    assert_eq!(theme_setting(&light).as_deref(), Some("light"));
    assert_eq!(theme_setting(""), None, "no choice saved");
}

#[test]
fn req_set_5_the_scale_settings_clamp_apply_and_leave_the_rest_alone() {
    // SET-5: fractions in the file, 100 % when a key is missing, wrong or out of range.
    assert_eq!(scale_in(""), ScaleSettings::default());
    assert_eq!(
        scale_in("[appearance]\ntext_scale = \"large\"\nui_scale = 1.1\n"),
        ScaleSettings {
            text: 1.0,
            ui: 1.1,
            weight: 500
        },
        "a wrong type is the default for that key only"
    );
    let original =
        "appearance.theme = \"dark\"\nhistory.enabled = false\n[custom]\nkeep = \"me\"\n";
    let text = settings_with_scale(original, TEXT_SCALE_KEY, 9.0).expect("the text parses");
    assert_eq!(
        scale_in(&text),
        ScaleSettings {
            text: 3.0,
            ui: 1.0,
            weight: 500
        },
        "an out-of-range value is written as the range's end, not as 100 %"
    );
    assert!(
        text.contains("history.enabled = false") && text.contains("keep = \"me\""),
        "every other key survives the write: {text}"
    );
    let both = settings_with_scale(&text, UI_SCALE_KEY, 0.1).expect("the text parses");
    assert_eq!(
        scale_in(&both),
        ScaleSettings {
            text: 3.0,
            ui: 0.5,
            weight: 500
        }
    );
    // The Appearance section offers both controls; the XTEST row clicks them.
    let src = std::fs::read_to_string(repo_root().join("crates/app-ui/src/window/settings.rs"))
        .expect("read settings.rs");
    assert!(src.contains("settings-text-scale") && src.contains("settings-ui-scale"));
}

#[test]
fn req_set_2_d_the_settings_file_is_created_updated_and_never_overwritten_when_it_does_not_parse() {
    let dir = TempDir::new("themepref").expect("temp dir");
    let path = dir.path().join("state").join("settings.toml");
    assert_eq!(saved_theme_at(&path), None, "no file yet");
    save_theme_choice_at(&path, true).expect("creates the folder and the file");
    assert_eq!(saved_theme_at(&path).as_deref(), Some("dark"));
    save_theme_choice_at(&path, false).expect("updates the file");
    assert_eq!(saved_theme_at(&path).as_deref(), Some("light"));
    std::fs::write(&path, "this = [is not valid").expect("write");
    assert!(save_theme_choice_at(&path, true).is_err());
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "this = [is not valid",
        "a file that does not parse is left as it is"
    );
}

#[test]
fn req_set_2_e_a_saved_dark_starts_dark_and_the_command_line_wins() {
    // D213: dark only. A saved light/auto or a plain launch still starts dark.
    assert!(starts_dark(false, None));
    assert!(starts_dark(false, Some("light")));
    assert!(starts_dark(false, Some("auto")));
    assert!(starts_dark(false, Some("dark")));
    assert!(starts_dark(true, Some("light")));
}

// ---- REQ-PDF-2: text, search, selection and links in the viewer ---------------------------------------

/// A stand-in backend with real text: page 0 has "hello world" and "foo bar", page 1 has "Hello again". Page 0 has one
/// link to page 1.
struct TextBackend;

struct TextDoc;

fn text_run(text: &str, x: f32, y: f32, width: f32) -> TextRun {
    TextRun {
        text: text.to_string(),
        rect: RectF {
            x,
            y,
            width,
            height: 12.0,
        },
        ends: Vec::new(),
    }
}

impl PdfBackend for TextBackend {
    fn name(&self) -> String {
        "text".to_string()
    }
    fn open(
        &self,
        _bytes: &[u8],
        _password: Option<&str>,
    ) -> Result<Box<dyn PdfDocument>, PdfError> {
        Ok(Box::new(TextDoc))
    }
}

impl PdfDocument for TextDoc {
    fn page_count(&self) -> usize {
        2
    }
    fn page_size(&self, _page: u32) -> Option<(f32, f32)> {
        Some((600.0, 800.0))
    }
    fn render(&self, _page: u32, _zoom: f32) -> Result<PageImage, PdfError> {
        Err(PdfError::Unsupported("drawing".to_string()))
    }
    fn text_layer(&self, page: u32) -> Result<Vec<TextRun>, PdfError> {
        Ok(match page {
            0 => vec![
                text_run("hello world", 10.0, 0.0, 110.0),
                text_run("foo bar", 10.0, 20.0, 70.0),
            ],
            _ => vec![text_run("Hello again", 10.0, 0.0, 110.0)],
        })
    }
    fn outline(&self) -> Vec<OutlineItem> {
        Vec::new()
    }
    fn links(&self, page: u32) -> Vec<PageLink> {
        if page == 0 {
            vec![PageLink::Internal {
                rect: RectF {
                    x: 10.0,
                    y: 40.0,
                    width: 50.0,
                    height: 12.0,
                },
                page: 1,
            }]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn req_pdf_2_e_a_search_finds_every_occurrence_on_every_page_and_stepping_goes_round() {
    let mut view = PdfView::open(&TextBackend, b"%PDF", None);
    assert_eq!(view.search("hello"), 2, "one on each page, ignoring case");
    let pages: Vec<usize> = view.hits().iter().map(|h| h.page).collect();
    assert_eq!(pages, vec![0, 1]);
    assert_eq!(
        view.current_hit().map(|h| h.page),
        Some(0),
        "the first find is current"
    );
    assert_eq!(view.hits()[0].rects.len(), 1, "a rectangle to colour");
    assert_eq!(view.step_hit(true).map(|h| h.page), Some(1));
    assert_eq!(
        view.step_hit(true).map(|h| h.page),
        Some(0),
        "after the last, the first"
    );
    assert_eq!(
        view.step_hit(false).map(|h| h.page),
        Some(1),
        "before the first, the last"
    );
    assert_eq!(view.search("zzz"), 0);
    assert!(view.step_hit(true).is_none(), "nothing to step to");
    assert_eq!(view.search("  "), 0, "a blank search finds nothing");
    view.search("foo");
    view.clear_search();
    assert!(view.hits().is_empty() && view.search_query().is_empty());
}

#[test]
fn req_pdf_2_f_a_drag_selects_text_and_the_selection_has_rectangles_and_copies_as_text() {
    let mut view = PdfView::open(&TextBackend, b"%PDF", None);
    assert!(!view.has_selection());
    view.begin_selection(0, 70.0, 5.0); // "hello world", 6 characters in: the start of "world"
    assert!(!view.has_selection(), "a click alone selects nothing");
    view.extend_selection(0, 500.0, 5.0); // to the end of the line
    assert!(view.has_selection());
    assert_eq!(view.selected_text().as_deref(), Some("world"));
    assert_eq!(view.selection_rects_on(0).len(), 1);
    assert!(
        view.selection_rects_on(1).is_empty(),
        "no rectangles on another page"
    );
    view.extend_selection(0, 40.0, 25.0); // down onto "foo bar", 3 characters in
    assert_eq!(view.selected_text().as_deref(), Some("world\nfoo"));
    assert_eq!(
        view.selection_rects_on(0).len(),
        2,
        "a rectangle on each line"
    );
    view.extend_selection(1, 20.0, 5.0);
    assert_eq!(
        view.selected_text().as_deref(),
        Some("world\nfoo"),
        "a point on another page is ignored"
    );
    view.clear_selection();
    assert!(!view.has_selection() && view.selected_text().is_none());
}

#[test]
fn req_pdf_2_g_a_click_finds_the_link_under_it_and_a_page_top_is_where_the_pages_before_it_end() {
    let mut view = PdfView::open(&TextBackend, b"%PDF", None);
    assert!(matches!(
        view.link_at(0, 20.0, 45.0),
        Some(PageLink::Internal { page: 1, .. })
    ));
    assert!(view.link_at(0, 500.0, 500.0).is_none());
    assert!(view.link_at(1, 20.0, 45.0).is_none(), "page 1 has no links");
    assert_eq!(view.page_top(0), 0.0);
    assert_eq!(
        view.page_top(1),
        800.0 + regolith_markdown_app_ui::pdfview::PAGE_GAP
    );
    view.set_zoom(2.0);
    assert_eq!(
        view.page_top(1),
        1600.0 + regolith_markdown_app_ui::pdfview::PAGE_GAP
    );
}

#[test]
fn req_cmd_2_a_a_one_line_text_box_turns_line_breaks_into_spaces_and_changes_nothing_else() {
    assert_eq!(one_line("a\nb\r\nc"), "a b  c", "a line break is a space");
    assert_eq!(
        one_line("  keep  spaces "),
        "  keep  spaces ",
        "typed spaces stay"
    );
    assert_eq!(one_line(""), "");
    assert_eq!(
        one_line("日本語\nテスト"),
        "日本語 テスト",
        "not only ASCII"
    );
}

#[test]
fn req_pdf_2_b_a_highlight_is_kept_in_a_sidecar_and_never_written_into_the_pdf() {
    use regolith_markdown_app_ui::{
        add_pdf_highlight, annotation_rects, load_pdf_annotations, save_pdf_annotations, sidecar_in,
    };
    use regolith_markdown_pdf_core::RectF;
    use regolith_markdown_vault_core::VaultPath;

    let dir = TempDir::new("pdf-annotations").expect("temp dir");
    let pdf = VaultPath::new("docs/guide.pdf").expect("path");
    let sidecar = sidecar_in(dir.path(), &pdf);
    assert!(!sidecar.exists(), "opening does not write a sidecar");

    let mut annotations = load_pdf_annotations(dir.path(), &pdf).expect("load");
    assert!(annotations.is_empty());
    let first = add_pdf_highlight(
        &mut annotations,
        3,
        vec![RectF {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 12.0,
        }],
        "selected words".to_string(),
    );
    assert_eq!(first.id, "a1");
    assert_eq!(first.page, 3);
    assert_eq!(first.quote.as_deref(), Some("selected words"));
    assert_eq!(annotation_rects(&first).len(), 1);
    save_pdf_annotations(dir.path(), &pdf, &annotations).expect("save");

    let again = load_pdf_annotations(dir.path(), &pdf).expect("reload");
    assert_eq!(again, annotations, "the highlight survives a reload");
    let second = add_pdf_highlight(&mut annotations, 3, vec![], "more".to_string());
    assert_eq!(second.id, "a2", "ids are not reused");
    assert_eq!(
        load_pdf_annotations(dir.path(), &pdf).unwrap().len(),
        1,
        "nothing is written before save"
    );
    save_pdf_annotations(dir.path(), &pdf, &annotations).expect("save again");
    assert_eq!(load_pdf_annotations(dir.path(), &pdf).unwrap().len(), 2);
    assert_eq!(sidecar.extension().and_then(|e| e.to_str()), Some("json"));
}

#[test]
fn req_set_2_dark_is_the_only_mode_and_old_choices_migrate() {
    use regolith_markdown_app_model::{ThemeKind, ThemeMode, builtin_themes, select_theme};
    use regolith_markdown_app_ui::{
        dark_for, mode_text, saved_theme_mode_at, settings_with_theme_mode, theme_mode,
        theme_setting,
    };

    let themes = builtin_themes();
    assert_eq!(theme_mode(None), ThemeMode::Dark);
    assert_eq!(theme_mode(Some("light")), ThemeMode::Dark);
    assert_eq!(theme_mode(Some("auto")), ThemeMode::Dark);
    assert!(dark_for(ThemeMode::Light, false));
    assert!(dark_for(ThemeMode::Auto, false));
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Auto] {
        let chosen = select_theme(mode, false, false, &themes).expect("the theme");
        assert_eq!(chosen.kind, ThemeKind::HighContrast);
        assert_eq!(chosen.id, "dark");
    }
    let settings =
        settings_with_theme_mode("[appearance]\ntheme = \"light\"\n", ThemeMode::Auto).unwrap();
    assert_eq!(theme_setting(&settings).as_deref(), Some("dark"));
    assert_eq!(mode_text(ThemeMode::Auto), "dark");
    assert_eq!(mode_text(ThemeMode::Light), "dark");
    assert_eq!(
        saved_theme_mode_at(Path::new("/no/such/settings.toml")),
        ThemeMode::Dark
    );
}

#[test]
fn req_set_2_the_appearance_surface_has_no_light_or_per_colour_controls() {
    // D213: dark only. These controls must not come back without the owner reversing the decision.
    let source = window_source();
    for id in [
        "settings-theme",
        "settings-high-contrast",
        "settings-colour-token",
        "settings-apply-colour",
        "appearance-accent-default",
        "appearance-high-contrast",
    ] {
        assert!(
            !source.contains(&format!(".id(\"{id}\")")),
            "D213 removed the {id} control"
        );
    }
    let pane = fn_body(&source, "settings_appearance_page");
    assert!(
        pane.contains("settings-load-theme"),
        "a theme file can still be loaded"
    );
    assert!(
        pane.contains("settings-reset-theme"),
        "the built-in theme can still be restored"
    );
}

/// SET-6: Settings is a popup over the note with one page per section, not a document tab.
#[test]
fn req_qc_4_settings_is_a_popup_with_one_page_per_section() {
    let source = window_source();
    assert!(
        !source.contains("TabView::Settings"),
        "the Settings tab is gone"
    );
    assert!(
        !source.contains("open_settings_tab"),
        "the tab opener is gone"
    );
    let open = fn_body(&source, "open_settings_at");
    assert!(!open.contains("tabs.open("), "opening Settings adds no tab");
    assert!(
        !open.contains("new_tab_editor"),
        "opening Settings spends no editor"
    );
    let modal = fn_body(&source, "settings_modal");
    assert!(
        modal.contains("if !self.settings_open"),
        "a closed popup draws nothing"
    );
    assert!(
        modal.contains("settings-scrim"),
        "the backdrop closes the popup"
    );
    let settings = source
        .find("children(self.settings_modal(window, cx))")
        .expect("the popup is drawn");
    for layer in [
        "children(self.context_menu_overlay(window, cx))",
        "children(self.overlay_layer(window, cx))",
        "children(self.history_ask_card(cx))",
    ] {
        let below = source.find(layer).expect(layer);
        assert!(settings > below, "the popup is drawn after {layer}");
    }
    // D360: the PDF tool menu hangs under its button and paints late, so it may not be open here.
    assert!(
        open.contains("self.pdf_tool_menu = None"),
        "opening the popup closes the pdf dropdown"
    );
    for page in [
        "settings_appearance_page",
        "settings_editor_page",
        "settings_vault_page",
        "settings_history_page",
        "settings_help_page",
    ] {
        assert!(source.contains(&format!("fn {page}(")), "{page} exists");
    }
}

#[test]
fn req_set_2_the_one_theme_carries_the_crimson_accent() {
    use regolith_markdown_app_model::{ThemeKind, builtin_themes};
    use regolith_markdown_app_ui::{hex_color, parse_hex_color};

    let themes = builtin_themes();
    assert_eq!(themes.len(), 1, "the app ships one theme");
    assert_eq!(themes[0].kind, ThemeKind::HighContrast);
    let accent = themes[0]
        .colors
        .iter()
        .find(|(n, _)| n == "accent")
        .map(|(_, c)| (c.r, c.g, c.b))
        .expect("the accent token");
    assert_eq!(accent, (0xff, 0x2b, 0x3b));

    let red = parse_hex_color("#ff0000").unwrap();
    assert_eq!(hex_color(red), "#ff0000");
}

#[test]
fn req_grph_1_a_the_text_and_tag_boxes_filter_the_graph_by_name_and_tag() {
    use regolith_markdown_app_ui::graphfilter::{FilterState, shown_graph};

    let notes = vec![
        Node {
            id: "alpha.md".to_string(),
            kind: NodeKind::Note,
            label: "Alpha plan".to_string(),
            tags: vec!["work".to_string()],
        },
        Node {
            id: "beta.md".to_string(),
            kind: NodeKind::Note,
            label: "Beta log".to_string(),
            tags: vec!["home".to_string()],
        },
        Node {
            id: "gamma.md".to_string(),
            kind: NodeKind::Note,
            label: "Gamma work".to_string(),
            tags: vec!["work".to_string(), "home".to_string()],
        },
    ];
    let data = GraphData {
        nodes: notes,
        edges: Vec::new(),
    };
    let by_name = FilterState {
        text: "plan".to_string(),
        ..FilterState::new()
    };
    let (shown, _) = shown_graph(&data, data.nodes.len(), &by_name, 10_000);
    assert_eq!(
        shown
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        vec!["alpha.md"]
    );

    // A comma-separated tag list keeps a note with any one of the tags.
    let by_tag = FilterState {
        tags: "home, work"
            .split(',')
            .map(str::trim)
            .map(str::to_string)
            .collect(),
        ..FilterState::new()
    };
    let (shown, _) = shown_graph(&data, data.nodes.len(), &by_tag, 10_000);
    let ids: Vec<&str> = shown.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["alpha.md", "beta.md", "gamma.md"]);

    let one_tag = FilterState {
        tags: vec!["home".to_string()],
        ..FilterState::new()
    };
    let (shown, _) = shown_graph(&data, data.nodes.len(), &one_tag, 10_000);
    assert_eq!(
        shown
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        vec!["beta.md", "gamma.md"]
    );
}

#[test]
fn req_cmd_2_a_the_overlay_rows_carry_what_a_choice_needs() {
    use regolith_markdown_app_model::{new_keymap, new_registry};
    use regolith_markdown_app_ui::overlays::{OverlayRow, command_rows, move_selection};
    use regolith_markdown_app_ui::{block_insert_commands, slash_items};

    let mut registry = new_registry();
    for spec in block_insert_commands() {
        registry.register(spec, Box::new(|_surface| {})).unwrap();
    }
    let specs = registry.commands();
    let keymap = new_keymap(&specs.into_iter().cloned().collect::<Vec<_>>(), &[]);
    let items = slash_items(
        "chart",
        registry.as_ref(),
        keymap.as_ref(),
        &regolith_markdown_app_model::Context::default(),
    );
    let rows = command_rows(&items);
    assert!(!rows.is_empty());
    assert!(
        rows.iter()
            .all(|r| matches!(r, OverlayRow::Command { id, .. } if id.starts_with("block.")))
    );
    assert_eq!(rows.len(), 1, "only the chart block matches 'chart'");
    assert_eq!(move_selection(0, 1, rows.len()), 0, "one row cannot move");
    assert_eq!(move_selection(0, 1, 3), 1);
}

// ---- REQ-DGM-1: a Mermaid fence is shown as a vector card in the window (item 20) -----------------------------

/// The remaining clause of REQ-DGM-1: Mermaid renders to SVG and the *window draws it*, as a vector picture with a
/// text alternative, not a rasterised cache. Gated on `window`, which compiles the real Mermaid backend in.
#[cfg(feature = "window")]
#[test]
fn req_dgm_1_a_mermaid_fence_is_drawn_as_a_vector_card() {
    use regolith_markdown_app_ui::blockviews::BlockViews;
    use std::time::Instant;

    let mut views = BlockViews::new("light", Duration::from_secs(10), 16);
    let id = views
        .request(
            "mermaid",
            "flowchart LR\n  A[Start] --> B{Choice}\n  B --> C[End]",
            600,
        )
        .expect("a mermaid fence is a drawn kind");
    views.take_new_requests();
    let deadline = Instant::now() + Duration::from_secs(10);
    while views.pump(Instant::now()).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    let card = views.card(&id).expect("the mermaid card exists");
    assert!(card.ready, "the card finished drawing");
    let svg = card
        .picture
        .as_deref()
        .expect("a vector picture, not a bitmap cache");
    assert!(svg.contains("<svg"), "the card holds an SVG document");
    assert!(!svg.contains("data:image/png"), "no embedded bitmap");
    assert!(
        svg.contains("Start") && svg.contains("Choice"),
        "the diagram's nodes are drawn"
    );
    assert!(
        card.alt.contains("Mermaid diagram"),
        "the card has a text alternative: {}",
        card.alt
    );
}

// ---- REQ-QRY-14: roles and announced counts for query cards in the window (item 27) ---------------------------

/// The remaining clause of REQ-QRY-14: the window's block card maps a query's role word to the matching
/// accessibility role, and carries the row/column counts in its label so a screen reader announces them. The typed
/// rows and the count strings themselves are tested in `crates/blocks/tests/acceptance.rs`.
#[cfg(feature = "window")]
#[test]
fn req_qry_14_query_cards_have_list_table_and_count_roles_with_labels() {
    use gpui::Role;
    use regolith_markdown_app_ui::window::accessible_role;

    assert_eq!(accessible_role("list"), Role::List);
    assert_eq!(accessible_role("table"), Role::Table);
    assert_eq!(accessible_role("status"), Role::Status);
    assert_eq!(accessible_role("alert"), Role::Alert);
    assert_eq!(accessible_role("img"), Role::Image);
}

// ---- REQ-VLT-16: cross-vault links (item 16) ---------------------------------------------------------------

/// D172: there is no vault registry. A link to a note in another vault is an ordinary link to a Markdown
/// file on disk, and the target is read without writing to either note.
#[test]
fn req_vlt_16_a_link_to_a_note_in_another_vault_is_an_ordinary_file_link() {
    let dir = TempDir::new("req-vlt-16").expect("temp dir");
    let other = dir.path().join("other");
    let current = dir.path().join("current");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::create_dir_all(&current).unwrap();
    let source = "see [Friend](../other/Friend.md)\n";
    std::fs::write(current.join("Note.md"), source).unwrap();
    std::fs::write(other.join("Friend.md"), "# Friend\n\nFrom another vault.\n").unwrap();

    let from = current.join("Note.md");
    let target =
        regolith_markdown_app_ui::crossvault::resolve_file_link(&from, "../other/Friend.md")
            .expect("the ordinary file link resolves");
    assert_eq!(target, other.join("Friend.md"));
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(text.contains("From another vault."));
    // Following a link reads only: neither note was rewritten.
    assert_eq!(std::fs::read_to_string(&from).unwrap(), source);
    assert_eq!(
        std::fs::read_to_string(other.join("Friend.md")).unwrap(),
        "# Friend\n\nFrom another vault.\n"
    );
    // The retired `alias:Note` address is no longer a cross-vault address.
    assert_eq!(
        regolith_markdown_app_ui::crossvault::resolve_file_link(&from, "other:Friend"),
        None
    );
}

// ---- individual colours and theme files (D150) -------------------------------------------------------------

#[test]
fn req_set_2_a_custom_theme_file_is_saved_beside_the_settings_and_reopens() {
    use regolith_markdown_app_model::{builtin_themes, theme_to_toml, theme_with_color};
    use regolith_markdown_app_ui::{
        load_custom_theme_at, save_custom_theme_at, settings_with_theme_file, theme_file_setting,
    };
    let dir = TempDir::new("theme-file").expect("temp dir");
    let settings = dir.path().join("settings.toml");
    assert_eq!(
        load_custom_theme_at(&settings).expect("a missing file is fine"),
        None
    );
    let original = &builtin_themes()[0];
    let edited = theme_with_color(
        original,
        "accent",
        Rgba {
            r: 0xff,
            g: 0x8a,
            b: 0x8a,
            a: 255,
        },
    )
    .expect("a known token");
    let source = dir.path().join("paper.toml");
    std::fs::write(&source, theme_to_toml(&edited)).expect("a theme file on disk");
    assert_eq!(
        load_custom_theme_at(&settings).expect("still no saved custom theme"),
        None,
        "loading a file is an explicit step, not a side effect of its existence"
    );
    let saved = save_custom_theme_at(&settings, &theme_to_toml(&edited)).expect("save the copy");
    assert_eq!(saved, dir.path().join("custom-theme.toml"));
    assert_eq!(
        load_custom_theme_at(&settings).expect("reopen the copy"),
        Some(edited.clone())
    );
    let with_file = settings_with_theme_file("", Some(source.to_str().unwrap())).unwrap();
    assert_eq!(theme_file_setting(&with_file).as_deref(), source.to_str());
}

// ---- cross-vault links as ordinary Markdown file links (D151, item 12) ---------------------------------

#[test]
fn req_vlt_16_an_ordinary_file_link_opens_a_markdown_note_on_disk() {
    use regolith_markdown_app_ui::crossvault::resolve_file_link;

    let dir = TempDir::new("file-link").expect("temp dir");
    dir.write("current/Note.md", b"see [Friend](../other/Friend.md)\n")
        .expect("write the source");
    dir.write("other/Friend.md", b"# Friend\n")
        .expect("write the target");
    let from = dir.path().join("current/Note.md");

    assert_eq!(
        resolve_file_link(&from, "../other/Friend.md"),
        Some(dir.path().join("other/Friend.md")),
        "a relative link is resolved against the note, not the registry"
    );
    assert_eq!(
        resolve_file_link(&from, "../other/Friend"),
        Some(dir.path().join("other/Friend.md")),
        "a link without an extension means a Markdown file"
    );
    assert_eq!(
        resolve_file_link(&from, "../other/Friend.md#Heading"),
        Some(dir.path().join("other/Friend.md")),
        "a heading fragment is not part of the path"
    );
    assert_eq!(
        resolve_file_link(
            &from,
            &format!("file://{}", dir.path().join("other/Friend.md").display())
        ),
        Some(dir.path().join("other/Friend.md")),
        "an explicit file: URL is an ordinary file link too"
    );
    assert_eq!(
        resolve_file_link(&from, "missing.md"),
        None,
        "a link to nothing stays unresolved"
    );
    assert_eq!(
        resolve_file_link(&from, "https://example.com/x.md"),
        None,
        "a web URL is not a file on disk"
    );
    assert_eq!(
        resolve_file_link(&from, "../other/image.png"),
        None,
        "only Markdown notes open in the note viewer"
    );
    // Resolution reads only: neither note is changed.
    assert_eq!(
        std::fs::read(dir.path().join("current/Note.md")).unwrap(),
        b"see [Friend](../other/Friend.md)\n"
    );
}

// ---- key bindings and the formatting bar (items 2 and 4) -----------------------------------------------

fn window_source() -> String {
    // `window` is a module: its head file plus every child under `src/window/` (D245, D247). Static
    // scans that look for a function or a forbidden call must see the whole module, not just the
    // head file.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut source = std::fs::read_to_string(root.join("window.rs")).expect("window source");
    let mut children: Vec<_> = std::fs::read_dir(root.join("window"))
        .expect("window children")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    children.sort();
    for child in children {
        source.push_str(&std::fs::read_to_string(&child).expect("window child source"));
    }
    source
}

#[test]
fn req_off_1_the_window_hands_only_allowlisted_urls_to_the_os_opener() {
    // D336 amends D184's URL-handler extension (the zero-connections core stands): a
    // user-clicked, allowlisted address may be handed to the OS opener, but only through
    // the one gated helper, and the window still spawns no opener of its own.
    let source = window_source();
    assert_eq!(
        source.matches("cx.open_url").count(),
        1,
        "the OS opener call must exist exactly once in the window module"
    );
    let helper = fn_body(&source, "open_external_url");
    assert!(
        helper.contains("cx.open_url"),
        "the single opener call lives in open_external_url"
    );
    assert!(
        helper.contains("REGOLITH_NO_OPEN_URL"),
        "the opener helper carries the harness-suppression guard"
    );
    assert!(
        source.contains("link_action"),
        "every external surface classifies through crossvault::link_action before opening"
    );
    assert!(
        !source.contains("xdg-open"),
        "the offline window must not spawn a URL opener"
    );
    assert!(
        !source.contains("Command::new"),
        "the window must not spawn an opener process"
    );
}

#[test]
fn req_lnk_8_only_allowlisted_schemes_open_externally() {
    use regolith_markdown_app_ui::crossvault::{LinkAction, LinkRefusal, link_action};
    for url in [
        "http://example.com/page",
        "https://example.com/page?x=1",
        "HTTPS://Example.COM/Page",
        "mailto:someone@example.com",
        "MAILTO:someone@example.com",
    ] {
        assert_eq!(link_action(url), LinkAction::External, "{url}");
    }
    for url in ["file:///tmp/Note.md", "../other/Friend.md", "My Note.md"] {
        assert_eq!(link_action(url), LinkAction::FileLink, "{url}");
    }
    for (url, refusal) in [
        ("javascript:alert(1)", LinkRefusal::UnsupportedScheme),
        ("data:text/html,hi", LinkRefusal::UnsupportedScheme),
        ("smb://server/share", LinkRefusal::UnsupportedScheme),
        ("//evil.example/path", LinkRefusal::SchemeRelative),
        ("java\tscript:alert(1)", LinkRefusal::Malformed),
    ] {
        assert_eq!(link_action(url), LinkAction::Refused(refusal), "{url:?}");
    }
    // Smuggled schemes never reach the opener, whatever arm they land on.
    assert_ne!(link_action(" https://example.com"), LinkAction::External);
    assert_ne!(link_action("\thttps://example.com"), LinkAction::External);
}

#[test]
fn req_lnk_8_the_log_line_never_carries_credentials_or_query() {
    use regolith_markdown_app_ui::crossvault::url_host_for_log;
    assert_eq!(
        url_host_for_log("https://user:secret@example.com:8443/p?q=secret#frag"),
        "example.com"
    );
    assert_eq!(url_host_for_log("mailto:someone@example.com"), "(address)");
}

#[test]
fn req_off_1_excalidraw_welcome_has_no_sign_up_or_url_opener() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../third_party/gpui-excalidraw-0.1.9-regolith/src/ui/editor.rs"),
    )
    .expect("the pinned offline Excalidraw source");
    for forbidden in ["wl-signup", "xdg-open", "std::process::Command"] {
        assert!(
            !source.contains(forbidden),
            "the embedded editor must not contain {forbidden}"
        );
    }
    for kept in ["wl-open", "wl-help", "wl-collab"] {
        assert!(source.contains(kept), "the local welcome UI keeps {kept}");
    }
}

#[test]
fn req_off_1_unc_paths_are_not_followed_as_local_note_links() {
    let dir = TempDir::new("offline-file-links").expect("temp dir");
    let from = dir.path().join("current/Note.md");
    let friend = dir.path().join("other/Friend.md");
    std::fs::create_dir_all(from.parent().expect("current directory")).expect("current");
    std::fs::create_dir_all(friend.parent().expect("other directory")).expect("other");
    std::fs::write(&from, b"see [Friend](../other/Friend.md)\n").expect("from");
    std::fs::write(&friend, b"# Friend\n").expect("friend");
    assert_eq!(
        regolith_markdown_app_ui::crossvault::resolve_file_link(&from, "../other/Friend.md"),
        Some(friend.clone()),
        "ordinary local cross-vault links still work"
    );

    // On Unix a leading `//` is still an absolute local path. Point it at the real fixture so this
    // assertion proves the network-path check happens before filesystem access, rather than merely
    // observing that a made-up server is unavailable.
    let local = std::fs::canonicalize(&friend).expect("canonical friend");
    let slash_path = local.to_string_lossy().replace('\\', "/");
    let unc_like_local = format!("//{}", slash_path.trim_start_matches('/'));
    assert_eq!(
        regolith_markdown_app_ui::crossvault::resolve_file_link(&from, &unc_like_local),
        None,
        "a network-path spelling is refused even when it resembles a local absolute path"
    );
    for target in [
        r"\\server\share\Note.md".to_string(),
        "//server/share/Note.md".to_string(),
        r"file:\\server\share\Note.md".to_string(),
        "file:////server/share/Note.md".to_string(),
    ] {
        assert_eq!(
            regolith_markdown_app_ui::crossvault::resolve_file_link(&from, &target),
            None,
            "offline Regolith must not access a UNC share: {target}"
        );
    }
}

#[test]
fn req_off_1_ui_vault_roots_are_validated_before_filesystem_access() {
    let source = window_source();
    // Audit F1/D356 moved the log open out of `run_window` into the binary's `main`, before any
    // launch decision, so refusals are recorded there and exit non-zero. The pinned property is
    // unchanged — validate before the first filesystem access — now anchored on `new_workspace`,
    // the first thing in `run_window` that touches the filesystem (state folder creation)
    // after the root is validated. The main-side half (validate before canonicalise/IPC/window)
    // is pinned by `crates/app/tests/offline_root.rs`.
    for (function, first_io) in [
        ("open_vault_at", "canonical_path"),
        ("create_vault_files", "create_dir_all"),
        ("run_window", "new_workspace"),
        ("capture_inner", "collect_notes"),
    ] {
        let body = fn_body(&source, function);
        let validation = body
            .find("validate_vault_root")
            .unwrap_or_else(|| panic!("{function} must validate its vault root"));
        let io = body
            .find(first_io)
            .unwrap_or_else(|| panic!("{function} must contain {first_io}"));
        assert!(
            validation < io,
            "{function} touches the filesystem before validating the vault root"
        );
    }
}

fn fn_body(source: &str, name: &str) -> String {
    let at = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no function {name}"));
    let open = source[at..].find('{').expect("an opening brace") + at;
    let mut depth = 0usize;
    for (i, c) in source[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return source[open..open + i + 1].to_string(),
            '}' => depth -= 1,
            _ => {}
        }
    }
    panic!("unclosed function {name}");
}

/// The declaration of a `static NAME: ... = ...;` item in `source`, including array elements and
/// comments, by balancing delimiters outside strings and comments until the terminating semicolon.
fn static_body(source: &str, name: &str) -> Option<String> {
    let needle = format!("static {name}:");
    let at = source.find(&needle)?;
    let rest = &source[at..];
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut seen_eq = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if c == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        match c {
            b'=' if !seen_eq && depth == 0 => seen_eq = true,
            b'[' | b'{' | b'(' => depth += 1,
            b']' | b'}' | b')' => depth = depth.saturating_sub(1),
            b';' if seen_eq && depth == 0 => return Some(rest[..=i].to_string()),
            _ => {}
        }
        i += 1;
    }
    None
}

/// `menu_definitions` plus every static row table it names, because the format menus keep their
/// rows in `static VIEW_*`/`BASE_ROWS` slices referenced from the function.
fn menu_definitions_source(source: &str) -> String {
    let body = fn_body(source, "menu_definitions");
    let mut all = body.clone();
    let mut tokens: Vec<String> = body
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect();
    let mut processed = BTreeSet::new();
    while let Some(token) = tokens.pop() {
        if !processed.insert(token.clone()) {
            continue;
        }
        if let Some(decl) = static_body(source, &token) {
            all.push_str(&decl);
            tokens.extend(
                decl.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|t| !t.is_empty())
                    .map(str::to_string),
            );
        }
    }
    all
}

#[test]
fn req_win_5_every_key_has_one_action_and_the_split_has_a_shortcut() {
    use regolith_markdown_app_ui::shortcuts::{
        CLOSE_SPLIT_KEY, MONTHLY_NOTE_KEY, NEW_VAULT_KEY, NEW_WINDOW_KEY,
    };
    assert_ne!(
        NEW_VAULT_KEY, NEW_WINDOW_KEY,
        "NewVault and NewWindow cannot share a key"
    );
    let source = window_source();
    let constants = [
        ("NEW_VAULT_KEY", NEW_VAULT_KEY),
        ("NEW_WINDOW_KEY", NEW_WINDOW_KEY),
        ("CLOSE_SPLIT_KEY", CLOSE_SPLIT_KEY),
        ("MONTHLY_NOTE_KEY", MONTHLY_NOTE_KEY),
    ];
    let mut seen: Vec<(String, String)> = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("KeyBinding::new(") else {
            continue;
        };
        let (key, after) = if let Some(quoted) = rest.strip_prefix('"') {
            let key = &quoted[..quoted.find('"').expect("closing quote of the key")];
            (key.to_string(), &quoted[key.len() + 1..])
        } else {
            let name = rest.split(',').next().expect("a key name").trim();
            let key = constants
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, k)| *k)
                .unwrap_or(name);
            (key.to_string(), rest.trim_start_matches(name))
        };
        let action = after
            .trim_start_matches(", ")
            .split([',', '}'])
            .next()
            .expect("an action")
            .trim();
        seen.push((key.to_string(), action.to_string()));
    }
    assert!(
        seen.len() >= 40,
        "the scan finds the bindings: {}",
        seen.len()
    );
    let mut keys: Vec<&str> = seen.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort_unstable();
    let before = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), before, "no key is bound twice: {seen:?}");
    assert!(
        seen.iter()
            .any(|(k, a)| k == CLOSE_SPLIT_KEY && a == "CloseSplit"),
        "CloseSplit has a keyboard binding"
    );
    assert!(
        seen.iter()
            .any(|(k, a)| k == MONTHLY_NOTE_KEY && a == "OpenMonthlyNote"),
        "monthly notes have a keyboard binding"
    );
    assert!(
        seen.iter()
            .any(|(k, a)| k == NEW_VAULT_KEY && a == "NewVault")
            && seen
                .iter()
                .any(|(k, a)| k == NEW_WINDOW_KEY && a == "NewWindow"),
        "the two new commands keep distinct keys"
    );
}

#[test]
fn req_cmd_2_the_formatting_key_toggles_a_bar_the_window_actually_draws() {
    use regolith_markdown_app_ui::shortcuts::formatting_bar_visible;
    assert!(formatting_bar_visible(true, true, false));
    assert!(
        !formatting_bar_visible(false, true, false),
        "off hides the bar"
    );
    assert!(
        !formatting_bar_visible(true, false, false),
        "no note, no bar"
    );
    assert!(
        !formatting_bar_visible(true, true, true),
        "reading mode is read-only, so the bar is hidden"
    );
    let source = window_source();
    let render = fn_body(&source, "formatting_bar");
    assert!(
        render.contains("formatting_bar_visible(")
            && render.contains("self.formatting_open")
            && render.contains("EditorMode::Reading"),
        "render reads the flag the key writes and hides the bar in read-only mode"
    );
    assert!(
        source.contains("&ToggleFormatting, _window, cx|"),
        "the ToggleFormatting action is handled"
    );
}

/// The `.canvas` board uses the shared two-row editor toolbar: `TabView::Canvas` selects
/// `ToolbarMode::Canvas`, whose per-mode groups carry every real Canvas board action (the old
/// pane-local canvas bar is gone), with the live zoom readout and the universal Undo/Redo route.
#[test]
fn req_canvas_19_the_canvas_tab_uses_a_shared_two_row_editor_toolbar() {
    use regolith_markdown_app_ui::{ToolbarMode, mode_toolbar_groups};

    let source = window_source();
    assert!(
        fn_body(&source, "toolbar_mode").contains("TabView::Canvas => Some(ToolbarMode::Canvas)"),
        "a canvas tab must select the shared toolbar mode"
    );
    assert!(
        fn_body(&source, "formatting_bar_for")
            .contains("ToolbarMode::Canvas => self.canvas_toolbar_groups(cx)"),
        "the wrapped bar must build the Canvas mode groups"
    );
    let pane = fn_body(&source, "canvas_pane");
    for old in [
        "\"canvas-add\"",
        "\"canvas-zoom-out\"",
        "\"canvas-zoom-readout\"",
    ] {
        assert!(
            !pane.contains(old),
            "the canvas pane still draws its own toolbar control {old}"
        );
    }
    let toolbar = fn_body(&source, "canvas_toolbar_groups");
    assert!(
        toolbar.contains("canvas-zoom-readout"),
        "the live zoom readout stays in the Canvas View group"
    );
    let contract_ids: Vec<&str> = mode_toolbar_groups(ToolbarMode::Canvas)
        .iter()
        .flat_map(|group| group.controls.iter().map(|(id, _)| *id))
        .collect();
    for id in [
        "canvas-add",
        "canvas-add-file",
        "canvas-add-link",
        "canvas-add-group",
        "canvas-link",
        "canvas-delete",
        "canvas-set-node-colour",
        "canvas-bring-front",
        "canvas-send-back",
        "canvas-group-background",
        "canvas-group-background-cover",
        "canvas-group-background-ratio",
        "canvas-group-background-repeat",
        "canvas-group-background-clear",
        "canvas-zoom-out",
        "canvas-zoom-in",
        "canvas-zoom-fit",
        "canvas-export-png",
    ] {
        assert!(
            contract_ids.contains(&id),
            "the Canvas toolbar contract misses {id}"
        );
        assert!(
            toolbar.contains(&format!("\"{id}\"")),
            "canvas_toolbar_groups does not render {id}"
        );
    }
    for method in [
        "canvas_add_card",
        "canvas_add_file_card",
        "canvas_open_link_prompt",
        "canvas_add_group",
        "canvas_link",
        "canvas_delete_card",
        "canvas_set_node_colour",
        "canvas_bring_to_front",
        "canvas_send_to_back",
        "canvas_set_group_background",
        "canvas_set_group_background_style",
        "canvas_clear_group_background",
        "canvas_zoom_out",
        "canvas_zoom_in",
        "canvas_zoom_fit",
        "canvas_export_png",
    ] {
        assert!(
            toolbar.contains(method),
            "Canvas toolbar control does not call the real {method} action"
        );
    }
    let docs = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/user/views.md"),
    )
    .expect("views docs");
    assert!(
        docs.contains("**Add** group adds text, file and link cards and groups"),
        "the views documentation describes the Canvas toolbar groups"
    );
}

#[test]
fn req_vis_4_the_formatting_row_is_one_compact_row_with_hover_labels() {
    // D255/D256: the row is built by `formatting_bar`, each button by `format_button` through the
    // component set's `button`, whose icons are `icon_element`. The four requirements are checked
    // along that chain (the test used to read them all from `formatting_bar`'s own body).
    // D299 split the row into the `formatting_bar` wrapper (note visibility/room) and
    // `formatting_bar_for` (the builder both bars share), so the row asserts read the builder.
    let source = window_source();
    let render = fn_body(&source, "formatting_bar_for");
    assert!(
        render.contains("format_buttons()"),
        "the drawn row is driven by the tested button model"
    );
    assert!(!render.contains("flex_wrap"), "the buttons stay on one row");
    assert!(
        render.contains("self.format_button("),
        "every model button is drawn by format_button"
    );
    let button = fn_body(&source, "format_button");
    assert!(
        button.contains(".tip(self.msg(b.label_key))"),
        "every icon has a mouseover label"
    );
    assert!(
        fn_body(&source, "button").contains(".tooltip("),
        "the component shows that label as a tooltip"
    );
    // rustfmt may split the chained call across lines, so compare without whitespace.
    let icon: String = fn_body(&source, "icon_element")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(
        button.contains("Content::Icon(b.icon)") && icon.contains("svg().data("),
        "buttons draw vector icons, not raster images"
    );
    assert!(
        !button.contains("self.msg(b.label_key))\n")
            && !button.contains("Content::Label(self.msg("),
        "buttons show symbols, not full text labels"
    );
}

#[test]
fn req_vis_4_the_top_row_save_controls_are_square_icons_without_brand_or_note_path() {
    use regolith_markdown_app_model::lookup;
    use regolith_markdown_app_ui::{ICONS, english_catalog};

    let catalog = english_catalog();
    assert!(
        lookup(&catalog, "brand.mark").is_some(),
        "the picker keeps the brand mark in the catalog"
    );
    for (id, needle) in [
        ("action.autosave_on_tip", "Autosave on"),
        ("action.autosave_off_tip", "Autosave off"),
        ("action.instant_save_on_tip", "Instant save on"),
        ("action.instant_save_off_tip", "Instant save off"),
        ("action.save_tip", "Save"),
        ("action.save_disabled_tip", "Save"),
    ] {
        let text = lookup(&catalog, id).unwrap_or_else(|| panic!("catalog lacks {id}"));
        assert!(
            text.contains(needle),
            "{id} must name the action and its state: {text}"
        );
    }
    assert!(
        lookup(&catalog, "action.autosave_on_tip")
            .unwrap()
            .contains("{interval}"),
        "the autosave tooltip names the interval while on"
    );
    assert!(
        lookup(&catalog, "action.autosave_off_tip")
            .unwrap()
            .contains("{interval}"),
        "the autosave tooltip names the interval while off"
    );
    assert!(
        lookup(&catalog, "action.save_disabled_tip")
            .unwrap()
            .contains("open a note"),
        "the disabled Save tooltip gives its reason"
    );

    let mut paths = BTreeSet::new();
    for name in ["autosave", "instant-save", "save"] {
        let icon = ICONS
            .iter()
            .find(|icon| icon.name == name)
            .unwrap_or_else(|| panic!("missing top-row icon {name}"));
        assert!(
            !icon.path.is_empty() && !icon.glyph.is_empty(),
            "{name} needs a vector path and a text stand-in"
        );
        paths.insert(icon.path);
    }
    assert_eq!(
        paths.len(),
        3,
        "the three top-row actions use distinct icons"
    );

    let source = window_source();
    assert!(
        !source.contains("fn note_path_label("),
        "the duplicate top-row note title method is gone"
    );
    assert!(
        !source.contains("fn surface_label("),
        "surface_label had no caller after the duplicate label was removed"
    );
    assert!(
        source.contains("brand.mark"),
        "the picker still draws the brand mark"
    );
    let menu_bar = fn_body(&source, "menu_bar");
    assert!(
        !menu_bar.contains("brand.mark"),
        "the top row starts with the menus, not the brand mark"
    );
    assert!(
        !menu_bar.contains("note_path_label"),
        "the active note title stays in the tab strip and window title"
    );
    assert!(
        !menu_bar.contains("Content::Label"),
        "the top-row actions are icon buttons, not text labels"
    );
    assert_eq!(
        menu_bar.matches("Content::Icon(").count(),
        4,
        "all four right-hand controls are icon buttons (three save controls and the vault folder)"
    );
    assert_eq!(
        menu_bar.matches("Size::Bar").count(),
        4,
        "the four square icon buttons share the folder button's bar size"
    );
    for needle in [
        "Content::Icon(\"autosave\")",
        "Content::Icon(\"instant-save\")",
        "Content::Icon(\"save\")",
        "Content::Icon(\"folder\")",
        "\"autosave-toggle\"",
        "\"instant-save-toggle\"",
        "\"save-button\"",
        "\"vault-name-button\"",
        "Variant::Primary",
        "Variant::Secondary",
        "Variant::Toggle",
        "ButtonState::on(self.autosave)",
        "ButtonState::on(self.instant_save)",
        "if self.is_dirty()",
        "if self.page_saves()",
        "action.autosave_on_tip",
        "action.autosave_off_tip",
        "action.instant_save_on_tip",
        "action.instant_save_off_tip",
        "action.save_disabled_tip",
    ] {
        assert!(menu_bar.contains(needle), "menu_bar is missing {needle}");
    }
}

#[test]
fn req_win_5_a_frontmatter_index_row_receives_selection_and_open_clicks() {
    let source = window_source();
    for name in ["select_panel_row", "open_panel_row"] {
        let body = fn_body(&source, name);
        assert!(
            body.contains("TabView::FrontmatterIndex"),
            "{name} handles the frontmatter index"
        );
    }
}

#[test]
fn req_set_1_the_trash_purge_is_started_on_launch_and_repeats() {
    use regolith_markdown_app_ui::trash::purge_due;
    // The pure scheduling rule: the first tick is immediate, later ticks wait one interval.
    assert!(purge_due(1_000_000, 0, 3600), "startup purges at once");
    assert!(!purge_due(1_000_000, 1_000_000, 3600));
    assert!(purge_due(1_003_600, 1_000_000, 3600));
    let source = window_source();
    assert!(
        fn_body(&source, "open_root_window").contains("start_trash_purge(cx)"),
        "the window starts the timer when it opens"
    );
    let timer = fn_body(&source, "start_trash_purge");
    assert!(
        timer.contains("purge_expired") && timer.contains("timer("),
        "the timer purges repeatedly, not just when the TTL changes"
    );
}

#[test]
fn req_win_5_the_window_sets_the_stable_regolith_app_id() {
    // Building real GPUI window options needs an application and display, so this pins the actual
    // `WindowOptions` literal passed to `cx.open_window` in `open_root_window`. Deleting `app_id`
    // there would otherwise leave the Python sway-config test green while the real window lost its
    // stable Wayland app_id / Xwayland WM_CLASS identity.
    let source = window_source();
    let window = fn_body(&source, "open_root_window");
    let start = window
        .find("WindowOptions {")
        .expect("open_root_window builds WindowOptions");
    let rest = &window[start..];
    let end = rest
        .find("move |window, cx|")
        .expect("the window options precede the window closure");
    let literal: String = rest[..end].chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        literal.contains("app_id:Some(\"regolith\".to_string())"),
        "the real window must set WindowOptions.app_id = Some(\"regolith\")"
    );
}

// ---- D164 / REQ-DGM-6: native Mermaid editor, and D151/D163 diagram views --------------------

#[test]
fn req_dgm_6_a_native_editor_parses_hit_tests_and_exports() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState};

    let state = DiagramState::new(DiagramDoc::Mermaid, String::new());
    let diagram = state.diagram().expect("the starter document parses");
    assert_eq!(
        diagram.nodes.len(),
        2,
        "nodes come from the renderer's layout"
    );
    assert_eq!(diagram.edges.len(), 1);
    let first = &diagram.nodes[0];
    let point = first.rect.center();
    assert!(
        diagram.hit_test(point.x, point.y) == regolith_markdown_mermaid_editor::Hit::Node(0),
        "the node box is hit-testable"
    );
    let svg = state.svg().expect("exports real SVG");
    assert!(svg.contains("<svg"), "{svg}");
    let png = state.png(400, 240).expect("exports real PNG");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn req_dgm_6_b_visual_edits_and_source_edits_are_two_way() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState};
    use regolith_markdown_mermaid_editor::{Edit, NodeShape};

    let mut state = DiagramState::new(DiagramDoc::Mermaid, String::new());
    let before = state.source.clone();
    state
        .apply(&Edit::AddNode {
            id: "C".to_string(),
            label: "Choice".to_string(),
            shape: NodeShape::Rectangle,
        })
        .expect("a visual edit changes the source");
    assert!(state.source.contains("Choice"));
    assert_ne!(state.source, before);
    assert_eq!(state.diagram().expect("still parses").nodes.len(), 3);

    let typed = "flowchart LR\n  A-->B".to_string();
    state.set_source(typed.clone()).expect("valid typed source");
    assert_eq!(state.source, typed);
    assert_eq!(state.diagram().expect("reparsed").edges.len(), 1);
    let damaged = "flowchart TD\n  subgraph Group\n  A --> B\n";
    state
        .set_source(damaged.to_string())
        .expect_err("a damaged source is reported, not silently drawn");
    assert_eq!(
        state.source, damaged,
        "the user's text is never thrown away"
    );
}

#[test]
fn req_dgm_6_c_diagram_state_keeps_stale_preview_history_and_tab_isolation() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState};
    use regolith_markdown_mermaid_editor::{Edit, NodeShape};

    let mut state = DiagramState::new(DiagramDoc::Mermaid, String::new());
    let starter = state.source.clone();
    state
        .apply(&Edit::AddNode {
            id: "C".to_string(),
            label: "Choice".to_string(),
            shape: NodeShape::Rectangle,
        })
        .expect("visual edit");
    let after_edit = state.source.clone();
    state
        .set_source("flowchart TD\n  X-->Y".to_string())
        .expect("typing 1");
    state
        .set_source("flowchart TD\n  X-->Y\n  Y-->Z".to_string())
        .expect("typing 2");
    let typed = state.source.clone();
    assert_eq!(
        state.undo().as_deref(),
        Some("edit source"),
        "a typing burst undoes as one step"
    );
    assert_eq!(state.source, after_edit);
    assert!(state.undo().is_some());
    assert_eq!(state.source, starter);
    assert!(state.redo().is_some());
    assert_eq!(state.source, after_edit);
    assert!(state.redo().is_some());
    assert_eq!(state.source, typed);

    let other = DiagramState::new(DiagramDoc::Mermaid, String::new());
    let other_before = other.source.clone();
    let _ = state.undo();
    assert_eq!(other.source, other_before, "history is per tab");
    assert!(!other.can_undo(), "a fresh tab has no history");

    state.set_selection(Some("A".to_string()));
    state
        .set_source("flowchart LR\n  A-->B".to_string())
        .expect("A still exists");
    assert_eq!(state.selected.as_deref(), Some("A"));
    state
        .set_source("flowchart LR\n  X-->Y".to_string())
        .expect("valid replacement");
    assert_eq!(
        state.selected, None,
        "selection clears when its key disappears"
    );

    let damaged = "flowchart TD\n  subgraph Group\n  A --> B\n";
    let valid_before = state.parsed().cloned();
    state
        .set_source(damaged.to_string())
        .expect_err("damaged source is reported");
    assert_eq!(state.source, damaged, "typed source is kept");
    assert!(state.source_invalid());
    assert!(state.stale_preview());
    assert!(state.parsed().is_some(), "last valid preview is retained");
    assert_eq!(
        state.parsed().map(|d| d.source.clone()),
        valid_before.map(|d| d.source)
    );
    let refused = state
        .apply(&Edit::AddNode {
            id: "Q".to_string(),
            label: "Q".to_string(),
            shape: NodeShape::Rectangle,
        })
        .expect_err("visual edits are refused while source is invalid");
    assert!(refused.to_string().contains("fix the source"));
    assert_eq!(state.source, damaged, "refusal leaves source untouched");
    assert!(state.svg().is_err(), "export is refused while invalid");
    state
        .set_source("flowchart LR\n  X-->Y".to_string())
        .expect("fixing the source recovers");
    assert!(!state.source_invalid());
    assert!(!state.stale_preview());
}

#[test]
fn req_dgm_6_c_generic_form_conversion_and_undo_round_trip() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState};

    let mut state = DiagramState::new(
        DiagramDoc::Mermaid,
        "classDiagram\n  class Animal\n".to_string(),
    );
    let form = state
        .selection_form("Animal")
        .expect("class selection has a generic form");
    assert!(form.fields.iter().any(|field| field.key == "label"));
    assert!(form.fields.iter().any(|field| field.key == "annotation"));
    state
        .apply_form(
            "Animal",
            &[
                ("label".to_string(), "Billing invoice".to_string()),
                ("annotation".to_string(), "".to_string()),
            ],
        )
        .expect("the form applies through the model");
    assert!(state.source.contains("class \"Billing invoice\" as Animal"));
    assert!(state.undo().is_some(), "form edits share the undo timeline");
    assert!(state.source.contains("class Animal"));
    assert_eq!(
        state.selection_form("Animal").map(|f| f.title),
        Some("Class Animal".to_string())
    );
    // Flowchart's existing property box still maps to the same form path.
    let flow = DiagramState::new(DiagramDoc::Mermaid, String::new());
    let flow_form = flow.selection_form("A").expect("flowchart node form");
    assert_eq!(flow_form.value("label"), Some("Start"));
}

#[test]
fn req_dgm_6_c_capability_menu_reasons_are_honest() {
    use regolith_markdown_app_ui::diagramtab::mermaid_menu_reason;
    use regolith_markdown_mermaid_editor::{DiagramKind, capabilities};

    let flow = capabilities(DiagramKind::Flowchart);
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_node", Some(&flow), false, false),
        None
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_edge", Some(&flow), false, false),
        None
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_delete_node", Some(&flow), false, false),
        Some("menu.reason.select_item_first")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_delete_node", Some(&flow), true, false),
        None
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_direction", Some(&flow), false, false),
        None
    );

    let pie = capabilities(DiagramKind::Pie);
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_node", Some(&pie), false, false),
        None
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_edge", Some(&pie), false, false),
        Some("menu.reason.no_add_relation")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_direction", Some(&pie), false, false),
        Some("menu.reason.no_direction")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_node", Some(&pie), false, true),
        Some("menu.reason.fix_source")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_export_svg", Some(&pie), false, true),
        Some("menu.reason.fix_source")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_source", Some(&pie), false, true),
        None,
        "the source box stays available so the user can fix the source"
    );

    let c4 = capabilities(DiagramKind::C4);
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_add_node", Some(&c4), false, false),
        Some("menu.reason.no_add_action")
    );
    assert_eq!(
        mermaid_menu_reason("menu.mermaid_delete_node", Some(&c4), true, false),
        Some("menu.reason.no_delete_action")
    );
}

#[test]
fn req_dgm_6_mermaid_file_open_shows_the_file_path_and_name() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState, diagram_tab_title};
    assert_eq!(
        diagram_tab_title(Some("notes/Sample.mermaid"), "Mermaid editor"),
        "Sample.mermaid",
        "a file-backed Mermaid tab carries its own file name"
    );
    assert_eq!(
        diagram_tab_title(Some("notes/Legacy.mmd"), "Mermaid editor"),
        "Legacy.mmd",
        "legacy .mmd files show their own name too"
    );
    assert_eq!(
        diagram_tab_title(None, "Mermaid editor"),
        "Mermaid editor",
        "a new or inline diagram keeps the generic editor title"
    );
    let sample = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_vaults/test_vault_primary/notes/Sample.mermaid"),
    )
    .expect("read Sample.mermaid");
    let state = DiagramState::new(DiagramDoc::Mermaid, sample.clone());
    assert_eq!(state.source, sample, "the file's own bytes are loaded");
    let parsed = state.parsed().expect("Sample.mermaid parses");
    let labels: Vec<&str> = parsed
        .nodes
        .iter()
        .map(|node| node.label.as_str())
        .collect();
    assert!(labels.contains(&"Start") && labels.contains(&"Finish"));
}

#[test]
fn req_dgm_6_socket_connect_drop_uses_real_ids_and_spawns_on_empty_canvas() {
    use regolith_markdown_app_ui::diagramtab::{
        DiagramConnectDrop, diagram_connect_drop, diagram_connect_target_at,
    };
    use regolith_markdown_mermaid_editor::{Point, parse};
    let diagram = parse("flowchart TD\n  A[Start] --> B[End]\n").expect("flowchart");
    let a = diagram.node("A").expect("A").rect;
    let b = diagram.node("B").expect("B").rect;
    let on_a = Point {
        x: a.x + a.width / 2.0,
        y: a.y + a.height,
    };
    let on_b = Point {
        x: b.x + b.width / 2.0,
        y: b.y + b.height / 2.0,
    };
    let empty = Point {
        x: diagram.width + 100.0,
        y: diagram.height + 100.0,
    };
    assert_eq!(diagram_connect_target_at(&diagram, "A", on_a), None);
    assert_eq!(
        diagram_connect_target_at(&diagram, "A", on_b),
        Some("B".into())
    );
    assert_eq!(
        diagram_connect_drop(&diagram, "A", on_b, true),
        Some(DiagramConnectDrop::Edge {
            from: "A".into(),
            to: "B".into()
        }),
        "dragging onto an existing node uses that node's real id"
    );
    assert_eq!(
        diagram_connect_drop(&diagram, "A", empty, true),
        Some(DiagramConnectDrop::NewNode { from: "A".into() }),
        "dragging into empty canvas spawns a connected node"
    );
    assert_eq!(
        diagram_connect_drop(&diagram, "A", on_a, false),
        Some(DiagramConnectDrop::NewNode { from: "A".into() }),
        "clicking the socket spawns a connected node"
    );
    assert_eq!(
        diagram_connect_drop(&diagram, "A", on_a, true),
        None,
        "dragging back onto the source node cancels"
    );
}

#[test]
fn req_dgm_6_c_toolbar_mmd_routing_and_docs_are_wired() {
    let source = window_source();
    for needle in [
        "default_add_edit",
        "default_connected_add_edit",
        "default_delete_edit",
        "selection_form",
        "mermaid_menu_reason",
        ".mmd",
        "diagram_save_mermaid",
        "diagram-list-row-",
        "source_only_features",
        "diagram-invalid-banner",
        "source_only",
        "apply_form",
        "diagram_connect_drop",
        "diagram-socket-",
        "diagram_connect_press",
        "diagram_node_clicked",
        "diagram_tab_title",
        "diagram-file-path",
    ] {
        assert!(source.contains(needle), "window source is missing {needle}");
    }
    let window_head =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window.rs"))
            .expect("window.rs");
    assert!(
        window_head.contains("ends_with(\".mermaid\")"),
        "new Mermaid files are .mermaid"
    );
    assert!(
        window_head.contains("ends_with(\".mmd\")"),
        "existing .mmd files stay readable"
    );
    assert!(window_head.contains("DiagramDoc::Mermaid"));
    let diagramtab =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/diagramtab.rs"))
            .expect("diagramtab.rs");
    assert!(diagramtab.contains("pub fn mermaid_menu_reason"));
    assert!(diagramtab.contains("pub fn undo"));
    assert!(diagramtab.contains("stale_preview"));

    let catalog =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/catalog.rs"))
            .expect("catalog");
    for key in [
        "menu.reason.fix_source",
        "menu.reason.no_add_action",
        "menu.reason.no_add_relation",
        "menu.reason.no_delete_action",
        "menu.reason.select_item_first",
        "menu.reason.no_direction",
        "diagram.add_class",
        "diagram.add_slice",
        "diagram.form_apply",
    ] {
        assert!(catalog.contains(key), "catalog is missing {key}");
    }

    let docs = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/user/views.md"),
    )
    .expect("views docs");
    assert!(
        docs.contains(".mermaid"),
        "docs name the new Mermaid extension"
    );
    assert!(
        docs.contains(".mmd"),
        "docs name the legacy Mermaid compatibility extension"
    );
    assert!(docs.contains("C4 and block diagrams remain source-edited"));
}

#[test]
fn req_dgm_7_a_excalidraw_and_drawio_open_without_a_browser() {
    use regolith_markdown_app_ui::diagramtab::{DiagramDoc, DiagramState};

    let scene = r##"{"type":"excalidraw","elements":[{"type":"rectangle","x":0,"y":0,"width":40,"height":20}]}"##;
    let state = DiagramState::new(DiagramDoc::Excalidraw, scene.to_string());
    assert!(state.svg().expect("draws the scene").contains("<rect"));
    let png = state.png(200, 120).expect("exports a PNG");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let mut state = DiagramState::new(
        DiagramDoc::Drawio,
        r#"<mxfile><mxGraphModel><root><mxCell id="0"/><mxCell id="2" value="Start" vertex="1"><mxGeometry x="20" y="20" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel></mxfile>"#.to_string(),
    );
    let svg = state.svg().expect("draws the draw.io file");
    assert!(svg.contains("Start"), "{svg}");
    assert_eq!(state.doc, DiagramDoc::Drawio);
    state.selected = Some("ignored".to_string());
    assert_eq!(
        state.selected.as_deref(),
        Some("ignored"),
        "selection survives"
    );
}

#[test]
fn req_dgm_7_b_the_window_wires_three_native_diagram_tabs() {
    let source = window_source();
    for variant in [
        "TabView::MermaidEditor",
        "TabView::Excalidraw",
        "TabView::Drawio",
    ] {
        assert!(source.contains(variant), "missing tab {variant}");
    }
    for action in ["OpenMermaidEditor", "OpenExcalidraw", "OpenDrawio"] {
        assert!(source.contains(action), "missing action {action}");
    }
    for key in ["MERMAID_EDITOR_KEY", "EXCALIDRAW_KEY", "DRAWIO_KEY"] {
        assert!(source.contains(key), "missing key binding {key}");
    }
    let pane = fn_body(&source, "diagram_pane");
    let toolbar = fn_body(&source, "diagram_toolbar_groups");
    assert!(
        toolbar.contains("diagram.export_svg"),
        "SVG export is reachable from the shared row 2"
    );
    assert!(
        toolbar.contains("diagram.export_png"),
        "PNG export is reachable from the shared row 2"
    );
    assert!(
        toolbar.contains("diagram.add_node"),
        "visual node editing is reachable from the shared row 2"
    );
    assert!(
        pane.contains("diagram.apply_source"),
        "source sync is reachable"
    );
    assert!(
        !source.contains("webview") && !source.contains("deno_core"),
        "no browser engine or JavaScript runtime is used (D164, D165)"
    );
    let catalog =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/catalog.rs"))
            .expect("catalog source");
    assert!(catalog.contains("diagram.export_svg"));
}

#[test]
fn req_dgm_7_d_standalone_tab_uses_the_real_excalidraw_editor() {
    // D161: the standalone tab is the gpui-excalidraw editor, not an in-house SVG viewer.
    // D165 is separate: embedded fences still use diagram-view and need no browser.
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("app-ui manifest");
    assert!(
        manifest.contains("gpui-excalidraw") && manifest.contains("0.1.9"),
        "D161 names gpui-excalidraw 0.1.9 for the standalone tab"
    );
    let source = window_source();
    assert!(
        source.contains("gpui_excalidraw"),
        "the window uses the real editor crate"
    );
    let pane = fn_body(&source, "diagram_pane");
    assert!(
        pane.contains("excalidraw_editor"),
        "the standalone tab renders the editor entity, not only an SVG preview"
    );

    // The crate itself reads and writes a real .excalidraw scene and exports both formats.
    // It is only linked with the window feature (D55: other builds stay headless).
    #[cfg(feature = "window")]
    {
        use gpui_excalidraw::core::{AppState, ElementOptions, Scene, new_rectangle};

        let mut scene = Scene::new();
        scene.add(new_rectangle(
            0.0,
            0.0,
            40.0,
            20.0,
            &ElementOptions::default(),
        ));
        let fixture = gpui_excalidraw::export::scene_to_json(&scene, &AppState::default())
            .expect("the crate writes a .excalidraw envelope");
        let mut editor = gpui_excalidraw::Editor::new();
        editor
            .load_scene_json(&fixture)
            .expect("the crate reads its own scene format");
        let json = editor.scene_json().expect("the crate writes a scene");
        assert!(
            json.contains("rectangle"),
            "the scene survives a JSON round trip: {json}"
        );
        let svg = editor.export_svg_string();
        assert!(
            svg.contains("<svg") && svg.contains("<path"),
            "the editor exports the loaded shapes as SVG: {svg}"
        );
        let png = editor.export_png_bytes(1.0).expect("real PNG bytes");
        assert!(
            png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "PNG export is a real bitmap"
        );
    }
}

#[test]
fn req_dgm_7_e_saved_excalidraw_files_open_as_editable_tabs() {
    // D161/D179: a scene saved through the tab must open from the vault as the same editor, not as a
    // generic attachment. The file tree routes non-notes through `open_attachment`.
    let source = window_source();
    let handler = fn_body(&source, "open_attachment");
    // MENU-2 item 1 moved the extension dispatch into `diagram_doc_for_path`; pin both halves:
    // the handler must consult it before the generic attachment preview, and the dispatch must
    // map each saved scene/drawing extension to its editor kind.
    let route = fn_body(&source, "diagram_doc_for_path");
    assert!(
        handler.contains("diagram_doc_for_path")
            && handler.find("diagram_doc_for_path") < handler.find("TabView::Attachment"),
        "a saved scene is routed into the Excalidraw tab: {handler}"
    );
    assert!(
        route.contains(".excalidraw")
            && route.contains("DiagramDoc::Excalidraw")
            && route.contains(".drawio")
            && route.contains("DiagramDoc::Drawio"),
        "each diagram extension routes to its editor: {route}"
    );
    assert!(
        handler.contains("read_file"),
        "the scene text is read from the vault, not invented"
    );
}

#[test]
fn req_img_6_the_image_editor_can_write_a_jpeg_xl_copy() {
    let source = window_source();
    assert!(
        source.contains("image.save_jxl"),
        "the image editor has a JPEG XL save control"
    );
    let handler = fn_body(&source, "image_editor_transform");
    assert!(
        handler.contains("encode_jpegxl") && handler.contains("-edited.jxl"),
        "the control really encodes JPEG XL and never writes a .jpg: {handler}"
    );
    assert!(
        !handler.contains("-edited.jpg"),
        "no ordinary JPEG output remains (D148)"
    );
    let catalog =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/catalog.rs"))
            .expect("catalog source");
    assert!(catalog.contains("image.save_jxl"));
}

#[test]
fn req_dgm_7_c_excalidraw_and_drawio_fences_are_drawn_in_notes() {
    use regolith_markdown_app_ui::blockviews::{DRAWN_KINDS, drawn_blocks_in, is_drawn_kind};

    assert!(DRAWN_KINDS.contains(&"excalidraw"));
    assert!(DRAWN_KINDS.contains(&"drawio"));
    assert!(is_drawn_kind("excalidraw"));
    assert!(is_drawn_kind("drawio"));
    assert!(!is_drawn_kind("python"), "ordinary code stays as code");
    let note = "```excalidraw\n{\"type\":\"excalidraw\",\"elements\":[]}\n```\n\n\
                ```drawio\n<mxfile><mxGraphModel/></mxfile>\n```\n";
    let blocks = drawn_blocks_in(note);
    assert_eq!(blocks.len(), 2, "both fences are recognised: {blocks:?}");
    assert!(blocks.iter().any(|(kind, _)| kind == "excalidraw"));
    assert!(blocks.iter().any(|(kind, _)| kind == "drawio"));
}

// ---- REQ-PERF-2: frame, input, memory and tooltip records (D220) -------------------------------------

#[test]
fn req_perf_2_the_window_records_frames_input_memory_and_tooltip_times() {
    use std::sync::Arc;
    use std::time::Instant;

    use regolith_markdown_app_ui::AppLog;
    use regolith_markdown_app_ui::perf::{ActionTimer, FrameStats, HoverTrace, rss_mb};

    let start = Instant::now();
    let mut frames = FrameStats::new(start);
    // A fast frame that followed a key: the wait from the key is recorded.
    let first = frames.begin(start + Duration::from_millis(100));
    let info = frames.end(
        first,
        Duration::from_millis(6),
        Some(Duration::from_millis(12)),
    );
    assert!(!info.slow, "{info:?}");
    assert_eq!(frames.first_frame_after(), Some(Duration::from_millis(100)));
    // A slow one, 16 ms after the first: over the 16 ms budget and counted.
    let second = frames.begin(start + Duration::from_millis(116));
    let info = frames.end(second, Duration::from_millis(40), None);
    assert!(info.slow, "{info:?}");
    assert_eq!(info.gap, Some(Duration::from_millis(16)));
    let summary = frames
        .summary_if_due(start + Duration::from_millis(10_100))
        .expect("ten seconds make a summary due");
    assert!(summary.contains("2 frames in 10.1 s"), "{summary}");
    assert!(summary.contains("slow 1"), "{summary}");
    assert!(summary.contains("input max 12 ms"), "{summary}");
    assert!(summary.contains("budget 16 ms"), "{summary}");
    assert!(
        frames
            .summary_if_due(start + Duration::from_millis(10_200))
            .is_none(),
        "the window restart resets the clock"
    );

    // A tooltip: the wait from the pointer arriving, and from it leaving.
    let mut hover = HoverTrace::default();
    hover.enter("format-button 4", start);
    assert_eq!(
        hover.shown_after("format-button 4", start + Duration::from_millis(500)),
        Some(Duration::from_millis(500))
    );
    hover.leave("format-button 4", start + Duration::from_millis(900));
    assert_eq!(
        hover.hidden_after("format-button 4", start + Duration::from_millis(1500)),
        Some(Duration::from_millis(600))
    );

    #[cfg(target_os = "linux")]
    assert!(
        rss_mb().is_some_and(|mb| mb > 0),
        "the process's resident memory is read from /proc"
    );

    // Every action the timer covers writes exactly one record with its label and duration.
    let dir = TempDir::new("perf-action").expect("a temp dir");
    let log = Arc::new(AppLog::open(dir.path()).expect("a log"));
    {
        let _timer = ActionTimer::start(log.clone(), "command format.bold");
    }
    let text = std::fs::read_to_string(log.path()).expect("the log");
    assert_eq!(
        text.matches("perf     action command format.bold").count(),
        1,
        "one action record: {text}"
    );
    assert!(text.contains("action command format.bold in "), "{text}");
}

/// A workspace on a fresh state folder, with the template folder resolved to `Templates/` (D260).
fn d260_session(
    files: &[(&str, &str)],
) -> (
    regolith_markdown_testkit::tempdir::TempDir,
    regolith_markdown_testkit::tempdir::TempDir,
    Box<dyn regolith_markdown_workspace::Workspace>,
    regolith_markdown_workspace::SessionId,
) {
    use regolith_markdown_workspace::{SessionOptions, WorkspaceOptions, new_workspace};
    let state = regolith_markdown_testkit::tempdir::TempDir::new("d260-state").expect("temp dir");
    let cache = regolith_markdown_testkit::tempdir::TempDir::new("d260-cache").expect("temp dir");
    let vault = regolith_markdown_testkit::tempdir::TempDir::new("d260-vault").expect("temp dir");
    for (path, text) in files {
        vault.write(path, text.as_bytes()).expect("write a fixture");
    }
    let mut ws = new_workspace(WorkspaceOptions {
        state_dir: state.path().to_path_buf(),
        cache_dir: cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: std::sync::Arc::new(regolith_markdown_app_ui::clock::SystemClock),
        device: "test".to_string(),
    })
    .expect("a workspace");
    let opened = ws
        .open_vault(vault.path(), &SessionOptions::default())
        .expect("open the vault");
    (state, vault, ws, opened.session)
}

const D260_VAULT: &[(&str, &str)] = &[
    (
        "Templates/Daily.md",
        "---\nstatus: draft\n---\n# Daily\n- [ ] template task\n@appointment 2026-10-12 09:00-10:00 Template appointment\n[[notes/a]]\n",
    ),
    (
        "notes/a.md",
        "---\nstatus: done\n---\n# A\n- [ ] real task\n@appointment 2026-10-12 11:00-12:00 Real appointment\n[[b]] [[Templates/Daily]]\n",
    ),
    ("notes/b.md", "# B\n"),
];

#[test]
fn req_tasks_tpl_1_template_tasks_are_excluded() {
    let (_s, _v, mut ws, id) = d260_session(D260_VAULT);
    let session = ws.session_mut(id).expect("session");
    let tasks = regolith_markdown_app_ui::surfaces::vault_tasks(&*session);
    let texts: Vec<&str> = tasks.iter().map(|t| t.text.trim()).collect();
    assert_eq!(texts, vec!["- [ ] real task"], "{tasks:?}");
}

#[test]
fn req_frontmatter_index_tpl_1_template_notes_are_not_rows() {
    let (_s, _v, mut ws, id) = d260_session(D260_VAULT);
    let session = ws.session_mut(id).expect("session");
    let mut paths: Vec<String> =
        regolith_markdown_app_ui::surfaces::frontmatter_index_notes(&*session)
            .into_iter()
            .map(|(n, _)| n.path)
            .collect();
    paths.sort();
    assert_eq!(
        paths,
        vec!["notes/a.md".to_string(), "notes/b.md".to_string()]
    );
}

#[test]
fn req_graph_tpl_1_template_notes_are_not_nodes() {
    let (_s, _v, mut ws, id) = d260_session(D260_VAULT);
    let session = ws.session_mut(id).expect("session");
    let ids = regolith_markdown_app_ui::surfaces::graph_node_ids(&*session);
    assert!(ids.contains(&"notes/a.md".to_string()), "{ids:?}");
    assert!(ids.contains(&"notes/b.md".to_string()), "{ids:?}");
    assert!(
        !ids.iter().any(|id| id.contains("Templates")),
        "no template node, not even as a link target: {ids:?}"
    );
}

// ---- Calendar and Todo views --------------------------------------------------------------------

#[test]
fn req_cal_1_month_navigation_keeps_the_day_when_it_exists_and_clamps_it() {
    use regolith_markdown_app_ui::surfaces::{add_months, days_in_month, month_bounds};
    use regolith_markdown_tasks::Date;
    let dec31 = Date {
        year: 2026,
        month: 12,
        day: 31,
    };
    assert_eq!(
        add_months(dec31, 1),
        Date {
            year: 2027,
            month: 1,
            day: 31
        }
    );
    assert_eq!(
        add_months(dec31, -12),
        Date {
            year: 2025,
            month: 12,
            day: 31
        }
    );
    assert_eq!(
        add_months(
            Date {
                year: 2024,
                month: 1,
                day: 31
            },
            1
        ),
        Date {
            year: 2024,
            month: 2,
            day: 29
        }
    );
    assert_eq!(days_in_month(2026, 2), 28);
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(
        month_bounds(Date {
            year: 2026,
            month: 12,
            day: 29
        }),
        (
            Date {
                year: 2026,
                month: 12,
                day: 1
            },
            Date {
                year: 2026,
                month: 12,
                day: 31
            }
        )
    );
}

#[test]
fn req_cal_2_calendar_days_show_past_and_future_tasks_and_apply_the_filter() {
    use regolith_markdown_tasks::{
        Appointment, CalendarFilter, CalendarKind, Date, IndexedAppointment, IndexedTask,
        TaskScope, Time, calendar_days, parse_task_line,
    };
    let appointment = IndexedAppointment {
        path: "notes/events.md".into(),
        line: 0,
        line_start: 0,
        text: "2026-12-15 09:30-10:15 Meeting".into(),
        appointment: Appointment {
            date: Date {
                year: 2026,
                month: 12,
                day: 15,
            },
            start: Some(Time {
                hour: 9,
                minute: 30,
            }),
            end: Some(Time {
                hour: 10,
                minute: 15,
            }),
            title: "Meeting".into(),
            tags: vec!["work".into()],
        },
    };
    let task = |line: &str, date: Date| {
        let mut parsed = parse_task_line(line).expect("a task line");
        parsed.scheduled = Some(date);
        IndexedTask {
            path: "notes/todo.md".into(),
            line: 0,
            line_start: 0,
            text: line.into(),
            task: parsed,
        }
    };
    let past = task(
        "- [ ] past task",
        Date {
            year: 2020,
            month: 1,
            day: 2,
        },
    );
    let future = task(
        "- [ ] future task",
        Date {
            year: 2029,
            month: 12,
            day: 31,
        },
    );
    let done = task(
        "- [x] finished task",
        Date {
            year: 2026,
            month: 12,
            day: 20,
        },
    );
    let from = Date {
        year: 2020,
        month: 1,
        day: 1,
    };
    let to = Date {
        year: 2029,
        month: 12,
        day: 31,
    };
    let tasks = [past, future, done];
    let filter = CalendarFilter::default();
    let days = calendar_days(
        std::slice::from_ref(&appointment),
        &tasks,
        from,
        to,
        &filter,
    );
    let entries: Vec<_> = days.iter().flat_map(|d| d.entries.iter()).collect();
    assert!(
        entries
            .iter()
            .any(|e| matches!(&e.kind, CalendarKind::Appointment) && e.title == "Meeting"),
        "the appointment is on its day: {entries:?}"
    );
    assert_eq!(
        entries
            .iter()
            .filter(|e| matches!(&e.kind, CalendarKind::Task))
            .count(),
        2,
        "open past and future scheduled tasks both appear, without a temporal gate: {entries:?}"
    );
    let no_appointments = CalendarFilter {
        show_appointments: false,
        ..Default::default()
    };
    let days = calendar_days(
        std::slice::from_ref(&appointment),
        &tasks,
        from,
        to,
        &no_appointments,
    );
    assert!(
        days.iter()
            .flat_map(|d| d.entries.iter())
            .all(|e| !matches!(&e.kind, CalendarKind::Appointment))
    );
    let no_tasks = CalendarFilter {
        show_tasks: false,
        ..Default::default()
    };
    let days = calendar_days(
        std::slice::from_ref(&appointment),
        &tasks,
        from,
        to,
        &no_tasks,
    );
    assert!(
        days.iter()
            .flat_map(|d| d.entries.iter())
            .all(|e| !matches!(&e.kind, CalendarKind::Task))
    );
    let done_only = CalendarFilter {
        task_scope: TaskScope::Done,
        ..Default::default()
    };
    let days = calendar_days(
        std::slice::from_ref(&appointment),
        &tasks,
        from,
        to,
        &done_only,
    );
    let done_entries: Vec<_> = days
        .iter()
        .flat_map(|d| d.entries.iter())
        .filter(|e| matches!(&e.kind, CalendarKind::Task))
        .collect();
    assert_eq!(done_entries.len(), 1, "{done_entries:?}");
    assert!(done_entries[0].done);
    let query = CalendarFilter {
        query: "Meeting".into(),
        ..Default::default()
    };
    let days = calendar_days(std::slice::from_ref(&appointment), &tasks, from, to, &query);
    let entries: Vec<_> = days.iter().flat_map(|d| d.entries.iter()).collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(matches!(&entries[0].kind, CalendarKind::Appointment));
    assert_eq!(Time::parse("09:30").expect("a time").format(), "09:30");
}

#[test]
fn req_cal_3_task_toggle_changes_only_the_line_for_past_and_future_schedules() {
    use regolith_markdown_app_ui::blockviews::toggle_task_bytes;
    use regolith_markdown_tasks::{Date, IndexedTask, parse_task_line};
    let today = Date {
        year: 2026,
        month: 12,
        day: 29,
    };
    for date in [(2020, 1, 1), (2030, 1, 1)] {
        let line = format!("- [ ] plan ⏳ {:04}-{:02}-{:02}", date.0, date.1, date.2);
        let task = parse_task_line(&line).expect("a task line");
        let indexed = IndexedTask {
            path: "a.md".into(),
            line: 1,
            line_start: 4,
            text: line.clone(),
            task,
        };
        let file = format!("# A\n{line}\nkeep this line\n");
        let before: Vec<&str> = file.lines().collect();
        let out = toggle_task_bytes(file.as_bytes(), &indexed, today)
            .expect("a past or future scheduled task toggles");
        let text = String::from_utf8(out).expect("utf8");
        let expected_line = format!(
            "- [x] plan ⏳ {:04}-{:02}-{:02} ✅ 2026-12-29",
            date.0, date.1, date.2
        );
        let expected = format!("# A\n{expected_line}\nkeep this line\n");
        assert_eq!(
            text, expected,
            "only the target line changes and it gains the done date"
        );
        let after: Vec<&str> = text.lines().collect();
        for (i, (old, new)) in before.iter().zip(after.iter()).enumerate() {
            if i == 1 {
                assert_eq!(
                    *new,
                    expected_line.as_str(),
                    "the target line is done and stamped"
                );
            } else {
                assert_eq!(old, new, "line {i} must be unchanged");
            }
        }
        let toggled = parse_task_line(after[1]).expect("the toggled line still parses");
        assert!(toggled.is_done(), "status becomes done");
        assert_eq!(toggled.done, Some(today), "the done date is stamped");
        assert!(text.contains("- [x] plan"), "{text}");
    }
}

#[test]
fn req_cal_4_line_offset_points_at_the_open_target_line() {
    use regolith_markdown_app_ui::surfaces::line_offset;
    let text = "one\ntwo\nthree\n";
    assert_eq!(line_offset(text, 0), 0);
    assert_eq!(line_offset(text, 1), 4);
    assert_eq!(line_offset(text, 2), 8);
    assert_eq!(line_offset(text, 99), text.len());
}

#[test]
fn req_cal_5_vault_appointments_skip_the_template_folder() {
    let (_s, _v, mut ws, id) = d260_session(D260_VAULT);
    let session = ws.session_mut(id).expect("session");
    let appointments = regolith_markdown_app_ui::surfaces::vault_appointments(&*session);
    assert_eq!(
        appointments.len(),
        1,
        "the real appointment is returned and the template one is excluded: {appointments:?}"
    );
    assert_eq!(appointments[0].path, "notes/a.md");
    assert_eq!(appointments[0].appointment.title, "Real appointment");
    assert!(
        appointments
            .iter()
            .all(|a| !a.path.starts_with("Templates/")),
        "{appointments:?}"
    );
    assert!(
        appointments
            .iter()
            .all(|a| a.appointment.title != "Template appointment"),
        "{appointments:?}"
    );
}

#[test]
fn req_cal_6_line_offset_handles_crlf_and_out_of_range() {
    use regolith_markdown_app_ui::surfaces::line_offset;
    let text = "one\r\ntwo\r\nthree\r\n";
    assert_eq!(line_offset(text, 0), 0);
    assert_eq!(line_offset(text, 1), 5);
    assert_eq!(line_offset(text, 2), 10);
    assert_eq!(&text[line_offset(text, 2)..], "three\r\n");
    assert_eq!(line_offset(text, 3), text.len());
    assert_eq!(line_offset(text, 99), text.len());
    assert_eq!(line_offset("", 1), 0);
}

#[test]
fn req_todo_1_todo_lists_group_tasks_by_note_in_path_order_and_filter_by_scope() {
    use regolith_markdown_tasks::{IndexedTask, TaskScope, parse_task_line, todo_lists};
    let indexed = |path: &str, line: usize, text: &str| IndexedTask {
        path: path.into(),
        line,
        line_start: 0,
        text: text.into(),
        task: parse_task_line(text).expect("a task line"),
    };
    let tasks = [
        indexed("notes/b.md", 0, "- [ ] write report ⏳ 2026-12-30"),
        indexed("notes/a.md", 0, "- [ ] plan trip"),
        indexed("notes/a.md", 1, "- [x] booked"),
    ];
    let open = todo_lists(&tasks, TaskScope::Open, "");
    let paths: Vec<&str> = open.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, vec!["notes/a.md", "notes/b.md"], "{open:?}");
    assert_eq!(open[0].title, "a");
    assert_eq!(open[0].tasks.len(), 1);
    assert_eq!(open[1].tasks.len(), 1);
    let all = todo_lists(&tasks, TaskScope::All, "");
    assert_eq!(all[0].tasks.len(), 2);
    let done = todo_lists(&tasks, TaskScope::Done, "");
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].path, "notes/a.md");
    assert_eq!(done[0].tasks.len(), 1);
}

#[test]
fn req_todo_2_todo_lists_filter_open_tasks_past_and_future_by_query() {
    use regolith_markdown_tasks::{IndexedTask, TaskScope, parse_task_line, todo_lists};
    let indexed = |path: &str, line: usize, text: &str| IndexedTask {
        path: path.into(),
        line,
        line_start: 0,
        text: text.into(),
        task: parse_task_line(text).expect("a task line"),
    };
    let tasks = [
        indexed("notes/a.md", 0, "- [ ] past task ⏳ 2020-01-01"),
        indexed("notes/a.md", 1, "- [ ] future task ⏳ 2030-01-01"),
    ];
    assert_eq!(todo_lists(&tasks, TaskScope::Open, "").len(), 1);
    assert_eq!(
        todo_lists(&tasks, TaskScope::Open, "")[0].tasks.len(),
        2,
        "a past and a future scheduled task are both open"
    );
    let filtered = todo_lists(&tasks, TaskScope::Open, "future");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].tasks.len(), 1);
    assert!(filtered[0].tasks[0].task.description.contains("future"));
    assert!(todo_lists(&tasks, TaskScope::Open, "no such task").is_empty());
}

#[test]
fn req_todo_3_vault_tasks_and_appointments_exclude_templates_and_group_lists() {
    use regolith_markdown_tasks::{TaskScope, todo_lists};
    let (_s, _v, mut ws, id) = d260_session(D260_VAULT);
    let session = ws.session_mut(id).expect("session");
    let tasks = regolith_markdown_app_ui::surfaces::vault_tasks(&*session);
    assert_eq!(
        tasks
            .iter()
            .map(|t| (t.path.as_str(), t.task.description.as_str()))
            .collect::<Vec<_>>(),
        vec![("notes/a.md", "real task")],
        "only non-template tasks reach the todo lists: {tasks:?}"
    );
    let lists = todo_lists(&tasks, TaskScope::Open, "");
    assert_eq!(lists.len(), 1, "{lists:?}");
    assert_eq!(lists[0].path, "notes/a.md");
    assert_eq!(lists[0].title, "a");
    assert_eq!(
        lists[0]
            .tasks
            .iter()
            .map(|t| t.task.description.as_str())
            .collect::<Vec<_>>(),
        vec!["real task"]
    );
    let appointments = regolith_markdown_app_ui::surfaces::vault_appointments(&*session);
    assert_eq!(
        appointments
            .iter()
            .map(|a| (a.path.as_str(), a.appointment.title.as_str()))
            .collect::<Vec<_>>(),
        vec![("notes/a.md", "Real appointment")],
        "appointments leave the template folder out too: {appointments:?}"
    );
    assert!(
        lists.iter().all(|l| !l.path.starts_with("Templates/"))
            && appointments
                .iter()
                .all(|a| !a.path.starts_with("Templates/")),
        "no template note appears in a list or appointment"
    );
}

// ---- D279 / REQ-WIN-12: one-off files outside a vault ----------------------------------------------

#[test]
fn req_win_12_a_loose_file_is_a_local_absolute_markdown_file() {
    use regolith_markdown_app_ui::oneoff::local_markdown_file;
    let dir = TempDir::new("loose-accept").expect("temp dir");
    dir.write("note.md", b"# n\n").expect("note");
    dir.write("note.txt", b"n\n").expect("text");
    let note = dir.path().join("note.md");
    assert_eq!(local_markdown_file(&note), Some(note.clone()));
    assert_eq!(local_markdown_file(&dir.path().join("note.txt")), None);
    assert_eq!(local_markdown_file(Path::new("note.md")), None);
    assert_eq!(
        local_markdown_file(Path::new("//server/share/note.md")),
        None
    );
}

#[test]
fn req_win_12_a_path_inside_an_open_vault_is_a_vault_note_and_anything_else_is_loose() {
    use regolith_markdown_app_ui::oneoff::{Route, route};
    let roots = vec![std::path::PathBuf::from("/home/me/vault")];
    assert_eq!(
        route(Path::new("/home/me/vault/notes/x.md"), &roots),
        Route::VaultNote(std::path::PathBuf::from("/home/me/vault"))
    );
    assert_eq!(
        route(Path::new("/home/me/one-off/x.md"), &roots),
        Route::LooseTab
    );
}

#[test]
fn req_win_12_a_loose_tab_title_is_the_whole_path() {
    use regolith_markdown_app_ui::oneoff::title;
    let path = Path::new("/home/me/notes/one-off.md");
    assert_eq!(title(path), path.display().to_string());
}

// ---- REQ-IMG-5: thumbnail requests are made once, failures wait for a change, the cap defers ----

fn thumb_key(path: &str, len: u64) -> regolith_markdown_app_ui::ThumbnailKey {
    regolith_markdown_app_ui::ThumbnailKey {
        path: path.to_string(),
        max_side: 48,
        fingerprint: regolith_markdown_app_ui::ThumbFingerprint {
            len,
            modified_ns: 1_700_000_000_000_000_000,
        },
    }
}

#[test]
fn req_img_5_thumbnail_requests_are_made_once_while_in_flight() {
    use regolith_markdown_app_ui::{ThumbnailModel, WantOutcome};
    let mut model = ThumbnailModel::new();
    let key = thumb_key("img/photo.png", 100);
    assert_eq!(model.want(&key), WantOutcome::Start);
    assert_eq!(
        model.want(&key),
        WantOutcome::InFlight,
        "a second want for the same key starts nothing while the first runs"
    );
    assert_eq!(model.in_flight(), 1);
    let bytes = std::sync::Arc::new(vec![1u8, 2, 3]);
    assert!(model.complete_ready(&key, bytes.clone()));
    assert_eq!(model.want(&key), WantOutcome::Ready);
    assert_eq!(model.ready(&key), Some(&bytes));
    assert_eq!(model.ready_for("img/photo.png", 48), Some(bytes));
}

#[test]
fn req_img_5_a_failed_thumbnail_is_not_retried_until_the_file_changes() {
    use regolith_markdown_app_ui::{ThumbnailModel, WantOutcome};
    let mut model = ThumbnailModel::new();
    let key = thumb_key("img/broken.png", 100);
    assert_eq!(model.want(&key), WantOutcome::Start);
    assert!(model.complete_failed(&key));
    assert_eq!(
        model.want(&key),
        WantOutcome::Failed,
        "the same file version is not decoded again"
    );
    // The file changes (a new fingerprint): the picture is asked for again.
    let changed = thumb_key("img/broken.png", 101);
    assert_eq!(
        model.want(&changed),
        WantOutcome::Start,
        "a changed file replaces its failed thumbnail request"
    );
}

#[test]
fn req_img_5_thumbnail_cap_defers_instead_of_failing() {
    use regolith_markdown_app_ui::{MAX_THUMBNAIL_IN_FLIGHT, ThumbnailModel, WantOutcome};
    let mut model = ThumbnailModel::new();
    let mut keys = Vec::new();
    for i in 0..MAX_THUMBNAIL_IN_FLIGHT {
        let key = thumb_key(&format!("img/p{i}.png"), 100);
        assert_eq!(model.want(&key), WantOutcome::Start, "job {i} starts");
        keys.push(key);
    }
    let overflow = thumb_key("img/overflow.png", 100);
    assert_eq!(
        model.want(&overflow),
        WantOutcome::Deferred,
        "past the cap the request waits instead of failing"
    );
    assert_eq!(
        model.want(&overflow),
        WantOutcome::Deferred,
        "deferral recorded nothing: still deferred, not failed"
    );
    // A slot frees, and the deferred key starts on its next want.
    assert!(model.complete_failed(&keys[0]));
    assert_eq!(model.want(&overflow), WantOutcome::Start);
}

#[test]
fn req_img_5_a_changed_file_replaces_its_thumbnail() {
    use regolith_markdown_app_ui::{ThumbnailModel, WantOutcome};
    let mut model = ThumbnailModel::new();
    let before = thumb_key("img/photo.png", 100);
    assert_eq!(model.want(&before), WantOutcome::Start);
    assert!(model.complete_ready(&before, std::sync::Arc::new(vec![1u8])));
    // The file changed: a new fingerprint is a new request, and its picture replaces the old one.
    let after = thumb_key("img/photo.png", 200);
    assert_eq!(model.want(&after), WantOutcome::Start);
    let fresh = std::sync::Arc::new(vec![2u8, 3]);
    assert!(model.complete_ready(&after, fresh.clone()));
    assert_eq!(
        model.ready(&before),
        None,
        "the old fingerprint's picture is gone"
    );
    assert_eq!(model.ready_for("img/photo.png", 48), Some(fresh));
    // A watcher invalidation forgets the path outright, ready picture included.
    model.invalidate("img/photo.png");
    assert_eq!(model.ready_for("img/photo.png", 48), None);
    assert_eq!(model.want(&after), WantOutcome::Start);
}

#[test]
fn req_vault_17_every_test_vault_filetype_has_a_reader_and_a_route() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("test_vaults/test_vault_primary");
    let read_bytes = |relative: &str| {
        std::fs::read(root.join(relative)).unwrap_or_else(|e| panic!("read {relative}: {e}"))
    };
    let read_text = |relative: &str| {
        String::from_utf8(read_bytes(relative)).unwrap_or_else(|e| panic!("utf-8 {relative}: {e}"))
    };

    // Mermaid: both the new `.mermaid` sample and the legacy `.mmd` compatibility sample parse.
    for relative in ["notes/Sample.mermaid", "notes/Legacy.mmd"] {
        let source = read_text(relative);
        regolith_markdown_mermaid_editor::parse(&source)
            .unwrap_or_else(|e| panic!("{relative} must parse as Mermaid: {e:?}"));
    }

    // draw.io: the sample parses into a native document and renders its labelled page.
    let drawio = read_bytes("notes/Sample.drawio");
    assert_eq!(
        regolith_markdown_diagram_view::drawio_page_count(&drawio).expect("page count"),
        1
    );
    let drawio_svg =
        regolith_markdown_diagram_view::drawio_page_svg(&drawio, 0).expect("draw.io page SVG");
    assert!(
        drawio_svg.contains("Start") && drawio_svg.contains("Finish"),
        "the draw.io sample draws both labelled nodes: {drawio_svg}"
    );

    // Excalidraw: the sample detects as a scene, draws as SVG, and loads in the real editor when
    // the window feature is built.
    let excalidraw = read_bytes("notes/Sample.excalidraw");
    let detected = regolith_markdown_diagram_view::detect("Sample.excalidraw", &excalidraw)
        .expect("the Excalidraw sample is detected");
    assert!(matches!(
        detected,
        regolith_markdown_diagram_view::Diagram::Excalidraw { .. }
    ));
    let excalidraw_svg = regolith_markdown_diagram_view::to_svg(&detected).expect("Excalidraw SVG");
    assert!(
        excalidraw_svg.contains("<svg") && excalidraw_svg.contains("Test vault drawing"),
        "the Excalidraw sample draws its label: {excalidraw_svg}"
    );
    #[cfg(feature = "window")]
    {
        let source = read_text("notes/Sample.excalidraw");
        let mut editor = gpui_excalidraw::Editor::new();
        editor
            .load_scene_json(&source)
            .expect("the real editor reads the fixture scene");
        let written = editor.scene_json().expect("the editor writes the scene");
        assert!(
            written.contains("rectangle") && written.contains("Test vault drawing"),
            "the real editor round-trips the fixture scene: {written}"
        );
    }

    // Canvas: the sample parses into a board document with its text node.
    let canvas = read_text("notes/Sample.canvas");
    let board = regolith_markdown_diagram_view::canvas::CanvasDoc::parse(&canvas)
        .expect("the canvas sample parses");
    assert_eq!(board.nodes.len(), 1);
    assert!(
        !board.edges.is_empty(),
        "the canvas sample carries its edge"
    );

    // Base: the sample parses without diagnostics and opens as a tab.
    let base = read_text("notes/Sample.base");
    let parsed = regolith_markdown_base::parse_base_doc(&base);
    assert!(!parsed.fatal, "base sample parse is not fatal");
    assert!(
        !parsed.has_errors(),
        "base sample parse has no errors: {:?}",
        parsed.diagnostics
    );
    assert!(!parsed.views.is_empty(), "the base sample defines a view");
    let base_path = regolith_markdown_vault_core::VaultPath::new("notes/Sample.base").unwrap();
    assert!(regolith_markdown_app_ui::basetab::is_base_path(
        base_path.as_str()
    ));
    let tab = regolith_markdown_app_ui::basetab::BaseTab::open(base_path.clone(), &base);
    assert_eq!(tab.path.as_ref(), Some(&base_path));
    assert!(
        tab.error.is_none(),
        "base tab opens cleanly: {:?}",
        tab.error
    );

    // PDF: the committed sample is a real PDF envelope. Rendering it through the PDFium backend is
    // driven by the real-window x11 `pdf` scenario; default web-independent builds keep no PDFium
    // dependency in this test binary.
    let pdf = read_bytes("attachments/sample.pdf");
    assert!(pdf.starts_with(b"%PDF-"), "the sample has a PDF header");
    assert!(
        pdf.windows(5).any(|window| window == b"%%EOF"),
        "the sample has a PDF end marker"
    );
    assert!(pdf.len() > 100, "the sample is not an empty placeholder");

    // JSON and TXT: valid UTF-8 text files; JSON is also a valid JSON object and the loose text
    // route handles both extensions.
    let json = read_text("notes/Sample.json");
    let json_doc = regolith_markdown_diagram_view::canvas::CanvasDoc::parse(&json)
        .expect("the JSON sample is a valid JSON object");
    assert!(json_doc.nodes.is_empty() && json_doc.edges.is_empty());
    let txt = read_text("notes/Sample.txt");
    assert!(txt.contains("plain text sample"));
    assert!(!txt.is_empty());

    // Source routes: every fixture type reaches its matching reader/editor from the one tree
    // dispatch (`open_attachment`), and the loose text test names both `.json` and `.txt`.
    let source = window_source();
    let attachment = fn_body(&source, "open_attachment");
    for needle in [
        "is_canvas_path",
        "open_canvas_file",
        "is_base_path",
        "open_base",
        "is_loose_text_path",
        "focus_loose_path",
        "open_loose_tab",
        "open_pdf",
        "open_drawio_file",
        "diagram_doc_for_path",
        "open_diagram_tab",
    ] {
        assert!(
            attachment.contains(needle),
            "open_attachment is missing the {needle} route"
        );
    }
    let loose = fn_body(&source, "is_loose_text_path");
    assert!(
        loose.contains("\".json\"") && loose.contains("\".txt\""),
        "loose text routing must cover both JSON and TXT"
    );
    let diagram = fn_body(&source, "diagram_doc_for_path");
    assert!(
        diagram.contains("\".mermaid\"") && diagram.contains("\".mmd\""),
        "diagram routing accepts new .mermaid and legacy .mmd files"
    );

    // Menus and catalog: the new format Open/New rows, the folder New note + New submenu, and the
    // visible button/menu-title borders are all pinned in source and in the English catalog.
    let catalog =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/catalog.rs"))
            .expect("catalog source");
    for entry in [
        "(\"menu.new_mermaid\", \"New Mermaid diagram\")",
        "(\"menu.new_drawio\", \"New draw.io drawing\")",
        "(\"menu.new_excalidraw\", \"New Excalidraw drawing\")",
        "(\"menu.new_pdf\", \"New PDF\")",
        "(\"menu.new_json\", \"New JSON file\")",
        "(\"menu.new_txt\", \"New text file\")",
        "(\"menu.canvas_open\", \"Open canvas…\")",
        "(\"menu.canvas_new\", \"New canvas\")",
        "(\"menu.mermaid_open\", \"Open Mermaid diagram…\")",
        "(\"menu.mermaid_new\", \"New Mermaid diagram\")",
        "(\"tree.menu.new_note\", \"New note\")",
        "(\"tree.menu.new\", \"New\")",
        "(\"tree.menu.new_base\", \"New base\")",
    ] {
        assert!(catalog.contains(entry), "catalog is missing {entry}");
    }
    let definitions = menu_definitions_source(&source);
    for row in [
        "menu.canvas_open",
        "menu.canvas_new",
        "menu.mermaid_open",
        "menu.mermaid_new",
        "menu.drawio_new",
        "menu.excalidraw_new",
        "menu.pdf_new",
        "menu.new_json",
        "menu.new_txt",
    ] {
        assert!(definitions.contains(row), "menu_definitions misses {row}");
    }
    let folder_new = fn_body(&source, "folder_new_rows");
    for kind in [
        "NewFileKind::Mermaid",
        "NewFileKind::Drawio",
        "NewFileKind::Excalidraw",
        "NewFileKind::Pdf",
        "NewFileKind::Json",
        "NewFileKind::Txt",
        "FileAction::NewCanvas",
        "FileAction::NewBase",
    ] {
        assert!(
            folder_new.contains(kind),
            "folder New submenu misses {kind}"
        );
    }
    let folder_rows = fn_body(&source, "folder_rows");
    assert!(
        folder_rows.contains("tree.menu.new_note")
            && folder_rows.contains("tree.menu.new")
            && folder_rows.contains("FileAction::NewSubmenu"),
        "folder menu has New note and the New submenu"
    );
    let menu_bar = fn_body(&source, "menu_bar");
    assert!(
        menu_bar.contains(".when(!open, |t| {")
            && menu_bar.contains("border_color(rgb(p.border_strong))"),
        "a closed menu-bar title keeps its hard border"
    );
    let look = fn_body(&source, "look");
    assert!(
        look.contains("border: p.border_strong") && look.contains("hover_border: p.border_strong"),
        "plain buttons use border_strong at rest and on hover"
    );
}
