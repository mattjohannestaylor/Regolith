//! The Settings popup and its pages (SET-6).
//!
//! One page per section, over the note rather than in a tab, so the note keeps its caret and
//! autosave. It stays a child of `window` so it can read the view's theme, log and state.

use super::*;
use regolith_markdown_workspace::HistoryState as HistoryAvailability;

impl RootView {
    /// Read `fonts.prose` and resolve it to an installed family (D253). An unknown family falls
    /// back to CommitMono and is logged once as `font fallback <name>`.
    pub(super) fn load_prose_font(&mut self, cx: &mut Context<Self>) {
        let setting = crate::themepref::prose_font();
        self.apply_prose_font(&setting, cx);
        self.prose_font_custom = !matches!(setting.as_str(), "" | "serif" | "sans-serif");
    }

    fn apply_prose_font(&mut self, setting: &str, cx: &mut Context<Self>) {
        let installed = cx.text_system().all_font_names();
        let (family, fell_back) = crate::fonts::resolve_prose_family(setting, &installed);
        if fell_back {
            self.log.event("fonts", &format!("font fallback {setting}"));
        }
        self.prose_font = setting.trim().to_string();
        self.prose_family = family.into();
        cx.notify();
    }

    /// Choose the note-text font (D253): saved to `settings.toml` and applied to every window now.
    pub(super) fn set_note_font(&mut self, setting: &str, cx: &mut Context<Self>) {
        let setting = setting.trim().to_string();
        match crate::themepref::set_prose_font(&setting) {
            Ok(()) => {
                self.log
                    .event("settings", &format!("setting fonts.prose = {setting}"));
                self.apply_prose_font(&setting, cx);
                let own = self.window_id;
                let others: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .filter(|(id, _)| Some(**id) != own)
                    .map(|(_, handle)| *handle)
                    .collect();
                for handle in others {
                    let _ = handle.update(cx, |view, _window, cx| view.load_prose_font(cx));
                }
            }
            Err(reason) => {
                self.status = format!("Could not save the setting: {reason}");
                self.log
                    .event("error", &format!("fonts.prose not saved: {reason}"));
            }
        }
        cx.notify();
    }

    /// SET-5: set the text and/or UI scale from the Appearance rows. Writes the chosen key(s) to
    /// `settings.toml`, redraws this window and asks every other window to reload both factors.
    pub(super) fn set_interface_scale(
        &mut self,
        text: Option<f32>,
        ui: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let wrote = match (text, ui) {
            (Some(value), _) => {
                crate::themepref::set_scale(crate::themepref::TEXT_SCALE_KEY, value)
            }
            (None, Some(value)) => {
                crate::themepref::set_scale(crate::themepref::UI_SCALE_KEY, value)
            }
            (None, None) => Ok(()),
        };
        match wrote {
            Ok(()) => {
                if let Some(value) = text {
                    self.scale.text = clamp_scale(value);
                    let pct = (value * 100.0).round() as i32;
                    self.log.event("settings", &format!("text scale {pct} %"));
                }
                if let Some(value) = ui {
                    self.scale.ui = clamp_scale(value);
                    let pct = (value * 100.0).round() as i32;
                    self.log.event("settings", &format!("ui scale {pct} %"));
                }
                self.apply_current_theme(cx);
                let own = self.window_id;
                let others: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .filter(|(id, _)| Some(**id) != own)
                    .map(|(_, handle)| *handle)
                    .collect();
                for handle in others {
                    let _ = handle.update(cx, |view, _window, cx| {
                        view.load_interface_scale(cx);
                    });
                }
            }
            Err(reason) => {
                self.status = format!("Could not save the setting: {reason}");
                self.log
                    .event("error", &format!("interface scale not saved: {reason}"));
            }
        }
        cx.notify();
    }

    /// Set how thick ordinary text is (owner, 2026-12-25): saved, drawn here and in every other window.
    fn set_text_weight(&mut self, weight: u16, cx: &mut Context<Self>) {
        match crate::themepref::set_text_weight(weight) {
            Ok(()) => {
                self.scale.weight = weight;
                self.log.event("settings", &format!("text weight {weight}"));
                self.apply_current_theme(cx);
                let own = self.window_id;
                let others: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .filter(|(id, _)| Some(**id) != own)
                    .map(|(_, handle)| *handle)
                    .collect();
                for handle in others {
                    let _ = handle.update(cx, |view, _window, cx| view.load_interface_scale(cx));
                }
            }
            Err(reason) => self.report_failure("status.setting_failed", "text weight", &reason),
        }
        cx.notify();
    }

