//! Acceptance tests for REQ-DGM-6 (D164): the pure model of the native visual Mermaid editor.
//!
//! These are written before the implementation. They pin the public API that the GPUI view in
//! `app-ui` will consume: parse/layout into an inspectable diagram, byte-preserving edits of the
//! Mermaid source, SVG rendering and a typed, position-bearing error model. No browser, webview or
//! JavaScript is involved anywhere in this crate.

use std::panic::{AssertUnwindSafe, catch_unwind};

use mermaid_rs_renderer::{Direction, NodeShape};
use regolith_markdown_mermaid_editor::{
    ALL_KINDS, ApplyResult, ChartView, DiagramKind, Edit, ErrorKind, SourceEdit, ThemeKind,
    apply_edit, apply_source_edits, parse, render_svg, supports_visual_nodes,
};

const FLOW: &str = "flowchart TD\n  A[Start] --> B{Choice}\n  B -->|yes| C[Done]\n";

fn apply(source: &str, edit: Edit) -> ApplyResult {
    apply_edit(source, &edit).unwrap_or_else(|err| panic!("edit {edit:?} failed: {err}"))
}

fn assert_round_trip(
    source: &str,
    edit: Edit,
    check: impl FnOnce(&regolith_markdown_mermaid_editor::Diagram),
) {
    let result = apply(source, edit);
    // Every returned edit is a byte range in the *original* source; replaying them must rebuild
    // the returned source exactly. Nothing outside those ranges may be rewritten (P2-like
    // minimalism, applied here to Mermaid source text).
    assert_eq!(apply_source_edits(source, &result.edits), result.source);
    assert!(
        !result.edits.is_empty(),
        "an edit must actually change something"
    );
    assert!(
        !result.description.is_empty(),
        "an edit must describe what it did"
    );
    let reparsed = parse(&result.source)
        .unwrap_or_else(|err| panic!("reparse failed: {err}\n{}", result.source));
    check(&reparsed);
}

#[test]
fn req_dgm_6_parse_exposes_kind_nodes_edges_and_layout_geometry() {
    let diagram = parse(FLOW).expect("a valid flowchart parses");
    assert_eq!(diagram.kind, DiagramKind::Flowchart);
    assert_eq!(diagram.direction, Direction::TopDown);
    assert_eq!(diagram.source, FLOW);
    assert_eq!(diagram.nodes.len(), 3);
    let start = diagram.node("A").expect("node A");
    assert_eq!(start.label, "Start");
    assert_eq!(start.shape, NodeShape::Rectangle);
    assert!(start.rect.width > 0.0 && start.rect.height > 0.0);
    let choice = diagram.node("B").expect("node B");
    assert_eq!(choice.shape, NodeShape::Diamond);
    assert_eq!(diagram.edges.len(), 2);
    let labelled = diagram
        .edges
        .iter()
        .find(|edge| edge.label.as_deref() == Some("yes"))
        .expect("the labelled edge");
    assert_eq!((labelled.from.as_str(), labelled.to.as_str()), ("B", "C"));
    assert!(labelled.points.len() >= 2, "an edge has a routed polyline");
    assert!(diagram.width > 0.0 && diagram.height > 0.0);
}

#[test]
fn req_dgm_6_hit_testing_finds_nodes_and_edges() {
    let diagram = parse(FLOW).unwrap();
    let start = diagram.node("A").unwrap();
    let hit = diagram.hit_test(start.rect.x + 1.0, start.rect.y + 1.0);
    assert!(
        matches!(hit, regolith_markdown_mermaid_editor::Hit::Node(0)),
        "{hit:?}"
    );
    assert_eq!(
        diagram
            .node_at(start.rect.x + 1.0, start.rect.y + 1.0)
            .map(|n| n.id.as_str()),
        Some("A")
    );
    assert!(diagram.node_at(-10_000.0, -10_000.0).is_none());

    let edge = diagram.edges.first().unwrap();
    let a = edge.points[0];
    let b = edge.points[edge.points.len() - 1];
    let mid = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    assert!(diagram.edge_at(mid.0, mid.1).is_some());
    assert!(diagram.edge_at(-10_000.0, -10_000.0).is_none());
}

