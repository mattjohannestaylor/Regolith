//! The menu bar, its dropdown and the PDF tool dropdown.
//!
//! `menu_definitions` is the one table of ids, labels and actions (D244); the bar, the dropdown,
//! the palette and the registry all read it, so a row cannot drift from its command.

use super::*;

impl RootView {
    /// The single definition of every top-level menu. Both the bar and its dropdown use this, so they cannot
    /// drift apart (A2). Every entry calls the same window method as the key binding and palette command.
    pub(super) fn menu_definitions() -> [MenuDef; 6] {
        [
            (
                MenuId::File,
                "menu.file",
                &[
                    ("menu.new_tab", |t, w, c| t.new_tab(w, c)),
                    ("menu.save", |t, _, c| t.save(c)),
                    ("menu.print", |t, w, c| t.print_note(w, c)),
                    ("menu.close_tab", |t, w, c| {
                        if let Some(id) = t.tabs.active().map(|tab| tab.id) {
                            t.close_tab(id, w, c)
                        }
                    }),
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
                    ("menu.find_pdf", |t, w, c| t.pdf_toggle_find(w, c)),
                    ("menu.formatting", |t, _, c| {
                        t.formatting_open = !t.formatting_open;
                        c.notify();
                    }),
                    ("menu.insert_block", |t, w, c| {
                        t.open_overlay(OverlayKind::Slash, w, c)
                    }),
                ],
            ),
            (
                MenuId::View,
                "menu.view",
                &[
                    ("menu.graph", |t, w, c| {
                        if t.tab().view == TabView::Graph {
                            t.close_graph_tab(w, c)
                        } else {
                            t.open_graph(w, c)
                        }
                    }),
                    ("menu.split_right", |t, w, c| {
                        t.split_active(SplitDirection::Horizontal, None, w, c)
                    }),
                    ("menu.split_down", |t, w, c| {
                        t.split_active(SplitDirection::Vertical, None, w, c)
                    }),
                    ("menu.close_split", |t, w, c| t.close_split(w, c)),
                    ("menu.backlinks", |t, w, c| {
                        t.open_panel_tab(TabView::Backlinks, w, c)
                    }),
                    ("menu.tags", |t, w, c| t.open_panel_tab(TabView::Tags, w, c)),
                    ("menu.tasks", |t, w, c| {
                        t.open_panel_tab(TabView::Tasks, w, c)
                    }),
                    ("menu.bases", |t, w, c| {
                        t.open_panel_tab(TabView::Bases, w, c)
                    }),
                    ("menu.canvas", |t, w, c| t.open_canvas_tab(w, c)),
                    ("diagram.menu_mermaid", |t, w, c| {
                        t.open_diagram_tab(DiagramDoc::Mermaid, String::new(), None, w, c)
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
                    ("diagram.menu_drawio", |t, w, c| {
                        t.open_diagram_tab(
                            DiagramDoc::Drawio,
                            EXAMPLE_DRAWIO.to_string(),
                            None,
                            w,
                            c,
                        )
                    }),
                ],
            ),
            (
                MenuId::Note,
                "menu.note",
                &[
                    ("menu.history", |t, w, c| t.open_history_tab(w, c)),
                    ("menu.trash", |t, w, c| t.open_trash_tab(w, c)),
                    ("menu.move_to_trash", |t, _, c| t.trash_active_note(c)),
                    ("menu.templates", |t, w, c| t.open_templates_tab(w, c)),
                    ("menu.properties", |t, w, c| t.open_properties_tab(w, c)),
                    ("menu.daily_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Daily)
                    }),
                    ("menu.weekly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Weekly)
                    }),
                    ("menu.monthly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Monthly)
                    }),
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
                &[("menu.settings_page", |t, w, c| t.open_settings_tab(w, c))],
            ),
        ]
    }

