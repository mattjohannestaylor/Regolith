//! Acceptance tests for the `.base` tab/pane state (Bases ticket Slices 2 and 3).
//!
//! These tests exercise the pure `basetab` model and the base crate view models; GPUI rendering and
//! real-window flows are covered by the XTEST suites. Licence: AGPL-3.0-or-later (D102, D369).

use regolith_markdown_app_ui::basetab::{
    BaseEditJournal, BaseExternalState, BaseMode, BaseSavePlan, BaseTab, TableKeyAction,
    apply_property_bool_edit, apply_property_edit, apply_property_removal, base_embed_markdown,
    collision_free_base_name, collision_free_note_name, duplicate_base_name, find_base_file,
    inline_base_fence, is_base_path, kanban_move_note, memory_from_notes,
    new_note_properties_for_view, note_text_with_properties, parse_base_embed,
    parse_frontmatter_properties, result_status,
};
use regolith_markdown_base::{
    CssColor, Direction, EditAction, EvalContext, FilterTarget, GroupOrderValue, ImageFit,
    KanbanMove, ListMarkers, MemoryData, RowHeight, Value, ViewSurface, ViewType, result_tsv,
};
use regolith_markdown_vault_core::VaultPath;

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("valid vault path")
}

fn ctx() -> EvalContext {
    EvalContext::fixed(1_700_000_000_000, 0)
}

fn note_lines(lines: &[&str], body: &str) -> String {
    if lines.is_empty() {
        return body.to_string();
    }
    let mut out = String::from("---\n");
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    out
}

fn notes_data(notes: &[(&str, String)]) -> MemoryData {
    let refs: Vec<(&str, &str)> = notes.iter().map(|(p, s)| (*p, s.as_str())).collect();
    memory_from_notes(7, &refs)
}

const TABLE_BASE: &str = "views:\n  - type: table\n    name: Table\n    order:\n      - file.name\n      - note.status\n      - note.total\n";

// ---- Slice 2: open, edit, save, views --------------------------------------------------------

#[test]
fn req_base_30_open_base_from_tree_and_link() {
    assert!(is_base_path("Board.base"));
    assert!(is_base_path("Archive/Board.BASE"));
    assert!(!is_base_path("Board.base.md"));
    assert!(!is_base_path("Board.md"));

    let source = regolith_markdown_base::new_base_template("View");
    let mut tab = BaseTab::open(vp("Board.base"), &source);
    assert!(!tab.is_dirty());
    assert_eq!(tab.path_str(), Some("Board.base"));
    assert_eq!(tab.mode, BaseMode::Rendered);
    assert_eq!(tab.view_summaries().len(), 1);
    assert_eq!(tab.view_summaries()[0].name, "View");
    assert_eq!(tab.view_summaries()[0].view_type, "table");
    assert!(tab.view_summaries()[0].supported);

    let data = notes_data(&[("a.md", note_lines(&["status: done"], "# A\n"))]);
    let result = tab.evaluate(&data, &ctx());
    assert!(!result.fatal);
    assert_eq!(result.view_name, "View");
    assert_eq!(tab.surface_kind(), Some("table"));

    let files = vec![
        vp("Board.base"),
        vp("Other.base"),
        vp("Note.md"),
        vp("a/Dup.base"),
        vp("b/Dup.base"),
    ];
    assert_eq!(find_base_file(&files, "Board.base"), Some(vp("Board.base")));
    assert_eq!(find_base_file(&files, "board.BASE"), Some(vp("Board.base")));
    assert_eq!(find_base_file(&files, "Other.base"), Some(vp("Other.base")));
    assert_eq!(find_base_file(&files, "Note.md"), None);
    assert_eq!(find_base_file(&files, "a/Dup.base"), Some(vp("a/Dup.base")));
    assert_eq!(find_base_file(&files, "Dup.base"), None, "ambiguous name");

    // Embed parsing and the default template the creation path writes.
    let parsed = parse_base_embed("Board.base#Cards|480x320");
    assert_eq!(parsed.target, "Board.base");
    assert_eq!(parsed.fragment.as_deref(), Some("Cards"));
    assert_eq!(parsed.width, Some(480.0));
    assert_eq!(parsed.height, Some(320.0));
    assert_eq!(base_embed_markdown("Board"), "![[Board.base]]");
    assert_eq!(base_embed_markdown("Board.base"), "![[Board.base]]");
    assert_eq!(inline_base_fence("views: []\n"), "```base\nviews: []\n```");
}

#[test]
fn req_base_31_base_edit_patches_leave_other_bytes_identical() {
    let source = "# leading comment\nviews:\n  # keep this comment\n  - type: table\n    name: Main\n    unknownKey: keep-me\n    order:\n      - file.name\n      - note.status\nunknownTop: true\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.set_view_name(0, "Renamed").unwrap();
    let after_name = tab.source.clone();
    assert_eq!(after_name, source.replace("name: Main", "name: Renamed"));
    assert!(after_name.contains("# leading comment"));
    assert!(after_name.contains("# keep this comment"));
    assert!(after_name.contains("unknownKey: keep-me"));
    assert!(after_name.contains("unknownTop: true"));
    assert!(after_name.contains("    order:\n      - file.name\n      - note.status\n"));

    tab.set_order(0, vec!["note.status".into(), "file.name".into()])
        .unwrap();
    assert!(tab.source.contains("unknownKey: keep-me"));
    assert!(tab.source.contains("unknownTop: true"));
    assert!(tab.source.contains("name: Renamed"));
    assert!(
        tab.source
            .contains("      - note.status\n      - file.name\n")
    );

    tab.set_filter(FilterTarget::Global, Some("note.status == \"done\""))
        .unwrap();
    assert!(tab.source.starts_with("# leading comment\nviews:\n"));
    assert!(tab.source.contains("unknownKey: keep-me"));

    tab.set_limit(0, Some(25)).unwrap();
    assert!(tab.source.contains("unknownTop: true"));
    assert!(tab.source.contains("name: Renamed"));
    assert_eq!(tab.doc().views[0].limit, Some(25));
    assert_eq!(tab.doc().views[0].name, "Renamed");
}