#[test]
fn req_dgm_6_a_selected_node_keeps_its_automatic_layout_and_its_source() {
    // D175: Mermaid spaces diagrams itself. There is no drag edit and selecting a node does not
    // move it or write a position into the note.
    let before = parse(FLOW).unwrap();
    let node = before.node("A").unwrap();
    let rect = node.rect;
    let hit = before.hit_test(rect.x + 1.0, rect.y + 1.0);
    assert!(matches!(
        hit,
        regolith_markdown_mermaid_editor::Hit::Node(_)
    ));
    let after = parse(&before.source).unwrap();
    assert_eq!(after.source, FLOW, "selection writes no source");
    assert_eq!(
        after.node("A").unwrap().rect,
        rect,
        "layout stays automatic"
    );
}

#[test]
fn req_dgm_6_all_twenty_three_kinds_parse_without_panic_and_keep_their_kind() {
    assert_eq!(ALL_KINDS.len(), 23);
    for (kind, source) in corpus() {
        let outcome = catch_unwind(AssertUnwindSafe(|| parse(source)));
        let diagram = outcome.unwrap_or_else(|_| panic!("parse panicked for {kind:?}"));
        assert!(
            diagram.is_ok(),
            "{kind:?} did not parse: {:?}",
            diagram.err()
        );
        assert_eq!(diagram.unwrap().kind, kind, "kind detection for {kind:?}");
    }
}

#[test]
fn req_dgm_6_chart_kinds_expose_a_property_and_entry_view() {
    let pie = parse("pie showData\n  title Pets\n  Dogs: 10\n  Cats: 5\n").unwrap();
    assert_eq!(pie.kind, DiagramKind::Pie);
    let chart: &ChartView = pie.chart();
    assert_eq!(chart.title.as_deref(), Some("Pets"));
    assert!(
        chart
            .entries
            .iter()
            .any(|entry| entry.label == "Dogs" && entry.value.as_deref() == Some("10"))
    );
    assert!(
        chart
            .properties
            .iter()
            .any(|p| p.key == "title" && p.value == "Pets")
    );

    let xy =
        parse("xychart-beta\n  title Sales\n  x-axis Q1, Q2\n  y-axis Units\n  bar [10, 20]\n")
            .unwrap();
    assert_eq!(xy.chart().title.as_deref(), Some("Sales"));
    assert!(
        xy.chart()
            .entries
            .iter()
            .any(|entry| entry.label.contains("bar"))
    );
    assert!(!xy.supports_visual_nodes());
    assert!(supports_visual_nodes(DiagramKind::Flowchart));
}

#[test]
fn req_dgm_6_render_svg_is_vector_and_follows_the_theme() {
    let light = render_svg(FLOW, ThemeKind::Modern).expect("renders");
    let classic = render_svg(FLOW, ThemeKind::MermaidDefault).expect("renders");
    let dark = render_svg(FLOW, ThemeKind::Dark).expect("renders");
    for svg in [&light, &classic, &dark] {
        assert!(svg.contains("<svg"), "SVG, never a bitmap");
        assert!(!svg.contains("data:image/png"));
    }
    assert_ne!(light, classic, "themes change the drawing");
    assert_ne!(light, dark, "the dark theme changes the drawing");
}

#[test]
fn req_dgm_6_invalid_source_reports_a_line_and_column() {
    let err = render_svg(
        "flowchart TD\n  A[Start\n    --> %%broken",
        ThemeKind::Modern,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Syntax);
    assert!(
        err.line.is_some() && err.column.is_some(),
        "a position is reported when available: {err}"
    );
    let with_block = render_svg(
        "flowchart TD\n  subgraph Group\n  A --> B\n",
        ThemeKind::Modern,
    )
    .unwrap_err();
    assert_eq!(
        with_block.line,
        Some(2),
        "the unclosed subgraph's line: {with_block}"
    );
    let empty = parse("").unwrap_err();
    assert_eq!(empty.kind, ErrorKind::Syntax);
}

