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
fn req_dgm_6_excalidraw_svg_has_a_white_backing() {
    // D358: Excalidraw scenes carry light-canvas ink; the embedded card sits on Regolith's dark
    // page, so the generated SVG must paint an opaque white backing behind the shapes.
    let svg = to_svg(&detect("scene.excalidraw", EXCALIDRAW.as_bytes()).unwrap()).unwrap();
    assert!(
        svg.contains("<rect x=\"0\" y=\"0\" width=\"292\" height=\"92\" fill=\"#ffffff\"/>")
            || svg.contains("fill=\"#ffffff\""),
        "the embedded Excalidraw card must have a white backing: {svg}"
    );
    use regolith_markdown_blocks::sanitize::sanitize_svg;
    let clean = sanitize_svg(&svg).expect("sanitized").svg;
    assert!(
        clean.contains("fill=\"#ffffff\""),
        "the white backing must survive note sanitizing: {clean}"
    );
}

#[test]
fn req_dgm_6_deleted_excalidraw_elements_are_not_drawn() {
    // Excalidraw writes `isDeleted` as a JSON boolean, not the string "true".
    let scene = r##"{
      "type": "excalidraw",
      "elements": [
        {"type":"rectangle","id":"gone","x":0,"y":0,"width":10,"height":10,"isDeleted":true,"strokeColor":"#aa0000"},
        {"type":"rectangle","id":"kept","x":50,"y":0,"width":10,"height":10,"isDeleted":false,"strokeColor":"#00aa00"}
      ]
    }"##;
    let svg =
        to_svg(&detect("scene.excalidraw", scene.as_bytes()).expect("detects")).expect("draws");
    assert!(svg.contains("#00aa00"), "the live element is drawn: {svg}");
    assert!(
        !svg.contains("#aa0000"),
        "the deleted element is not drawn: {svg}"
    );
}

#[test]
fn req_dgm_6_excalidraw_colours_survive_note_sanitizing() {
    // Fences in notes run the generated SVG through the same sanitizer as any other SVG block.
    // The sanitizer deliberately drops `style` attributes (its CSS grammar has no SVG paint
    // properties), so shapes must use presentation attributes or they render solid black.
    use regolith_markdown_blocks::sanitize::sanitize_svg;

    let svg = to_svg(&detect("scene.excalidraw", EXCALIDRAW.as_bytes()).unwrap()).unwrap();
    let clean = sanitize_svg(&svg).expect("the generated SVG is safe").svg;
    assert!(
        clean.contains("fill=\"none\""),
        "the transparent rectangle keeps its empty fill: {clean}"
    );
    assert!(
        clean.contains("stroke=\"#111111\""),
        "the stroke colour survives: {clean}"
    );
    assert!(
        clean.contains("stroke-width=\"2\""),
        "the stroke width survives: {clean}"
    );
    assert!(
        clean.contains("fill=\"#ffcccc\""),
        "the ellipse fill survives: {clean}"
    );

    let drawio = to_svg(&detect("embedded.drawio", DRAWIO.as_bytes()).unwrap()).unwrap();
    let clean = sanitize_svg(&drawio)
        .expect("the generated draw.io SVG is safe")
        .svg;
    assert!(
        clean.contains("<rect"),
        "the draw.io vertex survives sanitizing: {clean}"
    );
    assert!(
        clean.contains("Embedded") || clean.contains("Start"),
        "the vertex label survives: {clean}"
    );
}

