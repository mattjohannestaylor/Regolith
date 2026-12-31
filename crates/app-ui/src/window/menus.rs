//! The menu bar, its dropdown and the PDF tool dropdown.
//!
//! `menu_definitions` is the one table of ids, labels and actions (D244); the bar, the dropdown,
//! the palette and the registry all read it, so a row cannot drift from its command.

use super::*;

use regolith_markdown_diagram_view::canvas::BackgroundStyle;

/// How long the pointer may be off a menu (or its submenu) before the tick closes it (D357).
const MENU_HOVER_CLOSE_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

/// One part of the menu area whose hover state the D357 deadlines read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuHoverZone {
    Bar,
    Dropdown,
    Submenu,
}

/// One generated Insert row (MENU-3): the toolbar button's own id and a handler that runs it through
/// the window's one format path, so a menu row and its button cannot drift (D244).
macro_rules! insert_row {
    ($id:literal) => {
        ($id, {
            fn run(this: &mut RootView, _window: &mut Window, cx: &mut Context<RootView>) {
                this.run_format_button($id, cx);
            }
            run as MenuAction
        })
    };
}

macro_rules! insert_rows {
    ($($id:literal),* $(,)?) => {
        &[$(insert_row!($id)),*]
    };
}

/// The format menus (MENU-2). Every row calls the same window method as the toolbar button or the
/// key binding; the ids of the rows (`menu.canvas_*`, `diagram.menu_*`) are kept so the palette,
/// the log lines and the existing tests survive the move to their own top-level menus right of
/// Graph. Each format starts with its Open and New rows; the legacy `diagram.menu_*` editor row
/// stays below them. The graph rows have their own top-level menu (MENU-2 item 7) and live in
/// `menu_definitions` with their ids unchanged.
static VIEW_PDF: &[MenuRow] = &[
    // MENU-2 item 1 (owner, A1 + B3): a filtered list of the PDFs already in the vault. Files
    // outside the vault stay out; the tree is the way in for those.
    ("menu.pdf_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("pdf"), w, c)
    }),
    ("menu.pdf_new", |t, w, c| t.new_pdf_file(w, c)),
    ("menu.find_pdf", |t, w, c| t.pdf_toggle_find(w, c)),
    ("menu.pdf_page_prev", |t, _, c| t.pdf_page_step(false, c)),
    ("menu.pdf_page_next", |t, _, c| t.pdf_page_step(true, c)),
    ("menu.pdf_zoom_in", |t, _, c| t.pdf_zoom_in(c)),
    ("menu.pdf_zoom_out", |t, _, c| t.pdf_zoom_out(c)),
    ("menu.pdf_fit_width", |t, _, c| t.pdf_fit_width(c)),
    ("menu.pdf_fit_page", |t, _, c| t.pdf_fit_page(c)),
    ("menu.pdf_outline", |t, _, c| {
        t.log.event("pdf", "outline toggled");
        t.toggle_pdf_outline(c)
    }),
    ("menu.pdf_highlight", |t, _, c| t.add_pdf_highlight(c)),
    ("menu.pdf_rotate_page", |t, _, c| t.rotate_pdf_page(c)),
    ("menu.pdf_save_copy", |t, _, c| t.save_pdf_copy(c)),
    ("menu.pdf_close", |t, w, c| t.pdf_close_tab(w, c)),
];

static VIEW_MERMAID: &[MenuRow] = &[
    ("menu.mermaid_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("mermaid,mmd"), w, c)
    }),
    ("menu.mermaid_new", |t, w, c| t.new_mermaid_file(w, c)),
    ("diagram.menu_mermaid", |t, w, c| {
        t.open_diagram_tab(DiagramDoc::Mermaid, String::new(), None, w, c)
    }),
    // MENU-2 item 3: the Mermaid toolbar's own actions, so a row and its button cannot drift.
    // Apply source and Rename stay toolbar-only: they act on a text box that must already be open.
    ("menu.mermaid_add_node", |t, _, c| t.diagram_add_node(c)),
    ("menu.mermaid_add_edge", |t, _, c| t.diagram_add_edge(c)),
    ("menu.mermaid_delete_node", |t, _, c| {
        t.diagram_delete_node(c)
    }),
    ("menu.mermaid_direction", |t, _, c| {
        t.diagram_set_direction(regolith_markdown_mermaid_editor::Direction::LeftRight, c)
    }),
    ("menu.mermaid_source", |t, w, c| {
        t.diagram_open_source_input(w, c)
    }),
    ("menu.mermaid_properties", |t, w, c| {
        t.diagram_open_property_input(w, c)
    }),
    ("menu.mermaid_export_svg", |t, _, c| {
        t.diagram_export_for(TabView::MermaidEditor, false, c)
    }),
    ("menu.mermaid_export_png", |t, _, c| {
        t.diagram_export_for(TabView::MermaidEditor, true, c)
    }),
    ("menu.mermaid_close", |t, w, c| {
        t.diagram_close_tab(TabView::MermaidEditor, w, c)
    }),
];

static VIEW_EXCALIDRAW: &[MenuRow] = &[
    ("menu.excalidraw_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("excalidraw"), w, c)
    }),
    ("menu.excalidraw_new", |t, w, c| t.new_excalidraw_file(w, c)),
    ("diagram.menu_excalidraw", |t, w, c| {
        t.open_diagram_tab(
            DiagramDoc::Excalidraw,
            example_excalidraw_scene(t.palette),
            None,
            w,
            c,
        )
    }),
    ("menu.excalidraw_export_svg", |t, _, c| {
        t.diagram_export_for(TabView::Excalidraw, false, c)
    }),
    ("menu.excalidraw_export_png", |t, _, c| {
        t.diagram_export_for(TabView::Excalidraw, true, c)
    }),
    ("menu.excalidraw_save_scene", |t, _, c| {
        t.diagram_save_scene_for(TabView::Excalidraw, c)
    }),
    ("menu.excalidraw_close", |t, w, c| {
        t.diagram_close_tab(TabView::Excalidraw, w, c)
    }),
];

static VIEW_DRAWIO: &[MenuRow] = &[
    ("menu.drawio_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("drawio"), w, c)
    }),
    ("menu.drawio_new", |t, w, c| t.new_drawio_file(w, c)),
    ("diagram.menu_drawio", |t, w, c| t.open_drawio_example(w, c)),
    ("menu.drawio_export_svg", |t, _, c| {
        t.drawio_export_for(TabView::Drawio, false, c)
    }),
    ("menu.drawio_export_png", |t, _, c| {
        t.drawio_export_for(TabView::Drawio, true, c)
    }),
    ("menu.drawio_close", |t, w, c| {
        t.diagram_close_tab(TabView::Drawio, w, c)
    }),
];

/// Grouped by what a row does: put something on the board, change the chosen cards, the chosen group's picture,
/// then the view and the file. Every leaf below the opener is in `menu_leaf_surface`'s canvas guard, and every
/// handler guards itself again, so the palette refuses on another surface just as the greyed row does.
static VIEW_CANVAS: &[MenuRow] = &[
    ("menu.canvas_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("canvas"), w, c)
    }),
    ("menu.canvas_new", |t, w, c| t.new_canvas_file(w, c)),
    ("menu.canvas_add", |t, _, c| t.canvas_add_card(c)),
    ("menu.canvas_add_file", |t, w, c| {
        t.canvas_add_file_card(w, c)
    }),
    ("menu.canvas_link_card", |t, w, c| {
        t.canvas_open_link_prompt(w, c)
    }),
    ("menu.canvas_add_group", |t, _, c| t.canvas_add_group(c)),
    ("menu.canvas_link", |t, _, c| t.canvas_link(c)),
    ("menu.canvas_node_colour", |t, w, c| {
        t.canvas_set_node_colour(w, c)
    }),
    ("menu.canvas_bring_to_front", |t, _, c| {
        t.canvas_bring_to_front(c)
    }),
    ("menu.canvas_send_to_back", |t, _, c| {
        t.canvas_send_to_back(c)
    }),
    ("menu.canvas_delete", |t, _, c| t.canvas_delete_card(c)),
    ("menu.canvas_group_background", |t, w, c| {
        t.canvas_set_group_background(w, c)
    }),
    ("menu.canvas_group_background_cover", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Cover, c)
    }),
    ("menu.canvas_group_background_ratio", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Ratio, c)
    }),
    ("menu.canvas_group_background_repeat", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Repeat, c)
    }),
    ("menu.canvas_group_background_clear", |t, _, c| {
        t.canvas_clear_group_background(c)
    }),
    ("menu.canvas_zoom_in", |t, _, c| t.canvas_zoom_in(c)),
    ("menu.canvas_zoom_out", |t, _, c| t.canvas_zoom_out(c)),
    ("menu.canvas_zoom_fit", |t, _, c| t.canvas_zoom_fit(c)),
    ("menu.canvas_export_png", |t, _, c| t.canvas_export_png(c)),
    ("menu.canvas_close", |t, w, c| t.canvas_close_tab(w, c)),
];

