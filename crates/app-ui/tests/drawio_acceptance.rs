//! Acceptance tests for the pure draw.io tab state (slice 3 rules).
//! licence: AGPL-3.0-or-later (D102, D369).

use regolith_markdown_app_ui::drawiotab::{
    DrawioCellKind, DrawioGeometryField, DrawioSavePlan, DrawioTab, collision_free_drawio_name,
    minimal_drawio_xml,
};
use regolith_markdown_drawio::{DrawioDocument, EdgeEnd, Edit, Rect};
use regolith_markdown_vault_core::VaultPath;

const FLOW: &str = r##"<mxfile host="test"><diagram id="p1" name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="10" y="20" width="100" height="60" as="geometry"/></mxCell><mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="20" width="100" height="60" as="geometry"/></mxCell><mxCell id="e" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;

fn path(name: &str) -> VaultPath {
    VaultPath::new(name).expect("valid vault path")
}

#[test]
fn req_dio_3_a_drawio_file_opens_as_an_editable_tab_and_saves_back() {
    let mut tab = DrawioTab::from_bytes(path("flow.drawio"), FLOW.as_bytes()).expect("opens");
    assert_eq!(tab.path.as_ref().unwrap().as_str(), "flow.drawio");
    let svg = tab.render_svg().expect("renders page one");
    assert!(
        svg.contains("A") && svg.contains("B") && svg.contains("<polyline"),
        "{svg}"
    );
    assert_eq!(tab.hit_test((50.0, 50.0), 4.0).as_deref(), Some("a"));
    assert_eq!(tab.hit_test((150.0, 50.0), 6.0).as_deref(), Some("e"));
    tab.apply(&Edit::MoveCells {
        page: 0,
        ids: vec!["a".into()],
        dx: 25.0,
        dy: 10.0,
    })
    .expect("moves shape");
    let plan = tab.save_plan(Some(Ok(FLOW.as_bytes().to_vec())));
    let DrawioSavePlan::Write(bytes) = plan else {
        panic!("expected write, got {plan:?}");
    };
    assert!(String::from_utf8_lossy(&bytes).contains("x=\"35\" y=\"30\""));
    tab.mark_saved(&bytes);
    assert!(!tab.is_dirty());
    let reopened = DrawioTab::from_bytes(path("flow.drawio"), &bytes).expect("reopens");
    let graph = reopened.doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("a").unwrap().geometry().x, 35.0);
    assert_eq!(graph.cell("e").unwrap().source(), Some("a"));
}

#[test]
fn req_dio_3_an_embedded_svg_with_content_opens_and_saves_as_svg() {
    let inner = FLOW;
    let content = regolith_markdown_drawio::xml::escape_attr(inner);
    let svg = format!(
        "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" content=\"{content}\"><rect width=\"100\" height=\"100\" fill=\"#fff\"/></svg>"
    );
    for name in ["flow.drawio.svg", "flow.svg"] {
        let mut tab =
            DrawioTab::from_bytes(path(name), svg.as_bytes()).expect("opens embedded svg");
        assert_eq!(
            tab.doc.kind(),
            regolith_markdown_drawio::FileKind::EmbeddedSvg
        );
        assert_eq!(tab.page_count(), 1);
        tab.apply(&Edit::SetLabel {
            page: 0,
            ids: vec!["a".into()],
            value: "Changed".into(),
        })
        .expect("edits label");
        let DrawioSavePlan::Write(bytes) = tab.save_plan(Some(Ok(svg.as_bytes().to_vec()))) else {
            panic!("embedded svg should write back");
        };
        assert_eq!(tab.path.as_ref().unwrap().as_str(), name);
        let saved = String::from_utf8(bytes).expect("UTF-8 SVG");
        assert!(saved.starts_with("<?xml version=\"1.0\"?><svg "), "{saved}");
        assert!(!saved.trim_start().starts_with("<mxfile"));
        assert!(
            saved.contains("<rect width=\"100\" height=\"100\" fill=\"#fff\"/>"),
            "{saved}"
        );
        assert!(regolith_markdown_drawio::is_drawio_svg(saved.as_bytes()));
    }
    // Ordinary SVG bytes are not a draw.io SVG.
    let plain = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\"/></svg>";
    assert!(!regolith_markdown_drawio::is_drawio_svg(plain));
    assert!(DrawioTab::from_bytes(path("plain.svg"), plain).is_err());
}

