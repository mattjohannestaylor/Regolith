//! The menu bar, its dropdown and the PDF tool dropdown.
//!
//! `menu_definitions` is the one table of ids, labels and actions (D244); the bar, the dropdown,
//! the palette and the registry all read it, so a row cannot drift from its command.

use super::*;

use regolith_markdown_diagram_view::canvas::BackgroundStyle;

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

/// The View submenus (MENU-2). Every row calls the same window method as the toolbar button or the
/// key binding; the ids of the moved rows (`menu.canvas`, `diagram.menu_*`) are kept so the palette,
/// the log lines and the existing tests survive the move. The graph rows have their own top-level
/// menu (MENU-2 item 7) and live in `menu_definitions` with their ids unchanged.
static VIEW_PDF: &[MenuRow] = &[
    // MENU-2 item 1 (owner, A1 + B3): a filtered list of the PDFs already in the vault. Files
    // outside the vault stay out; the tree is the way in for those.
    ("menu.pdf_open", |t, w, c| {
        t.open_overlay(OverlayKind::Files("pdf"), w, c)
    }),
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
    ("diagram.menu_drawio", |t, w, c| {
        t.open_diagram_tab(DiagramDoc::Drawio, EXAMPLE_DRAWIO.to_string(), None, w, c)
    }),
    ("menu.drawio_export_svg", |t, _, c| {
        t.diagram_export_for(TabView::Drawio, false, c)
    }),
    ("menu.drawio_export_png", |t, _, c| {
        t.diagram_export_for(TabView::Drawio, true, c)
    }),
    ("menu.drawio_close", |t, w, c| {
        t.diagram_close_tab(TabView::Drawio, w, c)
    }),
];

static VIEW_CANVAS: &[MenuRow] = &[
    ("menu.canvas", |t, w, c| t.open_canvas_tab(w, c)),
    ("menu.canvas_add", |t, _, c| t.canvas_add_card(c)),
    // C4 (ticket §11, ruling 9): the split add-file row and the zoom rows from the reserved
    // catalog keys. Every leaf below the opener joins `menu_leaf_surface`'s canvas guard, and
    // every handler re-guards with `surface_ready` (the zoom methods already do), so the
    // palette — which registers these rows as commands from this same table — refuses on any
    // other surface exactly as the greyed row does. Export PNG stays C6: no row here.
    ("menu.canvas_add_file", |t, w, c| {
        t.canvas_add_file_card(w, c)
    }),
    ("menu.canvas_link", |t, _, c| t.canvas_link(c)),
    ("menu.canvas_delete", |t, _, c| t.canvas_delete_card(c)),
    ("menu.canvas_zoom_in", |t, _, c| t.canvas_zoom_in(c)),
    ("menu.canvas_zoom_out", |t, _, c| t.canvas_zoom_out(c)),
    ("menu.canvas_zoom_fit", |t, _, c| t.canvas_zoom_fit(c)),
    ("menu.canvas_close", |t, w, c| t.canvas_close_tab(w, c)),
    // C6 groups (slice 1a, D334): Add group is appended after the rows above, deliberately
    // not with the other adds — every row above it keeps its proven 26 px-pitch XTEST anchor,
    // and this row's own anchor is new. No toolbar button in this slice (the XTEST toolbar
    // anchors must not move); this row, and the palette command the one menu table registers
    // from it, are the entry points.
    ("menu.canvas_add_group", |t, _, c| t.canvas_add_group(c)),
    // C6 groups, slice 1b: Set/Clear group background appended after Add group, at the very
    // end for the same reason (no existing row may shift its proven anchor). Set opens the
    // image picker for the selected group; Clear needs no picker. The set writes `cover`;
    // restyling a picture afterwards is the three rows appended at the very end (D344).
    ("menu.canvas_group_background", |t, w, c| {
        t.canvas_set_group_background(w, c)
    }),
    ("menu.canvas_group_background_clear", |t, _, c| {
        t.canvas_clear_group_background(c)
    }),
    // C6 link cards (D337): Add link card appended after Clear group background, at the
    // very end for the same no-anchor-shift reason as every row above it. It opens the
    // address prompt over the board (hence `window`), like Set group background.
    ("menu.canvas_link_card", |t, w, c| {
        t.canvas_open_link_prompt(w, c)
    }),
    // C6 colours + z-order (D338): appended after Add link card, at the very end for the
    // same no-anchor-shift reason. Set node colour opens the floating popover on the
    // selected node (hence `window`); bring/send act on the selection immediately.
    ("menu.canvas_node_colour", |t, w, c| {
        t.canvas_set_node_colour(w, c)
    }),
    ("menu.canvas_bring_to_front", |t, _, c| {
        t.canvas_bring_to_front(c)
    }),
    ("menu.canvas_send_to_back", |t, _, c| {
        t.canvas_send_to_back(c)
    }),
    // C6 export (D339): Export PNG appended after Send to back, at the very end for the
    // same no-anchor-shift reason. It writes beside the board file; no picker.
    ("menu.canvas_export_png", |t, _, c| t.canvas_export_png(c)),
    // C6 group background styles (D344): the three style rows appended after Export PNG, at
    // the very end for the same no-anchor-shift reason. Each acts immediately on the
    // selected group through the one parameterized handler; no picker.
    ("menu.canvas_group_background_cover", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Cover, c)
    }),
    ("menu.canvas_group_background_ratio", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Ratio, c)
    }),
    ("menu.canvas_group_background_repeat", |t, _, c| {
        t.canvas_set_group_background_style(BackgroundStyle::Repeat, c)
    }),
];

