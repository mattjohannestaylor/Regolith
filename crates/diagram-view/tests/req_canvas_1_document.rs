//! Acceptance tests for the JSON Canvas 1.0 document behind a `.canvas` file (ticket §3–§5 and
//! compatibility rule 2): a board round-trips whole, and anything this build does not understand
//! survives a read and a write. No window and no editing surface is involved.

use regolith_markdown_diagram_view::canvas::{CanvasDoc, CanvasNode, EdgeEnd, Side};
use serde_json::Value;

/// A board with one of each node type, one of each edge shape, an unknown node and unknown fields,
/// in a deliberate z-order. Written by hand the way another tool would: keys in the spec's order.
const BOARD: &str = r##"{
  "nodes": [
    {
      "id": "group-1",
      "type": "group",
      "x": -80,
      "y": -80,
      "width": 900,
      "height": 700,
      "label": "Week 12",
      "background": "assets/paper.png",
      "backgroundStyle": "ratio"
    },
    {
      "id": "text-1",
      "type": "text",
      "x": 0,
      "y": 0,
      "width": 300,
      "height": 180,
      "text": "# Plan\n\n- [ ] read [[Reading List|the list]]\n- \"quoted\"\n",
      "color": "4"
    },
    {
      "id": "file-1",
      "type": "file",
      "x": 340,
      "y": 0,
      "width": 380,
      "height": 300,
      "file": "notes/Daily/2026-12-10.md",
      "subpath": "#Tasks",
      "color": "#FF0000"
    },
    {
      "id": "link-1",
      "type": "link",
      "x": 740,
      "y": 0,
      "width": 300,
      "height": 120,
      "url": "https://jsoncanvas.org/spec/1.0/?from=board#edges"
    },
    {
      "id": "unknown-1",
      "type": "web-embed",
      "x": 0,
      "y": 320,
      "width": 640,
      "height": 360,
      "url": "https://example.com/embeddable",
      "title": "An embed this build does not draw",
      "unknownNodeField": {"nested": [1, true, null]}
    }
  ],
  "edges": [
    {
      "id": "edge-1",
      "fromNode": "text-1",
      "toNode": "file-1",
      "fromSide": "right",
      "toSide": "top",
      "fromEnd": "none",
      "toEnd": "arrow",
      "color": "2",
      "label": "follow up"
    },
    {
      "id": "edge-2",
      "fromNode": "file-1",
      "toNode": "group-1"
    }
  ],
  "x-board-kind": "written by another tool",
  "version": 1
}"##;

/// A damaged board: valid JSON is broken off in the middle of a node.
const TRUNCATED: &str = r#"{
  "nodes": [
    { "id": "a", "type": "text", "x": 0, "y": 0, "width": 10,
"#;

#[test]
fn req_canvas_1_a_round_trip_keeps_every_node_edge_and_their_order() {
    let doc = CanvasDoc::parse(BOARD).expect("the board reads");
    assert_eq!(
        doc.nodes.iter().map(CanvasNode::id).collect::<Vec<_>>(),
        ["group-1", "text-1", "file-1", "link-1", "unknown-1"],
        "node array order is z-order"
    );
    assert_eq!(
        doc.edges
            .iter()
            .map(|edge| edge.id.as_str())
            .collect::<Vec<_>>(),
        ["edge-1", "edge-2"]
    );
    assert_eq!(doc.edges[0].from_side, Some(Side::Right));
    assert_eq!(doc.edges[0].to_side, Some(Side::Top));
    assert_eq!(doc.edges[0].from_end, Some(EdgeEnd::None));
    assert_eq!(doc.edges[0].to_end, Some(EdgeEnd::Arrow));
    assert_eq!(
        doc.edges[1].to_shape(),
        &EdgeEnd::Arrow,
        "an absent toEnd is the spec's arrow"
    );

    let written = doc.to_json_string();
    let again = CanvasDoc::parse(&written).expect("the written board reads");
    assert_eq!(
        again, doc,
        "every node, every edge and their order survived the round trip"
    );
    assert_eq!(again.nodes.len(), 5);
    assert_eq!(again.edges.len(), 2);

    // The full document is the same board, not a subset: parse the output as plain JSON too, so a
    // dropped field shows up as a difference in the text and not only in the typed model.
    let original: Value = serde_json::from_str(BOARD).expect("the fixture is JSON");
    let written_value: Value = serde_json::from_str(&written).expect("the output is JSON");
    assert_eq!(
        original, written_value,
        "writing a board that was just read changes nothing"
    );

    // A text card's Markdown is inline and untouched (ticket §5, Q3).
    let CanvasNode::Text(text) = &again.nodes[1] else {
        panic!("the second node is the text card");
    };
    assert!(text.text.contains("[[Reading List|the list]]"));
    assert!(text.text.contains("\"quoted\""));
    assert_eq!(text.frame.color.as_deref(), Some("4"));
}

#[test]
fn req_canvas_1_an_unknown_node_survives_read_then_write() {
    let doc = CanvasDoc::parse(BOARD).expect("the board reads");
    let CanvasNode::Unknown(raw) = &doc.nodes[4] else {
        panic!("a node type this build does not know is kept whole");
    };
    assert_eq!(raw.get("type").and_then(Value::as_str), Some("web-embed"));
    assert_eq!(
        raw.get("unknownNodeField"),
        Some(&serde_json::json!({"nested": [1, true, null]}))
    );

    let again = CanvasDoc::parse(&doc.to_json_string()).expect("the written board reads");
    assert_eq!(again.nodes.len(), 5, "no node was added or dropped");
    assert_eq!(
        again.nodes[4], doc.nodes[4],
        "the unknown node is written back where it was, with its fields"
    );
    assert_eq!(
        again.nodes[3].id(),
        "link-1",
        "the card below it is unmoved"
    );
}

#[test]
fn req_canvas_1_an_unknown_field_survives() {
    let doc = CanvasDoc::parse(BOARD).expect("the board reads");
    assert_eq!(
        doc.extra.get("x-board-kind"),
        Some(&serde_json::json!("written by another tool"))
    );
    assert_eq!(doc.extra.get("version"), Some(&serde_json::json!(1)));

    let written = doc.to_json_string();
    assert!(
        written.contains("x-board-kind"),
        "the unknown top-level field is in the output: {written}"
    );
    let again = CanvasDoc::parse(&written).expect("the written board reads");
    assert_eq!(again.extra, doc.extra);
}

#[test]
fn req_canvas_1_malformed_json_is_refused_and_no_bytes_are_produced() {
    let refused = CanvasDoc::parse(TRUNCATED);
    let Err(reason) = refused else {
        panic!("a truncated board must not parse");
    };
    assert!(!reason.is_empty(), "the refusal carries a reason");
    assert!(
        reason.to_lowercase().contains("json"),
        "the reason says the JSON is damaged: {reason}"
    );

    // Without a document there is nothing to write, so a damaged file cannot be overwritten by
    // accident: the only way to reach the writer is through a parsed `CanvasDoc`.
    for damaged in ["", "not a board", "[]", "{\"nodes\": 3}"] {
        assert!(
            CanvasDoc::parse(damaged).is_err(),
            "{damaged:?} is refused rather than guessed at"
        );
    }
}
