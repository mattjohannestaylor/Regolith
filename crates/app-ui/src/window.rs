//! The window (D1, D2): file tree, note editor and outline, in GPUI with `zorite-editor` as the
//! editing surface. Compiled only with the `window` feature, so tests and every other crate stay
//! headless. All decisions it draws are made by the headless models of this crate: `FileTreeState`
//! (REQ-FOLD-2), the outline (REQ-TOC-1), the catalog (REQ-SET-3) and the icons (REQ-VIS-4).
//!
//! Written against the GPUI snapshot `gpui-pre =0.3.9` and `zorite-editor 0.11` from their published
//! API notes, not compiled. Expect small API mismatches on the first build.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Bounds, ClickEvent, Context, Entity, FocusHandle, IntoElement, KeyBinding, KeyDownEvent, ParentElement,
    Render, ScrollHandle,
    Styled, Window, WindowBounds, WindowOptions, actions, div, point, prelude::*, px, rgb, size,
};
use regolith_markdown_app_model::{Catalog, Theme, ThemeKind, builtin_themes, format_message, lookup};
use regolith_markdown_editor_ui::{EditorPalette, syntax_style};
use regolith_markdown_syntax::scan;
use regolith_markdown_vault_core::{
    Fingerprint, FileKind, Resolution, SaveOutcome, Vault, VaultOptions, VaultPath, open_vault,
};
use zorite_editor::{EditorEvent, EditorState};

use crate::applog::{AppLog, default_log_dir, describe_key, install_panic_hook};
use crate::catalog::english_catalog;
use crate::filetree::{FileTreeState, RowKind, TreeAction};
use crate::icons::icon;
use crate::outline::{build_outline, outline_rows, toggle_collapsed};

actions!(regolith, [SaveNote]);

/// How long the keyboard must rest before an edited note is written (D60). Autosave is on by default; a
/// setting for it comes with the settings screen.
const AUTOSAVE_MS: u64 = 2000;

/// What the window needs to start.
pub struct LaunchOptions {
    /// Where this run's log goes; `None` means [`default_log_dir`].
    pub log_dir: Option<PathBuf>,
    /// The folder that is the vault.
    pub vault_root: PathBuf,
    /// Use the dark theme.
    pub dark: bool,
}

#[derive(Clone, Copy)]
struct Palette {
    background: u32,
    surface: u32,
    text: u32,
    muted: u32,
    accent: u32,
    border: u32,
    link: u32,
    error: u32,
}

fn token(theme: &Theme, name: &str) -> u32 {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b))
        .unwrap_or(0x80_80_80)
}

fn palette_of(theme: &Theme) -> Palette {
    Palette {
        background: token(theme, "background"),
        surface: token(theme, "surface"),
        text: token(theme, "text"),
        muted: token(theme, "text-muted"),
        accent: token(theme, "accent"),
        border: token(theme, "border"),
        link: token(theme, "link"),
        error: token(theme, "error"),
    }
}

struct OpenNote {
    path: VaultPath,
    fingerprint: Fingerprint,
}

struct RootView {
    vault: Option<Box<dyn Vault>>,
    files: Vec<VaultPath>,
    tree: FileTreeState,
    open: Option<OpenNote>,
    editor: Entity<EditorState>,
    scroll: ScrollHandle,
    collapsed: BTreeSet<Vec<usize>>,
    palette: Palette,
    catalog: Catalog,
    status: String,
    dirty: bool,
    log: Arc<AppLog>,
    focus: FocusHandle,
    /// Counts edits, so a pending autosave can tell whether anything changed after it was scheduled.
    edit_seq: u64,
}

fn event_name(event: &EditorEvent) -> &'static str {
    match event {
        EditorEvent::Changed => "Changed",
        EditorEvent::SelectionChanged => "SelectionChanged",
        EditorEvent::OpenWikiLink(_) => "OpenWikiLink",
        EditorEvent::OpenLink(_) => "OpenLink",
        _ => "other",
    }
}

