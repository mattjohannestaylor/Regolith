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
/// How many characters of a row's path are shown before its middle is elided.
const PICKER_PATH_CHARS: usize = 64;

impl RootView {
    /// Whether the window shows the picker: it has no vault, or Switch vault is showing it.
    pub(super) fn picker_active(&self) -> bool {
        self.window_id.is_none() || self.picker.is_some()
    }

    /// Show the picker. `back_to` is the vault the window keeps showing underneath (Switch vault);
    /// `None` when the window has no vault.
    pub(super) fn enter_picker(&mut self, back_to: Option<String>) {
        let switching = back_to.is_some();
        self.picker = Some(PickerState {
            selected: 0,
            back_to,
        });
        self.open_menu = None;
        self.context_menu = None;
        self.pdf_tool_menu = None;
        self.overlay = None;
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
                self.status = format!("{error:?}");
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

    /// Show a folder in the desktop's file manager (`xdg-open`), fire and forget (VAULT-5). A
    /// failure to start it is logged and shown in the status line. `REGOLITH_OPENER` replaces the
    /// program for the real-window harness, which has no desktop to open.
    pub(super) fn reveal_in_file_manager(
        &mut self,
        folder: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        let opener = std::env::var("REGOLITH_OPENER")
            .ok()
            .filter(|o| !o.is_empty())
            .unwrap_or_else(|| "xdg-open".to_string());
        self.log
            .event("vault", &format!("reveal {}", folder.display()));
        match std::process::Command::new(&opener)
            .arg(folder)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                // Reap it off the UI thread so no zombie is left behind.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(error) => {
                self.log
                    .event("error", &format!("{opener} did not start: {error}"));
                self.status = self.msgf("status.reveal_failed", &[("reason", &error.to_string())]);
            }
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
        let picker_button = |id: &'static str, label: String, primary: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .border_1()
                .rounded(px(m.radius))
                .cursor_pointer()
                .border_color(rgb(if primary { p.accent } else { p.border }))
                .bg(rgb(if primary { p.accent_fill } else { p.surface }))
                .text_color(rgb(if primary { p.on_accent } else { p.text }))
                .hover(move |h| {
                    h.bg(rgb(if primary {
                        mix(p.accent_fill, p.accent, 0.25)
                    } else {
                        mix(p.surface, p.text, 0.06)
                    }))
                })
                .child(label)
        };
        let mut column = div()
            .id("vault-picker")
            .w(px(PICKER_WIDTH))
            .max_w_full()
            .flex()
            .flex_col();
        if let Some(name) = back_to {
            let label = self.msgf("picker.back", &[("name", &name)]);
            column = column.child(
                div().flex().flex_row().mb(px(m.spacing[3])).child(
                    div()
                        .id("picker-back")
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .h(px(26.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .border_1()
                        .rounded(px(m.radius))
                        .border_color(rgb(mix(p.border, p.background, 0.55)))
                        .cursor_pointer()
                        .hover(move |h| h.bg(rgb(mix(p.surface, p.text, 0.06))))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.log.event("click", "picker back");
                            this.picker_back(cx);
                        }))
                        .child(label),
                ),
            );
        }
        column = column
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(m.spacing[2]))
                    .child(
                        div()
                            .text_size(px(32.))
                            .line_height(px(36.))
                            .text_color(rgb(p.accent))
                            .child(self.msg("brand.mark")),
                    )
                    .child(
                        div()
                            .text_size(px(m.type_scale[3]))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.msg("brand.name")),
                    ),
            )
            .child(
                div()
                    .mt(px(m.spacing[3]))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(m.spacing[2]))
                    .child(
                        picker_button("picker-open", self.msg("picker.open"), true).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.log.event("click", "picker open folder");
                                this.choose_vault(true, window, cx);
                            }),
                        ),
                    )
                    .child(
                        picker_button("picker-create", self.msg("picker.create"), false).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.log.event("click", "picker create vault");
                                this.create_vault(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .mt(px(m.spacing[4]))
                    .mb(px(m.spacing[2]))
                    .text_size(px(m.type_scale[2]))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.msg("picker.recent")),
            );
        if rows.is_empty() {
            column = column.child(
                div()
                    .text_size(px(m.type_scale[1]))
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
            let (remove_hover, remove_tip) =
                self.help_tip(&format!("picker-remove-{i}"), remove_label.clone(), p);
            let name_colour = if row.missing { p.muted } else { p.text };
            let mut name_line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(m.spacing[1]))
                .text_size(px(m.type_scale[1]))
                .text_color(rgb(name_colour))
                .child(row.name.clone());
            if row.missing {
                name_line = name_line.child(
                    div()
                        .text_size(px(m.type_scale[0]))
                        .text_color(rgb(p.muted))
                        .child(not_found.clone()),
                );
            }
            let mut right = div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(m.spacing[2]));
            if let Some(opened) = row.opened.clone() {
                right = right.child(
                    div()
                        .text_size(px(m.type_scale[0]))
                        .text_color(rgb(p.muted))
                        .child(opened),
                );
            }
            right = right.child(
                div()
                    .id(("picker-recent-remove", i))
                    .role(Role::Button)
                    .aria_label(format!("{remove_label} {}", row.name))
                    .w(px(22.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .rounded(px(m.radius))
                    .border_color(rgb(mix(p.border, p.background, 0.55)))
                    .cursor_pointer()
                    .opacity(if is_selected { 1.0 } else { 0.0 })
                    .group_hover(group.clone(), |s| s.opacity(1.0))
                    .hover(move |h| h.bg(rgb(mix(p.surface, p.text, 0.06))))
                    .on_hover(remove_hover)
                    .tooltip(remove_tip)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        // A remove click must not also open the row underneath it.
                        cx.stop_propagation();
                        this.log.event("click", &format!("picker remove {i}"));
                        this.forget_recent_vault(&root, cx);
                    }))
                    .child(icon_element("close", p.muted, 14.0)),
            );
            column = column.child(
                div()
                    .id(("picker-recent-row", i))
                    .group(group)
                    .role(Role::ListItem)
                    .aria_label(row.name.clone())
                    .aria_selected(is_selected)
                    .h(px(40.))
                    .px(px(m.spacing[2]))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(m.spacing[2]))
                    .cursor_pointer()
                    .border_l_2()
                    .border_color(if is_selected {
                        rgb(p.accent)
                    } else {
                        alpha(p.accent, 0)
                    })
                    .bg(if is_selected {
                        rgb(p.selection)
                    } else {
                        alpha(p.surface, 0)
                    })
                    .hover(move |h| h.bg(rgb(mix(p.surface, p.text, 0.06))))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("click", &format!("picker recent row {i}"));
                        this.picker_open_row(i, window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(name_line)
                            .child(
                                div()
                                    .text_size(px(m.type_scale[0]))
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
            .px(px(m.spacing[3]))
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.log.event(
                        "pointer",
                        &format!(
                            "down left at {:.0},{:.0}",
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32()
                        ),
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.log.event(
                        "pointer",
                        &format!(
                            "down right at {:.0},{:.0}",
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32()
                        ),
                    );
                }),
            )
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
                    this.open_menu = None;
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
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(self.menu_bar(cx))
            .child(self.picker_pane(window, cx))
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .text_color(rgb(p.muted))
                    .child(self.status.clone()),
            )
            .children(self.menu_dropdown(cx))
    }
}
