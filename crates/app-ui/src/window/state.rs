//! The window's state types and its small pure helpers.
//!
//! They are here rather than in `window.rs` so the frame file holds the view behaviour and this file
//! holds what that behaviour operates on. `window.rs` re-exports the two names that other modules
//! import (`LaunchOptions`, `accessible_role`).

use super::*;

use regolith_markdown_diagram_view::canvas::{
    CanvasDoc, CanvasEdge, CanvasNode, CanvasRect, NodeFrame, TextNode,
};

/// A starter scene so the Excalidraw tab has something to draw before the user opens a file (D161, D165).
/// A starter scene built with the real editor's own model and serializer (D161). A hand-written
/// minimal JSON object is rejected by the crate's strict `.excalidraw` reader, so the example is
/// produced from the same types the editor loads.
pub(super) fn example_excalidraw_scene(p: Palette) -> String {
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
pub(super) const EXAMPLE_DRAWIO: &str = r#"<?xml version="1.0" encoding="UTF-8"?><mxfile host="app.diagrams.net"><diagram name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Start" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" height="60" as="geometry"/></mxCell><mxCell id="3" value="Finish" vertex="1" parent="1"><mxGeometry x="280" y="60" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

/// A menu action. Non-capturing functions so the menu table can be shared by the bar and its dropdown.
pub(super) type MenuAction = fn(&mut RootView, &mut Window, &mut Context<RootView>);
/// One menu row: its catalog id and its action.
pub(super) type MenuRow = (&'static str, MenuAction);
/// One top-level menu: an id, a label from the catalog, and its rows.
pub(super) type MenuDef = (MenuId, &'static str, &'static [MenuRow]);
/// One submenu (MENU-3): the id of the row that opens it, and its rows. The parent's label lives
/// once, on its row in `menu_definitions`, so the two cannot disagree.
pub(super) type SubmenuDef = (&'static str, &'static [MenuRow]);

/// The height of the tab bar, and how far past it (or past the window's edge) a dragged tab must go to leave the
/// window (REQ-WIN-5).
pub(super) const TAB_BAR_PX: f32 = 36.0;
pub(super) const TEAR_OFF_PX: f32 = 100.0;
/// The width of a collapsed side pane's rail (D277): one 28 px row holding its reopen button.
pub(super) const PANEL_RAIL_PX: f32 = 28.0;
/// The hit area of a side pane's resize handle (D277), the same 6 px the split divider uses around its 1 px line.
pub(super) const PANEL_HANDLE_PX: f32 = 6.0;
pub(super) const SPLIT_CHROME_PX: f32 = 120.0;

/// What the window needs to start.
#[derive(Clone)]
pub struct LaunchOptions {
    /// Where this run's log goes; `None` means [`default_log_dir`].
    pub log_dir: Option<PathBuf>,
    /// The folder that is the vault, or `None` for the vault picker (D250).
    pub vault_root: Option<PathBuf>,
    /// A note to make the active tab once the vault is open (D250): an absolute path, normally inside
    /// the vault. A note outside the vault is logged as an error and ignored.
    pub open_note: Option<PathBuf>,
    /// Further notes a multi-file launch named, in argument order (D279): each opens in its own tab
    /// after `open_note`, so `%F` gives one tab per file.
    pub open_notes: Vec<PathBuf>,
    /// Kept for the launch flags: D213 makes every run dark, so this is always true in practice.
    pub dark: bool,
    /// `--dark` was given on the command line: accepted as a no-op now that D213 makes the app dark only.
    pub force_dark: bool,
    /// A fixed appearance for a capture: ignore the user's saved theme file so a screenshot is the
    /// same on every machine. `None` for the real window.
    pub theme_override: Option<ThemeMode>,
}

/// The vault picker (D251): shown while the window has no vault, or over a vault after Switch vault.
#[derive(Clone, Debug, Default)]
pub(super) struct PickerState {
    /// The selected recent row.
    pub(super) selected: usize,
    /// Switch mode: the name of the vault the window still shows, restored by Back. `None` when the
    /// window has no vault.
    pub(super) back_to: Option<String>,
}

/// Which dated note the Note menu or a key opens (D151, item 11).
#[derive(Clone, Copy)]
pub(super) enum DatedNote {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) background: u32,
    pub(super) surface: u32,
    pub(super) text: u32,
    pub(super) muted: u32,
    pub(super) accent: u32,
    pub(super) border: u32,
    pub(super) link: u32,
    pub(super) error: u32,
    /// A deep red made from the accent, for filled primary buttons (D213). Text on it is `on_accent`.
    pub(super) accent_fill: u32,
    /// The text colour that reads on `accent_fill`: cream on the crimson, near-black on a light accent.
    pub(super) on_accent: u32,
    /// Text selection and selected-row fill.
    pub(super) selection: u32,
    /// Yes/confirmed. Green is reserved for this and for nothing else.
    pub(super) success: u32,
    /// Caution. Amber is reserved for this.
    pub(super) warning: u32,
    /// Information. Blue is reserved for this.
    pub(super) info: u32,
    /// The focus ring: cream, so it is never confused with the red accent.
    pub(super) focus: u32,
    /// D254: decorative lines — panel dividers, separators, list dividers, inactive tab outlines.
    pub(super) border_subtle: u32,
    /// D254: every control's outline (buttons, inputs, radios, checkboxes); 3:1 against the
    /// background (D213 audit).
    pub(super) border_strong: u32,
    /// D254: hover on rows, ghost buttons and menu rows.
    pub(super) hover_fill: u32,
    /// D254: the pressed state.
    #[allow(dead_code)] // read by the component set (Phase 4, D255)
    pub(super) pressed_fill: u32,
    /// D254: the one "on" fill of a toggle (a dark crimson wash).
    #[allow(dead_code)] // read by the component set (Phase 4, D255)
    pub(super) toggle_fill: u32,
}

/// D233: the theme's type, spacing, radius and motion, derived from the token file. One place draws
/// the window's decisions; `sync_kit_theme` maps the same values into GPUI Kit so its components and
/// the hand-built surfaces share one scale.
#[derive(Clone, Copy)]
pub(super) struct UiMetrics {
    pub(super) type_scale: [f32; 5],
    pub(super) spacing: [f32; 5],
    pub(super) radius: f32,
    pub(super) motion_ms: [u64; 3],
    /// SET-5: `appearance.text_scale`, 0.5–3.0. Multiplies type only.
    pub(super) text_scale: f32,
    /// SET-5: `appearance.ui_scale`, 0.5–3.0. Multiplies type, spacing, control heights and radius,
    /// so the interface grows as one piece; the fixed frame is not reached (see D275).
    pub(super) ui_scale: f32,
}

/// The one clamp both scale keys use (SET-5).
pub(super) fn clamp_scale(value: f32) -> f32 {
    value.clamp(0.5, 3.0)
}

impl UiMetrics {
    pub(super) fn from_theme(theme: &Theme) -> Self {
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
            text_scale: 1.0,
            ui_scale: 1.0,
        }
    }

    /// The theme metrics with the user's two scale factors applied (SET-5).
    pub(super) fn scaled(mut self, text: f32, ui: f32) -> Self {
        self.text_scale = clamp_scale(text);
        self.ui_scale = clamp_scale(ui);
        self
    }

    /// A font size from the theme's five-step type scale (0 is smallest), scaled by both factors.
    pub(super) fn text(&self, step: usize) -> Pixels {
        px(self.type_scale[step.min(4)] * self.text_scale * self.ui_scale)
    }

    /// A length from the theme's five-step spacing scale (0 is smallest), scaled by the UI factor.
    pub(super) fn space(&self, step: usize) -> Pixels {
        px(self.spacing[step.min(4)] * self.ui_scale)
    }

    /// The theme radius, scaled by the UI factor.
    pub(super) fn radius(&self) -> Pixels {
        px(self.radius * self.ui_scale)
    }
}

/// The label a formatting icon shows on hover (D192). Symbols live on the row; the full name is
/// only drawn by this tooltip, so the row stays compact. Its first frame records how long the wait
/// after the pointer arrived was, and its drop records how long after the pointer left it went away
/// (D220).
pub(super) struct FormatTooltip {
    pub(super) text: String,
    pub(super) palette: Palette,
    /// Which button this tooltip belongs to, as the hover trace names it.
    pub(super) id: String,
    pub(super) log: Arc<AppLog>,
    pub(super) hover: Rc<RefCell<HoverTrace>>,
    pub(super) logged_show: bool,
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

/// A 16-grid icon from `icons.rs` drawn at `size` in `colour`; its text stand-in when the icon is
/// glyph-only or unknown.
pub(super) fn icon_element(name: &str, colour: u32, size: f32) -> AnyElement {
    match crate::icons::icon_svg(name, colour) {
        Some(data) if !crate::icons::is_glyph_only(name) => svg()
            .data(data.as_bytes())
            .w(px(size))
            .h(px(size))
            .flex_none()
            // GPUI tints an svg with the text colour, not the stroke in its data.
            .text_color(rgb(colour))
            .into_any_element(),
        _ => div()
            .text_color(rgb(colour))
            .child(crate::icons::icon(name).map_or("", |i| i.glyph))
            .into_any_element(),
    }
}

/// A theme colour with an alpha byte: the GPUI `rgba` helper takes one packed hex value.
pub(super) fn alpha(hex: u32, a: u8) -> gpui::Rgba {
    gpui::rgba((hex << 8) | u32::from(a))
}

/// Mix `b` into `a`: `t = 0` is all `a`, `t = 1` is all `b`.
pub(super) fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((a >> shift) & 0xff) as f32;
        let b = ((b >> shift) & 0xff) as f32;
        (a + (b - a) * t).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// WCAG relative luminance of an `0xRRGGBB` colour.
pub(super) fn luma(hex: u32) -> f64 {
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
pub(super) fn contrast(a: u32, b: u32) -> f64 {
    let (la, lb) = (luma(a), luma(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub(super) fn token(theme: &Theme, name: &str) -> u32 {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b))
        .unwrap_or(0x80_80_80)
}

/// D209/A.3, D233: map Regolith's palette and metrics into GPUI Kit's semantic theme, so every kit
/// component draws in the application's colours, type, radius and motion instead of the library's
/// defaults. Only the tokens the app actually has are set; the rest keep the kit defaults.
pub(super) fn sync_kit_theme(cx: &mut App, theme_of_app: &Theme, p: Palette) {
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
        theme.radius = metrics.radius();
        theme.radius_lg = px(metrics.radius * 2.0 * metrics.ui_scale);
        theme.mono_font_size = metrics.text(1);
        theme.motion.duration_fast = Duration::from_millis(metrics.motion_ms[0]);
        theme.motion.duration_normal = Duration::from_millis(metrics.motion_ms[1]);
        theme.motion.duration_slow = Duration::from_millis(metrics.motion_ms[2]);
    });
}

pub(super) fn palette_of(theme: &Theme) -> Palette {
    let background = token(theme, "background");
    let text = token(theme, "text");
    let accent = token(theme, "accent");
    // D213/D233: filled actions use a deep tint of the brand, not the bright red at full strength.
    // The foreground is whichever of the theme's own text and background reads better on it, so a
    // custom accent cannot produce unreadable button text and no colour is written here.
    let accent_fill = mix(accent, background, 0.6);
    let surface = token(theme, "surface");
    let border = token(theme, "border");
    let on_accent = if contrast(text, accent_fill) >= contrast(background, accent_fill) {
        text
    } else {
        background
    };
    Palette {
        background,
        surface,
        text,
        muted: token(theme, "text-muted"),
        accent,
        border,
        link: token(theme, "link"),
        error: token(theme, "error"),
        accent_fill,
        on_accent,
        selection: token(theme, "selection"),
        success: token(theme, "ansi-2"),
        warning: token(theme, "ansi-3"),
        info: token(theme, "ansi-4"),
        focus: token(theme, "focus-ring"),
        // The subtle line was 1.5:1 against both grounds (mix 0.55), so dividers, tab outlines and
        // ghost-button outlines nearly vanished on the near-black ground. At 0.30 it is about
        // 2.3:1 on the background and 2.2:1 on the surface: a clear line that stays visibly below
        // the strong control outline (3.0:1 or better, checked by the D254 test).
        border_subtle: mix(border, background, 0.30),
        border_strong: border,
        // Hover was 1.11:1 against the surface it sits on and the toggle-on wash 1.11:1, so both
        // states were hard to tell from rest; these keep the same ordering at a readable step.
        hover_fill: mix(surface, text, 0.12),
        pressed_fill: mix(surface, text, 0.18),
        toggle_fill: mix(accent, background, 0.70),
    }
}

/// The brand mark's size on the vault picker: a logo, not text in the type hierarchy.
pub(super) fn logo_size() -> Pixels {
    px(32.)
}

/// A theme colour at an opacity, for a scrim or a wash (D254).
pub(super) fn with_alpha(c: u32, a: f32) -> gpui::Hsla {
    let mut colour: gpui::Hsla = rgb(c).into();
    colour.a = a.clamp(0.0, 1.0);
    colour
}

/// The type roles of the chrome (D254). Every text size in the window comes from one of these, so
/// panel titles, section titles, rows and captions keep one hierarchy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TypeRole {
    /// Paths, secondary lines, hints, shortcut hints.
    Caption,
    /// Toolbar group labels (upper case, medium).
    #[allow(dead_code)] // the formatting toolbar moves to it in Phase 5 (D256)
    ToolbarLabel,
    /// Side-panel headers (upper case, semibold).
    PanelTitle,
    /// List rows, tree rows, menu rows, tabs, buttons.
    Row,
    /// Settings and dialog text.
    Body,
    /// Settings sections, the picker's "Recent vaults".
    SectionTitle,
    /// The picker title, surface titles.
    PageTitle,
    /// Note text.
    Editor,
}

impl TypeRole {
    /// The role's size from the theme's type scale; the note text keeps its own 16 px. SET-5 applies
    /// both scale factors here, so every `text_size` in the window follows them.
    pub(super) fn size(self, m: &UiMetrics) -> Pixels {
        let s = m.text_scale * m.ui_scale;
        match self {
            TypeRole::Caption | TypeRole::ToolbarLabel | TypeRole::PanelTitle => {
                px(m.type_scale[0] * s)
            }
            TypeRole::Row | TypeRole::Body => px(m.type_scale[1] * s),
            TypeRole::SectionTitle => px(m.type_scale[2] * s),
            TypeRole::PageTitle => px(m.type_scale[3] * s),
            TypeRole::Editor => px(16. * s),
        }
    }

    /// The role's weight. CommitMono ships only the 400 and 700 static cuts, and GPUI resolves
    /// `MEDIUM` to 400 (CSS-3 matching checks 400 first for 450–500), so the interface takes the
    /// bold cut (VIS-8). A true 500 needs a Medium face next to the four bundled ones.
    pub(super) fn weight(self) -> gpui::FontWeight {
        gpui::FontWeight::BOLD
    }
}

/// The themes the window can pick from. D213: the built-in is the one dark theme; a custom token file,
/// when present and valid, is placed first and wins.
pub(super) fn available_themes(custom: Option<&Theme>) -> Vec<Theme> {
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
pub(super) struct BlockCard {
    /// The card's stable id: its element id and its key in the accessibility tree (REQ-QRY-14).
    pub(super) id: SharedString,
    pub(super) state: CardState,
    /// The "refreshing" mark, from the message catalog (REQ-SET-4).
    pub(super) refreshing_label: String,
    /// The queue of clicks, performed by the window (REQ-QRY-10, REQ-TASK-6, REQ-TOC-1).
    pub(super) actions: Rc<RefCell<Vec<QueuedBlockAction>>>,
    /// The window's text color, `0xRRGGBB`: a card's text is drawn in it whatever the text style around it says.
    pub(super) ink: u32,
    /// Logs each queued row click, so a capture can show that a query row or task checkbox was reached (item 26).
    pub(super) log: std::sync::Arc<crate::applog::AppLog>,
    /// Wakes the window when a row is clicked, so the queued action is performed on the very next frame (item 26).
    pub(super) root: WeakEntity<RootView>,
    /// Whether row clicks queue actions. The shared card always has this on; the canvas-face
    /// twin has it on too since the face slice: the editor's presentation mode stops its
    /// block overlays occluding, so a press over a face block reaches the face wrapper
    /// capture handler, which lets block presses bubble to these row handlers (plain-text
    /// and link presses it consumes itself). Queued actions carry `from_face` (below).
    pub(super) interactive: bool,
    /// Whether this card is the twin a canvas face draws. Its queued actions are tagged
    /// `from_face` at perform time, so a face-origin `Jump` is refused on any surface.
    pub(super) from_face: bool,
}

/// Which kind of editor asked a block card for a drawing, recorded by its block provider at
/// request time so the tick can wake that editor (and only it) when the drawing or its height
/// lands. A face is named by its card's node id: only the drawn board's face can ask, so
/// resolving the label at tick time picks the face on screen even when two boards reuse the
/// same node id. Card ids stay deduped per kind/source/width (`BlockViews::request`): the
/// drawing and its height are the same for every host at one width, so hosts share the card
/// and only the wake-up is per host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BlockHost {
    /// A tab (note or loose) editor.
    Tab,
    /// The floating card editor.
    CardEditor,
    /// A canvas card face editor, by node id.
    Face(String),
}

/// Record that `host` asked for card `id`, once per host: a provider is called on every
/// layout, and the tick wakes each host once per batch, not per asking.
pub(super) fn record_block_host(
    hosts: &mut HashMap<String, Vec<BlockHost>>,
    id: &str,
    host: BlockHost,
) {
    let entry = hosts.entry(id.to_string()).or_default();
    if !entry.contains(&host) {
        entry.push(host);
    }
}

/// The arm of `perform_block_actions` a queued action belongs to, so the canvas-tab ruling
/// below can be decided (and tested) without session values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlockActionKind {
    /// Move the caret to a byte offset of the open note (a `[TOC]` row).
    Jump,
    /// Open a row's note, at its heading or task.
    Open,
    /// Toggle a task in its own note, by the verified edit.
    Toggle,
}

/// Which arm `action` is.
pub(super) fn block_action_kind(action: &CardAction) -> BlockActionKind {
    match action {
        CardAction::Jump(_) => BlockActionKind::Jump,
        CardAction::Open(_) => BlockActionKind::Open,
        CardAction::Toggle(_) => BlockActionKind::Toggle,
    }
}

/// Whether performing `kind` while a canvas tab is active is refused before it runs.
///
/// Only `Jump` is refused: it lands in the active tab's editor, which on a canvas tab is the
/// dormant note editor (invisible, and focusing it steals the keyboard). `Open` navigates to
/// the row's own note (its jump half re-checks that the note really opened, in
/// `open_target`), and `Toggle` edits the task's own note by path through the session; neither
/// touches the dormant editor.
pub(super) fn block_action_refused_on_canvas(kind: BlockActionKind, on_canvas_tab: bool) -> bool {
    on_canvas_tab && kind == BlockActionKind::Jump
}

/// Whether a face-origin action is refused at perform time, on any surface. Only `Jump`:
/// a card face has no document of its own to jump in ([TOC] is never even drawn in a face,
/// so this is the backstop, not the gate). `Open` and `Toggle` from a face proceed under
/// the same perform-time guards as from a note (the canvas-tab ruling above, and
/// `open_target`'s opened-note re-check): both act on the row's own note by path.
pub(super) fn face_block_action_refused(kind: BlockActionKind, from_face: bool) -> bool {
    from_face && kind == BlockActionKind::Jump
}

/// Whether a sidebar-outline jump is refused: on a canvas tab the outline is built from
/// the dormant tab editor's text, so jumping would focus and scroll an invisible editor —
/// the same defect class as the `block_action_refused_on_canvas` Jump arm.
pub(super) fn outline_jump_refused_on_canvas(on_canvas_tab: bool) -> bool {
    on_canvas_tab
}

