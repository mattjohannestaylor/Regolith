//! File → Save as: the inline target-path prompt and the per-tab writer.
//!
//! The bar follows the rename and creation prompts: one text box, Enter submits, Esc cancels, and
//! the last refusal stays inline while the box keeps its text. A vault-relative target becomes a
//! vault path; an absolute target outside the vault is accepted for text tabs and notes as a loose
//! file. The target is created with `durable::write_new` (or the session's `new_note` for vault
//! notes and bases), so an existing file is never overwritten. The active tab follows the saved
//! file instead of leaving a stale dirty copy behind; Save (`Ctrl+S`) is unchanged.

use super::*;
use std::path::{Component, Path as StdPath, PathBuf};

/// Where a Save as writes: a vault path when the target is inside the open vault, or an absolute
/// loose path outside it.
struct SaveTarget {
    vault: Option<VaultPath>,
    absolute: PathBuf,
    display: String,
}

impl SaveTarget {
    fn name(&self) -> String {
        self.vault
            .as_ref()
            .map(|path| path.file_name().to_string())
            .or_else(|| {
                self.absolute
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| self.display.clone())
    }

    fn is_vault(&self) -> bool {
        self.vault.is_some()
    }
}

/// The extension of a file name without its dot, when it has one.
fn extension_of_path(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_string())
}

/// Trim and check the typed name, appending `current_extension` when the final component omits an
/// extension. The error is a catalog key.
fn normalise_save_name(raw: &str, current_extension: Option<&str>) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("save_as.empty");
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return Err("save_as.invalid");
    }
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    if name.is_empty() || name == "." || name == ".." || name.ends_with('.') {
        return Err("save_as.invalid");
    }
    if name.starts_with('.') {
        return Err("save_as.hidden");
    }
    if name.chars().any(|character| character.is_control()) {
        return Err("save_as.invalid");
    }
    let has_extension = name
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && !extension.is_empty());
    if has_extension {
        return Ok(trimmed.to_string());
    }
    match current_extension.filter(|extension| !extension.is_empty()) {
        Some(extension) => Ok(format!("{trimmed}.{extension}")),
        None => Ok(trimmed.to_string()),
    }
}

impl RootView {
    /// Whether the active tab has content Save as can write.
    fn save_as_supported(&self) -> bool {
        match self.tab().view {
            TabView::Note | TabView::Loose => true,
            TabView::Base => self.base.is_some(),
            TabView::Canvas => self.canvas.is_some(),
            TabView::Drawio => self.drawio.is_some(),
            TabView::MermaidEditor | TabView::Excalidraw => self.diagram.is_some(),
            TabView::Pdf => self.pdf.is_some(),
            TabView::Attachment => self.attachment.is_some(),
            _ => false,
        }
    }

    /// The extension a bare name receives when the user omits one.
    fn save_as_current_extension(&self) -> Option<String> {
        match self.tab().view {
            TabView::Note => Some(
                self.open_ref()
                    .and_then(|open| extension_of_path(open.path.as_str()))
                    .unwrap_or_else(|| "md".to_string()),
            ),
            TabView::Loose => self
                .tab()
                .loose
                .as_ref()
                .and_then(|loose| extension_of_path(loose.path.to_string_lossy().as_ref())),
            TabView::Base => Some(
                self.base
                    .as_ref()
                    .and_then(|state| state.path.as_ref())
                    .and_then(|path| extension_of_path(path.as_str()))
                    .unwrap_or_else(|| "base".to_string()),
            ),
            TabView::Canvas => Some(
                self.canvas
                    .as_ref()
                    .and_then(|state| state.path.as_ref())
                    .and_then(|path| extension_of_path(path.as_str()))
                    .unwrap_or_else(|| "canvas".to_string()),
            ),
            TabView::Drawio => Some(
                self.drawio
                    .as_ref()
                    .and_then(|state| state.path.as_ref())
                    .and_then(|path| extension_of_path(path.as_str()))
                    .unwrap_or_else(|| "drawio".to_string()),
            ),
            TabView::MermaidEditor | TabView::Excalidraw => Some(
                self.diagram
                    .as_ref()
                    .and_then(|state| state.path.as_deref().and_then(extension_of_path))
                    .or_else(|| {
                        self.diagram
                            .as_ref()
                            .map(|state| state.extension().to_string())
                    })
                    .unwrap_or_else(|| "mermaid".to_string()),
            ),
            TabView::Pdf => Some(
                self.pdf
                    .as_ref()
                    .and_then(|pane| extension_of_path(pane.path.as_str()))
                    .unwrap_or_else(|| "pdf".to_string()),
            ),
            TabView::Attachment => self
                .attachment
                .as_ref()
                .and_then(|state| extension_of_path(state.path.as_str())),
            _ => None,
        }
    }

