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
                // MENU-1 grouping (plan §4.6): views, panels, splits, diagram editors.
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
                    ("menu.canvas", |t, w, c| t.open_canvas_tab(w, c)),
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
                    ("menu.settings_page", |t, w, c| t.open_settings_tab(w, c)),
                    // D257: the header's Appearance button moved here; its click line came with
                    // it, and Appearance is the top section of the page it opens.
                    ("menu.settings_appearance", |t, w, c| {
                        t.log.event("click", "appearance button");
                        t.open_settings_tab(w, c)
                    }),
                ],
            ),
        ]
    }

    /// The rows a separator follows (MENU-1, plan §4.6). Separators are not rows: they have no id,
    /// no action and no command.
    pub(super) fn menu_separator_after(row: &str) -> bool {
        matches!(
            row,
            "menu.bases"
                | "menu.tags"
                | "menu.close_split"
                | "menu.templates"
                | "menu.monthly_note"
        )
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
                        cx.notify();
                    }),
                    cx,
                )
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_expanded(open)
                .aria_selected(open)
                .px(px(8.))
                .py(px(2.))
                .border_1()
                .rounded(px(self.metrics.radius))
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
                .child(label);
            // The open menu's rows hang under its own title and paint above everything else.
            let title = match open.then(|| self.menu_dropdown(cx)).flatten() {
                Some(dropdown) => div().flex().flex_col().child(title).child(
                    // Anchored at the title's top-left; offset by the title so the rows hang below it.
                    gpui::deferred(
                        gpui::anchored()
                            .offset(gpui::point(px(0.), px(24.)))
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
            .h(px(32.))
            .flex_none()
            .px(px(8.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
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
            let disabled = picker && !matches!(label_id, "menu.open_vault" | "menu.new_vault");
            column = column.child(self.menu_row(
                format!("menu-item-{index}-{key}"),
                self.msg(label_id),
                crate::shortcuts::menu_shortcut(label_id).map(crate::shortcuts::display_key),
                // Destructive rows are the error colour, so a menu is readable at a glance.
                label_id == "menu.move_to_trash",
                disabled,
                act(move |this, window, cx| {
                    // The catalog id is stable across wording changes; tests assert it.
                    this.log.event("click", &format!("menu item {label_id}"));
                    this.open_menu = None;
                    a(this, window, cx);
                }),
                cx,
            ));
            if Self::menu_separator_after(label_id) {
                column = column.child(self.menu_separator());
            }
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
                .h(px(26.))
                .px(px(10.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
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