#[test]
fn req_dgm_6_add_node_is_a_minimal_byte_preserving_edit() {
    let source = "flowchart TD\n  A[Start] --> B[End]\n";
    assert_round_trip(
        source,
        Edit::AddNode {
            id: "C".into(),
            label: "Note".into(),
            shape: NodeShape::Diamond,
        },
        |d| {
            let node = d.node("C").expect("the new node");
            assert_eq!(node.label, "Note");
            assert_eq!(node.shape, NodeShape::Diamond);
        },
    );
    let result = apply(
        source,
        Edit::AddNode {
            id: "C".into(),
            label: "Note".into(),
            shape: NodeShape::Diamond,
        },
    );
    assert!(result.source.starts_with("flowchart TD\n"));
    assert_eq!(result.edits.len(), 1);
}

#[test]
fn req_dgm_6_delete_node_removes_only_its_own_statements() {
    let source = "flowchart TD\n  A[Start]\n  A --> B[Middle]\n  B --> C[End]\n  C --> D[Exit]\n";
    assert_round_trip(source, Edit::DeleteNode { id: "B".into() }, |d| {
        assert!(d.node("B").is_none());
        assert!(d.node("A").is_some());
        assert!(d.edges.iter().all(|e| e.from != "B" && e.to != "B"));
    });
    let result = apply(source, Edit::DeleteNode { id: "B".into() });
    assert!(
        result.source.contains("C --> D"),
        "unrelated statement survives"
    );
    assert!(!result.source.contains('B'));
    for edit in &result.edits {
        assert!(
            edit.replacement.is_empty(),
            "a deletion replaces with nothing"
        );
    }
}

#[test]
fn req_dgm_6_deleting_a_node_named_inside_another_label_keeps_that_node() {
    // `B` occurs as a word in A's label before B's own declaration. Deleting B must remove
    // B's statement only; A's line is not B's declaration and must survive byte for byte.
    let source = "flowchart TD\n  A[see B here]\n  B[bee]\n";
    let result = apply(source, Edit::DeleteNode { id: "B".into() });
    assert_eq!(apply_source_edits(source, &result.edits), result.source);
    assert!(
        result.source.contains("A[see B here]"),
        "A survives: {}",
        result.source
    );
    let reparsed = parse(&result.source).expect("the remainder parses");
    assert!(reparsed.node("A").is_some());
    assert!(reparsed.node("B").is_none());
}

#[test]
fn req_dgm_6_an_infix_edge_label_is_found_and_edited() {
    // `A -- words --> B`: the label sits between the dashes, so the edge's endpoints are
    // A and B, not the label word and B.
    let source = "flowchart TD\n  A[Start] -- proceed --> B[Done]\n";
    assert_round_trip(
        source,
        Edit::SetEdgeLabel {
            from: "A".into(),
            to: "B".into(),
            label: Some("continue".into()),
        },
        |d| {
            let edge = d
                .edges
                .iter()
                .find(|edge| edge.from == "A" && edge.to == "B")
                .expect("the A to B edge");
            assert_eq!(edge.label.as_deref(), Some("continue"));
        },
    );
    assert_round_trip(
        source,
        Edit::DeleteEdge {
            from: "A".into(),
            to: "B".into(),
        },
        |d| assert!(d.edges.is_empty()),
    );
}

#[test]
fn req_dgm_6_rename_node_label_round_trips() {
    assert_round_trip(
        FLOW,
        Edit::RenameNode {
            id: "A".into(),
            label: "Begin".into(),
        },
        |d| {
            assert_eq!(d.node("A").unwrap().label, "Begin");
            assert_eq!(d.node("B").unwrap().label, "Choice");
        },
    );
}

