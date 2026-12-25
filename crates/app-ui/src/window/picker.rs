//! The vault picker (D250, D251): the screen a window shows with no vault, or over a vault after
//! Vault → Switch vault…. It offers Open folder as vault…, Create new vault… and the recent vaults
//! with their last-opened dates. Nothing of the hidden editor is drawn or reachable while it shows.

use super::*;

/// One recent vault as the picker and the Vault menu show it.
pub(super) struct RecentRow {
    pub(super) root: PathBuf,
    pub(super) name: String,
    pub(super) path: String,
    pub(super) opened: Option<String>,
    pub(super) missing: bool,
}

/// The picker column's width and the share of the window height above it (D251).
const PICKER_WIDTH: f32 = 560.0;
const PICKER_TOP_SHARE: f32 = 0.12;
/// The height of the vault switcher's row at the foot of the Files panel, at UI scale 1.
const VAULT_ROW_PX: f32 = 36.0;
/// How many characters of a row's path are shown before its middle is elided.
const PICKER_PATH_CHARS: usize = 64;

impl RootView {
    /// Whether the window shows the picker: it has no vault, or Switch vault is showing it. A loose
    /// tab is content even without a vault, so the no-vault picker gives way to it (D279); Switch
    /// vault's picker is a modal over the open vault and always shows.
    pub(super) fn picker_active(&self) -> bool {
        let shows_loose = self
            .tabs
            .tabs()
            .iter()
            .chain(self.other.iter().flat_map(|other| other.tabs.tabs().iter()))
            .any(|tab| tab.payload.loose.is_some());
        match &self.picker {
            Some(picker) => picker.back_to.is_some() || !shows_loose,
            // Before the window has a vault it draws the picker; the tab list is the only content
            // it has, so a loose tab takes over.
            None => self.window_id.is_none() && !shows_loose,
        }
    }

    /// Show the picker. `back_to` is the vault the window keeps showing underneath (Switch vault);
    /// `None` when the window has no vault.
    pub(super) fn enter_picker(&mut self, back_to: Option<String>) {
        let switching = back_to.is_some();
        self.picker = Some(PickerState {
            selected: 0,
            back_to,
        });
        self.close_menu();
        self.vault_menu_open = false;
        self.context_menu = None;
        self.pdf_tool_menu = None;
        self.overlay = None;
        // SET-6: the picker replaces the window, so the Settings popup goes with it.
        self.settings_open = false;
        self.status = self.msg("picker.status");
        self.log.event("vault", "vault picker shown");
        if !switching {
            self.log.event("vault", "toolbar hidden: no vault");
        }
    }