/// Whether a face task-checkbox press may write the card text. In Reading mode it may not:
/// the ruling matches a read-only note editor, whose checkbox branch refuses the toggle —
/// a face press there is an ordinary card press instead. Links still follow in Reading
/// mode, again as in a read-only note.
pub(super) fn face_checkbox_may_write(reading_mode: bool) -> bool {
    !reading_mode
}

/// The source path a wiki/file link resolves from: the open note when there is one (note
/// semantics, unchanged), else the board's own `.canvas` path — resolution is vault-wide
/// by name either way, and the source only breaks ties by folder distance. `None` only
/// for an unsaved board with no note open, where the caller falls back to a vault-wide
/// name match. The first vault file is never used as a source: which file happened to
/// sort first must not decide where a card's link lands.
pub(super) fn link_resolution_base(
    open_path: Option<&VaultPath>,
    canvas_path: Option<&VaultPath>,
) -> Option<VaultPath> {
    open_path.or(canvas_path).cloned()
}

/// The one vault file a bare wiki target names, by file name or stem (with or without
/// `.md`), or by trailing path when the target carries folders. `None` when no file — or
/// more than one — matches: an ambiguous bare name is unresolved, never guessed. Pure
/// model read over the window's file list; the vault's own resolver (with its alias and
/// folder-page rules) runs whenever a source path exists.
pub(super) fn vault_wide_name_match(files: &[VaultPath], target: &str) -> Option<VaultPath> {
    let wanted = target.trim().trim_start_matches('/');
    let wanted = wanted.strip_suffix(".md").unwrap_or(wanted);
    let mut found: Option<VaultPath> = None;
    for file in files {
        let path = file.as_str();
        let stem_path = path.strip_suffix(".md").unwrap_or(path);
        let hit = stem_path.eq_ignore_ascii_case(wanted)
            || stem_path
                .rsplit('/')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(wanted));
        if hit {
            if found.is_some() {
                return None;
            }
            found = Some(file.clone());
        }
    }
    found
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
                let mark = if row.done { "☑" } else { "☐" };
                let mut checkbox = div().child(mark);
                if self.interactive {
                    let queue = Rc::clone(&self.actions);
                    let queued = QueuedBlockAction {
                        action: action.clone(),
                        from_face: self.from_face,
                    };
                    let log = self.log.clone();
                    let root = self.root.clone();
                    checkbox = checkbox.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        log.event("block", "task checkbox clicked");
                        queue.borrow_mut().push(queued.clone());
                        if let Some(root) = root.upgrade() {
                            root.update(cx, |_, cx| cx.notify());
                        }
                    });
                }
                line = line.child(checkbox);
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
            if self.interactive
                && let Some(action) = &row.open
            {
                let queue = Rc::clone(&self.actions);
                let queued = QueuedBlockAction {
                    action: action.clone(),
                    from_face: self.from_face,
                };
                let log = self.log.clone();
                let root = self.root.clone();
                text = text.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    log.event("block", "query row clicked");
                    queue.borrow_mut().push(queued.clone());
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
pub(super) type WindowRegistry =
    Rc<RefCell<std::collections::HashMap<WindowId, gpui::WindowHandle<RootView>>>>;

/// The current layout of every window of the process, with the session each belongs to, so a vault's layout file
/// holds only its own windows (REQ-WIN-6, REQ-WIN-7).
pub(super) type LayoutMap =
    Rc<RefCell<std::collections::BTreeMap<WindowId, (SessionId, WindowLayout)>>>;

/// Milliseconds since the process started: the clock the session's focus and snapshot timers use.
pub(super) fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A window's place and size, for the layout file (REQ-WIN-6).
pub(super) fn geometry_of(window: &Window) -> Geometry {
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
pub(super) struct Shared {
    pub(super) ws: SharedWorkspace,
    pub(super) opened: Result<OpenedWindow, WorkspaceError>,
    /// The layout saved for this window, to restore (AC-WIN-5).
    pub(super) restore: Option<WindowLayout>,
    /// The current layout of every window of the process, so one save writes them all (REQ-ED-13).
    pub(super) layouts: LayoutMap,
    /// The process's windows (shared).
    pub(super) windows: WindowRegistry,
}

/// The second pane of a split (REQ-WIN-5, D99). The window's `tabs` always hold the focused pane, so everything that
/// works on the active tab works on the focused pane; focusing the other pane swaps the two lists.
/// A divider drag in progress: the first pane's share and the pointer position (along the split) when it began.
#[derive(Clone, Copy)]
pub(super) struct DividerDrag {
    pub(super) start_ratio: f32,
    pub(super) start_pos: f32,
}

/// Which side pane a resize drag or a collapse acts on (D277).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelSide {
    /// The file tree on the left.
    Files,
    /// The outline/sidebar on the right.
    Outline,
}

/// A side pane's handle drag in progress: which pane, its width when the press began, and the pointer's x then.
#[derive(Clone, Copy)]
pub(super) struct PanelDrag {
    pub(super) side: PanelSide,
    pub(super) start_width: f32,
    pub(super) start_pos: f32,
}

/// The rename command's state (REQ-VLT-7, REQ-WIN-8): the path being typed, and the plan once it was shown.
pub(super) struct RenameState {
    pub(super) from: VaultPath,
    pub(super) text: String,
    pub(super) plan: Option<RenamePlan>,
    pub(super) error: Option<String>,
}

/// Which text-box overlay is open (D121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverlayKind {
    Search,
    Switch,
    Palette,
    Slash,
    /// A filtered list of the vault's files of one kind (MENU-2 item 1): `.pdf`, then
    /// `.excalidraw`/`.drawio`. The extension carries no dot and is matched case-insensitively.
    Files(&'static str),
}

/// A text box and the list under it. The box is an [`Entity<TextBox>`] so typing and input methods
/// behave exactly as in a note (D121); the rows are plain data from `overlays.rs`.
pub(super) struct OverlayState {
    pub(super) kind: OverlayKind,
    pub(super) input: Entity<TextBox>,
    pub(super) rows: Vec<OverlayRow>,
    pub(super) selected: usize,
}

/// An action from a text box that needs a `Window` to finish (D121).
pub(super) enum Deferred {
    OpenNote(VaultPath, Option<usize>),
    /// A cross-vault link followed from the editor, which has no `Window` in its event callback (item 16).
    OpenForeignNote {
        path: PathBuf,
    },
    Command(String),
    /// A file chosen in an "Open…" picker (MENU-2 item 1), opened through the tree's own dispatch.
    OpenFile(VaultPath),
}

pub(super) struct OtherPane {
    pub(super) tabs: TabList<NoteTab>,
    pub(super) direction: SplitDirection,
    /// The first (left or top) pane's share of the column.
    pub(super) ratio: f32,
    /// `RootView::tabs` currently holds the second (right or bottom) pane.
    pub(super) focused_is_second: bool,
}

/// The note a tab shows: its document in the session, this tab's view of it, and what the sync layer needs to keep
/// the editor's text and the document's text in step (REQ-WIN-1, REQ-WIN-2, D101).
pub(super) struct OpenNote {
    pub(super) path: VaultPath,
    pub(super) doc: DocumentId,
    pub(super) view: ViewId,
    /// Offsets of the document's text against the editor's text (identity unless the file has CRLF breaks).
    pub(super) map: CrMap,
    /// The document version the editor's text is at; a newer one means the editor must load the text again.
    pub(super) version: Version,
}

/// What a right-click menu acts on (A3, owner item 7).
#[derive(Clone, Debug)]
pub(super) struct ContextTarget {
    pub(super) path: String,
    pub(super) heading: String,
    pub(super) offset: usize,
    pub(super) row: Vec<usize>,
}

/// An open right-click menu (A3).
#[derive(Clone, Debug)]
pub(super) struct ContextMenuState {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) target: ContextTarget,
}

/// The actions on an Outline context menu (item 7). Each performs a real operation; none is a placeholder.
#[derive(Clone, Copy, Debug)]
pub(super) enum ContextAction {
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

/// One row of a navigation panel (backlinks, tags, tasks). Clicking it opens `path` at `line` (items 21/22/25).
#[derive(Clone, Debug)]
pub(super) struct PanelRow {
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) path: String,
    pub(super) line: usize,
}

/// The active annotation tool of the image editor (item 18). Each variant maps to a `media::Annotation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImageTool {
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
pub(super) struct TextAnchor {
    pub(super) base: Raster,
    pub(super) text: String,
    /// The left end of the baseline in raster pixels.
    pub(super) at: (f32, f32),
    pub(super) size: f32,
    pub(super) color: ImagePixel,
}

impl TextAnchor {
    pub(super) fn annotation(&self) -> ImageAnnotation {
        ImageAnnotation::Text {
            at: self.at,
            text: self.text.clone(),
            size: self.size,
            color: self.color,
        }
    }

    pub(super) fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        regolith_markdown_media::text_box(&self.text, self.at, self.size)
    }

    pub(super) fn contains(&self, p: (f32, f32)) -> bool {
        self.bounds()
            .is_some_and(|(x, y, w, h)| p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h)
    }

    /// Redraw the label over `base` at its current place, amending the placement's undo step.
    pub(super) fn redraw(&self, session: &mut EditSession) {
        let mut next = self.base.clone();
        regolith_markdown_media::draw(&mut next, &self.annotation());
        session.amend_last(next);
    }
}

/// The state of the OCR tab (item 19). `ocrs` loads its two models from files the user supplies; the engine is
/// kept after the first run so a second extraction does not reload them.
pub(super) struct OcrState {
    /// The text read from the last image, empty before the first run.
    pub(super) text: String,
    /// What happened, shown even when no model is configured.
    pub(super) status: String,
    /// The image the text came from.
    pub(super) path: Option<VaultPath>,
}

/// A note read through an ordinary link to a Markdown file on disk (D172). It is shown read-only: the window
/// keeps the session of its own vault, and editing a foreign file would need a second session with its own
/// watcher and index.
pub(super) struct ForeignNoteState {
    /// The absolute path of the linked file.
    pub(super) path: PathBuf,
    /// The file's text at open time.
    pub(super) text: String,
}

/// An editable Markdown file opened outside every vault (D279, REQ-WIN-12). The window owns it: a
/// `TextBuffer` keeps the byte framing (BOM and line breaks) so a save writes exactly what the editor
/// shows, and the file's bytes as last read or written let a save refuse when the file changed on disk.
pub(super) struct LooseState {
    /// The absolute path of the file.
    pub(super) path: PathBuf,
    /// The document: text, line breaks, BOM and the dirty flag.
    pub(super) buffer: Box<dyn regolith_markdown_text_buffer::TextBuffer>,
    /// Offsets between the editor's `\n` text and the buffer's text (REQ-BUF-2).
    pub(super) map: CrMap,
    /// The file's bytes when it was last read or written, the base for the external-change check.
    pub(super) base: Vec<u8>,
}

/// What a toolbar button does (item 18).
#[derive(Clone, Copy)]
pub(super) enum ImageAction {
    Transform(&'static str),
    Tool(ImageTool),
}

/// A PDF edit button in the viewer's edit bar (item 17, D160).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PdfEditOp {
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
pub(super) enum PdfToolCluster {
    Page,
    Markup,
    Objects,
}

/// The state of the image editor tab (item 18). The pixel operations come from `media::edit`; this keeps the
/// in-memory session and draws its current raster. Nothing is written to the vault: use **Save a copy** to
/// export the result to a new file.
pub(super) struct ImageEditorState {
    pub(super) path: VaultPath,
    pub(super) session: regolith_markdown_media::EditSession,
    pub(super) tool: ImageTool,
    /// The first corner/point of a pending drag, in raster pixels.
    pub(super) drag_from: Option<(f32, f32)>,
    /// Points collected by a freehand stroke.
    pub(super) points: Vec<(f32, f32)>,
    /// Where the drawn image starts in window coordinates and how much it is scaled, captured each frame by a
    /// canvas so a click can be mapped back to a raster pixel.
    pub(super) origin: std::rc::Rc<std::cell::RefCell<(f32, f32)>>,
    /// Screen pixels per raster pixel of the drawn image (its zoom), so a click can be mapped
    /// back to a raster pixel. Written every frame from the fit zoom.
    pub(super) scale: f32,
    /// The zoom the image is drawn at: 1.0 is 100 %. The default is fit, never above 400 % (SURF-7).
    pub(super) zoom: f32,
    /// The board's size in the last frame, recorded by a canvas, so fit can be computed from the
    /// area the image is actually drawn in.
    pub(super) board: std::rc::Rc<std::cell::RefCell<(f32, f32)>>,
    /// The label the text tool can still move or restyle, if placing it is still the last step.
    pub(super) text_anchor: Option<TextAnchor>,
    /// While the pointer drags a placed label: its offset from the label's baseline start.
    pub(super) text_drag: Option<(f32, f32)>,
    /// The label source, created the first time the text tool is chosen.
    pub(super) text_input: Option<Entity<crate::textbox::TextBox>>,
    /// Em size for the next label and for the selected one.
    pub(super) text_size: f32,
    /// Colour for the next label and for the selected one.
    pub(super) text_color: ImagePixel,
}

/// The default size of a card the board creates, in board pixels.
pub(super) const CANVAS_CARD_WIDTH: i64 = 150;
pub(super) const CANVAS_CARD_HEIGHT: i64 = 70;
/// The least size a resize may commit, in board pixels (D5): deliberately the renderer display
/// minimums, so a committed size never draws inflated. A degenerate size already in a file is
/// only clamped when that node is resized (pan/zoom slice 3).
pub(super) const CANVAS_MIN_WIDTH: i64 = 24;
/// See [`CANVAS_MIN_WIDTH`].
pub(super) const CANVAS_MIN_HEIGHT: i64 = 18;
/// The resize handle's edge, in window pixels (pan/zoom slice 3): fixed on screen, not scaled,
/// so it stays grabbable at the least zoom and does not balloon at the most.
pub(super) const CANVAS_RESIZE_HANDLE_PX: f32 = 14.0;
/// The text a new text card starts with.
pub(super) const CANVAS_NEW_CARD_TEXT: &str = "New card";

/// The least zoom a canvas board goes to (D3, owner 2026-12-10).
pub(super) const CANVAS_ZOOM_MIN: f32 = 0.1;
/// The most zoom a canvas board goes to (D3).
pub(super) const CANVAS_ZOOM_MAX: f32 = 8.0;
/// One keyboard zoom step (D10): `ctrl+=` multiplies the scale by this, `ctrl+-` divides.
pub(super) const CANVAS_ZOOM_STEP: f32 = 1.25;

/// Whether a vault path is a JSON Canvas board: the `.canvas` extension, compared case-insensitively
/// because a board renamed to `.CANVAS` is still a board. The tree's click and `open_attachment`
/// route through this one test, so the two cannot disagree.
pub(super) fn is_canvas_path(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".canvas")
}

/// The floating editor open on one text card (ticket §7 Q3): the card's document id, its editor
/// and its scroll handle. The editor is built on open and its text is committed to the card on
/// close (see `CanvasTab::set_card_text`); until then the document still holds the old text.
#[derive(Clone)]
pub(super) struct CanvasCardEdit {
    /// The document id of the text node being edited.
    pub(super) id: String,
    /// The card's own editor. It is not a tab's editor, so none of the session's edit plumbing
    /// (`push_editor_edits`, outline refresh, autosave) may run against it.
    pub(super) editor: Entity<EditorState>,
    /// The scroll handle of the editor's scroll wrapper in the floating panel.
    pub(super) scroll: ScrollHandle,
}

/// One text card's rendered face (spike, canvas rendered-face slice 1): a read-only editor built
/// from the floating editor's setup half, holding the card's text as last synced from its node.
/// `synced_text` is the text the editor shows; the pane compares it with the node's text each
/// frame and reloads the editor when they differ, so no commit/undo/redo hook is needed. The
/// editor is never focused and never subscribed to — clicks on it are stopped by the face's
/// capture wrapper in the pane — so it can neither take a caret nor write back (P2: the only
/// writer of card text stays `set_card_text`).
#[derive(Clone)]
pub(super) struct CanvasCardFace {
    /// The node text this face was last loaded with.
    pub(super) synced_text: String,
    /// The board zoom this face was last synced at (D8): card text scales with zoom, so a
    /// scale change is a sync event even when the text is unchanged. No text reload rides
    /// on it — the face inherits its size from the card div each frame, and the engine
    /// re-measures when the inherited font size changes — this records that the change
    /// was seen, so the pane's per-frame compare stays honest.
    pub(super) synced_scale: f32,
    /// The face's own read-only editor.
    pub(super) editor: Entity<EditorState>,
    /// The scroll handle of the face's scroll wrapper inside the card.
    pub(super) scroll: ScrollHandle,
}

/// The text a face must (re)load, if any: `text` is a text node's text and `synced` what its
/// face already shows (`None` when it has no face yet). Blank text gets no face at all — the
/// card keeps today's `"(empty card)"` label and spends no entity.
pub(super) fn face_text_needing_sync(text: &str, synced: Option<&str>) -> Option<String> {
    if text.trim().is_empty() || synced == Some(text) {
        return None;
    }
    Some(text.to_string())
}

/// Whether a face's recorded zoom is behind the board's: `synced` is the scale the face
/// was last synced at (`None` when it has no face yet). The exact-text compare above
/// cannot see a zoom change — the text is the same — so scale rides its own key (D8).
pub(super) fn face_scale_needing_sync(synced: Option<f32>, scale: f32) -> bool {
    synced.is_none_or(|synced| synced != scale)
}

/// The ids of the cards that carry a face: text nodes with non-blank text, in document order.
pub(super) fn face_wanted_ids(doc: &CanvasDoc) -> Vec<String> {
    doc.nodes
        .iter()
        .filter_map(|node| match node {
            CanvasNode::Text(card) if !card.text.trim().is_empty() => Some(node.id().to_string()),
            _ => None,
        })
        .collect()
}