#[test]
fn req_dgm_6_change_node_shape_round_trips() {
    for shape in [
        NodeShape::Diamond,
        NodeShape::RoundRect,
        NodeShape::Cylinder,
        NodeShape::Hexagon,
        NodeShape::Rectangle,
    ] {
        assert_round_trip(
            FLOW,
            Edit::SetNodeShape {
                id: "A".into(),
                shape,
            },
            move |d| {
                assert_eq!(d.node("A").unwrap().shape, shape);
            },
        );
    }
}

#[test]
fn req_dgm_6_add_edge_round_trips_with_and_without_a_label() {
    let source = "flowchart TD\n  A[Start]\n  B[End]\n";
    assert_round_trip(
        source,
        Edit::AddEdge {
            from: "A".into(),
            to: "B".into(),
            label: Some("go".into()),
        },
        |d| {
            assert!(
                d.edges
                    .iter()
                    .any(|e| e.from == "A" && e.to == "B" && e.label.as_deref() == Some("go"))
            );
        },
    );
    assert_round_trip(
        source,
        Edit::AddEdge {
            from: "A".into(),
            to: "B".into(),
            label: None,
        },
        |d| {
            assert!(d.edges.iter().any(|e| e.from == "A" && e.to == "B"));
        },
    );
}

#[test]
fn req_dgm_6_delete_edge_round_trips() {
    assert_round_trip(
        FLOW,
        Edit::DeleteEdge {
            from: "B".into(),
            to: "C".into(),
        },
        |d| {
            assert!(d.edges.iter().all(|e| !(e.from == "B" && e.to == "C")));
            assert!(d.node("B").is_some(), "the nodes survive the edge deletion");
        },
    );
}

#[test]
fn req_dgm_6_change_edge_label_round_trips() {
    assert_round_trip(
        FLOW,
        Edit::SetEdgeLabel {
            from: "B".into(),
            to: "C".into(),
            label: Some("no".into()),
        },
        |d| {
            assert!(
                d.edges
                    .iter()
                    .any(|e| e.from == "B" && e.to == "C" && e.label.as_deref() == Some("no"))
            );
        },
    );
    let source = "flowchart TD\n  A --> B\n";
    assert_round_trip(
        source,
        Edit::SetEdgeLabel {
            from: "A".into(),
            to: "B".into(),
            label: Some("first".into()),
        },
        |d| {
            assert_eq!(d.edges[0].label.as_deref(), Some("first"));
        },
    );
    let labelled = "flowchart TD\n  A -->|first| B\n";
    assert_round_trip(
        labelled,
        Edit::SetEdgeLabel {
            from: "A".into(),
            to: "B".into(),
            label: None,
        },
        |d| {
            assert!(d.edges[0].label.is_none());
        },
    );
}

#[test]
fn req_dgm_6_an_added_line_keeps_the_line_endings_of_the_source() {
    let source = "pie\r\n  Dogs: 10\r\n";
    let title = Edit::SetTitle {
        title: "Pets".into(),
    };
    let edited = apply(source, title).source;
    assert!(edited.contains("title Pets\r\n"), "{edited:?}");
    assert_eq!(edited.matches('\n').count(), edited.matches("\r\n").count());
}

#[test]
fn req_dgm_6_set_direction_and_title_round_trip() {
    assert_round_trip(
        FLOW,
        Edit::SetDirection {
            direction: Direction::LeftRight,
        },
        |d| {
            assert_eq!(d.direction, Direction::LeftRight);
        },
    );
    let source = "flowchart TD\n  A --> B\n  direction TD\n";
    assert_round_trip(
        source,
        Edit::SetDirection {
            direction: Direction::BottomTop,
        },
        |d| {
            assert_eq!(d.direction, Direction::BottomTop);
        },
    );
    let pie = "pie\n  title Old\n  Dogs: 10\n";
    assert_round_trip(
        pie,
        Edit::SetTitle {
            title: "New".into(),
        },
        |d| {
            assert_eq!(d.chart().title.as_deref(), Some("New"));
        },
    );
    let gantt = "gantt\n  dateFormat YYYY-MM-DD\n  section Work\n  Build: a1, 2020-01-01, 3d\n";
    assert_round_trip(
        gantt,
        Edit::SetTitle {
            title: "Plan".into(),
        },
        |d| {
            assert_eq!(d.chart().title.as_deref(), Some("Plan"));
        },
    );
}