#[test]
fn req_base_32_base_undo_redo_covers_source_and_config_edits() {
    let source = "views:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    assert!(!tab.can_undo());
    assert!(
        tab.apply_edit(&EditAction::SetViewName {
            view: 0,
            name: "Renamed".into(),
        })
        .unwrap()
    );
    let after_config = tab.source.clone();
    assert_ne!(after_config, source);
    assert!(tab.can_undo());
    assert!(!tab.can_redo());

    let source_edit = "views:\n  - type: table\n    name: Renamed\n    order: [note.status]\n";
    assert!(tab.edit_source(source_edit, "source edit"));
    assert!(tab.undo());
    assert_eq!(tab.source, after_config);
    assert!(tab.undo());
    assert_eq!(tab.source, source);
    assert!(!tab.can_undo());
    assert!(!tab.undo(), "undo on empty history is false");

    assert!(tab.redo());
    assert_eq!(tab.source, after_config);
    assert!(tab.redo());
    assert_eq!(tab.source, source_edit);
    assert!(!tab.redo());

    // Editor mirroring records no extra history entry (the editor has its own undo stack).
    let mut mirrored = BaseTab::open(vp("Board.base"), source);
    assert!(mirrored.sync_source_from_editor("views: []\n"));
    assert!(!mirrored.can_undo());
    assert!(mirrored.edit_source("views:\n  - type: table\n    name: X\n", "x"));
    assert!(mirrored.undo());
    assert_eq!(mirrored.source, "views: []\n");

    // A fresh edit clears redo.
    assert!(mirrored.edit_source("views:\n  - type: table\n    name: Z\n", "back"));
    let mut fresh = BaseTab::open(vp("Board.base"), source);
    assert!(fresh.edit_source("views: []\n", "first"));
    assert!(fresh.undo());
    assert!(fresh.can_redo());
    assert!(fresh.edit_source("views:\n  - type: table\n    name: Y\n", "second"));
    assert!(!fresh.can_redo());
}

#[test]
fn req_base_33_base_save_autosave_and_conflict() {
    let source = "views:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let changed = "views:\n  - type: table\n    name: Changed\n    order: [file.name]\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    assert_eq!(
        tab.save_plan(Some(Ok(source.to_string()))),
        BaseSavePlan::Clean
    );
    assert!(tab.edit_source(changed, "edit"));
    assert!(tab.is_dirty());
    assert_eq!(
        tab.save_plan(Some(Ok(source.to_string()))),
        BaseSavePlan::Write(changed.to_string())
    );
    assert!(matches!(
        tab.save_plan(Some(Ok("different\n".to_string()))),
        BaseSavePlan::Conflict(_)
    ));
    assert!(matches!(tab.save_plan(None), BaseSavePlan::Conflict(_)));
    assert!(matches!(
        tab.save_plan(Some(Err("denied".to_string()))),
        BaseSavePlan::Conflict(_)
    ));
    assert!(tab.is_dirty(), "a refused save keeps the tab dirty");

    tab.mark_save_failed("disk full");
    assert!(tab.is_dirty());
    assert_eq!(tab.last_save_failed.as_deref(), Some("disk full"));
    assert!(tab.source == changed);

    tab.mark_saved(changed);
    assert!(!tab.is_dirty());
    assert_eq!(tab.last_save_failed, None);
    assert_eq!(
        tab.save_plan(Some(Ok(changed.to_string()))),
        BaseSavePlan::Clean
    );
    assert_eq!(tab.external_state(Some(changed)), BaseExternalState::Same);
    assert_eq!(tab.external_state(Some(source)), BaseExternalState::Changed);
    assert_eq!(tab.external_state(None), BaseExternalState::Deleted);

    // A clean tab adopts an external change; a dirty tab keeps local edits and reports conflict.
    let external = "views:\n  - type: table\n    name: External\n";
    assert!(tab.apply_external_change(external));
    assert_eq!(tab.source, external);
    assert!(!tab.is_dirty());
    assert!(tab.edit_source("views: []\n", "local"));
    assert!(!tab.apply_external_change("views:\n  - type: table\n    name: Disk\n"));
    assert_eq!(tab.source, "views: []\n");
    assert!(tab.is_dirty());
    assert!(tab.last_save_failed.is_some());

    tab.mark_external_deleted();
    assert!(tab.is_dirty());
    assert!(
        tab.last_save_failed
            .as_deref()
            .unwrap_or("")
            .contains("deleted")
    );

    // New blank bases are dirty, can be bound to a path, and undo back to the saved state.
    let mut blank = BaseTab::new_blank();
    assert!(blank.is_dirty());
    blank.bind_new_path(vp("New.base"));
    assert_eq!(blank.path_str(), Some("New.base"));
    let blank_source = blank.source.clone();
    blank.mark_saved(&blank_source);
    assert!(!blank.is_dirty());
}

#[test]
fn req_base_34_base_invalid_yaml_shows_error_and_keeps_source_editable() {
    let bad = "views:\n  - type: table\n    name: [unclosed\n";
    let mut tab = BaseTab::open(vp("Board.base"), bad);
    assert!(tab.error.as_deref().unwrap_or("").contains("Line"));
    assert_eq!(tab.source, bad);
    assert!(tab.doc().fatal);

    let data = notes_data(&[("a.md", note_lines(&["status: done"], "# A\n"))]);
    let result = tab.evaluate(&data, &ctx());
    assert!(result.fatal);
    assert!(matches!(tab.surface, Some(ViewSurface::Unsupported { .. })));
    assert!(tab.error.is_some());
    assert!(tab.set_view_name(0, "Nope").is_err());
    assert_eq!(tab.source, bad, "a refused config edit keeps the source");

    let fixed = "views:\n  - type: table\n    name: Fixed\n    order: [file.name]\n";
    assert!(tab.edit_source(fixed, "fix yaml"));
    assert!(tab.error.is_none());
    let result = tab.evaluate(&data, &ctx());
    assert!(!result.fatal);
    assert_eq!(result.view_name, "Fixed");
    assert_eq!(tab.surface_kind(), Some("table"));
}