    /// The recent vaults, newest first, with their labels (D251). `skip_current` leaves out the vault
    /// this window shows; `skip_missing` leaves out folders that are gone (the Vault menu does both).
    pub(super) fn recent_rows(&self, skip_current: bool, skip_missing: bool) -> Vec<RecentRow> {
        let now = regolith_markdown_workspace::Clock::now(&SystemClock);
        let current = (self.window_id.is_some()).then(|| self.vault_root.clone());
        self.ws
            .borrow()
            .recent_vault_entries()
            .into_iter()
            .filter(|r| !(skip_current && current.as_ref() == Some(&r.root)))
            .map(|r| {
                let missing = !r.root.is_dir();
                RecentRow {
                    name: r
                        .root
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| r.root.display().to_string()),
                    path: crate::recents::middle_ellipsis(&r.root, PICKER_PATH_CHARS),
                    opened: r
                        .last_opened
                        .map(|last| crate::recents::opened_label(last, now)),
                    missing,
                    root: r.root,
                }
            })
            .filter(|r| !(skip_missing && r.missing))
            .collect()
    }

    /// Open recent row `index` of the picker. A missing folder only says so (D251).
    pub(super) fn picker_open_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.recent_rows(false, false);
        let Some(row) = rows.get(index) else {
            return;
        };
        if let Some(picker) = self.picker.as_mut() {
            picker.selected = index;
        }
        if row.missing {
            self.log.event(
                "vault",
                &format!("picker row missing {}", row.root.display()),
            );
            self.status = self.msg("picker.not_there");
            cx.notify();
            return;
        }
        self.log
            .event("vault", &format!("picker opens {}", row.root.display()));
        self.open_vault_at(row.root.clone(), true, window, cx);
    }

    /// Remove recent row `index` from the list, from the picker or Settings (D251).
    pub(super) fn forget_recent_vault(&mut self, root: &std::path::Path, cx: &mut Context<Self>) {
        match self.ws.borrow_mut().forget_recent(root) {
            Ok(()) => {
                self.log
                    .event("vault", &format!("recent removed {}", root.display()));
                self.status = self.msg("picker.removed");
            }
            Err(error) => {
                self.log.event(
                    "error",
                    &format!("the recent vault was not removed: {error:?}"),
                );
                self.status = self.failure_text(&error);
            }
        }
        let count = self.ws.borrow().recent_vault_entries().len();
        if let Some(picker) = self.picker.as_mut() {
            picker.selected = picker.selected.min(count.saturating_sub(1));
        }
        cx.notify();
    }

    /// Switch mode's Back: the window shows its vault again, unchanged.
    pub(super) fn picker_back(&mut self, cx: &mut Context<Self>) {
        if self.window_id.is_none() {
            return;
        }
        self.picker = None;
        self.status.clear();
        self.log.event("vault", "vault picker back");
        cx.notify();
    }

    /// Vault → Switch vault…: the picker over this window's vault, which stays open until another
    /// vault is chosen.
    pub(super) fn switch_vault(&mut self, cx: &mut Context<Self>) {
        let name = self.vault_name();
        if self.window_id.is_none() {
            return;
        }
        self.enter_picker(Some(name));
        cx.notify();
    }

    /// The vault switcher (owner, 2026-12-25): the open vault's name at the foot of the Files panel, where
    /// Obsidian has it. A press lists the known vaults above it. `rail` is the folded panel's icon alone.
    pub(super) fn vault_switcher(&self, rail: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let open = self.vault_menu_open;
        let press = act(|this, _window, cx| {
            this.log.event("click", "vault switcher");
            this.close_menu();
            this.context_menu = None;
            this.file_menu = None;
            this.vault_menu_open = !this.vault_menu_open;
            cx.notify();
        });
        // No tooltip over the open list's own foot.
        let mut state = ButtonState::on(open);
        if !open {
            state = state.tip(self.msg("vaults.switch"));
        }
        let foot = div()
            .h(px(VAULT_ROW_PX * unit))
            .w_full()
            .flex_none()
            .px(px(if rail { 3. } else { 6. } * unit))
            .flex()
            .items_center()
            .justify_center()
            .border_t_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.chrome));
        if rail {
            return foot
                .child(self.button(
                    "vault-switcher",
                    Content::Icon("folder"),
                    Variant::Toggle,
                    Size::Sm,
                    state,
                    press,
                    cx,
                ))
                .into_any_element();
        }
        let ink = if open { p.on_accent } else { p.text };
        foot.child(
            self.button(
                "vault-switcher",
                Content::Label(String::new()),
                Variant::Toggle,
                Size::Md,
                state,
                press,
                cx,
            )
            .aria_label(self.vault_name())
            .w_full()
            .min_w(px(0.))
            .justify_start()
            .child(icon_element("folder", ink, 17.0 * unit))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(self.vault_name()),
            )
            .child(icon_element("chevron-up", ink, 15.0 * unit)),
        )
        .into_any_element()
    }

    /// The list over the switcher: every known vault with the open one marked, then the ways to another
    /// folder. A press anywhere else closes it and does nothing more.
    pub(super) fn vault_menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.vault_menu_open || self.picker_active() {
            return None;
        }
        let p = self.palette;
        let m = self.metrics;
        let unit = m.ui_scale;
        let mut column = div()
            .id("vault-menu")
            .role(Role::Menu)
            .absolute()
            .left(px(6. * unit))
            .bottom(px((26. + VAULT_ROW_PX) * unit + 4.))
            .w(px(340. * unit))
            .p(px(4.))
            .occlude()
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .flex()
            .flex_col()
            .border_1()
            .rounded(m.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface))
            .child(self.menu_caption(&self.msg("vaults.caption")));
        for (k, row) in self
            .recent_rows(false, true)
            .into_iter()
            .take(12)
            .enumerate()
        {
            let here = row.root == self.vault_root;
            let root = row.root.clone();
            let note = if here {
                Some(self.msg("vaults.current"))
            } else {
                row.opened
            };
            column = column.child(
                self.menu_row(
                    ("vault-choice", k),
                    row.name,
                    note,
                    false,
                    false,
                    Some(here),
                    act(move |this, window, cx| {
                        this.vault_menu_open = false;
                        this.log.event("click", &format!("vault switcher row {k}"));
                        if root != this.vault_root {
                            this.open_vault_at(root.clone(), true, window, cx);
                        }
                        cx.notify();
                    }),
                    cx,
                )
                .aria_selected(here),
            );
        }
        column = column.child(self.menu_separator());
        type Choice = fn(&mut RootView, &mut Window, &mut Context<RootView>);
        let choices: [(&'static str, &str, Choice); 3] = [
            ("vault-menu-open", "picker.open", |t, w, c| {
                t.choose_vault(true, w, c)
            }),
            ("vault-menu-new", "picker.create", |t, w, c| {
                t.create_vault(w, c)
            }),
            ("vault-menu-manage", "vaults.manage", |t, w, c| {
                t.open_settings_at(SettingsPage::Vault, w, c)
            }),
        ];
        for (id, label, run) in choices {
            column = column.child(self.menu_row(
                id,
                self.msg(label),
                None,
                false,
                false,
                None,
                act(move |this, window, cx| {
                    this.vault_menu_open = false;
                    this.log.event("click", id);
                    run(this, window, cx);
                    cx.notify();
                }),
                cx,
            ));
        }
        Some(
            div()
                .id("vault-menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .capture_any_mouse_down(
                    cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.vault_menu_open = false;
                        this.log.event("click", "vault list closed");
                        cx.notify();
                    }),
                )
                .child(column.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    /// Show a folder in the desktop's file manager (VAULT-5) through GPUI's `reveal_path`, which
    /// asks the desktop portal's OpenDirectory for that local folder. No URL is built and no opener
    /// program is spawned by the window (REQ-OFF-1, D184). `REGOLITH_NO_REVEAL` is the real-window
    /// harness's seam: it has no desktop, so the request is only logged.
    pub(super) fn reveal_in_file_manager(
        &mut self,
        folder: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        self.log
            .event("vault", &format!("reveal {}", folder.display()));
        if !folder.is_dir() {
            self.status = self.msgf(
                "status.reveal_failed",
                &[("reason", &format!("{} is not a folder", folder.display()))],
            );
        } else if std::env::var_os("REGOLITH_NO_REVEAL").is_none() {
            cx.reveal_path(folder);
        }
        cx.notify();
    }

    /// The vault folder's name, for the Files header and the picker's Back button (VAULT-4).
    pub(super) fn vault_name(&self) -> String {
        self.vault_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.vault_root.display().to_string())
    }

    /// A key while the picker shows: Up and Down move the selection, Enter opens, Delete removes and
    /// Escape goes back in Switch mode. Returns whether the key was the picker's.
    pub(super) fn picker_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.ws.borrow().recent_vault_entries().len();
        let selected = self.picker.as_ref().map_or(0, |p| p.selected);
        match key {
            "up" | "down" => {
                let next = if key == "up" {
                    selected.saturating_sub(1)
                } else {
                    (selected + 1).min(count.saturating_sub(1))
                };
                self.picker
                    .get_or_insert_with(PickerState::default)
                    .selected = next;
                cx.notify();
                true
            }
            "enter" => {
                self.picker_open_row(selected, window, cx);
                true
            }
            "delete" => {
                if let Some(row) = self.recent_rows(false, false).get(selected) {
                    let root = row.root.clone();
                    self.forget_recent_vault(&root, cx);
                }
                true
            }
            "escape" => {
                self.picker_back(cx);
                true
            }
            _ => false,
        }
    }

    /// The picker's centre column (D251): Back (Switch mode), the logo and name, the two actions,
    /// then the recent vaults.
    pub(super) fn picker_pane(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = &self.metrics;
        let selected = self.picker.as_ref().map_or(0, |s| s.selected);
        let back_to = self.picker.as_ref().and_then(|s| s.back_to.clone());
        let rows = self.recent_rows(false, false);
        let top = f32::from(window.viewport_size().height) * PICKER_TOP_SHARE;
        let mut column = div()
            .id("vault-picker")
            .w(px(PICKER_WIDTH))
            .max_w_full()
            .flex()
            .flex_col();
        if let Some(name) = back_to {
            let label = self.msgf("picker.back", &[("name", &name)]);
            column = column.child(div().flex().flex_row().mb(m.space(3)).child(self.button(
                "picker-back",
                Content::Label(label),
                Variant::Ghost,
                Size::Md,
                ButtonState::default(),
                act(|this, _window, cx| {
                    this.log.event("click", "picker back");
                    this.picker_back(cx);
                }),
                cx,
            )));
        }
        column = column
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(m.space(2))
                    .child(
                        div()
                            .text_size(logo_size())
                            .line_height(px(36.))
                            .text_color(rgb(p.accent))
                            .child(self.msg("brand.mark")),
                    )
                    .child(
                        div()
                            .text_size(TypeRole::PageTitle.size(m))
                            .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                            .child(self.msg("brand.name")),
                    ),
            )
            .child(
                div()
                    .mt(m.space(3))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(m.space(2))
                    .child(self.button(
                        "picker-open",
                        Content::Label(self.msg("picker.open")),
                        Variant::Primary,
                        Size::Lg,
                        ButtonState::default(),
                        act(|this, window, cx| {
                            this.log.event("click", "picker open folder");
                            this.choose_vault(true, window, cx);
                        }),
                        cx,
                    ))
                    .child(self.button(
                        "picker-create",
                        Content::Label(self.msg("picker.create")),
                        Variant::Secondary,
                        Size::Lg,
                        ButtonState::default(),
                        act(|this, window, cx| {
                            this.log.event("click", "picker create vault");
                            this.create_vault(window, cx);
                        }),
                        cx,
                    )),
            )
            .child(
                div()
                    .mt(m.space(4))
                    .mb(m.space(2))
                    .text_size(TypeRole::SectionTitle.size(m))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .child(self.msg("picker.recent").to_uppercase()),
            );
        if rows.is_empty() {
            column = column.child(
                div()
                    .text_size(TypeRole::Row.size(m))
                    .text_color(rgb(p.muted))
                    .child(self.msg("picker.no_recent")),
            );
        }
        let not_found = self.msg("picker.not_found");
        let remove_label = self.msg("picker.remove");
        for (i, row) in rows.into_iter().enumerate() {
            let is_selected = i == selected;
            let group: SharedString = format!("picker-row-{i}").into();
            let root = row.root.clone();
            let name_colour = if row.missing { p.muted } else { p.text };
            let mut name_line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(m.space(1))
                .text_size(TypeRole::Row.size(m))
                .text_color(rgb(name_colour))
                .child(row.name.clone());
            if row.missing {
                name_line = name_line.child(
                    div()
                        .text_size(TypeRole::Caption.size(m))
                        .text_color(rgb(p.muted))
                        .child(not_found.clone()),
                );
            }
            let mut right = div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(m.space(2));
            if let Some(opened) = row.opened.clone() {
                right = right.child(
                    div()
                        .text_size(TypeRole::Caption.size(m))
                        .text_color(rgb(p.muted))
                        .child(opened),
                );
            }
            let remove = self.button(
                ("picker-recent-remove", i),
                Content::Icon("close"),
                Variant::Icon,
                Size::Sm,
                ButtonState {
                    row_action: true,
                    ..Default::default()
                }
                .tip(remove_label.clone()),
                act(move |this, _window, cx| {
                    this.log.event("click", &format!("picker remove {i}"));
                    this.forget_recent_vault(&root, cx);
                }),
                cx,
            );
            // Row actions show on hover and on the selected row (plan §4.4).
            right = right.child(
                remove
                    .opacity(if is_selected { 1.0 } else { 0.0 })
                    .group_hover(group.clone(), |s| s.opacity(1.0)),
            );
            column = column.child(
                self.list_row(
                    ("picker-recent-row", i),
                    true,
                    is_selected,
                    act(move |this, window, cx| {
                        this.log.event("click", &format!("picker recent row {i}"));
                        this.picker_open_row(i, window, cx);
                    }),
                    cx,
                )
                .group(group)
                .role(Role::ListItem)
                .aria_label(row.name.clone())
                .aria_selected(is_selected)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(name_line)
                        .child(
                            div()
                                .text_size(TypeRole::Caption.size(m))
                                .text_color(rgb(p.muted))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(row.path),
                        ),
                )
                .child(right),
            );
        }
        div()
            .id("picker-scroll")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(top))
            .px(m.space(3))
            .child(column)
            .into_any_element()
    }

    /// The whole window while the picker shows (D251): the menu bar, the picker and a status line.
    /// Only the vault actions are wired, so no key reaches the hidden editor or a tab command.
    pub(super) fn picker_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        div()
            .key_context("Root")
            .track_focus(&self.focus)
            // D234: the harness waits for the window to acknowledge each press.
            // D234: every press is acknowledged in the log, in the capture phase so a child
            // that stops propagation (a graph node, a PDF page) cannot hide it. The real-window
            // harness waits for this line before it decides a click was lost.
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                this.input_at.set(Some(Instant::now()));
                let button = match ev.button {
                    MouseButton::Left => "left",
                    MouseButton::Right => "right",
                    MouseButton::Middle => "middle",
                    _ => "other",
                };
                this.log.event(
                    "pointer",
                    &format!(
                        "down {button} at {:.0},{:.0}",
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32()
                    ),
                );
            }))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.input_at.set(Some(Instant::now()));
                let k = &ev.keystroke;
                let m = &k.modifiers;
                let shown = describe_key(
                    &k.key,
                    m.control,
                    m.alt,
                    m.platform,
                    m.function,
                    &k.unparse(),
                );
                this.log
                    .event("key", &format!("{shown} held {}", ev.is_held));
                if k.key.as_str() == "escape" && this.open_menu.is_some() {
                    this.close_menu();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if !(m.control || m.platform || m.alt || m.shift)
                    && this.picker_key(k.key.as_str(), window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenVaultHere, window, cx| {
                this.choose_vault(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenVaultNewWindow, window, cx| {
                this.choose_vault(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewVault, window, cx| this.create_vault(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .on_action(cx.listener(|_this, _: &FocusNext, window, cx| {
                window.focus_next(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|_this, _: &FocusPrev, window, cx| {
                window.focus_prev(cx);
                cx.notify();
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(crate::fonts::BUNDLED_FONT_FAMILY)
            .font_weight(TypeRole::Row.weight(&self.metrics))
            .when_some(self.font_fallbacks.clone(), |mut root, fallbacks| {
                root.text_style().font_fallbacks = Some(fallbacks);
                root
            })
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(self.menu_bar(cx))
            .child(self.picker_pane(window, cx))
            .child(
                // D261: the status line is the same 24 px Caption bar as the main window's, not the
                // old larger body text (SURF-6 review row, VAULT-1…5).
                div()
                    .h(px(24. * self.metrics.ui_scale))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px(px(12. * self.metrics.ui_scale))
                    .border_t_1()
                    .border_color(rgb(p.border_subtle))
                    .bg(rgb(p.surface))
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.status.clone()),
            )
    }
}