/// The Bases menu. Open, New and Insert work from every tab; every row that acts on the Base in
/// front is guarded on `TabView::Base` in `menu_leaf_surface` and again in its handler through
/// `surface_ready`, so the greyed row, the palette and the action agree. Every row calls the same
/// method as the Base toolbar button.
static BASE_ROWS: &[MenuRow] = &[
    ("menu.base_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("base"), w, c)
    }),
    ("menu.base_new", |t, w, c| t.base_create(w, c)),
    ("menu.base_insert", |t, _, c| t.base_insert(c)),
    ("menu.base_save", |t, _, c| {
        if t.surface_ready(TabView::Base, "save base") {
            t.save_base(c);
        }
    }),
    ("menu.base_mode", |t, _, c| {
        if t.surface_ready(TabView::Base, "toggle base mode") {
            t.base_toggle_mode(c);
        }
    }),
    ("menu.base_search", |t, w, c| {
        if t.surface_ready(TabView::Base, "search base") {
            t.base_toggle_search(w, c);
        }
    }),
    ("menu.base_filter", |t, _, c| {
        if t.surface_ready(TabView::Base, "filter base") {
            t.base_toggle_filter(c);
        }
    }),
    ("menu.base_sort", |t, _, c| {
        if t.surface_ready(TabView::Base, "sort base") {
            t.base_toggle_sort(c);
        }
    }),
    ("menu.base_group", |t, _, c| {
        if t.surface_ready(TabView::Base, "group base") {
            t.base_toggle_group(c);
        }
    }),
    ("menu.base_summary", |t, _, c| {
        if t.surface_ready(TabView::Base, "summarize base") {
            t.base_toggle_summary(c);
        }
    }),
    ("menu.base_view_type", |t, _, c| {
        if t.surface_ready(TabView::Base, "cycle base view type") {
            t.base_cycle_view_type(c);
        }
    }),
    ("menu.base_add_view", |t, _, c| {
        if t.surface_ready(TabView::Base, "add base view") {
            t.base_add_view("table", c);
        }
    }),
    ("menu.base_row_height", |t, _, c| {
        if t.surface_ready(TabView::Base, "change base row height") {
            t.base_toggle_row_height(c);
        }
    }),
    ("menu.base_markers", |t, _, c| {
        if t.surface_ready(TabView::Base, "change base markers") {
            t.base_toggle_markers(c);
        }
    }),
    ("menu.base_image_fit", |t, _, c| {
        if t.surface_ready(TabView::Base, "change base image fit") {
            t.base_toggle_image_fit(c);
        }
    }),
    ("menu.base_copy", |t, _, c| {
        if t.surface_ready(TabView::Base, "copy base table") {
            t.base_copy_table(c);
        }
    }),
    ("menu.base_export_csv", |t, _, c| {
        if t.surface_ready(TabView::Base, "export base CSV") {
            t.base_export_csv(c);
        }
    }),
    ("menu.base_new_note", |t, w, c| {
        if t.surface_ready(TabView::Base, "new note from base") {
            t.base_new_note(w, c);
        }
    }),
    ("menu.base_edit_cell", |t, w, c| {
        if t.surface_ready(TabView::Base, "edit base cell") {
            t.base_begin_cell_edit(w, c);
        }
    }),
    ("menu.base_toggle_checkbox", |t, _, c| {
        if t.surface_ready(TabView::Base, "toggle base checkbox") {
            t.base_toggle_selected_checkbox(c);
        }
    }),
    ("menu.base_move_card", |t, _, c| {
        if t.surface_ready(TabView::Base, "move base card") {
            t.base_kanban_move_to(None, c);
        }
    }),
    ("menu.base_close", |t, w, c| t.base_close_tab(w, c)),
];
/// The Insert text-block submenus: the formatting toolbar's remaining groups, in
/// `FORMAT_BUTTONS` order. Every leaf is a button id, so the label, the hover tip and the handler
/// are the toolbar's own. Undo/redo stay in Edit and the text-formatting controls on row 1, not
/// here. The filetype, image and date submenus sit beside these groups.
static INSERT_HEADINGS: &[MenuRow] = insert_rows!(
    "format.paragraph",
    "format.h1",
    "format.h2",
    "format.h3",
    "format.h4",
    "format.h5",
    "format.h6",
);
static INSERT_LISTS: &[MenuRow] = insert_rows!(
    "format.bullet",
    "format.numbered",
    "format.task",
    "format.quote",
    "format.callout",
    "format.indent",
    "format.outdent",
);
static INSERT_BLOCKS: &[MenuRow] = insert_rows!(
    "format.fence",
    "format.math_block",
    "format.divider",
    "format.table",
    "format.convert_table",
    "block.chart",
    "block.query",
    "block.svg",
    "block.html",
    "format.formula",
);
static INSERT_TABLE: &[MenuRow] = insert_rows!(
    "format.table_row_above",
    "format.table_row_below",
    "format.table_col_left",
    "format.table_col_right",
    "format.table_delete_row",
    "format.table_delete_col",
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
);
/// Insert → Dates: the current date in the app's ISO forms, Day `YYYY-MM-DD`, Month `YYYY-MM`
/// and Year `YYYY`.
static INSERT_DATES: &[MenuRow] =
    insert_rows!("insert.date_day", "insert.date_month", "insert.date_year",);
/// Insert → Image: an existing vault image embedded at the caret, and the toolbar's Markdown
/// Image command.
static INSERT_IMAGE: &[MenuRow] = insert_rows!("insert.image", "format.image");
/// Insert → PDF: create a blank PDF in the vault and embed it, or embed an existing PDF.
static INSERT_PDF: &[MenuRow] = insert_rows!("insert.new_pdf", "insert.pdf");
/// Insert → Mermaid: inline starter fence, or an existing `.mermaid`/`.mmd` file.
static INSERT_MERMAID: &[MenuRow] = insert_rows!("insert.mermaid", "insert.existing_mermaid");
/// Insert → draw.io: inline starter fence, or an existing `.drawio` file.
static INSERT_DRAWIO: &[MenuRow] = insert_rows!("insert.drawio", "insert.existing_drawio");
/// Insert → Excalidraw: inline starter fence, or an existing `.excalidraw` scene.
static INSERT_EXCALIDRAW: &[MenuRow] =
    insert_rows!("insert.excalidraw", "insert.existing_excalidraw");
/// Insert → Canvas: create a blank board and embed it, or embed an existing `.canvas` file.
static INSERT_CANVAS: &[MenuRow] = insert_rows!("insert.new_canvas", "insert.canvas");