#[test]
fn req_base_35_base_view_switch_and_settings_persist() {
    let mut tab = BaseTab::new_blank();
    assert_eq!(tab.view_summaries().len(), 1);
    assert_eq!(tab.add_view("cards", "Cards").unwrap(), 1);
    assert_eq!(tab.view_summaries().len(), 2);
    assert_eq!(tab.view_summaries()[1].name, "Cards");
    assert!(tab.select_view(0));
    assert!(tab.select_view_by_name("cards"));
    assert_eq!(tab.selected_view, 1);
    assert!(!tab.select_view_by_name("missing"));
    assert!(!tab.select_view(99));

    tab.set_view_name(1, "Gallery").unwrap();
    tab.set_view_type(1, "list").unwrap();
    tab.set_order(1, vec!["file.name".into(), "note.due".into()])
        .unwrap();
    tab.set_list_markers(1, Some(ListMarkers::Numbers)).unwrap();
    tab.set_list_indent(1, Some(true)).unwrap();
    tab.set_list_separator(1, Some(" | ")).unwrap();
    // Layout keys are view-type-specific; exercise each on its own view kind.
    assert_eq!(tab.add_view("cards", "Cards 2").unwrap(), 2);
    tab.set_card_size(2, Some(640.0)).unwrap();
    tab.set_image_property(2, Some("note.cover")).unwrap();
    tab.set_image_fit(2, Some(ImageFit::Contain)).unwrap();
    tab.set_image_aspect_ratio(2, Some(1.5)).unwrap();
    assert_eq!(tab.add_view("kanban", "Board").unwrap(), 3);
    tab.set_column_width(3, Some(333.0)).unwrap();
    tab.set_row_height(0, Some(RowHeight::Tall)).unwrap();
    tab.set_column_size(0, "note.total", Some(222.0)).unwrap();
    tab.set_limit(0, Some(50)).unwrap();
    tab.set_display_name("note.total", Some("Total")).unwrap();

    let doc = tab.doc();
    let view = &doc.views[1];
    assert_eq!(view.name, "Gallery");
    assert_eq!(view.view_type, ViewType::List);
    assert_eq!(
        view.order,
        vec!["file.name".to_string(), "note.due".to_string()]
    );
    assert_eq!(view.layout.markers, Some(ListMarkers::Numbers));
    assert_eq!(view.layout.indent_properties, Some(true));
    assert_eq!(view.layout.separator.as_deref(), Some(" | "));
    assert_eq!(doc.views[0].layout.row_height, Some(RowHeight::Tall));
    assert_eq!(
        doc.views[0].layout.column_size,
        vec![("note.total".to_string(), 222.0)]
    );
    assert_eq!(doc.views[0].limit, Some(50));
    assert_eq!(doc.views[2].layout.card_size, Some(640.0));
    assert_eq!(doc.views[2].layout.image.as_deref(), Some("note.cover"));
    assert_eq!(doc.views[2].layout.image_fit, Some(ImageFit::Contain));
    assert_eq!(doc.views[2].layout.image_aspect_ratio, Some(1.5));
    assert_eq!(doc.views[3].layout.column_width, Some(333.0));
    assert_eq!(doc.property_display_name("note.total"), "Total");

    // The edited YAML reopens to the same settings.
    let reopened = BaseTab::open(vp("Board.base"), &tab.source);
    let reopened_doc = reopened.doc();
    assert_eq!(reopened_doc.views[1].name, "Gallery");
    assert_eq!(
        reopened_doc.views[1].layout.markers,
        Some(ListMarkers::Numbers)
    );
    assert_eq!(reopened_doc.views[2].layout.card_size, Some(640.0));
    assert_eq!(reopened_doc.views[3].layout.column_width, Some(333.0));

    // Render/source toggle and view add/remove/move.
    assert!(tab.set_mode(BaseMode::Source));
    assert_eq!(tab.mode, BaseMode::Source);
    assert!(tab.set_mode(BaseMode::Rendered));
    assert!(!tab.set_mode(BaseMode::Rendered));
    assert_eq!(tab.mode.toggled(), BaseMode::Source);
    assert_eq!(tab.add_view("table", "Third").unwrap(), 4);
    tab.move_view(4, 0).unwrap();
    assert_eq!(tab.view_summaries()[0].name, "Third");
    tab.remove_view(0).unwrap();
    assert_eq!(tab.view_summaries().len(), 4);
}

#[test]
fn req_base_36_base_filter_sort_group_summary_edits() {
    let source = "views:\n  - type: table\n    name: V\n    order:\n      - file.name\n      - note.status\n      - note.num\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.set_filter(FilterTarget::Global, Some("note.status == \"done\""))
        .unwrap();
    assert!(tab.doc().filters.is_some());
    tab.set_filter(FilterTarget::View(0), Some("note.num > 1"))
        .unwrap();
    assert!(tab.doc().views[0].filters.is_some());

    tab.add_filter_row(FilterTarget::Global, "file.ext == \"md\"", None)
        .unwrap();
    assert!(
        tab.doc()
            .filters
            .as_ref()
            .is_some_and(|f| f.leaf_count() == 2)
    );
    tab.set_filter_row(FilterTarget::Global, 1, "file.ext == \"base\"")
        .unwrap();
    assert!(tab.source.contains("base"));
    tab.remove_filter_row(FilterTarget::Global, 0).unwrap();
    assert!(
        tab.doc()
            .filters
            .as_ref()
            .is_some_and(|f| f.leaf_count() == 1)
    );

    tab.set_sort(0, vec!["note.num", "file.name"], Direction::Desc)
        .unwrap();
    let view = tab.selected_view_def().unwrap();
    assert_eq!(view.sort.len(), 2);
    assert_eq!(view.sort[0].property, "note.num");
    assert_eq!(view.sort[0].direction, Direction::Desc);

    tab.set_group_by(0, Some("note.status"), Direction::Asc)
        .unwrap();
    assert_eq!(
        tab.selected_view_def()
            .unwrap()
            .group_by
            .map(|g| g.property),
        Some("note.status".to_string())
    );
    tab.set_group_order(
        0,
        Some(vec![
            GroupOrderValue::String("doing".into()),
            GroupOrderValue::String("done".into()),
        ]),
    )
    .unwrap();
    assert_eq!(
        tab.selected_view_def()
            .unwrap()
            .group_order
            .as_ref()
            .map(|g| g.len()),
        Some(2)
    );
    tab.set_group_by(0, None, Direction::Asc).unwrap();
    assert!(tab.selected_view_def().unwrap().group_by.is_none());

    tab.set_summary(0, "note.num", Some("Sum")).unwrap();
    assert_eq!(tab.selected_view_def().unwrap().summaries.len(), 1);
    tab.set_summary_def("Double", Some("values.length * 2"))
        .unwrap();
    tab.set_formula("total", Some("note.num * 2")).unwrap();
    assert!(tab.doc().summary("Double").is_some());
    assert!(tab.doc().formula("total").is_some());
    tab.set_limit(0, Some(10)).unwrap();
    assert_eq!(tab.selected_view_def().unwrap().limit, Some(10));
    tab.set_summary(0, "note.num", None).unwrap();
    assert!(tab.selected_view_def().unwrap().summaries.is_empty());
}

#[test]
fn req_base_37_base_external_change_and_deleted_file_state() {
    let source = "views:\n  - type: table\n    name: View\n";
    let mut tab = BaseTab::open(vp("Archive/Board.base"), source);
    assert_eq!(tab.external_state(Some(source)), BaseExternalState::Same);
    assert_eq!(tab.external_state(Some("x")), BaseExternalState::Changed);
    assert_eq!(tab.external_state(None), BaseExternalState::Deleted);
    assert!(tab.apply_external_change("views: []\n"));
    assert_eq!(tab.source, "views: []\n");

    assert!(tab.edit_source("views:\n  - type: table\n    name: Local\n", "local"));
    assert!(!tab.apply_external_change("views:\n  - type: table\n    name: Disk\n"));
    assert_eq!(tab.source, "views:\n  - type: table\n    name: Local\n");
    assert!(tab.is_dirty());
    tab.mark_external_deleted();
    assert!(tab.is_dirty());
    assert!(
        tab.last_save_failed
            .as_deref()
            .unwrap_or("")
            .contains("deleted")
    );
    assert!(matches!(tab.save_plan(None), BaseSavePlan::Conflict(_)));

    // Rename, create and duplicate lifecycle helpers.
    tab.sync_path(vp("Archive/Renamed.base"));
    assert_eq!(tab.path_str(), Some("Archive/Renamed.base"));
    let taken = ["Board.base".to_string(), "Board copy.base".to_string()];
    assert_eq!(
        duplicate_base_name("Board.base", |name| taken
            .iter()
            .any(|t| t.as_str() == name)),
        "Board copy 2.base"
    );
    assert_eq!(
        duplicate_base_name("Folder/Board.base", |_| false),
        "Folder/Board copy.base"
    );
    assert_eq!(
        collision_free_base_name("Boards", |_| false),
        "Boards/Untitled.base"
    );
    assert_eq!(
        collision_free_base_name("Boards", |name| name == "Boards/Untitled.base"),
        "Boards/Untitled 2.base"
    );
    assert_eq!(
        collision_free_note_name("Boards", |name| name == "Boards/Untitled.md"),
        "Boards/Untitled 2.md"
    );
    assert_eq!(collision_free_note_name("", |_| false), "Untitled.md");
}