#[test]
fn req_dio_3_a_conflicting_change_on_disk_is_not_overwritten() {
    let mut tab = DrawioTab::from_bytes(path("flow.drawio"), FLOW.as_bytes()).expect("opens");
    assert_eq!(
        tab.save_plan(Some(Ok(FLOW.as_bytes().to_vec()))),
        DrawioSavePlan::Clean
    );
    tab.apply(&Edit::MoveCells {
        page: 0,
        ids: vec!["a".into()],
        dx: 5.0,
        dy: 0.0,
    })
    .expect("moves");
    let baseline = tab.on_disk.clone().expect("baseline");
    // Equivalent formatting on disk is safe.
    let reformatted = format!(
        "<!-- external formatting -->\n{}",
        String::from_utf8(baseline.clone()).unwrap()
    );
    assert!(matches!(
        tab.save_plan(Some(Ok(reformatted.into_bytes()))),
        DrawioSavePlan::Write(_)
    ));
    // Changed document conflicts and keeps the tab dirty.
    let changed = String::from_utf8(baseline.clone()).unwrap().replace(
        "<root>",
        "<root><mxCell id=\"extra\" value=\"disk\" vertex=\"1\" parent=\"1\"><mxGeometry width=\"5\" height=\"5\" as=\"geometry\"/></mxCell>",
    );
    assert!(matches!(
        tab.save_plan(Some(Ok(changed.into_bytes()))),
        DrawioSavePlan::Conflict(_)
    ));
    // Damaged/unreadable disk conflicts.
    assert!(matches!(
        tab.save_plan(Some(Ok(b"<mxfile><unclosed>".to_vec()))),
        DrawioSavePlan::Conflict(_)
    ));
    assert!(matches!(
        tab.save_plan(Some(Err("permission denied".into()))),
        DrawioSavePlan::Conflict(_)
    ));
    assert!(matches!(tab.save_plan(None), DrawioSavePlan::Conflict(_)));
    assert!(tab.is_dirty());
    // Pathless documents refuse.
    let blank = DrawioTab::new_blank();
    assert_eq!(blank.save_plan(None), DrawioSavePlan::NoFile);
    assert_eq!(
        collision_free_drawio_name(|name| name == "diagram.drawio"),
        "diagram-2.drawio"
    );
}

#[test]
fn req_dio_3_dirty_status_autosave_and_close_follow_the_canvas_rules() {
    let mut tab = DrawioTab::from_bytes(path("flow.drawio"), FLOW.as_bytes()).expect("opens");
    assert!(!tab.is_dirty());
    tab.apply(&Edit::AddVertex {
        page: 0,
        id: Some("new".into()),
        parent: None,
        style: "rounded=1;".into(),
        value: "New".into(),
        rect: Rect::new(5.0, 5.0, 50.0, 30.0),
    })
    .expect("adds");
    assert!(tab.is_dirty());
    let bytes = tab.serialize().expect("serializes");
    tab.mark_saved(&bytes);
    assert!(!tab.is_dirty());
    // A failed save stays dirty and records the failure.
    tab.apply(&Edit::SetLabel {
        page: 0,
        ids: vec!["new".into()],
        value: "Changed".into(),
    })
    .unwrap();
    tab.mark_save_failed("disk full");
    assert!(tab.is_dirty());
    assert_eq!(tab.last_save_failed.as_deref(), Some("disk full"));
    // Undo back to saved clears the dot.
    tab.undo().expect("undo label");
    assert!(!tab.is_dirty(), "undo back to saved clears dirty");
    // Pathless new drawing gets a collision-free name.
    let mut blank = DrawioTab::new_blank();
    let name = collision_free_drawio_name(|n| n == "diagram.drawio");
    blank.bind_new_path(path(&name));
    assert_eq!(blank.path.as_ref().unwrap().as_str(), "diagram-2.drawio");
    let blank_bytes = DrawioDocument::parse(minimal_drawio_xml().as_bytes())
        .unwrap()
        .serialize()
        .unwrap()
        .into_bytes();
    assert!(matches!(
        blank.save_plan(Some(Ok(blank_bytes))),
        DrawioSavePlan::Write(_) | DrawioSavePlan::Clean
    ));
}