impl RootView {
    /// The single definition of every top-level menu. Both the bar and its dropdown use this, so they cannot
    /// drift apart (A2). Every entry calls the same window method as the key binding and palette command.
    pub(super) fn menu_definitions() -> [MenuDef; 15] {
        [
            (
                MenuId::File,
                "menu.file",
                &[
                    ("menu.new_tab", |t, w, c| t.new_tab(w, c)),
                    ("menu.new_note", |t, w, c| t.new_note(w, c)),
                    ("menu.new_mermaid", |t, w, c| t.new_mermaid_file(w, c)),
                    ("menu.new_drawio", |t, w, c| t.new_drawio_file(w, c)),
                    ("menu.new_excalidraw", |t, w, c| t.new_excalidraw_file(w, c)),
                    ("menu.new_pdf", |t, w, c| t.new_pdf_file(w, c)),
                    ("menu.new_json", |t, w, c| t.new_json_file(w, c)),
                    ("menu.new_txt", |t, w, c| t.new_txt_file(w, c)),
                    ("base.create", |t, w, c| t.base_create(w, c)),
                    ("base.insert", |t, _, c| t.base_insert(c)),
                    ("menu.new_folder", |t, w, c| t.new_folder(w, c)),
                    ("menu.quick_open", |t, w, c| {
                        t.open_overlay(OverlayKind::Switch, w, c)
                    }),
                    ("menu.save", |t, _, c| t.save(c)),
                    ("menu.save_as", |t, w, c| t.begin_save_as(w, c)),
                    ("menu.print", |t, w, c| t.print_note(w, c)),
                    ("menu.close_tab", |t, w, c| t.close_active_tab(w, c)),
                    ("menu.reopen_tab", |t, w, c| t.reopen_closed_tab(w, c)),
                    // The visible developer button for the fixture vault (owner, D357): its
                    // label switches to Close test vault while this window shows the fixture
                    // or its copy (see the dropdown's label choice and `open_test_vault`).
                    ("menu.open_test_vault", |t, w, c| t.open_test_vault(w, c)),
                    ("menu.quit", |t, w, c| t.quit(w, c)),
                ],
            ),
            (
                MenuId::Edit,
                "menu.edit",
                &[
                    // The same handler as the toolbar's buttons, so a board's own history works too.
                    ("menu.undo", |t, _, c| t.run_format_button("format.undo", c)),
                    ("menu.redo", |t, _, c| t.run_format_button("format.redo", c)),
                    ("menu.cut", |t, w, c| {
                        t.edit_action(super::fileops::EditAction::Cut, w, c)
                    }),
                    ("menu.copy", |t, w, c| {
                        t.edit_action(super::fileops::EditAction::Copy, w, c)
                    }),
                    ("menu.paste", |t, w, c| {
                        t.edit_action(super::fileops::EditAction::Paste, w, c)
                    }),
                    ("menu.select_all", |t, w, c| {
                        t.edit_action(super::fileops::EditAction::SelectAll, w, c)
                    }),
                    ("menu.command_palette", |t, w, c| {
                        t.open_overlay(OverlayKind::Palette, w, c)
                    }),
                    ("menu.rename", |t, w, c| t.begin_rename(w, c)),
                ],
            ),
            // D357: Find sits directly right of Edit (owner order). The four option rows are
            // toggles, checked from the same RootView fields the find bar's chips write.
            (
                MenuId::Find,
                "menu.find",
                &[
                    ("menu.find_note", |t, w, c| t.toggle_note_find(w, c)),
                    // Beside Find in note (owner, 2026-12-25); it was under Edit.
                    ("menu.search", |t, w, c| {
                        t.open_overlay(OverlayKind::Search, w, c)
                    }),
                    ("menu.find_next", |t, w, c| t.step_note_find(true, w, c)),
                    ("menu.find_previous", |t, w, c| {
                        t.step_note_find(false, w, c)
                    }),
                    ("menu.replace_note", |t, w, c| t.toggle_note_replace(w, c)),
                    ("menu.find_case", |t, _, c| {
                        t.toggle_note_find_option(NoteFindOption::Case, c)
                    }),
                    ("menu.find_whole_word", |t, _, c| {
                        t.toggle_note_find_option(NoteFindOption::WholeWord, c)
                    }),
                    ("menu.find_regex", |t, _, c| {
                        t.toggle_note_find_option(NoteFindOption::Regex, c)
                    }),
                    ("menu.find_wrap", |t, _, c| {
                        t.toggle_note_find_option(NoteFindOption::Wrap, c)
                    }),
                ],
            ),
            (
                MenuId::Insert,
                "menu.insert",
                // MENU-3: text-block groups, per-filetype new/existing submenus, image and date
                // pieces as submenus, plus the generic existing-file row. Every Insert leaf runs
                // through `run_format_button`; toolbar ids stay the same command.
                &[
                    ("menu.insert_block", |t, w, c| {
                        t.open_overlay(OverlayKind::Slash, w, c)
                    }),
                    ("menu.insert_headings", |t, _, c| {
                        t.toggle_submenu("menu.insert_headings", c)
                    }),
                    ("menu.insert_lists", |t, _, c| {
                        t.toggle_submenu("menu.insert_lists", c)
                    }),
                    ("menu.insert_blocks", |t, _, c| {
                        t.toggle_submenu("menu.insert_blocks", c)
                    }),
                    ("menu.insert_dates", |t, _, c| {
                        t.toggle_submenu("menu.insert_dates", c)
                    }),
                    ("menu.insert_image", |t, _, c| {
                        t.toggle_submenu("menu.insert_image", c)
                    }),
                    ("menu.insert_pdf", |t, _, c| {
                        t.toggle_submenu("menu.insert_pdf", c)
                    }),
                    ("menu.insert_mermaid", |t, _, c| {
                        t.toggle_submenu("menu.insert_mermaid", c)
                    }),
                    ("menu.insert_drawio", |t, _, c| {
                        t.toggle_submenu("menu.insert_drawio", c)
                    }),
                    ("menu.insert_excalidraw", |t, _, c| {
                        t.toggle_submenu("menu.insert_excalidraw", c)
                    }),
                    ("menu.insert_canvas", |t, _, c| {
                        t.toggle_submenu("menu.insert_canvas", c)
                    }),
                    ("insert.file", |t, _, c| {
                        t.run_format_button("insert.file", c)
                    }),
                    ("menu.insert_table", |t, _, c| {
                        t.toggle_submenu("menu.insert_table", c)
                    }),
                ],
            ),
            (
                MenuId::View,
                "menu.view",
                // MENU-1 grouping (plan §4.6): views, panels and splits. The format menus (PDF,
                // Mermaid, Excalidraw, draw.io, Canvas and Bases) are their own top-level menus
                // immediately right of Graph.
                &[
                    ("menu.tasks", |t, w, c| {
                        t.open_panel_tab(TabView::Tasks, w, c)
                    }),
                    ("menu.calendar", |t, w, c| {
                        t.open_panel_tab(TabView::Calendar, w, c)
                    }),
                    ("menu.todo", |t, w, c| t.open_panel_tab(TabView::Todo, w, c)),
                    ("menu.frontmatter_index", |t, w, c| {
                        t.open_panel_tab(TabView::FrontmatterIndex, w, c)
                    }),
                    ("menu.backlinks", |t, _, c| {
                        // D260: Backlinks, Tags and Properties are sidebar tabs now.
                        t.set_sidebar_tab(super::sidebar::SidebarTab::Backlinks, c)
                    }),
                    ("menu.tags", |t, _, c| {
                        t.set_sidebar_tab(super::sidebar::SidebarTab::Tags, c)
                    }),
                    ("menu.formatting", |t, _, c| {
                        t.formatting_open = !t.formatting_open;
                        c.notify();
                    }),
                    ("menu.split_right", |t, w, c| {
                        t.split_active(SplitDirection::Horizontal, None, w, c)
                    }),
                    ("menu.split_down", |t, w, c| {
                        t.split_active(SplitDirection::Vertical, None, w, c)
                    }),
                    ("menu.close_split", |t, w, c| t.close_split(w, c)),
                    ("menu.back", |t, w, c| t.travel(Way::Back, w, c)),
                    ("menu.forward", |t, w, c| t.travel(Way::Forward, w, c)),
                    ("menu.fold_all", |t, _, c| t.fold_all(true, c)),
                    ("menu.unfold_all", |t, _, c| t.fold_all(false, c)),
                ],
            ),
            (
                MenuId::Graph,
                "menu.graph",
                // MENU-2 item 7 (D287): the graph has its own heading, like View and Edit. Its rows
                // left the old View menu with their ids unchanged, so the palette, the log lines and
                // the existing tests survive the move; `menu.graph` is first and still toggles the
                // tab open and closed.
                // Item 4: one row for each direction of the scope switch and one for each filter
                // box. The first two rows open a graph, so they stay enabled everywhere (D281);
                // every row after them needs the graph open.
                &[
                    ("menu.graph", |t, w, c| {
                        // The header Graph button's click line moved here with it (D257).
                        t.log.event("click", "graph button");
                        if t.tab().view == TabView::Graph {
                            t.close_graph_tab(w, c)
                        } else {
                            t.open_graph(w, c)
                        }
                    }),
                    ("menu.graph_local", |t, w, c| t.show_local_graph(w, c)),
                    ("menu.graph_whole_vault", |t, _, c| t.show_whole_vault(c)),
                    ("menu.graph_filters", |t, w, c| t.toggle_graph_filters(w, c)),
                    ("menu.graph_filter_name", |t, w, c| {
                        t.open_graph_filter(false, w, c)
                    }),
                    ("menu.graph_filter_tag", |t, w, c| {
                        t.open_graph_filter(true, w, c)
                    }),
                    ("menu.graph_orphans", |t, _, c| t.graph_toggle_orphans(c)),
                    ("menu.graph_attachments", |t, _, c| {
                        t.graph_toggle_attachments(c)
                    }),
                    ("menu.graph_unresolved", |t, _, c| {
                        t.graph_toggle_unresolved(c)
                    }),
                    ("menu.graph_folder", |t, _, c| t.graph_toggle_folder(c)),
                    ("menu.graph_map", |t, _, c| t.graph_set_list(false, c)),
                    ("menu.graph_list", |t, _, c| t.graph_set_list(true, c)),
                    ("menu.graph_close", |t, w, c| t.close_graph_tab(w, c)),
                ],
            ),
            // MENU-2: the format menus sit directly right of Graph, each with its rows at the top
            // level of its own dropdown. Every leaf id is unchanged, so the palette, logs and
            // menu_action dispatch survive the move out of View.
            (MenuId::Pdf, "menu.pdf_menu", VIEW_PDF),
            (MenuId::Mermaid, "menu.mermaid_menu", VIEW_MERMAID),
            (MenuId::Excalidraw, "menu.excalidraw_menu", VIEW_EXCALIDRAW),
            (MenuId::Drawio, "menu.drawio_menu", VIEW_DRAWIO),
            (MenuId::Canvas, "menu.canvas_menu", VIEW_CANVAS),
            (MenuId::Base, "menu.base_menu", BASE_ROWS),
            (
                MenuId::Note,
                "menu.note",
                // MENU-1 grouping: note views, dated notes, trash.
                &[
                    ("menu.history", |t, w, c| t.open_history_tab(w, c)),
                    ("menu.pin_version", |t, _w, c| t.pin_version(c)),
                    ("menu.properties", |t, _, c| {
                        t.set_sidebar_tab(super::sidebar::SidebarTab::Properties, c)
                    }),
                    ("menu.templates", |t, w, c| t.open_templates_tab(w, c)),
                    ("menu.daily_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Daily)
                    }),
                    ("menu.weekly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Weekly)
                    }),
                    ("menu.monthly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Monthly)
                    }),
                    ("menu.previous_daily", |t, w, c| {
                        t.open_neighbour_daily(DayDirection::Previous, w, c)
                    }),
                    ("menu.next_daily", |t, w, c| {
                        t.open_neighbour_daily(DayDirection::Next, w, c)
                    }),
                    ("menu.trash", |t, w, c| t.open_trash_tab(w, c)),
                    ("menu.move_to_trash", |t, w, c| t.trash_active_note(w, c)),
                ],
            ),
            (
                MenuId::Vault,
                "menu.vault",
                &[
                    ("menu.open_vault", |t, w, c| t.choose_vault(true, w, c)),
                    ("menu.new_vault", |t, w, c| t.create_vault(w, c)),
                    ("menu.close_vault", |t, w, c| t.close_vault(w, c)),
                    ("menu.switch_vault", |t, _, c| t.switch_vault(c)),
                ],
            ),
            (
                MenuId::Settings,
                "menu.settings",
                &[
                    // One row for each page of the popup (owner, 2026-12-25). D257: the header's
                    // Appearance button moved here with its click line.
                    ("menu.settings_appearance", |t, w, c| {
                        t.log.event("click", "appearance button");
                        t.open_settings_at(SettingsPage::Appearance, w, c)
                    }),
                    ("menu.settings_editor", |t, w, c| {
                        t.open_settings_at(SettingsPage::Editor, w, c)
                    }),
                    ("menu.settings_vault", |t, w, c| {
                        t.open_settings_at(SettingsPage::Vault, w, c)
                    }),
                    ("menu.settings_history", |t, w, c| {
                        t.open_settings_at(SettingsPage::History, w, c)
                    }),
                    ("menu.settings_help", |t, w, c| {
                        t.open_settings_at(SettingsPage::Help, w, c)
                    }),
                ],
            ),
        ]
    }

    /// The submenus (MENU-3): each key is the id of the row in `menu_definitions` that opens it.
    /// The Insert groups follow the formatting toolbar's own groups, in `FORMAT_BUTTONS` order.
    /// The format menus are top-level dropdowns now, so they are not submenus.
    pub(super) fn submenu_definitions() -> [SubmenuDef; 11] {
        [
            ("menu.insert_headings", INSERT_HEADINGS),
            ("menu.insert_lists", INSERT_LISTS),
            ("menu.insert_blocks", INSERT_BLOCKS),
            ("menu.insert_dates", INSERT_DATES),
            ("menu.insert_image", INSERT_IMAGE),
            ("menu.insert_pdf", INSERT_PDF),
            ("menu.insert_mermaid", INSERT_MERMAID),
            ("menu.insert_drawio", INSERT_DRAWIO),
            ("menu.insert_excalidraw", INSERT_EXCALIDRAW),
            ("menu.insert_canvas", INSERT_CANVAS),
            ("menu.insert_table", INSERT_TABLE),
        ]
    }

    /// Every row of every menu and submenu, in draw order: one list for `menu_action`, the command
    /// registry and the tests, so a leaf cannot exist without a handler.
    pub(super) fn menu_rows() -> impl Iterator<Item = &'static MenuRow> {
        Self::menu_definitions()
            .into_iter()
            .flat_map(|(_, _, rows)| rows.iter())
            .chain(
                Self::submenu_definitions()
                    .into_iter()
                    .flat_map(|(_, rows)| rows.iter()),
            )
    }

    /// The catalog key of the function menu a row belongs to, when the palette puts that menu's
    /// name in front of the row (`Excalidraw: Export PNG`, `Bases: Save`). The Insert groups are
    /// left unprefixed because each row already carries its toolbar button's own label.
    pub(super) fn palette_menu_prefix(id: &str) -> Option<&'static str> {
        Self::menu_definitions()
            .into_iter()
            .find_map(|(menu, title, rows)| {
                let prefixed = matches!(
                    menu,
                    MenuId::Pdf
                        | MenuId::Mermaid
                        | MenuId::Excalidraw
                        | MenuId::Drawio
                        | MenuId::Canvas
                        | MenuId::Base
                ) && rows.iter().any(|(row, _)| *row == id);
                prefixed.then_some(title)
            })
    }

    /// Open or close a submenu under its parent row. Opening one closes the other; choosing a leaf
    /// closes the whole menu. D357: the hover opens a parent before its press lands (the pointer
    /// crosses the row first), so a first click on a hover-opened parent confirms it instead of
    /// toggling it shut; a plain second click still closes it. The pointer is over the row either
    /// way, which the hover flags record.
    pub(super) fn toggle_submenu(&mut self, id: &'static str, cx: &mut Context<Self>) {
        // The confirmation only counts while that submenu is the open one (D357 review): a flag
        // left over from an earlier open must not eat this press.
        if self.open_submenu == Some(id) && self.submenu_parent_hover_open == Some(id) {
            self.submenu_parent_hover_open = None;
            self.submenu_close_deadline = None;
            cx.notify();
            return;
        }
        if self.open_submenu == Some(id) {
            self.open_submenu = None;
            self.hovered_submenu_parent = None;
        } else {
            self.open_submenu = Some(id);
            self.hovered_submenu_parent = Some(id);
            self.submenu_parent_hover_open = None;
        }
        self.refresh_menu_hover_deadlines();
        cx.notify();
    }

    /// Forget the hover-out deadlines and one-press confirmations (D357), e.g. when a leaf choice
    /// closes the menu by another path. The hovered flags stay: they describe the pointer, not
    /// the menu.
    fn clear_menu_hover_deadlines(&mut self) {
        self.menu_close_deadline = None;
        self.submenu_close_deadline = None;
        self.menu_title_hover_switch = None;
        self.submenu_parent_hover_open = None;
    }

    /// Close the menu and its submenu, forgetting every hover deadline and one-press
    /// confirmation (D357): every path that dismisses the menu goes through here, so a stale
    /// confirmation flag can never eat the next real click on a title or a parent row.
    pub(super) fn close_menu(&mut self) {
        self.open_menu = None;
        self.open_submenu = None;
        self.hovered_submenu_parent = None;
        // The hover zones are unmounted with the menu, so their leave events may never arrive.
        // Clear them here or a stale "inside" keeps the next menu from auto-closing.
        self.menu_bar_hovered = false;
        self.menu_dropdown_hovered = false;
        self.menu_submenu_hovered = false;
        self.clear_menu_hover_deadlines();
    }

    /// Close whatever menu is open. Returns whether there was one, so the key goes no further.
    pub(super) fn escape_closes_menus(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.context_menu.is_some()
            || self.file_menu.is_some()
            || self.open_menu.is_some()
            || self.pdf_tool_menu.is_some()
            || self.vault_menu_open
            || self.format_overflow_open;
        if open {
            self.context_menu = None;
            self.file_menu = None;
            self.close_menu();
            self.pdf_tool_menu = None;
            self.format_overflow_open = false;
            self.vault_menu_open = false;
            self.log.event("menu", "closed by Escape");
            cx.notify();
        }
        open
    }

    /// Record the pointer entering or leaving one part of the menu area, and re-arm the
    /// deadlines (D357): any part occupied clears its deadline; none occupied arms it.
    fn menu_hover(&mut self, zone: MenuHoverZone, inside: bool) {
        match zone {
            MenuHoverZone::Bar => self.menu_bar_hovered = inside,
            MenuHoverZone::Dropdown => self.menu_dropdown_hovered = inside,
            MenuHoverZone::Submenu => self.menu_submenu_hovered = inside,
        }
        self.refresh_menu_hover_deadlines();
    }

    /// Record the pointer over a menu title (D357): with a menu already open, hovering another
    /// title switches to it, as everywhere; the press that follows confirms (see the title click
    /// handler in `menu_bar`). A title never opens a menu on hover alone.
    fn menu_title_hovered(&mut self, id: MenuId, inside: bool, cx: &mut Context<Self>) {
        if inside && self.open_menu.is_some() && self.open_menu != Some(id) {
            self.open_menu = Some(id);
            self.open_submenu = None;
            self.hovered_submenu_parent = None;
            self.menu_title_hover_switch = Some(id);
            // The old menu's parent confirmation belongs to the old menu (D357 review).
            self.submenu_parent_hover_open = None;
            self.submenu_close_deadline = None;
            cx.notify();
        }
        if inside {
            self.menu_bar_hovered = true;
            self.menu_close_deadline = None;
        } else if self.menu_title_hover_switch == Some(id) {
            // Leaving the title the hover switched to spends its confirmation (D357 review):
            // coming back and clicking the title then closes the menu, as a click should.
            self.menu_title_hover_switch = None;
        }
    }

    /// Record the pointer over a submenu parent row (D357). Entering opens that submenu — the
    /// mouseover behaviour every application has — and the click that follows confirms it (see
    /// `toggle_submenu`).
    fn submenu_parent_hovered(&mut self, id: &'static str, inside: bool, cx: &mut Context<Self>) {
        if inside {
            self.hovered_submenu_parent = Some(id);
            if self.open_menu.is_some() && self.open_submenu != Some(id) {
                self.open_submenu = Some(id);
                self.submenu_parent_hover_open = Some(id);
                cx.notify();
            }
        } else {
            if self.hovered_submenu_parent == Some(id) {
                self.hovered_submenu_parent = None;
            }
            // Leaving the row spends its one-press confirmation (D357 review).
            if self.submenu_parent_hover_open == Some(id) {
                self.submenu_parent_hover_open = None;
            }
        }
        self.refresh_menu_hover_deadlines();
    }

    fn refresh_menu_hover_deadlines(&mut self) {
        let now = Instant::now();
        if self.menu_bar_hovered || self.menu_dropdown_hovered || self.menu_submenu_hovered {
            self.menu_close_deadline = None;
        } else if self.open_menu.is_some() && self.menu_close_deadline.is_none() {
            self.menu_close_deadline = Some(now + MENU_HOVER_CLOSE_AFTER);
        }
        if self.menu_submenu_hovered || self.hovered_submenu_parent.is_some() {
            self.submenu_close_deadline = None;
        } else if self.open_submenu.is_some() && self.submenu_close_deadline.is_none() {
            self.submenu_close_deadline = Some(now + MENU_HOVER_CLOSE_AFTER);
        }
    }

    /// Expire the hover-out deadlines (D357); called from the 50 ms tick. A submenu whose
    /// pointer has been gone two seconds closes alone; the whole menu goes with it when the
    /// pointer is outside the bar, the dropdown and the submenu alike.
    pub(super) fn tick_menu_hover_deadlines(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;
        if self.open_submenu.is_some()
            && !self.menu_submenu_hovered
            && self.hovered_submenu_parent.is_none()
            && let Some(deadline) = self.submenu_close_deadline
            && now >= deadline
        {
            self.open_submenu = None;
            self.submenu_close_deadline = None;
            self.submenu_parent_hover_open = None;
            self.log
                .event("menu", "submenu closed after the pointer left it");
            changed = true;
        }
        let any_inside =
            self.menu_bar_hovered || self.menu_dropdown_hovered || self.menu_submenu_hovered;
        if self.open_menu.is_some()
            && !any_inside
            && let Some(deadline) = self.menu_close_deadline
            && now >= deadline
        {
            self.close_menu();
            self.log.event("menu", "closed after the pointer left it");
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// The rows a separator follows (MENU-1, plan §4.6). Separators are not rows: they have no id,
    /// no action and no command.
    pub(super) fn menu_separator_after(row: &str) -> bool {
        matches!(
            row,
            "menu.insert_block"
                | "menu.new_folder"
                | "menu.quick_open"
                | "menu.print"
                | "menu.reopen_tab"
                | "menu.open_test_vault"
                | "menu.redo"
                | "menu.select_all"
                | "menu.command_palette"
                | "menu.search"
                | "menu.find_previous"
                | "menu.base_insert"
                | "menu.base_export_csv"
                | "menu.canvas_link"
                | "menu.canvas_delete"
                | "menu.canvas_group_background_clear"
                | "menu.graph_filter_tag"
                | "menu.frontmatter_index"
                | "menu.tags"
                | "menu.templates"
                | "menu.next_daily"
                | "menu.close_split"
                | "menu.forward"
        )
    }

    /// Whether a menu row is a toggle with a check slot (D357), and its current state: `None` for
    /// ordinary rows. The Find menu's four options read the same RootView fields the find bar's
    /// chips write, so menu and bar cannot disagree.
    fn menu_row_check(&self, id: &str) -> Option<bool> {
        match id {
            "menu.find_case" => Some(self.note_find_case),
            "menu.find_whole_word" => Some(self.note_find_whole_word),
            "menu.find_regex" => Some(self.note_find_regex),
            "menu.find_wrap" => Some(self.note_find_wrap),
            _ => None,
        }
    }

    /// The action behind a menu row id, from the one table the menu bar and the command registry
    /// both read (item 12). `None` for an id that is not a menu row.
    pub(super) fn menu_action(id: &str) -> Option<MenuAction> {
        Self::menu_rows()
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, action)| *action)
    }

    /// The surface a leaf acts on (MENU-2 item 6): `None` for a row that applies everywhere. The
    /// action guards with `surface_ready` on the same kind, so the greyed row and the refused
    /// command cannot drift.
    pub(super) fn menu_leaf_surface(id: &str) -> Option<TabView> {
        match id {
            "menu.find_pdf"
            | "menu.pdf_page_prev"
            | "menu.pdf_page_next"
            | "menu.pdf_zoom_in"
            | "menu.pdf_zoom_out"
            | "menu.pdf_fit_width"
            | "menu.pdf_fit_page"
            | "menu.pdf_outline"
            | "menu.pdf_highlight"
            | "menu.pdf_rotate_page"
            | "menu.pdf_save_copy"
            | "menu.pdf_close" => Some(TabView::Pdf),
            "menu.mermaid_add_node"
            | "menu.mermaid_add_edge"
            | "menu.mermaid_delete_node"
            | "menu.mermaid_direction"
            | "menu.mermaid_source"
            | "menu.mermaid_properties"
            | "menu.mermaid_export_svg"
            | "menu.mermaid_export_png"
            | "menu.mermaid_close" => Some(TabView::MermaidEditor),
            "menu.excalidraw_export_svg"
            | "menu.excalidraw_export_png"
            | "menu.excalidraw_save_scene"
            | "menu.excalidraw_close" => Some(TabView::Excalidraw),
            "menu.drawio_export_svg" | "menu.drawio_export_png" | "menu.drawio_close" => {
                Some(TabView::Drawio)
            }
            // MENU-2 items 4 and 7 (D287): every graph row except the two that open or focus the
            // graph tab needs that tab open. `menu.graph` and `menu.graph_local` stay unguarded.
            // D357: in-note find acts on a note surface (vault note or loose file; the reason
            // below admits both, as Print admits two surfaces).
            "menu.cut"
            | "menu.copy"
            | "menu.paste"
            | "menu.select_all"
            | "menu.fold_all"
            | "menu.unfold_all"
            | "insert.new_pdf"
            | "insert.pdf"
            | "insert.mermaid"
            | "insert.existing_mermaid"
            | "insert.excalidraw"
            | "insert.existing_excalidraw"
            | "insert.drawio"
            | "insert.existing_drawio"
            | "insert.new_canvas"
            | "insert.canvas"
            | "insert.image"
            | "insert.file"
            | "insert.date_day"
            | "insert.date_month"
            | "insert.date_year"
            | "menu.find_note"
            | "menu.find_next"
            | "menu.replace_note"
            | "menu.find_previous"
            | "menu.find_case"
            | "menu.find_whole_word"
            | "menu.find_regex"
            | "menu.find_wrap" => Some(TabView::Note),
            "menu.graph_whole_vault"
            | "menu.graph_filters"
            | "menu.graph_filter_name"
            | "menu.graph_filter_tag"
            | "menu.graph_orphans"
            | "menu.graph_attachments"
            | "menu.graph_unresolved"
            | "menu.graph_folder"
            | "menu.graph_map"
            | "menu.graph_list"
            | "menu.graph_close" => Some(TabView::Graph),
            "menu.canvas_add"
            | "menu.canvas_add_file"
            | "menu.canvas_add_group"
            | "menu.canvas_group_background"
            | "menu.canvas_group_background_clear"
            | "menu.canvas_link_card"
            | "menu.canvas_node_colour"
            | "menu.canvas_bring_to_front"
            | "menu.canvas_send_to_back"
            | "menu.canvas_export_png"
            | "menu.canvas_group_background_cover"
            | "menu.canvas_group_background_ratio"
            | "menu.canvas_group_background_repeat"
            | "menu.canvas_link"
            | "menu.canvas_delete"
            | "menu.canvas_zoom_in"
            | "menu.canvas_zoom_out"
            | "menu.canvas_zoom_fit"
            | "menu.canvas_close" => Some(TabView::Canvas),
            // Bases: the active-Base toolbar rows need a Base in front; Open, New and Insert stay
            // available from every tab.
            "menu.base_save"
            | "menu.base_mode"
            | "menu.base_search"
            | "menu.base_filter"
            | "menu.base_sort"
            | "menu.base_group"
            | "menu.base_summary"
            | "menu.base_view_type"
            | "menu.base_add_view"
            | "menu.base_row_height"
            | "menu.base_markers"
            | "menu.base_image_fit"
            | "menu.base_copy"
            | "menu.base_export_csv"
            | "menu.base_new_note"
            | "menu.base_edit_cell"
            | "menu.base_toggle_checkbox"
            | "menu.base_move_card"
            | "menu.base_close" => Some(TabView::Base),
            _ => None,
        }
    }

    /// The reason a leaf is greyed in `view`, or `None` when it applies (MENU-2 item 6).
    pub(super) fn menu_leaf_reason_for(view: TabView, id: &str) -> Option<&'static str> {
        // Print is the one row that belongs to two surfaces (MENU-2 item 2): a note and a PDF.
        if id == "menu.print" {
            return (!matches!(view, TabView::Note | TabView::Pdf))
                .then_some("menu.reason.no_printable");
        }
        // A PDF's selected text can be copied as well as a note's.
        if id == "menu.copy" && view == TabView::Pdf {
            return None;
        }
        // D357: in-note find belongs to the two note surfaces (a vault note and a loose file).
        if Self::menu_leaf_surface(id) == Some(TabView::Note)
            && matches!(view, TabView::Note | TabView::Loose)
        {
            return None;
        }
        let kind = Self::menu_leaf_surface(id)?;
        if view == kind {
            return None;
        }
        Some(match kind {
            TabView::Note => "menu.reason.no_note",
            TabView::Pdf => "menu.reason.no_pdf",
            TabView::MermaidEditor => "menu.reason.no_mermaid",
            TabView::Excalidraw => "menu.reason.no_excalidraw",
            TabView::Drawio => "menu.reason.no_drawio",
            TabView::Graph => "menu.reason.no_graph",
            TabView::Canvas => "menu.reason.no_canvas",
            TabView::Base => "menu.reason.no_base",
            // A surface with no guarded rows can never be reached, but no leaf may grey silently.
            _ => return None,
        })
    }

    /// Why a leaf does nothing in this state (MENU-2 item 6): `None` when it applies. The menu greys
    /// the row and shows this reason in the hint slot where the shortcut would be. The action checks
    /// the same surface with `surface_ready`, because the palette reaches it without a menu.
    pub(super) fn menu_leaf_reason(&self, id: &str) -> Option<&'static str> {
        match id {
            "menu.back" => (!self.can_travel(Way::Back)).then_some("status.no_back"),
            "menu.forward" => (!self.can_travel(Way::Forward)).then_some("status.no_forward"),
            _ => Self::menu_leaf_reason_for(self.tab().view, id)
                .or_else(|| self.mermaid_row_reason(id))
                .or_else(|| Self::canvas_row_reason(id, self.canvas.as_ref()?)),
        }
    }

    /// Capability, selection and parse-state reasons for the Mermaid menu rows. The stable row ids
    /// stay in `VIEW_MERMAID`; only the enabled state follows the active diagram.
    fn mermaid_row_reason(&self, id: &str) -> Option<&'static str> {
        if self.tab().view != TabView::MermaidEditor
            || !id.starts_with("menu.mermaid_")
            || matches!(id, "menu.mermaid_open" | "menu.mermaid_new")
        {
            return None;
        }
        let Some(state) = self.diagram.as_ref() else {
            return Some("menu.reason.no_mermaid");
        };
        let caps = state.parsed.as_ref().map(|diagram| diagram.capabilities());
        crate::diagramtab::mermaid_menu_reason(
            id,
            caps,
            state.selected.is_some(),
            state.source_invalid(),
        )
    }

    /// What a Canvas row still needs on an open board: a chosen card, or a chosen group.
    fn canvas_row_reason(id: &str, board: &CanvasTab) -> Option<&'static str> {
        let (ready, reason) = match id {
            "menu.canvas_delete" => (board.selected.is_some(), "menu.reason.no_card"),
            "menu.canvas_link"
            | "menu.canvas_node_colour"
            | "menu.canvas_bring_to_front"
            | "menu.canvas_send_to_back" => {
                (board.selected_node().is_some(), "menu.reason.no_card")
            }
            _ if id.starts_with("menu.canvas_group_background") => {
                (board.selected_group().is_some(), "menu.reason.no_group")
            }
            _ => return None,
        };
        (!ready).then_some(reason)
    }

    /// The visible menu bar (A2). Only the top-level buttons live here; the dropdown is rendered last by
    /// `menu_dropdown` so the editor and formatting bar cannot paint over it (found by an XTEST capture).
    pub(super) fn menu_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // D257 (HDR-1): one row, 40 px since 0.5.4. The logo and the menus on the left; the note's path, Save
        // and the vault's name on the right. It replaces the menu bar and the header row.
        let mut menus = div()
            .id("menu-bar")
            .role(Role::MenuBar)
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_none()
            .h(px((MENU_ROW_PX - 1.) * self.metrics.ui_scale));
        for (i, (id, label_id, _)) in Self::menu_definitions().iter().enumerate() {
            let open = self.open_menu == Some(*id);
            let label = self.msg(label_id);
            let menu_id = *id;
            // D366: a title is a solid block like every other control, and the open one is the solid
            // red of anything that is on.
            let title = self
                .clickable(
                    ("menu", i),
                    act(move |this, _window, cx| {
                        this.log.event("click", &format!("menu {menu_id:?}"));
                        // D357: a title the hover just switched to is confirmed by this press,
                        // not toggled shut; the pointer is on the bar either way. The guard on
                        // `open_menu` keeps a leftover flag from an earlier open from eating a
                        // press that should open the menu (D357 review).
                        if this.open_menu == Some(menu_id)
                            && this.menu_title_hover_switch == Some(menu_id)
                        {
                            this.menu_title_hover_switch = None;
                            this.menu_bar_hovered = true;
                            this.menu_close_deadline = None;
                            cx.notify();
                            return;
                        }
                        if this.open_menu == Some(menu_id) {
                            this.close_menu();
                        } else {
                            this.open_menu = Some(menu_id);
                            this.open_submenu = None;
                            this.hovered_submenu_parent = None;
                            this.clear_menu_hover_deadlines();
                        }
                        this.menu_bar_hovered = true;
                        this.refresh_menu_hover_deadlines();
                        cx.notify();
                    }),
                    cx,
                )
                .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                    this.menu_title_hovered(menu_id, *inside, cx);
                }))
                // D357 review: keyboard input must not suppress hover here, or parking the
                // pointer on an open menu and pressing a key would arm the close deadlines.
                .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_expanded(open)
                .aria_selected(open)
                .px(px(9. * self.metrics.ui_scale))
                .h(px(crate::FORMAT_BUTTON_SIZE * self.metrics.ui_scale))
                .flex()
                .items_center()
                .border_1()
                .rounded(self.metrics.radius())
                .cursor_pointer()
                .text_size(TypeRole::Bar.size(&self.metrics))
                .when(open, |t| {
                    t.bg(rgb(p.toggle_fill))
                        .border_color(rgb(p.accent))
                        .text_color(rgb(p.on_accent))
                })
                .when(!open, |t| {
                    t.bg(rgb(p.control_fill))
                        .border_color(rgb(p.border_strong))
                        .text_color(rgb(p.text))
                        .hover(move |h| h.bg(rgb(p.control_hover)))
                })
                // Menu-bar titles are headings, shown upper case like the panel headers and
                // toolbar group labels; the accessible name above keeps the catalog wording.
                .child(label.to_uppercase());
            // The open menu's rows hang under its own title and paint above everything else.
            let title = match open.then(|| self.menu_dropdown(cx)).flatten() {
                Some(dropdown) => div().flex().flex_col().child(title).child(
                    // Anchored at the title's top-left; offset by the title so the rows hang below it.
                    gpui::deferred(
                        gpui::anchored()
                            .offset(gpui::point(
                                px(0.),
                                px(crate::FORMAT_BUTTON_SIZE * self.metrics.ui_scale),
                            ))
                            .snap_to_window()
                            // The rows take the pointer: without occlusion a press on a row also
                            // reached the tree or editor under it (a Save row opened a folder).
                            .child(
                                div()
                                    .occlude()
                                    .capture_any_mouse_down(cx.listener(
                                        |this, ev: &MouseDownEvent, _, _| this.note_press(ev),
                                    ))
                                    .child(dropdown),
                            ),
                    )
                    .with_priority(1),
                ),
                None => div().child(title),
            };
            menus = menus.child(title);
        }
        // One line when it fits. In a narrow or scaled window the right-hand controls move to a second line:
        // before, the last menus were cut off and could not be reached.
        let mut row = div()
            .id("top-row")
            .min_h(px(MENU_ROW_PX * self.metrics.ui_scale))
            .flex_none()
            .px(self.metrics.space(2))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(self.metrics.space(2))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .on_hover(cx.listener(|this, inside: &bool, _, _| {
                this.menu_hover(MenuHoverZone::Bar, *inside);
            }))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .child(
                div()
                    .text_size(TypeRole::Bar.size(&self.metrics))
                    .text_color(rgb(p.accent))
                    .child(self.msg("brand.mark")),
            )
            .child(menus);
        if !self.picker_active() {
            let controls = div()
                .ml_auto()
                .h(px((MENU_ROW_PX - 1.) * self.metrics.ui_scale))
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(self.metrics.space(2))
                // 2026-12-10: the two mutually exclusive save toggles, beside Save. The toolbar is
                // shared by every tab, so each shows its state through the Toggle variant's fill.
                .child(self.button(
                    "autosave-toggle",
                    Content::Label(if self.autosave {
                        format!(
                            "{} [{}]",
                            self.msg("action.autosave"),
                            crate::themepref::autosave_interval_label(self.autosave_ms)
                        )
                    } else {
                        self.msg("action.autosave")
                    }),
                    Variant::Toggle,
                    Size::Bar,
                    ButtonState::on(self.autosave).tip(self.msg("action.autosave_tip")),
                    act(|this, _window, cx| {
                        let on = !this.autosave;
                        this.set_save_toggle(SaveToggle::Autosave, on, cx);
                        this.log.event(
                            "click",
                            &format!("autosave toggle {}", if on { "on" } else { "off" }),
                        );
                    }),
                    cx,
                ))
                .child(self.button(
                    "instant-save-toggle",
                    Content::Label(self.msg("action.instant_save")),
                    Variant::Toggle,
                    Size::Bar,
                    ButtonState::on(self.instant_save).tip(self.msg("action.instant_save_tip")),
                    act(|this, _window, cx| {
                        let on = !this.instant_save;
                        this.set_save_toggle(SaveToggle::Instant, on, cx);
                        this.log.event(
                            "click",
                            &format!("instant save toggle {}", if on { "on" } else { "off" }),
                        );
                    }),
                    cx,
                ))
                .child(self.button(
                    "save-button",
                    Content::Label(self.msg("action.save")),
                    // Filled only when there is something to save (U15).
                    if self.is_dirty() {
                        Variant::Primary
                    } else {
                        Variant::Secondary
                    },
                    Size::Bar,
                    // Nothing on this page is saved with it (U2): the graph, Tasks, a PDF, no note.
                    if self.page_saves() {
                        ButtonState::default().tip(self.msg("action.save_tip"))
                    } else {
                        ButtonState::disabled(true).tip(self.msg("menu.reason.no_note"))
                    },
                    act(|this, _window, cx| {
                        this.log.event("click", "save button");
                        this.save(cx);
                    }),
                    cx,
                ))
                .child(self.button(
                    "vault-name-button",
                    // The foot of the Files panel and the window's title name the vault; here the
                    // open note's name needs the room.
                    Content::Icon("folder"),
                    Variant::Ghost,
                    Size::Bar,
                    ButtonState::default().tip(format!(
                        "{} ({})",
                        self.vault_name(),
                        self.vault_root.display()
                    )),
                    act(|this, _window, cx| {
                        this.log.event("click", "vault name button");
                        this.switch_vault(cx);
                    }),
                    cx,
                ));
            row = row.child(self.note_path_label()).child(controls);
        }
        row.into_any_element()
    }

    /// The right side of the top row (D257): the active note's folder in Caption and its file
    /// name in Row, cut from the left when long; a non-note tab shows its title instead.
    fn note_path_label(&self) -> Div {
        let p = self.palette;
        let (folder, file) = match self.open_ref().filter(|_| self.tab().view == TabView::Note) {
            Some(open) => {
                let path = open.path.as_str();
                match path.rsplit_once('/') {
                    Some((dir, name)) => (dir.replace('/', " / ") + " / ", name.to_string()),
                    None => (String::new(), path.to_string()),
                }
            }
            None => (String::new(), self.surface_label().unwrap_or_default()),
        };
        // D358: the path takes the flexible middle of the row and the file name keeps its
        // width; the folder elides from the left/end instead of cutting the file name off.
        div()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .whitespace_nowrap()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        // The folder gives way first; a file name too long for the row is elided.
                        div()
                            .flex_shrink(1000.)
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(TypeRole::Caption.size(&self.metrics))
                            .text_color(rgb(p.muted))
                            .child(folder),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(TypeRole::Bar.size(&self.metrics))
                            .text_color(rgb(p.text))
                            .child(file),
                    ),
            )
    }

    /// The dropdown of one PDF toolbar group (D171), hung under its chevron.
    pub(super) fn pdf_tool_dropdown(
        &self,
        cluster: PdfToolCluster,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let rows: Vec<(PdfEditOp, SharedString, &str)> = match cluster {
            PdfToolCluster::Page => vec![
                (
                    PdfEditOp::CropPage,
                    self.msg("pdf.crop_page").into(),
                    "pdf-tool-page-0",
                ),
                (
                    PdfEditOp::CopyPages,
                    self.msg("pdf.copy_pages").into(),
                    "pdf-tool-page-1",
                ),
            ],
            PdfToolCluster::Markup => vec![
                (
                    PdfEditOp::AddText,
                    self.msg("pdf.add_text").into(),
                    "pdf-tool-markup-0",
                ),
                (
                    PdfEditOp::AddInk,
                    self.msg("pdf.add_ink").into(),
                    "pdf-tool-markup-1",
                ),
                (
                    PdfEditOp::AddSquare,
                    self.msg("pdf.add_square").into(),
                    "pdf-tool-markup-2",
                ),
                (
                    PdfEditOp::AddUnderline,
                    self.msg("pdf.add_underline").into(),
                    "pdf-tool-markup-3",
                ),
                (
                    PdfEditOp::AddPopup,
                    self.msg("pdf.add_popup").into(),
                    "pdf-tool-markup-4",
                ),
            ],
            PdfToolCluster::Objects => vec![
                (
                    PdfEditOp::DeleteAnnotation,
                    self.msg("pdf.delete_annotation").into(),
                    "pdf-tool-objects-0",
                ),
                (
                    PdfEditOp::Attach,
                    self.msg("pdf.attach").into(),
                    "pdf-tool-objects-1",
                ),
                (
                    PdfEditOp::Detach,
                    self.msg("pdf.detach").into(),
                    "pdf-tool-objects-2",
                ),
            ],
        };
        let mut column = div()
            .id("pdf-tool-dropdown")
            .occlude()
            .min_w(px(210. * self.metrics.ui_scale))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        for (op, label, id) in rows {
            column = column.child(self.pdf_dropdown_row(op, label, SharedString::from(id), cx));
        }
        column.into_any_element()
    }

    /// The open menu's dropdown, painted last so it is always on top of the panes (A2). Each row is a real action
    /// shared with the palette and key bindings through `menu_definitions`.
    pub(super) fn menu_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let open = self.open_menu?;
        let menus = Self::menu_definitions();
        let (index, (_, _, items)) = menus
            .iter()
            .enumerate()
            .find(|(_, (id, _, _))| *id == open)?;
        let mut column = div()
            .id("menu-dropdown")
            .role(Role::Menu)
            .mt(px(4.))
            .min_w(px(220. * self.metrics.ui_scale))
            .p(px(4.))
            .flex()
            .flex_col()
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface))
            .on_hover(cx.listener(|this, inside: &bool, _, _| {
                this.menu_hover(MenuHoverZone::Dropdown, *inside);
            }))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent);
        // D251: while the picker shows, only the rows that choose a vault do anything.
        let picker = self.picker_active();
        for (key, (label_id, action)) in items.iter().enumerate() {
            if open == MenuId::Vault && *label_id == "menu.switch_vault" {
                column = self.recent_menu_block(column, cx);
            }
            let label_id = *label_id;
            let a = *action;
            // MENU-2 item 6: a row whose surface is not open is greyed and says why.
            let reason = self.menu_leaf_reason(label_id);
            let disabled = (picker
                && !matches!(
                    label_id,
                    "menu.open_vault" | "menu.new_vault" | "menu.open_test_vault" | "menu.quit"
                ))
                || reason.is_some();
            // The Settings key opens the page Settings last showed, so its hint is on that row.
            let key_row = match label_id.strip_prefix("menu.settings_") {
                Some(_) if label_id == self.settings_page.menu_id() => "menu.settings_appearance",
                Some(_) => "",
                None => label_id,
            };
            let hint = reason.map(|r| self.msg(r)).or_else(|| {
                crate::shortcuts::menu_shortcut(key_row).map(crate::shortcuts::display_key)
            });
            // MENU-3: a parent row carries a chevron and hangs its submenu beside itself. The
            // wrapper is relative so the submenu's `left_full` is the row's right edge.
            let has_children = Self::submenu_definitions()
                .iter()
                .any(|(parent, _)| *parent == label_id);
            // File's test-vault row is a toggle (D357): while this window shows the fixture
            // vault or its copy it reads Close test vault, and its handler closes instead.
            let label = if label_id == "menu.open_test_vault" && self.test_vault_is_open() {
                self.msg("menu.close_test_vault")
            } else if label_id == "menu.graph" {
                if self.tab().view == TabView::Graph {
                    self.msg("menu.graph_close")
                } else {
                    self.msg("menu.graph_open")
                }
            } else {
                self.msg(label_id)
            };
            let check = self.menu_row_check(label_id);
            let mut row = self.menu_row(
                format!("menu-item-{index}-{key}"),
                label,
                hint,
                // Destructive rows are the error colour, so a menu is readable at a glance.
                label_id == "menu.move_to_trash",
                disabled,
                check,
                act(move |this, window, cx| {
                    // The catalog id is stable across wording changes; tests assert it.
                    this.log.event("click", &format!("menu item {label_id}"));
                    if has_children {
                        // A parent opens its submenu and keeps the menu open.
                        a(this, window, cx);
                        return;
                    }
                    this.close_menu();
                    a(this, window, cx);
                }),
                cx,
            );
            if has_children {
                row = row.child(icon_element("chevron-right", p.muted, 12.0));
                // D357: hovering a parent opens its submenu; the press confirms
                // (toggle_submenu). A disabled parent (the picker, a missing surface) does not
                // hover-open a submenu of disabled leaves (D357 review).
                if !disabled {
                    row = row
                        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                            this.submenu_parent_hovered(label_id, *inside, cx);
                        }))
                        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent);
                }
            }
            let mut cell = div().relative().child(row);
            if has_children && self.open_submenu == Some(label_id) {
                cell = cell.child(self.submenu_column(label_id, cx));
            }
            column = column.child(cell);
            if Self::menu_separator_after(label_id) {
                column = column.child(self.menu_separator());
            }
        }
        Some(column.into_any_element())
    }

    /// One open submenu, hung beside its parent row. It reuses the menu row and separator components,
    /// so a leaf looks and behaves the same as a top-level row.
    fn submenu_column(&self, parent: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some((_, rows)) = Self::submenu_definitions()
            .into_iter()
            .find(|(id, _)| *id == parent)
        else {
            return div().into_any_element();
        };
        let picker = self.picker_active();
        let mut column = div()
            .id("menu-submenu")
            .role(Role::Menu)
            .min_w(px(220. * self.metrics.ui_scale))
            .p(px(4.))
            .flex()
            .flex_col()
            // MENU-2: a flyout sits outside the dropdown's own occlude box, so it needs its own; a
            // click on a row was also reaching the PDF toolbar or the editor behind it.
            .occlude()
            // D234: an occluding layer logs its presses too (window.rs `note_press`); without
            // this a submenu-leaf press never acks and the harness resends it onto whatever
            // surface the leaf opened (measured 2026-12-11: the resend stole the creation
            // prompt's focus in the canvas menu scenarios).
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface))
            .on_hover(cx.listener(|this, inside: &bool, _, _| {
                this.menu_hover(MenuHoverZone::Submenu, *inside);
            }))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent);
        for (key, (label_id, action)) in rows.iter().enumerate() {
            let label_id = *label_id;
            let a = *action;
            let reason = self.menu_leaf_reason(label_id);
            let hint = reason.map(|r| self.msg(r)).or_else(|| {
                crate::shortcuts::menu_shortcut(label_id).map(crate::shortcuts::display_key)
            });
            column = column.child(self.menu_row(
                ("menu-submenu-item", key),
                self.msg(label_id),
                hint,
                label_id == "menu.move_to_trash",
                picker || reason.is_some(),
                None,
                act(move |this, window, cx| {
                    this.log.event("click", &format!("menu item {label_id}"));
                    this.close_menu();
                    a(this, window, cx);
                }),
                cx,
            ));
            if Self::menu_separator_after(label_id) {
                column = column.child(self.menu_separator());
            }
        }
        // Moved up or left when there is no room below or beside the parent row.
        div()
            .absolute()
            .left_full()
            .top(px(0.))
            .child(gpui::anchored().snap_to_window().child(column))
            .into_any_element()
    }

    /// The Vault menu's Recent block (D251): a separator, the caption and up to ten recent vaults
    /// other than this window's, without folders that are gone, then a separator. The rows are not
    /// in `menu_definitions`: they change with the list, so they are not commands.
    fn recent_menu_block(
        &self,
        mut column: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let p = self.palette;
        let m = self.metrics;
        column = column
            .child(self.menu_separator())
            .child(self.menu_caption(&self.msg("menu.recent_caption")));
        for (k, row) in self
            .recent_rows(true, true)
            .into_iter()
            .take(10)
            .enumerate()
        {
            let root = row.root.clone();
            column = column.child(
                self.clickable(
                    ("vault-recent-row", k),
                    act(move |this, window, cx| {
                        this.log
                            .event("click", &format!("menu item vault.recent {k}"));
                        this.close_menu();
                        this.open_vault_at(root.clone(), true, window, cx);
                    }),
                    cx,
                )
                .role(Role::MenuItem)
                .aria_label(row.name.clone())
                .h(px(MENU_ITEM_PX * self.metrics.ui_scale))
                .px(px(10. * self.metrics.ui_scale))
                .flex()
                .flex_row()
                .items_center()
                .gap(self.metrics.space(2))
                .cursor_pointer()
                .text_size(TypeRole::Row.size(&m))
                .hover(move |h| h.bg(rgb(p.hover_fill)))
                .child(div().flex_none().child(row.name))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .max_w(px(220.))
                        .text_size(TypeRole::Caption.size(&m))
                        .text_color(rgb(p.muted))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.path),
                )
                .children(row.opened.map(|opened| {
                    div()
                        .flex_none()
                        .text_size(TypeRole::Caption.size(&m))
                        .text_color(rgb(p.muted))
                        .child(opened)
                })),
            );
        }
        column.child(self.menu_separator())
    }
}