// ---- Slice 3: table, cards/list, kanban, search, export, errors -------------------------------

#[test]
fn req_base_40_table_selection_navigation_and_shortcuts() {
    let mut tab = BaseTab::open(vp("Board.base"), TABLE_BASE);
    let data = notes_data(&[
        ("a.md", note_lines(&["status: todo", "total: 1"], "# A\n")),
        ("b.md", note_lines(&["status: doing", "total: 2"], "# B\n")),
        ("c.md", note_lines(&["status: done", "total: 3"], "# C\n")),
    ]);
    tab.evaluate(&data, &ctx());
    assert_eq!(tab.surface_kind(), Some("table"));

    assert!(tab.select_cell(0, 0));
    assert_eq!(tab.selected_cell, Some((0, 0)));
    assert_eq!(tab.selected_cell_text().as_deref(), Some("a.md"));
    assert_eq!(tab.selected_property().as_deref(), Some("file.name"));
    assert_eq!(tab.selected_row_path().as_deref(), Some("a.md"));
    assert!(tab.move_cell(1, 0));
    assert_eq!(tab.selected_cell, Some((0, 1)));
    assert!(tab.move_cell(0, 1));
    assert_eq!(tab.selected_cell, Some((1, 1)));
    assert!(tab.move_cell(-9, -9));
    assert_eq!(tab.selected_cell, Some((0, 0)));
    assert!(tab.move_cell(99, 99));
    assert_eq!(tab.selected_cell, Some((2, 2)));

    assert_eq!(
        tab.handle_table_key("up", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 2)));
    assert_eq!(
        tab.handle_table_key("left", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 1)));
    assert_eq!(
        tab.handle_table_key("tab", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 2)));
    assert_eq!(
        tab.handle_table_key("tab", false, true),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 1)));
    assert_eq!(
        tab.handle_table_key("home", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 0)));
    assert_eq!(
        tab.handle_table_key("end", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((1, 2)));
    assert_eq!(
        tab.handle_table_key("home", true, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((0, 0)));
    assert_eq!(
        tab.handle_table_key("end", true, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((2, 2)));

    assert_eq!(tab.handle_table_key("c", true, false), TableKeyAction::Copy);
    assert_eq!(
        tab.handle_table_key("v", true, false),
        TableKeyAction::Paste
    );
    assert_eq!(
        tab.handle_table_key("enter", true, false),
        TableKeyAction::OpenRow
    );
    assert_eq!(
        tab.handle_table_key("enter", false, false),
        TableKeyAction::EditCell
    );
    assert_eq!(
        tab.handle_table_key("space", false, false),
        TableKeyAction::None
    );
    assert_eq!(
        tab.handle_table_key("x", false, false),
        TableKeyAction::None
    );
    tab.select_cell(1, 1);
    assert_eq!(
        tab.handle_table_key("down", false, false),
        TableKeyAction::Moved
    );
    assert_eq!(tab.selected_cell, Some((2, 1)));

    let mut cards = BaseTab::open(
        vp("Cards.base"),
        "views:\n  - type: cards\n    name: Cards\n    order: [file.name]\n",
    );
    assert!(!cards.select_cell(0, 0));
    assert_eq!(
        cards.handle_table_key("down", false, false),
        TableKeyAction::None
    );
}

#[test]
fn req_base_41_table_cell_edit_preserves_target_note_bytes() {
    let note_src =
        "---\n# keep me\ntitle: \"A: B\"\nstatus: draft\n---\nBody status: draft stays\n";
    let (next, edit) = apply_property_edit(note_src, "notes/a.md", "status", "done").unwrap();
    assert_eq!(edit.path, "notes/a.md");
    assert_eq!(edit.property, "status");
    assert_eq!(edit.before, "draft");
    assert_eq!(edit.after, "done");
    assert_eq!(&next[..edit.range.start], &note_src[..edit.range.start]);
    assert_eq!(
        &next[edit.range.start + edit.after.len()..],
        &note_src[edit.range.end..]
    );
    assert_eq!(next.replace("status: done", "status: draft"), note_src);
    assert!(next.contains("# keep me"));
    assert!(next.contains("title: \"A: B\""));
    assert!(next.contains("Body status: draft stays"));

    let (added, add_edit) =
        apply_property_edit(note_src, "notes/a.md", "priority", "high").unwrap();
    assert_eq!(add_edit.before, "");
    assert!(added.contains("priority: high\n"));
    assert!(added.contains("status: draft"));
    assert!(added.contains("Body status: draft stays"));

    let (bool_next, bool_edit) =
        apply_property_bool_edit(note_src, "notes/a.md", "done", "true").unwrap();
    assert!(bool_next.contains("done: true\n"));
    let mut journal = BaseEditJournal::new();
    journal.record(bool_edit);
    let (undone, _) = journal.undo(&bool_next).unwrap();
    assert_eq!(undone, note_src);
    let (redone, _) = journal.redo(&undone).unwrap();
    assert_eq!(redone, bool_next);

    // Adding a property to a note with no frontmatter inserts the fence and undo removes it whole.
    let plain = "# Body\n";
    let (with_fm, edit) = apply_property_edit(plain, "notes/b.md", "status", "done").unwrap();
    assert_eq!(with_fm, "---\nstatus: done\n---\n# Body\n");
    let mut journal = BaseEditJournal::new();
    journal.record(edit);
    let (undo, _) = journal.undo(&with_fm).unwrap();
    assert_eq!(undo, plain);
    let (redo, _) = journal.redo(&undo).unwrap();
    assert_eq!(redo, with_fm);

    // Removing a property removes only its line.
    let (removed, _) = apply_property_removal(note_src, "notes/a.md", "status").unwrap();
    assert_eq!(
        removed,
        "---\n# keep me\ntitle: \"A: B\"\n---\nBody status: draft stays\n"
    );

    let mut tab = BaseTab::new(None, "");
    let edited = tab
        .edit_note_property("notes/a.md", note_src, "status", "done")
        .unwrap();
    assert_eq!(edited, next);
    assert_eq!(tab.journal.undo_len(), 1);
    let undone = tab.undo_note_property(&edited).unwrap();
    assert_eq!(undone, note_src);
}

#[test]
fn req_base_42_table_paste_tsv_and_copy() {
    let mut tab = BaseTab::open(vp("Board.base"), TABLE_BASE);
    let data = notes_data(&[
        ("a.md", note_lines(&["status: done", "total: 1"], "# A\n")),
        ("b.md", note_lines(&["status: doing", "total: 2"], "# B\n")),
    ]);
    tab.evaluate(&data, &ctx());
    tab.select_cell(0, 1);
    let row = tab.copy_selected_row_tsv().unwrap();
    assert_eq!(row, "a.md\tdone\t1");

    let table = tab.copy_table_tsv().unwrap();
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with("name\tstatus\ttotal"), "{table:?}");
    assert!(lines[1].starts_with("a.md\tdone\t1"));
    assert!(lines[2].starts_with("b.md\tdoing\t2"));
    let pasted = BaseTab::paste_tsv(&table);
    assert_eq!(pasted.len(), 3);
    assert_eq!(pasted[0][0], lines[0].split('\t').next().unwrap());

    // Quoted tabs, newlines and doubled quotes round-trip.
    let parsed = BaseTab::paste_tsv("a\t\"b\tc\"\n\"line\nbreak\"\t\"say \"\"hi\"\"\"\n");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0], vec!["a".to_string(), "b\tc".to_string()]);
    assert_eq!(
        parsed[1],
        vec!["line\nbreak".to_string(), "say \"hi\"".to_string()]
    );
    assert!(BaseTab::paste_tsv("").is_empty());
    assert_eq!(
        BaseTab::copy_selected_cell_text(&tab).as_deref(),
        tab.selected_cell_text().as_deref()
    );

    // Paste targets start at the selected cell and mark read-only columns.
    tab.select_cell(0, 1);
    let targets = tab.paste_tsv_targets("doing\t7\n");
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].row, 0);
    assert_eq!(targets[0].column, 1);
    assert_eq!(targets[0].path, "a.md");
    assert_eq!(targets[0].property, "note.status");
    assert_eq!(targets[0].value, "doing");
    assert!(targets[0].editable);
    assert_eq!(targets[1].property, "note.total");
    assert_eq!(targets[1].value, "7");
    tab.select_cell(1, 2);
    let targets = tab.paste_tsv_targets("x\ty\nz\tw\n");
    assert_eq!(targets.len(), 1, "out-of-range cells are skipped");
    assert_eq!(targets[0].row, 1);
    assert_eq!(targets[0].column, 2);
    tab.select_cell(0, 0);
    let targets = tab.paste_tsv_targets("x\n");
    assert_eq!(targets.len(), 1);
    assert!(!targets[0].editable, "file.name is read-only");
}

