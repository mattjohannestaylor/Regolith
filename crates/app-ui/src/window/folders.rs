//! The Folders part of the Vault page in Settings: a box for each folder, and what they lead to.

use super::*;
use crate::folders::{FolderKey, Folders, save};
use regolith_markdown_vault_core::daily_note_path;

/// The keys that edit a text together with Ctrl.
const EDIT_KEYS: [&str; 14] = [
    "a",
    "c",
    "v",
    "x",
    "z",
    "y",
    "left",
    "right",
    "home",
    "end",
    "backspace",
    "delete",
    "insert",
    "enter",
];

impl RootView {
    /// The boxes hold what is saved each time Settings opens or the vault changes.
    pub(super) fn make_folder_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.folder_inputs.is_empty() {
            return;
        }
        self.folder_problem = None;
        for key in FolderKey::ALL {
            let placeholder = self.msg(key.placeholder_key());
            let text = self.vault_folders.get(key).to_string();
            let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
            input.update(cx, |box_, cx| box_.set_text(&text, cx));
            cx.subscribe(
                &input,
                |this: &mut RootView, _, event: &TextBoxEvent, cx| match event {
                    TextBoxEvent::Submit => this.apply_folders(cx),
                    TextBoxEvent::Changed => {
                        this.folder_problem = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            self.folder_inputs.push((key, input));
        }
    }

    /// Whether the keyboard is in one of the boxes of Settings.
    pub(super) fn settings_box_focused(&self, window: &Window, cx: &App) -> bool {
        self.folder_box_focused(window, cx) || self.font_box_focused(window, cx)
    }

    /// Escape in a box: the keyboard goes back to the page, and an unfinished Custom font choice is dropped
    /// (left selected with no box, its row looked stuck open).
    pub(super) fn leave_settings_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_box_focused(window, cx) {
            self.prose_font_input = None;
            self.prose_font_custom =
                !matches!(self.prose_font.as_str(), "" | "serif" | "sans-serif");
        }
        self.log.event("settings", "left the box");
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn font_box_focused(&self, window: &Window, cx: &App) -> bool {
        self.prose_font_input
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Keys while Settings or a question is in front. A key with a command is given to the command before the
    /// window sees it, so without this a shortcut would act on what is behind.
    pub(super) fn modal_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompt.is_none() && !self.settings_open && self.formula.is_none() {
            return;
        }
        let formula = self.prompt.is_none() && !self.settings_open;
        if formula && self.formula_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        let m = &key.modifiers;
        let name = key.key.as_str();
        let in_box = formula || (self.settings_open && self.settings_box_focused(window, cx));
        if self.prompt.is_none() && in_box {
            let edits = (m.control || m.platform) && !m.alt && EDIT_KEYS.contains(&name);
            if edits {
                return;
            }
            match name {
                // The box's own command for the key must not run; the window's key handler still sees the
                // key and leaves the box (`leave_settings_box`).
                "escape" | "up" | "down" if !formula => {
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        let function = name.len() > 1
            && name.starts_with('f')
            && name[1..].chars().all(|c| c.is_ascii_digit());
        let shortcut = m.control || m.platform || m.alt || function;
        // The Settings shortcut itself says in the log that the page is open already.
        let opens_settings =
            self.settings_open && self.prompt.is_none() && m.control && m.alt && name == "s";
        if shortcut && !opens_settings {
            let shown = describe_key(
                name,
                m.control,
                m.alt,
                m.platform,
                m.function,
                &key.unparse(),
            );
            let place = if self.prompt.is_some() {
                "prompt"
            } else if formula {
                "formula"
            } else {
                "settings"
            };
            self.log.event(place, &format!("key ignored {shown}"));
            cx.stop_propagation();
        }
    }

    fn folder_box_focused(&self, window: &Window, cx: &App) -> bool {
        self.folder_inputs
            .iter()
            .any(|(_, input)| input.read(cx).focus_handle(cx).is_focused(window))
    }

    fn folders_typed(&self, cx: &App) -> Result<Folders, &'static str> {
        let texts: Vec<(FolderKey, String)> = self
            .folder_inputs
            .iter()
            .map(|(key, input)| (*key, input.read(cx).text(cx)))
            .collect();
        Folders::typed(&texts)
    }

    fn apply_folders(&mut self, cx: &mut Context<Self>) {
        self.log.event("click", "settings folders apply");
        self.folder_problem = None;
        let result = self
            .folders_typed(cx)
            .map_err(|key| self.msg(key))
            .and_then(|folders| self.use_folders(&folders).map(|()| folders));
        match result {
            Ok(folders) => {
                for (key, input) in &self.folder_inputs {
                    let text = folders.get(*key).to_string();
                    input.update(cx, |box_, cx| box_.set_text(&text, cx));
                }
                self.log.event(
                    "settings",
                    &format!(
                        "folders saved: daily {:?} {:?}, template {:?}, templates {:?}, added files {:?}",
                        folders.get(FolderKey::Daily),
                        folders.get(FolderKey::DailyFormat),
                        folders.get(FolderKey::DailyTemplate),
                        folders.get(FolderKey::Templates),
                        folders.attachments(),
                    ),
                );
                self.vault_folders = folders;
                self.status = self.msg("settings.folder_saved");
            }
            Err(reason) => {
                self.log
                    .event("settings", &format!("folders not saved: {reason}"));
                self.folder_problem = Some(reason);
            }
        }
        cx.notify();
    }

    /// Keep the folders in the vault and use them from now on.
    fn use_folders(&mut self, folders: &Folders) -> Result<(), String> {
        if let Some(template) = folders.daily_template()
            && !self.vault_root.join(template.as_str()).is_file()
        {
            return Err(self.msgf(
                "settings.folder_no_template",
                &[("path", template.as_str())],
            ));
        }
        save(&self.vault_root, folders)?;
        let templates = match folders.get(FolderKey::Templates) {
            "" => SessionOptions::default().template_folder,
            folder => folder.to_string(),
        };
        let used = self
            .with_session(|s| s.set_folders(folders.daily(), folders.daily_template(), &templates));
        match used {
            Some(Err(error)) => Err(self.failure_text(&error)),
            _ => Ok(()),
        }
    }

    pub(super) fn settings_folders(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let typed = self.folders_typed(cx);
        let changed = typed.as_ref().ok() != Some(&self.vault_folders);
        let mut section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(1))
            .mt(self.metrics.space(3))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                    .child(self.msg("settings.folders").to_uppercase()),
            );
        for (key, input) in self.folder_inputs.clone() {
            // Beside the last box, so that the line below can grow without moving it.
            let apply = (Some(&key) == FolderKey::ALL.last()).then(|| {
                self.button(
                    "settings-folders-apply",
                    Content::Label(self.msg("settings.font_apply")),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::disabled(!changed),
                    act(|this, _window, cx| this.apply_folders(cx)),
                    cx,
                )
            });
            section = section.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .child(
                        div()
                            .w(px(170. * unit))
                            .flex_none()
                            .child(self.msg(key.label_key())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .max_w(px(320. * unit))
                            .h(px(26. * unit))
                            .px(px(6. * unit))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .bg(rgb(p.surface))
                            .track_focus(&input.read(cx).focus_handle(cx))
                            .focus(|s| s.border_color(rgb(p.focus)))
                            .child(div().flex_1().min_w(px(0.)).child(input)),
                    )
                    .children(apply),
            );
        }
        // What the texts lead to, while they are typed.
        let (note, bad) = match (&self.folder_problem, &typed) {
            (_, Err(key)) => (self.msg(key), true),
            (Some(problem), _) => (problem.clone(), true),
            (None, Ok(folders)) => {
                let path = daily_note_path(&folders.daily(), crate::folders::today())
                    .map(|path| path.as_str().to_string())
                    .unwrap_or_default();
                (self.msgf("settings.folder_hint", &[("path", &path)]), false)
            }
        };
        section
            .child(
                div()
                    .max_w(px(640. * unit))
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(if bad { p.error } else { p.muted }))
                    .child(note),
            )
            .into_any_element()
    }
}