impl RootView {
    fn new(options: LaunchOptions, log: Arc<AppLog>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let catalog = english_catalog();
        let themes = builtin_themes();
        let wanted = if options.dark { ThemeKind::Dark } else { ThemeKind::Light };
        let theme = themes
            .iter()
            .find(|t| t.kind == wanted)
            .or_else(|| themes.first())
            .cloned()
            .expect("at least one theme ships");
        let palette = palette_of(&theme);
        let placeholder = lookup(&catalog, "editor.placeholder").unwrap_or("").to_string();

        let style = syntax_style(
            &EditorPalette {
                background: palette.background,
                surface: palette.surface,
                text: palette.text,
                muted: palette.muted,
                accent: palette.accent,
                border: palette.border,
                link: palette.link,
                error: palette.error,
            },
            "monospace",
        );
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        editor.update(cx, |ed, cx| ed.set_markdown_style(style, cx));
        cx.subscribe(&editor, |this: &mut RootView, _editor, event: &EditorEvent, cx| {
            this.log.event("editor", event_name(event));
            match event {
            EditorEvent::Changed => {
                this.dirty = true;
                this.schedule_autosave(cx);
                cx.notify();
            }
            EditorEvent::SelectionChanged => cx.notify(),
            EditorEvent::OpenWikiLink(target) => this.follow_wiki_link(target.as_ref(), cx),
            EditorEvent::OpenLink(url) => {
                // Web addresses go to the system; a link to a note in the vault opens it.
                let url: &str = url.as_ref();
                if url.starts_with("http://") || url.starts_with("https://") {
                    cx.open_url(url);
                } else if url.ends_with(".md") {
                    this.click_file(url, cx);
                }
            }
            _ => {}
            }
        })
        .detach();

        let mut view = RootView {
            vault: None,
            files: Vec::new(),
            tree: FileTreeState::default(),
            open: None,
            editor,
            scroll: ScrollHandle::new(),
            collapsed: BTreeSet::new(),
            palette,
            catalog,
            status: String::new(),
            dirty: false,
            log,
            focus: cx.focus_handle(),
            edit_seq: 0,
        };
        view.status = view.msg("status.ready");
        view.log.event(
            "start",
            &format!("vault {} theme {}", options.vault_root.display(), if options.dark { "dark" } else { "light" }),
        );
        let log_path = view.log.path().display().to_string();
        view.status = view.msgf("status.log", &[("path", &log_path)]);
        match open_vault(&options.vault_root, &VaultOptions::default()) {
            Ok(vault) => {
                view.files = vault
                    .list()
                    .map(|entries| {
                        entries
                            .into_iter()
                            .filter(|e| e.kind != FileKind::Folder)
                            .map(|e| e.path)
                            .collect()
                    })
                    .unwrap_or_default();
                view.log.event("vault", &format!("opened, {} files", view.files.len()));
                view.vault = Some(vault);
            }
            Err(e) => {
                view.log.event("error", &format!("vault did not open: {e:?}"));
                view.status = view.msgf("status.vault_failed", &[("reason", &format!("{e:?}"))]);
            }
        }
        // The editor takes the keyboard from the start, so Ctrl+S and typing work before any click.
        view.editor.update(cx, |ed, cx| ed.focus(window, cx));
        view
    }