#[test]
fn req_base_43_table_checkbox_toggle_and_readonly_formula_cell() {
    let source = "views:\n  - type: table\n    name: Table\n    order: [file.name, note.done, formula.flag]\nformulas:\n  flag: 'true'\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    let note_a = note_lines(&["done: false"], "# A\n");
    let note_b = note_lines(&["done: true"], "# B\n");
    let data = notes_data(&[("a.md", note_a.clone()), ("b.md", note_b)]);
    tab.evaluate(&data, &ctx());
    let columns = match tab.surface.as_ref().unwrap() {
        ViewSurface::Table(table) => table.columns.clone(),
        other => panic!("expected table, got {other:?}"),
    };
    let done_col = columns.iter().position(|c| c.id == "note.done").unwrap();
    let formula_col = columns.iter().position(|c| c.id == "formula.flag").unwrap();
    let file_col = columns.iter().position(|c| c.id == "file.name").unwrap();

    assert!(tab.select_cell(0, done_col));
    assert!(tab.cell_is_editable(0, done_col));
    assert!(tab.selected_cell_is_checkbox());
    assert!(matches!(
        tab.cell_at(0, done_col).map(|c| &c.value),
        Some(Value::Bool(false))
    ));
    assert_eq!(
        tab.handle_table_key("space", false, false),
        TableKeyAction::ToggleCheckbox
    );
    assert_eq!(
        tab.handle_table_key("enter", false, false),
        TableKeyAction::ToggleCheckbox
    );

    assert!(tab.select_cell(0, formula_col));
    assert!(!tab.cell_is_editable(0, formula_col));
    assert!(!tab.selected_cell_is_checkbox());
    assert_eq!(
        tab.handle_table_key("space", false, false),
        TableKeyAction::None
    );
    assert_eq!(
        tab.handle_table_key("enter", false, false),
        TableKeyAction::EditCell
    );
    assert!(tab.select_cell(0, file_col));
    assert!(!tab.cell_is_editable(0, file_col));

    let toggled = tab
        .toggle_note_checkbox("a.md", &note_a, "done", true)
        .unwrap();
    assert_eq!(toggled, "---\ndone: true\n---\n# A\n");
    assert_eq!(tab.journal.undo_len(), 1);
    let undone = tab.undo_note_property(&toggled).unwrap();
    assert_eq!(undone, note_a);
}

#[test]
fn req_base_44_base_property_edit_undo_redo_journal_conflict_refusal() {
    let note_a = note_lines(&["status: draft"], "# A\n");
    let note_b = note_lines(&["status: todo"], "# B\n");
    let mut tab = BaseTab::new(None, "");
    assert!(tab.undo_note_property(&note_a).is_err());
    assert!(tab.redo_note_property(&note_a).is_err());

    let a1 = tab
        .edit_note_property("notes/a.md", &note_a, "status", "done")
        .unwrap();
    let a2 = tab
        .edit_note_property("notes/a.md", &a1, "status", "blocked")
        .unwrap();
    assert_eq!(tab.journal.undo_len(), 2);
    assert_eq!(tab.journal.redo_len(), 0);
    assert_eq!(tab.journal.last().unwrap().path, "notes/a.md");

    // A note changed outside the journal refuses undo and leaves the journal intact.
    let changed = a2.replace("# A", "# A changed");
    let refused = tab.undo_note_property(&changed).unwrap_err();
    assert!(
        refused.contains("changed") || refused.contains("refused"),
        "{refused}"
    );
    assert_eq!(tab.journal.undo_len(), 2);
    assert_eq!(tab.journal.redo_len(), 0);

    let u1 = tab.undo_note_property(&a2).unwrap();
    assert_eq!(u1, a1);
    let u2 = tab.undo_note_property(&u1).unwrap();
    assert_eq!(u2, note_a);
    assert_eq!(tab.journal.undo_len(), 0);
    assert_eq!(tab.journal.redo_len(), 2);

    let r1 = tab.redo_note_property(&note_a).unwrap();
    assert_eq!(r1, a1);
    let refused_redo = tab.redo_note_property(&changed).unwrap_err();
    assert!(!refused_redo.is_empty());
    assert_eq!(tab.journal.undo_len(), 1);
    assert_eq!(tab.journal.redo_len(), 1);

    // A new edit clears redo; an edit on another note preserves only its own value bytes.
    let b1 = tab
        .edit_note_property("notes/b.md", &note_b, "status", "done")
        .unwrap();
    assert_eq!(b1, note_b.replace("status: todo", "status: done"));
    assert_eq!(tab.journal.redo_len(), 0);
    assert_eq!(tab.journal.undo_len(), 2);
    assert!(tab.edit_note_property("notes/b.md", &b1, "", "x").is_err());
    assert!(apply_property_edit(&note_b, "notes/b.md", "status", "done").is_ok());
    assert_eq!(
        tab.journal.undo_len(),
        2,
        "refused edit adds no journal entry"
    );
}

