//! Work on files from the tree and the tabs (D360): their right-click menus, new folders, copies of
//! a file, and moving any file to the trash, not only the open note.

use super::newfile::NewFileKind;
use super::*;

/// What a row of a tree or tab menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FileAction {
    Open(String),
    OpenNewTab(String),
    OpenSplitRight(String),
    NewNote(String),
    NewBase(String),
    NewSubmenu(String),
    NewCanvas(String),
    NewStandalone(NewFileKind, String),
    NewFolder(String),
    Rename(String),
    Duplicate(String),
    CopyPath(String),
    CopyLink(String),
    Trash(String),
    TrashFolder(String),
    CollapseAll,
    Sort(TreeSort),
    CloseTab(TabId),
    CloseOtherTabs(TabId),
    CloseTabsRight(TabId),
}

/// The clipboard rows of the Edit menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// One row: its catalog id, what it does, and whether a line is drawn under it.
type FileRow = (&'static str, FileAction, bool);

/// An open tree or tab menu.
#[derive(Clone, Debug)]
pub(super) struct FileMenuState {
    x: f32,
    y: f32,
    rows: Vec<FileRow>,
    /// The folder menu's **New** submenu is open.
    new_submenu_open: bool,
}

/// The new-folder bar: the folder it goes in, and the box for its name.
pub(super) struct FolderCreateState {
    parent: String,
    pub(super) input: Entity<TextBox>,
    error: Option<String>,
    /// Focus the box again on the next frame (D307).
    pub(super) focus_pending: bool,
}

/// What the system's file dialog returned. Closing it without a choice is silent; a dialog that never
/// opened is said, because nothing else would show that the click was seen.
pub(super) fn chosen_paths<C: gpui::AppContext, D: std::fmt::Display, E: std::fmt::Display>(
    answer: Result<Result<Option<Vec<PathBuf>>, D>, E>,
    this: &gpui::WeakEntity<RootView>,
    cx: &mut C,
) -> Option<Vec<PathBuf>> {
    let reason = match answer {
        Ok(Ok(paths)) => return paths,
        Ok(Err(e)) => format!("{e:#}"),
        Err(e) => e.to_string(),
    };
    let _ = this.update(cx, |this, cx| {
        this.report_failure("status.dialog_failed", "file dialog", &reason);
        cx.notify();
    });
    None
}

/// The folder a path is in; empty for the vault's top level.
fn parent_of(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(folder, _)| folder.to_string())
        .unwrap_or_default()
}

/// The rows for a file. `[[link]]` text only makes sense for a note.
fn file_rows(path: &str) -> Vec<FileRow> {
    let p = || path.to_string();
    let mut rows = vec![
        ("tree.menu.open", FileAction::Open(p()), false),
        ("tree.menu.open_tab", FileAction::OpenNewTab(p()), false),
    ];
    let note = path.to_ascii_lowercase().ends_with(".md");
    if note {
        rows.push((
            "tree.menu.open_split",
            FileAction::OpenSplitRight(p()),
            true,
        ));
    } else if let Some(last) = rows.last_mut() {
        last.2 = true;
    }
    rows.push((
        "tree.menu.new_note",
        FileAction::NewNote(parent_of(path)),
        false,
    ));
    rows.push((
        "tree.menu.new_base",
        FileAction::NewBase(parent_of(path)),
        false,
    ));
    rows.push((
        "tree.menu.new_folder",
        FileAction::NewFolder(parent_of(path)),
        true,
    ));
    rows.push(("tree.menu.rename", FileAction::Rename(p()), false));
    rows.push(("tree.menu.duplicate", FileAction::Duplicate(p()), false));
    let linkable = note || crate::basetab::is_base_path(path);
    rows.push(("tree.menu.copy_path", FileAction::CopyPath(p()), !note));
    if linkable {
        rows.push(("tree.menu.copy_link", FileAction::CopyLink(p()), true));
    }
    rows.push(("tree.menu.trash", FileAction::Trash(p()), false));
    rows
}

/// The three orders of the tree; the menu marks the one in use.
fn sort_rows() -> Vec<FileRow> {
    TreeSort::ALL
        .into_iter()
        .map(|sort| {
            let label = match sort {
                TreeSort::NameUp => "tree.menu.sort_name",
                TreeSort::NameDown => "tree.menu.sort_name_down",
                TreeSort::Newest => "tree.menu.sort_newest",
            };
            (label, FileAction::Sort(sort), false)
        })
        .collect()
}