#[test]
fn req_dgm_6_generic_property_edit_round_trips_for_chart_kinds() {
    assert_round_trip(
        "xychart-beta\n  title Sales\n  x-axis Q1, Q2\n  y-axis Units\n  bar [10, 20]\n",
        Edit::SetProperty {
            key: "title".into(),
            value: "Revenue".into(),
        },
        |d| assert_eq!(d.chart().title.as_deref(), Some("Revenue")),
    );
    // A property that already exists is replaced in place, not appended.
    let source =
        "quadrantChart\n  title Old\n  x-axis Low --> High\n  y-axis Low --> High\n  A: 0.8, 0.7\n";
    let result = apply(
        source,
        Edit::SetProperty {
            key: "x-axis".into(),
            value: "Cheap --> Dear".into(),
        },
    );
    assert!(result.source.contains("x-axis Cheap --> Dear"));
    assert_eq!(result.source.lines().count(), source.lines().count());
    let reparsed = parse(&result.source).unwrap();
    assert!(
        reparsed
            .chart()
            .properties
            .iter()
            .any(|p| p.key == "x-axis" && p.value == "Cheap --> Dear")
    );
}

#[test]
fn req_dgm_6_unsupported_edits_are_clear_errors_on_chart_kinds() {
    let pie = "pie\n  Dogs: 10\n  Cats: 5\n";
    for edit in [
        Edit::AddNode {
            id: "X".into(),
            label: "x".into(),
            shape: NodeShape::Rectangle,
        },
        Edit::DeleteNode { id: "Dogs".into() },
        Edit::RenameNode {
            id: "Dogs".into(),
            label: "Hounds".into(),
        },
        Edit::SetNodeShape {
            id: "Dogs".into(),
            shape: NodeShape::Circle,
        },
        Edit::AddEdge {
            from: "Dogs".into(),
            to: "Cats".into(),
            label: None,
        },
        Edit::DeleteEdge {
            from: "Dogs".into(),
            to: "Cats".into(),
        },
        Edit::SetEdgeLabel {
            from: "Dogs".into(),
            to: "Cats".into(),
            label: Some("x".into()),
        },
    ] {
        let err = apply_edit(pie, &edit).expect_err("chart kinds must refuse visual node edits");
        assert_eq!(err.kind, ErrorKind::Unsupported);
        assert!(
            err.message.to_lowercase().contains("pie"),
            "the kind is named: {err}"
        );
    }
    for (_kind, source) in corpus() {
        for edit in [
            Edit::AddNode {
                id: "X".into(),
                label: "x".into(),
                shape: NodeShape::Rectangle,
            },
            Edit::SetNodeShape {
                id: "X".into(),
                shape: NodeShape::Circle,
            },
        ] {
            let _ = catch_unwind(AssertUnwindSafe(|| apply_edit(source, &edit)))
                .unwrap_or_else(|_| panic!("an edit panicked on a supported kind"));
        }
    }
}

#[test]
fn req_dgm_6_missing_targets_and_invalid_edits_are_errors_not_silence() {
    let missing = apply_edit(FLOW, &Edit::DeleteNode { id: "Z".into() }).unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
    assert!(missing.message.contains('Z'));
    let duplicate = apply_edit(
        FLOW,
        &Edit::AddNode {
            id: "A".into(),
            label: "again".into(),
            shape: NodeShape::Rectangle,
        },
    )
    .unwrap_err();
    assert_eq!(duplicate.kind, ErrorKind::InvalidEdit);
    let bad_direction = apply_edit(
        "pie\n  Dogs: 10\n",
        &Edit::SetDirection {
            direction: Direction::LeftRight,
        },
    )
    .unwrap_err();
    assert_eq!(bad_direction.kind, ErrorKind::Unsupported);
    let bad_property = apply_edit(
        "flowchart TD\n  A --> B\n",
        &Edit::SetProperty {
            key: "".into(),
            value: "x".into(),
        },
    )
    .unwrap_err();
    assert_eq!(bad_property.kind, ErrorKind::InvalidEdit);
}