#[test]
fn req_base_45_cards_image_hex_fit_aspect_size() {
    let source = "views:\n  - type: cards\n    name: Cards\n    order: [file.name, note.image]\n    image: note.image\n    imageFit: contain\n    imageAspectRatio: 2\n    cardSize: 320\n";
    let data = notes_data(&[
        ("a.md", note_lines(&["image: '[[cover.png]]'"], "# A\n")),
        (
            "b.md",
            note_lines(&["image: 'https://example.com/p.png'"], "# B\n"),
        ),
        ("c.md", note_lines(&["image: '#00ff00'"], "# C\n")),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Cards(cards)) = tab.surface.clone() else {
        panic!("expected cards, got {:?}", tab.surface);
    };
    assert_eq!(cards.card_size, 320.0);
    assert_eq!(cards.image_fit, ImageFit::Contain);
    assert_eq!(cards.aspect_ratio, 2.0);
    assert_eq!(cards.cards.len(), 3);
    let card_a = cards.cards.iter().find(|c| c.path == "a.md").unwrap();
    assert_eq!(
        card_a.cover,
        regolith_markdown_base::Cover::LocalImage("cover.png".into())
    );
    let card_b = cards.cards.iter().find(|c| c.path == "b.md").unwrap();
    assert!(matches!(
        card_b.cover,
        regolith_markdown_base::Cover::RemoteImage(_)
    ));
    let card_c = cards.cards.iter().find(|c| c.path == "c.md").unwrap();
    assert!(matches!(
        card_c.cover,
        regolith_markdown_base::Cover::Color(_)
    ));
    assert_eq!(card_c.color, Some(CssColor::Hex(16_711_935)));

    tab.set_card_size(0, Some(2000.0)).unwrap();
    tab.set_image_fit(0, Some(ImageFit::Cover)).unwrap();
    tab.set_image_aspect_ratio(0, Some(1.5)).unwrap();
    tab.set_image_property(0, Some("note.accent")).unwrap();
    let data2 = notes_data(&[("a.md", note_lines(&["accent: '#ff0000'"], "# A\n"))]);
    tab.evaluate(&data2, &ctx());
    let Some(ViewSurface::Cards(cards)) = tab.surface.clone() else {
        panic!("expected cards");
    };
    assert_eq!(cards.card_size, 800.0, "clamped to 50..=800");
    assert_eq!(cards.image_fit, ImageFit::Cover);
    assert_eq!(cards.aspect_ratio, 1.5);
    assert_eq!(cards.cards[0].color, Some(CssColor::Hex(4_278_190_335)));
    tab.set_card_size(0, Some(10.0)).unwrap();
    tab.evaluate(&data2, &ctx());
    let Some(ViewSurface::Cards(cards)) = tab.surface.clone() else {
        panic!("expected cards");
    };
    assert_eq!(cards.card_size, 50.0);
}

#[test]
fn req_base_46_list_markers_indent_separator() {
    let source = "views:\n  - type: list\n    name: List\n    order: [file.name, note.status, note.priority]\n    markers: bullets\n    indentProperties: false\n    separator: ', '\n";
    let data = notes_data(&[
        (
            "a.md",
            note_lines(&["status: done", "priority: high"], "# A\n"),
        ),
        (
            "b.md",
            note_lines(&["status: todo", "priority: low"], "# B\n"),
        ),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::List(list)) = tab.surface.clone() else {
        panic!("expected list, got {:?}", tab.surface);
    };
    assert_eq!(list.markers, ListMarkers::Bullets);
    assert!(!list.indent_properties);
    assert_eq!(list.separator, ", ");
    assert_eq!(list.items.len(), 2);
    assert_eq!(list.items[0].line, "a.md, done, high");
    assert_eq!(list.items[1].line, "b.md, todo, low");

    tab.set_list_markers(0, Some(ListMarkers::Numbers)).unwrap();
    tab.set_list_indent(0, Some(true)).unwrap();
    tab.set_list_separator(0, Some(" | ")).unwrap();
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::List(list)) = tab.surface.clone() else {
        panic!("expected list");
    };
    assert_eq!(list.markers, ListMarkers::Numbers);
    assert!(list.indent_properties);
    assert_eq!(list.separator, " | ");
    assert_eq!(list.items[0].line, "a.md");
    assert_eq!(list.items[0].fields.len(), 2);
    assert_eq!(list.items[0].fields[0].cell.text, "done");

    tab.set_list_markers(0, Some(ListMarkers::None)).unwrap();
    tab.set_list_indent(0, Some(false)).unwrap();
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::List(list)) = tab.surface.clone() else {
        panic!("expected list");
    };
    assert_eq!(list.markers, ListMarkers::None);
    assert!(!list.indent_properties);
    assert_eq!(list.items[0].line, "a.md | done | high");
}

#[test]
fn req_base_47_kanban_group_order_columns_and_drag_property() {
    let source = "views:\n  - type: kanban\n    name: Board\n    order: [file.name, note.status]\n    groupBy:\n      property: note.status\n      direction: asc\n    groupOrder:\n      - todo\n      - doing\n      - done\n      - null\n";
    let note_a = note_lines(&["status: todo"], "# A\n");
    let note_b = note_lines(&["status: doing"], "# B\n");
    let note_c = note_lines(&[], "# C\n");
    let data = notes_data(&[
        ("a.md", note_a.clone()),
        ("b.md", note_b.clone()),
        ("c.md", note_c),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Kanban(kanban)) = tab.surface.clone() else {
        panic!("expected kanban, got {:?}", tab.surface);
    };
    let labels: Vec<&str> = kanban.columns.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["todo", "doing", "done", "None"]);
    assert_eq!(kanban.columns[0].cards.len(), 1);
    assert_eq!(kanban.columns[1].cards.len(), 1);
    assert!(kanban.columns[2].cards.is_empty());
    assert_eq!(kanban.columns[3].cards.len(), 1);
    assert_eq!(kanban.group_by.as_deref(), Some("note.status"));
    assert_eq!(kanban.move_kind, KanbanMove::NoteProperty("status".into()));
    assert!(kanban.move_blocked.is_none());
    assert!(
        kanban
            .columns
            .iter()
            .all(|c| c.movable && c.can_create_note)
    );

    tab.set_group_order(
        0,
        Some(vec![
            GroupOrderValue::String("doing".into()),
            GroupOrderValue::String("todo".into()),
            GroupOrderValue::Null,
        ]),
    )
    .unwrap();
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Kanban(kanban)) = tab.surface.clone() else {
        panic!("expected kanban");
    };
    let labels: Vec<&str> = kanban.columns.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, vec!["doing", "todo", "None"], "done is hidden");

    tab.set_group_order(0, None).unwrap();
    tab.evaluate(&data, &ctx());
    let moved = tab
        .move_kanban_card("note.status", "done", "a.md", &note_a)
        .unwrap();
    assert_eq!(moved, note_a.replace("status: todo", "status: done"));
    assert_eq!(tab.journal.undo_len(), 1);
    assert_eq!(tab.journal.last().unwrap().property, "status");
    let undone = tab.undo_note_property(&moved).unwrap();
    assert_eq!(undone, note_a);

    let cleared = tab
        .move_kanban_card("note.status", "None", "b.md", &note_b)
        .unwrap();
    assert!(!cleared.contains("status:"));
    assert!(cleared.contains("# B"));
    // The undo moved to redo, and the new edit cleared redo before recording itself.
    assert_eq!(tab.journal.undo_len(), 1);
    assert_eq!(tab.journal.redo_len(), 0);
}