#[test]
fn req_dio_3_renaming_the_open_drawio_file_updates_its_tab_path() {
    let mut tab = DrawioTab::from_bytes(path("old/flow.drawio"), FLOW.as_bytes()).expect("opens");
    tab.sync_path(path("new/flow.drawio"));
    assert_eq!(tab.path.as_ref().unwrap().as_str(), "new/flow.drawio");
    tab.apply(&Edit::MoveCells {
        page: 0,
        ids: vec!["a".into()],
        dx: 1.0,
        dy: 2.0,
    })
    .unwrap();
    let DrawioSavePlan::Write(_) = tab.save_plan(Some(Ok(FLOW.as_bytes().to_vec()))) else {
        panic!("should write after path sync");
    };
    // The on-disk baseline still matches the old bytes; only the path changed.
    assert!(tab.is_dirty(), "edits are still dirty before save");
}

const LAYERED: &str = r##"<mxfile><diagram id="p1" name="One"><mxGraphModel><root>
  <mxCell id="0"/><mxCell id="1" value="Layer 1" parent="0"/>
  <mxCell id="layer2" value="Layer 2" parent="0"/>
  <mxCell id="a" value="A" style="rounded=1;fillColor=#ffffff;html=1;" vertex="1" parent="1"><mxGeometry x="10" y="20" width="100" height="60" as="geometry"/></mxCell>
  <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="20" width="100" height="60" as="geometry"/></mxCell>
  <mxCell id="e" value="Edge" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