/// The Insert submenus: the formatting toolbar's groups, in `FORMAT_BUTTONS` order. Every leaf is a
/// button id, so the label, the hover tip and the handler are the toolbar's own.
static INSERT_HISTORY: &[MenuRow] = insert_rows!("format.undo", "format.redo", "format.clear");
static INSERT_TEXT: &[MenuRow] = insert_rows!(
    "format.bold",
    "format.italic",
    "format.strike",
    "format.underline",
    "format.highlight",
    "format.code",
    "format.math",
    "format.link",
    "format.wikilink",
    "format.image",
    "format.footnote",
);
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
    "format.date",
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

impl RootView {
    /// The single definition of every top-level menu. Both the bar and its dropdown use this, so they cannot
    /// drift apart (A2). Every entry calls the same window method as the key binding and palette command.
    pub(super) fn menu_definitions() -> [MenuDef; 8] {
        [
            (
                MenuId::File,
                "menu.file",
                &[
                    ("menu.new_tab", |t, w, c| t.new_tab(w, c)),
                    ("menu.save", |t, _, c| t.save(c)),
                    ("menu.print", |t, w, c| t.print_note(w, c)),
                    ("menu.close_tab", |t, w, c| t.close_active_tab(w, c)),
                ],
            ),
            (
                MenuId::Edit,
                "menu.edit",
                &[
                    ("menu.rename", |t, _, c| t.begin_rename(c)),
                    ("menu.search", |t, w, c| {
                        t.open_overlay(OverlayKind::Search, w, c)
                    }),
                    ("menu.formatting", |t, _, c| {
                        t.formatting_open = !t.formatting_open;
                        c.notify();
                    }),
                ],
            ),
            (
                MenuId::Insert,
                "menu.insert",
                // MENU-3: the formatting row's groups as submenus, so 55 rows fit without a
                // scrolling dropdown. Every leaf is a `format_buttons` id, so the menu row and the
                // toolbar button share one command, one label and one handler.
                &[
                    ("menu.insert_block", |t, w, c| {
                        t.open_overlay(OverlayKind::Slash, w, c)
                    }),
                    ("menu.insert_history", |t, _, c| {
                        t.toggle_submenu("menu.insert_history", c)
                    }),
                    ("menu.insert_text", |t, _, c| {
                        t.toggle_submenu("menu.insert_text", c)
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
                    ("menu.insert_table", |t, _, c| {
                        t.toggle_submenu("menu.insert_table", c)
                    }),
                ],
            ),
            (
                MenuId::View,
                "menu.view",
                // MENU-1 grouping (plan §4.6): views, panels, splits, diagram editors.
                // MENU-2: each function's options live in its own submenu, so the top level stays a
                // short list of subjects rather than every toolbar button.
                &[
                    ("menu.pdf_menu", |t, _, c| {
                        t.toggle_submenu("menu.pdf_menu", c)
                    }),
                    ("menu.mermaid_menu", |t, _, c| {
                        t.toggle_submenu("menu.mermaid_menu", c)
                    }),
                    ("menu.excalidraw_menu", |t, _, c| {
                        t.toggle_submenu("menu.excalidraw_menu", c)
                    }),
                    ("menu.drawio_menu", |t, _, c| {
                        t.toggle_submenu("menu.drawio_menu", c)
                    }),
                    ("menu.canvas_menu", |t, _, c| {
                        t.toggle_submenu("menu.canvas_menu", c)
                    }),
                    ("menu.tasks", |t, w, c| {
                        t.open_panel_tab(TabView::Tasks, w, c)
                    }),
                    ("menu.bases", |t, w, c| {
                        t.open_panel_tab(TabView::Bases, w, c)
                    }),
                    ("menu.backlinks", |t, _, c| {
                        // D260: Backlinks, Tags and Properties are sidebar tabs now.
                        t.set_sidebar_tab(super::sidebar::SidebarTab::Backlinks, c)
                    }),
                    ("menu.tags", |t, _, c| {
                        t.set_sidebar_tab(super::sidebar::SidebarTab::Tags, c)
                    }),
                    ("menu.split_right", |t, w, c| {
                        t.split_active(SplitDirection::Horizontal, None, w, c)
                    }),
                    ("menu.split_down", |t, w, c| {
                        t.split_active(SplitDirection::Vertical, None, w, c)
                    }),
                    ("menu.close_split", |t, w, c| t.close_split(w, c)),
                ],
            ),
            (
                MenuId::Graph,
                "menu.graph",
                // MENU-2 item 7 (D287): the graph has its own heading, like View and Edit. Its rows
                // left the View submenu with their ids unchanged, so the palette, the log lines and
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
                    ("menu.trash", |t, w, c| t.open_trash_tab(w, c)),
                    ("menu.move_to_trash", |t, _, c| t.trash_active_note(c)),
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
                    ("menu.settings_page", |t, w, c| t.open_settings(w, c)),
                    // D257: the header's Appearance button moved here; its click line came with
                    // it, and Appearance is the top section of the page it opens.
                    ("menu.settings_appearance", |t, w, c| {
                        t.log.event("click", "appearance button");
                        t.open_settings_at(SettingsPage::Appearance, w, c)
                    }),
                ],
            ),
        ]
    }

    /// The submenus (MENU-3): each key is the id of the row in `menu_definitions` that opens it.
    /// The Insert groups follow the formatting toolbar's own groups, in `FORMAT_BUTTONS` order.
    pub(super) fn submenu_definitions() -> [SubmenuDef; 11] {
        [
            ("menu.pdf_menu", VIEW_PDF),
            ("menu.mermaid_menu", VIEW_MERMAID),
            ("menu.excalidraw_menu", VIEW_EXCALIDRAW),
            ("menu.drawio_menu", VIEW_DRAWIO),
            ("menu.canvas_menu", VIEW_CANVAS),
            ("menu.insert_history", INSERT_HISTORY),
            ("menu.insert_text", INSERT_TEXT),
            ("menu.insert_headings", INSERT_HEADINGS),
            ("menu.insert_lists", INSERT_LISTS),
            ("menu.insert_blocks", INSERT_BLOCKS),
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

    /// Open or close a submenu under its parent row. Opening one closes the other; choosing a leaf
    /// closes the whole menu.
    pub(super) fn toggle_submenu(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.open_submenu = (self.open_submenu != Some(id)).then_some(id);
        cx.notify();
    }

    /// The rows a separator follows (MENU-1, plan §4.6). Separators are not rows: they have no id,
    /// no action and no command.
    pub(super) fn menu_separator_after(row: &str) -> bool {
        matches!(
            row,
            "menu.insert_block"
                | "menu.canvas_menu"
                | "menu.graph_filter_tag"
                | "menu.bases"
                | "menu.tags"
                | "menu.close_split"
                | "menu.templates"
                | "menu.monthly_note"
        )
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
        let kind = Self::menu_leaf_surface(id)?;
        if view == kind {
            return None;
        }
        Some(match kind {
            TabView::Pdf => "menu.reason.no_pdf",
            TabView::MermaidEditor => "menu.reason.no_mermaid",
            TabView::Excalidraw => "menu.reason.no_excalidraw",
            TabView::Drawio => "menu.reason.no_drawio",
            TabView::Graph => "menu.reason.no_graph",
            TabView::Canvas => "menu.reason.no_canvas",
            // A surface with no guarded rows can never be reached, but no leaf may grey silently.
            _ => return None,
        })
    }

    /// Why a leaf does nothing in this state (MENU-2 item 6): `None` when it applies. The menu greys
    /// the row and shows this reason in the hint slot where the shortcut would be. The action checks
    /// the same surface with `surface_ready`, because the palette reaches it without a menu.
    pub(super) fn menu_leaf_reason(&self, id: &str) -> Option<&'static str> {
        Self::menu_leaf_reason_for(self.tab().view, id)
    }

    /// The visible menu bar (A2). Only the top-level buttons live here; the dropdown is rendered last by
    /// `menu_dropdown` so the editor and formatting bar cannot paint over it (found by an XTEST capture).
    pub(super) fn menu_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // D257 (HDR-1): one 32 px row. The logo and the menus on the left; the note's path, Save
        // and the vault's name on the right. It replaces the menu bar and the header row.
        let mut menus = div()
            .id("menu-bar")
            .role(Role::MenuBar)
            .flex()
            .flex_row()
            .items_center()
            .gap_1();
        for (i, (id, label_id, _)) in Self::menu_definitions().iter().enumerate() {
            let open = self.open_menu == Some(*id);
            let label = self.msg(label_id);
            let menu_id = *id;
            // MENU-1: closed titles are plain text; open is a surface tab with a subtle outline,
            // never red text on a red fill.
            let title = self
                .clickable(
                    ("menu", i),
                    act(move |this, _window, cx| {
                        this.log.event("click", &format!("menu {menu_id:?}"));
                        this.open_menu = if this.open_menu == Some(menu_id) {
                            None
                        } else {
                            Some(menu_id)
                        };
                        this.open_submenu = None;
                        cx.notify();
                    }),
                    cx,
                )
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_expanded(open)
                .aria_selected(open)
                .px(self.metrics.space(2))
                .py(self.metrics.space(0))
                .border_1()
                .rounded(self.metrics.radius())
                .cursor_pointer()
                .text_size(TypeRole::Row.size(&self.metrics))
                .text_color(rgb(p.text))
                .when(open, |t| {
                    t.bg(rgb(p.background)).border_color(rgb(p.border_subtle))
                })
                .when(!open, |t| {
                    t.border_color(alpha(p.border, 0))
                        .hover(move |h| h.bg(rgb(p.hover_fill)))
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
                            .offset(gpui::point(px(0.), px(24. * self.metrics.ui_scale)))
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
        let mut row = div()
            .id("top-row")
            .h(px(32. * self.metrics.ui_scale))
            .flex_none()
            .px(self.metrics.space(2))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(2))
            .bg(rgb(p.background))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(
                div()
                    .text_size(TypeRole::Row.size(&self.metrics))
                    .text_color(rgb(p.accent))
                    .child(self.msg("brand.mark")),
            )
            .child(menus)
            .child(div().flex_1().min_w(px(0.)));
        if !self.picker_active() {
            row = row
                .child(self.note_path_label())
                // 2026-12-10: the two mutually exclusive save toggles, beside Save. The toolbar is
                // shared by every tab, so each shows its state through the Toggle variant's fill.
                .child(self.button(
                    "autosave-toggle",
                    Content::Label(self.msg("action.autosave")),
                    Variant::Toggle,
                    Size::Sm,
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
                    Size::Sm,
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
                    Variant::Primary,
                    Size::Sm,
                    ButtonState::default().tip(self.msg("action.save_tip")),
                    act(|this, _window, cx| {
                        this.log.event("click", "save button");
                        this.save(cx);
                    }),
                    cx,
                ))
                .child(self.button(
                    "vault-name-button",
                    Content::IconLabel("folder", self.vault_name()),
                    Variant::Ghost,
                    Size::Sm,
                    ButtonState::default().tip(self.vault_root.display().to_string()),
                    act(|this, _window, cx| {
                        this.log.event("click", "vault name button");
                        this.switch_vault(cx);
                    }),
                    cx,
                ));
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
        // Cut from the left so the file name always shows (at most 40% of the row).
        const FOLDER_CHARS: usize = 48;
        let folder = if folder.chars().count() > FOLDER_CHARS {
            let tail: String = folder
                .chars()
                .rev()
                .take(FOLDER_CHARS)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("\u{2026}{tail}")
        } else {
            folder
        };
        div()
            .flex_none()
            .max_w(gpui::relative(0.4))
            .overflow_hidden()
            .whitespace_nowrap()
            .flex()
            .flex_row()
            .items_center()
            .child(
                div()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(folder),
            )
            .child(
                div()
                    .text_size(TypeRole::Row.size(&self.metrics))
                    .text_color(rgb(p.text))
                    .child(file),
            )
    }

    /// The small dropdown of one PDF toolbar group, painted last so it sits above the panes (D171).
    pub(super) fn pdf_tool_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let cluster = self.pdf_tool_menu?;
        let (left, rows): (f32, Vec<(PdfEditOp, SharedString, &str)>) = match cluster {
            PdfToolCluster::Page => (
                470.0,
                vec![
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
            ),
            PdfToolCluster::Markup => (
                683.0,
                vec![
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
            ),
            PdfToolCluster::Objects => (
                845.0,
                vec![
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
            ),
        };
        let mut column = div()
            .id("pdf-tool-dropdown")
            .absolute()
            .left(px(left))
            .top(px(195.))
            .min_w(px(210.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        for (op, label, id) in rows {
            column = column.child(self.pdf_dropdown_row(op, label, SharedString::from(id), cx));
        }
        Some(column.into_any_element())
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
            .min_w(px(220.))
            .p(px(4.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface));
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
            let disabled = (picker && !matches!(label_id, "menu.open_vault" | "menu.new_vault"))
                || reason.is_some();
            let hint = reason.map(|r| self.msg(r)).or_else(|| {
                crate::shortcuts::menu_shortcut(label_id).map(crate::shortcuts::display_key)
            });
            // MENU-3: a parent row carries a chevron and hangs its submenu beside itself. The
            // wrapper is relative so the submenu's `left_full` is the row's right edge.
            let has_children = Self::submenu_definitions()
                .iter()
                .any(|(parent, _)| *parent == label_id);
            let mut row = self.menu_row(
                format!("menu-item-{index}-{key}"),
                self.msg(label_id),
                hint,
                // Destructive rows are the error colour, so a menu is readable at a glance.
                label_id == "menu.move_to_trash",
                disabled,
                act(move |this, window, cx| {
                    // The catalog id is stable across wording changes; tests assert it.
                    this.log.event("click", &format!("menu item {label_id}"));
                    if has_children {
                        // A parent opens its submenu and keeps the menu open.
                        a(this, window, cx);
                        return;
                    }
                    this.open_menu = None;
                    this.open_submenu = None;
                    a(this, window, cx);
                }),
                cx,
            );
            if has_children {
                row = row.child(icon_element("chevron-right", p.muted, 12.0));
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
            .absolute()
            .left_full()
            .top(px(0.))
            .min_w(px(220.))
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
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface));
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
                act(move |this, window, cx| {
                    this.log.event("click", &format!("menu item {label_id}"));
                    this.open_menu = None;
                    this.open_submenu = None;
                    a(this, window, cx);
                }),
                cx,
            ));
        }
        column.into_any_element()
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
                        this.open_menu = None;
                        this.open_vault_at(root.clone(), true, window, cx);
                    }),
                    cx,
                )
                .role(Role::MenuItem)
                .aria_label(row.name.clone())
                .h(px(26. * self.metrics.ui_scale))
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