#[test]
fn req_dgm_6_diagrams_only_reserve_the_canvas_their_shapes_need() {
    // A fixed 640x360 canvas behind a 140x60 box made every embedded card hundreds of pixels tall
    // and pushed the next fence below the fold. The canvas must fit the shapes with a small margin.
    fn size(svg: &str) -> (f64, f64) {
        let tag = &svg[..svg.find('>').unwrap()];
        let get = |name: &str| -> f64 {
            let needle = format!("{name}=\"");
            let at = tag.find(&needle).unwrap() + needle.len();
            tag[at..].split('"').next().unwrap().parse().unwrap()
        };
        (get("width"), get("height"))
    }

    let ex = to_svg(&detect("scene.excalidraw", EXCALIDRAW.as_bytes()).unwrap()).unwrap();
    let (w, h) = size(&ex);
    // The rightmost shape ends at x=280, the lowest at y=80.
    assert!(
        w <= 310.0 && h <= 115.0,
        "Excalidraw canvas: {w}x{h} in {ex}"
    );

    let dr = to_svg(&detect("flow.drawio", DRAWIO.as_bytes()).unwrap()).unwrap();
    let (w, h) = size(&dr);
    // The rightmost vertex ends at x=420, the lowest at y=120.
    assert!(w <= 450.0 && h <= 155.0, "draw.io canvas: {w}x{h} in {dr}");
}

#[test]
fn req_dgm_6_raw_drawio_files_are_detected_and_drawn_as_svg() {
    let diagram = detect("flow.drawio", DRAWIO.as_bytes()).expect("detects the diagram");
    assert!(matches!(diagram, Diagram::DrawioRaw { .. }));
    let svg = to_svg(&diagram).expect("draws the diagram");
    assert!(svg.contains("Start"), "the first cell's label is drawn");
    assert!(svg.contains("Finish"), "the second cell's label is drawn");
    assert!(svg.matches("<rect").count() == 2, "two vertices are drawn");
    // The geometry is written as self-closing <mxGeometry/>: both vertices must keep distinct
    // positions, not collapse to one point with their labels on top of each other. The canvas is
    // translated to fit its shapes (req_dgm_6_diagrams_only_reserve_the_canvas_their_shapes_need),
    // so compare relative positions: the source geometry puts the second box 260 units to the right.
    let xs: Vec<f64> = svg
        .match_indices("<rect x=\"")
        .map(|(i, _)| {
            let at = i + "<rect x=\"".len();
            svg[at..].split('"').next().unwrap().parse().unwrap()
        })
        .collect();
    assert_eq!(xs.len(), 2, "two positioned vertices: {svg}");
    assert!(
        (xs[1] - xs[0] - 260.0).abs() < 0.01,
        "the vertices keep their separation: {svg}"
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
fn req_dgm_6_a_drawio_svg_cannot_name_files_or_run_scripts() {
    let dir = regolith_markdown_testkit::tempdir::TempDir::new("drawio-href").expect("temp dir");
    // A red 1x1 picture that must not turn up in the export.
    let red = to_png(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="#ff0000"/></svg>"##,
        1,
        1,
    )
    .expect("png");
    dir.write("secret.png", &red).expect("write");
    let secret = dir.path().join("secret.png");
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4" content="&lt;mxfile&gt;"><script>x()</script><image href="{}" width="4" height="4"/><rect width="1" height="1" fill="#00ff00"/></svg>"##,
        secret.display()
    );
    let diagram = detect("hostile.drawio", svg.as_bytes()).expect("detected");
    assert!(matches!(diagram, Diagram::DrawioSvg { .. }));
    let clean = to_svg(&diagram).expect("svg");
    assert!(!clean.contains("script"), "{clean}");
    let blank = to_png(&svg.replace(&*secret.to_string_lossy(), "none.png"), 4, 4).expect("png");
    assert_eq!(
        to_png(&svg, 4, 4).expect("png"),
        blank,
        "the export read a file from the disk"
    );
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

#[test]
fn req_dgm_6_a_scene_that_was_only_scrolled_holds_the_same_drawing() {
    let scene = |scroll: u32, x: u32| {
        format!(
            r#"{{"elements":[{{"id":"a","x":{x}}}],"appState":{{"scrollX":{scroll}}},"files":{{}}}}"#
        )
    };
    let content =
        |json: String| regolith_markdown_diagram_view::excalidraw_content(&json).expect("a scene");
    assert_eq!(content(scene(0, 1)), content(scene(9, 1)));
    assert_ne!(content(scene(0, 1)), content(scene(0, 2)));
    assert_eq!(
        regolith_markdown_diagram_view::excalidraw_content("not a scene"),
        None
    );
}
