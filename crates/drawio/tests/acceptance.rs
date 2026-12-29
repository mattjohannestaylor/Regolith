//! Acceptance tests for the native draw.io engine (ticket: native draw.io editing).
//! licence: AGPL-3.0-or-later (D102, D369).

use std::io::Write as _;
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use regolith_markdown_drawio::{
    DrawioDocument, DrawioError, EdgeEnd, Edit, FileKind, History, Rect, ShapeKind, apply_edit,
    codec, hit_test, render_page, render_page_svg, resolve_shape, route_edge, select_in_rect,
    selection_bounds, xml,
};

#[test]
fn req_dio_1_plain_pages_round_trip_with_unknown_xml_attributes_and_styles() {
    let input = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- top comment -->
<mxfile host="test" pages="2" custom="keep">
  <diagram id="p1" name="First" customPage="yes">
    <!-- page one stays untouched -->
    <mxGraphModel dx="10" dy="20" unknownSetting="keep">
      <defs><customDef id="d1"/></defs>
      <root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <UserObject label="Wrapped" tooltip="tip" id="u" customProperty="meta">
          <mxCell style="rounded=1;unknownKey=abc;custom" vertex="1" parent="1">
            <mxGeometry x="1" y="2" width="30" height="40" as="geometry" odd="1">
              <mxPoint x="7" y="8" as="customPoint"/>
              <mxRectangle x="9" y="10" width="11" height="12" as="weird"/>
            </mxGeometry>
          </mxCell>
        </UserObject>
        <mxCell id="strange" value="&lt;b&gt;Hi&lt;/b&gt;" style="odd;fillColor=#fff;odd=1;fillColor=#000;" vertex="1" parent="1">
          <mxGeometry x="" y="abc" width="1e300" height="-5" as="geometry"/>
        </mxCell>
      </root>
      <extra afterRoot="yes"/>
    </mxGraphModel>
  </diagram>
  <diagram id="p2" name="Second">
    <mxGraphModel><root>
      <mxCell id="0"/>
      <mxCell id="1" parent="0"/>
      <mxCell id="a" value="Second label" style="rounded=1;keepMe=1;" vertex="1" parent="1">
        <mxGeometry x="40" y="50" width="80" height="30" as="geometry"/>
      </mxCell>
    </root></mxGraphModel>
  </diagram>
</mxfile>"##;
    let doc = DrawioDocument::parse(input.as_bytes()).expect("parses");
    assert_eq!(doc.kind(), FileKind::MxFile);
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(
        doc.serialize().unwrap(),
        input,
        "untouched file is byte-exact"
    );

    // Edit page two only.
    let page_one_raw = &input[input.find("<diagram id=\"p1\"").unwrap()
        ..input.find("</diagram>").unwrap() + "</diagram>".len()];
    let mut doc = doc;
    let mut history = History::new();
    history
        .apply(
            &mut doc,
            &Edit::SetLabel {
                page: 1,
                ids: vec!["a".to_string()],
                value: "Edited <b>label</b>".to_string(),
            },
        )
        .expect("edits");
    history
        .apply(
            &mut doc,
            &Edit::SetStyle {
                page: 1,
                ids: vec!["a".to_string()],
                key: "fillColor".to_string(),
                value: Some("#ff0000".to_string()),
            },
        )
        .expect("styles");
    let out = doc.serialize().expect("serializes");
    assert!(
        out.contains(page_one_raw),
        "page one stays byte-exact:\n{out}"
    );
    assert!(out.contains("customProperty=\"meta\""), "{out}");
    assert!(out.contains("customPage=\"yes\""), "{out}");
    assert!(out.contains("<customDef id=\"d1\"/>"), "{out}");
    assert!(out.contains("as=\"customPoint\""), "{out}");
    assert!(
        out.contains("odd;fillColor=#fff;odd=1;fillColor=#000;"),
        "{out}"
    );
    assert!(out.contains("value=\"&lt;b&gt;Hi&lt;/b&gt;\""), "{out}");
    assert!(
        out.contains("x=\"\" y=\"abc\" width=\"1e300\" height=\"-5\""),
        "{out}"
    );
    assert!(out.contains("Edited &lt;b&gt;label&lt;/b&gt;"), "{out}");
    // Re-parsing the saved XML gives the same semantic document.
    let again = DrawioDocument::parse(out.as_bytes()).expect("saved XML reparses");
    assert_eq!(
        again.pages[1]
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .value(),
        "Edited <b>label</b>"
    );
    assert!(
        again.pages[1]
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .style()
            .raw()
            .contains("keepMe=1")
    );
}

fn python_decode_page(packed: &str) -> String {
    let script = "import sys,base64,zlib,urllib.parse\ndata=sys.stdin.read()\nraw=zlib.decompressobj(-15).decompress(base64.b64decode(data))\nsys.stdout.write(urllib.parse.unquote(raw.decode('utf-8')))";
    let mut child = Command::new("python3")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3 is available for the independent codec check");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(packed.as_bytes())
        .expect("writes packed page");
    let output = child.wait_with_output().expect("python finishes");
    assert!(
        output.status.success(),
        "python decoder failed: {:?}",
        output
    );
    String::from_utf8(output.stdout).expect("python emits UTF-8")
}

fn packed_graph(label: &str) -> String {
    format!(
        "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"{label}\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"10\" y=\"20\" width=\"40\" height=\"30\" as=\"geometry\"/></mxCell></root></mxGraphModel>"
    )
}

#[test]
fn req_dio_1_compressed_and_mixed_pages_round_trip() {
    let graph = packed_graph("Packed 100% ✓");
    let packed = codec::encode_page(&graph).expect("packs");
    let input = format!(
        "<mxfile host=\"x\" compressed=\"false\"><diagram id=\"c1\" name=\"Packed\">{packed}</diagram><diagram id=\"p2\" name=\"Plain\"><mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"b\" value=\"Plain\" vertex=\"1\" parent=\"1\"><mxGeometry width=\"5\" height=\"5\" as=\"geometry\"/></mxCell></root></mxGraphModel></diagram></mxfile>"
    );
    let mut doc = DrawioDocument::parse(input.as_bytes()).expect("parses mixed");
    assert_eq!(
        doc.serialize().unwrap(),
        input,
        "untouched compressed text is byte-exact"
    );
    let first = doc.page(0).unwrap();
    assert_eq!(first.form, regolith_markdown_drawio::PageForm::Compressed);
    assert_eq!(
        first.graph.as_ref().unwrap().cell("a").unwrap().value(),
        "Packed 100% ✓"
    );

    apply_edit(
        &mut doc,
        &Edit::SetLabel {
            page: 0,
            ids: vec!["a".to_string()],
            value: "Changed ✓ 50%".to_string(),
        },
    )
    .expect("edits compressed page");
    let out = doc.serialize().expect("serializes");
    assert!(
        out.contains("compressed=\"false\""),
        "mdxfile attribute preserved: {out}"
    );
    let reparsed = DrawioDocument::parse(out.as_bytes()).expect("reparses");
    assert_eq!(
        reparsed.page(0).unwrap().form,
        regolith_markdown_drawio::PageForm::Compressed
    );
    assert_eq!(
        reparsed
            .page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .value(),
        "Changed ✓ 50%"
    );
    assert_eq!(
        reparsed
            .page(1)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("b")
            .unwrap()
            .value(),
        "Plain"
    );

    // Independent Python raw-DEFLATE + unquote implementation agrees.
    let graph2 = packed_graph("Unicode ✓ % !'()*~");
    let packed2 = codec::encode_page(&graph2).expect("packs");
    assert_eq!(python_decode_page(&packed2), graph2);
    assert_eq!(codec::decode_page(&packed2).unwrap(), graph2);
}

