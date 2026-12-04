//! The window (D1, D2): file tree, note editor and outline, in GPUI with `regolith-markdown-editor-engine` as the
//! editing surface. Compiled only with the `window` feature, so tests and every other crate stay
//! headless. All decisions it draws are made by the headless models of this crate: `FileTreeState`
//! (REQ-FOLD-2), the outline (REQ-TOC-1), the catalog (REQ-SET-3) and the icons (REQ-VIS-4).
//!
//! Written against the GPUI snapshot `gpui-pre =0.3.9` and `regolith-markdown-editor-engine 0.11` from their published
//! API notes, not compiled. Expect small API mismatches on the first build.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use gpui::AnyView;
use gpui::RenderImage;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement,
    KeyBinding, KeyDownEvent, MouseMoveEvent, ParentElement, PathBuilder, PathPromptOptions,
    Pixels, Render, Role, ScrollHandle, SharedString, Styled, WeakEntity, Window, WindowBounds,
    WindowOptions, actions, canvas, div, point, prelude::*, px, rgb, rgba, size, svg,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::diagramtab::{DiagramDoc, DiagramState};

use regolith_markdown_app_model::{
    Catalog, CommandSpec, Context as AppContext, Registry, Surface, Theme, ThemeMode,
    builtin_themes, format_message, lookup, new_keymap, new_registry, theme_from_toml,
    theme_to_toml, validate_theme,
};
use regolith_markdown_blocks::DEFAULT_BLOCK_TIMEOUT;
use regolith_markdown_editor_engine::{EditorEvent, EditorState};
use regolith_markdown_editor_ui::{EditorPalette, syntax_style};
use regolith_markdown_index::{SearchOptions, parse_query};
use regolith_markdown_syntax::scan;
use regolith_markdown_vault_core::{FileKind, RenamePlan, Resolution, VaultPath};
use regolith_markdown_vcs::VcsError;

use crate::applog::{
    AppLog, default_log_dir, describe_key, install_panic_hook, user_settings_path,
};
use crate::blockviews::{
    BlockColors, BlockViews, CardAction, CardState, column_widths, drawn_blocks_in, header_cells,
    join_cells, picture_box, saved_views_from, toggle_task_bytes, with_default_fill, with_ink,
};
use crate::catalog::english_catalog;
use crate::clock::SystemClock;
use crate::crossvault;
use crate::filetree::{FileTreeState, RowKind, TreeAction};
use crate::foldstore;
use crate::format_buttons;
use crate::graphfilter;
use crate::graphnav::{self, ClickAction, Viewport};
use crate::graphview::{self, LinkTo, NoteEntry};
use crate::icons::{icon, icon_svg, is_glyph_only};
use crate::outline::{Outline, build_outline, outline_rows, toggle_collapsed};
use crate::overlays::{OverlayRow, command_rows, move_selection, search_rows, switch_rows};
use crate::panes::{self, Panes};
use crate::pdfannotations;
use crate::pdfview::{PAGE_GAP, PdfFailure, PdfView, dark_invert};
use crate::perf::{ActionTimer, FRAME_BUDGET, FrameStats, HoverTrace};
use crate::printing::{BODY_SIZE, FileSink, PrintInput, PrintOptions, PrintSink, print_document};
use crate::shell::{list_view, radius};
use crate::shortcuts::{
    CLOSE_SPLIT_KEY, DRAWIO_KEY, EXCALIDRAW_KEY, MERMAID_EDITOR_KEY, MONTHLY_NOTE_KEY,
    NEW_VAULT_KEY, NEW_WINDOW_KEY, formatting_bar_visible,
};
use crate::sync::{self, CrMap};
use crate::tabs::{TabId, TabList};
use crate::textbox::{TextBox, TextBoxEvent};
use crate::{FORMAT_BUTTON_SIZE, FORMAT_GROUP_LABEL_SIZE, FORMAT_ICON_SIZE, format_groups};
use gpui::{
    Image, ImageFormat, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit, ScrollWheelEvent, img,
};
use regolith_markdown_blocks::TocEntry;
use regolith_markdown_blocks::query::{Clock, RowTarget};
use regolith_markdown_editor_core::{Selection, Version};
use regolith_markdown_graph::{
    CancelToken, Direction, GraphData, LARGE_GRAPH_NODES, LargeGraphNotice, LayoutOptions,
    NodeKind, Point, Positions, new_layout, positions_from_text, positions_to_text,
};
// Item 18: the pixel operations and undo/redo history live in `media`; the window only drives them.
use regolith_markdown_media::{
    Annotation as ImageAnnotation, Axis, EditSession, Pixel as ImagePixel, Raster,
    Rect as ImageRect, decode_png, encode_jpegxl, encode_png,
};
use regolith_markdown_pdf_core::{
    Annotation, FitMode, NewPdfAnnotation, OutlineItem, PageImage, PageLink, PdfAnnotationKind,
    PdfBackend, PdfiumBackend, RectF,
};
use regolith_markdown_tasks::{IndexedTask, Weekday};
use regolith_markdown_workspace::CalloutFold;
use regolith_markdown_workspace::{
    ConflictChoice, DocumentId, EventSeq, Geometry, LaunchRequest, OpenedWindow, PrimaryInstance,
    SaveResult, Session, SessionEvent, SessionId, SessionOptions, SplitDirection, TabLayout,
    UnsavedChoice, VaultLayout, ViewId, WindowId, WindowLayout, Workspace, WorkspaceError,
    WorkspaceOptions, new_workspace,
};

actions!(
    regolith,
    [
        SaveNote,
        ShowLocalGraph,
        CycleEditorMode,
        FindInPdf,
        CopyPdfSelection,
        CalloutCollapsed,
        CalloutOpen,
        NewTab,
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
        OpenBases,
        OpenCanvas,
        OpenTemplates,
        OpenProperties,
        OpenDailyNote,
        OpenWeeklyNote,
        OpenMonthlyNote,
        OpenMermaidEditor,
        OpenExcalidraw,
        OpenDrawio
    ]
);

/// A starter scene so the Excalidraw tab has something to draw before the user opens a file (D161, D165).
/// A starter scene built with the real editor's own model and serializer (D161). A hand-written
/// minimal JSON object is rejected by the crate's strict `.excalidraw` reader, so the example is
/// produced from the same types the editor loads.
fn example_excalidraw_scene(p: Palette) -> String {
    use gpui_excalidraw::core::{AppState, ElementOptions, Scene, new_rectangle, new_text};

    // D233/item 6: even a generated starter document takes its ink from the theme, so no colour is
    // written in this file. A fresh theme repaints it the same way it repaints the window.
    let options = ElementOptions {
        stroke_color: format!("#{:06x}", p.accent),
        background_color: format!("#{:06x}", p.surface),
        stroke_width: 2.0,
        ..ElementOptions::default()
    };
    let mut scene = Scene::new();
    // The editor paints scene coordinates in window space; keep the starter inside the centre pane.
    scene.add(new_rectangle(330.0, 270.0, 300.0, 170.0, &options));
    scene.add(new_text(
        380.0,
        330.0,
        "Excalidraw",
        28.0,
        &ElementOptions::default(),
    ));
    gpui_excalidraw::export::scene_to_json(&scene, &AppState::default())
        .unwrap_or_else(|_| r##"{"type":"excalidraw","version":2,"elements":[]}"##.to_string())
}
/// A starter raw draw.io file for the same reason (D163).
const EXAMPLE_DRAWIO: &str = r#"<?xml version="1.0" encoding="UTF-8"?><mxfile host="app.diagrams.net"><diagram name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Start" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" height="60" as="geometry"/></mxCell><mxCell id="3" value="Finish" vertex="1" parent="1"><mxGeometry x="280" y="60" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

/// A top-level menu action. Non-capturing functions so the menu table can be shared by the bar and its dropdown.
type MenuAction = fn(&mut RootView, &mut Window, &mut Context<RootView>);
/// One top-level menu: an id, a label from the catalog, and its rows.
type MenuDef = (MenuId, &'static str, &'static [(&'static str, MenuAction)]);

/// The width of the file tree and the outline together, and the height of the bars above a split: what the centre
/// column gives up, used to turn a divider drag in pixels into a share of the column (REQ-WIN-5). Approximate: the
/// divider follows the pointer to within a few percent.
const SIDE_PANELS_PX: f32 = 520.0;
/// The height of the tab bar, and how far past it (or past the window's edge) a dragged tab must go to leave the
/// window (REQ-WIN-5).
const TAB_BAR_PX: f32 = 36.0;
const TEAR_OFF_PX: f32 = 100.0;
const SPLIT_CHROME_PX: f32 = 120.0;

/// What the window needs to start.
#[derive(Clone)]
pub struct LaunchOptions {
    /// Where this run's log goes; `None` means [`default_log_dir`].
    pub log_dir: Option<PathBuf>,
    /// The folder that is the vault.
    pub vault_root: PathBuf,
    /// Kept for the launch flags: D213 makes every run dark, so this is always true in practice.
    pub dark: bool,
    /// `--dark` was given on the command line: accepted as a no-op now that D213 makes the app dark only.
    pub force_dark: bool,
    /// A fixed appearance for a capture: ignore the user's saved theme file so a screenshot is the
    /// same on every machine. `None` for the real window.
    pub theme_override: Option<ThemeMode>,
}

/// Which dated note the Note menu or a key opens (D151, item 11).
#[derive(Clone, Copy)]
enum DatedNote {
    Daily,
    Weekly,
    Monthly,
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
    /// A deep red made from the accent, for filled primary buttons (D213). Text on it is `on_accent`.
    accent_fill: u32,
    /// The text colour that reads on `accent_fill`: cream on the crimson, near-black on a light accent.
    on_accent: u32,
    /// Text selection and selected-row fill.
    selection: u32,
    /// Yes/confirmed. Green is reserved for this and for nothing else.
    success: u32,
    /// Caution. Amber is reserved for this.
    warning: u32,
    /// Information. Blue is reserved for this.
    info: u32,
    /// The focus ring: cream, so it is never confused with the red accent.
    focus: u32,
}

/// D233: the theme's type, spacing, radius and motion, derived from the token file. One place draws
/// the window's decisions; `sync_kit_theme` maps the same values into GPUI Kit so its components and
/// the hand-built surfaces share one scale.
#[derive(Clone, Copy)]
struct UiMetrics {
    type_scale: [f32; 5],
    spacing: [f32; 5],
    radius: f32,
    motion_ms: [u64; 3],
}

impl UiMetrics {
    fn from_theme(theme: &Theme) -> Self {
        let mut type_scale = [11.0, 13.0, 15.0, 18.0, 24.0];
        let mut spacing = [2.0, 4.0, 8.0, 16.0, 32.0];
        let mut motion_ms = [120, 180, 280];
        for (slot, value) in type_scale.iter_mut().zip(theme.type_scale.iter()) {
            *slot = *value;
        }
        for (slot, value) in spacing.iter_mut().zip(theme.spacing_scale.iter()) {
            *slot = *value;
        }
        for (slot, value) in motion_ms.iter_mut().zip(theme.motion_ms.iter()) {
            *slot = *value as u64;
        }
        Self {
            type_scale,
            spacing,
            radius: theme.radius,
            motion_ms,
        }
    }

    /// A font size from the theme's five-step type scale (0 is smallest).
    fn text(&self, step: usize) -> Pixels {
        px(self.type_scale[step.min(4)])
    }

    /// A length from the theme's five-step spacing scale (0 is smallest).
    fn space(&self, step: usize) -> Pixels {
        px(self.spacing[step.min(4)])
    }
}

/// The label a formatting icon shows on hover (D192). Symbols live on the row; the full name is
/// only drawn by this tooltip, so the row stays compact. Its first frame records how long the wait
/// after the pointer arrived was, and its drop records how long after the pointer left it went away
/// (D220).
struct FormatTooltip {
    text: String,
    palette: Palette,
    /// Which button this tooltip belongs to, as the hover trace names it.
    id: String,
    log: Arc<AppLog>,
    hover: Rc<RefCell<HoverTrace>>,
    logged_show: bool,
}

impl Render for FormatTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.logged_show {
            self.logged_show = true;
            let waited = self
                .hover
                .borrow()
                .shown_after(&self.id, Instant::now())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            self.log.event(
                "perf",
                &format!("tooltip show {} after {waited} ms", self.id),
            );
        }
        div()
            .px(px(6.))
            .py(px(3.))
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .text_color(rgb(self.palette.text))
            .child(self.text.clone())
    }
}

impl Drop for FormatTooltip {
    fn drop(&mut self) {
        let hidden = self
            .hover
            .borrow()
            .hidden_after(&self.id, Instant::now())
            .map(|d| format!("{} ms after the pointer left", d.as_millis()))
            .unwrap_or_else(|| "the pointer never left the button".to_string());
        self.log
            .event("perf", &format!("tooltip hide {}: {hidden}", self.id));
    }
}

/// A theme colour with an alpha byte: the GPUI `rgba` helper takes one packed hex value.
fn alpha(hex: u32, a: u8) -> gpui::Rgba {
    gpui::rgba((hex << 8) | u32::from(a))
}

/// Mix `b` into `a`: `t = 0` is all `a`, `t = 1` is all `b`.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((a >> shift) & 0xff) as f32;
        let b = ((b >> shift) & 0xff) as f32;
        (a + (b - a) * t).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// WCAG relative luminance of an `0xRRGGBB` colour.
fn luma(hex: u32) -> f64 {
    let channel = |c: u32| {
        let c = c as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = channel((hex >> 16) & 0xff);
    let g = channel((hex >> 8) & 0xff);
    let b = channel(hex & 0xff);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The WCAG contrast ratio of two `0xRRGGBB` colours.
fn contrast(a: u32, b: u32) -> f64 {
    let (la, lb) = (luma(a), luma(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn token(theme: &Theme, name: &str) -> u32 {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b))
        .unwrap_or(0x80_80_80)
}

/// D232: a Settings action drawn by the shared component layer, in the app's own tokens rather than
/// the library's defaults. The id is the constructor id, which is the element id the control
/// inventory reports, and the tooltip is the app's measured native one (`InteractiveElement`) because
/// the kit's own tooltip overlay needs a `gpui_component::Root` this window does not mount.
#[derive(Clone, Copy)]
struct KitActionStyle {
    palette: Palette,
    pad: (f32, f32),
    radius: f32,
}

fn kit_action_button(
    id: &'static str,
    label: String,
    style: KitActionStyle,
    cx: &App,
    on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    tip: Option<impl Fn(&mut Window, &mut App) -> AnyView + 'static>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::component::button::{
        Button as KitButton, ButtonCustomVariant, ButtonRounded, ButtonVariants as _,
    };
    let (p, pad) = (style.palette, style.pad);
    let mut button = KitButton::new(id)
        .label(label)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(p.border).into())
                .foreground(rgb(p.text).into())
                .hover(rgb(p.accent_fill).into())
                .active(rgb(p.accent_fill).into()),
        )
        .rounded(ButtonRounded::Size(px(style.radius)))
        .px(px(pad.0))
        .py(px(pad.1))
        .on_hover(on_hover)
        .on_click(on_click);
    // `Button::tooltip` takes text and routes through the kit overlay; this is GPUI's native
    // tooltip, attached to the button's interactivity (the same seam `div().tooltip` uses).
    if let Some(tip) = tip {
        button.interactivity().tooltip(tip);
    }
    button
}

/// D232: a header action (Appearance, Graph, Save) on the shared component layer. `selected` paints
/// the toggled appearance/graph state; `accent` is the always-filled Save action; the hover tint is
/// the deeper accent D213 uses so the cream label stays above 7:1.
struct KitHeaderStyle {
    palette: Palette,
    radius: f32,
}

fn kit_header_button(
    id: &'static str,
    label: String,
    selected: bool,
    accent: bool,
    style: KitHeaderStyle,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::component::button::{
        Button as KitButton, ButtonCustomVariant, ButtonRounded, ButtonVariants as _,
    };
    let p = style.palette;
    let filled = selected || accent;
    KitButton::new(id)
        .label(label)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(if filled { p.accent } else { p.border }).into())
                .foreground(rgb(if filled { p.on_accent } else { p.text }).into())
                .hover(
                    rgb(if filled {
                        mix(p.accent, p.background, 0.5)
                    } else {
                        p.accent_fill
                    })
                    .into(),
                )
                .active(rgb(p.accent_fill).into()),
        )
        .rounded(ButtonRounded::Size(px(style.radius)))
        .px(px(10.))
        .py(px(2.))
        .on_click(on_click)
}

/// D232: an exclusive Settings choice drawn by the shared component layer. A kit `Radio` announces
/// its role and checked state to assistive technology and keeps the label left-aligned at any width;
/// the app's native tooltip is attached to its interactivity, as on the kit buttons.
fn kit_radio_row(
    id: impl Into<gpui::ElementId>,
    label: String,
    checked: bool,
    on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    tip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::component::radio::Radio;
    let row = Radio::new(id)
        .label(label)
        .checked(checked)
        .whitespace_nowrap()
        .w(px(240.))
        .on_hover(on_hover);
    // The radio's own `on_click` only fires when the checked state changes, so clicking the chosen
    // row would log nothing; the app applies every click (and the inventory proves each control),
    // and the checked state still comes from the application on the next render.
    let mut row = StatefulInteractiveElement::on_click(row, on_click);
    row.interactivity().tooltip(tip);
    row
}

/// D209/A.3, D233: map Regolith's palette and metrics into GPUI Kit's semantic theme, so every kit
/// component draws in the application's colours, type, radius and motion instead of the library's
/// defaults. Only the tokens the app actually has are set; the rest keep the kit defaults.
fn sync_kit_theme(cx: &mut App, theme_of_app: &Theme, p: Palette) {
    use gpui_kit::component::Theme as KitTheme;
    // The headless screenshot harness does not run the application's startup, so the kit global may
    // not exist. The app's colours are still applied by the window itself; a kit component simply
    // has no theme to inherit there.
    if !cx.has_global::<KitTheme>() {
        return;
    }
    let c = |hex: u32| -> gpui::Hsla { rgb(hex).into() };
    KitTheme::update(cx, |theme| {
        theme.background = c(p.background);
        theme.foreground = c(p.text);
        theme.muted = c(p.surface);
        theme.muted_foreground = c(p.muted);
        theme.border = c(p.border);
        theme.input = c(p.surface);
        theme.accent = c(p.accent);
        // The bright accent is a background for dark text, not cream (5.55:1 against 3.38:1).
        theme.accent_foreground = c(0x07_02_03);
        theme.primary = c(p.accent_fill);
        theme.primary_hover = c(mix(p.accent, p.background, 0.5));
        theme.primary_active = c(p.accent_fill);
        theme.primary_foreground = c(p.on_accent);
        theme.button_primary = c(p.accent_fill);
        theme.button_primary_hover = c(mix(p.accent, p.background, 0.5));
        theme.button_primary_active = c(p.accent_fill);
        theme.button_primary_foreground = c(p.on_accent);
        theme.selection = c(p.selection);
        theme.success = c(p.success);
        theme.warning = c(p.warning);
        theme.info = c(p.info);
        theme.ring = c(p.focus);
        theme.link = c(p.link);
        theme.danger = c(p.error);
        theme.status_bar = c(p.surface);
        theme.status_bar_border = c(p.border);
        theme.title_bar = c(p.surface);
        theme.title_bar_border = c(p.border);
        theme.tab_bar = c(p.background);
        theme.tab = c(p.surface);
        theme.tab_active = c(p.accent_fill);
        theme.tab_foreground = c(p.muted);
        theme.tab_active_foreground = c(p.on_accent);
        // The app's one font, registered before the first window (D125, D181).
        theme.font_family = "CommitMono".into();
        theme.mono_font_family = "CommitMono".into();
        // D233: type, radius and motion come from the same token file as the colours.
        let metrics = UiMetrics::from_theme(theme_of_app);
        theme.font_size = metrics.text(2);
        theme.radius = px(metrics.radius);
        theme.radius_lg = px(metrics.radius * 2.0);
        theme.mono_font_size = metrics.text(1);
        theme.motion.duration_fast = Duration::from_millis(metrics.motion_ms[0]);
        theme.motion.duration_normal = Duration::from_millis(metrics.motion_ms[1]);
        theme.motion.duration_slow = Duration::from_millis(metrics.motion_ms[2]);
    });
}

fn palette_of(theme: &Theme) -> Palette {
    let background = token(theme, "background");
    let text = token(theme, "text");
    let accent = token(theme, "accent");
    // D213/D233: filled actions use a deep tint of the brand, not the bright red at full strength.
    // The foreground is whichever of the theme's own text and background reads better on it, so a
    // custom accent cannot produce unreadable button text and no colour is written here.
    let accent_fill = mix(accent, background, 0.6);
    let on_accent = if contrast(text, accent_fill) >= contrast(background, accent_fill) {
        text
    } else {
        background
    };
    Palette {
        background,
        surface: token(theme, "surface"),
        text,
        muted: token(theme, "text-muted"),
        accent,
        border: token(theme, "border"),
        link: token(theme, "link"),
        error: token(theme, "error"),
        accent_fill,
        on_accent,
        selection: token(theme, "selection"),
        success: token(theme, "ansi-2"),
        warning: token(theme, "ansi-3"),
        info: token(theme, "ansi-4"),
        focus: token(theme, "focus-ring"),
    }
}

/// The themes the window can pick from. D213: the built-in is the one dark theme; a custom token file,
/// when present and valid, is placed first and wins.
fn available_themes(custom: Option<&Theme>) -> Vec<Theme> {
    match custom {
        Some(theme) => {
            let mut themes = vec![theme.clone()];
            themes.extend(
                builtin_themes()
                    .into_iter()
                    .filter(|t| t.kind != theme.kind),
            );
            themes
        }
        None => builtin_themes(),
    }
}

/// A block's card in the note (6.18.12 WP 8, REQ-BLK-13, REQ-BLK-8): its text alternative, its
/// removal badge and a refreshing mark while a newer drawing is on its way.
struct BlockCard {
    /// The card's stable id: its element id and its key in the accessibility tree (REQ-QRY-14).
    id: SharedString,
    state: CardState,
    /// The "refreshing" mark, from the message catalog (REQ-SET-4).
    refreshing_label: String,
    /// The queue of clicks, performed by the window (REQ-QRY-10, REQ-TASK-6, REQ-TOC-1).
    actions: Rc<RefCell<Vec<CardAction>>>,
    /// The window's text color, `0xRRGGBB`: a card's text is drawn in it whatever the text style around it says.
    ink: u32,
    /// Logs each queued row click, so a capture can show that a query row or task checkbox was reached (item 26).
    log: std::sync::Arc<crate::applog::AppLog>,
    /// Wakes the window when a row is clicked, so the queued action is performed on the very next frame (item 26).
    root: WeakEntity<RootView>,
}

/// The accessibility role of a card (REQ-BLK-13, REQ-QRY-14), from the role word `BlockOutput::role`
/// gives: a query list is a list, a query table is a table, a count is a status, a failed block is an
/// alert, and a picture is an image with its text alternative as its label.
pub fn accessible_role(role: &str) -> Role {
    match role {
        "list" => Role::List,
        "table" => Role::Table,
        "status" => Role::Status,
        "alert" => Role::Alert,
        "document" => Role::Document,
        _ => Role::Image,
    }
}

impl Render for BlockCard {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let is_table = self.state.role == "table";
        let is_list = self.state.role == "list";
        // Every element that carries a role needs a stable id (gpui's StatefulInteractiveElement). The
        // card's label is its text alternative, which already says the counts ("Table with 4 rows and
        // 4 columns"), so a screen reader announces them before the rows.
        let mut card = div()
            .id(self.id.clone())
            .role(accessible_role(self.state.role))
            .aria_label(self.state.alt.clone())
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            // The card is as tall as the editor reserved for it (D109); what does not fit is cut, not drawn over the
            // text that follows.
            .h(px(self.state.height))
            .text_color(rgb(self.ink))
            .overflow_hidden();
        // A picture is drawn as an image (SVG, 6.18.9); the text alternative stays for screen readers.
        match &self.state.picture {
            Some(svg) => {
                let picture = img(Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    svg.clone().into_bytes(),
                )))
                .w_full()
                .h(px(picture_box(&self.state)))
                .object_fit(ObjectFit::Contain);
                card = card.child(picture);
            }
            None => card = card.child(self.state.alt.clone()),
        }
        if let Some(badge) = &self.state.badge {
            card = card.child(badge.clone());
        }
        if self.state.refreshing {
            card = card.child(self.refreshing_label.clone());
        }
        // Element ids only need to be unique among siblings of this card; a running number does that.
        let mut serial = 0usize;
        // The columns of a table line up: each is as wide as its longest cell.
        let widths = if is_table {
            column_widths(&self.state.columns, &self.state.rows)
        } else {
            Vec::new()
        };
        let column = |i: usize| px(widths.get(i).copied().unwrap_or(80.0));
        if is_table && !self.state.columns.is_empty() {
            serial += 1;
            let mut header = div()
                .id((self.id.clone(), serial))
                .role(Role::Row)
                .flex()
                .flex_row()
                .gap_2();
            for (i, name) in self.state.columns.iter().enumerate() {
                serial += 1;
                header = header.child(
                    div()
                        .id((self.id.clone(), serial))
                        .role(Role::ColumnHeader)
                        .flex_none()
                        .w(column(i))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(name.clone()),
                );
            }
            card = card.child(header);
        } else if !self.state.columns.is_empty() {
            card = card.child(join_cells(&header_cells(
                &self.state.columns,
                &self.state.rows,
            )));
        }
        // The state holds only the rows that fit, and a last row saying how many were left out.
        for row in &self.state.rows {
            serial += 1;
            let mut line = div()
                .id((self.id.clone(), serial))
                .role(if is_table {
                    Role::Row
                } else if is_list {
                    Role::ListItem
                } else {
                    Role::Group
                })
                .flex()
                .flex_row()
                .gap_2();
            if let Some(action) = &row.toggle {
                let queue = Rc::clone(&self.actions);
                let action = action.clone();
                let log = self.log.clone();
                let root = self.root.clone();
                let mark = if row.done { "☑" } else { "☐" };
                line = line.child(div().child(mark).on_mouse_down(
                    MouseButton::Left,
                    move |_, _, cx| {
                        log.event("block", "task checkbox clicked");
                        queue.borrow_mut().push(action.clone());
                        if let Some(root) = root.upgrade() {
                            root.update(cx, |_, cx| cx.notify());
                        }
                    },
                ));
            }
            let mut text = if is_table && row.cells.len() > 1 {
                // A table row: one cell per column, each a cell of the row for assistive technology.
                let mut cells = div().flex().flex_row().gap_2();
                for (i, cell) in row.cells.iter().enumerate() {
                    serial += 1;
                    cells = cells.child(
                        div()
                            .id((self.id.clone(), serial))
                            .role(Role::Cell)
                            .flex_none()
                            .w(column(i))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(cell.clone()),
                    );
                }
                cells
            } else {
                div().child(join_cells(&row.cells))
            };
            if let Some(action) = &row.open {
                let queue = Rc::clone(&self.actions);
                let action = action.clone();
                let log = self.log.clone();
                let root = self.root.clone();
                text = text.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    log.event("block", "query row clicked");
                    queue.borrow_mut().push(action.clone());
                    if let Some(root) = root.upgrade() {
                        root.update(cx, |_, cx| cx.notify());
                    }
                });
            }
            card = card.child(line.child(text));
        }
        card
    }
}

/// The workspace of this process, shared by every window (D99, D101). The UI is one thread, so a `RefCell` is enough;
/// no borrow is ever held across a call that can reach it again (`with_session` takes a closure for that reason).
pub type SharedWorkspace = Rc<RefCell<Box<dyn Workspace>>>;

/// The process's open windows by their workspace id, to focus one, hand it a tab, or open a note in it (REQ-WIN-4,
/// REQ-WIN-5).
type WindowRegistry =
    Rc<RefCell<std::collections::HashMap<WindowId, gpui::WindowHandle<RootView>>>>;

/// The current layout of every window of the process, with the session each belongs to, so a vault's layout file
/// holds only its own windows (REQ-WIN-6, REQ-WIN-7).
type LayoutMap = Rc<RefCell<std::collections::BTreeMap<WindowId, (SessionId, WindowLayout)>>>;

/// Milliseconds since the process started: the clock the session's focus and snapshot timers use.
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A window's place and size, for the layout file (REQ-WIN-6).
fn geometry_of(window: &Window) -> Geometry {
    let (b, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    Geometry {
        x: f32::from(b.origin.x) as i32,
        y: f32::from(b.origin.y) as i32,
        width: f32::from(b.size.width).max(0.0) as u32,
        height: f32::from(b.size.height).max(0.0) as u32,
        maximized,
    }
}

/// What a window is given by the process to start: the shared workspace and the result of opening its vault in it.
struct Shared {
    ws: SharedWorkspace,
    opened: Result<OpenedWindow, WorkspaceError>,
    /// The layout saved for this window, to restore (AC-WIN-5).
    restore: Option<WindowLayout>,
    /// The current layout of every window of the process, so one save writes them all (REQ-ED-13).
    layouts: LayoutMap,
    /// The process's windows (shared).
    windows: WindowRegistry,
}

/// The second pane of a split (REQ-WIN-5, D99). The window's `tabs` always hold the focused pane, so everything that
/// works on the active tab works on the focused pane; focusing the other pane swaps the two lists.
/// A divider drag in progress: the first pane's share and the pointer position (along the split) when it began.
#[derive(Clone, Copy)]
struct DividerDrag {
    start_ratio: f32,
    start_pos: f32,
}

/// The rename command's state (REQ-VLT-7, REQ-WIN-8): the path being typed, and the plan once it was shown.
struct RenameState {
    from: VaultPath,
    text: String,
    plan: Option<RenamePlan>,
    error: Option<String>,
}

/// Which text-box overlay is open (D121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayKind {
    Search,
    Switch,
    Palette,
    Slash,
}

/// A text box and the list under it. The box is an [`Entity<TextBox>`] so typing and input methods
/// behave exactly as in a note (D121); the rows are plain data from `overlays.rs`.
struct OverlayState {
    kind: OverlayKind,
    input: Entity<TextBox>,
    rows: Vec<OverlayRow>,
    selected: usize,
}

/// An action from a text box that needs a `Window` to finish (D121).
enum Deferred {
    OpenNote(VaultPath, Option<usize>),
    /// A cross-vault link followed from the editor, which has no `Window` in its event callback (item 16).
    OpenForeignNote {
        path: PathBuf,
    },
    Command(String),
}

struct OtherPane {
    tabs: TabList<NoteTab>,
    direction: SplitDirection,
    /// The first (left or top) pane's share of the column.
    ratio: f32,
    /// `RootView::tabs` currently holds the second (right or bottom) pane.
    focused_is_second: bool,
}

/// The note a tab shows: its document in the session, this tab's view of it, and what the sync layer needs to keep
/// the editor's text and the document's text in step (REQ-WIN-1, REQ-WIN-2, D101).
struct OpenNote {
    path: VaultPath,
    doc: DocumentId,
    view: ViewId,
    /// Offsets of the document's text against the editor's text (identity unless the file has CRLF breaks).
    map: CrMap,
    /// The document version the editor's text is at; a newer one means the editor must load the text again.
    version: Version,
}

/// What a right-click menu acts on (A3, owner item 7).
#[derive(Clone, Debug)]
struct ContextTarget {
    path: String,
    heading: String,
    offset: usize,
    row: Vec<usize>,
}

/// An open right-click menu (A3).
#[derive(Clone, Debug)]
struct ContextMenuState {
    x: f32,
    y: f32,
    target: ContextTarget,
}

/// The actions on an Outline context menu (item 7). Each performs a real operation; none is a placeholder.
#[derive(Clone, Copy, Debug)]
enum ContextAction {
    Jump,
    OpenNoteTab,
    OpenSplitRight,
    OpenSplitDown,
    CopyLink,
    CopyPath,
    RevealInTree,
    InsertLink,
    ToggleFold,
    Rename,
    Print,
    CopyHeading,
    /// Open the note's version history (item 1).
    History,
    /// Move the note to the recycle bin (item 8).
    TrashNote,
}

/// One frontmatter property shown in the Properties panel (item 23). `lines` is the exact byte range a targeted
/// edit replaces, from the syntax scanner, so changing one value never rewrites the rest of the note (P2, INV-NOWRITE).
struct PropertyRow {
    key: String,
    kind: String,
    value: String,
    lines: std::ops::Range<usize>,
}

/// The state of the Properties panel, including the single-line editor for the selected value.
struct PropertyState {
    rows: Vec<PropertyRow>,
    selected: Option<usize>,
    input: Option<Entity<crate::textbox::TextBox>>,
}

/// One row of a navigation panel (backlinks, tags, tasks). Clicking it opens `path` at `line` (items 21/22/25).
#[derive(Clone, Debug)]
struct PanelRow {
    label: String,
    detail: String,
    path: String,
    line: usize,
}

/// The active annotation tool of the image editor (item 18). Each variant maps to a `media::Annotation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageTool {
    None,
    Line,
    Rectangle,
    Ellipse,
    Pen,
    Highlighter,
    Soften,
    Pixelate,
    Marker,
    Text,
}

/// A placed text label the image editor can still select, move and restyle (REQ-IMG-4, D231).
///
/// Placing it was one undo step. `base` is the image before the label, so a drag or a style change
/// redraws the label over that base and amends the same step instead of stacking one step per mouse
/// move. Once any other operation runs, the label is part of that operation's result and there is no
/// anchor any more.
struct TextAnchor {
    base: Raster,
    text: String,
    /// The left end of the baseline in raster pixels.
    at: (f32, f32),
    size: f32,
    color: ImagePixel,
}

impl TextAnchor {
    fn annotation(&self) -> ImageAnnotation {
        ImageAnnotation::Text {
            at: self.at,
            text: self.text.clone(),
            size: self.size,
            color: self.color,
        }
    }

    fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        regolith_markdown_media::text_box(&self.text, self.at, self.size)
    }

    fn contains(&self, p: (f32, f32)) -> bool {
        self.bounds()
            .is_some_and(|(x, y, w, h)| p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h)
    }

    /// Redraw the label over `base` at its current place, amending the placement's undo step.
    fn redraw(&self, session: &mut EditSession) {
        let mut next = self.base.clone();
        regolith_markdown_media::draw(&mut next, &self.annotation());
        session.amend_last(next);
    }
}

/// The state of the OCR tab (item 19). `ocrs` loads its two models from files the user supplies; the engine is
/// kept after the first run so a second extraction does not reload them.
struct OcrState {
    /// The text read from the last image, empty before the first run.
    text: String,
    /// What happened, shown even when no model is configured.
    status: String,
    /// The image the text came from.
    path: Option<VaultPath>,
}

/// A note read through an ordinary link to a Markdown file on disk (D172). It is shown read-only: the window
/// keeps the session of its own vault, and editing a foreign file would need a second session with its own
/// watcher and index.
struct ForeignNoteState {
    /// The absolute path of the linked file.
    path: PathBuf,
    /// The file's text at open time.
    text: String,
}

/// What a toolbar button does (item 18).
#[derive(Clone, Copy)]
enum ImageAction {
    Transform(&'static str),
    Tool(ImageTool),
}

/// A PDF edit button in the viewer's edit bar (item 17, D160).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfEditOp {
    DeletePage,
    CropPage,
    AddText,
    AddHighlight,
    AddInk,
    AddSquare,
    AddUnderline,
    AddPopup,
    DeleteAnnotation,
    Flatten,
    Attach,
    Detach,
    CopyPages,
    FormFields,
}

/// A group of related PDF edit commands with one direct button and a small dropdown (D171).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PdfToolCluster {
    Page,
    Markup,
    Objects,
}

/// The state of the image editor tab (item 18). The pixel operations come from `media::edit`; this keeps the
/// in-memory session and draws its current raster. Nothing is written to the vault: use **Save a copy** to
/// export the result to a new file.
struct ImageEditorState {
    path: VaultPath,
    session: regolith_markdown_media::EditSession,
    tool: ImageTool,
    /// The first corner/point of a pending drag, in raster pixels.
    drag_from: Option<(f32, f32)>,
    /// Points collected by a freehand stroke.
    points: Vec<(f32, f32)>,
    /// Where the drawn image starts in window coordinates and how much it is scaled, captured each frame by a
    /// canvas so a click can be mapped back to a raster pixel.
    origin: std::rc::Rc<std::cell::RefCell<(f32, f32)>>,
    scale: f32,
    /// The label the text tool can still move or restyle, if placing it is still the last step.
    text_anchor: Option<TextAnchor>,
    /// While the pointer drags a placed label: its offset from the label's baseline start.
    text_drag: Option<(f32, f32)>,
    /// The label source, created the first time the text tool is chosen.
    text_input: Option<Entity<crate::textbox::TextBox>>,
    /// Em size for the next label and for the selected one.
    text_size: f32,
    /// Colour for the next label and for the selected one.
    text_color: ImagePixel,
}

/// One card on the canvas: a free-positioned note with stable links (item 12).
#[derive(Clone, Debug)]
struct CanvasCard {
    id: u64,
    x: f32,
    y: f32,
    text: String,
}

/// An arrow between two canvas cards (item 12).
#[derive(Clone, Copy, Debug)]
struct CanvasArrow {
    from: u64,
    to: u64,
}

/// The state of the canvas tab (item 12). Cards and arrows are kept in memory; no note is written.
#[derive(Default)]
struct CanvasState {
    cards: Vec<CanvasCard>,
    arrows: Vec<CanvasArrow>,
    next_id: u64,
    selected: Option<u64>,
    /// The first card of a pending link, set by the Link button.
    link_from: Option<u64>,
    /// The card being dragged, the pointer's start position and the card's start position (all window pixels).
    drag: Option<(u64, f32, f32, f32, f32)>,
}

/// A frontmatter value as a single line for the Bases table (item 13).
fn property_text(value: &regolith_markdown_syntax::PropertyValue) -> String {
    use regolith_markdown_syntax::PropertyValue as V;
    match value {
        V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
        V::List(items) => items.join(", "),
        V::Number(n) => n.to_string(),
        V::Checkbox(b) => b.to_string(),
    }
}

/// Shared state for the navigation-panel tabs.
#[derive(Default)]
struct PanelState {
    rows: Vec<PanelRow>,
    selected: Option<usize>,
}

/// The state of an attachment tab (item 4): a non-note file from the vault, shown on its own rather than buried
/// in the file tree or rendered as a note.
struct AttachmentState {
    path: VaultPath,
    bytes: Vec<u8>,
    error: Option<String>,
}

/// The state of the Trash tab (item 8).
#[derive(Default)]
struct TrashState {
    entries: Vec<crate::trash::TrashEntry>,
    selected: Option<usize>,
}

/// The state of an open version-history tab (item 1): the note being inspected, the view whose buffer a
/// restore replaces, the entries and the selected version's read-only preview.
struct HistoryState {
    path: VaultPath,
    source_view: ViewId,
    entries: Vec<regolith_markdown_vcs::HistoryEntry>,
    /// A failed list read is not an empty history.
    load_error: Option<String>,
    selected: Option<usize>,
    preview: Option<String>,
    /// A failed preview read is not a version with no text.
    preview_error: Option<String>,
}

/// Policy refusals are reported by the session's `VcsRefused` event. The pane still makes a failed read
/// visible without logging or presenting it as a successful empty result.
fn history_read_error(action: &str, error: &WorkspaceError) -> String {
    if matches!(
        error,
        WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_))
    ) {
        "Git history is unavailable.".to_string()
    } else {
        format!("Could not {action} version history: {error:?}")
    }
}

/// A top-level menu (A2). Menus are visible so the app's commands are discoverable, not only bound to keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuId {
    File,
    Edit,
    View,
    Note,
    Vault,
    Settings,
}