#[test]
fn req_dgm_6_deterministic_edit_corpus_round_trips() {
    let cases: &[(&str, Edit)] = &[
        (
            FLOW,
            Edit::RenameNode {
                id: "C".into(),
                label: "Finished".into(),
            },
        ),
        (
            FLOW,
            Edit::SetNodeShape {
                id: "A".into(),
                shape: NodeShape::Stadium,
            },
        ),
        (
            FLOW,
            Edit::AddEdge {
                from: "C".into(),
                to: "A".into(),
                label: None,
            },
        ),
        (
            "graph LR\n  A((Start)) --> B[[End]]\n",
            Edit::RenameNode {
                id: "B".into(),
                label: "Finish here".into(),
            },
        ),
        (
            "flowchart TD\n  X[/Input/] --> Y{Decide}\n",
            Edit::SetNodeShape {
                id: "X".into(),
                shape: NodeShape::Hexagon,
            },
        ),
        (
            "flowchart TD\n  A -->|one| B\n  A -->|two| C\n",
            Edit::SetEdgeLabel {
                from: "A".into(),
                to: "C".into(),
                label: Some("second".into()),
            },
        ),
        (
            "flowchart TD\n  A --> B\n  B --> C\n",
            Edit::DeleteNode { id: "B".into() },
        ),
        (
            "flowchart TD\n  direction LR\n  A --> B\n",
            Edit::SetDirection {
                direction: Direction::RightLeft,
            },
        ),
    ];
    for (source, edit) in cases {
        apply_edit(source, edit).unwrap_or_else(|err| panic!("{source:?} + {edit:?}: {err}"));
        let result = apply_edit(source, edit).unwrap();
        assert_eq!(apply_source_edits(source, &result.edits), result.source);
        parse(&result.source).unwrap_or_else(|err| panic!("reparse: {err}\n{}", result.source));
    }
}

#[test]
fn req_dgm_6_randomized_flowchart_edits_round_trip() {
    let mut rng = Lcg::new(0x51F15EED);
    let mut source = "flowchart TD\n  N0[Node 0]\n".to_string();
    for step in 0..40 {
        let id = format!("N{}", rng.next_below(12) + 1);
        let edit = match rng.next_below(3) {
            0 => Edit::AddNode {
                id: id.clone(),
                label: format!("Label {step}"),
                shape: [
                    NodeShape::Rectangle,
                    NodeShape::Diamond,
                    NodeShape::RoundRect,
                ][rng.next_below(3)],
            },
            1 => Edit::RenameNode {
                id: id.clone(),
                label: format!("Renamed {step}"),
            },
            _ => {
                let target = format!("N{}", rng.next_below(12));
                Edit::AddEdge {
                    from: id.clone(),
                    to: target,
                    label: None,
                }
            }
        };
        match apply_edit(&source, &edit) {
            Ok(result) => {
                assert_eq!(apply_source_edits(&source, &result.edits), result.source);
                parse(&result.source).unwrap_or_else(|err| {
                    panic!("step {step}, {edit:?}: {err}\n{}", result.source)
                });
                source = result.source;
            }
            Err(err) => {
                // A missing target or a duplicate id is a legitimate refusal; it must still be a
                // typed error and the source must be left untouched by the caller.
                assert!(
                    matches!(err.kind, ErrorKind::NotFound | ErrorKind::InvalidEdit),
                    "{err}"
                );
            }
        }
    }
    assert!(parse(&source).is_ok());
}