#[test]
fn req_dio_1_embedded_svg_content_round_trips() {
    let inner = r#"<mxfile host="svg"><diagram id="p1" name="P1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="Embedded" vertex="1" parent="1"><mxGeometry x="5" y="6" width="40" height="20" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    let escaped = xml::escape_attr(inner);
    let percent = codec::encode_uri_component(inner);
    let base64 = STANDARD.encode(inner.as_bytes());
    for (index, content) in [escaped.clone(), percent, base64].iter().enumerate() {
        let svg = format!(
            "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" content=\"{content}\"><rect width=\"10\" height=\"10\" fill=\"#ffffff\"/></svg>"
        );
        let doc =
            DrawioDocument::parse(svg.as_bytes()).unwrap_or_else(|e| panic!("case {index}: {e}"));
        assert_eq!(doc.kind(), FileKind::EmbeddedSvg);
        assert_eq!(doc.pages.len(), 1);
        assert_eq!(doc.serialize().unwrap(), svg, "untouched SVG byte-exact");
        assert!(DrawioDocument::is_drawio_svg(svg.as_bytes()));
    }

    let svg = format!(
        "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\" content=\"{escaped}\"><rect width=\"10\" height=\"10\" fill=\"#ffffff\"/></svg>"
    );
    let mut doc = DrawioDocument::parse(svg.as_bytes()).expect("parses");
    apply_edit(
        &mut doc,
        &Edit::SetLabel {
            page: 0,
            ids: vec!["a".to_string()],
            value: "Updated".to_string(),
        },
    )
    .expect("edits");
    let out = doc.serialize().expect("serializes");
    assert!(out.starts_with("<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" viewBox=\"0 0 10 10\" content=\""), "{out}");
    assert!(
        out.contains("<rect width=\"10\" height=\"10\" fill=\"#ffffff\"/>"),
        "visual body preserved: {out}"
    );
    let again = DrawioDocument::parse(out.as_bytes()).expect("still a draw.io SVG");
    assert_eq!(
        again.pages[0]
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .value(),
        "Updated"
    );
}

#[test]
fn req_dio_1_style_compression_defs_are_preserved() {
    let input = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><defs><mxGraphModel><root><mxCell id="d" value="shared"/></root></mxGraphModel></defs><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="s" value="Shared" style="shape=mxgraph.aws4.lambda;fillColor=#ff9900;def(1);unknown=keep;" vertex="1" parent="1"><mxGeometry x="1" y="2" width="30" height="20" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(input.as_bytes()).expect("parses defs");
    assert_eq!(doc.serialize().unwrap(), input);
    apply_edit(
        &mut doc,
        &Edit::SetStyle {
            page: 0,
            ids: vec!["s".to_string()],
            key: "fillColor".to_string(),
            value: Some("#00ff00".to_string()),
        },
    )
    .expect("edits style");
    let out = doc.serialize().expect("serializes");
    assert!(out.contains("<defs><mxGraphModel><root><mxCell id=\"d\" value=\"shared\"/></root></mxGraphModel></defs>"), "{out}");
    assert!(out.contains("shape=mxgraph.aws4.lambda"), "{out}");
    assert!(out.contains("def(1)"), "{out}");
    assert!(out.contains("unknown=keep"), "{out}");
    assert!(out.contains("fillColor=#00ff00"), "{out}");
    let again = DrawioDocument::parse(out.as_bytes()).expect("reparses");
    assert!(again.pages[0].graph.as_ref().unwrap().defs().is_some());
}

#[test]
fn req_dio_1_damaged_hostile_and_oversized_files_are_refused() {
    let must_fail: Vec<Vec<u8>> = vec![
        b"<mxfile><diagram>".to_vec(),
        b"<mxfile><unclosed></mxfile>".to_vec(),
        b"\xff\xfe\x00\x01".to_vec(),
        b"<!DOCTYPE x [<!ENTITY a \"b\">]><mxfile/>".to_vec(),
        b"<mxfile><diagram id=\"a\"/><diagram id=\"a\"/></mxfile>".to_vec(),
        b"<mxfile><diagram id=\"p\"><mxGraphModel><root><mxCell id=\"1\"/><mxCell id=\"1\"/></root></mxGraphModel></diagram></mxfile>".to_vec(),
        b"<mxfile><diagram id=\"p\">%%%% not base64 %%%%</diagram></mxfile>".to_vec(),
        b"<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"not xml or base64\"/>".to_vec(),
    ];
    for input in &must_fail {
        assert!(
            DrawioDocument::parse(input).is_err(),
            "{:?}",
            String::from_utf8_lossy(input)
        );
    }
    // More pages than allowed.
    let mut pages = String::from("<mxfile>");
    for i in 0..300 {
        pages.push_str(&format!("<diagram id=\"p{i}\" name=\"P{i}\"/>"));
    }
    pages.push_str("</mxfile>");
    assert!(matches!(
        DrawioDocument::parse(pages.as_bytes()),
        Err(DrawioError::Limit(_))
    ));

    // More cells than allowed on one page.
    let mut cells = String::from(
        "<mxfile><diagram id=\"p\"><mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/>",
    );
    for i in 0..20_010 {
        cells.push_str(&format!("<mxCell id=\"c{i}\" vertex=\"1\" parent=\"1\"/>"));
    }
    cells.push_str("</root></mxGraphModel></diagram></mxfile>");
    assert!(matches!(
        DrawioDocument::parse(cells.as_bytes()),
        Err(DrawioError::Limit(_))
    ));

    // A decompression bomb: tiny packed input expanding past the 16 MiB page cap.
    let huge = format!(
        "<mxGraphModel><root><!--{}--></root></mxGraphModel>",
        "A".repeat(16 * 1024 * 1024 + 64)
    );
    let bomb = codec::encode_page(&huge).expect("packs the bomb");
    assert!(bomb.len() < 64 * 1024, "the payload is tiny");
    let xml_bomb = format!("<mxfile><diagram id=\"b\">{bomb}</diagram></mxfile>");
    assert!(matches!(
        DrawioDocument::parse(xml_bomb.as_bytes()),
        Err(DrawioError::Limit(_))
    ));

    // Deep nesting.
    let deep = format!(
        "<mxfile>{}{}</mxfile>",
        "<a>".repeat(200),
        "</a>".repeat(200)
    );
    assert!(matches!(
        DrawioDocument::parse(deep.as_bytes()),
        Err(DrawioError::Limit(_))
    ));

    // Bad deflate.
    let bad_deflate = STANDARD.encode(b"not a deflate stream");
    let xml_bad = format!("<mxfile><diagram id=\"b\">{bad_deflate}</diagram></mxfile>");
    assert!(DrawioDocument::parse(xml_bad.as_bytes()).is_err());

    // Hostile inputs never panic.
    let hostile: [&[u8]; 8] = [
        b"",
        b"<",
        b"<mxfile>",
        b"<mxfile><diagram id=\"x\"><mxGraphModel><root><mxCell id=\"1\" x=\"NaN\"/></root></mxGraphModel></diagram></mxfile>",
        b"<svg content=\"&lt;mxfile/&gt;\"></svg>",
        b"<svg content=\"\"><script>x()</script></svg>",
        b"\xef\xbb\xbf<mxfile/>",
        b"<mxGraphModel/>",
    ];
    for input in hostile {
        let _ = DrawioDocument::parse(input);
        let _ = regolith_markdown_drawio::is_drawio_svg(input);
    }
}

