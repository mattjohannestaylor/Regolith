//! The Settings page and its rows.
//!
//! The page replaced the appearance strip as the home for configuration; it stays a child of
//! `window` so it can read the view's theme, log and state without widening them.

use super::*;

impl RootView {
    /// Opens the dedicated Settings tab (item 6), replacing the top-of-window appearance strip as the home for
    /// configuration. The strip stays as a shortcut, but the page is the real settings surface.
    pub(super) fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Settings {
            return;
        }
        if self.focus_existing_tab(TabView::Settings, window, cx) {
            return;
        }
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        self.tabs.open(NoteTab {
            open: None,
            editor,
            scroll: ScrollHandle::new(),
            pdf: None,
            graph: None,
            history: None,
            trash: None,
            attachment: None,
            diagram: None,
            panel: None,
            foreign: None,
            view: TabView::Settings,
            collapsed: BTreeSet::new(),
        });
        self.log.event("settings", "opened the settings page");
        self.focus.focus(window, cx);
        cx.notify();
    }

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

    /// The settings page: appearance, editor and vault sections with controls that write through to settings.toml.
    pub(super) fn settings_pane(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut page = div()
            .id("settings-page")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            // The 1920x1080 review found the Help lines ran the full width of a 1360 px centre
            // column (about 150 characters). Cap the page at the 1280 window's centre width and
            // centre it, so the 1280 layout and every measured XTEST coordinate stay identical.
            .max_w(px(1020.))
            .mx_auto()
            .p(self.metrics.space(4))
            .flex()
            .flex_col()
            // D254: 24 px between sections, no boxes.
            .gap(px(24.))
            .child(
                div()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .font_weight(TypeRole::PageTitle.weight())
                    .child(self.msg("settings.title")),
            );

        // D232: the Settings page is on the shared component seam. The group is GPUI Kit's
        // `GroupBox`; its actions are `kit_action_button`; the exclusive rows below are
        // `kit_radio_row`. All of them take the constructor id, which the control inventory reads
        // from the helper call sites, and carry the app's native measured tooltip, attached to the
        // element's interactivity (the kit's own tooltip overlay would need a `gpui_component::Root`
        // this window does not mount). Regolith's palette reaches them through `sync_kit_theme` and
        // the explicit `KitActionStyle` colours.
        let summary = self.appearance_summary();
        let (load_hover, load_tip) =
            self.help_tip("settings-load-theme", self.msg("settings.load_theme"), p);
        let (reset_hover, reset_tip) =
            self.help_tip("settings-reset-theme", self.msg("settings.reset_theme"), p);
        // D254: sections are titled, not boxed, and separated by space alone.
        let mut appearance = div()
            .id("settings-appearance")
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight())
                    .text_color(rgb(p.text))
                    .child(self.msg("settings.appearance_section")),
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
                            .child(kit_action_button(
                                "settings-load-theme",
                                self.msg("settings.load_theme"),
                                KitActionStyle {
                                    palette: p,
                                    pad: (10., 4.),
                                    radius: self.metrics.radius,
                                },
                                cx,
                                load_hover,
                                Some(load_tip),
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.load_theme_file(window, cx);
                                }),
                            ))
                            .child(kit_action_button(
                                "settings-reset-theme",
                                self.msg("settings.reset_theme"),
                                KitActionStyle {
                                    palette: p,
                                    pad: (10., 4.),
                                    radius: self.metrics.radius,
                                },
                                cx,
                                reset_hover,
                                Some(reset_tip),
                                cx.listener(|this, _, _window, cx| this.reset_theme(cx)),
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
            let (hover, tip) = self.help_tip(&format!("settings-font-{i}"), label.clone(), p);
            appearance = appearance.child(kit_radio_row(
                ("settings-font", i),
                label,
                chosen,
                hover,
                tip,
                cx.listener(move |this, _: &ClickEvent, window, cx| {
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
            ));
        }
        if custom_chosen && let Some(input) = self.prose_font_input.clone() {
            let (apply_hover, apply_tip) =
                self.help_tip("settings-font-apply", self.msg("settings.font_apply"), p);
            appearance = appearance.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .child(
                        div()
                            .w(px(260.))
                            .h(px(26.))
                            .px(px(6.))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .bg(rgb(p.surface))
                            .child(input),
                    )
                    .child(kit_action_button(
                        "settings-font-apply",
                        self.msg("settings.font_apply"),
                        KitActionStyle {
                            palette: p,
                            pad: (10., 4.),
                            radius: self.metrics.radius,
                        },
                        cx,
                        apply_hover,
                        Some(apply_tip),
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.apply_custom_prose_font(cx);
                        }),
                    )),
            );
        }
        page = page.child(appearance);

        let mut editor_section = div().flex().flex_col().gap(self.metrics.space(2)).child(
            div()
                .text_size(TypeRole::SectionTitle.size(&self.metrics))
                .font_weight(TypeRole::SectionTitle.weight())
                .child(self.msg("settings.editor_section")),
        );
        for (i, ms) in [500u64, 2000, 5000, 15_000].into_iter().enumerate() {
            let chosen = self.autosave_ms == ms;
            let label = format!("Autosave after {ms} ms");
            let (hover, tip) = self.help_tip(&format!("settings-autosave-{i}"), label.clone(), p);
            editor_section = editor_section.child(kit_radio_row(
                ("settings-autosave", i),
                label,
                chosen,
                hover,
                tip,
                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    match crate::themepref::set_autosave_ms(ms) {
                        Ok(()) => {
                            this.autosave_ms = ms;
                            this.status = format!("Autosave set to {ms} ms");
                        }
                        Err(reason) => {
                            this.status = format!("Could not save the setting: {reason}")
                        }
                    }
                    this.log.event("settings", &format!("autosave {ms} ms"));
                    cx.notify();
                }),
            ));
        }
        page = page.child(editor_section);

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
        let settings_button = |id: &'static str, label: String| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .flex_none()
                .border_1()
                .rounded(px(self.metrics.radius))
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .cursor_pointer()
                .hover(move |h| h.bg(rgb(mix(p.surface, p.text, 0.06))))
                .child(label)
        };
        let vault_root = self.vault_root.clone();
        let reveal_root = self.vault_root.clone();
        let mut vault_section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(1))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight())
                    .child(self.msg("settings.vault_section")),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(self.metrics.text(1))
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
                    .child(
                        settings_button("settings-open-vault", self.msg("settings.open_vault"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "settings open another vault");
                                this.switch_vault(cx);
                            })),
                    )
                    .child(
                        settings_button("settings-reveal-vault", self.msg("settings.reveal"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "settings reveal vault");
                                this.reveal_in_file_manager(&reveal_root, cx);
                            })),
                    )
                    .child(
                        settings_button(
                            "settings-remove-recent",
                            self.msg("settings.remove_recent"),
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "settings remove from recents");
                                this.forget_recent_vault(&vault_root, cx);
                            },
                        )),
                    ),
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
                            .text_size(self.metrics.text(1))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(self.msgf(
                                "settings.log_path",
                                &[("path", &crate::recents::middle_ellipsis(&log_folder, 64))],
                            )),
                    )
                    .child(
                        settings_button("settings-reveal-log", self.msg("settings.reveal_log"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "settings reveal log");
                                this.reveal_in_file_manager(&log_folder, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(self.metrics.text(2))
                    .child(self.msg("settings.trash_retention")),
            );
        for (i, (secs, label)) in [
            (3600i64, "1 hour"),
            (24 * 3600, "1 day"),
            (7 * 24 * 3600, "7 days"),
            (30 * 24 * 3600, "30 days"),
            (365 * 24 * 3600, "1 year"),
        ]
        .into_iter()
        .enumerate()
        {
            let chosen = crate::themepref::trash_ttl_secs() == secs;
            let text = format!("{label} ({secs} s)");
            let (hover, tip) = self.help_tip(
                &format!("settings-trash-ttl-{i}"),
                format!("{} {label}", self.msg("settings.trash_retention")),
                p,
            );
            vault_section = vault_section.child(kit_radio_row(
                ("settings-trash-ttl", i),
                text,
                chosen,
                hover,
                tip,
                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    match crate::themepref::set_trash_ttl_secs(secs) {
                        Ok(()) => {
                            this.status = format!("Deleted notes now kept for {label}");
                            this.log
                                .event("settings", &format!("trash retention {label}"));
                            // Purge anything that is now past the new retention period.
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            match crate::trash::purge_expired(&this.vault_root, now, secs) {
                                Ok(removed) if !removed.is_empty() => {
                                    this.log.event(
                                        "trash",
                                        &format!("timer purged {} notes", removed.len()),
                                    );
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    this.log.event("error", &format!("trash purge failed: {e}"))
                                }
                            }
                        }
                        Err(reason) => {
                            this.status = format!("Could not save the setting: {reason}")
                        }
                    }
                    cx.notify();
                }),
            ));
        }
        page = page.child(vault_section);

        // Owner order, 2026-12-04: the guidance images go; the surfaces they
        // explained are covered by hover labels and this page instead.
        let mut help_section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight())
                    .child(self.msg("settings.help_section")),
            )
            .child(
                div()
                    .max_w(px(640.))
                    .text_size(self.metrics.text(1))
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
                    .max_w(px(640.))
                    .text_size(self.metrics.text(1))
                    .text_color(rgb(p.text))
                    .child(self.msg(&format!("settings.help_{key}"))),
            );
        }
        page = page.child(help_section);
        page.into_any_element()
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
