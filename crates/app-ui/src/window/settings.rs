//! The Settings page and its rows.
//!
//! The page replaced the appearance strip as the home for configuration; it stays a child of
//! `window` so it can read the view's theme, log and state without widening them.

use super::*;
use regolith_markdown_workspace::HistoryState as HistoryAvailability;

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

    /// Reload both scale factors from the settings file (another window changed them).
    pub(super) fn load_interface_scale(&mut self, cx: &mut Context<Self>) {
        self.scale = crate::themepref::scales();
        self.apply_current_theme(cx);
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
            .track_scroll(&self.settings_scroll)
            .flex_1()
            // In the row beside the section links the page must be allowed to shrink, or its lines do not wrap.
            .min_w(px(0.))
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

        // D255: every control on this page comes from the component set (`components.rs`): the
        // actions are Secondary buttons, the exclusive choices are radio rows whose circle shows
        // when off (VIS-6). Each takes its id first, which the control inventory reads.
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
                            .w(px(260.))
                            .h(px(26.))
                            .px(px(6.))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .bg(rgb(p.surface))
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
                            Content::Label(label.clone()),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::on(chosen).tip(label),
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
                            Content::Label(label.clone()),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::on(chosen).tip(label),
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
                            this.status = format!("Autosave set to {ms} ms");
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
                            .text_size(self.metrics.text(1))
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
                    .text_size(self.metrics.text(2))
                    .child(self.msg("settings.trash_retention")),
            );
        for (i, (secs, label)) in [
            (3600i64, "1 hour"),
            (24 * 3600, "1 day"),
            (7 * 24 * 3600, "1 week"),
            (30 * 24 * 3600, "1 month"),
            (365 * 24 * 3600, "1 year"),
        ]
        .into_iter()
        .enumerate()
        {
            let chosen = crate::themepref::trash_ttl_secs() == secs;
            // SURF-12: the period people read, not its length in seconds.
            vault_section = vault_section.child(self.choice_row(
                ("settings-trash-ttl", i),
                label.to_string(),
                chosen,
                true,
                Some(format!("{} {label}", self.msg("settings.trash_retention"))),
                act(move |this, _window, cx| {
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
                cx,
            ));
        }
        page = page.child(vault_section);
        // D268: Version history, after Vault. The checkbox reflects this vault, not only the saved
        // preference, because a vault that was never turned on must be turned on here too.
        let hs = crate::themepref::history_settings();
        let enabled_here = matches!(
            self.with_session(|s| s.history_state()),
            Some(HistoryAvailability::On)
        );
        let mut history_section = div()
            .id("settings-history")
            .flex()
            .flex_col()
            .gap(self.metrics.space(2))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight())
                    .child(self.msg("settings.history_section")),
            )
            .child(
                div()
                    .max_w(px(640.))
                    .text_size(self.metrics.text(1))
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
            .child(self.choice_row(
                "settings-history-versions",
                self.msg("settings.history_versions"),
                hs.versions,
                false,
                Some(self.msg("settings.history_versions")),
                act(move |this, _window, cx| {
                    this.set_history_version_flags(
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
                        crate::themepref::set_history_saves,
                        !hs.saves,
                        cx,
                    );
                }),
                cx,
            ))
            .child(
                div()
                    .mt(self.metrics.space(2))
                    .text_size(self.metrics.text(2))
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
                .text_size(self.metrics.text(2))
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
                .max_w(px(640.))
                .text_size(self.metrics.text(1))
                .text_color(rgb(p.muted))
                .child(self.msg("settings.history_retention")),
        );
        page = page.child(history_section);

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
        // SURF-12 (D260): a 160 px column of section links; a click scrolls the page to that section. The page's
        // children are the title, then the five sections, so section `n` is child `n + 1`.
        let links: Vec<AnyElement> = [
            "settings.appearance_section",
            "settings.editor_section",
            "settings.vault_section",
            "settings.history_section",
            "settings.help_section",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let name = self.msg(key);
            let logged = name.clone();
            self.list_row(
                ("settings-section-link", i),
                false,
                false,
                act(move |this, _window, cx| {
                    this.log
                        .event("settings", &format!("section link {logged}"));
                    this.settings_scroll.scroll_to_item(i + 1);
                    cx.notify();
                }),
                cx,
            )
            .role(Role::Link)
            .aria_label(name.clone())
            .child(name)
            .into_any_element()
        })
        .collect();
        div()
            .id("settings-wrap")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(px(160.))
                    .flex_none()
                    .h_full()
                    .pt(self.metrics.space(4))
                    .px(px(8.))
                    .border_r_1()
                    .border_color(rgb(p.border_subtle))
                    .flex()
                    .flex_col()
                    .children(links),
            )
            .child(page)
            .into_any_element()
    }

    /// Apply the saved Version history settings to the open session (D268), without reopening.
    pub(super) fn apply_history_settings(&mut self, cx: &mut Context<Self>) {
        let options = history_options();
        match self.with_session(|s| s.set_history_options(options)) {
            Some(Ok(())) => {
                self.log.event(
                    "settings",
                    &format!(
                        "history applied enabled={} versions={} saves={} interval={} s throttle={} s",
                        options.enabled,
                        options.versions,
                        options.saves,
                        options.version_idle_ms / 1000,
                        options.save_throttle_ms / 1000
                    ),
                );
            }
            Some(Err(error)) => {
                self.status = format!("Version history could not be applied: {error:?}");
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
                    self.status = format!("Version history could not be applied: {error:?}");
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

    /// Write and apply one of the two on/off keys for versions and saves.
    fn set_history_version_flags(
        &mut self,
        write: fn(bool) -> Result<(), String>,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        match write(on) {
            Ok(()) => {
                self.log
                    .event("settings", &format!("history flag set {on}"));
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