#[test]
fn req_dio_2_multipage_layers_groups_hidden_and_zorder_render() {
    let xml_text = r##"<mxfile>
      <diagram id="p1" name="One"><mxGraphModel><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="hiddenLayer" value="Hidden layer" style="visible=0;" parent="0"/>
        <mxCell id="hl" value="on hidden layer" vertex="1" parent="hiddenLayer"><mxGeometry x="0" y="0" width="50" height="30" as="geometry"/></mxCell>
        <mxCell id="folded" vertex="1" parent="1" collapsed="1"><mxGeometry x="0" y="100" width="80" height="50" as="geometry"/></mxCell>
        <mxCell id="kid" value="inside folded" vertex="1" parent="folded"><mxGeometry x="5" y="5" width="20" height="20" as="geometry"/></mxCell>
        <mxCell id="g" value="Group" style="swimlane;" vertex="1" parent="1"><mxGeometry x="100" y="50" width="200" height="100" as="geometry"/></mxCell>
        <mxCell id="child" value="Child" style="ellipse;fillColor=#ffeeaa;" vertex="1" parent="g"><mxGeometry x="10" y="20" width="40" height="30" as="geometry"/></mxCell>
        <mxCell id="behind" value="behind" style="fillColor=#aa0000;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="60" height="40" as="geometry"/></mxCell>
        <mxCell id="front" value="front" style="fillColor=#00aa00;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="60" height="40" as="geometry"/></mxCell>
      </root></mxGraphModel></diagram>
      <diagram id="p2" name="Two"><mxGraphModel><root>
        <mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="other" value="Page two only" vertex="1" parent="1"><mxGeometry x="0" y="0" width="50" height="30" as="geometry"/></mxCell>
      </root></mxGraphModel></diagram>
    </mxfile>"##;
    let doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let first = render_page_svg(&doc, 0).expect("renders page one");
    let second = render_page_svg(&doc, 1).expect("renders page two");
    assert!(!first.contains("on hidden layer"), "{first}");
    assert!(!first.contains("inside folded"), "{first}");
    assert!(first.contains("Child"), "{first}");
    assert!(first.contains("Group"), "{first}");
    assert!(!first.contains("Page two only"));
    assert!(second.contains("Page two only") && !second.contains("Child"));
    // Nested relative coordinates: group at 100,50 + ellipse at 10,20 => 110,70; 40x30 ellipse.
    assert!(
        first.contains("<ellipse cx=\"130\" cy=\"85\" rx=\"20\" ry=\"15\""),
        "{first}"
    );
    // Z-order: front appears after behind in the SVG.
    let behind_at = first.find("#aa0000").expect("behind drawn");
    let front_at = first.find("#00aa00").expect("front drawn");
    assert!(front_at > behind_at, "later cells draw on top");

    // Group resize scales children.
    let mut doc = doc;
    let history = History::new();
    let mut history = history;
    history
        .apply(
            &mut doc,
            &Edit::ResizeCell {
                page: 0,
                id: "g".to_string(),
                x: 100.0,
                y: 50.0,
                width: 400.0,
                height: 200.0,
            },
        )
        .expect("resizes group");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    let child = graph.cell("child").unwrap().geometry();
    assert_eq!(
        (child.x, child.y, child.width, child.height),
        (20.0, 40.0, 80.0, 60.0)
    );
}

#[test]
fn req_dio_2_edge_routers_waypoints_ports_and_labels_render() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="100" width="40" height="40" as="geometry"/></mxCell>
      <mxCell id="ortho" value="ortho" style="edgeStyle=orthogonalEdgeStyle;rounded=1;dashed=1;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="elbow" style="edgeStyle=elbowEdgeStyle;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="entity" style="edgeStyle=entityRelationEdgeStyle;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="segment" style="edgeStyle=segmentEdgeStyle;curved=1;endArrow=open;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="ports" style="exitX=1;exitY=0.25;entryX=0;entryY=0.75;points=[[100,10],[150,110]];" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="way" style="edgeStyle=orthogonalEdgeStyle;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="120" y="20"/><mxPoint x="120" y="140"/></Array></mxGeometry></mxCell>
      <mxCell id="free" value="free" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="80" y="60" as="targetPoint"/></mxGeometry></mxCell>
      <mxCell id="loop" style="edgeStyle=loopEdgeStyle;" edge="1" source="a" target="a" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="unknown" style="edgeStyle=totallyCustomRouter;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="30" y="30"/></Array><mxPoint x="5" y="5" as="sourcePoint"/><mxPoint x="90" y="90" as="targetPoint"/></mxGeometry></mxCell>
      <mxCell id="lab" value="child label" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="ortho"><mxGeometry x="-0.4" y="8" relative="1" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(route_edge(graph, graph.cell("loop").unwrap()).points.len() >= 4);
    let unknown = route_edge(graph, graph.cell("unknown").unwrap());
    assert_eq!(unknown.points, vec![(5.0, 5.0), (30.0, 30.0), (90.0, 90.0)]);
    let way = route_edge(graph, graph.cell("way").unwrap());
    assert!(way.points.contains(&(120.0, 20.0)) && way.points.contains(&(120.0, 140.0)));
    let ports = route_edge(graph, graph.cell("ports").unwrap());
    assert_eq!(ports.points.first(), Some(&(40.0, 10.0)));
    assert!(ports.points.contains(&(100.0, 10.0)));
    assert_eq!(ports.points.last(), Some(&(200.0, 130.0)));
    assert!(route_edge(graph, graph.cell("elbow").unwrap()).points.len() >= 3);
    assert!(
        route_edge(graph, graph.cell("entity").unwrap())
            .points
            .len()
            >= 3
    );
    assert!(
        route_edge(graph, graph.cell("segment").unwrap())
            .points
            .len()
            >= 2
    );
    assert_eq!(
        graph.cell("unknown").unwrap().style().get("edgeStyle"),
        Some("totallyCustomRouter")
    );

    let svg = render_page_svg(&doc, 0).expect("renders");
    assert!(svg.contains("ortho"), "{svg}");
    assert!(svg.contains("child label"), "{svg}");
    assert!(svg.contains("free"), "{svg}");
    assert!(svg.contains("stroke-dasharray"), "{svg}");
    assert!(
        svg.contains("<path"),
        "curved/rounded edges use paths: {svg}"
    );
    assert!(
        svg.contains("<polygon") || svg.contains("stroke-linejoin"),
        "arrow markers present"
    );
    assert!(!svg.contains("<script"));
}