    /// Write the note once the keyboard has rested for [`AUTOSAVE_MS`]. Each edit starts a new wait and makes
    /// the earlier one do nothing; a note that was only opened is never written (nothing changed it).
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.edit_seq += 1;
        let seq = self.edit_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(AUTOSAVE_MS)).await;
            this.update(cx, |this, cx| {
                if this.edit_seq == seq && this.dirty {
                    this.log.event("autosave", "the keyboard rested; saving");
                    this.save(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn msg(&self, id: &str) -> String {
        lookup(&self.catalog, id).unwrap_or(id).to_string()
    }

    fn msgf(&self, id: &str, args: &[(&str, &str)]) -> String {
        format_message(lookup(&self.catalog, id).unwrap_or(id), args)
    }

    fn open_note(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if self.dirty {
            self.save(cx);
            if self.dirty {
                let name = self.open.as_ref().map(|o| o.path.file_name().to_string()).unwrap_or_default();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                return;
            }
        }
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let name = path.file_name().to_string();
        self.log.event("open", path.as_str());
        match vault.read(path) {
            Ok(file) => match String::from_utf8(file.bytes) {
                Ok(text) => {
                    self.editor.update(cx, |ed, cx| ed.set_text(text, cx));
                    self.open = Some(OpenNote {
                        path: path.clone(),
                        fingerprint: file.fingerprint,
                    });
                    self.dirty = false;
                    self.collapsed.clear();
                    self.status = self.msgf("status.opened", &[("name", &name)]);
                    self.log.event("open", &format!("ok {name}"));
                }
                Err(_) => {
                    self.log.event("error", &format!("{name} is not valid UTF-8"));
                    self.status = self.msgf("status.not_utf8", &[("name", &name)]);
                }
            },
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                self.status = self.msgf("status.save_failed", &[("name", &name), ("reason", &format!("{e:?}"))]);
            }
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((path, fingerprint)) = self.open.as_ref().map(|o| (o.path.clone(), o.fingerprint.clone())) else {
            self.log.event("save", "nothing to save: no note is open");
            self.status = self.msg("status.no_note");
            cx.notify();
            return;
        };
        let name = path.file_name().to_string();
        let text = self.editor.read(cx).text().to_string();
        self.log.event("save", &format!("{} : {} bytes, dirty {}", path.as_str(), text.len(), self.dirty));
        let Some(vault) = self.vault.as_mut() else {
            self.log.event("error", "save: no vault is open");
            return;
        };
        match vault.save(&path, text.as_bytes(), Some(&fingerprint)) {
            Ok(SaveOutcome::Saved(new_fingerprint)) => {
                if let Some(open) = self.open.as_mut() {
                    open.fingerprint = new_fingerprint;
                }
                self.dirty = false;
                self.log.event("save", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Ok(SaveOutcome::Conflict { .. }) => {
                self.log.event("save", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", &name)]);
            }
            Err(e) => {
                self.log.event("error", &format!("saving {name}: {e:?}"));
                self.status = self.msgf("status.save_failed", &[("name", &name), ("reason", &format!("{e:?}"))]);
            }
        }
        cx.notify();
    }

    fn follow_wiki_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let from = self
            .open
            .as_ref()
            .map(|o| o.path.clone())
            .or_else(|| self.files.first().cloned());
        let Some(from) = from else {
            return;
        };
        let scanned = scan(&format!("[[{target}]]"));
        let resolved = scanned.links.first().map(|link| vault.resolve_link(&from, link));
        match resolved {
            Some(Resolution::Resolved(path)) => self.open_note(&path, cx),
            _ => {
                self.status = self.msgf("status.unresolved_link", &[("target", target)]);
                cx.notify();
            }
        }
    }

    fn click_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if !path.ends_with(".md") {
            return;
        }
        if let Ok(vp) = VaultPath::new(path) {
            self.open_note(&vp, cx);
        }
    }

    fn click_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        let action = self.tree.click_folder(folder, &self.files);
        if let TreeAction::OpenFolderPage(page) = action {
            self.click_file(&page, cx);
        }
        cx.notify();
    }

    fn jump_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| {
            ed.set_cursor(offset, cx);
            ed.focus(window, cx);
        });
        if let Some(top) = self.editor.read(cx).offset_screen_top(offset) {
            let bounds = self.scroll.bounds();
            let current = self.scroll.offset();
            self.scroll.set_offset(point(current.x, current.y - (top - bounds.origin.y)));
        }
        cx.notify();
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let (text, caret) = {
            let ed = self.editor.read(cx);
            (ed.text().to_string(), ed.cursor())
        };
        let outline = build_outline(&scan(&text).headings, text.len());
        let outline_rows = outline_rows(&outline, &self.collapsed, caret);
        let tree_rows = self.tree.rows(&self.files);
        let chevron_right = icon("chevron-right").map_or("", |i| i.glyph);
        let chevron_down = icon("chevron-down").map_or("", |i| i.glyph);
        let current_name = self
            .open
            .as_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let title = if self.dirty {
            format!("{current_name} ({})", self.msg("title.unsaved"))
        } else {
            current_name
        };

        let sidebar = div()
            .id("sidebar")
            .w(px(260.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(div().px(px(10.)).py(px(8.)).text_color(rgb(p.muted)).child(self.msg("sidebar.files")))
            .children(tree_rows.into_iter().enumerate().map(|(i, row)| {
                let indent = px(8. + 14. * row.depth as f32);
                let path = row.path.clone();
                let line = div().id(("tree-row", i)).flex().flex_row().items_center().pl(indent).py(px(2.));
                match row.kind {
                    RowKind::Folder { expanded, .. } => {
                        let chev_path = path.clone();
                        let name_path = path.clone();
                        line.child(
                            div()
                                .id(("tree-chevron", i))
                                .w(px(16.))
                                .cursor_pointer()
                                .text_color(rgb(p.muted))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("chevron {chev_path}"));
                                    this.tree.click_chevron(&chev_path);
                                    cx.notify();
                                }))
                                .child(if expanded { chevron_down } else { chevron_right }),
                        )
                        .child(
                            div()
                                .id(("tree-folder", i))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("folder {name_path}"));
                                    this.click_folder(&name_path, cx);
                                }))
                                .child(row.name),
                        )
                    }
                    RowKind::File => line.child(div().w(px(16.))).child(
                        div()
                            .id(("tree-file", i))
                            .cursor_pointer()
                            .text_color(rgb(if path.ends_with(".md") { p.text } else { p.muted }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", &format!("file {path}"));
                                this.click_file(&path, cx);
                            }))
                            .child(row.name),
                    ),
                }
            }));

        let center = div()
            .id("note-scroll")
            .track_scroll(&self.scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(760.))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(16.))
                    .text_size(px(16.))
                    .text_color(rgb(p.text))
                    .child(self.editor.clone()),
            );

        let outline_panel = div()
            .id("outline")
            .w(px(240.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(div().px(px(10.)).py(px(8.)).text_color(rgb(p.muted)).child(self.msg("outline.title")))
            .children(if outline_rows.is_empty() {
                vec![div().px(px(10.)).text_color(rgb(p.muted)).child(self.msg("outline.empty")).into_any_element()]
            } else {
                outline_rows
                    .into_iter()
                    .enumerate()
                    .map(|(i, row)| {
                        let path = row.path.clone();
                        let offset = row.jump_to;
                        let marker = if !row.has_children {
                            ""
                        } else if row.collapsed {
                            chevron_right
                        } else {
                            chevron_down
                        };
                        div()
                            .id(("outline-row", i))
                            .flex()
                            .flex_row()
                            .pl(px(8. + 12. * row.depth as f32))
                            .py(px(2.))
                            .bg(rgb(if row.current { p.border } else { p.surface }))
                            .child(
                                div()
                                    .id(("outline-chevron", i))
                                    .w(px(16.))
                                    .cursor_pointer()
                                    .text_color(rgb(p.muted))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.log.event("click", &format!("outline fold {path:?}"));
                                        toggle_collapsed(&mut this.collapsed, &path);
                                        cx.notify();
                                    }))
                                    .child(marker),
                            )
                            .child(
                                div()
                                    .id(("outline-text", i))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.log.event("click", &format!("outline jump to {offset}"));
                                        this.jump_to(offset, window, cx);
                                    }))
                                    .child(row.text),
                            )
                            .into_any_element()
                    })
                    .collect()
            });

        div()
            .key_context("Root")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, _cx| {
                let k = &ev.keystroke;
                let m = &k.modifiers;
                let shown = describe_key(&k.key, m.control, m.alt, m.platform, m.function, &k.unparse());
                this.log.event("key", &format!("{shown} held {}", ev.is_held));
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _window, cx| {
                this.log.event("action", "SaveNote");
                this.save(cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().child(title))
                    .child(
                        div()
                            .id("save-button")
                            .px(px(10.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "save button");
                                this.save(cx);
                            }))
                            .child(self.msg("action.save")),
                    ),
            )
            .child(div().flex_1().flex().flex_row().overflow_hidden().child(sidebar).child(center).child(outline_panel))
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_color(rgb(p.muted))
                    .child(self.status.clone()),
            )
    }
}