#[test]
fn req_dgm_6_hostile_input_never_panics() {
    let mut rng = Lcg::new(0xC0FFEE);
    let alphabet: Vec<char> = "abcXYZ0123 []{}()|\"'-=>.:;%%\n\té中\u{1f600}"
        .chars()
        .collect();
    let mut inputs: Vec<String> = vec![
        String::new(),
        "flowchart".into(),
        "flowchart TD\n  subgraph X\n".into(),
        "flowchart TD\n  A[".repeat(80),
        "pie\n".to_string() + &"\"A\": 1\n".repeat(200),
        "%%{init: {bad json}}%%\nflowchart TD\n A --> B\n".into(),
    ];
    for _ in 0..120 {
        let len = rng.next_below(240);
        let mut text = String::new();
        for _ in 0..len {
            text.push(alphabet[rng.next_below(alphabet.len())]);
        }
        inputs.push(text);
    }
    for (idx, source) in inputs.iter().enumerate() {
        for outcome in [
            catch_unwind(AssertUnwindSafe(|| parse(source))).is_ok(),
            catch_unwind(AssertUnwindSafe(|| render_svg(source, ThemeKind::Modern))).is_ok(),
            catch_unwind(AssertUnwindSafe(|| {
                apply_edit(
                    source,
                    &Edit::RenameNode {
                        id: "A".into(),
                        label: "B".into(),
                    },
                )
            }))
            .is_ok(),
            catch_unwind(AssertUnwindSafe(|| {
                apply_edit(source, &Edit::DeleteNode { id: "A".into() })
            }))
            .is_ok(),
        ] {
            assert!(outcome, "hostile input {idx} panicked");
        }
        // Truncations of real sources are a second, cheap class of hostile input.
        if idx < 6 {
            for cut in 0..source.len() {
                if !source.is_char_boundary(cut) {
                    continue;
                }
                let prefix = &source[..cut];
                let _ = catch_unwind(AssertUnwindSafe(|| parse(prefix)));
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    apply_edit(
                        prefix,
                        &Edit::AddEdge {
                            from: "A".into(),
                            to: "B".into(),
                            label: None,
                        },
                    )
                }));
            }
        }
    }
}

#[test]
fn req_dgm_6_sequential_edits_compose() {
    let result = regolith_markdown_mermaid_editor::apply_edits(
        "flowchart TD\n  A[Start]\n",
        &[
            Edit::AddNode {
                id: "B".into(),
                label: "End".into(),
                shape: NodeShape::Rectangle,
            },
            Edit::AddEdge {
                from: "A".into(),
                to: "B".into(),
                label: Some("next".into()),
            },
            Edit::SetTitle {
                title: "Flow".into(),
            },
        ],
    )
    .expect("three edits compose");
    let diagram = parse(&result.source).expect("the composed source parses");
    assert!(diagram.node("B").is_some());
    assert!(
        diagram
            .edges
            .iter()
            .any(|e| e.from == "A" && e.to == "B" && e.label.as_deref() == Some("next"))
    );
    assert!(result.edits.len() >= 3);
    let _: &[SourceEdit] = &result.edits;
}

/// A tiny deterministic generator; no new dependency, same sequence on every run.
struct Lcg(u64);
impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    fn next_below(&mut self, n: usize) -> usize {
        (self.next_u64() >> 33) as usize % n.max(1)
    }
}

