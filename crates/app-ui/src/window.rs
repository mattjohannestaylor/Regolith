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

#[cfg(feature = "screenshots")]
mod capture;
mod diagram;
mod graph;
mod history;
mod media;
mod menus;
mod panels;
mod settings;
mod templates;
#[cfg(feature = "screenshots")]
pub use capture::{
    PageShot, capture_surfaces_at, capture_vault_pages, capture_vault_pages_at,
    capture_vault_pages_with,
};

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