#[test]
fn req_dio_2_html_labels_render_safely_and_keep_their_source() {
    let raw_value = "<b>bold</b> <i>italic</i> <u>under</u> <s>strike</s><br><span style=\"color:#ff0000;font-size:18px\">red</span><p align=\"right\">right</p><ul><li>one</li><li>two</li></ul><table><tr><td>a</td><td>b</td></tr></table><script>evil()</script><img src=\"http://evil/x.png\" onerror=\"x()\"><a href=\"javascript:alert(1)\">safe link</a>";
    let xml_text = format!(
        "<mxfile><diagram id=\"p\" name=\"P\"><mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"{}\" style=\"html=1;fillColor=#ffffff;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"0\" y=\"0\" width=\"320\" height=\"160\" as=\"geometry\"/></mxCell></root></mxGraphModel></diagram></mxfile>",
        xml::escape_attr(raw_value)
    );
    let doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    assert_eq!(
        doc.page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .value(),
        raw_value,
        "raw HTML source is unchanged"
    );
    let svg = render_page_svg(&doc, 0).expect("renders");
    for expected in [
        "font-weight=\"bold\"",
        "font-style=\"italic\"",
        "underline",
        "line-through",
        "#ff0000",
        "font-size=\"18\"",
        "text-anchor=\"end\"",
        "one",
        "two",
        "safe link",
    ] {
        assert!(svg.contains(expected), "missing {expected} in {svg}");
    }
    assert!(!svg.contains("evil"));
    assert!(!svg.contains("javascript:"));
    assert!(!svg.contains("http://evil"));
    assert!(!svg.contains("<script"));
    assert!(!svg.contains("onerror"));

    // Unbalanced/invalid HTML and a huge depth never panic.
    for bad in [
        "<b><i>x",
        "<<<",
        "<table><tr><td>",
        "<font color=\"url(http://x)\">y</font>",
    ] {
        let xml_text = format!(
            "<mxfile><diagram id=\"p\"><mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"{}\" style=\"html=1;\" vertex=\"1\" parent=\"1\"><mxGeometry width=\"10\" height=\"10\" as=\"geometry\"/></mxCell></root></mxGraphModel></diagram></mxfile>",
            xml::escape_attr(bad)
        );
        let doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
        let svg = render_page_svg(&doc, 0).expect("renders tolerant HTML");
        assert!(!svg.contains("<script"));
    }
    let deep = format!("{}x{}", "<b>".repeat(100), "</b>".repeat(100));
    let label = regolith_markdown_drawio::HtmlLabel::parse(&deep);
    assert!(label.plain_lines().join("").contains('x'));
}

#[test]
fn req_dio_2_unknown_shapes_and_external_images_use_safe_fallbacks() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="u" value="Library" style="shape=mxgraph.aws4.lambda;fillColor=#ff9900;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="50" as="geometry"/></mxCell>
      <mxCell id="ext" value="External" style="shape=image;image=https://example.com/a.png;" vertex="1" parent="1"><mxGeometry x="100" y="0" width="80" height="50" as="geometry"/></mxCell>
      <mxCell id="safe" value="Inline" style="shape=image;image=data:image/png;base64,iVBORw0KGgo=;" vertex="1" parent="1"><mxGeometry x="200" y="0" width="80" height="50" as="geometry"/></mxCell>
      <mxCell id="hostile" value="Hostile" style="shape=image;image=data:image/svg+xml;base64,PHN2Zz48c2NyaXB0Png8L3NjcmlwdD48L3N2Zz4=;" vertex="1" parent="1"><mxGeometry x="300" y="0" width="80" height="50" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let render = render_page(&doc, 0).expect("renders");
    assert!(render.unsupported_shapes >= 1, "{:?}", render.warnings);
    assert!(
        render
            .warnings
            .iter()
            .any(|w| w.contains("mxgraph.aws4.lambda"))
    );
    assert!(render.svg.contains("Library"));
    assert!(render.svg.contains("<image"));
    assert!(!render.svg.contains("example.com"));
    assert!(!render.svg.contains("<script"));
    // The unknown shape token is never rewritten.
    let mut doc = doc;
    apply_edit(
        &mut doc,
        &Edit::SetStyle {
            page: 0,
            ids: vec!["u".to_string()],
            key: "fillColor".to_string(),
            value: Some("#123456".to_string()),
        },
    )
    .expect("edits fill");
    let out = doc.serialize().expect("serializes");
    assert!(out.contains("shape=mxgraph.aws4.lambda"), "{out}");
    assert!(out.contains("fillColor=#123456"), "{out}");
    assert_eq!(
        resolve_shape(
            &doc.page(0)
                .unwrap()
                .graph
                .as_ref()
                .unwrap()
                .cell("u")
                .unwrap()
                .style()
        ),
        ShapeKind::Unknown("mxgraph.aws4.lambda".to_string())
    );
}

#[test]
fn req_dio_4_move_resize_and_multi_select_edit_geometry_in_place() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="g" value="G" style="swimlane;" vertex="1" parent="1"><mxGeometry x="100" y="50" width="100" height="80" as="geometry"/></mxCell>
      <mxCell id="child" value="C" style="ellipse;" vertex="1" parent="g"><mxGeometry x="10" y="20" width="30" height="20" as="geometry"/></mxCell>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="30" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="60" y="0" width="40" height="30" as="geometry"/></mxCell>
      <mxCell id="e" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="rot" value="R" style="rounded=1;" vertex="1" parent="1"><mxGeometry x="0" y="200" width="40" height="30" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    // Single move and nudge.
    history
        .apply(
            &mut doc,
            &Edit::MoveCells {
                page: 0,
                ids: vec!["a".into()],
                dx: 10.0,
                dy: 5.0,
            },
        )
        .expect("moves a");
    history
        .apply(
            &mut doc,
            &Edit::MoveCells {
                page: 0,
                ids: vec!["a".into()],
                dx: 1.0,
                dy: 0.0,
            },
        )
        .expect("nudges");
    assert_eq!(history.undo_len(), 2);
    // Multi-select move of both vertices is one step.
    let before_len = history.undo_len();
    history
        .apply(
            &mut doc,
            &Edit::MoveCells {
                page: 0,
                ids: vec!["a".into(), "b".into()],
                dx: 10.0,
                dy: 10.0,
            },
        )
        .expect("moves both");
    assert_eq!(history.undo_len(), before_len + 1);
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("a").unwrap().geometry().x, 21.0);
    assert_eq!(graph.cell("b").unwrap().geometry().x, 70.0);
    // Moving a group moves children with it (child stays parent-relative).
    history
        .apply(
            &mut doc,
            &Edit::MoveCells {
                page: 0,
                ids: vec!["g".into()],
                dx: 20.0,
                dy: 30.0,
            },
        )
        .expect("moves group");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("g").unwrap().geometry().x, 120.0);
    assert_eq!(graph.cell("child").unwrap().geometry().x, 10.0);
    assert_eq!(
        doc.absolute_rect(0, "child").unwrap(),
        Rect::new(130.0, 100.0, 30.0, 20.0)
    );
    // Selection/hit-testing and marquee.
    assert_eq!(
        hit_test(&doc, 0, (135.0, 105.0), 4.0).as_deref(),
        Some("child")
    );
    let selected = select_in_rect(&doc, 0, Rect::new(0.0, 0.0, 200.0, 60.0));
    assert!(selected.contains(&"a".to_string()) && selected.contains(&"b".to_string()));
    let bounds = selection_bounds(&doc, 0, &["a".into(), "b".into()]).expect("bounds");
    assert_eq!((bounds.x, bounds.width), (21.0, 89.0));
    // Rotation/flip keys round trip.
    history
        .apply(
            &mut doc,
            &Edit::SetStyle {
                page: 0,
                ids: vec!["rot".into()],
                key: "rotation".into(),
                value: Some("45".into()),
            },
        )
        .expect("rotates");
    history
        .apply(
            &mut doc,
            &Edit::SetStyle {
                page: 0,
                ids: vec!["rot".into()],
                key: "flipH".into(),
                value: Some("1".into()),
            },
        )
        .expect("flips");
    let style = doc
        .page(0)
        .unwrap()
        .graph
        .as_ref()
        .unwrap()
        .cell("rot")
        .unwrap()
        .style();
    assert_eq!(style.get("rotation"), Some("45"));
    assert_eq!(style.get("flipH"), Some("1"));
    // Invalid geometry is refused without changing the document.
    let before = doc.clone();
    assert!(
        apply_edit(
            &mut doc,
            &Edit::SetCellGeometry {
                page: 0,
                id: "rot".into(),
                x: 0.0,
                y: 0.0,
                width: -5.0,
                height: 10.0
            }
        )
        .is_err()
    );
    assert_eq!(doc.semantic_fingerprint(), before.semantic_fingerprint());
    // Undo whole gesture.
    let len = history.undo_len();
    history.undo(&mut doc).expect("undo rotation");
    assert_eq!(history.undo_len(), len - 1);
}

