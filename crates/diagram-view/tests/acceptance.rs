//! Acceptance tests for native Excalidraw and draw.io viewing (D151, D161–D163).
//! No browser, webview or JavaScript engine is involved.

use regolith_markdown_diagram_view::{Diagram, DiagramError, detect, to_png, to_svg};

const EXCALIDRAW: &str = r##"{
  "type": "excalidraw",
  "version": 2,
  "elements": [
    {"type":"rectangle","id":"a","x":10,"y":20,"width":100,"height":50,"strokeColor":"#111111","backgroundColor":"transparent","strokeWidth":2},
    {"type":"ellipse","id":"b","x":200,"y":20,"width":80,"height":60,"strokeColor":"#222222","backgroundColor":"#ffcccc"},
    {"type":"text","id":"c","x":12,"y":30,"width":40,"height":20,"text":"Hello","fontSize":18,"strokeColor":"#111111"},
    {"type":"arrow","id":"d","x":110,"y":45,"width":90,"height":0,"strokeColor":"#111111","points":[[0,0],[90,0]]}
  ]
}"##;

const DRAWIO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mxfile host="app.diagrams.net"><diagram name="Page-1"><mxGraphModel>
  <root>
    <mxCell id="0"/>
    <mxCell id="1" parent="0"/>
    <mxCell id="2" value="Start" style="rounded=1" vertex="1" parent="1">
      <mxGeometry x="40" y="60" width="120" height="60" as="geometry"/>
    </mxCell>
    <mxCell id="3" value="Finish" style="rounded=1" vertex="1" parent="1">
      <mxGeometry x="300" y="60" width="120" height="60" as="geometry"/>
    </mxCell>
    <mxCell id="4" style="edgeStyle=orthogonalEdgeStyle" edge="1" source="2" target="3" parent="1">
      <mxGeometry relative="1" as="geometry"/>
    </mxCell>
  </root>
</mxGraphModel></diagram></mxfile>"#;

#[test]
fn req_dgm_6_excalidraw_scenes_are_detected_and_drawn_as_svg() {
    let diagram = detect("scene.excalidraw", EXCALIDRAW.as_bytes()).expect("detects the scene");
    assert_eq!(
        diagram,
        Diagram::Excalidraw {
            scene: EXCALIDRAW.to_string()
        }
    );
    let svg = to_svg(&diagram).expect("draws the scene");
    assert!(svg.starts_with("<svg"), "{svg}");
    assert!(svg.contains("<rect"), "the rectangle is drawn");
    assert!(svg.contains("<ellipse"), "the ellipse is drawn");
    assert!(svg.contains("Hello"), "the text is kept");
    assert!(svg.contains("<polyline"), "the arrow is drawn");
    assert!(svg.contains("#ffcccc"), "the fill colour is kept");
    assert!(!svg.contains("<script"), "no script is emitted");
}

#[test]
fn req_dgm_6_raw_drawio_files_are_detected_and_drawn_as_svg() {
    let diagram = detect("flow.drawio", DRAWIO.as_bytes()).expect("detects the diagram");
    assert!(matches!(diagram, Diagram::DrawioRaw { .. }));
    let svg = to_svg(&diagram).expect("draws the diagram");
    assert!(svg.contains("Start"), "the first cell's label is drawn");
    assert!(svg.contains("Finish"), "the second cell's label is drawn");
    assert!(svg.matches("<rect").count() == 2, "two vertices are drawn");
    // The geometry is written as self-closing <mxGeometry/>: both vertices must keep their own
    // position, not collapse to (0, 0) with their labels on top of each other.
    assert!(
        svg.contains("<rect x=\"40\" y=\"60\""),
        "first vertex position: {svg}"
    );
    assert!(
        svg.contains("<rect x=\"300\" y=\"60\""),
        "second vertex position: {svg}"
    );
}

#[test]
fn req_dgm_6_drawio_svg_embeds_are_kept_as_svg() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"&lt;mxfile/&gt;\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\"/></svg>";
    let diagram = detect("embedded.svg", svg.as_bytes()).expect("detects the embed");
    assert!(matches!(diagram, Diagram::DrawioSvg { .. }));
    assert_eq!(to_svg(&diagram).expect("keeps the SVG"), svg);
}

#[test]
fn req_dgm_6_unknown_files_and_damaged_input_fail_clearly() {
    assert_eq!(
        detect("note.md", b"just a note").err(),
        Some(DiagramError::UnknownFormat)
    );
    let broken = Diagram::Excalidraw {
        scene: "{ not json".to_string(),
    };
    assert!(matches!(to_svg(&broken), Err(DiagramError::Damaged(_))));
    let broken_xml = Diagram::DrawioRaw {
        xml: "<mxfile><unclosed>".to_string(),
    };
    assert!(matches!(to_svg(&broken_xml), Err(DiagramError::Damaged(_))));
}

#[test]
fn req_dgm_6_export_to_png_uses_the_existing_resvg_path() {
    let diagram = detect("scene.excalidraw", EXCALIDRAW.as_bytes()).expect("detects the scene");
    let svg = to_svg(&diagram).expect("draws the scene");
    let png = to_png(&svg, 320, 180).expect("rasterises the SVG");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "real PNG bytes");
    assert!(png.len() > 100, "the PNG has content");
}

#[test]
fn req_dgm_6_hostile_input_never_panics() {
    let inputs: [&[u8]; 5] = [
        b"",
        b"{}",
        b"{\"elements\":[null,3,\"x\"]}",
        b"<mxfile><mxCell value=\"&bad;\"/></mxfile>",
        b"\xff\xfe\x00\x01",
    ];
    for input in inputs {
        let Ok(diagram) = detect("weird.excalidraw", input) else {
            continue;
        };
        let _ = to_svg(&diagram);
    }
}