/// What a tab shows. A view (graph, PDF, and later settings/history/trash) is a first-class tab, not a mode
/// that replaces the note (owner order 2026-11-23; `/workspace/UNFINISHED_WORK.md` A1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum TabView {
    #[default]
    Note,
    Graph,
    Pdf,
    Settings,
    History,
    Trash,
    Attachment,
    Backlinks,
    Tags,
    Tasks,
    Templates,
    Properties,
    Bases,
    Canvas,
    ImageEditor,
    Ocr,
    /// A read-only note reached through an ordinary link to a Markdown file on disk (D172).
    CrossVault,
    /// The native visual Mermaid editor (D164).
    MermaidEditor,
    /// An Excalidraw scene viewed natively (D161, D165).
    Excalidraw,
    /// A draw.io SVG or raw file viewed natively (D163).
    Drawio,
}

/// One tab: its note, its editor (with its own undo history and caret), whether its text has unsaved changes, and
/// its scroll position (REQ-WIN-2, BV-2).
struct NoteTab {
    open: Option<OpenNote>,
    editor: Entity<EditorState>,
    scroll: ScrollHandle,
    /// The PDF in this tab's pane, while another tab is active (REQ-WIN-5; the active tab's is `RootView::pdf`).
    pdf: Option<PdfPane>,
    /// The graph in this tab's pane, while another tab is active (A1). The active tab's is `RootView::graph`.
    graph: Option<GraphView>,
    /// This tab's version-history state, while another tab is active (item 1).
    history: Option<HistoryState>,
    /// This tab's Trash state, while another tab is active (item 8).
    trash: Option<TrashState>,
    /// This tab's attachment state, while another tab is active (item 4).
    attachment: Option<AttachmentState>,
    /// This tab's diagram document, while another tab is active (D151, D163, D164).
    diagram: Option<crate::diagramtab::DiagramState>,
    /// This tab's navigation-panel rows, while another tab is active (items 21/22/25).
    panel: Option<PanelState>,
    /// This tab's read-only cross-vault note, while another tab is active (D172, D180 audit).
    foreign: Option<ForeignNoteState>,
    /// What this tab shows (A1).
    view: TabView,
    /// This tab's folded outline entries, while another tab is active (the active tab's is `RootView::collapsed`).
    collapsed: BTreeSet<Vec<usize>>,
}

/// The steps a graph is laid out with when it opens (REQ-GRPH-3).
const GRAPH_STEPS: u32 = 300;
/// How often an open graph brings the index up to date with the folder (REQ-GRPH-4). `[A]`.
const GRAPH_CHECK_EVERY: Duration = Duration::from_secs(5);
/// The map's size in pixels, and the margin kept around the nodes.
const MAP_WIDTH: f32 = 960.0;
const MAP_HEIGHT: f32 = 640.0;
const MAP_MARGIN: f32 = 40.0;

/// A command listed in the palette and the toolbar (REQ-CMD-1, REQ-CMD-2).
fn command(id: &str, label: &str, binding: Option<&str>) -> CommandSpec {
    CommandSpec {
        id: id.to_string(),
        label: label.to_string(),
        default_binding: binding.map(str::to_string),
        enabled_when: regolith_markdown_app_model::EnabledWhen {
            requires: vec!["note.open".to_string()],
            excludes: Vec::new(),
        },
    }
}

/// The window's command registry with the local-graph command registered (REQ-GRPH-2, REQ-CMD-1). The handler
/// counts dispatches; the window reads the count right after dispatching, so the work stays on the UI thread.
fn graph_registry() -> (Box<dyn Registry>, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    let mut registry = new_registry();
    // The registry refuses a duplicate id; this command is registered once, so the result is ignored.
    let _ = registry.register(
        graphview::local_graph_command_spec(),
        Box::new(move |_surface| {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    );
    let mut specs = vec![
        command("view.search", "Search in this vault", Some("Mod+Shift+F")),
        command("view.quick_switch", "Go to note", Some("Mod+P")),
        command(
            "view.command_palette",
            "Command palette",
            Some("Mod+Shift+P"),
        ),
        command("view.formatting", "Formatting toolbar", Some("Mod+Alt+B")),
        command("view.slash_menu", "Insert block", Some("Mod+Alt+I")),
        crate::print::print_command_spec(),
    ];
    specs.extend(crate::contract::block_insert_commands());
    // Item 12: the menu rows are commands too. Their ids, labels and handlers come from the one
    // `menu_definitions` table the menu bar draws, so the palette and the menus cannot drift.
    let catalog = english_catalog();
    for (_, _, rows) in RootView::menu_definitions() {
        for (id, _) in rows {
            let label = lookup(&catalog, id).unwrap_or(id).to_string();
            specs.push(command(id, &label, None));
        }
    }
    // D192: the palette offers every button on the row, under the same hover label. The block
    // insert commands above already register their own ids.
    for b in format_buttons() {
        if b.id.starts_with("block.") {
            continue;
        }
        let label = lookup(&catalog, b.label_key).unwrap_or(b.id).to_string();
        specs.push(command(b.id, &label, None));
    }
    for spec in specs {
        let _ = registry.register(spec, Box::new(|_surface| {}));
    }
    (registry, requests)
}

/// What a pointer drag over the graph map is doing (REQ-GRPH-6). `last` is the pointer's last window position.
/// `moved` says whether it has moved, which tells a drag from a click.
#[derive(Clone, Debug, PartialEq)]
enum GraphDrag {
    Pan {
        last: (f32, f32),
        moved: bool,
    },
    Node {
        id: String,
        last: (f32, f32),
        moved: bool,
    },
}

/// The open graph view (REQ-GRPH-1 to 8): its data, the layout of its nodes, the node under the pointer and
/// whether the list is shown rather than the map.
struct GraphView {
    data: GraphData,
    /// Where each node is, from the last layout that finished (REQ-GRPH-3).
    positions: Positions,
    hovered: Option<String>,
    list: bool,
    /// Which notes the graph shows: the whole vault or the neighbourhood of one (REQ-GRPH-2).
    scope: graphview::Scope,
    /// Counts layout requests, so a layout that finishes late is not applied over a newer one (REQ-GRPH-4).
    generation: u64,
    /// Stops the layout that is running, when a newer one starts or the graph closes (REQ-GRPH-3).
    cancel: CancelToken,
    /// A layout is running on a worker thread (REQ-GRPH-3).
    pending: bool,
    /// Pan and zoom of the map (REQ-GRPH-6).
    viewport: Viewport,
    /// Nodes the user dragged, in layout units. They are kept across refreshes (REQ-GRPH-6).
    pins: std::collections::BTreeMap<String, Point>,
    /// The node the keyboard steps around, and the node it is on (REQ-GRPH-8).
    anchor: Option<String>,
    focus: Option<String>,
    /// The drag in progress, if any (REQ-GRPH-6).
    drag: Option<GraphDrag>,
    /// The index version the graph was last built from (REQ-GRPH-4).
    index_version: u64,
    /// What the user chose to show (REQ-GRPH-1).
    filter: graphfilter::FilterState,
    /// The large-graph default, when it applied to the last build (REQ-GRPH-7).
    notice: Option<LargeGraphNotice>,
    /// The note under the pointer and its first lines, for the hover preview (REQ-GRPH-6).
    preview: Option<(String, String)>,
    /// The text and tag filter boxes, made the first time the filter row opens (D95).
    text_box: Option<Entity<TextBox>>,
    tag_box: Option<Entity<TextBox>>,
    /// Whether the filter row is showing.
    filters_open: bool,
}

/// Lays a graph out from the previous positions, so nodes that stay keep their place (REQ-GRPH-3, REQ-GRPH-4).
/// Runs on a worker thread; the layout object is created and dropped there.
fn layout_positions(data: &GraphData, previous: &Positions, cancel: &CancelToken) -> Positions {
    let previous = if previous.is_empty() {
        None
    } else {
        Some(previous)
    };
    let mut layout = new_layout(data, previous, &LayoutOptions::default());
    layout.run(cancel, GRAPH_STEPS);
    let mut positions = layout.positions();
    // The force layout can leave a dense hub collapsed into a blob (owner item 3). Give every node room for its
    // circle before the view scales the layout up; the separation is deterministic and bounded.
    graphview::separate_positions(&mut positions, 34.0, 8);
    positions
}

/// The cached layout of a graph (REQ-GRPH-7), or `None` when there is none or it is damaged. It is derived data
/// under `.regolith/cache/`, so it is only ever a starting point for the layout.
fn read_layout_cache(root: &std::path::Path, key: &str) -> Option<Positions> {
    let text = std::fs::read_to_string(root.join(graphnav::layout_cache_rel_path(key))).ok()?;
    let positions = positions_from_text(&text);
    (!positions.is_empty()).then_some(positions)
}

/// Writes a finished layout to the cache (REQ-GRPH-7). A failure is ignored: the cache is disposable.
fn write_layout_cache(root: &std::path::Path, key: &str, positions: &Positions) {
    let path = root.join(graphnav::layout_cache_rel_path(key));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, positions_to_text(positions));
}

/// The block settings for a vault (REQ-BLK-3, REQ-QRY-7): the drawing timeout and the default row limit. The vault's
/// `.regolith/settings.toml` is read first, then the user's `settings.toml`, then the defaults. A file that is absent is
/// normal; a file that does not parse is logged and skipped.
fn load_block_settings(root: &std::path::Path, log: &AppLog) -> (Duration, usize) {
    let mut layers: Vec<Box<dyn regolith_markdown_app_model::SettingsDoc>> = Vec::new();
    let paths = [
        Some(root.join(".regolith").join("settings.toml")),
        user_settings_path(),
    ];
    for path in paths.into_iter().flatten() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match regolith_markdown_app_model::parse_settings(&text) {
            Ok(doc) => layers.push(doc),
            Err(e) => log.event(
                "settings",
                &format!("{} was not read: {e:?}", path.display()),
            ),
        }
    }
    layers.push(regolith_markdown_app_model::default_settings());
    let refs: Vec<&dyn regolith_markdown_app_model::SettingsDoc> =
        layers.iter().map(|l| l.as_ref()).collect();
    let timeout = regolith_markdown_app_model::block_timeout_ms(&refs)
        .map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
    let limit = regolith_markdown_app_model::query_limit_default(&refs)
        .unwrap_or(regolith_markdown_blocks::query::DEFAULT_LIMIT);
    (timeout, limit)
}