#[test]
fn req_dio_4_group_and_ungroup_preserve_children_and_edges() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="10" y="20" width="40" height="30" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="100" y="20" width="40" height="30" as="geometry"/></mxCell>
      <mxCell id="e" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="other" value="Other" vertex="1" parent="1"><mxGeometry x="300" y="300" width="20" height="20" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    // Mixed-parent selection is refused.
    let before = doc.semantic_fingerprint();
    assert!(
        apply_edit(
            &mut doc,
            &Edit::Group {
                page: 0,
                ids: vec!["a".into(), "1".into()],
                id: None
            }
        )
        .is_err()
    );
    assert!(
        apply_edit(
            &mut doc,
            &Edit::Group {
                page: 0,
                ids: vec!["1".into()],
                id: None
            }
        )
        .is_err()
    );
    assert_eq!(doc.semantic_fingerprint(), before);

    history
        .apply(
            &mut doc,
            &Edit::Group {
                page: 0,
                ids: vec!["a".into(), "b".into()],
                id: Some("grp".into()),
            },
        )
        .expect("groups");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("a").unwrap().parent(), "grp");
    assert_eq!(graph.cell("b").unwrap().parent(), "grp");
    assert_eq!(graph.cell("e").unwrap().source(), Some("a"));
    assert_eq!(graph.cell("e").unwrap().parent(), "1");
    assert_eq!(graph.cell("grp").unwrap().geometry().x, 10.0);
    // Cycle/target refusal: grouping an ancestor with its child.
    assert!(
        apply_edit(
            &mut doc,
            &Edit::Group {
                page: 0,
                ids: vec!["grp".into(), "a".into()],
                id: None
            }
        )
        .is_err()
    );
    let grouped_xml = doc.serialize().unwrap();
    assert!(grouped_xml.contains("parent=\"grp\""), "{grouped_xml}");
    // Group label is kept as a text label on ungrouping.
    history
        .apply(
            &mut doc,
            &Edit::SetLabel {
                page: 0,
                ids: vec!["grp".into()],
                value: "My group".into(),
            },
        )
        .unwrap();
    history.undo(&mut doc).unwrap(); // undo label edit first
    assert_eq!(
        doc.page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("grp")
            .unwrap()
            .value(),
        ""
    );
    history.undo(&mut doc).unwrap(); // undo grouping
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("a").unwrap().parent(), "1");
    assert_eq!(graph.cell("b").unwrap().parent(), "1");
    assert_eq!(graph.cell("a").unwrap().geometry().x, 10.0);
    assert_eq!(graph.cell("e").unwrap().target(), Some("b"));
    assert!(graph.cell("grp").is_none());
}

#[test]
fn req_dio_4_zorder_and_layer_operations_round_trip() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" value="Layer 1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="20" height="20" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="10" y="0" width="20" height="20" as="geometry"/></mxCell>
      <mxCell id="c" value="C" vertex="1" parent="1"><mxGeometry x="20" y="0" width="20" height="20" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    history
        .apply(
            &mut doc,
            &Edit::Reorder {
                page: 0,
                ids: vec!["a".into()],
                direction: regolith_markdown_drawio::ZDirection::Front,
            },
        )
        .expect("front");
    let order: Vec<String> = doc
        .page(0)
        .unwrap()
        .graph
        .as_ref()
        .unwrap()
        .cells()
        .filter(|c| matches!(c.id(), "a" | "b" | "c"))
        .map(|c| c.id().to_string())
        .collect();
    assert_eq!(order, vec!["b", "c", "a"]);
    history
        .apply(
            &mut doc,
            &Edit::Reorder {
                page: 0,
                ids: vec!["a".into()],
                direction: regolith_markdown_drawio::ZDirection::Backward,
            },
        )
        .expect("backward");
    let order: Vec<String> = doc
        .page(0)
        .unwrap()
        .graph
        .as_ref()
        .unwrap()
        .cells()
        .filter(|c| matches!(c.id(), "a" | "b" | "c"))
        .map(|c| c.id().to_string())
        .collect();
    assert_eq!(order, vec!["b", "a", "c"]);
    // Layers: add, rename, hide, move cells, delete (refuse last).
    history
        .apply(
            &mut doc,
            &Edit::AddLayer {
                page: 0,
                id: Some("layer2".into()),
                name: "Layer 2".into(),
            },
        )
        .expect("adds layer");
    history
        .apply(
            &mut doc,
            &Edit::RenameLayer {
                page: 0,
                layer: "layer2".into(),
                name: "Renamed".into(),
            },
        )
        .expect("renames layer");
    history
        .apply(
            &mut doc,
            &Edit::SetLayerVisible {
                page: 0,
                layer: "layer2".into(),
                visible: false,
            },
        )
        .expect("hides layer");
    history
        .apply(
            &mut doc,
            &Edit::MoveToLayer {
                page: 0,
                ids: vec!["a".into()],
                layer: "layer2".into(),
            },
        )
        .expect("moves cell");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("layer2").unwrap().value(), "Renamed");
    assert!(graph.cell("layer2").unwrap().style().get("visible") == Some("0"));
    assert_eq!(graph.cell("a").unwrap().parent(), "layer2");
    history
        .apply(
            &mut doc,
            &Edit::DeleteLayer {
                page: 0,
                layer: "1".into(),
            },
        )
        .expect("deletes first layer");
    assert!(
        apply_edit(
            &mut doc,
            &Edit::DeleteLayer {
                page: 0,
                layer: "layer2".into()
            }
        )
        .is_err()
    );
    history.undo(&mut doc).unwrap();
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(graph.cell("layer2").is_some());
    assert!(graph.cell("a").is_some());
    assert!(graph.cell("b").is_some());
}