    /// The action behind a menu row id, from the one table the menu bar and the command registry
    /// both read (item 12). `None` for an id that is not a menu row.
    pub(super) fn menu_action(id: &str) -> Option<MenuAction> {
        Self::menu_definitions()
            .into_iter()
            .flat_map(|(_, _, rows)| rows.iter().copied())
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, action)| action)
    }

    /// The visible menu bar (A2). Only the top-level buttons live here; the dropdown is rendered last by
    /// `menu_dropdown` so the editor and formatting bar cannot paint over it (found by an XTEST capture).
    pub(super) fn menu_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut bar = div()
            .id("menu-bar")
            .role(Role::MenuBar)
            .px(px(12.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_row()
            .items_center()
            .gap_3();
        for (i, (id, label_id, _)) in Self::menu_definitions().iter().enumerate() {
            let open = self.open_menu == Some(*id);
            let label = self.msg(label_id);
            let menu_id = *id;
            bar = bar.child(
                div()
                    .id(("menu", i))
                    .role(Role::MenuItem)
                    .aria_label(label.clone())
                    .aria_expanded(open)
                    .aria_selected(open)
                    .px(px(8.))
                    .py(px(2.))
                    .border_1()
                    .border_color(alpha(p.border, 0))
                    .cursor_pointer()
                    .bg(if open {
                        alpha(p.accent, 56)
                    } else {
                        alpha(p.border, 0)
                    })
                    .hover(|h| h.bg(alpha(p.border, 102)))
                    .text_color(if open { rgb(p.accent) } else { rgb(p.text) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.log.event("click", &format!("menu {menu_id:?}"));
                        this.open_menu = if this.open_menu == Some(menu_id) {
                            None
                        } else {
                            Some(menu_id)
                        };
                        cx.notify();
                    }))
                    .child(label),
            );
        }
        bar.into_any_element()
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
            .top(px(268.))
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
            .absolute()
            .left(px(12. + index as f32 * 74.0))
            .top(px(32.))
            .min_w(px(210.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        // D251: while the picker shows, only the rows that choose a vault do anything.
        let picker = self.picker_active();
        for (key, (label_id, action)) in items.iter().enumerate() {
            if open == MenuId::Vault && *label_id == "menu.switch_vault" {
                column = self.recent_menu_block(column, cx);
            }
            let text = self.msg(label_id);
            let label_id = *label_id;
            let a = *action;
            let disabled = picker && !matches!(label_id, "menu.open_vault" | "menu.new_vault");
            // Destructive rows are the error colour, so a menu is readable at a glance.
            let danger = label_id == "menu.move_to_trash";
            column = column.child(
                div()
                    .id(format!("menu-item-{index}-{key}"))
                    .role(Role::MenuItem)
                    .aria_label(text.clone())
                    .px(px(10.))
                    .py(px(5.))
                    .text_color(rgb(if danger { p.error } else { p.text }))
                    .when(disabled, |row| row.opacity(0.4))
                    .when(!disabled, |row| {
                        row.cursor_pointer()
                            .hover(move |h| h.bg(rgb(if danger { p.selection } else { p.border })))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if disabled {
                            this.log
                                .event("click", &format!("click ignored disabled {label_id}"));
                            return;
                        }
                        // The catalog id is stable across wording changes; tests assert it.
                        this.log.event("click", &format!("menu item {label_id}"));
                        this.open_menu = None;
                        a(this, window, cx);
                    }))
                    .child(text),
            );
        }
        Some(column.into_any_element())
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
        let separator = || {
            div()
                .my(px(4.))
                .h(px(1.))
                .bg(rgb(mix(p.border, p.background, 0.55)))
        };
        column = column.child(separator()).child(
            div()
                .px(px(10.))
                .pt(px(2.))
                .text_size(px(m.type_scale[0]))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child(self.msg("menu.recent_caption").to_uppercase()),
        );
        for (k, row) in self
            .recent_rows(true, true)
            .into_iter()
            .take(10)
            .enumerate()
        {
            let root = row.root.clone();
            column = column.child(
                div()
                    .id(("vault-recent-row", k))
                    .role(Role::MenuItem)
                    .aria_label(row.name.clone())
                    .px(px(10.))
                    .py(px(5.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(move |h| h.bg(rgb(p.border)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log
                            .event("click", &format!("menu item vault.recent {k}"));
                        this.open_menu = None;
                        this.open_vault_at(root.clone(), true, window, cx);
                    }))
                    .child(div().flex_none().child(row.name))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .max_w(px(220.))
                            .text_size(px(m.type_scale[0]))
                            .text_color(rgb(p.muted))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(row.path),
                    )
                    .children(row.opened.map(|opened| {
                        div()
                            .flex_none()
                            .text_size(px(m.type_scale[0]))
                            .text_color(rgb(p.muted))
                            .child(opened)
                    })),
            );
        }
        column.child(separator())
    }
}