/// One small, valid source per diagram kind supported by mermaid-rs-renderer 0.3.1.
fn corpus() -> Vec<(DiagramKind, &'static str)> {
    vec![
        (DiagramKind::Flowchart, FLOW),
        (
            DiagramKind::Class,
            "classDiagram\n  class Animal\n  Animal <|-- Dog\n",
        ),
        (
            DiagramKind::State,
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Active : start\n",
        ),
        (
            DiagramKind::Sequence,
            "sequenceDiagram\n  participant A\n  participant B\n  A->>B: Hello\n",
        ),
        (
            DiagramKind::Er,
            "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n",
        ),
        (
            DiagramKind::Pie,
            "pie showData\n  title Pets\n  Dogs: 10\n  Cats: 5\n",
        ),
        (DiagramKind::Mindmap, "mindmap\n  root((Root))\n    Child\n"),
        (
            DiagramKind::Journey,
            "journey\n  title Trip\n  section Day 1\n    Walk: 4: Me\n",
        ),
        (
            DiagramKind::Timeline,
            "timeline\n  title History\n  2020 : Launch\n  2021 : Growth\n",
        ),
        (
            DiagramKind::Gantt,
            "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section Work\n  Build: a1, 2020-01-01, 3d\n",
        ),
        (
            DiagramKind::Requirement,
            "requirementDiagram\n  requirement r1 {\n    id: 1\n    text: Must work\n  }\n",
        ),
        (
            DiagramKind::GitGraph,
            "gitGraph\n  commit id:\"a\"\n  commit id:\"b\"\n",
        ),
        (
            DiagramKind::C4,
            "C4Context\n  Person(user, \"User\")\n  System(sys, \"System\")\n  Rel(user, sys, \"uses\")\n",
        ),
        (DiagramKind::Sankey, "sankey\n  A, B, 10\n  B, C, 5\n"),
        (
            DiagramKind::Quadrant,
            "quadrantChart\n  title Tech\n  x-axis Low --> High\n  y-axis Low --> High\n  quadrant-1 Win\n  A: 0.8, 0.7\n",
        ),
        (
            DiagramKind::ZenUML,
            "zenuml\n  title Flow\n  Alice->Bob: Hi\n",
        ),
        (DiagramKind::Block, "block-beta\n  A --> B\n  B --> C\n"),
        (
            DiagramKind::Packet,
            "packet\n  0-3: \"Version\"\n  4-7: \"IHL\"\n",
        ),
        (DiagramKind::Kanban, "kanban\n  todo[To Do]\n    t1[Task]\n"),
        (
            DiagramKind::Architecture,
            "architecture-beta\n  service web(icon)[Web]\n  service db(icon)[DB]\n  web:R --> L:db\n",
        ),
        (
            DiagramKind::Radar,
            "radar-beta\n  axis Speed, Quality\n  curve Alpha {3,4}\n",
        ),
        (
            DiagramKind::Treemap,
            "treemap-beta\n  Root: 100\n    Child: 60\n",
        ),
        (
            DiagramKind::XYChart,
            "xychart-beta\n  title Sales\n  x-axis Q1, Q2\n  y-axis Units\n  bar [10, 20]\n",
        ),
    ]
}

#[test]
fn req_dgm_6_deleting_a_node_or_an_edge_keeps_the_other_nodes_and_their_labels() {
    let delete = |source: &str, edit: Edit| {
        let result = apply(source, edit);
        assert_eq!(apply_source_edits(source, &result.edits), result.source);
        result.source
    };
    let node = |id: &str| Edit::DeleteNode { id: id.into() };
    assert_eq!(
        delete(
            "flowchart TD\n  A[Start] --> B[Middle] --> C[End]\n",
            node("B")
        ),
        "flowchart TD\n  A[Start]\n  C[End]\n"
    );
    assert_eq!(
        delete(
            "flowchart TD\n  A --> B:::hot --> C{Ok?} -->|yes| D\n",
            node("B")
        ),
        "flowchart TD\n  A\n  C{Ok?} -->|yes| D\n",
        "the edge between two other nodes stays"
    );
    assert_eq!(
        delete("flowchart TD\n  A[see B here] --> B\n", node("B")),
        "flowchart TD\n  A[see B here]\n"
    );
    assert_eq!(
        delete(
            "flowchart TD\r\n  A[Start] -->|go| B[End]\r\n",
            Edit::DeleteEdge {
                from: "A".into(),
                to: "B".into(),
            }
        ),
        "flowchart TD\r\n  A[Start]\r\n  B[End]\r\n"
    );
}