    /// The path the prompt starts with: the current file when it has one, otherwise a default name.
    fn save_as_initial_path(&self) -> String {
        match self.tab().view {
            TabView::Note => self
                .open_ref()
                .map(|open| open.path.as_str().to_string())
                .unwrap_or_else(|| "Untitled.md".to_string()),
            TabView::Loose => self
                .tab()
                .loose
                .as_ref()
                .map(|loose| self.display_source_path(&loose.path))
                .unwrap_or_default(),
            TabView::Base => self
                .base
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| path.as_str().to_string())
                .unwrap_or_else(|| "Untitled.base".to_string()),
            TabView::Canvas => self
                .canvas
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| path.as_str().to_string())
                .unwrap_or_else(|| "Untitled.canvas".to_string()),
            TabView::Drawio => self
                .drawio
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| path.as_str().to_string())
                .unwrap_or_else(|| "Untitled.drawio".to_string()),
            TabView::MermaidEditor | TabView::Excalidraw => self
                .diagram
                .as_ref()
                .and_then(|state| state.path.clone())
                .unwrap_or_else(|| {
                    let extension = self
                        .diagram
                        .as_ref()
                        .map(|state| state.extension())
                        .unwrap_or("mermaid");
                    format!("Untitled.{extension}")
                }),
            TabView::Pdf => self
                .pdf
                .as_ref()
                .map(|pane| pane.path.as_str().to_string())
                .unwrap_or_default(),
            TabView::Attachment => self
                .attachment
                .as_ref()
                .map(|state| state.path.as_str().to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn display_source_path(&self, absolute: &StdPath) -> String {
        if self.session_id.is_some()
            && !self.vault_root.as_os_str().is_empty()
            && let Ok(relative) = absolute.strip_prefix(&self.vault_root)
            && !relative.as_os_str().is_empty()
        {
            return relative.to_string_lossy().replace('\\', "/");
        }
        absolute.display().to_string()
    }

    /// The absolute path of the active tab's current file, when it has one.
    fn save_as_source_abs(&self) -> Option<PathBuf> {
        match self.tab().view {
            TabView::Note => self
                .open_ref()
                .map(|open| self.vault_root.join(open.path.as_str())),
            TabView::Loose => self.tab().loose.as_ref().map(|loose| loose.path.clone()),
            TabView::Base => self
                .base
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| self.vault_root.join(path.as_str())),
            TabView::Canvas => self
                .canvas
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| self.vault_root.join(path.as_str())),
            TabView::Drawio => self
                .drawio
                .as_ref()
                .and_then(|state| state.path.as_ref())
                .map(|path| self.vault_root.join(path.as_str())),
            TabView::MermaidEditor | TabView::Excalidraw => self
                .diagram
                .as_ref()
                .and_then(|state| state.path.as_deref())
                .map(|path| {
                    let path = PathBuf::from(path);
                    if path.is_absolute() {
                        path
                    } else {
                        self.vault_root.join(path)
                    }
                }),
            TabView::Pdf => self
                .pdf
                .as_ref()
                .map(|pane| self.vault_root.join(pane.path.as_str())),
            TabView::Attachment => self
                .attachment
                .as_ref()
                .map(|state| self.vault_root.join(state.path.as_str())),
            _ => None,
        }
    }

    /// File → Save as: open the inline path bar over the active tab.
    pub(super) fn begin_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.save_as.as_mut() {
            state.focus_pending = true;
            let input = state.input.clone();
            input.update(cx, |box_, cx| box_.focus(window, cx));
            cx.notify();
            return;
        }
        if !self.save_as_supported() {
            self.log.event("save", "save as: nothing to save");
            self.status = self.msg("save_as.nothing");
            cx.notify();
            return;
        }
        self.close_tab_prompts();
        let placeholder = self.msg("save_as.prompt");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        let initial = self.save_as_initial_path();
        let name = name_range(&initial, false);
        input.update(cx, |box_, cx| {
            box_.set_text(&initial, cx);
            box_.select(name, cx);
        });
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.submit_save_as(cx),
                TextBoxEvent::Cancel => this.cancel_save_as(cx),
                TextBoxEvent::Changed => {
                    if let Some(state) = this.save_as.as_mut()
                        && state.error.take().is_some()
                    {
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
        input.update(cx, |box_, cx| box_.focus(window, cx));
        self.save_as = Some(SaveAsState {
            input,
            error: None,
            focus_pending: true,
        });
        self.log.event("save", "save as bar opened");
        cx.notify();
    }

    fn cancel_save_as(&mut self, cx: &mut Context<Self>) {
        if self.save_as.take().is_some() {
            self.save_as_refocus = true;
            self.log.event("save", "save as cancelled");
            cx.notify();
        }
    }

    fn save_as_refuse(&mut self, message: String, log_line: &str, cx: &mut Context<Self>) {
        if let Some(state) = self.save_as.as_mut() {
            state.error = Some(message.clone());
        }
        self.log
            .event("save", &format!("save as refused: {log_line}: {message}"));
        self.status = message;
        cx.notify();
    }

    /// Resolve the typed name to a vault path or an absolute loose path. `loose_base` is used for a
    /// relative name when no vault is open.
    fn resolve_save_target(
        &self,
        raw: &str,
        current_extension: Option<&str>,
        loose_base: Option<&StdPath>,
    ) -> Result<SaveTarget, String> {
        let normalised =
            normalise_save_name(raw, current_extension).map_err(|key| self.msg(key))?;
        let typed = StdPath::new(&normalised);
        if typed.is_absolute() {
            if typed
                .components()
                .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
            {
                return Err(self.msg("save_as.invalid"));
            }
            if self.session_id.is_some()
                && !self.vault_root.as_os_str().is_empty()
                && let Ok(relative) = typed.strip_prefix(&self.vault_root)
                && !relative.as_os_str().is_empty()
            {
                let relative = relative.to_string_lossy().replace('\\', "/");
                return self.validate_vault_save_target(&relative);
            }
            return Ok(SaveTarget {
                vault: None,
                absolute: typed.to_path_buf(),
                display: typed.display().to_string(),
            });
        }
        if self.session_id.is_some() && !self.vault_root.as_os_str().is_empty() {
            return self.validate_vault_save_target(&normalised);
        }
        let Some(base) = loose_base else {
            return Err(self.msg("save_as.no_vault"));
        };
        if typed
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
        {
            return Err(self.msg("save_as.invalid"));
        }
        let absolute = base.join(typed);
        Ok(SaveTarget {
            vault: None,
            display: absolute.display().to_string(),
            absolute,
        })
    }

    fn validate_vault_save_target(&self, relative: &str) -> Result<SaveTarget, String> {
        let path = VaultPath::new(relative).map_err(|_| self.msg("save_as.invalid"))?;
        if relative.split('/').any(|part| part.starts_with('.')) {
            return Err(self.msg("save_as.hidden"));
        }
        let name = path.file_name();
        if name.contains(['#', '|', '^', '[', ']']) || name.contains("%%") {
            return Err(self.msg("save_as.link_characters"));
        }
        let absolute = self.vault_root.join(path.as_str());
        Ok(SaveTarget {
            vault: Some(path),
            absolute,
            display: relative.to_string(),
        })
    }

    /// Create a new file atomically. Never replaces an existing target.
    fn write_save_as_file(&self, target: &SaveTarget, bytes: &[u8]) -> Result<(), String> {
        if let Some(parent) = target.absolute.parent()
            && !parent.as_os_str().is_empty()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            return Err(self.msgf(
                "save_as.failed",
                &[("name", &target.display), ("reason", &error.to_string())],
            ));
        }
        match crate::durable::write_new(&target.absolute, bytes) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(self.msgf("save_as.exists", &[("name", &target.display)]))
            }
            Err(error) => Err(self.msgf(
                "save_as.failed",
                &[("name", &target.display), ("reason", &error.to_string())],
            )),
        }
    }

    /// Enter in the Save as bar.
    pub(super) fn submit_save_as(&mut self, cx: &mut Context<Self>) {
        let Some(raw) = self
            .save_as
            .as_ref()
            .map(|state| state.input.read(cx).text(cx))
        else {
            return;
        };
        let view = self.tab().view;
        let current_extension = self.save_as_current_extension();
        let loose_base = if self.session_id.is_none() {
            self.tab()
                .loose
                .as_ref()
                .and_then(|loose| loose.path.parent().map(|parent| parent.to_path_buf()))
        } else {
            None
        };
        let target = match self.resolve_save_target(
            &raw,
            current_extension.as_deref(),
            loose_base.as_deref(),
        ) {
            Ok(target) => target,
            Err(message) => {
                self.save_as_refuse(message, &format!("invalid path {raw:?}"), cx);
                return;
            }
        };
        if self
            .save_as_source_abs()
            .is_some_and(|source| source == target.absolute)
        {
            let message = self.msg("save_as.same");
            self.save_as_refuse(message, &format!("same path {}", target.display), cx);
            return;
        }
        if target.absolute.symlink_metadata().is_ok() {
            let message = self.msgf("save_as.exists", &[("name", &target.display)]);
            self.save_as_refuse(message, &format!("exists {}", target.display), cx);
            return;
        }
        let source_display = self.save_as_initial_path();
        let outcome = match view {
            TabView::Loose => self.save_as_loose(&target, cx),
            TabView::Note => self.save_as_note(&target, cx),
            TabView::Base => self.save_as_base(&target, cx),
            TabView::Canvas => self.save_as_canvas(&target, cx),
            TabView::Drawio => self.save_as_drawio(&target, cx),
            TabView::MermaidEditor | TabView::Excalidraw => self.save_as_diagram(&target, cx),
            TabView::Pdf => self.save_as_pdf(&target, cx),
            TabView::Attachment => self.save_as_attachment(&target, cx),
            _ => Err(self.msg("save_as.nothing")),
        };
        match outcome {
            Ok(()) => {
                self.save_as = None;
                self.save_as_refocus = true;
                let name = target.name();
                self.status = self.msgf("save_as.saved", &[("name", &name)]);
                self.log.event(
                    "save",
                    &format!("save as {source_display} -> {}", target.display),
                );
                if target.is_vault() {
                    self.refresh_files();
                }
                cx.notify();
            }
            Err(message) => {
                self.save_as_refuse(message, &target.display, cx);
            }
        }
    }

    fn save_as_loose(&mut self, target: &SaveTarget, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(source) = self.tab().loose.as_ref().map(|_| self.editor()) else {
            return Err(self.msg("save_as.nothing"));
        };
        if !self.push_loose_edits(&source, cx) {
            return Err(self.msg("save_as.failed_read"));
        }
        let Some((old_path, bytes)) = self
            .tab()
            .loose
            .as_ref()
            .map(|loose| (loose.path.clone(), loose.buffer.to_bytes()))
        else {
            return Err(self.msg("save_as.nothing"));
        };
        self.write_save_as_file(target, &bytes)?;
        self.save_failures.remove(&old_path.display().to_string());
        self.save_failures
            .remove(&target.absolute.display().to_string());
        let Some(loose) = self.tab_mut().loose.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        loose.path = target.absolute.clone();
        loose.base = bytes;
        loose.buffer.mark_saved();
        self.outline_cache = None;
        self.refresh_outline(cx);
        Ok(())
    }

    fn save_as_note(&mut self, target: &SaveTarget, cx: &mut Context<Self>) -> Result<(), String> {
        let open_before = self.open_ref().map(|open| (open.path.clone(), open.doc));
        let bytes = if let Some((_, doc)) = open_before.as_ref() {
            let source = self.editor();
            if !self.push_editor_edits(&source, cx) {
                return Err(self.msg("save_as.failed_read"));
            }
            self.with_session(|session| session.editor(*doc).map(|editor| editor.to_bytes()))
                .flatten()
                .ok_or_else(|| self.msg("save_as.failed_read"))?
        } else {
            self.editor().read(cx).text().as_bytes().to_vec()
        };
        if let (Some(vault_path), Some(window_id)) = (target.vault.as_ref(), self.window_id)
            && is_note_path(vault_path.as_str())
        {
            let text = String::from_utf8(bytes).map_err(|_| self.msg("save_as.invalid_text"))?;
            let opened =
                match self.with_session(|session| session.new_note(window_id, vault_path, &text)) {
                    Some(Ok(opened)) => opened,
                    Some(Err(error)) => return Err(self.failure_text(&error)),
                    None => return Err(self.msg("status.no_vault_open")),
                };
            let old = self.tab_mut().open.take();
            let version = self
                .with_session(|session| session.document(opened.doc).map(|doc| doc.version))
                .flatten()
                .unwrap_or_default();
            self.tab_mut().open = Some(OpenNote {
                path: vault_path.clone(),
                doc: opened.doc,
                view: opened.view,
                map: CrMap::default(),
                version,
            });
            if let Some(old) = old {
                self.with_session(|session| {
                    let _ = session.close_view(old.view, Some(UnsavedChoice::Discard));
                });
            }
            self.reload_view(opened.view, cx);
            let folds = self.load_note_folds(vault_path);
            self.editor().update(cx, |editor, cx| {
                editor.set_folded_headings(folds.headings, cx);
                editor.set_callout_folds(
                    folds.callouts.into_iter().map(|c| (c.key, c.collapsed)),
                    cx,
                );
            });
            self.refresh_outline(cx);
            self.collapsed.clear();
            self.follow_active_note(cx);
            if !self.restoring {
                self.save_layout_soon(cx);
            }
            return Ok(());
        }
        // Absolute outside the vault, or a vault path with another extension: save as an editable
        // loose text tab; the active tab follows it.
        let target_name = target.name();
        let buffer = regolith_markdown_text_buffer::open(&bytes).map_err(|error| {
            self.msgf(
                "save_as.failed",
                &[("name", &target_name), ("reason", &format!("{error:?}"))],
            )
        })?;
        let text = buffer.text();
        let map = CrMap::from_session_text(&text);
        let editor_text = sync::editor_text(&text);
        self.write_save_as_file(target, &bytes)?;
        let old = self.tab_mut().open.take();
        if let Some(old) = old {
            self.with_session(|session| {
                let _ = session.close_view(old.view, Some(UnsavedChoice::Discard));
            });
        }
        let tab = self.tab_mut();
        tab.open = None;
        tab.loose = Some(LooseState {
            path: target.absolute.clone(),
            buffer,
            map,
            base: bytes,
        });
        tab.view = TabView::Loose;
        let editor = self.editor();
        editor.update(cx, |editor, cx| {
            editor.set_text(editor_text, cx);
            let _ = editor.take_edits();
        });
        self.sync_block_note_paths();
        self.outline_cache = None;
        self.refresh_outline(cx);
        Ok(())
    }

    fn save_as_base(&mut self, target: &SaveTarget, cx: &mut Context<Self>) -> Result<(), String> {
        if self.base.is_none() {
            return Err(self.msg("save_as.nothing"));
        }
        let source = self.editor();
        if !self.push_editor_edits(&source, cx) {
            return Err(self.msg("save_as.failed_read"));
        }
        let doc = self.open_ref().map(|open| open.doc);
        let text = doc
            .and_then(|doc| {
                self.with_session(|session| session.editor(doc).map(|editor| editor.text()))
            })
            .flatten()
            .unwrap_or_else(|| {
                self.base
                    .as_ref()
                    .map(|state| state.source.clone())
                    .unwrap_or_default()
            });
        let base_source_changed = self
            .base
            .as_mut()
            .is_some_and(|state| state.sync_source_from_editor(&text));
        if base_source_changed {
            self.base_eval_now();
        }
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        let window_id = self
            .window_id
            .ok_or_else(|| self.msg("status.no_vault_open"))?;
        let opened =
            match self.with_session(|session| session.new_note(window_id, vault_path, &text)) {
                Some(Ok(opened)) => opened,
                Some(Err(error)) => return Err(self.failure_text(&error)),
                None => return Err(self.msg("status.no_vault_open")),
            };
        let old = self.tab_mut().open.take();
        let version = self
            .with_session(|session| session.document(opened.doc).map(|doc| doc.version))
            .flatten()
            .unwrap_or_default();
        self.tab_mut().open = Some(OpenNote {
            path: vault_path.clone(),
            doc: opened.doc,
            view: opened.view,
            map: CrMap::default(),
            version,
        });
        if let Some(old) = old {
            self.with_session(|session| {
                let _ = session.close_view(old.view, Some(UnsavedChoice::Discard));
            });
        }
        if let Some(state) = self.base.as_mut() {
            state.sync_path(vault_path.clone());
            state.mark_saved(&text);
        }
        self.reload_view(opened.view, cx);
        self.base_eval_now();
        self.refresh_outline(cx);
        self.collapsed.clear();
        if !self.restoring {
            self.save_layout_soon(cx);
        }
        Ok(())
    }

    fn save_as_canvas(
        &mut self,
        target: &SaveTarget,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.canvas.is_none() {
            return Err(self.msg("save_as.nothing"));
        }
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let bytes = self
            .canvas
            .as_ref()
            .map(|state| state.doc.to_json_string().into_bytes())
            .ok_or_else(|| self.msg("save_as.nothing"))?;
        self.write_save_as_file(target, &bytes)?;
        let Some(state) = self.canvas.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        state.path = Some(vault_path.clone());
        state.mark_saved();
        self.log
            .event("canvas", &format!("saved as {}", vault_path.as_str()));
        Ok(())
    }

    fn save_as_drawio(
        &mut self,
        target: &SaveTarget,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.drawio.is_none() {
            return Err(self.msg("save_as.nothing"));
        }
        let target_name = target.name();
        if let Err(reason) = self.drawio_commit_editor(cx) {
            return Err(self.msgf(
                "save_as.failed",
                &[("name", &target_name), ("reason", &reason)],
            ));
        }
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        let bytes = self
            .drawio
            .as_ref()
            .ok_or_else(|| self.msg("save_as.nothing"))?
            .serialize()
            .map_err(|error| {
                self.msgf(
                    "save_as.failed",
                    &[("name", &target_name), ("reason", &error.to_string())],
                )
            })?;
        self.write_save_as_file(target, &bytes)?;
        let Some(state) = self.drawio.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        state.path = Some(vault_path.clone());
        state.inline = None;
        state.mark_saved(&bytes);
        self.log
            .event("drawio", &format!("saved as {}", vault_path.as_str()));
        Ok(())
    }

    fn save_as_diagram(
        &mut self,
        target: &SaveTarget,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.diagram.is_none() {
            return Err(self.msg("save_as.nothing"));
        }
        if self.tab().view == TabView::Excalidraw {
            self.sync_excalidraw_source(cx);
        }
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        let source = self
            .diagram
            .as_ref()
            .map(|state| state.source.clone())
            .ok_or_else(|| self.msg("save_as.nothing"))?;
        let bytes = source.as_bytes().to_vec();
        self.write_save_as_file(target, &bytes)?;
        let message = self.msgf("save_as.saved", &[("name", vault_path.file_name())]);
        let Some(state) = self.diagram.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        state.path = Some(vault_path.as_str().to_string());
        state.on_disk = Some(bytes);
        state.kept = source;
        state.inline = None;
        state.message = message;
        self.log
            .event("diagram", &format!("saved as {}", vault_path.as_str()));
        Ok(())
    }

    fn save_as_pdf(&mut self, target: &SaveTarget, _cx: &mut Context<Self>) -> Result<(), String> {
        let Some(pane) = self.pdf.as_ref() else {
            return Err(self.msg("save_as.nothing"));
        };
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        let target_name = target.name();
        let bytes = pane.view.save_bytes().map_err(|error| {
            self.msgf(
                "save_as.failed",
                &[
                    ("name", &target_name),
                    ("reason", &super::pdf::pdf_reason(&error)),
                ],
            )
        })?;
        let annotations = pane.annotations.clone();
        self.write_save_as_file(target, &bytes)?;
        let mut annotation_error = None;
        if !annotations.is_empty()
            && let Err(reason) = pdfannotations::save(&self.vault_root, vault_path, &annotations)
        {
            self.log
                .event("error", &format!("save as annotations: {reason}"));
            annotation_error = Some(reason);
        }
        let Some(pane) = self.pdf.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        pane.path = vault_path.clone();
        pane.annotations = annotations;
        pane.annotation_error = annotation_error;
        self.log
            .event("pdf", &format!("saved as {}", vault_path.as_str()));
        Ok(())
    }

    fn save_as_attachment(
        &mut self,
        target: &SaveTarget,
        _cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(state) = self.attachment.as_ref() else {
            return Err(self.msg("save_as.nothing"));
        };
        if let Some(error) = state.error.clone() {
            let target_name = target.name();
            return Err(self.msgf(
                "save_as.failed",
                &[("name", &target_name), ("reason", &error)],
            ));
        }
        let vault_path = target
            .vault
            .as_ref()
            .ok_or_else(|| self.msg("save_as.vault_only"))?;
        let bytes = state.bytes.clone();
        self.write_save_as_file(target, &bytes)?;
        let Some(state) = self.attachment.as_mut() else {
            return Err(self.msg("save_as.nothing"));
        };
        state.path = vault_path.clone();
        state.error = None;
        self.log
            .event("attachment", &format!("saved as {}", vault_path.as_str()));
        Ok(())
    }

    /// The Save as bar: the rename bar's mount and error-slot shape, with the target path box and
    /// Save as / Cancel buttons.
    pub(super) fn save_as_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.save_as.as_ref()?;
        let p = self.palette;
        let error = state.error.is_some();
        let hint = state
            .error
            .clone()
            .unwrap_or_else(|| self.msg("save_as.hint"));
        Some(
            div()
                .flex()
                .flex_col()
                .px(self.metrics.space(2))
                .py(self.metrics.space(1))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .text_color(rgb(p.text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(self.msg("save_as.prompt"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(28. * self.metrics.ui_scale))
                                .flex()
                                .items_center()
                                .px(px(8.))
                                .border_1()
                                .border_color(rgb(p.border_subtle))
                                .bg(rgb(p.background))
                                .track_focus(&state.input.read(cx).focus_handle(cx))
                                .focus(|s| s.border_color(rgb(p.focus)))
                                .child(state.input.clone()),
                        )
                        .child(self.button(
                            "save-as-go",
                            Content::Label(self.msg("menu.save_as")),
                            Variant::Primary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.submit_save_as(cx)),
                            cx,
                        ))
                        .child(self.button(
                            "save-as-cancel",
                            Content::Label(self.msg("action.cancel")),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.cancel_save_as(cx)),
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_color(rgb(if error { p.error } else { p.muted }))
                        .child(hint),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_save_name_gets_the_tabs_current_extension() {
        assert_eq!(
            normalise_save_name("Diagram", Some("mermaid")),
            Ok("Diagram.mermaid".to_string()),
            "a new Mermaid tab inherits .mermaid"
        );
        assert_eq!(
            normalise_save_name("Legacy", Some("mmd")),
            Ok("Legacy.mmd".to_string()),
            "an existing legacy .mmd tab saves back with its own extension"
        );
        assert_eq!(
            normalise_save_name("notes/Legacy", Some("mmd")),
            Ok("notes/Legacy.mmd".to_string())
        );
        assert_eq!(
            normalise_save_name("already.mmd", Some("mermaid")),
            Ok("already.mmd".to_string()),
            "an explicit extension is never rewritten"
        );
        assert_eq!(
            normalise_save_name("  already.mmd  ", Some("mermaid")),
            Ok("already.mmd".to_string())
        );
        assert_eq!(normalise_save_name("bare", None), Ok("bare".to_string()));
        for (raw, expected) in [
            ("", "save_as.empty"),
            ("   ", "save_as.empty"),
            ("folder/", "save_as.invalid"),
            (".", "save_as.invalid"),
            ("..", "save_as.invalid"),
            ("name.", "save_as.invalid"),
            (".hidden", "save_as.hidden"),
        ] {
            assert_eq!(
                normalise_save_name(raw, Some("md")),
                Err(expected),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn extension_of_path_reads_only_the_final_component() {
        assert_eq!(
            extension_of_path("notes/flow.mermaid").as_deref(),
            Some("mermaid")
        );
        assert_eq!(
            extension_of_path("notes/legacy.mmd").as_deref(),
            Some("mmd")
        );
        assert_eq!(
            extension_of_path("C:\\notes\\a.txt").as_deref(),
            Some("txt")
        );
        assert_eq!(extension_of_path("folder.with.dot/note").as_deref(), None);
        assert_eq!(extension_of_path(".hidden"), None);
        assert_eq!(extension_of_path("name."), None);
    }
}