#[test]
fn req_dio_4_page_operations_round_trip() {
    let xml_text = r##"<mxfile pages="1" pageGroups="[group1]"><diagram id="p1" name="One" group="group1" alt="Alt text" viewBox="0 0 100 100"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry width="20" height="20" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    history
        .apply(
            &mut doc,
            &Edit::AddPage {
                id: Some("p2".into()),
                name: Some("Two".into()),
                after: Some(0),
            },
        )
        .expect("adds page");
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[1].id(), "p2");
    history
        .apply(
            &mut doc,
            &Edit::RenamePage {
                page: 1,
                name: "Renamed".into(),
            },
        )
        .expect("renames page");
    assert_eq!(doc.pages[1].id(), "p2", "page id is preserved on rename");
    history
        .apply(
            &mut doc,
            &Edit::DuplicatePage {
                page: 0,
                id: None,
                name: None,
            },
        )
        .expect("duplicates");
    assert_eq!(doc.pages.len(), 3);
    assert_ne!(doc.pages[0].id(), doc.pages[1].id());
    assert_eq!(doc.pages[0].group(), Some("group1"));
    assert_eq!(doc.pages[0].alt(), Some("Alt text"));
    let out = doc.serialize().expect("serializes");
    assert!(out.contains("pages=\"3\""), "{out}");
    assert!(out.contains("pageGroups=\"[group1]\""), "{out}");
    assert!(out.contains("group=\"group1\""), "{out}");
    let again = DrawioDocument::parse(out.as_bytes()).expect("reparses");
    assert_eq!(again.pages.len(), 3);
    // Delete restores by undo; last page refused.
    history
        .apply(&mut doc, &Edit::DeletePage { page: 1 })
        .expect("deletes page");
    assert_eq!(doc.pages.len(), 2);
    history.undo(&mut doc).unwrap();
    assert_eq!(doc.pages.len(), 3);
    assert!(apply_edit(&mut doc, &Edit::DeletePage { page: 0 }).is_ok());
    assert!(apply_edit(&mut doc, &Edit::DeletePage { page: 17 }).is_err());
    while doc.pages.len() > 1 {
        apply_edit(&mut doc, &Edit::DeletePage { page: 1 }).expect("deletes remaining page");
    }
    assert!(
        apply_edit(&mut doc, &Edit::DeletePage { page: 0 }).is_err(),
        "last page cannot be deleted"
    );
}

#[test]
fn req_dio_4_undo_redo_are_per_tab_scoped_bounded_and_noops_take_no_step() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="30" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::with_limits(2, 1024 * 1024);
    for i in 0..5 {
        history
            .apply(
                &mut doc,
                &Edit::MoveCells {
                    page: 0,
                    ids: vec!["a".into()],
                    dx: 1.0,
                    dy: 0.0,
                },
            )
            .expect("moves");
        assert!(history.undo_len() <= 2, "count bounded at iteration {i}");
    }
    assert_eq!(history.undo_len(), 2);
    let x = doc
        .page(0)
        .unwrap()
        .graph
        .as_ref()
        .unwrap()
        .cell("a")
        .unwrap()
        .geometry()
        .x;
    assert_eq!(x, 5.0);
    // No-op edits take no step.
    let len = history.undo_len();
    let result = history
        .apply(
            &mut doc,
            &Edit::SetLabel {
                page: 0,
                ids: vec!["a".into()],
                value: "A".into(),
            },
        )
        .expect("no-op label");
    assert!(!result.changed);
    assert_eq!(history.undo_len(), len);
    let result = history
        .apply(
            &mut doc,
            &Edit::MoveCells {
                page: 0,
                ids: vec!["a".into()],
                dx: 0.0,
                dy: 0.0,
            },
        )
        .expect("zero move");
    assert!(!result.changed);
    assert_eq!(history.undo_len(), len);
    // Undo/redo restore every retained edit.
    history.undo(&mut doc).expect("undo one");
    assert_eq!(
        doc.page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .geometry()
            .x,
        4.0
    );
    history.redo(&mut doc).expect("redo one");
    assert_eq!(
        doc.page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("a")
            .unwrap()
            .geometry()
            .x,
        5.0
    );
    // Byte limit bounds history too.
    let mut history = History::with_limits(100, 32);
    for _ in 0..5 {
        history
            .apply(
                &mut doc,
                &Edit::MoveCells {
                    page: 0,
                    ids: vec!["a".into()],
                    dx: 1.0,
                    dy: 0.0,
                },
            )
            .expect("moves");
    }
    assert!(history.undo_len() <= 1, "byte cap keeps at most one record");
    // A separate tab's history is untouched by this one.
    let mut other = History::new();
    let mut other_doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    other
        .apply(
            &mut other_doc,
            &Edit::SetLabel {
                page: 0,
                ids: vec!["a".into()],
                value: "Other".into(),
            },
        )
        .expect("other edit");
    assert_eq!(other.undo_len(), 1);
    assert!(history.undo(&mut doc).is_some());
    assert_eq!(other.undo_len(), 1, "inactive tab history unchanged");
}

#[test]
fn req_dio_5_add_delete_shapes_and_edges_round_trip() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="30" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    // Every palette shape can be added with a unique id.
    let mut created = Vec::new();
    for (index, shape) in regolith_markdown_drawio::PALETTE.iter().enumerate() {
        let result = history
            .apply(
                &mut doc,
                &Edit::AddVertex {
                    page: 0,
                    id: None,
                    parent: None,
                    style: shape.style.to_string(),
                    value: shape.label.to_string(),
                    rect: Rect::new(index as f64 * 10.0, 0.0, 60.0, 40.0),
                },
            )
            .expect("adds shape");
        assert_eq!(result.created.len(), 1);
        created.push(result.created[0].clone());
    }
    // Connect edge via handle, delete vertex + attached edge, undo restores.
    let edge = history
        .apply(
            &mut doc,
            &Edit::AddEdge {
                page: 0,
                id: Some("e1".into()),
                source: Some("a".into()),
                target: Some(created[0].clone()),
                source_point: None,
                target_point: None,
                parent: None,
                style: String::new(),
                value: "link".into(),
                waypoints: vec![(20.0, 20.0)],
            },
        )
        .expect("adds edge");
    assert_eq!(edge.created, vec!["e1"]);
    assert!(
        apply_edit(
            &mut doc,
            &Edit::AddEdge {
                page: 0,
                id: Some("e2".into()),
                source: None,
                target: None,
                source_point: Some((1.0, 2.0)),
                target_point: Some((30.0, 40.0)),
                parent: None,
                style: String::new(),
                value: String::new(),
                waypoints: Vec::new(),
            }
        )
        .is_ok()
    );
    history
        .apply(
            &mut doc,
            &Edit::ConnectEdge {
                page: 0,
                edge: "e1".into(),
                source: Some("a".into()),
                target: None,
            },
        )
        .expect("disconnects target");
    history
        .apply(
            &mut doc,
            &Edit::ConnectEdge {
                page: 0,
                edge: "e1".into(),
                source: Some("a".into()),
                target: Some(created[0].clone()),
            },
        )
        .expect("reconnects");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(graph.cell("e2").unwrap().geometry().source_point.is_some());
    assert_eq!(
        graph.cell("e1").unwrap().target(),
        Some(created[0].as_str())
    );
    // Deleting a vertex deletes attached edges/labels in one undo step.
    let label = history
        .apply(
            &mut doc,
            &Edit::AddVertex {
                page: 0,
                id: Some("lbl".into()),
                parent: Some("e1".into()),
                style: "edgeLabel;html=1;".into(),
                value: "edge text".into(),
                rect: Rect::new(0.0, 0.0, 20.0, 10.0),
            },
        )
        .expect("adds label cell");
    assert_eq!(label.created, vec!["lbl"]);
    history
        .apply(
            &mut doc,
            &Edit::DeleteCells {
                page: 0,
                ids: vec!["a".into()],
            },
        )
        .expect("deletes a");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(graph.cell("a").is_none());
    assert!(graph.cell("e1").is_none(), "attached edge deleted");
    assert!(graph.cell("lbl").is_none(), "edge label deleted");
    history.undo(&mut doc).expect("undo delete");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(graph.cell("a").is_some() && graph.cell("e1").is_some() && graph.cell("lbl").is_some());
}