#[test]
fn req_dio_5_layers_pages_inspector_respond_to_selected_cell() {
    let mut tab = DrawioTab::from_bytes(path("layers.drawio"), LAYERED.as_bytes())
        .expect("opens layered drawing");
    let layers = tab.layers();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].id, "1");
    assert_eq!(layers[0].name, "Layer 1");
    assert!(layers[0].active);
    assert_eq!(tab.active_layer_id().as_deref(), Some("1"));
    assert!(tab.set_active_layer("layer2"));
    assert!(!tab.set_active_layer("missing"));
    assert_eq!(tab.active_layer_id().as_deref(), Some("layer2"));

    // A new shape goes to the active layer; moving the selection follows the layer selector.
    let added = tab
        .apply(&Edit::AddVertex {
            page: 0,
            id: Some("new".into()),
            parent: tab.active_layer_id(),
            style: "ellipse;".into(),
            value: "New".into(),
            rect: Rect::new(20.0, 140.0, 80.0, 40.0),
        })
        .expect("adds shape to active layer");
    assert!(added.changed);
    assert_eq!(tab.layer_of_cell("new").as_deref(), Some("layer2"));
    tab.selection.select_one("a");
    tab.set_active_layer("layer2");
    tab.move_selection_to_active_layer()
        .expect("moves selection to active layer");
    assert_eq!(tab.layer_of_cell("a").as_deref(), Some("layer2"));

    // Layer add/rename/hide/delete all keep the panel and inspector in sync.
    let added_layer = tab.add_layer("Extra").expect("adds layer");
    assert_eq!(added_layer.created.len(), 1);
    let layer_id = added_layer.created[0].clone();
    assert_eq!(tab.active_layer_id().as_deref(), Some(layer_id.as_str()));
    tab.open_layer_name_editor(&layer_id);
    tab.open_editor.as_mut().expect("layer editor").draft = "Renamed".into();
    assert!(tab.commit_editor().expect("renames layer"));
    assert!(tab.layers().iter().any(|layer| layer.name == "Renamed"));
    tab.apply(&Edit::SetLayerVisible {
        page: 0,
        layer: layer_id.clone(),
        visible: false,
    })
    .expect("hides layer");
    assert!(
        tab.layers()
            .iter()
            .find(|layer| layer.id == layer_id)
            .is_some_and(|layer| !layer.visible)
    );
    tab.apply(&Edit::DeleteLayer {
        page: 0,
        layer: layer_id.clone(),
    })
    .expect("deletes layer");
    assert!(tab.layers().iter().all(|layer| layer.id != layer_id));

    // Selecting a shape and an edge populates structured geometry/style/route fields.
    tab.select_at((50.0, 50.0), 4.0, false);
    let inspector = tab.inspector().expect("shape inspector");
    assert_eq!(inspector.id, "a");
    assert_eq!(inspector.kind, DrawioCellKind::Vertex);
    assert_eq!(inspector.layer.as_deref(), Some("layer2"));
    assert_eq!(
        (
            inspector.geometry.x,
            inspector.geometry.y,
            inspector.geometry.width,
            inspector.geometry.height
        ),
        (10.0, 20.0, 100.0, 60.0)
    );
    assert!(inspector.html);
    assert_eq!(inspector.absolute.map(|r| r.x), Some(10.0));
    assert!(inspector.style_raw.contains("fillColor=#ffffff"));

    // Geometry and style property editors commit as undoable edits.
    tab.open_geometry_editor("a", DrawioGeometryField::X);
    tab.open_editor.as_mut().expect("geometry editor").draft = "25".into();
    assert!(tab.commit_editor().expect("moves stored x"));
    assert_eq!(tab.inspect_cell("a").unwrap().geometry.x, 25.0);
    tab.open_geometry_editor("a", DrawioGeometryField::Width);
    tab.open_editor.as_mut().expect("geometry editor").draft = "140".into();
    assert!(tab.commit_editor().expect("resizes width"));
    assert_eq!(tab.inspect_cell("a").unwrap().geometry.width, 140.0);
    tab.open_style_property_editor(vec!["a".into()], "fillColor");
    tab.open_editor.as_mut().expect("style editor").draft = "#123456".into();
    assert!(tab.commit_editor().expect("sets fill"));
    assert!(
        tab.inspect_cell("a")
            .unwrap()
            .style_raw
            .contains("fillColor=#123456")
    );
    tab.open_geometry_editor("a", DrawioGeometryField::Width);
    tab.open_editor.as_mut().expect("geometry editor").draft = "not-a-number".into();
    assert!(tab.commit_editor().is_err());

    // Selecting the edge shows its route, waypoints and connection fields.
    tab.select_at((180.0, 50.0), 4.0, false);
    let edge_inspector = tab.inspector().expect("edge inspector");
    assert_eq!(edge_inspector.kind, DrawioCellKind::Edge);
    assert_eq!(edge_inspector.source.as_deref(), Some("a"));
    assert_eq!(edge_inspector.target.as_deref(), Some("b"));
    assert!(edge_inspector.route.len() >= 2);
    assert_eq!(edge_inspector.layer.as_deref(), Some("1"));
    tab.add_waypoint_page("e", None, (150.0, 90.0))
        .expect("adds waypoint through the tab");
    assert_eq!(tab.edge_waypoints("e"), vec![(150.0, 90.0)]);
    assert_eq!(tab.inspector().unwrap().waypoints, vec![(150.0, 90.0)]);
    tab.apply(&Edit::SetPort {
        page: 0,
        edge: "e".into(),
        end: EdgeEnd::Source,
        port: Some((1.0, 0.5)),
        offset: None,
    })
    .expect("sets port");
    let edge_inspector = tab.inspect_cell("e").unwrap();
    assert_eq!(edge_inspector.exit, Some((1.0, 0.5)));

    // Page duplicate creates a unique page and activates it; pages stay view-switchable.
    let before_pages = tab.page_count();
    let duplicate = tab.duplicate_page().expect("duplicates page");
    assert!(duplicate.changed);
    assert_eq!(tab.page_count(), before_pages + 1);
    assert_eq!(tab.page, 1);
    assert_ne!(tab.doc.pages[0].id(), tab.doc.pages[1].id());
    let page_ids: std::collections::BTreeSet<_> = tab
        .doc
        .pages
        .iter()
        .map(|page| page.id().to_string())
        .collect();
    assert_eq!(page_ids.len(), tab.page_count());
    tab.set_page(0);
    assert_eq!(tab.selection.ids.len(), 0);
}