#[test]
fn req_base_48_kanban_folder_move_and_note_creation() {
    let source = "views:\n  - type: kanban\n    name: Folders\n    order: [file.name]\n    groupBy:\n      property: file.folder\n      direction: asc\n";
    let data = notes_data(&[
        ("docs/a.md", note_lines(&[], "# A\n")),
        ("inbox/b.md", note_lines(&[], "# B\n")),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Kanban(kanban)) = tab.surface.clone() else {
        panic!("expected kanban, got {:?}", tab.surface);
    };
    assert_eq!(kanban.move_kind, KanbanMove::Folder);
    assert!(kanban.move_blocked.is_none());
    let labels: Vec<&str> = kanban.columns.iter().map(|c| c.label.as_str()).collect();
    assert!(
        labels.contains(&"docs") && labels.contains(&"inbox"),
        "{labels:?}"
    );

    assert_eq!(
        kanban_move_note("file.folder", "archive", "docs/a.md", "x").unwrap(),
        "archive/a.md"
    );
    assert_eq!(
        kanban_move_note("file.folder", "archive", "inbox/b.md", "x").unwrap(),
        "archive/b.md"
    );
    assert_eq!(
        kanban_move_note("file.folder", "None", "inbox/b.md", "x").unwrap(),
        "b.md"
    );
    assert_eq!(
        kanban_move_note("file.folder", "", "inbox/b.md", "x").unwrap(),
        "b.md"
    );
    assert_eq!(
        tab.move_kanban_card("file.folder", "archive", "docs/a.md", "x")
            .unwrap(),
        "archive/a.md"
    );

    let view = tab.selected_view_def().unwrap();
    assert!(new_note_properties_for_view(&view, &[]).is_empty());
    assert_eq!(
        collision_free_note_name("archive", |name| name == "archive/Untitled.md"),
        "archive/Untitled 2.md"
    );
    assert_eq!(
        collision_free_note_name("archive", |name| {
            name == "archive/Untitled.md" || name == "archive/Untitled 2.md"
        }),
        "archive/Untitled 3.md"
    );
}

#[test]
fn req_base_49_kanban_disallowed_groups_refuse_move() {
    let source = "views:\n  - type: kanban\n    name: Formula board\n    order: [file.name]\n    groupBy:\n      property: formula.bucket\n      direction: asc\nformulas:\n  bucket: 'note.status'\n";
    let note_a = note_lines(&["status: todo"], "# A\n");
    let data = notes_data(&[("a.md", note_a.clone())]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Kanban(kanban)) = tab.surface.clone() else {
        panic!("expected kanban, got {:?}", tab.surface);
    };
    assert_eq!(kanban.move_kind, KanbanMove::Disabled);
    assert!(
        kanban
            .move_blocked
            .as_deref()
            .unwrap_or("")
            .contains("formula")
    );
    assert!(
        kanban
            .columns
            .iter()
            .all(|c| !c.movable && !c.can_create_note)
    );

    let refused = tab
        .move_kanban_card("formula.bucket", "done", "a.md", &note_a)
        .unwrap_err();
    assert!(refused.contains("formula"), "{refused}");
    assert_eq!(tab.journal.undo_len(), 0);
    let free_refused = kanban_move_note("formula.bucket", "done", "a.md", &note_a).unwrap_err();
    assert!(free_refused.contains("formula"), "{free_refused}");
    let file_refused = kanban_move_note("file.name", "done", "a.md", &note_a).unwrap_err();
    assert!(
        file_refused.contains("file.name") || file_refused.contains("cannot"),
        "{file_refused}"
    );

    let source_file = "views:\n  - type: kanban\n    name: File board\n    order: [file.name]\n    groupBy:\n      property: file.name\n      direction: asc\n";
    let mut file_tab = BaseTab::open(vp("File.base"), source_file);
    file_tab.evaluate(&data, &ctx());
    let Some(ViewSurface::Kanban(kanban)) = file_tab.surface.clone() else {
        panic!("expected kanban");
    };
    assert_eq!(kanban.move_kind, KanbanMove::Disabled);
    assert!(kanban.move_blocked.is_some());
    assert!(kanban.columns.iter().all(|c| !c.movable));
}

#[test]
fn req_base_50_search_diacritics_and_limit_message() {
    let source =
        "views:\n  - type: table\n    name: V\n    order: [file.name, note.title]\n    limit: 1\n";
    let data = notes_data(&[
        ("a.md", note_lines(&["title: Other"], "# A\n")),
        ("b.md", note_lines(&["title: 'Café Łódź'"], "# B\n")),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    let result = tab.evaluate(&data, &ctx());
    assert_eq!(result.visible_count, 1);
    assert_eq!(result.total_matched, 2);
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 1 of 2")
    );
    assert!(result_status(&result).contains("Showing 1 of 2"));
    assert!(tab.needs_eval_for_version(7) == false);
    assert!(tab.needs_eval_for_version(8));

    assert!(tab.set_search("cafe lodz"));
    assert!(
        tab.result.is_none(),
        "changing search invalidates the cached result"
    );
    let result = tab.evaluate(&data, &ctx());
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].path, "b.md");
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 1 of 1")
    );
    assert!(tab.notice().unwrap_or("").contains("Showing 1 of 1"));

    tab.set_search("CAFÉ");
    let result = tab.evaluate(&data, &ctx());
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].path, "b.md");

    tab.set_search("missing term");
    let result = tab.evaluate(&data, &ctx());
    assert_eq!(result.rows.len(), 0);
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 0 of 0")
    );

    tab.set_search("");
    let result = tab.evaluate(&data, &ctx());
    assert_eq!(result.rows.len(), 1);
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 1 of 2")
    );
    let newer_note = note_lines(&["title: Other"], "# A\n");
    let newer = memory_from_notes(8, &[("a.md", newer_note.as_str())]);
    tab.evaluate(&newer, &ctx());
    assert!(!tab.needs_eval_for_version(8));
}