/// Open the window and run until it closes.
pub fn run_window(options: LaunchOptions) {
    let dir = options.log_dir.clone().unwrap_or_else(default_log_dir);
    let log = match AppLog::open(&dir) {
        Ok(log) => Arc::new(log),
        Err(e) => {
            eprintln!("regolith: cannot write logs in {}: {e}", dir.display());
            return;
        }
    };
    eprintln!("regolith: log {}", log.path().display());
    install_panic_hook(log.clone());
    gpui_platform::application().run(move |cx: &mut App| {
        zorite_editor::bind_keys(cx);
        let key_log = log.clone();
        // Every keystroke that reaches the app, with the action it resolved to, or none.
        cx.observe_keystrokes(move |ev, _window, _cx| {
            let k = &ev.keystroke;
            let m = &k.modifiers;
            let shown = describe_key(&k.key, m.control, m.alt, m.platform, m.function, &k.unparse());
            let action = ev.action.as_ref().map_or("no action", |a| a.name());
            key_log.event("resolved", &format!("{shown} -> {action}"));
        })
        .detach();
        cx.bind_keys([KeyBinding::new("ctrl-s", SaveNote, None), KeyBinding::new("cmd-s", SaveNote, None)]);
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| RootView::new(options, log, window, cx)),
        )
        .expect("the window opens");
        cx.activate(true);
    });
}