/// The rows for a folder, or for the empty part of the tree when `folder` is empty.
fn folder_rows(folder: &str) -> Vec<FileRow> {
    let f = || folder.to_string();
    let mut rows = vec![
        ("tree.menu.new_note", FileAction::NewNote(f()), false),
        ("tree.menu.new", FileAction::NewSubmenu(f()), false),
        ("tree.menu.new_folder", FileAction::NewFolder(f()), false),
        ("tree.menu.collapse_all", FileAction::CollapseAll, false),
    ];
    if !folder.is_empty() {
        rows[3].2 = true;
        rows.push(("tree.menu.rename", FileAction::Rename(f()), false));
        rows.push(("tree.menu.copy_path", FileAction::CopyPath(f()), true));
        rows.push((
            "tree.menu.trash_folder",
            FileAction::TrashFolder(f()),
            false,
        ));
    }
    rows
}

/// The **New** submenu of a folder menu: every standalone filetype, created in that folder.
fn folder_new_rows(folder: &str) -> Vec<FileRow> {
    let f = || folder.to_string();
    vec![
        ("tree.menu.new_base", FileAction::NewBase(f()), false),
        (
            "menu.new_mermaid",
            FileAction::NewStandalone(NewFileKind::Mermaid, f()),
            false,
        ),
        (
            "menu.new_drawio",
            FileAction::NewStandalone(NewFileKind::Drawio, f()),
            false,
        ),
        (
            "menu.new_excalidraw",
            FileAction::NewStandalone(NewFileKind::Excalidraw, f()),
            false,
        ),
        ("menu.canvas_new", FileAction::NewCanvas(f()), false),
        (
            "menu.new_pdf",
            FileAction::NewStandalone(NewFileKind::Pdf, f()),
            false,
        ),
        (
            "menu.new_json",
            FileAction::NewStandalone(NewFileKind::Json, f()),
            false,
        ),
        (
            "menu.new_txt",
            FileAction::NewStandalone(NewFileKind::Txt, f()),
            false,
        ),
    ]
}

/// `Name copy.ext`, `Name copy 2.ext`, ... beside `path`, the first one not in `taken`.
fn copy_name(path: &str, taken: &HashSet<String>) -> String {
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name),
        None => (String::new(), path),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..=taken.len() + 1)
        .map(|n| match n {
            1 => format!("{folder}{stem} copy{ext}"),
            n => format!("{folder}{stem} copy {n}{ext}"),
        })
        .find(|candidate| !taken.contains(&candidate.to_lowercase()))
        .unwrap_or_else(|| format!("{folder}{stem} copy{ext}"))
}

/// Where a new folder called `typed` goes, or the message that says why it cannot.
fn folder_target(parent: &str, typed: &str) -> Result<VaultPath, &'static str> {
    let typed = typed.trim().trim_matches('/');
    if typed.is_empty() {
        return Err("folder.empty");
    }
    // The vault does not list names that start with a dot, so the folder would vanish.
    if typed.split('/').any(|part| part.trim().starts_with('.')) {
        return Err("rename.hidden");
    }
    let path = match parent {
        "" => typed.to_string(),
        parent => format!("{parent}/{typed}"),
    };
    VaultPath::new(&path).map_err(|_| "rename.invalid")
}

/// Where the note of a link to nothing is made: beside the note with the link, or from the top of
/// the vault when the link names a folder. `None` for a link to another kind of file.
fn linked_note_path(from: &str, target: &str) -> Option<VaultPath> {
    const OTHER_FILES: [&str; 20] = [
        "png",
        "jpg",
        "jpeg",
        "gif",
        "svg",
        "webp",
        "bmp",
        "avif",
        "jxl",
        "pdf",
        "canvas",
        "excalidraw",
        "drawio",
        "base",
        "mp3",
        "mp4",
        "wav",
        "webm",
        "zip",
        "docx",
    ];
    let page = target.split(['|', '#']).next().unwrap_or_default().trim();
    let name = page.rsplit('/').next().unwrap_or_default();
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if page.contains("://") || extension.is_some_and(|e| OTHER_FILES.contains(&e.as_str())) {
        return None;
    }
    let file = if name.to_ascii_lowercase().ends_with(".md") {
        page.to_string()
    } else {
        format!("{page}.md")
    };
    let folder = if page.contains('/') {
        String::new()
    } else {
        parent_of(from)
    };
    folder_target(&folder, &file)
        .ok()
        .filter(|_| !name.is_empty())
}