/// A board opened in one tab (ticket §12, Q2 a): the `.canvas` file it came from and its parsed
/// document, so two boards open at once behave like two notes. The active tab's state lives on
/// `RootView::canvas` and moves back into the tab's `canvas` field when another tab is shown, as
/// the PDF and diagram panes already do.
/// `Debug` is written by hand below: `EditorState` has no `Debug`, so the card editor in
/// `editing` and the measured `client` cell are skipped rather than printed.
#[derive(Clone, Default)]
pub(super) struct CanvasTab {
    /// The file the board was read from; `None` for the unsaved board the Canvas command opens.
    pub(super) path: Option<VaultPath>,
    /// The board's nodes (array order is z-order) and edges, as the file holds them.
    pub(super) doc: CanvasDoc,
    /// The highest card number handed out, so a new card's id and its log line stay monotonic even
    /// after a card is deleted.
    pub(super) next_id: u64,
    /// The selected node's id, if any.
    pub(super) selected: Option<String>,
    /// The first node of a pending link, set by the Link button.
    pub(super) link_from: Option<String>,
    /// The node being dragged and where the drag began.
    pub(super) drag: Option<CanvasDrag>,
    /// A resize in progress (pan/zoom slice 3): the node whose SE handle is held and the
    /// frame it had at the press. Like `drag`, the first real change takes the one undo
    /// snapshot and `finish_resize` drops it again when nothing net changed.
    pub(super) resize: Option<CanvasResize>,
    /// An in-progress pan gesture (middle-drag, or space+left-drag, D4): the pointer as of
    /// the last move, in window pixels. View state only, like `view`: it never enters `doc`
    /// or a snapshot, so panning cannot dirty the board.
    pub(super) pan_gesture: Option<CanvasPan>,
    /// Pan and zoom of this board (D1/D2/D3): board coordinates map to board-local screen
    /// pixels by `screen = board * view.scale + view.pan`. It lives here, outside `doc`
    /// and outside `CanvasSnapshot`, so panning or zooming can never dirty the board,
    /// push an undo step or write the `.canvas` file (the §1.5 seam the pan/zoom plan
    /// named). `restore` must not clear it: undo and redo do not move the camera.
    pub(super) view: CanvasViewport,
    /// The board surface as last laid out, in window pixels: `(origin x, origin y, width,
    /// height)`, recorded by the dot grid's prepaint each frame (the graph's `map_size`
    /// precedent). Fit-on-open and the editor panel's maximum both read it; it starts at
    /// zero and every consumer guards zero until the first paint measures it.
    pub(super) client: Rc<Cell<(f32, f32, f32, f32)>>,
    /// Whether this board's first view has been decided — restored from the per-vault
    /// store (D1) or fitted on first paint (D2) — so fit-on-open runs once and never
    /// again over a view the user (or the store) already chose.
    pub(super) view_ready: bool,
    /// Whether the current view is one fit-on-open computed (not restored from the
    /// store). A fitted view re-fits when the measured client size changes — the
    /// first paint can measure a transient surface (before sibling chrome settles),
    /// and fitting against that would centre the board in the wrong rect for the
    /// tab's whole life. Pan/zoom gestures clear this (slice 2): after the user
    /// moves the camera, no refit ever overrides them.
    pub(super) view_fitted: bool,
    /// The client size the current fitted view was computed against; a change to it
    /// is what triggers the re-fit above.
    pub(super) fit_client_w: f32,
    /// See `fit_client_w`.
    pub(super) fit_client_h: f32,
    /// The floating card editor currently open, if any. It travels with the tab through the
    /// stash/restore swap, and `restore` clears it so an undo cannot resurrect a stale editor.
    pub(super) editing: Option<CanvasCardEdit>,
    /// The rendered faces of the board's text cards, by node id (spike). One read-only editor
    /// per non-empty text card, created and resynced lazily by the pane; travels with the tab
    /// through the stash/restore swap like `editing`.
    pub(super) faces: HashMap<String, CanvasCardFace>,
    /// Why the board cannot be shown, drawn in the pane instead of cards. A file that fails to read
    /// or parse is refused before a tab opens; this keeps a damaged state a message, never a panic.
    pub(super) error: Option<String>,
    /// The document as it was last read or written. `doc` differing from it is exactly what the
    /// tab's unsaved dot and the status bar show (ticket §17 C2, Q10), so the dot cannot drift
    /// from the file the way a flag toggled at each call site could.
    pub(super) saved_doc: Option<CanvasDoc>,
    /// The board's own history, oldest step first (ticket §19 Q9: one history per tab, for the
    /// structural changes). Bounded by [`CANVAS_UNDO_LIMIT`].
    pub(super) undo: Vec<CanvasSnapshot>,
    /// The steps an undo took off, newest last, so redo returns them in order.
    pub(super) redo: Vec<CanvasSnapshot>,
}

impl std::fmt::Debug for CanvasTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasTab")
            .field("path", &self.path)
            .field("doc", &self.doc)
            .field("next_id", &self.next_id)
            .field("selected", &self.selected)
            .field("link_from", &self.link_from)
            .field("drag", &self.drag)
            .field("resize", &self.resize)
            .field("pan_gesture", &self.pan_gesture)
            .field("view", &self.view)
            .field("view_ready", &self.view_ready)
            .field("faces", &self.faces.len())
            .field("error", &self.error)
            .field("saved_doc", &self.saved_doc)
            .field("undo", &self.undo)
            .field("redo", &self.redo)
            .finish()
    }
}

/// One step of a board's history (Q9): the whole document and the selection, so undoing a delete
/// brings back the card *and* the edges that went with it. A document is small and the format has
/// no command log, so a snapshot is the honest unit; it also cannot get the edges wrong.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CanvasSnapshot {
    /// The board as it stood before the change.
    pub(super) doc: CanvasDoc,
    /// The node that was selected then, restored with the document.
    pub(super) selected: Option<String>,
}

/// How many structural changes one board remembers (Q9). A snapshot is the whole document, so the
/// bound is what keeps a long session's memory flat; the oldest step goes first.
pub(super) const CANVAS_UNDO_LIMIT: usize = 50;

/// What a save would do, decided before a byte is written (ticket §17 C2, Q10). The window reads
/// the board's file through the session and hands the text here, so the rule that refuses to
/// overwrite a board changed on disk has one answer, and a test can pin it without a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CanvasSavePlan {
    /// The board has no file: the Canvas command's unsaved board is never written, and creating a
    /// file for it is C4 (ticket §6, §17).
    NoFile,
    /// Nothing to write: the board is already what the file holds.
    Clean,
    /// Write exactly this text, through the session.
    Write(String),
    /// The file must not be written over: it changed on disk, or it cannot be read or parsed
    /// there. The board stays dirty and keeps its edits.
    Conflict(String),
}

/// Pan and zoom of one board (pan/zoom slice 1): `screen = board * scale + pan`, in
/// board-local screen pixels. Deliberately not `graphnav::Viewport`: the graph's formula
/// is centre-based over a fit-scaled map, while board coordinates are absolute — but the
/// algorithms (zoom about a point, clamp, refuse a bad factor) mirror graphnav's, as do
/// its tests. P2: this is view state only; it never enters `CanvasDoc` or a snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CanvasViewport {
    /// Screen pixels the board is moved right (board-local, unscaled).
    pub(super) pan_x: f32,
    /// Screen pixels the board is moved down (board-local, unscaled).
    pub(super) pan_y: f32,
    /// Board pixels per screen pixel, between [`CANVAS_ZOOM_MIN`] and [`CANVAS_ZOOM_MAX`].
    /// 1.0 is 100 %.
    pub(super) scale: f32,
}

impl Default for CanvasViewport {
    fn default() -> CanvasViewport {
        CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        }
    }
}

impl CanvasViewport {
    /// The scale the conversions divide and multiply by: a stored scale that is not a
    /// usable zoom (zero, negative, NaN, infinite) reads as 1.0 rather than poisoning
    /// every position with NaN. Views built here keep the scale clamped, so this only
    /// ever sees a bad value in a hand-built or restored-from-store view.
    pub(super) fn scale_or_one(&self) -> f32 {
        if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        }
    }

    /// A board point on screen (board-local pixels).
    pub(super) fn to_screen(self, board_x: f32, board_y: f32) -> (f32, f32) {
        let scale = self.scale_or_one();
        (board_x * scale + self.pan_x, board_y * scale + self.pan_y)
    }

    /// A board-local screen point back in board pixels: the inverse of [`Self::to_screen`].
    pub(super) fn to_board(self, screen_x: f32, screen_y: f32) -> (f32, f32) {
        let scale = self.scale_or_one();
        (
            (screen_x - self.pan_x) / scale,
            (screen_y - self.pan_y) / scale,
        )
    }

    /// A board size on screen: widths and heights scale, positions pan as well.
    pub(super) fn size(&self, width: f32, height: f32) -> (f32, f32) {
        let scale = self.scale_or_one();
        (width * scale, height * scale)
    }

    /// Move the board by a screen distance (the pan gestures' one writer).
    pub(super) fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.pan_x += dx;
            self.pan_y += dy;
        }
    }

    /// Zoom by `factor` (above 1 zooms in) keeping the board point under the board-local
    /// screen point `(screen_x, screen_y)` where it is. The scale is clamped to
    /// [`CANVAS_ZOOM_MIN`]..=[`CANVAS_ZOOM_MAX`]; a factor that is not finite or not
    /// positive changes nothing (graphnav's `zoom_at` discipline).
    pub(super) fn zoom_at(&mut self, factor: f32, screen_x: f32, screen_y: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (board_x, board_y) = self.to_board(screen_x, screen_y);
        self.scale = (self.scale_or_one() * factor).clamp(CANVAS_ZOOM_MIN, CANVAS_ZOOM_MAX);
        self.pan_x = screen_x - board_x * self.scale;
        self.pan_y = screen_y - board_y * self.scale;
    }

    /// The view that fits the board box `(min_x, min_y)..(max_x, max_y)` into a client of
    /// `client_w` by `client_h`, centred, at no more than 100 % (D2): the scale is
    /// `min(client_w / box_w, client_h / box_h)` capped at 1.0 and clamped to
    /// [`CANVAS_ZOOM_MIN`]..=1.0. A box with no width or height fits by its other axis
    /// (a point is centred); a client that has not been measured yet (`<= 1` px either
    /// way, the first-frame guard) fits nothing and returns the identity view.
    pub(super) fn fit_bbox(
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        client_w: f32,
        client_h: f32,
    ) -> CanvasViewport {
        if client_w <= 1.0 || client_w.is_nan() || client_h <= 1.0 || client_h.is_nan() {
            return CanvasViewport::default();
        }
        let (box_w, box_h) = ((max_x - min_x).max(0.0), (max_y - min_y).max(0.0));
        let fit_w = if box_w > 0.0 {
            client_w / box_w
        } else {
            f32::INFINITY
        };
        let fit_h = if box_h > 0.0 {
            client_h / box_h
        } else {
            f32::INFINITY
        };
        let scale = fit_w.min(fit_h).min(1.0).clamp(CANVAS_ZOOM_MIN, 1.0);
        CanvasViewport {
            pan_x: (client_w - box_w * scale) / 2.0 - min_x * scale,
            pan_y: (client_h - box_h * scale) / 2.0 - min_y * scale,
            scale,
        }
    }

    /// The zoom as a percentage, for the zoom log line and the readout slice.
    pub(super) fn percent(&self) -> f32 {
        self.scale_or_one() * 100.0
    }

    /// This view as the per-vault store holds it (D1): plain numbers, sanitised on the
    /// way back in by [`Self::from_stored`].
    pub(super) fn stored(&self) -> crate::foldstore::CanvasViewState {
        crate::foldstore::CanvasViewState {
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            scale: self.scale,
        }
    }

    /// A stored view back as a live one: a corrupt store must never surface an unusable
    /// camera (absent/corrupt store means fit-on-open, decided by the caller), so a
    /// non-finite pan reads as 0 and an unusable scale is clamped into range.
    pub(super) fn from_stored(stored: crate::foldstore::CanvasViewState) -> CanvasViewport {
        CanvasViewport {
            pan_x: if stored.pan_x.is_finite() {
                stored.pan_x
            } else {
                0.0
            },
            pan_y: if stored.pan_y.is_finite() {
                stored.pan_y
            } else {
                0.0
            },
            scale: if stored.scale.is_finite() {
                stored.scale.clamp(CANVAS_ZOOM_MIN, CANVAS_ZOOM_MAX)
            } else {
                1.0
            },
        }
    }
}

/// What one wheel event over the board surface does (D3): zoom at the cursor, pan the
/// board, or nothing here because the surface under the cursor owns the wheel — a card
/// face's own scroll, or the open editor panel's (one rule: the wheel acts on what is
/// under the cursor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CanvasWheelAction {
    /// Zoom by this factor about the pointer (ctrl/cmd+wheel).
    Zoom(f32),
    /// Pan the board by this screen distance (plain wheel, or shift+wheel sideways).
    Pan { dx: f32, dy: f32 },
    /// The face or panel under the cursor scrolls; the board does not move.
    ScrollableOnly,
}

/// Decide a board wheel event (D3) from its pixel delta and what is under the cursor.
/// GPUI's built-in scroll handling does not stop propagation (its scroll listener in
/// `gpui-pre-0.3.9` adjusts the offset and lets bubble listeners behind it run too), so
/// this ruling is the board handler's guard: over a rendered face or the open panel the
/// wheel belongs to that surface, whatever the modifiers. Otherwise ctrl/cmd zooms by
/// the graph's factor (`1 + dy * 0.002`, clamped 0.5..2 per event, `window/graph.rs`),
/// shift pans sideways, and plain wheel pans by both deltas (mouse wheels report only
/// `dy`; a trackpad's `dx` pans sideways too). The shift+wheel sideways delta is
/// `dx + dy` because deliveries differ: GPUI's X11 platform already swaps a shifted
/// vertical wheel into `dx` (`make_scroll_wheel_event`), while an unswapped delivery
/// keeps it in `dy` — the sum is the sideways distance either way. Signs follow
/// GPUI's delta: wheel up is positive `dy` and pans the board down, revealing what is
/// above, exactly as a scroll offset moves. A non-finite delta decides nothing.
pub(super) fn canvas_wheel_action(
    zoom_modifier: bool,
    shift: bool,
    dx: f32,
    dy: f32,
    over_face: bool,
    over_panel: bool,
) -> CanvasWheelAction {
    if over_face || over_panel || !dx.is_finite() || !dy.is_finite() {
        return CanvasWheelAction::ScrollableOnly;
    }
    if zoom_modifier {
        return CanvasWheelAction::Zoom((1.0 + dy * 0.002).clamp(0.5, 2.0));
    }
    if shift {
        return CanvasWheelAction::Pan {
            dx: dx + dy,
            dy: 0.0,
        };
    }
    CanvasWheelAction::Pan { dx, dy }
}

/// Whether the board-local screen point `(x, y)` lies in the screen rect
/// `(left, top, width, height)` — the wheel guard's one hit test, in the same
/// board-local screen pixels the pane draws cards and the panel in.
pub(super) fn screen_rect_contains(rect: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= rect.0 && x < rect.0 + rect.2 && y >= rect.1 && y < rect.1 + rect.3
}

/// The node being dragged: the pointer's position and the node's frame position when the press began.
#[derive(Clone, Debug)]
pub(super) struct CanvasDrag {
    /// The node being moved.
    pub(super) id: String,
    /// The pointer when the drag began, in window pixels.
    pub(super) pointer: (f32, f32),
    /// The node's top-left when the drag began, in board pixels.
    pub(super) origin: (i64, i64),
    /// The board zoom when the drag began: screen distances divide by it, so a wheel
    /// zoom mid-drag (slice 2) cannot jump the card. Captured here rather than read
    /// live from the view for exactly that reason.
    pub(super) scale: f32,
    /// Whether the pointer has moved the card since the press. The first move is what takes the undo
    /// snapshot (ticket §19 Q9), so a click on a card is not a step and does not drop the redo stack.
    pub(super) moved: bool,
    /// The other nodes a group drag carries (D6), with the top-left each had at the press: every
    /// other node whose centre lay inside the group's rect then (see `begin_drag`). One level
    /// only — a carried node's own contents are separate nodes and are in the set on their own
    /// centres or not at all. Empty for a non-group drag.
    pub(super) carried: Vec<(String, (i64, i64))>,
}

/// A resize in progress (pan/zoom slice 3): the SE handle drags the node's bottom-right corner,
/// so the top-left never moves and only the size is remembered from the press.
#[derive(Clone, Debug)]
pub(super) struct CanvasResize {
    /// The node being resized.
    pub(super) id: String,
    /// The pointer when the resize began, in window pixels.
    pub(super) pointer: (f32, f32),
    /// The node's frame when the resize began, in board pixels.
    pub(super) origin: CanvasRect,
    /// The board zoom when the resize began, captured at the press like `CanvasDrag.scale`.
    pub(super) scale: f32,
    /// Whether the pointer has really resized the node since the press. The first such move is
    /// what takes the undo snapshot, so a press-and-release on the handle is not a step.
    pub(super) moved: bool,
}

/// A pan gesture in progress (D4): the pointer's last position, in window pixels, so each
/// move pans by the distance since the one before (the graph's `GraphDrag::Pan` shape).
/// `space` records which gesture began it — space+left segments end on the left release
/// or on the space release, middle segments on the middle release — so the two finishes
/// never end each other's gesture.
#[derive(Clone, Debug)]
pub(super) struct CanvasPan {
    /// The pointer at the last move (or at the press), in window pixels.
    pub(super) last: (f32, f32),
    /// Whether the pointer has moved the board since the press: a press that never moved
    /// is not a pan and logs nothing, like a click that never moves a card.
    pub(super) moved: bool,
    /// Whether space+left-drag began this gesture (as opposed to middle-drag).
    pub(super) space: bool,
}

/// What the Connect button did, so the caller logs the same line the old board did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CanvasLink {
    /// The first node of a link was remembered.
    Started,
    /// An edge was added between two nodes.
    Added,
    /// Nothing to do: no node was selected, or that pair is already joined.
    Ignored,
}

impl CanvasTab {
    /// A board read from `path`, or the unsaved board when `path` is `None`. The document as read is
    /// also what a save compares against, so a board just opened is not dirty.
    pub(super) fn new(path: Option<VaultPath>, doc: CanvasDoc) -> CanvasTab {
        CanvasTab {
            saved_doc: Some(doc.clone()),
            path,
            doc,
            ..CanvasTab::default()
        }
    }

    /// Whether the board differs from what was last read or written (ticket §17 C2): the tab's dot,
    /// the status bar's save state and the autosave timer all read this one answer.
    pub(super) fn is_dirty(&self) -> bool {
        self.saved_doc.as_ref() != Some(&self.doc)
    }

    /// Record that the board as it stands is what the file holds. Called only after a write the
    /// session reported as saved; a failed or refused save leaves the board dirty.
    pub(super) fn mark_saved(&mut self) {
        self.saved_doc = Some(self.doc.clone());
    }

    /// Whether there is a structural change to undo, or an undone one to redo (Q9).
    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The board and its selection, for the history.
    fn snapshot(&self) -> CanvasSnapshot {
        CanvasSnapshot {
            doc: self.doc.clone(),
            selected: self.selected.clone(),
        }
    }

    /// Remember the board before a structural change. A new change drops the redo steps, as every
    /// editor does: they no longer follow from this document.
    fn push_undo(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > CANVAS_UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Put a remembered board back, with its selection. A pending link, a drag and an open card
    /// editor name nodes of the document that just changed, so they go.
    fn restore(&mut self, snapshot: CanvasSnapshot) {
        self.doc = snapshot.doc;
        self.selected = snapshot.selected;
        self.link_from = None;
        self.drag = None;
        self.resize = None;
        self.pan_gesture = None;
        self.editing = None;
    }

    /// Undo one structural change; `false` when the history is empty.
    pub(super) fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.restore(previous);
        true
    }