#[test]
fn req_dio_5_connection_handles_waypoint_drag_and_edge_reattach() {
    let mut tab = DrawioTab::from_bytes(path("connect.drawio"), LAYERED.as_bytes()).expect("opens");
    assert_eq!(tab.vertex_at((250.0, 50.0)).as_deref(), Some("b"));
    tab.selection.select_one("e");
    assert_eq!(tab.selected_edge().as_deref(), Some("e"));
    // Waypoint helpers work in page coordinates and update routing immediately.
    tab.add_waypoint_page("e", None, (150.0, 90.0))
        .expect("adds waypoint");
    assert_eq!(tab.edge_waypoints("e"), vec![(150.0, 90.0)]);
    let route = tab.edge_route("e").expect("edge route");
    assert!(route.contains(&(150.0, 90.0)), "{route:?}");
    tab.set_edge_waypoints_page("e", vec![(160.0, 100.0), (180.0, 100.0)])
        .expect("drags waypoints");
    assert_eq!(
        tab.edge_waypoints("e"),
        vec![(160.0, 100.0), (180.0, 100.0)]
    );
    tab.delete_waypoint("e", 0).expect("deletes waypoint");
    assert_eq!(tab.edge_waypoints("e"), vec![(180.0, 100.0)]);
    tab.clear_waypoints("e").expect("clears waypoints");
    assert!(tab.edge_waypoints("e").is_empty());
    // Detach and reattach endpoints keep the edge and other end intact.
    tab.apply(&Edit::ReattachEdgeEnd {
        page: 0,
        edge: "e".into(),
        end: EdgeEnd::Target,
        target: None,
        point: Some((360.0, 160.0)),
    })
    .expect("detaches target");
    let graph = tab.doc.page(0).unwrap().graph.as_ref().unwrap();
    assert!(graph.cell("e").unwrap().target().is_none());
    assert_eq!(
        graph.cell("e").unwrap().geometry().target_point,
        Some((360.0, 160.0))
    );
    assert_eq!(graph.cell("e").unwrap().source(), Some("a"));
    tab.apply(&Edit::ReattachEdgeEnd {
        page: 0,
        edge: "e".into(),
        end: EdgeEnd::Source,
        target: Some("b".into()),
        point: None,
    })
    .expect("reattaches source");
    let graph = tab.doc.page(0).unwrap().graph.as_ref().unwrap();
    assert_eq!(graph.cell("e").unwrap().source(), Some("b"));
    assert_eq!(graph.cell("e").unwrap().geometry().source_point, None);
}

#[test]
fn req_dio_6_embedded_and_raw_files_export_svg_and_png_from_the_active_page() {
    let raw = r##"<mxfile><diagram id="p1" name="One"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="First page" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram id="p2" name="Two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="b" value="Second page" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;
    let mut tab = DrawioTab::from_bytes(path("pages.drawio"), raw.as_bytes()).expect("opens");
    let first_svg = tab.render_svg().expect("renders page one");
    assert!(first_svg.contains("First page") && !first_svg.contains("Second page"));
    tab.set_page(1);
    let second_svg = tab.render_svg().expect("renders active page");
    assert!(second_svg.contains("Second page") && !second_svg.contains("First page"));
    let png = tab.render_png(160, 90).expect("renders active page PNG");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(
        !tab.is_dirty(),
        "export and page switching do not dirty the document"
    );

    let content = regolith_markdown_drawio::xml::escape_attr(raw);
    let svg = format!(
        "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" content=\"{content}\"><rect width=\"100\" height=\"100\" fill=\"#fff\"/></svg>"
    );
    let mut embedded =
        DrawioTab::from_bytes(path("pages.svg"), svg.as_bytes()).expect("opens embedded svg");
    embedded.set_page(1);
    let embedded_svg = embedded.render_svg().expect("renders embedded active page");
    assert!(embedded_svg.contains("Second page"));
    let embedded_png = embedded.render_png(160, 90).expect("embedded PNG");
    assert!(embedded_png.starts_with(b"\x89PNG\r\n\x1a\n"));
}