#[test]
fn req_dio_5_waypoints_ports_and_clear_waypoints_emit_orthogonal_xml() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="100" width="40" height="40" as="geometry"/></mxCell>
      <mxCell id="e" value="E" style="edgeStyle=orthogonalEdgeStyle;unknownToken=keep;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="0" as="sourcePoint"/><mxPoint x="1" y="1" as="targetPoint"/></mxGeometry></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    history
        .apply(
            &mut doc,
            &Edit::AddWaypoint {
                page: 0,
                edge: "e".into(),
                index: None,
                point: (100.0, 20.0),
            },
        )
        .expect("adds waypoint");
    history
        .apply(
            &mut doc,
            &Edit::AddWaypoint {
                page: 0,
                edge: "e".into(),
                index: Some(0),
                point: (50.0, 20.0),
            },
        )
        .expect("inserts waypoint");
    history
        .apply(
            &mut doc,
            &Edit::SetPort {
                page: 0,
                edge: "e".into(),
                end: EdgeEnd::Source,
                port: Some((1.0, 0.5)),
                offset: Some((4.0, 0.0)),
            },
        )
        .expect("sets port");
    history
        .apply(
            &mut doc,
            &Edit::SetPort {
                page: 0,
                edge: "e".into(),
                end: EdgeEnd::Target,
                port: Some((0.0, 0.5)),
                offset: None,
            },
        )
        .expect("sets entry");
    let out = doc.serialize().expect("serializes");
    assert!(
        out.contains(
            "<Array as=\"points\"><mxPoint x=\"50\" y=\"20\"/><mxPoint x=\"100\" y=\"20\"/></Array>"
        ),
        "{out}"
    );
    assert!(out.contains("exitX=1;exitY=0.5;exitDx=4;exitDy=0"), "{out}");
    assert!(out.contains("entryX=0;entryY=0.5"), "{out}");
    assert!(out.contains("unknownToken=keep"), "{out}");
    assert!(
        out.contains("as=\"sourcePoint\"") && out.contains("as=\"targetPoint\""),
        "unrelated geometry survives: {out}"
    );
    // Routing uses the new path immediately.
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    let route = route_edge(graph, graph.cell("e").unwrap());
    assert_eq!(route.points.first(), Some(&(44.0, 20.0)));
    assert!(route.points.contains(&(50.0, 20.0)) && route.points.contains(&(100.0, 20.0)));
    // Delete waypoint by index.
    history
        .apply(
            &mut doc,
            &Edit::DeleteWaypoint {
                page: 0,
                edge: "e".into(),
                index: 0,
            },
        )
        .expect("deletes waypoint");
    assert!(!doc.serialize().unwrap().contains("x=\"50\" y=\"20\""));
    // Clear removes only waypoint arrays/points and ports can be removed.
    history
        .apply(
            &mut doc,
            &Edit::ClearWaypoints {
                page: 0,
                edge: "e".into(),
            },
        )
        .expect("clears waypoints");
    let out = doc.serialize().unwrap();
    assert!(!out.contains("as=\"points\""), "{out}");
    assert!(out.contains("as=\"sourcePoint\""), "{out}");
    history
        .apply(
            &mut doc,
            &Edit::SetPort {
                page: 0,
                edge: "e".into(),
                end: EdgeEnd::Source,
                port: None,
                offset: None,
            },
        )
        .expect("clears port");
    let out = doc.serialize().unwrap();
    assert!(!out.contains("exitX"), "{out}");
    assert!(!out.contains("exitDx"), "{out}");
    assert!(out.contains("unknownToken=keep"), "{out}");
}

#[test]
fn req_dio_5_edit_labels_styles_and_raw_style_without_losing_unknown_keys() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="a" value="A" style="rounded=1;whiteSpace=wrap;html=1;keepUnknown=yes;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="60" height="40" as="geometry"/></mxCell>
      <mxCell id="b" value="B" style="rounded=1;whiteSpace=wrap;html=1;another=1;" vertex="1" parent="1"><mxGeometry x="100" y="0" width="60" height="40" as="geometry"/></mxCell>
      <UserObject label="&lt;b&gt;HTML&lt;/b&gt;" id="h"><mxCell style="html=1;shape=mxgraph.custom.stencil;fillColor=#fff;" vertex="1" parent="1"><mxGeometry x="200" y="0" width="60" height="40" as="geometry"/></mxCell></UserObject>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let mut history = History::new();
    // Multi-selection property edit is one undo step and changes only that token.
    history
        .apply(
            &mut doc,
            &Edit::SetStyle {
                page: 0,
                ids: vec!["a".into(), "b".into()],
                key: "fillColor".into(),
                value: Some("#abcdef".into()),
            },
        )
        .expect("styles both");
    assert_eq!(history.undo_len(), 1);
    let self_style = doc
        .page(0)
        .unwrap()
        .graph
        .as_ref()
        .unwrap()
        .cell("a")
        .unwrap()
        .style();
    assert!(
        self_style
            .raw()
            .starts_with("rounded=1;whiteSpace=wrap;html=1;keepUnknown=yes;fillColor=#abcdef"),
        "{}",
        self_style.raw()
    );
    // HTML label source edit preserves exact escaping.
    let html = "<b>Edited</b> & more";
    history
        .apply(
            &mut doc,
            &Edit::SetLabel {
                page: 0,
                ids: vec!["h".into()],
                value: html.into(),
            },
        )
        .expect("edits HTML label");
    let out = doc.serialize().expect("serializes");
    assert!(
        out.contains("label=\"&lt;b&gt;Edited&lt;/b&gt; &amp; more\""),
        "{out}"
    );
    let again = DrawioDocument::parse(out.as_bytes()).unwrap();
    assert_eq!(
        again
            .page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("h")
            .unwrap()
            .value(),
        html
    );
    // Raw style text round trips verbatim, and unknown shape token is untouched.
    let raw = "rounded=0; shape=mxgraph.custom.stencil; custom=\"a;b\"; ";
    history
        .apply(
            &mut doc,
            &Edit::SetStyleRaw {
                page: 0,
                ids: vec!["h".into()],
                raw: raw.into(),
            },
        )
        .expect("raw style");
    let out = doc.serialize().expect("serializes");
    let again = DrawioDocument::parse(out.as_bytes()).unwrap();
    assert_eq!(
        again
            .page(0)
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .cell("h")
            .unwrap()
            .style_raw(),
        raw
    );
    // Unknown stencil metadata survives colour and geometry edits.
    history
        .apply(
            &mut doc,
            &Edit::SetStyle {
                page: 0,
                ids: vec!["h".into()],
                key: "fillColor".into(),
                value: Some("#0000ff".into()),
            },
        )
        .expect("colours stencil");
    history
        .apply(
            &mut doc,
            &Edit::SetCellGeometry {
                page: 0,
                id: "h".into(),
                x: 12.5,
                y: 3.25,
                width: 70.0,
                height: 45.5,
            },
        )
        .expect("moves stencil");
    let out = doc.serialize().expect("serializes");
    assert!(out.contains("shape=mxgraph.custom.stencil"), "{out}");
    assert!(out.contains("UserObject"), "{out}");
    assert!(out.contains("id=\"h\""), "{out}");
    assert!(
        out.contains("x=\"12.5\" y=\"3.25\" width=\"70\" height=\"45.5\""),
        "{out}"
    );
    assert!(out.contains("fillColor=#0000ff"), "{out}");
    // Rendering warns without altering the model.
    let warnings = render_page(&doc, 0).unwrap();
    assert!(warnings.unsupported_shapes >= 1);
    assert!(
        doc.serialize()
            .unwrap()
            .contains("shape=mxgraph.custom.stencil")
    );
}