    /// Redo the step an undo took off; `false` when there is none.
    pub(super) fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        if self.undo.len() > CANVAS_UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.restore(next);
        true
    }

    /// What a save of this board would do, given the file's text as the session read it (or the
    /// reason it could not be read; `None` when there is no session to read it with). Writes
    /// nothing: the window performs the write the plan asks for.
    pub(super) fn save_plan(&self, disk: Option<Result<String, String>>) -> CanvasSavePlan {
        if self.path.is_none() {
            return CanvasSavePlan::NoFile;
        }
        if !self.is_dirty() {
            return CanvasSavePlan::Clean;
        }
        match disk {
            None => CanvasSavePlan::Conflict("the board's file could not be read".to_string()),
            Some(Err(reason)) => CanvasSavePlan::Conflict(reason),
            // The comparison is on the document, not the bytes: a file rewritten with the same
            // board (another tool's spacing, a byte order mark) is not a change to refuse over,
            // while any change to a card, an edge, an unknown node or an unknown field is.
            Some(Ok(text)) => match CanvasDoc::parse(&text) {
                Ok(doc) if self.saved_doc.as_ref() == Some(&doc) => {
                    CanvasSavePlan::Write(self.doc.to_json_string())
                }
                Ok(_) => CanvasSavePlan::Conflict("the board changed on disk".to_string()),
                Err(reason) => CanvasSavePlan::Conflict(format!(
                    "the file on disk is not a readable board ({reason})"
                )),
            },
        }
    }

    /// The frame of the node with this id, in board pixels. An unknown node has no interpreted frame.
    pub(super) fn rect_of(&self, id: &str) -> Option<CanvasRect> {
        self.doc
            .nodes
            .iter()
            .find(|node| node.id() == id)
            .and_then(CanvasNode::rect)
    }

    /// Write an edited card's text back into its node (ticket §7 Q3): the one writer of node
    /// text, so a card edit is exactly one board undo step (owner decision, §2.2 of the C2
    /// plan). `false`, with no undo step and no change, when the id is absent, is not a text
    /// node, or the text is identical — the same discipline `finish_drag` applies to a press
    /// that never moved. The text is taken exactly as the card editor holds it: no conversion,
    /// so an untouched card round-trips byte-for-byte.
    pub(super) fn set_card_text(&mut self, id: &str, text: &str) -> bool {
        if !matches!(
            self.doc.nodes.iter().find(|node| node.id() == id),
            Some(CanvasNode::Text(node)) if node.text != text
        ) {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::Text(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.text = text.to_string();
        true
    }

    /// The text the face of card `id` must load next: the node's text when it has no face yet
    /// or its face shows older text, `None` when the face is in step, the card is blank or not
    /// a text card, or there is no such node. Pure model read — building the editor is the
    /// pane's job, since it needs a window.
    pub(super) fn face_needs_sync(&self, id: &str) -> Option<String> {
        let CanvasNode::Text(card) = self.doc.nodes.iter().find(|node| node.id() == id)? else {
            return None;
        };
        let synced = self.faces.get(id).map(|face| face.synced_text.as_str());
        face_text_needing_sync(&card.text, synced)
    }

    /// Every face editor of this board, for a restyle that must reach faces the pane is not
    /// drawing now (a theme or mode change while this board is in another tab).
    pub(super) fn face_editors(&self) -> Vec<Entity<EditorState>> {
        self.faces
            .values()
            .map(|face| face.editor.clone())
            .collect()
    }

    /// The face editor and scroll handle of card `id`, when it has a face.
    pub(super) fn face_for(&self, id: &str) -> Option<(Entity<EditorState>, ScrollHandle)> {
        self.faces
            .get(id)
            .map(|face| (face.editor.clone(), face.scroll.clone()))
    }

    /// Drop the faces of cards that are gone, no longer text cards, or blank — no other card
    /// keeps a face for text it no longer holds. Undo/redo restore the document wholesale, so
    /// the pane's next-frame compare resyncs the survivors and this drops the rest; `restore`
    /// deliberately does not clear the map.
    pub(super) fn retain_faces(&mut self) {
        let wanted_ids = face_wanted_ids(&self.doc);
        let wanted: HashSet<&str> = wanted_ids.iter().map(String::as_str).collect();
        self.faces.retain(|id, _| wanted.contains(id.as_str()));
    }

    /// The next card number whose id is not already on the board.
    fn free_card_number(&self, mut number: u64) -> (u64, String) {
        loop {
            let id = format!("card-{number}");
            if self.doc.nodes.iter().all(|node| node.id() != id.as_str()) {
                return (number, id);
            }
            number += 1;
        }
    }

    /// Add a text card in the next grid slot (item 12). Returns the card's number for the log line,
    /// which stays `added card {n}` with `n` counting from 1 as the old board's did.
    pub(super) fn add_card(&mut self) -> u64 {
        self.push_undo();
        let (number, id) = self.free_card_number(self.next_id + 1);
        self.next_id = number;
        let (column, row) = (((number - 1) % 4) as i64, ((number - 1) / 4) as i64);
        let frame = NodeFrame::new(
            id.clone(),
            CanvasRect::new(
                60 + column * 210,
                60 + row * 130,
                CANVAS_CARD_WIDTH,
                CANVAS_CARD_HEIGHT,
            ),
        );
        self.doc
            .nodes
            .push(CanvasNode::Text(TextNode::new(frame, CANVAS_NEW_CARD_TEXT)));
        self.selected = Some(id);
        number
    }

    /// Delete the selected node and every edge that touches it (item 12). Returns the deleted id.
    pub(super) fn delete_selected(&mut self) -> Option<String> {
        let id = self.selected.take()?;
        if !self.doc.nodes.iter().any(|node| node.id() == id.as_str()) {
            // The selection named no node: nothing to delete, so nothing to remember either.
            return Some(id);
        }
        // The snapshot is taken with the card still selected, so undoing the delete selects it again.
        self.selected = Some(id.clone());
        self.push_undo();
        self.selected = None;
        self.doc.nodes.retain(|node| node.id() != id.as_str());
        self.doc
            .edges
            .retain(|edge| edge.from_node != id && edge.to_node != id);
        if self.link_from.as_deref() == Some(id.as_str()) {
            self.link_from = None;
        }
        Some(id)
    }

    /// The Link button: remember the selected node, or join it to the next selected one (item 12).
    pub(super) fn link(&mut self) -> CanvasLink {
        let Some(from) = self.link_from.take() else {
            self.link_from = self.selected.clone();
            return if self.link_from.is_some() {
                CanvasLink::Started
            } else {
                CanvasLink::Ignored
            };
        };
        let Some(to) = self.selected.clone() else {
            return CanvasLink::Ignored;
        };
        if from == to
            || self
                .doc
                .edges
                .iter()
                .any(|edge| edge.from_node == from && edge.to_node == to)
        {
            return CanvasLink::Ignored;
        }
        let mut number = self.doc.edges.len() + 1;
        while self
            .doc
            .edges
            .iter()
            .any(|edge| edge.id == format!("edge-{number}"))
        {
            number += 1;
        }
        self.push_undo();
        self.doc
            .edges
            .push(CanvasEdge::new(format!("edge-{number}"), from, to));
        CanvasLink::Added
    }

    /// Start dragging `id` from the pointer, in window pixels. A node that is not on the board, or
    /// an unknown node with no frame, cannot be dragged. Every framed kind moves (D6); dragging a
    /// group also captures, once here at the press, the other nodes it carries: those whose rect
    /// centre lies in the group's rect — left/top edges inclusive, right/bottom exclusive, the
    /// half-open rule `screen_rect_contains` already uses for the wheel guard, so a centre exactly
    /// on the far edge is outside the group it only touches.
    pub(super) fn begin_drag(&mut self, id: &str, pointer: (f32, f32)) {
        let Some(rect) = self.rect_of(id) else {
            return;
        };
        let carried = if matches!(
            self.doc.nodes.iter().find(|node| node.id() == id),
            Some(CanvasNode::Group(_))
        ) {
            let (right, bottom) = (
                rect.x as f32 + rect.width as f32,
                rect.y as f32 + rect.height as f32,
            );
            self.doc
                .nodes
                .iter()
                .filter(|node| node.id() != id)
                .filter_map(|node| {
                    let other = node.rect()?;
                    let centre = (
                        other.x as f32 + other.width as f32 / 2.0,
                        other.y as f32 + other.height as f32 / 2.0,
                    );
                    let inside = centre.0 >= rect.x as f32
                        && centre.0 < right
                        && centre.1 >= rect.y as f32
                        && centre.1 < bottom;
                    inside.then(|| (node.id().to_string(), (other.x, other.y)))
                })
                .collect()
        } else {
            Vec::new()
        };
        self.drag = Some(CanvasDrag {
            id: id.to_string(),
            pointer,
            origin: (rect.x, rect.y),
            scale: self.view.scale_or_one(),
            moved: false,
            carried,
        });
    }

    /// Move the dragged node with the pointer. `false` when no card is being dragged, or when
    /// the pointer has not moved it to a new place. Every framed kind moves through `frame_mut`
    /// (D6; at 100 % a text card lands on exactly the integers the text-only code always wrote);
    /// a group drag applies the same board delta to the carried set captured at the press.
    pub(super) fn drag_to(&mut self, pointer: (f32, f32)) -> bool {
        let Some(drag) = self.drag.as_ref() else {
            return false;
        };
        let (id, origin, start, scale) = (drag.id.clone(), drag.origin, drag.pointer, drag.scale);
        let carried = drag.carried.clone();
        // Screen distances are board distances times the zoom captured at the press, so
        // the delta divides by it before rounding: at 100 % this is exactly the integer
        // arithmetic the 1:1 board always wrote.
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let (dx, dy) = (
            ((pointer.0 - start.0) / scale).round() as i64,
            ((pointer.1 - start.1) / scale).round() as i64,
        );
        let (x, y) = (origin.0 + dx, origin.1 + dy);
        match self.rect_of(&id) {
            Some(rect) if (rect.x, rect.y) == (x, y) => return false,
            Some(_) => {}
            None => return false,
        }
        // One snapshot per drag, taken at the first real move: the whole move is one undo step and a
        // press that never moves the card is not a step at all (Q9).
        if !self.drag.as_ref().is_some_and(|drag| drag.moved) {
            self.push_undo();
            if let Some(drag) = self.drag.as_mut() {
                drag.moved = true;
            }
        }
        let Some(frame) = self
            .doc
            .nodes
            .iter_mut()
            .find(|node| node.id() == id.as_str())
            .and_then(CanvasNode::frame_mut)
        else {
            return false;
        };
        frame.x = x;
        frame.y = y;
        for (carried_id, carried_origin) in &carried {
            if let Some(frame) = self
                .doc
                .nodes
                .iter_mut()
                .find(|node| node.id() == carried_id.as_str())
                .and_then(CanvasNode::frame_mut)
            {
                frame.x = carried_origin.0 + dx;
                frame.y = carried_origin.1 + dy;
            }
        }
        true
    }

    /// End a drag; `true` when one was in progress, which is what logs `card moved`.
    pub(super) fn finish_drag(&mut self) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        // A press without a move changed nothing, so the snapshot `begin_drag` took is not a step.
        if self
            .undo
            .last()
            .is_some_and(|step| step.doc == self.doc && step.selected == self.selected)
        {
            self.undo.pop();
        }
        true
    }

    /// Start resizing `id` from the pointer, in window pixels. A node that is not on the board, or
    /// an unknown node with no frame, cannot be resized — the same refusal as `begin_drag`.
    pub(super) fn begin_resize(&mut self, id: &str, pointer: (f32, f32)) {
        let Some(rect) = self.rect_of(id) else {
            return;
        };
        self.resize = Some(CanvasResize {
            id: id.to_string(),
            pointer,
            origin: rect,
            scale: self.view.scale_or_one(),
            moved: false,
        });
    }

    /// Resize the held node to the pointer: the top-left stays fixed and the SE corner follows,
    /// through `frame_mut`, live in the document like `drag_to` writes a move (so edges and the
    /// editor panel follow for free). `false` when no resize is in progress, when the clamped
    /// size is the node's current size, or when the node has no frame. The size clamps to
    /// [`CANVAS_MIN_WIDTH`] × [`CANVAS_MIN_HEIGHT`] board pixels (D5), never to zero or below.
    pub(super) fn resize_to(&mut self, pointer: (f32, f32)) -> bool {
        let Some(resize) = self.resize.as_ref() else {
            return false;
        };
        let (id, origin, start, scale) = (
            resize.id.clone(),
            resize.origin,
            resize.pointer,
            resize.scale,
        );
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let width =
            (origin.width + ((pointer.0 - start.0) / scale).round() as i64).max(CANVAS_MIN_WIDTH);
        let height =
            (origin.height + ((pointer.1 - start.1) / scale).round() as i64).max(CANVAS_MIN_HEIGHT);
        match self.rect_of(&id) {
            Some(rect) if (rect.width, rect.height) == (width, height) => return false,
            Some(_) => {}
            None => return false,
        }
        // One snapshot per resize, taken at the first real change: the whole gesture is one
        // undo step however many moves it takes (Q9), like a drag.
        if !self.resize.as_ref().is_some_and(|resize| resize.moved) {
            self.push_undo();
            if let Some(resize) = self.resize.as_mut() {
                resize.moved = true;
            }
        }
        let Some(frame) = self
            .doc
            .nodes
            .iter_mut()
            .find(|node| node.id() == id.as_str())
            .and_then(CanvasNode::frame_mut)
        else {
            return false;
        };
        frame.width = width;
        frame.height = height;
        true
    }

    /// End a resize keeping the previewed size (D12: Esc commits, never reverts — this is the
    /// one finish the mouse-up, the mouse-up-out and Esc all run). `true` only when the size
    /// actually changed, which is what logs `card resized {id}`; a press-and-release on the
    /// handle, or a drag that clamps or returns back to the origin size, pops the snapshot the
    /// first move took and leaves the board clean, mirroring `finish_drag`. Calling it with no
    /// resize in progress is a harmless `false`, so a second finish cannot double-log.
    pub(super) fn finish_resize(&mut self) -> bool {
        let Some(resize) = self.resize.take() else {
            return false;
        };
        let changed = self.rect_of(&resize.id).is_some_and(|rect| {
            (rect.width, rect.height) != (resize.origin.width, resize.origin.height)
        });
        if !changed
            && self
                .undo
                .last()
                .is_some_and(|step| step.doc == self.doc && step.selected == self.selected)
        {
            self.undo.pop();
        }
        changed
    }

    /// Whether the window point `(x, y)` is on `id`'s resize handle (pan/zoom slice 3): the
    /// fixed [`CANVAS_RESIZE_HANDLE_PX`] window-pixel square inside the card's bottom-right
    /// screen corner, computed from the card's screen rect through the view. The handle exists
    /// only on the already-selected card while no link is pending and no editor is open on that
    /// card (the panel occludes it), so all three are part of the answer — the selecting press
    /// itself can never resize. The square is tested in board-local screen pixels, the window
    /// point made local against the measured surface origin; before the surface is measured
    /// there is no handle to hit.
    pub(super) fn resize_handle_hit(&self, id: &str, pointer: (f32, f32)) -> bool {
        if self.selected.as_deref() != Some(id)
            || self.link_from.is_some()
            || self
                .editing
                .as_ref()
                .is_some_and(|edit| edit.id.as_str() == id)
        {
            return false;
        }
        let Some(rect) = self.rect_of(id) else {
            return false;
        };
        let (origin_x, origin_y, client_w, client_h) = self.client.get();
        if client_w <= 1.0 || client_h <= 1.0 {
            return false;
        }
        let (left, top) = self.view.to_screen(rect.x as f32, rect.y as f32);
        let (width, height) = self.view.size(
            rect.width.max(CANVAS_MIN_WIDTH) as f32,
            rect.height.max(CANVAS_MIN_HEIGHT) as f32,
        );
        let handle = (
            left + width - CANVAS_RESIZE_HANDLE_PX,
            top + height - CANVAS_RESIZE_HANDLE_PX,
            CANVAS_RESIZE_HANDLE_PX,
            CANVAS_RESIZE_HANDLE_PX,
        );
        screen_rect_contains(handle, pointer.0 - origin_x, pointer.1 - origin_y)
    }

    /// The user took the camera (pan/zoom slice 2's first gesture, D304's hard obligation):
    /// the fitted view is theirs now, so fit-on-open's refit-on-client-change must never
    /// override it. `view_ready` is set with it: a gesture before the first fit decided
    /// anything (unmeasured client, identity view showing) still counts as decided.
    /// Every pan/zoom entry point below calls this; it touches no document state.
    pub(super) fn user_took_camera(&mut self) {
        self.view_fitted = false;
        self.view_ready = true;
    }

    /// Begin panning from the pointer, in window pixels. `space` marks a space+left-drag
    /// (D4) against a middle-drag.
    pub(super) fn begin_pan(&mut self, pointer: (f32, f32), space: bool) {
        self.user_took_camera();
        self.pan_gesture = Some(CanvasPan {
            last: pointer,
            moved: false,
            space,
        });
    }

    /// Pan to the pointer: the board follows by the distance since the last move. `false`
    /// when no pan is in progress or the pointer has not moved.
    pub(super) fn pan_to(&mut self, pointer: (f32, f32)) -> bool {
        let Some(pan) = self.pan_gesture.as_mut() else {
            return false;
        };
        let (dx, dy) = (pointer.0 - pan.last.0, pointer.1 - pan.last.1);
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        pan.last = pointer;
        pan.moved = true;
        self.view.pan_by(dx, dy);
        true
    }

    /// End a pan keeping the panned view (D12: Esc commits, never reverts); `true` when
    /// the board actually moved, which is what logs `canvas   panned` once per gesture.
    /// Calling it with no gesture in progress is a harmless `false`, so a mouse-up and a
    /// mouse-up-out (or Esc after the release) cannot double-log.
    pub(super) fn finish_pan(&mut self) -> bool {
        self.pan_gesture.take().is_some_and(|pan| pan.moved)
    }

    /// End a space pan only (the left release and the space release end it; a middle-drag
    /// is ended by its own release): `true` when the board moved.
    pub(super) fn finish_space_pan(&mut self) -> bool {
        if self.pan_gesture.as_ref().is_some_and(|pan| pan.space) {
            self.finish_pan()
        } else {
            false
        }
    }

    /// Pan by a wheel delta (D3 plain/shift wheel): view state only.
    pub(super) fn wheel_pan(&mut self, dx: f32, dy: f32) {
        self.view.pan_by(dx, dy);
        self.user_took_camera();
    }

    /// Zoom by `factor` about a window point (D3 ctrl/cmd+wheel): the point is made
    /// board-local against the measured surface origin first, as `board_point` does.
    pub(super) fn zoom_at_pointer(&mut self, factor: f32, window_x: f32, window_y: f32) {
        let (origin_x, origin_y, _, _) = self.client.get();
        self.view
            .zoom_at(factor, window_x - origin_x, window_y - origin_y);
        self.user_took_camera();
    }

    /// One keyboard zoom step (D10) about the measured client centre. `false` before the
    /// surface has been measured (no centre to zoom about — the first-frame guard).
    pub(super) fn zoom_step_centre(&mut self, factor: f32) -> bool {
        let (_, _, client_w, client_h) = self.client.get();
        if client_w <= 1.0 || client_h <= 1.0 || !client_w.is_finite() || !client_h.is_finite() {
            return false;
        }
        self.view.zoom_at(factor, client_w / 2.0, client_h / 2.0);
        self.user_took_camera();
        true
    }

    /// Fit the whole board to the measured client (D10's `ctrl+0`): the same capped-at-100 %
    /// fit fit-on-open computes, taken manually. `false` before the surface is measured.
    /// Unlike `fit_view_if_needed` this is a user gesture, so it clears `view_fitted`:
    /// later client changes do not re-fit over it.
    pub(super) fn fit_to_window(&mut self) -> bool {
        let (_, _, client_w, client_h) = self.client.get();
        if client_w <= 1.0 || client_h <= 1.0 || !client_w.is_finite() || !client_h.is_finite() {
            return false;
        }
        self.view = match self.content_bbox() {
            None => CanvasViewport::default(),
            Some((min_x, min_y, max_x, max_y)) => {
                CanvasViewport::fit_bbox(min_x, min_y, max_x, max_y, client_w, client_h)
            }
        };
        self.user_took_camera();
        true
    }

    /// The screen rects (board-local pixels) of the cards that carry a rendered face:
    /// text nodes with a face built, except the card being edited (its face is not drawn —
    /// the panel covers it, and the panel rect guards that area). The wheel guard (D3)
    /// reads these: a wheel over one scrolls the face, not the board. In Source mode the
    /// pane clears `faces`, so this is empty there and the wheel pans/zooms as elsewhere.
    pub(super) fn faced_card_rects(&self) -> Vec<(f32, f32, f32, f32)> {
        let editing_id = self.editing.as_ref().map(|edit| edit.id.as_str());
        self.doc
            .nodes
            .iter()
            .filter_map(|node| {
                let id = node.id();
                if editing_id == Some(id) || !self.faces.contains_key(id) {
                    return None;
                }
                let rect = node.rect()?;
                let (left, top) = self.view.to_screen(rect.x as f32, rect.y as f32);
                let (width, height) = self
                    .view
                    .size(rect.width.max(24) as f32, rect.height.max(18) as f32);
                Some((left, top, width, height))
            })
            .collect()
    }

    /// The open editor panel's screen rect (board-local pixels): its card's scaled
    /// footprint (D9), clamped to the 400x200 window-pixel floor and the measured
    /// surface less a 24 px margin — the same numbers the pane draws. The wheel guard
    /// (D3) reads it: a wheel over the panel scrolls the panel, never the board.
    pub(super) fn editing_panel_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let edit = self.editing.as_ref()?;
        let rect = self.rect_of(&edit.id)?;
        let (anchor_x, anchor_y) = self.view.to_screen(rect.x as f32, rect.y as f32);
        let (foot_w, foot_h) = self
            .view
            .size(rect.width.max(24) as f32, rect.height.max(18) as f32);
        let (_, _, client_w, client_h) = self.client.get();
        let panel_w = foot_w.max(400.0).min(if client_w > 48.0 {
            client_w - 24.0
        } else {
            f32::INFINITY
        });
        let panel_h = foot_h.max(200.0).min(if client_h > 48.0 {
            client_h - 24.0
        } else {
            f32::INFINITY
        });
        Some((anchor_x, anchor_y, panel_w, panel_h))
    }

    /// Whether face `id` was last synced at a zoom other than the board's now (D8): the
    /// scale half of the face sync key, beside the exact-text half in
    /// [`Self::face_needs_sync`].
    pub(super) fn face_scale_needs_sync(&self, id: &str) -> bool {
        let synced = self.faces.get(id).map(|face| face.synced_scale);
        face_scale_needing_sync(synced, self.view.scale_or_one())
    }

    /// Record that face `id` has been seen at the board's current zoom.
    pub(super) fn mark_face_scale_synced(&mut self, id: &str) {
        let scale = self.view.scale_or_one();
        if let Some(face) = self.faces.get_mut(id) {
            face.synced_scale = scale;
        }
    }

    /// The board box `(min_x, min_y, max_x, max_y)` in board pixels over every node that
    /// draws, known frames at their real size and unknown placeholders at their raw
    /// rounded size (the numbers the pane reads). `None` on an empty board. This is the
    /// box fit-on-open fits; edges do not extend it.
    pub(super) fn content_bbox(&self) -> Option<(f32, f32, f32, f32)> {
        let mut bbox: Option<(f32, f32, f32, f32)> = None;
        let mut grow = |x: f32, y: f32, w: f32, h: f32| {
            let (x2, y2) = (x + w.max(0.0), y + h.max(0.0));
            bbox = Some(match bbox {
                None => (x, y, x2, y2),
                Some((min_x, min_y, max_x, max_y)) => {
                    (min_x.min(x), min_y.min(y), max_x.max(x2), max_y.max(y2))
                }
            });
        };
        for node in &self.doc.nodes {
            match node {
                CanvasNode::Unknown(value) => {
                    let number = |key: &str, fallback: f64| {
                        value
                            .get(key)
                            .and_then(|v| v.as_f64())
                            .map(|v| v.round())
                            .unwrap_or(fallback)
                    };
                    grow(
                        number("x", 0.0) as f32,
                        number("y", 0.0) as f32,
                        number("width", CANVAS_CARD_WIDTH as f64) as f32,
                        number("height", CANVAS_CARD_HEIGHT as f64) as f32,
                    );
                }
                _ => {
                    if let Some(rect) = node.rect() {
                        grow(
                            rect.x as f32,
                            rect.y as f32,
                            rect.width as f32,
                            rect.height as f32,
                        );
                    }
                }
            }
        }
        bbox
    }

    /// Decide this board's first view if it is still undecided (D2): fit the content to
    /// the measured client, capped at 100 %, an empty board at the identity view. Runs
    /// on the first frame whose prepaint measured the board surface; until then the
    /// identity view stands and nothing is decided. A view restored from the store
    /// arrives with `view_ready` set (and `view_fitted` clear) and is never fitted
    /// over. A view fit-on-open computed re-fits when the measured client size
    /// changes (the first paint can catch a transient surface size before sibling
    /// chrome settles), until a pan/zoom gesture clears `view_fitted`. Returns
    /// whether it fitted.
    pub(super) fn fit_view_if_needed(&mut self) -> bool {
        if self.view_ready && !self.view_fitted {
            return false;
        }
        let (_, _, client_w, client_h) = self.client.get();
        if client_w <= 1.0 || client_w.is_nan() || client_h <= 1.0 || client_h.is_nan() {
            return false;
        }
        if self.view_ready && self.fit_client_w == client_w && self.fit_client_h == client_h {
            return false;
        }
        self.view = match self.content_bbox() {
            None => CanvasViewport::default(),
            Some((min_x, min_y, max_x, max_y)) => {
                CanvasViewport::fit_bbox(min_x, min_y, max_x, max_y, client_w, client_h)
            }
        };
        self.view_ready = true;
        self.view_fitted = true;
        self.fit_client_w = client_w;
        self.fit_client_h = client_h;
        true
    }

    /// A window point in board pixels: subtract the board surface's measured origin,
    /// then undo the view. (Zoom-at-pointer keeps the screen point instead — `zoom_at`
    /// needs it — so this stays a test/helper conversion for now.)
    #[allow(dead_code)]
    pub(super) fn board_point(&self, window_x: f32, window_y: f32) -> (f32, f32) {
        let (origin_x, origin_y, _, _) = self.client.get();
        self.view.to_board(window_x - origin_x, window_y - origin_y)
    }
}