impl RootView {
    /// A click on a link to a note that does not exist makes the note and opens it (U58). A file that
    /// is there after all is opened, never replaced.
    pub(super) fn create_linked_note(
        &mut self,
        from: &VaultPath,
        target: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = linked_note_path(from.as_str(), target) else {
            self.status = self.msgf("status.unresolved_link", &[("target", target)]);
            self.log.event("link", &format!("no file for {target}"));
            return cx.notify();
        };
        let file = self.vault_root.join(path.as_str());
        let made = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| crate::durable::write_new(&file, b""));
        match made {
            Ok(()) => {
                self.log
                    .event("note", &format!("created {} from a link", path.as_str()));
                self.refresh_files();
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                self.report_failure("status.create_failed", path.as_str(), &e.to_string());
                return cx.notify();
            }
        }
        self.open_note(&path, cx);
    }

    /// Cut, copy, paste and select all from the menu or the palette: the editor's own actions, sent to
    /// the note after it has the keyboard again.
    pub(super) fn edit_action(
        &mut self,
        action: EditAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use regolith_markdown_editor_engine as engine;
        if action == EditAction::Copy && self.tab().view == TabView::Pdf {
            window.dispatch_action(Box::new(CopyPdfSelection), cx);
            return;
        }
        if self.tab().view == TabView::Base
            && matches!(action, EditAction::Copy | EditAction::Paste)
        {
            self.base_edit_action(action, window, cx);
            return;
        }
        if self.tab().view != TabView::Loose && !self.surface_ready(TabView::Note, "edit") {
            return;
        }
        self.log.event("edit", &format!("{action:?} from the menu"));
        let editor = self.editor();
        editor.update(cx, |ed, cx| ed.focus(window, cx));
        window.dispatch_action(
            match action {
                EditAction::Cut => Box::new(engine::Cut) as Box<dyn gpui::Action>,
                EditAction::Copy => Box::new(engine::Copy),
                EditAction::Paste => Box::new(engine::Paste),
                EditAction::SelectAll => Box::new(engine::SelectAll),
            },
            cx,
        );
    }

    // ---- the menus ----

    pub(super) fn open_file_menu(
        &mut self,
        path: &str,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.log.event("menu", &format!("tree file menu {path}"));
        self.show_file_menu(file_rows(path), at, cx);
    }

    pub(super) fn open_folder_menu(
        &mut self,
        folder: &str,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.log.event(
            "menu",
            &if folder.is_empty() {
                "tree empty space menu".to_string()
            } else {
                format!("tree folder menu {folder}")
            },
        );
        self.show_file_menu(folder_rows(folder), at, cx);
    }

    pub(super) fn open_sort_menu(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        self.log.event("menu", "tree order menu");
        self.show_file_menu(sort_rows(), at, cx);
    }

    /// Puts the files in another order and keeps it for the next start.
    fn sort_tree(&mut self, sort: TreeSort) {
        self.tree.sort = sort;
        self.log
            .event("tree", &format!("files ordered by {}", sort.id()));
        if let Err(reason) = crate::themepref::set_tree_sort(sort) {
            self.log
                .event("error", &format!("the order was not kept: {reason}"));
        }
    }

    /// A file has new content, so its place among the newest changes.
    pub(super) fn tree_file_changed(&mut self, path: &str) {
        self.tree_times.remove(path);
        if self.tree.sort == TreeSort::Newest {
            self.tree_rows_cache = None;
        }
    }

    pub(super) fn open_tab_menu(
        &mut self,
        id: TabId,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.log.event("menu", "tab menu");
        let mut rows: Vec<FileRow> = vec![
            ("tab.menu.close", FileAction::CloseTab(id), false),
            (
                "tab.menu.close_others",
                FileAction::CloseOtherTabs(id),
                false,
            ),
            (
                "tab.menu.close_right",
                FileAction::CloseTabsRight(id),
                false,
            ),
        ];
        let note = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| o.path.as_str().to_string()));
        if let Some(path) = note {
            rows[2].2 = true;
            rows.push(("tree.menu.rename", FileAction::Rename(path.clone()), false));
            rows.push((
                "tree.menu.copy_path",
                FileAction::CopyPath(path.clone()),
                false,
            ));
            rows.push(("tree.menu.copy_link", FileAction::CopyLink(path), false));
        }
        self.show_file_menu(rows, at, cx);
    }

    fn show_file_menu(
        &mut self,
        rows: Vec<FileRow>,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.close_menu();
        self.context_menu = None;
        self.file_menu = Some(FileMenuState {
            x: at.x.into(),
            y: at.y.into(),
            rows,
            new_submenu_open: false,
        });
        cx.notify();
    }

    pub(super) fn file_menu_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.file_menu.as_ref()?;
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let size = window.viewport_size();
        let width = 238.0 * unit;
        let lines = menu.rows.iter().filter(|(_, _, line)| *line).count();
        let height = (menu.rows.len() as f32 * MENU_ITEM_PX + lines as f32 * 9.0 + 10.0) * unit;
        // The folder New flyout is a child outside this column's own bounds. The layer around both
        // columns owns the click-outside handler, so a press on the flyout is not "outside" and
        // cannot close the menu before its row's click runs.
        let (flyout_width, flyout_height) = if menu.new_submenu_open {
            menu.rows
                .iter()
                .enumerate()
                .find_map(|(i, (_, action, _))| match action {
                    FileAction::NewSubmenu(folder) => {
                        let rows = folder_new_rows(folder);
                        let sub_lines = rows.iter().filter(|(_, _, line)| *line).count();
                        let before_lines =
                            menu.rows[..i].iter().filter(|(_, _, line)| *line).count();
                        let top =
                            (5.0 + i as f32 * MENU_ITEM_PX + before_lines as f32 * 9.0) * unit;
                        let sub_height =
                            (rows.len() as f32 * MENU_ITEM_PX + sub_lines as f32 * 9.0 + 10.0)
                                * unit;
                        Some((220.0 * unit, top + sub_height))
                    }
                    _ => None,
                })
                .unwrap_or((0.0, 0.0))
        } else {
            (0.0, 0.0)
        };
        let layer_width = width + flyout_width;
        let layer_height = height.max(flyout_height);
        // Keep the whole menu on screen near the right and bottom edges.
        let x = menu.x.min(f32::from(size.width) - layer_width).max(0.0);
        let y = menu.y.min(f32::from(size.height) - layer_height).max(0.0);
        let layer = div()
            .id("file-menu-layer")
            .occlude()
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                if this.file_menu.take().is_some() {
                    cx.notify();
                }
            }))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(layer_width))
            .h(px(layer_height))
            .flex()
            .flex_row()
            .items_start();
        let mut column = div()
            .id("file-menu")
            .role(Role::Menu)
            .w(px(width))
            .p(px(4.))
            .flex()
            .flex_col()
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface));
        for (i, (label, action, line)) in menu.rows.iter().enumerate() {
            let label: &'static str = label;
            let action = action.clone();
            let new_folder = match &action {
                FileAction::NewSubmenu(folder) => Some(folder.clone()),
                _ => None,
            };
            if let Some(folder) = new_folder {
                let open = menu.new_submenu_open;
                let row = self
                    .menu_row(
                        ("file-menu-item", i),
                        self.msg(label),
                        None,
                        false,
                        false,
                        None,
                        act(move |this, _window, cx| {
                            this.log.event("click", &format!("file menu {label}"));
                            if let Some(menu) = this.file_menu.as_mut() {
                                menu.new_submenu_open = true;
                            }
                            cx.notify();
                        }),
                        cx,
                    )
                    .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                        if *inside
                            && let Some(menu) = this.file_menu.as_mut()
                            && !menu.new_submenu_open
                        {
                            menu.new_submenu_open = true;
                            cx.notify();
                        }
                    }))
                    .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                    .child(icon_element("chevron-right", p.muted, 12.0));
                let mut cell = div().relative().child(row);
                if open {
                    cell = cell.child(self.file_new_submenu_column(&folder, cx));
                }
                column = column.child(cell);
            } else {
                column = column.child(self.menu_row(
                    ("file-menu-item", i),
                    self.msg(label),
                    None,
                    matches!(action, FileAction::Trash(_) | FileAction::TrashFolder(_)),
                    false,
                    match action {
                        FileAction::Sort(sort) => Some(self.tree.sort == sort),
                        _ => None,
                    },
                    act(move |this, window, cx| {
                        this.log.event("click", &format!("file menu {label}"));
                        this.file_menu = None;
                        this.run_file_action(action.clone(), window, cx);
                    }),
                    cx,
                ));
            }
            if *line {
                column = column.child(self.menu_separator());
            }
        }
        Some(layer.child(column).into_any_element())
    }

    /// The folder menu's **New** flyout, hung beside its parent row.
    fn file_new_submenu_column(&self, folder: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let mut column = div()
            .id("file-new-submenu")
            .role(Role::Menu)
            .absolute()
            .left_full()
            .top(px(0.))
            .min_w(px(220. * unit))
            .p(px(4.))
            .flex()
            .flex_col()
            .occlude()
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface));
        for (i, (label, action, line)) in folder_new_rows(folder).iter().enumerate() {
            let label: &'static str = label;
            let action = action.clone();
            column = column.child(self.menu_row(
                ("file-submenu-item", i),
                self.msg(label),
                None,
                matches!(action, FileAction::Trash(_) | FileAction::TrashFolder(_)),
                false,
                None,
                act(move |this, window, cx| {
                    this.log.event("click", &format!("file menu {label}"));
                    this.file_menu = None;
                    this.run_file_action(action.clone(), window, cx);
                }),
                cx,
            ));
            if *line {
                column = column.child(self.menu_separator());
            }
        }
        column.into_any_element()
    }

    fn run_file_action(&mut self, action: FileAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            FileAction::Open(path) => self.click_file(&path, window, cx),
            FileAction::OpenNewTab(path) => {
                self.new_tab(window, cx);
                self.click_file(&path, window, cx);
            }
            FileAction::OpenSplitRight(path) => {
                if let Ok(path) = VaultPath::new(&path) {
                    self.split_active(SplitDirection::Horizontal, Some(path), window, cx);
                }
            }
            FileAction::NewNote(folder) => {
                if !folder.is_empty() {
                    self.tree.expanded.insert(folder.clone());
                }
                self.new_note_in(&folder, window, cx);
            }
            FileAction::NewBase(folder) => {
                if !folder.is_empty() {
                    self.tree.expanded.insert(folder.clone());
                }
                let Some(path) = self.create_base_file(&folder, cx) else {
                    return;
                };
                self.open_base(&path, window, cx);
            }
            FileAction::NewSubmenu(_) => {}
            FileAction::NewCanvas(folder) => {
                if !folder.is_empty() {
                    self.tree.expanded.insert(folder.clone());
                }
                self.new_canvas_file_in(&folder, window, cx);
            }
            FileAction::NewStandalone(kind, folder) => {
                if !folder.is_empty() {
                    self.tree.expanded.insert(folder.clone());
                }
                self.new_standalone_file_in(kind, &folder, window, cx);
            }
            FileAction::NewFolder(parent) => self.open_folder_prompt(&parent, window, cx),
            FileAction::Sort(sort) => self.sort_tree(sort),
            FileAction::CollapseAll => {
                let open = self.tree.expanded.len();
                self.tree.expanded.clear();
                self.log
                    .event("tree", &format!("all folders closed, {open} were open"));
            }
            FileAction::Rename(path) => {
                if let Ok(path) = VaultPath::new(&path) {
                    self.begin_rename_of(path, window, cx);
                }
            }
            FileAction::Duplicate(path) => self.duplicate_file(&path, window, cx),
            FileAction::CopyPath(path) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(path));
                self.status = self.msg("status.copied_path");
            }
            FileAction::CopyLink(path) => {
                let target = path.strip_suffix(".md").unwrap_or(&path);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(format!("[[{target}]]")));
                self.status = self.msg("status.copied_link");
            }
            FileAction::Trash(path) => {
                if let Ok(path) = VaultPath::new(&path) {
                    self.trash_path(&path, window, cx);
                }
            }
            FileAction::TrashFolder(folder) => self.ask_trash_folder(folder, cx),
            FileAction::CloseTab(id) => self.close_tab(id, window, cx),
            FileAction::CloseOtherTabs(id) => {
                let others = self.tab_ids().into_iter().filter(|t| *t != id).collect();
                self.close_tabs(others, window, cx);
            }
            FileAction::CloseTabsRight(id) => {
                let right = self
                    .tab_ids()
                    .into_iter()
                    .skip_while(|t| *t != id)
                    .skip(1)
                    .collect();
                self.close_tabs(right, window, cx);
            }
        }
        cx.notify();
    }

    fn tab_ids(&self) -> Vec<TabId> {
        self.tabs.tabs().iter().map(|t| t.id).collect()
    }

    /// Close these tabs one by one. A tab that cannot be saved stays, with the reason in the status bar.
    fn close_tabs(&mut self, ids: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        for id in ids {
            self.close_tab(id, window, cx);
        }
    }

    // ---- copies ----

    /// Copy a file beside itself and open the copy. The copy holds the file's exact bytes, after the
    /// open note's unsaved edits were written.
    fn duplicate_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.save_other_documents(cx);
        if self.is_dirty() && self.open_ref().is_some_and(|o| o.path.as_str() == path) {
            self.save(cx);
        }
        let bytes = match regolith_markdown_vault_core::read_regular(
            &self.vault_root.join(path),
            regolith_markdown_vault_core::MAX_ATTACHMENT_BYTES,
        ) {
            Ok(bytes) => bytes,
            Err(e) => return self.report_failure("status.copy_failed", path, &e.to_string()),
        };
        let mut taken: HashSet<String> = self
            .files
            .iter()
            .map(|f| f.as_str().to_lowercase())
            .collect();
        for _ in 0..100 {
            let name = copy_name(path, &taken);
            match crate::durable::write_new(&self.vault_root.join(&name), &bytes) {
                Ok(()) => {
                    self.log.event("file", &format!("copied {path} to {name}"));
                    self.refresh_files();
                    self.click_file(&name, window, cx);
                    return;
                }
                // The list can be behind the disk.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    taken.insert(name.to_lowercase());
                }
                Err(e) => return self.report_failure("status.copy_failed", path, &e.to_string()),
            }
        }
        let reason = self.msg("status.no_free_name");
        self.report_failure("status.copy_failed", path, &reason);
    }

    // ---- the trash ----

    /// The files under `folder`.
    fn files_under(&self, folder: &str) -> Vec<VaultPath> {
        let prefix = format!("{folder}/");
        self.files
            .iter()
            .filter(|f| f.as_str().starts_with(&prefix))
            .cloned()
            .collect()
    }

    fn ask_trash_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        self.refresh_files();
        let items: Vec<String> = self
            .files_under(&folder)
            .iter()
            .map(|f| f.as_str().to_string())
            .collect();
        self.log.event(
            "prompt",
            &format!("move {folder} with {} files to the trash", items.len()),
        );
        self.prompt = Some(PromptState {
            title: self.msgf("trash.folder_title", &[("name", &folder)]),
            body: self.msgf("trash.folder_body", &[("count", &items.len().to_string())]),
            items,
            error: None,
            buttons: vec![
                (
                    self.msg("action.cancel"),
                    Variant::Primary,
                    PromptAction::Dismiss,
                ),
                (
                    self.msg("tree.menu.trash_folder"),
                    Variant::Danger,
                    PromptAction::TrashFolder(folder),
                ),
            ],
            focus: cx.focus_handle(),
            focus_pending: true,
        });
        cx.notify();
    }

    /// Move every file of a folder to the trash, then remove the folders that are empty. A folder that
    /// still holds something, such as a hidden file or a file that could not be moved, stays.
    pub(super) fn trash_folder(
        &mut self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        for file in self.files_under(folder) {
            self.trash_path(&file, window, cx);
        }
        let prefix = format!("{folder}/");
        let mut dirs: Vec<String> = self
            .folders
            .iter()
            .filter(|f| *f == folder || f.starts_with(&prefix))
            .cloned()
            .collect();
        // The deepest first. `remove_dir` only removes an empty folder.
        dirs.sort_by_key(|dir| std::cmp::Reverse(dir.matches('/').count()));
        for dir in &dirs {
            if let Err(e) = std::fs::remove_dir(self.vault_root.join(dir)) {
                self.log.event("trash", &format!("folder {dir} stays: {e}"));
            }
        }
        self.refresh_files();
        if self.folders.iter().any(|f| f == folder) {
            return Err(self.msgf("trash.folder_left", &[("name", folder)]));
        }
        self.status = self.msgf("trash.folder_done", &[("name", folder)]);
        Ok(())
    }

    /// Whether a tab that is not a note shows `path`: a board or a diagram would write the file again.
    pub(super) fn shown_outside_notes(&self, path: &VaultPath) -> bool {
        let is = |p: &VaultPath| p == path;
        let live = self
            .canvas
            .as_ref()
            .and_then(|c| c.path.as_ref())
            .is_some_and(is)
            || self.pdf.as_ref().is_some_and(|p| is(&p.path))
            || self
                .diagram
                .as_ref()
                .and_then(|d| d.path.as_deref())
                .is_some_and(|p| p == path.as_str());
        live || self.all_tabs().any(|t| {
            t.canvas
                .as_ref()
                .and_then(|c| c.path.as_ref())
                .is_some_and(is)
                || t.pdf.as_ref().is_some_and(|p| is(&p.path))
                || t.diagram
                    .as_ref()
                    .and_then(|d| d.path.as_deref())
                    .is_some_and(|p| p == path.as_str())
        })
    }

    // ---- new folders ----

    /// File → New folder: beside the open note.
    pub(super) fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.new_note_folder();
        self.open_folder_prompt(&parent, window, cx);
    }

    pub(super) fn open_folder_prompt(
        &mut self,
        parent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_id.is_none() {
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return;
        }
        let placeholder = self.msg("folder.prompt");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.submit_folder(cx),
                TextBoxEvent::Cancel => this.cancel_folder(cx),
                TextBoxEvent::Changed => {
                    if let Some(state) = this.folder_create.as_mut()
                        && state.error.take().is_some()
                    {
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
        self.log
            .event("folder", &format!("new folder bar in '{parent}'"));
        self.close_tab_prompts();
        // Focus before the state is stored, and once more on the next frame (D307).
        input.update(cx, |b, cx| b.focus(window, cx));
        self.folder_create = Some(FolderCreateState {
            parent: parent.to_string(),
            input,
            error: None,
            focus_pending: true,
        });
        cx.notify();
    }

    fn submit_folder(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.folder_create.as_ref() else {
            return;
        };
        let typed = state.input.read(cx).text(cx);
        let made = folder_target(&state.parent, &typed)
            .map_err(|message| self.msg(message))
            .and_then(|path| {
                let dir = self.vault_root.join(path.as_str());
                if dir.symlink_metadata().is_ok() {
                    return Err(self.msgf("folder.exists", &[("name", path.as_str())]));
                }
                std::fs::create_dir_all(&dir)
                    .map(|()| path)
                    .map_err(|e| self.msgf("folder.failed", &[("reason", &e.to_string())]))
            });
        match made {
            Ok(path) => {
                self.folder_create = None;
                self.log
                    .event("folder", &format!("created {}", path.as_str()));
                // Show it: every folder above it is opened.
                let mut above = path.as_str();
                while let Some((parent, _)) = above.rsplit_once('/') {
                    self.tree.expanded.insert(parent.to_string());
                    above = parent;
                }
                self.status = self.msgf("folder.created", &[("name", path.as_str())]);
                self.refresh_files();
                self.note_find_refocus = true;
            }
            Err(message) => {
                self.log
                    .event("folder", &format!("refused '{typed}': {message}"));
                if let Some(state) = self.folder_create.as_mut() {
                    state.error = Some(message);
                }
            }
        }
        cx.notify();
    }

    fn cancel_folder(&mut self, cx: &mut Context<Self>) {
        if self.folder_create.take().is_some() {
            self.log.event("folder", "cancelled");
            self.note_find_refocus = true;
            cx.notify();
        }
    }

    pub(super) fn folder_create_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let state = self.folder_create.as_ref()?;
        let p = self.palette;
        let (hint, failed) = match (&state.error, state.parent.as_str()) {
            (Some(error), _) => (error.clone(), true),
            (None, "") => (self.msg("folder.hint_top"), false),
            (None, parent) => (self.msgf("folder.hint", &[("parent", parent)]), false),
        };
        Some(
            div()
                .id("folder-create-bar")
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
                        .child(self.msg("folder.prompt"))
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
                            "folder-go",
                            Content::Label(self.msg("folder.create")),
                            Variant::Primary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.submit_folder(cx)),
                            cx,
                        ))
                        .child(self.button(
                            "folder-cancel",
                            Content::Label(self.msg("action.cancel")),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.cancel_folder(cx)),
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_color(rgb(if failed { p.error } else { p.muted }))
                        .child(hint),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_heading_or_block_finds_its_line() {
        use super::super::state::{anchor_offset, heading_link, split_anchor};
        assert_eq!(split_anchor("Note#Part"), ("Note", Some("Part")));
        assert_eq!(split_anchor("#^id"), ("", Some("^id")));
        assert_eq!(split_anchor("paper.pdf#page=3"), ("paper.pdf#page=3", None));
        assert_eq!(split_anchor("Note#"), ("Note#", None));

        let text = "---\na: 1\n---\n# One\n\n## Same\n\nText ^b-1\n\n# Two: *b* #x\n\n## Same\n\n```\n# Code\n```\n";
        let line = |anchor: &str| {
            anchor_offset(text, anchor).map(|at| text[at..].lines().next().unwrap_or_default())
        };
        assert_eq!(line("one"), Some("# One"));
        assert_eq!(line("^b-1"), Some("Text ^b-1"));
        assert_eq!(line("Two: b x"), Some("# Two: *b* #x"));
        assert_eq!(anchor_offset(text, "Same"), text.find("## Same"));
        assert_eq!(anchor_offset(text, "Two: b x#Same"), text.rfind("## Same"));
        for missing in ["Code", "^b", "Two: b x#One", "#"] {
            assert_eq!(anchor_offset(text, missing), None, "{missing}");
        }

        // What "Copy link to this heading" writes is found again.
        assert_eq!(heading_link("a/Note.md", "One"), "[[a/Note#One]]");
        let copied = heading_link("a/Note.md", "Two: *b* #x");
        assert_eq!(copied, "[[a/Note#Two: *b* x]]");
        let (_, anchor) = split_anchor(copied.trim_matches(['[', ']']));
        assert_eq!(line(anchor.unwrap()), Some("# Two: *b* #x"));
    }

    #[test]
    fn a_renamed_file_keeps_its_folder_and_extension_unless_told_otherwise() {
        use super::super::state::{name_range, rename_target};
        let to = |from: &str, typed: &str, folder: bool| {
            rename_target(from, typed, folder).map(|p| p.as_str().to_string())
        };
        for (from, typed, folder, expected) in [
            ("a/Old.md", "New", false, "a/New.md"),
            ("a/Old.md", " New.md ", false, "a/New.md"),
            ("a/Old.md", "/New", false, "New.md"),
            ("a/Old.md", "b/New", false, "b/New.md"),
            ("Old.md", "New", false, "New.md"),
            ("a/v1.2 plan.md", "v1.3 plan", false, "a/v1.3 plan.md"),
            ("a/pic.PNG", "pic2.png", false, "a/pic2.png"),
            ("a/sub", "sub.2", true, "a/sub.2"),
        ] {
            assert_eq!(to(from, typed, folder).as_deref(), Ok(expected), "{typed}");
        }
        for (typed, message) in [
            ("", "rename.invalid"),
            ("b/", "rename.invalid"),
            ("a#b", "rename.link_characters"),
            ("a|b", "rename.link_characters"),
            (".hidden", "rename.hidden"),
            ("../out", "rename.hidden"),
        ] {
            assert_eq!(to("a/Old.md", typed, false), Err(message), "{typed}");
        }
        assert_eq!(
            &"a/v1.2 plan.md"[name_range("a/v1.2 plan.md", false)],
            "v1.2 plan"
        );
        assert_eq!(&"a/sub.2"[name_range("a/sub.2", true)], "sub.2");
    }

    #[test]
    fn a_copy_gets_the_first_free_name_beside_the_file() {
        let taken: HashSet<String> = ["a/note copy.md", "a/note copy 2.md"]
            .map(str::to_string)
            .into();
        assert_eq!(copy_name("a/Note.md", &taken), "a/Note copy 3.md");
        assert_eq!(copy_name("Note.md", &taken), "Note copy.md");
        assert_eq!(copy_name("LICENSE", &taken), "LICENSE copy");
        assert_eq!(copy_name("a.b/c", &taken), "a.b/c copy");
    }

    #[test]
    fn a_link_to_nothing_names_the_note_to_make() {
        let made = |from, target| {
            super::linked_note_path(from, target).map(|path| path.as_str().to_string())
        };
        let some = |path: &str| Some(path.to_string());
        assert_eq!(made("Work/Plan.md", "Ideas"), some("Work/Ideas.md"));
        assert_eq!(made("Plan.md", "Ideas#Later|see"), some("Ideas.md"));
        assert_eq!(
            made("Work/Plan.md", "Home/New one"),
            some("Home/New one.md")
        );
        assert_eq!(made("Plan.md", "Node.js"), some("Node.js.md"));
        assert_eq!(made("Plan.md", "Ideas.md"), some("Ideas.md"));
        for refused in [
            "",
            "#Later",
            "a.PNG",
            "../out",
            "a/",
            ".hidden",
            "https://a.b",
        ] {
            assert_eq!(made("Plan.md", refused), None, "{refused}");
        }
    }

    #[test]
    fn a_new_folder_goes_under_its_parent_and_bad_names_are_refused() {
        let made = |parent, typed| folder_target(parent, typed).map(|p| p.as_str().to_string());
        assert_eq!(made("", " Ideas "), Ok("Ideas".to_string()));
        assert_eq!(made("Work", "2026/Q1/"), Ok("Work/2026/Q1".to_string()));
        assert_eq!(made("Work", "  "), Err("folder.empty"));
        assert_eq!(made("Work", ".git"), Err("rename.hidden"));
        assert_eq!(made("Work", "../up"), Err("rename.hidden"));
    }

    #[test]
    fn only_notes_offer_a_link_and_a_split() {
        let ids = |path| -> Vec<&str> { file_rows(path).iter().map(|r| r.0).collect() };
        assert!(ids("a.md").contains(&"tree.menu.copy_link"));
        assert!(!ids("a.pdf").contains(&"tree.menu.copy_link"));
        assert!(!ids("a.pdf").contains(&"tree.menu.open_split"));
        let ids: Vec<&str> = folder_rows("").iter().map(|r| r.0).collect();
        assert_eq!(
            ids,
            [
                "tree.menu.new_note",
                "tree.menu.new",
                "tree.menu.new_folder",
                "tree.menu.collapse_all"
            ],
            "the empty part of the tree has no folder to rename"
        );
        let new_ids: Vec<&str> = folder_new_rows("notes").iter().map(|r| r.0).collect();
        assert_eq!(
            new_ids,
            [
                "tree.menu.new_base",
                "menu.new_mermaid",
                "menu.new_drawio",
                "menu.new_excalidraw",
                "menu.canvas_new",
                "menu.new_pdf",
                "menu.new_json",
                "menu.new_txt",
            ],
            "the New submenu holds every standalone filetype, including base"
        );
        assert!(
            !ids.contains(&"tree.menu.new_base"),
            "base stays in the New submenu"
        );

        // Every folder-menu action carries the clicked folder, and the New submenu's rows do too,
        // so creation never falls back to the active note's folder.
        let rows = folder_rows("notes");
        assert_eq!(rows[0].1, FileAction::NewNote("notes".to_string()));
        assert_eq!(rows[1].1, FileAction::NewSubmenu("notes".to_string()));
        assert_eq!(rows[2].1, FileAction::NewFolder("notes".to_string()));
        let new_rows = folder_new_rows("notes");
        assert_eq!(new_rows[0].1, FileAction::NewBase("notes".to_string()));
        for (kind, action) in [
            (NewFileKind::Mermaid, &new_rows[1].1),
            (NewFileKind::Drawio, &new_rows[2].1),
            (NewFileKind::Excalidraw, &new_rows[3].1),
            (NewFileKind::Pdf, &new_rows[5].1),
            (NewFileKind::Json, &new_rows[6].1),
            (NewFileKind::Txt, &new_rows[7].1),
        ] {
            assert_eq!(
                *action,
                FileAction::NewStandalone(kind, "notes".to_string()),
                "{kind:?} creates in the clicked folder"
            );
        }
        assert_eq!(
            new_rows[4].1,
            FileAction::NewCanvas("notes".to_string()),
            "New canvas creates in the clicked folder"
        );
    }
}
