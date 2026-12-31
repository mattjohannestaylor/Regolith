//! The window (D1, D2): file tree, note editor and outline, in GPUI with `regolith-markdown-editor-engine` as the
//! editing surface. Compiled only with the `window` feature, so tests and every other crate stay
//! headless. All decisions it draws are made by the headless models of this crate: `FileTreeState`
//! (REQ-FOLD-2), the outline (REQ-TOC-1), the catalog (REQ-SET-3) and the icons (REQ-VIS-4).
//!
//! Written against the GPUI snapshot `gpui-pre =0.3.9` and `regolith-markdown-editor-engine 0.11` from their published
//! API notes, not compiled. Expect small API mismatches on the first build.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use gpui::AnyView;
use gpui::RenderImage;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement,
    KeyBinding, KeyDownEvent, MouseMoveEvent, ParentElement, PathBuilder, PathPromptOptions,
    Pixels, Render, Role, ScrollHandle, SharedString, Styled, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, actions, canvas, div, point, prelude::*, px, rgb, size, svg,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::diagramtab::{DiagramDoc, DiagramState};

use regolith_markdown_app_model::{
    Catalog, CommandSpec, Context as AppContext, Keymap, Registry, Surface, Theme, ThemeMode,
    builtin_themes, format_message, lookup, new_keymap, new_registry, theme_from_toml,
    theme_to_toml, validate_theme,
};
use regolith_markdown_blocks::DEFAULT_BLOCK_TIMEOUT;
use regolith_markdown_editor_engine::{
    EditorEvent, EditorState, LINE_HEIGHT_RATIO, PresentationHit,
};
use regolith_markdown_editor_ui::{EditorPalette, syntax_style};
use regolith_markdown_index::{SearchOptions, parse_query};
use regolith_markdown_syntax::{HeadingRef, headings_of_snapshot, scan};
use regolith_markdown_vault_core::{
    DayDirection, FileKind, MAX_ATTACHMENT_BYTES, RenamePlan, Resolution, VaultError, VaultPath,
    parse_daily_note_path, read_regular,
};
use regolith_markdown_vcs::VcsError;

use crate::applog::{AppLog, describe_key, user_settings_path};
use crate::blockviews::{
    BlockColors, BlockViews, CardAction, CardState, QueuedBlockAction, TOC_KIND, column_widths,
    drawn_blocks_in, header_cells, join_cells, picture_box, saved_views_from, toggle_task_bytes,
    with_default_fill, with_ink,
};
use crate::catalog::english_catalog;
use crate::clock::SystemClock;
use crate::crossvault;
use crate::filetree::{FileTreeState, RowKind, TreeAction, TreeSort};
use crate::foldstore;
use crate::format_buttons;
use crate::graphfilter;
use crate::graphnav::{self, ClickAction, Viewport};
use crate::graphview;
use crate::icons::{icon, is_glyph_only};
use crate::outline::{
    Outline, build_outline, clamp_outline_level, heading_count, outline_rows_up_to,
    toggle_collapsed,
};
use crate::overlays::{
    OverlayRow, all_files, command_rows, files_with_extension, move_selection, search_rows,
    switch_rows,
};
use crate::panes::{self, Panes};
use crate::pdfannotations;
use crate::pdfview::{PAGE_GAP, PdfFailure, PdfView, dark_invert};
use crate::perf::{ActionTimer, FRAME_BUDGET, FrameStats, HoverTrace};
use crate::printing::{FileSink, PrintOptions, PrintSink, print_document};
use crate::shell::{list_view, radius};
use crate::shortcuts::{
    CLOSE_SPLIT_KEY, DRAWIO_KEY, EXCALIDRAW_KEY, MERMAID_EDITOR_KEY, MONTHLY_NOTE_KEY,
    NEW_VAULT_KEY, NEW_WINDOW_KEY, formatting_bar_visible,
};
use crate::sync::{self, CrMap};
use crate::tabs::{TabId, TabList};
use crate::textbox::{TextBox, TextBoxEvent};
use crate::trail::{Place, Trail, Way};
use crate::{
    CARD_FORMAT_BAR_HEIGHT, CARD_FORMAT_BUTTON_SIZE, FORMAT_BAR_BUTTON_SIZE, FORMAT_BAR_GAP,
    FORMAT_BAR_PADDING_Y, FORMAT_BAR_ROW_HEIGHT, FORMAT_BUTTON_SIZE, FORMAT_GAP, FORMAT_SEPARATOR,
    FormatButton, ToolbarMode, format_groups,
};

/// One group of a mode's per-mode toolbar section (built by the pane module that owns the mode).
pub(super) struct ModeToolbarGroup {
    /// Catalog key of the group label above the controls.
    pub(super) label_key: &'static str,
    /// Controls in drawing order; each carries its own flex sizing. The wrapped layout may split
    /// this list at a control boundary across the two rows, keeping order and repeating the label.
    pub(super) items: Vec<AnyElement>,
}
use gpui::{
    Image, ImageFormat, KeyUpEvent, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit,
    ScrollWheelEvent, img,
};
use regolith_markdown_blocks::TocEntry;
use regolith_markdown_blocks::query::RowTarget;
use regolith_markdown_diagram_view::canvas::CanvasDoc;
use regolith_markdown_editor_core::{Selection, Version};
use regolith_markdown_graph::{
    CancelToken, Direction, GraphData, LARGE_GRAPH_NODES, LargeGraphNotice, LayoutOptions,
    NodeKind, Point, Positions, new_layout, positions_from_text, positions_to_text,
};
// Item 18: the pixel operations and undo/redo history live in `media`; the window only drives them.
use regolith_markdown_media::{
    Annotation as ImageAnnotation, Axis, EditSession, Pixel as ImagePixel, Raster,
    Rect as ImageRect, encode_jpegxl, encode_png,
};
use regolith_markdown_pdf_core::{
    Annotation, FitMode, NewPdfAnnotation, OutlineItem, PageImage, PageLink, PdfAnnotationKind,
    PdfBackend, PdfiumBackend, RectF,
};
use regolith_markdown_tasks::IndexedTask;
use regolith_markdown_workspace::CalloutFold;
use regolith_markdown_workspace::{
    ConflictChoice, DocumentId, EventSeq, ExtractSettings, Geometry, HistoryOptions, LaunchRequest,
    OpenedNote, OpenedWindow, PrimaryInstance, RepositoryChoice, SaveResult, Session, SessionEvent,
    SessionId, SessionOptions, SplitDirection, TabLayout, UnsavedChoice, VaultLayout,
    VersionTrigger, ViewId, WindowClosed, WindowId, WindowLayout, Workspace, WorkspaceError,
    WorkspaceOptions, new_workspace,
};

/// Ctrl+1 to Ctrl+9: the tab to show.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = regolith, no_json)]
struct ShowTab(usize);

actions!(
    regolith,
    [
        SaveNote,
        ShowLocalGraph,
        FormulaEditor,
        CycleEditorMode,
        FindInPdf,
        FindNext,
        ReplaceInNote,
        FindPrevious,
        CopyPdfSelection,
        CalloutCollapsed,
        CalloutOpen,
        NewTab,
        NewNote,
        Quit,
        GoBack,
        GoForward,
        NextTab,
        PreviousTab,
        CloseTab,
        ReopenClosedTab,
        SplitRight,
        SplitDown,
        SwitchPane,
        CloseSplit,
        NewWindow,
        MoveTabToNewWindow,
        MoveTabToNextWindow,
        RenameNote,
        OpenVaultHere,
        OpenVaultNewWindow,
        NewVault,
        CloseVault,
        PrintNote,
        OpenSearch,
        QuickSwitch,
        CommandPalette,
        ToggleFormatting,
        OpenSlashMenu,
        OpenSettings,
        OpenHistory,
        TrashNote,
        OpenTrash,
        OpenBacklinks,
        OpenTags,
        OpenTasks,
        OpenCalendar,
        OpenTodo,
        OpenFrontmatterIndex,
        OpenCanvas,
        OpenTemplates,
        OpenProperties,
        OpenDailyNote,
        OpenWeeklyNote,
        OpenMonthlyNote,
        OpenMermaidEditor,
        OpenExcalidraw,
        OpenDrawio,
        DrawioEditLabel,
        DrawioStyle,
        CanvasUndo,
        CanvasRedo,
        CanvasDelete,
        CanvasZoomIn,
        CanvasZoomOut,
        CanvasZoomFit,
        FocusNext,
        FocusPrev
    ]
);

#[cfg(test)]
mod print_tests {
    /// The whole way of a note with formulas onto paper. `REGOLITH_PRINT_OUT` keeps the file, to look at it.
    #[test]
    fn a_note_with_formulas_is_printed_with_their_drawings() {
        let scratch = regolith_markdown_testkit::tempdir::TempDir::new("print").expect("a folder");
        let dir = std::env::var_os("REGOLITH_PRINT_OUT")
            .map_or_else(|| scratch.path().to_path_buf(), std::path::PathBuf::from);
        let note = "# Sums and $\\sqrt{x}$\n\nEnergy $E = mc^2$ in a line, a tall one $\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}$ beside words, and $\\frac{a}{b}$, that is $a/b$. This line is long enough to go on below the matrix, so that the lines under it are seen to make room for what stands in them.\n\n$$\n\\int_0^1 x^2 \\, dx = \\tfrac{1}{3}\n$$\n\n- an item with $\\sum_{i=1}^n i = \\frac{n(n+1)}{2}$\n- one that cannot be drawn: $\\nosuch{x}$\n\n| Name | Formula |\n|---|---|\n| Euler | $e^{i\\pi} + 1 = 0$ |\n\nThe end.\n";
        let (path, left_out) = super::write_note_pdf(
            note,
            "Formulas",
            super::PrintOptions::a4("Formulas"),
            dir,
            None,
        )
        .expect("a PDF");
        assert!(left_out.is_empty(), "{left_out:?}");
        assert!(std::fs::metadata(path).expect("the file").len() > 5_000);
    }
}

/// Lay out a note for paper and write it into `dir`. Returns the file and what was left out.
fn write_note_pdf(
    text: &str,
    title: &str,
    options: PrintOptions,
    dir: PathBuf,
    queries: Option<(Arc<regolith_markdown_blocks::query::MemoryData>, usize)>,
) -> Result<(PathBuf, Vec<String>), String> {
    let draw = |kind: &str, source: &str, width: f32| {
        let queries = queries.as_ref().map(|(data, limit)| {
            let data: &dyn regolith_markdown_blocks::query::QueryData = data.as_ref();
            (data, *limit)
        });
        crate::blockviews::draw_block(kind, source, width as u32, queries)
    };
    let width = options.page_width - 2.0 * options.margin;
    let items = crate::noteprint::note_inputs(text, width, &draw, &crate::mathtext::for_paper);
    let writer = crate::bundled::print_writer();
    let printed = print_document(&items, &options, writer.as_ref()).map_err(|e| e.to_string())?;
    let path = FileSink { dir }.deliver(&printed.bytes, title)?;
    Ok((path, printed.notes))
}

impl RootView {
    /// Starts a drag of the map or of a node (REQ-GRPH-6).
    fn start_drag(&mut self, drag: GraphDrag) {
        if let Some(g) = self.graph.as_mut() {
            g.drag = Some(drag);
        }
    }

    /// Moves the map, or the dragged node, to the pointer (REQ-GRPH-6). When the left button is no longer down,
    /// the drag ends instead. A moved node is pinned where it lands.
    fn drag_move(&mut self, at: (f32, f32), pressed: bool, cx: &mut Context<Self>) {
        let ui_scale = self.metrics.ui_scale;
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let Some(drag) = g.drag.take() else {
            return;
        };
        if !pressed {
            cx.notify();
            return;
        }
        let next = match drag {
            GraphDrag::Pan { last, moved } => {
                let (dx, dy) = (at.0 - last.0, at.1 - last.1);
                g.viewport.pan(dx, dy);
                GraphDrag::Pan {
                    last: at,
                    moved: moved || dx != 0.0 || dy != 0.0,
                }
            }
            GraphDrag::Node { id, last, moved } => {
                let (map_w, map_h) = g.map_size.get();
                let fit = graph::graph_fit(&g.positions, map_w, map_h, ui_scale);
                let scale = fit.scale() * g.viewport.zoom;
                let (dx, dy) = ((at.0 - last.0) / scale, (at.1 - last.1) / scale);
                if let Some(slot) = g.positions.iter_mut().find(|(i, _)| *i == id) {
                    slot.1.x += dx;
                    slot.1.y += dy;
                    g.pins.insert(id.clone(), slot.1);
                }
                GraphDrag::Node {
                    id,
                    last: at,
                    moved: moved || dx != 0.0 || dy != 0.0,
                }
            }
        };
        g.drag = Some(next);
        cx.notify();
    }

    /// The explicit "set default fold" command (D92): writes the callout's fold character into the note, so the
    /// default lives in the file. The editor clears the view state for that callout. The edit marks the note dirty
    /// like any other, and is refused in reading mode.
    fn set_callout_default(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.editor()
            .update(cx, |ed, cx| ed.set_caret_callout_default(collapsed, cx));
        self.log.event(
            "callout",
            if collapsed {
                "default collapsed"
            } else {
                "default open"
            },
        );
        cx.notify();
    }

    /// Save a custom theme as its private token file and remember where it came from (D150). A failure is
    /// reported in the status bar; the appearance on screen still changes, so the person can retry.
    fn store_custom_theme(&mut self, theme: &Theme) {
        match crate::themepref::save_custom_theme(&theme_to_toml(theme)) {
            Ok(_) => {
                if let Err(reason) = crate::themepref::save_theme_file(
                    crate::themepref::saved_theme_file().as_deref(),
                ) {
                    self.status = format!("Could not save the theme choice: {reason}");
                }
            }
            Err(reason) => self.status = format!("Could not save the theme: {reason}"),
        }
    }

    /// Load a theme token file from disk. The file is copied into the app's state folder, so moving or deleting
    /// the original later does not blank the appearance. An invalid file is refused with the reason (D150).
    fn load_theme_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = fileops::chosen_paths(picked.await, &this, cx) else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let loaded = (|| -> Result<Theme, String> {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let theme = theme_from_toml(&text).map_err(|e| e.to_string())?;
                let problems = validate_theme(&theme);
                if problems.is_empty() {
                    Ok(theme)
                } else {
                    Err(crate::themepref::problem_list(&problems))
                }
            })();
            this.update_in(cx, move |this, _window, cx| match loaded {
                Ok(theme) => {
                    this.store_custom_theme(&theme);
                    this.custom_theme = Some(theme);
                    this.apply_current_theme(cx);
                    this.status = format!("Loaded the theme from {}", path.display());
                    this.log
                        .event("theme", &format!("loaded {}", path.display()));
                }
                Err(reason) => {
                    this.status = format!("Could not load the theme: {reason}");
                    this.log.event("error", &format!("theme file: {reason}"));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Go back to the one built-in dark theme (D150, D213).
    fn reset_theme(&mut self, cx: &mut Context<Self>) {
        match crate::themepref::clear_custom_theme() {
            Ok(()) => {
                self.custom_theme = None;
                self.apply_current_theme(cx);
                self.status = "Using the built-in theme".to_string();
                self.log.event("theme", "reset to the built-in theme");
            }
            Err(reason) => {
                self.status = format!("Could not clear the theme: {reason}");
                self.log.event("error", &format!("theme reset: {reason}"));
            }
        }
        cx.notify();
    }

    /// The theme the custom token file selects, or the built-in (D213: always dark).
    fn current_theme(&self) -> Option<Theme> {
        available_themes(self.custom_theme.as_ref())
            .into_iter()
            .next()
    }

    fn apply_current_theme(&mut self, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        let Some(theme) = self.current_theme() else {
            return;
        };
        let palette = palette_of(&theme);
        let style = editor_style(&palette, self.font_fallbacks.clone(), self.scale.weight);
        let theme_id = theme.id.clone();
        self.dark = true;
        self.palette = palette;
        self.metrics = UiMetrics::from_theme(&theme)
            .scaled(self.scale.text, self.scale.ui)
            .weighing(self.scale.weight);
        sync_kit_theme(cx, &theme, palette);
        self.markdown_style = style.clone();
        self.blocks.borrow_mut().set_theme(
            &theme_id,
            BlockColors::from_rgb(
                &theme_id,
                palette.background,
                palette.text,
                palette.muted,
                palette.border,
            ),
        );
        // The card views are made again with the cards; the editor reads them on its next layout. Both sides go
        // together: a new text size or thickness keeps the theme, for which `set_theme` keeps its cards.
        self.blocks.borrow_mut().drop_cards();
        self.block_views.borrow_mut().clear();
        self.cards.clear();
        self.face_block_views.borrow_mut().clear();
        self.face_cards.clear();
        self.block_hosts.borrow_mut().clear();
        // Source mode shows no styling (apply_editor_mode), so a switch keeps it off there.
        let styled = self.editor_mode != EditorMode::Source;
        for tab in self.tabs.tabs() {
            let style = style.clone();
            tab.payload.editor.update(cx, |ed, cx| {
                if styled {
                    ed.set_markdown_style(style, cx);
                }
            });
        }
        // Canvas faces restyle with the theme too, on the active board and in stashed
        // boards alike; a face is read-only, so this is the same style push, nothing else.
        if styled {
            for editor in self.face_editors() {
                let style = style.clone();
                editor.update(cx, |ed, cx| {
                    ed.set_markdown_style(style, cx);
                });
            }
        }
        self.log
            .event("theme", &format!("{theme_id} (dark, high contrast)"));
        cx.notify();
    }

    fn cycle_editor_mode(&mut self, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        let next = match self.editor_mode {
            EditorMode::LivePreview => EditorMode::Source,
            EditorMode::Source => EditorMode::Reading,
            EditorMode::Reading => EditorMode::LivePreview,
        };
        self.apply_editor_mode(next, cx);
    }

    /// Applies an editing mode to the editor (REQ-ED-1, D91). Live preview and reading both show the editor's inline
    /// styling, so the note looks rendered. Source turns the styling off and shows the plain text with its markers.
    /// Reading also sets the editor read-only (the vendored read-only patch, D91): no typing, paste, cut, undo or
    /// widget edit can change the note. Selection, caret movement, copy and scrolling still work. Leaving reading
    /// clears the flag. Text, caret and undo history are not touched by any of these calls.
    fn apply_editor_mode(
        &mut self,
        mode: regolith_markdown_editor_core::EditorMode,
        cx: &mut Context<Self>,
    ) {
        use regolith_markdown_editor_core::EditorMode;
        let style = self.markdown_style.clone();
        let card_style = style.clone();
        let face_style = style.clone();
        let styled = mode != EditorMode::Source;
        let read_only = mode == EditorMode::Reading;
        self.editor().update(cx, |ed, cx| {
            ed.set_read_only(read_only, cx);
            if styled {
                ed.set_markdown_style(style, cx);
            } else {
                ed.clear_markdown_style(cx);
            }
        });
        // An open card editor follows the same mode (§2.6): cycling to Reading mid-edit makes it
        // read-only, and Source shows its raw text, exactly as a note editor does.
        if let Some(card_editor) = self
            .canvas
            .as_ref()
            .and_then(|state| state.editing.as_ref())
            .map(|edit| edit.editor.clone())
        {
            card_editor.update(cx, |ed, cx| {
                ed.set_read_only(read_only, cx);
                if styled {
                    ed.set_markdown_style(card_style, cx);
                } else {
                    ed.clear_markdown_style(cx);
                }
            });
        }
        // Canvas faces follow the mode's styling (owner decision 4) on every board, active
        // or stashed in its tab, but never its read-only flag: a face is always read-only.
        // Clearing in Source matches the tab editor; the pane drops the active board's
        // faces itself (`canvas_sync_faces`), this only unstylizes the stashed ones.
        for editor in self.face_editors() {
            let face_style = face_style.clone();
            editor.update(cx, |ed, cx| {
                if styled {
                    ed.set_markdown_style(face_style, cx);
                } else {
                    ed.clear_markdown_style(cx);
                }
            });
        }
        self.editor_mode = mode;
        self.log.event("mode", &format!("{mode:?}"));
        let key = match mode {
            EditorMode::LivePreview => "status.mode_live_preview",
            EditorMode::Source => "status.mode_source",
            EditorMode::Reading => "status.mode_reading",
        };
        self.status = self.msg(key);
        cx.notify();
    }

    /// Every canvas face editor in the window: the active board's on `self.canvas`, every
    /// other board's faces in its tab's stashed `canvas` payload (both panes, via
    /// `all_tabs`). The active tab's payload holds no board (it was taken onto the window),
    /// so no face is listed twice.
    fn face_editors(&self) -> Vec<Entity<EditorState>> {
        let mut editors = Vec::new();
        if let Some(state) = self.canvas.as_ref() {
            editors.extend(state.face_editors());
        }
        for tab in self.all_tabs() {
            if let Some(state) = tab.canvas.as_ref() {
                editors.extend(state.face_editors());
            }
        }
        editors
    }

    /// The drawn editors that asked for block card `id`, resolved from the hosts its
    /// providers recorded. Undrawn hosts (an inactive tab's editor, a stashed board's face)
    /// need no wake-up: they read the fresh view and height on their next layout. A card no
    /// host recorded falls back to the active tab editor, the pre-host behaviour, so a
    /// provider site that does not record still relayouts.
    fn block_host_editors(&self, id: &str) -> Vec<Entity<EditorState>> {
        let recorded = self
            .block_hosts
            .borrow()
            .get(id)
            .cloned()
            .unwrap_or_default();
        if recorded.is_empty() {
            return vec![self.editor()];
        }
        let mut editors: Vec<Entity<EditorState>> = Vec::new();
        for host in recorded {
            match host {
                BlockHost::Tab => {
                    // Only a note or loose tab draws its editor (the `center` pane); a
                    // canvas tab's dormant editor is never woken for a face's block.
                    if matches!(self.tab().view, TabView::Note | TabView::Loose) {
                        editors.push(self.editor());
                    }
                    let other = self
                        .other
                        .as_ref()
                        .and_then(|other| other.tabs.active())
                        .filter(|tab| matches!(tab.payload.view, TabView::Note | TabView::Loose))
                        .map(|tab| tab.payload.editor.clone());
                    if let Some(editor) = other {
                        editors.push(editor);
                    }
                }
                BlockHost::CardEditor => {
                    if let Some(editor) = self
                        .canvas
                        .as_ref()
                        .and_then(|state| state.editing.as_ref())
                        .map(|edit| edit.editor.clone())
                    {
                        editors.push(editor);
                    }
                }
                BlockHost::Face(card_id) => {
                    if let Some(editor) = self
                        .canvas
                        .as_ref()
                        .and_then(|state| state.faces.get(&card_id))
                        .map(|face| face.editor.clone())
                    {
                        editors.push(editor);
                    }
                }
            }
        }
        editors
    }

    /// Wake each editor that asked for any of `ids`, once per editor per batch: a finished
    /// drawing relayouts its hosts, and hosts that asked for nothing keep their caches.
    fn notify_block_hosts(&self, ids: &[String], cx: &mut Context<Self>) {
        let mut editors: Vec<Entity<EditorState>> = Vec::new();
        for id in ids {
            for editor in self.block_host_editors(id) {
                if !editors.contains(&editor) {
                    editors.push(editor);
                }
            }
        }
        for editor in editors {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    /// Ends the drag in progress (REQ-GRPH-6).
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.graph.as_mut() {
            g.drag = None;
        }
        cx.notify();
    }

    /// Zooms the map by `factor` about its centre (REQ-GRPH-6). `[A]` the zoom is about the centre, not the
    /// pointer: the window does not yet map pointer positions into the map's own frame.
    fn graph_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.log.event("graph", &format!("zoom {factor}"));
        if let Some(g) = self.graph.as_mut() {
            let (map_w, map_h) = g.map_size.get();
            g.viewport
                .zoom_at(factor, map_w / 2.0, map_h / 2.0, map_w, map_h);
        }
        cx.notify();
    }

    /// Moves the keyboard focus to the next node one link away from the anchor (REQ-GRPH-8). With no anchor
    /// yet, the anchor is the local graph's centre, or the first note of a whole-vault graph.
    fn graph_step(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        if g.anchor.is_none() {
            g.anchor = match &g.scope {
                graphview::Scope::Local { centre, .. } => Some(centre.clone()),
                graphview::Scope::Global => g.data.nodes.first().map(|n| n.id.clone()),
            };
        }
        let Some(anchor) = g.anchor.clone() else {
            return;
        };
        let neighbours = graphnav::connected_ids(&g.data, &anchor);
        g.focus = graphnav::step_connected(&neighbours, g.focus.as_deref(), step);
        cx.notify();
    }
}

/// Initialises a new vault in `root`: the app state folder and a starter note. Existing notes and state are
/// never overwritten, so pointing "New vault" at a folder that already holds a vault is harmless (item 9).
pub fn create_vault_files(root: &std::path::Path) -> Result<(), String> {
    let root =
        regolith_markdown_vault_core::validate_vault_root(root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root.join(".regolith")).map_err(|e| e.to_string())?;
    let welcome = root.join("Welcome.md");
    if !welcome.exists() {
        std::fs::write(&welcome, "# Welcome\n\nA fresh Regolith vault.\n")
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

struct RootView {
    /// The process's workspace, shared with every other window (D99).
    ws: SharedWorkspace,
    /// This window and its vault session in the workspace. `None` when the vault did not open.
    window_id: Option<WindowId>,
    session_id: Option<SessionId>,
    /// The last session event this window has seen (REQ-WIN-8).
    event_cursor: EventSeq,
    /// The unfocused pane, when the centre column is split (REQ-WIN-5).
    other: Option<OtherPane>,
    divider_drag: Option<DividerDrag>,
    /// A side pane's width being dragged (D277), and the widths and rails the two panes open with.
    panel_drag: Option<PanelDrag>,
    files_width: f32,
    files_collapsed: bool,
    outline_width: f32,
    outline_collapsed: bool,
    /// The deepest heading level the Outline panel shows (1 to 6; 6 shows every heading).
    outline_max_level: u8,
    /// The tab whose title the pointer went down on; released far from the bar, it becomes a window (REQ-WIN-5).
    tab_drag: Option<crate::tabs::TabId>,
    /// Where the pointer went down on the tab strip. A plain click must not tear a tab into a window;
    /// only a real drag to outside the bar does (D180 audit).
    tab_drag_start: Option<gpui::Point<gpui::Pixels>>,
    rename: Option<RenameState>,
    /// File → Save as: the target path prompt while it is open.
    save_as: Option<SaveAsState>,
    /// Focus returns to the active surface after a Save as prompt closes or saves.
    save_as_refocus: bool,
    /// A saved layout is being restored: tab changes do not write the layout until it is whole.
    restoring: bool,
    /// How this window was launched, to open more windows like it (REQ-WIN-6).
    launch: LaunchOptions,
    /// The process's windows, and this window's place and size (REQ-WIN-4, REQ-WIN-6).
    windows: WindowRegistry,
    geometry: Option<Geometry>,
    /// The layout of every window of the process (shared), and the one last written for this window.
    layouts: LayoutMap,
    last_layout: Option<WindowLayout>,
    /// The views of closed tabs, oldest first, kept attached so a reopened tab keeps its undo history (BV-2).
    closed_views: Vec<ViewId>,
    /// The vault's folder. `.regolith/state.toml` (REQ-ED-13) is kept beneath it.
    vault_root: PathBuf,
    /// The PDF in the pane, when one is open (REQ-PDF-1).
    pdf: Option<PdfPane>,
    /// The window is dark: PDF pages are inverted (REQ-PDF-1). D213 makes this always true.
    dark: bool,
    /// A loaded theme, used instead of the built-in (D150). It must be dark; a light file is refused.
    custom_theme: Option<Theme>,
    /// The OS window title last set (D257), so it is set only when it changes.
    last_window_title: RefCell<String>,
    /// Tabs whose dirty dot has been logged (D257: `tab dirty <title>` when the dot appears).
    dirty_logged: RefCell<HashSet<TabId>>,
    /// The vault picker, when it is shown over a vault (Switch vault, D251). With no vault the picker
    /// shows whatever this holds.
    picker: Option<PickerState>,
    /// D253: the `fonts.prose` setting, and the family the note text is drawn in for it.
    prose_font: String,
    prose_family: SharedString,
    /// ED-6: installed CJK families after CommitMono, for the whole window (None when none is installed).
    font_fallbacks: Option<gpui::FontFallbacks>,
    /// The Custom… note-font box in Settings, while it is shown.
    prose_font_input: Option<Entity<TextBox>>,
    /// The folders of this vault, the boxes that change them (made when the Vault page is shown) and what is
    /// wrong with the texts typed.
    vault_folders: crate::folders::Folders,
    folder_inputs: Vec<(crate::folders::FolderKey, Entity<TextBox>)>,
    folder_problem: Option<String>,
    /// Keeps shortcuts from acting behind Settings or a question (`modal_key`).
    modal_keys: Option<gpui::Subscription>,
    /// Custom… is chosen in Settings (the box shows even before anything was applied).
    prose_font_custom: bool,
    /// The open text-box overlay: search panel, quick switcher, command palette or slash menu.
    overlay: Option<OverlayState>,
    /// Whether the formatting toolbar is showing (REQ-CMD-2).
    formatting_open: bool,
    /// D256: the toolbar's `»` overflow menu, when open.
    format_overflow_open: bool,
    /// The list of vaults over the vault switcher at the foot of the Files panel is open.
    vault_menu_open: bool,
    /// D256: what the toolbar last logged (the overflowed groups, whether the table group showed),
    /// so each change is logged once.
    toolbar_logged: RefCell<(Vec<&'static str>, bool)>,
    /// The top-level menu whose dropdown is open, if any (A2).
    open_menu: Option<MenuId>,
    /// The open submenu's parent row id, if any (MENU-3).
    open_submenu: Option<&'static str>,
    /// D357 hover tracking for the top menus: which parts of the menu area the pointer is over
    /// (the bar, the dropdown, the submenu column, a submenu parent row) and the two-second
    /// deadlines armed when it leaves them, expired by the 50 ms tick — a menu the mouse has
    /// left closes itself, as in every other application.
    menu_bar_hovered: bool,
    menu_dropdown_hovered: bool,
    menu_submenu_hovered: bool,
    hovered_submenu_parent: Option<&'static str>,
    menu_close_deadline: Option<Instant>,
    submenu_close_deadline: Option<Instant>,
    /// A title the hover just switched to: the press that follows confirms it instead of toggling.
    menu_title_hover_switch: Option<MenuId>,
    /// A parent row the hover just opened: the press that follows confirms it instead of toggling.
    submenu_parent_hover_open: Option<&'static str>,
    /// The in-note Find bar's state (D357), belonging to one tab's editor; the four options are
    /// view-wide, read by the Find menu's checkmarks and the bar's chips alike.
    note_find: Option<NoteFind>,
    note_find_case: bool,
    note_find_whole_word: bool,
    note_find_regex: bool,
    note_find_wrap: bool,
    /// The find bar closed since the last frame: hand keyboard focus back to the note editor in
    /// `render` (the `canvas_refocus_root` shape), or the box's unmounted focus handle strands
    /// the keyboard — `ctrl-f` included (D357 review).
    note_find_refocus: bool,
    /// The right-click menu on an Outline row, if any (A3).
    context_menu: Option<ContextMenuState>,
    /// The note whose conflict shows its differences, with the buffer version and the lines they are for.
    conflict_shown: Option<ConflictShown>,
    /// The dictionary in use and the checks that are waiting (`window/spell.rs`).
    spelling: spell::Spelling,
    /// The open right-click menu of a tree row or a tab (D360).
    file_menu: Option<fileops::FileMenuState>,
    /// The new-folder bar (D360).
    folder_create: Option<fileops::FolderCreateState>,
    /// The vault's folders, so an empty one still has a row in the tree (U56).
    folders: Vec<String>,
    /// The small dropdown open on a PDF toolbar cluster (D171).
    pdf_tool_menu: Option<PdfToolCluster>,
    /// How long the keyboard must rest before autosave; configurable in Settings (item 6/28).
    autosave_ms: u64,
    /// Whether this save came from the autosave timer rather than a person (D284): a timed save is
    /// coalesced into one version instead of committing on every pause in typing.
    save_is_automatic: bool,
    /// The two save toggles in the top row (2026-12-10). At most one is on: autosave waits
    /// `autosave_ms`, instant save pins the wait at one second, and both off writes nothing until
    /// Save or Ctrl+S.
    autosave: bool,
    instant_save: bool,
    /// The pair last written to the log, so a keystroke does not repeat the save mode every time.
    save_mode_logged: Cell<Option<(bool, bool)>>,
    /// The open version-history tab, while it is active (item 1).
    history: Option<HistoryState>,
    /// The open Trash tab, while it is active (item 8).
    trash_state: Option<TrashState>,
    /// The open attachment tab, while it is active (item 4).
    attachment: Option<AttachmentState>,
    /// Navigation-panel state: tags (22), tasks (25), frontmatter index (13); backlinks are in the sidebar (D260). Panels are transient views; their state
    /// lives here rather than in the tab payload and is kept while switching tabs.
    tags: Option<PanelState>,
    tasks: Option<PanelState>,
    /// Open Calendar tab state, while it is active.
    calendar: Option<CalendarState>,
    /// Open Todo tab state, while it is active.
    todo: Option<TodoState>,
    frontmatter_index: Option<PanelState>,
    canvas: Option<CanvasTab>,
    /// Space is currently held down, as the root capture key handler last saw it (D4
    /// space-drag). Recorded window-wide because the key-down/-up reach the root whatever
    /// is focused; read only by canvas board/card presses, and only when the root itself
    /// is focused and no card editor is open (see `canvas_space_pan_allowed`).
    canvas_space_held: bool,
    /// When space was last seen going down (including auto-repeat presses). Xwayland
    /// repeat pairs can escape GPUI's 20 ms repeat filter under load (measured: the
    /// held record flickered 14 times in one harness hold), so press eligibility is
    /// `held || a keydown within CANVAS_SPACE_REPEAT_GRACE`, and a space pan is only
    /// ended by a key-up with no recent keydown behind it — the mouse-up ends it
    /// either way. Measured at integration (D305).
    canvas_space_last_down: Option<Instant>,
    /// Closing the card editor leaves keyboard focus wherever GPUI drops it when the
    /// focused editor unmounts (measured: sometimes not the root, which then blocks
    /// space-drag pan by its root-focus guard). The close sets this flag and the next
    /// render — the first place a `&Window` is in hand — returns focus to the root, so
    /// board keyboard work (space-drag, canvas undo chords) resumes deterministically.
    canvas_refocus_root: bool,
    /// The Canvas command's creation prompt (C4): its name box and last refusal, while open.
    /// No canvas tab is open whenever this is `Some` — the command focuses an existing board
    /// instead of asking — so the prompt sits over whatever tab is active.
    canvas_create: Option<CanvasCreateState>,
    /// The Add-link-card prompt (C6 link cards, D337): its address box and last refusal,
    /// while open over a canvas tab. The pair below mirrors the creation prompt's focus
    /// hand-back exactly.
    canvas_link_create: Option<CanvasLinkCreateState>,
    /// Cancelling the link prompt hands keyboard focus back on the next frame.
    canvas_link_create_refocus: bool,
    /// Cancelling the creation prompt hands keyboard focus back on the next frame (the
    /// `canvas_refocus_root` shape, but to the active note's editor: the prompt sat over a note,
    /// and the box's unmount would otherwise drop focus nowhere).
    canvas_create_refocus: bool,
    /// A press on a tree file row that may become a drag onto the board (C4): path, ghost name
    /// and press point captured at the press, on the window so a virtualized row unmounting
    /// mid-drag cannot strand it. `None` except between a file-row press and its release.
    tree_drag: Option<TreeCanvasDrag>,
    /// The click to swallow when a past-threshold tree drag finishes: the file whose release
    /// click (over its own row again, after a drag out and back) must not also open it. Cleared
    /// by the next tree press, so a later genuine click always opens.
    tree_drag_suppress_click: Option<String>,
    image_editor: Option<ImageEditorState>,
    ocr: OcrState,
    /// The read-only note opened through an ordinary file link (D172). The session of the current vault is
    /// never switched: the text is read straight from the linked file.
    foreign_note: Option<ForeignNoteState>,
    /// The open diagram document while its tab is active (D151, D163, D164).
    diagram: Option<crate::diagramtab::DiagramState>,
    /// The editable draw.io tab while it is active; stashed into `NoteTab::drawio` otherwise.
    drawio: Option<crate::drawiotab::DrawioTab>,
    /// The active inline label/style/page-name text box for the draw.io tab.
    drawio_input: Option<Entity<TextBox>>,
    /// A drag, resize or marquee gesture on the draw.io board.
    drawio_gesture: Option<drawio::DrawioGesture>,
    /// The compact draw.io shape palette dropdown is open.
    drawio_palette_open: bool,
    /// Focus returns to the root on the next frame (the `canvas_refocus_root` shape).
    drawio_refocus_root: bool,
    /// The draw.io board surface as last measured: `(origin x, origin y, width, height)`.
    drawio_board: Rc<Cell<(f32, f32, f32, f32)>>,
    /// The active `.base` tab while it is active; stashed into `NoteTab::base` otherwise.
    base: Option<crate::basetab::BaseTab>,
    /// Search box of the Base toolbar while shown.
    base_search_input: Option<Entity<TextBox>>,
    /// Inline cell editor for an editable table cell, with the cell it edits.
    base_cell_input: Option<Entity<TextBox>>,
    base_cell_edit: Option<(usize, usize)>,
    /// Focus returns to the root on the next frame.
    base_refocus_root: bool,
    /// The real gpui-excalidraw editor for each Excalidraw tab (D161). Keyed by tab id so its scene,
    /// selection and undo history survive a tab switch. Other diagram kinds use `diagram` only.
    excalidraw_editors: HashMap<TabId, Entity<gpui_excalidraw::Editor>>,
    /// The Mermaid source text box (the source side of two-way sync).
    diagram_source_input: Option<Entity<TextBox>>,
    /// The property text box for the selected node's label.
    diagram_property_input: Option<Entity<TextBox>>,
    /// The Mermaid board surface as last measured: `(origin x, origin y, width, height)`.
    diagram_board: Rc<Cell<(f32, f32, f32, f32)>>,
    /// The socket connection drag in progress on the Mermaid canvas, if any.
    diagram_drag: Option<DiagramConnectDrag>,
    /// The click-to-connect flow armed by the Add edge action, if any.
    diagram_connect: Option<DiagramConnectMode>,
    templates_panel: Option<PanelState>,
    /// The view to insert a chosen template into; captured when the picker opens (item 24).
    template_target_view: Option<ViewId>,
    /// D260: the right sidebar's active tab, the note it last followed (for the log), its row cache keyed by
    /// (note, tab, vault event position, file-list version, text length), and the open property editor.
    sidebar_tab: sidebar::SidebarTab,
    sidebar_followed: Option<String>,
    #[allow(clippy::type_complexity)]
    sidebar_cache: Option<(
        (String, sidebar::SidebarTab, EventSeq, u64, usize),
        Vec<sidebar::SideRow>,
    )>,
    sidebar_edit: Option<sidebar::SideEdit>,
    /// D261: each tab's own last message, the notes whose last write failed (with the reason), the save state
    /// last logged, and the active note's word count keyed by (document, version).
    tab_messages: crate::statusbar::TabMessages,
    save_failures: std::collections::HashMap<String, String>,
    logged_save_state: Option<crate::statusbar::SaveState>,
    word_cache: Option<((DocumentId, regolith_markdown_editor_core::Version), usize)>,
    /// Work chosen in a text box that needs the window (opening a note, focusing a new box) is done on
    /// the next frame, where `render` has it.
    deferred: Vec<Deferred>,
    /// When the session was last asked to bring its index up to date for an open graph (REQ-GRPH-4).
    index_checked: Instant,
    files: Vec<VaultPath>,
    tree: FileTreeState,
    /// When each file was changed last, as far as the order of the tree has needed it.
    tree_times: HashMap<String, i128>,
    /// The file tree is rebuilt only when the file list or the tree state changes, never on every
    /// frame (D188). The version guards against the list being replaced with a different vault.
    files_version: u64,
    /// The vault's link candidates (D259, ED-3), and the file-list version they were taken at.
    link_candidates: Rc<RefCell<Vec<regolith_markdown_vault_core::LinkCandidate>>>,
    link_candidates_version: Option<u64>,
    tree_rows_cache: Option<(u64, FileTreeState, Arc<Vec<crate::filetree::TreeRow>>)>,
    /// The tree rows' thumbnail pictures for this window's vault (REQ-IMG-5): the disk cache and
    /// the in-memory request state, rebuilt at every vault open and emptied at close.
    thumbnails: thumbnail::ThumbnailManager,
    /// A canvas group's background pictures for this window's vault (C6 groups, slice 1b): the
    /// same thumbnail store and request model in a manager of its own (own ready/in-flight
    /// state at a 1024 px bucket), rebuilt at every vault open and emptied at close beside the
    /// tree's manager.
    group_backgrounds: group_background::GroupBackgroundManager,
    /// The sidebar's own scroll handle: it lets `render` draw only the rows in the viewport (D188).
    tree_scroll: ScrollHandle,
    /// The tabs scroll sideways when they do not fit; the tab named here was last brought into view.
    tab_scroll: ScrollHandle,
    tab_shown: std::cell::RefCell<Option<(usize, usize, String, Pixels)>>,
    /// The rows of the right panel.
    outline_scroll: ScrollHandle,
    /// The outline row the caret was under at the last frame.
    outline_current: Option<usize>,
    /// SET-6: the Settings popup. Each page has its own scroll handle so switching a page keeps
    /// the other pages' positions.
    settings_open: bool,
    settings_page: SettingsPage,
    settings_scrolls: [ScrollHandle; 5],
    /// Coalesces the burst of bounds events a maximize produces into one layout save (D188).
    layout_save_seq: u64,
    /// `pump_session` runs on the 50 ms UI tick, but `Vault::poll_events` walks the whole vault and
    /// The next 30 s safety scan (D191); OS notifications handle ordinary change detection.
    last_vault_poll: Instant,
    /// D268: thinning runs once per session, after the first frame, not at vault open.
    history_maintained: bool,

    /// Startup and slow-path timings go to the app log, so a lag is visible without a profiler (D190).
    session_started: Instant,
    last_perf_log: Instant,
    /// The last due-snapshot error already logged (audit F11, D356 review): a persistently failing
    /// snapshot retries every UI tick, so the same error is logged once per episode, not per tick.
    last_snapshot_error: Option<String>,
    /// Frame pacing, input latency and the ten-second summary (D220).
    perf: FrameStats,
    /// When the last key, click or pointer press reached the window; the frame it causes reports the
    /// wait in the next pacing record (D220).
    input_at: Rc<Cell<Option<Instant>>>,
    /// Pointer enter/leave times for the formatting tooltips, so their show and hide delays are logged
    /// with real times (D220).
    hover: Rc<RefCell<HoverTrace>>,
    /// The headings of the open note, parsed once per document version instead of once per frame (D220).
    outline_cache: Option<(Option<(DocumentId, Version)>, Outline)>,
    /// When set (by `REGOLITH_FRAME_STRESS`), the window asks for the next frame immediately so a
    /// diagnostic run can measure how this compositor, GPU and driver pace frames (D220). `None` in
    /// ordinary use.
    stress_until: Option<Instant>,
    /// Whether the "first frame" line has been written; the frame counter restarts every summary, so
    /// `info.index == 1` is not a reliable first-frame test (D220).
    first_frame_logged: bool,
    /// Changes reported by the OS watcher, drained on the UI tick (D191).
    watch_changes: Arc<StdMutex<Vec<(String, bool)>>>,
    /// Kept alive for as long as the window is open; if watches fail, the safety poll covers it.
    vault_watcher: Option<notify::RecommendedWatcher>,
    /// The open tabs, each with its own note, editor (undo history and caret), dirty flag and scroll position
    /// (REQ-WIN-5, BV-2, D99). The window always has at least one.
    tabs: TabList<NoteTab>,
    /// The placeholder an empty editor shows, from the catalog.
    placeholder: String,
    /// The editing mode (REQ-ED-1, D91).
    editor_mode: regolith_markdown_editor_core::EditorMode,
    /// The inline-styling palette, kept so that live preview can be turned back on (REQ-ED-1).
    markdown_style: regolith_markdown_editor_engine::SyntaxStyle,
    collapsed: BTreeSet<Vec<usize>>,
    palette: Palette,
    /// D233: the theme's type, spacing, radius and motion, read from the token file.
    metrics: UiMetrics,
    /// SET-5: the text and UI factors this window draws with. A capture pins both to 1.0.
    scale: crate::themepref::ScaleSettings,
    catalog: Catalog,
    status: String,
    log: Arc<AppLog>,
    focus: FocusHandle,
    /// Counts edits, so a pending autosave can tell whether anything changed after it was scheduled.
    edit_seq: u64,
    /// The `edit_seq` and time of the last recovery copy (REQ-VLT-6).
    recovery_seq: u64,
    recovery_at: Instant,
    /// The question over the window, when there is one (D360).
    prompt: Option<PromptState>,
    /// Text a crashed run left is asked about on the next tick, when the vault is on screen.
    recovery_offer_due: bool,
    /// The caret moved or the text changed: scroll the note to it after the next frame (U53).
    follow_caret: bool,
    /// Where Back or Forward puts the page: applied once, instead of following the caret.
    place_scroll: Option<f32>,
    /// The list of links or tags under the caret, while one is typed.
    completing: Option<complete::Completing>,
    /// Where the list was closed or used: it stays shut for that link or tag.
    completion_refused: Option<usize>,
    /// Back or Forward is opening a note, which is not a new place in the trail.
    travelling: bool,
    /// The block drawing queue and the finished drawings (shared with the editor's provider).
    blocks: Rc<RefCell<BlockViews>>,
    /// Views of the blocks, by card id, with the height each reserves (read by the editor's provider).
    block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>>,
    /// The saved task views read from the session (REQ-TASK-5), and the stamp of the files they came from.
    saved_views: Vec<regolith_markdown_tasks::View>,
    saved_views_stamp: Option<u64>,
    /// When the view files were last read, in milliseconds. They are read at most once a second.
    saved_views_checked: Option<u64>,
    /// The card entities, to update when their drawing changes.
    cards: HashMap<String, Entity<BlockCard>>,
    /// The display-only twin of each card, drawn inside canvas faces: same drawing and
    /// height, no row click handlers, so a face renders blocks without ever queueing an
    /// action. Created beside `cards` (never for a `[TOC]` card, which faces refuse).
    face_cards: HashMap<String, Entity<BlockCard>>,
    /// Views of the face twins, by card id, with the height each reserves (read by a face
    /// editor's provider, as `block_views` is read by the others').
    face_block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>>,
    /// Which editors asked for each card, recorded by their providers at request time, so
    /// the tick wakes the asking editors when a drawing or its height lands.
    block_hosts: Rc<RefCell<HashMap<String, Vec<BlockHost>>>>,
    /// The note path behind each tab editor's entity id, so an inline `base` block sees its
    /// containing note as `this` (the provider closure runs without `RootView`).
    block_note_paths: Rc<RefCell<HashMap<u64, String>>>,
    /// The clicks the block cards queued, performed in `render`.
    block_actions: Rc<RefCell<Vec<QueuedBlockAction>>>,
    /// The canvas-embed requests the editors' providers recorded (`window/embed.rs`, C5a),
    /// drained by `tick_canvas_embeds` into views.
    embed_pending: Rc<RefCell<Vec<embed::CanvasEmbedRequest>>>,
    /// Views of the canvas embeds, by provider key, with the height each reserves (read by
    /// the editors' embed providers, as `block_views` is read by theirs).
    embed_cache: Rc<RefCell<HashMap<embed::EmbedProviderKey, (AnyView, f32)>>>,
    /// The embed keys a provider has already asked for at the current stamps, so a layout
    /// that asks twice queues once. Cleared with the caches when a stamp moves.
    embed_requested: Rc<RefCell<HashSet<embed::EmbedProviderKey>>>,
    /// The canvas embed view entities, by provider key, to drop when a stamp moves.
    embed_views: HashMap<embed::EmbedProviderKey, Entity<embed::CanvasEmbedView>>,
    /// Boards parsed for embeds, by `(vault path, session index version)`: a redrawn frame
    /// re-reads nothing; a watcher change bumps the version and re-reads once (C5a).
    embed_board_cache:
        HashMap<(String, u64), Result<regolith_markdown_diagram_view::canvas::CanvasDoc, String>>,
    /// Base sources read for embeds, by `(vault path, session index version)`, with the same
    /// one-read-per-version cache and stamp clear as boards.
    embed_base_cache: HashMap<(String, u64), Result<String, String>>,
    /// The `(files_version, index version)` stamp the embed caches above were built at.
    embed_stamp: Option<(u64, u64)>,
    /// Hosts built by the last embed tick, woken once more on the next tick (C5a): the
    /// engine places embed overlays from the previous paint's line tops, so the frame
    /// right after a build still shows the pre-build placement (a placeholder overlays
    /// the miniature beside it) until one more frame runs.
    embed_relayout: Vec<embed::EmbedHost>,
    /// The file opens a miniature's double-click queued (C5b, `window/embed.rs`): vault
    /// paths from file cards, performed in `render` through `click_file` beside the block
    /// actions (`perform_embed_open_requests`, called from `perform_block_actions`).
    embed_open_requests: Rc<RefCell<Vec<String>>>,
    /// The link opens a miniature's double-click queued (D337, `window/embed.rs`):
    /// addresses from link cards, performed in `render` through `follow_link_url`
    /// beside the file opens (`perform_embed_url_open_requests`).
    embed_url_requests: Rc<RefCell<Vec<String>>>,
    /// The inline-image requests the editors' providers recorded (`window/editor_image.rs`,
    /// D353), drained by `tick_editor_images` into decoded pictures.
    editor_image_pending: Rc<RefCell<Vec<editor_image::EditorImageRequest>>>,
    /// The drawn formulas (`window/mathviews.rs`) and the color and size they were drawn for.
    math: Rc<RefCell<mathviews::MathStore>>,
    math_look: Option<mathviews::MathLook>,
    /// The colors of code blocks, set from the theme at every frame (`window/codecolors.rs`).
    code_inks: Rc<std::cell::Cell<codecolors::Inks>>,
    /// The open formula editor (`window/formula.rs`).
    formula: Option<formula::FormulaDialog>,
    /// Screen pixels per layout unit, as of the last frame.
    device_scale: f32,
    /// Decoded editor pictures, by provider key (read by the editors' image providers).
    editor_image_cache:
        Rc<RefCell<HashMap<editor_image::EditorImageProviderKey, Arc<RenderImage>>>>,
    /// The image keys a provider has already asked for at the current stamps, so a layout
    /// that asks twice queues once. Cleared with the caches when a stamp moves.
    editor_image_requested: Rc<RefCell<HashSet<editor_image::EditorImageProviderKey>>>,
    /// Decoded editor pictures by resolved canonical key (vault path + fingerprint), so
    /// two editors asking for one file share one decode.
    editor_image_ready: HashMap<editor_image::EditorImageCanonicalKey, Arc<RenderImage>>,
    /// Canonical keys with a background decode running; later asks join the waiter list.
    editor_image_inflight: HashSet<editor_image::EditorImageCanonicalKey>,
    /// Provider keys waiting on each running decode, filed when the job lands.
    editor_image_waiting: HashMap<
        editor_image::EditorImageCanonicalKey,
        Vec<(editor_image::EditorImageProviderKey, embed::EmbedHost)>,
    >,
    /// The `(files_version, index version)` stamp the editor-image caches were built at.
    editor_image_stamp: Option<(u64, u64)>,
    /// The graph view, when it is open (REQ-GRPH-1 to 8). It replaces the note in the middle of the window.
    graph: Option<GraphView>,
    /// The command registry; the local-graph command is registered in it (REQ-GRPH-2, REQ-CMD-1).
    registry: Box<dyn Registry>,
    /// Counts dispatches of the local-graph command (see `graph_registry`).
    graph_requests: Arc<AtomicUsize>,
}

/// One tick's background-maintenance results (audit F11): due snapshots and due versions.
type MaintenanceResults = Option<(
    Result<
        Vec<regolith_markdown_vcs::SnapshotTrigger>,
        regolith_markdown_workspace::WorkspaceError,
    >,
    Result<Vec<VersionTrigger>, regolith_markdown_workspace::WorkspaceError>,
)>;

impl RootView {
    /// The active tab. The window always has one: `add_tab` runs at start and whenever the last tab closes.
    fn tab(&self) -> &NoteTab {
        self.tabs
            .active()
            .map(|t| &t.payload)
            .expect("the window always has an active tab")
    }

    fn tab_mut(&mut self) -> &mut NoteTab {
        self.tabs
            .active_mut()
            .expect("the window always has an active tab")
    }

    fn editor(&self) -> Entity<EditorState> {
        self.tab().editor.clone()
    }

    /// The editor the formatting commands act on: the floating card editor while a
    /// text card is being edited on the active canvas tab, otherwise the active
    /// tab's note editor. The bool says which, so a caller can keep the
    /// session-facing follow-ups (push edits, outline refresh, autosave) on the
    /// note path only — a card editor has no session document behind it, and its
    /// text is committed to the card when the editor closes. §4.8 (owner,
    /// 2026-12-10): when the bool is false on a canvas tab no card is open, and
    /// the three splice helpers refuse rather than edit the tab's dormant note
    /// editor invisibly.
    fn format_target(&self) -> (Entity<EditorState>, bool) {
        if self.tab().view == TabView::Canvas
            && let Some(editing) = self
                .canvas
                .as_ref()
                .and_then(|state| state.editing.as_ref())
        {
            return (editing.editor.clone(), true);
        }
        (self.editor(), false)
    }

    fn scroll(&self) -> ScrollHandle {
        self.tab().scroll.clone()
    }

    fn open_ref(&self) -> Option<&OpenNote> {
        self.tab().open.as_ref()
    }

    /// Whether the active tab's document has unsaved changes. The session keeps this (REQ-WIN-1), not the window.
    /// Whether Save has something to do with the page in front: a note, a board or a loose file.
    fn page_saves(&self) -> bool {
        self.tab().view == TabView::Canvas
            || self.tab().view == TabView::Drawio
            || self.tab().view == TabView::Base
            || self.tab().loose.is_some()
            || self.open_ref().is_some()
            || (matches!(
                self.tab().view,
                TabView::MermaidEditor | TabView::Excalidraw
            ) && self
                .diagram
                .as_ref()
                .is_some_and(|state| state.inline.is_some()))
    }

    fn is_dirty(&self) -> bool {
        self.tab_dirty(self.tab())
    }

    fn tab_dirty(&self, tab: &NoteTab) -> bool {
        // A board is dirty when its document differs from what was last read or written (ticket
        // §17 C2). The tab that is showing keeps its board on the window, every other one in its
        // payload, exactly as its pane is stashed and restored.
        if tab.view == TabView::Canvas {
            // The active tab's board is the one on the window; identity is the payload itself, since
            // `NoteTab` carries no id of its own.
            let state = match self.tabs.active() {
                Some(active) if std::ptr::eq(&active.payload, tab) => self.canvas.as_ref(),
                _ => tab.canvas.as_ref(),
            };
            return state.is_some_and(CanvasTab::is_dirty);
        }
        if tab.view == TabView::Drawio {
            let state = match self.tabs.active() {
                Some(active) if std::ptr::eq(&active.payload, tab) => self.drawio.as_ref(),
                _ => tab.drawio.as_ref(),
            };
            return state.is_some_and(crate::drawiotab::DrawioTab::is_dirty);
        }
        if tab.view == TabView::Base {
            let state = match self.tabs.active() {
                Some(active) if std::ptr::eq(&active.payload, tab) => self.base.as_ref(),
                _ => tab.base.as_ref(),
            };
            return state.is_some_and(crate::basetab::BaseTab::is_dirty);
        }
        if matches!(tab.view, TabView::MermaidEditor | TabView::Excalidraw) {
            let state = match self.tabs.active() {
                Some(active) if std::ptr::eq(&active.payload, tab) => self.diagram.as_ref(),
                _ => tab.diagram.as_ref(),
            };
            // Standalone diagrams keep their source on the tab until an explicit save; an inline
            // diagram's dirty state is its note fence's dirty state, so switching or closing it
            // writes the edit back first.
            return state.is_some_and(|state| state.inline.is_some() && state.unsaved());
        }
        // A loose file has no document: its own buffer holds the dirty flag (D279).
        if let Some(loose) = tab.loose.as_ref() {
            return loose.buffer.is_dirty();
        }
        tab.open
            .as_ref()
            .and_then(|o| self.with_session(|s| s.document(o.doc).map(|d| d.dirty)))
            .flatten()
            .unwrap_or(false)
    }

    /// Run `f` on this window's session; `None` when the vault did not open. The workspace is borrowed only for the
    /// call, so `f` must not reach the workspace again.
    fn with_session<R>(&self, f: impl FnOnce(&mut dyn Session) -> R) -> Option<R> {
        let id = self.session_id?;
        let mut ws = self.ws.borrow_mut();
        ws.session_mut(id).map(f)
    }

    /// The open tab that shows `view`. Tabs closed for reopening are not reachable here; they are loaded again when
    /// reopened (`reopen_closed_tab`).
    fn slot_mut(&mut self, view: ViewId) -> Option<&mut NoteTab> {
        let shows = |p: &NoteTab| p.open.as_ref().is_some_and(|o| o.view == view);
        if self.tabs.tabs().iter().any(|t| shows(&t.payload)) {
            self.tabs
                .tabs_mut()
                .iter_mut()
                .map(|t| &mut t.payload)
                .find(|p| shows(p))
        } else {
            self.other.as_mut().and_then(|o| {
                o.tabs
                    .tabs_mut()
                    .iter_mut()
                    .map(|t| &mut t.payload)
                    .find(|p| shows(p))
            })
        }
    }

    /// Every open tab of the window, the focused pane's first.
    fn all_tabs(&self) -> impl Iterator<Item = &NoteTab> {
        self.tabs.tabs().iter().map(|t| &t.payload).chain(
            self.other
                .iter()
                .flat_map(|o| o.tabs.tabs().iter().map(|t| &t.payload)),
        )
    }

    /// The note shown by the tab whose editor is `editor`, in either pane.
    fn open_of_editor(&self, editor: &Entity<EditorState>) -> Option<&OpenNote> {
        self.all_tabs()
            .find(|t| t.editor == *editor)
            .and_then(|t| t.open.as_ref())
    }

    /// Load the document's text into the tab's editor again, with its selection (D101). Used when a delta cannot be
    /// shown (a line break would be cut), when the document changed from outside (reload, merge) and when a closed
    /// tab is reopened.
    /// The function a screen reader reads a note's text from (D123, REQ-ED-8): the session's editor for `doc`, turned
    /// into the shown lines and the selection. The editor calls it only when an assistive technology is connected, and
    /// it gives nothing when the session is busy at that moment.
    fn a11y_provider(
        &self,
        doc: DocumentId,
    ) -> Option<regolith_markdown_editor_engine::A11yProvider> {
        let session = self.session_id?;
        let ws = self.ws.clone();
        Some(Rc::new(move || {
            let Ok(mut ws) = ws.try_borrow_mut() else {
                return regolith_markdown_editor_engine::A11yText::default();
            };
            ws.session_mut(session)
                .and_then(|s| s.editor(doc).map(regolith_markdown_editor_ui::access_text))
                .unwrap_or_default()
        }))
    }

    fn reload_view(&mut self, view: ViewId, cx: &mut Context<Self>) {
        let loaded = self
            .with_session(|s| {
                let doc = s.document_of(view)?;
                let text = s.editor(doc)?.text();
                let version = s.document(doc)?.version;
                Some((doc, text, version, s.view_selections(view)))
            })
            .flatten();
        let Some((doc, text, version, selections)) = loaded else {
            return;
        };
        let map = CrMap::from_session_text(&text);
        let editor_text = sync::editor_text(&text);
        let selection = selections.first().map(|sel| map.selection_to_editor(sel));
        let Some(tab) = self.slot_mut(view) else {
            return;
        };
        if let Some(open) = tab.open.as_mut() {
            open.map = map;
            open.version = version;
        }
        let editor = tab.editor.clone();
        self.sync_block_note_paths();
        let provider = self.a11y_provider(doc);
        editor.update(cx, |ed, cx| {
            if let Some(provider) = provider {
                ed.set_a11y_provider(provider);
            }
            ed.set_text(editor_text, cx);
            // A selection still at the very start is the default, not a place the user chose:
            // keep where `set_text` parked the caret (past the frontmatter, so the properties
            // card shows closed, ED-1).
            if let Some((anchor, head)) = selection.filter(|s| *s != (0, 0)) {
                ed.set_selection(anchor, head, cx);
            }
        });
        // The session has to know where the caret was parked: the first undo goes back to the
        // session's selection, and at the very start the next key would be typed before the `---`.
        self.store_selection(&editor, cx);
        self.log
            .event("sync", "the editor loaded the document's text again");
        self.check_spelling(&editor, cx);
        cx.notify();
    }

    /// Give the session what the user did in `source` since the last call: the editor's queued edits become one
    /// transaction on this tab's view (REQ-WIN-2, REQ-ED-11). Returns false when the tab has no document (an empty
    /// tab) or the edits could not be applied, in which case the editor loads the document's text again.
    fn push_editor_edits(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) -> bool {
        if !self.all_tabs().any(|t| t.editor == *source) {
            return false;
        }
        // A loose file has no document; its edits go to the window's own buffer (D279).
        if self.loose_of_editor(source).is_some() {
            return self.push_loose_edits(source, cx);
        }
        let (edits, selection, keystroke) = source.update(cx, |ed, _| {
            (
                ed.take_edits(),
                ed.selection(),
                ed.last_edit_was_keystroke(),
            )
        });
        if edits.is_empty() {
            return true;
        }
        // D220: every edit gets its own record and duration, so typing cost is visible keystroke by keystroke.
        let _timer = ActionTimer::start(self.log.clone(), "edit");
        let Some((view, doc, map)) = self
            .open_of_editor(source)
            .map(|o| (o.view, o.doc, o.map.clone()))
        else {
            return self.adopt_untitled(source, cx);
        };
        let before = self
            .with_session(|s| s.view_selections(view))
            .unwrap_or_default();
        let tx = match sync::edits_to_transaction(&edits, &map, before, selection, keystroke) {
            Ok(tx) => tx,
            Err(e) => {
                self.log.event(
                    "error",
                    &format!("edits did not become a transaction: {e:?}"),
                );
                self.reload_view(view, cx);
                return false;
            }
        };
        let rebuild = sync::map_needs_rebuild(&map, &tx);
        let applied = match self.with_session(|s| s.apply(view, tx)) {
            Some(Ok(applied)) => applied,
            other => {
                self.log.event(
                    "error",
                    &format!(
                        "the session refused an edit: {:?}",
                        other.map(|r| r.map(|_| ()))
                    ),
                );
                self.reload_view(view, cx);
                return false;
            }
        };
        let others = self.with_session(|s| s.views_of(doc).len()).unwrap_or(1) > 1;
        if rebuild || others {
            self.show_applied(doc, &applied, Some(view), cx);
        } else if let Some(open) = self.slot_mut(view).and_then(|t| t.open.as_mut()) {
            // The common case: one view, no CRLF. Nothing to read back, so no copy of the text is made.
            open.version = applied.new_version;
        }
        if self.tab().view == TabView::Base {
            let text = self
                .with_session(|s| s.editor(doc).map(|e| e.text()))
                .flatten();
            if let Some(text) = text {
                self.sync_base_from_text(&text, cx);
            }
        }
        true
    }

    /// Show what the session applied to a document in every one of this window's views of it, except `skip` (the view
    /// that made the edit, whose editor already has it). The text changes through `apply_external_edit`, so no
    /// editor records it as its own edit; each view's selection then comes from the session, which mapped it
    /// (REQ-WIN-2). A change that cannot be expressed as edits loads the text again instead.
    fn show_applied(
        &mut self,
        doc: DocumentId,
        applied: &regolith_markdown_editor_core::Applied,
        skip: Option<ViewId>,
        cx: &mut Context<Self>,
    ) {
        let views = self.with_session(|s| s.views_of(doc)).unwrap_or_default();
        let Some(text) = self
            .with_session(|s| s.editor(doc).map(|e| e.text()))
            .flatten()
        else {
            return;
        };
        let has_cr = text.contains('\r');
        for view in views {
            let Some(old_map) = self
                .slot_mut(view)
                .and_then(|t| t.open.as_ref().map(|o| o.map.clone()))
            else {
                continue;
            };
            let new_map = if old_map.is_identity() && !has_cr {
                old_map.clone()
            } else {
                CrMap::from_session_text(&text)
            };
            let edits = if skip == Some(view) {
                Ok(Vec::new())
            } else {
                sync::applied_to_editor_edits(applied, &old_map, &text)
            };
            let selection = self
                .with_session(|s| s.view_selections(view))
                .and_then(|v| v.first().cloned())
                .map(|sel| new_map.selection_to_editor(&sel));
            let Some(tab) = self.slot_mut(view) else {
                continue;
            };
            if let Some(open) = tab.open.as_mut() {
                open.map = new_map;
                open.version = applied.new_version;
            }
            let editor = tab.editor.clone();
            match edits {
                Ok(edits) => {
                    if skip != Some(view) {
                        editor.update(cx, |ed, cx| {
                            for (range, replacement) in &edits {
                                ed.apply_external_edit(range.clone(), replacement, cx);
                            }
                            if let Some((anchor, head)) = selection {
                                ed.set_selection(anchor, head, cx);
                            }
                        });
                    }
                }
                Err(e) => {
                    self.log.event(
                        "sync",
                        &format!("a delta could not be shown ({e:?}); loading the text again"),
                    );
                    self.reload_view(view, cx);
                }
            }
        }
        if self.tab().view == TabView::Base {
            self.sync_base_from_text(&text, cx);
        }
        cx.notify();
    }

    /// The editor asked for an undo or a redo; the document's history is in the session (REQ-WIN-2: undo is per
    /// document, so an edit made in another tab of the same note is undone first when it was the last).
    fn host_undo_redo(&mut self, source: &Entity<EditorState>, redo: bool, cx: &mut Context<Self>) {
        // What is undone must be seen: the caret goes there, and it can be pages away.
        self.follow_caret |= *source == self.editor();
        // A loose tab's history is its own buffer's, not a session document's (D279).
        if self.loose_of_editor(source).is_some() {
            self.loose_undo_redo(source, redo, cx);
            return;
        }
        self.push_editor_edits(source, cx);
        let Some((view, doc)) = self.open_of_editor(source).map(|o| (o.view, o.doc)) else {
            return;
        };
        let result = self.with_session(|s| if redo { s.redo(view) } else { s.undo(view) });
        match result {
            Some(Ok(Some(applied))) => {
                self.show_applied(doc, &applied, None, cx);
                self.refresh_outline(cx);
                self.schedule_autosave(cx);
            }
            Some(Ok(None)) => {}
            other => self.log.event(
                "error",
                &format!("undo or redo failed: {:?}", other.map(|r| r.map(|_| ()))),
            ),
        }
        cx.notify();
    }

    /// Keep the session's selection of this tab's view current, so `selection_before` of the next edit and the layout
    /// file are right (REQ-WIN-2, REQ-ED-13). Pending edits go first, so the session's text is what the selection
    /// is measured against.
    fn store_selection(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) {
        if !self.push_editor_edits(source, cx) {
            return;
        }
        let (anchor, head) = source.read(cx).selection();
        let Some((view, selection)) = self
            .open_of_editor(source)
            .map(|o| (o.view, o.map.selection_to_session(anchor, head)))
        else {
            return;
        };
        self.with_session(|s| s.set_view_selections(view, vec![selection]));
    }

    /// The vault's files from the session (REQ-WIN-1: the window holds no vault of its own).
    ///
    /// A refreshed list that is identical to the old one keeps the version, so a change the window
    /// does not show (a log line, a file outside the tree's interest) never throws away the cached
    /// rows and re-allocates one element per file (D220).
    /// D234: every press is acknowledged in the log; the real-window harness waits for this line before
    /// it decides a click was lost. The root logs it in the capture phase, and each floating layer that
    /// occludes the root (menus, the context menu, the overlay panel) logs it too, since an occluded
    /// root never sees the press.
    pub(super) fn note_press(&mut self, ev: &MouseDownEvent) {
        self.input_at.set(Some(Instant::now()));
        let button = match ev.button {
            MouseButton::Left => "left",
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
            _ => "other",
        };
        self.log.event(
            "pointer",
            &format!(
                "down {button} at {:.0},{:.0}",
                ev.position.x.as_f32(),
                ev.position.y.as_f32()
            ),
        );
    }

    /// Take the vault's link candidates again when the file list changed, and restyle every editor so
    /// a link to a note that now exists (or no longer does) redraws (ED-3, D259).
    fn refresh_link_candidates(&mut self, cx: &mut Context<Self>) {
        if self.link_candidates_version == Some(self.files_version) || self.session_id.is_none() {
            return;
        }
        self.link_candidates_version = Some(self.files_version);
        let list = self
            .with_session(|s| s.link_candidates())
            .unwrap_or_default();
        *self.link_candidates.borrow_mut() = list;
        let candidates = self.link_candidates.clone();
        let from = VaultPath::new("index.md").ok();
        self.markdown_style.link_exists = Some(Rc::new(move |page: &str| {
            let Some(from) = from.as_ref() else {
                return true;
            };
            let scanned = regolith_markdown_syntax::scan(&format!("[[{page}]]"));
            let Some(link) = scanned.links.first() else {
                return true;
            };
            !matches!(
                regolith_markdown_vault_core::resolve_link_among(from, link, &candidates.borrow()),
                Resolution::Unresolved
            )
        }));
        self.markdown_style.block_label_gen = self.markdown_style.block_label_gen.wrapping_add(1);
        let styled = self.editor_mode != regolith_markdown_editor_core::EditorMode::Source;
        if styled {
            let style = self.markdown_style.clone();
            for tab in self.tabs.tabs() {
                let style = style.clone();
                tab.payload
                    .editor
                    .update(cx, |ed, cx| ed.set_markdown_style(style, cx));
            }
            // Faces restyle with the tabs, so a link's existence colour stays true there too.
            for editor in self.face_editors() {
                let style = style.clone();
                editor.update(cx, |ed, cx| ed.set_markdown_style(style, cx));
            }
        }
    }

    fn refresh_files(&mut self) {
        let started = Instant::now();
        let files = self.with_session(|s| {
            s.list_files()
                .map(|entries| {
                    let (folders, files): (Vec<_>, Vec<_>) = entries
                        .into_iter()
                        .partition(|e| e.kind == FileKind::Folder);
                    (
                        folders
                            .into_iter()
                            .map(|e| e.path.as_str().to_string())
                            .collect::<Vec<_>>(),
                        files.into_iter().map(|e| e.path).collect::<Vec<_>>(),
                    )
                })
                .unwrap_or_default()
        });
        if let Some((folders, files)) = files {
            let changed = files != self.files || folders != self.folders;
            self.files = files;
            self.folders = folders;
            if changed {
                self.files_version = self.files_version.wrapping_add(1);
            }
            let elapsed = started.elapsed();
            if elapsed >= Duration::from_millis(4) {
                self.log.event(
                    "perf",
                    &format!(
                        "file list {} entries in {} ms ({})",
                        self.files.len(),
                        elapsed.as_millis(),
                        if changed {
                            "changed: the tree is rebuilt"
                        } else {
                            "unchanged: cached rows kept"
                        }
                    ),
                );
            }
        }
    }

    fn report_vcs_refusal(&mut self, error: &VcsError) {
        let reason = match error {
            VcsError::OfflinePolicyRefusal(message) => message.as_str(),
            other => {
                return self
                    .log
                    .event("error", &format!("Git is unavailable: {other:?}"));
            }
        };
        self.log
            .event("error", &format!("Git history disabled: {reason}"));
        self.status = format!("Git history disabled: {reason}");
    }

    /// Opening skips ordinary startup events, but an offline-policy refusal is user-visible status, not
    /// a file change. Report one that was already present when this window adopted the session.
    /// The session retains the refusal as state (Vault D8), so this reads that rather than
    /// scanning event history, which pruning may already have dropped.
    fn report_initial_vcs_refusal(&mut self) {
        let refusal = self.with_session(|s| s.vcs_disabled_reason()).flatten();
        if let Some(error) = refusal {
            self.report_vcs_refusal(&error);
        }
    }

    /// Log a failed background-maintenance result (audit F11, D356): snapshot and version timers run
    /// on the UI tick, and their `Err`s were discarded at this layer, leaving no line in the app log
    /// or anywhere else. `None` (no session) and `Ok` stay silent, as before.
    fn log_maintenance_results(&mut self, maintenance: MaintenanceResults) {
        let Some((snapshots, versions)) = maintenance else {
            return;
        };
        match snapshots {
            // A snapshot failure that never clears retries on every tick (the session only
            // advances its throttle on success), so the same error logs once per episode —
            // again only after a success or a different error (D356 review finding 3).
            Err(error) => {
                let detail = format!("due snapshots failed: {error:?}");
                if self.last_snapshot_error.as_deref() != Some(detail.as_str()) {
                    self.log.event("error", &detail);
                    self.last_snapshot_error = Some(detail);
                }
            }
            Ok(_) => self.last_snapshot_error = None,
        }
        if let Err(error) = versions {
            self.log
                .event("error", &format!("due versions failed: {error:?}"));
        }
    }

    /// Bring the session up to date with the folder and show what changed from outside or in another window: a clean
    /// document reloaded, a dirty one merged or put in conflict (REQ-VLT-5, REQ-WIN-8). Runs on the UI tick.
    fn pump_session(&mut self, cx: &mut Context<Self>) {
        let cursor = self.event_cursor;
        // D191: the OS watcher reports changes as they happen. A full walk of a 66k-file vault is
        // now only a 30 s safety net for the rare watcher miss, never the change-detection path.
        let now = Instant::now();
        let batch: Vec<(String, bool)> = {
            let mut queue = self.watch_changes.lock().expect("the file-watch queue");
            let mut seen = HashSet::new();
            // Several events can name the same path in one tick; one index update is enough.
            queue
                .drain(..)
                .filter(|path| seen.insert(path.clone()))
                .collect()
        };
        if !batch.is_empty() {
            let started = Instant::now();
            let count = batch.len();
            self.with_session(|s| {
                s.pump_paths(&batch);
            });
            // REQ-IMG-5: a changed file's picture is forgotten here, where the watcher batch is
            // applied, so size+mtime alone never has to spot a same-size edit (preserved mtime).
            for (path, _) in &batch {
                self.invalidate_thumbnails(path);
                // C6 groups (slice 1b): the same batch forgets a changed background
                // picture, so a same-size edit with a preserved mtime still replaces itself.
                self.invalidate_group_backgrounds(path);
            }
            let elapsed = started.elapsed();
            if elapsed >= Duration::from_millis(2) {
                self.log.event(
                    "perf",
                    &format!(
                        "watch {count} paths applied in {} ms ({} files)",
                        elapsed.as_millis(),
                        self.files.len()
                    ),
                );
            }
        } else {
            // Quiet tick: still drain the extract worker's finished jobs (D352/M2).
            // `pump_paths` with an empty batch does that and nothing else, so pickup
            // latency is this tick's, not the 30 s safety poll's below.
            self.with_session(|s| {
                s.pump_paths(&[]);
            });
        }
        let poll_due = now.duration_since(self.last_vault_poll) >= Duration::from_secs(30);
        if poll_due {
            self.last_vault_poll = now;
            let scan_started = Instant::now();
            let maintenance = self.with_session(|s| {
                // Snapshots whose time has come (REQ-WIN-9: per vault, not per window), then the
                // version timer (D268). Failures are logged below (audit F11): these results were
                // discarded, so a snapshot or version failure left no line anywhere.
                let snapshots = s.run_due_snapshots(now_ms());
                let versions = s.run_due_versions(now_ms());
                s.pump();
                (snapshots, versions)
            });
            self.log_maintenance_results(maintenance);
            let scan_ms = scan_started.elapsed();
            // D190: a scan that blocked the UI long enough to be felt is recorded, at most once
            // every 10 s so a quiet vault does not fill the log.
            if scan_ms > Duration::from_millis(50)
                && self.last_perf_log.elapsed() >= Duration::from_secs(10)
            {
                self.last_perf_log = Instant::now();
                self.log.event(
                    "perf",
                    &format!(
                        "safety vault scan {} ms for {} files",
                        scan_ms.as_millis(),
                        self.files.len()
                    ),
                );
            }
        } else {
            let maintenance = self.with_session(|s| {
                let snapshots = s.run_due_snapshots(now_ms());
                let versions = s.run_due_versions(now_ms());
                (snapshots, versions)
            });
            self.log_maintenance_results(maintenance);
        }
        // D268 §9: thinning once per session, on the first tick rather than at vault open, so the
        // first frame is not delayed. It is itself limited to once a day per vault on disk. The
        // reading is epoch ms, not the timers' monotonic `now_ms()`: the session stores and
        // compares it as Unix seconds (see `epoch_ms` in `window/state.rs`).
        if !self.history_maintained {
            self.history_maintained = true;
            let started = Instant::now();
            if let Some(Err(error)) = self.with_session(|s| s.run_history_maintenance(epoch_ms())) {
                self.log
                    .event("error", &format!("history maintenance failed: {error:?}"));
            }
            let elapsed = started.elapsed();
            if elapsed >= Duration::from_millis(50) {
                self.log.event(
                    "perf",
                    &format!("history maintenance {} ms", elapsed.as_millis()),
                );
            }
        }
        let Some(events) = self.with_session(|s| s.events_after(cursor)) else {
            return;
        };
        let Some((last, _)) = events.last() else {
            return;
        };
        self.event_cursor = *last;
        // Vault D8: record consumption so the session can drop events every live window
        // has passed; the retained history then stays bounded by the slowest window.
        if let Some(window_id) = self.window_id {
            let seen_through = *last;
            self.with_session(|s| s.advance_event_cursor(window_id, seen_through));
        }
        let mut files_changed = false;
        // The paths whose files appeared or vanished in this batch. A modified file that is already
        // in the list changes nothing here, so an ordinary save costs no vault walk (D220).
        let mut list_changes: Vec<VaultPath> = Vec::new();
        let mut base_changed: BTreeSet<VaultPath> = BTreeSet::new();
        let mut docs: BTreeSet<DocumentId> = BTreeSet::new();
        let mut reloaded_docs: BTreeSet<DocumentId> = BTreeSet::new();
        let mut conflicted: Option<DocumentId> = None;
        let mut vcs_refused: Option<VcsError> = None;
        let mut vcs_failed: Option<VcsError> = None;
        let mut version_created: Option<(VersionTrigger, usize)> = None;
        let mut history_notice: Option<String> = None;
        for (_, event) in &events {
            match event {
                SessionEvent::FileChanged(path) => {
                    self.tree_file_changed(path.as_str());
                    list_changes.push(path.clone());
                    if crate::basetab::is_base_path(path.as_str()) {
                        base_changed.insert(path.clone());
                    }
                }
                SessionEvent::DocumentSaved(d) => {
                    let info = self
                        .with_session(|s| {
                            let path = s.document(*d)?.path.clone();
                            let text = s.editor(*d)?.text();
                            Some((path, text))
                        })
                        .flatten();
                    if let Some((path, text)) = info {
                        self.tree_file_changed(path.as_str());
                        if crate::basetab::is_base_path(path.as_str()) {
                            self.mark_base_saved_at(&path, &text);
                        }
                    }
                }
                SessionEvent::DocumentReloaded(d) => {
                    docs.insert(*d);
                    reloaded_docs.insert(*d);
                }
                SessionEvent::DocumentMerged(d) => {
                    docs.insert(*d);
                }
                SessionEvent::DocumentConflict(d) => {
                    conflicted = Some(*d);
                    let path = self
                        .with_session(|s| s.document(*d).map(|d| d.path.clone()))
                        .flatten();
                    if let Some(path) = path
                        && crate::basetab::is_base_path(path.as_str())
                    {
                        self.mark_base_save_failed(&path, "the base file changed on disk");
                    }
                }
                SessionEvent::VcsRefused(error) => vcs_refused = Some(error.clone()),
                SessionEvent::VcsFailed(error) => vcs_failed = Some(error.clone()),
                SessionEvent::VersionCreated { trigger, changed } => {
                    version_created = Some((*trigger, *changed));
                }
                SessionEvent::HistoryNotice(text) => history_notice = Some(text.clone()),
                // D268 §9: the two maintenance lines are structured evidence, kept out of the
                // status bar (the user already gets the "History thinned" notice).
                SessionEvent::HistoryMaintenance {
                    kept,
                    dropped,
                    protected,
                    thin_ms,
                    compacted,
                    gc_ms,
                    gc_error,
                } => {
                    self.log.event(
                        "history",
                        &format!(
                            "thinned kept={kept} dropped={dropped} protected={protected} ms={thin_ms}"
                        ),
                    );
                    if *compacted {
                        self.log
                            .event("history", &format!("compacted auto=true ms={gc_ms}"));
                    } else if let Some(reason) = gc_error {
                        self.log.event(
                            "history",
                            &format!("compacted auto=false ms={gc_ms} error={reason}"),
                        );
                    }
                }
                // A swallowed background failure (F7): log evidence only, kept out of the status
                // bar like the maintenance lines above.
                SessionEvent::OperationFailed { operation, message } => {
                    self.log
                        .event("error", &format!("{operation} failed: {message}"));
                }
                _ => {}
            }
        }
        for path in base_changed {
            self.handle_base_file_changed(&path, cx);
        }
        // A view whose document is at a version other than the one its editor shows is loaded again; the views that
        // made the edit are already at the current version, so their own edits cause nothing here.
        let mut stale: Vec<ViewId> = Vec::new();
        for tab in self.all_tabs() {
            let Some(open) = tab.open.as_ref() else {
                continue;
            };
            let current = self
                .with_session(|s| s.document(open.doc).map(|d| d.version))
                .flatten();
            if docs.contains(&open.doc) || current.is_some_and(|v| v != open.version) {
                stale.push(open.view);
            }
        }
        for view in stale {
            self.reload_view(view, cx);
        }
        for doc in reloaded_docs {
            let info = self
                .with_session(|s| {
                    let path = s.document(doc)?.path.clone();
                    let text = s.editor(doc)?.text();
                    Some((path, text))
                })
                .flatten();
            if let Some((path, text)) = info
                && crate::basetab::is_base_path(path.as_str())
            {
                self.adopt_base_reloaded_document(&path, &text, cx);
            }
        }
        if !list_changes.is_empty() {
            let started = Instant::now();
            for path in list_changes {
                let absolute = self
                    .vault_root
                    .join(path.as_str().replace('/', std::path::MAIN_SEPARATOR_STR));
                let exists = absolute.is_file();
                match (exists, self.files.binary_search(&path)) {
                    (true, Err(index)) => {
                        self.files.insert(index, path);
                        files_changed = true;
                    }
                    (false, Ok(index)) => {
                        self.files.remove(index);
                        files_changed = true;
                    }
                    _ => {}
                }
            }
            let elapsed = started.elapsed();
            if files_changed {
                self.files_version = self.files_version.wrapping_add(1);
            }
            if elapsed >= Duration::from_millis(2) {
                self.log.event(
                    "perf",
                    &format!(
                        "file list updated in {} ms ({} in the list, changed {files_changed})",
                        elapsed.as_millis(),
                        self.files.len()
                    ),
                );
            }
        }
        self.sync_tab_paths();
        if let Some(doc) = conflicted {
            let name = self
                .with_session(|s| s.document(doc).map(|d| d.path.file_name().to_string()))
                .flatten()
                .unwrap_or_default();
            self.status = self.msgf("status.conflict", &[("name", &name)]);
        }
        if let Some(error) = vcs_refused {
            self.report_vcs_refusal(&error);
        } else if let Some(error) = vcs_failed {
            self.status = format!("Version history: {}", safety::vcs_reason(&error));
            self.log
                .event("error", &format!("Git operation failed: {error:?}"));
        }
        if let Some((trigger, changed)) = version_created {
            let name = match trigger {
                VersionTrigger::Idle => "idle",
                VersionTrigger::Pinned => "pinned",
                VersionTrigger::Close => "close",
                VersionTrigger::Save => "save",
            };
            self.status = format!("Version saved: {changed} notes changed");
            self.log.event(
                "history",
                &format!("version created ({name}, {changed} files)"),
            );
            // An open History pane shows the new row without being reopened.
            if self.history.is_some() {
                self.reload_history(cx);
            }
        }
        if let Some(notice) = history_notice {
            self.log.event("history", &notice);
            self.status = notice;
        }
        cx.notify();
    }

    /// A new editor for a tab, set up as the other tabs are: the markdown style, the current editing mode, the block
    /// provider and the handlers for its events (REQ-ED-1, REQ-BLK-3).
    fn new_tab_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        use regolith_markdown_editor_core::EditorMode;
        let placeholder = self.placeholder.clone();
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        let (mode, style) = (self.editor_mode, self.markdown_style.clone());
        editor.update(cx, |ed, cx| {
            // The session owns the text, the undo history and the dirty state (D101): the editor reports its edits,
            // asks the host to undo and redo, and never rewrites a byte the user did not type (ZG1).
            ed.set_host_history(true);
            ed.set_normalize_math_on_edit(false);
            ed.set_read_only(mode == EditorMode::Reading, cx);
            if mode != EditorMode::Source {
                ed.set_markdown_style(style, cx);
            } else {
                ed.clear_markdown_style(cx);
            }
        });
        let (queue, views, hosts, note_paths) = (
            self.blocks.clone(),
            self.block_views.clone(),
            self.block_hosts.clone(),
            self.block_note_paths.clone(),
        );
        let install_id = editor.entity_id().as_u64();
        editor.update(cx, |ed, _| {
            ed.set_block_provider(move |kind, source, width| {
                let this_path = note_paths.borrow().get(&install_id).cloned();
                let id = queue.borrow_mut().request_with_this(
                    kind,
                    source,
                    f32::from(width).max(1.0) as u32,
                    this_path.as_deref(),
                )?;
                {
                    let mut hosts = hosts.borrow_mut();
                    record_block_host(&mut hosts, &id, BlockHost::Tab);
                }
                let views = views.borrow();
                views.get(&id).map(|(v, h)| (v.clone(), px(*h)))
            });
        });
        // C5a: the board embed provider, at depth 0 (a tab editor encloses no miniature).
        // Every tab editor is built here — notes, loose files, canvas and diagram tabs —
        // so this one install covers them all; card editors and faces install their own
        // at depth 1 (`window/diagram.rs`, `window/embed.rs`).
        self.install_canvas_embed_provider(&editor, embed::EmbedHost::Tab, 0, cx);
        // D353 (slice 8): the inline-image provider, so a note's `![](src)` pictures draw
        // in the editor (standalone lines and mid-text alike) instead of showing raw source.
        self.install_editor_image_provider(&editor, embed::EmbedHost::Tab, cx);
        self.install_math_provider(&editor, embed::EmbedHost::Tab, cx);
        self.install_code_colors(&editor, cx);
        self.install_spelling(&editor, cx);
        cx.subscribe(
            &editor,
            |this: &mut RootView, source, event: &EditorEvent, cx| {
                this.log.event("editor", event_name(event));
                match event {
                    EditorEvent::Changed => {
                        this.follow_caret = true;
                        this.push_editor_edits(&source, cx);
                        this.refresh_outline(cx);
                        this.schedule_autosave(cx);
                        this.update_completion(&source, true, cx);
                        this.check_spelling(&source, cx);
                        cx.notify();
                    }
                    EditorEvent::SelectionChanged => {
                        this.follow_caret = true;
                        this.store_selection(&source, cx);
                        this.update_completion(&source, false, cx);
                        this.spelling_caret_moved(&source, cx);
                        cx.notify();
                    }
                    EditorEvent::UndoRequested => this.host_undo_redo(&source, false, cx),
                    EditorEvent::RedoRequested => this.host_undo_redo(&source, true, cx),
                    EditorEvent::OpenWikiLink(target) => this.follow_wiki_link(target.as_ref(), cx),
                    EditorEvent::OpenTag(tag) => this.follow_tag(tag.to_string(), cx),
                    EditorEvent::Rendered(fact) => this.log.event("editor", fact.as_ref()),
                    EditorEvent::OpenLink(url) => this.follow_link_url(url.as_ref(), cx),
                    EditorEvent::LearnWord(word) => this.learn_word(word.as_ref(), cx),
                    EditorEvent::EditMath {
                        range,
                        source: latex,
                        inline,
                        ..
                    } => {
                        this.deferred.push(Deferred::FormulaAt(
                            source.clone(),
                            range.clone(),
                            latex.to_string(),
                            !inline,
                        ));
                        cx.notify();
                    }
                    _ => {}
                }
            },
        )
        .detach();
        editor
    }

    /// Adds a tab with an empty note and makes it the active one.
    fn add_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TabId {
        let editor = self.new_tab_editor(window, cx);
        let id = self.tabs.open(NoteTab {
            open: None,
            editor,
            scroll: ScrollHandle::new(),
            pdf: None,
            graph: None,
            history: None,
            trash: None,
            attachment: None,
            diagram: None,
            drawio: None,
            base: None,
            diagram_source_input: None,
            diagram_property_input: None,
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            trail: Default::default(),
            view: TabView::Note,
            collapsed: BTreeSet::new(),
        });
        self.after_tab_change(window, cx);
        id
    }

    /// Opens the standing start tab when the last tab has closed (TABS-1): no document, not drawn in
    /// the strip, not saved in the layout and not closable. It keeps the window's one-active-tab
    /// invariant, so the editor accessors and the pane render need no `Option`.
    fn show_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            drawio: None,
            base: None,
            diagram_source_input: None,
            diagram_property_input: None,
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            trail: Default::default(),
            view: TabView::Start,
            collapsed: BTreeSet::new(),
        });
        self.after_tab_change(window, cx);
    }

    /// The active tab when it can be closed: everything except the standing start tab (TABS-1).
    fn closable_tab(&self) -> Option<TabId> {
        self.tabs
            .active()
            .filter(|tab| tab.payload.view != TabView::Start)
            .map(|tab| tab.id)
    }

    /// Closes the active tab, or logs that there is none (TABS-1): `ctrl-w` on the start surface
    /// must not bring a note back.
    fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.closable_tab() {
            Some(id) => self.close_tab(id, window, cx),
            None => self.log.event("tab", "no tab to close"),
        }
    }

    /// Leaving the active tab: its unsaved text is written first (REQ-ED-3). Returns false, and keeps the tab in place,
    /// when the text cannot be written.
    fn leave_active_tab(&mut self, cx: &mut Context<Self>) -> bool {
        // An open card editor's text is not in the board document until it closes, so it is
        // committed before the dirty check (§2.6): the save below then writes it, and no editor
        // is stashed uncommitted into an inactive tab. A no-op off a canvas tab. An open edge
        // popover's label commits the same way (C3).
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        if self.tab().view == TabView::Drawio {
            let _ = self.drawio_commit_editor(cx);
        }
        if self.tab().view == TabView::Excalidraw {
            self.sync_excalidraw_source(cx);
        }
        if !self.is_dirty() {
            return true;
        }
        self.save(cx);
        if self.is_dirty() {
            // A board with no file cannot be written, so it must not trap the window: its tab
            // can be left, and the board goes when the tab does. Since C4 no product path builds
            // such a board (the command creates the file first); this is the defensive arm.
            if self.tab().view == TabView::Canvas
                && self
                    .canvas
                    .as_ref()
                    .is_some_and(|state| state.path.is_none())
            {
                self.log.event(
                    "canvas",
                    "left the unsaved board: it has no file, so it lives only while its tab is open",
                );
                return true;
            }
            if self.tab().view == TabView::Drawio
                && self
                    .drawio
                    .as_ref()
                    .is_some_and(|state| state.inline.is_none() && state.path.is_none())
            {
                self.log.event(
                    "drawio",
                    "left the unsaved drawing: it has no file, so it lives only while its tab is open",
                );
                return true;
            }
            let name = self
                .tab()
                .loose
                .as_ref()
                .map(|loose| {
                    loose
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default()
                })
                .or_else(|| self.open_ref().map(|o| o.path.file_name().to_string()))
                // A board has no `open` note, so its name comes from the board's own file.
                .or_else(|| {
                    self.canvas
                        .as_ref()
                        .and_then(|state| state.path.as_ref())
                        .map(|path| path.file_name().to_string())
                })
                .or_else(|| {
                    self.drawio
                        .as_ref()
                        .and_then(|state| state.path.as_ref())
                        .map(|path| path.file_name().to_string())
                })
                .or_else(|| {
                    self.diagram
                        .as_ref()
                        .and_then(|state| state.inline.as_ref())
                        .map(|target| {
                            PathBuf::from(&target.note_path)
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        })
                })
                .or_else(|| {
                    self.drawio
                        .as_ref()
                        .and_then(|state| state.inline.as_ref())
                        .map(|target| {
                            PathBuf::from(&target.note_path)
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        })
                })
                .unwrap_or_default();
            self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
            cx.notify();
            return false;
        }
        true
    }

    /// What changes with the active tab: its own view (note, graph or PDF) comes back, with its outline and folds,
    /// and the editor takes the keyboard when the tab is a note (REQ-WIN-5, A1).
    fn after_tab_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_block_note_paths();
        // A question about one note must not stay over another (U61).
        self.close_tab_prompts();
        // The pane and the folded outline belong to the tab: the tab being shown brings its own back (REQ-WIN-5).
        let view = self.tab().view;
        let tab = self.tab_mut();
        let (
            pdf,
            graph,
            history,
            trash,
            attachment,
            diagram,
            drawio,
            base,
            diagram_source_input,
            diagram_property_input,
            canvas,
            panel,
            calendar,
            todo,
            foreign,
            collapsed,
        ) = (
            tab.pdf.take(),
            tab.graph.take(),
            tab.history.take(),
            tab.trash.take(),
            tab.attachment.take(),
            tab.diagram.take(),
            tab.drawio.take(),
            tab.base.take(),
            tab.diagram_source_input.take(),
            tab.diagram_property_input.take(),
            tab.canvas.take(),
            tab.panel.take(),
            tab.calendar.take(),
            tab.todo.take(),
            tab.foreign.take(),
            std::mem::take(&mut tab.collapsed),
        );
        self.pdf = pdf;
        self.graph = graph;
        self.history = history;
        self.trash_state = trash;
        self.attachment = attachment;
        self.diagram = diagram;
        self.drawio = drawio;
        self.base = base;
        self.base_search_input = None;
        self.base_cell_input = None;
        self.base_cell_edit = None;
        self.diagram_source_input = diagram_source_input;
        self.diagram_property_input = diagram_property_input;
        self.canvas = canvas;
        self.put_panel(view, panel);
        self.calendar = calendar;
        self.todo = todo;
        self.foreign_note = foreign;
        self.collapsed = collapsed;
        // The index may have changed while the tab was away: rebuild its rows before taking the
        // mutable borrow of the panel state.
        let tag_filter = self.tags.as_ref().and_then(|s| s.tag_filter.clone());
        let panel_rows = match view {
            TabView::Tags => Some(match tag_filter.as_deref() {
                Some(tag) => self.tag_note_rows(tag),
                None => self.tag_rows(),
            }),
            TabView::Tasks => Some(self.task_rows()),
            TabView::FrontmatterIndex => Some(self.frontmatter_index_rows()),
            _ => None,
        };
        if view == TabView::FrontmatterIndex {
            let table = self.frontmatter_index();
            if let Some(state) = self.frontmatter_index.as_mut() {
                let mut table = table;
                if let Some((column, ascending)) = state.sort {
                    crate::surfaces::sort_frontmatter_index(&mut table, column, ascending);
                }
                state.table = Some(table);
            }
        }
        if let Some(rows) = panel_rows
            && let Some(state) = match view {
                TabView::Tags => self.tags.as_mut(),
                TabView::Tasks => self.tasks.as_mut(),
                TabView::FrontmatterIndex => self.frontmatter_index.as_mut(),
                _ => None,
            }
        {
            state.rows = rows;
        }
        self.refresh_outline(cx);
        self.follow_active_note(cx);
        if view == TabView::Note || view == TabView::Loose {
            self.editor().update(cx, |ed, cx| ed.focus(window, cx));
        } else {
            // A non-note tab has no editor to focus. Focus the root, or global keys (menus, panel shortcuts)
            // stop resolving because no focused element is in the Root key context (found by XTEST).
            self.focus.focus(window, cx);
        }
        if !self.restoring {
            // Not on the click path: the layout write flushes the file and its folder, and under
            // disk load that held the window for seconds after a new-tab click (found by the XTEST
            // gate: the next click hit the old frame). The new tab paints first; the write follows.
            self.schedule_layout_save(cx);
        }
        cx.notify();
    }

    /// Save the window layout once, 250 ms after the last request (D188). Bursts of tab changes or
    /// bounds events write `state.toml` once, after the frame that shows them. Closing a window
    /// still saves at once.
    fn schedule_layout_save(&mut self, cx: &mut Context<Self>) {
        self.layout_save_seq = self.layout_save_seq.wrapping_add(1);
        let seq = self.layout_save_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.layout_save_seq == seq {
                    this.save_layout_soon(cx);
                }
            });
        })
        .detach();
    }

    /// Put the active tab's panes and folded outline back on the tab, before another tab is shown.
    fn stash_active_tab(&mut self) {
        // Leaving a board through here (switch, close, open over it) is an ordinary
        // goodbye: remember its view (D1) while it is still on the window. The store
        // writes only on change, so a stash with no board, or no new view, costs a read.
        self.remember_canvas_viewports();
        let view = self.tab().view;
        let panel = self.take_panel(view);
        let calendar = self.calendar.take();
        let todo = self.todo.take();
        let foreign = self.foreign_note.take();
        self.drawio_input = None;
        self.drawio_gesture = None;
        self.diagram_drag = None;
        self.diagram_connect = None;
        self.drawio_palette_open = false;
        self.base_search_input = None;
        self.base_cell_input = None;
        self.base_cell_edit = None;
        let (
            pdf,
            graph,
            history,
            trash,
            attachment,
            diagram,
            drawio,
            base,
            diagram_source_input,
            diagram_property_input,
            canvas,
            collapsed,
        ) = (
            self.pdf.take(),
            self.graph.take(),
            self.history.take(),
            self.trash_state.take(),
            self.attachment.take(),
            self.diagram.take(),
            self.drawio.take(),
            self.base.take(),
            self.diagram_source_input.take(),
            self.diagram_property_input.take(),
            self.canvas.take(),
            std::mem::take(&mut self.collapsed),
        );
        let tab = self.tab_mut();
        tab.pdf = pdf;
        tab.graph = graph;
        tab.history = history;
        tab.trash = trash;
        tab.attachment = attachment;
        tab.diagram = diagram;
        tab.drawio = drawio;
        tab.base = base;
        tab.diagram_source_input = diagram_source_input;
        tab.diagram_property_input = diagram_property_input;
        tab.canvas = canvas;
        tab.panel = panel;
        tab.calendar = calendar;
        tab.todo = todo;
        tab.foreign = foreign;
        tab.collapsed = collapsed;
    }

    /// Makes another tab active (REQ-WIN-5). The current tab is saved first.
    fn switch_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active().map(|t| t.id) == Some(id) {
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        if self.tabs.activate(id) {
            self.after_tab_change(window, cx);
        }
    }

    /// Focus a single-surface tab that is already open instead of stacking a second copy. Notes may be open more
    /// than once, but Settings, Trash, Graph, Canvas and the navigation panels are one surface each (D179 audit).
    fn focus_existing_tab(
        &mut self,
        view: TabView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| tab.payload.view == view)
            .map(|tab| tab.id);
        let Some(id) = id else {
            return false;
        };
        self.switch_tab(id, window, cx);
        self.log
            .event("tab", &format!("focused the existing {view:?} tab"));
        true
    }

    /// Opens a new tab with an empty note (REQ-WIN-5).
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        self.add_tab(window, cx);
        self.log.event("tab", "new");
    }

    /// Closes a tab. Closing the active tab saves it first; the tab can be reopened (BV-2). When the
    /// last tab closes the window keeps a standing start tab, which draws "No note open" and is not
    /// in the strip (TABS-1).
    fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let is_active = self.tabs.active().map(|t| t.id) == Some(id);
        if is_active && !self.leave_active_tab(cx) {
            return;
        }
        if is_active {
            self.stash_active_tab();
        } else if !self.save_tab(id, cx) {
            return;
        }
        // The view stays attached while the tab can be reopened, so the document keeps its undo history (BV-2).
        let view = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| o.view));
        // The blocks the closed note draws, read before it goes. Their cards are dropped below unless an open note
        // still draws them (REQ-BLK-3).
        let closed_blocks = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| o.doc))
            .map(|doc| self.drawn_blocks_of(doc))
            .unwrap_or_default();
        if !self.tabs.close(id) {
            return;
        }
        let kept_blocks: HashSet<(String, String)> = self
            .tabs
            .tabs()
            .iter()
            .filter_map(|t| t.payload.open.as_ref().map(|o| o.doc))
            .flat_map(|doc| self.drawn_blocks_of(doc))
            .collect();
        if self
            .blocks
            .borrow_mut()
            .drop_unused(&closed_blocks, &kept_blocks)
            > 0
        {
            self.log.event("blocks", "cards of a closed note dropped");
        }
        if let Some(view) = view {
            self.closed_views.push(view);
            if self.closed_views.len() > crate::tabs::REOPEN_LIMIT {
                let oldest = self.closed_views.remove(0);
                self.release_view(oldest);
            }
        }
        self.log.event("tab", "closed");
        if self.tabs.is_empty() {
            self.show_start(window, cx);
            self.log
                .event("tab", "no tab open: showing the start surface");
        } else if is_active {
            self.after_tab_change(window, cx);
        }
        cx.notify();
    }

    /// The blocks a document draws now, as keys for [`BlockViews::drop_unused`] (REQ-BLK-3).
    fn drawn_blocks_of(&self, doc: DocumentId) -> HashSet<(String, String)> {
        self.with_session(|s| s.editor(doc).map(|e| drawn_blocks_in(&e.text())))
            .flatten()
            .unwrap_or_default()
    }

    /// Reopens the most recently closed tab, with its text, caret and undo history (BV-2).
    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        if self.tabs.reopen_closed().is_some() {
            // Its editor missed every edit made while it was closed; the document has them all.
            if let Some(view) = self.tab().open.as_ref().map(|o| o.view) {
                self.closed_views.retain(|v| *v != view);
                self.reload_view(view, cx);
            }
            self.log.event("tab", "reopened");
            self.after_tab_change(window, cx);
        }
    }

    /// Opens a graph node's note in a new tab (REQ-GRPH-6, modifier-click).
    fn open_graph_node_in_new_tab(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
            if self.leave_active_tab(cx) {
                self.stash_active_tab();
                self.add_tab(window, cx);
            }
            self.open_target(
                &RowTarget::Note {
                    path: id.to_string(),
                },
                window,
                cx,
            );
        } else {
            self.log.event("graph", "node is not a note; nothing opens");
        }
        cx.notify();
    }

    /// The tab bar above the note: one button per tab, with its unsaved mark and a close button, and a button for a new
    /// tab (REQ-WIN-5, BV-2).
    /// The right-click menu itself (A3, item 7): twelve real actions, positioned where the pointer clicked.
    fn context_menu_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.context_menu.as_ref()?;
        let p = self.palette;
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        // Keep the whole menu on screen: flip it to the left or above the click near an edge.
        // D358: the bounds scale with the UI factor (14 rows plus padding).
        let unit = self.metrics.ui_scale;
        let menu_width = 230.0 * unit + 8.0 * unit;
        let menu_height = (14.0 * MENU_ITEM_PX + 2.0 * 9.0 + 8.0) * unit;
        let x = if menu.x + menu_width > width {
            (menu.x - menu_width).max(0.0)
        } else {
            menu.x
        };
        let y = if menu.y + menu_height > height {
            (menu.y - menu_height).max(0.0)
        } else {
            menu.y
        };
        // The heading first, then its note, then what removes the note.
        let items: [(&str, ContextAction); 14] = [
            ("context.jump", ContextAction::Jump),
            ("context.toggle_fold", ContextAction::ToggleFold),
            ("context.copy_heading", ContextAction::CopyHeading),
            ("context.copy_link", ContextAction::CopyLink),
            ("context.insert_link", ContextAction::InsertLink),
            ("context.open_note_tab", ContextAction::OpenNoteTab),
            ("context.open_split_right", ContextAction::OpenSplitRight),
            ("context.open_split_down", ContextAction::OpenSplitDown),
            ("context.copy_path", ContextAction::CopyPath),
            ("context.reveal_tree", ContextAction::RevealInTree),
            ("context.rename", ContextAction::Rename),
            ("context.print", ContextAction::Print),
            ("context.history", ContextAction::History),
            ("context.trash_note", ContextAction::TrashNote),
        ];
        let mut column = div()
            .absolute()
            .occlude()
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .left(px(x))
            .top(px(y))
            .min_w(px(230. * self.metrics.ui_scale))
            .p(px(4.))
            .flex()
            .flex_col()
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface));
        for (i, (label, action)) in items.iter().enumerate() {
            let text = self.msg(label);
            let log_text = text.clone();
            let a = *action;
            let danger = matches!(action, ContextAction::TrashNote);
            column = column.child(self.menu_row(
                format!("context-item-{i}"),
                text,
                None,
                danger,
                false,
                None,
                act(move |this, window, cx| {
                    this.log.event("click", &format!("context {log_text}"));
                    this.run_context_action(a, window, cx);
                }),
                cx,
            ));
            if matches!(action, ContextAction::InsertLink | ContextAction::History) {
                column = column.child(self.menu_separator());
            }
        }
        Some(column.into_any_element())
    }

    /// Performs one Outline right-click action (item 7). Every branch changes the window, the vault or the
    /// clipboard; the menu never offers a dead item.
    fn run_context_action(
        &mut self,
        action: ContextAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.context_menu.take() else {
            return;
        };
        let target = menu.target;
        let path = match VaultPath::new(&target.path) {
            Ok(path) => path,
            Err(_) => return,
        };
        match action {
            // The outline right-click Jump lands in the same dormant editor as the
            // outline rows on a canvas tab: refused the same way (the Open* arms below
            // navigate for real and are unaffected).
            ContextAction::Jump => {
                if outline_jump_refused_on_canvas(self.tab().view == TabView::Canvas) {
                    self.log.event(
                        "outline",
                        "jump refused on a canvas tab: no note editor to jump in",
                    );
                    self.status =
                        "The outline has no note to jump in on a canvas board".to_string();
                    cx.notify();
                    return;
                }
                self.jump_to(target.offset, window, cx)
            }
            ContextAction::OpenNoteTab => {
                // A file that is no note opens a tab of its own.
                if is_note_path(path.as_str()) {
                    self.new_tab(window, cx);
                }
                self.click_file(path.as_str(), window, cx);
            }
            ContextAction::OpenSplitRight => {
                self.split_active(SplitDirection::Horizontal, Some(path), window, cx)
            }
            ContextAction::OpenSplitDown => {
                self.split_active(SplitDirection::Vertical, Some(path), window, cx)
            }
            ContextAction::CopyLink => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(heading_link(
                    &target.path,
                    &target.heading,
                )));
                self.status = "Copied a link to this heading".to_string();
            }
            ContextAction::CopyPath => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(target.path.clone()));
                self.status = "Copied the note path".to_string();
            }
            ContextAction::RevealInTree => {
                let parts: Vec<&str> = target.path.split('/').collect();
                for i in 1..parts.len() {
                    let folder = parts[..i].join("/");
                    self.tree.expanded.insert(folder);
                }
                self.status = format!("Revealed {} in the file tree", target.path);
            }
            ContextAction::InsertLink => {
                self.insert_editor_text(&heading_link(&target.path, &target.heading), cx)
            }
            ContextAction::ToggleFold => toggle_collapsed(&mut self.collapsed, &target.row),
            ContextAction::Rename => self.begin_rename(window, cx),
            ContextAction::Print => self.print_note(window, cx),
            ContextAction::CopyHeading => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(target.heading.clone()));
                self.status = "Copied the heading text".to_string();
            }
            ContextAction::History => self.open_history_tab(window, cx),
            ContextAction::TrashNote => self.trash_active_note(window, cx),
        }
        self.log
            .event("menu", &format!("outline action performed: {action:?}"));
        cx.notify();
    }

    fn tab_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let active_id = self.tabs.active().map(|t| t.id);
        let untitled = self.msg("tab.untitled");
        let graph_title = self.msg("graph.title");
        let mut active_name = String::new();
        let tab_items: Vec<AnyElement> = self
            .tabs
            .tabs()
            .iter()
            .filter(|tab| tab.payload.view != TabView::Start)
            .enumerate()
            .map(|(i, tab)| {
                let id = tab.id;
                let is_active = active_id == Some(id);
                let name = match tab.payload.view {
                    TabView::Graph => graph_title.clone(),
                    TabView::History => {
                        let state = if is_active {
                            self.history.as_ref()
                        } else {
                            tab.payload.history.as_ref()
                        };
                        format!(
                            "{}: {}",
                            self.msg("menu.history"),
                            state
                                .map(|h| h.path.file_name().to_string())
                                .unwrap_or_default()
                        )
                    }
                    TabView::Trash => self.msg("menu.trash"),
                    TabView::Tags => self.msg("menu.tags"),
                    TabView::Tasks => self.msg("menu.tasks"),
                    TabView::Calendar => self.msg("menu.calendar"),
                    TabView::Todo => self.msg("menu.todo"),
                    TabView::FrontmatterIndex => self.msg("menu.frontmatter_index"),
                    TabView::Canvas => {
                        let state = if is_active {
                            self.canvas.as_ref()
                        } else {
                            tab.payload.canvas.as_ref()
                        };
                        // Ticket §6: a board opened from the vault is titled by its file stem, like
                        // the other file tabs; the command's unsaved board keeps the menu's name.
                        state
                            .and_then(|state| state.path.as_ref())
                            .map(|path| path.stem().to_string())
                            .unwrap_or_else(|| self.msg("tab.canvas"))
                    }
                    TabView::ImageEditor => self.msg("image.editor"),
                    TabView::Ocr => self.msg("ocr.title"),
                    TabView::CrossVault => self.msg("crossvault.title"),
                    TabView::Loose => tab
                        .payload
                        .loose
                        .as_ref()
                        .map(|loose| crate::oneoff::title(&loose.path))
                        .unwrap_or_else(|| untitled.clone()),
                    TabView::MermaidEditor => {
                        let state = if is_active {
                            self.diagram.as_ref()
                        } else {
                            tab.payload.diagram.as_ref()
                        };
                        crate::diagramtab::diagram_tab_title(
                            state.and_then(|state| state.path.as_deref()),
                            &self.msg("diagram.menu_mermaid"),
                        )
                    }
                    TabView::Excalidraw => self.msg("diagram.menu_excalidraw"),
                    TabView::Drawio => self.msg("diagram.menu_drawio"),
                    TabView::Base => {
                        let state = if is_active {
                            self.base.as_ref()
                        } else {
                            tab.payload.base.as_ref()
                        };
                        state
                            .and_then(|b| b.path.as_ref())
                            .map(|p| p.file_name().to_string())
                            .unwrap_or_else(|| self.msg("base.untitled"))
                    }
                    TabView::Templates => self.msg("menu.templates"),
                    TabView::Start => untitled.clone(),
                    TabView::Attachment => {
                        let state = if is_active {
                            self.attachment.as_ref()
                        } else {
                            tab.payload.attachment.as_ref()
                        };
                        state
                            .map(|a| a.path.file_name().to_string())
                            .unwrap_or_else(|| self.msg("tab.untitled"))
                    }
                    TabView::Pdf => {
                        let pane = if is_active {
                            self.pdf.as_ref()
                        } else {
                            tab.payload.pdf.as_ref()
                        };
                        pane.map(|p| p.path.file_name().to_string())
                            .unwrap_or_else(|| untitled.clone())
                    }
                    TabView::Note => tab
                        .payload
                        .open
                        .as_ref()
                        .map(|o| o.path.file_name().to_string())
                        .unwrap_or_else(|| untitled.clone()),
                };
                if is_active {
                    active_name.clone_from(&name);
                }
                let dirty = self.tab_dirty(&tab.payload);
                {
                    let mut logged = self.dirty_logged.borrow_mut();
                    if dirty && logged.insert(id) {
                        self.log.event("tab", &format!("tab dirty {name}"));
                    } else if !dirty {
                        logged.remove(&id);
                    }
                }
                // Tab titles are headings: a fixed surface title is shown upper case, like the
                // panel headers. A file name (or a board's file stem) keeps its own case, and
                // the History tab upper-cases only its fixed prefix. The log line above and the
                // accessible name keep the wording as built.
                let display_name = match tab.payload.view {
                    TabView::Note
                    | TabView::Pdf
                    | TabView::Attachment
                    | TabView::Loose
                    | TabView::Base => name.clone(),
                    TabView::History => match name.split_once(": ") {
                        Some((head, tail)) => format!("{}: {tail}", head.to_uppercase()),
                        None => name.to_uppercase(),
                    },
                    TabView::Canvas => {
                        let has_path = (if is_active {
                            self.canvas.as_ref()
                        } else {
                            tab.payload.canvas.as_ref()
                        })
                        .and_then(|state| state.path.as_ref())
                        .is_some();
                        if has_path {
                            name.clone()
                        } else {
                            name.to_uppercase()
                        }
                    }
                    TabView::MermaidEditor => {
                        let has_path = (if is_active {
                            self.diagram.as_ref()
                        } else {
                            tab.payload.diagram.as_ref()
                        })
                        .and_then(|state| state.path.as_ref())
                        .is_some();
                        if has_path {
                            name.clone()
                        } else {
                            name.to_uppercase()
                        }
                    }
                    _ => name.to_uppercase(),
                };
                self.tab_item(
                    i,
                    "tab-title",
                    name,
                    display_name,
                    is_active,
                    true,
                    dirty,
                    act(move |this, window, cx| {
                        this.log.event("tab", "clicked a tab");
                        this.switch_tab(id, window, cx)
                    }),
                    Some(act(move |this, window, cx| {
                        this.log.event("tab", "clicked a tab close button");
                        this.close_tab(id, window, cx)
                    })),
                    Some(Rc::new(
                        move |this: &mut RootView, at: gpui::Point<Pixels>| {
                            this.tab_drag = Some(id);
                            // The press event's own position, not the last one the window recorded:
                            // a slow frame may have coalesced the move before this press (D247).
                            this.tab_drag_start = Some(at);
                        },
                    )),
                    cx,
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        this.open_tab_menu(id, ev.position, cx);
                    }),
                )
                .into_any_element()
            })
            .collect();
        let new_button = self.button(
            "tab-new",
            Content::Icon("plus"),
            Variant::Icon,
            Size::Sm,
            ButtonState::default().tip(self.msg("tab.new_tip")),
            act(|this, window, cx| {
                this.log.event("tab", "clicked the new tab button");
                this.new_tab(window, cx)
            }),
            cx,
        );
        // The active tab is brought into view when it, its name, the number of tabs or the room for
        // them changes, so a wheel turn over the strip is not undone by the next frame.
        let active = self
            .tabs
            .tabs()
            .iter()
            .filter(|tab| tab.payload.view != TabView::Start)
            .position(|tab| active_id == Some(tab.id));
        let room = self.tab_scroll.bounds().size.width;
        let shown = active.map(|index| (index, tab_items.len(), active_name, room));
        if *self.tab_shown.borrow() != shown {
            *self.tab_shown.borrow_mut() = shown;
            if let Some(index) = active {
                self.tab_scroll.scroll_to_item(index);
            }
            // The scroll is worked out with the room of the frame before; look again once it is known.
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let mut tabs = vec![
            div()
                .id("tab-scroll")
                .min_w_0()
                .flex()
                .flex_row()
                .items_stretch()
                .overflow_x_scroll()
                .track_scroll(&self.tab_scroll)
                .children(tab_items)
                .into_any_element(),
        ];
        tabs.push(
            div()
                .ml(px(4.))
                .flex_none()
                .flex()
                .items_center()
                .child(new_button)
                .into_any_element(),
        );
        tabs.push(div().flex_1().into_any_element());
        if let Some(close) = self.close_split_button(cx) {
            tabs.push(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(close)
                    .into_any_element(),
            );
        }
        self.tab_strip("tab-bar", tabs)
    }
}

/// How the editor draws a note in the window's colours. Code is in CommitMono (D181), with the note
/// text's fallbacks. GPUI matches a family by its exact name and knows no generic ones: asked for
/// `monospace`, it draws code in whatever proportional face it falls back to.
fn editor_style(
    palette: &Palette,
    fallbacks: Option<gpui::FontFallbacks>,
    weight: u16,
) -> regolith_markdown_editor_engine::SyntaxStyle {
    let mut style = syntax_style(
        &EditorPalette {
            background: palette.background,
            surface: palette.surface,
            text: palette.text,
            muted: palette.muted,
            accent: palette.accent,
            border: palette.border,
            link: palette.link,
            error: palette.error,
            success: palette.success,
            warning: palette.warning,
            info: palette.info,
        },
        crate::fonts::BUNDLED_FONT_FAMILY,
    );
    style.mono.fallbacks = fallbacks;
    style.mono.weight = gpui::FontWeight(f32::from(weight));
    with_callout_icons(style)
}

/// The callout title icons (ED-4, D259), served by [`crate::bundled::BundledAssets`] from `icons.rs`.
fn with_callout_icons(
    mut style: regolith_markdown_editor_engine::SyntaxStyle,
) -> regolith_markdown_editor_engine::SyntaxStyle {
    let path =
        |name: &str| SharedString::from(format!("{}{name}.svg", crate::bundled::ICON_PREFIX));
    style.alert_icons = Some(regolith_markdown_editor_engine::AlertIcons {
        info: path("info"),
        success: path("check"),
        warning: path("warning"),
        error: path("close"),
        muted: path("quote"),
    });
    style
}

fn event_name(event: &EditorEvent) -> &'static str {
    match event {
        EditorEvent::Changed => "Changed",
        EditorEvent::SelectionChanged => "SelectionChanged",
        EditorEvent::OpenWikiLink(_) => "OpenWikiLink",
        EditorEvent::OpenLink(_) => "OpenLink",
        EditorEvent::OpenTag(_) => "OpenTag",
        _ => "other",
    }
}

/// The rest interval before an automatic save, or `None` when neither save toggle is on
/// (2026-12-10). Instant save ignores the Settings delay and pins the wait at one second; turning
/// both off stops the timer, so nothing is written until Save or Ctrl+S. `schedule_autosave` is the
/// only caller.
pub fn autosave_delay(autosave_on: bool, instant: bool, configured_ms: u64) -> Option<u64> {
    if instant {
        Some(crate::themepref::INSTANT_SAVE_MS)
    } else if autosave_on {
        Some(configured_ms)
    } else {
        None
    }
}

impl RootView {
    fn new(
        options: LaunchOptions,
        shared: Shared,
        log: Arc<AppLog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let catalog = english_catalog();
        // A saved custom theme replaces the built-in until it is cleared. A fixed-appearance capture
        // ignores it (D112, D213).
        let custom_theme = if options.theme_override.is_none() {
            match crate::themepref::load_custom_theme() {
                Ok(theme) => theme,
                Err(reason) => {
                    log.event(
                        "theme",
                        &format!("the saved theme was not loaded: {reason}"),
                    );
                    None
                }
            }
        } else {
            None
        };
        let themes = available_themes(custom_theme.as_ref());
        // D213: dark only. Nothing in the saved settings can select another appearance; a custom
        // dark theme is placed first by `available_themes` and wins.
        let theme = themes.first().cloned().expect("the theme ships");
        let palette = palette_of(&theme);
        sync_kit_theme(cx, &theme, palette);
        let placeholder = lookup(&catalog, "editor.placeholder")
            .unwrap_or("")
            .to_string();
        // SET-5: a fixed-appearance capture always draws at 100 %, so a developer's settings.toml
        // cannot move a reference image. An explicit capture UI scale overrides it (D358).
        let mut scale = if options.theme_override.is_some() {
            crate::themepref::ScaleSettings::default()
        } else {
            crate::themepref::scales()
        };
        if let Some(ui) = options.ui_scale {
            scale.ui = ui.clamp(crate::themepref::MIN_SCALE, crate::themepref::MAX_SCALE);
        }
        // 2026-12-10: the two save toggles, read beside the delay they govern. A fixed-appearance
        // capture ignores the saved state for the same reason as the scale above.
        let save_mode = if options.theme_override.is_some() {
            crate::themepref::SaveMode::default()
        } else {
            crate::themepref::save_mode()
        };

        let fallbacks = crate::fonts::installed_fallbacks(&cx.text_system().all_font_names());
        let font_fallbacks =
            (!fallbacks.is_empty()).then(|| gpui::FontFallbacks::from_fonts(fallbacks));
        let markdown_style = editor_style(&palette, font_fallbacks.clone(), scale.weight);

        // The editor asks for block views while it lays out; the first request queues the drawing and
        // the view appears on a later tick (the code shows until then).
        // The drawing timeout comes from the settings layers (REQ-BLK-3). Only the defaults are loaded so far.
        let timeout = regolith_markdown_app_model::block_timeout_ms(&[
            &*regolith_markdown_app_model::default_settings(),
        ])
        .map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
        // Blocks are drawn in the window's own colors, light or dark (D111).
        let theme_id = theme.id.clone();
        let blocks = Rc::new(RefCell::new(BlockViews::new(&theme_id, timeout, 64)));
        blocks.borrow_mut().set_colors(BlockColors::from_rgb(
            &theme_id,
            palette.background,
            palette.text,
            palette.muted,
            palette.border,
        ));
        let (registry, graph_requests) = graph_registry();
        let block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let face_block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let block_hosts: Rc<RefCell<HashMap<String, Vec<BlockHost>>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let block_note_paths: Rc<RefCell<HashMap<u64, String>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let block_actions = blocks.borrow().actions();
        // D220: a diagnostic run can ask for continuous frames to measure what this compositor and
        // GPU really present (`REGOLITH_FRAME_STRESS` seconds). Unset, nothing changes.
        let stress_until = std::env::var("REGOLITH_FRAME_STRESS")
            .ok()
            .and_then(|seconds| seconds.trim().parse::<u64>().ok())
            .map(|seconds| Instant::now() + Duration::from_secs(seconds));
        let mut view = RootView {
            vault_root: options.vault_root.clone().unwrap_or_default(),
            picker: None,
            prose_font: String::new(),
            prose_family: crate::fonts::BUNDLED_FONT_FAMILY.into(),
            font_fallbacks,
            prose_font_input: None,
            vault_folders: crate::folders::Folders::default(),
            folder_inputs: Vec::new(),
            folder_problem: None,
            modal_keys: None,
            prose_font_custom: false,
            pdf: None,
            dark: true,
            custom_theme,
            last_window_title: RefCell::new(String::new()),
            dirty_logged: RefCell::new(HashSet::new()),
            overlay: None,
            formatting_open: true,
            format_overflow_open: false,
            vault_menu_open: false,
            toolbar_logged: RefCell::new((Vec::new(), false)),
            open_menu: None,
            open_submenu: None,
            menu_bar_hovered: false,
            menu_dropdown_hovered: false,
            menu_submenu_hovered: false,
            hovered_submenu_parent: None,
            menu_close_deadline: None,
            submenu_close_deadline: None,
            menu_title_hover_switch: None,
            submenu_parent_hover_open: None,
            note_find: None,
            note_find_case: false,
            note_find_whole_word: false,
            note_find_regex: false,
            note_find_wrap: true,
            note_find_refocus: false,
            context_menu: None,
            conflict_shown: None,
            spelling: spell::Spelling::default(),
            file_menu: None,
            folder_create: None,
            folders: Vec::new(),
            pdf_tool_menu: None,
            autosave_ms: crate::themepref::autosave_ms(),
            save_is_automatic: false,
            autosave: save_mode.autosave,
            instant_save: save_mode.instant,
            save_mode_logged: Cell::new(None),
            history: None,
            trash_state: None,
            attachment: None,
            tags: None,
            tasks: None,
            calendar: None,
            todo: None,
            frontmatter_index: None,
            canvas: None,
            canvas_space_held: false,
            canvas_space_last_down: None,
            canvas_refocus_root: false,
            canvas_create: None,
            canvas_create_refocus: false,
            canvas_link_create: None,
            canvas_link_create_refocus: false,
            tree_drag: None,
            tree_drag_suppress_click: None,
            image_editor: None,
            foreign_note: None,
            diagram: None,
            drawio: None,
            drawio_input: None,
            drawio_gesture: None,
            drawio_palette_open: false,
            drawio_refocus_root: false,
            drawio_board: Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0))),
            base: None,
            base_search_input: None,
            base_cell_input: None,
            base_cell_edit: None,
            base_refocus_root: false,
            excalidraw_editors: HashMap::new(),
            diagram_source_input: None,
            diagram_property_input: None,
            diagram_board: Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0))),
            diagram_drag: None,
            diagram_connect: None,
            ocr: OcrState {
                text: String::new(),
                status: String::new(),
                path: None,
                extractor: None,
            },
            templates_panel: None,
            template_target_view: None,
            sidebar_tab: sidebar::SidebarTab::default(),
            sidebar_followed: None,
            sidebar_cache: None,
            sidebar_edit: None,
            tab_messages: crate::statusbar::TabMessages::default(),
            save_failures: std::collections::HashMap::new(),
            logged_save_state: None,
            word_cache: None,
            deferred: Vec::new(),
            editor_mode: regolith_markdown_editor_core::EditorMode::LivePreview,
            markdown_style,
            ws: shared.ws.clone(),
            window_id: None,
            session_id: None,
            event_cursor: EventSeq::default(),
            closed_views: Vec::new(),
            other: None,
            divider_drag: None,
            panel_drag: None,
            files_width: panes::DEFAULT_PANEL_PX,
            files_collapsed: false,
            outline_width: panes::DEFAULT_PANEL_PX,
            outline_collapsed: false,
            outline_max_level: saved_outline_max_level(),
            tab_drag: None,
            tab_drag_start: None,
            rename: None,
            save_as: None,
            save_as_refocus: false,
            restoring: false,
            launch: options.clone(),
            windows: shared.windows.clone(),
            geometry: shared.restore.as_ref().and_then(|l| l.geometry),
            layouts: shared.layouts.clone(),
            last_layout: None,
            index_checked: Instant::now(),
            files: Vec::new(),
            tree: FileTreeState {
                sort: crate::themepref::tree_sort(),
                ..FileTreeState::default()
            },
            tree_times: HashMap::new(),
            files_version: 0,
            link_candidates: Rc::new(RefCell::new(Vec::new())),
            link_candidates_version: None,
            tree_rows_cache: None,
            thumbnails: thumbnail::ThumbnailManager::empty(),
            group_backgrounds: group_background::GroupBackgroundManager::empty(),
            tree_scroll: ScrollHandle::new(),
            tab_scroll: ScrollHandle::new(),
            tab_shown: std::cell::RefCell::new(None),
            outline_scroll: ScrollHandle::new(),
            outline_current: None,
            settings_open: false,
            settings_page: SettingsPage::default(),
            settings_scrolls: std::array::from_fn(|_| ScrollHandle::new()),
            layout_save_seq: 0,
            last_vault_poll: Instant::now(),
            history_maintained: false,
            session_started: Instant::now(),
            last_perf_log: Instant::now(),
            last_snapshot_error: None,
            perf: FrameStats::new(Instant::now()),
            input_at: Rc::new(Cell::new(None)),
            hover: Rc::new(RefCell::new(HoverTrace::default())),
            outline_cache: None,
            stress_until,
            first_frame_logged: false,
            watch_changes: Arc::new(StdMutex::new(Vec::new())),
            vault_watcher: None,
            tabs: TabList::new(),
            placeholder,
            collapsed: BTreeSet::new(),
            palette,
            metrics: UiMetrics::from_theme(&theme).scaled(scale.text, scale.ui),
            scale,
            catalog,
            status: String::new(),
            log,
            focus: cx.focus_handle(),
            edit_seq: 0,
            recovery_seq: 0,
            recovery_at: Instant::now(),
            prompt: None,
            recovery_offer_due: false,
            follow_caret: false,
            place_scroll: None,
            completing: None,
            completion_refused: None,
            travelling: false,
            blocks: blocks.clone(),
            block_views: block_views.clone(),
            saved_views: Vec::new(),
            saved_views_stamp: None,
            saved_views_checked: None,
            graph: None,
            registry,
            graph_requests,
            cards: HashMap::new(),
            face_cards: HashMap::new(),
            face_block_views: face_block_views.clone(),
            block_hosts: block_hosts.clone(),
            block_note_paths,
            block_actions: block_actions.clone(),
            embed_pending: Rc::new(RefCell::new(Vec::new())),
            embed_cache: Rc::new(RefCell::new(HashMap::new())),
            embed_requested: Rc::new(RefCell::new(HashSet::new())),
            embed_views: HashMap::new(),
            embed_board_cache: HashMap::new(),
            embed_base_cache: HashMap::new(),
            embed_stamp: None,
            embed_relayout: Vec::new(),
            embed_open_requests: Rc::new(RefCell::new(Vec::new())),
            embed_url_requests: Rc::new(RefCell::new(Vec::new())),
            editor_image_pending: Rc::new(RefCell::new(Vec::new())),
            math: Rc::default(),
            math_look: None,
            code_inks: Rc::default(),
            formula: None,
            device_scale: 1.0,
            editor_image_cache: Rc::new(RefCell::new(HashMap::new())),
            editor_image_requested: Rc::new(RefCell::new(HashSet::new())),
            editor_image_ready: HashMap::new(),
            editor_image_inflight: HashSet::new(),
            editor_image_waiting: HashMap::new(),
            editor_image_stamp: None,
        };
        view.load_prose_font(cx);
        view.add_tab(window, cx);
        view.status = view.msg("status.ready");
        view.log.event(
            "start",
            &format!(
                "vault {} theme {}",
                options
                    .vault_root
                    .as_deref()
                    .map_or_else(|| "(picker)".to_string(), |r| r.display().to_string()),
                if view.dark { "dark" } else { "light" }
            ),
        );
        // Keep the log location in the app log, not in the visible status bar: a raw absolute
        // path there was the first thing people saw on launch (D188).
        view.log
            .event("log", &view.log.path().display().to_string());
        match &shared.opened {
            Ok(opened) => {
                // The window is a view onto the vault's session (REQ-WIN-1); it holds no vault or index of its own.
                view.window_id = Some(opened.window);
                view.session_id = Some(opened.session);
                view.refresh_files();
                view.thumbnail_vault_opened();
                view.group_background_vault_opened();
                view.event_cursor = view
                    .with_session(|s| {
                        s.events_after(EventSeq::default())
                            .last()
                            .map(|(seq, _)| *seq)
                    })
                    .flatten()
                    .unwrap_or_default();
                // Vault D8: register the seed with the session, so pruning's floor for
                // this window is where it actually started reading.
                if let Some(window_id) = view.window_id {
                    let seed = view.event_cursor;
                    view.with_session(|s| s.advance_event_cursor(window_id, seed));
                }
                view.log
                    .event("vault", &format!("opened, {} files", view.files.len()));
                // D190: a slow launch is visible in the same log as the file count, instead of
                // needing a profiler to explain what the user felt.
                view.log.event(
                    "perf",
                    &format!(
                        "vault ready in {} ms with {} files",
                        view.session_started.elapsed().as_millis(),
                        view.files.len()
                    ),
                );
                view.start_vault_services();
                view.report_initial_vcs_refusal();
            }
            Err(_) if options.vault_root.is_none() => {
                // D250: no argument and no recent vault that still exists. Nothing was scanned.
                view.enter_picker(None);
            }
            Err(e) => {
                view.log
                    .event("error", &format!("vault did not open: {e:?}"));
                view.status =
                    view.msgf("status.vault_failed", &[("reason", &view.failure_text(e))]);
            }
        }
        if let Some(saved) = shared.restore.as_ref() {
            view.apply_layout(saved, window, cx);
        }
        if let Some(note) = options.open_note.as_ref() {
            view.open_launch_files(Some(note), &options.open_notes, window, cx);
        } else if !options.open_notes.is_empty() {
            view.open_launch_files(None, &options.open_notes, window, cx);
        }
        // Where the window sits is part of the layout (REQ-WIN-6); focus drives the session's blur snapshot
        // (REQ-WIN-9), which fires when no window of the vault has focus.
        view.geometry = Some(geometry_of(window));
        cx.observe_window_bounds(window, |this, window, cx| {
            this.geometry = Some(geometry_of(window));
            // D188: a maximize fires many bounds events. Each save reads and rewrites state.toml
            // and asks Git to keep it excluded, so doing it per event blocked the UI for seconds.
            // Coalesce the burst and save once with the final geometry.
            this.schedule_layout_save(cx);
        })
        .detach();
        // A box that had the keyboard is gone and nothing took over. Without a focused element no key reaches
        // the window at all, so the tab takes the keyboard back.
        cx.on_focus_lost(window, |this, window, cx| {
            this.log
                .event("focus", "nothing had the keyboard; the tab took it back");
            if matches!(this.tab().view, TabView::Note | TabView::Loose) {
                let editor = this.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            } else {
                this.focus.focus(window, cx);
            }
        })
        .detach();
        let own = window.window_handle();
        let root = cx.weak_entity();
        view.modal_keys = Some(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle() == own {
                let _ = root.update(cx, |this, cx| this.modal_key(&ev.keystroke, window, cx));
            }
        }));
        cx.observe_window_activation(window, |this, window, _cx| {
            let (active, id) = (window.is_window_active(), this.window_id);
            if let Some(id) = id {
                this.with_session(|s| s.window_focus_changed(id, active, now_ms()));
            }
        })
        .detach();
        // The editor takes the keyboard from the start, so Ctrl+S and typing work before any click —
        // unless the restored active tab is not a note: then the dormant editor must not hold focus
        // (it would swallow the contextless canvas chords as character input and leave global keys
        // dead, `resolved … -> no action`). Mirror `after_tab_change`'s rule: root focus instead.
        if matches!(view.tab().view, TabView::Note | TabView::Loose) {
            view.editor().update(cx, |ed, cx| ed.focus(window, cx));
        } else {
            view.focus.focus(window, cx);
        }
        view.start_spelling(cx);
        // Drawings finish on a worker thread; this tick moves them into the cards (about 20 times a second
        // while anything is pending, and cheap otherwise).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if this.update(cx, |this, cx| this.tick_blocks(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // The window saves everything before it closes. When some text cannot be saved the close is
        // stopped and the window asks what to do with it (D360, replacing the older rule that the
        // close is never blocked: that rule lost the text).
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            weak.update(cx, |this, cx| this.save_and_release(Leaving::Window, cx))
                .unwrap_or(true)
        });
        view
    }

    /// Purge expired trash on launch and then once an hour (item 8). Changing the retention period still purges
    /// at once in the settings pane; this timer makes sure a note left past its time is removed without that.
    fn start_trash_purge(&mut self, cx: &mut Context<Self>) {
        let mut last = 0i64;
        let interval = crate::trash::PURGE_INTERVAL_SECS;
        let mut tidied = PathBuf::new();
        cx.spawn(async move |this, cx| {
            loop {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if crate::trash::purge_due(now, last, interval) {
                    let alive = this
                        .update(cx, |this, cx| {
                            let root = this.vault_root.clone();
                            let secs = crate::themepref::trash_ttl_secs();
                            match crate::trash::purge_expired(&root, now, secs) {
                                Ok(removed) if !removed.is_empty() => {
                                    this.log.event(
                                        "trash",
                                        &format!("timer purged {} notes", removed.len()),
                                    );
                                    this.status = format!("Purged {} expired notes", removed.len());
                                    this.refresh_trash_state();
                                    cx.notify();
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    this.log.event("error", &format!("trash purge failed: {e}"))
                                }
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                    last = now;
                }
                // Once for each vault this window shows: what a crash left of a save (D18).
                let Ok(root) = this.update(cx, |this, _| this.vault_root.clone()) else {
                    break;
                };
                if !root.as_os_str().is_empty() && root != tidied {
                    tidied = root.clone();
                    let done = cx
                        .background_executor()
                        .spawn(async move {
                            crate::leftovers::tidy(&root, std::time::SystemTime::now())
                        })
                        .await;
                    let told = this.update(cx, |this, cx| this.unfinished_saves_found(&done, cx));
                    if told.is_err() {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_secs(interval as u64))
                    .await;
            }
        })
        .detach();
    }

    fn unfinished_saves_found(&mut self, done: &crate::leftovers::Tidied, cx: &mut Context<Self>) {
        if *done == Default::default() {
            return;
        }
        self.log.event(
            "trash",
            &format!(
                "unfinished saves: {} held nothing new, {} went to the trash",
                done.removed,
                done.trashed.len()
            ),
        );
        for reason in &done.failed {
            self.log
                .event("error", &format!("unfinished save kept: {reason}"));
        }
        if !done.trashed.is_empty() {
            self.status = self
                .msg("status.unfinished_saves")
                .replace("{names}", &done.trashed.join(", "));
            self.refresh_trash_state();
            cx.notify();
        }
    }

    /// The headings of `doc` from the session editor's maintained syntax snapshot (Md 9b), when
    /// this window has a session and the session has an editor for `doc`: the snapshot the editor
    /// already keeps for its current text, so no fresh `scan` parse is needed. `None` in the
    /// picker, loose-file and no-vault states, whose callers fall back to scanning the window
    /// editor's text. The snapshot's ranges are session offsets; when `doc` is the active tab's
    /// document they are rewritten into the window editor's offsets through the tab's `CrMap`
    /// (the map is rebuilt on every applied edit, before any caller here runs), because every
    /// consumer — outline caret and length, `[TOC]` jump — works in editor coordinates.
    fn snapshot_headings(&self, doc: DocumentId) -> Option<Vec<HeadingRef>> {
        let mut headings = self
            .with_session(|s| {
                let editor = s.editor(doc)?;
                let text = editor.text();
                let syntax = editor.syntax();
                Some(headings_of_snapshot(&text, &*syntax))
            })
            .flatten()?;
        if let Some(open) = self.tab().open.as_ref().filter(|o| o.doc == doc) {
            sync::heading_ranges_to_editor(&mut headings, &open.map);
        }
        Some(headings)
    }

    /// Write the note once the keyboard has rested for [`AUTOSAVE_MS`]. Each edit starts a new wait and makes
    /// the earlier one do nothing; a note that was only opened is never written (nothing changed it).
    /// Give the block views the open note's headings, for a `[TOC]` (REQ-TOC-1).
    fn refresh_outline(&self, cx: &mut Context<Self>) {
        let headings = self
            .tab()
            .open
            .as_ref()
            .and_then(|o| self.snapshot_headings(o.doc))
            .unwrap_or_else(|| {
                let text = self.editor().read(cx).text().to_string();
                scan(&text).headings
            });
        let entries: Vec<TocEntry> = headings
            .iter()
            .map(|h| TocEntry {
                level: h.level,
                // Display text (Md 2): rendered plain, unlike the raw identity text.
                text: h.plain.clone(),
                offset: h.range.start,
            })
            .collect();
        self.blocks.borrow_mut().set_outline(entries);
    }

    /// Show only headings at levels 1 through `level` in the Outline panel, keeping the choice
    /// for the next start. The controls are toggles: clicking the active level keeps it.
    fn choose_outline_max_level(&mut self, level: u8, cx: &mut Context<Self>) {
        let level = clamp_outline_level(level);
        let changed = self.outline_max_level != level;
        self.outline_max_level = level;
        // The visible rows and the current row's index can change with the filter; put the
        // scroll back at the controls and let the follow pass bring the current row into view.
        self.outline_current = None;
        self.outline_scroll.set_offset(point(px(0.), px(0.)));
        let caret = self.editor().read(cx).cursor();
        let (shown, total) = self.outline_cache.as_ref().map_or((0, 0), |(_, outline)| {
            (
                outline_rows_up_to(outline, &self.collapsed, caret, level).len(),
                heading_count(outline),
            )
        });
        self.log
            .event("click", &format!("outline max level H{level}"));
        self.log.event(
            "outline",
            &format!("showing {shown} of {total} headings up to H{level}"),
        );
        if changed && let Err(reason) = save_outline_max_level(level) {
            self.log
                .event("error", &format!("outline max level not saved: {reason}"));
        }
        cx.notify();
    }

    /// Perform the clicks the block cards queued: open a row's note, jump to a heading, toggle a task.
    /// On a canvas tab a jump is refused instead (see `block_action_refused_on_canvas`): it
    /// would land in the dormant tab editor. A face-origin jump is refused on any surface
    /// (see `face_block_action_refused`); a face has no document to jump in, and its
    /// provider never draws a `[TOC]`. Open and Toggle act on the row's own note, so they
    /// run as they do from a note — from a face as from the shared card.
    fn perform_block_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // C5b: the embed miniatures' queued file opens drain here too, in the same
        // render-side perform step, through the tree's `click_file` dispatch.
        self.perform_embed_open_requests(window, cx);
        // D337: queued link-card opens drain beside them through `follow_link_url`.
        self.perform_embed_url_open_requests(cx);
        let queued: Vec<QueuedBlockAction> = self.block_actions.borrow_mut().drain(..).collect();
        for queued_action in queued {
            let action = queued_action.action;
            if face_block_action_refused(block_action_kind(&action), queued_action.from_face) {
                self.log.event(
                    "block",
                    "jump refused from a card face: no note editor to jump in",
                );
                self.status = "A block jump has no note to land in on a canvas board".to_string();
                continue;
            }
            if block_action_refused_on_canvas(
                block_action_kind(&action),
                self.tab().view == TabView::Canvas,
            ) {
                self.log.event(
                    "block",
                    "jump refused on a canvas tab: no note editor to jump in",
                );
                self.status = "A block jump has no note to land in on a canvas board".to_string();
                continue;
            }
            match action {
                CardAction::Jump(offset) => self.jump_to(offset, window, cx),
                CardAction::Open(target) => self.open_target(&target, window, cx),
                CardAction::Toggle(task) => {
                    self.toggle_block_task(&task, cx);
                }
                CardAction::EditDiagram { kind, source } => {
                    if queued_action.from_face {
                        self.log.event(
                            "block",
                            "diagram edit refused from a card face: no note to edit",
                        );
                        self.status = "A diagram on a canvas face has no note to edit".to_string();
                        continue;
                    }
                    self.edit_inline_diagram(&kind, &source, window, cx);
                }
            }
        }
    }

    /// Open the note of a query row, at its heading or its task (REQ-QRY-10).
    /// The notes, their links and their tags from the index, in the default view (REQ-GRPH-1).
    /// The whole graph of the index, with every kind of node. The view applies its scope and its filter, so the
    /// default still shows notes only (REQ-GRPH-1).
    fn graph_from_index(&self) -> GraphData {
        // D260: the template folder's notes are not part of the graph.
        self.with_session(|session| {
            graphview::graph_from_notes(&crate::surfaces::graph_entries(&*session))
        })
        .unwrap_or_default()
    }

    /// Which diagram editor a vault file opens in, by extension (MENU-2 item 1). Case-insensitive,
    /// because a drawing renamed to `.DRAWIO` must still open as a drawing.
    fn diagram_doc_for_path(path: &VaultPath) -> Option<DiagramDoc> {
        let lower = path.as_str().to_ascii_lowercase();
        if lower.ends_with(".mermaid") || lower.ends_with(".mmd") {
            Some(DiagramDoc::Mermaid)
        } else if lower.ends_with(".excalidraw") {
            Some(DiagramDoc::Excalidraw)
        } else if lower.ends_with(".drawio") {
            Some(DiagramDoc::Drawio)
        } else {
            None
        }
    }

    /// Opens a non-note file in its own attachment tab (item 4). PDFs have their own viewer; the remaining files
    /// are shown here. Images are decoded and drawn; other types offer an open-in-external-app affordance.
    fn open_attachment(&mut self, path: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        // Ticket §6, §17 C1: a `.canvas` board opens as a canvas tab (read-only in C1), not as a
        // generic attachment preview.
        if is_canvas_path(path.as_str()) {
            self.open_canvas_file(path, window, cx);
            return;
        }
        if crate::basetab::is_base_path(path.as_str()) {
            self.open_base(path, window, cx);
            return;
        }
        // `.json` and `.txt` files open in the editable loose text tab, like the ones the File menu
        // creates; an already-open tab for the path is focused instead of opened twice.
        if is_loose_text_path(path.as_str()) {
            let absolute = self.vault_root.join(path.as_str());
            if self.focus_loose_path(&absolute, window, cx).is_none() {
                self.open_loose_tab(absolute, window, cx);
            }
            return;
        }
        if path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.open_pdf(path, cx);
            return;
        }
        // Native draw.io editing: `.drawio`, `.drawio.svg` and any SVG/XML carrying draw.io
        // content open in the editable tab. Ordinary SVG/XML stays an attachment.
        let lower = path.as_str().to_ascii_lowercase();
        if lower.ends_with(".drawio") || lower.ends_with(".drawio.svg") {
            self.open_drawio_file(path, window, cx);
            return;
        }
        if lower.ends_with(".svg") || lower.ends_with(".xml") {
            let bytes = self
                .with_session(|s| s.read_file(path))
                .and_then(|r| r.ok())
                .map(|f| f.bytes);
            if let Some(bytes) = bytes {
                let is_drawio_svg = regolith_markdown_drawio::is_drawio_svg(&bytes);
                let is_drawio_xml = regolith_markdown_drawio::is_drawio_xml(&bytes);
                if is_drawio_svg || is_drawio_xml {
                    self.open_drawio_file(path, window, cx);
                    return;
                }
            }
        }
        // D161/D179, MENU-2 item 1: a saved scene or drawing is an editable diagram tab, not a
        // generic attachment. `.drawio` used to fall through to the preview, so a drawing opened
        // from the tree showed its XML instead of the drawing.
        if let Some(kind) = Self::diagram_doc_for_path(path) {
            let what = match kind {
                DiagramDoc::Mermaid => "Mermaid diagram",
                DiagramDoc::Drawio => "drawing",
                DiagramDoc::Excalidraw => "scene",
            };
            if kind == DiagramDoc::Drawio {
                self.open_drawio_file(path, window, cx);
                return;
            }
            match self.with_session(|session| session.read_file(path)) {
                Some(Ok(file)) => match String::from_utf8(file.bytes) {
                    Ok(source) => {
                        self.log
                            .event("diagram", &format!("opened a saved {what} from the vault"));
                        self.open_diagram_tab(kind, source, Some(path.clone()), window, cx);
                    }
                    Err(error) => self
                        .log
                        .event("diagram", &format!("the {what} is not UTF-8 text: {error}")),
                },
                Some(Err(error)) => self
                    .log
                    .event("diagram", &format!("could not read the {what}: {error:?}")),
                None => self
                    .log
                    .event("diagram", &format!("no vault is open for the {what}")),
            }
            return;
        }
        if self.tab().view == TabView::Attachment
            && self.attachment.as_ref().is_some_and(|a| a.path == *path)
        {
            return;
        }
        let read = self.with_session(|s| s.read_file(path));
        let (bytes, error) = match read {
            Some(Ok(file)) => (file.bytes, None),
            Some(Err(e)) => (
                Vec::new(),
                Some(format!("Could not read the attachment: {e:?}")),
            ),
            None => (Vec::new(), Some("No vault is open".to_string())),
        };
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
            drawio: None,
            base: None,
            diagram_source_input: None,
            diagram_property_input: None,
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            trail: Default::default(),
            view: TabView::Attachment,
            collapsed: BTreeSet::new(),
        });
        self.attachment = Some(AttachmentState {
            path: path.clone(),
            bytes,
            error,
        });
        self.log
            .event("attachment", &format!("opened {}", path.as_str()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The attachment tab: images drawn at a contained size, other types described with their kind and size.
    /// Hand an attachment to the system (D260, SURF-13): open it with its default app, or show it in the file
    /// manager. Both go through the platform (the desktop portal on Linux), never a spawned URL opener
    /// (REQ-OFF-1). `REGOLITH_NO_REVEAL` keeps the real-window tests from opening anything.
    fn open_attachment_externally(
        &mut self,
        path: &VaultPath,
        reveal: bool,
        cx: &mut Context<Self>,
    ) {
        let absolute = self.vault_root.join(path.as_str());
        if !reveal && crossvault::is_program(path.file_name()) {
            self.status = self.msgf("attachment.program", &[("name", path.file_name())]);
            self.log.event(
                "attachment",
                &format!("not started, a program: {}", path.as_str()),
            );
            cx.notify();
            return;
        }
        self.log.event(
            "attachment",
            &format!(
                "{} {}",
                if reveal { "reveal" } else { "open with" },
                path.as_str()
            ),
        );
        if std::env::var_os("REGOLITH_NO_REVEAL").is_none() {
            if reveal {
                cx.reveal_path(&absolute);
            } else {
                cx.open_with_system(&absolute);
            }
        }
        cx.notify();
    }

    /// Hand an allowlisted external address to the OS opener (D336, amending D184's
    /// URL-handler extension): the one gated call site every external surface funnels
    /// through (note links, card faces, PDF links, canvas link cards — each already
    /// classified by `crossvault::link_action`). Regolith makes no connection itself; the
    /// browser or mail client owns whatever follows. The log carries the host only, never
    /// credentials or query, and fires whether or not the guard below suppresses the
    /// hand-off — that suppression is the harness seam (`REGOLITH_NO_OPEN_URL`, honouring
    /// `REGOLITH_NO_REVEAL` beside it so already-configured harness environments are safe),
    /// mirroring `open_attachment_externally`'s guard.
    fn open_external_url(&mut self, url: &str, cx: &mut Context<Self>) {
        self.log.event(
            "link",
            &format!("opened externally {}", crossvault::url_host_for_log(url)),
        );
        if std::env::var_os("REGOLITH_NO_OPEN_URL").is_none()
            && std::env::var_os("REGOLITH_NO_REVEAL").is_none()
        {
            cx.open_url(&crossvault::plain_mail_address(url));
        }
        cx.notify();
    }

    fn attachment_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(att) = self.attachment.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("attachment.none_open"))
                .into_any_element();
        };
        let name = att.path.file_name().to_string();
        let lower = name.to_ascii_lowercase();
        let format = if lower.ends_with(".png") {
            Some(ImageFormat::Png)
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            Some(ImageFormat::Jpeg)
        } else if lower.ends_with(".webp") {
            Some(ImageFormat::Webp)
        } else if lower.ends_with(".svg") {
            Some(ImageFormat::Svg)
        } else {
            None
        };
        let bytes = att.bytes.clone();
        let error = att.error.clone();
        let mut view = div()
            .id("attachment-pane")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .p_6()
            .child(
                div()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .child(name.clone()),
            )
            // SURF-13 (D260): `<human size> · <kind>`, then the two ways out to the system.
            .child(
                div()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(format!(
                        "{} · {}",
                        crate::humandate::human_size(att.bytes.len() as u64),
                        crate::humandate::file_kind(&name)
                    )),
            )
            .child({
                let (open_path, reveal_path) = (att.path.clone(), att.path.clone());
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(self.button(
                        "attachment-open",
                        Content::Label(self.msg("attachment.open_with")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            this.open_attachment_externally(&open_path, false, cx)
                        }),
                        cx,
                    ))
                    .child(self.button(
                        "attachment-reveal",
                        Content::Label(self.msg("attachment.reveal")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            this.open_attachment_externally(&reveal_path, true, cx)
                        }),
                        cx,
                    ))
            });
        if let Some(error) = error {
            view = view.child(div().text_color(rgb(p.error)).child(error));
        } else if let Some(format) = format {
            // A vault SVG that asks for `currentColor` draws as nothing in the decoder, and a shape
            // with no fill would be black on the dark page. Use the same ink and default fill as a
            // block SVG (sanitized first: a vault file is untrusted).
            let mut svg_error = None;
            let bytes = if format == ImageFormat::Svg {
                let ink = format!("#{:06x}", p.text);
                let source = String::from_utf8_lossy(&bytes).to_string();
                match regolith_markdown_blocks::sanitize::sanitize_generated_svg(&source) {
                    Ok(clean) => with_default_fill(&with_ink(&clean.svg, &ink), &ink).into_bytes(),
                    Err(e) => {
                        svg_error = Some(e.to_string());
                        Vec::new()
                    }
                }
            } else {
                bytes
            };
            if let Some(error) = svg_error {
                view = view.child(div().text_color(rgb(p.error)).child(error));
            } else {
                // SURF-13 (D260): a raster image is shown at most at 100 % and shrinks to fit; an SVG has no
                // natural pixel size, so it scales up to fill a fitted box.
                let picture =
                    img(Arc::new(Image::from_bytes(format, bytes))).object_fit(ObjectFit::Contain);
                view = view.child(if format == ImageFormat::Svg {
                    picture.w_full().max_w(px(720.)).h(px(420.))
                } else {
                    picture.max_w_full().max_h(px(600.))
                });
            }
            // Item 18: an image attachment can be opened in the editor. Only PNG is editable for now: the
            // decoder in `media` handles it losslessly; other formats stay viewable in the attachment tab.
            if lower.ends_with(".png") {
                let path = att.path.clone();
                view = view.child(self.button(
                    "attachment-edit-image",
                    Content::Label(self.msg("image.edit")),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, window, cx| this.open_image_editor(&path, window, cx)),
                    cx,
                ));
                // Item 19: OCR the attachment with the real engine when models are configured.
                let ocr_path = att.path.clone();
                view = view.child(self.button(
                    "attachment-extract-text",
                    Content::Label(self.msg("ocr.extract")),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, window, cx| this.run_ocr(&ocr_path, window, cx)),
                    cx,
                ));
            }
        } else {
            view = view.child(
                div()
                    .p_4()
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("attachment.no_viewer")),
            );
        }
        view.into_any_element()
    }

    fn open_target(&mut self, target: &RowTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            RowTarget::Note { path } => self.click_file(path, window, cx),
            RowTarget::Line { path, heading } => {
                self.click_file(path, window, cx);
                // Jump only in the note that just opened: if it refused (a canvas tab whose
                // board would not save, a path that does not read), the active editor is
                // some other tab's — on a canvas tab, the dormant one — and must not be
                // scanned or jumped in.
                if self
                    .open_ref()
                    .is_some_and(|o| o.path.as_str() == path.as_str())
                {
                    let text = self.editor().read(cx).text().to_string();
                    if let Some(h) = scan(&text).headings.iter().find(|h| &h.text == heading) {
                        let offset = h.range.start;
                        self.jump_to(offset, window, cx);
                    }
                } else {
                    self.log
                        .event("block", "the row's note did not open; no jump was made");
                }
            }
            RowTarget::Task(task) => {
                self.click_file(&task.path, window, cx);
                if self
                    .open_ref()
                    .is_some_and(|o| o.path.as_str() == task.path.as_str())
                {
                    self.jump_to(task.line_start, window, cx);
                } else {
                    self.log
                        .event("block", "the task's note did not open; no jump was made");
                }
            }
            _ => self.log.event("block", "this row has nothing to open"),
        }
    }

    /// Toggle a task from a query card, by the verified edit (REQ-TASK-6). The edit is a transaction on the note's
    /// document in the session, so a note open in a tab shows it at once, undo covers it, and the save goes through
    /// the vault's fingerprint check (a note changed on disk is never overwritten).
    /// Returns whether the toggle was written.
    fn toggle_block_task(&mut self, task: &IndexedTask, cx: &mut Context<Self>) -> bool {
        let Ok(vp) = VaultPath::new(&task.path) else {
            self.log
                .event("task", "toggle refused: the task's note path is not valid");
            return false;
        };
        let open_here = self.open_ref().is_some_and(|o| o.path == vp);
        if open_here && self.is_dirty() {
            self.log.event(
                "task",
                "toggle refused: the note has unsaved edits; save it, then toggle again",
            );
            self.status = self.msg("tasks.save_first");
            return false;
        }
        let Some(window_id) = self.window_id else {
            self.log.event("task", "toggle refused: no vault is open");
            return false;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let today = crate::clock::query_clock(now).today;
        let Some(Ok((doc, view))) = self.with_session(|s| {
            let doc = s.open_document(&vp)?;
            let view = s.attach_view(window_id, doc)?;
            Ok::<_, WorkspaceError>((doc, view))
        }) else {
            self.log
                .event("task", "toggle refused: the note could not be opened");
            self.status = self.msgf("tasks.not_changed", &[("note", &task.path)]);
            return false;
        };
        let old_text = self
            .with_session(|s| s.editor(doc).map(|e| e.text()))
            .flatten()
            .unwrap_or_default();
        let change = match toggle_task_bytes(old_text.as_bytes(), task, today) {
            Ok(bytes) => String::from_utf8(bytes)
                .ok()
                .and_then(|new_text| sync::diff_change(&old_text, &new_text)),
            Err(msg) => {
                self.log.event("task", &msg);
                self.status = self.msgf("tasks.not_changed", &[("note", &task.path)]);
                self.release_view(view);
                return false;
            }
        };
        let Some(change) = change else {
            self.release_view(view);
            return false;
        };
        let tx = regolith_markdown_editor_core::Transaction::single(
            change.range,
            &change.insert,
            Selection::caret(0),
            regolith_markdown_editor_core::Origin::Command,
        );
        let applied = self.with_session(|s| s.apply(view, tx));
        let saved = match applied {
            Some(Ok(_)) => self.with_session(|s| s.save(doc)),
            _ => None,
        };
        match (&applied, saved) {
            (
                Some(Ok(applied)),
                Some(Ok(SaveResult::Saved | SaveResult::SavedAfterMerge | SaveResult::Unchanged)),
            ) => {
                self.log.event(
                    "task",
                    &format!("toggled line {} of {}", task.line + 1, task.path),
                );
                self.show_applied(doc, applied, Some(view), cx);
                self.release_view(view);
                return true;
            }
            (Some(Ok(applied)), Some(Ok(SaveResult::Conflict))) => {
                self.log.event(
                    "task",
                    "toggle not written: the note changed on disk; refresh and try again",
                );
                self.show_applied(doc, applied, Some(view), cx);
                self.status = self.msgf("tasks.not_changed", &[("note", &task.path)]);
            }
            _ => {
                self.log.event("task", "toggle not written");
                self.status = self.msgf("tasks.not_changed", &[("note", &task.path)]);
            }
        }
        self.release_view(view);
        false
    }

    /// Start new block drawings, create their card views, and move finished drawings into the cards.
    /// Brings an open graph up to date with the folder (REQ-GRPH-4). While the graph is open, the index is
    /// brought up to date every few seconds, so a note changed outside the app shows in the graph. The graph is
    /// laid out again only when the index changed.
    fn poll_graph_index(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none()
            || self.session_id.is_none()
            || self.index_checked.elapsed() < GRAPH_CHECK_EVERY
        {
            return;
        }
        self.index_checked = Instant::now();
        // D191: the session index is kept current by OS file notifications (and a slow safety
        // poll), never by calling `pump()` from here — that was a second full-vault scan every 5 s
        // whenever a graph tab was open.
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
        let stale = self
            .graph
            .as_ref()
            .is_some_and(|g| g.index_version != version);
        if stale {
            self.refresh_graph(cx);
        }
    }

    /// Reads the saved task views from the session, at most once a second, so a view file edited outside the app is
    /// seen (REQ-TASK-5). Returns whether they changed, so the query cards that name one are run again at once.
    fn refresh_saved_views(&mut self, now: u64) -> bool {
        if self
            .saved_views_checked
            .is_some_and(|at| now.saturating_sub(at) < 1_000)
        {
            return false;
        }
        self.saved_views_checked = Some(now);
        let Some(Ok(files)) = self.with_session(|s| s.saved_view_files()) else {
            return false;
        };
        let (views, stamp) = saved_views_from(&files);
        if self.saved_views_stamp == Some(stamp) {
            return false;
        }
        self.saved_views = views;
        self.saved_views_stamp = Some(stamp);
        true
    }

    /// Keep each tab editor's note path current for inline `base` blocks: the provider closure
    /// runs during editor layout with no `RootView`, so it reads this map by editor id.
    fn sync_block_note_paths(&self) {
        let mut paths = self.block_note_paths.borrow_mut();
        paths.clear();
        for tab in self.all_tabs() {
            if let Some(open) = tab.open.as_ref() {
                paths.insert(
                    tab.editor.entity_id().as_u64(),
                    open.path.as_str().to_string(),
                );
            }
        }
    }

    /// One immutable vault snapshot for Base evaluation (embeds and inline blocks): builds the
    /// index adapter snapshot once and turns it into memory data the worker can own.
    fn base_memory_snapshot(&self) -> Option<regolith_markdown_base::MemoryData> {
        self.with_session(|s| {
            let snap = {
                use regolith_markdown_base::BaseData as _;
                regolith_markdown_base::IndexBaseData::new(s.index()).snapshot()
            };
            regolith_markdown_base::MemoryData::new(snap.version, snap.files)
        })
    }

    /// Keep the query cards' copy of the index current (REQ-QRY-9, REQ-QRY-12). A copy reads every note's rows, so it
    /// is made only when the open note has a query block: at once the first time, then 250 ms after the last change of
    /// the index and when the day changes. Each query card is then drawn again, and keeps its old rows marked as
    /// refreshing until the new ones arrive. Inline `base` blocks receive the base snapshot on the same schedule.
    fn sync_query_data(&mut self) {
        let (wants_query, wants_base) = {
            let blocks = self.blocks.borrow();
            (blocks.wants_query_data(), blocks.wants_base_data())
        };
        if !wants_query && !wants_base {
            return;
        }
        let now = now_ms();
        let views_changed = self.refresh_saved_views(now);
        let Some(version) = self.with_session(|s| s.index().version()) else {
            return;
        };
        let due = self.blocks.borrow_mut().index_due(version, now);
        if !due && !views_changed {
            return;
        }
        let views = self.saved_views.clone();
        let copy = if wants_query {
            self.with_session(|s| {
                let rows = regolith_markdown_blocks::query::IndexData::new(s.index(), views);
                regolith_markdown_blocks::query::MemoryData::snapshot(&rows)
            })
        } else {
            None
        };
        let base_copy = if wants_base {
            self.base_memory_snapshot()
        } else {
            None
        };
        let mut blocks = self.blocks.borrow_mut();
        if let Some(copy) = copy {
            blocks.set_data(Some(Arc::new(copy)));
        }
        if let Some(base_copy) = base_copy {
            blocks.set_base_data(Some(Arc::new(base_copy)));
        }
        blocks.sync_queries();
    }

    fn tick_blocks(&mut self, cx: &mut Context<Self>) {
        let tick_started = Instant::now();
        self.sync_block_note_paths();
        self.pump_session(cx);
        self.tick_recovery(cx);
        if self.recovery_offer_due && self.prompt.is_none() {
            self.recovery_offer_due = false;
            self.offer_recovery(cx);
        }
        self.poll_graph_index(cx);
        self.sync_query_data();
        // C5a: build the canvas embed views the editors asked for (50 ms loop, as above).
        self.tick_canvas_embeds(cx);
        // D353 (slice 8): decode the inline images the editors asked for, beside the embeds.
        self.tick_editor_images(cx);
        self.tick_math(cx);
        let new = self.blocks.borrow_mut().take_new_requests();
        let new_ids: Vec<String> = new.iter().map(|req| req.id.clone()).collect();
        let refreshing_label = lookup(&self.catalog, "blocks.refreshing")
            .unwrap_or("")
            .to_string();
        for req in new {
            let req_id = req.id.clone();
            let state = self
                .blocks
                .borrow()
                .card(&req.id)
                .cloned()
                .unwrap_or_else(|| CardState::placeholder(req.height));
            let actions = Rc::clone(&self.block_actions);
            let card_id = SharedString::from(req_id.clone());
            let ink = self.palette.text;
            let root = cx.weak_entity();
            let entity = cx.new(|_| BlockCard {
                id: card_id,
                kind: req.kind.clone(),
                source: req.source.clone(),
                state: state.clone(),
                actions,
                refreshing_label: refreshing_label.clone(),
                ink,
                log: self.log.clone(),
                root: root.clone(),
                interactive: true,
                from_face: false,
            });
            let height = req.height;
            self.block_views
                .borrow_mut()
                .insert(req_id.clone(), (AnyView::from(entity.clone()), height));
            // The twin a canvas face draws instead of the shared card (never for a `[TOC]`,
            // whose face provider refuses before asking). Created with the shared card so a
            // face asking later for the same deduped card finds its view. Interactive since
            // the interactive-face slice (presentation mode de-occludes the editor's block
            // overlay, so the face wrapper sees block presses and lets them bubble here);
            // its queued actions are tagged `from_face` for the perform-time ruling.
            if req.kind != TOC_KIND {
                let face_entity = cx.new(|_| BlockCard {
                    id: SharedString::from(req_id.clone()),
                    kind: req.kind.clone(),
                    source: req.source.clone(),
                    state,
                    actions: Rc::clone(&self.block_actions),
                    refreshing_label: refreshing_label.clone(),
                    ink,
                    log: self.log.clone(),
                    root,
                    interactive: true,
                    from_face: true,
                });
                self.face_block_views
                    .borrow_mut()
                    .insert(req_id.clone(), (AnyView::from(face_entity.clone()), height));
                self.face_cards.insert(req_id.clone(), face_entity);
            }
            self.cards.insert(req_id, entity);
        }
        if !new_ids.is_empty() {
            // The asking editors lay out again so the new views are placed (each once).
            self.notify_block_hosts(&new_ids, cx);
        }
        let now = Instant::now();
        let changed = self.blocks.borrow_mut().pump(now);
        let mut resized_ids: Vec<String> = Vec::new();
        for id in changed {
            let state = self.blocks.borrow().card(&id).cloned();
            if let (Some(state), Some(entity)) = (state, self.cards.get(&id)) {
                // A card is as tall as its output (D109): the editor reads the height from this map when it lays out.
                let height = state.height;
                let mut resized = false;
                {
                    let mut views = self.block_views.borrow_mut();
                    if let Some(entry) = views.get_mut(&id)
                        && (entry.1 - height).abs() > 0.5
                    {
                        entry.1 = height;
                        resized = true;
                    }
                }
                if resized {
                    // The face twin reserves the same height the shared card does.
                    if let Some(entry) = self.face_block_views.borrow_mut().get_mut(&id) {
                        entry.1 = height;
                    }
                    resized_ids.push(id.clone());
                }
                entity.update(cx, |card, cx| {
                    card.state = state.clone();
                    cx.notify();
                });
                if let Some(face_entity) = self.face_cards.get(&id).cloned() {
                    face_entity.update(cx, |card, cx| {
                        card.state = state;
                        cx.notify();
                    });
                }
            }
        }
        if !resized_ids.is_empty() {
            // The asking editors lay out again so the new heights are used (each once).
            self.notify_block_hosts(&resized_ids, cx);
        }
        let elapsed = tick_started.elapsed();
        if elapsed >= Duration::from_millis(8) {
            let (cards, ready) = self.blocks.borrow().card_counts();
            self.log.event(
                "perf",
                &format!(
                    "tick {} ms ({} files, {cards} cards, {ready} ready)",
                    elapsed.as_millis(),
                    self.files.len()
                ),
            );
        }
        // The pacing heartbeat lives on this timer rather than in `render`: a static window draws no
        // frames, and the line then has to say exactly that (D220).
        if let Some(summary) = self.perf.summary_if_due(Instant::now()) {
            self.log.event("perf", &summary);
        }
        // D357: menus the pointer has left for two seconds close themselves here; an open find
        // bar's highlights follow the text as it changes.
        self.tick_menu_hover_deadlines(cx);
        self.tick_note_find(cx);
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.edit_seq += 1;
        let seq = self.edit_seq;
        let delay = autosave_delay(self.autosave, self.instant_save, self.autosave_ms);
        let Some(delay) = delay else {
            // Both toggles are off (2026-12-10): no timer is spawned and nothing is written until
            // Save or Ctrl+S.
            return;
        };
        // Log which mode is on, once per mode change rather than once per keystroke.
        let mode = (self.autosave, self.instant_save);
        if self.save_mode_logged.get() != Some(mode) {
            self.save_mode_logged.set(Some(mode));
            let name = if self.instant_save {
                "instant save"
            } else {
                "autosave"
            };
            self.log.event(
                "autosave",
                &format!("{name} is on; a save {delay} ms after the last change"),
            );
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            this.update(cx, |this, cx| {
                if this.edit_seq != seq {
                    return;
                }
                if this.is_dirty() {
                    this.log.event("autosave", "the keyboard rested; saving");
                }
                this.autosave_now(seq, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The save the timer asked for. The note's file is written and flushed on another thread first,
    /// so typing goes on meanwhile (U62); the save then only checks and puts it in place.
    fn autosave_now(&mut self, seq: u64, cx: &mut Context<Self>) {
        let doc = self
            .open_ref()
            .filter(|_| matches!(self.tab().view, TabView::Note | TabView::Base) && self.is_dirty())
            .map(|open| open.doc);
        let ahead = doc.and_then(|doc| self.with_session(|s| s.stage_document(doc)).flatten());
        let Some((stager, bytes)) = ahead else {
            self.finish_autosave(cx);
            return;
        };
        let written = cx
            .background_executor()
            .spawn(async move { stager.write(bytes) });
        cx.spawn(async move |this, cx| {
            // A failure here is met again, and reported, by the save itself.
            let staged = written.await.ok();
            let _ = this.update(cx, |this, cx| {
                // More was typed meanwhile: its own timer saves all of it.
                if this.edit_seq == seq {
                    if let Some(staged) = staged {
                        this.with_session(|s| s.offer_staged(staged));
                    }
                    this.finish_autosave(cx);
                }
            });
        })
        .detach();
    }

    fn finish_autosave(&mut self, cx: &mut Context<Self>) {
        if self.is_dirty() {
            self.save_automatic(cx);
        }
        // The edit may be in a pane or tab that has lost the keyboard since (D360).
        self.save_other_documents(cx);
    }

    /// Sets one of the two save toggles (2026-12-10) and turns the other off when this one goes on.
    /// Both keys are written together, so the file never holds two on. A failed write keeps the
    /// toggle as clicked and says so in the log and the status bar.
    fn set_save_toggle(&mut self, which: SaveToggle, on: bool, cx: &mut Context<Self>) {
        match which {
            SaveToggle::Autosave => {
                self.autosave = on;
                if on {
                    self.instant_save = false;
                }
            }
            SaveToggle::Instant => {
                if on {
                    self.autosave = false;
                }
                self.instant_save = on;
            }
        }
        // A timer armed under the old mode is stale from now on: turning a mode off must not write
        // the note when the old timer expires.
        self.edit_seq += 1;
        match crate::themepref::set_save_mode(self.autosave, self.instant_save) {
            Ok(()) => {
                let name = match which {
                    SaveToggle::Autosave => self.msg("action.autosave"),
                    SaveToggle::Instant => self.msg("action.instant_save"),
                };
                self.status = format!("{name} {}", if on { "on" } else { "off" });
            }
            Err(reason) => {
                self.log
                    .event("error", &format!("the save mode was not saved: {reason}"));
                self.status = format!("Could not save the setting: {reason}");
            }
        }
        // The next edit logs the mode again under its new name.
        self.save_mode_logged.set(None);
        // Re-arm under the new mode when there are unsaved edits. `edit_seq` was bumped above, so a
        // timer from the old mode does nothing; this one uses the delay the new mode chooses.
        if self.is_dirty() {
            self.schedule_autosave(cx);
        }
        cx.notify();
    }

    /// A hover label for a control outside the formatting bar, with the same
    /// show/hide latency record as the bar's tooltips (D220). Returns the
    /// `on_hover` and `tooltip` callbacks so a control cannot get one without
    /// the other.
    fn help_tip(
        &self,
        id: &str,
        text: String,
        p: Palette,
    ) -> (
        impl Fn(&bool, &mut Window, &mut App) + 'static,
        impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) {
        let enter = Rc::clone(&self.hover);
        let leave = Rc::clone(&self.hover);
        let id_enter = id.to_string();
        let id_leave = id.to_string();
        let on_hover = move |hovered: &bool, _window: &mut Window, _cx: &mut App| {
            let at = Instant::now();
            if *hovered {
                enter.borrow_mut().enter(&id_enter, at);
            } else {
                leave.borrow_mut().leave(&id_leave, at);
            }
        };
        let hover = Rc::clone(&self.hover);
        let log = self.log.clone();
        let id = id.to_string();
        let size = TypeRole::Caption.size(&self.metrics);
        let weight = TypeRole::Caption.weight(&self.metrics);
        let tooltip = move |_window: &mut Window, cx: &mut App| {
            cx.new(|_| FormatTooltip {
                text: text.clone(),
                palette: p,
                id: id.clone(),
                log: log.clone(),
                hover: Rc::clone(&hover),
                logged_show: false,
                size,
                weight,
            })
            .into()
        };
        (on_hover, tooltip)
    }

    /// MENU-2 item 6: a guarded action runs only on the surface it belongs to. The palette reaches
    /// these methods without drawing a menu, so the guard lives here and not only in the greyed
    /// row; [`RootView::menu_leaf_reason`] decides the same thing for the menu's hint.
    fn surface_ready(&self, kind: TabView, what: &str) -> bool {
        let view = self.tab().view;
        if view == kind {
            return true;
        }
        self.log.event(
            "menu",
            &format!("{what} ignored: {view:?} is the active tab"),
        );
        false
    }

    fn msg(&self, id: &str) -> String {
        lookup(&self.catalog, id).unwrap_or(id).to_string()
    }

    fn msgf(&self, id: &str, args: &[(&str, &str)]) -> String {
        format_message(lookup(&self.catalog, id).unwrap_or(id), args)
    }

    fn remember_folds(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open_ref().map(|o| o.path.clone()) else {
            return;
        };
        let editor = self.editor().read(cx);
        let headings = editor.folded_headings();
        let callouts: Vec<CalloutFold> = editor
            .callout_folds()
            .into_iter()
            .map(|(key, collapsed)| CalloutFold { key, collapsed })
            .collect();
        // The layout file belongs to the session (REQ-ED-13, REQ-WIN-1). A file that cannot be read is never
        // overwritten, and unchanged folds write nothing.
        let saved = self.with_session(|s| -> Result<(), WorkspaceError> {
            let Some(mut layout) = s.load_layout()? else {
                if headings.is_empty() && callouts.is_empty() {
                    return Ok(());
                }
                let mut layout = VaultLayout::default();
                layout.set_folded_headings(&path, headings);
                layout.set_callout_folds(&path, callouts);
                return s.save_layout(&layout);
            };
            if layout.folded_headings(&path) == headings.as_slice()
                && layout.callout_folds(&path) == callouts.as_slice()
            {
                return Ok(());
            }
            layout.set_folded_headings(&path, headings);
            layout.set_callout_folds(&path, callouts);
            s.save_layout(&layout)
        });
        if let Some(Err(reason)) = saved {
            self.log.event(
                "error",
                &format!("fold state of {} not saved: {reason:?}", path.as_str()),
            );
        }
    }

    /// Remember every open board's view in the per-vault store (D1), beside the folds'
    /// own `remember_folds`: the active board on the window and the ones stashed on
    /// their tabs, in both panes. A board with no file has no key and is skipped — its
    /// view dies with its tab, like the board itself. A board whose first view is still
    /// undecided (`view_ready` false: restored in the background, never painted, never
    /// fitted) is skipped too: saving its identity placeholder would poison the store
    /// and block fit-on-open forever. Failures are logged, never put in the status
    /// line: losing a remembered camera must not read as losing work.
    fn remember_canvas_viewports(&self) {
        if self.vault_root.as_os_str().is_empty() {
            return;
        }
        let mut entries: Vec<(VaultPath, foldstore::CanvasViewState)> = Vec::new();
        let mut push = |state: &CanvasTab| {
            if state.view_ready
                && let Some(path) = state.path.as_ref()
            {
                entries.push((path.clone(), state.view.stored()));
            }
        };
        if self.tab().view == TabView::Canvas
            && let Some(state) = self.canvas.as_ref()
        {
            push(state);
        }
        for tab in self.tabs.tabs() {
            if let Some(state) = tab.payload.canvas.as_ref() {
                push(state);
            }
        }
        if let Some(other) = self.other.as_ref() {
            for tab in other.tabs.tabs() {
                if let Some(state) = tab.payload.canvas.as_ref() {
                    push(state);
                }
            }
        }
        if entries.is_empty() {
            return;
        }
        if let Err(reason) = foldstore::save_canvas_viewports(&self.vault_root, &entries) {
            self.log
                .event("error", &format!("canvas viewports not saved: {reason}"));
        }
    }

    /// The saved fold state of a note, from the session's layout; none when there is no layout or it cannot be read.
    fn load_note_folds(&self, path: &VaultPath) -> foldstore::NoteFoldState {
        self.with_session(|s| {
            s.load_layout()
                .ok()
                .flatten()
                .map(|l| foldstore::NoteFoldState {
                    headings: l.folded_headings(path).to_vec(),
                    callouts: l.callout_folds(path).to_vec(),
                })
        })
        .flatten()
        .unwrap_or_default()
    }

    fn open_note(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        // Links, panels and lists name any file of the vault. One that is not a note goes to its own
        // view, as from the file tree, and never into the note editor as text (D367).
        if !is_note_path(path.as_str()) && !path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.deferred.push(Deferred::OpenFile(path.clone()));
            cx.notify();
            return;
        }
        let _timer = ActionTimer::start(self.log.clone(), format!("open {}", path.as_str()));
        if !self.leave_active_tab(cx) {
            return;
        }
        if path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.open_pdf(path, cx);
            return;
        }
        // Opening a note shows it. A graph, panel, history or other single-surface tab becomes a note
        // tab; without this the note opened into the tab's hidden document and the pane stayed on
        // screen, which read as a blank window (found by the graph and Backlinks captures).
        if self.tab().view != TabView::Note {
            let was = self.tab().view;
            self.close_graph();
            // Drop the single-surface state: the tab was created without any of its own.
            self.take_panel(was);
            self.calendar = None;
            self.todo = None;
            self.pdf = None;
            self.history = None;
            self.trash_state = None;
            self.attachment = None;
            self.diagram = None;
            self.foreign_note = None;
            self.base = None;
            self.base_search_input = None;
            self.base_cell_input = None;
            self.base_cell_edit = None;
            self.base_refocus_root = false;
            self.collapsed.clear();
            self.tab_mut().view = TabView::Note;
            self.tab_mut().base = None;
            self.tab_mut().loose = None;
            self.log.event("tab", &format!("{was:?} tab became a note"));
        }
        self.pdf = None;
        let (Some(window_id), Some(_)) = (self.window_id, self.session_id) else {
            return;
        };
        let name = path.file_name().to_string();
        self.log.event("open", path.as_str());
        let opened = self.with_session(|s| {
            let doc = s.open_document(path)?;
            let view = s.attach_view(window_id, doc)?;
            Ok::<_, WorkspaceError>((doc, view))
        });
        let (doc, view) = match opened {
            Some(Ok(pair)) => pair,
            Some(Err(WorkspaceError::Open(_))) => {
                self.log
                    .event("error", &format!("{name} is not valid UTF-8"));
                self.status = self.msgf("status.not_utf8", &[("name", &name)]);
                cx.notify();
                return;
            }
            other => {
                let reason = self.call_failure(&other);
                self.log.event(
                    "error",
                    &format!("reading {name}: {:?}", other.map(|r| r.map(|_| ()))),
                );
                self.status = self.msgf(
                    "status.open_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                return;
            }
        };
        self.remember_folds(cx);
        self.leave_place(path, cx);
        if let Some(old) = self.tab_mut().open.take() {
            self.release_view(old.view);
        }
        let version = self
            .with_session(|s| s.document(doc).map(|d| d.version))
            .flatten()
            .unwrap_or_default();
        self.tab_mut().open = Some(OpenNote {
            path: path.clone(),
            doc,
            view,
            map: CrMap::default(),
            version,
        });
        self.reload_view(view, cx);
        let state = self.load_note_folds(path);
        self.editor().update(cx, |ed, cx| {
            ed.set_folded_headings(state.headings, cx);
            ed.set_callout_folds(state.callouts.into_iter().map(|c| (c.key, c.collapsed)), cx);
        });
        self.refresh_outline(cx);
        self.collapsed.clear();
        self.follow_active_note(cx);
        self.status = self.msgf("status.opened", &[("name", &name)]);
        self.log.event("open", &format!("ok {name}"));
        if !self.restoring {
            self.save_layout_soon(cx);
        }
        cx.notify();
    }

    /// Show a note the session just opened in the active tab.
    fn show_opened(&mut self, opened: &OpenedNote, cx: &mut Context<Self>) {
        self.pdf = None;
        self.remember_folds(cx);
        self.leave_place(&opened.path, cx);
        if let Some(old) = self.tab_mut().open.take() {
            self.release_view(old.view);
        }
        let version = self
            .with_session(|s| s.document(opened.doc).map(|d| d.version))
            .flatten()
            .unwrap_or_default();
        self.tab_mut().open = Some(OpenNote {
            path: opened.path.clone(),
            doc: opened.doc,
            view: opened.view,
            map: CrMap::default(),
            version,
        });
        self.reload_view(opened.view, cx);
        let state = self.load_note_folds(&opened.path);
        self.editor().update(cx, |ed, cx| {
            ed.set_folded_headings(state.headings, cx);
            ed.set_callout_folds(state.callouts.into_iter().map(|c| (c.key, c.collapsed)), cx);
        });
        self.refresh_outline(cx);
        self.collapsed.clear();
        self.follow_active_note(cx);
        self.status = self.msgf("status.opened", &[("name", opened.path.file_name())]);
    }

    /// Fold every heading and list item of the note in front, or open them all (D360). The note is not changed.
    pub(crate) fn fold_all(&mut self, fold: bool, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Loose && !self.surface_ready(TabView::Note, "fold") {
            return;
        }
        let folded = self.editor().update(cx, |ed, cx| ed.fold_all(fold, cx));
        self.log.event("fold", &format!("all: {folded} folded"));
        cx.notify();
    }

    /// The daily note before or after the one in front, across days without one (REQ-DAILY-2); from today when
    /// another note is in front.
    fn open_neighbour_daily(
        &mut self,
        direction: DayDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.leave_active_tab(cx) {
            return;
        }
        let Some(window_id) = self.window_id else {
            return;
        };
        let from = self
            .open_ref()
            .and_then(|open| parse_daily_note_path(&self.vault_folders.daily(), &open.path))
            .unwrap_or_else(crate::folders::today);
        let opened = self.with_session(|s| s.open_neighbour_daily_note(window_id, from, direction));
        match opened {
            Some(Ok(Some(opened))) => {
                self.show_opened(&opened, cx);
                self.log
                    .event("daily", &format!("opened {}", opened.path.as_str()));
                self.editor().update(cx, |ed, cx| ed.focus(window, cx));
                self.save_layout_soon(cx);
            }
            Some(Ok(None)) => {
                self.log.event("daily", &format!("no note {direction:?}"));
                self.status = self.msg(match direction {
                    DayDirection::Previous => "status.no_earlier_daily",
                    DayDirection::Next => "status.no_later_daily",
                });
            }
            Some(Err(reason)) => {
                self.log.event("error", &format!("daily note: {reason:?}"));
                self.status = self.failure_text(&reason);
            }
            None => {}
        }
        cx.notify();
    }

    /// Open the daily, weekly or monthly note for today (items 15, D151). The session creates an unsaved new note
    /// with the configured template when the file does not exist, so nothing is written until the first edit.
    fn open_dated_note(&mut self, window: &mut Window, cx: &mut Context<Self>, kind: DatedNote) {
        if !self.leave_active_tab(cx) {
            return;
        }
        let Some(window_id) = self.window_id else {
            return;
        };
        let opened = self.with_session(|s| match kind {
            DatedNote::Daily => s.open_daily_note(window_id, None),
            DatedNote::Weekly => s.open_weekly_note(window_id, None),
            DatedNote::Monthly => s.open_monthly_note(window_id, None),
        });
        let Some(opened) = opened else {
            self.log.event("error", "dated note: no vault is open");
            return;
        };
        let opened = match opened {
            Ok(o) => o,
            Err(reason) => {
                self.log.event("error", &format!("dated note: {reason:?}"));
                self.status = format!(
                    "Could not open the dated note: {}",
                    self.failure_text(&reason)
                );
                cx.notify();
                return;
            }
        };
        self.show_opened(&opened, cx);
        let kind = match kind {
            DatedNote::Daily => "daily",
            DatedNote::Weekly => "weekly",
            DatedNote::Monthly => "monthly",
        };
        self.log
            .event(kind, &format!("opened {}", opened.path.as_str()));
        // The note is there to be written in; a new one after what its template says.
        let new = self
            .with_session(|s| {
                s.document(opened.doc)
                    .is_some_and(|d| d.unsaved_new && !d.dirty)
            })
            .unwrap_or(false);
        self.editor().update(cx, |ed, cx| {
            if new {
                let end = ed.text().len();
                ed.set_selection(end, end, cx);
            }
            ed.focus(window, cx);
        });
        if !self.restoring {
            self.save_layout_soon(cx);
        }
        cx.notify();
    }

    /// Save the active tab's document through the session: the vault's fingerprint check, the merge of a change made on
    /// disk meanwhile, and the conflict state all live there (REQ-VLT-5, REQ-WIN-1).
    /// Prints the open note: build the pages, write the PDF and put it in the folder the person chose
    /// (REQ-CMD-6, D126). The krilla writer is chosen by `bundled::print_writer` with the minimal writer
    /// as fallback. Nothing is written until the folder is chosen.
    fn print_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // MENU-2 item 2 (owner): a PDF prints its own bytes through the same folder flow.
        if self.tab().view == TabView::Pdf {
            self.print_pdf(window, cx);
            return;
        }
        if self.tab().view != TabView::Note {
            self.log
                .event("print", "nothing to print: the tab is not a note or a PDF");
            return;
        }
        let text = self.editor().read(cx).text().to_string();
        let title = self
            .open_ref()
            .map(|o| o.path.stem().to_string())
            .unwrap_or_else(|| self.msg("tab.untitled"));
        let queries = self.blocks.borrow().query_source();
        let options = PrintOptions::a4(&title);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.msg("print.prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = fileops::chosen_paths(prompt.await, &this, cx) else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let outcome = cx
                .background_executor()
                .spawn(async move { write_note_pdf(&text, &title, options, dir, queries) })
                .await;
            this.update_in(cx, move |this, _window, cx| {
                let outcome = outcome.map(|(path, notes)| {
                    for note in notes {
                        this.log.event("print", &note);
                    }
                    path
                });
                match outcome {
                    Ok(path) => {
                        this.log
                            .event("print", &format!("wrote {}", path.display()));
                        this.status =
                            this.msgf("print.saved", &[("path", &path.display().to_string())]);
                    }
                    Err(reason) => {
                        this.log.event("print", &format!("failed: {reason}"));
                        this.status = this.msgf("print.failed", &[("reason", &reason)]);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Print on a PDF tab (MENU-2 item 2, owner): the file's own bytes go through the same folder
    /// flow as a note, so the copy is byte-for-byte the document that is open. Highlights live in a
    /// sidecar, not in the PDF (D14), so they are not part of what is written.
    fn print_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.pdf.as_ref().map(|pane| pane.path.clone()) else {
            return;
        };
        let title = path.stem().to_string();
        let bytes = match self.with_session(|s| s.read_file(&path)) {
            Some(Ok(file)) => file.bytes,
            Some(Err(error)) => {
                let reason = self.failure_text(&error);
                self.log.event("print", &format!("failed: {error:?}"));
                self.status = self.msgf("print.failed", &[("reason", &reason)]);
                cx.notify();
                return;
            }
            None => {
                let reason = "no vault is open".to_string();
                self.log.event("print", &format!("failed: {reason}"));
                self.status = self.msgf("print.failed", &[("reason", &reason)]);
                cx.notify();
                return;
            }
        };
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.msg("print.prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = fileops::chosen_paths(prompt.await, &this, cx) else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, move |this, _window, cx| {
                let outcome = FileSink { dir }.deliver(&bytes, &title);
                match outcome {
                    Ok(path) => {
                        this.log
                            .event("print", &format!("wrote {}", path.display()));
                        this.status =
                            this.msgf("print.saved", &[("path", &path.display().to_string())]);
                    }
                    Err(reason) => {
                        this.log.event("print", &format!("failed: {reason}"));
                        this.status = this.msgf("print.failed", &[("reason", &reason)]);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let _timer = ActionTimer::start(self.log.clone(), "save");
        self.remember_folds(cx);
        // A board is the user's content and saves by the same setting a note does, so the Save
        // button, `ctrl-s`/`cmd-s`, File → Save and the autosave and instant-save timers all arrive
        // here and are sent to the board (ticket §17 C2, Q10).
        if self.tab().view == TabView::Canvas {
            self.save_canvas(cx);
            return;
        }
        if self.tab().view == TabView::Drawio {
            self.save_drawio(cx);
            return;
        }
        if self.tab().view == TabView::MermaidEditor
            && self
                .diagram
                .as_ref()
                .is_some_and(|state| state.doc == DiagramDoc::Mermaid)
        {
            self.diagram_save_mermaid(cx);
            return;
        }
        if self.tab().view == TabView::Excalidraw
            && self
                .diagram
                .as_ref()
                .is_some_and(|state| state.doc == DiagramDoc::Excalidraw)
        {
            self.diagram_save_scene(cx);
            return;
        }
        // A loose file is saved by the window's own buffer, not by a session (D279).
        if self.tab().loose.is_some() {
            self.save_loose_active(cx);
            return;
        }
        let source = self.editor();
        self.push_editor_edits(&source, cx);
        let Some((path, doc)) = self.open_ref().map(|o| (o.path.clone(), o.doc)) else {
            self.log.event("save", "nothing to save: no note is open");
            self.status = self.msg("status.no_note");
            cx.notify();
            return;
        };
        let name = path.file_name().to_string();
        self.log.event(
            "save",
            &format!("{} : dirty {}", path.as_str(), self.is_dirty()),
        );
        let manual = !self.save_is_automatic;
        let wrote = match self.with_session(|s| s.save(doc)) {
            Some(Ok(SaveResult::Saved | SaveResult::Unchanged)) => {
                self.save_failures.remove(path.as_str());
                self.log.event("save", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
                true
            }
            Some(Ok(SaveResult::SavedAfterMerge)) => {
                self.save_failures.remove(path.as_str());
                // The document now holds the merge; every view of it, this one included, shows it.
                self.log.event(
                    "save",
                    &format!("saved {name} after merging a change made on disk"),
                );
                if let Some(view) = self.open_ref().map(|o| o.view) {
                    self.reload_view(view, cx);
                }
                self.status = self.msgf("status.saved", &[("name", &name)]);
                true
            }
            Some(Ok(SaveResult::Conflict)) => {
                self.log
                    .event("save", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", &name)]);
                if self.tab().view == TabView::Base {
                    let reason = "the base file changed on disk".to_string();
                    self.mark_base_save_failed(&path, &reason);
                    self.save_failures.insert(path.as_str().to_string(), reason);
                }
                false
            }
            other => {
                let reason = self.call_failure(&other);
                self.save_failures
                    .insert(path.as_str().to_string(), reason.clone());
                if self.tab().view == TabView::Base {
                    self.mark_base_save_failed(&path, &reason);
                }
                self.log.event(
                    "error",
                    &format!("saving {name}: {:?}", other.map(|r| r.map(|_| ()))),
                );
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                false
            }
        };
        if wrote {
            if self.tab().view == TabView::Base {
                let text = self
                    .with_session(|s| {
                        self.open_ref()
                            .and_then(|o| s.editor(o.doc).map(|e| e.text()))
                    })
                    .flatten()
                    .unwrap_or_default();
                if let Some(state) = self.base.as_mut() {
                    state.mark_saved(&text);
                }
            }
            self.sync_history_after_save(manual, cx);
        }
        if self.graph.is_some() {
            self.refresh_graph(cx);
        }
        cx.notify();
    }

    /// Save the active board (ticket §17 C2, Q10). The board lives on the window while its tab is
    /// shown, so it is taken out, saved and put back exactly as it was found — dirty if the save was
    /// refused or failed, clean if it was written.
    fn save_canvas(&mut self, cx: &mut Context<Self>) {
        // Commit an open card editor first (§2.6): its text is not in the document yet, and a
        // save that stranded it in the editor would write the card's old text. An open edge
        // popover's label commits the same way (C3). An automatic save (the autosave/instant-save
        // timer, marked by `save_is_automatic` in `save_automatic`) must not commit-first: the
        // user asked for no save, the board document as-is is exactly what an automatic save of a
        // note writes while a preedit stands, and the open editor is untouched — it commits on its
        // normal close, as one undo step. Explicit saves (ctrl+s, File → Save) and the
        // window-close path, which reaches the showing board through `save_all_canvas` here with
        // `save_is_automatic` false, keep the commit-first above.
        if !self.save_is_automatic {
            self.canvas_close_card_editor(cx);
            self.canvas_commit_edge_popover(cx);
        }
        let Some(mut state) = self.canvas.take() else {
            self.log
                .event("canvas", "nothing to save: no board is open");
            return;
        };
        let _ = self.save_canvas_state(&mut state, cx);
        self.canvas = Some(state);
    }

    /// Write one board through the session and report what happened, as the note path does.
    ///
    /// A board is the user's content, so it goes through the same session save a note uses and never
    /// through a second, direct write: the file is opened as a session document, its whole text is
    /// replaced in one transaction, `Session::save` writes it, and the document is released again.
    /// The board itself stays on its tab; nothing keeps a session document alive for it.
    ///
    /// The release is `Discard` on purpose: a write that failed must never be retried behind the
    /// window's back by the close path, and the tab's own document is the only copy that matters.
    ///
    /// The one part of the note path that cannot be reused is its conflict answer: the session
    /// resolves a conflict with a three-way *text* merge, which is meaningless for JSON (a merged
    /// board would be a board nobody wrote). So the decision is made first, on the document — see
    /// `CanvasTab::save_plan` — and a board whose file changed on disk is refused, kept dirty and
    /// reported as a conflict, exactly as the status bar reports it for a note. Doing it the
    /// session's way would need a session API that owns a board's fingerprint without owning a note
    /// document; there is none today, so this is the honest reuse rather than a new session path.
    ///
    /// Returns whether the board may be left: `true` when it is clean, has no file, or was written.
    fn save_canvas_state(&mut self, state: &mut CanvasTab, cx: &mut Context<Self>) -> bool {
        let Some(path) = state.path.clone() else {
            // No product path builds a pathless board since C4 (the command creates the file
            // first); this refusal is the defensive arm for a directly-constructed board.
            self.log
                .event("canvas", "not written: the board has no file yet");
            self.status = "This board has no file yet, so it is not saved".to_string();
            cx.notify();
            return false;
        };
        let name = path.file_name().to_string();
        // A `.canvas` opens as a board, but a link to one can still open it as a note. Writing the
        // board through a document a note tab is showing would replace that note's text, so the
        // board waits until the note is closed.
        let open_as_note = self
            .all_tabs()
            .any(|tab| tab.open.as_ref().is_some_and(|open| open.path == path));
        if open_as_note {
            self.log.event(
                "canvas",
                &format!("not written: {name} is open as a note in another tab"),
            );
            self.status = format!("Could not save {name}: it is open as a note");
            cx.notify();
            return false;
        }
        // What the file holds now, read through the session the way opening it did.
        let Some(disk) = self.with_session(|session| session.read_file(&path)) else {
            self.log.event(
                "canvas",
                &format!("not written: no vault is open for {name}"),
            );
            self.status = format!("Could not save {name}: no vault is open");
            cx.notify();
            return false;
        };
        let disk = disk.map_err(|error| format!("{error:?}")).and_then(|file| {
            String::from_utf8(file.bytes).map_err(|error| format!("it is not UTF-8 text ({error})"))
        });
        match state.save_plan(Some(disk)) {
            CanvasSavePlan::NoFile => {
                // Unreachable: the path was checked above. Kept so the decision stays exhaustive.
                self.log
                    .event("canvas", "not written: the board has no file yet");
                cx.notify();
                false
            }
            CanvasSavePlan::Clean => {
                self.log
                    .event("canvas", &format!("{name} has no changes; nothing written"));
                true
            }
            CanvasSavePlan::Conflict(reason) => {
                self.log.event(
                    "canvas",
                    &format!("conflict on {name}: {reason}; nothing written"),
                );
                self.status = self.msgf("status.conflict", &[("name", &name)]);
                cx.notify();
                false
            }
            CanvasSavePlan::Write(text) => self.write_canvas(state, &path, &name, &text, cx),
        }
    }

    /// The write half of `save_canvas_state`: one transaction on the board's session
    /// document, then `Session::save`. Split out so the decision above and the write below are read
    /// one at a time.
    fn write_canvas(
        &mut self,
        state: &mut CanvasTab,
        path: &VaultPath,
        name: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(window_id) = self.window_id else {
            self.log
                .event("canvas", "not written: the window is not in a vault");
            self.status = format!("Could not save {name}: no vault is open");
            cx.notify();
            return false;
        };
        let manual = !self.save_is_automatic;
        self.log.event(
            "canvas",
            &format!("save {} : dirty {}", path.as_str(), state.is_dirty()),
        );
        let outcome =
            self.with_session(|session| -> Result<(SaveResult, String), WorkspaceError> {
                let doc = session.open_document(path)?;
                let view = session.attach_view(window_id, doc)?;
                let len = session
                    .editor(doc)
                    .map(|editor| editor.text().len())
                    .unwrap_or(0);
                let transaction = regolith_markdown_editor_core::Transaction::single(
                    0..len,
                    text,
                    Selection::caret(0),
                    regolith_markdown_editor_core::Origin::Command,
                );
                let result = match session.apply(view, transaction) {
                    Ok(_applied) => session.save(doc),
                    Err(error) => Err(error),
                };
                // What the file now holds, read from the document that wrote it: a clean board is
                // clean against those bytes, so even a merge (which a board should never reach) is
                // tracked.
                let written = session
                    .editor(doc)
                    .map(|editor| editor.text())
                    .unwrap_or_default();
                let _ = session.close_view(view, Some(UnsavedChoice::Discard));
                result.map(|result| (result, written))
            });
        match outcome {
            Some(Ok((
                SaveResult::Saved | SaveResult::Unchanged | SaveResult::SavedAfterMerge,
                written,
            ))) => {
                // The file now holds `written`. In the ordinary case that is exactly the board this
                // tab asked for; parsing it back keeps the dot honest if the session ever wrote
                // something else (a merge), which a board should never reach.
                if written == text {
                    state.mark_saved();
                } else {
                    state.saved_doc = CanvasDoc::parse(&written).ok();
                }
                if state.is_dirty() {
                    self.log.event(
                        "canvas",
                        &format!("{name} was written but does not read back as this board"),
                    );
                }
                self.save_failures.remove(path.as_str());
                self.log.event("canvas", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", name)]);
                self.sync_history_after_save(manual, cx);
                if self.graph.is_some() {
                    self.refresh_graph(cx);
                }
                cx.notify();
                true
            }
            Some(Ok((SaveResult::Conflict, _))) => {
                self.log
                    .event("canvas", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", name)]);
                cx.notify();
                false
            }
            other => {
                let reason = self.call_failure(&other);
                self.save_failures
                    .insert(path.as_str().to_string(), reason.clone());
                self.log.event(
                    "error",
                    &format!("saving {name}: {:?}", other.map(|r| r.map(|(r, _)| r))),
                );
                self.status =
                    self.msgf("status.save_failed", &[("name", name), ("reason", &reason)]);
                cx.notify();
                false
            }
        }
    }

    /// A save just wrote the vault, so the version history can follow it (D284, owner). A manual
    /// save commits at once; an automatic one is coalesced by the session's save throttle. A loose
    /// file is outside every vault, so it has no history.
    fn sync_history_after_save(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.tab().loose.is_some() {
            return;
        }
        match self.with_session(|s| s.sync_history(manual)) {
            Some(Ok(Some(_))) => self.log.event("history", "synced the save into a version"),
            Some(Ok(None)) => {}
            Some(Err(error)) => self
                .log
                .event("history", &format!("sync failed: {error:?}")),
            None => {}
        }
        cx.notify();
    }

    /// The autosave timer's save: the same path, marked so the history can coalesce it.
    fn save_automatic(&mut self, cx: &mut Context<Self>) {
        self.save_is_automatic = true;
        self.save(cx);
        self.save_is_automatic = false;
    }

    /// Save every dirty board in both panes (ticket §17 C2, Q10). A note is saved by the session
    /// when the window closes; a board lives on its tab, so the window writes it before the session
    /// goes. Only the board that is showing is on the window; the rest are on their tabs.
    fn save_all_canvas(&mut self, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Canvas {
            self.save_canvas(cx);
        }
        // `save_tab` finds a tab in the focused pane only, so the panes trade places for the second
        // round. Without that the other pane's boards were skipped and lost (D360).
        for _ in 0..2 {
            let ids: Vec<TabId> = self
                .tabs
                .tabs()
                .iter()
                .filter(|tab| tab.payload.view == TabView::Canvas)
                .map(|tab| tab.id)
                .collect();
            for id in ids {
                let _ = self.save_tab(id, cx);
            }
            if let Some(other) = self.other.as_mut() {
                std::mem::swap(&mut self.tabs, &mut other.tabs);
            }
        }
    }

    /// Save one tab's document when it has unsaved changes. Returns false, with the reason in the status line, when it
    /// cannot be written; the caller then leaves the tab open.
    fn save_tab(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
        // A board keeps its document on the tab, so closing one that is not showing saves it from
        // here (ticket §17 C2, Q10). A board with no file has nothing to write and may close.
        if self
            .tabs
            .get(id)
            .is_some_and(|tab| tab.view == TabView::Canvas)
        {
            let Some(mut state) = self.tabs.get_mut(id).and_then(|tab| tab.canvas.take()) else {
                return true;
            };
            let may_close = if !state.is_dirty() {
                // Nothing to write, so a clean board closes as silently as a clean note.
                true
            } else if state.path.is_none() {
                self.log.event(
                    "canvas",
                    "closed the board with no file: nothing was written",
                );
                true
            } else {
                self.save_canvas_state(&mut state, cx)
            };
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.canvas = Some(state);
            }
            return may_close;
        }
        if self
            .tabs
            .get(id)
            .is_some_and(|tab| tab.view == TabView::Drawio)
        {
            let Some(mut state) = self.tabs.get_mut(id).and_then(|tab| tab.drawio.take()) else {
                return true;
            };
            if state.open_editor.is_some() {
                let _ = state.commit_editor();
            }
            let may_close = if !state.is_dirty() {
                true
            } else if state.inline.is_some() {
                self.save_drawio_state(&mut state, cx)
            } else if state.path.is_none() {
                self.log.event(
                    "drawio",
                    "closed the drawing with no file: nothing was written",
                );
                true
            } else {
                self.save_drawio_state(&mut state, cx)
            };
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.drawio = Some(state);
            }
            return may_close;
        }
        if self.tabs.get(id).is_some_and(|tab| {
            matches!(tab.view, TabView::MermaidEditor | TabView::Excalidraw)
                && tab
                    .diagram
                    .as_ref()
                    .is_some_and(|state| state.inline.is_some())
        }) {
            let Some(mut state) = self.tabs.get_mut(id).and_then(|tab| tab.diagram.take()) else {
                return true;
            };
            if state.doc == DiagramDoc::Excalidraw
                && let Some(editor) = self.excalidraw_editors.get(&id).cloned()
                && let Ok(json) = editor.read(cx).scene_json()
            {
                state.source = json;
            }
            let may_close = if !state.unsaved() {
                true
            } else {
                self.save_inline_diagram_state(&mut state, cx)
            };
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.diagram = Some(state);
            }
            return may_close;
        }
        if self.tabs.get(id).is_some_and(|tab| tab.loose.is_some()) {
            return self.save_loose_tab(id, cx);
        }
        let Some((doc, path)) = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| (o.doc, o.path.clone())))
        else {
            return true;
        };
        if !self
            .with_session(|s| s.document(doc).is_some_and(|d| d.dirty))
            .unwrap_or(false)
        {
            return true;
        }
        match self.with_session(|s| s.save(doc)) {
            Some(Ok(SaveResult::Conflict)) => {
                if crate::basetab::is_base_path(path.as_str()) {
                    self.mark_base_save_failed(&path, "the base file changed on disk");
                }
                let name = path.file_name().to_string();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                false
            }
            Some(Err(error)) => {
                if crate::basetab::is_base_path(path.as_str()) {
                    let reason = self.failure_text(&error);
                    self.mark_base_save_failed(&path, &reason);
                }
                let name = path.file_name().to_string();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                false
            }
            None => {
                if crate::basetab::is_base_path(path.as_str()) {
                    self.mark_base_save_failed(&path, "no vault is open");
                }
                let name = path.file_name().to_string();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                false
            }
            Some(Ok(_)) => {
                if crate::basetab::is_base_path(path.as_str())
                    && let Some(text) = self
                        .with_session(|s| s.editor(doc).map(|e| e.text()))
                        .flatten()
                {
                    self.mark_base_saved_at(&path, &text);
                }
                true
            }
        }
    }

    // ---- rename (REQ-VLT-7, REQ-WIN-8) ----

    /// Start renaming the open note: a bar with a text box for the new path. Enter renames at once when
    /// no link changes; otherwise it shows what will change and Enter again renames.
    fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.open_ref().map(|o| o.path.clone()) else {
            self.status = self.msg("status.no_note");
            cx.notify();
            return;
        };
        self.begin_rename_of(from, window, cx);
    }

    /// The rename bar for any file or folder of the vault (D360).
    fn begin_rename_of(&mut self, from: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        self.log.event("rename", "started the rename bar");
        self.close_tab_prompts();
        let placeholder = self.msg("rename.prompt");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        let name = name_range(
            from.as_str(),
            self.folders.iter().any(|f| f == from.as_str()),
        );
        input.update(cx, |b, cx| {
            b.set_text(from.as_str(), cx);
            // Typing replaces the name and keeps the folder and the extension.
            b.select(name, cx);
        });
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.step_rename(cx),
                TextBoxEvent::Cancel => this.cancel_rename(cx),
                TextBoxEvent::Changed => {
                    // A plan is for one name only.
                    if let Some(state) = this.rename.as_mut() {
                        state.plan = None;
                        state.error = None;
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
        // Focus before the state is stored, and once more on the next frame (D307).
        input.update(cx, |b, cx| b.focus(window, cx));
        self.rename = Some(RenameState {
            input,
            focus_pending: true,
            from,
            plan: None,
            error: None,
            canvas_cards: 0,
            canvas_boards: 0,
        });
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            self.log.event("rename", "cancelled");
            self.note_find_refocus = true;
            cx.notify();
        }
    }

    /// Enter in the rename bar. First press: ask the session for the plan (the links that will change) and show it.
    /// Second press: rename, with every link edit, as one session operation that every window sees (REQ-WIN-8).
    fn step_rename(&mut self, cx: &mut Context<Self>) {
        let Some(mut state) = self.rename.take() else {
            return;
        };
        state.error = None;
        let typed = state.input.read(cx).text(cx);
        let to = match rename_target(
            state.from.as_str(),
            &typed,
            self.folders.iter().any(|f| f == state.from.as_str()),
        ) {
            Ok(to) => to,
            Err(message) => {
                state.error = Some(self.msg(message));
                self.rename = Some(state);
                cx.notify();
                return;
            }
        };
        if to == state.from {
            self.rename = Some(state);
            self.cancel_rename(cx);
            return;
        }
        match state.plan.take() {
            None => {
                let from = state.from.clone();
                match self.with_session(|s| s.plan_rename(&from, &to)) {
                    Some(Ok(plan)) => {
                        // D341: count the canvas cards this rename will rewrite beside the
                        // vault plan (open boards probed, closed boards prepared) — the bar
                        // shows it with the link counts.
                        let (cards, boards) =
                            self.canvas_rename_counts(plan.from.as_str(), plan.to.as_str());
                        state.canvas_cards = cards;
                        state.canvas_boards = boards;
                        // Nothing else changes, so there is nothing to confirm.
                        let go = plan.edits.is_empty() && plan.ambiguous.is_empty() && boards == 0;
                        state.plan = Some(plan);
                        self.rename = Some(state);
                        if go {
                            self.step_rename(cx);
                        }
                        cx.notify();
                        return;
                    }
                    other => state.error = Some(self.rename_failure(other.map(|r| r.map(|_| ())))),
                }
                self.rename = Some(state);
            }
            Some(plan) => {
                // The session refuses to rewrite a note with unsaved changes, so the open note is saved first.
                // Any open note can hold a link to the file, not only the one in front.
                if self.is_dirty() {
                    self.save(cx);
                }
                self.save_other_documents(cx);
                // D341 preflight: a dirty open board the rename touches is saved before the
                // move too — if it cannot be, the rename aborts here with the bar's error,
                // keeping notes and boards all-or-nothing up to the move.
                if !self.flush_rename_canvas_boards(plan.from.as_str(), plan.to.as_str(), cx) {
                    state.error = Some(self.msg("rename.canvas_flush_failed"));
                    self.rename = Some(state);
                    cx.notify();
                    return;
                }
                match self.with_session(|s| s.rename(&plan.from, &plan.to)) {
                    Some(Ok(report)) => {
                        self.log.event(
                            "rename",
                            &format!("{} -> {}", plan.from.as_str(), plan.to.as_str()),
                        );
                        self.sync_tab_paths();
                        self.sync_canvas_tab_paths(&plan.from, &plan.to);
                        self.sync_drawio_tab_paths(&plan.from, &plan.to);
                        self.sync_base_tab_paths(&plan.from, &plan.to);
                        self.rename_in_trails(&plan.from, &plan.to);
                        self.tree
                            .rename_expanded(plan.from.as_str(), plan.to.as_str());
                        // The board's remembered view follows its file (D1): the store
                        // key is the board path, and the rename just moved it. Logged,
                        // not surfaced, on failure — the rename itself already landed.
                        if let Err(reason) = foldstore::rename_canvas_viewport(
                            &self.vault_root,
                            &plan.from,
                            &plan.to,
                        ) {
                            self.log.event(
                                "error",
                                &format!("canvas view not migrated on rename: {reason}"),
                            );
                        }
                        self.refresh_files();
                        // D341: every canvas card pointing at the moved path follows it —
                        // open boards in memory, closed boards beside their files. Failures
                        // here never roll the rename back (it has landed); they are counted
                        // into the status below and logged per board.
                        let (cards, boards, failed) = self.rewrite_canvas_paths_after_rename(
                            plan.from.as_str(),
                            plan.to.as_str(),
                            cx,
                        );
                        let notes = report.edited.len().to_string();
                        let mut status = self.msgf(
                            "rename.done",
                            &[("name", plan.to.as_str()), ("notes", &notes)],
                        );
                        if boards > 0 {
                            status.push_str(&self.msgf(
                                "rename.canvas_done",
                                &[
                                    ("cards", &cards.to_string()),
                                    ("boards", &boards.to_string()),
                                ],
                            ));
                        }
                        if failed > 0 {
                            status.push_str(
                                &self.msgf(
                                    "rename.canvas_failed",
                                    &[("count", &failed.to_string())],
                                ),
                            );
                        }
                        self.status = status;
                        self.note_find_refocus = true;
                    }
                    other => {
                        state.error = Some(self.rename_failure(other.map(|r| r.map(|_| ()))));
                        self.rename = Some(state);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Why a rename did not happen, in words; the log keeps the exact error.
    fn rename_failure(&self, result: Option<Result<(), WorkspaceError>>) -> String {
        let reason = match &result {
            Some(Err(error)) => self.failure_text(error),
            _ => self.msg("status.no_vault_open"),
        };
        self.log.event("error", &format!("rename: {result:?}"));
        self.msgf("rename.failed", &[("reason", &reason)])
    }

    /// Take down the rename, Save as, new-board and link prompts: the tab they were opened on is gone from view.
    fn close_tab_prompts(&mut self) {
        self.rename = None;
        self.save_as = None;
        self.canvas_create = None;
        self.canvas_link_create = None;
        self.folder_create = None;
    }

    /// Every tab shows the path its document has now (a rename moves open documents).
    fn sync_tab_paths(&mut self) {
        let shown: Vec<(ViewId, DocumentId)> = self
            .all_tabs()
            .filter_map(|t| t.open.as_ref().map(|o| (o.view, o.doc)))
            .collect();
        let mut renamed: Vec<(String, String)> = Vec::new();
        for (view, doc) in shown {
            let current = self
                .with_session(|s| s.document(doc).map(|d| d.path))
                .flatten();
            let Some(path) = current else {
                continue;
            };
            let Some(tab) = self.slot_mut(view) else {
                continue;
            };
            let Some(open) = tab.open.as_mut() else {
                continue;
            };
            if open.path != path {
                renamed.push((open.path.as_str().to_string(), path.as_str().to_string()));
            }
            open.path = path;
        }
        for (from, to) in renamed {
            self.sync_inline_target_paths(&from, &to);
        }
    }

    /// A renamed note's open inline diagram editors keep writing to the note's new path.
    fn sync_inline_target_paths(&mut self, from: &str, to: &str) {
        fn update_diagram(state: &mut DiagramState, from: &str, to: &str) {
            if let Some(target) = state.inline.as_mut()
                && target.note_path == from
            {
                target.note_path = to.to_string();
            }
        }
        fn update_drawio(state: &mut crate::drawiotab::DrawioTab, from: &str, to: &str) {
            if let Some(target) = state.inline.as_mut()
                && target.note_path == from
            {
                target.note_path = to.to_string();
            }
        }
        if let Some(state) = self.diagram.as_mut() {
            update_diagram(state, from, to);
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.diagram.as_mut() {
                update_diagram(state, from, to);
            }
            if let Some(state) = tab.payload.drawio.as_mut() {
                update_drawio(state, from, to);
            }
        }
        if let Some(state) = self.drawio.as_mut() {
            update_drawio(state, from, to);
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.diagram.as_mut() {
                    update_diagram(state, from, to);
                }
                if let Some(state) = tab.payload.drawio.as_mut() {
                    update_drawio(state, from, to);
                }
            }
        }
    }

    /// Point every canvas tab showing `from` at `to` (called by `step_rename` after a
    /// successful session rename, beside the store key migration): active board first,
    /// then the stashed ones in both panes. D341: the mapping is the vault rename's own
    /// exact-or-folder-prefix rule (a superset of the old exact-match sync), so a board
    /// under a renamed folder follows too.
    fn sync_canvas_tab_paths(&mut self, from: &VaultPath, to: &VaultPath) {
        fn mapped(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
            let next = if path == from {
                to.clone()
            } else {
                let rest = path
                    .as_str()
                    .strip_prefix(from.as_str())
                    .and_then(|r| r.strip_prefix('/'))?;
                VaultPath::new(&format!("{}/{rest}", to.as_str())).ok()?
            };
            (next != *path).then_some(next)
        }
        if let Some(state) = self.canvas.as_mut()
            && let Some(path) = state.path.as_ref()
            && let Some(next) = mapped(path, from, to)
        {
            state.path = Some(next);
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.canvas.as_mut()
                && let Some(path) = state.path.as_ref()
                && let Some(next) = mapped(path, from, to)
            {
                state.path = Some(next);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.canvas.as_mut()
                    && let Some(path) = state.path.as_ref()
                    && let Some(next) = mapped(path, from, to)
                {
                    state.path = Some(next);
                }
            }
        }
    }

    /// The paths of every open board (active and stashed, both panes): rename rewriting's
    /// open set, so a closed board is never prepared twice and an open one never skipped (D341).
    fn open_canvas_paths(&self) -> std::collections::BTreeSet<VaultPath> {
        let mut paths = std::collections::BTreeSet::new();
        let mut add = |state: &CanvasTab| {
            if let Some(path) = &state.path {
                paths.insert(path.clone());
            }
        };
        if let Some(state) = self.canvas.as_ref() {
            add(state);
        }
        for tab in self.tabs.tabs() {
            if let Some(state) = &tab.payload.canvas {
                add(state);
            }
        }
        if let Some(other) = self.other.as_ref() {
            for tab in other.tabs.tabs() {
                if let Some(state) = &tab.payload.canvas {
                    add(state);
                }
            }
        }
        paths
    }

    /// Prepare the closed boards a rename touches, read through the session (D341): every
    /// `.canvas` file that is not an open board, parsed and probed. Returns the prepared
    /// entries and how many boards were skipped unreadable/unparseable.
    fn prepare_closed_canvas_rewrites(
        &mut self,
        open_paths: &std::collections::BTreeSet<VaultPath>,
        from: &str,
        to: &str,
    ) -> (Vec<PreparedCanvasRewrite>, usize) {
        let files = self.files.clone();
        self.with_session(|session| {
            prepare_canvas_rewrites(&files, open_paths, from, to, |path| {
                session
                    .read_file(path)
                    .ok()
                    .and_then(|file| String::from_utf8(file.bytes).ok())
            })
        })
        .unwrap_or_default()
    }

    /// What the rename bar shows about canvas (D341): cards and boards the rename will
    /// rewrite — open boards probed in memory, closed boards prepared. Advisory counts at
    /// plan time, like the vault plan's own edit count.
    fn canvas_rename_counts(&mut self, from: &str, to: &str) -> (usize, usize) {
        let mut cards = 0;
        let mut boards = 0;
        let mut probe = |state: &CanvasTab| {
            let mut doc = state.doc.clone();
            let n = doc.rewrite_file_paths(from, to);
            if n > 0 {
                cards += n;
                boards += 1;
            }
        };
        if let Some(state) = self.canvas.as_ref() {
            probe(state);
        }
        for tab in self.tabs.tabs() {
            if let Some(state) = &tab.payload.canvas {
                probe(state);
            }
        }
        if let Some(other) = self.other.as_ref() {
            for tab in other.tabs.tabs() {
                if let Some(state) = &tab.payload.canvas {
                    probe(state);
                }
            }
        }
        let open_paths = self.open_canvas_paths();
        let (prepared, _skipped) = self.prepare_closed_canvas_rewrites(&open_paths, from, to);
        cards += prepared.iter().map(|p| p.cards).sum::<usize>();
        boards += prepared.len();
        (cards, boards)
    }

    /// Save-or-abort preflight (D341): every dirty open board the rename would rewrite is
    /// written BEFORE the session move, through the boards' one save path, so notes and
    /// boards stay all-or-nothing up to the move. `false` (the caller aborts with the bar's
    /// error) when any such board cannot be written. Clean boards need no flush: in-memory
    /// equals disk, and the post-move rewrite starts from exactly that.
    fn flush_rename_canvas_boards(&mut self, from: &str, to: &str, cx: &mut Context<Self>) -> bool {
        fn affected(state: &CanvasTab, from: &str, to: &str) -> bool {
            if !state.is_dirty() {
                return false;
            }
            let mut probe = state.doc.clone();
            probe.rewrite_file_paths(from, to) > 0
        }
        if self.canvas.as_ref().is_some_and(|s| affected(s, from, to)) {
            self.save_canvas(cx);
            if self.canvas.as_ref().is_some_and(|s| s.is_dirty()) {
                return false;
            }
        }
        let mut ids: Vec<TabId> = self
            .tabs
            .tabs()
            .iter()
            .filter(|tab| {
                tab.payload
                    .canvas
                    .as_ref()
                    .is_some_and(|state| affected(state, from, to))
            })
            .map(|tab| tab.id)
            .collect();
        for id in ids.drain(..) {
            if !self.save_tab(id, cx) {
                return false;
            }
        }
        let mut other_ids: Vec<TabId> = Vec::new();
        if let Some(other) = self.other.as_ref() {
            other_ids.extend(
                other
                    .tabs
                    .tabs()
                    .iter()
                    .filter(|tab| {
                        tab.payload
                            .canvas
                            .as_ref()
                            .is_some_and(|state| affected(state, from, to))
                    })
                    .map(|tab| tab.id),
            );
        }
        for id in other_ids {
            let taken = self
                .other
                .as_mut()
                .and_then(|other| other.tabs.get_mut(id))
                .and_then(|tab| tab.canvas.take());
            let Some(mut state) = taken else {
                continue;
            };
            let saved = self.save_canvas_state(&mut state, cx);
            if let Some(other) = self.other.as_mut()
                && let Some(tab) = other.tabs.get_mut(id)
            {
                tab.canvas = Some(state);
            }
            if !saved {
                return false;
            }
        }
        true
    }

    /// The post-move canvas rewrite (D341): open boards rewrite in memory (one undo step
    /// each) and save through `save_canvas_state`; closed boards are prepared fresh
    /// (post-move file list and paths) and rewritten through a temp tab on the same save
    /// path. Writes run under `save_is_automatic` so history syncs coalesce to one commit.
    /// Failures after the move never roll back — rewritten boards already point at the new
    /// path, which is correct — they are counted and logged. Returns (cards, boards,
    /// failures) with skipped closed boards counting as failures.
    fn rewrite_canvas_paths_after_rename(
        &mut self,
        from: &str,
        to: &str,
        cx: &mut Context<Self>,
    ) -> (usize, usize, usize) {
        let (mut cards, mut boards, mut failures) = (0, 0, 0);
        self.save_is_automatic = true;
        if let Some(mut state) = self.canvas.take() {
            let n = state.rewrite_file_paths(from, to);
            if n > 0 {
                cards += n;
                boards += 1;
                if !self.save_canvas_state(&mut state, cx) {
                    failures += 1;
                    self.log.event(
                        "error",
                        &format!(
                            "canvas board not rewritten on rename: {}",
                            state.path.as_ref().map(|p| p.as_str()).unwrap_or("?")
                        ),
                    );
                }
            }
            self.canvas = Some(state);
        }
        let mut ids: Vec<TabId> = self
            .tabs
            .tabs()
            .iter()
            .filter(|tab| tab.payload.view == TabView::Canvas)
            .map(|tab| tab.id)
            .collect();
        for id in ids.drain(..) {
            let Some(mut state) = self.tabs.get_mut(id).and_then(|tab| tab.canvas.take()) else {
                continue;
            };
            let n = state.rewrite_file_paths(from, to);
            if n > 0 {
                cards += n;
                boards += 1;
                if !self.save_canvas_state(&mut state, cx) {
                    failures += 1;
                    self.log.event(
                        "error",
                        &format!(
                            "canvas board not rewritten on rename: {}",
                            state.path.as_ref().map(|p| p.as_str()).unwrap_or("?")
                        ),
                    );
                }
            }
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.canvas = Some(state);
            }
        }
        let mut other_ids: Vec<TabId> = Vec::new();
        if let Some(other) = self.other.as_ref() {
            other_ids.extend(
                other
                    .tabs
                    .tabs()
                    .iter()
                    .filter(|tab| tab.payload.view == TabView::Canvas)
                    .map(|tab| tab.id),
            );
        }
        for id in other_ids {
            let taken = self
                .other
                .as_mut()
                .and_then(|other| other.tabs.get_mut(id))
                .and_then(|tab| tab.canvas.take());
            let Some(mut state) = taken else {
                continue;
            };
            let n = state.rewrite_file_paths(from, to);
            if n > 0 {
                cards += n;
                boards += 1;
                if !self.save_canvas_state(&mut state, cx) {
                    failures += 1;
                    self.log.event(
                        "error",
                        &format!(
                            "canvas board not rewritten on rename: {}",
                            state.path.as_ref().map(|p| p.as_str()).unwrap_or("?")
                        ),
                    );
                }
            }
            if let Some(other) = self.other.as_mut()
                && let Some(tab) = other.tabs.get_mut(id)
            {
                tab.canvas = Some(state);
            }
        }
        let open_paths = self.open_canvas_paths();
        let (prepared, skipped) = self.prepare_closed_canvas_rewrites(&open_paths, from, to);
        failures += skipped;
        if skipped > 0 {
            self.log.event(
                "error",
                &format!("canvas boards skipped on rename: {skipped} unreadable"),
            );
        }
        for entry in prepared {
            let mut temp = CanvasTab::new(Some(entry.path.clone()), entry.doc);
            let n = temp.rewrite_file_paths(from, to);
            if n == 0 {
                continue;
            }
            cards += n;
            boards += 1;
            if !self.save_canvas_state(&mut temp, cx) {
                failures += 1;
                self.log.event(
                    "error",
                    &format!(
                        "canvas board not rewritten on rename: {}",
                        entry.path.as_str()
                    ),
                );
            }
        }
        self.save_is_automatic = false;
        (cards, boards, failures)
    }

    /// The rename bar: the path being typed and, under it, what will happen or what went wrong.
    fn rename_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.rename.as_ref()?;
        let p = self.palette;
        let hint = if let Some(error) = &state.error {
            error.clone()
        } else if let Some(plan) = &state.plan {
            let notes: std::collections::BTreeSet<&str> =
                plan.edits.iter().map(|e| e.path.as_str()).collect();
            let mut text = self.msgf(
                "rename.confirm",
                &[
                    ("links", &plan.edits.len().to_string()),
                    ("notes", &notes.len().to_string()),
                ],
            );
            if !plan.ambiguous.is_empty() {
                text.push_str(&self.msgf(
                    "rename.ambiguous",
                    &[("count", &plan.ambiguous.len().to_string())],
                ));
            }
            if state.canvas_boards > 0 {
                text.push_str(&self.msgf(
                    "rename.canvas_boards",
                    &[
                        ("cards", &state.canvas_cards.to_string()),
                        ("boards", &state.canvas_boards.to_string()),
                    ],
                ));
            }
            text
        } else {
            self.msg("rename.hint")
        };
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
                        .child(self.msg("rename.prompt"))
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
                            "rename-go",
                            Content::Label(self.msg("menu.rename")),
                            Variant::Primary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.step_rename(cx)),
                            cx,
                        ))
                        .child(self.button(
                            "rename-cancel",
                            Content::Label(self.msg("action.cancel")),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::default(),
                            act(|this, _window, cx| this.cancel_rename(cx)),
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_color(rgb(if state.error.is_some() {
                            p.error
                        } else {
                            p.muted
                        }))
                        .child(hint),
                ),
        )
    }

    /// What the appearance bar and the Settings summary say. The built-in is one fixed dark theme;
    /// a loaded token file is named instead of pretending the built-in is still active.
    fn appearance_summary(&self) -> String {
        match self.custom_theme.as_ref() {
            Some(theme) => format!(
                "{} · {} · {}",
                self.msg("brand.name"),
                self.msg("appearance.custom"),
                theme.id
            ),
            None => format!(
                "{} · {}",
                self.msg("brand.name"),
                self.msg("appearance.dark")
            ),
        }
    }

    // ---- text-box overlays: search, quick switcher, palette, slash menu (D121, REQ-SRCH, REQ-CMD) ----

    fn overlay_placeholder(&self, kind: OverlayKind) -> String {
        self.msg(match kind {
            OverlayKind::Search => "overlay.search_placeholder",
            OverlayKind::Switch => "overlay.switch_placeholder",
            OverlayKind::Palette => "overlay.palette_placeholder",
            OverlayKind::Slash => "overlay.slash_placeholder",
            OverlayKind::Files(_)
            | OverlayKind::InsertFile(_)
            | OverlayKind::InsertImage
            | OverlayKind::AllFiles
            | OverlayKind::GroupBackground
            | OverlayKind::LocateFile => "overlay.files_placeholder",
        })
    }

    /// Opens (or reopens) an overlay with a fresh box and an empty list (D121).
    fn open_overlay(&mut self, kind: OverlayKind, window: &mut Window, cx: &mut Context<Self>) {
        // A menu left open would stay on top of the box (U11).
        self.close_menu();
        self.file_menu = None;
        self.context_menu = None;
        self.editor().update(cx, |ed, cx| ed.close_menus(cx));
        self.log.event("overlay", &format!("opened {kind:?}"));
        let placeholder = self.overlay_placeholder(kind);
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                this.on_overlay_event(kind, &source, *event, cx);
            },
        )
        .detach();
        self.overlay = Some(OverlayState {
            kind,
            input,
            rows: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            group_background_for: None,
            locate_for: None,
        });
        self.refresh_overlay(cx);
        let input = self.overlay.as_ref().expect("opened").input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            self.log.event("overlay", "closed");
            // The overlay's box held keyboard focus; unmounting it strands the keyboard
            // unless focus is handed back to the editor or the root next frame.
            self.note_find_refocus = true;
        }
        self.overlay = None;
        cx.notify();
    }

    /// The palette's rows: what can run in this tab, each command once with its key, best match
    /// first (U13, U63). A submenu's title is no command, and a row of a submenu says which one.
    fn palette_rows(&self, query: &str, ctx: &AppContext, keymap: &dyn Keymap) -> Vec<OverlayRow> {
        let submenus = Self::submenu_definitions();
        let mut rows: Vec<(u8, OverlayRow)> = Vec::new();
        for row in command_rows(&self.registry.palette("", ctx, keymap)) {
            let OverlayRow::Command {
                id,
                label,
                shortcut,
            } = row
            else {
                continue;
            };
            if submenus.iter().any(|(parent, _)| *parent == id)
                || self.menu_leaf_reason(&id).is_some()
            {
                continue;
            }
            // Only the function menus need their name: `Excalidraw: Export PNG` beside `draw.io: ...`.
            // Dates leaves are short pieces, so the palette names their Dates submenu.
            let date_submenu = submenus.iter().find_map(|(parent, rows)| {
                (*parent == "menu.insert_dates" && rows.iter().any(|(leaf, _)| *leaf == id))
                    .then_some(*parent)
            });
            let label = match Self::palette_menu_prefix(&id)
                .or(date_submenu)
                .map(|title| self.msg(title))
            {
                Some(function) if !label.starts_with(&function) => format!("{function}: {label}"),
                _ => label,
            };
            let Some(rank) = crate::overlays::command_rank(&label, query) else {
                continue;
            };
            let shortcut =
                shortcut.or_else(|| crate::shortcuts::menu_shortcut(&id).map(str::to_string));
            rows.push((
                rank,
                OverlayRow::Command {
                    id,
                    label,
                    shortcut,
                },
            ));
        }
        // Of two commands with one name, keep the one that shows a key.
        rows.sort_by(|(a, x), (b, y)| {
            let has_key = |row: &OverlayRow| {
                matches!(row, OverlayRow::Command { shortcut, .. } if shortcut.is_some())
            };
            (a, x.label().to_lowercase(), !has_key(x)).cmp(&(
                b,
                y.label().to_lowercase(),
                !has_key(y),
            ))
        });
        rows.dedup_by(|(_, later), (_, kept)| later.label().eq_ignore_ascii_case(kept.label()));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// The slash menu: everything that puts a block in the note, in the order of the Insert menu until something
    /// is typed (U48). It listed the four card blocks only.
    fn slash_rows(&self, query: &str, ctx: &AppContext, keymap: &dyn Keymap) -> Vec<OverlayRow> {
        let blocks: Vec<&str> = Self::submenu_definitions()
            .iter()
            .filter(|(parent, _)| {
                matches!(
                    *parent,
                    "menu.insert_headings" | "menu.insert_lists" | "menu.insert_blocks"
                )
            })
            .flat_map(|(_, rows)| rows.iter().map(|(id, _)| *id))
            .chain([
                "format.link",
                "format.wikilink",
                "format.image",
                "format.footnote",
                "format.math",
            ])
            .collect();
        let place = |row: &OverlayRow| match row {
            OverlayRow::Command { id, .. } => blocks.iter().position(|b| b == id),
            _ => None,
        };
        let mut rows = self.palette_rows(query, ctx, keymap);
        rows.retain(|row| place(row).is_some());
        if query.trim().is_empty() {
            rows.sort_by_key(place);
        }
        rows
    }

    /// Recomputes the rows from what is typed. Each source is the one that already owns the model:
    /// the index for search and the switcher, the command registry for the palette and slash menu.
    fn refresh_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.overlay.as_ref() else {
            return;
        };
        let (kind, query) = (state.kind, state.input.read(cx).text(cx));
        let rows = match kind {
            OverlayKind::Search => self
                .with_session(|s| {
                    s.index()
                        .search(&parse_query(&query), &SearchOptions::default())
                })
                .and_then(Result::ok)
                .map(|hits| search_rows(&hits))
                .unwrap_or_default(),
            OverlayKind::Switch => self
                .with_session(|s| s.index().quick_switch(&query, 30))
                .map(|hits| switch_rows(&hits))
                .unwrap_or_default(),
            OverlayKind::Palette | OverlayKind::Slash => {
                let specs: Vec<CommandSpec> =
                    self.registry.commands().into_iter().cloned().collect();
                let keymap = new_keymap(&specs, &[]);
                let ctx = AppContext::with(&["note.open"]);
                if kind == OverlayKind::Slash {
                    self.slash_rows(&query, &ctx, keymap.as_ref())
                } else {
                    self.palette_rows(&query, &ctx, keymap.as_ref())
                }
            }
            OverlayKind::InsertFile("") => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                all_files(&files, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
            OverlayKind::Files(extension) | OverlayKind::InsertFile(extension) => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                files_with_extension(&files, extension, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
            // Insert → Image → Insert existing image: the same decodable rasters the canvas group
            // background picker offers, embedded with `![[path]]` through the InsertFile drain.
            OverlayKind::InsertImage => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                group_background_files(&files, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
            // C4: the same rows from every vault file. The kind rides on the overlay state, and
            // `activate_overlay_row` reads it back to choose the deferred outcome, so the two
            // pickers share this list code and differ only in the filter and the outcome.
            OverlayKind::AllFiles => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                all_files(&files, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
            // C6 groups, slice 1b: the same rows from the vault's decodable images only
            // (`group_background_files`); a choice queues `SetGroupBackground` for the group
            // the overlay state captured, in `activate_overlay_row`.
            OverlayKind::GroupBackground => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                group_background_files(&files, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
            // C6 broken cards (D340): the Locate picker lists every vault file, the C4
            // all-files picker's rows verbatim; a choice queues `LocateCanvasFile` for the
            // card the overlay state captured, in `activate_overlay_row`.
            OverlayKind::LocateFile => {
                let files: Vec<String> =
                    self.files.iter().map(|p| p.as_str().to_string()).collect();
                all_files(&files, &query)
                    .into_iter()
                    .map(|path| OverlayRow::File { path })
                    .collect()
            }
        };
        if let Some(state) = self.overlay.as_mut() {
            state.rows = rows;
            state.selected = 0;
            state.scroll.scroll_to_item(0);
        }
    }

    /// A text box event: typing refreshes, Up and Down walk the rows, Escape closes and Enter chooses.
    fn on_overlay_event(
        &mut self,
        kind: OverlayKind,
        _source: &Entity<TextBox>,
        event: TextBoxEvent,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.as_ref().is_none_or(|o| o.kind != kind) {
            return;
        }
        match event {
            TextBoxEvent::Changed => self.refresh_overlay(cx),
            TextBoxEvent::Previous | TextBoxEvent::Next => {
                let delta = if event == TextBoxEvent::Next { 1 } else { -1 };
                if let Some(state) = self.overlay.as_mut() {
                    let selected = move_selection(state.selected, delta, state.rows.len());
                    state.selected = selected;
                    state.scroll.scroll_to_item(selected);
                }
            }
            TextBoxEvent::Cancel => self.close_overlay(cx),
            TextBoxEvent::Submit => {
                let row = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.rows.get(o.selected).cloned());
                if let Some(row) = row {
                    self.activate_overlay_row(row);
                }
            }
        }
        cx.notify();
    }

    /// What choosing a row does: open a note (and jump to the match), run a command, or insert text.
    fn activate_overlay_row(&mut self, row: OverlayRow) {
        match row {
            OverlayRow::Search { path, range, .. } => {
                if let Ok(path) = VaultPath::new(&path) {
                    self.deferred.push(Deferred::OpenNote(
                        path,
                        (!range.is_empty()).then_some(range.start),
                    ));
                }
            }
            OverlayRow::Switch { path, .. } => {
                if let Ok(path) = VaultPath::new(&path) {
                    self.deferred.push(Deferred::OpenNote(path, None));
                }
            }
            OverlayRow::Command { id, .. } => self.deferred.push(Deferred::Command(id)),
            OverlayRow::File { path } => {
                if let Ok(path) = VaultPath::new(&path) {
                    // C4: the same row opens the file or cards it, by which picker offered it
                    // (read before the overlay is cleared below). The three single-extension
                    // pickers keep their `OpenFile` outcome byte-identically; only the
                    // all-files card picker queues `AddCanvasFile`, and the group-background
                    // picker (slice 1b) queues `SetGroupBackground`.
                    if self
                        .overlay
                        .as_ref()
                        .is_some_and(|overlay| overlay.kind == OverlayKind::AllFiles)
                    {
                        self.deferred.push(Deferred::AddCanvasFile(path));
                    } else if self.overlay.as_ref().is_some_and(|overlay| {
                        matches!(
                            overlay.kind,
                            OverlayKind::InsertFile(_) | OverlayKind::InsertImage
                        )
                    }) {
                        self.deferred.push(Deferred::InsertFile(path));
                    } else if self
                        .overlay
                        .as_ref()
                        .is_some_and(|overlay| overlay.kind == OverlayKind::GroupBackground)
                    {
                        // C6 groups, slice 1b: the background picker cards nothing — it
                        // queues the captured group and the picked image for the drain. A
                        // picker with no captured group (unreachable through its command,
                        // which refuses before opening) chooses nothing and logs why.
                        match self
                            .overlay
                            .as_ref()
                            .and_then(|overlay| overlay.group_background_for.clone())
                        {
                            Some(group) => self
                                .deferred
                                .push(Deferred::SetGroupBackground { group, path }),
                            None => self.log.event(
                                "canvas",
                                "group background set refused: no group is selected",
                            ),
                        }
                    } else if self
                        .overlay
                        .as_ref()
                        .is_some_and(|overlay| overlay.kind == OverlayKind::LocateFile)
                    {
                        // C6 broken cards (D340): the Locate picker cards nothing — it
                        // queues the captured broken card and the picked file for the
                        // drain. A picker with no captured card (unreachable through the
                        // double-click, which verifies before opening) chooses nothing.
                        match self
                            .overlay
                            .as_ref()
                            .and_then(|overlay| overlay.locate_for.clone())
                        {
                            Some(card) => self
                                .deferred
                                .push(Deferred::LocateCanvasFile { card, path }),
                            None => self
                                .log
                                .event("canvas", "card locate refused: no card is selected"),
                        }
                    } else {
                        self.deferred.push(Deferred::OpenFile(path));
                    }
                }
            }
        }
        self.overlay = None;
    }

    /// Runs a command chosen in the palette or the slash menu. The registry lists and filters the
    /// commands; this is the one place where an id becomes window work.
    fn run_palette_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // D220: every command leaves one record with its own duration, so a slow action is named.
        let _timer = ActionTimer::start(self.log.clone(), format!("command {id}"));
        match id {
            "view.search" => self.open_overlay(OverlayKind::Search, window, cx),
            "view.quick_switch" => self.open_overlay(OverlayKind::Switch, window, cx),
            "view.command_palette" => self.open_overlay(OverlayKind::Palette, window, cx),
            "view.slash_menu" => self.open_overlay(OverlayKind::Slash, window, cx),
            "view.settings" => self.open_settings(window, cx),
            "view.formatting" => {
                self.formatting_open = !self.formatting_open;
                cx.notify();
            }
            "file.print" => self.print_note(window, cx),
            "graph.local" => self.run_graph_command(window, cx),
            "format.undo" | "format.redo" | "format.underline" | "format.date" => {
                self.run_format_button(id, cx);
            }
            other => {
                if let Some(action) = Self::menu_action(other) {
                    action(self, window, cx);
                } else {
                    self.run_format_button(other, cx);
                }
            }
        }
    }

    /// Runs one formatting, block or insert command by id: the window's one path for the toolbar,
    /// the palette and the Insert menu's rows (MENU-3). A row that shares a toolbar button's id
    /// carries the button's own command, so the two cannot word or run it differently.
    fn run_format_button(&mut self, id: &str, cx: &mut Context<Self>) {
        // §2.3.2: with a card editor open there is no focus context for a menu or palette undo,
        // so it must not undo the board underneath uncommitted text. Commit the card first (one
        // board undo step), then undo: the undo steps over that commit, and the editor is closed.
        let card_editor_open = self
            .canvas
            .as_ref()
            .is_some_and(|state| state.editing.is_some());
        match id {
            "format.undo" if card_editor_open => {
                self.canvas_close_card_editor(cx);
                self.canvas_undo_redo(false, cx);
            }
            "format.redo" if card_editor_open => {
                self.canvas_close_card_editor(cx);
                self.canvas_undo_redo(true, cx);
            }
            // Ticket §19 Q9: undo and redo on a canvas tab are the board's own history, not the note
            // editor's. The Edit menu's Undo/Redo rows, the toolbar and the palette reach both
            // through this one call, so the board gets the same history a note does; a note is
            // untouched.
            "format.undo" if self.tab().view == TabView::Canvas => self.canvas_undo_redo(false, cx),
            "format.redo" if self.tab().view == TabView::Canvas => self.canvas_undo_redo(true, cx),
            "format.undo" if self.tab().view == TabView::Drawio => self.drawio_undo_redo(false, cx),
            "format.redo" if self.tab().view == TabView::Drawio => self.drawio_undo_redo(true, cx),
            "format.undo" if self.tab().view == TabView::Base => self.base_undo_redo(false, cx),
            "format.redo" if self.tab().view == TabView::Base => self.base_undo_redo(true, cx),
            "format.undo"
                if matches!(
                    self.tab().view,
                    TabView::MermaidEditor | TabView::Excalidraw
                ) =>
            {
                self.diagram_undo_redo(false, cx)
            }
            "format.redo"
                if matches!(
                    self.tab().view,
                    TabView::MermaidEditor | TabView::Excalidraw
                ) =>
            {
                self.diagram_undo_redo(true, cx)
            }
            "format.undo" => {
                let editor = self.editor();
                self.host_undo_redo(&editor, false, cx);
            }
            "format.redo" => {
                let editor = self.editor();
                self.host_undo_redo(&editor, true, cx);
            }
            "format.formula" => {
                self.deferred.push(Deferred::Formula);
                cx.notify();
            }
            "format.underline" => self.format_selection_pair("<u>", "</u>", cx),
            other if crate::contract::insert_picker(other).is_some() => {
                if let Some(kind) = crate::contract::insert_picker(other) {
                    self.deferred
                        .push(Deferred::Overlay(OverlayKind::InsertFile(kind)));
                }
                cx.notify();
            }
            "format.date" => self.insert_date_part(InsertDatePart::Day, cx),
            "insert.image" => {
                self.deferred
                    .push(Deferred::Overlay(OverlayKind::InsertImage));
                cx.notify();
            }
            "insert.new_pdf" => self.insert_new_pdf_embed(cx),
            "insert.new_canvas" => self.insert_new_canvas_embed(cx),
            "insert.date_day" => self.insert_date_part(InsertDatePart::Day, cx),
            "insert.date_month" => self.insert_date_part(InsertDatePart::Month, cx),
            "insert.date_year" => self.insert_date_part(InsertDatePart::Year, cx),
            other => {
                if let Some(command) = crate::contract::format_button_command(other) {
                    self.apply_transform_command(&command, cx);
                } else if let Some(text) = crate::contract::block_insert_text(other) {
                    self.insert_block_text(&text, cx);
                }
            }
        }
    }

    /// Inserts one piece of today's date at the caret in the app's ISO conventions (Day
    /// `YYYY-MM-DD`, Month `YYYY-MM`, Year `YYYY`), using the same clock as `format.date`, and
    /// logs the insertion. Insert → Dates and the date toolbar button share this path.
    pub(super) fn insert_date_part(&mut self, part: InsertDatePart, cx: &mut Context<Self>) {
        if !matches!(self.tab().view, TabView::Note | TabView::Loose) {
            self.log.event("insert", "date ignored: no note is open");
            return;
        }
        if self.editor().read(cx).is_read_only() {
            self.log
                .event("insert", "date ignored: the note is read-only");
            return;
        }
        let now = jiff::Zoned::now().datetime();
        let text = match part {
            InsertDatePart::Day => {
                format!("{:04}-{:02}-{:02}", now.year(), now.month(), now.day())
            }
            InsertDatePart::Month => format!("{:04}-{:02}", now.year(), now.month()),
            InsertDatePart::Year => format!("{:04}", now.year()),
        };
        self.insert_editor_text(&text, cx);
        self.log
            .event("insert", &format!("date {text} at the caret"));
    }

    /// Run a pure `md-transforms` command on the format target's selection (D192; the
    /// note editor, or the floating card editor while one is open — see
    /// `format_target`). Only the bytes the command changes are spliced into the editor
    /// (`replace_range`, queued like any edit), so on a note the session records one
    /// ordinary, undoable edit (REQ-WIN-1). A whole-text `set_text` would clear the edit
    /// queue and leave the view diverged from the session document.
    fn apply_transform_command(
        &mut self,
        command: &regolith_markdown_transforms::Command,
        cx: &mut Context<Self>,
    ) {
        let (editor, is_card) = self.format_target();
        // §4.8: no card open on a canvas tab — never edit the dormant note editor.
        if !is_card && self.tab().view == TabView::Canvas {
            return;
        }
        let changed = editor.update(cx, |editor, cx| {
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let selection = Selection {
                anchor: a.min(len),
                head: b.min(len),
            };
            let text = editor.text().to_string();
            match regolith_markdown_transforms::apply_to_str(command, &text, selection) {
                Ok((next_text, next_selection)) => {
                    if editor.is_read_only() {
                        return false;
                    }
                    match sync::diff_change(&text, &next_text) {
                        Some(change) => {
                            editor.replace_range(change.range, &change.insert, cx);
                            editor.set_selection(next_selection.anchor, next_selection.head, cx);
                            true
                        }
                        None => false,
                    }
                }
                Err(error) => {
                    // A table command outside a table is simply not applicable; leave the note alone.
                    let _ = error;
                    false
                }
            }
        });
        if changed {
            if is_card {
                cx.notify();
            } else {
                self.push_editor_edits(&editor, cx);
                self.refresh_outline(cx);
                self.schedule_autosave(cx);
                cx.notify();
            }
        }
    }

    /// [`Self::insert_editor_text`] for a fenced block, which only is one at the start of a line: with
    /// text before the caret on its line, the block starts on the next.
    fn insert_block_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let (editor, _) = self.format_target();
        let after_text = {
            let ed = editor.read(cx);
            let (a, b) = ed.selection();
            let at = a.min(b).min(ed.text().len());
            let line = &ed.text()[..at];
            !line[line.rfind('\n').map_or(0, |i| i + 1)..]
                .trim()
                .is_empty()
        };
        if after_text {
            self.insert_editor_text(&format!("\n\n{text}"), cx);
        } else {
            self.insert_editor_text(text, cx);
        }
    }

    /// Replaces the format target's selection with `text` and puts the caret after it
    /// (see `format_target`). On a note the session sees one ordinary edit (REQ-WIN-1).
    fn insert_editor_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let (editor, is_card) = self.format_target();
        // §4.8: no card open on a canvas tab — never edit the dormant note editor.
        if !is_card && self.tab().view == TabView::Canvas {
            return;
        }
        let changed = editor.update(cx, |editor, cx| {
            if editor.is_read_only() {
                return false;
            }
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let start = a.min(b).min(len);
            let end = a.max(b).min(len);
            // One queued edit (not `set_text`, which would clear the queue and diverge
            // from the session); `replace_range` parks the caret after the insert.
            editor.replace_range(start..end, text, cx);
            true
        });
        if changed {
            if is_card {
                cx.notify();
            } else {
                self.push_editor_edits(&editor, cx);
                self.refresh_outline(cx);
                self.schedule_autosave(cx);
                cx.notify();
            }
        }
    }

    /// Wraps the format target's selection with different opening and closing text
    /// (underline, item 2; see `format_target`).
    fn format_selection_pair(&mut self, before: &str, after: &str, cx: &mut Context<Self>) {
        let (editor, is_card) = self.format_target();
        // §4.8: no card open on a canvas tab — never edit the dormant note editor.
        if !is_card && self.tab().view == TabView::Canvas {
            return;
        }
        let changed = editor.update(cx, |editor, cx| {
            if editor.is_read_only() {
                return false;
            }
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let start = a.min(b).min(len);
            let end = a.max(b).min(len);
            let selected = editor.text()[start..end].to_string();
            // One queued edit (not `set_text`, which would clear the queue and diverge
            // from the session).
            editor.replace_range(start..end, &format!("{before}{selected}{after}"), cx);
            let caret = start + before.len() + selected.len();
            editor.set_selection(caret, caret, cx);
            true
        });
        if changed {
            if is_card {
                cx.notify();
            } else {
                self.push_editor_edits(&editor, cx);
                self.refresh_outline(cx);
                self.schedule_autosave(cx);
                cx.notify();
            }
        }
    }

    /// The text-box overlays — search, quick switcher, palette, slash menu — drawn above the layout
    /// (D258, OVL-1): a dimming scrim that closes them on click, and a 640 px panel 64 px below the top
    /// row. Nothing under it moves while it is open.
    fn overlay_layer(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.overlay.as_ref()?;
        let p = self.palette;
        let m = self.metrics;
        let query = state.input.read(cx).text(cx);
        // The rows are direct children of what scrolls, so a row can be scrolled to by its number.
        let mut list = div()
            .id("overlay-results")
            .track_scroll(&state.scroll)
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p(px(4.))
            .flex()
            .flex_col();
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("overlay.empty")),
            );
        }
        let plain = |text: String| match text.is_empty() {
            true => Vec::new(),
            false => vec![(text, false)],
        };
        for (i, row) in state.rows.iter().enumerate() {
            // Notes show their title, with the matched characters marked, over their folder; a
            // search hit adds its snippet. A command shows its key on the right.
            let (primary, secondary, hint) = match row {
                OverlayRow::Search {
                    path,
                    snippet,
                    marks,
                    ..
                } => {
                    let (title, folder) = crate::overlays::title_and_folder(path);
                    let mut second = crate::overlays::marked_runs(snippet, marks);
                    if !folder.is_empty() {
                        let join = if second.is_empty() { "" } else { " \u{b7} " };
                        second.insert(0, (format!("{folder}{join}"), false));
                    }
                    (title, second, None)
                }
                OverlayRow::Switch { path } => {
                    let (title, folder) = crate::overlays::title_and_folder(path);
                    (title, plain(folder), None)
                }
                OverlayRow::Command {
                    label, shortcut, ..
                } => (
                    label.clone(),
                    Vec::new(),
                    shortcut.as_deref().map(crate::shortcuts::display_key),
                ),
                OverlayRow::File { path } => {
                    let (title, folder) = crate::overlays::title_and_folder(path);
                    (title, plain(folder), None)
                }
            };
            let marked = crate::overlays::fuzzy_positions(&primary, &query);
            let mut title = div()
                .flex()
                .flex_row()
                .overflow_hidden()
                .whitespace_nowrap();
            let mut run = String::new();
            let mut run_marked = false;
            let flush = |title: Div, run: &mut String, marked: bool| -> Div {
                if run.is_empty() {
                    return title;
                }
                let text = std::mem::take(run);
                title.child(if marked {
                    div()
                        .text_color(rgb(p.link))
                        .font_weight(TypeRole::Row.weight(&self.metrics))
                        .child(text)
                } else {
                    div().child(text)
                })
            };
            for (k, c) in primary.chars().enumerate() {
                let is_marked = marked.contains(&k);
                if is_marked != run_marked {
                    title = flush(title, &mut run, run_marked);
                    run_marked = is_marked;
                }
                run.push(c);
            }
            title = flush(title, &mut run, run_marked);
            let chosen = row.clone();
            let label = row.label().to_string();
            list = list.child(
                self.list_row(
                    ("overlay-row", i),
                    !secondary.is_empty(),
                    i == state.selected,
                    act(move |this, _window, cx| {
                        this.log
                            .event("overlay", &format!("clicked {}", chosen.label()));
                        this.activate_overlay_row(chosen.clone());
                        cx.notify();
                    }),
                    cx,
                )
                .role(Role::ListItem)
                .aria_label(label)
                .aria_selected(i == state.selected)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(title)
                        .children((!secondary.is_empty()).then(|| {
                            div()
                                .flex()
                                .flex_row()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(TypeRole::Caption.size(&m))
                                .text_color(rgb(p.muted))
                                .children(secondary.into_iter().map(|(text, marked)| {
                                    let run = div().flex_none().child(text);
                                    if marked {
                                        run.text_color(rgb(p.link))
                                    } else {
                                        run
                                    }
                                }))
                        })),
                )
                .children(hint.map(|h| {
                    div()
                        .flex_none()
                        .text_size(TypeRole::Caption.size(&m))
                        .text_color(rgb(p.muted))
                        .child(h)
                })),
            );
        }
        let height = f32::from(window.viewport_size().height);
        let panel = div()
            .id("overlay-panel")
            .occlude()
            .capture_any_mouse_down(
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
            )
            .w(px(640. * m.ui_scale))
            .max_w_full()
            .max_h(px(height * 0.6))
            .flex()
            .flex_col()
            .border_1()
            .rounded(m.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface))
            // A click inside the panel must not reach the scrim behind it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(px(36. * m.ui_scale))
                    .flex_none()
                    .px(px(10. * m.ui_scale))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(m.space(2))
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .text_size(TypeRole::Row.size(&m))
                    .child(icon_element("search", p.muted, 16.0 * m.ui_scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            // One line of text high, so that the row centres the text itself.
                            .h(TypeRole::Row.size(&m) * LINE_HEIGHT_RATIO)
                            .child(state.input.clone()),
                    )
                    .child(
                        div()
                            .px(px(5. * m.ui_scale))
                            .border_1()
                            .rounded(m.radius())
                            .border_color(rgb(p.border_subtle))
                            .text_size(TypeRole::Caption.size(&m))
                            .text_color(rgb(p.muted))
                            .child(self.msg("overlay.esc")),
                    ),
            )
            .child(list);
        Some(
            // The dimming layer under the panel is a "scrim": REQ-VIS-6's audit keeps the word
            // for blur effects out of the window code, and there is no blur here.
            self.clickable(
                "overlay-scrim",
                act(|this, _window, cx| {
                    this.log.event("overlay", "overlay closed by the scrim");
                    this.close_overlay(cx);
                }),
                cx,
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(with_alpha(p.background, 0.6))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(32. * m.ui_scale + 64.))
            .child(panel)
            .into_any_element(),
        )
    }

    /// The fixed-height, two-row formatting toolbar and the selection bubble share the same
    /// buttons (REQ-CMD-2, REQ-CMD-3). The bubble shows while text is selected; the toolbar stays
    /// when it is switched on.
    fn formatting_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        use regolith_markdown_editor_core::EditorMode;
        // Modes with their own per-mode controls (PDF, Mermaid, Excalidraw, Base, draw.io, Canvas)
        // always show the bar, including Base source mode; Markdown keeps the note visibility rules.
        let mode = self.toolbar_mode()?;
        let visible = if mode.is_markdown() {
            formatting_bar_visible(
                self.formatting_open,
                matches!(self.tab().view, TabView::Note | TabView::Loose),
                self.editor_mode == EditorMode::Reading,
            )
        } else {
            true
        };
        // The bar's own horizontal padding (scaled), and a pixel so rounding cannot push the last
        // button out.
        let unit = self.metrics.ui_scale;
        let room = f32::from(window.viewport_size().width) - 16.0 * unit - 1.0;
        if !visible {
            // Find/Replace stays usable when the Markdown formatting bar is toggled off or the
            // note is in Reading mode: its row is drawn on its own full-width toolbar.
            if mode.is_markdown() && self.note_find_open_here() {
                return self.note_find_toolbar(cx);
            }
            return None;
        }
        self.formatting_bar_for(&self.editor(), visible, room, false, cx)
    }

    /// The in-note Find/Replace toolbar when the Markdown formatting bar is hidden: the same
    /// chrome as the formatting bar, with only the Find row.
    fn note_find_toolbar(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let row = self.note_find_toolbar_row(cx)?;
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        Some(
            div()
                .id("formatting-bar")
                .role(Role::Toolbar)
                .aria_label(self.msg("note_find.placeholder"))
                .flex_none()
                .flex()
                .flex_col()
                .px(px(8. * unit))
                .py(px(FORMAT_BAR_PADDING_Y * unit))
                .bg(rgb(p.chrome))
                .border_b_1()
                .border_color(rgb(p.border_subtle))
                .child(row),
        )
    }

    /// Which mode's per-mode toolbar section the active tab uses. `None` for tabs whose toolbar did
    /// not become the shared formatting bar (Graph, History, ...).
    fn toolbar_mode(&self) -> Option<ToolbarMode> {
        match self.tab().view {
            TabView::Note | TabView::Loose => Some(ToolbarMode::Markdown),
            TabView::Pdf => Some(ToolbarMode::Pdf),
            TabView::MermaidEditor => Some(ToolbarMode::Mermaid),
            TabView::Excalidraw => Some(ToolbarMode::Excalidraw),
            TabView::Base => Some(ToolbarMode::Base),
            TabView::Drawio => Some(ToolbarMode::Drawio),
            TabView::Canvas => Some(ToolbarMode::Canvas),
            _ => None,
        }
    }

    /// A vertical separator in the wrapped formatting bar: subtle between neighbouring groups and
    /// strong (`muted`, full button height) for the universal/mode divider, both with the same
    /// separator spacing the layout accounts for.
    fn format_bar_divider(&self, strong: bool) -> Div {
        let p = self.palette;
        div()
            .mx(self.metrics.space(2))
            .w(px(1.))
            .h(px(FORMAT_BAR_BUTTON_SIZE * self.metrics.ui_scale))
            .bg(rgb(if strong { p.muted } else { p.border_subtle }))
    }

    /// The formatting row for one editor (Canvas C2 slice 4): `target` supplies the toggle states,
    /// `visible` gates the row and `room` is the width it may take. The note's row (`card` false) is
    /// the fixed-height, two-row wrapped bar: one ordered flow of universal groups (`history`,
    /// `text`), the strong divider and the active mode's groups (Markdown groups on notes, the
    /// dynamic mode groups on PDF, Mermaid, Excalidraw, Base, draw.io and Canvas), wrapped at a balanced
    /// control boundary across both rows with one equal slot per control. While in-note Find/Replace
    /// is open on a Markdown tab, the first wrapped row stays and the Find row replaces the second
    /// wrapped row. The Table group is greyed while the caret is outside a table. The floating card
    /// editor (`window/diagram.rs`) passes its own editor and panel width with `card` true: one line
    /// of small buttons, the Table group only in a table, and the rest in the overflow menu, because
    /// its panel is 400 px wide (unchanged). Every button still dispatches through
    /// `run_format_button`, which retargets via `format_target`: a card click edits the card, a note
    /// click the note.
    fn formatting_bar_for(
        &self,
        target: &Entity<EditorState>,
        visible: bool,
        room: f32,
        card: bool,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if !visible {
            return None;
        }
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let mode = self.toolbar_mode().unwrap_or(ToolbarMode::Markdown);
        let markdown_mode = card || mode.is_markdown();
        let drawio_mode = !card && mode == ToolbarMode::Drawio;
        // TB-5: which buttons are on comes from the caret's line, read only (formatstate.rs).
        let (state, in_table) = {
            let ed = target.read(cx);
            let text = ed.text();
            let caret = ed.cursor().min(text.len());
            let line_start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[caret..].find('\n').map_or(text.len(), |i| caret + i);
            (
                if ed.caret_in_code() {
                    // `**` in a code block is text.
                    crate::formatstate::FormatState::default()
                } else {
                    crate::formatstate::format_state(
                        &text[line_start..line_end],
                        caret - line_start,
                    )
                },
                ed.caret_in_table(),
            )
        };
        let groups: Vec<(&'static str, usize)> = format_groups()
            .iter()
            .filter(|g| !card || (g.id != "insert" && (g.id != "table" || in_table)))
            .map(|g| {
                let count = format_buttons().iter().filter(|b| b.group == g.id).count();
                (g.id, count)
            })
            .collect();
        // D357/D360: an open in-note Find/Replace keeps the first wrapped row and replaces the
        // second wrapped row on the active Markdown note or loose tab; the Find row spans the bar.
        let find_row = if !card && mode.is_markdown() && self.note_find_open_here() {
            self.note_find_toolbar_row(cx)
        } else {
            None
        };
        let mode_groups: Vec<ModeToolbarGroup> = if !card && !mode.is_markdown() {
            match mode {
                ToolbarMode::Pdf => self.pdf_toolbar_groups(cx),
                ToolbarMode::Mermaid | ToolbarMode::Excalidraw => {
                    self.diagram_toolbar_groups(mode, cx)
                }
                ToolbarMode::Base => self.base_toolbar_groups(cx),
                ToolbarMode::Drawio => self.drawio_toolbar_groups(cx),
                ToolbarMode::Canvas => self.canvas_toolbar_groups(cx),
                ToolbarMode::Markdown => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let (flow, universal_count) = if card {
            (Vec::new(), 0)
        } else if mode.is_markdown() {
            let flow: Vec<crate::contract::ToolbarFlowGroup<'static>> =
                crate::contract::format_flow(&groups);
            let universal = flow
                .iter()
                .filter(|g| g.section == crate::contract::ToolbarSection::Universal)
                .count();
            (flow, universal)
        } else {
            let mut flow: Vec<crate::contract::ToolbarFlowGroup<'static>> = Vec::new();
            for &(id, controls) in &groups {
                if crate::contract::FORMAT_UNIVERSAL_GROUPS.contains(&id) {
                    flow.push(crate::contract::ToolbarFlowGroup {
                        id,
                        controls,
                        section: crate::contract::ToolbarSection::Universal,
                    });
                }
            }
            for group in &mode_groups {
                flow.push(crate::contract::ToolbarFlowGroup {
                    id: group.label_key,
                    controls: group.items.len(),
                    section: crate::contract::ToolbarSection::Mode,
                });
            }
            let universal = flow
                .iter()
                .filter(|g| g.section == crate::contract::ToolbarSection::Universal)
                .count();
            (flow, universal)
        };
        let layout: crate::contract::ToolbarLines<'static> = if card {
            let widths: Vec<(&'static str, f32)> = groups
                .iter()
                .enumerate()
                .map(|(k, (id, n))| {
                    let lead = if k == 0 { 0.0 } else { FORMAT_SEPARATOR };
                    let step = CARD_FORMAT_BUTTON_SIZE + FORMAT_GAP;
                    (*id, (*n as f32 * step - FORMAT_GAP + lead) * unit)
                })
                .collect();
            let moved = crate::contract::overflow_groups(&widths, room);
            let mut segments = Vec::new();
            for (group_index, &(id, controls)) in groups.iter().enumerate() {
                if moved.contains(&id) {
                    continue;
                }
                segments.push(crate::contract::ToolbarSegment {
                    group: group_index,
                    id,
                    section: if crate::contract::FORMAT_UNIVERSAL_GROUPS.contains(&id) {
                        crate::contract::ToolbarSection::Universal
                    } else {
                        crate::contract::ToolbarSection::Mode
                    },
                    start: 0,
                    end: controls,
                    divider_before: false,
                    continuation: false,
                });
            }
            let controls = segments.iter().map(|s| s.end - s.start).sum();
            crate::contract::ToolbarLines {
                lines: vec![crate::contract::ToolbarRowLayout {
                    segments,
                    controls,
                    button: CARD_FORMAT_BUTTON_SIZE * unit,
                }],
                moved,
            }
        } else if drawio_mode {
            // The draw.io per-mode section uses compact, label-sized controls instead of the
            // equal-slot fill the Markdown/PDF/Base modes use: the universal icons keep their
            // square slot and each draw.io label button keeps the builder's compact width, and
            // the weighted split balances the two rows by those widths.
            let mut widths: Vec<f32> = Vec::new();
            for group in &flow {
                if group.section == crate::contract::ToolbarSection::Universal {
                    widths.extend(
                        std::iter::repeat_n(FORMAT_BAR_BUTTON_SIZE * unit, group.controls),
                    );
                } else if let Some(spec) = crate::contract::mode_toolbar_groups(ToolbarMode::Drawio)
                    .iter()
                    .find(|spec| spec.label_key == group.id)
                {
                    for &(_, label_key) in spec.controls {
                        widths.push(
                            crate::contract::drawio_button_width(&self.msg(label_key)) * unit,
                        );
                    }
                } else {
                    widths.extend(
                        std::iter::repeat_n(FORMAT_BAR_BUTTON_SIZE * unit, group.controls),
                    );
                }
            }
            crate::contract::drawio_toolbar_lines(&flow, &widths, room, unit)
        } else {
            crate::contract::toolbar_lines(&flow, room, unit)
        };
        {
            let mut logged = self.toolbar_logged.borrow_mut();
            if logged.0 != layout.moved {
                for group in layout.moved.iter().filter(|g| !logged.0.contains(g)) {
                    self.log
                        .event("toolbar", &format!("toolbar overflow {group}"));
                }
                logged.0 = layout.moved.clone();
            }
            if logged.1 != in_table {
                if in_table {
                    self.log.event("toolbar", "toolbar table group ready");
                }
                logged.1 = in_table;
            }
        }
        let bar = div()
            .id("formatting-bar")
            .role(Role::Toolbar)
            .aria_label(self.msg("menu.formatting"))
            .flex_none()
            .flex()
            .flex_col()
            .gap(if card {
                self.metrics.space(1)
            } else {
                px(FORMAT_BAR_GAP * unit)
            })
            .px(px(if card { 8. } else { 8. * unit }))
            .py(px(if card {
                4.
            } else {
                FORMAT_BAR_PADDING_Y * unit
            }))
            .when(card, |b| b.h(px(CARD_FORMAT_BAR_HEIGHT * unit)))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.border_subtle));
        // Non-Markdown mode groups are built once above from the layout's counts and their items
        // are pulled in order across the wrapped rows with iterators; a split group repeats its
        // label on the continuation and keeps every control's id, action and log intact.
        let mut dynamic_groups: Vec<(&'static str, std::vec::IntoIter<AnyElement>)> = mode_groups
            .into_iter()
            .map(|group| (group.label_key, group.items.into_iter()))
            .collect();
        let last_line = layout.lines.len().saturating_sub(1);
        let render_lines = if find_row.is_some() {
            layout.lines.len().min(1)
        } else {
            layout.lines.len()
        };
        let mut rows: Vec<Div> = Vec::new();
        for (k, line) in layout.lines.iter().take(render_lines).enumerate() {
            // What whole pixels leave over goes between the groups; flexing mode groups fill
            // whatever fixed-width universal slots leave.
            let mut row = div()
                .w_full()
                .flex()
                .flex_row()
                .items_end()
                .when(!card, |r| r.min_h(px(FORMAT_BAR_ROW_HEIGHT * unit)))
                .when(!card && !drawio_mode, |r| r.justify_between())
                .when(drawio_mode, |r| {
                    r.justify_start()
                        .flex_wrap()
                        .gap_y(px(FORMAT_GAP * unit))
                });
            for (at, seg) in line.segments.iter().enumerate() {
                if !card && (at > 0 || seg.divider_before) {
                    row = row.child(self.format_bar_divider(seg.divider_before));
                }
                let count = seg.end.saturating_sub(seg.start);
                if card
                    || seg.section == crate::contract::ToolbarSection::Universal
                    || mode.is_markdown()
                {
                    let Some(group) = format_groups().iter().find(|g| g.id == seg.id) else {
                        continue;
                    };
                    let buttons: Vec<AnyElement> = format_buttons()
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.group == group.id)
                        .skip(seg.start)
                        .take(count)
                        .map(|(i, b)| {
                            let off = group.id == "table" && !in_table;
                            let unavailable = if !markdown_mode
                                && seg.section == crate::contract::ToolbarSection::Universal
                            {
                                mode.universal_unavailable_reason(b.id)
                            } else {
                                None
                            };
                            let on = markdown_mode && state.is_on(b.id);
                            let button_width = if drawio_mode {
                                FORMAT_BAR_BUTTON_SIZE * unit
                            } else {
                                line.button
                            };
                            self.format_button(i, b, on, off, unavailable, button_width, card, cx)
                        })
                        .collect();
                    let title = self.msg(group.label_key);
                    row = if card {
                        row.child(self.sized_group(
                            &title,
                            buttons,
                            at > 0,
                            CARD_FORMAT_BUTTON_SIZE,
                            TypeRole::ToolbarLabel,
                        ))
                    } else {
                        row.child(self.format_group(&title, buttons, false, FORMAT_BAR_BUTTON_SIZE))
                    };
                } else if let Some(gi) = seg.group.checked_sub(universal_count)
                    && let Some((label_key, items)) = dynamic_groups.get_mut(gi)
                {
                    let key = *label_key;
                    let items: Vec<AnyElement> = items.by_ref().take(count).collect();
                    let label = self.msg(key);
                    if drawio_mode {
                        row = row.child(self.format_group(
                            &label,
                            items,
                            false,
                            FORMAT_BAR_BUTTON_SIZE,
                        ));
                    } else {
                        let grow = count.max(1) as f32;
                        row = row.child(self.format_group_stretched(&label, items, grow));
                    }
                }
            }
            if k == last_line && !layout.moved.is_empty() {
                row =
                    row.child(div().flex_1())
                        .child(self.format_overflow(&layout.moved, card, cx));
            }
            rows.push(row);
        }
        if let Some(find_row) = find_row {
            rows.push(find_row);
        }
        Some(bar.children(rows))
    }

    /// One formatting button (D256): a toggle with its icon, or B/I/S/U drawn in their own style, `width`
    /// wide. A click logs `formatting <id>` and runs the command; a greyed one (`off`) says what it needs,
    /// and one with no equivalent in the active non-Markdown mode (`unavailable`) is disabled with its
    /// catalog reason.
    #[allow(clippy::too_many_arguments)] // where it is on the row, what it shows, and its state
    fn format_button(
        &self,
        i: usize,
        b: &'static FormatButton,
        on: bool,
        off: bool,
        unavailable: Option<&'static str>,
        width: f32,
        card: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let command = b.id;
        let glyph = icon(b.icon)
            .map(|i| i.glyph.to_string())
            .unwrap_or_default();
        let content = if is_glyph_only(b.icon) {
            Content::Label(glyph)
        } else {
            Content::Icon(b.icon)
        };
        let state = ButtonState::on(on).tip(self.msg(b.label_key));
        let state = if let Some(reason) = unavailable {
            let why = self.msg(reason);
            ButtonState::disabled(true).tip(format!("{} ({why})", self.msg(b.label_key)))
        } else if off {
            let needs = self.msg("format.needs_table");
            ButtonState::disabled(true).tip(format!("{} ({needs})", self.msg(b.label_key)))
        } else {
            state
        };
        let mode = self.toolbar_mode().unwrap_or(ToolbarMode::Markdown);
        let size = if card { Size::Md } else { Size::Format };
        let action = act(move |this, _window, cx| {
            this.log.event("click", &format!("formatting {command}"));
            this.run_format_button(command, cx);
        });
        // In draw.io and Base, the universal section's undo/redo keeps the legacy control id of
        // that mode's old pane button while running the same routed action; the per-mode controls
        // contain no duplicate undo/redo buttons.
        let button = if !card && mode == ToolbarMode::Drawio && b.id == "format.undo" {
            self.button(
                "drawio-undo",
                content.clone(),
                Variant::Toggle,
                size,
                state.clone(),
                action.clone(),
                cx,
            )
        } else if !card && mode == ToolbarMode::Drawio && b.id == "format.redo" {
            self.button(
                "drawio-redo",
                content.clone(),
                Variant::Toggle,
                size,
                state.clone(),
                action.clone(),
                cx,
            )
        } else if !card && mode == ToolbarMode::Base && b.id == "format.undo" {
            self.button(
                "base-undo",
                content.clone(),
                Variant::Toggle,
                size,
                state.clone(),
                action.clone(),
                cx,
            )
        } else if !card && mode == ToolbarMode::Base && b.id == "format.redo" {
            self.button(
                "base-redo",
                content.clone(),
                Variant::Toggle,
                size,
                state.clone(),
                action.clone(),
                cx,
            )
        } else {
            self.button(
                ("format-button", i),
                content,
                Variant::Toggle,
                size,
                state,
                action,
                cx,
            )
        };
        // Bold, italic, strike and underline are letters in their own style.
        let button = button.w(px(width)).px(px(0.)).when(card, |b| {
            b.h(px(CARD_FORMAT_BUTTON_SIZE * self.metrics.ui_scale))
        });
        match b.icon {
            "bold" => button.font_weight(gpui::FontWeight::BOLD),
            "italic" => button.italic(),
            "strike" => button.line_through(),
            "underline" => button.underline(),
            _ => button,
        }
        .into_any_element()
    }

    /// The `»` overflow (D256, TB-4): the groups that did not fit, as menu rows under captions.
    fn format_overflow(&self, moved: &[&'static str], card: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let offset = if card {
            FORMAT_BUTTON_SIZE
        } else {
            FORMAT_BAR_BUTTON_SIZE
        };
        let toggle = self.button(
            "format-overflow",
            Content::Icon("more"),
            Variant::Icon,
            if card { Size::Md } else { Size::Format },
            ButtonState::on(self.format_overflow_open).tip(self.msg("format.overflow")),
            act(|this, _window, cx| {
                this.format_overflow_open = !this.format_overflow_open;
                this.log.event("toolbar", "toolbar overflow menu toggled");
                cx.notify();
            }),
            cx,
        );
        let mut wrap = div().flex().flex_col().items_end().child(toggle);
        if self.format_overflow_open {
            let mut menu = div()
                .id("format-overflow-menu")
                .role(Role::Menu)
                .mt(px(4.))
                .min_w(px(220.))
                .max_h(px(520.))
                .overflow_y_scroll()
                .p(px(4.))
                .flex()
                .flex_col()
                .border_1()
                .rounded(self.metrics.radius())
                .border_color(rgb(p.border_strong))
                .bg(rgb(p.surface));
            for group in format_groups().iter().filter(|g| moved.contains(&g.id)) {
                menu = menu.child(self.menu_caption(&self.msg(group.label_key)));
                for (i, b) in format_buttons()
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.group == group.id)
                {
                    let command = b.id;
                    let row_icon =
                        (!is_glyph_only(b.icon)).then(|| icon_element(b.icon, p.text, 14.0));
                    menu = menu.child(
                        self.menu_row(
                            ("format-overflow-row", i),
                            self.msg(b.label_key),
                            None,
                            false,
                            false,
                            None,
                            act(move |this, _window, cx| {
                                this.format_overflow_open = false;
                                this.log.event("click", &format!("formatting {command}"));
                                this.run_format_button(command, cx);
                            }),
                            cx,
                        )
                        .children(row_icon),
                    );
                }
            }
            wrap = wrap.child(
                gpui::deferred(
                    gpui::anchored()
                        .offset(gpui::point(px(0.), px(offset * self.metrics.ui_scale)))
                        .snap_to_window()
                        // A floating menu takes the pointer: without occlusion a press on a row
                        // also reached the editor or tree under it.
                        .child(
                            div()
                                .occlude()
                                .capture_any_mouse_down(cx.listener(
                                    |this, ev: &MouseDownEvent, _, _| this.note_press(ev),
                                ))
                                .child(menu),
                        ),
                )
                .with_priority(1),
            );
        }
        wrap
    }

    // ---- opening a vault (REQ-WIN-5) ----

    /// Whether this window currently shows the fixture vault or its copy (D357): File's
    /// test-vault row reads Close test vault then, and its press closes instead of opening.
    fn test_vault_is_open(&self) -> bool {
        self.window_id.is_some() && crate::fixture::is_fixture_vault(&self.vault_root)
    }

    /// File → Open test vault, switching to Close test vault while the test vault is open in
    /// this window (owner, D357): the button is the visible GUI ask beside the hidden
    /// `--test-vault` launch flag. The test vault is embedded in the binary
    /// (`crates/app-ui/build.rs`), so this writes a temporary copy under
    /// `<Data>/Cache/test-vaults` anywhere, with no fixture folder beside the launch folder
    /// (owner bug fix, 2026-12-24). Closing goes through [`Self::close_vault`] back to the
    /// picker and deletes the copy.
    fn open_test_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.test_vault_is_open() {
            self.log.event("vault", "test vault closes");
            self.close_vault(window, cx);
            return;
        }
        match crate::fixture::open_builtin_in_state_copy() {
            Ok(copy) => {
                let root = copy.path;
                self.log.event(
                    "vault",
                    &format!("opened a copy of the test vault at {}", root.display()),
                );
                self.log
                    .event("vault", &format!("test vault opens {}", root.display()));
                self.open_vault_at(root, true, window, cx);
            }
            Err(error) => {
                self.log.event(
                    "error",
                    &format!("the built-in test vault could not be copied: {error}"),
                );
                self.status = self.msg("vault.test_vault_missing");
                cx.notify();
            }
        }
    }

    /// Ask for a folder, then open it as a vault in this window or in a new one.
    fn choose_vault(&mut self, here: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = fileops::chosen_paths(picked.await, &this, cx) else {
                return;
            };
            let Some(root) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.open_vault_at(root, here, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Open `root` in a new window (a second-launch style request, so a vault that is already open gets its window
    /// focused instead), or in this window, which then shows that vault (REQ-WIN-5).
    fn open_vault_at(
        &mut self,
        root: PathBuf,
        here: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = match regolith_markdown_vault_core::validate_vault_root(&root) {
            Ok(root) => root,
            Err(error) => {
                self.log
                    .event("error", &format!("the vault root was refused: {error}"));
                self.status = format!("Could not open the vault: {error}");
                release_fixture_copy(&root, &self.ws, &self.log);
                cx.notify();
                return;
            }
        };
        let root = regolith_markdown_vault_core::canonical_path(&root).unwrap_or(root);
        // D266, owner 2026-12-24: the repository's fixture vault is never opened in place. It is
        // copied to `<Data>/Cache/test-vaults`, and that temporary copy is deleted when its last
        // session closes.
        let opened_copy = match crate::fixture::open_path_in_state_copy(&root) {
            Ok(copy) => copy,
            Err(error) => {
                self.log.event(
                    "error",
                    &format!("the repository's test vault could not be copied: {error}"),
                );
                self.status = format!("Could not open the vault: {error}");
                cx.notify();
                return;
            }
        };
        let root = opened_copy.path;
        if !here {
            let request = LaunchRequest {
                vault: Some(root),
                new_window: true,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            };
            let (ws, windows, layouts) =
                (self.ws.clone(), self.windows.clone(), self.layouts.clone());
            let (options, log) = (self.launch.clone(), self.log.clone());
            cx.spawn(async move |_this, cx| {
                cx.update(|app| {
                    handle_launch_request(app, &request, &ws, &windows, &layouts, &options, &log)
                });
            })
            .detach();
            return;
        }
        let Some(window_id) = self.window_id else {
            // D251: the picker's window has no vault yet. Open one the way start-up does and
            // register this window for it, as `open_root_window` does.
            let opened = self
                .ws
                .borrow_mut()
                .open_vault(&root, &session_options(&root));
            match opened {
                Ok(opened) => {
                    if let Some(handle) = window.window_handle().downcast::<RootView>() {
                        self.windows.borrow_mut().insert(opened.window, handle);
                    }
                    self.adopt_session(opened, root, window, cx);
                }
                Err(e) => {
                    self.log
                        .event("error", &format!("the vault did not open: {e:?}"));
                    self.status =
                        self.msgf("vault.switch_failed", &[("reason", &self.failure_text(&e))]);
                    release_fixture_copy(&root, &self.ws, &self.log);
                    cx.notify();
                }
            }
            return;
        };
        if !self.leave_active_tab(cx) {
            release_fixture_copy(&root, &self.ws, &self.log);
            return;
        }
        let old_root = self.vault_root.clone();
        let opened =
            self.ws
                .borrow_mut()
                .open_vault_in_window(window_id, &root, &session_options(&root));
        match opened {
            Ok(opened) => {
                self.adopt_session(opened, root, window, cx);
                release_fixture_copy(&old_root, &self.ws, &self.log);
            }
            Err(e) => {
                self.log
                    .event("error", &format!("the vault did not open: {e:?}"));
                self.status =
                    self.msgf("vault.switch_failed", &[("reason", &self.failure_text(&e))]);
                release_fixture_copy(&root, &self.ws, &self.log);
                cx.notify();
            }
        }
    }

    /// Ask for a folder and initialise it as a new vault, then open it here (item 9).
    fn create_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose a folder for the new vault".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = fileops::chosen_paths(picked.await, &this, cx) else {
                return;
            };
            let Some(root) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| match create_vault_files(&root) {
                Ok(()) => this.open_vault_at(root, true, window, cx),
                Err(e) => {
                    this.log
                        .event("error", &format!("the vault could not be created: {e}"));
                    this.status = format!("Could not create the vault: {e}");
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Flush saves, release this window's session and show an empty state (item 9). The vault's files stay on
    /// disk; choosing Open vault reopens it.
    fn close_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window_id.is_none() {
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return;
        }
        if self.save_and_release(Leaving::Vault, cx) {
            self.show_closed_vault(window, cx);
        }
    }

    /// The window without a vault, once its session is gone (item 9).
    fn show_closed_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.window_id else {
            return;
        };
        let release_error = self.ws.borrow().last_vcs_error().cloned();
        self.log.event("vault", "closed");
        self.layouts.borrow_mut().remove(&id);
        self.window_id = None;
        self.session_id = None;
        self.vault_root = PathBuf::new();
        self.thumbnail_vault_closed();
        self.group_background_vault_closed();
        self.files.clear();
        self.folders.clear();
        // The tree rows are cached by file-list version. Clearing the list without a bump left the
        // empty window drawing the closed vault's files (found by the empty-state capture).
        self.files_version = self.files_version.wrapping_add(1);
        self.tree = FileTreeState {
            sort: self.tree.sort,
            ..FileTreeState::default()
        };
        self.tree_times.clear();
        self.vault_watcher = None;
        // VAULT-3/TB-6 (D251): the window shows the picker. One placeholder tab stays behind the
        // picker because the window's editor accessors need a tab; it is never drawn, focused or
        // saved, and the picker's root wires no editor or tab command.
        self.tabs = TabList::new();
        self.other = None;
        self.closed_views.clear();
        self.tab_messages.reset();
        self.add_tab(window, cx);
        // The picker draws no tree, so rebuild the tree model here: its empty rebuild is the logged
        // proof that none of the closed vault's rows are left (D188 audit).
        let _ = self.cached_tree_rows();
        self.enter_picker(None);
        if let Some(error) = &release_error {
            self.status = format!(
                "Version history was not closed cleanly: {}",
                safety::vcs_reason(error)
            );
        }
        if let Some(error) = &release_error {
            self.log
                .event("error", &format!("Git release failed: {error:?}"));
        }
        cx.notify();
    }

    /// The per-vault services of this window (D191, REQ-BLK-3): the OS file watcher on the vault
    /// folder and the block settings. Called when a vault opens in the window, whether at start or
    /// later from the picker or a switch; the previous vault's watcher is dropped first.
    fn start_vault_services(&mut self) {
        self.recovery_offer_due = true;
        self.vault_watcher = None;
        // D191: watch the vault with the OS instead of re-statting 66k files on a timer.
        // The queue is shared with the watcher callback; the watcher itself lives in the view.
        let changes = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::clone(&changes);
        let watch_root = self.vault_root.clone();
        // D220: the app writes its own log while the window is open. When the log folder is
        // inside the vault (the repository doubles as a vault during development), every
        // line would otherwise come back as a file change and make the window re-list the
        // whole vault and rebuild every tree row: a feedback loop of one full vault walk per
        // keystroke. The app can never be interested in its own log.
        let log_dir = self
            .log
            .path()
            .parent()
            .and_then(|dir| regolith_markdown_vault_core::canonical_path(dir).ok());
        if log_dir
            .as_ref()
            .is_some_and(|dir| dir.starts_with(&self.vault_root))
        {
            self.log.event(
                "vault",
                "the app's own log folder is inside the vault and is not watched",
            );
        }
        match notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            if let Ok(event) = result {
                // inotify also reports opens, closes and reads. Treating those as changes
                // made the index read the file again, which produced another access event —
                // a feedback loop of thousands of events a second. Only real writes matter.
                let (removed, relevant) = match event.kind {
                    notify::EventKind::Remove(_) => (true, true),
                    notify::EventKind::Create(_) | notify::EventKind::Modify(_) => (false, true),
                    _ => (false, false),
                };
                if !relevant {
                    return;
                }
                let mut queue = sink.lock().expect("the file-watch queue");
                for path in event.paths {
                    if log_dir.as_ref().is_some_and(|dir| path.starts_with(dir)) {
                        continue;
                    }
                    let Ok(relative) = path.strip_prefix(&watch_root) else {
                        continue;
                    };
                    let relative = relative.to_string_lossy().replace('\\', "/");
                    // The app's own folder is filtered early because it writes the most events;
                    // `default_ignored` hides every dot path from the index as well.
                    if relative.is_empty()
                        || relative == ".regolith"
                        || relative.starts_with(".regolith/")
                    {
                        continue;
                    }
                    queue.push((relative, removed));
                }
            }
        })
        .and_then(|mut watcher| {
            notify::Watcher::watch(
                &mut watcher,
                &self.vault_root,
                notify::RecursiveMode::Recursive,
            )
            .map(|()| watcher)
        }) {
            Ok(watcher) => {
                self.watch_changes = changes;
                self.vault_watcher = Some(watcher);
                self.log
                    .event("vault", "watching files with OS notifications");
            }
            Err(error) => self.log.event(
                "error",
                &format!("file watch unavailable: {error}; using the safety poll"),
            ),
        }
        // The block settings (REQ-BLK-3, REQ-QRY-7): the vault's settings file and the user's, over the defaults.
        let (timeout, query_limit) = load_block_settings(&self.vault_root, &self.log);
        self.blocks.borrow_mut().configure(timeout, query_limit);
        let (folders, problem) = crate::folders::load(&self.vault_root);
        if let Some(problem) = problem {
            self.log.event(
                "settings",
                &format!("the vault's folder settings are not used: {problem}"),
            );
        }
        self.vault_folders = folders;
        self.folder_inputs.clear();
    }

    /// This window now shows another vault's session: every tab, pane and per-vault state starts again, and the
    /// vault's saved layout for its first window is restored.
    fn adopt_session(
        &mut self,
        opened: OpenedWindow,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.layouts.borrow_mut().remove(&opened.window);
        self.picker = None;
        self.status.clear();
        self.session_id = Some(opened.session);
        self.window_id = Some(opened.window);
        self.vault_root = root;
        self.thumbnail_vault_opened();
        self.group_background_vault_opened();
        self.tabs = TabList::new();
        self.tab_messages.reset();
        self.other = None;
        self.closed_views.clear();
        self.pdf = None;
        self.collapsed.clear();
        self.graph = None;
        self.close_tab_prompts();
        self.prompt = None;
        self.last_layout = None;
        self.event_cursor = self
            .with_session(|s| {
                s.events_after(EventSeq::default())
                    .last()
                    .map(|(seq, _)| *seq)
            })
            .flatten()
            .unwrap_or_default();
        // Vault D8: register the seed with the (possibly new) session, as at window creation.
        if let Some(window_id) = self.window_id {
            let seed = self.event_cursor;
            self.with_session(|s| s.advance_event_cursor(window_id, seed));
        }
        self.report_initial_vcs_refusal();
        self.refresh_files();
        self.log
            .event("vault", &format!("opened, {} files", self.files.len()));
        self.start_vault_services();
        self.add_tab(window, cx);
        let saved = self
            .with_session(|s| {
                s.load_layout()
                    .ok()
                    .flatten()
                    .and_then(|l| l.windows.into_iter().next())
            })
            .flatten();
        if let Some(layout) = saved {
            self.apply_layout(&layout, window, cx);
        }
        self.save_layout_soon(cx);
        self.log.event("vault", "this window shows another vault");
        cx.notify();
    }

    // ---- windows (REQ-WIN-4, REQ-WIN-5, D99) ----

    /// What a new window of this vault is given to start.
    fn shared_for(
        &self,
        window: WindowId,
        session: SessionId,
        restore: Option<WindowLayout>,
    ) -> Shared {
        Shared {
            ws: self.ws.clone(),
            opened: Ok(OpenedWindow {
                session,
                window,
                created_session: false,
            }),
            restore,
            layouts: self.layouts.clone(),
            windows: self.windows.clone(),
        }
    }

    /// A saved layout with one tab showing `path`.
    fn single_note_layout(path: VaultPath) -> WindowLayout {
        let tab = TabLayout {
            path,
            mode: regolith_markdown_editor_core::EditorMode::LivePreview,
            selections: Vec::new(),
            scroll: 0.0,
        };
        panes::to_window_layout(
            &Panes {
                first: regolith_markdown_workspace::PaneLayout {
                    tabs: vec![tab],
                    active: 0,
                },
                second: None,
            },
            None,
        )
    }

    /// Open another window on this vault, showing `path` when one is given (REQ-WIN-5). The window shares the
    /// session: no second index or watcher (REQ-WIN-10).
    fn open_new_window(&mut self, path: Option<VaultPath>, cx: &mut Context<Self>) {
        let Some(session) = self.session_id else {
            return;
        };
        let window_id = match self.ws.borrow_mut().new_window(session) {
            Ok(id) => id,
            Err(e) => {
                self.log
                    .event("error", &format!("a new window did not open: {e:?}"));
                return;
            }
        };
        let shared = self.shared_for(window_id, session, path.map(Self::single_note_layout));
        let (options, log, windows) = (self.launch.clone(), self.log.clone(), self.windows.clone());
        self.log.event("window", "new window on this vault");
        cx.spawn(async move |_this, cx| {
            cx.update(|app| open_root_window(app, options, shared, log, &windows));
        })
        .detach();
    }

    /// Move the active tab to a new window (REQ-WIN-5). The workspace moves the view; the new window opens the note
    /// from a layout of its own, and the moved view is released once that window holds the document.
    fn move_active_tab_to_new_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some((view, path))) = (
            self.session_id,
            self.open_ref().map(|o| (o.view, o.path.clone())),
        ) else {
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let moved = self.ws.borrow_mut().move_tab_to_new_window(view);
        let (new_window, moved_view) = match moved {
            Ok(pair) => pair,
            Err(e) => {
                self.log
                    .event("error", &format!("the tab did not move: {e:?}"));
                return;
            }
        };
        self.drop_active_tab(window, cx);
        let shared = self.shared_for(new_window, session, Some(Self::single_note_layout(path)));
        let (options, log, windows, ws) = (
            self.launch.clone(),
            self.log.clone(),
            self.windows.clone(),
            self.ws.clone(),
        );
        cx.spawn(async move |_this, cx| {
            cx.update(|app| open_root_window(app, options, shared, log, &windows));
            // The new window has its own view of the note by now; the moved one is not shown anywhere.
            // Two statements: a `borrow()` kept alive by an `if let` would make the `borrow_mut` below panic.
            let session_id = ws.borrow().session_of(new_window);
            if let Some(session_id) = session_id {
                let mut workspace = ws.borrow_mut();
                if let Some(s) = workspace.session_mut(session_id) {
                    let _ = s.close_view(moved_view, Some(UnsavedChoice::Save));
                }
            }
        })
        .detach();
        self.log.event("tab", "moved to a new window");
    }

    /// Move the active tab to another open window of this process (REQ-WIN-5), the next one after this.
    fn move_active_tab_to_next_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(me), Some(view)) = (self.window_id, self.open_ref().map(|o| o.view)) else {
            return;
        };
        let mut ids: Vec<WindowId> = self.windows.borrow().keys().copied().collect();
        ids.sort();
        let Some(target) = ids
            .iter()
            .copied()
            .find(|id| *id > me)
            .or_else(|| ids.iter().copied().find(|id| *id != me))
        else {
            self.log.event("tab", "no other window to move the tab to");
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let moved = self.ws.borrow_mut().move_tab_to_window(view, target);
        let new_view = match moved {
            Ok(v) => v,
            Err(e) => {
                self.log
                    .event("error", &format!("the tab did not move: {e:?}"));
                return;
            }
        };
        self.drop_active_tab(window, cx);
        let handle = self.windows.borrow().get(&target).copied();
        if let Some(handle) = handle {
            cx.spawn(async move |_this, cx| {
                cx.update(|app| {
                    let _ = handle.update(app, |root, window, cx| {
                        root.adopt_view(new_view, window, cx);
                        window.activate_window();
                    });
                });
            })
            .detach();
        }
        self.log.event("tab", "moved to another window");
    }

    /// Remove the active tab from this window without releasing its view (it has moved elsewhere). The window keeps
    /// at least one tab.
    fn drop_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_active_tab();
        if let Some(id) = self.tabs.active().map(|t| t.id) {
            self.tabs.take(id);
        }
        if self.tabs.is_empty() {
            self.show_start(window, cx);
        } else {
            self.after_tab_change(window, cx);
        }
    }

    /// Show a view that another window handed over: a new tab on the note, keeping the view and so the document's
    /// history (REQ-WIN-2).
    fn adopt_view(&mut self, view: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        let info = self
            .with_session(|s| {
                let doc = s.document_of(view)?;
                let info = s.document(doc)?;
                Some((doc, info.path, info.version))
            })
            .flatten();
        let Some((doc, path, version)) = info else {
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        self.add_tab(window, cx);
        self.tab_mut().open = Some(OpenNote {
            path,
            doc,
            view,
            map: CrMap::default(),
            version,
        });
        self.reload_view(view, cx);
        self.after_tab_change(window, cx);
    }

    /// The path of a graph node when it is a note.
    fn graph_note_path(&self, id: &str) -> Option<VaultPath> {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            VaultPath::new(id).ok()
        } else {
            None
        }
    }

    // ---- splits (REQ-WIN-5, D99) ----

    /// The button that closes the split, in the tab bar while the column is split.
    fn close_split_button(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        self.other.as_ref()?;
        // SURF-15: an icon button with a tooltip, not a bare text label in the strip.
        Some(self.button(
            "split-close",
            Content::Icon("close"),
            Variant::Icon,
            Size::Sm,
            ButtonState::default().tip(self.msg("pane.close_split")),
            act(|this, window, cx| {
                this.log.event("pane", "clicked close split");
                this.close_split(window, cx)
            }),
            cx,
        ))
    }

    /// Split the centre column and show `path` (the open note when none is given) in the new pane, which takes the
    /// keyboard. With a split already showing, the note opens in the other pane instead. The new pane holds its own
    /// view of the note, so edits in either pane reach the other through the session (REQ-WIN-2).
    fn split_active(
        &mut self,
        direction: SplitDirection,
        path: Option<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.or_else(|| self.open_ref().map(|o| o.path.clone()));
        if self.other.is_some() {
            self.switch_pane(window, cx);
            if let Some(path) = path {
                self.open_note(&path, cx);
            }
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        let id = self.add_tab(window, cx);
        if let Some(path) = &path {
            self.open_note(path, cx);
        }
        self.stash_active_tab();
        let Some(tab) = self.tabs.take(id) else {
            return;
        };
        let mut tabs = TabList::new();
        tabs.adopt(tab.payload);
        self.other = Some(OtherPane {
            tabs,
            direction,
            ratio: 0.5,
            focused_is_second: false,
        });
        self.after_tab_change(window, cx);
        // The new pane takes the keyboard.
        self.switch_pane(window, cx);
        self.log.event("pane", "split");
    }

    /// Give the keyboard to the other pane (REQ-WIN-5). The focused pane's PDF pane and folded outline go back on
    /// its active tab first.
    fn switch_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.other.is_none() {
            return;
        }
        // The pane being left is saved like a tab being left (REQ-ED-3). It stays on screen, so a
        // failure is reported and does not hold the keyboard.
        if self.is_dirty() {
            self.save_automatic(cx);
        }
        self.stash_active_tab();
        if let Some(other) = self.other.as_mut() {
            std::mem::swap(&mut self.tabs, &mut other.tabs);
            other.focused_is_second = !other.focused_is_second;
        }
        self.after_tab_change(window, cx);
    }

    /// Close the split: the other pane's tabs join this pane's, and the tab that was active there stays active.
    fn close_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut other) = self.other.take() else {
            return;
        };
        self.stash_active_tab();
        self.tabs.merge_from(&mut other.tabs);
        self.after_tab_change(window, cx);
        self.log.event("pane", "split closed");
    }

    /// The display name of a tab from its payload alone, for an unfocused pane's strip and body.
    fn tab_payload_name(&self, tab: &NoteTab) -> String {
        let untitled = self.msg("tab.untitled");
        match tab.view {
            TabView::Graph => self.msg("graph.title"),
            TabView::History => {
                let path = tab
                    .history
                    .as_ref()
                    .map(|h| h.path.file_name().to_string())
                    .unwrap_or_default();
                format!("{}: {path}", self.msg("menu.history"))
            }
            TabView::Trash => self.msg("menu.trash"),
            TabView::Tags => self.msg("menu.tags"),
            TabView::Tasks => self.msg("menu.tasks"),
            TabView::Calendar => self.msg("menu.calendar"),
            TabView::Todo => self.msg("menu.todo"),
            TabView::FrontmatterIndex => self.msg("menu.frontmatter_index"),
            TabView::Canvas => tab
                .canvas
                .as_ref()
                .and_then(|c| c.path.as_ref())
                .map(|path| path.stem().to_string())
                .unwrap_or_else(|| self.msg("tab.canvas")),
            TabView::ImageEditor => self.msg("image.editor"),
            TabView::Ocr => self.msg("ocr.title"),
            TabView::CrossVault => self.msg("crossvault.title"),
            TabView::MermaidEditor => crate::diagramtab::diagram_tab_title(
                tab.diagram.as_ref().and_then(|state| state.path.as_deref()),
                &self.msg("diagram.menu_mermaid"),
            ),
            TabView::Excalidraw => self.msg("diagram.menu_excalidraw"),
            TabView::Drawio => {
                let state = if self
                    .tabs
                    .active()
                    .is_some_and(|active| std::ptr::eq(&active.payload, tab))
                {
                    self.drawio.as_ref()
                } else {
                    tab.drawio.as_ref()
                };
                state
                    .and_then(|d| d.path.as_ref())
                    .map(|path| path.stem().to_string())
                    .unwrap_or_else(|| self.msg("diagram.menu_drawio"))
            }
            TabView::Base => self
                .base_of(tab)
                .and_then(|b| b.path.as_ref())
                .map(|path| path.file_name().to_string())
                .unwrap_or_else(|| self.msg("base.untitled")),
            TabView::Templates => self.msg("menu.templates"),
            TabView::Attachment => tab
                .attachment
                .as_ref()
                .map(|a| a.path.file_name().to_string())
                .unwrap_or_else(|| untitled.clone()),
            TabView::Pdf => tab
                .pdf
                .as_ref()
                .map(|d| d.path.file_name().to_string())
                .unwrap_or_else(|| untitled.clone()),
            TabView::Loose => tab
                .loose
                .as_ref()
                .map(|loose| crate::oneoff::title(&loose.path))
                .unwrap_or_else(|| untitled.clone()),
            TabView::Note => tab
                .open
                .as_ref()
                .map(|o| o.path.file_name().to_string())
                .unwrap_or_else(|| untitled.clone()),
            TabView::Start => untitled,
        }
    }

    /// The unfocused pane: its own tab strip, and under it the active tab's note, or the PDF as last drawn. A click on
    /// the pane gives it the keyboard; a click on one of its tabs also shows that tab (REQ-WIN-5).
    fn unfocused_pane(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let other = self.other.as_ref()?;
        let active = other.tabs.active()?;
        let tab = &active.payload;
        let p = self.palette;
        let strip: Vec<AnyElement> = other
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let id = t.id;
                let name = self.tab_payload_name(&t.payload);
                // VIS-4 / SURF-15: the unfocused pane draws the same tab chrome; only the active
                // tab's bar and text say it is not the focused pane.
                self.tab_item(
                    i,
                    "pane-other-tab",
                    name.clone(),
                    name,
                    id == active.id,
                    false,
                    self.tab_dirty(&t.payload),
                    act(move |this, window, cx| {
                        this.log.event("tab", "clicked the other pane tab");
                        this.switch_pane(window, cx);
                        this.switch_tab(id, window, cx);
                    }),
                    None,
                    None,
                    cx,
                )
                // D358: the pane's own mouse-down listener switches panes on press, which
                // re-renders the strips before the tab's click can complete. Keep the press on
                // the tab so its select handler runs on release and the clicked tab is shown.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .into_any_element()
            })
            .collect();
        let untitled_name = self.msg("tab.untitled");
        let body: AnyElement = match &tab.pdf {
            // The pages already drawn, at their logical size. Scrolling and zoom need the pane to be focused.
            Some(pdf) => {
                let scale = window.scale_factor().max(0.1);
                let mut pages: Vec<usize> = pdf.images.keys().copied().collect();
                pages.sort_unstable();
                let mut column = div().flex().flex_col().items_center().gap_2().p(px(8.));
                for index in pages {
                    if let Some(drawn) = pdf.images.get(&index) {
                        column = column.child(
                            img(drawn.image.clone())
                                .w(px(drawn.width as f32 / scale))
                                .h(px(drawn.height as f32 / scale)),
                        );
                    }
                }
                column.into_any_element()
            }
            None if matches!(tab.view, TabView::Note | TabView::Loose) => div()
                .max_w(px(NOTE_WIDTH_PX * self.metrics.ui_scale))
                .mx_auto()
                .px(px(24.))
                .py(px(16.))
                // The note body keeps its own reading size; the chrome around it takes the
                // theme's type scale (D233).
                .text_size(TypeRole::Editor.size(&self.metrics))
                .text_color(rgb(p.text))
                .child(tab.editor.clone())
                .into_any_element(),
            None if tab.view == TabView::CrossVault => match tab.foreign.as_ref() {
                Some(foreign) => div()
                    .max_w(px(NOTE_WIDTH_PX * self.metrics.ui_scale))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_color(rgb(p.muted))
                            .child(foreign.path.display().to_string()),
                    )
                    .child(div().whitespace_normal().child(foreign.text.clone()))
                    .into_any_element(),
                None => div()
                    .p_6()
                    .text_color(rgb(p.muted))
                    .child(self.msg("crossvault.title"))
                    .into_any_element(),
            },
            None if tab.view == TabView::Attachment => {
                let (label, detail) = match tab.attachment.as_ref() {
                    Some(att) => (
                        att.path.file_name().to_string(),
                        att.error
                            .clone()
                            .unwrap_or_else(|| format!("{} bytes", att.bytes.len())),
                    ),
                    None => (untitled_name.clone(), self.msg("tab.untitled")),
                };
                div()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(TypeRole::PageTitle.size(&self.metrics))
                            .child(label),
                    )
                    .child(div().text_color(rgb(p.muted)).child(detail))
                    .into_any_element()
            }
            None => {
                // A non-note surface (graph, canvas, panel, history...) does not have a second
                // editor to draw. Show an honest placeholder instead of a dormant blank editor.
                let label = self.tab_payload_name(tab);
                div()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(TypeRole::PageTitle.size(&self.metrics))
                            .child(label.clone()),
                    )
                    .child(div().text_color(rgb(p.muted)).child(format!(
                        "{label} is open in this pane; click here to focus it"
                    )))
                    .into_any_element()
            }
        };
        Some(
            div()
                .id("pane-other")
                .role(Role::Group)
                .aria_label(self.msg("pane.other"))
                .flex()
                .flex_col()
                .overflow_hidden()
                .min_w(px(0.))
                .min_h(px(0.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.log.event("pane", "clicked the other pane");
                        this.switch_pane(window, cx)
                    }),
                )
                .child(self.tab_strip("pane-other-strip", strip))
                .child(
                    div()
                        .id("note-scroll-other")
                        .track_scroll(&tab.scroll)
                        .flex_1()
                        .overflow_y_scroll()
                        .child(body),
                )
                .into_any_element(),
        )
    }

    /// The centre column: the focused pane alone, or the two panes side by side or one above the other, the first
    /// pane taking its share of the column, with a divider between them that can be dragged (REQ-WIN-5).
    fn note_columns(
        &self,
        window: &Window,
        focused: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(other) = self.other.as_ref() else {
            return focused;
        };
        let Some(unfocused) = self.unfocused_pane(window, cx) else {
            return focused;
        };
        let p = self.palette;
        let ratio = panes::clamp_ratio(other.ratio);
        let vertical = other.direction == SplitDirection::Vertical;
        let focused = div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .min_w(px(0.))
            .min_h(px(0.))
            .child(focused);
        let (first, second) = if other.focused_is_second {
            (unfocused, focused.into_any_element())
        } else {
            (focused.into_any_element(), unfocused)
        };
        let divider = div()
            .id("split-divider")
            .flex_none()
            // D254 (SURF-15): a 1 px subtle line in a 6 px hit area, not a thick bar.
            .flex()
            .justify_center()
            .items_center()
            .cursor(if vertical {
                gpui::CursorStyle::ResizeUpDown
            } else {
                gpui::CursorStyle::ResizeLeftRight
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    let pos = if vertical {
                        f32::from(ev.position.y)
                    } else {
                        f32::from(ev.position.x)
                    };
                    this.log.event("pane", "started a divider drag");
                    this.divider_drag = Some(DividerDrag {
                        start_ratio: ratio,
                        start_pos: pos,
                    });
                    cx.notify();
                }),
            );
        let (first, divider, second) = if vertical {
            (
                div()
                    .w_full()
                    .h(gpui::relative(ratio))
                    .flex()
                    .flex_col()
                    .child(first),
                divider
                    .h(px(6.))
                    .w_full()
                    .child(div().h(px(1.)).w_full().bg(rgb(p.border_subtle))),
                div().w_full().flex_1().flex().flex_col().child(second),
            )
        } else {
            (
                div()
                    .h_full()
                    .w(gpui::relative(ratio))
                    .flex()
                    .flex_col()
                    .child(first),
                divider
                    .w(px(6.))
                    .h_full()
                    .child(div().w(px(1.)).h_full().bg(rgb(p.border_subtle))),
                div().h_full().flex_1().flex().flex_col().child(second),
            )
        };
        let drag_layer = self.divider_drag.map(|_| {
            // The move listener on the row cannot see motion over the note: the editor blocks mouse hit testing to
            // its ancestors. This transparent layer is drawn above it only while the divider is held (D278).
            div()
                .id("split-drag-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor(if vertical {
                    gpui::CursorStyle::ResizeUpDown
                } else {
                    gpui::CursorStyle::ResizeLeftRight
                })
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                    this.drag_divider(ev, vertical, window, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_divider_drag(cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_divider_drag(cx)),
                )
                .into_any_element()
        });
        let mut row = div()
            .flex_1()
            .h_full()
            .flex()
            .relative()
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                this.drag_divider(ev, vertical, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_divider_drag(cx)),
            );
        if vertical {
            row = row.flex_col();
        }
        row.child(first)
            .child(divider)
            .child(second)
            .children(drag_layer)
            .into_any_element()
    }

    /// The width one side pane takes in one frame (D277): its rail when collapsed, otherwise its stored width
    /// clamped to the live window, so a window that shrank never draws a pane wider than its share of it.
    fn panel_px(&self, side: PanelSide, viewport_width: f32) -> f32 {
        match side {
            PanelSide::Files if self.files_collapsed => PANEL_RAIL_PX,
            PanelSide::Outline if self.outline_collapsed => PANEL_RAIL_PX,
            PanelSide::Files => panes::clamp_panel_width(self.files_width, viewport_width),
            PanelSide::Outline => panes::clamp_panel_width(self.outline_width, viewport_width),
        }
    }

    /// What both side panes take from the centre column, rails included: the horizontal split divider divides the
    /// column that is left (D277, replacing the fixed `SIDE_PANELS_PX`).
    fn side_panels_px(&self, viewport_width: f32) -> f32 {
        self.panel_px(PanelSide::Files, viewport_width)
            + self.panel_px(PanelSide::Outline, viewport_width)
    }

    /// A side pane's stored width, even while it is a rail: collapsing never overwrites it.
    fn panel_width(&self, side: PanelSide) -> f32 {
        match side {
            PanelSide::Files => self.files_width,
            PanelSide::Outline => self.outline_width,
        }
    }

    fn set_panel_width(&mut self, side: PanelSide, width: f32) {
        match side {
            PanelSide::Files => self.files_width = width,
            PanelSide::Outline => self.outline_width = width,
        }
    }

    /// A pane's resize handle went down: remember which pane, its width and where the pointer was (D277). A
    /// double-click on the handle puts the pane back to its default width.
    fn start_panel_drag(
        &mut self,
        side: PanelSide,
        ev: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = f32::from(window.viewport_size().width);
        if ev.click_count >= 2 {
            let width = panes::clamp_panel_width(panes::DEFAULT_PANEL_PX, viewport);
            self.set_panel_width(side, width);
            self.log.event(
                "pane",
                &format!(
                    "reset {} pane to {width:.0} px",
                    match side {
                        PanelSide::Files => "files",
                        PanelSide::Outline => "outline",
                    }
                ),
            );
            self.save_layout_soon(cx);
            cx.notify();
            return;
        }
        let width = panes::clamp_panel_width(self.panel_width(side), viewport);
        self.log.event(
            "pane",
            match side {
                PanelSide::Files => "started a files pane drag",
                PanelSide::Outline => "started an outline pane drag",
            },
        );
        self.panel_drag = Some(PanelDrag {
            side,
            start_width: width,
            start_pos: f32::from(ev.position.x),
        });
        cx.notify();
    }

    /// Move one side pane's edge with the pointer while the button is down. The Files pane widens as the pointer
    /// moves right, the Outline pane as it moves left, so both follow the handle under the pointer.
    fn drag_pane_width(&mut self, ev: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.panel_drag else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.end_pane_drag(cx);
            return;
        }
        let viewport = f32::from(window.viewport_size().width);
        let pos = f32::from(ev.position.x);
        let delta = match drag.side {
            PanelSide::Files => pos - drag.start_pos,
            PanelSide::Outline => drag.start_pos - pos,
        };
        let width = panes::panel_width_from_drag(drag.start_width, delta, viewport);
        self.set_panel_width(drag.side, width);
        cx.notify();
    }

    /// A side pane's handle was let go: the new width is part of the layout (D277).
    fn end_pane_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.panel_drag.take() else {
            return;
        };
        let width = self.panel_width(drag.side);
        self.log.event(
            "pane",
            &format!(
                "{} pane {width:.0} px",
                match drag.side {
                    PanelSide::Files => "files",
                    PanelSide::Outline => "outline",
                }
            ),
        );
        self.save_layout_soon(cx);
        cx.notify();
    }

    /// Put one side pane away as a rail. Its stored width and its sidebar tab are kept, so expanding brings the
    /// same pane back (D277).
    fn collapse_pane(&mut self, side: PanelSide, cx: &mut Context<Self>) {
        match side {
            PanelSide::Files => self.files_collapsed = true,
            PanelSide::Outline => self.outline_collapsed = true,
        }
        self.log.event(
            "pane",
            match side {
                PanelSide::Files => "collapse files",
                PanelSide::Outline => "collapse outline",
            },
        );
        self.schedule_layout_save(cx);
        cx.notify();
    }

    /// Bring a collapsed rail back at its stored width.
    fn expand_pane(&mut self, side: PanelSide, cx: &mut Context<Self>) {
        match side {
            PanelSide::Files => self.files_collapsed = false,
            PanelSide::Outline => self.outline_collapsed = false,
        }
        self.log.event(
            "pane",
            match side {
                PanelSide::Files => "expand files",
                PanelSide::Outline => "expand outline",
            },
        );
        self.schedule_layout_save(cx);
        cx.notify();
    }

    /// Move the divider with the pointer while the button is down. A move with the button up ends the drag (the
    /// release happened outside the window).
    fn drag_divider(
        &mut self,
        ev: &MouseMoveEvent,
        vertical: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.divider_drag else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.end_divider_drag(cx);
            return;
        }
        let viewport = window.viewport_size();
        let (pos, total) = if vertical {
            (
                f32::from(ev.position.y),
                f32::from(viewport.height) - SPLIT_CHROME_PX,
            )
        } else {
            // D277: the side panes are no longer a fixed 520 px, so the column the divider divides is measured from
            // the widths of this frame, rails included.
            let width = f32::from(viewport.width);
            (f32::from(ev.position.x), width - self.side_panels_px(width))
        };
        let ratio = panes::ratio_from_drag(drag.start_ratio, pos - drag.start_pos, total);
        if let Some(other) = self.other.as_mut() {
            other.ratio = ratio;
        }
        cx.notify();
    }

    /// The pointer was released: a tab dragged clear of the bar or the window becomes a window of its own.
    fn finish_tab_drag(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.tab_drag.take() else {
            return;
        };
        let viewport = window.viewport_size();
        // D247: the release event carries the pointer's position at the release. Asking the window
        // for its last recorded position could answer with the press point when a slow frame
        // coalesced the moves, turning a real tear-off into a plain click.
        let now = ev.position;
        let start = self.tab_drag_start.take().unwrap_or(now);
        // A click on a tab title ends below the bar too, because the tab strip itself sits below it.
        // Tear off only when the pointer actually moved, never on a plain click (D180 audit).
        let tear = crate::tabs::should_tear_off(
            (f32::from(start.x), f32::from(start.y)),
            (f32::from(now.x), f32::from(now.y)),
            f32::from(viewport.width),
            f32::from(viewport.height),
            TAB_BAR_PX * self.metrics.ui_scale,
            TEAR_OFF_PX,
            8.0,
        );
        if !tear {
            return;
        }
        if self.tabs.active().map(|t| t.id) != Some(id) {
            self.switch_tab(id, window, cx);
        }
        self.log.event("tab", "tear-off drag started");
        self.move_active_tab_to_new_window(window, cx);
    }

    /// The divider was let go: the new share is part of the layout.
    fn end_divider_drag(&mut self, cx: &mut Context<Self>) {
        if self.divider_drag.take().is_some() {
            if let Some(other) = self.other.as_ref() {
                let ratio = panes::clamp_ratio(other.ratio);
                self.log
                    .event("pane", &format!("divider moved to {ratio:.2}"));
            }
            self.save_layout_soon(cx);
            cx.notify();
        }
    }

    /// A pane's tabs as the layout stores them. Tabs with no note are left out; the active index follows.
    fn pane_layout(&self, tabs: &TabList<NoteTab>) -> regolith_markdown_workspace::PaneLayout {
        let active_id = tabs.active().map(|t| t.id);
        let mut out = Vec::new();
        let mut active = 0usize;
        for tab in tabs.tabs() {
            let (path, selections, scroll) = match tab.payload.view {
                TabView::Note | TabView::Base => {
                    let Some(open) = tab.payload.open.as_ref() else {
                        continue;
                    };
                    let selections = self
                        .with_session(|s| s.view_selections(open.view))
                        .unwrap_or_default();
                    (
                        open.path.clone(),
                        selections,
                        f32::from(-tab.payload.scroll.offset().y).max(0.0),
                    )
                }
                TabView::Pdf => {
                    let pane = if Some(tab.id) == active_id {
                        self.pdf.as_ref()
                    } else {
                        tab.payload.pdf.as_ref()
                    };
                    let Some(pane) = pane else { continue };
                    (pane.path.clone(), Vec::new(), 0.0)
                }
                TabView::Attachment => {
                    let att = if Some(tab.id) == active_id {
                        self.attachment.as_ref()
                    } else {
                        tab.payload.attachment.as_ref()
                    };
                    let Some(att) = att else { continue };
                    (att.path.clone(), Vec::new(), 0.0)
                }
                // Graph, Settings, History and Trash are transient views; they are not restored as tabs after a
                // restart (A1).
                TabView::Graph
                | TabView::History
                | TabView::Trash
                | TabView::Tags
                | TabView::Tasks
                | TabView::Calendar
                | TabView::Todo
                | TabView::Templates
                | TabView::FrontmatterIndex
                | TabView::Canvas
                | TabView::ImageEditor
                | TabView::Ocr
                | TabView::CrossVault
                | TabView::Loose
                | TabView::MermaidEditor
                | TabView::Excalidraw
                | TabView::Drawio
                | TabView::Start => continue,
            };
            if Some(tab.id) == active_id {
                active = out.len();
            }
            out.push(TabLayout {
                path,
                mode: self.editor_mode,
                selections,
                scroll,
            });
        }
        regolith_markdown_workspace::PaneLayout { tabs: out, active }
    }

    /// Save the layout without making the window wait for the disk (U62): the file is written and
    /// flushed on another thread, then put in place. Of several asked for close together, the last counts.
    fn save_layout_soon(&mut self, cx: &mut Context<Self>) {
        self.layout_save_seq = self.layout_save_seq.wrapping_add(1);
        let seq = self.layout_save_seq;
        let Some((_, file)) = self.layout_to_save(false) else {
            return;
        };
        let Some((stager, bytes)) = self.with_session(|s| s.stage_layout(&file)).flatten() else {
            // There is no layout file yet to write one beside.
            self.save_layout(false);
            return;
        };
        let written = cx
            .background_executor()
            .spawn(async move { stager.write(bytes) });
        cx.spawn(async move |this, cx| {
            // A failure here is met again, and reported, by the save itself.
            let staged = written.await.ok();
            let _ = this.update(cx, |this, _| {
                if this.layout_save_seq == seq {
                    if let Some(staged) = staged {
                        this.with_session(|s| s.offer_staged(staged));
                    }
                    this.save_layout(false);
                }
            });
        })
        .detach();
    }

    /// Write every window's layout (tabs, active tab, selections, scroll, split) through the session, when this
    /// window's layout changed since it was last written (AC-WIN-5). The other data in the layout file (the folds)
    /// is kept.
    fn save_layout(&mut self, remove_this_window: bool) {
        // An older layout still being written ahead is out of date from now on.
        self.layout_save_seq = self.layout_save_seq.wrapping_add(1);
        let Some((layout, file)) = self.layout_to_save(remove_this_window) else {
            return;
        };
        match self.with_session(|s| s.save_layout(&file)) {
            Some(Err(e)) => self.log.event("error", &format!("layout not saved: {e:?}")),
            _ => self.last_layout = Some(layout),
        }
    }

    /// This window's layout and the file that holds it, or `None` when there is nothing to write.
    fn layout_to_save(&mut self, remove_this_window: bool) -> Option<(WindowLayout, VaultLayout)> {
        let window_id = self.window_id?;
        let (own, other) = match self.other.as_ref() {
            Some(o) => (
                self.pane_layout(&self.tabs),
                Some((o.direction, o.ratio, self.pane_layout(&o.tabs))),
            ),
            None => (self.pane_layout(&self.tabs), None),
        };
        // Physical order: the first pane is the left or top one.
        let panes = match (self.other.as_ref(), other) {
            (Some(o), Some((direction, ratio, theirs))) if o.focused_is_second => Panes {
                first: theirs,
                second: Some((direction, ratio, own)),
            },
            (_, Some((direction, ratio, theirs))) => Panes {
                first: own,
                second: Some((direction, ratio, theirs)),
            },
            _ => Panes {
                first: own,
                second: None,
            },
        };
        let mut layout = panes::to_window_layout(&panes, self.geometry);
        layout.sidebar = Some(self.sidebar_tab.name().to_string());
        layout.files_width = self.files_width;
        layout.files_collapsed = self.files_collapsed;
        layout.outline_width = self.outline_width;
        layout.outline_collapsed = self.outline_collapsed;
        if !remove_this_window && self.last_layout.as_ref() == Some(&layout) {
            return None;
        }
        let session = self.session_id?;
        let all: Vec<WindowLayout> = {
            let mut map = self.layouts.borrow_mut();
            map.insert(window_id, (session, layout.clone()));
            let mine = |map: &std::collections::BTreeMap<WindowId, (SessionId, WindowLayout)>| -> Vec<WindowLayout> {
                map.values().filter(|(s, _)| *s == session).map(|(_, l)| l.clone()).collect()
            };
            let all = mine(&map);
            if remove_this_window && all.len() > 1 {
                map.remove(&window_id);
            }
            all
        };
        // A file that cannot be read is never overwritten.
        match self.with_session(|s| s.load_layout())? {
            Ok(file) => {
                let mut file = file.unwrap_or_default();
                file.windows = all;
                Some((layout, file))
            }
            Err(e) => {
                self.log.event("error", &format!("layout not saved: {e:?}"));
                None
            }
        }
    }

    /// Open one saved tab in a new tab of this window: the note, the selection and the scroll position.
    fn restore_tab(
        &mut self,
        saved: &TabLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::tabs::TabId> {
        self.stash_active_tab();
        let id = self.add_tab(window, cx);
        if saved.path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            // A saved PDF tab is restored as a PDF tab, and the temporary empty tab is dropped (A1).
            self.open_pdf(&saved.path, cx);
            self.tabs.take(id);
            return self.tabs.active().map(|t| t.id).or(Some(id));
        }
        if !saved.path.as_str().to_ascii_lowercase().ends_with(".md") {
            // Other non-note files are attachments and get their own tab (item 4).
            self.open_attachment(&saved.path, window, cx);
            self.tabs.take(id);
            return self.tabs.active().map(|t| t.id).or(Some(id));
        }
        self.open_note(&saved.path, cx);
        let opened = self.open_ref().map(|o| (o.view, o.map.clone()));
        let Some((view, map)) = opened else {
            if self.pdf.is_none() {
                // The file is gone or cannot be shown: no empty tab is left behind for it.
                self.tabs.take(id);
                return None;
            }
            return Some(id);
        };
        if let Some(sel) = saved.selections.first() {
            let (anchor, head) = map.selection_to_editor(sel);
            // The very start is the default, not a chosen place: keep the caret `set_text` parked
            // past the frontmatter (ED-1).
            if (anchor, head) != (0, 0) {
                self.editor()
                    .update(cx, |ed, cx| ed.set_selection(anchor, head, cx));
                self.with_session(|s| s.set_view_selections(view, saved.selections.clone()));
            }
        }
        self.scroll().set_offset(point(px(0.), px(-saved.scroll)));
        Some(id)
    }

    /// Restore a saved window: its panes, tabs, active tabs and split (AC-WIN-5). A note that no longer exists is
    /// skipped. The window's first, empty tab is removed once something was restored.
    fn apply_layout(&mut self, layout: &WindowLayout, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = true;
        self.apply_layout_inner(layout, window, cx);
        self.restoring = false;
        self.save_layout_soon(cx);
    }

    fn apply_layout_inner(
        &mut self,
        layout: &WindowLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = layout
            .sidebar
            .as_deref()
            .and_then(sidebar::SidebarTab::from_name)
        {
            self.sidebar_tab = tab;
        }
        // D277: sanitise a stored width before it becomes live state: a damaged value becomes the default and an
        // out-of-range one is clamped. The live viewport caps it again when it is drawn.
        self.files_width = panes::clamp_panel_width(layout.files_width, 0.0);
        self.files_collapsed = layout.files_collapsed;
        self.outline_width = panes::clamp_panel_width(layout.outline_width, 0.0);
        self.outline_collapsed = layout.outline_collapsed;
        let panes = panes::from_node(&layout.root);
        let initial = self.tabs.tabs().first().map(|t| t.id);
        let mut restored = Vec::new();
        for saved in &panes.first.tabs {
            if let Some(id) = self.restore_tab(saved, window, cx) {
                restored.push(id);
            }
        }
        if restored.is_empty() {
            return;
        }
        if let Some(id) = initial {
            self.tabs.take(id);
        }
        if let Some(id) = restored
            .get(panes.first.active.min(restored.len() - 1))
            .copied()
        {
            self.stash_active_tab();
            self.tabs.activate(id);
        }
        if let Some((direction, ratio, second)) = &panes.second {
            let mut tabs = TabList::new();
            let mut ids = Vec::new();
            for saved in &second.tabs {
                if let Some(id) = self.restore_tab(saved, window, cx) {
                    self.stash_active_tab();
                    if let Some(tab) = self.tabs.take(id) {
                        ids.push(tabs.adopt(tab.payload));
                    }
                }
            }
            if let Some(id) = ids
                .get(second.active.min(ids.len().saturating_sub(1)))
                .copied()
            {
                tabs.activate(id);
            }
            if !ids.is_empty() {
                self.other = Some(OtherPane {
                    tabs,
                    direction: *direction,
                    ratio: *ratio,
                    focused_is_second: false,
                });
            }
            if let Some(id) = restored
                .get(panes.first.active.min(restored.len() - 1))
                .copied()
            {
                self.tabs.activate(id);
            }
        }
        if let Some(mode) = panes.first.tabs.get(panes.first.active).map(|t| t.mode) {
            self.apply_editor_mode(mode, cx);
        }
        self.after_tab_change(window, cx);
    }

    /// The bar shown while the active tab's document is in conflict with the file on disk (REQ-VLT-5): keep the text
    /// here, take the file on disk, or keep both by saving this text as a copy.
    fn conflict_bar(&mut self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let doc = self.open_ref().map(|o| o.doc)?;
        let in_conflict = self.with_session(|s| s.conflict(doc).is_some())?;
        if !in_conflict {
            return None;
        }
        let p = self.palette;
        let name = self
            .open_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let message = self.msgf("conflict.message", &[("name", &name)]);
        let button = |this: &Self,
                      id: &'static str,
                      label: String,
                      choice: ConflictChoice,
                      cx: &mut Context<Self>| {
            this.button(
                id,
                Content::Label(label),
                Variant::Secondary,
                Size::Md,
                ButtonState::default(),
                act(move |this, _window, cx| this.resolve_conflict(choice.clone(), cx)),
                cx,
            )
        };
        let copy_path = self.open_ref().and_then(|o| {
            let stem = o
                .path
                .as_str()
                .strip_suffix(".md")
                .unwrap_or(o.path.as_str());
            VaultPath::new(&format!("{stem} (my copy).md")).ok()
        });
        let differences = self.conflict_changes(doc);
        let shown = differences.is_some();
        let mut buttons = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(self.metrics.space(1))
            .child(button(
                self,
                "conflict-mine",
                self.msg("conflict.keep_mine"),
                ConflictChoice::Overwrite,
                cx,
            ))
            .child(button(
                self,
                "conflict-theirs",
                self.msg("conflict.take_theirs"),
                ConflictChoice::Reload,
                cx,
            ));
        if let Some(copy) = copy_path {
            buttons = buttons.child(button(
                self,
                "conflict-copy",
                self.msg("conflict.save_copy"),
                ConflictChoice::SaveCopy(copy),
                cx,
            ));
        }
        buttons = buttons.child(self.button(
            "conflict-changes",
            Content::Label(self.msg("conflict.changes")),
            Variant::Toggle,
            Size::Md,
            ButtonState::on(shown),
            act(move |this, _window, cx| {
                this.conflict_shown = (!shown).then_some((doc, None));
                this.log.event(
                    "conflict",
                    if shown {
                        "hiding the differences"
                    } else {
                        "showing the differences"
                    },
                );
                cx.notify();
            }),
            cx,
        ));
        let bar = div()
            .id("conflict-bar")
            .role(Role::Alert)
            .aria_label(message.clone())
            .flex_none()
            .flex()
            .flex_col()
            .gap(self.metrics.space(1))
            .px(self.metrics.space(2))
            .py(self.metrics.space(1))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .text_size(TypeRole::Row.size(&self.metrics))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(1))
                    .text_color(rgb(p.error))
                    .child(icon_element(
                        "warning",
                        p.error,
                        16. * self.metrics.ui_scale,
                    ))
                    .child(div().flex_1().min_w(px(0.)).child(message)),
            )
            .child(buttons)
            .children(differences.map(|rows| {
                div()
                    .id("conflict-differences")
                    .max_h(px(240. * self.metrics.ui_scale))
                    .overflow_y_scroll()
                    .child(self.comparison(&rows, "conflict.changes_key"))
            }));
        Some(bar)
    }

    /// The lines that differ between the text here and the file, while they are shown; worked out again only
    /// when the text here has changed.
    fn conflict_changes(
        &mut self,
        doc: regolith_markdown_workspace::DocumentId,
    ) -> Option<Rc<Vec<regolith_markdown_workspace::CompareRow>>> {
        let (shown, known) = self.conflict_shown.clone()?;
        if shown != doc {
            return None;
        }
        let known_version = known.as_ref().map(|(version, _)| *version);
        let fresh = self
            .with_session(|s| {
                let editor = s.editor(doc)?;
                let version = editor.version();
                if known_version == Some(version) {
                    return None;
                }
                let theirs = s.conflict(doc)?.theirs;
                let rows = regolith_markdown_workspace::compare_lines(&editor.text(), &theirs, 2);
                Some((version, Rc::new(rows)))
            })
            .flatten();
        if fresh.is_some() {
            self.conflict_shown = Some((doc, fresh));
        }
        self.conflict_shown
            .as_ref()
            .and_then(|(_, rows)| rows.as_ref())
            .map(|(_, rows)| rows.clone())
    }

    /// Carry out the user's choice for the active tab's document, then show the text the document now has.
    fn resolve_conflict(&mut self, choice: ConflictChoice, cx: &mut Context<Self>) {
        let Some((doc, view)) = self.open_ref().map(|o| (o.doc, o.view)) else {
            return;
        };
        let choice_text = format!("{choice:?}");
        self.conflict_shown = None;
        match self.with_session(|s| s.resolve_conflict(doc, choice)) {
            Some(Ok(())) => {
                self.log
                    .event("conflict", &format!("resolved with {choice_text}"));
                self.status = "Conflict resolved".to_string();
                self.reload_view(view, cx);
            }
            other => {
                let reason = self.call_failure(&other);
                self.log.event(
                    "error",
                    &format!("conflict not resolved: {:?}", other.map(|r| r.map(|_| ()))),
                );
                self.status = format!("Could not resolve the conflict: {reason}");
            }
        }
        cx.notify();
    }

    /// Detach a view that no tab shows. Its document is released when it was the last view (saved first).
    fn release_view(&mut self, view: ViewId) {
        self.with_session(|s| s.close_view(view, Some(UnsavedChoice::Save)));
    }

    /// The note policy for a clicked web/file link (D336/D172), shared by the tab
    /// editors' `OpenLink` subscription and a canvas face press: `crossvault::link_action`
    /// classifies the target — an allowlisted web or mail address goes to the OS opener
    /// through `open_external_url` (Regolith itself still connects to nothing), a local
    /// file path opens normally (inside this vault, or read-only outside it), and anything
    /// else is refused in the status line without its address reaching any log.
    fn follow_link_url(&mut self, url: &str, cx: &mut Context<Self>) {
        match crossvault::link_action(url) {
            crossvault::LinkAction::External => self.open_external_url(url, cx),
            crossvault::LinkAction::FileLink => self.follow_file_link(url, cx),
            crossvault::LinkAction::Refused(_) => {
                self.status = format!("Link not opened: unsupported address: {url}");
                self.log
                    .event("link", "refused an unsupported link address");
                cx.notify();
            }
        }
    }

    /// A clicked tag shows its notes in the Tags panel; the panel needs the window, so it waits for
    /// the next frame.
    fn follow_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        self.log.event("link", &format!("tag #{tag}"));
        self.deferred.push(Deferred::OpenTag(tag));
        cx.notify();
    }

    /// Open the note a link names, at the heading or block it names when it names one.
    fn open_link_target(&mut self, path: VaultPath, anchor: Option<&str>, cx: &mut Context<Self>) {
        match anchor {
            Some(anchor) => {
                self.deferred
                    .push(Deferred::OpenAnchor(path, anchor.to_string()));
                cx.notify();
            }
            None => self.open_note(&path, cx),
        }
    }

    fn open_anchor(
        &mut self,
        path: &VaultPath,
        anchor: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_note_path(path.as_str()) {
            return self.click_file(path.as_str(), window, cx);
        }
        if self.open_ref().is_none_or(|open| open.path != *path) {
            self.open_note(path, cx);
        } else if let Some(place) = self.place(cx) {
            // A jump inside the note is a place to come back to as well.
            self.tab_mut().trail.leave(place);
        }
        if self.tab().view != TabView::Note || self.open_ref().is_none_or(|o| o.path != *path) {
            return;
        }
        let place = anchor_offset(self.editor().read(cx).text(), anchor);
        match place {
            Some(offset) => {
                self.log
                    .event("link", &format!("jumped to #{anchor} in {}", path.as_str()));
                self.jump_after_open(offset, window, cx);
            }
            None => {
                self.log
                    .event("link", &format!("no #{anchor} in {}", path.as_str()));
                self.status = self.msgf(
                    "status.no_anchor",
                    &[
                        ("anchor", anchor.trim_start_matches('^')),
                        ("name", path.file_name()),
                    ],
                );
                cx.notify();
            }
        }
    }

    fn follow_wiki_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let (page, anchor) = split_anchor(target);
        // Vault-wide by name (owner ruling, interactive faces): the source is the open
        // note, else the board's own file — never the first vault file, whose folder
        // distance must not decide where a card's link lands. With neither (an unsaved
        // board and no note open), a bare name matches only when exactly one vault file
        // carries it.
        let from = link_resolution_base(
            self.open_ref().map(|o| &o.path),
            self.canvas.as_ref().and_then(|state| state.path.as_ref()),
        );
        let Some(from) = from else {
            return match vault_wide_name_match(&self.files, page) {
                Some(path) => self.open_link_target(path, anchor, cx),
                None => {
                    self.status = self.msgf("status.unresolved_link", &[("target", target)]);
                    self.log.event(
                        "link",
                        &format!("no unique vault file named {target} for a wiki-link"),
                    );
                    cx.notify();
                }
            };
        };
        let resolved = self.with_session(|s| s.resolve_link(&from, target));
        match resolved {
            Some(Resolution::Resolved(path)) => self.open_link_target(path, anchor, cx),
            Some(Resolution::Unresolved)
                if crossvault::resolve_file_link(&self.vault_root.join(from.as_str()), target)
                    .is_none() =>
            {
                self.create_linked_note(&from, target, cx);
            }
            _ => self.follow_file_link(target, cx),
        }
    }

    /// Follow an ordinary link to a Markdown file (D172). A file inside this vault opens as a normal note;
    /// one outside it opens as a read-only linked note. Nothing is written in either case.
    fn follow_file_link(&mut self, target: &str, cx: &mut Context<Self>) {
        // Same base ruling as `follow_wiki_link`: the open note, else the board file,
        // never the first vault file. A relative file link with no base at all (an
        // unsaved board) is unresolved rather than anchored to an arbitrary note.
        let from = link_resolution_base(
            self.open_ref().map(|o| &o.path),
            self.canvas.as_ref().and_then(|state| state.path.as_ref()),
        );
        let Some(from) = from else {
            self.status = self.msgf("status.unresolved_link", &[("target", target)]);
            self.log
                .event("link", &format!("no source file to resolve {target} from"));
            cx.notify();
            return;
        };
        let absolute_from = self.vault_root.join(from.as_str());
        if let Some(absolute) = crossvault::resolve_file_link(&absolute_from, target) {
            if let Ok(relative) = absolute.strip_prefix(&self.vault_root)
                && let Ok(vp) = VaultPath::new(&relative.to_string_lossy())
            {
                self.open_note(&vp, cx);
                return;
            }
            self.log
                .event("cross-vault", &format!("opened {}", absolute.display()));
            self.deferred
                .push(Deferred::OpenForeignNote { path: absolute });
        } else {
            self.status = self.msgf("status.unresolved_link", &[("target", target)]);
        }
        cx.notify();
    }

    /// The note a launch named (D250): opened as the active tab the way a tree click opens it. A
    /// file outside this window's vault is logged and ignored.
    fn open_launch_note(
        &mut self,
        note: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let relative = note
            .strip_prefix(&self.vault_root)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .filter(|r| !r.is_empty() && self.window_id.is_some());
        let Some(relative) = relative else {
            self.log.event(
                "error",
                &format!("the launch note is not in the vault: {}", note.display()),
            );
            return;
        };
        self.log.event("launch", &format!("tab opened {relative}"));
        self.click_file(&relative, window, cx);
    }

    /// Open the notes a vault launch named, one tab each (D279): the first in the current tab, the
    /// rest in new tabs, then focus the first so `%F` leaves the first file on screen.
    fn open_launch_files(
        &mut self,
        first: Option<&std::path::Path>,
        rest: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first_id = self.tabs.active().map(|tab| tab.id);
        if let Some(note) = first {
            self.open_launch_note(note, window, cx);
        }
        for note in rest {
            if !self.leave_active_tab(cx) {
                break;
            }
            self.stash_active_tab();
            self.add_tab(window, cx);
            self.open_launch_note(note, window, cx);
        }
        if !rest.is_empty()
            && let Some(id) = first_id
        {
            self.switch_tab(id, window, cx);
        }
    }

    fn click_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(vp) = VaultPath::new(path) else {
            return;
        };
        if is_note_path(path) {
            self.open_note(&vp, cx);
        } else {
            // Attachments are not notes: they open in their own tab (item 4).
            self.open_attachment(&vp, window, cx);
        }
    }

    fn click_folder(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let action = self.tree.click_folder(folder, &self.files);
        if let TreeAction::OpenFolderPage(page) = action {
            self.click_file(&page, window, cx);
        }
        cx.notify();
    }

    /// Scroll the note just enough to show the caret. Called after a frame, when the editor knows where
    /// it drew the caret (U53).
    fn show_caret(&mut self, window: &Window, cx: &mut Context<Self>) {
        let editor = self.editor();
        // Typing in a rename or search field must not move the note.
        if !gpui::Focusable::focus_handle(editor.read(cx), cx).is_focused(window) {
            return;
        }
        let Some(caret) = editor.read(cx).caret_screen_bounds() else {
            return;
        };
        let scroll = self.scroll();
        let view = scroll.bounds();
        let step = scroll_step(
            (f32::from(view.top()), f32::from(view.bottom())),
            (f32::from(caret.top()), f32::from(caret.bottom())),
        );
        let at = scroll.offset();
        // The first line has none above it to spare; the end of the note may be growing, so only the top is a limit.
        let y = (at.y - px(step)).min(px(0.));
        if y != at.y {
            scroll.set_offset(point(at.x, y));
            let ed = editor.read(cx);
            let line = ed.text()[..ed.cursor()].matches('\n').count() + 1;
            self.log
                .event("scroll", &format!("to the caret, line {line}"));
            cx.notify();
        }
    }

    /// The place on screen in the active note, for Back and Forward.
    fn place(&self, cx: &App) -> Option<Place> {
        let open = self
            .open_ref()
            .filter(|_| self.tab().view == TabView::Note)?;
        Some(Place {
            path: open.path.clone(),
            caret: self.editor().read(cx).cursor(),
            scroll: -f32::from(self.scroll().offset().y),
        })
    }

    /// The active tab is about to show `next`: remember the place it leaves, and start `next` at
    /// its top rather than as far down as the note before it was.
    fn leave_place(&mut self, next: &VaultPath, cx: &App) {
        let Some(place) = self.place(cx).filter(|place| place.path != *next) else {
            return;
        };
        self.scroll().set_offset(point(px(0.), px(0.)));
        if !self.travelling {
            self.tab_mut().trail.leave(place);
        }
    }

    fn can_travel(&self, way: Way) -> bool {
        self.tab().view == TabView::Note
            && self.open_ref().is_some()
            && self.tab().trail.can_go(way)
    }

    fn rename_in_trails(&mut self, from: &VaultPath, to: &VaultPath) {
        for tab in self.tabs.tabs_mut() {
            tab.payload.trail.renamed(from, to);
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                tab.payload.trail.renamed(from, to);
            }
        }
    }

    /// Back or Forward: the note this tab showed before or after, at the place it was left.
    fn travel(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.tab().trail.clone();
        let files: std::collections::HashSet<VaultPath> = self.files.iter().cloned().collect();
        let place = self.place(cx).and_then(|here| {
            let to = self
                .tab_mut()
                .trail
                .go(way, here.clone(), |path| files.contains(path))?;
            Some((here, to))
        });
        let Some((here, to)) = place else {
            self.status = self.msg(match way {
                Way::Back => "status.no_back",
                Way::Forward => "status.no_forward",
            });
            cx.notify();
            return;
        };
        if to.path != here.path {
            self.travelling = true;
            self.open_note(&to.path, cx);
            self.travelling = false;
            if self.open_ref().is_none_or(|open| open.path != to.path) {
                // The note on screen could not be left, or the other not opened.
                self.tab_mut().trail = before;
                return;
            }
        }
        self.editor().update(cx, |ed, cx| {
            let mut caret = to.caret.min(ed.text().len());
            while !ed.text().is_char_boundary(caret) {
                caret -= 1;
            }
            ed.set_cursor(caret, cx);
            ed.focus(window, cx);
        });
        self.place_scroll = Some(to.scroll);
        self.log
            .event("trail", &format!("{way:?} to {}", to.path.as_str()));
        cx.notify();
    }

    /// Show the tab `step` places along, going round at the ends.
    fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs.tabs();
        let Some(at) = tabs
            .iter()
            .position(|t| Some(t.id) == self.tabs.active().map(|a| a.id))
        else {
            return;
        };
        let next = (at as isize + step).rem_euclid(tabs.len() as isize) as usize;
        let id = tabs[next].id;
        self.log.event("tab", &format!("tab {} by key", next + 1));
        self.switch_tab(id, window, cx);
    }

    /// Ctrl+1 to Ctrl+8 show that tab, Ctrl+9 the last one.
    fn show_tab_number(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs.tabs();
        let tab = if number == 9 {
            tabs.last()
        } else {
            tabs.get(number - 1)
        };
        if let Some(id) = tab.map(|t| t.id) {
            self.log.event("tab", &format!("tab {number} by key"));
            self.switch_tab(id, window, cx);
        }
    }

    /// Jump to a place in a note opened this frame: its lines have no position until the editor
    /// has painted them once.
    fn jump_after_open(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to(offset, window, cx);
        cx.on_next_frame(window, move |this, window, cx| {
            if this.editor().read(cx).cursor() == offset {
                this.jump_to(offset, window, cx);
            }
        });
    }

    fn jump_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().update(cx, |ed, cx| {
            ed.set_cursor(offset, cx);
            ed.focus(window, cx);
        });
        if let Some(top) = self.editor().read(cx).offset_screen_top(offset) {
            let scroll = self.scroll();
            let bounds = scroll.bounds();
            let current = scroll.offset();
            scroll.set_offset(point(current.x, current.y - (top - bounds.origin.y)));
        }
        cx.notify();
    }
}

/// How far to scroll down (up when negative) so that the caret is inside the view with a line to
/// spare. Zero when it already is, or when the view is too small to hold it.
fn scroll_step(view: (f32, f32), caret: (f32, f32)) -> f32 {
    let line = caret.1 - caret.0;
    let (top, bottom) = (view.0 + line, view.1 - line);
    if bottom - top < line {
        0.0
    } else if caret.0 < top {
        caret.0 - top
    } else if caret.1 > bottom {
        caret.1 - bottom
    } else {
        0.0
    }
}

impl RootView {
    /// The tree rows, rebuilt only when the file list or the tree state changed (D188). A frame must
    /// never rescan a large vault just to draw the same rows again.
    fn cached_tree_rows(&mut self) -> Arc<Vec<crate::filetree::TreeRow>> {
        let stale = self
            .tree_rows_cache
            .as_ref()
            .is_none_or(|(version, state, _)| {
                *version != self.files_version || *state != self.tree
            });
        if stale {
            let started = Instant::now();
            let (root, times) = (&self.vault_root, &mut self.tree_times);
            let mut changed = |file: &VaultPath| -> i128 {
                *times.entry(file.as_str().to_string()).or_insert_with(|| {
                    std::fs::metadata(
                        root.join(file.as_str().replace('/', std::path::MAIN_SEPARATOR_STR)),
                    )
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos() as i128)
                })
            };
            let rows = Arc::new(
                self.tree
                    .rows_sorted(&self.files, &self.folders, &mut changed),
            );
            let elapsed = started.elapsed();
            // A rebuilt empty tree is the observable proof that a closed vault's rows are gone; the
            // version bump in close_vault is what makes this branch run.
            if self.files.is_empty() && self.tree_rows_cache.is_some() {
                self.log.event(
                    "tree",
                    &format!("{} rows: the file list is empty", rows.len()),
                );
            }
            if elapsed >= Duration::from_millis(2) {
                self.log.event(
                    "perf",
                    &format!(
                        "tree {} rows built in {} ms for {} files",
                        rows.len(),
                        elapsed.as_millis(),
                        self.files.len()
                    ),
                );
            }
            self.tree_rows_cache = Some((self.files_version, self.tree.clone(), rows));
        }
        self.tree_rows_cache
            .as_ref()
            .expect("the tree rows were just built")
            .2
            .clone()
    }

    /// D261: the active tab's save state, for tabs that can be saved (notes and loose files);
    /// `None` elsewhere.
    fn status_save_state(&self) -> Option<crate::statusbar::SaveState> {
        use crate::statusbar::SaveState;
        if let Some(loose) = self.tab().loose.as_ref() {
            let key = loose.path.display().to_string();
            return Some(match self.save_failures.get(&key) {
                Some(reason) => SaveState::Failed(reason.clone()),
                None if loose.buffer.is_dirty() => SaveState::Unsaved,
                None => SaveState::Saved,
            });
        }
        // A board is savable content like a note, so it shows the same dot (ticket §17 C2, Q10).
        // One with no file has nothing to save yet, so it has no save state to show.
        if self.tab().view == TabView::Canvas {
            let state = self.canvas.as_ref()?;
            let path = state.path.as_ref()?;
            return Some(match self.save_failures.get(path.as_str()) {
                Some(reason) => SaveState::Failed(reason.clone()),
                None if state.is_dirty() => SaveState::Unsaved,
                None => SaveState::Saved,
            });
        }
        if self.tab().view == TabView::Drawio {
            let state = self.drawio.as_ref()?;
            let key = state.path.as_ref().map(|path| path.as_str()).or_else(|| {
                state
                    .inline
                    .as_ref()
                    .map(|target| target.note_path.as_str())
            })?;
            return Some(match self.save_failures.get(key) {
                Some(reason) => SaveState::Failed(reason.clone()),
                None if state.is_dirty() => SaveState::Unsaved,
                None => SaveState::Saved,
            });
        }
        if matches!(
            self.tab().view,
            TabView::MermaidEditor | TabView::Excalidraw
        ) {
            let state = self.diagram.as_ref()?;
            let target = state.inline.as_ref()?;
            return Some(match self.save_failures.get(&target.note_path) {
                Some(reason) => SaveState::Failed(reason.clone()),
                None if state.unsaved() => SaveState::Unsaved,
                None => SaveState::Saved,
            });
        }
        if self.tab().view == TabView::Base {
            let state = self.base.as_ref()?;
            let path = state.path.as_ref()?;
            return Some(match self.save_failures.get(path.as_str()) {
                Some(reason) => SaveState::Failed(reason.clone()),
                None if state.is_dirty() => SaveState::Unsaved,
                None => SaveState::Saved,
            });
        }
        if self.tab().view != TabView::Note {
            return None;
        }
        let path = self.open_ref()?.path.clone();
        Some(match self.save_failures.get(path.as_str()) {
            Some(reason) => SaveState::Failed(reason.clone()),
            None if self.is_dirty() => SaveState::Unsaved,
            None => SaveState::Saved,
        })
    }

    /// D261: the right side of the status bar: a note's line, column and words; a PDF's page and zoom; an
    /// image's size and zoom; nothing on other tabs (never the tab's name).
    fn status_context(&mut self, line: usize, col: usize, cx: &mut Context<Self>) -> String {
        match self.tab().view {
            TabView::Note => {
                let key = self.tab().open.as_ref().map(|o| (o.doc, o.version));
                let words = match (key, self.word_cache) {
                    (Some(k), Some((cached, n))) if cached == k => n,
                    (k, _) => {
                        let n = crate::statusbar::word_count(self.editor().read(cx).text());
                        if let Some(k) = k {
                            self.word_cache = Some((k, n));
                        }
                        n
                    }
                };
                crate::statusbar::note_context(line, col, words)
            }
            TabView::Loose => crate::statusbar::note_context(
                line,
                col,
                crate::statusbar::word_count(self.editor().read(cx).text()),
            ),
            TabView::Pdf => self
                .pdf
                .as_ref()
                .map(|p| {
                    crate::statusbar::pdf_context(
                        p.view.current_page() + 1,
                        p.view.page_count(),
                        (p.view.zoom() * 100.0).round() as u32,
                    )
                })
                .unwrap_or_default(),
            TabView::ImageEditor => self
                .image_editor
                .as_ref()
                .map(|e| {
                    let r = e.session.current();
                    crate::statusbar::image_context(
                        r.width,
                        r.height,
                        (e.zoom * 100.0).round() as u32,
                    )
                })
                .unwrap_or_default(),
            TabView::Trash => {
                let count = self.trash_state.as_ref().map_or(0, |s| s.entries.len());
                self.count_text("status.trash_one", "status.trash_many", count)
            }
            TabView::Start if self.session_id.is_some() => {
                self.count_text("status.files_one", "status.files_many", self.files.len())
            }
            TabView::Graph => self.graph.as_ref().map_or_else(String::new, |g| {
                self.count_text("status.graph_one", "status.graph_many", g.data.nodes.len())
            }),
            TabView::Drawio => self.drawio.as_ref().map_or_else(String::new, |tab| {
                let page = (tab.page + 1).to_string();
                let pages = tab.page_count().to_string();
                self.msgf(
                    "drawio.page_count",
                    &[("page", page.as_str()), ("pages", pages.as_str())],
                )
            }),
            TabView::FrontmatterIndex | TabView::Tasks | TabView::Tags => {
                let (state, one, many) = match self.tab().view {
                    TabView::Tasks => (&self.tasks, "status.tasks_one", "status.tasks_many"),
                    TabView::Tags if self.tags.as_ref().is_none_or(|s| s.tag_filter.is_none()) => {
                        (&self.tags, "status.tags_one", "status.tags_many")
                    }
                    TabView::Tags => (&self.tags, "status.notes_one", "status.notes_many"),
                    _ => (
                        &self.frontmatter_index,
                        "status.notes_one",
                        "status.notes_many",
                    ),
                };
                state.as_ref().map_or_else(String::new, |s| {
                    let rows = s.table.as_ref().map_or(s.rows.len(), |t| t.rows.len());
                    self.count_text(one, many, rows)
                })
            }
            TabView::Calendar => {
                let date = self.calendar.as_ref().map(|s| s.date);
                date.map_or_else(String::new, |date| self.calendar_month_label(date))
            }
            TabView::Todo => {
                let count = self
                    .with_session(|s| crate::surfaces::vault_tasks(&*s))
                    .unwrap_or_default()
                    .len();
                self.count_text("status.tasks_one", "status.tasks_many", count)
            }
            _ => String::new(),
        }
    }

    fn count_text(&self, one: &str, many: &str, count: usize) -> String {
        if count == 1 {
            self.msg(one)
        } else {
            self.msgf(many, &[("count", &count.to_string())])
        }
    }

    /// D261: the left side of the status bar: this tab's own last message. A message said on another tab stays
    /// with that tab; switching to a tab that said nothing clears the bar (logged once).
    fn status_message(&mut self) -> String {
        let id = self.tabs.active().map_or(0, |t| t.id.0);
        let status = self.status_line();
        if self.tab_messages.observe(id, &status) == crate::statusbar::Observed::ClearedOnSwitch {
            self.log.event("status", "cleared on switch");
        }
        let state = self.status_save_state();
        if state != self.logged_save_state {
            if let Some(s) = &state {
                self.log.event("status", s.log_word());
            }
            self.logged_save_state = state;
        }
        self.tab_messages.message(id).to_string()
    }

    /// The left side of the status bar: the last action. An editor mode belongs to a note tab, so it
    /// is not carried onto a graph, panel or other single-surface tab (found by the dark captures:
    /// Settings, History and Canvas all still said "Live preview").
    fn status_line(&self) -> String {
        if self.tab().view != TabView::Note {
            let modes = [
                self.msg("status.mode_live_preview"),
                self.msg("status.mode_source"),
                self.msg("status.mode_reading"),
            ];
            if modes.iter().any(|mode| mode == &self.status) {
                return String::new();
            }
        }
        self.status.clone()
    }
}

impl RootView {
    /// Write one pacing line for a slow frame (D220). The first frame says how long the window took
    /// to appear. The ten-second summary is written by `tick_blocks`, which also runs while the
    /// window is idle, so it can report that nothing was drawn at all.
    fn record_frame(&mut self, info: crate::perf::FrameInfo, at: Instant, note_len: usize) {
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            self.log.event(
                "perf",
                &format!(
                    "first frame after {} ms",
                    self.session_started.elapsed().as_millis()
                ),
            );
        }
        if info.slow && self.perf.may_log_slow(at) {
            let gap = info
                .gap
                .map(|g| format!("{} ms", g.as_millis()))
                .unwrap_or_else(|| "first".to_string());
            let input = info
                .input
                .map(|i| format!("{} ms", i.as_millis()))
                .unwrap_or_else(|| "none".to_string());
            let rows = self
                .tree_rows_cache
                .as_ref()
                .map(|cache| cache.2.len())
                .unwrap_or(0);
            self.log.event(
                "perf",
                &format!(
                    "frame {} build {:.1} ms (budget {} ms), gap {gap}, input {input}, files {}, tree rows {rows}, note {} B",
                    info.index,
                    info.build.as_secs_f64() * 1000.0,
                    FRAME_BUDGET.as_millis(),
                    self.files.len(),
                    note_len
                ),
            );
        }
    }
}

/// Delete a temporary test-vault copy once no open session still uses it (owner, 2026-12-24).
/// Ordinary vaults are never touched: only the exact `test-vault-<16 hex>` folder shape under
/// `<Data>/Cache/test-vaults` qualifies.
fn release_fixture_copy(root: &Path, ws: &SharedWorkspace, log: &AppLog) {
    if !crate::fixture::is_fixture_copy(root) {
        return;
    }
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let still_open = {
        let ws = ws.borrow();
        ws.sessions().into_iter().any(|id| {
            ws.session(id).is_some_and(|session| {
                let held = session.root();
                let held = std::fs::canonicalize(held).unwrap_or_else(|_| held.to_path_buf());
                held == canonical
            })
        })
    };
    if still_open {
        return;
    }
    match crate::fixture::remove_copy(root) {
        Ok(true) => log.event(
            "vault",
            &format!("deleted temporary test vault copy at {}", root.display()),
        ),
        Ok(false) => {}
        Err(error) => log.event(
            "error",
            &format!(
                "the temporary test vault copy at {} could not be deleted: {error}",
                root.display()
            ),
        ),
    }
}

/// The newest recent vault that is still a directory and passes the locality check (D250).
/// Developer vaults are skipped: the repository's fixture vault and its copies (D357), and the
/// Regolith checkout itself (owner, 2026-12-23). They are opened only on an explicit ask, never
/// as the default vault of a no-argument launch - otherwise one dev session with the test vault or
/// the repository would make every later launch open it.
fn first_existing_recent(recent: &[PathBuf]) -> Option<PathBuf> {
    first_existing_recent_from(recent, &crate::fixture::fixture_copy_bases())
}

/// [`first_existing_recent`] at named fixture-copy bases, so its test builds the copy under a
/// testkit temp root instead of the process's real temp folder (D357 review; rule 12).
fn first_existing_recent_from(recent: &[PathBuf], bases: &[PathBuf]) -> Option<PathBuf> {
    recent.iter().find_map(|root| {
        let anchored = regolith_markdown_vault_core::validate_vault_root(root).ok()?;
        if crate::fixture::is_fixture_vault_with_bases(&anchored, bases)
            || crate::fixture::is_regolith_checkout(&anchored)
        {
            return None;
        }
        anchored.is_dir().then_some(anchored)
    })
}

/// Open a window on the process's workspace and remember its handle (REQ-WIN-4). The saved geometry is used when
/// the window has one (REQ-WIN-6); the platform may place it differently.
/// The Version history options from `settings.toml` (D268).
fn history_options() -> HistoryOptions {
    let history = crate::themepref::history_settings();
    HistoryOptions {
        enabled: history.enabled,
        repository: if history.repository {
            RepositoryChoice::Create
        } else {
            RepositoryChoice::None
        },
        versions: history.versions,
        saves: history.saves,
        sync_saves: history.sync_saves,
        save_throttle_ms: history.save_coalesce_seconds.saturating_mul(1000),
        version_idle_ms: history.version_idle_minutes.saturating_mul(60_000),
    }
}

/// The extraction options from `settings.toml` (Media-8): OCR on only when the user enabled
/// it, with the one language the shipped models claim; there is no language choice yet.
fn extract_settings() -> ExtractSettings {
    let settings = crate::themepref::ocr_settings();
    ExtractSettings {
        ocr_enabled: settings.enabled,
        languages: if settings.enabled {
            vec!["en".to_string()]
        } else {
            Vec::new()
        },
        detection_model: settings.detection,
        recognition_model: settings.recognition,
        cache_max_bytes: crate::themepref::extract_cache_max_bytes(),
    }
}

/// The session options every vault is opened with, read from `settings.toml` (D268).
fn session_options(root: &std::path::Path) -> SessionOptions {
    let (folders, _) = crate::folders::load(root);
    let mut options = SessionOptions {
        daily: folders.daily(),
        daily_template: folders.daily_template(),
        history: history_options(),
        extract: extract_settings(),
        ..SessionOptions::default()
    };
    let templates = folders.get(crate::folders::FolderKey::Templates);
    if !templates.is_empty() {
        options.template_folder = templates.to_string();
    }
    options
}

fn open_root_window(
    cx: &mut App,
    options: LaunchOptions,
    shared: Shared,
    log: Arc<AppLog>,
    windows: &WindowRegistry,
) -> bool {
    let id = shared.opened.as_ref().ok().map(|o| o.window);
    let opened_ok = shared.opened.is_ok();
    let saved = shared.restore.as_ref().and_then(|l| l.geometry);
    let bounds = match saved {
        Some(g) if g.width > 0 && g.height > 0 => Bounds {
            origin: point(px(g.x as f32), px(g.y as f32)),
            size: size(px(g.width as f32), px(g.height as f32)),
        },
        _ => Bounds::centered(None, size(px(1280.), px(800.)), cx),
    };
    let window_bounds = if saved.is_some_and(|g| g.maximized) {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    let log_for_window = Arc::clone(&log);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            // The X11 window is created before the first render, so the titlebar title must be set
            // here: sway applies its border rule when the window maps, and a no-vault picker
            // returns before `RootView::render` sets the full title.
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from(
                    lookup(&english_catalog(), "brand.name")
                        .unwrap_or("Regolith")
                        .to_string(),
                )),
                ..Default::default()
            }),
            // A stable desktop identity independent of the window title: sway matches this for the
            // borderless window rule on both Wayland (app_id) and Xwayland (WM_CLASS) across versions.
            app_id: Some("regolith".to_string()),
            ..Default::default()
        },
        move |window, cx| {
            let root = cx.new(|cx| RootView::new(options, shared, log_for_window, window, cx));
            if opened_ok {
                root.update(cx, |view, cx| view.start_trash_purge(cx));
            }
            root
        },
    );
    match opened {
        Ok(handle) => {
            if let Some(id) = id {
                windows.borrow_mut().insert(id, handle);
            }
            true
        }
        Err(e) => {
            // Recorded in the log as well as stderr (audit F1): for a desktop launch stderr may
            // be nowhere, and the caller turns a failed first window into a non-zero exit.
            log.event("error", &format!("a window did not open: {e}"));
            eprintln!("regolith: a window did not open: {e}");
            false
        }
    }
}

/// Carry out a request from a second launch: focus the window that was chosen, or open a window for the new one.
fn handle_launch_request(
    cx: &mut App,
    request: &LaunchRequest,
    ws: &SharedWorkspace,
    windows: &WindowRegistry,
    layouts: &LayoutMap,
    options: &LaunchOptions,
    log: &Arc<AppLog>,
) {
    let mut request = request.clone();
    // Owner bug fix, 2026-12-24: `--test-vault` names the test vault embedded in the binary, not
    // a folder beside the launch folder. Resolve it before the loose/vault branches so the
    // workspace only ever sees the temporary copy under `<Data>/Cache/test-vaults`.
    if request.test_vault {
        if request.loose || request.vault.is_some() {
            log.event(
                "error",
                "a launch cannot combine --test-vault with a vault or loose files",
            );
            return;
        }
        match crate::fixture::open_builtin_in_state_copy() {
            Ok(copy) => {
                let path = copy.path;
                log.event(
                    "vault",
                    &format!("opened a copy of the test vault at {}", path.display()),
                );
                request.vault = Some(path);
                request.test_vault = false;
            }
            Err(error) => {
                log.event(
                    "error",
                    &format!("the built-in test vault could not be copied: {error}"),
                );
                return;
            }
        }
    }
    // D279 / REQ-WIN-12: a loose file opens as an editable tab in the running window; it never
    // reaches the workspace, so no session, recent entry or `.regolith` folder is made for it.
    if request.loose {
        handle_loose_launch(cx, &request, ws, windows, layouts, options, log);
        return;
    }
    // D250: a plain second launch names no vault. It brings a window forward (or opens a picker
    // window for --new-window); it never opens a recent vault behind the user's back.
    if request.vault.is_none() {
        if request.new_window {
            let mut options = options.clone();
            options.vault_root = None;
            options.open_note = None;
            options.open_notes.clear();
            options.test_vault = false;
            let shared = Shared {
                ws: ws.clone(),
                opened: Err(WorkspaceError::Unknown("no vault".into())),
                restore: None,
                layouts: layouts.clone(),
                windows: windows.clone(),
            };
            open_root_window(cx, options, shared, log.clone(), windows);
        } else {
            let handle = windows.borrow().values().next().copied();
            match handle {
                Some(handle) => {
                    if let Err(error) = handle.update(cx, |_, window, _| window.activate_window()) {
                        log.event(
                            "error",
                            &format!("a window could not be brought forward: {error}"),
                        );
                    }
                }
                None => {
                    if let Some(any) = cx.windows().first().copied()
                        && let Err(error) = any.update(cx, |_, window, _| window.activate_window())
                    {
                        log.event(
                            "error",
                            &format!("a window could not be brought forward: {error}"),
                        );
                    }
                }
            }
        }
        return;
    }
    handle_vault_launch(cx, request, ws, windows, layouts, options, log);
}

/// Open (or focus) the window a vault request names, then the notes it named (D250, D279).
fn handle_vault_launch(
    cx: &mut App,
    mut request: LaunchRequest,
    ws: &SharedWorkspace,
    windows: &WindowRegistry,
    layouts: &LayoutMap,
    options: &LaunchOptions,
    log: &Arc<AppLog>,
) {
    // D266, owner 2026-12-24: a launch that names the repository's fixture vault opens a
    // temporary copy of it. The note follows the folder, or it would point at a file the vault
    // copy does not hold.
    if let Some(root) = request.vault.clone() {
        match crate::fixture::open_path_in_state_copy(&root) {
            Ok(copy) if copy.path != root => {
                let path = copy.path;
                log.event(
                    "vault",
                    &format!("opened a copy of the fixture vault at {}", path.display()),
                );
                request.note = crate::fixture::map_note(request.note.as_deref(), &root, &path);
                request.files = request
                    .files
                    .iter()
                    .filter_map(|note| crate::fixture::map_note(Some(note), &root, &path))
                    .collect();
                request.vault = Some(path);
            }
            Ok(_) => {}
            Err(error) => {
                log.event(
                    "error",
                    &format!("the repository's test vault could not be copied: {error}"),
                );
                return;
            }
        }
    }
    let outcome = ws.borrow_mut().handle_launch(&request, &history_options());
    match outcome {
        Ok(o) if o.focused_existing => {
            let handle = windows.borrow().get(&o.window).copied();
            if let Some(handle) = handle {
                let note = request.note.clone();
                let files = request.files.clone();
                if let Err(error) = handle.update(cx, |root, window, cx| {
                    window.activate_window();
                    root.open_launch_files(note.as_deref(), &files, window, cx);
                }) {
                    log.event(
                        "error",
                        &format!(
                            "the named notes could not be opened in the existing window: {error}"
                        ),
                    );
                }
            }
        }
        Ok(o) => {
            let window_id = o.window;
            let mut options = options.clone();
            options.vault_root = request.vault.clone();
            options.open_note = request.note.clone();
            options.open_notes = request.files.clone();
            let shared = Shared {
                ws: ws.clone(),
                opened: Ok(OpenedWindow {
                    session: o.session,
                    window: o.window,
                    created_session: o.created_session,
                }),
                restore: None,
                layouts: layouts.clone(),
                windows: windows.clone(),
            };
            if !open_root_window(cx, options, shared, log.clone(), windows) {
                if let Err(error) = ws
                    .borrow_mut()
                    .close_window(window_id, Some(UnsavedChoice::Discard))
                {
                    log.event(
                        "error",
                        &format!("the unopened window could not be released: {error:?}"),
                    );
                }
                if let Some(root) = request.vault.as_deref() {
                    release_fixture_copy(root, ws, log);
                }
            }
        }
        Err(e) => {
            log.event(
                "error",
                &format!("a second launch could not be handled: {e:?}"),
            );
            if let Some(root) = request.vault.as_deref() {
                release_fixture_copy(root, ws, log);
            }
        }
    }
}

/// Open the loose files a launch named as editable tabs in the running window (D279, REQ-WIN-12).
/// A file that lies inside a vault the process already shows opens as a normal vault note instead.
fn handle_loose_launch(
    cx: &mut App,
    request: &LaunchRequest,
    ws: &SharedWorkspace,
    windows: &WindowRegistry,
    layouts: &LayoutMap,
    options: &LaunchOptions,
    log: &Arc<AppLog>,
) {
    let named: Vec<PathBuf> = if request.files.is_empty() {
        request.note.clone().into_iter().collect()
    } else {
        request.files.clone()
    };
    let mut files = Vec::new();
    for path in named {
        match crate::oneoff::local_markdown_file(&path) {
            Some(path) => files.push(path),
            None => log.event(
                "loose",
                &format!(
                    "refused {}: a loose file must be an existing local Markdown file",
                    path.display()
                ),
            ),
        }
    }
    if files.is_empty() {
        log.event("error", "a loose launch named no local Markdown file");
        return;
    }
    let roots: Vec<PathBuf> = {
        let ws = ws.borrow();
        ws.sessions()
            .into_iter()
            .filter_map(|id| ws.session(id).map(|session| session.root().to_path_buf()))
            .collect()
    };
    let mut loose = Vec::new();
    for path in files {
        match crate::oneoff::route(&path, &roots) {
            crate::oneoff::Route::VaultNote(root) => {
                handle_vault_launch(
                    cx,
                    LaunchRequest {
                        vault: Some(root),
                        new_window: false,
                        note: Some(path),
                        loose: false,
                        files: Vec::new(),
                        test_vault: false,
                    },
                    ws,
                    windows,
                    layouts,
                    options,
                    log,
                );
            }
            crate::oneoff::Route::LooseTab => loose.push(path),
        }
    }
    if loose.is_empty() {
        return;
    }
    let mut handles: Vec<_> = windows.borrow().values().copied().collect();
    if handles.is_empty() {
        // A window with no vault has no workspace window id, so the registry never learned about
        // it (the picker window). Ask the platform, or a loose file on the picker had nowhere to go.
        handles = cx
            .windows()
            .iter()
            .filter_map(|handle| handle.downcast::<RootView>())
            .collect();
    }
    let chosen = handles
        .iter()
        .find(|handle| {
            handle
                .update(cx, |_, window, _| window.is_window_active())
                .unwrap_or(false)
        })
        .copied()
        .or_else(|| handles.first().copied());
    let Some(handle) = chosen else {
        log.event(
            "error",
            "a loose file arrived but the process has no window to open it in",
        );
        return;
    };
    if let Err(error) = handle.update(cx, |root, window, cx| {
        window.activate_window();
        root.open_loose_notes(&loose, window, cx);
    }) {
        log.event(
            "error",
            &format!("the loose files could not be opened: {error}"),
        );
    }
}

/// Open the window and run until it closes, returning the process exit code (audit F1, D356):
/// `SUCCESS` after a clean run, `FAILURE` when startup refused (a non-local vault, no state
/// folder, a workspace or fixture copy that failed, or the first window not opening). The
/// caller opens `log` before any launch decision and passes it in, so refusals before the
/// window exists are recorded in it instead of only on stderr; the panic hook is installed
/// by the caller at the same early point. Failures inside the GPUI closure are reported back
/// through `startup_failed`, since the closure itself cannot return a value.
/// Bind Tab / Shift-Tab to the root's focus-order actions (D358). Kept separate so the headless
/// capture rig can install the same bindings as the real window.
fn bind_focus_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrev, None),
    ]);
}

pub fn run_window(
    options: LaunchOptions,
    instance: Option<Box<dyn PrimaryInstance>>,
    log: Arc<AppLog>,
) -> std::process::ExitCode {
    let options = match options.vault_root.as_deref() {
        None => options,
        Some(root) => match regolith_markdown_vault_core::validate_vault_root(root) {
            Ok(vault_root) => LaunchOptions {
                vault_root: Some(vault_root),
                ..options
            },
            Err(error) => {
                log.event(
                    "error",
                    &format!("refusing a non-local vault root ({error})"),
                );
                eprintln!("regolith: refusing a non-local vault root ({error})");
                return std::process::ExitCode::FAILURE;
            }
        },
    };
    // Owner, 2026-12-24: one data folder holds everything the application writes. Everything else
    // (`Logs`, `Models`, `Cache`, `State`, `settings.toml`) sits inside it; without one there is
    // nothing to pick from, nowhere to remember a choice and nowhere to put a test-vault copy.
    let Some(data_dir) = crate::applog::data_dir() else {
        log.event("error", "no application data folder; pass a vault folder");
        eprintln!("regolith: no application data folder; pass a vault folder");
        return std::process::ExitCode::FAILURE;
    };
    let state_dir = data_dir.join("State");
    let cache_dir = data_dir.join("Cache");
    let transient_vaults_dir = cache_dir.join("test-vaults");
    match crate::fixture::cleanup_stale_test_vaults() {
        Ok(0) => {}
        Ok(count) => log.event(
            "vault",
            &format!("removed {count} stale test vault copy(ies)"),
        ),
        Err(error) => log.event(
            "error",
            &format!("stale test vault copies could not be removed: {error}"),
        ),
    }
    let startup_failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let startup_failed_in_app = Arc::clone(&startup_failed);
    // Keep the primary handoff in a slot `run_window` still owns after the GPUI event loop stops.
    // A clean exit can return before the detached polling task wakes, so relying on that task to
    // drop the primary left its lock and socket files behind for the next launch (D370).
    let instance = Rc::new(RefCell::new(instance));
    let instance_in_app = Rc::clone(&instance);
    gpui_platform::application()
        .with_assets(crate::bundled::BundledAssets)
        .run(move |cx: &mut App| {
            // The font that ships with the app, in the window's text system (D125).
            if let Err(error) = crate::bundled::register_fonts(cx) {
                log.event("fonts", &format!("CommitMono was not added: {error}"));
            }
            // D161: gpui-excalidraw builds its editor on gpui-kit. Initialise those layers and add the
            // two hand-drawn faces before any window opens, so the editor's canvas uses its own fonts.
            gpui_kit::init(cx);
            gpui_excalidraw::ui::fonts::register_hand_drawn_fonts(cx);
            log.event("diagram", "gpui-excalidraw editor initialised");
            let key_log = log.clone();
            // Every keystroke that reaches the app, with the action it resolved to, or none.
            cx.observe_keystrokes(move |ev, _window, _cx| {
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
                let action = ev.action.as_ref().map_or("no action", |a| a.name());
                key_log.event("resolved", &format!("{shown} -> {action}"));
            })
            .detach();
            cx.bind_keys([KeyBinding::new("ctrl-alt-m", CycleEditorMode, None)]);
            // REQ-CMD-6: printing, with a binding that does not clash with the palette (print.rs).
            cx.bind_keys([
                KeyBinding::new("ctrl-alt-p", PrintNote, None),
                KeyBinding::new("cmd-alt-p", PrintNote, None),
            ]);
            // The Find bar and copy of an open PDF (D120). These bindings have no context predicate, so GPUI gives
            // them the same depth as a binding scoped to the editor's context and settles ties by registration
            // order: the editor's keys are registered *after* these below (D139). D357: ctrl-f is Find on a
            // note too (the handler branches on the surface), and find-next/previous are ctrl-g /
            // ctrl-shift-g, free chords no other command owns.
            cx.bind_keys([
                KeyBinding::new("ctrl-f", FindInPdf, None),
                KeyBinding::new("ctrl-g", FindNext, None),
                KeyBinding::new("ctrl-h", ReplaceInNote, None),
                KeyBinding::new("ctrl-shift-g", FindPrevious, None),
                KeyBinding::new("ctrl-c", CopyPdfSelection, None),
            ]);
            // The screens that share the one-line text box (D121): search, quick switcher, palette,
            // formatting toolbar and slash menu.
            cx.bind_keys([
                KeyBinding::new("ctrl-shift-f", OpenSearch, None),
                KeyBinding::new("cmd-shift-f", OpenSearch, None),
                KeyBinding::new("ctrl-p", QuickSwitch, None),
                KeyBinding::new("cmd-p", QuickSwitch, None),
                KeyBinding::new("ctrl-shift-p", CommandPalette, None),
                KeyBinding::new("cmd-shift-p", CommandPalette, None),
                KeyBinding::new("ctrl-alt-b", ToggleFormatting, None),
                KeyBinding::new("cmd-alt-b", ToggleFormatting, None),
                KeyBinding::new("ctrl-alt-i", OpenSlashMenu, None),
                KeyBinding::new("ctrl-alt-s", OpenSettings, None),
                KeyBinding::new("ctrl-,", OpenSettings, None),
                KeyBinding::new("ctrl-alt-h", OpenHistory, None),
                KeyBinding::new("ctrl-alt-delete", TrashNote, None),
                KeyBinding::new("ctrl-alt-r", OpenTrash, None),
                KeyBinding::new("cmd-alt-i", OpenSlashMenu, None),
            ]);
            cx.bind_keys([
                KeyBinding::new("ctrl-q", Quit, None),
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("ctrl-n", NewNote, None),
                KeyBinding::new("cmd-n", NewNote, None),
                KeyBinding::new("ctrl-t", NewTab, None),
                KeyBinding::new("ctrl-alt-left", GoBack, None),
                KeyBinding::new("ctrl-alt-right", GoForward, None),
                KeyBinding::new("ctrl-1", ShowTab(1), None),
                KeyBinding::new("ctrl-2", ShowTab(2), None),
                KeyBinding::new("ctrl-3", ShowTab(3), None),
                KeyBinding::new("ctrl-4", ShowTab(4), None),
                KeyBinding::new("ctrl-5", ShowTab(5), None),
                KeyBinding::new("ctrl-6", ShowTab(6), None),
                KeyBinding::new("ctrl-7", ShowTab(7), None),
                KeyBinding::new("ctrl-8", ShowTab(8), None),
                KeyBinding::new("ctrl-9", ShowTab(9), None),
                KeyBinding::new("ctrl-tab", NextTab, None),
                KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
                KeyBinding::new("ctrl-pagedown", NextTab, None),
                KeyBinding::new("ctrl-pageup", PreviousTab, None),
                KeyBinding::new("cmd-t", NewTab, None),
                KeyBinding::new("ctrl-w", CloseTab, None),
                KeyBinding::new("cmd-w", CloseTab, None),
                KeyBinding::new("ctrl-shift-t", ReopenClosedTab, None),
                KeyBinding::new("ctrl-\\", SplitRight, None),
                KeyBinding::new("cmd-\\", SplitRight, None),
                KeyBinding::new("ctrl-shift-\\", SplitDown, None),
                KeyBinding::new("cmd-shift-\\", SplitDown, None),
                KeyBinding::new("ctrl-alt-\\", SwitchPane, None),
                KeyBinding::new(CLOSE_SPLIT_KEY, CloseSplit, None),
                KeyBinding::new("f2", RenameNote, None),
                KeyBinding::new("ctrl-o", OpenVaultHere, None),
                KeyBinding::new("cmd-o", OpenVaultHere, None),
                KeyBinding::new("ctrl-shift-o", OpenVaultNewWindow, None),
                KeyBinding::new(NEW_VAULT_KEY, NewVault, None),
                KeyBinding::new("ctrl-alt-q", CloseVault, None),
                KeyBinding::new("ctrl-alt-k", OpenBacklinks, None),
                KeyBinding::new("ctrl-alt-l", OpenTags, None),
                KeyBinding::new("ctrl-alt-j", OpenTasks, None),
                KeyBinding::new("ctrl-alt-shift-j", OpenCalendar, None),
                KeyBinding::new("ctrl-alt-shift-k", OpenTodo, None),
                KeyBinding::new("ctrl-alt-shift-b", OpenFrontmatterIndex, None),
                KeyBinding::new("ctrl-alt-shift-c", OpenCanvas, None),
                KeyBinding::new("ctrl-alt-e", OpenTemplates, None),
                KeyBinding::new("ctrl-alt-y", OpenProperties, None),
                KeyBinding::new("ctrl-alt-d", OpenDailyNote, None),
                KeyBinding::new("ctrl-alt-shift-d", OpenWeeklyNote, None),
                KeyBinding::new(MONTHLY_NOTE_KEY, OpenMonthlyNote, None),
                KeyBinding::new(MERMAID_EDITOR_KEY, OpenMermaidEditor, None),
                KeyBinding::new(EXCALIDRAW_KEY, OpenExcalidraw, None),
                KeyBinding::new(DRAWIO_KEY, OpenDrawio, None),
                KeyBinding::new("cmd-shift-o", OpenVaultNewWindow, None),
                KeyBinding::new(NEW_WINDOW_KEY, NewWindow, None),
                KeyBinding::new("cmd-shift-n", NewWindow, None),
                KeyBinding::new("ctrl-alt-n", MoveTabToNewWindow, None),
                KeyBinding::new("ctrl-alt-w", MoveTabToNextWindow, None),
                KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
            ]);
            cx.bind_keys([
                KeyBinding::new("ctrl-alt-c", CalloutCollapsed, None),
                KeyBinding::new("ctrl-alt-o", CalloutOpen, None),
            ]);
            cx.bind_keys([
                KeyBinding::new("ctrl-s", SaveNote, None),
                KeyBinding::new("cmd-s", SaveNote, None),
                KeyBinding::new("ctrl-alt-g", ShowLocalGraph, None),
                KeyBinding::new("ctrl-alt-f", FormulaEditor, None),
                KeyBinding::new("cmd-alt-g", ShowLocalGraph, None),
            ]);
            // A board's undo and redo (ticket §19 Q9, C2). These have to be registered *before* the
            // editor's keys below, for the same reason D139 gives the editor the last word: a
            // contextless binding is as deep as the whole context stack, so a note's own `ctrl-z`
            // beats this one because the editor registers after it. On a canvas tab the editor is
            // not in the tree, so the board's handler is what the key reaches; the handler guards
            // itself with `surface_ready`, so no other surface changes.
            cx.bind_keys([
                KeyBinding::new("ctrl-z", CanvasUndo, None),
                KeyBinding::new("cmd-z", CanvasUndo, None),
                KeyBinding::new("ctrl-shift-z", CanvasRedo, None),
                KeyBinding::new("cmd-shift-z", CanvasRedo, None),
            ]);
            // The canvas Delete key (C3): deletes the selected node or edge. The key name is
            // CONFIRMED from the vendored GPUI Linux platform (`gpui-pre-linux-0.3.9`
            // `linux/platform.rs`, `Keysym::Delete => "delete"` — the one table both the X11
            // and Wayland backends read). Bound here, contextless before the editor's keys
            // like undo above; the handler guards itself (canvas surface, no editor or popover
            // open, root focused), and a focused editor's own Delete still wins by context.
            // Backspace is not bound: it is the editor's text key.
            cx.bind_keys([KeyBinding::new("delete", CanvasDelete, None)]);
            // A board's zoom (D10): `ctrl+=`/`ctrl+-` step ×1.25 about the client centre,
            // `ctrl+0` fits. Registered with undo above for the same reason — contextless,
            // before the editor's keys — and guarded inside its methods the same way
            // (`surface_ready`, plus no-op while a card editor is open), so a note's own
            // keys and the card editor's are never stolen.
            cx.bind_keys([
                KeyBinding::new("ctrl-=", CanvasZoomIn, None),
                KeyBinding::new("cmd-=", CanvasZoomIn, None),
                KeyBinding::new("ctrl--", CanvasZoomOut, None),
                KeyBinding::new("cmd--", CanvasZoomOut, None),
                KeyBinding::new("ctrl-0", CanvasZoomFit, None),
                KeyBinding::new("cmd-0", CanvasZoomFit, None),
            ]);
            // Keyboard focus order (D358): Tab and Shift-Tab walk the custom controls' tab stops.
            // Registered before the editor's keys so its own context-scoped Tab (indent) still wins
            // while a text editor has focus; elsewhere the root's action moves the ring.
            bind_focus_keys(cx);
            // Register the editor's keys last (D139): GPUI gives contextless bindings the depth of the whole context
            // stack, so a later global `ctrl-c` would otherwise beat the editor's context-scoped Copy in a note.
            // The PDF binding still wins when the editor is not focused.
            regolith_markdown_editor_engine::bind_keys(cx);
            // One workspace for the process; every window is a view onto a vault session in it (REQ-WIN-1, D99).
            let workspace = new_workspace(WorkspaceOptions {
                state_dir,
                cache_dir: cache_dir.clone(),
                transient_vaults_dir: Some(transient_vaults_dir.clone()),
                clock: Arc::new(SystemClock),
                device: crate::applog::device_name(),
            });
            let ws: SharedWorkspace = match workspace {
                Ok(w) => Rc::new(RefCell::new(w)),
                Err(e) => {
                    log.event("error", &format!("the workspace did not start: {e:?}"));
                    eprintln!("regolith: the workspace did not start: {e:?}");
                    startup_failed_in_app.store(true, std::sync::atomic::Ordering::SeqCst);
                    return;
                }
            };
            let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
            let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
            // D250: the named vault, else the newest recent vault that still exists, else the
            // picker. The current folder is never a fallback.
            let mut options = options.clone();
            let mut fresh_fixture_copy: Option<PathBuf> = None;
            // Owner bug fix, 2026-12-24: `--test-vault` opens the fixture embedded in the binary
            // as a temporary copy under `<Data>/Cache/test-vaults`; no folder beside the launch
            // folder or source tree is needed. Clear the flag before any window receives options.
            if options.test_vault {
                options.test_vault = false;
                options.vault_root = None;
                options.open_note = None;
                options.open_notes.clear();
                match crate::fixture::open_builtin_in_state_copy() {
                    Ok(copy) => {
                        let path = copy.path;
                        log.event(
                            "vault",
                            &format!("opened a copy of the test vault at {}", path.display()),
                        );
                        options.vault_root = Some(path.clone());
                        if copy.fresh {
                            fresh_fixture_copy = Some(path);
                        }
                    }
                    Err(error) => {
                        log.event(
                            "error",
                            &format!("the built-in test vault could not be copied: {error}"),
                        );
                        eprintln!(
                            "regolith: --test-vault could not open the built-in test vault ({error})"
                        );
                        startup_failed_in_app.store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                }
            }
            if options.vault_root.is_none() {
                options.vault_root = first_existing_recent(&ws.borrow().recent_vaults());
            }
            // D266, owner 2026-12-24: the repository's fixture vault is opened as a temporary
            // copy under `<Data>/Cache/test-vaults`, from the command line and from the recent
            // list alike; a manual run must never edit the committed notes.
            if let Some(root) = options.vault_root.clone() {
                match crate::fixture::open_path_in_state_copy(&root) {
                    Ok(copy) if copy.path != root => {
                        let path = copy.path;
                        log.event(
                            "vault",
                            &format!(
                                "opened a copy of the fixture vault at {}",
                                path.display()
                            ),
                        );
                        options.open_note =
                            crate::fixture::map_note(options.open_note.as_deref(), &root, &path);
                        options.vault_root = Some(path.clone());
                        if copy.fresh {
                            fresh_fixture_copy = Some(path);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        log.event(
                            "error",
                            &format!("the repository's test vault could not be copied: {error}"),
                        );
                        eprintln!(
                            "regolith: refusing to open the repository's test vault in place ({error})"
                        );
                        startup_failed_in_app.store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                }
            }
            let opened = match options.vault_root.as_ref() {
                Some(root) => ws.borrow_mut().open_vault(root, &session_options(root)),
                None => Err(WorkspaceError::Unknown("no vault".into())),
            };
            if opened.is_err()
                && let Some(copy) = fresh_fixture_copy
                && let Err(error) = crate::fixture::remove_copy(&copy)
            {
                log.event(
                    "error",
                    &format!(
                        "the temporary test vault copy at {} could not be deleted: {error}",
                        copy.display()
                    ),
                );
            }
            // The windows the vault had when it was last closed (REQ-WIN-6, AC-WIN-5): the first is this window.
            let saved: Vec<WindowLayout> = match &opened {
                Ok(o) => ws
                    .borrow()
                    .session(o.session)
                    .and_then(|s| s.load_layout().ok().flatten())
                    .map(|l| l.windows)
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            let session = opened.as_ref().ok().map(|o| o.session);
            let first_window = opened.as_ref().ok().map(|o| o.window);
            let mut saved = saved.into_iter();
            let first = Shared {
                ws: ws.clone(),
                opened,
                restore: saved.next(),
                layouts: layouts.clone(),
                windows: windows.clone(),
            };
            if !open_root_window(cx, options.clone(), first, log.clone(), &windows) {
                // No first window: the run is a startup failure however cleanly GPUI then ends (F1).
                startup_failed_in_app.store(true, std::sync::atomic::Ordering::SeqCst);
                if let Some(window) = first_window
                    && let Err(error) = ws
                        .borrow_mut()
                        .close_window(window, Some(UnsavedChoice::Discard))
                {
                    log.event(
                        "error",
                        &format!("the unopened window could not be released: {error:?}"),
                    );
                }
                if let Some(root) = options.vault_root.as_deref() {
                    release_fixture_copy(root, &ws, &log);
                }
            }
            if let Some(session) = session {
                for layout in saved {
                    let window = match ws.borrow_mut().new_window(session) {
                        Ok(window) => window,
                        Err(error) => {
                            // A restored window that cannot be recreated is recorded, not
                            // silently skipped (audit F1/F11, D356 review finding 7).
                            log.event(
                                "error",
                                &format!("a saved window could not be restored: {error:?}"),
                            );
                            continue;
                        }
                    };
                    let shared = Shared {
                        ws: ws.clone(),
                        opened: Ok(OpenedWindow {
                            session,
                            window,
                            created_session: false,
                        }),
                        restore: Some(layout),
                        layouts: layouts.clone(),
                        windows: windows.clone(),
                    };
                    if !open_root_window(cx, options.clone(), shared, log.clone(), &windows)
                        && let Err(error) = ws
                            .borrow_mut()
                            .close_window(window, Some(UnsavedChoice::Discard))
                    {
                        log.event(
                            "error",
                            &format!("the unopened window could not be released: {error:?}"),
                        );
                    }
                }
            }
            // A second launch hands its request to this process (REQ-WIN-4): a new window, or the window that already
            // shows the vault is brought forward.
            if instance_in_app.borrow().is_some() {
                let instance = Rc::clone(&instance_in_app);
                let (ws, windows, layouts, options, log) = (
                    ws.clone(),
                    windows.clone(),
                    layouts.clone(),
                    options.clone(),
                    log.clone(),
                );
                cx.spawn(async move |cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        let requests = match instance.borrow_mut().as_mut() {
                            Some(primary) => primary.poll_requests(),
                            None => break,
                        };
                        let any_window = cx.update(|app| {
                            for request in &requests {
                                handle_launch_request(
                                    app, request, &ws, &windows, &layouts, &options, &log,
                                );
                            }
                            !app.windows().is_empty()
                        });
                        if !any_window {
                            let _ = instance.borrow_mut().take();
                            break;
                        }
                    }
                })
                .detach();
            }
            cx.activate(true);
        });
    // Drop the primary before this function returns to `main`, which exits the process at once.
    // `Primary::drop` removes the lock and socket files while the acquisition try-lock is free.
    let _ = instance.borrow_mut().take();
    if startup_failed.load(std::sync::atomic::Ordering::SeqCst) {
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

mod calendar;
#[cfg(feature = "screenshots")]
mod capture;
mod codecolors;
mod components;
use components::*;
mod base;
mod diagram;
mod drawio;
mod editor_image;
mod embed;
mod fileops;
mod find;
mod folders;
mod formula;
mod graph;
mod group_background;
mod history;
mod loose;
mod mathviews;
mod media;
mod menus;
mod newfile;
mod panels;
mod pdf;
mod saveas;
use pdf::*;
use safety::*;
mod complete;
mod paste;
mod picker;
mod safety;
mod settings;
mod sidebar;
mod spell;
mod state;
use state::*;
pub use state::{LaunchOptions, accessible_role};
mod templates;
mod thumbnail;
mod view;
#[cfg(feature = "screenshots")]
pub use capture::{
    FocusAudit, PageShot, capture_focus_audit, capture_surfaces_at, capture_surfaces_at_scale,
    capture_vault_pages, capture_vault_pages_at, capture_vault_pages_at_scale,
    capture_vault_pages_with,
};

#[cfg(test)]
mod vault_management_tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn d254_control_borders_meet_three_to_one_and_tokens_are_ordered() {
        for theme in available_themes(None) {
            let p = palette_of(&theme);
            assert!(
                contrast(p.border_strong, p.background) >= 3.0,
                "{}: border_strong {:.2}:1",
                theme.id,
                contrast(p.border_strong, p.background)
            );
            // The subtle line sits between the strong line and the ground.
            assert!(
                contrast(p.border_subtle, p.background) < contrast(p.border_strong, p.background)
            );
            // D366: letters on every solid control fill, and the fills apart from what they sit on.
            for (name, ink, ground, least) in [
                ("text on a button", p.text, p.control_fill, 7.0),
                ("text on a bar", p.text, p.chrome, 7.0),
                ("muted text on a bar", p.muted, p.chrome, 4.5),
                ("text on a hovered button", p.text, p.control_hover, 4.5),
                (
                    "text on a button that is on",
                    p.on_accent,
                    p.toggle_fill,
                    4.5,
                ),
                ("a button on its bar", p.control_fill, p.chrome, 1.5),
                ("a button on a panel", p.control_fill, p.surface, 1.5),
                ("a button on the page", p.control_fill, p.background, 1.5),
            ] {
                let got = contrast(ink, ground);
                assert!(got >= least, "{}: {name} is {got:.2}:1", theme.id);
            }
            assert_ne!(p.hover_fill, p.surface);
            assert_ne!(p.pressed_fill, p.hover_fill);
        }
    }

    #[test]
    fn d254_type_roles_follow_the_scale() {
        let m = UiMetrics::from_theme(&available_themes(None)[0]);
        assert_eq!(TypeRole::Caption.size(&m), px(m.type_scale[0]));
        assert_eq!(TypeRole::PanelTitle.size(&m), px(m.type_scale[0]));
        assert_eq!(TypeRole::Row.size(&m), px(m.type_scale[1]));
        assert_eq!(TypeRole::SectionTitle.size(&m), px(m.type_scale[2]));
        assert_eq!(TypeRole::PageTitle.size(&m), px(m.type_scale[3]));
        assert_eq!(TypeRole::Editor.size(&m), px(17.6));
        // 0.5.4: a tenth over the 0.5.3 scale, and the two top rows a quarter over it.
        for (now, was) in m.type_scale.iter().zip([11.0, 13.0, 15.0, 18.0, 24.0]) {
            assert!((now - was * 1.1).abs() < 0.01, "{now} against {was}");
        }
        assert!((f32::from(TypeRole::Bar.size(&m)) - 13.0 * 1.25).abs() < 0.01);
        assert!((f32::from(TypeRole::BarLabel.size(&m)) - 11.0 * 1.25).abs() < 0.01);
    }

    #[test]
    fn set_5_the_two_factors_scale_type_spacing_and_radius() {
        let base = UiMetrics::from_theme(&available_themes(None)[0]);
        let texted = base.scaled(1.5, 1.0);
        assert_eq!(texted.text(0), px(base.type_scale[0] * 1.5));
        assert_eq!(
            texted.space(2),
            px(base.spacing[2]),
            "text scaling leaves layout alone"
        );
        assert_eq!(texted.radius(), px(base.radius));
        let uied = base.scaled(1.0, 1.5);
        assert_eq!(uied.text(0), px(base.type_scale[0] * 1.5));
        assert_eq!(uied.space(2), px(base.spacing[2] * 1.5));
        assert_eq!(uied.radius(), px(base.radius * 1.5));
        let clamped = base.scaled(9.0, 0.1);
        assert_eq!((clamped.text_scale, clamped.ui_scale), (3.0, 0.5));
    }

    #[test]
    fn req_win_23_new_vault_creates_state_and_a_starter_note_without_overwriting() {
        let dir = scratch_root().join(format!(
            "regolith-new-vault-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        create_vault_files(&dir).expect("create the vault");
        assert!(dir.join(".regolith").is_dir());
        assert_eq!(
            std::fs::read_to_string(dir.join("Welcome.md")).unwrap(),
            "# Welcome\n\nA fresh Regolith vault.\n"
        );
        // A second run and a user note must survive unchanged.
        std::fs::write(dir.join("Welcome.md"), "# Mine\n").unwrap();
        std::fs::write(dir.join("note.md"), "keep me").unwrap();
        create_vault_files(&dir).expect("a repeat must be harmless");
        assert_eq!(
            std::fs::read_to_string(dir.join("Welcome.md")).unwrap(),
            "# Mine\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("note.md")).unwrap(),
            "keep me"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn req_off_1_create_vault_accepts_a_verbatim_local_root() {
        let base = scratch_root();
        std::fs::create_dir_all(&base).expect("scratch root");
        let dir = base.join(format!(
            "regolith-new-vault-verbatim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).expect("scratch directory");
        let canonical = std::fs::canonicalize(&dir).expect("canonical local directory");
        assert!(canonical.to_string_lossy().starts_with(r"\\?\"));
        create_vault_files(&canonical).expect("a local verbatim drive is valid");
        assert!(canonical.join("Welcome.md").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn req_off_1_create_vault_refuses_non_local_roots_before_writing() {
        use regolith_markdown_testkit::tempdir::{TempDir, tree_digest};

        let dir = TempDir::new("new-vault-nonlocal").expect("temp dir");
        std::fs::write(dir.path().join("note.md"), b"keep me\n").expect("fixture note");
        let before = tree_digest(dir.path()).expect("digest");
        let absolute = dir.path().to_str().expect("UTF-8 fixture");
        let misleading = std::path::PathBuf::from(format!("//{absolute}"));
        assert!(
            misleading.exists(),
            "the fixture is reachable through // on Unix"
        );
        let error = create_vault_files(&misleading).expect_err("network-like root must be refused");
        assert!(error.contains("local"), "{error}");
        assert!(!dir.path().join(".regolith").exists());
        assert!(!dir.path().join("Welcome.md").exists());
        assert_eq!(tree_digest(dir.path()).expect("digest"), before);
    }

    #[test]
    fn req_vault_13_the_default_recent_skips_the_fixture_vault_and_its_copies() {
        use regolith_markdown_testkit::tempdir::TempDir;

        // D357: the fixture vault is opened only on an explicit ask, never as the no-argument
        // default — neither the committed vault nor its copy, however-newest in the recent list.
        // The checkout that holds it is skipped too (owner, 2026-12-23): a release launch must not
        // reopen the repository after a dev session.
        let repo = TempDir::new("default-recent-fixture").expect("temp dir");
        repo.write("Cargo.toml", b"[workspace]\n")
            .expect("manifest");
        repo.write("crates/app/x", b"").expect("crates");
        repo.write(
            "test_vaults/test_vault_primary/README.md",
            b"# Regolith test vault\n",
        )
        .expect("marker");
        let fixture_root = repo.path().join("test_vaults").join("test_vault_primary");
        let checkout_root = repo.path().to_path_buf();

        // The copy sits under a testkit temp root named as a base (rule 12; D357 review):
        // `first_existing_recent_from` takes the bases, so the test does not depend on the
        // process's real temp or state folders.
        let copies = TempDir::new("default-recent-copies").expect("copies dir");
        let copy_base = copies.path().join("vault-copies");
        let copy_root = copy_base.join("test-vault-0123456789abcdef");
        std::fs::create_dir_all(&copy_root).expect("copy dir");
        let bases = vec![copy_base];

        let real = TempDir::new("default-recent-real").expect("temp dir");
        let real_root = real.path().to_path_buf();

        assert_eq!(
            first_existing_recent_from(std::slice::from_ref(&copy_root), &bases),
            None,
            "a lone fixture copy is never the default vault"
        );
        assert_eq!(
            first_existing_recent_from(std::slice::from_ref(&fixture_root), &bases),
            None,
            "the committed fixture vault is never the default vault"
        );
        assert_eq!(
            first_existing_recent_from(std::slice::from_ref(&checkout_root), &bases),
            None,
            "the Regolith checkout itself is never the default vault"
        );
        assert_eq!(
            first_existing_recent_from(
                &[copy_root, fixture_root, checkout_root, real_root.clone()],
                &bases
            ),
            Some(real_root),
            "the newest real recent wins behind the fixture entries"
        );
    }
}

#[cfg(test)]
mod command_registry_tests {
    use super::*;

    /// Item 12 / MENU-3: every row of every menu and submenu is a registered command, every parent
    /// row has exactly one submenu, and every submenu key is a row.
    #[test]
    fn every_menu_row_is_a_registered_command() {
        let (registry, _) = graph_registry();
        let ids: Vec<&str> = registry.commands().iter().map(|s| s.id.as_str()).collect();
        for (id, _) in RootView::menu_rows() {
            assert!(
                ids.contains(id),
                "menu row {id} is not in the command registry"
            );
            assert!(
                RootView::menu_action(id).is_some(),
                "menu row {id} has no action in the shared table"
            );
        }
        let parents: Vec<&str> = RootView::menu_definitions()
            .into_iter()
            .flat_map(|(_, _, rows)| rows.iter().map(|(id, _)| *id))
            .filter(|id| {
                RootView::submenu_definitions()
                    .iter()
                    .any(|(parent, _)| parent == id)
            })
            .collect();
        let mut keys: Vec<&str> = RootView::submenu_definitions()
            .iter()
            .map(|(parent, _)| *parent)
            .collect();
        keys.sort_unstable();
        let mut sorted_parents = parents.clone();
        sorted_parents.sort_unstable();
        assert_eq!(
            sorted_parents, keys,
            "every submenu key is a parent row and every parent has one submenu"
        );
        for (parent, rows) in RootView::submenu_definitions() {
            assert!(!rows.is_empty(), "submenu {parent} has no rows");
            assert!(
                !rows.iter().any(|(id, _)| keys.contains(id)),
                "submenu {parent} nests a submenu; only one level is drawn"
            );
        }
        // The palette's own entries are still there beside the menu rows.
        assert!(ids.contains(&"view.command_palette"));
        assert!(ids.contains(&"format.bold"));
    }

    /// MENU-3: every menu title, row and submenu key has a catalog label, so neither the menu nor the
    /// palette can fall back to showing a raw id.
    #[test]
    fn every_menu_row_and_title_has_a_catalog_label() {
        let catalog = english_catalog();
        for (_, label_id, _) in RootView::menu_definitions() {
            assert!(
                lookup(&catalog, label_id).is_some(),
                "menu title {label_id} has no catalog label"
            );
        }
        for (id, _) in RootView::menu_rows() {
            assert!(
                lookup(&catalog, id).is_some(),
                "menu row {id} has no catalog label"
            );
        }
    }

    /// MENU-2 item 6: every guarded leaf names a real menu row, greys on every other surface and
    /// applies on its own, and the reason it shows has a catalog label. The rows below are the ones
    /// that damaged another tab before the guard existed.
    #[test]
    fn every_guarded_menu_leaf_greys_off_its_own_surface() {
        let catalog = english_catalog();
        let rows: Vec<&str> = RootView::menu_rows().map(|(id, _)| *id).collect();
        let surfaces = [
            TabView::Note,
            TabView::Graph,
            TabView::Pdf,
            TabView::Canvas,
            TabView::MermaidEditor,
            TabView::Excalidraw,
            TabView::Drawio,
        ];
        for id in [
            "menu.pdf_close",
            "menu.mermaid_add_node",
            "menu.mermaid_add_edge",
            "menu.mermaid_delete_node",
            "menu.mermaid_direction",
            "menu.mermaid_source",
            "menu.mermaid_properties",
            "menu.mermaid_close",
            "menu.excalidraw_close",
            "menu.drawio_close",
            // MENU-2 item 7 (D287): the old Graph submenu rows plus the three item-4 rows. The two
            // rows that open the graph (`menu.graph`, `menu.graph_local`) are not guarded.
            "menu.graph_whole_vault",
            "menu.graph_filters",
            "menu.graph_filter_name",
            "menu.graph_filter_tag",
            "menu.graph_orphans",
            "menu.graph_attachments",
            "menu.graph_unresolved",
            "menu.graph_folder",
            "menu.graph_map",
            "menu.graph_list",
            "menu.graph_close",
            "menu.canvas_add",
            // C4: the split add-file row and the zoom rows guard the canvas surface like the rest.
            "menu.canvas_add_file",
            // C6 groups (slice 1a): Add group guards the canvas surface like the other adds.
            "menu.canvas_add_group",
            // C6 groups, slice 1b: Set/Clear group background guard it the same way.
            "menu.canvas_group_background",
            "menu.canvas_group_background_clear",
            // C6 link cards (D337): Add link card guards the canvas surface like the adds.
            "menu.canvas_link_card",
            // C6 colours + z-order (D338): the popover and the two order rows guard it too.
            "menu.canvas_node_colour",
            "menu.canvas_bring_to_front",
            "menu.canvas_send_to_back",
            // C6 export (D339): Export PNG guards the canvas surface like the order rows.
            "menu.canvas_export_png",
            // C6 group background styles (D344): the three style rows guard it the same way.
            "menu.canvas_group_background_cover",
            "menu.canvas_group_background_ratio",
            "menu.canvas_group_background_repeat",
            "menu.canvas_link",
            "menu.canvas_delete",
            "menu.canvas_zoom_in",
            "menu.canvas_zoom_out",
            "menu.canvas_zoom_fit",
            "menu.canvas_close",
        ] {
            assert!(rows.contains(&id), "{id} is not a menu row");
            let kind = RootView::menu_leaf_surface(id).expect("the guarded row names a surface");
            for view in surfaces {
                let reason = RootView::menu_leaf_reason_for(view, id);
                assert_eq!(reason.is_some(), view != kind, "{id} on {view:?}");
                if let Some(reason) = reason {
                    assert!(
                        lookup(&catalog, reason).is_some(),
                        "{reason} has no catalog label"
                    );
                }
            }
        }
        // Every other row applies everywhere: a parent or an opener must never grey by accident.
        for id in rows {
            if id == "menu.print" {
                // The one row with two surfaces (MENU-2 item 2): note and PDF.
                for view in surfaces {
                    assert_eq!(
                        RootView::menu_leaf_reason_for(view, id).is_some(),
                        !matches!(view, TabView::Note | TabView::Pdf),
                        "{id} on {view:?}"
                    );
                }
                continue;
            }
            if RootView::menu_leaf_surface(id).is_none() {
                for view in surfaces {
                    assert_eq!(
                        RootView::menu_leaf_reason_for(view, id),
                        None,
                        "{id} greys on {view:?}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod open_route_tests {
    use super::*;

    /// MENU-2 item 1: `.drawio` opens as a drawing from the tree, not as a generic attachment. The
    /// rule is by extension and ignores case; notes, PDFs and images keep their own routes.
    #[test]
    fn drawio_and_excalidraw_route_to_their_diagram_editors() {
        let path = |s: &str| VaultPath::new(s).expect("a vault path");
        assert_eq!(
            RootView::diagram_doc_for_path(&path("a/b.drawio")),
            Some(DiagramDoc::Drawio)
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("A/B.DRAWIO")),
            Some(DiagramDoc::Drawio)
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("scene.excalidraw")),
            Some(DiagramDoc::Excalidraw)
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("a/flow.mermaid")),
            Some(DiagramDoc::Mermaid)
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("FLOW.MERMAID")),
            Some(DiagramDoc::Mermaid)
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("a/flow.mmd")),
            Some(DiagramDoc::Mermaid),
            "legacy .mmd files stay readable"
        );
        assert_eq!(
            RootView::diagram_doc_for_path(&path("NOTES.MMD")),
            Some(DiagramDoc::Mermaid)
        );
        assert_eq!(RootView::diagram_doc_for_path(&path("note.md")), None);
        assert_eq!(RootView::diagram_doc_for_path(&path("a/pages.pdf")), None);
        assert_eq!(RootView::diagram_doc_for_path(&path("img.png")), None);
    }
}

#[cfg(test)]
mod save_mode_tests {
    use super::*;

    /// 2026-12-10: the two save toggles decide the rest interval. Off/off stops the timer, autosave
    /// waits the Settings delay, and instant save pins it at one second even when Settings says more.
    #[test]
    fn the_save_toggles_choose_the_rest_interval() {
        assert_eq!(autosave_delay(false, false, 5000), None);
        assert_eq!(autosave_delay(true, false, 5000), Some(5000));
        assert_eq!(autosave_delay(false, true, 5000), Some(1000));
        assert_eq!(autosave_delay(true, true, 5000), Some(1000));
        // An instant save does not follow the Settings choice, short or long.
        assert_eq!(autosave_delay(false, true, 250), Some(1000));
        assert_eq!(autosave_delay(false, true, 60_000), Some(1000));
    }
}

#[cfg(test)]
mod editor_style_tests {
    use super::*;

    /// D181: code is drawn in the bundled font. GPUI needs its exact name; a generic family is not one.
    #[test]
    fn code_is_drawn_in_the_bundled_font_with_the_same_fallbacks() {
        let theme = builtin_themes().remove(0);
        let fallbacks = gpui::FontFallbacks::from_fonts(vec!["Noto Sans CJK JP".to_string()]);
        let style = editor_style(&palette_of(&theme), Some(fallbacks.clone()), 700);
        assert_eq!(
            style.mono.family.as_ref(),
            crate::fonts::BUNDLED_FONT_FAMILY
        );
        assert_eq!(style.mono.fallbacks, Some(fallbacks));
        // Code is as thick as the rest of the text.
        assert_eq!(style.mono.weight, gpui::FontWeight::BOLD);
    }
}

#[cfg(test)]
mod caret_scroll_tests {
    use super::*;

    #[test]
    fn the_view_moves_just_enough_to_show_the_caret() {
        let view = (100.0, 500.0);
        assert_eq!(scroll_step(view, (200.0, 220.0)), 0.0);
        assert_eq!(
            scroll_step(view, (490.0, 510.0)),
            30.0,
            "a line to spare below"
        );
        assert_eq!(scroll_step(view, (90.0, 110.0)), -30.0, "and above");
        assert_eq!(scroll_step((0.0, 30.0), (90.0, 110.0)), 0.0, "no room");
    }
}

#[cfg(test)]
mod accessibility_tests {
    use super::*;

    /// REQ-QRY-14, REQ-BLK-13: a query list is a list, a query table is a table, a count is a status,
    /// a failed block is an alert and a picture is an image.
    #[test]
    fn req_qry_14_query_cards_take_list_and_table_roles() {
        assert_eq!(accessible_role("list"), Role::List);
        assert_eq!(accessible_role("table"), Role::Table);
        assert_eq!(accessible_role("status"), Role::Status);
        assert_eq!(accessible_role("alert"), Role::Alert);
        assert_eq!(accessible_role("img"), Role::Image);
    }
}