/// A frontmatter value as a single line for the Bases table (item 13).
pub(super) fn property_text(value: &regolith_markdown_syntax::PropertyValue) -> String {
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
pub(super) struct PanelState {
    pub(super) rows: Vec<PanelRow>,
    pub(super) selected: Option<usize>,
    /// D260: the Bases surface as a table, and its sort (`None` column = the Note column; `true` = ascending).
    pub(super) table: Option<crate::surfaces::BasesTable>,
    pub(super) sort: Option<(Option<usize>, bool)>,
}

/// The state of an attachment tab (item 4): a non-note file from the vault, shown on its own rather than buried
/// in the file tree or rendered as a note.
pub(super) struct AttachmentState {
    pub(super) path: VaultPath,
    pub(super) bytes: Vec<u8>,
    pub(super) error: Option<String>,
}

/// The state of the Trash tab (item 8).
#[derive(Default)]
pub(super) struct TrashState {
    pub(super) entries: Vec<crate::trash::TrashEntry>,
    pub(super) selected: Option<usize>,
    /// D260: when the Empty trash button was first clicked; a second click within four seconds empties it.
    pub(super) empty_armed: Option<std::time::Instant>,
}

/// The state of an open version-history tab (item 1): the note being inspected, the view whose buffer a
/// restore replaces, the entries and the selected version's read-only preview.
pub(super) struct HistoryState {
    pub(super) path: VaultPath,
    pub(super) source_view: ViewId,
    pub(super) entries: Vec<regolith_markdown_vcs::HistoryEntry>,
    /// Show the automatic saves under the versions (D268). Off by default: versions are the history
    /// people read, and a save every 30 s would bury them.
    pub(super) show_saves: bool,
    /// Which display of the same versions is shown (D268 §8.5): the grouped list or the timeline.
    pub(super) view: HistoryView,
    /// The notes changed between two adjacent versions, cached by `(from, to)`; `from` is `None`
    /// for the oldest version (the empty tree). Read-only data for the timeline's hover text.
    pub(super) diffs:
        std::collections::BTreeMap<(Option<String>, String), Result<Vec<String>, String>>,
    /// A failed list read is not an empty history.
    pub(super) load_error: Option<String>,
    pub(super) selected: Option<usize>,
    pub(super) preview: Option<String>,
    /// A failed preview read is not a version with no text.
    pub(super) preview_error: Option<String>,
}

/// The two views of one note's versions: rows grouped by day, and the timeline over the same
/// versions (D268 §8.5). Both read `HistoryEntry`; neither changes the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HistoryView {
    /// The default: rows grouped by day, each naming its time and summary.
    List,
    /// One vertical axis with a day band, a tick per version, and the changed notes on hover.
    Timeline,
}

/// Policy refusals are reported by the session's `VcsRefused` event. The pane still makes a failed read
/// visible without logging or presenting it as a successful empty result.
pub(super) fn history_read_error(action: &str, error: &WorkspaceError) -> String {
    match error {
        WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)) => {
            "Git history is unavailable.".to_string()
        }
        // D269: the history layer puts the sentence meant for the user in `Git`, so show it rather
        // than its `Debug` form; the pin refusal ("version history is off ...") reaches the status
        // bar this way.
        WorkspaceError::Vcs(VcsError::Git(message)) => message.clone(),
        other => format!("Could not {action} version history: {other:?}"),
    }
}

/// A top-level menu (A2). Menus are visible so the app's commands are discoverable, not only bound to keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuId {
    File,
    Edit,
    Insert,
    View,
    /// MENU-2 item 7 (D287): the graph has its own heading, one row group, no nested submenu.
    Graph,
    Note,
    Vault,
    Settings,
}

/// One of the two save toggles in the top row (2026-12-10). They are exclusive: turning one on turns
/// the other off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveToggle {
    Autosave,
    Instant,
}

/// What a tab shows. A view (graph, PDF, and later settings/history/trash) is a first-class tab, not a mode
/// that replaces the note (owner order 2026-11-23; `/workspace/UNFINISHED_WORK.md` A1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum TabView {
    #[default]
    Note,
    Graph,
    Pdf,
    History,
    Trash,
    Attachment,
    Tags,
    Tasks,
    Templates,
    Bases,
    Canvas,
    ImageEditor,
    Ocr,
    /// A read-only note reached through an ordinary link to a Markdown file on disk (D172).
    CrossVault,
    /// An editable Markdown file outside every vault (D279, REQ-WIN-12). It has no document, no
    /// session and no layout entry; the window's `LooseState` owns its text and save.
    Loose,
    /// The native visual Mermaid editor (D164).
    MermaidEditor,
    /// An Excalidraw scene viewed natively (D161, D165).
    Excalidraw,
    /// A draw.io SVG or raw file viewed natively (D163).
    Drawio,
    /// The standing tab left when the last tab closes (TABS-1): no document, not drawn in the tab
    /// strip, never saved in the layout and never closable. It exists so the window keeps one
    /// active tab for the editor accessors and draws the "No note open" start surface.
    Start,
}

/// SET-6: one page of the Settings popup. Each settings section is a page of its own; the rail on
/// the left switches between them and Up/Down walk the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsPage {
    #[default]
    Appearance,
    Editor,
    Vault,
    History,
    Help,
}

impl SettingsPage {
    pub(super) const ALL: [SettingsPage; 5] = [
        SettingsPage::Appearance,
        SettingsPage::Editor,
        SettingsPage::Vault,
        SettingsPage::History,
        SettingsPage::Help,
    ];

    pub(super) fn index(self) -> usize {
        SettingsPage::ALL
            .iter()
            .position(|page| *page == self)
            .unwrap_or(0)
    }

    /// The catalog key of the page's title and rail row.
    pub(super) fn label_key(self) -> &'static str {
        match self {
            SettingsPage::Appearance => "settings.appearance_section",
            SettingsPage::Editor => "settings.editor_section",
            SettingsPage::Vault => "settings.vault_section",
            SettingsPage::History => "settings.history_section",
            SettingsPage::Help => "settings.help_section",
        }
    }

    pub(super) fn next(self) -> Self {
        SettingsPage::ALL[(self.index() + 1) % SettingsPage::ALL.len()]
    }

    pub(super) fn prev(self) -> Self {
        SettingsPage::ALL[(self.index() + SettingsPage::ALL.len() - 1) % SettingsPage::ALL.len()]
    }
}

/// One tab: its note, its editor (with its own undo history and caret), whether its text has unsaved changes, and
/// its scroll position (REQ-WIN-2, BV-2).
pub(super) struct NoteTab {
    pub(super) open: Option<OpenNote>,
    pub(super) editor: Entity<EditorState>,
    pub(super) scroll: ScrollHandle,
    /// The PDF in this tab's pane, while another tab is active (REQ-WIN-5; the active tab's is `RootView::pdf`).
    pub(super) pdf: Option<PdfPane>,
    /// The graph in this tab's pane, while another tab is active (A1). The active tab's is `RootView::graph`.
    pub(super) graph: Option<GraphView>,
    /// This tab's version-history state, while another tab is active (item 1).
    pub(super) history: Option<HistoryState>,
    /// This tab's Trash state, while another tab is active (item 8).
    pub(super) trash: Option<TrashState>,
    /// This tab's attachment state, while another tab is active (item 4).
    pub(super) attachment: Option<AttachmentState>,
    /// This tab's diagram document, while another tab is active (D151, D163, D164).
    pub(super) diagram: Option<crate::diagramtab::DiagramState>,
    /// This tab's canvas board, while another tab is active (ticket §12, Q2 a). The active tab's is
    /// `RootView::canvas`, so two boards open at once behave like two notes.
    pub(super) canvas: Option<CanvasTab>,
    /// This tab's navigation-panel rows, while another tab is active (items 21/22/25).
    pub(super) panel: Option<PanelState>,
    /// This tab's read-only cross-vault note, while another tab is active (D172, D180 audit).
    pub(super) foreign: Option<ForeignNoteState>,
    /// This tab's editable loose file, while another tab is active (D279, REQ-WIN-12).
    pub(super) loose: Option<LooseState>,
    /// What this tab shows (A1).
    pub(super) view: TabView,
    /// This tab's folded outline entries, while another tab is active (the active tab's is `RootView::collapsed`).
    pub(super) collapsed: BTreeSet<Vec<usize>>,
}

/// The steps a graph is laid out with when it opens (REQ-GRPH-3).
pub(super) const GRAPH_STEPS: u32 = 300;
/// How often an open graph brings the index up to date with the folder (REQ-GRPH-4). `[A]`.
pub(super) const GRAPH_CHECK_EVERY: Duration = Duration::from_secs(5);
/// The map's size in pixels, and the margin kept around the nodes.
pub(super) const MAP_WIDTH: f32 = 960.0;
pub(super) const MAP_HEIGHT: f32 = 640.0;
pub(super) const MAP_MARGIN: f32 = 40.0;