    /// Reload both scale factors and the text weight from the settings file (another window changed them).
    pub(super) fn load_interface_scale(&mut self, cx: &mut Context<Self>) {
        self.scale = crate::themepref::scales();
        self.apply_current_theme(cx);
        cx.notify();
    }

    /// SET-6: open the Settings popup on the page it last showed.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(self.settings_page, window, cx);
    }

    /// SET-6: open the popup on a named page. A second open keeps the popup up and logs it.
    pub(super) fn open_settings_at(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            self.log.event("settings", "already open");
        } else {
            self.log.event("settings", "opened the settings page");
        }
        self.settings_open = true;
        self.settings_page = page;
        // Looked for again each time, so a dictionary added since then is in the list.
        self.spelling.found = None;
        // Modal: no menu, overlay or context menu may paint above the card.
        self.overlay = None;
        self.close_menu();
        self.context_menu = None;
        self.pdf_tool_menu = None;
        self.editor().update(cx, |ed, cx| ed.close_menus(cx));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// SET-6: close the popup and give the keyboard back to what was behind it.
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
        self.folder_inputs.clear();
        self.log.event("settings", "settings closed");
        if matches!(self.tab().view, TabView::Note | TabView::Loose) {
            self.editor().update(cx, |ed, cx| ed.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// SET-6: the Settings popup. It is drawn last and returns `None` while closed, so no pane, menu
    /// or dropdown can paint over the card.
    pub(super) fn settings_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings_open {
            return None;
        }
        if self.settings_page == SettingsPage::Vault {
            self.make_folder_inputs(window, cx);
        }
        let p = self.palette;
        let page = self.settings_page;
        let rail: Vec<AnyElement> = SettingsPage::ALL
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let name = self.msg(item.label_key());
                let logged = name.clone();
                self.list_row(
                    ("settings-section-link", i),
                    false,
                    item == page,
                    act(move |this, _window, cx| {
                        this.log
                            .event("settings", &format!("section link {logged}"));
                        this.settings_page = item;
                        cx.notify();
                    }),
                    cx,
                )
                .role(Role::Link)
                .aria_label(name.clone())
                .aria_selected(item == page)
                .child(name)
                .into_any_element()
            })
            .collect();
        let body = match page {
            SettingsPage::Appearance => self.settings_appearance_page(cx),
            SettingsPage::Editor => self.settings_editor_page(cx),
            SettingsPage::Vault => self.settings_vault_page(cx),
            SettingsPage::History => self.settings_history_page(cx),
            SettingsPage::Help => self.settings_help_page(),
        };
        let scroll = self.settings_scrolls[page.index()].clone();
        Some(
            self.clickable(
                "settings-scrim",
                act(|this, window, cx| {
                    this.log.event("settings", "settings closed by the scrim");
                    this.close_settings(window, cx);
                }),
                cx,
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .p(self.metrics.space(4))
            .bg(with_alpha(p.background, 0.6))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("settings-card")
                    .role(Role::Dialog)
                    .occlude()
                    .capture_any_mouse_down(
                        cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w_full()
                    .max_w(px(900. * self.metrics.ui_scale))
                    .h_full()
                    .max_h(px(card_height(
                        f32::from(window.viewport_size().height),
                        self.metrics.ui_scale,
                    )))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .border_1()
                    .rounded(self.metrics.radius())
                    .border_color(rgb(p.border_strong))
                    .bg(rgb(p.surface))
                    .child(
                        div()
                            .w(px(176. * self.metrics.ui_scale))
                            .flex_none()
                            .h_full()
                            .px(self.metrics.space(2))
                            .pt(self.metrics.space(3))
                            .border_r_1()
                            .border_color(rgb(p.border_subtle))
                            .flex()
                            .flex_col()
                            .children(rail),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(48. * self.metrics.ui_scale))
                                    .flex_none()
                                    .px(self.metrics.space(4))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(self.metrics.space(2))
                                    .border_b_1()
                                    .border_color(rgb(p.border_subtle))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(TypeRole::PanelTitle.size(&self.metrics))
                                            .font_weight(TypeRole::PanelTitle.weight(&self.metrics))
                                            // PanelTitle headings are upper case (panel_header);
                                            // the dialog title follows the same rule.
                                            .child(self.msg("settings.title").to_uppercase()),
                                    )
                                    .child(self.button(
                                        "settings-close",
                                        Content::Icon("close"),
                                        Variant::Icon,
                                        Size::Sm,
                                        ButtonState::default().tip(self.msg("settings.close")),
                                        act(|this, window, cx| this.close_settings(window, cx)),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .id("settings-page")
                                    .track_scroll(&scroll)
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .p(self.metrics.space(4))
                                    .flex()
                                    .flex_col()
                                    .gap(px(24. * self.metrics.ui_scale))
                                    .child(body),
                            ),
                    ),
            )
            .into_any_element(),
        )
    }

    /// The Appearance page (SET-6).
    fn settings_appearance_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let summary = self.appearance_summary();
        // D254: sections are titled, not boxed, and separated by space alone.
        let mut appearance = div()
            .id("settings-appearance")
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .text_color(rgb(p.text))
                    .child(self.msg("settings.appearance_section").to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(self.metrics.space(2))
                    .child(div().text_color(rgb(p.text)).child(summary))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(self.metrics.space(2))
                            .child(self.button(
                                "settings-load-theme",
                                Content::Label(self.msg("settings.load_theme")),
                                Variant::Secondary,
                                Size::Md,
                                ButtonState::default().tip(self.msg("settings.load_theme")),
                                act(|this, window, cx| this.load_theme_file(window, cx)),
                                cx,
                            ))
                            .child(self.button(
                                "settings-reset-theme",
                                Content::Label(self.msg("settings.reset_theme")),
                                Variant::Secondary,
                                Size::Md,
                                ButtonState::default().tip(self.msg("settings.reset_theme")),
                                act(|this, _window, cx| this.reset_theme(cx)),
                                cx,
                            )),
                    ),
            );
        // D253: the note-text font. The chrome stays CommitMono whatever is chosen here.
        appearance = appearance.child(
            div()
                .mt(self.metrics.space(2))
                .text_size(TypeRole::Body.size(&self.metrics))
                .child(self.msg("settings.note_font")),
        );
        let custom_chosen = self.prose_font_custom;
        for (i, (value, key)) in [
            ("", "settings.font_commitmono"),
            ("sans-serif", "settings.font_sans"),
            ("serif", "settings.font_serif"),
            ("custom", "settings.font_custom"),
        ]
        .into_iter()
        .enumerate()
        {
            let chosen = if value == "custom" {
                custom_chosen
            } else {
                !custom_chosen && self.prose_font == value
            };
            let label = self.msg(key);
            appearance = appearance.child(self.choice_row(
                ("settings-font", i),
                label.clone(),
                chosen,
                true,
                Some(label),
                act(move |this, window, cx| {
                    if value == "custom" {
                        this.prose_font_custom = true;
                        this.log.event("settings", "note font custom chosen");
                        this.open_prose_font_input(window, cx);
                    } else {
                        this.prose_font_custom = false;
                        this.prose_font_input = None;
                        this.set_note_font(value, cx);
                    }
                    cx.notify();
                }),
                cx,
            ));
        }
        if custom_chosen && let Some(input) = self.prose_font_input.clone() {
            appearance = appearance.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .child(
                        div()
                            .w(px(260. * self.metrics.ui_scale))
                            .h(px(26. * self.metrics.ui_scale))
                            .px(px(6. * self.metrics.ui_scale))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .bg(rgb(p.surface))
                            .track_focus(&input.read(cx).focus_handle(cx))
                            .focus(|s| s.border_color(rgb(p.focus)))
                            .child(input),
                    )
                    .child(self.button(
                        "settings-font-apply",
                        Content::Label(self.msg("settings.font_apply")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default().tip(self.msg("settings.font_apply")),
                        act(|this, _window, cx| this.apply_custom_prose_font(cx)),
                        cx,
                    )),
            );
        }
        // The weight of ordinary text: the three CommitMono ships in. Each button is lettered in its own.
        appearance = appearance.child(
            div()
                .mt(self.metrics.space(3))
                .flex()
                .flex_col()
                .gap(self.metrics.space(1))
                .child(
                    div()
                        .text_size(TypeRole::Body.size(&self.metrics))
                        .child(self.msg("settings.text_weight")),
                )
                .child({
                    let mut row = div().flex().flex_row().gap(self.metrics.space(1));
                    for (i, weight) in crate::themepref::TEXT_WEIGHTS.into_iter().enumerate() {
                        row = row.child(
                            self.button(
                                ("settings-text-weight", i),
                                Content::Label(self.msg(&format!("settings.text_weight_{weight}"))),
                                Variant::Toggle,
                                Size::Sm,
                                ButtonState::on(self.scale.weight == weight),
                                act(move |this, _window, cx| this.set_text_weight(weight, cx)),
                                cx,
                            )
                            .font_weight(gpui::FontWeight(f32::from(weight))),
                        );
                    }
                    row
                }),
        );
        // SET-5: the two interface scales. Percent on screen, fractions in settings.toml. Each is one
        // row of small buttons so both fit on the first screen; the chosen one is filled. The lists
        // stop at the point the fixed frame still holds the type (D275).
        appearance = appearance.child(
            div()
                .mt(self.metrics.space(3))
                .flex()
                .flex_col()
                .gap(self.metrics.space(1))
                .child(
                    div()
                        .text_size(TypeRole::Body.size(&self.metrics))
                        .child(self.msg("settings.text_scale")),
                )
                .child({
                    let mut row = div().flex().flex_row().gap(self.metrics.space(1));
                    for (i, value) in [0.8f32, 0.9, 1.0, 1.1, 1.25, 1.5].into_iter().enumerate() {
                        let chosen = (self.scale.text - value).abs() < 0.001;
                        let label = format!("{} %", (value * 100.0).round() as i32);
                        row = row.child(self.button(
                            ("settings-text-scale", i),
                            Content::Label(label),
                            Variant::Toggle,
                            Size::Sm,
                            ButtonState::on(chosen),
                            act(move |this, _window, cx| {
                                this.set_interface_scale(Some(value), None, cx)
                            }),
                            cx,
                        ));
                    }
                    row
                }),
        );
        appearance = appearance.child(
            div()
                .flex()
                .flex_col()
                .gap(self.metrics.space(1))
                .child(
                    div()
                        .text_size(TypeRole::Body.size(&self.metrics))
                        .child(self.msg("settings.ui_scale")),
                )
                .child({
                    let mut row = div().flex().flex_row().gap(self.metrics.space(1));
                    for (i, value) in [0.9f32, 1.0, 1.1, 1.25].into_iter().enumerate() {
                        let chosen = (self.scale.ui - value).abs() < 0.001;
                        let label = format!("{} %", (value * 100.0).round() as i32);
                        row = row.child(self.button(
                            ("settings-ui-scale", i),
                            Content::Label(label),
                            Variant::Toggle,
                            Size::Sm,
                            ButtonState::on(chosen),
                            act(move |this, _window, cx| {
                                this.set_interface_scale(None, Some(value), cx)
                            }),
                            cx,
                        ));
                    }
                    row
                }),
        );
        appearance = appearance.child(
            div()
                .text_size(TypeRole::Caption.size(&self.metrics))
                .text_color(rgb(p.muted))
                .child(self.msg("settings.scale_hint")),
        );
        appearance.into_any_element()
    }

    /// The Editor page (SET-6).
    fn settings_editor_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut editor_section = div().flex().flex_col().gap(self.metrics.space(2)).child(
            div()
                .text_size(TypeRole::SectionTitle.size(&self.metrics))
                .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                .child(self.msg("settings.editor_section").to_uppercase()),
        );
        for (i, ms) in [500u64, 2000, 5000, 15_000, 300_000]
            .into_iter()
            .enumerate()
        {
            let chosen = self.autosave_ms == ms;
            let label = self.msgf(
                "settings.autosave_after",
                &[("interval", &crate::themepref::autosave_interval_label(ms))],
            );
            editor_section = editor_section.child(self.choice_row(
                ("settings-autosave", i),
                label.clone(),
                chosen,
                true,
                Some(label),
                act(move |this, _window, cx| {
                    match crate::themepref::set_autosave_ms(ms) {
                        Ok(()) => {
                            this.autosave_ms = ms;
                            let own = this.window_id;
                            let others: Vec<_> = this
                                .windows
                                .borrow()
                                .iter()
                                .filter(|(id, _)| Some(**id) != own)
                                .map(|(_, handle)| *handle)
                                .collect();
                            for handle in others {
                                let _ = handle.update(cx, |view, _window, cx| {
                                    view.autosave_ms = ms;
                                    cx.notify();
                                });
                            }
                            this.status = format!(
                                "Autosave set to {}",
                                crate::themepref::autosave_interval_label(ms)
                            );
                        }
                        Err(reason) => {
                            this.status = format!("Could not save the setting: {reason}")
                        }
                    }
                    this.log.event("settings", &format!("autosave {ms} ms"));
                    cx.notify();
                }),
                cx,
            ));
        }
        editor_section = editor_section.child(
            div()
                .pt(self.metrics.space(1))
                .text_size(TypeRole::SectionTitle.size(&self.metrics))
                .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                .child(self.msg("settings.spelling").to_uppercase()),
        );
        let found = self
            .spelling
            .found
            .get_or_insert_with(|| crate::spelling::available(&crate::spelling::folders()))
            .clone();
        let mut choices = vec![
            ("off".to_string(), self.msg("settings.spelling_off")),
            ("auto".to_string(), self.msg("settings.spelling_auto")),
        ];
        choices.extend(
            crate::spelling::distinct(&found)
                .into_iter()
                .map(|f| (f.language.clone(), f.language.replace('_', "-"))),
        );
        for (i, (setting, label)) in choices.into_iter().enumerate() {
            editor_section = editor_section.child(self.choice_row(
                ("settings-spelling", i),
                label.clone(),
                self.spelling.setting == setting,
                true,
                Some(label),
                act(move |this, _window, cx| this.set_spelling(&setting, cx)),
                cx,
            ));
        }
        let folder = crate::spelling::own_folder()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        editor_section = editor_section.child(
            div()
                .text_size(TypeRole::Caption.size(&self.metrics))
                .text_color(rgb(self.palette.muted))
                .child(self.msgf("settings.spelling_hint", &[("folder", &folder)])),
        );
        editor_section.into_any_element()
    }

    /// The Vault page: its path, the actions on it, the log and the trash retention (SET-6).
    fn settings_vault_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // VAULT-5 (D251): the vault's path, with the actions that act on it, and the log's path.
        // Paths are shortened in the middle here, not by the text system: an unbreakable long path
        // otherwise sets the page's minimum width and pushes the right panel off the window.
        let vault = crate::recents::middle_ellipsis(&self.vault_root, 72);
        let log_folder = self
            .log
            .path()
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let vault_root = self.vault_root.clone();
        let reveal_root = self.vault_root.clone();
        let mut vault_section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(1))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .child(self.msg("settings.vault_section").to_uppercase()),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(vault),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(self.metrics.space(2))
                    .child(self.button(
                        "settings-open-vault",
                        Content::Label(self.msg("settings.open_vault")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(|this, _window, cx| {
                            this.log.event("click", "settings open another vault");
                            this.switch_vault(cx);
                        }),
                        cx,
                    ))
                    .child(self.button(
                        "settings-reveal-vault",
                        Content::Label(self.msg("settings.reveal")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            this.log.event("click", "settings reveal vault");
                            this.reveal_in_file_manager(&reveal_root, cx);
                        }),
                        cx,
                    ))
                    .child(self.button(
                        "settings-remove-recent",
                        Content::Label(self.msg("settings.remove_recent")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            this.log.event("click", "settings remove from recents");
                            this.forget_recent_vault(&vault_root, cx);
                        }),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(TypeRole::Body.size(&self.metrics))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(self.msgf(
                                "settings.log_path",
                                &[("path", &crate::recents::middle_ellipsis(&log_folder, 64))],
                            )),
                    )
                    .child(self.button(
                        "settings-reveal-log",
                        Content::Label(self.msg("settings.reveal_log")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            this.log.event("click", "settings reveal log");
                            this.reveal_in_file_manager(&log_folder, cx);
                        }),
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .child(self.msg("settings.trash_retention")),
            );
        for (i, secs) in [
            3600i64,
            24 * 3600,
            7 * 24 * 3600,
            30 * 24 * 3600,
            365 * 24 * 3600,
            crate::themepref::TRASH_KEEP_ALWAYS,
        ]
        .into_iter()
        .enumerate()
        {
            let label = match secs {
                3600 => self.msg("settings.duration.hour"),
                86400 => self.msg("settings.duration.day"),
                604800 => self.msg("settings.duration.week"),
                2592000 => self.msg("settings.duration.month"),
                crate::themepref::TRASH_KEEP_ALWAYS => self.msg("settings.duration.never"),
                _ => self.msg("settings.duration.year"),
            };
            let chosen = crate::themepref::trash_ttl_secs() == secs;
            // SURF-12: the period people read, not its length in seconds.
            vault_section = vault_section.child(self.choice_row(
                ("settings-trash-ttl", i),
                label.clone(),
                chosen,
                true,
                Some(format!(
                    "{} {}",
                    self.msg("settings.trash_retention"),
                    label
                )),
                act(move |this, _window, cx| {
                    this.choose_trash_retention(secs, label.clone(), cx);
                }),
                cx,
            ));
        }
        vault_section
            .child(self.settings_folders(cx))
            .into_any_element()
    }

    /// The Version history page (SET-6).
    fn settings_history_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // D268: Version history, after Vault. The checkbox reflects this vault, not only the saved
        // preference, because a vault that was never turned on must be turned on here too.
        let hs = crate::themepref::history_settings();
        let enabled_here = matches!(
            self.with_session(|s| s.history_state()),
            Some(HistoryAvailability::On)
        );
        // §7's default is "create (after the ask)", read from `history.repository` in settings.
        let create_here = hs.repository;
        let mut history_section = div()
            .id("settings-history")
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .child(self.msg("settings.history_section").to_uppercase()),
            )
            .child(
                div()
                    .max_w(px(640. * self.metrics.ui_scale))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.msg("settings.history_intro")),
            )
            .child(self.choice_row(
                "settings-history-enabled",
                self.msg("settings.history_enabled"),
                enabled_here,
                false,
                Some(self.msg("settings.history_enabled")),
                act(|this, _window, cx| {
                    let on = !matches!(
                        this.with_session(|s| s.history_state()),
                        Some(HistoryAvailability::On)
                    );
                    this.set_history_enabled(on, cx);
                }),
                cx,
            ))
            // D268 §7: the per-vault repository choice. "Create here" is the default until the
            // vault has an answer; "Don't use git" records that answer and detaches this session
            // without deleting a repository that is already there.
            .child(
                div()
                    .mt(self.metrics.space(2))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .child(self.msg("settings.history_repository")),
            )
            .child(self.choice_row(
                ("settings-history-repository", 0usize),
                self.msg("settings.history_repository_create"),
                create_here,
                true,
                Some(self.msg("settings.history_repository_tip")),
                act(|this, _window, cx| this.create_history_repository(cx)),
                cx,
            ))
            .child(self.choice_row(
                ("settings-history-repository", 1usize),
                self.msg("settings.history_repository_dont"),
                !create_here,
                true,
                Some(self.msg("settings.history_repository_tip")),
                act(|this, _window, cx| this.decline_history_repository(cx)),
                cx,
            ))
            .child(self.choice_row(
                "settings-history-versions",
                self.msg("settings.history_versions"),
                hs.versions,
                false,
                Some(self.msg("settings.history_versions")),
                act(move |this, _window, cx| {
                    this.set_history_version_flags(
                        "versions",
                        crate::themepref::set_history_versions,
                        !hs.versions,
                        cx,
                    );
                }),
                cx,
            ))
            .child(self.choice_row(
                "settings-history-saves",
                self.msg("settings.history_saves"),
                hs.saves,
                false,
                Some(self.msg("settings.history_saves")),
                act(move |this, _window, cx| {
                    this.set_history_version_flags(
                        "saves",
                        crate::themepref::set_history_saves,
                        !hs.saves,
                        cx,
                    );
                }),
                cx,
            ))
            // D284: the owner's switch between "git follows saving" and git's own schedule.
            .child(self.choice_row(
                "settings-history-sync",
                self.msg("settings.history_sync"),
                hs.sync_saves,
                false,
                Some(self.msg("settings.history_sync")),
                act(move |this, _window, cx| {
                    this.log.event(
                        "settings",
                        &format!("history sync saves {}", !hs.sync_saves),
                    );
                    this.set_history_version_flags(
                        "sync",
                        crate::themepref::set_history_sync_saves,
                        !hs.sync_saves,
                        cx,
                    );
                }),
                cx,
            ))
            .child(
                div()
                    .mt(self.metrics.space(2))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .child(self.msg("settings.history_interval")),
            );
        for (i, minutes) in [1u64, 5, 10, 30, 60, 120].into_iter().enumerate() {
            let chosen = hs.version_idle_minutes == minutes;
            let label = format!("{minutes} min");
            history_section = history_section.child(self.choice_row(
                ("settings-history-interval", i),
                label,
                chosen,
                true,
                Some(self.msgf(
                    "settings.history_interval",
                    &[("minutes", &minutes.to_string())],
                )),
                act(move |this, _window, cx| {
                    match crate::themepref::set_history_version_idle_minutes(minutes) {
                        Ok(()) => {
                            this.log
                                .event("settings", &format!("history interval {minutes} min"));
                            this.apply_history_settings(cx);
                        }
                        Err(reason) => {
                            this.status = format!("Could not save the setting: {reason}");
                        }
                    }
                    cx.notify();
                }),
                cx,
            ));
        }
        history_section = history_section.child(
            div()
                .mt(self.metrics.space(2))
                .text_size(TypeRole::Body.size(&self.metrics))
                .child(self.msg("settings.history_throttle")),
        );
        for (i, seconds) in [10u64, 30, 60, 120, 300].into_iter().enumerate() {
            let chosen = hs.save_coalesce_seconds == seconds;
            let label = format!("{seconds} s");
            history_section = history_section.child(self.choice_row(
                ("settings-history-throttle", i),
                label.clone(),
                chosen,
                true,
                Some(label),
                act(move |this, _window, cx| {
                    match crate::themepref::set_history_save_coalesce_seconds(seconds) {
                        Ok(()) => {
                            this.log
                                .event("settings", &format!("history save throttle {seconds} s"));
                            this.apply_history_settings(cx);
                        }
                        Err(reason) => {
                            this.status = format!("Could not save the setting: {reason}");
                        }
                    }
                    cx.notify();
                }),
                cx,
            ));
        }
        history_section = history_section.child(
            div()
                .mt(self.metrics.space(2))
                .max_w(px(640. * self.metrics.ui_scale))
                .text_size(TypeRole::Body.size(&self.metrics))
                .text_color(rgb(p.muted))
                .child(self.msg("settings.history_retention")),
        );
        history_section.into_any_element()
    }

    /// The Help page (SET-6).
    fn settings_help_page(&mut self) -> AnyElement {
        let p = self.palette;
        // Owner order, 2026-12-04: the guidance images go; the surfaces they
        // explained are covered by hover labels and this page instead.
        let mut help_section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .child(self.msg("settings.help_section").to_uppercase()),
            )
            .child(
                div()
                    .max_w(px(640. * self.metrics.ui_scale))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.msg("settings.help_intro")),
            );
        for key in [
            "search",
            "sidebar",
            "backlinks",
            "properties",
            "tags",
            "formatting",
        ] {
            help_section = help_section.child(
                div()
                    .max_w(px(640. * self.metrics.ui_scale))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .text_color(rgb(p.text))
                    .child(self.msg(&format!("settings.help_{key}"))),
            );
        }
        help_section = help_section.child(
            div()
                .mt(self.metrics.space(3))
                .text_size(TypeRole::SectionTitle.size(&self.metrics))
                .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                .child(self.msg("settings.shortcuts").to_uppercase()),
        );
        let row_of = |label: String, key: String| {
            div()
                .max_w(px(480. * self.metrics.ui_scale))
                .h(px(28. * self.metrics.ui_scale))
                .px(px(10. * self.metrics.ui_scale))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(rgb(p.border_subtle))
                .text_size(TypeRole::Row.size(&self.metrics))
                .child(label)
                .child(div().text_color(rgb(p.muted)).child(key))
        };
        let submenus = Self::submenu_definitions();
        for (_, title, rows) in Self::menu_definitions() {
            // A submenu's rows are listed after the row that opens it.
            let keys: Vec<(&str, &str)> = rows
                .iter()
                .flat_map(|(id, _)| {
                    let inner = submenus
                        .iter()
                        .find(|(parent, _)| parent == id)
                        .map_or(&[][..], |(_, rows)| *rows);
                    std::iter::once(*id).chain(inner.iter().map(|(id, _)| *id))
                })
                .filter_map(|id| Some((id, crate::shortcuts::menu_shortcut(id)?)))
                .collect();
            if keys.is_empty() {
                continue;
            }
            help_section = help_section.child(self.menu_caption(&self.msg(title)));
            for (id, key) in keys {
                // The key opens Settings on the page it last showed, not on one page.
                let id = if id == "menu.settings_appearance" {
                    "settings.title"
                } else {
                    id
                };
                help_section =
                    help_section.child(row_of(self.msg(id), crate::shortcuts::display_key(key)));
            }
        }
        help_section = help_section.child(self.menu_caption(&self.msg("settings.shortcuts_text")));
        for (id, key) in crate::shortcuts::TEXT_KEYS {
            help_section =
                help_section.child(row_of(self.msg(id), crate::shortcuts::display_key(key)));
        }
        help_section.into_any_element()
    }
    /// Apply the saved Version history settings to the open session (D268), without reopening.
    pub(super) fn apply_history_settings(&mut self, cx: &mut Context<Self>) {
        let options = history_options();
        match self.with_session(|s| s.set_history_options(options)) {
            Some(Ok(())) => {
                self.log.event(
                    "settings",
                    &format!(
                        "history applied enabled={} repository={:?} versions={} saves={} interval={} s throttle={} s",
                        options.enabled,
                        options.repository,
                        options.versions,
                        options.saves,
                        options.version_idle_ms / 1000,
                        options.save_throttle_ms / 1000
                    ),
                );
            }
            Some(Err(error)) => {
                self.status = format!(
                    "Version history could not be applied: {}",
                    self.failure_text(&error)
                );
                self.log
                    .event("error", &format!("history settings failed: {error:?}"));
            }
            None => {}
        }
        cx.notify();
    }

    /// Turn Version history on or off for the open vault (D268).
    fn set_history_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        match crate::themepref::set_history_enabled(on) {
            Ok(()) => {
                self.log.event("settings", &format!("history enabled {on}"));
                // Turning it on creates the repository when there is none, even if the saved
                // preference was already on (a vault that answered **Not now**). Turning it off
                // goes through the ordinary settings path, which detaches without deleting.
                let result = if on {
                    self.with_session(|s| s.enable_history())
                } else {
                    self.with_session(|s| s.set_history_options(history_options()))
                };
                if let Some(Err(error)) = result {
                    self.status = format!(
                        "Version history could not be applied: {}",
                        self.failure_text(&error)
                    );
                    self.log
                        .event("error", &format!("history settings failed: {error:?}"));
                }
            }
            Err(reason) => {
                self.status = format!("Could not save the setting: {reason}");
                self.log
                    .event("error", &format!("history.enabled not saved: {reason}"));
            }
        }
        cx.notify();
    }

    /// Create the vault's own repository and turn version history on (D268 §7, "Create here").
    fn create_history_repository(&mut self, cx: &mut Context<Self>) {
        if let Err(reason) = crate::themepref::set_history_repository(true) {
            self.status = format!("Could not save the setting: {reason}");
            self.log
                .event("error", &format!("history.repository not saved: {reason}"));
            cx.notify();
            return;
        }
        self.apply_history_settings(cx);
        // `set_history_options` re-enables on an off→on change; when the repository choice changes
        // from Don't use git to Create here while history stayed on, it does not, so ask directly.
        if self.with_session(|s| !s.has_vcs()) == Some(true)
            && let Some(Err(error)) = self.with_session(|s| s.enable_history())
        {
            self.status = format!(
                "Version history could not be turned on: {}",
                self.failure_text(&error)
            );
            self.log
                .event("error", &format!("history repository failed: {error:?}"));
            cx.notify();
            return;
        }
        self.status = "Version history is on".to_string();
        self.log.event("settings", "history repository create here");
        self.reload_history(cx);
        cx.notify();
    }

    /// Record "don't use git" and stop using a repository already there, without deleting it
    /// (D268 §7).
    fn decline_history_repository(&mut self, cx: &mut Context<Self>) {
        if let Err(reason) = crate::themepref::set_history_repository(false) {
            self.status = format!("Could not save the setting: {reason}");
            self.log
                .event("error", &format!("history.repository not saved: {reason}"));
            cx.notify();
            return;
        }
        self.apply_history_settings(cx);
        self.status = "Version history stays off".to_string();
        self.log
            .event("settings", "history repository don't use git");
        cx.notify();
    }

    /// Write and apply one of the two on/off keys for versions and saves.
    fn set_history_version_flags(
        &mut self,
        which: &str,
        write: fn(bool) -> Result<(), String>,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        match write(on) {
            Ok(()) => {
                self.log
                    .event("settings", &format!("history flag set {which} {on}"));
                self.apply_history_settings(cx);
            }
            Err(reason) => {
                self.status = format!("Could not save the setting: {reason}");
                self.log
                    .event("error", &format!("history flag not saved: {reason}"));
            }
        }
        cx.notify();
    }

    /// Show the Custom… note-font box, with the current custom family in it.
    fn open_prose_font_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = if matches!(self.prose_font.as_str(), "" | "serif" | "sans-serif") {
            String::new()
        } else {
            self.prose_font.clone()
        };
        let input = cx.new(|cx| TextBox::new(self.msg("settings.font_placeholder"), window, cx));
        input.update(cx, |box_, cx| box_.set_text(&current, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.apply_custom_prose_font(cx);
                }
            },
        )
        .detach();
        input.update(cx, |box_, cx| box_.focus(window, cx));
        self.prose_font_input = Some(input);
    }

    /// Apply the family typed in the Custom… box (Apply or Enter).
    fn apply_custom_prose_font(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.prose_font_input.as_ref() else {
            return;
        };
        let family = input.read(cx).text(cx);
        self.log.event("click", "settings font apply");
        if family.trim().is_empty() {
            return;
        }
        self.set_note_font(&family, cx);
    }
}

/// The tallest the Settings card gets: 620 px, or four fifths of a window that has more room, so a page needs less
/// scrolling at 1920x1080.
fn card_height(window_height: f32, ui_scale: f32) -> f32 {
    (620. * ui_scale).max(window_height * 0.8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_6_the_five_pages_wrap_and_each_title_is_in_the_catalog() {
        let catalog = crate::english_catalog();
        assert_eq!(SettingsPage::ALL.len(), 5);
        assert_eq!(SettingsPage::Appearance.prev(), SettingsPage::Help);
        assert_eq!(SettingsPage::Help.next(), SettingsPage::Appearance);
        assert_eq!(SettingsPage::Editor.prev(), SettingsPage::Appearance);
        for page in SettingsPage::ALL {
            assert!(
                regolith_markdown_app_model::lookup(&catalog, page.label_key()).is_some(),
                "{} has a title",
                page.label_key()
            );
            assert_eq!(SettingsPage::ALL[page.index()], page);
        }
        // The card uses a 1080p window's room, and stays as it was in a small one.
        assert_eq!(card_height(720., 1.), 620.);
        assert_eq!(card_height(1080., 1.), 864.);
        assert_eq!(card_height(720., 1.25), 775.);
    }
}