#[test]
fn req_dio_6_round_trip_keeps_unknown_shapes_pages_defs_and_svg_content() {
    // A hand-authored corpus over every format variant.
    let virtual_page = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="v" value="V" style="shape=mxgraph.bpmn.task;def(1);" vertex="1" parent="1"><mxGeometry x="5" y="5" width="50" height="30" as="geometry"/></mxCell></root></mxGraphModel>"##;
    let packed = codec::encode_page(virtual_page).unwrap();
    let corpus = [
        r##"<?xml version="1.0" encoding="UTF-8"?><mxfile host="corpus" pages="2"><diagram id="p1" name="One" custom="x"><mxGraphModel customAttr="y"><defs><thing/></defs><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A &amp; &lt;B&gt;" style="shape=mxgraph.aws4.lambda;fillColor=#fff;unknown=1;" vertex="1" parent="1"><mxGeometry x="1" y="2" width="30" height="40" as="geometry"><mxPoint x="1" y="1" as="extraPoint"/></mxGeometry><!-- cell comment --></mxCell></root></mxGraphModel></diagram><diagram id="p2" name="Two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="b" value="Plain" vertex="1" parent="1"><mxGeometry width="10" height="10" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##.to_string(),
        format!("<mxfile><diagram id=\"c\" name=\"Packed\">{packed}</diagram></mxfile>"),
        r##"<mxGraphModel dx="0"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="s" value="Bare" vertex="1" parent="1"><mxGeometry width="20" height="20" as="geometry"/></mxCell></root></mxGraphModel>"##.to_string(),
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"{}\"><rect width=\"1\" height=\"1\"/></svg>", xml::escape_attr("<mxfile><diagram id=\"e\" name=\"Embedded\"><mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"x\" value=\"X\" vertex=\"1\" parent=\"1\"><mxGeometry width=\"5\" height=\"5\" as=\"geometry\"/></mxCell></root></mxGraphModel></diagram></mxfile>")),
    ];
    for (index, source) in corpus.iter().enumerate() {
        let doc = DrawioDocument::parse(source.as_bytes())
            .unwrap_or_else(|e| panic!("corpus {index}: {e}"));
        let saved = doc.serialize().expect("serializes");
        assert_eq!(
            saved, *source,
            "corpus {index} untouched round trip is byte-exact"
        );
        let reparsed = DrawioDocument::parse(saved.as_bytes()).expect("reparses");
        assert_eq!(doc.semantic_fingerprint(), reparsed.semantic_fingerprint());
    }
    // Editing a page in a corpus document preserves the other page, defs and unknown shape.
    let mut doc = DrawioDocument::parse(corpus[0].as_bytes()).unwrap();
    apply_edit(
        &mut doc,
        &Edit::MoveCells {
            page: 1,
            ids: vec!["b".into()],
            dx: 5.0,
            dy: 6.0,
        },
    )
    .unwrap();
    let saved = doc.serialize().unwrap();
    assert!(saved.contains("shape=mxgraph.aws4.lambda"), "{saved}");
    assert!(saved.contains("fillColor=#fff;unknown=1"), "{saved}");
    assert!(saved.contains("<thing/>"), "{saved}");
    assert!(saved.contains("customAttr=\"y\""), "{saved}");
    assert!(saved.contains("as=\"extraPoint\""), "{saved}");
    assert!(saved.contains("<!-- cell comment -->"), "{saved}");
    assert!(saved.contains("A &amp; &lt;B&gt;"), "{saved}");
    assert!(DrawioDocument::parse(saved.as_bytes()).is_ok());
}

#[test]
fn req_dio_5_group_and_edge_label_hit_testing_and_edge_reattach() {
    let xml_text = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="g" value="Group" style="group;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="200" height="100" as="geometry"/></mxCell>
      <mxCell id="a" value="A" style="ellipse;" vertex="1" parent="g"><mxGeometry x="20" y="20" width="40" height="30" as="geometry"/></mxCell>
      <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="400" y="100" width="60" height="40" as="geometry"/></mxCell>
      <mxCell id="e" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;points=[[1,2]];"><mxGeometry relative="1" as="geometry"/></mxCell>
      <mxCell id="lbl" value="Label" style="edgeLabel;html=1;relative=1;" vertex="1" parent="e"><mxGeometry x="0" y="0" relative="1" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"##;
    let mut doc = DrawioDocument::parse(xml_text.as_bytes()).expect("parses");
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    // The group is hit in its own area, and a child still wins inside the group.
    assert_eq!(hit_test(&doc, 0, (280.0, 180.0), 4.0).as_deref(), Some("g"));
    assert_eq!(hit_test(&doc, 0, (130.0, 135.0), 4.0).as_deref(), Some("a"));
    // An edge-label child cell is hit at its anchor along the route.
    let route = route_edge(graph, graph.cell("e").unwrap());
    let midpoint = regolith_markdown_drawio::routing::point_along(&route.points, 0.5);
    assert_eq!(
        hit_test(&doc, 0, midpoint, 4.0).as_deref(),
        Some("lbl"),
        "edge label at {midpoint:?} on route {:?}",
        route.points
    );
    let selected = select_in_rect(&doc, 0, Rect::new(90.0, 90.0, 220.0, 120.0));
    assert!(selected.contains(&"g".to_string()), "{selected:?}");
    // Writing geometry waypoints supersedes the legacy style points list.
    apply_edit(
        &mut doc,
        &Edit::SetWaypoints {
            page: 0,
            edge: "e".into(),
            points: vec![(280.0, 80.0)],
        },
    )
    .expect("sets waypoints");
    let saved = doc.serialize().unwrap();
    assert!(
        saved.contains("<Array as=\"points\"><mxPoint x=\"280\" y=\"80\"/></Array>"),
        "{saved}"
    );
    assert!(!saved.contains("points=[[1,2]]"), "{saved}");
    // Detach the target to a free point in one undoable step, then reattach it.
    let result = apply_edit(
        &mut doc,
        &Edit::ReattachEdgeEnd {
            page: 0,
            edge: "e".into(),
            end: EdgeEnd::Target,
            target: None,
            point: Some((520.0, 260.0)),
        },
    )
    .expect("detaches target");
    assert!(result.changed);
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    let edge = graph.cell("e").unwrap();
    assert!(edge.target().is_none());
    assert_eq!(edge.geometry().target_point, Some((520.0, 260.0)));
    let result = apply_edit(
        &mut doc,
        &Edit::ReattachEdgeEnd {
            page: 0,
            edge: "e".into(),
            end: EdgeEnd::Target,
            target: Some("b".into()),
            point: None,
        },
    )
    .expect("reattaches target");
    assert!(result.changed);
    let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
    let edge = graph.cell("e").unwrap();
    assert_eq!(edge.target(), Some("b"));
    assert_eq!(edge.geometry().target_point, None);
    // Invalid post-change/no-op and missing-target requests are safe.
    let again = apply_edit(
        &mut doc,
        &Edit::ReattachEdgeEnd {
            page: 0,
            edge: "e".into(),
            end: EdgeEnd::Target,
            target: Some("b".into()),
            point: None,
        },
    )
    .expect("no-op reattach");
    assert!(!again.changed);
    assert!(
        apply_edit(
            &mut doc,
            &Edit::ReattachEdgeEnd {
                page: 0,
                edge: "e".into(),
                end: EdgeEnd::Source,
                target: Some("missing".into()),
                point: None,
            }
        )
        .is_err()
    );
}