#[test]
fn req_base_51_copy_clipboard_and_export_csv() {
    let source = "views:\n  - type: table\n    name: Table\n    order: [file.name, note.status, note.note]\n    limit: 1\n";
    let data = notes_data(&[
        (
            "a.md",
            note_lines(&["status: 'done, final'", "note: hello"], "# A\n"),
        ),
        (
            "b.md",
            note_lines(&["status: doing", "note: later"], "# B\n"),
        ),
    ]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    tab.evaluate(&data, &ctx());
    let csv = tab.export_csv().unwrap();
    assert!(csv.contains("name,status,note\r\n"), "{csv:?}");
    assert!(csv.contains("\"done, final\""), "{csv:?}");
    assert!(csv.contains("a.md"), "{csv:?}");
    assert!(!csv.contains("b.md"), "limit applies to export: {csv:?}");

    let tsv = tab.copy_table_tsv().unwrap();
    assert!(tsv.starts_with("name\tstatus\tnote"), "{tsv:?}");
    assert!(tsv.contains("a.md\tdone, final\thello"), "{tsv:?}");
    let expected_tsv = result_tsv(tab.result.as_ref().unwrap(), false);
    assert_eq!(tab.export_tsv().as_deref(), Some(expected_tsv.as_str()));

    tab.select_cell(0, 0);
    assert_eq!(
        tab.copy_selected_row_tsv().as_deref(),
        Some("a.md\tdone, final\thello")
    );
    assert_eq!(tab.copy_selected_cell_text().as_deref(), Some("a.md"));

    let empty = BaseTab::new_blank();
    assert!(empty.export_csv().is_none());
    assert!(empty.copy_table_tsv().is_none());
    assert!(empty.copy_selected_row_tsv().is_none());
}

#[test]
fn req_base_52_unknown_view_and_malformed_view_error_cards() {
    let source = "views:\n  - type: map\n    name: Pins\n    order: [file.name]\n  - type: my-plugin\n    name: Custom\n    order: [file.name]\n    pluginSetting: keep\n";
    let data = notes_data(&[("a.md", note_lines(&["status: done"], "# A\n"))]);
    let mut tab = BaseTab::open(vp("Board.base"), source);
    assert_eq!(tab.view_summaries().len(), 2);
    assert!(!tab.view_summaries()[0].supported);
    assert_eq!(tab.view_summaries()[1].view_type, "my-plugin");
    assert!(!tab.view_summaries()[1].supported);

    let result = tab.evaluate(&data, &ctx());
    assert!(!result.supported);
    assert!(tab.error.is_some());
    let Some(ViewSurface::Unsupported {
        view_type,
        view_name,
        reason,
    }) = tab.surface.clone()
    else {
        panic!("expected unsupported card, got {:?}", tab.surface);
    };
    assert_eq!(view_type, "map");
    assert_eq!(view_name, "Pins");
    assert!(!reason.is_empty());
    assert_eq!(tab.source, source, "unknown view bytes are preserved");

    assert!(tab.select_view(1));
    let result = tab.evaluate(&data, &ctx());
    assert!(!result.supported);
    let Some(ViewSurface::Unsupported {
        view_type,
        view_name,
        ..
    }) = tab.surface.clone()
    else {
        panic!("expected unsupported card");
    };
    assert_eq!(view_type, "my-plugin");
    assert_eq!(view_name, "Custom");
    assert!(tab.source.contains("pluginSetting: keep"));

    let bad = "views:\n  - type: table\n    name: [broken\n";
    let mut broken = BaseTab::open(vp("Broken.base"), bad);
    assert!(broken.error.as_deref().unwrap_or("").contains("Line"));
    let result = broken.evaluate(&data, &ctx());
    assert!(result.fatal);
    assert!(matches!(
        broken.surface,
        Some(ViewSurface::Unsupported { .. })
    ));
    assert_eq!(broken.source, bad);
    assert!(!broken.status.is_empty());
}

#[test]
fn req_base_53_new_note_from_view_and_inference() {
    let source = "views:\n  - type: table\n    name: By status\n    order: [file.name, note.status]\n    groupBy:\n      property: note.status\n      direction: asc\n";
    let mut tab = BaseTab::open(vp("Board.base"), source);
    let view = tab.selected_view_def().unwrap();
    let inferred = new_note_properties_for_view(&view, &[]);
    assert_eq!(inferred.get("status").map(String::as_str), Some(""));
    let explicit =
        new_note_properties_for_view(&view, &[("note.status", "doing"), ("route", "weekly")]);
    assert_eq!(explicit.get("status").map(String::as_str), Some("doing"));
    assert_eq!(explicit.get("route").map(String::as_str), Some("weekly"));

    let text = note_text_with_properties(
        &[("status", "doing"), ("route", "weekly")],
        "# New note\n\n",
    );
    assert_eq!(
        text,
        "---\nstatus: doing\nroute: weekly\n---\n# New note\n\n"
    );
    let parsed = parse_frontmatter_properties(&text);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].0, "status");
    assert_eq!(parsed[1].0, "route");
    assert!(note_text_with_properties(&[("title", "A: B")], "body").contains("title: \"A: B\""));
    assert_eq!(note_text_with_properties(&[], "body"), "body");

    // Formula-grouped and folder-grouped views infer no writable note property.
    let formula_source = "views:\n  - type: kanban\n    name: Board\n    order: [file.name]\n    groupBy:\n      property: formula.bucket\nformulas:\n  bucket: 'note.status'\n";
    let formula_tab = BaseTab::open(vp("Formula.base"), formula_source);
    let formula_view = formula_tab.selected_view_def().unwrap();
    assert!(new_note_properties_for_view(&formula_view, &[]).is_empty());
    let folder_source = "views:\n  - type: kanban\n    name: Folders\n    order: [file.name]\n    groupBy:\n      property: file.folder\n";
    let folder_tab = BaseTab::open(vp("Folders.base"), folder_source);
    let folder_view = folder_tab.selected_view_def().unwrap();
    assert!(new_note_properties_for_view(&folder_view, &[]).is_empty());

    // The inferred note evaluates as a normal vault note.
    let data = notes_data(&[("notes/new.md", text.clone())]);
    let mut check = BaseTab::open(vp("Board.base"), source);
    check.evaluate(&data, &ctx());
    assert_eq!(check.table_rows().len(), 1);
    assert_eq!(check.table_rows()[0].path, "notes/new.md");
    tab.set_group_by(0, None, Direction::Asc).unwrap();
    assert!(tab.selected_view_def().unwrap().group_by.is_none());
}