/// A command listed in the palette and the toolbar (REQ-CMD-1, REQ-CMD-2).
pub(super) fn command(id: &str, label: &str, binding: Option<&str>) -> CommandSpec {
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
pub(super) fn graph_registry() -> (Box<dyn Registry>, Arc<AtomicUsize>) {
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
    // MENU-3: submenu rows are rows too; a leaf already registered by the formatting or block
    // list above keeps its existing spec, so the palette lists each command once.
    let catalog = english_catalog();
    let mut seen: HashSet<String> = specs.iter().map(|s| s.id.clone()).collect();
    for (id, _) in RootView::menu_rows() {
        if !seen.insert(id.to_string()) {
            continue;
        }
        let label = lookup(&catalog, id).unwrap_or(id).to_string();
        specs.push(command(id, &label, None));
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
pub(super) enum GraphDrag {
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
pub(super) struct GraphView {
    pub(super) data: GraphData,
    /// Where each node is, from the last layout that finished (REQ-GRPH-3).
    pub(super) positions: Positions,
    pub(super) hovered: Option<String>,
    pub(super) list: bool,
    /// Which notes the graph shows: the whole vault or the neighbourhood of one (REQ-GRPH-2).
    pub(super) scope: graphview::Scope,
    /// Counts layout requests, so a layout that finishes late is not applied over a newer one (REQ-GRPH-4).
    pub(super) generation: u64,
    /// Stops the layout that is running, when a newer one starts or the graph closes (REQ-GRPH-3).
    pub(super) cancel: CancelToken,
    /// A layout is running on a worker thread (REQ-GRPH-3).
    pub(super) pending: bool,
    /// Pan and zoom of the map (REQ-GRPH-6).
    pub(super) viewport: Viewport,
    /// Nodes the user dragged, in layout units. They are kept across refreshes (REQ-GRPH-6).
    pub(super) pins: std::collections::BTreeMap<String, Point>,
    /// The node the keyboard steps around, and the node it is on (REQ-GRPH-8).
    pub(super) anchor: Option<String>,
    pub(super) focus: Option<String>,
    /// The drag in progress, if any (REQ-GRPH-6).
    pub(super) drag: Option<GraphDrag>,
    /// The index version the graph was last built from (REQ-GRPH-4).
    pub(super) index_version: u64,
    /// The map surface's size as last laid out (D254, SURF-5). The surface fills the pane; nodes,
    /// links, pan and zoom all work in these pixels, so a link always ends on its node. Starts at
    /// `MAP_WIDTH` x `MAP_HEIGHT` until the first frame measures it.
    pub(super) map_size: Rc<Cell<(f32, f32)>>,
    /// What the user chose to show (REQ-GRPH-1).
    pub(super) filter: graphfilter::FilterState,
    /// The large-graph default, when it applied to the last build (REQ-GRPH-7).
    pub(super) notice: Option<LargeGraphNotice>,
    /// The note under the pointer and its first lines, for the hover preview (REQ-GRPH-6).
    pub(super) preview: Option<(String, String)>,
    /// The text and tag filter boxes, made the first time the filter row opens (D95).
    pub(super) text_box: Option<Entity<TextBox>>,
    pub(super) tag_box: Option<Entity<TextBox>>,
    /// Whether the filter row is showing.
    pub(super) filters_open: bool,
}

/// Lays a graph out from the previous positions, so nodes that stay keep their place (REQ-GRPH-3, REQ-GRPH-4).
/// Runs on a worker thread; the layout object is created and dropped there.
pub(super) fn layout_positions(
    data: &GraphData,
    previous: &Positions,
    cancel: &CancelToken,
) -> Positions {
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
pub(super) fn read_layout_cache(root: &std::path::Path, key: &str) -> Option<Positions> {
    let text = std::fs::read_to_string(root.join(graphnav::layout_cache_rel_path(key))).ok()?;
    let positions = positions_from_text(&text);
    (!positions.is_empty()).then_some(positions)
}

/// Writes a finished layout to the cache (REQ-GRPH-7). A failure is ignored: the cache is disposable.
pub(super) fn write_layout_cache(root: &std::path::Path, key: &str, positions: &Positions) {
    let path = root.join(graphnav::layout_cache_rel_path(key));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, positions_to_text(positions));
}

/// The block settings for a vault (REQ-BLK-3, REQ-QRY-7): the drawing timeout and the default row limit. The vault's
/// `.regolith/settings.toml` is read first, then the user's `settings.toml`, then the defaults. A file that is absent is
/// normal; a file that does not parse is logged and skipped.
pub(super) fn load_block_settings(root: &std::path::Path, log: &AppLog) -> (Duration, usize) {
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
pub(super) fn window_point(p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_diagram_view::canvas::CanvasDoc;
    use regolith_markdown_vault_core::VaultPath;

    fn board(source: &str) -> CanvasTab {
        CanvasTab::new(
            Some(VaultPath::new("boards/Plan.canvas").expect("a vault path")),
            CanvasDoc::parse(source).expect("the fixture board reads"),
        )
    }

    /// C1: a `.canvas` file opens one board per tab, the pane draws the document's own frames, and
    /// the board's edits act on those nodes and ids, not on an index into a window-wide list.
    #[test]
    fn req_canvas_1_a_board_opens_per_tab_and_draws_its_nodes() {
        let mut first = board(
            r#"{
              "nodes": [
                {"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"},
                {"id":"b","type":"text","x":200,"y":0,"width":150,"height":70,"text":"two"}
              ],
              "edges": [{"id":"e","fromNode":"a","toNode":"b","toEnd":"arrow"}]
            }"#,
        );
        let second = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"other"}]}"#,
        );

        // Two tabs hold two independent boards.
        let added = first.add_card();
        assert_eq!(first.doc.nodes.len(), 3);
        assert_eq!(
            second.doc.nodes.len(),
            1,
            "a card added to one board must stay off the other"
        );
        assert_eq!(added, 1, "the log line still counts from 1");

        // Node ids stay unique after adding cards, even when the file already used `card-1`.
        first.add_card();
        let mut ids: Vec<&str> = first.doc.nodes.iter().map(CanvasNode::id).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), total, "every node id is unique: {ids:?}");

        // Deleting a node removes it and the edges that touch it.
        first.selected = Some("a".to_string());
        assert_eq!(first.delete_selected().as_deref(), Some("a"));
        assert!(first.doc.nodes.iter().all(|node| node.id() != "a"));
        assert!(
            first
                .doc
                .edges
                .iter()
                .all(|edge| edge.from_node != "a" && edge.to_node != "a"),
            "the deleted node's edge went with it"
        );

        // The pane reads the document's board-pixel frames, not window pixels of its own.
        let rect = first.rect_of("b").expect("the remaining card has a frame");
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (200, 0, 150, 70));

        // A `.canvas` path routes through the same extension test `open_attachment` uses.
        assert!(is_canvas_path("boards/Plan.canvas"));
        assert!(is_canvas_path("BOARDS/PLAN.CANVAS"));
        assert!(!is_canvas_path("boards/Plan.md"));
        assert!(!is_canvas_path("boards/Plan.canvas.md"));
        assert!(!is_canvas_path("boards/canvas"));
    }

    /// The board's file as it was read: the document `open_canvas_file` parsed, written out again. The
    /// write path is the session's and cannot be reached from a unit test, so a plan is checked
    /// against what the file is supposed to hold.
    fn on_disk(tab: &CanvasTab) -> Option<Result<String, String>> {
        Some(Ok(tab
            .saved_doc
            .as_ref()
            .expect("a board read from a file remembers what it read")
            .to_json_string()))
    }

    /// C2 (Q10): a save serialises the document this tab holds, and what it writes reads back as the
    /// same board. The write itself goes through the session and cannot be reached from here, so the
    /// test pins the plan's bytes and the rule that produces them; the session's own write path is
    /// covered by the workspace acceptance tests and the app's real-window runs.
    #[test]
    fn req_canvas_2_a_save_writes_the_board_that_was_read() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        tab.add_card();
        let plan = tab.save_plan(on_disk(&tab));
        let text = match plan {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a dirty board with an unchanged file is written: {other:?}"),
        };
        assert_eq!(
            text,
            tab.doc.to_json_string(),
            "the bytes are the document's own serialisation"
        );
        let written = CanvasDoc::parse(&text).expect("what a save writes is readable");
        assert_eq!(written, tab.doc, "the round trip keeps the board");
        assert_eq!(written.nodes.len(), 2);
        assert!(
            text.contains("\"card-1\"") && text.contains("\"New card\""),
            "the new card is in the file: {text}"
        );
    }

    /// C2 (Q10): a board nobody changed is clean and is not written again.
    #[test]
    fn req_canvas_2_an_unchanged_board_is_clean_and_writes_nothing() {
        let tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}],
                "edges":[{"id":"e","fromNode":"a","toNode":"a"}]}"#,
        );
        assert!(!tab.is_dirty(), "a board just read is what the file holds");
        assert_eq!(
            tab.save_plan(on_disk(&tab)),
            CanvasSavePlan::Clean,
            "Save on a clean board writes nothing"
        );
    }

    /// C2 (Q10, ticket §6): a board whose file changed on disk is not overwritten; it keeps its edits
    /// and stays dirty, which is what the dot and the conflict status report.
    #[test]
    fn req_canvas_2_a_board_changed_on_disk_is_not_overwritten() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        tab.add_card();
        let theirs = Some(Ok(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"theirs"}]}"#
                .to_string(),
        ));
        let plan = tab.save_plan(theirs);
        assert!(
            matches!(&plan, CanvasSavePlan::Conflict(_)),
            "an outside change is refused, not merged: {plan:?}"
        );
        assert!(tab.is_dirty(), "a refused save keeps the board dirty");

        // A damaged file on disk is refused for the same reason: writing over it would lose whatever
        // another tool left there.
        let damaged = Some(Ok("{ \"nodes\": [ ".to_string()));
        assert!(matches!(
            tab.save_plan(damaged),
            CanvasSavePlan::Conflict(_)
        ));
        // A file that could not be read at all is also not a licence to write.
        assert!(matches!(
            tab.save_plan(Some(Err("denied".to_string()))),
            CanvasSavePlan::Conflict(_)
        ));
    }

    /// C2 (Q10): a successful write is what clears the unsaved state, and only that. A failed save
    /// (the conflict above) leaves it set, so the dot cannot claim a file that was never written.
    #[test]
    fn req_canvas_2_a_failed_save_stays_dirty() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        assert!(!tab.is_dirty(), "a board just read is clean");
        tab.add_card();
        assert!(tab.is_dirty());

        // The file now holds a board this tab never read, so the save is refused and nothing marked
        // the board saved.
        let theirs = Some(Ok(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"theirs"}]}"#
                .to_string(),
        ));
        assert!(matches!(tab.save_plan(theirs), CanvasSavePlan::Conflict(_)));
        assert!(tab.is_dirty(), "a refused save leaves the dot on");

        // The write the session reports as saved is the one that clears it.
        tab.mark_saved();
        assert!(!tab.is_dirty());
        assert_eq!(tab.save_plan(on_disk(&tab)), CanvasSavePlan::Clean);
    }

    /// C2 (Q10, ticket §6): the Canvas command's board has no file, so Save never invents one. It is
    /// refused with a reason and stays in memory until C4 creates a board file on request.
    #[test]
    fn req_canvas_2_an_unsaved_board_refuses_to_save() {
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        assert!(!tab.is_dirty(), "the empty unsaved board is not a change");
        tab.add_card();
        assert!(tab.is_dirty(), "the card is not on any file");
        assert_eq!(
            tab.save_plan(on_disk(&tab)),
            CanvasSavePlan::NoFile,
            "a board with no path is never written, even when it has changes"
        );
        assert!(tab.is_dirty(), "and it stays unsaved");
    }

    /// C2 (Q9): undo restores the document as it stood before the change, and redo brings the change
    /// back. The whole document is remembered, so this holds for every structural edit alike.
    #[test]
    fn req_canvas_2_undo_restores_the_document_and_redo_returns() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        let before = tab.doc.clone();
        tab.add_card();
        let after = tab.doc.clone();
        assert_ne!(before, after);
        assert!(tab.can_undo() && !tab.can_redo());

        assert!(tab.undo(), "there is a step to undo");
        assert_eq!(tab.doc, before, "undo puts the board back");
        assert!(tab.can_redo());

        assert!(tab.redo(), "there is a step to redo");
        assert_eq!(tab.doc, after, "redo returns the change");
        assert!(!tab.redo(), "nothing left to redo");
        let mut untouched = CanvasTab::new(None, CanvasDoc::default());
        assert!(
            !untouched.undo(),
            "a board with no history has nothing to undo"
        );

        // A new change after an undo drops the redo steps: they no longer follow from this board.
        tab.undo();
        tab.add_card();
        assert!(!tab.can_redo());
    }

    /// C2 (Q9): deleting a card also deletes the edges that touched it, so an undo that only put the
    /// node back would leave them gone. The snapshot is the whole document, so they come back.
    #[test]
    fn req_canvas_2_undoing_a_delete_restores_its_edges() {
        let mut tab = board(
            r#"{
              "nodes": [
                {"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"},
                {"id":"b","type":"text","x":200,"y":0,"width":150,"height":70,"text":"two"}
              ],
              "edges": [{"id":"e","fromNode":"a","toNode":"b","toEnd":"arrow","label":"because"}]
            }"#,
        );
        let before = tab.doc.clone();
        tab.selected = Some("a".to_string());
        assert_eq!(tab.delete_selected().as_deref(), Some("a"));
        assert!(tab.doc.edges.is_empty(), "the delete took the edge with it");

        assert!(tab.undo());
        assert_eq!(tab.doc, before, "the card and its edge are back");
        assert_eq!(tab.doc.edges.len(), 1);
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("because"));
        assert_eq!(
            tab.selected.as_deref(),
            Some("a"),
            "the undone card is selected again"
        );

        assert!(tab.redo());
        assert!(tab.doc.nodes.iter().all(|node| node.id() != "a"));
        assert!(tab.doc.edges.is_empty(), "redo deletes it again");
    }

    /// C2 (Q9, Q2 a): the history belongs to the tab, so undoing on one board cannot change another.
    #[test]
    fn req_canvas_2_undo_is_per_tab() {
        let mut first = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        let mut second = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"other"}]}"#,
        );
        let second_before = second.doc.clone();
        first.add_card();
        let first_after = first.doc.clone();

        assert!(first.undo(), "the first board has a step");
        assert_eq!(first.doc.nodes.len(), 1);
        assert_eq!(
            second.doc, second_before,
            "the second board is untouched by the first board's undo"
        );

        // The second board's own history is still empty: nothing of the first board's leaked in.
        assert!(!second.can_undo());
        assert!(!second.undo());

        assert!(first.redo());
        assert_eq!(first.doc, first_after);
    }

    /// C2 (Q9): the history is bounded, so a long session cannot grow without limit. The oldest step
    /// is the one dropped.
    #[test]
    fn req_canvas_2_the_history_is_bounded() {
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        for _ in 0..(CANVAS_UNDO_LIMIT + 5) {
            tab.add_card();
        }
        assert_eq!(tab.undo.len(), CANVAS_UNDO_LIMIT);
        let mut undone = 0;
        while tab.undo() {
            undone += 1;
        }
        assert_eq!(undone, CANVAS_UNDO_LIMIT);
        assert_eq!(
            tab.doc.nodes.len(),
            5,
            "the five steps past the bound cannot be undone, which is the bound's trade"
        );
    }

    /// C2 (§7 Q3): committing a card edit writes the node's text, is one board undo step and
    /// makes the board dirty, so the save machinery sees it with no extra plumbing.
    #[test]
    fn req_canvas_2_a_card_text_edit_writes_the_node_and_pushes_one_undo_step() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        assert!(!tab.is_dirty(), "a board just read is clean");
        assert!(!tab.can_undo(), "and has no history yet");

        assert!(tab.set_card_text("a", "rewritten"), "the edit is taken");
        let CanvasNode::Text(node) = &tab.doc.nodes[0] else {
            panic!("node a is still the text card it was read as");
        };
        assert_eq!(node.text, "rewritten", "the node's text is the edited text");
        assert_eq!(tab.undo.len(), 1, "one card edit is one undo step");
        assert!(
            tab.is_dirty(),
            "the board differs from the file it was read from"
        );

        assert!(tab.undo(), "the step can be undone");
        let CanvasNode::Text(node) = &tab.doc.nodes[0] else {
            panic!("undo keeps node a a text card");
        };
        assert_eq!(node.text, "one", "undo restores the text as read");
        assert!(!tab.is_dirty(), "and the board is the file's board again");

        assert!(tab.redo(), "redo brings the edit back");
        let CanvasNode::Text(node) = &tab.doc.nodes[0] else {
            panic!("redo keeps node a a text card");
        };
        assert_eq!(node.text, "rewritten");
    }

    /// C2 (§7 Q3): closing a card editor without changing anything is not a step and not
    /// dirty — the same discipline as a drag that never moved.
    #[test]
    fn req_canvas_2_an_unchanged_card_text_edit_is_not_a_step_and_stays_clean() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        assert!(
            !tab.set_card_text("a", "one"),
            "identical text is no edit at all"
        );
        let CanvasNode::Text(node) = &tab.doc.nodes[0] else {
            panic!("node a is still the text card it was read as");
        };
        assert_eq!(node.text, "one", "the text is as read");
        assert!(!tab.can_undo(), "no undo step was pushed");
        assert!(!tab.undo(), "so there is nothing to undo");
        assert!(!tab.is_dirty(), "and the board stays the file's board");
    }

    /// C2 (§7 Q3): only a text card takes edited text. A missing id and a file card are
    /// refused without a step, a change or a dirty board.
    #[test]
    fn req_canvas_2_a_text_edit_on_a_missing_or_file_node_changes_nothing() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"},
                {"id":"f","type":"file","x":200,"y":0,"width":150,"height":70,"file":"notes/Plan.md"}
              ]}"#,
        );
        let before = tab.doc.clone();

        assert!(!tab.set_card_text("missing", "rewritten"), "no such node");
        assert!(
            !tab.set_card_text("f", "rewritten"),
            "a file card has no card text to write"
        );

        assert_eq!(tab.doc, before, "neither refusal touched the board");
        assert!(!tab.can_undo(), "neither refusal pushed a step");
        assert!(!tab.is_dirty(), "and the board stays clean");
        let CanvasNode::Text(node) = &tab.doc.nodes[0] else {
            panic!("node a is still the text card it was read as");
        };
        assert_eq!(node.text, "one");
        assert!(
            matches!(tab.doc.nodes[1], CanvasNode::File(_)),
            "node f is still the file card it was read as"
        );
    }

    /// Rendered-face spike (req_canvas_3): a missing face needs a sync, a synced face does not,
    /// and a text change makes only that face stale — the pane's whole resync rule in one pure
    /// decision, so commit/undo/redo reach the face with no hook at any of those sites. NOT RUN
    /// in the spike session (no cargo there); the main session runs it.
    #[test]
    fn req_canvas_3_1_a_missing_or_stale_face_needs_a_sync_and_a_synced_face_does_not() {
        assert_eq!(
            face_text_needing_sync("one", None),
            Some("one".to_string()),
            "no face yet: load the card's text"
        );
        assert_eq!(
            face_text_needing_sync("one", Some("one")),
            None,
            "the face already shows this text: nothing to load"
        );
        assert_eq!(
            face_text_needing_sync("two", Some("one")),
            Some("two".to_string()),
            "the card moved on (commit or undo): reload the face"
        );
    }

    /// Rendered-face spike (req_canvas_3): an empty or blank text card gets no face — it keeps
    /// today's `"(empty card)"` label and spends no editor entity.
    #[test]
    fn req_canvas_3_2_an_empty_or_blank_text_card_gets_no_face() {
        assert_eq!(face_text_needing_sync("", None), None);
        assert_eq!(face_text_needing_sync("  \n\t ", None), None);
        let tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":""},
                {"id":"b","type":"text","x":200,"y":0,"width":150,"height":70,"text":"two"}
              ]}"#,
        );
        assert_eq!(
            tab.face_needs_sync("a"),
            None,
            "the blank card takes no face"
        );
        assert_eq!(
            tab.face_needs_sync("b"),
            Some("two".to_string()),
            "its non-blank neighbour does"
        );
        assert_eq!(face_wanted_ids(&tab.doc), vec!["b".to_string()]);
    }

    /// Rendered-face spike (req_canvas_3): only non-empty text cards are wanted as faces, so a
    /// deleted or file card's face is pruned (`retain_faces` keeps exactly the wanted ids) and
    /// a missing or file id never asks for a sync.
    #[test]
    fn req_canvas_3_3_only_nonempty_text_cards_are_wanted_as_faces() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"},
                {"id":"f","type":"file","x":200,"y":0,"width":150,"height":70,"file":"notes/Plan.md"},
                {"id":"t","type":"text","x":400,"y":0,"width":150,"height":70,"text":" "}
              ]}"#,
        );
        assert_eq!(face_wanted_ids(&tab.doc), vec!["a".to_string()]);
        assert_eq!(
            tab.face_needs_sync("f"),
            None,
            "a file card has no face text"
        );
        assert_eq!(
            tab.face_needs_sync("missing"),
            None,
            "no such node, no face"
        );
        tab.retain_faces();
        assert!(tab.faces.is_empty(), "pruning an empty map changes nothing");
    }

    /// Block plumbing (req_canvas_4): a provider asking on every layout records its host
    /// once per card, and distinct hosts (tab editor, floating card editor, a named face)
    /// are all kept, in asking order — the tick wakes each asking host once per batch.
    /// NOT RUN in the plumbing session (no cargo there); the main session runs it.
    #[test]
    fn req_canvas_4_1_a_block_host_is_recorded_once_per_card() {
        use std::collections::HashMap;
        let mut hosts: HashMap<String, Vec<BlockHost>> = HashMap::new();
        record_block_host(&mut hosts, "card-1", BlockHost::Tab);
        record_block_host(&mut hosts, "card-1", BlockHost::Tab);
        record_block_host(&mut hosts, "card-1", BlockHost::Face("a".to_string()));
        record_block_host(&mut hosts, "card-1", BlockHost::Face("a".to_string()));
        record_block_host(&mut hosts, "card-1", BlockHost::CardEditor);
        record_block_host(&mut hosts, "card-2", BlockHost::Face("a".to_string()));
        assert_eq!(
            hosts["card-1"],
            vec![
                BlockHost::Tab,
                BlockHost::Face("a".to_string()),
                BlockHost::CardEditor,
            ],
            "repeated layouts of one host do not multiply its wake-up"
        );
        assert_eq!(
            hosts["card-2"],
            vec![BlockHost::Face("a".to_string())],
            "another card keeps its own asking hosts"
        );
        assert!(
            !hosts.contains_key("card-3"),
            "never asked for, never recorded"
        );
    }

    /// Block plumbing (req_canvas_4): on a canvas tab only the jump arm is refused before
    /// it runs — it would land in the dormant tab editor. Open and Toggle act on the row's
    /// own note by path and are never refused here; off a canvas tab nothing is refused.
    /// NOT RUN in the plumbing session (no cargo there); the main session runs it.
    #[test]
    fn req_canvas_4_2_only_a_jump_is_refused_on_a_canvas_tab() {
        assert!(block_action_refused_on_canvas(BlockActionKind::Jump, true));
        assert!(!block_action_refused_on_canvas(
            BlockActionKind::Jump,
            false
        ));
        assert!(!block_action_refused_on_canvas(BlockActionKind::Open, true));
        assert!(!block_action_refused_on_canvas(
            BlockActionKind::Open,
            false
        ));
        assert!(!block_action_refused_on_canvas(
            BlockActionKind::Toggle,
            true
        ));
        assert!(!block_action_refused_on_canvas(
            BlockActionKind::Toggle,
            false
        ));
    }

    /// Block plumbing (req_canvas_4): the queued-action arms map to the kinds the
    /// canvas-tab ruling decides on, and a board with no faces has no face editor to
    /// restyle. NOT RUN in the plumbing session (no cargo there); the main session runs it.
    #[test]
    fn req_canvas_4_3_action_kinds_map_from_the_queued_arms() {
        use crate::blockviews::CardAction;
        use regolith_markdown_blocks::query::RowTarget;
        assert_eq!(
            block_action_kind(&CardAction::Jump(12)),
            BlockActionKind::Jump
        );
        assert_eq!(
            block_action_kind(&CardAction::Open(RowTarget::Note {
                path: "notes/a.md".to_string(),
            })),
            BlockActionKind::Open
        );
        let tab = board(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":150,"height":70,"text":"one"}]}"#,
        );
        assert!(
            tab.face_editors().is_empty(),
            "no face built yet: a restyle has nothing to push"
        );
    }

    /// Interactive faces (req_canvas_5): the pure routing rulings — which source a link
    /// resolves from once the first-vault-file fallback is gone, when a bare name is
    /// vault-wide unique, which face-origin block actions are refused, the Reading-mode
    /// checkbox gate, and the sidebar-outline refusal on a canvas tab. NOT RUN in the
    /// interactive-face session (no cargo there); the main session runs them.
    #[test]
    fn req_canvas_5_1_link_base_is_the_open_note_else_the_board_else_none() {
        let note = VaultPath::new("notes/Home.md").unwrap();
        let board = VaultPath::new("boards/Main.canvas").unwrap();
        assert_eq!(
            link_resolution_base(Some(&note), Some(&board)).as_ref(),
            Some(&note),
            "a note's own links resolve from the note, as before"
        );
        assert_eq!(
            link_resolution_base(None, Some(&board)).as_ref(),
            Some(&board),
            "a canvas tab's links resolve from the board file, vault-wide by name"
        );
        assert_eq!(
            link_resolution_base(None, None),
            None,
            "an unsaved board with no note open has no source path (never the first file)"
        );
    }

    #[test]
    fn req_canvas_5_2_vault_wide_name_match_needs_exactly_one_file() {
        let files = vec![
            VaultPath::new("Welcome.md").unwrap(),
            VaultPath::new("notes/Welcome.md").unwrap(),
            VaultPath::new("notes/Other.md").unwrap(),
        ];
        assert_eq!(
            vault_wide_name_match(&files, "Other")
                .as_ref()
                .map(|p| p.as_str()),
            Some("notes/Other.md"),
            "a unique stem matches anywhere in the vault"
        );
        assert_eq!(
            vault_wide_name_match(&files, "notes/Other.md")
                .as_ref()
                .map(|p| p.as_str()),
            Some("notes/Other.md"),
            "a path with folders and .md matches the full path"
        );
        assert_eq!(
            vault_wide_name_match(&files, "Welcome"),
            None,
            "two files with one stem are ambiguous, not guessed"
        );
        assert_eq!(
            vault_wide_name_match(&files, "Missing"),
            None,
            "no match is unresolved"
        );
    }

    #[test]
    fn req_canvas_5_3_face_actions_and_gates_follow_their_rulings() {
        // Face-origin block actions: only Jump is refused; Open/Toggle proceed.
        assert!(face_block_action_refused(BlockActionKind::Jump, true));
        assert!(!face_block_action_refused(BlockActionKind::Open, true));
        assert!(!face_block_action_refused(BlockActionKind::Toggle, true));
        assert!(!face_block_action_refused(BlockActionKind::Jump, false));
        // The canvas-tab Jump refusal is unchanged for shared-card actions.
        assert!(block_action_refused_on_canvas(BlockActionKind::Jump, true));
        assert!(!block_action_refused_on_canvas(
            BlockActionKind::Jump,
            false
        ));
        // Reading mode refuses the face checkbox write; Live allows it.
        assert!(!face_checkbox_may_write(true));
        assert!(face_checkbox_may_write(false));
        // The sidebar outline does not jump on a canvas tab.
        assert!(outline_jump_refused_on_canvas(true));
        assert!(!outline_jump_refused_on_canvas(false));
    }

    /// Pan/zoom slice 1 (req_canvas_6): screen and board are inverses at a pan and a
    /// scale, including board points at negative coordinates — the boards the old
    /// shift hack existed for. NOT RUN in the slice session (no cargo there); the main
    /// session runs it.
    #[test]
    fn req_canvas_6_1_screen_and_board_are_inverses_at_a_pan_and_scale() {
        let view = CanvasViewport {
            pan_x: -30.0,
            pan_y: 15.0,
            scale: 1.7,
        };
        for (board_x, board_y) in [(33.0, 77.0), (-120.0, -45.0), (0.0, 0.0), (-400.0, 250.0)] {
            let (screen_x, screen_y) = view.to_screen(board_x, board_y);
            let (back_x, back_y) = view.to_board(screen_x, screen_y);
            assert!(
                (back_x - board_x).abs() < 1e-3 && (back_y - board_y).abs() < 1e-3,
                "board ({board_x}, {board_y}) round-trips through screen ({screen_x}, {screen_y})"
            );
        }
        assert_eq!(
            view.size(100.0, 50.0),
            (170.0, 85.0),
            "sizes scale, never pan"
        );
        assert!((view.percent() - 170.0).abs() < 1e-3);
    }

    /// Pan/zoom slice 1 (req_canvas_6): zooming about a screen point keeps the board
    /// point under the pointer where it is (graphnav's `zooming_keeps_the_point…`
    /// shape), from a panned start.
    #[test]
    fn req_canvas_6_2_zoom_at_keeps_the_board_point_under_the_pointer() {
        let mut view = CanvasViewport::default();
        view.pan_by(30.0, -12.0);
        let before = view.to_board(200.0, 120.0);
        view.zoom_at(2.0, 200.0, 120.0);
        let after = view.to_screen(before.0, before.1);
        assert!(
            (after.0 - 200.0).abs() < 1e-3 && (after.1 - 120.0).abs() < 1e-3,
            "the board point stays under the pointer: ({}, {})",
            after.0,
            after.1
        );
        assert_eq!(view.scale, 2.0);
        // Zooming back out about the same point returns to the same view.
        view.zoom_at(0.5, 200.0, 120.0);
        assert_eq!(
            view,
            CanvasViewport {
                pan_x: 30.0,
                pan_y: -12.0,
                scale: 1.0,
            },
            "zoom in then out about one point is the identity"
        );
    }

    /// Pan/zoom slice 1 (req_canvas_6): the zoom is clamped to 0.1–8 (D3) and a bad
    /// factor — zero, negative, NaN, infinite — changes nothing at all.
    #[test]
    fn req_canvas_6_3_zoom_is_clamped_and_bad_factors_change_nothing() {
        assert_eq!(CANVAS_ZOOM_MIN, 0.1);
        assert_eq!(CANVAS_ZOOM_MAX, 8.0);
        let mut view = CanvasViewport::default();
        view.zoom_at(1000.0, 40.0, 30.0);
        assert_eq!(view.scale, CANVAS_ZOOM_MAX);
        let clamped = view;
        for factor in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            view.zoom_at(factor, 40.0, 30.0);
            assert_eq!(view, clamped, "factor {factor} must change nothing");
        }
        view.zoom_at(1e-9, 0.0, 0.0);
        assert_eq!(view.scale, CANVAS_ZOOM_MIN);
        // A non-finite stored scale reads as 1.0 in the conversions, never NaN out.
        let broken = CanvasViewport {
            pan_x: 5.0,
            pan_y: 5.0,
            scale: f32::NAN,
        };
        assert_eq!(broken.scale_or_one(), 1.0);
        assert_eq!(broken.to_screen(10.0, 20.0), (15.0, 25.0));
    }

    /// Pan/zoom slice 1 (req_canvas_6): a drag at double scale moves the card half the
    /// screen distance in board pixels, as one undo step; at 100 % the same screen
    /// distance is the whole board distance the old 1:1 code wrote.
    #[test]
    fn req_canvas_6_4_a_drag_at_double_scale_moves_half_the_screen_distance() {
        let source = r#"{"nodes":[
            {"id":"a","type":"text","x":10,"y":20,"width":150,"height":70,"text":"one"}
          ]}"#;
        let mut zoomed = board(source);
        zoomed.view.scale = 2.0;
        zoomed.begin_drag("a", (100.0, 100.0));
        assert!(zoomed.drag_to((200.0, 140.0)), "the card moved");
        let rect = zoomed.rect_of("a").expect("card a has a frame");
        assert_eq!(
            (rect.x, rect.y),
            (60, 40),
            "+100/+40 screen px at 2x is +50/+20 board px"
        );
        assert_eq!(zoomed.undo.len(), 1, "the whole drag is one undo step");
        assert!(zoomed.undo(), "undo takes the drag back");
        let rect = zoomed.rect_of("a").expect("card a has a frame");
        assert_eq!((rect.x, rect.y), (10, 20));

        let mut plain = board(source);
        plain.begin_drag("a", (100.0, 100.0));
        assert!(plain.drag_to((200.0, 140.0)));
        let rect = plain.rect_of("a").expect("card a has a frame");
        assert_eq!(
            (rect.x, rect.y),
            (110, 60),
            "at 100 % the integer move is exactly what the 1:1 board wrote"
        );
    }

    /// Pan/zoom slice 1 (req_canvas_6): the §1.5 seam — pan, zoom and fit write
    /// nothing into the document, dirty nothing and push no history, and undo/redo
    /// never move the camera. P2 in one test: the viewport lives outside the document.
    #[test]
    fn req_canvas_6_5_pan_zoom_and_fit_do_not_dirty_or_push_history() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":80,"y":80,"width":200,"height":90,"text":"one"},
                {"id":"b","type":"text","x":360,"y":80,"width":200,"height":120,"text":"two"}
              ]}"#,
        );
        tab.client.set((0.0, 0.0, 800.0, 600.0));
        assert!(tab.fit_view_if_needed(), "first paint fits (D2)");
        tab.view.pan_by(45.0, -20.0);
        tab.view.zoom_at(1.5, 100.0, 100.0);
        let view_after = tab.view;
        assert!(!tab.is_dirty(), "looking closer never dirties the board");
        assert!(
            !tab.can_undo() && !tab.can_redo(),
            "no history from the camera"
        );
        assert_eq!(
            tab.doc.to_json_string(),
            tab.saved_doc
                .as_ref()
                .expect("read from a file")
                .to_json_string(),
            "the document bytes are untouched"
        );
        // Undo/redo restore the document and selection, never the camera.
        tab.add_card();
        assert!(tab.undo());
        assert_eq!(tab.view, view_after, "undo does not move the camera");
        assert!(tab.redo());
        assert_eq!(tab.view, view_after, "redo does not move the camera");
    }

    /// Pan/zoom slice 1 (req_canvas_6): the fit formula in its four cases — empty
    /// board (identity), content that fits (100 %, centred), oversized content
    /// (scaled down, centred, at no less than the 0.1 floor) and a negative-coordinate
    /// board (opens on screen, where the shift hack used to lift it).
    #[test]
    fn req_canvas_6_6_fit_covers_empty_fitting_oversized_and_negative_boards() {
        // Empty: identity view, and decided once.
        let mut empty = CanvasTab::new(None, CanvasDoc::default());
        empty.client.set((0.0, 0.0, 800.0, 600.0));
        assert!(empty.fit_view_if_needed());
        assert_eq!(empty.view, CanvasViewport::default());
        assert!(!empty.fit_view_if_needed(), "fit-on-open runs once");

        // Unmeasured client: nothing decided yet (the first-frame guard).
        let mut unmeasured = CanvasTab::new(None, CanvasDoc::default());
        assert!(!unmeasured.fit_view_if_needed());
        assert!(!unmeasured.view_ready);

        // Fits at 100 %: centred, scale capped at 1.0.
        let fitted = CanvasViewport::fit_bbox(80.0, 80.0, 560.0, 330.0, 800.0, 600.0);
        assert_eq!(fitted.scale, 1.0);
        assert_eq!(
            fitted.to_screen(80.0, 80.0),
            (160.0, 175.0),
            "the box is centred: ((800-480)/2, (600-250)/2)"
        );
        assert_eq!(fitted.to_screen(560.0, 330.0), (640.0, 425.0));
        assert_eq!(
            fitted.to_screen(320.0, 205.0),
            (400.0, 300.0),
            "box centre at client centre"
        );

        // Oversized: min(client/box) on the tight axis, box centred.
        let big = CanvasViewport::fit_bbox(0.0, 0.0, 1600.0, 300.0, 800.0, 600.0);
        assert_eq!(big.scale, 0.5);
        assert_eq!(big.to_screen(0.0, 0.0), (0.0, 225.0));
        assert_eq!(
            big.to_screen(1600.0, 300.0),
            (800.0, 375.0),
            "width fills, height centred"
        );

        // Below the floor: clamped at 0.1, still centred.
        let huge = CanvasViewport::fit_bbox(0.0, 0.0, 20_000.0, 100.0, 100.0, 100.0);
        assert_eq!(huge.scale, CANVAS_ZOOM_MIN);
        assert_eq!(
            huge.to_screen(10_000.0, 50.0),
            (50.0, 50.0),
            "even clamped, the box centre is the client centre"
        );

        // Negative coordinates open sensibly: the whole box lands inside the client.
        let negative = CanvasViewport::fit_bbox(-400.0, -200.0, 400.0, 200.0, 800.0, 600.0);
        assert_eq!(negative.scale, 1.0);
        assert_eq!(negative.to_screen(-400.0, -200.0), (0.0, 100.0));
        assert_eq!(negative.to_screen(400.0, 200.0), (800.0, 500.0));
    }

    /// Pan/zoom slice 1 (req_canvas_6): the per-vault store round-trips a view through
    /// its text form, a rename migrates its key (pure helper), and a corrupt stored
    /// scale sanitises back to a usable camera — corrupt/absent means fit-on-open at
    /// the call site, never an error surfaced here.
    #[test]
    fn req_canvas_6_7_the_viewport_store_round_trips_and_a_rename_migrates_the_key() {
        use regolith_markdown_testkit::tempdir::TempDir;

        let view = CanvasViewport {
            pan_x: 12.5,
            pan_y: -30.0,
            scale: 0.75,
        };
        let board_path = VaultPath::new("boards/Plan.canvas").expect("a vault path");
        let entries = vec![(board_path.clone(), view.stored())];
        let text = crate::foldstore::canvas_viewports_to_toml(&entries);
        assert_eq!(
            crate::foldstore::canvas_viewports_from_toml(&text).expect("the store reads back"),
            entries,
            "serialise then parse is the identity"
        );
        assert!(
            crate::foldstore::canvas_viewports_from_toml("[[[ not toml").is_err(),
            "damaged text is an error the loader turns into fit-on-open"
        );

        // Rename migration on the pure map: the entry follows its board, in place.
        let mut map = entries.clone();
        let renamed = VaultPath::new("boards/Renamed.canvas").expect("a vault path");
        assert!(crate::foldstore::migrate_canvas_viewport_in(
            &mut map,
            &board_path,
            &renamed
        ));
        assert_eq!(map, vec![(renamed.clone(), view.stored())]);
        assert!(!crate::foldstore::migrate_canvas_viewport_in(
            &mut map,
            &board_path,
            &renamed
        ));

        // On disk: save, load back, and an absent store loads as None.
        let dir = TempDir::new("req_canvas_6_store").expect("tempdir");
        let root = dir.path();
        assert_eq!(crate::foldstore::load_canvas_viewport(root, &renamed), None);
        std::fs::create_dir_all(root.join("boards")).expect("boards dir");
        std::fs::write(root.join("boards/Renamed.canvas"), "{}").expect("board file");
        crate::foldstore::save_canvas_viewports(root, &[(renamed.clone(), view.stored())])
            .expect("the store writes");
        assert_eq!(
            crate::foldstore::load_canvas_viewport(root, &renamed),
            Some(view.stored())
        );
        assert_eq!(
            CanvasViewport::from_stored(view.stored()),
            view,
            "stored and live views convert both ways"
        );

        // A corrupt stored scale never becomes the camera.
        let repaired = CanvasViewport::from_stored(crate::foldstore::CanvasViewState {
            pan_x: f32::NAN,
            pan_y: 3.0,
            scale: f32::INFINITY,
        });
        assert_eq!(
            repaired,
            CanvasViewport {
                pan_x: 0.0,
                pan_y: 3.0,
                scale: 1.0,
            }
        );
        assert_eq!(
            CanvasViewport::from_stored(crate::foldstore::CanvasViewState {
                pan_x: 0.0,
                pan_y: 0.0,
                scale: 99.0,
            })
            .scale,
            CANVAS_ZOOM_MAX,
            "an out-of-range stored scale clamps into the zoom range"
        );
    }

    /// Pan/zoom slice 1 (req_canvas_6): a face's scale is part of its sync key (D8) —
    /// the exact-text compare alone cannot see a zoom change, so the scale compare is
    /// its own pure ruling.
    #[test]
    fn req_canvas_6_8_a_face_scale_change_is_tracked_beside_the_text_compare() {
        assert!(
            !face_scale_needing_sync(Some(1.0), 1.0),
            "same zoom: in step"
        );
        assert!(
            face_scale_needing_sync(Some(1.0), 0.5),
            "zoom moved: resync"
        );
        assert!(
            face_scale_needing_sync(Some(0.5), 1.0),
            "zoom moved back: resync"
        );
        assert!(face_scale_needing_sync(None, 1.0), "no face yet: sync");
        // The text half is unchanged by scale: identical text at a stale scale is
        // exactly the case the scale key exists for.
        assert_eq!(face_text_needing_sync("one", Some("one")), None);
    }

    /// Pan/zoom slice 1 (req_canvas_6): a fitted view re-fits when the measured
    /// client size changes (the first paint can catch a transient surface size),
    /// and a stored view (`view_fitted` clear) never refits.
    #[test]
    fn req_canvas_6_9_a_fitted_view_refits_when_the_client_changes_but_a_stored_one_never_does() {
        let source = r#"{"nodes":[
            {"id":"a","type":"text","x":80,"y":80,"width":480,"height":250,"text":"one"}
          ]}"#;
        let mut tab = board(source);
        // Transient first measure (too tall): fits against it.
        tab.client.set((0.0, 0.0, 756.0, 668.0));
        assert!(tab.fit_view_if_needed());
        let transient_pan_y = tab.view.pan_y;
        // Same size again: no refit.
        assert!(!tab.fit_view_if_needed(), "same client: fitted view stands");
        // Settled size: refits to the centred pan for the true client.
        tab.client.set((0.0, 0.0, 756.0, 565.0));
        assert!(tab.fit_view_if_needed(), "client changed: refit");
        assert_eq!(tab.view.pan_y, (565.0 - 250.0) / 2.0 - 80.0);
        assert_ne!(tab.view.pan_y, transient_pan_y);
        // A stored view is never fitted over, whatever the client does.
        let mut stored = board(source);
        stored.view = CanvasViewport {
            pan_x: 12.0,
            pan_y: 34.0,
            scale: 1.5,
        };
        stored.view_ready = true;
        stored.client.set((0.0, 0.0, 756.0, 565.0));
        assert!(!stored.fit_view_if_needed(), "stored view: no fit");
        stored.client.set((0.0, 0.0, 900.0, 700.0));
        assert!(
            !stored.fit_view_if_needed(),
            "stored view: client change ignored"
        );
        assert_eq!(stored.view.pan_x, 12.0);
    }

    /// Pan/zoom slice 2 (req_canvas_6): a pan gesture takes the camera — it clears
    /// `view_fitted` before anything moves, so the refit-on-client-change that
    /// `req_canvas_6_9` pins for a fitted view can never override a user pan again
    /// (D304's hard obligation). The gesture pans by screen distance, finishes once
    /// (a second finish, e.g. mouse-up after mouse-up-out, logs nothing), and a press
    /// that never moved is not a pan.
    #[test]
    fn req_canvas_6_10_a_pan_gesture_takes_the_camera_and_stops_the_refit() {
        let source = r#"{"nodes":[
            {"id":"a","type":"text","x":80,"y":80,"width":480,"height":250,"text":"one"}
          ]}"#;
        let mut tab = board(source);
        tab.client.set((0.0, 0.0, 756.0, 565.0));
        assert!(tab.fit_view_if_needed(), "first paint fits (D2)");
        assert!(tab.view_fitted, "the fitted view refits until a gesture");
        let fitted = tab.view;
        tab.begin_pan((500.0, 400.0), false);
        assert!(!tab.view_fitted, "the first gesture clears view_fitted");
        assert!(tab.view_ready, "and decides the view");
        // The client settles to a new size: no refit over the user's camera.
        tab.client.set((0.0, 0.0, 900.0, 700.0));
        assert!(!tab.fit_view_if_needed(), "no refit after a gesture");
        assert_eq!(tab.view, fitted, "the fitted view stands untouched");
        assert!(tab.pan_to((560.0, 430.0)), "the board follows the pointer");
        assert_eq!(
            tab.view.to_screen(0.0, 0.0),
            (fitted.pan_x + 60.0, fitted.pan_y + 30.0),
            "the view panned by the screen delta (+60, +30)"
        );
        assert!(tab.finish_pan(), "a moved pan finishes as a pan");
        assert!(
            !tab.finish_pan(),
            "a second finish is a no-op (no double log)"
        );
        assert!(!tab.is_dirty() && !tab.can_undo(), "panning writes nothing");
        // A press that never moves logs nothing, and a space gesture in progress is not
        // ended by the middle-release finish (the two finishes stay separate).
        tab.begin_pan((100.0, 100.0), true);
        assert!(!tab.pan_to((100.0, 100.0)), "no movement, no pan");
        assert!(!tab.finish_space_pan(), "an unmoved press is not a pan");
        tab.begin_pan((100.0, 100.0), true);
        assert!(tab.pan_to((130.0, 90.0)));
        assert!(
            tab.finish_pan(),
            "the generic finish (Esc) ends either gesture"
        );
        tab.begin_pan((200.0, 200.0), true);
        assert!(tab.pan_to((240.0, 210.0)));
        assert!(tab.finish_space_pan(), "the left release ends a space pan");
        tab.begin_pan((200.0, 200.0), false);
        assert!(tab.pan_to((240.0, 210.0)));
        assert!(
            !tab.finish_space_pan(),
            "the left release never ends a middle pan"
        );
        assert!(tab.finish_pan(), "the middle release ends it");
    }

    /// Pan/zoom slice 2 (req_canvas_6): keyboard zoom steps about the client centre
    /// (D10, ×1.25), `ctrl+0` fits the same capped fit fit-on-open computes, both take
    /// the camera (no refit afterwards), and neither works before the surface has
    /// been measured.
    #[test]
    fn req_canvas_6_11_keyboard_zoom_steps_about_the_centre_and_fit_takes_the_camera() {
        let source = r#"{"nodes":[
            {"id":"a","type":"text","x":80,"y":80,"width":480,"height":250,"text":"one"}
          ]}"#;
        let mut tab = board(source);
        // Unmeasured client: no centre, no fit.
        assert!(!tab.zoom_step_centre(CANVAS_ZOOM_STEP));
        assert!(!tab.fit_to_window());
        tab.client.set((0.0, 0.0, 800.0, 600.0));
        assert!(tab.fit_view_if_needed());
        let fitted = tab.view;
        let centre_board = fitted.to_board(400.0, 300.0);
        assert!(tab.zoom_step_centre(CANVAS_ZOOM_STEP), "ctrl+= steps in");
        assert!(!tab.view_fitted, "keyboard zoom takes the camera");
        assert_eq!(tab.view.scale, 1.25);
        let after = tab.view.to_screen(centre_board.0, centre_board.1);
        assert!(
            (after.0 - 400.0).abs() < 1e-3 && (after.1 - 300.0).abs() < 1e-3,
            "the board point under the centre stays: ({}, {})",
            after.0,
            after.1
        );
        assert!(
            tab.zoom_step_centre(1.0 / CANVAS_ZOOM_STEP),
            "ctrl+- steps out"
        );
        assert!((tab.view.percent() - 100.0).abs() < 1e-3);
        // Fit again: exactly fit-on-open's view for this client and board.
        tab.view.pan_by(70.0, -40.0);
        assert!(tab.fit_to_window(), "ctrl+0 fits");
        assert_eq!(tab.view, fitted);
        assert!(
            !tab.view_fitted,
            "a manual fit is a gesture: no later refit"
        );
        tab.client.set((0.0, 0.0, 900.0, 700.0));
        assert!(
            !tab.fit_view_if_needed(),
            "client change after ctrl+0: no refit"
        );
        assert_eq!(tab.view, fitted);
        assert!(!tab.is_dirty() && !tab.can_undo(), "zooming writes nothing");
    }

    /// Pan/zoom slice 2 (req_canvas_6): the wheel ruling (D3) — plain wheel pans by the
    /// delta, shift+wheel pans sideways on the vertical delta, ctrl/cmd+wheel zooms by
    /// the graph's per-event factor, and over a face or the panel nothing decides here
    /// (that surface scrolls). Applying a wheel pan/zoom takes the camera and writes
    /// nothing, like every other gesture.
    #[test]
    fn req_canvas_6_12_the_wheel_decides_by_modifier_and_by_what_is_under_the_cursor() {
        use CanvasWheelAction::*;
        assert_eq!(
            canvas_wheel_action(false, false, 0.0, -48.0, false, false),
            Pan { dx: 0.0, dy: -48.0 },
            "plain wheel pans vertically by delta.y"
        );
        assert_eq!(
            canvas_wheel_action(false, false, 12.0, -48.0, false, false),
            Pan {
                dx: 12.0,
                dy: -48.0
            },
            "a trackpad's horizontal delta pans sideways too"
        );
        assert_eq!(
            canvas_wheel_action(false, true, 0.0, -48.0, false, false),
            Pan { dx: -48.0, dy: 0.0 },
            "shift+wheel pans horizontally on the vertical delta (unswapped delivery)"
        );
        assert_eq!(
            canvas_wheel_action(false, true, -48.0, 0.0, false, false),
            Pan { dx: -48.0, dy: 0.0 },
            "…and on GPUI-X11's already-swapped delivery (dx carries the vertical delta)"
        );
        assert_eq!(
            canvas_wheel_action(true, false, 0.0, 48.0, false, false),
            Zoom((1.0_f32 + 48.0 * 0.002).clamp(0.5, 2.0)),
            "ctrl+wheel zooms at the cursor by the graph factor"
        );
        assert_eq!(
            canvas_wheel_action(true, false, 0.0, 10_000.0, false, false),
            Zoom(2.0),
            "one wheel event never zooms by more than the graph's clamp"
        );
        // The wheel acts on what is under the cursor (D3): a face or the panel owns it,
        // with any modifiers — including ctrl, which would otherwise zoom.
        for zoom_modifier in [false, true] {
            assert_eq!(
                canvas_wheel_action(zoom_modifier, false, 0.0, -48.0, true, false),
                ScrollableOnly,
                "over a rendered face the face scrolls"
            );
            assert_eq!(
                canvas_wheel_action(zoom_modifier, false, 0.0, -48.0, false, true),
                ScrollableOnly,
                "over the open panel the panel scrolls"
            );
        }
        assert_eq!(
            canvas_wheel_action(false, false, f32::NAN, 0.0, false, false),
            ScrollableOnly,
            "a non-finite delta decides nothing"
        );
        // The guard's hit test, in board-local screen pixels.
        let rect = (100.0, 50.0, 200.0, 90.0);
        assert!(
            screen_rect_contains(rect, 100.0, 50.0),
            "top-left corner is in"
        );
        assert!(screen_rect_contains(rect, 299.0, 139.0));
        assert!(
            !screen_rect_contains(rect, 300.0, 140.0),
            "bottom-right edge is out"
        );
        assert!(!screen_rect_contains(rect, 99.0, 100.0));
        // Applied: a wheel pan takes the camera and writes nothing; a wheel zoom about a
        // window point subtracts the measured origin first.
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":80,"y":80,"width":200,"height":90,"text":"one"}
              ]}"#,
        );
        tab.client.set((262.0, 129.0, 800.0, 600.0));
        assert!(tab.fit_view_if_needed());
        tab.wheel_pan(0.0, -48.0);
        assert!(!tab.view_fitted, "wheel pan takes the camera");
        let panned = tab.view;
        tab.zoom_at_pointer(2.0, 262.0 + 400.0, 129.0 + 300.0);
        assert_eq!(
            tab.view.scale_or_one(),
            2.0,
            "zoomed about the window point"
        );
        let centre_after = tab.view.to_screen(
            panned.to_board(400.0, 300.0).0,
            panned.to_board(400.0, 300.0).1,
        );
        assert!(
            (centre_after.0 - 400.0).abs() < 1e-3 && (centre_after.1 - 300.0).abs() < 1e-3,
            "the board point under the cursor stays under it: ({}, {})",
            centre_after.0,
            centre_after.1
        );
        assert!(
            !tab.is_dirty() && !tab.can_undo(),
            "the wheel writes nothing"
        );
    }

    /// Pan/zoom slice 3 (req_canvas_6): a resize writes the new width/height through every
    /// frame kind — text, file, link, group (D6) — keeps the top-left fixed, and an unknown
    /// id or an unknown-kind node is refused outright (no resize is ever armed for it).
    #[test]
    fn req_canvas_6_13_a_resize_writes_width_and_height_on_every_frame_kind() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"t","type":"text","text":"one","x":0,"y":0,"width":200,"height":90},
                {"id":"f","type":"file","file":"Welcome.md","x":300,"y":0,"width":200,"height":90},
                {"id":"l","type":"link","url":"https://example.com","x":600,"y":0,"width":200,"height":90},
                {"id":"g","type":"group","label":"G","x":900,"y":0,"width":200,"height":90},
                {"id":"u","type":"mystery","x":1200,"y":0,"width":200,"height":90}
              ]}"#,
        );
        for (id, x, y) in [("t", 0, 0), ("f", 300, 0), ("l", 600, 0), ("g", 900, 0)] {
            tab.begin_resize(id, (100.0, 100.0));
            assert!(tab.resize_to((150.0, 130.0)), "node {id} resizes");
            assert!(tab.finish_resize(), "node {id} actually changed");
            let rect = tab.rect_of(id).expect("the node has a frame");
            assert_eq!(
                (rect.x, rect.y, rect.width, rect.height),
                (x, y, 250, 120),
                "node {id}: size follows the pointer, top-left fixed"
            );
        }
        for refused in ["missing", "u"] {
            tab.begin_resize(refused, (0.0, 0.0));
            assert!(tab.resize.is_none(), "{refused} arms no resize");
            assert!(!tab.resize_to((50.0, 50.0)), "{refused} cannot resize");
            assert!(!tab.finish_resize(), "{refused} finishes as nothing");
        }
    }

    /// Pan/zoom slice 3 (req_canvas_6): one completed resize is exactly one undo step,
    /// however many moves it took, and undo/redo restore the size (Q9).
    #[test]
    fn req_canvas_6_14_a_resize_is_one_undo_step_and_undo_restores_the_size() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":80,"y":80,"width":200,"height":90}
              ]}"#,
        );
        tab.begin_resize("a", (100.0, 100.0));
        assert!(tab.resize_to((120.0, 110.0)));
        assert!(tab.resize_to((160.0, 140.0)));
        assert!(tab.resize_to((200.0, 150.0)));
        assert_eq!(tab.undo.len(), 1, "the whole resize is one step");
        assert!(tab.finish_resize());
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!((rect.width, rect.height), (300, 140));
        assert!(tab.undo(), "undo takes the resize back");
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!((rect.width, rect.height), (200, 90));
        assert!(tab.redo());
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!((rect.width, rect.height), (300, 140));
    }

    /// Pan/zoom slice 3 (req_canvas_6): a press on the handle released without moving — or a
    /// drag that comes back to the origin size — is no step at all and leaves the board clean
    /// (the `finish_drag` discipline).
    #[test]
    fn req_canvas_6_15_an_unchanged_resize_is_not_a_step_and_stays_clean() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":80,"y":80,"width":200,"height":90}
              ]}"#,
        );
        tab.begin_resize("a", (100.0, 100.0));
        assert!(!tab.resize_to((100.0, 100.0)), "no movement, no resize");
        assert!(!tab.finish_resize(), "nothing changed, nothing to log");
        assert!(
            !tab.can_undo() && !tab.is_dirty(),
            "a held handle is not a step"
        );

        tab.begin_resize("a", (100.0, 100.0));
        assert!(tab.resize_to((150.0, 120.0)));
        assert!(tab.resize_to((100.0, 100.0)), "back at the origin size");
        assert!(!tab.finish_resize(), "net unchanged: no log line");
        assert!(
            !tab.can_undo() && !tab.is_dirty(),
            "out-and-back leaves no step and a clean board"
        );
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!((rect.width, rect.height), (200, 90));
    }

    /// Pan/zoom slice 3 (req_canvas_6): dragging the SE corner past the top-left clamps to
    /// the 24x18 board-pixel minimum (D5) and never to zero or a negative size.
    #[test]
    fn req_canvas_6_16_a_resize_clamps_to_the_minimum_size() {
        assert_eq!(CANVAS_MIN_WIDTH, 24);
        assert_eq!(CANVAS_MIN_HEIGHT, 18);
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":80,"y":80,"width":200,"height":90}
              ]}"#,
        );
        tab.begin_resize("a", (500.0, 500.0));
        assert!(tab.resize_to((0.0, 0.0)), "the clamp itself is a resize");
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!(
            (rect.width, rect.height),
            (CANVAS_MIN_WIDTH, CANVAS_MIN_HEIGHT)
        );
        assert_eq!((rect.x, rect.y), (80, 80), "the top-left never moves");
        assert!(
            !tab.resize_to((-1000.0, -1000.0)),
            "already at the minimum: no further change"
        );
        assert!(tab.finish_resize());
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert!(rect.width > 0 && rect.height > 0, "never zero or negative");
    }

    /// Pan/zoom slice 3 (req_canvas_6): a resize at double scale writes board pixels — the
    /// screen distance divides by the zoom captured at the press, like a drag.
    #[test]
    fn req_canvas_6_17_a_resize_at_double_scale_uses_board_pixels() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":80,"y":80,"width":200,"height":90}
              ]}"#,
        );
        tab.view.scale = 2.0;
        tab.begin_resize("a", (100.0, 100.0));
        assert!(tab.resize_to((200.0, 140.0)));
        let rect = tab.rect_of("a").expect("card a has a frame");
        assert_eq!(
            (rect.width, rect.height),
            (250, 110),
            "+100/+40 screen px at 2x is +50/+20 board px"
        );
        assert!(tab.finish_resize());
    }

    /// Pan/zoom slice 3 (req_canvas_6): moves generalise past text (D6) — a file, link and
    /// group node each move by the board delta as one undo step (the text case at 100 % is
    /// pinned byte-for-byte by `req_canvas_6_4`).
    #[test]
    fn req_canvas_6_18_a_drag_moves_a_file_link_and_group_node() {
        for (source, id) in [
            (
                r#"{"nodes":[{"id":"f","type":"file","file":"Welcome.md","x":10,"y":20,"width":200,"height":90}]}"#,
                "f",
            ),
            (
                r#"{"nodes":[{"id":"l","type":"link","url":"https://example.com","x":10,"y":20,"width":200,"height":90}]}"#,
                "l",
            ),
            (
                r#"{"nodes":[{"id":"g","type":"group","label":"G","x":10,"y":20,"width":200,"height":90}]}"#,
                "g",
            ),
        ] {
            let mut tab = board(source);
            tab.begin_drag(id, (10.0, 10.0));
            assert!(tab.drag_to((60.0, 40.0)), "node {id} moves");
            let rect = tab.rect_of(id).expect("the node has a frame");
            assert_eq!((rect.x, rect.y), (60, 50), "node {id} took the board delta");
            assert_eq!(tab.undo.len(), 1, "node {id}'s move is one step");
            assert!(tab.finish_drag());
            assert!(tab.undo());
            let rect = tab.rect_of(id).expect("the node has a frame");
            assert_eq!((rect.x, rect.y), (10, 20), "node {id} undo restores it");
        }
    }

    /// Pan/zoom slice 3 (req_canvas_6): dragging a group carries every other node whose
    /// centre was inside the group rect at the press (D6) — left/top edges inclusive, right/
    /// bottom exclusive — by the same delta, as one undo step for the whole gesture. A nested
    /// group whose centre is inside is carried; its own contents are not carried recursively
    /// (the set is taken once, against the dragged group, at the press).
    #[test]
    fn req_canvas_6_19_a_group_drag_carries_the_centres_inside_it() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"G","x":100,"y":100,"width":300,"height":200},
                {"id":"a","type":"text","text":"in","x":150,"y":150,"width":100,"height":80},
                {"id":"t","type":"text","text":"left edge","x":80,"y":120,"width":40,"height":20},
                {"id":"ng","type":"group","label":"nested","x":150,"y":180,"width":200,"height":160},
                {"id":"kid","type":"text","text":"nested only","x":200,"y":290,"width":40,"height":40},
                {"id":"e","type":"text","text":"right edge","x":350,"y":150,"width":100,"height":80},
                {"id":"o","type":"text","text":"out","x":410,"y":150,"width":100,"height":80},
                {"id":"p","type":"text","text":"overlap","x":340,"y":250,"width":200,"height":100}
              ]}"#,
        );
        // Centres at the press: a (200,190) in; t (100,130) on the left edge, in; ng (250,260)
        // in; kid (220,310) inside ng but below g, out; e (400,190) on the right edge, out;
        // o (460,190) out; p (440,300) overlaps g but its centre is out.
        tab.begin_drag("g", (10.0, 10.0));
        assert!(tab.drag_to((60.0, 40.0)), "the group moves by (+50,+30)");
        assert!(tab.finish_drag());
        for (id, x, y) in [
            ("g", 150, 130),
            ("a", 200, 180),
            ("t", 130, 150),
            ("ng", 200, 210),
            ("kid", 200, 290),
            ("e", 350, 150),
            ("o", 410, 150),
            ("p", 340, 250),
        ] {
            let rect = tab.rect_of(id).expect("the node has a frame");
            assert_eq!((rect.x, rect.y), (x, y), "node {id} after the group drag");
        }
        assert_eq!(tab.undo.len(), 1, "group plus carried cards: one step");
        assert!(tab.undo());
        let group = tab.rect_of("g").expect("the group has a frame");
        let card = tab.rect_of("a").expect("card a has a frame");
        assert_eq!((group.x, group.y), (100, 100), "undo restores the group");
        assert_eq!(
            (card.x, card.y),
            (150, 150),
            "undo restores the carried card"
        );
    }

    /// Pan/zoom slice 3 (req_canvas_6): resizing a group changes only the group's own size
    /// (D6's resize half) — contained cards neither move nor resize.
    #[test]
    fn req_canvas_6_20_a_group_resize_does_not_move_its_children() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"G","x":100,"y":100,"width":300,"height":200},
                {"id":"a","type":"text","text":"in","x":150,"y":150,"width":100,"height":80}
              ]}"#,
        );
        tab.begin_resize("g", (10.0, 10.0));
        assert!(tab.resize_to((110.0, 60.0)));
        assert!(tab.finish_resize());
        let group = tab.rect_of("g").expect("the group has a frame");
        assert_eq!((group.width, group.height), (400, 250));
        let card = tab.rect_of("a").expect("card a has a frame");
        assert_eq!(
            (card.x, card.y, card.width, card.height),
            (150, 150, 100, 80),
            "the contained card is untouched by the group resize"
        );
    }

    /// Pan/zoom slice 3 (req_canvas_6): the handle hit test — the 14 px window square inside
    /// the selected card's SE screen corner — only answers for the already-selected card,
    /// never while a link is pending, and never before the surface is measured.
    #[test]
    fn req_canvas_6_21_the_resize_handle_hit_needs_selection_and_no_pending_link() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":80,"y":80,"width":200,"height":90}
              ]}"#,
        );
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        tab.view = CanvasViewport {
            pan_x: 58.0,
            pan_y: 77.5,
            scale: 1.0,
        };
        // Card a on screen: local (138,157.5) size (200,90); handle window x[586,600)
        // y[362.5,376.5) after the surface origin is added.
        assert!(
            !tab.resize_handle_hit("a", (593.0, 370.0)),
            "the selecting press can never resize: unselected, no handle"
        );
        tab.selected = Some("a".to_string());
        assert!(
            tab.resize_handle_hit("a", (593.0, 370.0)),
            "inside the square"
        );
        assert!(
            !tab.resize_handle_hit("a", (500.0, 300.0)),
            "on the card but off the handle"
        );
        assert!(
            !tab.resize_handle_hit("a", (600.0, 370.0)),
            "the square's right edge is out (half-open)"
        );
        tab.link_from = Some("a".to_string());
        assert!(
            !tab.resize_handle_hit("a", (593.0, 370.0)),
            "inactive while a link is pending (D6)"
        );
        tab.link_from = None;
        tab.client.set((0.0, 0.0, 0.0, 0.0));
        assert!(
            !tab.resize_handle_hit("a", (593.0, 370.0)),
            "no measured surface, no handle"
        );
    }
}