/// A window point as plain pixels.
fn window_point(p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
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
                let fit = graphview::fit(&g.positions, MAP_WIDTH, MAP_HEIGHT, MAP_MARGIN);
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
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let loaded = (|| -> Result<Theme, String> {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let theme = theme_from_toml(&text).map_err(|e| format!("{e:?}"))?;
                let problems = validate_theme(&theme);
                if problems.is_empty() {
                    Ok(theme)
                } else {
                    Err(format!("the file has problems: {problems:?}"))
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
        let theme_id = theme.id.clone();
        self.dark = true;
        self.palette = palette;
        self.metrics = UiMetrics::from_theme(&theme);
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
        // The card views are made again with the cards; the editor reads them on its next layout.
        self.block_views.borrow_mut().clear();
        self.cards.clear();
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
            g.viewport.zoom_at(
                factor,
                MAP_WIDTH / 2.0,
                MAP_HEIGHT / 2.0,
                MAP_WIDTH,
                MAP_HEIGHT,
            );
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

/// One page's picture as the window drew it, at the zoom it was made for (REQ-PDF-1).
struct PageDrawn {
    zoom_percent: u32,
    width: u32,
    height: u32,
    image: Arc<RenderImage>,
}

/// The PDF open in the pane (REQ-PDF-1): its path, the viewer state, and the pictures already made.
struct PdfPane {
    path: VaultPath,
    view: PdfView,
    images: std::collections::HashMap<usize, PageDrawn>,
    /// What the user has typed into the password field (REQ-PDF-1). Never logged, and cleared after each attempt.
    password: String,
    /// The Find bar's text box, made the first time the bar is opened, and whether the bar is showing (REQ-PDF-2).
    find: Option<Entity<TextBox>>,
    find_open: bool,
    /// Why this file cannot be searched or selected, when the engine has no text layer for it (read once, on open).
    no_text: Option<String>,
    /// Where each drawn page is on the screen, written while the page is painted, so a mouse position can be turned
    /// into a point of the page.
    page_bounds: Rc<RefCell<std::collections::HashMap<usize, Bounds<gpui::Pixels>>>>,
    /// Whether the left button went down on a page and has not come up (a selection is being dragged).
    dragging: bool,
    /// Highlights from the sidecar next to the PDF (REQ-PDF-2, D14). They are drawn on the pages; the
    /// PDF itself is never changed.
    annotations: Vec<Annotation>,
    /// Why the sidecar could not be read, if it could not.
    annotation_error: Option<String>,
    /// Whether the outline panel is showing (REQ-PDF-2).
    outline_open: bool,
    /// Whether the form-field editor panel is showing (D170).
    form_open: bool,
    /// One text box per editable form field, with the field name it writes (D170).
    form_inputs: Vec<(String, Entity<TextBox>)>,
    /// What the last field write did, shown beside the boxes.
    form_status: Option<String>,
}

impl PdfPane {
    fn new(path: VaultPath, view: PdfView) -> PdfPane {
        let no_text = view.text_unavailable();
        PdfPane {
            path,
            view,
            images: std::collections::HashMap::new(),
            password: String::new(),
            find: None,
            find_open: false,
            no_text,
            page_bounds: Rc::new(RefCell::new(std::collections::HashMap::new())),
            dragging: false,
            annotations: Vec::new(),
            annotation_error: None,
            outline_open: false,
            form_open: false,
            form_inputs: Vec::new(),
            form_status: None,
        }
    }
}

/// The PDF engine (D120, D159): PDFium is required. If its library cannot be loaded the app is broken for PDFs;
/// there is no silent fallback to a backend with fewer features. The reason is kept for the log and for the pane.
struct PdfEngine {
    backend: Option<Box<dyn PdfBackend>>,
    broken: Option<String>,
}

fn pdf_engine() -> &'static PdfEngine {
    static ENGINE: std::sync::OnceLock<PdfEngine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| match PdfiumBackend::new() {
        Ok(backend) => PdfEngine {
            backend: Some(Box::new(backend)),
            broken: None,
        },
        Err(reason) => PdfEngine {
            backend: None,
            broken: Some(reason),
        },
    })
}

/// Open a PDF with the required backend, or a view that says why the app is broken (D159).
fn open_pdf_view(bytes: &[u8], password: Option<&str>) -> PdfView {
    let engine = pdf_engine();
    match engine.backend.as_deref() {
        Some(backend) => PdfView::open(backend, bytes, password),
        None => PdfView::broken(engine.broken.as_deref().unwrap_or("unknown reason")),
    }
}

/// A coloured rectangle laid over a page. `rect` is in points from the top left of the page and is drawn at `zoom`.
fn page_overlay(rect: &RectF, zoom: f32, colour: u32) -> Div {
    div()
        .absolute()
        .left(px(rect.x * zoom))
        .top(px(rect.y * zoom))
        .w(px(rect.width * zoom))
        .h(px(rect.height * zoom))
        .bg(rgba(colour))
}

/// Turns a page bitmap into the picture the window draws. The bitmap is RGBA and gpui draws BGRA, so red and blue
/// swap. When the window is dark, the page is inverted first (REQ-PDF-1).
fn page_picture(page: &PageImage, dark: bool) -> Option<Arc<RenderImage>> {
    let mut pixels = if dark {
        dark_invert(&page.rgba)
    } else {
        page.rgba.clone()
    };
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(page.width, page.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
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
    /// The tab whose title the pointer went down on; released far from the bar, it becomes a window (REQ-WIN-5).
    tab_drag: Option<crate::tabs::TabId>,
    /// Where the pointer went down on the tab strip. A plain click must not tear a tab into a window;
    /// only a real drag to outside the bar does (D180 audit).
    tab_drag_start: Option<gpui::Point<gpui::Pixels>>,
    rename: Option<RenameState>,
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
    /// Whether the appearance summary is showing.
    appearance_open: bool,
    /// The open text-box overlay: search panel, quick switcher, command palette or slash menu.
    overlay: Option<OverlayState>,
    /// Whether the formatting toolbar is showing (REQ-CMD-2).
    formatting_open: bool,
    /// The top-level menu whose dropdown is open, if any (A2).
    open_menu: Option<MenuId>,
    /// The right-click menu on an Outline row, if any (A3).
    context_menu: Option<ContextMenuState>,
    /// The small dropdown open on a PDF toolbar cluster (D171).
    pdf_tool_menu: Option<PdfToolCluster>,
    /// How long the keyboard must rest before autosave; configurable in Settings (item 6/28).
    autosave_ms: u64,
    /// The open version-history tab, while it is active (item 1).
    history: Option<HistoryState>,
    /// The open Trash tab, while it is active (item 8).
    trash_state: Option<TrashState>,
    /// The open attachment tab, while it is active (item 4).
    attachment: Option<AttachmentState>,
    /// Navigation-panel state: backlinks (21), tags (22), tasks (25). Panels are transient views; their state
    /// lives here rather than in the tab payload and is kept while switching tabs.
    backlinks: Option<PanelState>,
    tags: Option<PanelState>,
    tasks: Option<PanelState>,
    bases: Option<PanelState>,
    canvas: CanvasState,
    image_editor: Option<ImageEditorState>,
    ocr: OcrState,
    /// The read-only note opened through an ordinary file link (D172). The session of the current vault is
    /// never switched: the text is read straight from the linked file.
    foreign_note: Option<ForeignNoteState>,
    /// The open diagram document while its tab is active (D151, D163, D164).
    diagram: Option<crate::diagramtab::DiagramState>,
    /// The real gpui-excalidraw editor for each Excalidraw tab (D161). Keyed by tab id so its scene,
    /// selection and undo history survive a tab switch. Other diagram kinds use `diagram` only.
    excalidraw_editors: HashMap<TabId, Entity<gpui_excalidraw::Editor>>,
    /// The Mermaid source text box (the source side of two-way sync).
    diagram_source_input: Option<Entity<TextBox>>,
    /// The property text box for the selected node's label.
    diagram_property_input: Option<Entity<TextBox>>,
    templates_panel: Option<PanelState>,
    /// The view to insert a chosen template into; captured when the picker opens (item 24).
    template_target_view: Option<ViewId>,
    /// The Properties panel state (item 23).
    properties: Option<PropertyState>,
    /// The note whose frontmatter the Properties panel edits (item 23).
    property_target_view: Option<ViewId>,
    /// Work chosen in a text box that needs the window (opening a note, focusing a new box) is done on
    /// the next frame, where `render` has it.
    deferred: Vec<Deferred>,
    /// When the session was last asked to bring its index up to date for an open graph (REQ-GRPH-4).
    index_checked: Instant,
    files: Vec<VaultPath>,
    tree: FileTreeState,
    /// The file tree is rebuilt only when the file list or the tree state changes, never on every
    /// frame (D188). The version guards against the list being replaced with a different vault.
    files_version: u64,
    tree_rows_cache: Option<(u64, FileTreeState, Arc<Vec<crate::filetree::TreeRow>>)>,
    /// The sidebar's own scroll handle: it lets `render` draw only the rows in the viewport (D188).
    tree_scroll: ScrollHandle,
    /// Coalesces the burst of bounds events a maximize produces into one layout save (D188).
    layout_save_seq: u64,
    /// `pump_session` runs on the 50 ms UI tick, but `Vault::poll_events` walks the whole vault and
    /// The next 30 s safety scan (D191); OS notifications handle ordinary change detection.
    last_vault_poll: Instant,

    /// Startup and slow-path timings go to the app log, so a lag is visible without a profiler (D190).
    session_started: Instant,
    last_perf_log: Instant,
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
    catalog: Catalog,
    status: String,
    log: Arc<AppLog>,
    focus: FocusHandle,
    /// Counts edits, so a pending autosave can tell whether anything changed after it was scheduled.
    edit_seq: u64,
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
    /// The clicks the block cards queued, performed in `render`.
    block_actions: Rc<RefCell<Vec<CardAction>>>,
    /// The graph view, when it is open (REQ-GRPH-1 to 8). It replaces the note in the middle of the window.
    graph: Option<GraphView>,
    /// The command registry; the local-graph command is registered in it (REQ-GRPH-2, REQ-CMD-1).
    registry: Box<dyn Registry>,
    /// Counts dispatches of the local-graph command (see `graph_registry`).
    graph_requests: Arc<AtomicUsize>,
}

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

    fn scroll(&self) -> ScrollHandle {
        self.tab().scroll.clone()
    }

    fn open_ref(&self) -> Option<&OpenNote> {
        self.tab().open.as_ref()
    }

    /// Whether the active tab's document has unsaved changes. The session keeps this (REQ-WIN-1), not the window.
    fn is_dirty(&self) -> bool {
        self.tab_dirty(self.tab())
    }

    fn tab_dirty(&self, tab: &NoteTab) -> bool {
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
        let provider = self.a11y_provider(doc);
        editor.update(cx, |ed, cx| {
            if let Some(provider) = provider {
                ed.set_a11y_provider(provider);
            }
            ed.set_text(editor_text, cx);
            if let Some((anchor, head)) = selection {
                ed.set_selection(anchor, head, cx);
            }
        });
        self.log
            .event("sync", "the editor loaded the document's text again");
        cx.notify();
    }

    /// Give the session what the user did in `source` since the last call: the editor's queued edits become one
    /// transaction on this tab's view (REQ-WIN-2, REQ-ED-11). Returns false when the tab has no document (an empty
    /// tab) or the edits could not be applied, in which case the editor loads the document's text again.
    fn push_editor_edits(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) -> bool {
        if !self.all_tabs().any(|t| t.editor == *source) {
            return false;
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
            return false;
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
        cx.notify();
    }

    /// The editor asked for an undo or a redo; the document's history is in the session (REQ-WIN-2: undo is per
    /// document, so an edit made in another tab of the same note is undone first when it was the last).
    fn host_undo_redo(&mut self, source: &Entity<EditorState>, redo: bool, cx: &mut Context<Self>) {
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
    fn refresh_files(&mut self) {
        let started = Instant::now();
        let files = self.with_session(|s| {
            s.list_files()
                .map(|entries| {
                    entries
                        .into_iter()
                        .filter(|e| e.kind != FileKind::Folder)
                        .map(|e| e.path)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        });
        if let Some(files) = files {
            let changed = files != self.files;
            self.files = files;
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
    fn report_initial_vcs_refusal(&mut self) {
        let refusal = self
            .with_session(|s| {
                s.events_after(EventSeq::default())
                    .into_iter()
                    .find_map(|(_, event)| match event {
                        SessionEvent::VcsRefused(error) => Some(error),
                        _ => None,
                    })
            })
            .flatten();
        if let Some(error) = refusal {
            self.report_vcs_refusal(&error);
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
        }
        let poll_due = now.duration_since(self.last_vault_poll) >= Duration::from_secs(30);
        if poll_due {
            self.last_vault_poll = now;
            let scan_started = Instant::now();
            self.with_session(|s| {
                // Snapshots whose time has come (REQ-WIN-9: per vault, not per window).
                let _ = s.run_due_snapshots(now_ms());
                s.pump();
            });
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
            self.with_session(|s| {
                let _ = s.run_due_snapshots(now_ms());
            });
        }
        let Some(events) = self.with_session(|s| s.events_after(cursor)) else {
            return;
        };
        let Some((last, _)) = events.last() else {
            return;
        };
        self.event_cursor = *last;
        let mut files_changed = false;
        // The paths whose files appeared or vanished in this batch. A modified file that is already
        // in the list changes nothing here, so an ordinary save costs no vault walk (D220).
        let mut list_changes: Vec<VaultPath> = Vec::new();
        let mut docs: BTreeSet<DocumentId> = BTreeSet::new();
        let mut conflicted: Option<DocumentId> = None;
        let mut vcs_refused: Option<VcsError> = None;
        let mut vcs_failed: Option<VcsError> = None;
        for (_, event) in &events {
            match event {
                SessionEvent::FileChanged(path) => list_changes.push(path.clone()),
                SessionEvent::DocumentReloaded(d) | SessionEvent::DocumentMerged(d) => {
                    docs.insert(*d);
                }
                SessionEvent::DocumentConflict(d) => conflicted = Some(*d),
                SessionEvent::VcsRefused(error) => vcs_refused = Some(error.clone()),
                SessionEvent::VcsFailed(error) => vcs_failed = Some(error.clone()),
                _ => {}
            }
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
            self.status = format!("Git is unavailable: {error:?}");
            self.log
                .event("error", &format!("Git operation failed: {error:?}"));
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
        let (queue, views) = (self.blocks.clone(), self.block_views.clone());
        editor.update(cx, |ed, _| {
            ed.set_block_provider(move |kind, source, width| {
                let id =
                    queue
                        .borrow_mut()
                        .request(kind, source, f32::from(width).max(1.0) as u32)?;
                let views = views.borrow();
                views.get(&id).map(|(v, h)| (v.clone(), px(*h)))
            });
        });
        cx.subscribe(
            &editor,
            |this: &mut RootView, source, event: &EditorEvent, cx| {
                this.log.event("editor", event_name(event));
                match event {
                    EditorEvent::Changed => {
                        this.push_editor_edits(&source, cx);
                        this.refresh_outline(cx);
                        this.schedule_autosave(cx);
                        cx.notify();
                    }
                    EditorEvent::SelectionChanged => {
                        this.store_selection(&source, cx);
                        cx.notify();
                    }
                    EditorEvent::UndoRequested => this.host_undo_redo(&source, false, cx),
                    EditorEvent::RedoRequested => this.host_undo_redo(&source, true, cx),
                    EditorEvent::OpenWikiLink(target) => this.follow_wiki_link(target.as_ref(), cx),
                    EditorEvent::OpenLink(url) => {
                        // D184: this offline app never hands a web address to a browser or mail client.
                        // Every other link is a path to a Markdown file: inside this vault it opens normally,
                        // outside it opens read-only (D172).
                        let url: &str = url.as_ref();
                        if url.starts_with("http://") || url.starts_with("https://") {
                            this.status = "External links are disabled in offline mode".to_string();
                            this.log.event("link", "blocked an external URL (offline)");
                            cx.notify();
                        } else {
                            this.follow_file_link(url, cx);
                        }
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
            panel: None,
            foreign: None,
            view: TabView::Note,
            collapsed: BTreeSet::new(),
        });
        self.after_tab_change(window, cx);
        id
    }

    /// Leaving the active tab: its unsaved text is written first (REQ-ED-3). Returns false, and keeps the tab in place,
    /// when the text cannot be written.
    fn leave_active_tab(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_dirty() {
            return true;
        }
        self.save(cx);
        if self.is_dirty() {
            let name = self
                .open_ref()
                .map(|o| o.path.file_name().to_string())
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
        // The pane and the folded outline belong to the tab: the tab being shown brings its own back (REQ-WIN-5).
        let view = self.tab().view;
        let tab = self.tab_mut();
        let (pdf, graph, history, trash, attachment, diagram, panel, foreign, collapsed) = (
            tab.pdf.take(),
            tab.graph.take(),
            tab.history.take(),
            tab.trash.take(),
            tab.attachment.take(),
            tab.diagram.take(),
            tab.panel.take(),
            tab.foreign.take(),
            std::mem::take(&mut tab.collapsed),
        );
        self.pdf = pdf;
        self.graph = graph;
        self.history = history;
        self.trash_state = trash;
        self.attachment = attachment;
        self.diagram = diagram;
        self.put_panel(view, panel);
        self.foreign_note = foreign;
        self.collapsed = collapsed;
        // The index may have changed while the tab was away: rebuild its rows before taking the
        // mutable borrow of the panel state.
        let panel_rows = match view {
            // Backlinks rows need the note the panel was opened for, which is not active now; keep them.
            TabView::Backlinks => None,
            TabView::Tags => Some(self.tag_rows()),
            TabView::Tasks => Some(self.task_rows()),
            TabView::Bases => Some(self.bases_rows()),
            _ => None,
        };
        if let Some(rows) = panel_rows
            && let Some(state) = match view {
                TabView::Backlinks => self.backlinks.as_mut(),
                TabView::Tags => self.tags.as_mut(),
                TabView::Tasks => self.tasks.as_mut(),
                TabView::Bases => self.bases.as_mut(),
                _ => None,
            }
        {
            state.rows = rows;
        }
        self.refresh_outline(cx);
        self.follow_active_note(cx);
        if view == TabView::Note {
            self.editor().update(cx, |ed, cx| ed.focus(window, cx));
        } else {
            // A non-note tab has no editor to focus. Focus the root, or global keys (menus, panel shortcuts)
            // stop resolving because no focused element is in the Root key context (found by XTEST).
            self.focus.focus(window, cx);
        }
        if !self.restoring {
            self.save_layout(false);
        }
        cx.notify();
    }

    /// Put the active tab's panes and folded outline back on the tab, before another tab is shown.
    fn stash_active_tab(&mut self) {
        let view = self.tab().view;
        let panel = self.take_panel(view);
        let foreign = self.foreign_note.take();
        let (pdf, graph, history, trash, attachment, diagram, collapsed) = (
            self.pdf.take(),
            self.graph.take(),
            self.history.take(),
            self.trash_state.take(),
            self.attachment.take(),
            self.diagram.take(),
            std::mem::take(&mut self.collapsed),
        );
        let tab = self.tab_mut();
        tab.pdf = pdf;
        tab.graph = graph;
        tab.history = history;
        tab.trash = trash;
        tab.attachment = attachment;
        tab.diagram = diagram;
        tab.panel = panel;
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

    /// Closes a tab. Closing the active tab saves it first; the tab can be reopened (BV-2). The last tab closing leaves
    /// a new empty one, so the window always has a tab.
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
            self.add_tab(window, cx);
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
        let x = if menu.x + 240.0 > width {
            (menu.x - 240.0).max(0.0)
        } else {
            menu.x
        };
        let y = if menu.y + 380.0 > height {
            (menu.y - 380.0).max(0.0)
        } else {
            menu.y
        };
        let items: [(&str, ContextAction); 14] = [
            ("context.jump", ContextAction::Jump),
            ("context.open_note_tab", ContextAction::OpenNoteTab),
            ("context.open_split_right", ContextAction::OpenSplitRight),
            ("context.open_split_down", ContextAction::OpenSplitDown),
            ("context.copy_link", ContextAction::CopyLink),
            ("context.copy_path", ContextAction::CopyPath),
            ("context.reveal_tree", ContextAction::RevealInTree),
            ("context.insert_link", ContextAction::InsertLink),
            ("context.toggle_fold", ContextAction::ToggleFold),
            ("context.rename", ContextAction::Rename),
            ("context.print", ContextAction::Print),
            ("context.copy_heading", ContextAction::CopyHeading),
            ("context.history", ContextAction::History),
            ("context.trash_note", ContextAction::TrashNote),
        ];
        let mut column = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .min_w(px(230.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        for (i, (label, action)) in items.iter().enumerate() {
            let text = self.msg(label);
            let log_text = text.clone();
            let a = *action;
            let danger = matches!(action, ContextAction::TrashNote);
            column = column.child(
                div()
                    .id(format!("context-item-{i}"))
                    .role(Role::MenuItem)
                    .aria_label(log_text.clone())
                    .px(px(10.))
                    .py(px(4.))
                    .cursor_pointer()
                    .text_color(rgb(if danger { p.error } else { p.text }))
                    .hover(move |h| h.bg(rgb(if danger { p.selection } else { p.border })))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("click", &format!("context {log_text}"));
                        this.run_context_action(a, window, cx);
                    }))
                    .child(text),
            );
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
            ContextAction::Jump => self.jump_to(target.offset, window, cx),
            ContextAction::OpenNoteTab => {
                self.new_tab(window, cx);
                self.open_note(&path, cx);
            }
            ContextAction::OpenSplitRight => {
                self.split_active(SplitDirection::Horizontal, Some(path), window, cx)
            }
            ContextAction::OpenSplitDown => {
                self.split_active(SplitDirection::Vertical, Some(path), window, cx)
            }
            ContextAction::CopyLink => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(format!(
                    "[[{}#{}+]]",
                    target.path, target.heading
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
                self.insert_editor_text(&format!("[[{}#{}+]]", target.path, target.heading), cx)
            }
            ContextAction::ToggleFold => toggle_collapsed(&mut self.collapsed, &target.row),
            ContextAction::Rename => self.begin_rename(cx),
            ContextAction::Print => self.print_note(window, cx),
            ContextAction::CopyHeading => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(target.heading.clone()));
                self.status = "Copied the heading text".to_string();
            }
            ContextAction::History => self.open_history_tab(window, cx),
            ContextAction::TrashNote => self.trash_active_note(cx),
        }
        self.log
            .event("menu", &format!("outline action performed: {action:?}"));
        cx.notify();
    }

    /// The single definition of every top-level menu. Both the bar and its dropdown use this, so they cannot
    /// drift apart (A2). Every entry calls the same window method as the key binding and palette command.
    fn menu_definitions() -> [MenuDef; 6] {
        [
            (
                MenuId::File,
                "menu.file",
                &[
                    ("menu.new_tab", |t, w, c| t.new_tab(w, c)),
                    ("menu.save", |t, _, c| t.save(c)),
                    ("menu.print", |t, w, c| t.print_note(w, c)),
                    ("menu.close_tab", |t, w, c| {
                        if let Some(id) = t.tabs.active().map(|tab| tab.id) {
                            t.close_tab(id, w, c)
                        }
                    }),
                ],
            ),
            (
                MenuId::Edit,
                "menu.edit",
                &[
                    ("menu.rename", |t, _, c| t.begin_rename(c)),
                    ("menu.search", |t, w, c| {
                        t.open_overlay(OverlayKind::Search, w, c)
                    }),
                    ("menu.find_pdf", |t, w, c| t.pdf_toggle_find(w, c)),
                    ("menu.formatting", |t, _, c| {
                        t.formatting_open = !t.formatting_open;
                        c.notify();
                    }),
                    ("menu.insert_block", |t, w, c| {
                        t.open_overlay(OverlayKind::Slash, w, c)
                    }),
                ],
            ),
            (
                MenuId::View,
                "menu.view",
                &[
                    ("menu.graph", |t, w, c| {
                        if t.tab().view == TabView::Graph {
                            t.close_graph_tab(w, c)
                        } else {
                            t.open_graph(w, c)
                        }
                    }),
                    ("menu.split_right", |t, w, c| {
                        t.split_active(SplitDirection::Horizontal, None, w, c)
                    }),
                    ("menu.split_down", |t, w, c| {
                        t.split_active(SplitDirection::Vertical, None, w, c)
                    }),
                    ("menu.close_split", |t, w, c| t.close_split(w, c)),
                    ("menu.backlinks", |t, w, c| {
                        t.open_panel_tab(TabView::Backlinks, w, c)
                    }),
                    ("menu.tags", |t, w, c| t.open_panel_tab(TabView::Tags, w, c)),
                    ("menu.tasks", |t, w, c| {
                        t.open_panel_tab(TabView::Tasks, w, c)
                    }),
                    ("menu.bases", |t, w, c| {
                        t.open_panel_tab(TabView::Bases, w, c)
                    }),
                    ("menu.canvas", |t, w, c| t.open_canvas_tab(w, c)),
                    ("diagram.menu_mermaid", |t, w, c| {
                        t.open_diagram_tab(DiagramDoc::Mermaid, String::new(), None, w, c)
                    }),
                    ("diagram.menu_excalidraw", |t, w, c| {
                        t.open_diagram_tab(
                            DiagramDoc::Excalidraw,
                            example_excalidraw_scene(t.palette),
                            None,
                            w,
                            c,
                        )
                    }),
                    ("diagram.menu_drawio", |t, w, c| {
                        t.open_diagram_tab(
                            DiagramDoc::Drawio,
                            EXAMPLE_DRAWIO.to_string(),
                            None,
                            w,
                            c,
                        )
                    }),
                ],
            ),
            (
                MenuId::Note,
                "menu.note",
                &[
                    ("menu.history", |t, w, c| t.open_history_tab(w, c)),
                    ("menu.trash", |t, w, c| t.open_trash_tab(w, c)),
                    ("menu.move_to_trash", |t, _, c| t.trash_active_note(c)),
                    ("menu.templates", |t, w, c| t.open_templates_tab(w, c)),
                    ("menu.properties", |t, w, c| t.open_properties_tab(w, c)),
                    ("menu.daily_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Daily)
                    }),
                    ("menu.weekly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Weekly)
                    }),
                    ("menu.monthly_note", |t, w, c| {
                        t.open_dated_note(w, c, DatedNote::Monthly)
                    }),
                ],
            ),
            (
                MenuId::Vault,
                "menu.vault",
                &[
                    ("menu.open_vault", |t, w, c| t.choose_vault(true, w, c)),
                    ("menu.new_vault", |t, w, c| t.create_vault(w, c)),
                    ("menu.close_vault", |t, w, c| t.close_vault(w, c)),
                ],
            ),
            (
                MenuId::Settings,
                "menu.settings",
                &[("menu.settings_page", |t, w, c| t.open_settings_tab(w, c))],
            ),
        ]
    }

    /// The action behind a menu row id, from the one table the menu bar and the command registry
    /// both read (item 12). `None` for an id that is not a menu row.
    fn menu_action(id: &str) -> Option<MenuAction> {
        Self::menu_definitions()
            .into_iter()
            .flat_map(|(_, _, rows)| rows.iter().copied())
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, action)| action)
    }

    /// The visible menu bar (A2). Only the top-level buttons live here; the dropdown is rendered last by
    /// `menu_dropdown` so the editor and formatting bar cannot paint over it (found by an XTEST capture).
    fn menu_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut bar = div()
            .id("menu-bar")
            .role(Role::MenuBar)
            .px(px(12.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_row()
            .items_center()
            .gap_3();
        for (i, (id, label_id, _)) in Self::menu_definitions().iter().enumerate() {
            let open = self.open_menu == Some(*id);
            let label = self.msg(label_id);
            let menu_id = *id;
            bar = bar.child(
                div()
                    .id(("menu", i))
                    .role(Role::MenuItem)
                    .aria_label(label.clone())
                    .aria_expanded(open)
                    .aria_selected(open)
                    .px(px(8.))
                    .py(px(2.))
                    .border_1()
                    .border_color(alpha(p.border, 0))
                    .cursor_pointer()
                    .bg(if open {
                        alpha(p.accent, 56)
                    } else {
                        alpha(p.border, 0)
                    })
                    .hover(|h| h.bg(alpha(p.border, 102)))
                    .text_color(if open { rgb(p.accent) } else { rgb(p.text) })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.log.event("click", &format!("menu {menu_id:?}"));
                        this.open_menu = if this.open_menu == Some(menu_id) {
                            None
                        } else {
                            Some(menu_id)
                        };
                        cx.notify();
                    }))
                    .child(label),
            );
        }
        bar.into_any_element()
    }

    /// The small dropdown of one PDF toolbar group, painted last so it sits above the panes (D171).
    fn pdf_tool_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let cluster = self.pdf_tool_menu?;
        let (left, rows): (f32, Vec<(PdfEditOp, SharedString, &str)>) = match cluster {
            PdfToolCluster::Page => (
                470.0,
                vec![
                    (
                        PdfEditOp::CropPage,
                        self.msg("pdf.crop_page").into(),
                        "pdf-tool-page-0",
                    ),
                    (
                        PdfEditOp::CopyPages,
                        self.msg("pdf.copy_pages").into(),
                        "pdf-tool-page-1",
                    ),
                ],
            ),
            PdfToolCluster::Markup => (
                683.0,
                vec![
                    (
                        PdfEditOp::AddText,
                        self.msg("pdf.add_text").into(),
                        "pdf-tool-markup-0",
                    ),
                    (
                        PdfEditOp::AddInk,
                        self.msg("pdf.add_ink").into(),
                        "pdf-tool-markup-1",
                    ),
                    (
                        PdfEditOp::AddSquare,
                        self.msg("pdf.add_square").into(),
                        "pdf-tool-markup-2",
                    ),
                    (
                        PdfEditOp::AddUnderline,
                        self.msg("pdf.add_underline").into(),
                        "pdf-tool-markup-3",
                    ),
                    (
                        PdfEditOp::AddPopup,
                        self.msg("pdf.add_popup").into(),
                        "pdf-tool-markup-4",
                    ),
                ],
            ),
            PdfToolCluster::Objects => (
                845.0,
                vec![
                    (
                        PdfEditOp::DeleteAnnotation,
                        self.msg("pdf.delete_annotation").into(),
                        "pdf-tool-objects-0",
                    ),
                    (
                        PdfEditOp::Attach,
                        self.msg("pdf.attach").into(),
                        "pdf-tool-objects-1",
                    ),
                    (
                        PdfEditOp::Detach,
                        self.msg("pdf.detach").into(),
                        "pdf-tool-objects-2",
                    ),
                ],
            ),
        };
        let mut column = div()
            .id("pdf-tool-dropdown")
            .absolute()
            .left(px(left))
            .top(px(268.))
            .min_w(px(210.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        for (op, label, id) in rows {
            column = column.child(self.pdf_dropdown_row(op, label, SharedString::from(id), cx));
        }
        Some(column.into_any_element())
    }

    /// The open menu's dropdown, painted last so it is always on top of the panes (A2). Each row is a real action
    /// shared with the palette and key bindings through `menu_definitions`.
    fn menu_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let open = self.open_menu?;
        let menus = Self::menu_definitions();
        let (index, (_, _, items)) = menus
            .iter()
            .enumerate()
            .find(|(_, (id, _, _))| *id == open)?;
        let mut column = div()
            .id("menu-dropdown")
            .role(Role::Menu)
            .absolute()
            .left(px(12. + index as f32 * 74.0))
            .top(px(32.))
            .min_w(px(210.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface));
        for (key, (label_id, action)) in items.iter().enumerate() {
            let text = self.msg(label_id);
            let label_id = *label_id;
            let a = *action;
            // Destructive rows are the error colour, so a menu is readable at a glance.
            let danger = label_id == "menu.move_to_trash";
            column = column.child(
                div()
                    .id(format!("menu-item-{index}-{key}"))
                    .role(Role::MenuItem)
                    .aria_label(text.clone())
                    .px(px(10.))
                    .py(px(5.))
                    .cursor_pointer()
                    .text_color(rgb(if danger { p.error } else { p.text }))
                    .hover(move |h| h.bg(rgb(if danger { p.selection } else { p.border })))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        // The catalog id is stable across wording changes; tests assert it.
                        this.log.event("click", &format!("menu item {label_id}"));
                        this.open_menu = None;
                        a(this, window, cx);
                    }))
                    .child(text),
            );
        }
        Some(column.into_any_element())
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let p = self.palette;
        let active_id = self.tabs.active().map(|t| t.id);
        let untitled = self.msg("tab.untitled");
        let unsaved_mark = self.msg("tab.unsaved_mark");
        let close_mark = self.msg("tab.close_mark");
        let close_label = self.msg("tab.close");
        let new_mark = self.msg("tab.new_mark");
        let new_label = self.msg("tab.new");
        let graph_title = self.msg("graph.title");
        let tab_items: Vec<AnyElement> = self
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let id = tab.id;
                let is_active = active_id == Some(id);
                let name = match tab.payload.view {
                    TabView::Graph => graph_title.clone(),
                    TabView::Settings => self.msg("settings.title"),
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
                    TabView::Backlinks => self.msg("menu.backlinks"),
                    TabView::Tags => self.msg("menu.tags"),
                    TabView::Tasks => self.msg("menu.tasks"),
                    TabView::Bases => self.msg("menu.bases"),
                    TabView::Canvas => self.msg("menu.canvas"),
                    TabView::ImageEditor => self.msg("image.editor"),
                    TabView::Ocr => self.msg("ocr.title"),
                    TabView::CrossVault => self.msg("crossvault.title"),
                    TabView::MermaidEditor => self.msg("diagram.menu_mermaid"),
                    TabView::Excalidraw => self.msg("diagram.menu_excalidraw"),
                    TabView::Drawio => self.msg("diagram.menu_drawio"),
                    TabView::Templates => self.msg("menu.templates"),
                    TabView::Properties => self.msg("menu.properties"),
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
                let label = if self.tab_dirty(&tab.payload) {
                    format!("{name}{unsaved_mark}")
                } else {
                    name
                };
                let title = div()
                    .id(("tab-title", i))
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(is_active)
                    .flex_shrink_0()
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, _cx| {
                            this.tab_drag = Some(id);
                            this.tab_drag_start = Some(window.mouse_position());
                        }),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("tab", "clicked a tab");
                        this.switch_tab(id, window, cx)
                    }))
                    .child(label);
                let close = div()
                    .id(("tab-close", i))
                    .role(Role::Button)
                    .flex_shrink_0()
                    .px(px(4.))
                    .cursor_pointer()
                    .aria_label(close_label.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("tab", "clicked a tab close button");
                        this.close_tab(id, window, cx)
                    }))
                    .child(close_mark.clone());
                div()
                    .id(("tab", i))
                    .flex()
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .border_1()
                    .border_color(rgb(if is_active { p.accent } else { p.border }))
                    .bg(rgb(if is_active { p.background } else { p.surface }))
                    .text_color(rgb(if is_active { p.text } else { p.muted }))
                    .child(title)
                    .child(close)
                    .into_any_element()
            })
            .collect();
        let new_button = div()
            .id("tab-new")
            .role(Role::Button)
            .flex_shrink_0()
            .px(px(8.))
            .py(px(2.))
            .cursor_pointer()
            .aria_label(new_label)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.log.event("tab", "clicked the new tab button");
                this.new_tab(window, cx)
            }))
            .child(new_mark);
        div()
            .id("tab-bar")
            .role(Role::TabList)
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .children(tab_items)
            .child(new_button)
            .children(self.close_split_button(cx))
    }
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
        let markdown_style = style;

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
        let block_actions = blocks.borrow().actions();
        // D220: a diagnostic run can ask for continuous frames to measure what this compositor and
        // GPU really present (`REGOLITH_FRAME_STRESS` seconds). Unset, nothing changes.
        let stress_until = std::env::var("REGOLITH_FRAME_STRESS")
            .ok()
            .and_then(|seconds| seconds.trim().parse::<u64>().ok())
            .map(|seconds| Instant::now() + Duration::from_secs(seconds));
        let mut view = RootView {
            vault_root: options.vault_root.clone(),
            pdf: None,
            dark: true,
            custom_theme,
            appearance_open: false,
            overlay: None,
            formatting_open: true,
            open_menu: None,
            context_menu: None,
            pdf_tool_menu: None,
            autosave_ms: crate::themepref::autosave_ms(),
            history: None,
            trash_state: None,
            attachment: None,
            backlinks: None,
            tags: None,
            tasks: None,
            bases: None,
            canvas: CanvasState::default(),
            image_editor: None,
            foreign_note: None,
            diagram: None,
            excalidraw_editors: HashMap::new(),
            diagram_source_input: None,
            diagram_property_input: None,
            ocr: OcrState {
                text: String::new(),
                status: String::new(),
                path: None,
            },
            templates_panel: None,
            template_target_view: None,
            properties: None,
            property_target_view: None,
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
            tab_drag: None,
            tab_drag_start: None,
            rename: None,
            restoring: false,
            launch: options.clone(),
            windows: shared.windows.clone(),
            geometry: shared.restore.as_ref().and_then(|l| l.geometry),
            layouts: shared.layouts.clone(),
            last_layout: None,
            index_checked: Instant::now(),
            files: Vec::new(),
            tree: FileTreeState::default(),
            files_version: 0,
            tree_rows_cache: None,
            tree_scroll: ScrollHandle::new(),
            layout_save_seq: 0,
            last_vault_poll: Instant::now(),
            session_started: Instant::now(),
            last_perf_log: Instant::now(),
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
            metrics: UiMetrics::from_theme(&theme),
            catalog,
            status: String::new(),
            log,
            focus: cx.focus_handle(),
            edit_seq: 0,
            blocks: blocks.clone(),
            block_views: block_views.clone(),
            saved_views: Vec::new(),
            saved_views_stamp: None,
            saved_views_checked: None,
            graph: None,
            registry,
            graph_requests,
            cards: HashMap::new(),
            block_actions: block_actions.clone(),
        };
        view.add_tab(window, cx);
        view.status = view.msg("status.ready");
        view.log.event(
            "start",
            &format!(
                "vault {} theme {}",
                options.vault_root.display(),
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
                view.event_cursor = view
                    .with_session(|s| {
                        s.events_after(EventSeq::default())
                            .last()
                            .map(|(seq, _)| *seq)
                    })
                    .flatten()
                    .unwrap_or_default();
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
                // D191: watch the vault with the OS instead of re-statting 66k files on a timer.
                // The queue is shared with the watcher callback; the watcher itself lives in the view.
                let changes = Arc::new(StdMutex::new(Vec::new()));
                let sink = Arc::clone(&changes);
                let watch_root = view.vault_root.clone();
                // D220: the app writes its own log while the window is open. When the log folder is
                // inside the vault (the repository doubles as a vault during development), every
                // line would otherwise come back as a file change and make the window re-list the
                // whole vault and rebuild every tree row: a feedback loop of one full vault walk per
                // keystroke. The app can never be interested in its own log.
                let log_dir = view
                    .log
                    .path()
                    .parent()
                    .and_then(|dir| regolith_markdown_vault_core::canonical_path(dir).ok());
                if log_dir
                    .as_ref()
                    .is_some_and(|dir| dir.starts_with(&view.vault_root))
                {
                    view.log.event(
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
                            notify::EventKind::Create(_) | notify::EventKind::Modify(_) => {
                                (false, true)
                            }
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
                            if relative.is_empty() || relative.starts_with(".regolith/") {
                                continue;
                            }
                            queue.push((relative, removed));
                        }
                    }
                })
                .and_then(|mut watcher| {
                    notify::Watcher::watch(
                        &mut watcher,
                        &view.vault_root,
                        notify::RecursiveMode::Recursive,
                    )
                    .map(|()| watcher)
                }) {
                    Ok(watcher) => {
                        view.watch_changes = changes;
                        view.vault_watcher = Some(watcher);
                        view.log
                            .event("vault", "watching files with OS notifications");
                    }
                    Err(error) => view.log.event(
                        "error",
                        &format!("file watch unavailable: {error}; using the safety poll"),
                    ),
                }
                view.report_initial_vcs_refusal();
                // The block settings (REQ-BLK-3, REQ-QRY-7): the vault's settings file and the user's, over the defaults.
                let (timeout, query_limit) = load_block_settings(&options.vault_root, &view.log);
                view.blocks.borrow_mut().configure(timeout, query_limit);
            }
            Err(e) => {
                view.log
                    .event("error", &format!("vault did not open: {e:?}"));
                view.status = view.msgf("status.vault_failed", &[("reason", &format!("{e:?}"))]);
            }
        }
        if let Some(saved) = shared.restore.as_ref() {
            view.apply_layout(saved, window, cx);
        }
        // Where the window sits is part of the layout (REQ-WIN-6); focus drives the session's blur snapshot
        // (REQ-WIN-9), which fires when no window of the vault has focus.
        view.geometry = Some(geometry_of(window));
        cx.observe_window_bounds(window, |this, window, cx| {
            this.geometry = Some(geometry_of(window));
            // D188: a maximize fires many bounds events. Each save reads and rewrites state.toml
            // and asks Git to keep it excluded, so doing it per event blocked the UI for seconds.
            // Coalesce the burst and save once with the final geometry.
            this.layout_save_seq = this.layout_save_seq.wrapping_add(1);
            let seq = this.layout_save_seq;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = this.update(cx, |this, _| {
                    if this.layout_save_seq == seq {
                        this.save_layout(false);
                    }
                });
            })
            .detach();
        })
        .detach();
        cx.observe_window_activation(window, |this, window, _cx| {
            let (active, id) = (window.is_window_active(), this.window_id);
            if let Some(id) = id {
                this.with_session(|s| s.window_focus_changed(id, active, now_ms()));
            }
        })
        .detach();
        // The editor takes the keyboard from the start, so Ctrl+S and typing work before any click.
        view.editor().update(cx, |ed, cx| ed.focus(window, cx));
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
        // Folds made just before the window closes are saved (REQ-ED-13, decision 1). The hook runs before the
        // window closes and returns true, so the close is never blocked.
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            weak.update(cx, |this, cx| {
                this.remember_folds(cx);
                this.save_layout(true);
                // The session saves what is unsaved and is released with its last window (REQ-WIN-1).
                if let Some(id) = this.window_id {
                    this.windows.borrow_mut().remove(&id);
                    let closed = this
                        .ws
                        .borrow_mut()
                        .close_window(id, Some(UnsavedChoice::Save));
                    this.log.event("window", &format!("closed: {closed:?}"));
                }
            })
            .ok();
            true
        });
        view
    }

    /// Purge expired trash on launch and then once an hour (item 8). Changing the retention period still purges
    /// at once in the settings pane; this timer makes sure a note left past its time is removed without that.
    fn start_trash_purge(&mut self, cx: &mut Context<Self>) {
        let mut last = 0i64;
        let interval = crate::trash::PURGE_INTERVAL_SECS;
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
                cx.background_executor()
                    .timer(Duration::from_secs(interval as u64))
                    .await;
            }
        })
        .detach();
    }

    /// Write the note once the keyboard has rested for [`AUTOSAVE_MS`]. Each edit starts a new wait and makes
    /// the earlier one do nothing; a note that was only opened is never written (nothing changed it).
    /// Give the block views the open note's headings, for a `[TOC]` (REQ-TOC-1).
    fn refresh_outline(&self, cx: &mut Context<Self>) {
        let text = self.editor().read(cx).text().to_string();
        let entries: Vec<TocEntry> = scan(&text)
            .headings
            .iter()
            .map(|h| TocEntry {
                level: h.level,
                text: h.text.clone(),
                offset: h.range.start,
            })
            .collect();
        self.blocks.borrow_mut().set_outline(entries);
    }

    /// Perform the clicks the block cards queued: open a row's note, jump to a heading, toggle a task.
    fn perform_block_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let queued: Vec<CardAction> = self.block_actions.borrow_mut().drain(..).collect();
        for action in queued {
            match action {
                CardAction::Jump(offset) => self.jump_to(offset, window, cx),
                CardAction::Open(target) => self.open_target(&target, window, cx),
                CardAction::Toggle(task) => self.toggle_block_task(&task, cx),
            }
        }
    }

    /// Open the note of a query row, at its heading or its task (REQ-QRY-10).
    /// The notes, their links and their tags from the index, in the default view (REQ-GRPH-1).
    /// The whole graph of the index, with every kind of node. The view applies its scope and its filter, so the
    /// default still shows notes only (REQ-GRPH-1).
    fn graph_from_index(&self) -> GraphData {
        self.with_session(|session| {
            let index = session.index();
            let notes: Vec<NoteEntry> = index
                .notes()
                .into_iter()
                .map(|info| {
                    let links = index
                        .links_from(&info.path)
                        .into_iter()
                        .map(|row| LinkTo {
                            target: row.target,
                            target_text: row.target_text,
                            kind: row.kind,
                        })
                        .collect();
                    NoteEntry {
                        path: info.path,
                        title: info.title,
                        tags: info.tags,
                        links,
                    }
                })
                .collect();
            graphview::graph_from_notes(&notes)
        })
        .unwrap_or_default()
    }

    /// Opens the dedicated Settings tab (item 6), replacing the top-of-window appearance strip as the home for
    /// configuration. The strip stays as a shortcut, but the page is the real settings surface.
    fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// The settings page: appearance, editor and vault sections with controls that write through to settings.toml.
    fn settings_pane(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            .gap(self.metrics.space(3))
            .child(
                div()
                    .text_size(self.metrics.text(4))
                    .child(self.msg("settings.title")),
            );

        // D232: the Settings page is on the shared component seam. The group is GPUI Kit's
        // `GroupBox`; its actions are `kit_action_button`; the exclusive rows below are
        // `kit_radio_row`. All of them take the constructor id, which the control inventory reads
        // from the helper call sites, and carry the app's native measured tooltip, attached to the
        // element's interactivity (the kit's own tooltip overlay would need a `gpui_component::Root`
        // this window does not mount). Regolith's palette reaches them through `sync_kit_theme` and
        // the explicit `KitActionStyle` colours.
        use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
        let summary = self.appearance_summary();
        let (load_hover, load_tip) =
            self.help_tip("settings-load-theme", self.msg("settings.load_theme"), p);
        let (reset_hover, reset_tip) =
            self.help_tip("settings-reset-theme", self.msg("settings.reset_theme"), p);
        let appearance = GroupBox::new()
            .id("settings-appearance")
            .outline()
            .title(
                div()
                    .text_size(self.metrics.text(3))
                    .text_color(rgb(p.text))
                    .child(self.msg("appearance.title")),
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
        page = page.child(appearance);

        let mut editor_section = div().flex().flex_col().gap(self.metrics.space(2)).child(
            div()
                .text_size(self.metrics.text(3))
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

        let vault = self.vault_root.display().to_string();
        let log = self
            .launch
            .log_dir
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let mut vault_section = div()
            .flex()
            .flex_col()
            .gap(self.metrics.space(1))
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("settings.vault_section")),
            )
            .child(
                div()
                    .text_size(self.metrics.text(1))
                    .text_color(rgb(p.muted))
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(format!("Vault: {vault}")),
            )
            .child(
                div()
                    .text_size(self.metrics.text(1))
                    .text_color(rgb(p.muted))
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(format!("Log: {log}")),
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
                    .text_size(self.metrics.text(3))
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

    /// Opens the version history of the active note in its own tab (item 1). Reachable from the Note menu and
    /// the Outline context menu. The backend is the VCS layer (`note_history`/`file_at`/`restore`), which already
    /// has acceptance tests; this adds the missing visible UI.
    fn open_history_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, source_view)) = self.open_ref().map(|o| (o.path.clone(), o.view)) else {
            self.status = "Open a note to see its history".to_string();
            cx.notify();
            return;
        };
        if self.tab().view == TabView::History
            && self.history.as_ref().is_some_and(|h| h.path == path)
        {
            return;
        }
        let (entries, load_error) =
            match self.with_session(|s| (s.has_vcs(), s.note_history(&path))) {
                Some((true, Ok(entries))) => (entries, None),
                Some((false, _)) => {
                    // A disabled service returns an empty list, which is not evidence of an empty history.
                    // Keep the stored policy reason visible after its event has been consumed (D186).
                    let reason = self
                        .with_session(|s| s.vcs_unavailable_reason().cloned())
                        .flatten();
                    let message = reason
                        .map(|error| history_read_error("load", &WorkspaceError::Vcs(error)))
                        .unwrap_or_else(|| "Git history is unavailable.".to_string());
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
                Some((true, Err(error))) => {
                    let message = history_read_error("load", &error);
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
                None => {
                    let message = "The note is no longer open; history is unavailable".to_string();
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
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
            panel: None,
            foreign: None,
            view: TabView::History,
            collapsed: BTreeSet::new(),
        });
        self.history = Some(HistoryState {
            path,
            source_view,
            entries,
            load_error,
            selected: None,
            preview: None,
            preview_error: None,
        });
        self.log.event("history", "opened the version history");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Selects one version: read the file as it was at that commit and show it as a preview (item 1).
    fn select_history_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        if index >= history.entries.len() {
            return;
        }
        let commit = history.entries[index].commit.clone();
        let path = history.path.clone();
        let (preview, preview_error) =
            match self.with_session(|s| (s.has_vcs(), s.file_at(&commit, &path))) {
                Some((true, Ok(Some(bytes)))) => match String::from_utf8(bytes) {
                    Ok(text) => (Some(text), None),
                    Err(_) => {
                        let message = "This version is not valid UTF-8 text".to_string();
                        self.status = message.clone();
                        (None, Some(message))
                    }
                },
                Some((true, Ok(None))) => (Some("(this version has no text)".to_string()), None),
                Some((false, _)) => {
                    // `file_at` returns None without Git; do not present that as a successful empty preview.
                    let reason = self
                        .with_session(|s| s.vcs_unavailable_reason().cloned())
                        .flatten();
                    let message = reason
                        .map(|error| history_read_error("preview", &WorkspaceError::Vcs(error)))
                        .unwrap_or_else(|| "Git history is unavailable.".to_string());
                    self.status = message.clone();
                    (None, Some(message))
                }
                Some((true, Err(error))) => {
                    let message = history_read_error("preview", &error);
                    self.status = message.clone();
                    (None, Some(message))
                }
                None => {
                    let message = "The note is no longer open; preview is unavailable".to_string();
                    self.status = message.clone();
                    (None, Some(message))
                }
            };
        let succeeded = preview_error.is_none();
        if let Some(history) = self.history.as_mut() {
            // A version whose bytes could not be read must not be restorable: restoring would either
            // transcode invalid bytes or replace a note with an unknown value (REQ-BUF-3, D186).
            history.selected = if succeeded { Some(index) } else { None };
            history.preview = preview;
            history.preview_error = preview_error;
        }
        if succeeded {
            self.log
                .event("history", &format!("previewed version {index}"));
        }
        cx.notify();
    }

    /// Restores the selected version into the source note as one undoable edit (item 1; REQ-GIT-6).
    fn restore_history(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_ref() else {
            return;
        };
        let Some(index) = history.selected else {
            self.status = "Select a version before restoring".to_string();
            cx.notify();
            return;
        };
        if history.load_error.is_some() || history.preview_error.is_some() {
            self.status = "This version could not be read; it cannot be restored".to_string();
            cx.notify();
            return;
        }
        let Some(entry) = history.entries.get(index) else {
            return;
        };
        let commit = entry.commit.clone();
        let view = history.source_view;
        let result = self.with_session(|s| s.restore(view, &commit));
        match result {
            Some(Ok(_)) => {
                self.status = format!("Restored the version from {}", entry.time);
                self.log
                    .event("history", "restored a version in one undoable step");
            }
            Some(Err(error)) => {
                self.status = history_read_error("restore", &error);
                if !matches!(
                    error,
                    WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_))
                ) {
                    self.log
                        .event("error", &format!("restore failed: {error:?}"));
                }
            }
            None => {
                self.status = "The note is no longer open; restore is unavailable".to_string();
            }
        }
        cx.notify();
    }

    /// The history tab: a list of dated versions on the left and a read-only preview with Restore on the right
    /// (item 1). Every entry is real data from the VCS, sorted newest first.
    fn history_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(history) = self.history.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("history.none_open"))
                .into_any_element();
        };
        let title = format!(
            "{} — {}",
            self.msg("menu.history"),
            history.path.file_name()
        );
        let mut list = div()
            .id("history-list")
            .w(px(360.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if let Some(error) = &history.load_error {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.error))
                    .child(error.clone()),
            );
        } else if history.entries.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("history.empty")),
            );
        }
        for (i, entry) in history.entries.iter().enumerate() {
            let chosen = history.selected == Some(i);
            let when = entry.time;
            let summary = entry.summary.clone();
            let kind = match entry.kind {
                regolith_markdown_vcs::HistoryKind::Checkpoint => "checkpoint",
                regolith_markdown_vcs::HistoryKind::Snapshot => "snapshot",
            };
            let entry_label = format!("{kind} · {when}: {summary}");
            list = list.child(
                div()
                    .id(format!("history-entry-{i}"))
                    .role(Role::ListItem)
                    .aria_label(entry_label)
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.select_history_entry(i, cx)),
                    )
                    .child(format!("{kind} · {when}"))
                    .child(div().text_color(rgb(p.muted)).child(summary)),
            );
        }
        let preview_failed = history.preview_error.is_some();
        let preview = history
            .preview_error
            .clone()
            .or_else(|| history.preview.clone())
            .unwrap_or_else(|| {
                "Select a version to see what the note said at that point.".to_string()
            });
        let selected = history.selected.is_some()
            && history.preview_error.is_none()
            && history.load_error.is_none();
        let detail = div()
            .id("history-detail")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(self.metrics.text(3)).child(title))
            .children(selected.then(|| {
                div()
                    .id("history-restore")
                    .role(Role::Button)
                    .aria_label(self.msg("history.restore"))
                    .px(px(12.))
                    .py(px(6.))
                    // Wide enough that "Restore this version" stays on one line.
                    .w(px(180.))
                    .border_1()
                    .border_color(rgb(p.accent))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| this.restore_history(cx)))
                    .child(self.msg("history.restore"))
            }))
            .child(
                div()
                    .p_3()
                    .border_1()
                    .border_color(rgb(if preview_failed { p.error } else { p.border }))
                    .text_color(rgb(if preview_failed { p.error } else { p.text }))
                    .child(preview),
            );
        div()
            .id("history-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Moves the active note to the recycle bin instead of deleting it (item 8). The bytes are preserved under
    /// `.regolith/trash/` with the original path and the deletion time; the note file is only removed after the
    /// copy is safe.
    fn trash_active_note(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open_ref().map(|o| o.path.clone()) else {
            self.status = "Open a note to move it to the trash".to_string();
            cx.notify();
            return;
        };
        let disk = self.vault_root.join(path.as_str());
        let Ok(bytes) = std::fs::read(&disk) else {
            self.status = format!("Could not read {}: it may already be gone", path.as_str());
            cx.notify();
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        match crate::trash::trash_file(&self.vault_root, path.as_str(), &bytes, now) {
            Ok(entry) => {
                if let Err(e) = std::fs::remove_file(&disk) {
                    // The copy is in the trash; report the failed unlink rather than losing the note.
                    self.status = format!("Copied to trash; could not remove the original: {e}");
                } else {
                    self.status = format!("Moved {} to the trash", path.as_str());
                }
                self.log.event(
                    "trash",
                    &format!("trashed {} as {}", path.as_str(), entry.id),
                );
                // Show the freshest state in the active pane and in any stashed Trash tab (D179 audit).
                self.refresh_trash_state();
            }
            Err(e) => {
                self.status = format!("Could not move the note to the trash: {e}");
                self.log.event("error", &format!("trash failed: {e:?}"));
            }
        }
        cx.notify();
    }

    /// Refresh the recycle bin in the active pane and in every stashed Trash tab (D179 audit).
    fn refresh_trash_state(&mut self) {
        let entries = crate::trash::list(&self.vault_root).unwrap_or_default();
        let refresh = |state: &mut TrashState| {
            state.entries = entries.clone();
            state.selected = None;
        };
        match self.trash_state.as_mut() {
            Some(state) => refresh(state),
            None => {
                self.trash_state = Some(TrashState {
                    entries: entries.clone(),
                    selected: None,
                });
            }
        }
        for tab in self.tabs.tabs_mut() {
            if tab.payload.view == TabView::Trash
                && let Some(state) = tab.payload.trash.as_mut()
            {
                refresh(state);
            }
        }
    }

    /// Opens the recycle-bin tab (item 8), listing every trashed note with its age.
    fn open_trash_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Trash {
            // The tab can already be active when a note is trashed from a different view. Refresh
            // instead of returning: a stale `None` would leave "No trash is open" on screen.
            self.refresh_trash_state();
            self.log.event("trash", "refreshed the recycle bin");
            cx.notify();
            return;
        }
        if self.focus_existing_tab(TabView::Trash, window, cx) {
            self.refresh_trash_state();
            cx.notify();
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
            view: TabView::Trash,
            collapsed: BTreeSet::new(),
        });
        let entries = crate::trash::list(&self.vault_root).unwrap_or_default();
        self.trash_state = Some(TrashState {
            entries,
            selected: None,
        });
        self.log.event("trash", "opened the recycle bin");
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn select_trashed_note(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(state) = self.trash_state.as_mut() {
            state.selected = Some(index);
            self.log
                .event("trash", &format!("selected trashed note {index}"));
        }
        cx.notify();
    }

    /// Restores a trashed note to its original path (item 8).
    fn restore_trashed_note(&mut self, cx: &mut Context<Self>) {
        let id = self.trash_state.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.entries.get(i))
                .map(|e| e.id.clone())
        });
        let Some(id) = id else {
            self.status = "Select a trashed note first".to_string();
            cx.notify();
            return;
        };
        match crate::trash::restore(&self.vault_root, &id) {
            Ok(original) => {
                self.status = format!("Restored {original} from the trash");
                self.log.event("trash", &format!("restored {original}"));
                self.trash_state = Some(TrashState {
                    entries: crate::trash::list(&self.vault_root).unwrap_or_default(),
                    selected: None,
                });
            }
            Err(e) => self.status = format!("Could not restore from the trash: {e}"),
        }
        cx.notify();
    }

    /// Deletes a trashed note permanently (item 8).
    fn purge_trashed_note(&mut self, cx: &mut Context<Self>) {
        let id = self.trash_state.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.entries.get(i))
                .map(|e| e.id.clone())
        });
        let Some(id) = id else {
            self.status = "Select a trashed note first".to_string();
            cx.notify();
            return;
        };
        match crate::trash::purge(&self.vault_root, &id) {
            Ok(()) => {
                self.status = "Deleted the note permanently".to_string();
                self.log.event("trash", "permanently deleted a note");
                self.trash_state = Some(TrashState {
                    entries: crate::trash::list(&self.vault_root).unwrap_or_default(),
                    selected: None,
                });
            }
            Err(e) => self.status = format!("Could not delete permanently: {e}"),
        }
        cx.notify();
    }

    /// The Trash tab: a list of trashed notes with their deletion time and Restore / Delete forever actions.
    fn trash_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.trash_state.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("trash.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id("trash-list")
            .w(px(420.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if state.entries.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("trash.empty")),
            );
        }
        for (i, entry) in state.entries.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let original = entry.original.clone();
            let when = entry.deleted_at;
            let deleted = self.msgf("trash.deleted_at", &[("when", &when.to_string())]);
            list = list.child(
                div()
                    .id(format!("trash-entry-{i}"))
                    .role(Role::ListItem)
                    .aria_label(format!("{original}: {deleted}"))
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.select_trashed_note(i, cx)),
                    )
                    .child(original)
                    .child(div().text_color(rgb(p.muted)).child(deleted)),
            );
        }
        let has_selection = state.selected.is_some();
        let detail = div()
            .id("trash-detail")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("menu.trash")),
            )
            .child(
                div()
                    .id("trash-restore")
                    .role(Role::Button)
                    .aria_label(self.msg("trash.restore"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(180.))
                    .border_1()
                    .border_color(rgb(if has_selection { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.restore_trashed_note(cx)),
                    )
                    .child(self.msg("trash.restore")),
            )
            .child(
                div()
                    .id("trash-purge")
                    .role(Role::Button)
                    .aria_label(self.msg("trash.delete_forever"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(180.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| this.purge_trashed_note(cx)))
                    .child(self.msg("trash.delete_forever")),
            );
        div()
            .id("trash-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Opens a non-note file in its own attachment tab (item 4). PDFs have their own viewer; the remaining files
    /// are shown here. Images are decoded and drawn; other types offer an open-in-external-app affordance.
    fn open_attachment(&mut self, path: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        if path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.open_pdf(path, cx);
            return;
        }
        // D161/D179: a saved scene is an editable diagram tab, not a generic attachment.
        if path.as_str().to_ascii_lowercase().ends_with(".excalidraw") {
            match self.with_session(|session| session.read_file(path)) {
                Some(Ok(file)) => match String::from_utf8(file.bytes) {
                    Ok(source) => {
                        self.log
                            .event("diagram", "opened a saved scene from the vault");
                        self.open_diagram_tab(
                            DiagramDoc::Excalidraw,
                            source,
                            Some(path.clone()),
                            window,
                            cx,
                        );
                    }
                    Err(error) => self
                        .log
                        .event("diagram", &format!("the scene is not UTF-8 text: {error}")),
                },
                Some(Err(error)) => self
                    .log
                    .event("diagram", &format!("could not read the scene: {error:?}")),
                None => self.log.event("diagram", "no vault is open for the scene"),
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
            panel: None,
            foreign: None,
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
            .child(div().text_size(self.metrics.text(3)).child(name.clone()))
            .child(div().text_color(rgb(p.muted)).child(format!(
                "{} bytes · attachment (not a note)",
                att.bytes.len()
            )));
        if let Some(error) = error {
            view = view.child(div().text_color(rgb(p.error)).child(error));
        } else if let Some(format) = format {
            // A vault SVG that asks for `currentColor` draws as nothing in the decoder, and a shape
            // with no fill would be black on the dark page. Use the same ink and default fill as a
            // block SVG (sanitized first: a vault file is untrusted).
            let mut svg_error = None;
            let bytes = if format == ImageFormat::Svg {
                let ink = format!("#{:06x}", p.text & 0x00ff_ffff);
                let source = String::from_utf8_lossy(&bytes).to_string();
                match regolith_markdown_blocks::sanitize::sanitize_svg(&source) {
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
                view = view.child(
                    img(Arc::new(Image::from_bytes(format, bytes)))
                        .max_w(px(900.))
                        .max_h(px(600.))
                        .object_fit(ObjectFit::Contain),
                );
            }
            // Item 18: an image attachment can be opened in the editor. Only PNG is editable for now: the
            // decoder in `media` handles it losslessly; other formats stay viewable in the attachment tab.
            if lower.ends_with(".png") {
                let path = att.path.clone();
                view = view.child(
                    div()
                        .id("attachment-edit-image")
                        .role(Role::Button)
                        .aria_label(self.msg("image.edit"))
                        .px(px(10.))
                        .py(px(4.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_image_editor(&path, window, cx);
                        }))
                        .child(self.msg("image.edit")),
                );
                // Item 19: OCR the attachment with the real engine when models are configured.
                let ocr_path = att.path.clone();
                view = view.child(
                    div()
                        .id("attachment-extract-text")
                        .role(Role::Button)
                        .aria_label(self.msg("ocr.extract"))
                        .px(px(10.))
                        .py(px(4.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_ocr(&ocr_path, window, cx);
                        }))
                        .child(self.msg("ocr.extract")),
                );
            }
        } else {
            view = view.child(
                div().p_4().border_1().border_color(rgb(p.border)).child(
                    "This file type has no in-app viewer. Use the system's open-with action to edit it.",
                ),
            );
        }
        view.into_any_element()
    }

    /// Opens one of the navigation-panel tabs (backlinks, tags, tasks), building its rows from the index.
    fn open_panel_tab(&mut self, view: TabView, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == view {
            return;
        }
        if self.focus_existing_tab(view, window, cx) {
            cx.notify();
            return;
        }
        let rows = match view {
            TabView::Backlinks => self.backlinks_rows(),
            TabView::Tags => self.tag_rows(),
            TabView::Tasks => self.task_rows(),
            TabView::Bases => self.bases_rows(),
            _ => Vec::new(),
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
            panel: None,
            foreign: None,
            view,
            collapsed: BTreeSet::new(),
        });
        let state = PanelState {
            rows,
            selected: None,
        };
        match view {
            TabView::Backlinks => self.backlinks = Some(state),
            TabView::Tags => self.tags = Some(state),
            TabView::Tasks => self.tasks = Some(state),
            TabView::Bases => self.bases = Some(state),
            _ => {}
        }
        self.log.event("panel", &format!("opened a {view:?} tab"));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Notes that link to the open note, with the link line as context (item 21).
    fn backlinks_rows(&self) -> Vec<PanelRow> {
        let Some(path) = self.open_ref().map(|o| o.path.as_str().to_string()) else {
            return Vec::new();
        };
        self.with_session(|s| {
            s.index()
                .backlinks(&path)
                .into_iter()
                .map(|b| PanelRow {
                    label: b.source.clone(),
                    detail: b.snippet,
                    path: b.source,
                    line: 0,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Every tag with its note count, pointing at the first tagged note (item 22).
    fn tag_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            let index = s.index();
            index
                .tags()
                .into_iter()
                .map(|tag| {
                    let first = index
                        .notes()
                        .into_iter()
                        .find(|n| n.tags.iter().any(|t| t == &tag.name))
                        .map(|n| n.path.as_str().to_string())
                        .unwrap_or_default();
                    PanelRow {
                        label: format!("#{}", tag.name),
                        detail: format!("{} notes", tag.notes),
                        path: first,
                        line: 0,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// A Bases-style table over the vault: every note with its typed frontmatter properties (item 13). Reading the
    /// index copies is enough; no note is parsed here and nothing is written.
    fn bases_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            let index = s.index();
            index
                .notes()
                .into_iter()
                .map(|note| {
                    let props = index.properties(&note.path);
                    let detail = if props.is_empty() {
                        "no frontmatter".to_string()
                    } else {
                        props
                            .iter()
                            .take(6)
                            .map(|p| format!("{}: {}", p.key, property_text(&p.value)))
                            .collect::<Vec<_>>()
                            .join("   ")
                    };
                    PanelRow {
                        label: note.title,
                        detail,
                        path: note.path,
                        line: 0,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// All tasks in the vault, from the index's task rows through the tasks engine (item 25).
    fn task_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            regolith_markdown_tasks::tasks_from_rows(&s.index().tasks())
                .into_iter()
                .map(|t| PanelRow {
                    label: format!(
                        "{} {}",
                        if t.task.is_done() { "[x]" } else { "[ ]" },
                        t.task.description
                    ),
                    detail: format!("{}:{}", t.path, t.line + 1),
                    path: t.path,
                    line: t.line,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// The panel state belongs to the tab, not to the window: taking and putting it back on tab change keeps
    /// a Backlinks/Tags/Tasks/Bases tab from showing another tab's rows (items 21/22/25, D179 audit).
    fn take_panel(&mut self, view: TabView) -> Option<PanelState> {
        match view {
            TabView::Backlinks => self.backlinks.take(),
            TabView::Tags => self.tags.take(),
            TabView::Tasks => self.tasks.take(),
            TabView::Bases => self.bases.take(),
            _ => None,
        }
    }

    fn put_panel(&mut self, view: TabView, state: Option<PanelState>) {
        match view {
            TabView::Backlinks => self.backlinks = state,
            TabView::Tags => self.tags = state,
            TabView::Tasks => self.tasks = state,
            TabView::Bases => self.bases = state,
            _ => {}
        }
    }

    fn select_panel_row(&mut self, view: TabView, index: usize, cx: &mut Context<Self>) {
        let changed = match view {
            TabView::Backlinks => self.backlinks.as_mut(),
            TabView::Tags => self.tags.as_mut(),
            TabView::Tasks => self.tasks.as_mut(),
            TabView::Bases => self.bases.as_mut(),
            _ => None,
        };
        if let Some(state) = changed {
            state.selected = Some(index);
            self.log
                .event("panel", &format!("selected row {index} in {view:?}"));
        }
        cx.notify();
    }

    /// Opening a row jumps to its note at the recorded line (items 21/22/25).
    fn open_panel_row(&mut self, view: TabView, window: &mut Window, cx: &mut Context<Self>) {
        let row = match view {
            TabView::Backlinks => self.backlinks.as_ref(),
            TabView::Tags => self.tags.as_ref(),
            TabView::Tasks => self.tasks.as_ref(),
            TabView::Bases => self.bases.as_ref(),
            _ => None,
        }
        .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned());
        let Some(row) = row else {
            self.status = "Select a row first".to_string();
            cx.notify();
            return;
        };
        if let Ok(path) = VaultPath::new(&row.path) {
            self.open_note(&path, cx);
            self.log
                .event("panel", &format!("opened {} from a row", row.path));
            if row.line > 0 {
                let text = self.editor().read(cx).text().to_string();
                let offset = text.lines().take(row.line).map(|l| l.len() + 1).sum();
                self.jump_to(offset, window, cx);
            }
        }
    }

    /// Toggles the selected task with the engine's verified edit (item 25, REQ-QRY-10).
    fn toggle_panel_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .tasks
            .as_ref()
            .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned());
        let Some(row) = row else {
            self.status = "Select a task first".to_string();
            cx.notify();
            return;
        };
        if let Ok(path) = VaultPath::new(&row.path) {
            self.open_note(&path, cx);
            let text = self.editor().read(cx).text().to_string();
            let offset = text
                .lines()
                .take(row.line)
                .map(|l| l.len() + 1)
                .sum::<usize>();
            let end = text[offset.min(text.len())..]
                .find('\n')
                .map_or(text.len(), |i| offset + i);
            let line = &text[offset.min(text.len())..end];
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let today = Clock::from_unix(now, 0, Weekday::Monday).today;
            if let Ok(toggled) = regolith_markdown_tasks::toggle(line, today, &Default::default()) {
                let mut content = text.clone();
                content.replace_range(offset..end, &toggled.lines.join("\n"));
                self.editor().update(cx, |ed, cx| ed.set_text(content, cx));
                self.log
                    .event("tasks", &format!("toggled a task in {}", row.path));
                cx.notify();
            }
        }
        let _ = window;
    }

    /// Shared renderer for the navigation-panel tabs.
    fn panel_pane(&mut self, view: TabView, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (title, state) = match view {
            TabView::Backlinks => (self.msg("menu.backlinks"), self.backlinks.as_ref()),
            TabView::Tags => (self.msg("menu.tags"), self.tags.as_ref()),
            TabView::Tasks => (self.msg("menu.tasks"), self.tasks.as_ref()),
            TabView::Bases => (self.msg("menu.bases"), self.bases.as_ref()),
            _ => (String::new(), None),
        };
        let Some(state) = state else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id(("panel-list", view as u32))
            .w(px(420.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("panel.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let label = row.label.clone();
            let detail = row.detail.clone();
            list = list.child(
                div()
                    .id(format!("panel-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.select_panel_row(view, i, cx)),
                    )
                    .child(label)
                    .child(div().text_color(rgb(p.muted)).child(detail)),
            );
        }
        let has_selection = state.selected.is_some();
        let mut detail =
            div()
                .id(("panel-detail", view as u32))
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_6()
                .child(div().text_size(self.metrics.text(3)).child(title))
                .child(
                    div()
                        .id(("panel-open", view as u32))
                        .role(Role::Button)
                        .aria_label(self.msg("panel.open_note"))
                        .px(px(12.))
                        .py(px(6.))
                        .w(px(180.))
                        .border_1()
                        .border_color(rgb(if has_selection { p.accent } else { p.border }))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_panel_row(view, window, cx)
                        }))
                        .child(self.msg("panel.open_note")),
                );
        if view == TabView::Tasks {
            detail = detail.child(
                div()
                    .id("panel-task-toggle")
                    .role(Role::Button)
                    .aria_label(self.msg("panel.toggle_task"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(180.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.toggle_panel_task(window, cx)),
                    )
                    .child(self.msg("panel.toggle_task")),
            );
        }
        div()
            .id(("panel-pane", view as u32))
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Open the canvas as a first-class tab (item 12).
    fn open_canvas_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Canvas {
            return;
        }
        if self.focus_existing_tab(TabView::Canvas, window, cx) {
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
            view: TabView::Canvas,
            collapsed: BTreeSet::new(),
        });
        self.log.event("canvas", "opened the canvas");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Open a native diagram document as a first-class tab (D151, D163, D164). The source is kept in
    /// the tab so switching away and back does not lose edits.
    fn open_diagram_tab(
        &mut self,
        doc: DiagramDoc,
        source: String,
        path: Option<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = match doc {
            DiagramDoc::Mermaid => TabView::MermaidEditor,
            DiagramDoc::Excalidraw => TabView::Excalidraw,
            DiagramDoc::Drawio => TabView::Drawio,
        };
        if self.tab().view == view {
            return;
        }
        // D180 audit: opening the same diagram twice focuses the tab instead of stacking copies.
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == view
                    && tab
                        .payload
                        .diagram
                        .as_ref()
                        .and_then(|state| state.path.as_deref())
                        == path.as_ref().map(|path| path.as_str())
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            self.switch_tab(id, window, cx);
            self.log.event(
                "diagram",
                &format!("focused the existing {} tab", doc.label()),
            );
            return;
        }
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        // D161: the standalone Excalidraw tab is the real gpui-excalidraw editor. Other kinds keep
        // using the pure-Rust model in diagram-view.
        let excalidraw_editor = if doc == DiagramDoc::Excalidraw {
            let mut scene = gpui_excalidraw::Editor::new();
            if let Err(error) = scene.load_scene_json(&source) {
                self.log
                    .event("diagram", &format!("could not read the scene: {error}"));
            }
            Some(cx.new(|_| scene))
        } else {
            None
        };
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
            panel: None,
            foreign: None,
            view,
            collapsed: BTreeSet::new(),
        });
        if let Some(scene) = excalidraw_editor {
            self.excalidraw_editors.insert(id, scene);
        }
        let mut state = DiagramState::new(doc, source);
        state.path = path.map(|path| path.as_str().to_string());
        self.diagram = Some(state);
        self.log
            .event("diagram", &format!("opened the {} editor", doc.label()));
        if doc == DiagramDoc::Excalidraw {
            self.log.event("diagram", "gpui-excalidraw editor is live");
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Apply a visual edit to the open Mermaid source (the view side of two-way sync, D164).
    fn diagram_apply(
        &mut self,
        edit: regolith_markdown_mermaid_editor::Edit,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.diagram.as_mut() else {
            return;
        };
        match state.apply(&edit) {
            Ok(description) => {
                self.log.event("diagram", &description);
            }
            Err(error) => {
                state.message = error.to_string();
                self.log.event("diagram", &format!("edit refused: {error}"));
            }
        }
        if let Some(input) = self.diagram_source_input.as_ref() {
            let source = self
                .diagram
                .as_ref()
                .map(|s| s.source.clone())
                .unwrap_or_default();
            input.update(cx, |box_, cx| box_.set_text(&source, cx));
        }
        cx.notify();
    }

    /// Apply a change typed into the source box (the source side of two-way sync, D164).
    fn diagram_set_source(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self
            .diagram_source_input
            .as_ref()
            .map(|input| input.read(cx).text(cx))
        else {
            return;
        };
        if let Some(state) = self.diagram.as_mut()
            && let Err(error) = state.set_source(source)
        {
            self.log
                .event("diagram", &format!("source refused: {error}"));
        } else {
            self.log.event("diagram", "source updated the diagram");
        }
        cx.notify();
    }

    /// Rename the selected node from the property box (D164).
    fn diagram_rename(&mut self, cx: &mut Context<Self>) {
        let (id, label) = {
            let Some(input) = self.diagram_property_input.as_ref() else {
                return;
            };
            let Some(state) = self.diagram.as_ref() else {
                return;
            };
            let Some(id) = state.selected.clone() else {
                return;
            };
            (id, input.read(cx).text(cx))
        };
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::RenameNode { id, label },
            cx,
        );
    }

    /// Keep the tab's scene text in step with the live editor, so an export or a tab switch never
    /// uses a stale copy of what the person drew (D161).
    fn sync_excalidraw_source(&mut self, cx: &mut Context<Self>) {
        if !self
            .diagram
            .as_ref()
            .is_some_and(|state| state.doc == DiagramDoc::Excalidraw)
        {
            return;
        }
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return;
        };
        let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
            return;
        };
        if let Ok(json) = editor.read(cx).scene_json()
            && let Some(state) = self.diagram.as_mut()
        {
            state.source = json;
        }
    }

    /// Save the live gpui-excalidraw scene as a real `.excalidraw` file in the vault (D161).
    /// A fresh file for a new diagram. Never overwrite an unrelated file with a fixed name (INV-NOWRITE,
    /// D179 audit); a scene opened from a vault path is written back to that path instead.
    fn diagram_output_path(&self, stem: &str, extension: &str) -> PathBuf {
        let candidate = |name: String| self.vault_root.join(name);
        let name = format!("{stem}.{extension}");
        if !candidate(name.clone()).exists() {
            return candidate(name);
        }
        for n in 2..1000 {
            let name = format!("{stem}-{n}.{extension}");
            if !candidate(name.clone()).exists() {
                return candidate(name);
            }
        }
        candidate(name)
    }

    /// Where a diagram's source came from, or the default stem when it was created in the app.
    fn diagram_stem(&self) -> String {
        self.diagram
            .as_ref()
            .and_then(|state| state.path.as_deref())
            .and_then(|path| {
                PathBuf::from(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "diagram".to_string())
    }

    fn diagram_save_scene(&mut self, cx: &mut Context<Self>) {
        self.sync_excalidraw_source(cx);
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return;
        };
        let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
            return;
        };
        let json = match editor.read(cx).scene_json() {
            Ok(json) => json,
            Err(error) => {
                self.diagram_message(error, cx);
                return;
            }
        };
        // D179 audit: save back to the file this scene was opened from; a new scene gets a fresh name.
        let path = self
            .diagram
            .as_ref()
            .and_then(|state| state.path.as_deref())
            .map(|source| self.vault_root.join(source))
            .unwrap_or_else(|| self.diagram_output_path("scene", "excalidraw"));
        match std::fs::write(&path, json.as_bytes()) {
            Ok(()) => {
                let message = format!("saved {}", path.display());
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
            Err(error) => {
                let message = format!("save failed: {error}");
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
        }
    }

    /// Export the visible diagram to a real file in the vault, so export is more than a caption (D164).
    /// For Excalidraw the bytes come from the real editor's own exporters (D161).
    fn diagram_export(&mut self, png: bool, cx: &mut Context<Self>) {
        self.sync_excalidraw_source(cx);
        let Some(doc) = self.diagram.as_ref().map(|state| state.doc) else {
            return;
        };
        let (name, bytes): (String, Vec<u8>) = if doc == DiagramDoc::Excalidraw {
            let Some(id) = self.tabs.active().map(|tab| tab.id) else {
                return;
            };
            let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
                return;
            };
            let result = {
                let editor = editor.read(cx);
                if png {
                    editor
                        .export_png_bytes(2.0)
                        .map(|bytes| ("diagram.png".to_string(), bytes))
                } else {
                    Ok((
                        "diagram.svg".to_string(),
                        editor.export_svg_string().into_bytes(),
                    ))
                }
            };
            match result {
                Ok(exported) => exported,
                Err(error) => {
                    self.diagram_message(error, cx);
                    return;
                }
            }
        } else if png {
            match self.diagram.as_ref().expect("checked").png(1280, 720) {
                Ok(bytes) => ("diagram.png".to_string(), bytes),
                Err(error) => {
                    self.diagram_message(error.to_string(), cx);
                    return;
                }
            }
        } else {
            match self.diagram.as_ref().expect("checked").svg() {
                Ok(svg) => ("diagram.svg".to_string(), svg.into_bytes()),
                Err(error) => {
                    self.diagram_message(error.to_string(), cx);
                    return;
                }
            }
        };
        // D179 audit: export beside the scene's own file with its stem, never a fixed name that
        // could overwrite an unrelated file.
        let extension = name.rsplit('.').next().unwrap_or("svg");
        let path = self.diagram_output_path(&self.diagram_stem(), extension);
        match std::fs::write(&path, &bytes) {
            Ok(()) => {
                let message = format!("exported {}", path.display());
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
            Err(error) => {
                let message = format!("export failed: {error}");
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
        }
    }

    fn diagram_message(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(state) = self.diagram.as_mut() {
            state.message = message;
        }
        cx.notify();
    }

    /// Build the box used to type a fresh Mermaid source. Submitting applies it to the diagram.
    fn diagram_open_source_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.log.event("diagram", "opened the source editor");
        let source = self
            .diagram
            .as_ref()
            .map(|s| s.source.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| TextBox::new("Mermaid source", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&source, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.diagram_set_source(cx);
                }
            },
        )
        .detach();
        self.diagram_source_input = Some(input.clone());
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// Build the property box for the selected node's label.
    fn diagram_open_property_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.log.event("diagram", "opened the property editor");
        let label = self
            .diagram
            .as_ref()
            .and_then(|s| {
                s.selected
                    .as_ref()
                    .and_then(|id| s.diagram().ok()?.node(id).map(|n| n.label.clone()))
            })
            .unwrap_or_default();
        let input = cx.new(|cx| TextBox::new("Node label", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&label, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.diagram_rename(cx);
                }
            },
        )
        .detach();
        self.diagram_property_input = Some(input.clone());
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// The native diagram view: a drawn canvas, a source box and the controls that edit it (D151, D163, D164).
    fn diagram_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.diagram.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let doc = state.doc;
        let status = state.message.clone();
        if doc == DiagramDoc::Excalidraw {
            // D161: the real gpui-excalidraw canvas, not an SVG picture. The Mermaid-only node
            // canvas below is not used for this kind; the editor owns its own tools and undo.
            let excalidraw_editor = self
                .tabs
                .active()
                .and_then(|tab| self.excalidraw_editors.get(&tab.id))
                .cloned();
            let mut toolbar = div()
                .id("diagram-toolbar")
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(12.))
                .py(px(3.))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_size(self.metrics.text(2))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(self.msgf("diagram.title", &[("kind", doc.label())])),
                );
            toolbar = toolbar
                .child(
                    div()
                        .id("diagram-export-svg")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.export_svg"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.diagram_export(false, cx)
                        }))
                        .child(self.msg("diagram.export_svg")),
                )
                .child(
                    div()
                        .id("diagram-export-png")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.export_png"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.diagram_export(true, cx)
                        }))
                        .child(self.msg("diagram.export_png")),
                )
                .child(
                    div()
                        .id("diagram-save-scene")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.save_scene"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.diagram_save_scene(cx)
                        }))
                        .child(self.msg("diagram.save_scene")),
                );
            let body = if let Some(editor) = excalidraw_editor {
                div()
                    .id("excalidraw-editor")
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .child(editor)
            } else {
                div()
                    .id("excalidraw-editor")
                    .flex_1()
                    .p_6()
                    .child(self.msg("panel.none_open"))
            };
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(body)
                .child(
                    div()
                        .px(px(12.))
                        .py(px(3.))
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(status),
                )
                .into_any_element();
        }
        let selected = state.selected.clone();
        // Take a snapshot of the geometry so the closure below has no borrow of `self`.
        let parsed = state.diagram().ok();
        let nodes: Vec<(String, String, f32, f32, f32, f32)> = parsed
            .as_ref()
            .map(|d| {
                d.nodes
                    .iter()
                    .map(|n| {
                        (
                            n.id.clone(),
                            n.label.clone(),
                            n.rect.x,
                            n.rect.y,
                            n.rect.width,
                            n.rect.height,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let edges: Vec<(f32, f32, f32, f32)> = parsed
            .as_ref()
            .map(|d| {
                d.edges
                    .iter()
                    .flat_map(|e| {
                        e.points
                            .windows(2)
                            .map(|w| (w[0].x, w[0].y, w[1].x, w[1].y))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let board_w = parsed
            .as_ref()
            .map(|d| d.width + 40.0)
            .unwrap_or(900.0)
            .max(640.0);
        let board_h = parsed
            .as_ref()
            .map(|d| d.height + 40.0)
            .unwrap_or(540.0)
            .max(420.0);
        let is_mermaid = doc == DiagramDoc::Mermaid;
        // Excalidraw and draw.io have no Mermaid node model: draw their SVG directly, as the attachment
        // tab does. Mermaid uses the hit-testable node/edge canvas below.
        let preview: Option<Arc<Image>> = if is_mermaid {
            None
        } else {
            state
                .svg()
                .ok()
                .map(|svg| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())))
        };
        let source_input = self.diagram_source_input.clone();
        let property_input = self.diagram_property_input.clone();

        let mut toolbar = div()
            .id("diagram-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .text_size(self.metrics.text(2))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.msgf("diagram.title", &[("kind", doc.label())])),
            );
        toolbar = toolbar
            .child(
                div()
                    .id("diagram-export-svg")
                    .role(Role::Button)
                    .aria_label(self.msg("diagram.export_svg"))
                    .px(px(8.))
                    .py(px(3.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.diagram_export(false, cx)
                    }))
                    .child(self.msg("diagram.export_svg")),
            )
            .child(
                div()
                    .id("diagram-export-png")
                    .role(Role::Button)
                    .aria_label(self.msg("diagram.export_png"))
                    .px(px(8.))
                    .py(px(3.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.diagram_export(true, cx)
                    }))
                    .child(self.msg("diagram.export_png")),
            );
        if is_mermaid {
            use regolith_markdown_mermaid_editor::{Direction, Edit, NodeShape};
            toolbar = toolbar
                .child(
                    div()
                        .id("diagram-add-node")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.add_node"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.diagram_apply(
                                Edit::AddNode {
                                    id: format!(
                                        "n{}",
                                        this.diagram.as_ref().map_or(0, |s| s
                                            .diagram()
                                            .map_or(0, |d| d.nodes.len()))
                                    ),
                                    label: "New node".to_string(),
                                    shape: NodeShape::Rectangle,
                                },
                                cx,
                            )
                        }))
                        .child(self.msg("diagram.add_node")),
                )
                .child(
                    div()
                        .id("diagram-add-edge")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.add_edge"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let (from, to) = this
                                .diagram
                                .as_ref()
                                .and_then(|s| s.diagram().ok())
                                .map(|d| {
                                    (
                                        d.nodes.first().map(|n| n.id.clone()).unwrap_or_default(),
                                        d.nodes.last().map(|n| n.id.clone()).unwrap_or_default(),
                                    )
                                })
                                .unwrap_or_default();
                            this.diagram_apply(
                                Edit::AddEdge {
                                    from,
                                    to,
                                    label: None,
                                },
                                cx,
                            )
                        }))
                        .child(self.msg("diagram.add_edge")),
                )
                .child(
                    div()
                        .id("diagram-delete-node")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.delete_node"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let Some(id) = this.diagram.as_ref().and_then(|s| s.selected.clone())
                            else {
                                return;
                            };
                            this.diagram_apply(Edit::DeleteNode { id }, cx)
                        }))
                        .child(self.msg("diagram.delete_node")),
                )
                .child(
                    div()
                        .id("diagram-direction")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.direction_lr"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.diagram_apply(
                                Edit::SetDirection {
                                    direction: Direction::LeftRight,
                                },
                                cx,
                            )
                        }))
                        .child(self.msg("diagram.direction_lr")),
                )
                .child(
                    div()
                        .id("diagram-source")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.edit_source"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.diagram_open_source_input(window, cx)
                        }))
                        .child(self.msg("diagram.edit_source")),
                )
                .child(
                    div()
                        .id("diagram-properties")
                        .role(Role::Button)
                        .aria_label(self.msg("diagram.properties"))
                        .px(px(8.))
                        .py(px(3.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.diagram_open_property_input(window, cx)
                        }))
                        .child(self.msg("diagram.properties")),
                );
        }

        let mut board = div()
            .id("diagram-board")
            .relative()
            .w(px(board_w))
            .h(px(board_h))
            .overflow_hidden()
            .bg(rgb(p.surface))
            .child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2) in edges.clone() {
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                            path.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(p.accent));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        let has_preview = preview.is_some();
        if let Some(preview) = preview {
            board = board.child(
                img(preview)
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        if nodes.is_empty() && !has_preview {
            board = board.child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top(px(20.))
                    .child(format!("No nodes to draw. {status}")),
            );
        }
        for (id, label, x, y, w, h) in nodes {
            let chosen = selected.as_deref() == Some(id.as_str());
            board = board.child(
                div()
                    .id(SharedString::from(format!("diagram-node-{id}")))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w.max(24.0)))
                    .h(px(h.max(18.0)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .bg(rgb(p.surface))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        if let Some(state) = this.diagram.as_mut() {
                            state.selected = Some(id.clone());
                            state.message = format!("selected {}", id);
                        }
                        this.log.event("diagram", &format!("selected node {}", id));
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let mut column = div().flex_1().h_full().flex().flex_col().child(toolbar);
        column = column.child(
            div()
                .id("diagram-canvas-scroll")
                .flex_1()
                .overflow_scroll()
                .p_4()
                .child(board),
        );
        if let Some(input) = source_input {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("diagram.source"))
                    .child(input)
                    .child(
                        div()
                            .id("diagram-source-apply")
                            .role(Role::Button)
                            .aria_label(self.msg("diagram.apply_source"))
                            .px(px(8.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.diagram_set_source(cx)
                            }))
                            .child(self.msg("diagram.apply_source")),
                    ),
            );
        }
        if let Some(input) = property_input {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("diagram.label"))
                    .child(input)
                    .child(
                        div()
                            .id("diagram-rename")
                            .role(Role::Button)
                            .aria_label(self.msg("diagram.rename"))
                            .px(px(8.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.diagram_rename(cx)
                            }))
                            .child(self.msg("diagram.rename")),
                    ),
            );
        }
        let _ = window;
        column.into_any_element()
    }

    /// Add a free-positioned card at the next grid slot (item 12).
    fn canvas_add_card(&mut self, cx: &mut Context<Self>) {
        let n = self.canvas.next_id;
        let (col, row) = ((n % 4) as f32, (n / 4) as f32);
        self.canvas.cards.push(CanvasCard {
            id: n,
            x: 60.0 + col * 210.0,
            y: 60.0 + row * 130.0,
            text: format!("Card {}", n + 1),
        });
        self.canvas.next_id += 1;
        self.canvas.selected = Some(n);
        self.log.event("canvas", &format!("added card {}", n + 1));
        cx.notify();
    }

    /// Delete the selected card and every arrow that touches it (item 12).
    fn canvas_delete_card(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.canvas.selected else {
            return;
        };
        self.canvas.cards.retain(|c| c.id != id);
        self.canvas.arrows.retain(|a| a.from != id && a.to != id);
        self.canvas.selected = None;
        if self.canvas.link_from == Some(id) {
            self.canvas.link_from = None;
        }
        self.log
            .event("canvas", &format!("deleted card {}", id + 1));
        cx.notify();
    }

    /// Link the first selected card to the next one selected (item 12).
    fn canvas_link(&mut self, cx: &mut Context<Self>) {
        match self.canvas.link_from {
            None => {
                self.canvas.link_from = self.canvas.selected;
                if self.canvas.link_from.is_some() {
                    self.log.event("canvas", "link started");
                }
            }
            Some(from) => {
                if let Some(to) = self.canvas.selected
                    && from != to
                    && !self
                        .canvas
                        .arrows
                        .iter()
                        .any(|a| a.from == from && a.to == to)
                {
                    self.canvas.arrows.push(CanvasArrow { from, to });
                    self.log.event("canvas", "arrow added");
                }
                self.canvas.link_from = None;
            }
        }
        cx.notify();
    }

    /// The canvas view: draggable cards and the arrows between them (item 12).
    fn canvas_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let cards: Vec<CanvasCard> = self.canvas.cards.clone();
        let arrows = self.canvas.arrows.clone();
        let selected = self.canvas.selected;
        let linking = self.canvas.link_from.is_some();
        let mut board = div()
            .id("canvas-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(rgb(p.background))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if let Some((id, sx, sy, cx0, cy0)) = this.canvas.drag {
                    let (x, y) = window_point(ev.position);
                    if let Some(card) = this.canvas.cards.iter_mut().find(|c| c.id == id) {
                        card.x = cx0 + x - sx;
                        card.y = cy0 + y - sy;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.canvas.drag.take().is_some() {
                        this.log.event("canvas", "card moved");
                        cx.notify();
                    }
                }),
            );
        // Arrows first, so cards paint above their ends.
        let lines: Vec<(f32, f32, f32, f32)> = arrows
            .iter()
            .filter_map(|a| {
                let from = cards.iter().find(|c| c.id == a.from)?;
                let to = cards.iter().find(|c| c.id == a.to)?;
                Some((from.x + 75.0, from.y + 35.0, to.x + 75.0, to.y + 35.0))
            })
            .collect();
        if !lines.is_empty() {
            board = board.child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2) in lines.clone() {
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                            path.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(p.accent));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        for card in &cards {
            let chosen = selected == Some(card.id);
            let linking_source = self.canvas.link_from == Some(card.id);
            let (x, y, id) = (card.x, card.y, card.id);
            let text = card.text.clone();
            board = board.child(
                div()
                    .id(("canvas-card", id))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(150.))
                    .h(px(70.))
                    .p_2()
                    .border_2()
                    .border_color(rgb(if linking_source {
                        0x00aa00
                    } else if chosen {
                        p.accent
                    } else {
                        p.border
                    }))
                    .bg(rgb(p.surface))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            let (px_, py) = window_point(ev.position);
                            this.canvas.selected = Some(id);
                            this.canvas.drag = Some((id, px_, py, x, y));
                            cx.notify();
                        }),
                    )
                    .child(text),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .id("canvas-add")
                            .role(Role::Button)
                            .aria_label(self.msg("canvas.add_card"))
                            .px(px(10.))
                            .py(px(4.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _window, cx| this.canvas_add_card(cx)))
                            .child(self.msg("canvas.add_card")),
                    )
                    .child(
                        div()
                            .id("canvas-link")
                            .role(Role::Button)
                            .aria_label(if linking {
                                self.msg("canvas.link_pick_target")
                            } else {
                                self.msg("canvas.link")
                            })
                            .px(px(10.))
                            .py(px(4.))
                            .border_1()
                            .border_color(rgb(if linking { 0x00aa00 } else { p.border }))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _window, cx| this.canvas_link(cx)))
                            .child(if linking {
                                self.msg("canvas.link_pick_target")
                            } else {
                                self.msg("canvas.link")
                            }),
                    )
                    .child(
                        div()
                            .id("canvas-delete")
                            .role(Role::Button)
                            .aria_label(self.msg("canvas.delete_card"))
                            .px(px(10.))
                            .py(px(4.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, _window, cx| this.canvas_delete_card(cx)),
                            )
                            .child(self.msg("canvas.delete_card")),
                    ),
            )
            .child(board)
            .into_any_element()
    }

    /// Open a tab that shows one read-only note reached through an ordinary file link (D172). There is no
    /// vault registry or vault browser: the link is a path on disk, like any other Markdown link.
    fn open_foreign_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::CrossVault {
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
            view: TabView::CrossVault,
            collapsed: BTreeSet::new(),
        });
        cx.notify();
    }

    /// Read a linked note straight from disk and show it read-only (D151, D172). Nothing is written and the
    /// current vault's session, watcher and index are left alone.
    fn open_foreign_note(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_foreign_tab(window, cx);
        let (text, error) = match std::fs::read_to_string(&path) {
            Ok(text) => (text, None),
            Err(e) => (
                self.msgf("crossvault.read_error", &[("error", &format!("{e}"))]),
                Some(e.to_string()),
            ),
        };
        self.log
            .event("cross-vault", &format!("opened {}", path.display()));
        self.foreign_note = Some(ForeignNoteState { path, text });
        if let Some(error) = error {
            self.status = error;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The read-only view of one linked note: its path and text, with no editing controls (D172).
    fn foreign_note_pane(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if let Some(f) = self.foreign_note.as_ref() {
            div()
                .id("foreign-note-page")
                .h_full()
                .flex_1()
                .overflow_y_scroll()
                .p_6()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(self.metrics.text(3))
                        .child(f.path.display().to_string()),
                )
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(self.msg("crossvault.title")),
                )
                .child(div().whitespace_normal().child(f.text.clone()))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .p_6()
                .text_color(rgb(p.muted))
                .into_any_element()
        }
    }

    /// Run OCR on a vault image with the real `ocrs` engine (item 19). The two model files are supplied by the
    /// user (settings or `REGOLITH_OCR_DET`/`REGOLITH_OCR_REC`); without them the tab says where to put them.
    /// The queue in `extract` handles batch jobs; this is the single opened file, run in place so the result can
    /// be shown immediately.
    fn run_ocr(&mut self, path: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        // Logged before anything can fail, so the click itself is observable whether or not the models
        // are installed: the XTEST suite asserts this line, then asserts the result separately.
        self.log.event("ocr", &format!("run {}", path.as_str()));
        if self.tab().view != TabView::Ocr {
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
                view: TabView::Ocr,
                collapsed: BTreeSet::new(),
            });
        }
        let settings = crate::themepref::ocr_settings();
        let (Some(det), Some(rec)) = (settings.detection.clone(), settings.recognition.clone())
        else {
            self.ocr.status = self.msg("ocr.no_models");
            self.log.event("ocr", "no models configured");
            cx.notify();
            return;
        };
        let engine = match regolith_markdown_extract::OcrsEngine::load(&det, &rec) {
            Ok(e) => e,
            Err(e) => {
                self.ocr.status = format!("{e:?}");
                self.log.event("ocr", &format!("load failed: {e:?}"));
                cx.notify();
                return;
            }
        };
        let bytes = std::fs::read(self.vault_root.join(path.as_str()));
        let gray = bytes.ok().and_then(|b| decode_png(&b).ok()).map(|r| {
            let mut values = Vec::with_capacity(r.width as usize * r.height as usize);
            for chunk in r.rgba.as_chunks::<4>().0 {
                // Rec. 601 luma, the same weights the PNG decoder uses for grayscale conversion.
                values.push(
                    ((chunk[0] as u32 * 77 + chunk[1] as u32 * 150 + chunk[2] as u32 * 29) / 256)
                        as u8,
                );
            }
            regolith_markdown_extract::OcrImage {
                width: r.width,
                height: r.height,
                gray: values,
            }
        });
        let Some(image) = gray else {
            self.ocr.status = self.msg("ocr.decode_failed");
            self.log
                .event("ocr", &format!("cannot decode {}", path.as_str()));
            cx.notify();
            return;
        };
        use regolith_markdown_extract::OcrEngine;
        match engine.recognize(&image, &["en".to_string()]) {
            Ok(text) => {
                self.log.event(
                    "ocr",
                    &format!("read {} characters from {}", text.len(), path.as_str()),
                );
                self.ocr.text = text.clone();
                self.ocr.status = self.msg("ocr.done");
                self.ocr.path = Some(path.clone());
            }
            Err(e) => {
                self.log.event("ocr", &format!("recognize failed: {e:?}"));
                self.ocr.status = format!("{e:?}");
            }
        }
        cx.notify();
    }

    /// The OCR tab: the text of the last image and the model status (item 19).
    fn ocr_pane(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut view = div()
            .id("ocr-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("ocr.title")),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.ocr.status.clone()),
            );
        if let Some(path) = &self.ocr.path {
            view = view.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(path.as_str().to_string()),
            );
        }
        if !self.ocr.text.is_empty() {
            view = view.child(
                div()
                    .id("ocr-result")
                    .p_4()
                    .border_1()
                    .border_color(rgb(p.border))
                    .whitespace_normal()
                    .child(self.ocr.text.clone()),
            );
        }
        view.into_any_element()
    }

    /// Open a raster attachment in the image editor (item 18). `media` has the whole pixel pipeline; the window
    /// only supplies the bytes and the controls. Edits stay in memory until **Save a copy** is pressed.
    fn open_image_editor(&mut self, path: &VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        let disk = self.vault_root.join(path.as_str());
        let bytes = match std::fs::read(&disk) {
            Ok(b) => b,
            Err(e) => {
                self.log
                    .event("image", &format!("cannot read {}: {e}", path.as_str()));
                return;
            }
        };
        let raster = match decode_png(&bytes) {
            Ok(r) => r,
            Err(e) => {
                self.log
                    .event("image", &format!("cannot decode {}: {e:?}", path.as_str()));
                return;
            }
        };
        if self.tab().view == TabView::ImageEditor {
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
            view: TabView::ImageEditor,
            collapsed: BTreeSet::new(),
        });
        self.image_editor = Some(ImageEditorState {
            path: path.clone(),
            session: EditSession::new(raster),
            tool: ImageTool::None,
            drag_from: None,
            points: Vec::new(),
            origin: std::rc::Rc::new(std::cell::RefCell::new((0.0, 0.0))),
            scale: 1.0,
            text_anchor: None,
            text_drag: None,
            text_input: None,
            text_size: 24.0,
            text_color: [255, 255, 255, 255],
        });
        self.log
            .event("image", &format!("editor opened {}", path.as_str()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Apply a transform to the current image as one undoable step (item 18), or restyle the label
    /// that is still the last step (D231).
    fn image_editor_transform(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        if let Some(style) = kind.strip_prefix("text-") {
            match style {
                "bigger" => ed.text_size = (ed.text_size + 4.0).min(96.0),
                "smaller" => ed.text_size = (ed.text_size - 4.0).max(8.0),
                "white" => ed.text_color = [255, 255, 255, 255],
                "yellow" => ed.text_color = [255, 220, 0, 255],
                _ => return,
            }
            if let Some(anchor) = ed.text_anchor.as_mut() {
                anchor.size = ed.text_size;
                anchor.color = ed.text_color;
                anchor.redraw(&mut ed.session);
            }
            let detail = if style == "white" || style == "yellow" {
                format!("text colour {style}")
            } else {
                format!("text size {:.0}", ed.text_size)
            };
            self.log.event("image", &detail);
            cx.notify();
            return;
        }
        let (w, h) = (ed.session.current().width, ed.session.current().height);
        match kind {
            "rotate+15" => ed.session.rotate_free(15.0, [0, 0, 0, 0]),
            "rotate-15" => ed.session.rotate_free(-15.0, [0, 0, 0, 0]),
            "flip-h" => ed.session.flip(Axis::Horizontal),
            "flip-v" => ed.session.flip(Axis::Vertical),
            "half" => ed.session.resize((w / 2).max(1), (h / 2).max(1)),
            "double" => ed.session.resize(w.saturating_mul(2), h.saturating_mul(2)),
            "undo" => {
                ed.session.undo();
            }
            "redo" => {
                ed.session.redo();
            }
            "save" => {
                let out = ed.path.stem().to_string() + "-edited.png";
                let target = self.vault_root.join(&out);
                let bytes = encode_png(ed.session.current());
                match std::fs::write(&target, bytes) {
                    Ok(()) => self.log.event("image", &format!("saved a copy {out}")),
                    Err(e) => self.log.event("image", &format!("save failed: {e}")),
                }
                cx.notify();
                return;
            }
            "save-jxl" => {
                // D148: photographs are written as JPEG XL, never as ordinary JPEG. Quality 90 is
                // libjxl's visually-lossless setting; a lossless copy is available in `media`.
                let out = ed.path.stem().to_string() + "-edited.jxl";
                let target = self.vault_root.join(&out);
                match encode_jpegxl(ed.session.current(), 90) {
                    Ok(bytes) => match std::fs::write(&target, bytes) {
                        Ok(()) => self
                            .log
                            .event("image", &format!("saved a JPEG XL copy {out}")),
                        Err(e) => self
                            .log
                            .event("image", &format!("JPEG XL save failed: {e}")),
                    },
                    Err(e) => self
                        .log
                        .event("image", &format!("JPEG XL encode failed: {e:?}")),
                }
                cx.notify();
                return;
            }
            "replace" => {
                let path = ed.path.clone();
                // Acknowledge the click before the snapshot and write: the replacement can take
                // longer than the harness's click-retry window on a loaded machine, and the capture
                // waits for the completion line below (D233).
                self.log
                    .event("image", &format!("replacing {}", path.as_str()));
                let bytes = encode_png(ed.session.current());
                match self.with_session(|s| s.replace_image(&path, &bytes)) {
                    Some(Ok(())) => self
                        .log
                        .event("image", &format!("replaced {}", path.as_str())),
                    Some(Err(e)) => self.log.event("image", &format!("replace refused: {e:?}")),
                    None => self.log.event("image", "replace refused: no session"),
                }
                cx.notify();
                return;
            }
            _ => return,
        }
        // Every other operation ends the label's editable step: its base is no longer the image
        // before it.
        ed.text_anchor = None;
        ed.text_drag = None;
        self.log.event("image", &format!("applied {kind}"));
        cx.notify();
    }

    /// Choose the active drawing tool (item 18). The text tool also gets its label box, focused so
    /// typing goes into it rather than into the note behind the tab.
    fn image_editor_tool(&mut self, tool: ImageTool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        ed.tool = tool;
        ed.drag_from = None;
        ed.points.clear();
        ed.text_drag = None;
        if tool == ImageTool::Text {
            let input = match ed.text_input.as_ref() {
                Some(input) => input.clone(),
                None => {
                    let input =
                        cx.new(|cx| crate::textbox::TextBox::new("Annotation text", window, cx));
                    ed.text_input = Some(input.clone());
                    input
                }
            };
            input.update(cx, |box_, cx| box_.focus(window, cx));
        }
        self.log.event("image", &format!("tool {:?}", tool));
        cx.notify();
    }

    /// Turn a window point into a raster pixel using the origin and scale captured by the canvas each frame.
    fn image_point(&self, at: (f32, f32)) -> (f32, f32) {
        let Some(ed) = self.image_editor.as_ref() else {
            return (0.0, 0.0);
        };
        let (ox, oy) = *ed.origin.borrow();
        let s = ed.scale.max(0.001);
        ((at.0 - ox) / s, (at.1 - oy) / s)
    }

    /// A press on the image starts a stroke or a shape, selects a placed label, or places a new one
    /// (item 18, D231).
    fn image_editor_down(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let p = self.image_point(at);
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        if ed.tool == ImageTool::None {
            return;
        }
        let (w, h) = (
            ed.session.current().width as f32,
            ed.session.current().height as f32,
        );
        let p = (p.0.clamp(0.0, w), p.1.clamp(0.0, h));
        if ed.tool == ImageTool::Text {
            if let Some(anchor) = ed.text_anchor.as_ref()
                && anchor.contains(p)
            {
                ed.text_drag = Some((p.0 - anchor.at.0, p.1 - anchor.at.1));
                self.log.event("image", "selected text");
                cx.notify();
                return;
            }
            let text = ed
                .text_input
                .as_ref()
                .map(|input| input.read(cx).text(cx))
                .unwrap_or_default();
            if text.trim().is_empty() {
                self.log.event("image", "no text to place");
                return;
            }
            let anchor = TextAnchor {
                base: ed.session.current().clone(),
                text,
                at: p,
                size: ed.text_size,
                color: ed.text_color,
            };
            ed.session.annotate(&[anchor.annotation()]);
            ed.text_anchor = Some(anchor);
            ed.text_drag = None;
            self.log.event("image", "placed text");
            cx.notify();
            return;
        }
        if matches!(ed.tool, ImageTool::Pen | ImageTool::Highlighter) {
            ed.points.push(p);
        } else {
            ed.drag_from = Some(p);
        }
        cx.notify();
    }

    /// Finish a stroke or shape as one undoable annotation, or end a label drag (item 18, D231).
    fn image_editor_up(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let p = self.image_point(at);
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        let (w, h) = (
            ed.session.current().width as f32,
            ed.session.current().height as f32,
        );
        let end = (p.0.clamp(0.0, w), p.1.clamp(0.0, h));
        if ed.tool == ImageTool::Text {
            if ed.text_drag.take().is_some() {
                self.log.event("image", "moved text");
            }
            cx.notify();
            return;
        }
        let color: ImagePixel = [0, 220, 80, 255]; // green: visible on the red/blue test swatch
        let annotation = match ed.tool {
            ImageTool::Line => ed.drag_from.map(|from| ImageAnnotation::Line {
                from,
                to: end,
                width: 2.0,
                color,
            }),
            ImageTool::Rectangle => ed.drag_from.map(|from| ImageAnnotation::Rectangle {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                width: 2.0,
                color,
            }),
            ImageTool::Ellipse => ed.drag_from.map(|from| ImageAnnotation::Ellipse {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                width: 2.0,
                color,
            }),
            ImageTool::Soften => ed.drag_from.map(|from| {
                regolith_markdown_media::soften_region(
                    ImageRect {
                        x: from.0.min(end.0).max(0.0) as u32,
                        y: from.1.min(end.1).max(0.0) as u32,
                        width: (end.0 - from.0).abs().max(1.0) as u32,
                        height: (end.1 - from.1).abs().max(1.0) as u32,
                    },
                    3,
                )
            }),
            ImageTool::Pixelate => ed.drag_from.map(|from| ImageAnnotation::Pixelate {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                block: 4,
            }),
            ImageTool::Marker => Some(ImageAnnotation::Marker {
                center: end,
                number: 1,
                radius: 8.0,
                color,
            }),
            ImageTool::Pen => {
                if ed.points.len() >= 2 {
                    Some(ImageAnnotation::Pen {
                        points: std::mem::take(&mut ed.points),
                        width: 2.0,
                        color,
                    })
                } else {
                    ed.points.clear();
                    None
                }
            }
            ImageTool::Highlighter => {
                if ed.points.len() >= 2 {
                    Some(ImageAnnotation::Highlighter {
                        points: std::mem::take(&mut ed.points),
                        width: 8.0,
                        color: [255, 220, 0, 100],
                    })
                } else {
                    ed.points.clear();
                    None
                }
            }
            ImageTool::None | ImageTool::Text => None,
        };
        ed.drag_from = None;
        if let Some(annotation) = annotation {
            ed.session.annotate(&[annotation]);
            // Drawing after placing a label makes the label part of an older step.
            ed.text_anchor = None;
            ed.text_drag = None;
            self.log.event("image", &format!("drew {:?}", ed.tool));
        }
        cx.notify();
    }

    /// The image editor tab: a toolbar of real operations and the current raster drawn as a PNG (item 18).
    fn image_editor_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(ed) = self.image_editor.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("image.none_open"))
                .into_any_element();
        };
        let raster = ed.session.current();
        let (rw, rh) = (raster.width, raster.height);
        let display_w = rw.clamp(1, 900) as f32;
        let display_h = (rh as f32 * display_w / rw as f32).max(1.0);
        let scale = rw as f32 / display_w;
        let origin = ed.origin.clone();
        let bytes = std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, encode_png(raster)));
        let tool = ed.tool;
        // A debug name is not a label: show the tool the user picked, and nothing when none is picked.
        let tool_label = match tool {
            ImageTool::None => None,
            ImageTool::Line => Some(self.msg("image.line")),
            ImageTool::Rectangle => Some(self.msg("image.rectangle")),
            ImageTool::Ellipse => Some(self.msg("image.ellipse")),
            ImageTool::Pen => Some(self.msg("image.pen")),
            ImageTool::Highlighter => Some(self.msg("image.highlighter")),
            ImageTool::Soften => Some(self.msg("image.soften")),
            ImageTool::Pixelate => Some(self.msg("image.pixelate")),
            ImageTool::Marker => Some(self.msg("image.marker")),
            ImageTool::Text => Some(self.msg("image.text")),
        };
        let name = ed.path.file_name().to_string();
        let mut bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border));
        let button = |id: &'static str, label: String, action: ImageAction| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .px(px(8.))
                .py(px(3.))
                .border_1()
                .border_color(rgb(p.border))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| match action {
                    ImageAction::Transform(k) => this.image_editor_transform(k, cx),
                    ImageAction::Tool(t) => this.image_editor_tool(t, window, cx),
                }))
                .child(label)
        };
        bar = bar
            .child(button(
                "img-rot-l",
                self.msg("image.rotate_left"),
                ImageAction::Transform("rotate-15"),
            ))
            .child(button(
                "img-rot-r",
                self.msg("image.rotate_right"),
                ImageAction::Transform("rotate+15"),
            ))
            .child(button(
                "img-flip-h",
                self.msg("image.flip_h"),
                ImageAction::Transform("flip-h"),
            ))
            .child(button(
                "img-flip-v",
                self.msg("image.flip_v"),
                ImageAction::Transform("flip-v"),
            ))
            .child(button(
                "img-half",
                self.msg("image.half"),
                ImageAction::Transform("half"),
            ))
            .child(button(
                "img-double",
                self.msg("image.double"),
                ImageAction::Transform("double"),
            ))
            .child(button(
                "img-line",
                self.msg("image.line"),
                ImageAction::Tool(ImageTool::Line),
            ))
            .child(button(
                "img-rect",
                self.msg("image.rectangle"),
                ImageAction::Tool(ImageTool::Rectangle),
            ))
            .child(button(
                "img-ellipse",
                self.msg("image.ellipse"),
                ImageAction::Tool(ImageTool::Ellipse),
            ))
            .child(button(
                "img-pen",
                self.msg("image.pen"),
                ImageAction::Tool(ImageTool::Pen),
            ))
            .child(button(
                "img-highlight",
                self.msg("image.highlighter"),
                ImageAction::Tool(ImageTool::Highlighter),
            ))
            .child(button(
                "img-soften",
                self.msg("image.soften"),
                ImageAction::Tool(ImageTool::Soften),
            ))
            .child(button(
                "img-pixelate",
                self.msg("image.pixelate"),
                ImageAction::Tool(ImageTool::Pixelate),
            ))
            .child(button(
                "img-marker",
                self.msg("image.marker"),
                ImageAction::Tool(ImageTool::Marker),
            ))
            .child(button(
                "img-undo",
                self.msg("image.undo"),
                ImageAction::Transform("undo"),
            ))
            .child(button(
                "img-redo",
                self.msg("image.redo"),
                ImageAction::Transform("redo"),
            ))
            .child(button(
                "img-save",
                self.msg("image.save_copy"),
                ImageAction::Transform("save"),
            ))
            .child(button(
                "img-save-jxl",
                self.msg("image.save_jxl"),
                ImageAction::Transform("save-jxl"),
            ))
            .child(button(
                "img-text",
                self.msg("image.text"),
                ImageAction::Tool(ImageTool::Text),
            ))
            .child(button(
                "img-replace",
                self.msg("image.replace"),
                ImageAction::Transform("replace"),
            ));
        // The label's own controls get a row of their own, so choosing the text tool never re-wraps
        // the toolbar above and moves the measured buttons.
        let style_row: Option<AnyElement> = if tool == ImageTool::Text {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border));
            row = row
                .child(button(
                    "img-text-bigger",
                    self.msg("image.text_bigger"),
                    ImageAction::Transform("text-bigger"),
                ))
                .child(button(
                    "img-text-smaller",
                    self.msg("image.text_smaller"),
                    ImageAction::Transform("text-smaller"),
                ))
                .child(button(
                    "img-text-white",
                    self.msg("image.text_white"),
                    ImageAction::Transform("text-white"),
                ))
                .child(button(
                    "img-text-yellow",
                    self.msg("image.text_yellow"),
                    ImageAction::Transform("text-yellow"),
                ));
            if let Some(input) = ed.text_input.as_ref() {
                row = row.child(div().w(px(240.)).child(input.clone()));
            }
            Some(row.into_any_element())
        } else {
            None
        };
        // `scale` is captured by value: the canvas records where the image starts so clicks map to pixels.
        let canvas = canvas(
            move |bounds, _window, _cx| {
                *origin.borrow_mut() = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                scale
            },
            move |_bounds, scale, _window, _cx| {
                let _ = scale;
            },
        )
        .absolute()
        .size_full();
        let board = div()
            .id("image-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                let p = this.image_point(window_point(ev.position));
                let Some(ed) = this.image_editor.as_mut() else {
                    return;
                };
                if ed.tool == ImageTool::Text {
                    if let (Some(drag), Some(anchor)) = (ed.text_drag, ed.text_anchor.as_mut()) {
                        anchor.at = (p.0 - drag.0, p.1 - drag.1);
                        anchor.redraw(&mut ed.session);
                        cx.notify();
                    }
                    return;
                }
                if matches!(ed.tool, ImageTool::Pen | ImageTool::Highlighter)
                    && !ed.points.is_empty()
                {
                    ed.points.push(p);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(display_w))
                    .h(px(display_h))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                            this.image_editor_down(window_point(ev.position), cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                            this.image_editor_up(window_point(ev.position), cx);
                        }),
                    )
                    .child(canvas)
                    .child(img(bytes).size_full().object_fit(ObjectFit::Fill)),
            );
        let mut column = div().flex().flex_col().size_full().child(bar);
        if let Some(row) = style_row {
            column = column.child(row);
        }
        column = column
            .child(div().px(px(12.)).py(px(4.)).child(match tool_label {
                Some(tool) => format!("{name}  {rw}x{rh}  {tool}"),
                None => format!("{name}  {rw}x{rh}"),
            }))
            .child(board);
        column.into_any_element()
    }

    /// Opens the template picker (item 24). The backend already implements expansion and insertion; the module
    /// `templates.rs` was orphaned with no action, menu or catalog entry. This wires it into a visible tab.
    fn open_templates_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Templates {
            return;
        }
        self.template_target_view = self.open_ref().map(|o| o.view);
        let paths: Vec<String> = self
            .with_session(|s| {
                s.templates()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.as_str().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let rows = crate::templates::template_choices(&paths, "")
            .into_iter()
            .map(|c| PanelRow {
                label: c.name,
                detail: c.path.clone(),
                path: c.path,
                line: 0,
            })
            .collect();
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
            view: TabView::Templates,
            collapsed: BTreeSet::new(),
        });
        self.templates_panel = Some(PanelState {
            rows,
            selected: None,
        });
        self.log.event("templates", "opened the template picker");
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn select_template(&mut self, index: usize, cx: &mut Context<Self>) {
        self.log
            .event("templates", &format!("selected template {index}"));
        if let Some(state) = self.templates_panel.as_mut() {
            state.selected = Some(index);
        }
        cx.notify();
    }

    /// Inserts the selected template at the caret of the note that was active before the picker opened.
    fn insert_selected_template(&mut self, cx: &mut Context<Self>) {
        let (path, view) = self
            .templates_panel
            .as_ref()
            .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned())
            .map(|r| (r.path, self.template_target_view))
            .unwrap_or_default();
        let (Some(path), Some(view)) = (VaultPath::new(&path).ok(), view) else {
            self.status = "Select a template with a note open first".to_string();
            cx.notify();
            return;
        };
        let result = self.with_session(|s| s.insert_template(view, &path));
        match result {
            Some(Ok(_)) => {
                self.status = format!("Inserted the template {}", path.as_str());
                self.log
                    .event("templates", &format!("inserted {}", path.as_str()));
            }
            Some(Err(e)) => self.status = format!("Could not insert the template: {e:?}"),
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
    }

    /// Creates a new note from the selected template and opens it.
    fn new_note_from_selected_template(&mut self, cx: &mut Context<Self>) {
        let path = self.templates_panel.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.rows.get(i))
                .map(|r| r.path.clone())
        });
        let (Some(template), Some(window_id)) = (path, self.window_id) else {
            self.status = "Select a template first".to_string();
            cx.notify();
            return;
        };
        let Ok(template) = VaultPath::new(&template) else {
            return;
        };
        let n = self
            .with_session(|s| s.list_files().map(|fs| fs.len()).unwrap_or(0))
            .unwrap_or(0);
        let target = match VaultPath::new(&format!("New note {n}.md")) {
            Ok(p) => p,
            Err(_) => return,
        };
        let result = self.with_session(|s| s.new_note_from_template(window_id, &target, &template));
        match result {
            Some(Ok(_)) => {
                self.status = format!("Created {} from the template", target.as_str());
                self.log.event(
                    "templates",
                    &format!("created a note from {}", template.as_str()),
                );
            }
            Some(Err(e)) => self.status = format!("Could not create the note: {e:?}"),
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
    }

    /// The template picker: a searchable list (the quick-switcher matcher) with insert and new-note actions.
    fn templates_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.templates_panel.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("templates.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id("template-list")
            .w(px(420.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("templates.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let label = row.label.clone();
            let detail = row.detail.clone();
            list = list.child(
                div()
                    .id(format!("template-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| this.select_template(i, cx)))
                    .child(label)
                    .child(div().text_color(rgb(p.muted)).child(detail)),
            );
        }
        let has_selection = state.selected.is_some();
        let detail = div()
            .id("template-detail")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("menu.templates")),
            )
            .child(
                div()
                    .id("template-insert")
                    .role(Role::Button)
                    .aria_label(self.msg("templates.insert"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(220.))
                    .border_1()
                    .border_color(rgb(if has_selection { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.insert_selected_template(cx)),
                    )
                    .child(self.msg("templates.insert")),
            )
            .child(
                div()
                    .id("template-new-note")
                    .role(Role::Button)
                    .aria_label(self.msg("templates.new_note"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(220.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.new_note_from_selected_template(cx)
                    }))
                    .child(self.msg("templates.new_note")),
            );
        div()
            .id("template-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Opens the Properties panel for the active note (item 23), reading frontmatter with the same syntax scanner
    /// the index uses. Nothing is written until the person edits a value.
    fn open_properties_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Properties {
            return;
        }
        self.property_target_view = self.open_ref().map(|o| o.view);
        let text = self.editor().read(cx).text().to_string();
        let rows: Vec<PropertyRow> = scan(&text)
            .frontmatter
            .map(|fm| {
                fm.properties
                    .into_iter()
                    .map(|p| {
                        let kind = match &p.value {
                            regolith_markdown_syntax::PropertyValue::Text(_) => "text",
                            regolith_markdown_syntax::PropertyValue::List(_) => "list",
                            regolith_markdown_syntax::PropertyValue::Number(_) => "number",
                            regolith_markdown_syntax::PropertyValue::Checkbox(_) => "checkbox",
                            regolith_markdown_syntax::PropertyValue::Date(_) => "date",
                            regolith_markdown_syntax::PropertyValue::DateTime(_) => "date-time",
                            regolith_markdown_syntax::PropertyValue::Other(_) => "raw",
                        }
                        .to_string();
                        let value = text[p.lines.clone()].to_string();
                        PropertyRow {
                            key: p.key,
                            kind,
                            value,
                            lines: p.lines,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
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
            view: TabView::Properties,
            collapsed: BTreeSet::new(),
        });
        self.properties = Some(PropertyState {
            rows,
            selected: None,
            input: None,
        });
        self.log.event("properties", "opened the properties panel");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Selects a property and fills the value editor with its exact text.
    fn select_property(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .properties
            .as_ref()
            .and_then(|s| s.rows.get(index))
            .map(|r| r.value.clone());
        let Some(value) = value else { return };
        if let Some(key) = self
            .properties
            .as_ref()
            .and_then(|s| s.rows.get(index))
            .map(|r| r.key.clone())
        {
            self.log.event("properties", &format!("selected {key}"));
        }
        let input = cx.new(|cx| crate::textbox::TextBox::new("Property value", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&value, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, source, event: &crate::textbox::TextBoxEvent, cx| {
                if matches!(event, crate::textbox::TextBoxEvent::Submit) {
                    this.apply_property_edit(source.read(cx).text(cx), cx);
                }
            },
        )
        .detach();
        if let Some(state) = self.properties.as_mut() {
            state.selected = Some(index);
            state.input = Some(input.clone());
        }
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// Applies the edited value as a targeted byte-range replacement (P2: never reparse and reserialize the note).
    fn apply_property_edit(&mut self, value: String, cx: &mut Context<Self>) {
        // Take everything needed out of the panel state first, so the mutable borrow of the source tab below
        // does not overlap the immutable borrow of `self.properties`.
        let (start, end, key) = {
            let Some(state) = self.properties.as_ref() else {
                return;
            };
            let Some(index) = state.selected else { return };
            let Some(row) = state.rows.get(index) else {
                return;
            };
            (
                row.lines.start.min(row.lines.end),
                row.lines.end.max(row.lines.start),
                row.key.clone(),
            )
        };
        let target = self.property_target_view;
        let editor = match target {
            Some(view) => self.slot_mut(view).map(|tab| tab.editor.clone()),
            None => None,
        };
        let Some(editor) = editor else {
            self.status = "The note was closed; reopen the Properties panel".to_string();
            cx.notify();
            return;
        };
        let mut text = editor.read(cx).text().to_string();
        if end > text.len() || start > end {
            self.status = "The note changed; reopen the Properties panel".to_string();
            cx.notify();
            return;
        }
        text.replace_range(start..end, &value);
        editor.update(cx, |ed, cx| ed.set_text(text, cx));
        self.status = format!("Updated the property {key}");
        self.log.event("properties", &format!("edited {key}"));
        cx.notify();
    }

    /// The Properties panel: a list of typed frontmatter keys and a single-line editor for the chosen value.
    fn properties_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.properties.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("properties.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id("properties-list")
            .w(px(420.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("properties.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let key = row.key.clone();
            let kind = row.kind.clone();
            let value = row.value.clone();
            let row_label = format!("{key} · {kind}");
            list = list.child(
                div()
                    .id(format!("property-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(row_label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_property(i, window, cx)),
                    )
                    .child(row_label)
                    .child(div().text_color(rgb(p.muted)).child(value)),
            );
        }
        let mut detail = div()
            .id("properties-detail")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("menu.properties")),
            );
        if let Some(input) = state.input.as_ref() {
            detail = detail.child(
                div()
                    .id("property-input")
                    .w(px(420.))
                    .h(px(32.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(input.clone()),
            );
            let key = state
                .selected
                .and_then(|i| state.rows.get(i))
                .map(|r| r.key.clone())
                .unwrap_or_default();
            detail = detail.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msgf("properties.editing", &[("key", &key)])),
            );
        } else {
            detail = detail.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msg("properties.select_hint")),
            );
        }
        div()
            .id("properties-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Opens the graph on the whole vault in its own tab (REQ-GRPH-1, A1). The tab keeps its own map state, so a
    /// note, a graph and a PDF can be open at the same time (owner order 2026-11-23).
    fn open_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A text-box screen must not stay floating over the map when the graph opens (D137).
        self.close_overlay(cx);
        if self.tab().view == TabView::Graph {
            cx.notify();
            return;
        }
        if self.focus_existing_tab(TabView::Graph, window, cx) {
            cx.notify();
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
            view: TabView::Graph,
            collapsed: BTreeSet::new(),
        });
        self.graph = Some(GraphView {
            data: GraphData::default(),
            positions: Vec::new(),
            hovered: None,
            list: false,
            scope: graphview::Scope::Global,
            generation: 0,
            cancel: CancelToken::new(),
            pending: false,
            viewport: Viewport::default(),
            pins: std::collections::BTreeMap::new(),
            anchor: None,
            focus: None,
            drag: None,
            index_version: 0,
            filter: graphfilter::FilterState::new(),
            notice: None,
            preview: None,
            text_box: None,
            tag_box: None,
            filters_open: false,
        });
        self.refresh_graph(cx);
        self.focus.focus(window, cx);
    }

    /// Changes the graph's filter and brings the graph up to date (REQ-GRPH-1). `change` receives the open note's
    /// folder prefix, so "this folder" keeps the folder the user is reading.
    fn edit_graph_filter(
        &mut self,
        change: impl FnOnce(&mut graphfilter::FilterState, Option<String>),
        cx: &mut Context<Self>,
    ) {
        let folder = self
            .open_ref()
            .and_then(|o| graphfilter::folder_prefix_of(o.path.as_str()));
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.filter, folder);
        }
        self.refresh_graph(cx);
    }

    /// Opens or closes the graph's text and tag filter row (D95). The boxes are made once and kept, so the
    /// graph and the caret survive the row being hidden.
    fn toggle_graph_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.graph.as_ref().is_some_and(|g| !g.filters_open);
        if open && self.graph.as_ref().is_some_and(|g| g.text_box.is_none()) {
            let text_placeholder = self.msg("graph.filter_text_placeholder");
            let tag_placeholder = self.msg("graph.filter_tags_placeholder");
            let text = cx.new(|cx| TextBox::new(text_placeholder, window, cx));
            cx.subscribe(
                &text,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_graph_filter_event(&source, *event, false, cx);
                },
            )
            .detach();
            let tags = cx.new(|cx| TextBox::new(tag_placeholder, window, cx));
            cx.subscribe(
                &tags,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_graph_filter_event(&source, *event, true, cx);
                },
            )
            .detach();
            if let Some(g) = self.graph.as_mut() {
                g.text_box = Some(text);
                g.tag_box = Some(tags);
            }
        }
        let boxes = self
            .graph
            .as_ref()
            .map(|g| (g.text_box.clone(), g.tag_box.clone()));
        if let Some(g) = self.graph.as_mut() {
            g.filters_open = open;
        }
        if open && let Some((Some(text), _)) = boxes {
            text.update(cx, |text, cx| text.focus(window, cx));
        }
        cx.notify();
    }

    /// What a filter box did: typing changes the graph, Enter and the arrows are ignored, and Escape closes
    /// the row (D95, REQ-GRPH-1).
    fn on_graph_filter_event(
        &mut self,
        source: &Entity<TextBox>,
        event: TextBoxEvent,
        is_tags: bool,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextBoxEvent::Changed => {
                // Log the control, never the typed text (the app log does not record typing).
                self.log.event(
                    "graph",
                    if is_tags {
                        "tag filter changed"
                    } else {
                        "name filter changed"
                    },
                );
                let text = source.read(cx).text(cx);
                if is_tags {
                    self.edit_graph_filter(
                        |f, _| {
                            f.tags = text
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .collect();
                        },
                        cx,
                    );
                } else {
                    self.edit_graph_filter(|f, _| f.text = text, cx);
                }
            }
            TextBoxEvent::Cancel => {
                if let Some(g) = self.graph.as_mut() {
                    g.filters_open = false;
                }
            }
            TextBoxEvent::Submit | TextBoxEvent::Previous | TextBoxEvent::Next => {}
        }
        cx.notify();
    }

    /// Makes `id` the node under the pointer and reads its preview (REQ-GRPH-6). Only note nodes have one. The read
    /// is bounded to four lines and 200 characters, and a note that cannot be read has none.
    fn set_graph_hover(&mut self, id: String, cx: &mut Context<Self>) {
        let is_note = self.graph.as_ref().is_some_and(|g| {
            g.data
                .nodes
                .iter()
                .any(|n| n.id == id && n.kind == NodeKind::Note)
        });
        let preview = if is_note {
            // A preview reads the note from disk through the session (it may be a note that is not open).
            VaultPath::new(&id)
                .ok()
                .and_then(|p| self.with_session(|s| s.read_file(&p).ok()).flatten())
                .map(|file| {
                    (
                        id.clone(),
                        graphfilter::preview_excerpt(&String::from_utf8_lossy(&file.bytes), 4, 200),
                    )
                })
        } else {
            None
        };
        if let Some(g) = self.graph.as_mut() {
            g.hovered = Some(id);
            g.preview = preview;
        }
        cx.notify();
    }

    /// Reads the index and lays the open graph out again from its previous positions (REQ-GRPH-3, REQ-GRPH-4).
    /// The index is read here, on the UI thread. The layout runs on a worker thread, and its positions are
    /// applied when it finishes, unless a newer request has been made since.
    fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        let full = self.graph_from_index();
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let vault_nodes = full.nodes.len();
        let scoped = match &g.scope {
            graphview::Scope::Global => full,
            graphview::Scope::Local {
                centre,
                depth,
                direction,
                ..
            } => graphview::local_view(&full, centre, *depth, *direction),
        };
        let (data, notice) =
            graphfilter::shown_graph(&scoped, vault_nodes, &g.filter, LARGE_GRAPH_NODES);
        g.notice = notice;
        g.index_version = version;
        if !g.positions.is_empty() && graphnav::same_structure(&g.data, &data) {
            // Only labels or tags changed: no node moved, so no layout runs (REQ-GRPH-3, REQ-GRPH-4).
            g.data = data;
            cx.notify();
            return;
        }
        g.data = data.clone();
        g.generation += 1;
        g.cancel.cancel();
        g.cancel = CancelToken::new();
        let token = g.cancel.clone();
        g.pending = true;
        let generation = g.generation;
        let key = graphnav::layout_cache_key(&data);
        let root: Option<std::path::PathBuf> = self.session_id.map(|_| self.vault_root.clone());
        // The first layout of a graph starts from its cached positions when there are some (REQ-GRPH-7).
        let mut previous = if g.positions.is_empty() {
            root.as_deref()
                .and_then(|r| read_layout_cache(r, &key))
                .unwrap_or_default()
        } else {
            g.positions.clone()
        };
        for (id, pinned) in &g.pins {
            if let Some(slot) = previous.iter_mut().find(|(i, _)| i == id) {
                slot.1 = *pinned;
            }
        }
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { layout_positions(&data, &previous, &token) });
        let cache_root = root;
        cx.spawn(async move |this, cx| {
            let positions = task.await;
            if let Some(r) = cache_root.as_deref() {
                write_layout_cache(r, &key, &positions);
            }
            this.update(cx, |this, cx| {
                if let Some(g) = this.graph.as_mut()
                    && g.generation == generation
                {
                    g.positions = positions;
                    g.pending = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Switches the graph between the whole vault and the neighbourhood of the open note (REQ-GRPH-2).
    fn toggle_local(&mut self, cx: &mut Context<Self>) {
        // REQ-GRPH-2: the graph tab itself has no open note, so fall back to the note tab it replaced.
        // Without this, clicking Local from the graph only logged a toggle and changed nothing.
        let centre = self
            .open_ref()
            .or_else(|| {
                self.tabs
                    .tabs()
                    .iter()
                    .rev()
                    .find_map(|tab| tab.payload.open.as_ref())
            })
            .map(|open| open.path.as_str().to_string());
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let next = match g.scope.clone() {
            graphview::Scope::Local { .. } => graphview::Scope::Global,
            graphview::Scope::Global => match centre {
                Some(centre) => graphview::Scope::Local {
                    centre,
                    depth: 1,
                    direction: Direction::Both,
                    pinned: false,
                },
                None => {
                    self.log.event("graph", "local scope needs an open note");
                    return;
                }
            },
        };
        let whole = matches!(next, graphview::Scope::Global);
        g.scope = next;
        self.log.event(
            "graph",
            if whole {
                "whole-vault scope"
            } else {
                "local scope around the open note"
            },
        );
        self.refresh_graph(cx);
    }

    /// A local graph follows the open note: when another note opens, its neighbourhood is laid out (REQ-GRPH-2).
    fn follow_active_note(&mut self, cx: &mut Context<Self>) {
        let Some(centre) = self.open_ref().map(|o| o.path.as_str().to_string()) else {
            return;
        };
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let graphview::Scope::Local {
            centre: current,
            pinned,
            ..
        } = &mut g.scope
        else {
            return;
        };
        if *pinned || *current == centre {
            return;
        }
        *current = centre;
        self.refresh_graph(cx);
    }

    /// Opens the note a graph node stands for and closes the graph. Ghosts and attachments open nothing.
    fn open_graph_node(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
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

    /// Closes the graph and stops any layout still running (REQ-GRPH-3).
    fn close_graph(&mut self) {
        if let Some(g) = self.graph.take() {
            g.cancel.cancel();
        }
    }

    /// Closes the active graph tab, stopping its layout (A1). The tab bar and the note behind it stay visible.
    fn close_graph_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Graph {
            return;
        }
        self.close_graph();
        if let Some(id) = self.tabs.active() {
            let id = id.id;
            self.close_tab(id, window, cx);
        }
    }

    /// Changes the local graph's depth, direction or pin, then lays it out again (REQ-GRPH-2).
    fn change_local(&mut self, cx: &mut Context<Self>, change: fn(&mut graphview::Scope)) {
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.scope);
        }
        self.refresh_graph(cx);
    }

    /// Runs the local-graph command through the registry (REQ-CMD-1). It is enabled while a note is open.
    fn run_graph_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flags: &[&str] = if self.open_ref().is_some() {
            &["note.open"]
        } else {
            &[]
        };
        let context = regolith_markdown_app_model::Context::with(flags);
        let before = self.graph_requests.load(Ordering::SeqCst);
        if self
            .registry
            .dispatch(graphview::LOCAL_GRAPH_COMMAND, &context, Surface::Hotkey)
            .is_err()
        {
            self.log
                .event("command", "the local graph needs an open note");
            return;
        }
        if self.graph_requests.load(Ordering::SeqCst) != before {
            self.show_local_graph(window, cx);
        }
    }

    /// Shows the local graph of the open note, opening a graph tab first if one is not active (REQ-GRPH-2).
    fn show_local_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Graph || self.graph.is_none() {
            self.open_graph(window, cx);
        }
        let whole_vault = matches!(
            self.graph.as_ref().map(|g| &g.scope),
            Some(graphview::Scope::Global)
        );
        if whole_vault {
            self.toggle_local(cx);
        }
    }

    /// The depth, direction and pin controls of a local graph (REQ-GRPH-2). None for the whole vault.
    fn local_controls(&self, view: &GraphView, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let graphview::Scope::Local {
            depth,
            direction,
            pinned,
            ..
        } = &view.scope
        else {
            return None;
        };
        let (depth, direction, pinned) = (*depth, *direction, *pinned);
        let less = div()
            .id("graph-less")
            .role(Role::Button)
            .aria_label(self.msg("graph.less"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "less depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = depth.saturating_sub(1).max(1);
                    }
                });
            }))
            .child(self.msg("graph.less"));
        let more = div()
            .id("graph-more")
            .role(Role::Button)
            .aria_label(self.msg("graph.more"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "more depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = (*depth + 1).min(graphview::MAX_DEPTH);
                    }
                });
            }))
            .child(self.msg("graph.more"));
        let depth_label = self.msgf("graph.depth", &[("n", &depth.to_string())]);
        let direction_key = match direction {
            Direction::Both => "graph.both",
            Direction::Outgoing => "graph.outgoing",
            Direction::Incoming => "graph.incoming",
        };
        let direction_button = div()
            .id("graph-direction")
            .role(Role::Button)
            .aria_label(self.msg(direction_key))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "direction changed");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { direction, .. } = s {
                        *direction = match *direction {
                            Direction::Both => Direction::Outgoing,
                            Direction::Outgoing => Direction::Incoming,
                            Direction::Incoming => Direction::Both,
                        };
                    }
                });
            }))
            .child(self.msg(direction_key));
        let pin_button = div()
            .id("graph-pin")
            .role(Role::Button)
            .aria_label(self.msg(if pinned { "graph.unpin" } else { "graph.pin" }))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if pinned { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "pin toggled");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { pinned, .. } = s {
                        *pinned = !*pinned;
                    }
                });
            }))
            .child(self.msg(if pinned { "graph.unpin" } else { "graph.pin" }));
        Some(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(less)
                .child(div().px(px(6.)).child(depth_label))
                .child(more)
                .child(direction_button)
                .child(pin_button)
                .into_any_element(),
        )
    }

    /// The graph in place of the note (REQ-GRPH-3 to 8): a header with the map and list switch and close,
    /// then the view.
    fn graph_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let list = view.list;
        let filters_open = view.filters_open;
        let filter_boxes = (view.text_box.clone(), view.tag_box.clone());
        let map_button = div()
            .id("graph-map")
            .role(Role::Button)
            .aria_label(self.msg("graph.map"))
            .aria_selected(!list)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.surface } else { p.border }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "map view");
                if let Some(g) = this.graph.as_mut() {
                    g.list = false;
                }
                cx.notify();
            }))
            .child(self.msg("graph.map"));
        let list_button = div()
            .id("graph-list")
            .role(Role::Button)
            .aria_label(self.msg("graph.list"))
            .aria_selected(list)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "list view");
                if let Some(g) = this.graph.as_mut() {
                    g.list = true;
                }
                cx.notify();
            }))
            .child(self.msg("graph.list"));
        let close_button = div()
            .id("graph-close")
            .role(Role::Button)
            .aria_label(self.msg("graph.close"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "closed the graph");
                this.close_graph();
                cx.notify();
            }))
            .child(self.msg("graph.close"));
        let local = matches!(view.scope, graphview::Scope::Local { .. });
        let local_button = div()
            .id("graph-local")
            .role(Role::Button)
            .aria_label(self.msg(if local { "graph.whole" } else { "graph.local" }))
            .aria_selected(local)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if local { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.toggle_local(cx);
            }))
            .child(self.msg(if local { "graph.whole" } else { "graph.local" }));
        let status = if view.pending {
            self.msg("graph.laying_out")
        } else if let Some(n) = &view.notice {
            self.msgf("graph.large_notice", &[("nodes", &n.nodes.to_string())])
        } else {
            String::new()
        };
        let controls = self.local_controls(view, cx);
        let filters_button = div()
            .id("graph-filters")
            .role(Role::Button)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if filters_open { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.log.event("graph", "filters toggled");
                this.toggle_graph_filters(window, cx);
            }))
            .aria_label(self.msg("graph.filters"))
            .aria_expanded(filters_open)
            .child(self.msg("graph.filters"));
        let orphans_on = view.filter.orphans;
        let attachments_on = view.filter.attachments;
        let unresolved_on = view.filter.unresolved;
        let folder_on = view.filter.folder.is_some();
        let orphans_button = div()
            .id("graph-filter-orphans")
            .role(Role::Button)
            .aria_selected(orphans_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if orphans_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "orphans filter");
                this.edit_graph_filter(|f, _| f.orphans = !f.orphans, cx);
            }))
            .aria_label(self.msg("graph.filter_orphans"))
            .child(self.msg("graph.filter_orphans"));
        let attachments_button = div()
            .id("graph-filter-attachments")
            .role(Role::Button)
            .aria_selected(attachments_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if attachments_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "attachments filter");
                this.edit_graph_filter(|f, _| f.attachments = !f.attachments, cx);
            }))
            .aria_label(self.msg("graph.filter_attachments"))
            .child(self.msg("graph.filter_attachments"));
        let unresolved_button = div()
            .id("graph-filter-unresolved")
            .role(Role::Button)
            .aria_selected(unresolved_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if unresolved_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "unresolved filter");
                this.edit_graph_filter(|f, _| f.unresolved = !f.unresolved, cx);
            }))
            .aria_label(self.msg("graph.filter_unresolved"))
            .child(self.msg("graph.filter_unresolved"));
        let folder_button = div()
            .id("graph-filter-folder")
            .role(Role::Button)
            .aria_selected(folder_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if folder_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "folder filter");
                this.edit_graph_filter(
                    |f, folder| f.folder = if f.folder.is_some() { None } else { folder },
                    cx,
                );
            }))
            .aria_label(self.msg("graph.filter_folder"))
            .child(self.msg("graph.filter_folder"));
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().flex_1().child(self.msg("graph.title")))
            .child(div().child(status))
            .children(controls)
            .child(orphans_button)
            .child(attachments_button)
            .child(unresolved_button)
            .child(folder_button)
            .child(filters_button)
            .child(map_button)
            .child(list_button)
            .child(local_button)
            .child(close_button);
        let filter_row: Option<Div> = if filters_open {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border));
            if let Some(text) = &filter_boxes.0 {
                row = row.child(
                    div()
                        .w(px(200.))
                        .h(px(26.))
                        .px(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(text.clone()),
                );
            }
            if let Some(tags) = &filter_boxes.1 {
                row = row.child(
                    div()
                        .w(px(200.))
                        .h(px(26.))
                        .px(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(tags.clone()),
                );
            }
            Some(row)
        } else {
            None
        };
        let body = if list {
            self.graph_list(cx)
        } else {
            self.graph_map(cx)
        };
        let preview_text = view
            .preview
            .as_ref()
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        // The preview must not move the canvas when hover sets it: otherwise the node slides out from
        // under the pointer and the click lands on empty space (found by the graph XTEST). It belongs
        // to the map only; in list view it was an empty 88 px band above the first row.
        let preview_row = (!list).then(|| {
            div()
                .h(px(88.))
                .overflow_hidden()
                .px(px(12.))
                .py(px(4.))
                .child(preview_text)
        });
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .child(header)
            .children(filter_row)
            .children(preview_row)
            .child(body)
            .into_any_element()
    }

    /// The map (REQ-GRPH-4 to 7): the links as lines on a canvas, then a circle and a label for each node.
    /// Hovering a node lights its links and dims the rest; a click on a note opens it.
    fn graph_map(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let data = &view.data;
        let positions: &Positions = &view.positions;
        let at: std::collections::HashMap<&str, Point> = positions
            .iter()
            .map(|(id, pt)| (id.as_str(), *pt))
            .collect();
        let fit = graphview::fit(positions, MAP_WIDTH, MAP_HEIGHT, MAP_MARGIN);
        let vp = view.viewport;
        // Where every node is on the map, after the pan and zoom (REQ-GRPH-6). None for a node with no position.
        let mut screen: Vec<Option<(f32, f32)>> = data
            .nodes
            .iter()
            .map(|n| {
                at.get(n.id.as_str()).map(|pt| {
                    let (x, y) = fit.to_view(*pt);
                    vp.to_screen(x, y, MAP_WIDTH, MAP_HEIGHT)
                })
            })
            .collect();
        let index: std::collections::HashMap<&str, usize> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let mut degree: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for e in &data.edges {
            *degree.entry(e.from.as_str()).or_default() += 1;
            *degree.entry(e.to.as_str()).or_default() += 1;
        }
        let radii: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| radius(degree.get(n.id.as_str()).copied().unwrap_or(0)))
            .collect();
        // Even after the layout's own separation, a dense hub can project onto a handful of pixels. Separate in
        // screen space too, so circles and their labels never merge into a blob (owner item 3). Edges below use the
        // same adjusted positions, so every line stays attached to its node.
        let mut drawn_pts: Vec<(f32, f32)> = screen.iter().flatten().copied().collect();
        let drawn_radii: Vec<f32> = (0..screen.len())
            .filter(|&i| screen[i].is_some())
            .map(|i| radii[i])
            .collect();
        graphview::separate_screen_positions(&mut drawn_pts, &drawn_radii, 60);
        let mut next = 0;
        for slot in screen.iter_mut() {
            if slot.is_some() {
                *slot = Some(drawn_pts[next]);
                next += 1;
            }
        }
        // Only the nodes on screen are drawn (REQ-GRPH-5). A node is kept when its circle can reach the view.
        let placed: Vec<usize> = (0..data.nodes.len())
            .filter(|&i| screen[i].is_some())
            .collect();
        let placed_pts: Vec<(f32, f32)> = placed.iter().filter_map(|&i| screen[i]).collect();
        let pad = radii.iter().copied().fold(0.0_f32, f32::max) + 4.0;
        let shown: std::collections::HashSet<usize> =
            graphnav::visible_indices(&placed_pts, MAP_WIDTH, MAP_HEIGHT, pad)
                .into_iter()
                .map(|k| placed[k])
                .collect();
        // Labels are placed greedily so a dense cluster does not turn into an unreadable pile of text (item 3).
        // Widths are estimated from the text; at this font size 7.2 px per character is close enough for overlap
        // avoidance, and the labels themselves are measured by the renderer once placed.
        let label_widths: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| n.label.chars().count() as f32 * 7.2)
            .collect();
        let label_nodes: Vec<(f32, f32, f32)> = screen
            .iter()
            .enumerate()
            .map(|(i, p)| (p.map_or(0.0, |q| q.0), p.map_or(0.0, |q| q.1), radii[i]))
            .collect();
        let label_boxes = graphview::place_labels(&label_nodes, &label_widths, 16.0);
        let hovered = view.hovered.as_deref();
        let near: std::collections::HashSet<&str> = match hovered {
            Some(h) => std::iter::once(h)
                .chain(data.edges.iter().filter_map(|e| {
                    if e.from == h {
                        Some(e.to.as_str())
                    } else if e.to == h {
                        Some(e.from.as_str())
                    } else {
                        None
                    }
                }))
                .collect(),
            None => std::collections::HashSet::new(),
        };
        // The links, in map pixels, that may be on screen, with the colour each is drawn in.
        let mut lines: Vec<(f32, f32, f32, f32, u32)> = Vec::new();
        for e in &data.edges {
            let (Some(ia), Some(ib)) = (index.get(e.from.as_str()), index.get(e.to.as_str()))
            else {
                continue;
            };
            let (Some(a), Some(b)) = (screen[*ia], screen[*ib]) else {
                continue;
            };
            if !graphnav::segment_may_be_visible(a, b, MAP_WIDTH, MAP_HEIGHT, 0.0) {
                continue;
            }
            let lit = hovered.is_some_and(|h| e.from == h || e.to == h);
            lines.push((a.0, a.1, b.0, b.1, if lit { p.accent } else { p.border }));
        }
        let links = canvas(
            |_bounds, _window, _cx| (),
            move |bounds, _state, window, _cx| {
                // The links live in the fixed-size map surface; scale to its actual bounds so the
                // line ends stay on their nodes if the surface is ever resized.
                let scale_x = bounds.size.width.as_f32() / MAP_WIDTH;
                let scale_y = bounds.size.height.as_f32() / MAP_HEIGHT;
                for (x1, y1, x2, y2, colour) in lines {
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(px(x1 * scale_x), px(y1 * scale_y)));
                    path.line_to(point(px(x2 * scale_x), px(y2 * scale_y)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(colour));
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let mut layer: Vec<AnyElement> = vec![links.into_any_element()];
        // Labels fade in with zoom (REQ-GRPH-5). At the hidden end they are not drawn at all.
        let label_opacity = graphnav::label_alpha(vp.zoom);
        for (i, node) in data.nodes.iter().enumerate() {
            let Some((sx, sy)) = screen[i] else {
                continue;
            };
            if !shown.contains(&i) {
                continue;
            }
            let r = radii[i];
            let base = match node.kind {
                NodeKind::Note => p.text,
                NodeKind::Attachment | NodeKind::Ghost => p.muted,
                NodeKind::Tag => p.link,
            };
            let focused = view.focus.as_deref() == Some(node.id.as_str());
            let dimmed = hovered.is_some() && !near.contains(node.id.as_str()) && !focused;
            let colour = if focused {
                p.accent
            } else if dimmed {
                p.border
            } else {
                base
            };
            let label_colour = if dimmed { p.muted } else { p.text };
            let click_id = node.id.clone();
            let hover_id = node.id.clone();
            let down_id = node.id.clone();
            layer.push(
                div()
                    .id(("graph-node", i))
                    .absolute()
                    .left(px(sx - r))
                    .top(px(sy - r))
                    .w(px(2.0 * r))
                    .h(px(2.0 * r))
                    .rounded_full()
                    .bg(rgb(colour))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            // A press on a node drags that node, and does not also drag the map.
                            cx.stop_propagation();
                            this.log
                                .event("graph", &format!("node pressed {}", down_id));
                            this.start_drag(GraphDrag::Node {
                                id: down_id.clone(),
                                last: window_point(ev.position),
                                moved: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _window, cx| {
                        if this
                            .graph
                            .as_ref()
                            .is_some_and(|g| g.hovered.as_deref() != Some(hover_id.as_str()))
                        {
                            this.set_graph_hover(hover_id.clone(), cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        // A press that moved is the end of a drag, not a click.
                        if let ClickEvent::Mouse(m) = ev {
                            let (a, b) =
                                (window_point(m.down.position), window_point(m.up.position));
                            if (a.0 - b.0).hypot(a.1 - b.1) > 4.0 {
                                return;
                            }
                        }
                        let m = ev.modifiers();
                        match graphnav::click_action(m.control || m.platform, m.shift, m.alt) {
                            ClickAction::Open => this.open_graph_node(&click_id, window, cx),
                            ClickAction::NewTab => {
                                this.open_graph_node_in_new_tab(&click_id, window, cx)
                            }
                            ClickAction::Split => match this.graph_note_path(&click_id) {
                                Some(path) => {
                                    this.close_graph();
                                    this.split_active(
                                        SplitDirection::Horizontal,
                                        Some(path),
                                        window,
                                        cx,
                                    );
                                }
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
                            ClickAction::NewWindow => match this.graph_note_path(&click_id) {
                                Some(path) => this.open_new_window(Some(path), cx),
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
                        }
                    }))
                    .into_any_element(),
            );
            if label_opacity > 0.0
                && let Some(box_) = label_boxes[i]
            {
                layer.push(
                    div()
                        .absolute()
                        .left(px(box_.x))
                        .top(px(box_.y))
                        .text_color(rgb(label_colour))
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(node.label.clone())
                        .into_any_element(),
                );
            }
        }
        div()
            .flex_1()
            .overflow_hidden()
            // The map is MAP_WIDTH x MAP_HEIGHT whatever the panel's size. Centre it so the middle of
            // the layout is the middle of what the user can see; otherwise a one-note graph draws its
            // single node at (480, 320), below a short panel, and the canvas looks empty.
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.start_drag(GraphDrag::Pan {
                        last: window_point(ev.position),
                        moved: false,
                    });
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.drag_move(
                    window_point(ev.position),
                    ev.pressed_button == Some(MouseButton::Left),
                    cx,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    this.end_drag(cx);
                }),
            )
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                // Scrolling up zooms in. A line is treated as 16 pixels.
                let dy = f32::from(ev.delta.pixel_delta(px(16.)).y);
                this.graph_zoom((1.0 + dy * 0.002).clamp(0.5, 2.0), cx);
            }))
            .child(
                div()
                    .relative()
                    .w(px(MAP_WIDTH))
                    .h(px(MAP_HEIGHT))
                    .children(layer),
            )
            .into_any_element()
    }

    /// The list (REQ-GRPH-8): each node with its count of links and the notes it links to, most linked first.
    fn graph_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let rows: Vec<AnyElement> = list_view(&view.data)
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let id = row.id.clone();
                let neighbors = row.neighbors.join(", ");
                div()
                    .id(("graph-row", i))
                    .role(Role::Button)
                    .aria_label(row.label.clone())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(3.))
                    .w_full()
                    .min_w(px(0.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("graph", &format!("row clicked {}", id));
                        this.open_graph_node(&id, window, cx);
                    }))
                    // Each cell has a real width and elides: a row with many long linked paths
                    // must not widen the pane past the window (D213 dark pass).
                    .child(
                        div()
                            .w(px(200.))
                            .flex_none()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(row.label.clone()),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .flex_none()
                            .text_color(rgb(p.muted))
                            .child(row.degree.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(neighbors),
                    )
                    .into_any_element()
            })
            .collect();
        // The degree column and the linked-note list are meaningless without a label; the map's
        // hover preview band is not drawn in list view, so the first row belongs at the top.
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .child(self.msg("graph.column_note")),
            )
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .child(self.msg("graph.column_links")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(self.msg("graph.column_linked")),
            );
        div()
            .id("graph-list-rows")
            .flex_1()
            .min_w(px(0.))
            .overflow_y_scroll()
            .overflow_x_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .into_any_element()
    }

    fn open_target(&mut self, target: &RowTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            RowTarget::Note { path } => self.click_file(path, window, cx),
            RowTarget::Line { path, heading } => {
                self.click_file(path, window, cx);
                let text = self.editor().read(cx).text().to_string();
                if let Some(h) = scan(&text).headings.iter().find(|h| &h.text == heading) {
                    let offset = h.range.start;
                    self.jump_to(offset, window, cx);
                }
            }
            RowTarget::Task(task) => {
                self.click_file(&task.path, window, cx);
                self.jump_to(task.line_start, window, cx);
            }
            _ => self.log.event("block", "this row has nothing to open"),
        }
    }

    /// Toggle a task from a query card, by the verified edit (REQ-TASK-6). The edit is a transaction on the note's
    /// document in the session, so a note open in a tab shows it at once, undo covers it, and the save goes through
    /// the vault's fingerprint check (a note changed on disk is never overwritten).
    fn toggle_block_task(&mut self, task: &IndexedTask, cx: &mut Context<Self>) {
        let Ok(vp) = VaultPath::new(&task.path) else {
            self.log
                .event("task", "toggle refused: the task's note path is not valid");
            return;
        };
        let open_here = self.open_ref().is_some_and(|o| o.path == vp);
        if open_here && self.is_dirty() {
            self.log.event(
                "task",
                "toggle refused: the note has unsaved edits; save it, then toggle again",
            );
            return;
        }
        let Some(window_id) = self.window_id else {
            self.log.event("task", "toggle refused: no vault is open");
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let today = Clock::from_unix(now, 0, Weekday::Monday).today;
        let Some(Ok((doc, view))) = self.with_session(|s| {
            let doc = s.open_document(&vp)?;
            let view = s.attach_view(window_id, doc)?;
            Ok::<_, WorkspaceError>((doc, view))
        }) else {
            self.log
                .event("task", "toggle refused: the note could not be opened");
            return;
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
                self.release_view(view);
                return;
            }
        };
        let Some(change) = change else {
            self.release_view(view);
            return;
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
            }
            (Some(Ok(applied)), Some(Ok(SaveResult::Conflict))) => {
                self.log.event(
                    "task",
                    "toggle not written: the note changed on disk; refresh and try again",
                );
                self.show_applied(doc, applied, Some(view), cx);
            }
            _ => self.log.event("task", "toggle not written"),
        }
        self.release_view(view);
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

    /// Keep the query cards' copy of the index current (REQ-QRY-9, REQ-QRY-12). A copy reads every note's rows, so it
    /// is made only when the open note has a query block: at once the first time, then 250 ms after the last change of
    /// the index and when the day changes. Each query card is then drawn again, and keeps its old rows marked as
    /// refreshing until the new ones arrive.
    fn sync_query_data(&mut self) {
        if !self.blocks.borrow().wants_data() {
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
        let copy = self.with_session(|s| {
            let rows = regolith_markdown_blocks::query::IndexData::new(s.index(), views);
            regolith_markdown_blocks::query::MemoryData::snapshot(&rows)
        });
        if let Some(copy) = copy {
            let mut blocks = self.blocks.borrow_mut();
            blocks.set_data(Some(Arc::new(copy)));
            blocks.sync_queries();
        }
    }

    fn tick_blocks(&mut self, cx: &mut Context<Self>) {
        let tick_started = Instant::now();
        self.pump_session(cx);
        self.poll_graph_index(cx);
        self.sync_query_data();
        let new = self.blocks.borrow_mut().take_new_requests();
        let had_new = !new.is_empty();
        let refreshing_label = lookup(&self.catalog, "blocks.refreshing")
            .unwrap_or("")
            .to_string();
        for req in new {
            let state = self
                .blocks
                .borrow()
                .card(&req.id)
                .cloned()
                .unwrap_or_else(|| CardState::placeholder(req.height));
            let actions = Rc::clone(&self.block_actions);
            let card_id = SharedString::from(req.id.clone());
            let ink = self.palette.text;
            let root = cx.weak_entity();
            let entity = cx.new(|_| BlockCard {
                id: card_id,
                state,
                actions,
                refreshing_label: refreshing_label.clone(),
                ink,
                log: self.log.clone(),
                root,
            });
            let height = req.height;
            self.block_views
                .borrow_mut()
                .insert(req.id.clone(), (AnyView::from(entity.clone()), height));
            self.cards.insert(req.id, entity);
        }
        if had_new {
            // The editor lays out again so the new views are placed.
            self.editor().update(cx, |_, cx| cx.notify());
        }
        let now = Instant::now();
        let changed = self.blocks.borrow_mut().pump(now);
        let mut resized = false;
        for id in changed {
            let state = self.blocks.borrow().card(&id).cloned();
            if let (Some(state), Some(entity)) = (state, self.cards.get(&id)) {
                // A card is as tall as its output (D109): the editor reads the height from this map when it lays out.
                let height = state.height;
                let mut views = self.block_views.borrow_mut();
                if let Some(entry) = views.get_mut(&id)
                    && (entry.1 - height).abs() > 0.5
                {
                    entry.1 = height;
                    resized = true;
                }
                drop(views);
                entity.update(cx, |card, cx| {
                    card.state = state;
                    cx.notify();
                });
            }
        }
        if resized {
            // The editor lays out again so the new heights are used.
            self.editor().update(cx, |_, cx| cx.notify());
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
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.edit_seq += 1;
        let seq = self.edit_seq;
        let delay = self.autosave_ms;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            this.update(cx, |this, cx| {
                if this.edit_seq == seq && this.is_dirty() {
                    this.log.event("autosave", "the keyboard rested; saving");
                    this.save(cx);
                }
            })
            .ok();
        })
        .detach();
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
        let tooltip = move |_window: &mut Window, cx: &mut App| {
            cx.new(|_| FormatTooltip {
                text: text.clone(),
                palette: p,
                id: id.clone(),
                log: log.clone(),
                hover: Rc::clone(&hover),
                logged_show: false,
            })
            .into()
        };
        (on_hover, tooltip)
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

    /// Opens a PDF in the pane (REQ-PDF-1, REQ-PDF-2). The bytes come from the vault, and the decoder is the hayro
    /// backend, reached only through the `pdf-core` trait. A file that cannot be shown is still opened in the pane,
    /// which then gives the reason.
    fn open_pdf(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let name = path.file_name().to_string();
        if self.tab().view == TabView::Pdf
            && self.pdf.as_ref().is_some_and(|pane| pane.path == *path)
        {
            return;
        }
        // A PDF is a tab of its own, not a mode that replaces the note (A1). The editor handle is shared with
        // the tab we came from: a PDF tab never renders an editor.
        self.stash_active_tab();
        let editor = self.editor();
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
            view: TabView::Pdf,
            collapsed: BTreeSet::new(),
        });
        let read = self.with_session(|s| s.read_file(path));
        match read.unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string()))) {
            Ok(file) => {
                if let Some(reason) = &pdf_engine().broken {
                    self.log
                        .event("error", &format!("PDF engine is missing: {reason}"));
                }
                let view = open_pdf_view(&file.bytes, None);
                let state = if view.failure().is_some() {
                    "not open"
                } else {
                    "open"
                };
                self.log.event("open", &format!("pdf {name}: {state}"));
                let mut pane = PdfPane::new(path.clone(), view);
                match pdfannotations::load(&self.vault_root, path) {
                    Ok(annotations) => pane.annotations = annotations,
                    Err(reason) => {
                        pane.annotation_error = Some(reason.clone());
                        self.log
                            .event("pdf", &format!("annotations of {name}: {reason}"));
                    }
                }
                self.pdf = Some(pane);
                self.status = self.msgf("status.opened", &[("name", &name)]);
            }
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &format!("{e:?}"))],
                );
            }
        }
        cx.notify();
    }

    /// Opens the Find bar of the open PDF, or closes it (REQ-PDF-2, `ctrl-f`). The text box is made the first time.
    fn pdf_toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.pdf.as_ref().map(|pane| pane.find_open) else {
            return;
        };
        if open {
            if let Some(pane) = self.pdf.as_mut() {
                pane.find_open = false;
                pane.view.clear_search();
            }
            self.log.event("pdf", "find toggled");
            cx.notify();
            return;
        }
        if self.pdf.as_ref().is_some_and(|pane| pane.find.is_none()) {
            let placeholder = self.msg("pdf.find_placeholder");
            let find = cx.new(|cx| TextBox::new(placeholder, window, cx));
            cx.subscribe(
                &find,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_find_event(&source, *event, cx);
                },
            )
            .detach();
            if let Some(pane) = self.pdf.as_mut() {
                pane.find = Some(find);
            }
        }
        let find = self.pdf.as_ref().and_then(|pane| pane.find.clone());
        if let Some(pane) = self.pdf.as_mut() {
            pane.find_open = true;
        }
        if let Some(find) = find {
            find.update(cx, |find, cx| find.focus(window, cx));
        }
        self.log.event("pdf", "find toggled");
        cx.notify();
    }

    /// What the Find bar's text box did: a new search as the text changes, a step on Enter, Up and Down, and the bar
    /// closes on Escape (REQ-PDF-2).
    fn on_find_event(
        &mut self,
        source: &Entity<TextBox>,
        event: TextBoxEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextBoxEvent::Changed => {
                let text = source.read(cx).text(cx);
                if let Some(pane) = self.pdf.as_mut() {
                    pane.view.search(text.trim());
                    pane.view.scroll_to_current_hit();
                }
            }
            TextBoxEvent::Submit | TextBoxEvent::Next => self.pdf_step_hit(true),
            TextBoxEvent::Previous => self.pdf_step_hit(false),
            TextBoxEvent::Cancel => {
                if let Some(pane) = self.pdf.as_mut() {
                    pane.find_open = false;
                    pane.view.clear_search();
                }
            }
        }
        cx.notify();
    }

    /// Moves to the next find, or the previous one, and scrolls to it.
    fn pdf_step_hit(&mut self, forward: bool) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.step_hit(forward);
            pane.view.scroll_to_current_hit();
        }
    }

    /// A mouse position in the window as a point of page `page`, in points from the top left of the page. `None` when
    /// the page has not been drawn yet.
    fn pdf_point(&self, page: usize, position: gpui::Point<gpui::Pixels>) -> Option<(f32, f32)> {
        let pane = self.pdf.as_ref()?;
        let bounds = *pane.page_bounds.borrow().get(&page)?;
        let zoom = pane.view.zoom();
        if zoom <= 0.0 {
            return None;
        }
        Some((
            f32::from(position.x - bounds.origin.x) / zoom,
            f32::from(position.y - bounds.origin.y) / zoom,
        ))
    }

    /// The left button went down on a page: a selection starts there (REQ-PDF-2).
    fn pdf_mouse_down(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.begin_selection(page, x, y);
            pane.dragging = true;
        }
        cx.notify();
    }

    /// The mouse moved over a page with the left button down: the selection grows to the pointer.
    fn pdf_mouse_move(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if !pressed {
            return;
        }
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        if let Some(pane) = self.pdf.as_mut()
            && pane.dragging
        {
            pane.view.extend_selection(page, x, y);
            cx.notify();
        }
    }

    /// The left button came up on a page. A click that selected nothing follows an internal link to its page.
    /// External links are reported but never handed to a browser or mail client (D184).
    fn pdf_mouse_up(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        let mut follow = None;
        if let Some(pane) = self.pdf.as_mut() {
            pane.dragging = false;
            if !pane.view.has_selection() {
                follow = pane.view.link_at(page, x, y);
                pane.view.clear_selection();
            }
        }
        match follow {
            Some(PageLink::Internal { page: target, .. }) => {
                if let Some(pane) = self.pdf.as_mut() {
                    let delta = pane.view.page_top(target as usize) - pane.view.scroll_top();
                    pane.view.scroll_by(delta);
                }
            }
            Some(PageLink::External { url, .. }) => {
                self.status = format!("External link disabled in offline mode: {url}");
                self.log.event("pdf", "blocked an external link (offline)");
            }
            None => {}
        }
        cx.notify();
    }

    /// Copies the selected text of the open PDF (REQ-PDF-2, `ctrl-c`).
    fn copy_pdf_selection(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        if let Some(text) = pane.view.selected_text() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    /// Highlights the current selection and writes it to the sidecar next to the PDF (REQ-PDF-2, D14).
    /// The PDF itself is never changed. A selection that cannot be read is a message, not a panic.
    fn add_pdf_highlight(&mut self, cx: &mut Context<Self>) {
        let none_message = self.msg("pdf.highlight_none");
        let selection = self
            .pdf
            .as_mut()
            .and_then(|pane| pane.view.selected_for_annotation());
        let Some((page, rects, quote)) = selection else {
            self.status = none_message;
            cx.notify();
            return;
        };
        let pane = self.pdf.as_mut().expect("the PDF was open above");
        let lines = rects.len();
        let annotation = pdfannotations::add_highlight(&mut pane.annotations, page, rects, quote);
        let id = annotation.id.clone();
        let path = pane.path.clone();
        let saved = pdfannotations::save(&self.vault_root, &path, &pane.annotations);
        if saved.is_ok() {
            pane.view.clear_selection();
        } else if let Err(reason) = &saved {
            pane.annotation_error = Some(reason.clone());
        }
        match saved {
            Ok(()) => {
                self.log.event(
                    "pdf",
                    &format!("highlight {id} on page {page} of {}", path.file_name()),
                );
                self.status = self.msgf(
                    "pdf.highlight_added",
                    &[("page", &page.to_string()), ("n", &lines.to_string())],
                );
            }
            Err(reason) => {
                self.status = self.msgf("pdf.highlight_failed", &[("reason", &reason)]);
            }
        }
        cx.notify();
    }

    /// Removes a highlight and writes the remaining ones back to the sidecar (REQ-PDF-2).
    fn delete_pdf_annotation(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        pane.annotations.retain(|a| a.id != id);
        let path = pane.path.clone();
        let annotations = pane.annotations.clone();
        let saved = pdfannotations::save(&self.vault_root, &path, &annotations);
        if let Err(reason) = &saved {
            pane.annotation_error = Some(reason.clone());
        }
        match saved {
            Ok(()) => self.log.event(
                "pdf",
                &format!("removed highlight {id} from {}", path.file_name()),
            ),
            Err(reason) => {
                self.status = self.msgf("pdf.highlight_failed", &[("reason", &reason)]);
            }
        }
        cx.notify();
    }

    /// Shows or hides the outline panel of the open PDF (REQ-PDF-2).
    fn toggle_pdf_outline(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.outline_open = !pane.outline_open;
        }
        cx.notify();
    }

    /// Scrolls to a page named by an outline entry.
    fn pdf_goto_page(&mut self, page: u32, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            let delta = pane.view.page_top(page as usize) - pane.view.scroll_top();
            pane.view.scroll_by(delta);
            self.log
                .event("pdf", &format!("jumped to page {}", page + 1));
        }
        cx.notify();
    }

    /// Whether the open PDF is waiting for a password (REQ-PDF-1).
    fn pdf_is_locked(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pane| {
            matches!(
                pane.view.failure(),
                Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword)
            )
        })
    }

    /// Open the locked PDF again with the typed password (REQ-PDF-1). The field is cleared either way, and the
    /// password is not written to the log: only the outcome is.
    fn retry_pdf_password(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        let password = std::mem::take(&mut pane.password);
        if password.is_empty() {
            return;
        }
        let path = pane.path.clone();
        let name = path.file_name().to_string();
        let read = self.with_session(|s| s.read_file(&path));
        let bytes = match read
            .unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string())))
        {
            Ok(file) => file.bytes,
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                return;
            }
        };
        let view = open_pdf_view(&bytes, Some(password.as_str()));
        let state = match view.failure() {
            None => "open",
            Some(PdfFailure::WrongPassword) => "wrong password",
            Some(_) => "not open",
        };
        self.log
            .event("open", &format!("pdf {name} with a password: {state}"));
        if let Some(pane) = self.pdf.as_mut() {
            pane.no_text = view.text_unavailable();
            pane.view = view;
            pane.images.clear();
        }
        cx.notify();
    }

    /// Log the result of one PDF edit, so every button leaves evidence (item 17, D160).
    fn pdf_edit_result(
        &mut self,
        what: &str,
        result: Result<(), regolith_markdown_pdf_core::PdfError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.log.event("pdf-edit", what),
            // D160: keep failures unmistakable so a XTEST cannot read them as the success marker.
            Err(e) => self
                .log
                .event("error", &format!("pdf edit {what} failed: {e:?}")),
        }
        cx.notify();
    }

    /// One labelled command button in the grouped PDF toolbar (D171). Direct buttons and dropdown rows
    /// both route through `pdf_edit`, so every command has the same log evidence.
    fn pdf_edit_button(
        &self,
        op: PdfEditOp,
        label: SharedString,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .role(Role::Button)
            .flex_shrink_0()
            .px(px(6.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(self.palette.border))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pdf_edit(op, window, cx);
            }))
            .aria_label(label.clone())
            .child(label)
            .into_any_element()
    }

    /// The small chevron that opens one group's dropdown (D171).
    fn pdf_cluster_chevron(
        &self,
        cluster: PdfToolCluster,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let glyph = icon("chevron-down").map_or("", |i| i.glyph);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(self.msg("pdf.more_tools"))
            .flex_shrink_0()
            .px(px(5.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(self.palette.border))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.log.event("click", &format!("pdf toolbar {cluster:?}"));
                this.open_menu = None;
                this.context_menu = None;
                this.pdf_tool_menu = if this.pdf_tool_menu == Some(cluster) {
                    None
                } else {
                    Some(cluster)
                };
                cx.notify();
            }))
            .child(glyph)
            .into_any_element()
    }

    /// A row inside a toolbar dropdown. It closes the dropdown before running the command.
    fn pdf_dropdown_row(
        &self,
        op: PdfEditOp,
        label: SharedString,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .px(px(10.))
            .py(px(5.))
            .cursor_pointer()
            .hover(|h| h.bg(rgb(self.palette.border)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pdf_tool_menu = None;
                this.pdf_edit(op, window, cx);
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    }

    /// Write one value into the open PDF and record what happened (D170).
    fn pdf_apply_form_field(&mut self, name: &str, text: String, cx: &mut Context<Self>) {
        let result = match self.pdf.as_mut() {
            Some(pane) => {
                let result = pane.view.set_form_field_value(name, &text);
                if result.is_ok() {
                    pane.images.clear();
                }
                result
            }
            None => Err(regolith_markdown_pdf_core::PdfError::Damaged(
                "no PDF is open".to_string(),
            )),
        };
        let status = match &result {
            Ok(()) => format!("{name} = {text}"),
            Err(e) => format!("{name}: {e:?}"),
        };
        if let Some(pane) = self.pdf.as_mut() {
            pane.form_status = Some(status);
        }
        self.pdf_edit_result(&format!("set form field {name}"), result, cx);
    }

    /// Perform one of the edit operations the PDFium API supports easily (D160). Each acts on the page in view.
    fn pdf_edit(&mut self, op: PdfEditOp, window: &mut Window, cx: &mut Context<Self>) {
        match op {
            PdfEditOp::Attach => return self.pdf_attach(cx),
            PdfEditOp::CopyPages => return self.pdf_copy_pages(cx),
            PdfEditOp::FormFields => {
                // D170: show a real editor for the field values, not just a list of their names.
                let fields = self
                    .pdf
                    .as_ref()
                    .map(|p| p.view.form_field_values())
                    .unwrap_or_default();
                self.log.event(
                    "pdf-edit",
                    &format!(
                        "form fields: {}",
                        fields
                            .iter()
                            .map(|f| f.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                let open = !self.pdf.as_ref().is_some_and(|p| p.form_open);
                let mut inputs = Vec::new();
                if open {
                    for field in &fields {
                        let name = field.name.clone();
                        let value = field.value.clone();
                        let input = cx.new(|cx| {
                            let mut box_ = TextBox::new("Form field value", window, cx);
                            box_.set_text(&value, cx);
                            box_
                        });
                        let field_name = name.clone();
                        cx.subscribe(
                            &input,
                            move |this: &mut RootView,
                                  source: Entity<TextBox>,
                                  event: &crate::textbox::TextBoxEvent,
                                  cx| {
                                if !matches!(event, crate::textbox::TextBoxEvent::Submit) {
                                    return;
                                }
                                let text = source.read(cx).text(cx);
                                this.pdf_apply_form_field(&field_name, text, cx);
                            },
                        )
                        .detach();
                        inputs.push((name, input));
                    }
                }
                if let Some(pane) = self.pdf.as_mut() {
                    pane.form_open = open;
                    pane.form_inputs = inputs;
                    pane.form_status = None;
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        let edit_note_label = self.msg("pdf.edit_note");
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        // D160: edit methods take a 1-based page; `page_size`, like render/text, is 0-based.
        let zero_based = pane.view.editing_page() as u32;
        let page = zero_based + 1;
        let (width, height) = pane.view.page_size(zero_based).unwrap_or((612.0, 792.0));
        let centered = RectF {
            x: width * 0.3,
            y: height * 0.3,
            width: width * 0.4,
            height: height * 0.2,
        };
        let result = match op {
            PdfEditOp::DeletePage => {
                if pane.view.page_count() <= 1 {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "cannot delete the only page".to_string(),
                    ))
                } else {
                    pane.view.delete_page(page)
                }
            }
            PdfEditOp::CropPage => {
                let rect = RectF {
                    x: width * 0.1,
                    y: height * 0.1,
                    width: width * 0.8,
                    height: height * 0.8,
                };
                pane.view.set_crop_box(page, rect)
            }
            PdfEditOp::AddText | PdfEditOp::AddPopup => {
                let kind = if op == PdfEditOp::AddText {
                    PdfAnnotationKind::FreeText
                } else {
                    PdfAnnotationKind::Popup
                };
                pane.view
                    .add_annotation(&NewPdfAnnotation {
                        page,
                        kind,
                        rect: centered,
                        text: Some(edit_note_label),
                        color: None,
                        link: None,
                    })
                    .map(|_| ())
            }
            PdfEditOp::AddHighlight
            | PdfEditOp::AddInk
            | PdfEditOp::AddSquare
            | PdfEditOp::AddUnderline => {
                let kind = match op {
                    PdfEditOp::AddHighlight => PdfAnnotationKind::Highlight,
                    PdfEditOp::AddInk => PdfAnnotationKind::Ink,
                    PdfEditOp::AddSquare => PdfAnnotationKind::Square,
                    _ => PdfAnnotationKind::Underline,
                };
                pane.view
                    .add_annotation(&NewPdfAnnotation {
                        page,
                        kind,
                        rect: centered,
                        text: None,
                        color: Some((255, 224, 0)),
                        link: None,
                    })
                    .map(|_| ())
            }
            PdfEditOp::DeleteAnnotation => {
                // D160: index 0 is valid when there is exactly one annotation.
                let count = pane.view.annotation_count(page);
                if count == 0 {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "no annotation to delete".to_string(),
                    ))
                } else {
                    pane.view.delete_annotation(page, (count - 1) as u32)
                }
            }
            PdfEditOp::Flatten => pane.view.flatten_annotations(page),
            PdfEditOp::Detach => {
                if pane.view.attachments().is_empty() {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "no attachment to delete".to_string(),
                    ))
                } else {
                    pane.view.delete_attachment(0)
                }
            }
            PdfEditOp::Attach | PdfEditOp::CopyPages | PdfEditOp::FormFields => unreachable!(),
        };
        // D160: the window's pictures are keyed by page and zoom, so an edit must drop them too.
        if result.is_ok() {
            pane.images.clear();
        }
        let what = match op {
            PdfEditOp::DeletePage => "delete page",
            PdfEditOp::CropPage => "crop page",
            PdfEditOp::AddText => "add free text",
            PdfEditOp::AddHighlight => "add highlight",
            PdfEditOp::AddInk => "add ink",
            PdfEditOp::AddSquare => "add square",
            PdfEditOp::AddUnderline => "add underline",
            PdfEditOp::AddPopup => "add popup",
            PdfEditOp::DeleteAnnotation => "delete annotation",
            PdfEditOp::Flatten => "flatten annotations",
            PdfEditOp::Detach => "delete attachment",
            PdfEditOp::Attach | PdfEditOp::CopyPages | PdfEditOp::FormFields => "",
        };
        self.pdf_edit_result(what, result, cx);
    }

    /// Attach a real file from disk to the open PDF (D160).
    fn pdf_attach(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                return;
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            this.update(cx, |this, cx| {
                let result = this
                    .pdf
                    .as_mut()
                    .ok_or_else(|| {
                        regolith_markdown_pdf_core::PdfError::Damaged("no PDF is open".to_string())
                    })
                    .and_then(|pane| pane.view.add_attachment(&name, &bytes));
                this.pdf_edit_result("attach file", result, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Copy a page from another PDF into this one (D160).
    fn pdf_copy_pages(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                return;
            };
            this.update(cx, |this, cx| {
                let result = this
                    .pdf
                    .as_mut()
                    .ok_or_else(|| {
                        regolith_markdown_pdf_core::PdfError::Damaged("no PDF is open".to_string())
                    })
                    .and_then(|pane| pane.view.copy_pages_from(&bytes, None, &[1]));
                this.pdf_edit_result("copy page", result, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The PDF viewer pane (REQ-PDF-1): a header with zoom, fit and close, then the pages in view, or the reason the
    /// file is not open. Page pictures come from the backend's bitmaps, made once per zoom (REQ-PDF-2).
    /// Rotate the PDF page currently in view by a quarter turn and keep the edit in the open document (item 17).
    fn rotate_pdf_page(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        let page = pane.view.editing_page() + 1;
        match pane.view.rotate_page(page, 90) {
            Ok(()) => {
                pane.images.clear();
                self.log
                    .event("pdf", &format!("rotated page {page} by 90°"));
            }
            Err(e) => self.log.event("pdf", &format!("rotation failed: {e:?}")),
        }
        cx.notify();
    }

    /// Write the edited PDF to a new file in the vault; the original is never overwritten (item 17).
    fn save_pdf_copy(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_ref() else {
            return;
        };
        let name = format!("{}-edited.pdf", pane.path.stem());
        match pane.view.save_bytes() {
            Ok(bytes) => match std::fs::write(self.vault_root.join(&name), bytes) {
                Ok(()) => self.log.event("pdf", &format!("saved edited copy {name}")),
                Err(e) => self.log.event("pdf", &format!("save failed: {e}")),
            },
            Err(e) => self
                .log
                .event("pdf", &format!("cannot save edited PDF: {e:?}")),
        }
        cx.notify();
    }

    fn pdf_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let dark = self.dark;
        let size = window.viewport_size();
        let zoom_out_label = self.msg("pdf.zoom_out");
        let zoom_in_label = self.msg("pdf.zoom_in");
        let fit_label = self.msg("pdf.fit_width");
        let prev_page_label = self.msg("pdf.page_previous");
        let next_page_label = self.msg("pdf.page_next");
        let page_count_label = self.msg("pdf.page_count");
        let close_label = self.msg("pdf.close");
        let rotate_label = self.msg("pdf.rotate_page");
        let save_copy_label = self.msg("pdf.save_copy");
        let password_label = self.msg("pdf.password_required");
        let wrong_label = self.msg("pdf.wrong_password");
        let failed_label = self.msg("pdf.failed");
        let field_label = self.msg("pdf.password_field");
        let hint_label = self.msg("pdf.password_hint");
        let find_label = self.msg("pdf.find");
        let find_none = self.msg("pdf.find_none");
        let find_next_label = self.msg("pdf.find_next");
        let find_previous_label = self.msg("pdf.find_previous");
        let find_count = self.msg("pdf.find_count");
        let find_needs_text = self.msg("pdf.find_needs_text");
        let highlight_label = self.msg("pdf.highlight");
        let outline_label = self.msg("pdf.outline");
        let outline_empty = self.msg("pdf.outline_empty");
        let remove_label = self.msg("pdf.annotation_delete");
        let edit_title_label = self.msg("pdf.edit_title");
        let form_hint_label = self.msg("pdf.form_hint");
        let form_set_label = self.msg("pdf.form_set");
        let edit_labels = [
            self.msg("pdf.delete_page"),
            self.msg("pdf.crop_page"),
            self.msg("pdf.add_text"),
            self.msg("pdf.add_highlight"),
            self.msg("pdf.add_ink"),
            self.msg("pdf.add_square"),
            self.msg("pdf.add_underline"),
            self.msg("pdf.add_popup"),
            self.msg("pdf.delete_annotation"),
            self.msg("pdf.flatten"),
            self.msg("pdf.attach"),
            self.msg("pdf.detach"),
            self.msg("pdf.copy_pages"),
            self.msg("pdf.form_fields"),
        ];
        // D171: a real toolbar — labelled buttons, a small chevron beside each group, and short
        // dropdowns — instead of a flat wall of buttons or a separate Tools menu. All 14 commands
        // stay reachable by mouse and keep their `pdf-edit <op>` log markers.
        let mut edit_bar = div()
            .id("pdf-edit-bar")
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border));
        let group = |name: SharedString| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .px(px(4.))
                .border_1()
                .border_color(rgb(p.border))
                .child(div().text_color(rgb(p.muted)).child(name))
        };
        edit_bar = edit_bar.child(div().text_color(rgb(p.muted)).child(edit_title_label));

        // Page: delete directly; crop and copy in the dropdown.
        let mut page = group(self.msg("pdf.page_group").into());
        page = page.child(self.pdf_edit_button(
            PdfEditOp::DeletePage,
            SharedString::from(edit_labels[0].clone()),
            SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::DeletePage)),
            cx,
        ));
        page = page.child(self.pdf_cluster_chevron(
            PdfToolCluster::Page,
            SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Page)),
            cx,
        ));
        edit_bar = edit_bar.child(page);

        // Markup: highlight directly; the other five annotation kinds in the dropdown.
        let mut markup = group(self.msg("pdf.markup_group").into());
        markup = markup.child(self.pdf_edit_button(
            PdfEditOp::AddHighlight,
            SharedString::from(edit_labels[3].clone()),
            SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::AddHighlight)),
            cx,
        ));
        markup = markup.child(self.pdf_cluster_chevron(
            PdfToolCluster::Markup,
            SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Markup)),
            cx,
        ));
        edit_bar = edit_bar.child(markup);

        // Objects: flatten directly; delete annotation, attach and detach in the dropdown.
        let mut objects = group(self.msg("pdf.objects_group").into());
        objects = objects.child(self.pdf_edit_button(
            PdfEditOp::Flatten,
            SharedString::from(edit_labels[9].clone()),
            SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::Flatten)),
            cx,
        ));
        objects = objects.child(self.pdf_cluster_chevron(
            PdfToolCluster::Objects,
            SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Objects)),
            cx,
        ));
        edit_bar = edit_bar.child(objects);

        // Form fields toggles the field editor panel (D170).
        edit_bar = edit_bar.child(self.pdf_edit_button(
            PdfEditOp::FormFields,
            SharedString::from(edit_labels[13].clone()),
            SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::FormFields)),
            cx,
        ));

        let Some(pane) = self.pdf.as_mut() else {
            return div().into_any_element();
        };
        pane.view
            .set_viewport(f32::from(size.width) * 0.7, f32::from(size.height) - 120.0);
        // REQ-WIN-11: this window's scale factor, so a page on a HiDPI monitor is drawn sharp.
        pane.view.set_device_scale(window.scale_factor());
        let name = pane.path.file_name().to_string();
        let page_summary = format_message(
            &page_count_label,
            &[
                ("page", &(pane.view.current_page() + 1).to_string()),
                ("total", &pane.view.page_count().to_string()),
            ],
        );
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().flex_1().child(format!("{name}  {page_summary}")))
            .child(
                div()
                    .id("pdf-rotate-page")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.rotate_pdf_page(cx);
                    }))
                    .aria_label(rotate_label.clone())
                    .child(rotate_label),
            )
            .child(
                div()
                    .id("pdf-save-copy")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.save_pdf_copy(cx);
                    }))
                    .aria_label(save_copy_label.clone())
                    .child(save_copy_label),
            )
            .child(
                div()
                    .id("pdf-zoom-out")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.zoom_out();
                            this.log.event(
                                "pdf",
                                &format!("zoom out to {:.0}%", pane.view.zoom() * 100.0),
                            );
                        }
                        cx.notify();
                    }))
                    .aria_label(zoom_out_label.clone())
                    .child(zoom_out_label),
            )
            .child(
                div()
                    .id("pdf-zoom-in")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.zoom_in();
                            this.log.event(
                                "pdf",
                                &format!("zoom in to {:.0}%", pane.view.zoom() * 100.0),
                            );
                        }
                        cx.notify();
                    }))
                    .aria_label(zoom_in_label.clone())
                    .child(zoom_in_label),
            )
            .child(
                div()
                    .id("pdf-fit-width")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            let page = pane.view.current_page();
                            pane.view.fit(page, FitMode::Width);
                            this.log.event(
                                "pdf",
                                &format!("fit width to {:.0}%", pane.view.zoom() * 100.0),
                            );
                        }
                        cx.notify();
                    }))
                    .aria_label(fit_label.clone())
                    .child(fit_label),
            )
            // Page navigation (item 5): a dedicated PDF view needs to move through pages, not just scroll.
            .child(
                div()
                    .id("pdf-page-previous")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let page = this
                            .pdf
                            .as_ref()
                            .map(|p| p.view.current_page())
                            .unwrap_or(0);
                        if page > 0 {
                            this.pdf_goto_page((page - 1) as u32, cx);
                            this.log.event("pdf", &format!("previous page {}", page));
                        }
                    }))
                    .aria_label(prev_page_label.clone())
                    .child(prev_page_label),
            )
            .child(
                div()
                    .id("pdf-page-next")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let Some(pane) = this.pdf.as_ref() else {
                            return;
                        };
                        let page = pane.view.current_page();
                        if page + 1 < pane.view.page_count() {
                            this.pdf_goto_page((page + 1) as u32, cx);
                            this.log.event("pdf", &format!("next page {}", page + 2));
                        }
                    }))
                    .aria_label(next_page_label.clone())
                    .child(next_page_label),
            )
            .child(
                div()
                    .id("pdf-find")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.pdf_toggle_find(window, cx);
                    }))
                    .aria_label(find_label.clone())
                    .child(find_label),
            )
            .child(
                div()
                    .id("pdf-highlight")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.add_pdf_highlight(cx);
                    }))
                    .aria_label(highlight_label.clone())
                    .child(highlight_label),
            )
            .child(
                div()
                    .id("pdf-outline")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.log.event("pdf", "outline toggled");
                        this.toggle_pdf_outline(cx);
                    }))
                    .aria_label(outline_label.clone())
                    .child(outline_label.clone()),
            )
            .child(
                div()
                    .id("pdf-close")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.log.event("pdf", "closed the PDF tab");
                        this.pdf = None;
                        cx.notify();
                    }))
                    .aria_label(close_label.clone())
                    .child(close_label),
            );
        // The Find bar (REQ-PDF-2): the text box, how many finds there are, and the two buttons that step through them.
        let find_bar: Option<Div> = if pane.find_open {
            pane.find.clone().map(|find| {
                let total = pane.view.hits().len();
                let current = (pane.view.current_hit_index() + 1).to_string();
                let total_text = total.to_string();
                let summary = if let Some(reason) = &pane.no_text {
                    format_message(&find_needs_text, &[("reason", reason.as_str())])
                } else if pane.view.search_query().trim().is_empty() {
                    String::new()
                } else if total == 0 {
                    find_none.clone()
                } else {
                    format_message(
                        &find_count,
                        &[
                            ("current", current.as_str()),
                            ("total", total_text.as_str()),
                        ],
                    )
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(4.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .w(px(260.))
                            .h(px(26.))
                            .px(px(6.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(find),
                    )
                    .child(div().flex_1().child(summary))
                    .child(
                        div()
                            .id("pdf-find-previous")
                            .role(Role::Button)
                            .px(px(10.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.log.event("pdf", "find previous");
                                this.pdf_step_hit(false);
                                cx.notify();
                            }))
                            .aria_label(find_previous_label.clone())
                            .child(find_previous_label.clone()),
                    )
                    .child(
                        div()
                            .id("pdf-find-next")
                            .role(Role::Button)
                            .px(px(10.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.log.event("pdf", "find next");
                                this.pdf_step_hit(true);
                                cx.notify();
                            }))
                            .aria_label(find_next_label.clone())
                            .child(find_next_label.clone()),
                    )
            })
        } else {
            None
        };
        // D170: one text box per form field. Writing a value and pressing Enter changes the PDF in
        // memory; "Save edited copy" is the existing way to write it to a new file.
        let form_bar: Option<AnyElement> = if pane.form_open {
            let mut bar = div()
                .id("pdf-form-panel")
                .flex()
                .flex_col()
                .gap_1()
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(form_hint_label.clone()),
                );
            for (name, input) in &pane.form_inputs {
                let field_name = name.clone();
                let field_input = input.clone();
                let set_label = form_set_label.clone();
                bar = bar.child(
                    div()
                        .id(SharedString::from(format!("pdf-form-row-{name}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(160.)).child(name.clone()))
                        .child(
                            div()
                                .w(px(260.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .child(input.clone()),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("pdf-form-set-{name}")))
                                .role(Role::Button)
                                .aria_label(set_label.clone())
                                .cursor_pointer()
                                .px(px(6.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    let text = field_input.read(cx).text(cx);
                                    this.pdf_apply_form_field(&field_name, text, cx);
                                }))
                                .child(set_label),
                        ),
                );
            }
            if let Some(status) = &pane.form_status {
                bar = bar.child(div().child(status.clone()));
            }
            Some(bar.into_any_element())
        } else {
            None
        };
        let masked = "\u{2022}".repeat(pane.password.chars().count());
        let body: AnyElement = match pane.view.failure().cloned() {
            Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword) => {
                let message = if matches!(pane.view.failure(), Some(PdfFailure::WrongPassword)) {
                    wrong_label
                } else {
                    password_label
                };
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(message)
                    .child(field_label)
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .min_w(px(240.))
                            .child(masked),
                    )
                    .child(hint_label)
                    .into_any_element()
            }
            Some(PdfFailure::Failed { reason, .. } | PdfFailure::BackendMissing { reason }) => {
                // A load error carries a long library path; wrap it instead of letting it run
                // past the right edge of the pane (found in the 1920x1080 review).
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(failed_label)
                    .child(div().whitespace_normal().child(reason))
                    .into_any_element()
            }
            None => {
                let visible = pane.view.visible();
                let scale = pane.view.device_scale();
                let zoom_percent = (pane.view.zoom() * scale * 100.0).round() as u32;
                // The visible range carries one overscan page above the viewport, so its first page
                // starts above the scroll position. Shift the stack up by that distance: without it,
                // jumping to page 2 drew page 1 from its top while the status bar said "Page 2 of 2"
                // (the overscan page was laid out at y 0 and filled the viewport).
                let lead = (pane.view.scroll_top() - pane.view.page_top(visible.start)).max(0.0);
                let mut column = div()
                    .id("pdf-pages")
                    .flex()
                    .flex_col()
                    .items_center()
                    .overflow_y_scroll()
                    .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                        let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.scroll_by(-dy);
                        }
                        cx.notify();
                    }));
                // The shift lives inside the scroll container so the container clips the overscan
                // page at its own top edge; a margin on the container itself overlapped the PDF
                // toolbar above it (seen in the targeted outline capture).
                let mut stack = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(PAGE_GAP))
                    .mt(px(-lead));
                for index in visible {
                    let current = pane
                        .images
                        .get(&index)
                        .is_some_and(|d| d.zoom_percent == zoom_percent);
                    if !current
                        && let Some(bitmap) = pane.view.page_bitmap(index)
                        && let Some(image) = page_picture(&bitmap, dark)
                    {
                        pane.images.insert(
                            index,
                            PageDrawn {
                                zoom_percent,
                                width: bitmap.width,
                                height: bitmap.height,
                                image,
                            },
                        );
                    }
                    // What is laid over this page: the finds of the search (the current one stronger) and the selection.
                    let zoom = pane.view.zoom();
                    let current_hit = pane.view.current_hit_index();
                    let hit_rects: Vec<(RectF, bool)> = pane
                        .view
                        .hits()
                        .iter()
                        .enumerate()
                        .filter(|(_, hit)| hit.page == index)
                        .flat_map(|(i, hit)| {
                            hit.rects.iter().map(move |rect| (*rect, i == current_hit))
                        })
                        .collect();
                    let selection_rects = pane.view.selection_rects_on(index);
                    // Highlights kept in the sidecar, drawn under the live selection (REQ-PDF-2, D14).
                    let saved_rects: Vec<RectF> = pane
                        .annotations
                        .iter()
                        .filter(|a| a.page as usize == index + 1)
                        .flat_map(pdfannotations::annotation_rects)
                        .collect();
                    if let Some(drawn) = pane.images.get(&index) {
                        // The picture has `scale` pixels per logical unit, so it is drawn at its logical size.
                        let page_width = drawn.width as f32 / scale;
                        let page_height = drawn.height as f32 / scale;
                        let bounds_store = pane.page_bounds.clone();
                        let mut page_box = div()
                            .relative()
                            .w(px(page_width))
                            .h(px(page_height))
                            // The inverted page is black on a near-black ground; a 1px edge keeps
                            // one page from bleeding into the next (D213).
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(
                                img(drawn.image.clone())
                                    .w(px(page_width))
                                    .h(px(page_height)),
                            )
                            .child(
                                // Records where the page is on the screen, for the mouse (the canvas is as big as the page).
                                canvas(
                                    move |bounds, _window, _cx| {
                                        bounds_store.borrow_mut().insert(index, bounds);
                                    },
                                    |_bounds, _state, _window, _cx| {},
                                )
                                .absolute()
                                .size_full(),
                            );
                        for rect in &saved_rects {
                            page_box = page_box.child(page_overlay(rect, zoom, 0x66FF_D54A));
                        }
                        for (rect, is_current) in &hit_rects {
                            let colour = if *is_current {
                                0xFF98_00AA
                            } else {
                                0xFFD5_4F66
                            };
                            page_box = page_box.child(page_overlay(rect, zoom, colour));
                        }
                        for rect in &selection_rects {
                            page_box =
                                page_box.child(page_overlay(rect, zoom, (p.accent << 8) | 0x66));
                        }
                        stack = stack.child(
                            page_box
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                                        this.pdf_mouse_down(index, ev.position, cx);
                                    }),
                                )
                                .on_mouse_move(cx.listener(
                                    move |this, ev: &MouseMoveEvent, _window, cx| {
                                        this.pdf_mouse_move(
                                            index,
                                            ev.position,
                                            ev.pressed_button == Some(MouseButton::Left),
                                            cx,
                                        );
                                    },
                                ))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, ev: &MouseUpEvent, _window, cx| {
                                        this.pdf_mouse_up(index, ev.position, cx);
                                    }),
                                ),
                        );
                    }
                }
                column = column.child(stack);
                let side = if pane.outline_open {
                    let items: Vec<OutlineItem> = pane.view.outline_items();
                    let mut panel = div()
                        .w(px(220.))
                        .flex_shrink_0()
                        .p(px(8.))
                        .border_l_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(outline_label.clone()),
                        );
                    if items.is_empty() {
                        panel = panel.child(div().py(px(3.)).child(outline_empty));
                    }
                    for (i, item) in items.into_iter().enumerate() {
                        let page = item.page;
                        let item_label = format!("{}  p.{}", item.title, page);
                        panel = panel.child(
                            div()
                                .id(("pdf-outline-item", i))
                                .role(Role::Button)
                                .aria_label(item_label.clone())
                                .pl(px(f32::from(item.depth) * 12.0))
                                .py(px(2.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.pdf_goto_page(page, cx);
                                }))
                                .child(item_label),
                        );
                    }
                    for (i, annotation) in pane.annotations.iter().enumerate() {
                        let id = annotation.id.clone();
                        let page = annotation.page;
                        let quote = annotation.quote.clone().unwrap_or_default();
                        panel = panel.child(
                            div()
                                .mt(px(8.))
                                .border_t_1()
                                .border_color(rgb(p.border))
                                .pt(px(6.))
                                .child(format!("{} (p.{page})", annotation.id))
                                .child(div().text_color(rgb(p.muted)).child(quote))
                                .child(
                                    div()
                                        .id(("pdf-annotation-remove", i))
                                        .role(Role::Button)
                                        .aria_label(remove_label.clone())
                                        .cursor_pointer()
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _window, cx| {
                                                this.delete_pdf_annotation(id.clone(), cx);
                                            },
                                        ))
                                        .child(remove_label.clone()),
                                ),
                        );
                    }
                    Some(panel)
                } else {
                    None
                };
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(column.flex_1())
                    .children(side)
                    .into_any_element()
            }
        };
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .child(header)
            .child(edit_bar)
            .children(find_bar)
            .children(form_bar)
            .child(body)
            .into_any_element()
    }

    /// Open a note in the active tab: the session opens the document (shared with any other tab or window that has the
    /// note open) and this tab gets a view of it (REQ-WIN-1, REQ-WIN-2). The tab's earlier note is released first;
    /// it was saved before the tab was left (REQ-ED-3).
    fn open_note(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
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
            self.pdf = None;
            self.history = None;
            self.trash_state = None;
            self.attachment = None;
            self.diagram = None;
            self.foreign_note = None;
            self.collapsed.clear();
            self.tab_mut().view = TabView::Note;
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
                let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                self.log
                    .event("error", &format!("reading {name}: {reason}"));
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                return;
            }
        };
        self.remember_folds(cx);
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
            self.save_layout(false);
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
                self.status = format!("Could not open the dated note: {reason:?}");
                cx.notify();
                return;
            }
        };
        self.pdf = None;
        self.remember_folds(cx);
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
        let kind = match kind {
            DatedNote::Daily => "daily",
            DatedNote::Weekly => "weekly",
            DatedNote::Monthly => "monthly",
        };
        self.log
            .event(kind, &format!("opened {}", opened.path.as_str()));
        self.focus.focus(window, cx);
        if !self.restoring {
            self.save_layout(false);
        }
        cx.notify();
    }

    /// Save the active tab's document through the session: the vault's fingerprint check, the merge of a change made on
    /// disk meanwhile, and the conflict state all live there (REQ-VLT-5, REQ-WIN-1).
    /// Prints the open note: build the pages, write the PDF and put it in the folder the person chose
    /// (REQ-CMD-6, D126). The krilla writer is chosen by `bundled::print_writer` with the minimal writer
    /// as fallback. Nothing is written until the folder is chosen.
    fn print_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Note {
            return;
        }
        let text = self.editor().read(cx).text().to_string();
        let title = self
            .open_ref()
            .map(|o| o.path.stem().to_string())
            .unwrap_or_else(|| self.msg("tab.untitled"));
        let items: Vec<PrintInput> = text
            .lines()
            .map(|line| {
                let trimmed = line.trim_start();
                let kind = if trimmed.starts_with("# ") {
                    crate::print::PrintKind::Heading
                } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                    crate::print::PrintKind::ListItem
                } else {
                    crate::print::PrintKind::Paragraph
                };
                PrintInput::Paragraph {
                    kind,
                    text: trimmed.to_string(),
                    size: BODY_SIZE,
                }
            })
            .collect();
        let options = PrintOptions::a4(&title);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.msg("print.prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, move |this, _window, cx| {
                let writer = crate::bundled::print_writer();
                let outcome = print_document(&items, &options, writer.as_ref())
                    .map_err(|e| format!("{e:?}"))
                    .and_then(|result| FileSink { dir }.deliver(&result.bytes, &title));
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
        match self.with_session(|s| s.save(doc)) {
            Some(Ok(SaveResult::Saved | SaveResult::Unchanged)) => {
                self.log.event("save", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Some(Ok(SaveResult::SavedAfterMerge)) => {
                // The document now holds the merge; every view of it, this one included, shows it.
                self.log.event(
                    "save",
                    &format!("saved {name} after merging a change made on disk"),
                );
                if let Some(view) = self.open_ref().map(|o| o.view) {
                    self.reload_view(view, cx);
                }
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Some(Ok(SaveResult::Conflict)) => {
                self.log
                    .event("save", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", &name)]);
            }
            other => {
                let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                self.log.event("error", &format!("saving {name}: {reason}"));
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
            }
        }
        if self.graph.is_some() {
            self.refresh_graph(cx);
        }
        cx.notify();
    }

    /// Save one tab's document when it has unsaved changes. Returns false, with the reason in the status line, when it
    /// cannot be written; the caller then leaves the tab open.
    fn save_tab(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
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
            Some(Ok(SaveResult::Conflict)) | Some(Err(_)) | None => {
                let name = path.file_name().to_string();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                false
            }
            Some(Ok(_)) => true,
        }
    }

    // ---- rename (REQ-VLT-7, REQ-WIN-8) ----

    /// Start renaming the open note: a bar takes the new path, Enter shows what will change, Enter again renames.
    fn begin_rename(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.open_ref().map(|o| o.path.clone()) else {
            return;
        };
        self.log.event("rename", "started the rename bar");
        self.rename = Some(RenameState {
            text: from.as_str().to_string(),
            from,
            plan: None,
            error: None,
        });
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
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
        let Ok(to) = VaultPath::new(&state.text) else {
            state.error = Some(self.msg("rename.invalid"));
            self.rename = Some(state);
            cx.notify();
            return;
        };
        match state.plan.take() {
            None => {
                let from = state.from.clone();
                match self.with_session(|s| s.plan_rename(&from, &to)) {
                    Some(Ok(plan)) => state.plan = Some(plan),
                    other => {
                        let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                        state.error = Some(self.msgf("rename.failed", &[("reason", &reason)]));
                    }
                }
                self.rename = Some(state);
            }
            Some(plan) => {
                // The session refuses to rewrite a note with unsaved changes, so the open note is saved first.
                if self.is_dirty() {
                    self.save(cx);
                }
                match self.with_session(|s| s.rename(&plan.from, &plan.to)) {
                    Some(Ok(report)) => {
                        self.log.event(
                            "rename",
                            &format!("{} -> {}", plan.from.as_str(), plan.to.as_str()),
                        );
                        self.sync_tab_paths();
                        self.refresh_files();
                        let notes = report.edited.len().to_string();
                        self.status = self.msgf(
                            "rename.done",
                            &[("name", plan.to.as_str()), ("notes", &notes)],
                        );
                    }
                    other => {
                        let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                        state.error = Some(self.msgf("rename.failed", &[("reason", &reason)]));
                        self.rename = Some(state);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Every tab shows the path its document has now (a rename moves open documents).
    fn sync_tab_paths(&mut self) {
        let shown: Vec<(ViewId, DocumentId)> = self
            .all_tabs()
            .filter_map(|t| t.open.as_ref().map(|o| (o.view, o.doc)))
            .collect();
        for (view, doc) in shown {
            let current = self
                .with_session(|s| s.document(doc).map(|d| d.path))
                .flatten();
            if let (Some(path), Some(tab)) = (current, self.slot_mut(view))
                && let Some(open) = tab.open.as_mut()
            {
                open.path = path;
            }
        }
    }

    /// The rename bar: the path being typed and, under it, what will happen or what went wrong.
    fn rename_bar(&self) -> Option<Div> {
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
            text
        } else {
            self.msg("rename.hint")
        };
        Some(
            div()
                .flex()
                .flex_col()
                .px(px(8.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .text_color(rgb(p.text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(self.msg("rename.prompt"))
                        .child(format!("{}\u{258f}", state.text)),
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
                "{} · {} · {}",
                self.msg("brand.name"),
                self.msg("appearance.dark"),
                self.msg("appearance.high_contrast")
            ),
        }
    }

    /// The appearance summary. D213 makes the app dark only, so there is no mode or accent to
    /// choose here; theme files and the reset live on the Settings page, with the other preferences.
    fn appearance_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.appearance_open {
            return None;
        }
        let p = self.palette;
        let summary = self.appearance_summary();
        let no_tip: Option<fn(&mut Window, &mut App) -> AnyView> = None;
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .px(px(12.))
                .py(px(5.))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .child(self.msg("appearance.title"))
                .child(div().text_color(rgb(p.text)).child(summary))
                .child(div().flex_1())
                .child(kit_action_button(
                    "appearance-open-settings",
                    self.msg("menu.settings_page"),
                    KitActionStyle {
                        palette: p,
                        pad: (8., 2.),
                        radius: self.metrics.radius,
                    },
                    cx,
                    |_, _, _| {},
                    no_tip,
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.appearance_open = false;
                        this.open_settings_tab(window, cx);
                    }),
                )),
        )
    }

    // ---- text-box overlays: search, quick switcher, palette, slash menu (D121, REQ-SRCH, REQ-CMD) ----

    fn overlay_placeholder(&self, kind: OverlayKind) -> String {
        self.msg(match kind {
            OverlayKind::Search => "overlay.search_placeholder",
            OverlayKind::Switch => "overlay.switch_placeholder",
            OverlayKind::Palette => "overlay.palette_placeholder",
            OverlayKind::Slash => "overlay.slash_placeholder",
        })
    }

    /// Opens (or reopens) an overlay with a fresh box and an empty list (D121).
    fn open_overlay(&mut self, kind: OverlayKind, window: &mut Window, cx: &mut Context<Self>) {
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
        });
        self.refresh_overlay(cx);
        let input = self.overlay.as_ref().expect("opened").input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            self.log.event("overlay", "closed");
        }
        self.overlay = None;
        cx.notify();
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
                    command_rows(&crate::contract::slash_items(
                        &query,
                        self.registry.as_ref(),
                        keymap.as_ref(),
                        &ctx,
                    ))
                } else {
                    command_rows(&self.registry.palette(&query, &ctx, keymap.as_ref()))
                }
            }
        };
        if let Some(state) = self.overlay.as_mut() {
            state.rows = rows;
            state.selected = 0;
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
            "view.formatting" => {
                self.formatting_open = !self.formatting_open;
                cx.notify();
            }
            "file.print" => self.print_note(window, cx),
            "graph.local" => self.run_graph_command(window, cx),
            "format.undo" => {
                let editor = self.editor();
                self.host_undo_redo(&editor, false, cx);
            }
            "format.redo" => {
                let editor = self.editor();
                self.host_undo_redo(&editor, true, cx);
            }
            "format.underline" => self.format_selection_pair("<u>", "</u>", cx),
            "format.date" => {
                let now = jiff::Zoned::now().datetime();
                let text = format!("{:04}-{:02}-{:02}", now.year(), now.month(), now.day());
                self.insert_editor_text(&text, cx);
            }
            other => {
                if let Some(action) = Self::menu_action(other) {
                    action(self, window, cx);
                } else if let Some(command) = crate::contract::format_button_command(other) {
                    self.apply_transform_command(&command, cx);
                } else if let Some(text) = crate::contract::block_insert_text(other) {
                    self.insert_editor_text(&text, cx);
                }
            }
        }
    }

    /// Run a pure `md-transforms` command on the active note's selection (D192). The result goes
    /// back through `set_text`, so the session records one ordinary, undoable edit (REQ-WIN-1).
    fn apply_transform_command(
        &mut self,
        command: &regolith_markdown_transforms::Command,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor();
        editor.update(cx, |editor, cx| {
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let selection = Selection {
                anchor: a.min(len),
                head: b.min(len),
            };
            let text = editor.text().to_string();
            match regolith_markdown_transforms::apply_to_str(command, &text, selection) {
                Ok((next_text, next_selection)) => {
                    editor.set_text(next_text, cx);
                    editor.set_selection(next_selection.anchor, next_selection.head, cx);
                }
                Err(error) => {
                    // A table command outside a table is simply not applicable; leave the note alone.
                    let _ = error;
                }
            }
        });
    }

    /// Replaces the current selection with `text` and puts the caret after it. This is the same
    /// editor the window uses for notes, so the session sees one ordinary edit (REQ-WIN-1).
    fn insert_editor_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let editor = self.editor();
        editor.update(cx, |editor, cx| {
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let start = a.min(b).min(len);
            let end = a.max(b).min(len);
            let mut content = editor.text().to_string();
            content.replace_range(start..end, text);
            editor.set_text(content, cx);
            let caret = start + text.len();
            editor.set_selection(caret, caret, cx);
        });
    }

    /// Wraps the selection with different opening and closing text (underline, item 2).
    fn format_selection_pair(&mut self, before: &str, after: &str, cx: &mut Context<Self>) {
        let editor = self.editor();
        editor.update(cx, |editor, cx| {
            let (a, b) = editor.selection();
            let len = editor.text().len();
            let start = a.min(b).min(len);
            let end = a.max(b).min(len);
            let selected = editor.text()[start..end].to_string();
            let mut content = editor.text().to_string();
            content.replace_range(start..end, &format!("{before}{selected}{after}"));
            editor.set_text(content, cx);
            let caret = start + before.len() + selected.len();
            editor.set_selection(caret, caret, cx);
        });
    }

    /// The list under a text box: one row per hit or command, with the chosen row marked.
    fn overlay_bar(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.overlay.as_ref()?;
        let p = self.palette;
        let mut list = div().flex().flex_col();
        if state.rows.is_empty() {
            list = list.child(div().px(px(8.)).py(px(2.)).child(self.msg("overlay.empty")));
        }
        for (i, row) in state.rows.iter().enumerate() {
            let label = row.label().to_string();
            let detail = row.detail().unwrap_or("").to_string();
            // An empty search query has no snippet, and the fallback snippet is the path. Do not
            // draw the same path twice on one row: the detail line is only a second fact.
            let show_detail = !detail.is_empty() && detail != label;
            // D121: a result row is a real control; keyboard and mouse take the same path.
            let chosen = row.clone();
            list = list.child(
                div()
                    .id(("overlay-row", i))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(i == state.selected)
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .bg(rgb(if i == state.selected {
                        p.selection
                    } else {
                        p.background
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.log
                            .event("overlay", &format!("clicked {}", chosen.label()));
                        this.activate_overlay_row(chosen.clone());
                        cx.notify();
                    }))
                    .child(label)
                    .children(show_detail.then(|| div().text_color(rgb(p.muted)).child(detail))),
            );
        }
        let mut bar = div()
            .flex()
            .flex_col()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .w(px(500.))
                    .h(px(28.))
                    .px(px(6.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(state.input.clone()),
            );
        bar = bar.child(
            div()
                .id("overlay-results")
                .max_h(px(220.))
                .w(px(500.))
                .overflow_y_scroll()
                .child(list),
        );
        let _ = cx;
        Some(bar)
    }

    /// The formatting toolbar and the selection bubble share the same buttons (REQ-CMD-2, REQ-CMD-3).
    /// The bubble shows while text is selected; the toolbar stays when it is switched on.
    fn formatting_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        // Visible on a note by default (item 2); `ctrl-alt-b`, the View menu and `view.formatting` toggle it.
        if !formatting_bar_visible(self.formatting_open, self.tab().view == TabView::Note) {
            return None;
        }
        let p = self.palette;
        // D192/D223: one non-wrapping row of compact icon buttons. A small uppercase label above
        // each run of buttons names the category, so the row reads as groups without separators or
        // a second toolbar. The box is 20% larger; the bar keeps its old 31 px border-box height so
        // the note, tree and outline below it stay on the pixels the XTEST scenarios click.
        let mut bar = div()
            .id("formatting-bar")
            .role(Role::Toolbar)
            .aria_label(self.msg("menu.formatting"))
            .flex()
            .flex_row()
            .gap(px(2.))
            .overflow_hidden()
            .px(px(8.))
            .h(px(31.))
            .border_b_1()
            .border_color(rgb(p.border));
        for group in format_groups() {
            let mut run = div().flex().flex_row().gap(px(1.)).items_center();
            for (i, b) in format_buttons()
                .iter()
                .enumerate()
                .filter(|(_, b)| b.group == group.id)
            {
                let command = b.id.to_string();
                let label = self.msg(b.label_key);
                let name = b.icon.to_string();
                let glyph = icon(b.icon)
                    .map(|i| i.glyph.to_string())
                    .unwrap_or_default();
                let mut button = div()
                    .id(("format-button", i))
                    .w(px(FORMAT_BUTTON_SIZE))
                    .h(px(FORMAT_BUTTON_SIZE))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(alpha(p.border, 0))
                    .text_color(rgb(p.text))
                    .bg(alpha(p.border, 77))
                    .hover(|h| h.bg(alpha(p.accent, 71)).text_color(rgb(p.accent)))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .on_hover({
                        let enter = Rc::clone(&self.hover);
                        let leave = Rc::clone(&self.hover);
                        let id = format!("format-button {i}");
                        let id_leave = id.clone();
                        move |hovered: &bool, _window, _cx| {
                            let at = Instant::now();
                            if *hovered {
                                enter.borrow_mut().enter(&id, at);
                            } else {
                                leave.borrow_mut().leave(&id_leave, at);
                            }
                        }
                    })
                    .tooltip({
                        let hover = Rc::clone(&self.hover);
                        let log = self.log.clone();
                        let id = format!("format-button {i}");
                        move |_window, cx| {
                            cx.new(|_| FormatTooltip {
                                text: label.clone(),
                                palette: p,
                                id: id.clone(),
                                log: log.clone(),
                                hover: Rc::clone(&hover),
                                logged_show: false,
                            })
                            .into()
                        }
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("click", &format!("formatting {command}"));
                        this.run_palette_command(&command, window, cx);
                    }));
                button = if is_glyph_only(&name) {
                    button.child(glyph)
                } else if let Some(svg_data) = icon_svg(&name, p.text) {
                    button.child(
                        svg()
                            .data(svg_data.as_bytes())
                            .w(px(FORMAT_ICON_SIZE))
                            .h(px(FORMAT_ICON_SIZE))
                            .text_color(rgb(p.text)),
                    )
                } else {
                    button.child(glyph)
                };
                run = run.child(button);
            }
            bar = bar.child(
                div()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .h(px(FORMAT_GROUP_LABEL_SIZE))
                            .line_height(px(FORMAT_GROUP_LABEL_SIZE))
                            .text_size(px(FORMAT_GROUP_LABEL_SIZE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.muted))
                            .child(self.msg(group.label_key)),
                    )
                    .child(run),
            );
        }
        Some(bar)
    }

    // ---- opening a vault (REQ-WIN-5) ----

    /// Ask for a folder, then open it as a vault in this window or in a new one.
    fn choose_vault(&mut self, here: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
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
                cx.notify();
                return;
            }
        };
        let root = regolith_markdown_vault_core::canonical_path(&root).unwrap_or(root);
        if !here {
            let request = LaunchRequest {
                vault: Some(root),
                new_window: true,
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
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let opened =
            self.ws
                .borrow_mut()
                .open_vault_in_window(window_id, &root, &SessionOptions::default());
        match opened {
            Ok(opened) => self.adopt_session(opened, root, window, cx),
            Err(e) => {
                self.log
                    .event("error", &format!("the vault did not open: {e:?}"));
                self.status = self.msgf("vault.switch_failed", &[("reason", &format!("{e:?}"))]);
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
            let Ok(Ok(Some(paths))) = picked.await else {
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
        let Some(id) = self.window_id else {
            self.status = "No vault is open".to_string();
            cx.notify();
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let closed = self
            .ws
            .borrow_mut()
            .close_window(id, Some(UnsavedChoice::Save));
        let release_error = self.ws.borrow().last_vcs_error().cloned();
        self.log.event("vault", &format!("closed: {closed:?}"));
        self.windows.borrow_mut().remove(&id);
        self.layouts.borrow_mut().remove(&id);
        self.window_id = None;
        self.session_id = None;
        self.vault_root = PathBuf::new();
        self.files.clear();
        // The tree rows are cached by file-list version. Clearing the list without a bump left the
        // empty window drawing the closed vault's files (found by the empty-state capture).
        self.files_version = self.files_version.wrapping_add(1);
        self.tree = FileTreeState::default();
        self.tabs = TabList::new();
        self.add_tab(window, cx);
        self.status = match &release_error {
            Some(error) => format!("Git history disabled on close: {error:?}"),
            None => "No vault is open — choose Open vault to begin".to_string(),
        };
        if let Some(error) = &release_error {
            self.log
                .event("error", &format!("Git release failed: {error:?}"));
        }
        cx.notify();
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
        self.session_id = Some(opened.session);
        self.window_id = Some(opened.window);
        self.vault_root = root;
        self.tabs = TabList::new();
        self.other = None;
        self.closed_views.clear();
        self.pdf = None;
        self.collapsed.clear();
        self.graph = None;
        self.rename = None;
        self.last_layout = None;
        self.event_cursor = self
            .with_session(|s| {
                s.events_after(EventSeq::default())
                    .last()
                    .map(|(seq, _)| *seq)
            })
            .flatten()
            .unwrap_or_default();
        self.report_initial_vcs_refusal();
        self.refresh_files();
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
        self.save_layout(false);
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
            folds: Vec::new(),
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
            self.add_tab(window, cx);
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
        let label = self.msg("pane.close_split");
        Some(
            div()
                .id("close-split")
                .role(Role::Button)
                .flex_shrink_0()
                .px(px(6.))
                .cursor_pointer()
                .aria_label(label.clone())
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.log.event("pane", "clicked close split");
                    this.close_split(window, cx)
                }))
                .child(label),
        )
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

    /// The unfocused pane: its own tab strip, and under it the active tab's note, or the PDF as last drawn. A click on
    /// the pane gives it the keyboard; a click on one of its tabs also shows that tab (REQ-WIN-5).
    fn unfocused_pane(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let other = self.other.as_ref()?;
        let active = other.tabs.active()?;
        let tab = &active.payload;
        let p = self.palette;
        let unsaved_mark = self.msg("tab.unsaved_mark");
        let strip: Vec<AnyElement> = other
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let id = t.id;
                let name = t
                    .payload
                    .open
                    .as_ref()
                    .map(|o| o.path.file_name().to_string())
                    .or_else(|| {
                        t.payload
                            .pdf
                            .as_ref()
                            .map(|d| d.path.file_name().to_string())
                    })
                    .unwrap_or_else(|| self.msg("tab.untitled"));
                let label = if self.tab_dirty(&t.payload) {
                    format!("{name}{unsaved_mark}")
                } else {
                    name
                };
                div()
                    .id(("pane-other-tab", i))
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(id == active.id)
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .text_color(rgb(if id == active.id { p.text } else { p.muted }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.switch_pane(window, cx);
                        this.switch_tab(id, window, cx);
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();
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
            None => div()
                .max_w(px(760.))
                .mx_auto()
                .px(px(24.))
                .py(px(16.))
                // The note body keeps its own reading size; the chrome around it takes the
                // theme's type scale (D233).
                .text_size(px(16.))
                .text_color(rgb(p.text))
                .child(tab.editor.clone())
                .into_any_element(),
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
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .children(strip),
                )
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
            .bg(rgb(p.border))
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
                divider.h(px(5.)).w_full(),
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
                divider.w(px(5.)).h_full(),
                div().h_full().flex_1().flex().flex_col().child(second),
            )
        };
        let mut row = div()
            .flex_1()
            .h_full()
            .flex()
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
            .into_any_element()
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
            (
                f32::from(ev.position.x),
                f32::from(viewport.width) - SIDE_PANELS_PX,
            )
        };
        let ratio = panes::ratio_from_drag(drag.start_ratio, pos - drag.start_pos, total);
        if let Some(other) = self.other.as_mut() {
            other.ratio = ratio;
        }
        cx.notify();
    }

    /// The pointer was released: a tab dragged clear of the bar or the window becomes a window of its own.
    fn finish_tab_drag(&mut self, _ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.tab_drag.take() else {
            return;
        };
        let viewport = window.viewport_size();
        let now = window.mouse_position();
        let start = self.tab_drag_start.take().unwrap_or(now);
        // A click on a tab title ends below the bar too, because the tab strip itself sits below it.
        // Tear off only when the pointer actually moved, never on a plain click (D180 audit).
        let tear = crate::tabs::should_tear_off(
            (f32::from(start.x), f32::from(start.y)),
            (f32::from(now.x), f32::from(now.y)),
            f32::from(viewport.width),
            f32::from(viewport.height),
            TAB_BAR_PX,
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
            self.save_layout(false);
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
                TabView::Note => {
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
                | TabView::Settings
                | TabView::History
                | TabView::Trash
                | TabView::Backlinks
                | TabView::Tags
                | TabView::Tasks
                | TabView::Templates
                | TabView::Properties
                | TabView::Bases
                | TabView::Canvas
                | TabView::ImageEditor
                | TabView::Ocr
                | TabView::CrossVault
                | TabView::MermaidEditor
                | TabView::Excalidraw
                | TabView::Drawio => continue,
            };
            if Some(tab.id) == active_id {
                active = out.len();
            }
            out.push(TabLayout {
                path,
                mode: self.editor_mode,
                selections,
                scroll,
                folds: Vec::new(),
            });
        }
        regolith_markdown_workspace::PaneLayout { tabs: out, active }
    }

    /// Write every window's layout (tabs, active tab, selections, scroll, split) through the session, when this
    /// window's layout changed since it was last written (AC-WIN-5). The other data in the layout file (the folds)
    /// is kept.
    fn save_layout(&mut self, remove_this_window: bool) {
        let Some(window_id) = self.window_id else {
            return;
        };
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
        let layout = panes::to_window_layout(&panes, self.geometry);
        if !remove_this_window && self.last_layout.as_ref() == Some(&layout) {
            return;
        }
        let Some(session) = self.session_id else {
            return;
        };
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
        let saved = self.with_session(|s| -> Result<(), WorkspaceError> {
            let mut file = s.load_layout()?.unwrap_or_default();
            file.windows = all;
            s.save_layout(&file)
        });
        if let Some(Err(e)) = saved {
            self.log.event("error", &format!("layout not saved: {e:?}"));
        } else {
            self.last_layout = Some(layout);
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
            self.editor()
                .update(cx, |ed, cx| ed.set_selection(anchor, head, cx));
            self.with_session(|s| s.set_view_selections(view, saved.selections.clone()));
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
        self.save_layout(false);
    }

    fn apply_layout_inner(
        &mut self,
        layout: &WindowLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
    fn conflict_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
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
        let button =
            |id: &'static str, label: String, choice: ConflictChoice, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .px(px(8.))
                    .py(px(2.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(p.border))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.resolve_conflict(choice.clone(), cx)
                    }))
                    .child(label)
            };
        let copy_path = self.open_ref().and_then(|o| {
            let stem = o
                .path
                .as_str()
                .strip_suffix(".md")
                .unwrap_or(o.path.as_str());
            VaultPath::new(&format!("{stem} (my copy).md")).ok()
        });
        let mut bar = div()
            .id("conflict-bar")
            .role(Role::Alert)
            .aria_label(message.clone())
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .text_color(rgb(p.error))
            // The message takes what is left and wraps; the three buttons keep their size, so none
            // of them is pushed off the right edge of a 1280px window (found by the QC pass: the
            // third button could not be clicked at the reference width).
            .child(div().flex_1().min_w(px(0.)).child(message))
            .child(button(
                "conflict-mine",
                self.msg("conflict.keep_mine"),
                ConflictChoice::Overwrite,
                cx,
            ))
            .child(button(
                "conflict-theirs",
                self.msg("conflict.take_theirs"),
                ConflictChoice::Reload,
                cx,
            ));
        if let Some(copy) = copy_path {
            bar = bar.child(button(
                "conflict-copy",
                self.msg("conflict.save_copy"),
                ConflictChoice::SaveCopy(copy),
                cx,
            ));
        }
        Some(bar)
    }

    /// Carry out the user's choice for the active tab's document, then show the text the document now has.
    fn resolve_conflict(&mut self, choice: ConflictChoice, cx: &mut Context<Self>) {
        let Some((doc, view)) = self.open_ref().map(|o| (o.doc, o.view)) else {
            return;
        };
        let choice_text = format!("{choice:?}");
        match self.with_session(|s| s.resolve_conflict(doc, choice)) {
            Some(Ok(())) => {
                self.log
                    .event("conflict", &format!("resolved with {choice_text}"));
                self.reload_view(view, cx);
            }
            other => self.log.event(
                "error",
                &format!("conflict not resolved: {:?}", other.map(|r| r.map(|_| ()))),
            ),
        }
        cx.notify();
    }

    /// Detach a view that no tab shows. Its document is released when it was the last view (saved first).
    fn release_view(&mut self, view: ViewId) {
        self.with_session(|s| s.close_view(view, Some(UnsavedChoice::Save)));
    }

    fn follow_wiki_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let from = self
            .open_ref()
            .map(|o| o.path.clone())
            .or_else(|| self.files.first().cloned());
        let Some(from) = from else {
            return;
        };
        let resolved = self.with_session(|s| s.resolve_link(&from, target));
        match resolved {
            Some(Resolution::Resolved(path)) => self.open_note(&path, cx),
            _ => self.follow_file_link(target, cx),
        }
    }

    /// Follow an ordinary link to a Markdown file (D172). A file inside this vault opens as a normal note;
    /// one outside it opens as a read-only linked note. Nothing is written in either case.
    fn follow_file_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let from = self
            .open_ref()
            .map(|o| o.path.clone())
            .or_else(|| self.files.first().cloned());
        let Some(from) = from else {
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

    fn click_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(vp) = VaultPath::new(path) else {
            return;
        };
        if path.to_ascii_lowercase().ends_with(".md") {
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
            let rows = Arc::new(self.tree.rows(&self.files));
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

    /// The status bar's right side: the line and column of the active note, or the name of a view
    /// that has no editor. D213: a graph or an image editor has no caret, so `Ln 1, Col 1 · 0 bytes`
    /// there was noise; the Settings tab already named itself and the rest now do too.
    fn surface_label(&self) -> Option<String> {
        match self.tab().view {
            TabView::Note => None,
            TabView::CrossVault => Some(self.msg("crossvault.title")),
            TabView::Graph => Some(self.msg("graph.title")),
            TabView::Pdf => Some(self.msg("pdf.title")),
            TabView::Settings => Some(self.msg("settings.title")),
            TabView::History => Some(self.msg("menu.history")),
            TabView::Trash => Some(self.msg("menu.trash")),
            TabView::Attachment => Some(self.msg("attachment.title")),
            TabView::Backlinks => Some(self.msg("menu.backlinks")),
            TabView::Tags => Some(self.msg("menu.tags")),
            TabView::Tasks => Some(self.msg("menu.tasks")),
            TabView::Templates => Some(self.msg("menu.templates")),
            TabView::Properties => Some(self.msg("menu.properties")),
            TabView::Bases => Some(self.msg("menu.bases")),
            TabView::Canvas => Some(self.msg("menu.canvas")),
            TabView::ImageEditor => Some(self.msg("image.editor")),
            TabView::Ocr => Some(self.msg("ocr.title")),
            TabView::MermaidEditor => Some(self.msg("diagram.menu_mermaid")),
            TabView::Excalidraw => Some(self.msg("diagram.menu_excalidraw")),
            TabView::Drawio => Some(self.msg("diagram.menu_drawio")),
        }
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_started = Instant::now();
        let input_wait = self
            .input_at
            .take()
            .map(|at| frame_started.saturating_duration_since(at));
        let frame = self.perf.begin(frame_started);
        // A new frame: the blocks the editor asks for in it are the ones on the page now.
        self.blocks.borrow_mut().next_frame();
        self.perform_block_actions(window, cx);
        // Choices made in a text box or a link click are finished here, where the window is available.
        for deferred in std::mem::take(&mut self.deferred) {
            match deferred {
                Deferred::OpenNote(path, offset) => {
                    self.open_note(&path, cx);
                    if let Some(offset) = offset {
                        self.jump_to(offset, window, cx);
                    }
                }
                Deferred::OpenForeignNote { path } => self.open_foreign_note(path, window, cx),
                Deferred::Command(id) => self.run_palette_command(&id, window, cx),
            }
        }
        let p = self.palette;
        let (caret, note_len, line_no, col_no) = {
            let ed = self.editor().read(cx);
            let text = ed.text();
            let caret = ed.cursor();
            let before = text.get(..caret.min(text.len())).unwrap_or("");
            let line_no = before.bytes().filter(|b| *b == b'\n').count() + 1;
            let col_no = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            (caret, text.len(), line_no, col_no)
        };
        // The headings are a pure function of the note's text: parse once per document version, not
        // once per frame. A frame that only redraws (hover, resize, tooltip) never rescans the note (D220).
        let outline_key = self.tab().open.as_ref().map(|o| (o.doc, o.version));
        if self.outline_cache.as_ref().map(|(key, _)| *key) != Some(outline_key) {
            let text = self.editor().read(cx).text().to_string();
            let outline = build_outline(&scan(&text).headings, text.len());
            self.outline_cache = Some((outline_key, outline));
        }
        let outline_rows = {
            let outline = &self
                .outline_cache
                .as_ref()
                .expect("the outline was just built")
                .1;
            outline_rows(outline, &self.collapsed, caret)
        };
        let tree_rows = self.cached_tree_rows();
        // D188: build elements only for the rows in the sidebar viewport. A 66k-file vault used to
        // create 66k GPUI elements every frame, which stalled maximize for seconds. Exact-height
        // rows and same-height spacers keep the scrollbar and every offset identical to the full list.
        // 30 px is the height the rows had with `.py(px(2.))` and the default text style; keeping it
        // exact matters because the real-window assertions click at fixed row coordinates (D188).
        const TREE_ROW_H: f32 = 30.0;
        let viewport = self.tree_scroll.bounds();
        let top = (f32::from(-self.tree_scroll.offset().y) / TREE_ROW_H).max(0.0) as usize;
        let visible = (f32::from(viewport.size.height) / TREE_ROW_H).ceil() as usize;
        let overscan = 8usize;
        let first = top.saturating_sub(overscan);
        let last = (top + visible + overscan + 1).min(tree_rows.len());
        let before_px = first as f32 * TREE_ROW_H;
        let after_px = (tree_rows.len() - last) as f32 * TREE_ROW_H;
        let chevron_right = icon("chevron-right").map_or("", |i| i.glyph);
        let chevron_down = icon("chevron-down").map_or("", |i| i.glyph);
        let current_name = self
            .open_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let title = if self.is_dirty() {
            format!("{current_name} ({})", self.msg("title.unsaved"))
        } else {
            current_name
        };

        let tree_scroll = self.tree_scroll.clone();
        let sidebar = div()
            .id("sidebar")
            .w(px(260.))
            .h_full()
            .flex_none()
            .track_scroll(&tree_scroll)
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("sidebar.files")),
            )
            .child(div().h(px(before_px)).flex_none())
            .children(tree_rows[first..last].iter().enumerate().map(|(j, row)| {
                let i = first + j;
                let indent = px(8. + 14. * row.depth as f32);
                let path = row.path.clone();
                let line = div()
                    .id(("tree-row", i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .pl(indent)
                    .h(px(TREE_ROW_H))
                    .flex_none();
                match &row.kind {
                    RowKind::Folder { expanded, .. } => {
                        let chev_path = path.clone();
                        let name_path = path.clone();
                        let folder_name = row.name.clone();
                        let chevron_label = if *expanded {
                            self.msgf("tree.collapse", &[("name", &folder_name)])
                        } else {
                            self.msgf("tree.expand", &[("name", &folder_name)])
                        };
                        line.child(
                            div()
                                .id(("tree-chevron", i))
                                .role(Role::Button)
                                .aria_label(chevron_label)
                                .aria_expanded(*expanded)
                                .w(px(16.))
                                .cursor_pointer()
                                .text_color(rgb(p.muted))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("chevron {chev_path}"));
                                    this.tree.click_chevron(&chev_path);
                                    cx.notify();
                                }))
                                .child(if *expanded {
                                    chevron_down
                                } else {
                                    chevron_right
                                }),
                        )
                        .child(
                            div()
                                .id(("tree-folder", i))
                                .role(Role::TreeItem)
                                .aria_label(folder_name.clone())
                                .aria_level(row.depth + 1)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.log.event("click", &format!("folder {name_path}"));
                                    this.click_folder(&name_path, window, cx);
                                }))
                                .child(folder_name),
                        )
                    }
                    RowKind::File => line.child(div().w(px(16.))).child(
                        div()
                            .id(("tree-file", i))
                            .role(Role::TreeItem)
                            .aria_label(row.name.clone())
                            .aria_level(row.depth + 1)
                            .aria_selected(
                                self.open_ref()
                                    .is_some_and(|o| o.path.as_str() == path.as_str()),
                            )
                            .cursor_pointer()
                            .text_color(rgb(if path.ends_with(".md") {
                                p.text
                            } else {
                                p.muted
                            }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.log.event("click", &format!("file {path}"));
                                this.click_file(&path, window, cx);
                            }))
                            .child(row.name.clone()),
                    ),
                }
            }))
            .child(div().h(px(after_px)).flex_none());

        let scroll = self.scroll();
        let tab_bar = self.tab_bar(cx);
        let center = div()
            .id("note-scroll")
            .track_scroll(&scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(760.))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(16.))
                    // The note body keeps its own reading size; the chrome around it takes the
                    // theme's type scale (D233).
                    .text_size(px(16.))
                    .text_color(rgb(p.text))
                    .child(self.editor()),
            );

        // The outline belongs to a note. A graph gets the full column: the map is 960 px wide and
        // the 240 px outline would otherwise be clipped by the 1280 px window (and the list header
        // pushed off screen). Hiding it does not move the map, which keeps its own width.
        let show_outline = self.tab().view != TabView::Graph;
        let outline_panel = show_outline.then(|| {
            div()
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
                .child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .text_color(rgb(p.muted))
                        .child(self.msg("outline.title")),
                )
                .children(if outline_rows.is_empty() {
                    vec![
                        div()
                            .px(px(10.))
                            .text_color(rgb(p.muted))
                            .child(self.msg("outline.empty"))
                            .into_any_element(),
                    ]
                } else {
                    outline_rows
                        .into_iter()
                        .enumerate()
                        .map(|(i, row)| {
                            let path = row.path.clone();
                            let fold_path = path.clone();
                            let offset = row.jump_to;
                            let heading = row.text.clone();
                            let note_path = self
                                .open_ref()
                                .map(|o| o.path.as_str().to_string())
                                .unwrap_or_default();
                            let marker = if !row.has_children {
                                ""
                            } else if row.collapsed {
                                chevron_right
                            } else {
                                chevron_down
                            };
                            // Named before the row's right-click closure takes `heading`.
                            let chevron_label = if row.collapsed {
                                self.msgf("outline.expand", &[("heading", &heading)])
                            } else {
                                self.msgf("outline.collapse", &[("heading", &heading)])
                            };
                            div()
                                .id(("outline-row", i))
                                .role(Role::TreeItem)
                                .aria_label(heading.clone())
                                .aria_level(row.depth + 1)
                                .aria_selected(row.current)
                                .flex()
                                .flex_row()
                                .pl(px(8. + 12. * row.depth as f32))
                                .py(px(2.))
                                .bg(rgb(if row.current { p.border } else { p.surface }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                                        this.log.event("menu", "outline right-click");
                                        this.open_menu = None;
                                        this.context_menu = Some(ContextMenuState {
                                            x: ev.position.x.into(),
                                            y: ev.position.y.into(),
                                            target: ContextTarget {
                                                path: note_path.clone(),
                                                heading: heading.clone(),
                                                offset,
                                                row: fold_path.clone(),
                                            },
                                        });
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .id(("outline-chevron", i))
                                        .role(Role::Button)
                                        .aria_label(chevron_label)
                                        .aria_expanded(!row.collapsed)
                                        .w(px(16.))
                                        .cursor_pointer()
                                        .text_color(rgb(p.muted))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _window, cx| {
                                                this.log.event(
                                                    "click",
                                                    &format!("outline fold {path:?}"),
                                                );
                                                toggle_collapsed(&mut this.collapsed, &path);
                                                cx.notify();
                                            },
                                        ))
                                        .child(marker),
                                )
                                .child(
                                    div()
                                        .id(("outline-text", i))
                                        .role(Role::Button)
                                        .aria_label(row.text.clone())
                                        .cursor_pointer()
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.log.event(
                                                    "click",
                                                    &format!("outline jump to {offset}"),
                                                );
                                                this.jump_to(offset, window, cx);
                                            },
                                        ))
                                        .child(row.text),
                                )
                                .into_any_element()
                        })
                        .collect()
                })
        });

        let view = self.tab().view;
        let graph_open = view == TabView::Graph;
        let graph_button = div().mr(px(8.)).child(kit_header_button(
            "graph-button",
            self.msg("action.graph"),
            graph_open,
            false,
            KitHeaderStyle {
                palette: p,
                radius: self.metrics.radius,
            },
            cx,
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.log.event("click", "graph button");
                if this.tab().view == TabView::Graph {
                    this.close_graph_tab(window, cx);
                } else {
                    this.open_graph(window, cx);
                }
            }),
        ));
        // Every view is a tab: the tab strip stays visible and the centre shows the active tab's content
        // (owner order 2026-11-23, /workspace/UNFINISHED_WORK.md A1).
        let page: AnyElement = match view {
            TabView::Pdf => self.pdf_pane(window, cx),
            TabView::Graph => self.graph_pane(cx),
            TabView::Settings => self.settings_pane(window, cx),
            TabView::History => self.history_pane(cx),
            TabView::Trash => self.trash_pane(cx),
            TabView::Attachment => self.attachment_pane(cx),
            TabView::Backlinks | TabView::Tags | TabView::Tasks | TabView::Bases => {
                self.panel_pane(view, cx)
            }
            TabView::Templates => self.templates_pane(cx),
            TabView::Properties => self.properties_pane(cx),
            TabView::Canvas => self.canvas_pane(cx),
            TabView::ImageEditor => self.image_editor_pane(cx),
            TabView::Ocr => self.ocr_pane(cx),
            TabView::CrossVault => self.foreign_note_pane(cx),
            TabView::MermaidEditor | TabView::Excalidraw | TabView::Drawio => {
                self.diagram_pane(window, cx)
            }
            TabView::Note => center.into_any_element(),
        };
        let focused = {
            let d = div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(tab_bar)
                .children(self.conflict_bar(cx))
                .children(self.rename_bar())
                .child(page);
            // A graph list row can be wider than the pane; without a real minimum the centre column
            // grows past the window and the header controls slide off the right edge. Only the graph
            // gets this, so every other pane keeps the geometry its measured clicks were taken on.
            if view == TabView::Graph {
                d.min_w(px(0.))
            } else {
                d
            }
            .into_any_element()
        };
        let middle = self.note_columns(window, focused, cx);
        let root = div()
            .key_context("Root")
            .track_focus(&self.focus)
            // D234: the window acknowledges every press it receives, so the real-window harness can
            // wait for the input to arrive instead of guessing and repeating a click that was only
            // late (a repeat toggles a menu shut). Coordinates identify a double delivery.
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
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // D220: the wait from this key to the frame that shows it goes into the pacing record.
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
                if k.key.as_str() == "escape"
                    && (this.context_menu.is_some()
                        || this.open_menu.is_some()
                        || this.pdf_tool_menu.is_some())
                {
                    this.context_menu = None;
                    this.open_menu = None;
                    this.pdf_tool_menu = None;
                    cx.notify();
                    return;
                }
                // The rename bar takes the keys while it is open.
                if this.rename.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.step_rename(cx),
                        "escape" => this.cancel_rename(cx),
                        "backspace" => {
                            if let Some(state) = this.rename.as_mut() {
                                state.text.pop();
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(state), Some(text)) =
                                (this.rename.as_mut(), k.key_char.as_ref())
                            {
                                state.text.extend(text.chars().filter(|c| !c.is_control()));
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
                // A locked PDF takes the keys for its password field (REQ-PDF-1). The keys are not logged.
                if this.pdf_is_locked() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.retry_pdf_password(cx),
                        "backspace" => {
                            if let Some(pane) = this.pdf.as_mut() {
                                pane.password.pop();
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(pane), Some(text)) =
                                (this.pdf.as_mut(), k.key_char.as_ref())
                            {
                                pane.password
                                    .extend(text.chars().filter(|c| !c.is_control()));
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
                if this.graph.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "right" | "down" => this.graph_step(1, cx),
                        "left" | "up" => this.graph_step(-1, cx),
                        "escape" => {
                            if let Some(g) = this.graph.as_mut() {
                                g.focus = None;
                            }
                            cx.notify();
                        }
                        "enter" => {
                            let focus = this.graph.as_ref().and_then(|g| g.focus.clone());
                            if let Some(id) = focus {
                                this.open_graph_node(&id, window, cx);
                            }
                        }
                        _ => {}
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _window, cx| {
                this.log.event("action", "SaveNote");
                // A clean note is not written again: the same bytes would only touch its modification time (REQ-ED-3).
                if this.is_dirty() {
                    this.save(cx);
                } else {
                    this.log
                        .event("save", "nothing to save: the note has no changes");
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.split_active(SplitDirection::Horizontal, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.split_active(SplitDirection::Vertical, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchPane, window, cx| this.switch_pane(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSplit, window, cx| this.close_split(window, cx)))
            .on_action(
                cx.listener(|this, _: &NewWindow, _window, cx| this.open_new_window(None, cx)),
            )
            .on_action(cx.listener(|this, _: &RenameNote, _window, cx| this.begin_rename(cx)))
            .on_action(cx.listener(|this, _: &OpenVaultHere, window, cx| {
                this.choose_vault(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenVaultNewWindow, window, cx| {
                this.choose_vault(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewVault, window, cx| this.create_vault(window, cx)))
            .on_action(cx.listener(|this, _: &CloseVault, window, cx| this.close_vault(window, cx)))
            .on_action(cx.listener(|this, _: &MoveTabToNewWindow, window, cx| {
                this.move_active_tab_to_new_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveTabToNextWindow, window, cx| {
                this.move_active_tab_to_next_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                this.reopen_closed_tab(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(id) = this.tabs.active().map(|t| t.id) {
                    this.close_tab(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CycleEditorMode, _window, cx| {
                this.cycle_editor_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &FindInPdf, window, cx| {
                this.pdf_toggle_find(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyPdfSelection, _window, cx| {
                this.copy_pdf_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &PrintNote, window, cx| {
                this.print_note(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| {
                this.open_overlay(OverlayKind::Search, window, cx);
            }))
            .on_action(cx.listener(|this, _: &QuickSwitch, window, cx| {
                this.open_overlay(OverlayKind::Switch, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.open_overlay(OverlayKind::Palette, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFormatting, _window, cx| {
                this.formatting_open = !this.formatting_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSlashMenu, window, cx| {
                this.open_overlay(OverlayKind::Slash, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenHistory, window, cx| {
                this.open_history_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &TrashNote, _, cx| {
                this.trash_active_note(cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTrash, window, cx| {
                this.open_trash_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenBacklinks, window, cx| {
                this.open_panel_tab(TabView::Backlinks, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTags, window, cx| {
                this.open_panel_tab(TabView::Tags, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCanvas, window, cx| {
                this.open_canvas_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenBases, window, cx| {
                this.open_panel_tab(TabView::Bases, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTasks, window, cx| {
                this.open_panel_tab(TabView::Tasks, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTemplates, window, cx| {
                this.open_templates_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenDailyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Daily);
            }))
            .on_action(cx.listener(|this, _: &OpenWeeklyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Weekly);
            }))
            .on_action(cx.listener(|this, _: &OpenMonthlyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Monthly);
            }))
            .on_action(cx.listener(|this, _: &OpenProperties, window, cx| {
                this.open_properties_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenMermaidEditor, window, cx| {
                this.open_diagram_tab(DiagramDoc::Mermaid, String::new(), None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenExcalidraw, window, cx| {
                this.open_diagram_tab(
                    DiagramDoc::Excalidraw,
                    example_excalidraw_scene(this.palette),
                    None,
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &OpenDrawio, window, cx| {
                this.open_diagram_tab(
                    DiagramDoc::Drawio,
                    EXAMPLE_DRAWIO.to_string(),
                    None,
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &CalloutCollapsed, _window, cx| {
                this.set_callout_default(true, cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutOpen, _window, cx| {
                this.set_callout_default(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowLocalGraph, window, cx| {
                this.log.event("action", "ShowLocalGraph");
                this.run_graph_command(window, cx);
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(self.menu_bar(cx))
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(rgb(p.accent))
                                    .child(self.msg("brand.mark")),
                            )
                            .child(div().text_color(rgb(p.muted)).child(self.msg("brand.name")))
                            .child(div().child(title)),
                    )
                    .child(kit_header_button(
                        "appearance-button",
                        self.msg("action.appearance"),
                        self.appearance_open,
                        false,
                        KitHeaderStyle {
                            palette: p,
                            radius: self.metrics.radius,
                        },
                        cx,
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.log.event("click", "appearance button");
                            this.appearance_open = !this.appearance_open;
                            cx.notify();
                        }),
                    ))
                    .child(graph_button)
                    .child(kit_header_button(
                        "save-button",
                        self.msg("action.save"),
                        false,
                        true,
                        KitHeaderStyle {
                            palette: p,
                            radius: self.metrics.radius,
                        },
                        cx,
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.log.event("click", "save button");
                            this.save(cx);
                        }),
                    )),
            )
            .children(self.appearance_bar(cx))
            .children(self.overlay_bar(cx))
            .children(self.formatting_bar(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(sidebar)
                    .child(middle)
                    .children(outline_panel),
            )
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .text_color(rgb(p.muted))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .bg(rgb(p.success))
                            .flex_none(),
                    )
                    .child(div().flex_1().child(self.status_line()))
                    .child(match self.surface_label() {
                        Some(label) => label,
                        None => format!("Ln {line_no}, Col {col_no} · {} bytes", note_len),
                    }),
            )
            // Last, so they paint above the panes (A2 menus, A3 context menu).
            .children(self.menu_dropdown(cx))
            .children(self.context_menu_overlay(window, cx))
            .children(self.pdf_tool_dropdown(cx));
        let build = frame_started.elapsed();
        let info = self.perf.end(frame, build, input_wait);
        self.record_frame(info, frame_started, note_len);
        if self
            .stress_until
            .is_some_and(|until| Instant::now() < until)
        {
            // Ask the platform for the next frame and repaint: a diagnostic run paints back to back
            // so the pacing summary reports the compositor's real present rate (D220).
            cx.notify();
            window.request_animation_frame();
        }
        root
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

/// Open a window on the process's workspace and remember its handle (REQ-WIN-4). The saved geometry is used when
/// the window has one (REQ-WIN-6); the platform may place it differently.
fn open_root_window(
    cx: &mut App,
    options: LaunchOptions,
    shared: Shared,
    log: Arc<AppLog>,
    windows: &WindowRegistry,
) {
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
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            ..Default::default()
        },
        move |window, cx| {
            let root = cx.new(|cx| RootView::new(options, shared, log, window, cx));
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
        }
        Err(e) => eprintln!("regolith: a window did not open: {e}"),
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
    let outcome = ws.borrow_mut().handle_launch(request);
    match outcome {
        Ok(o) if o.focused_existing => {
            let handle = windows.borrow().get(&o.window).copied();
            if let Some(handle) = handle {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        }
        Ok(o) => {
            let mut options = options.clone();
            if let Some(vault) = &request.vault {
                options.vault_root = vault.clone();
            }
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
            open_root_window(cx, options, shared, log.clone(), windows);
        }
        Err(e) => log.event(
            "error",
            &format!("a second launch could not be handled: {e:?}"),
        ),
    }
}

/// Open the window and run until it closes.
pub fn run_window(options: LaunchOptions, instance: Option<Box<dyn PrimaryInstance>>) {
    let options = match regolith_markdown_vault_core::validate_vault_root(&options.vault_root) {
        Ok(vault_root) => LaunchOptions {
            vault_root,
            ..options
        },
        Err(error) => {
            eprintln!("regolith: refusing a non-local vault root ({error})");
            return;
        }
    };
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
            // order: the editor's keys are registered *after* these below (D139).
            cx.bind_keys([
                KeyBinding::new("ctrl-f", FindInPdf, None),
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
                KeyBinding::new("ctrl-alt-h", OpenHistory, None),
                KeyBinding::new("ctrl-alt-delete", TrashNote, None),
                KeyBinding::new("ctrl-alt-r", OpenTrash, None),
                KeyBinding::new("cmd-alt-i", OpenSlashMenu, None),
            ]);
            cx.bind_keys([
                KeyBinding::new("ctrl-t", NewTab, None),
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
                KeyBinding::new("ctrl-alt-shift-b", OpenBases, None),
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
                KeyBinding::new("cmd-alt-g", ShowLocalGraph, None),
            ]);
            // Register the editor's keys last (D139): GPUI gives contextless bindings the depth of the whole context
            // stack, so a later global `ctrl-c` would otherwise beat the editor's context-scoped Copy in a note.
            // The PDF binding still wins when the editor is not focused.
            regolith_markdown_editor_engine::bind_keys(cx);
            // One workspace for the process; every window is a view onto a vault session in it (REQ-WIN-1, D99).
            let state_dir = crate::applog::user_settings_path()
                .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                .unwrap_or_else(|| options.vault_root.join(".regolith"));
            let workspace = new_workspace(WorkspaceOptions {
                state_dir,
                clock: Arc::new(SystemClock),
                device: crate::applog::device_name(),
            });
            let ws: SharedWorkspace = match workspace {
                Ok(w) => Rc::new(RefCell::new(w)),
                Err(e) => {
                    eprintln!("regolith: the workspace did not start: {e:?}");
                    return;
                }
            };
            let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
            let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
            let opened = ws
                .borrow_mut()
                .open_vault(&options.vault_root, &SessionOptions::default());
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
            let mut saved = saved.into_iter();
            let first = Shared {
                ws: ws.clone(),
                opened,
                restore: saved.next(),
                layouts: layouts.clone(),
                windows: windows.clone(),
            };
            open_root_window(cx, options.clone(), first, log.clone(), &windows);
            if let Some(session) = session {
                for layout in saved {
                    let Ok(window) = ws.borrow_mut().new_window(session) else {
                        continue;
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
                    open_root_window(cx, options.clone(), shared, log.clone(), &windows);
                }
            }
            // A second launch hands its request to this process (REQ-WIN-4): a new window, or the window that already
            // shows the vault is brought forward.
            if let Some(mut instance) = instance {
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
                        let requests = instance.poll_requests();
                        let any_window = cx.update(|app| {
                            for request in &requests {
                                handle_launch_request(
                                    app, request, &ws, &windows, &layouts, &options, &log,
                                );
                            }
                            !app.windows().is_empty()
                        });
                        if !any_window {
                            break;
                        }
                    }
                })
                .detach();
            }
            cx.activate(true);
        });
}

/// One page of the vault as the window drew it: the PNG written, and how many different colours the frame held. A frame
/// with one colour did not draw.
#[cfg(feature = "screenshots")]
#[derive(Debug)]
pub struct PageShot {
    /// The PNG file written.
    pub path: std::path::PathBuf,
    /// The number of different colours in the frame.
    pub colours: usize,
    /// The blocks and `[TOC]` cards the page has.
    pub cards: usize,
    /// How many of them had their output when the frame was drawn.
    pub cards_ready: usize,
    /// The cards the last frame asked for, as `kind@width`, sorted.
    pub card_list: Vec<String>,
    /// The mean brightness of the frame, 0 (black) to 255 (white): a dark window is far below a light one.
    pub average_luma: u8,
}

/// Every note of the vault, as vault-relative paths with `/` separators. Hidden folders (such as `.regolith`) are skipped.
#[cfg(feature = "screenshots")]
fn collect_notes(
    root: &std::path::Path,
    dir: &std::path::Path,
    found: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_notes(root, &path, found)?;
        } else if path.extension().is_some_and(|e| e == "md")
            && let Ok(rel) = path.strip_prefix(root)
        {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
    Ok(())
}

/// Open each note of the vault in a headless window, draw it and write the frame as a PNG into `out_dir`, one file
/// per note (the `/` in its path becomes `__`). No display is needed: the frames are drawn offscreen by the headless
/// renderer. The state folder is a temporary one, so the user's settings and session files are not touched.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
) -> Result<Vec<PageShot>, String> {
    capture_vault_pages_with(vault_root, out_dir, &[])
}

/// [`capture_vault_pages`] of only the notes named in `only` (their paths in the vault, such as
/// `blocks/Queries.md`) unless it is empty. D213 makes every frame dark, written as
/// `<note>.dark.png`.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages_with(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, only, 1280., 720., true, false)
}

/// The note pages at an explicit window size, for the 1920x1080 review (item 9).
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages_at(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
    width: f32,
    height: f32,
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, only, width, height, true, false)
}

/// Every window surface that is not a note page: editor, Settings, the Graph, History, Trash,
/// Templates, Properties, Canvas, an attachment, Backlinks, a PDF, an open menu, the command
/// palette and the Mermaid editor. Drawn without input, so a surface can be reviewed at a size the
/// XTEST coordinates cannot reach.
#[cfg(feature = "screenshots")]
pub fn capture_surfaces_at(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    width: f32,
    height: f32,
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, &[], width, height, false, true)
}

#[cfg(feature = "screenshots")]
fn capture_inner(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
    width: f32,
    height: f32,
    pages: bool,
    surfaces: bool,
) -> Result<Vec<PageShot>, String> {
    let vault_root = regolith_markdown_vault_core::validate_vault_root(vault_root)
        .map_err(|e| format!("cannot use the vault root: {e}"))?;
    let mut notes = Vec::new();
    if pages {
        collect_notes(&vault_root, &vault_root, &mut notes)
            .map_err(|e| format!("cannot list the vault: {e}"))?;
        notes.sort();
        if !only.is_empty() {
            notes.retain(|n| only.contains(&n.as_str()));
            if notes.len() != only.len() {
                return Err(format!(
                    "not every note of {only:?} is in the vault: found {notes:?}"
                ));
            }
        }
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create {}: {e}", out_dir.display()))?;

    let scratch = std::env::temp_dir().join(format!("regolith-screenshots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
    let log = Arc::new(AppLog::open(&scratch).map_err(|e| format!("cannot open the log: {e}"))?);
    let options = LaunchOptions {
        log_dir: Some(scratch.clone()),
        vault_root: vault_root.clone(),
        // D213: captures are always dark; the launch flag has no other appearance to choose.
        dark: true,
        force_dark: true,
        // The developer's saved theme file must not decide what a capture looks like (D137).
        theme_override: Some(ThemeMode::Dark),
    };
    let workspace = new_workspace(WorkspaceOptions {
        state_dir: scratch.join("state"),
        clock: Arc::new(SystemClock),
        device: "screenshots".to_string(),
    })
    .map_err(|e| format!("the workspace did not start: {e:?}"))?;
    let ws: SharedWorkspace = Rc::new(RefCell::new(workspace));
    let opened = ws
        .borrow_mut()
        .open_vault(&vault_root, &SessionOptions::default());
    let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
    let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
    let shared = Shared {
        ws: ws.clone(),
        opened,
        restore: None,
        layouts: layouts.clone(),
        windows: windows.clone(),
    };

    let mut headless = gpui::HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let root_window = headless
        .update(move |cx| {
            // D232: the window's Settings group and header are GPUI Kit components now, so the
            // headless capture must initialise the same layers the application does before a
            // window opens (D161); `RootView::new` then maps Regolith's palette into the kit theme.
            gpui_kit::init(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(width), px(height)),
                    })),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| RootView::new(options, shared, log, window, cx)),
            )
        })
        .map_err(|e| format!("the window did not open: {e:#}"))?;
    let handle: gpui::AnyWindowHandle = root_window.into();

    // One frame. `update_window`, not `WindowHandle::update`: the latter leases the root view for the whole closure,
    // and drawing renders that same view, which panics ("cannot update RootView while it is already being updated").
    // `update_window` hands over the window without leasing the root.
    let draw = |headless: &mut gpui::HeadlessAppContext| -> Result<regolith_markdown_media::Raster, String> {
        let image = headless
            .update(|cx| {
                cx.update_window(handle, |_root_view, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })
            })
            .map_err(|e| format!("cannot draw: {e:#}"))?
            .map_err(|e| format!("cannot draw: {e:#}"))?;
        Ok(regolith_markdown_media::Raster {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    };
    // What the running window does every 50 ms: make the views of new blocks and move finished drawings into them.
    // Returns the drawings still going and the cards the last frame asked for.
    struct Tally {
        pending: usize,
        cards: usize,
        ready: usize,
        list: Vec<String>,
    }
    let tick = |headless: &mut gpui::HeadlessAppContext| -> Result<Tally, String> {
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| {
                    root.tick_blocks(cx);
                    let views = root.blocks.borrow();
                    let (cards, ready) = views.card_counts();
                    Tally {
                        pending: views.pending(),
                        cards,
                        ready,
                        list: views.card_list(),
                    }
                })
            })
            .map_err(|e| format!("cannot update the blocks: {e:#}"))
    };

    let mut shots = Vec::new();
    for note in &notes {
        let vault_path = VaultPath::new(note).map_err(|e| format!("cannot use {note}: {e:?}"))?;
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| root.open_note(&vault_path, cx))
            })
            .map_err(|e| format!("cannot open {note}: {e:#}"))?;
        // The first frame is the one the editor asks for the page's blocks in.
        let mut raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
        let mut tally = tick(&mut headless)?;
        if tally.cards > 0 {
            // The blocks are drawn on worker threads, and gpui decodes their pictures on its executor. Wait for the
            // first (a block that takes too long reports its error at the drawing timeout), then draw twice with the
            // executor run in between: the first frame asks for the pictures, the second shows them. A frame may ask
            // for a block the earlier ones did not (another width), so go round again until nothing is pending.
            for _round in 0..3 {
                let mut waited = 0;
                while tally.pending > 0 && waited < 200 {
                    std::thread::sleep(Duration::from_millis(25));
                    waited += 1;
                    tally = tick(&mut headless)?;
                }
                headless.run_until_parked();
                draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                headless.run_until_parked();
                raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                tally = tick(&mut headless)?;
                if tally.pending == 0 && tally.ready == tally.cards {
                    break;
                }
            }
        }
        let colours = raster
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len();
        let suffix = ".dark";
        let path = out_dir.join(format!("{}{suffix}.png", note.replace('/', "__")));
        let average_luma = {
            let pixels = raster.rgba.as_chunks::<4>().0;
            let count = pixels.len().max(1) as u64;
            let sum: u64 = pixels
                .iter()
                .map(|p| (u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])) / 3)
                .sum();
            (sum / count) as u8
        };
        let png = regolith_markdown_media::encode_png(&raster);
        std::fs::write(&path, png).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        shots.push(PageShot {
            path,
            colours,
            cards: tally.cards,
            cards_ready: tally.ready,
            card_list: tally.list,
            average_luma,
        });
    }
    if surfaces {
        let open_note = |headless: &mut gpui::HeadlessAppContext,
                         note: &str|
         -> Result<(), String> {
            let path = VaultPath::new(note).map_err(|e| format!("cannot use {note}: {e:?}"))?;
            headless
                .update(|cx| root_window.update(cx, |root, _window, cx| root.open_note(&path, cx)))
                .map_err(|e| format!("cannot open {note}: {e:#}"))
        };
        let mut write_surface =
            |name: &str, raster: regolith_markdown_media::Raster| -> Result<(), String> {
                let colours = raster
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len();
                let pixels = raster.rgba.as_chunks::<4>().0;
                let count = pixels.len().max(1) as u64;
                let sum: u64 = pixels
                    .iter()
                    .map(|p| (u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])) / 3)
                    .sum();
                let average_luma = (sum / count) as u8;
                let path = out_dir.join(format!("surface-{name}.dark.png"));
                let png = regolith_markdown_media::encode_png(&raster);
                std::fs::write(&path, png)
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                shots.push(PageShot {
                    path,
                    colours,
                    cards: 0,
                    cards_ready: 0,
                    card_list: Vec::new(),
                    average_luma,
                });
                Ok(())
            };
        for surface in [
            "editor",
            "settings",
            "graph",
            "history",
            "trash",
            "templates",
            "properties",
            "canvas",
            "attachment",
            "backlinks",
            "pdf",
            "menu",
            "palette",
            "diagram",
        ] {
            // Each surface is shown alone: close the previous surface's menu, context menu,
            // PDF dropdown and text box first.
            headless
                .update(|cx| {
                    root_window.update(cx, |root, _window, cx| {
                        root.open_menu = None;
                        root.pdf_tool_menu = None;
                        root.context_menu = None;
                        root.close_overlay(cx);
                    })
                })
                .map_err(|e| format!("cannot reset the window: {e:#}"))?;
            let result = match surface {
                "editor" => open_note(&mut headless, "Welcome.md"),
                "settings" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_settings_tab(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open settings: {e:#}")),
                "graph" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_graph(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open the graph: {e:#}"))
                }),
                "history" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_history_tab(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open history: {e:#}"))
                }),
                "trash" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_trash_tab(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open trash: {e:#}")),
                "templates" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_templates_tab(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open templates: {e:#}"))
                }),
                "properties" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_properties_tab(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open properties: {e:#}"))
                }),
                "canvas" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_canvas_tab(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open the canvas: {e:#}")),
                "attachment" => {
                    let path = VaultPath::new("attachments/diagram.svg")
                        .map_err(|e| format!("cannot use the attachment: {e:?}"))?;
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_attachment(&path, window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open the attachment: {e:#}"))
                }
                "backlinks" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_panel_tab(TabView::Backlinks, window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open backlinks: {e:#}"))
                }),
                "pdf" => {
                    let path = VaultPath::new("attachments/sample.pdf")
                        .map_err(|e| format!("cannot use the sample PDF: {e:?}"))?;
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, _window, cx| root.open_pdf(&path, cx))
                        })
                        .map_err(|e| format!("cannot open the sample PDF: {e:#}"))
                }
                "menu" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, _window, cx| {
                            root.open_menu = Some(MenuId::View);
                            cx.notify();
                        })
                    })
                    .map_err(|e| format!("cannot open the menu: {e:#}")),
                "palette" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_overlay(OverlayKind::Palette, window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open the palette: {e:#}")),
                "diagram" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_diagram_tab(
                                DiagramDoc::Mermaid,
                                "graph TD\n  A[Start] --> B[Finish]\n".to_string(),
                                None,
                                window,
                                cx,
                            );
                        })
                    })
                    .map_err(|e| format!("cannot open the diagram: {e:#}")),
                other => Err(format!("unknown surface {other}")),
            };
            result?;
            // Each surface gets the tab strip a user would have: only the surface itself. Without
            // this the captures accumulate one tab per surface, the tab strip outgrows the window and
            // pushes the centred content off-centre (caught in the 1920x1080 review).
            headless
                .update(|cx| {
                    root_window.update(cx, |root, window, cx| {
                        let keep = root.tabs.active().map(|tab| tab.id);
                        let extra: Vec<TabId> = root
                            .tabs
                            .tabs()
                            .iter()
                            .map(|tab| tab.id)
                            .filter(|id| Some(*id) != keep)
                            .collect();
                        for id in extra {
                            root.close_tab(id, window, cx);
                        }
                    })
                })
                .map_err(|e| format!("cannot trim the tab strip: {e:#}"))?;
            headless.run_until_parked();
            let raster = draw(&mut headless)?;
            write_surface(surface, raster)?;
        }
        drop(write_surface);
    }
    Ok(shots)
}

#[cfg(test)]
mod vault_management_tests {
    use super::*;

    #[test]
    fn req_win_23_new_vault_creates_state_and_a_starter_note_without_overwriting() {
        let dir = std::env::temp_dir().join(format!(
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
        let dir = std::env::temp_dir().join(format!(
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
}

#[cfg(test)]
mod command_registry_tests {
    use super::*;

    /// Item 12: every menu row is a registered command and its handler is in the shared table.
    #[test]
    fn every_menu_row_is_a_registered_command() {
        let (registry, _) = graph_registry();
        let ids: Vec<&str> = registry.commands().iter().map(|s| s.id.as_str()).collect();
        for (_, _, rows) in RootView::menu_definitions() {
            for (id, _) in rows {
                assert!(
                    ids.contains(id),
                    "menu row {id} is not in the command registry"
                );
                assert!(
                    RootView::menu_action(id).is_some(),
                    "menu row {id} has no action in the shared table"
                );
            }
        }
        // The palette's own entries are still there beside the menu rows.
        assert!(ids.contains(&"view.command_palette"));
        assert!(ids.contains(&"format.bold"));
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
