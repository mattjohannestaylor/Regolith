//! The window's state types and its small pure helpers.
//!
//! They are here rather than in `window.rs` so the frame file holds the view behaviour and this file
//! holds what that behaviour operates on. `window.rs` re-exports the two names that other modules
//! import (`LaunchOptions`, `accessible_role`).

use std::sync::Mutex;

use super::*;

use regolith_markdown_diagram_view::canvas::{
    BackgroundStyle, CanvasDoc, CanvasEdge, CanvasNode, CanvasRect, EdgeEnd, FileNode, GroupNode,
    LinkNode, NodeFrame, Side, TextNode,
};

/// A starter scene so the Excalidraw tab has something to draw before the user opens a file (D161, D165).
/// A starter scene built with the real editor's own model and serializer (D161). A hand-written
/// minimal JSON object is rejected by the crate's strict `.excalidraw` reader, so the example is
/// produced from the same types the editor loads.
pub(super) fn example_excalidraw_scene(p: Palette) -> String {
    use gpui_excalidraw::core::{AppState, ElementOptions, Scene, new_rectangle, new_text};

    // D233/item 6: even a generated starter document takes its ink from the theme, so no colour is
    // written in this file. The ink of the words is the editor's own, which shows light on dark and is
    // black in an export.
    let options = ElementOptions {
        stroke_color: format!("#{:06x}", p.accent),
        stroke_width: 2.0,
        ..ElementOptions::default()
    };
    let mut scene = Scene::new();
    // The editor paints scene coordinates in window space; keep the starter inside the centre pane.
    scene.add(new_rectangle(330.0, 270.0, 300.0, 170.0, &options));
    let text_options = ElementOptions::default();
    scene.add(new_text(380.0, 330.0, "Excalidraw", 28.0, &text_options));
    gpui_excalidraw::export::scene_to_json(&scene, &AppState::default())
        .unwrap_or_else(|_| r##"{"type":"excalidraw","version":2,"elements":[]}"##.to_string())
}
/// A starter raw draw.io file for the same reason (D163).
pub(super) const EXAMPLE_DRAWIO: &str = r#"<?xml version="1.0" encoding="UTF-8"?><mxfile host="app.diagrams.net"><diagram name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Start" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" height="60" as="geometry"/></mxCell><mxCell id="3" value="Finish" vertex="1" parent="1"><mxGeometry x="280" y="60" width="120" height="60" as="geometry"/></mxCell><mxCell id="4" edge="1" source="2" target="3" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

/// A menu action. Non-capturing functions so the menu table can be shared by the bar and its dropdown.
pub(super) type MenuAction = fn(&mut RootView, &mut Window, &mut Context<RootView>);
/// One menu row: its catalog id and its action.
pub(super) type MenuRow = (&'static str, MenuAction);
/// One top-level menu: an id, a label from the catalog, and its rows.
pub(super) type MenuDef = (MenuId, &'static str, &'static [MenuRow]);
/// One submenu (MENU-3): the id of the row that opens it, and its rows. The parent's label lives
/// once, on its row in `menu_definitions`, so the two cannot disagree.
pub(super) type SubmenuDef = (&'static str, &'static [MenuRow]);

/// The height of every header under the two top rows: the Files header, the tab strip, the right
/// panel's tab row and title, and a collapsed panel's rail. One number, so they line up (0.5.4; they
/// were 28, 36 and 28 px).
pub(super) const HEADER_PX: f32 = 34.0;
/// The height of the Outline panel's H1–H6 maximum-level row at UI scale 1.
pub(super) const OUTLINE_LEVELS_PX: f32 = 36.0;
/// The height of the tab bar, and how far past it (or past the window's edge) a dragged tab must go to leave the
/// window (REQ-WIN-5).
pub(super) const TAB_BAR_PX: f32 = HEADER_PX;
pub(super) const TEAR_OFF_PX: f32 = 100.0;
/// The height of the menu row, a quarter over the 32 px it was (owner, 2026-12-25).
pub(super) const MENU_ROW_PX: f32 = 40.0;
/// The widest a note's text column gets: as many letters a line as at the old text size (760 px).
pub(super) const NOTE_WIDTH_PX: f32 = 836.0;
/// The width of a collapsed side pane's rail (D277), its reopen button at the top.
pub(super) const PANEL_RAIL_PX: f32 = 32.0;
/// The hit area of a side pane's resize handle (D277), the same 6 px the split divider uses around its 1 px line.
pub(super) const PANEL_HANDLE_PX: f32 = 6.0;
pub(super) const SPLIT_CHROME_PX: f32 = 120.0;

/// What the window needs to start.
#[derive(Clone)]
pub struct LaunchOptions {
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
    /// A fixed UI scale for a capture (D358 1.25 pass): `None` uses the saved scale (or 100% when
    /// `theme_override` fixes the appearance).
    pub ui_scale: Option<f32>,
    /// `--test-vault` (owner bug fix, 2026-12-24): open the built-in test vault embedded in the
    /// binary as a temporary copy under `<Data>/Cache/test-vaults`. Startup clears it after
    /// resolving the copy into [`LaunchOptions::vault_root`]; it needs no folder beside the binary.
    pub test_vault: bool,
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

/// Which piece of today's ISO date Insert → Dates writes at the caret.
#[derive(Clone, Copy)]
pub(super) enum InsertDatePart {
    Day,
    Month,
    Year,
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
    /// The solid ground of everything that holds controls: the two top rows, the headers, the tab strip and
    /// the status bar (D366). The page keeps `background`, so the two never look alike.
    pub(super) chrome: u32,
    /// The solid fill of a button at rest (D366).
    pub(super) control_fill: u32,
    /// A button under the pointer.
    pub(super) control_hover: u32,
    /// A button while it is held down.
    pub(super) control_pressed: u32,
    /// D254: hover on list and menu rows.
    pub(super) hover_fill: u32,
    /// D254: the pressed state.
    #[allow(dead_code)] // read by the component set (Phase 4, D255)
    pub(super) pressed_fill: u32,
    /// D254: the one "on" fill of a toggle: the brand red, solid (D366). Its text is `on_accent`.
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
    /// `appearance.text_weight`: how thick ordinary text is (400, 500 or 700).
    pub(super) text_weight: u16,
}

/// The one clamp both scale keys use (SET-5): the same range `themepref` stores,
/// so the window cannot drift from the settings validation (audit D5).
pub(super) fn clamp_scale(value: f32) -> f32 {
    value.clamp(crate::themepref::MIN_SCALE, crate::themepref::MAX_SCALE)
}

impl UiMetrics {
    pub(super) fn from_theme(theme: &Theme) -> Self {
        let mut type_scale = [12.1, 14.3, 16.5, 19.8, 26.4];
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
            text_weight: crate::themepref::DEFAULT_TEXT_WEIGHT,
        }
    }

    /// The same metrics with ordinary text drawn at `weight`.
    pub(super) fn weighing(mut self, weight: u16) -> Self {
        self.text_weight = weight;
        self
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
    pub(super) size: Pixels,
    pub(super) weight: gpui::FontWeight,
}

impl Render for FormatTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if self.hover.borrow().under_menu(&self.id) {
            return div();
        }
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
            // A tooltip is drawn outside the window's root, so it inherits neither font nor size.
            .font_family(crate::fonts::BUNDLED_FONT_FAMILY)
            .font_weight(self.weight)
            .text_size(self.size)
            .child(self.text.clone())
    }
}

impl Drop for FormatTooltip {
    fn drop(&mut self) {
        if !self.logged_show {
            return;
        }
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
            .w(px(size))
            .h(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(size))
            .line_height(px(size))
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
        // The bright accent is a background for the theme's ground, not cream (5.55:1 against 3.38:1).
        theme.accent_foreground = c(p.background);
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
    let accent_fill = mix(accent, background, 0.35);
    let surface = token(theme, "surface");
    let chrome = mix(surface, accent, 0.12);
    let control_fill = mix(chrome, text, 0.20);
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
        toggle_fill: accent_fill,
        chrome,
        control_fill,
        control_hover: mix(control_fill, text, 0.16),
        control_pressed: mix(control_fill, background, 0.35),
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
    /// The menu titles and buttons of the two top rows.
    Bar,
    /// The group labels of the formatting row.
    BarLabel,
}

/// The two top rows are a quarter larger than they were in 0.5.3 (owner, 2026-12-25). The type scale
/// itself grew by a tenth, so their text is this much over it.
const BAR_TYPE_RATIO: f32 = 1.25 / 1.1;

impl TypeRole {
    /// The role's size from the theme's type scale; the note text keeps its own 17.6 px (0.5.4: a tenth
    /// over the 16 px it was, like the rest of the scale). SET-5 applies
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
            TypeRole::Bar => px(m.type_scale[1] * BAR_TYPE_RATIO * s),
            TypeRole::BarLabel => px(m.type_scale[0] * BAR_TYPE_RATIO * s),
            TypeRole::Editor => px(17.6 * s),
        }
    }

    /// The role's weight: titles are bold, everything else has the weight chosen in Settings, 500 unless
    /// changed (D365; D360 had it at 400, which is thin for light text on a dark ground).
    pub(super) fn weight(self, m: &UiMetrics) -> gpui::FontWeight {
        match self {
            TypeRole::PanelTitle | TypeRole::SectionTitle | TypeRole::PageTitle => {
                gpui::FontWeight::BOLD
            }
            _ => gpui::FontWeight(f32::from(m.text_weight)),
        }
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
    /// The block's kind and source, so a diagram card can open the native editor for its fence.
    pub(super) kind: String,
    pub(super) source: String,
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
    /// Open the native editor bound to an inline diagram fence.
    EditDiagram,
}

/// Which arm `action` is.
pub(super) fn block_action_kind(action: &CardAction) -> BlockActionKind {
    match action {
        CardAction::Jump(_) => BlockActionKind::Jump,
        CardAction::Open(_) => BlockActionKind::Open,
        CardAction::Toggle(_) => BlockActionKind::Toggle,
        CardAction::EditDiagram { .. } => BlockActionKind::EditDiagram,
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

/// The Outline panel's saved maximum heading level from the user's `settings.toml`, or every
/// level (6) when the file or key is absent or unreadable.
pub(super) fn saved_outline_max_level() -> u8 {
    crate::applog::user_settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| crate::outline::outline_max_level_in(&text))
        .unwrap_or(crate::outline::DEFAULT_OUTLINE_MAX_LEVEL)
}

/// Keep the chosen maximum heading level in the user's `settings.toml`, preserving every other
/// setting, comment and unknown key (SET-1, SET-5).
pub(super) fn save_outline_max_level(level: u8) -> Result<(), String> {
    let path = crate::applog::user_settings_path()
        .ok_or_else(|| "there is no state folder".to_string())?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = crate::outline::settings_with_outline_max_level(&existing, level)?;
    crate::themepref::write_atomic(&path, &text)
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

/// A wiki-link target in two parts: the note, and the heading or `^block` after the first `#`.
/// The `#page=3` of a PDF is not a place in a note.
pub(super) fn split_anchor(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((page, anchor))
            if !anchor.trim().is_empty() && !page.to_ascii_lowercase().ends_with(".pdf") =>
        {
            (page.trim(), Some(anchor.trim()))
        }
        _ => (target, None),
    }
}

/// A heading as a link can spell it: the characters that would end or split the link are spaces.
fn heading_words(heading: &str) -> String {
    heading
        .replace(['#', '|', '^', '[', ']'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A wiki-link to a heading of the note at `path`.
pub(super) fn heading_link(path: &str, heading: &str) -> String {
    let note = path.strip_suffix(".md").unwrap_or(path);
    let words = heading_words(heading);
    if words.is_empty() {
        format!("[[{note}]]")
    } else {
        format!("[[{note}#{words}]]")
    }
}

/// Where the heading or `^block` a link names starts in `text`. `A#B` is the heading B below A.
pub(super) fn anchor_offset(text: &str, anchor: &str) -> Option<usize> {
    let found = scan(text);
    if let Some(id) = anchor.strip_prefix('^') {
        return found
            .block_ids
            .iter()
            .find(|b| b.id.eq_ignore_ascii_case(id.trim()))
            .map(|b| text[..b.range.start].rfind('\n').map_or(0, |at| at + 1));
    }
    let mut headings = found.headings.iter();
    let mut at = None;
    for part in anchor.split('#') {
        let wanted = heading_words(part).to_lowercase();
        if wanted.is_empty() {
            continue;
        }
        at = Some(headings.find(|h| {
            [&h.text, &h.plain]
                .iter()
                .any(|t| heading_words(t).to_lowercase() == wanted)
        })?);
    }
    at.map(|h| h.range.start)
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
        if self.interactive && crate::inline_diagram::editable_kind(&self.kind) {
            let queue = Rc::clone(&self.actions);
            let log = self.log.clone();
            let root = self.root.clone();
            let kind = self.kind.clone();
            let source = self.source.clone();
            let from_face = self.from_face;
            card = card.on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                if ev.click_count == 2 {
                    log.event("block", "diagram card double-clicked");
                    queue.borrow_mut().push(QueuedBlockAction {
                        action: CardAction::EditDiagram {
                            kind: kind.clone(),
                            source: source.clone(),
                        },
                        from_face,
                    });
                    if let Some(root) = root.upgrade() {
                        root.update(cx, |_, cx| cx.notify());
                    }
                }
            });
        }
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

/// Milliseconds since the Unix epoch (the wall clock). Only the history-maintenance call uses
/// this: the session compares its argument in epoch seconds against the persisted
/// `last_thinned_secs` and against snapshot commit times, so a monotonic reading there would
/// poison the once-a-day gate and make every snapshot's age hugely negative. The difference-based
/// timers must keep the monotonic [`now_ms`] above.
pub(super) fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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

/// Where a rename typed as `typed` goes, or the message that says why it cannot (D13). A name without
/// an extension keeps the old one, so a note cannot vanish from the note list by losing its `.md`.
/// A name alone stays in the folder it is in; `/name` names the top of the vault.
pub(super) fn rename_target(
    from: &str,
    typed: &str,
    folder: bool,
) -> Result<VaultPath, &'static str> {
    let typed = typed.trim();
    let name = typed.rsplit('/').next().unwrap_or(typed);
    if name.is_empty() {
        return Err("rename.invalid");
    }
    // These end or split a wiki link, so no link to the note could be written.
    if name.contains(['#', '|', '^', '[', ']']) || name.contains("%%") {
        return Err("rename.link_characters");
    }
    let old_ext = from
        .rsplit('/')
        .next()
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, ext)| ext)
        .filter(|_| !folder);
    let target = match old_ext {
        Some(ext)
            if !name
                .to_lowercase()
                .ends_with(&format!(".{}", ext.to_lowercase())) =>
        {
            format!("{typed}.{ext}")
        }
        _ => typed.to_string(),
    };
    let target = match (target.strip_prefix('/'), from.rsplit_once('/')) {
        (Some(from_top), _) => from_top.to_string(),
        (None, Some((parent, _))) if !target.contains('/') => format!("{parent}/{target}"),
        _ => target,
    };
    if target.split('/').any(|part| part.starts_with('.')) {
        return Err("rename.hidden");
    }
    VaultPath::new(&target).map_err(|_| "rename.invalid")
}

/// Where the name without its extension is in a path; a folder has no extension.
pub(super) fn name_range(path: &str, folder: bool) -> std::ops::Range<usize> {
    let start = path.rfind('/').map_or(0, |at| at + 1);
    let end = path[start..]
        .rfind('.')
        .filter(|at| *at > 0 && !folder)
        .map_or(path.len(), |at| start + at);
    start..end
}

impl ImageEditorState {
    /// Whether closing would lose an edit: something can be undone, and it is not in the last copy.
    pub(super) fn unsaved(&self) -> bool {
        self.session.can_undo() && self.session.revision() != self.saved_revision
    }
}

/// File → Save as: the target path box, the last refusal and the one-frame refocus belt (the
/// rename bar's shape).
pub(super) struct SaveAsState {
    pub(super) input: Entity<crate::textbox::TextBox>,
    pub(super) error: Option<String>,
    pub(super) focus_pending: bool,
}

/// The rename command's state (REQ-VLT-7, REQ-WIN-8): the path being typed, and the plan once it was shown.
pub(super) struct RenameState {
    pub(super) from: VaultPath,
    pub(super) input: Entity<crate::textbox::TextBox>,
    /// Focus the box again on the next frame (D307).
    pub(super) focus_pending: bool,
    pub(super) plan: Option<RenamePlan>,
    pub(super) error: Option<String>,
    /// Canvas cards the rename will rewrite, counted when the plan is shown (D341): the
    /// bar's `rename.canvas_boards` line. Window-side only — the vault plan never learns
    /// about boards (canvas rewriting is window-owned, pinned in vault-core).
    pub(super) canvas_cards: usize,
    /// Boards (open and closed) holding those cards, counted with `canvas_cards`.
    pub(super) canvas_boards: usize,
}

/// The Canvas command's name prompt (C4, ticket §6): a one-line text box prefilled "Canvas", held
/// on the window while it is open (the sidebar property box's shape, `sidebar.rs`), with the refusal
/// for the last Enter held in `error` so the prompt stays open and shows it inline (the rename bar's
/// error slot). `focus_pending` asks the next render to refocus the box once: the press that opened
/// it (a menu click) unmounts its row on the same frame, and the D307 lesson is that a floating
/// text box must keep the focus it was given before it was stored. Focus first, store second, in
/// `canvas_open_create_prompt`; this flag is the belt for the menu path.
pub(super) struct CanvasCreateState {
    /// The one-line name box.
    pub(super) input: Entity<crate::textbox::TextBox>,
    /// The folder the board is created in; empty at the vault root.
    pub(super) folder: String,
    /// Why the last Enter was refused, already resolved through the catalog.
    pub(super) error: Option<String>,
    /// Refocus the box on the next render if it did not keep focus.
    pub(super) focus_pending: bool,
}

/// The Add-link-card prompt (C6 link cards, D337): `CanvasCreateState` field-for-field —
/// the same one-line box, inline refusal slot, and focus belt — carrying an address to
/// validate instead of a board name. Held on the window while open.
pub(super) struct CanvasLinkCreateState {
    /// The one-line address box.
    pub(super) input: Entity<crate::textbox::TextBox>,
    /// Why the last Enter was refused, already resolved through the catalog.
    pub(super) error: Option<String>,
    /// Refocus the box on the next render if it did not keep focus.
    pub(super) focus_pending: bool,
}

/// Which text-box overlay is open (D121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverlayKind {
    Search,
    Switch,
    Palette,
    Slash,
    /// A filtered list of the vault's files of one kind (MENU-2 item 1): `.pdf`,
    /// `.excalidraw`/`.drawio`, `.base`, `.canvas`, or Mermaid's `mermaid,mmd`. The extension
    /// carries no dot and is matched case-insensitively; comma-separated values match any one of
    /// the listed extensions.
    Files(&'static str),
    /// The vault's files of one kind (`""` is every kind), for the Insert buttons and the Insert
    /// filetype submenus' existing-file leaves: a choice puts `![[path]]` in the note. No file is
    /// copied, moved or changed.
    InsertFile(&'static str),
    /// The vault's drawable raster images (PNG, JPEG, JPEG XL, WebP), for Insert → Image → Insert
    /// existing image: a choice puts `![[path]]` in the note like [`InsertFile`].
    InsertImage,
    /// Every vault file, with no extension filter (C4, ticket §7): the Add-file-card picker. The
    /// model holds any vault-relative path and the tree's dispatch opens every kind, so the card
    /// picker refuses none of them; the three single-extension callers above are unchanged.
    AllFiles,
    /// The vault's image files, for a group's background (C6 groups, slice 1b): the Add-file-card
    /// picker's rows through [`group_background_files`]'s decoder filter. The group the choice
    /// lands on rides on the overlay state (`group_background_for`), because this kind must stay
    /// `Copy` like every other.
    GroupBackground,
    /// Every vault file (the C4 all-files picker's rows): the picker a broken file card's
    /// double-click opens to locate its file again (C6 broken cards, D340). The card the
    /// choice lands on rides on the overlay state (`locate_for`), because this kind must
    /// stay `Copy` like every other.
    LocateFile,
}

/// A text box and the list under it. The box is an [`Entity<TextBox>`] so typing and input methods
/// behave exactly as in a note (D121); the rows are plain data from `overlays.rs`.
pub(super) struct OverlayState {
    pub(super) kind: OverlayKind,
    pub(super) input: Entity<TextBox>,
    pub(super) rows: Vec<OverlayRow>,
    pub(super) selected: usize,
    /// Keeps the selected row in view.
    pub(super) scroll: ScrollHandle,
    /// The group a `GroupBackground` picker's choice lands on (C6 groups, slice 1b): captured
    /// when the menu command opens the picker, read when a row is chosen. `None` for every
    /// other overlay kind, and dead with the overlay on cancel.
    pub(super) group_background_for: Option<String>,
    /// The broken file card a `LocateFile` picker's choice lands on (C6 broken cards,
    /// D340): captured when the double-click opens the picker, read when a row is chosen.
    /// `None` for every other overlay kind, and dead with the overlay on cancel.
    pub(super) locate_for: Option<String>,
}

/// An action from a text box that needs a `Window` to finish (D121).
pub(super) enum Deferred {
    OpenNote(VaultPath, Option<usize>),
    /// A followed `[[Note#Heading]]` or `[[Note#^block]]`: the note, then the place in it.
    OpenAnchor(VaultPath, String),
    /// A clicked `#tag`: the Tags panel, showing its notes.
    OpenTag(String),
    /// A cross-vault link followed from the editor, which has no `Window` in its event callback (item 16).
    OpenForeignNote {
        path: PathBuf,
    },
    Command(String),
    /// A picker opened by a toolbar button, which has no `Window` (the Insert group).
    Overlay(OverlayKind),
    /// A file chosen in an Insert picker: `![[path]]` goes in at the caret.
    InsertFile(VaultPath),
    /// The formula editor (`window/formula.rs`), on the formula at the caret or for a new one.
    Formula,
    /// The formula editor on a clicked formula: its editor and place, its LaTeX, and whether it is a block.
    FormulaAt(Entity<EditorState>, std::ops::Range<usize>, String, bool),
    /// A file chosen in an "Open…" picker (MENU-2 item 1), opened through the tree's own dispatch.
    OpenFile(VaultPath),
    /// A file chosen in the Add-file-card picker (C4), placed on the active board on the next
    /// frame: the deferred hop exists for the same reason `OpenFile` does (the overlay row's
    /// activation has no `Window`, and placing needs the board's measured centre, which only the
    /// render-side drain can be trusted to read after the overlay closes).
    AddCanvasFile(VaultPath),
    /// An image chosen in the Set-group-background picker (C6 groups, slice 1b): the group it
    /// was opened for and the picked vault path, written to that group (style `cover`) on the
    /// next frame, beside `AddCanvasFile` for the same no-`Window` reason.
    SetGroupBackground {
        /// The group node id captured when the picker opened.
        group: String,
        /// The picked vault-relative image path.
        path: VaultPath,
    },
    /// A file chosen in the Locate picker for a broken file card (C6 broken cards, D340):
    /// the card it was opened for and the picked vault path, written to that card's `file`
    /// (subpath preserved) on the next frame, beside `SetGroupBackground` for the same
    /// no-`Window` reason.
    LocateCanvasFile {
        /// The file-card node id captured when the picker opened.
        card: String,
        /// The picked vault-relative path.
        path: VaultPath,
    },
    /// The board the creation prompt just wrote atomically (C4), opened file-backed on the next
    /// frame, where the window is available: the prompt's Submit needs no window to validate and
    /// write, but opening the tab does.
    OpenCreatedCanvas(VaultPath),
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

/// One tab's in-note Find bar (D357): its text box (made on first open), the matches in view
/// offsets and which one is current. It belongs to the tab whose editor it searches (`editor`);
/// the bar only shows while that tab is the focused pane's active tab.
pub(super) struct NoteFind {
    pub(super) editor: Entity<EditorState>,
    pub(super) open: bool,
    pub(super) query: Option<Entity<TextBox>>,
    /// The Replace box while the Replace controls are shown in the Find row.
    pub(super) replace: Option<Entity<TextBox>>,
    pub(super) matches: Vec<std::ops::Range<usize>>,
    pub(super) current: Option<usize>,
    /// The document version the matches were computed at (vault notes); the tick recomputes the
    /// highlights when the text moves on. `None` for loose tabs, which track
    /// [`Self::loose_version`] instead (D357 review).
    pub(super) version: Option<Version>,
    /// Whether the query is a bad regular expression: the bar says so instead of "No matches",
    /// and the log line is written once per distinct bad pattern, not per keystroke or tick.
    pub(super) bad_query: bool,
    pub(super) last_bad_log: Option<String>,
    /// Loose-tab edit counters (D357 review): pushed edits bump `loose_version`; the tick
    /// refreshes the highlights once `loose_seen` falls behind.
    pub(super) loose_version: u64,
    pub(super) loose_seen: u64,
}

/// What a right-click menu acts on (A3, owner item 7).
#[derive(Clone, Debug)]
pub(super) struct ContextTarget {
    pub(super) path: String,
    pub(super) heading: String,
    pub(super) offset: usize,
    pub(super) row: Vec<usize>,
}

/// The rows of a list with rows of one height that are in view, and a few on each side.
pub(super) fn rows_in_view(
    scrolled: f32,
    height: f32,
    row_h: f32,
    count: usize,
) -> std::ops::Range<usize> {
    const MORE: usize = 8;
    let top = (scrolled / row_h).max(0.) as usize;
    let visible = (height / row_h).ceil() as usize;
    let last = (top + visible + MORE + 1).min(count);
    top.saturating_sub(MORE).min(last)..last
}

/// The note whose conflict shows its differences, and the lines with the buffer version they were made for.
pub(super) type ConflictShown = (
    regolith_markdown_workspace::DocumentId,
    Option<(
        regolith_markdown_editor_core::Version,
        Rc<Vec<regolith_markdown_workspace::CompareRow>>,
    )>,
);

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
    /// The heading a task stands under; `None` in the other panels.
    pub(super) group: Option<crate::surfaces::TaskGroup>,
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

/// What a cached UI OCR extractor was built for (D352 review M4): the vault it reads
/// files and writes its cache under, the two model files, and the cache cap. A cached
/// extractor is reused only while the key matches — a vault switch or a settings
/// change rebuilds instead of silently reading the old vault's files.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct OcrExtractorKey {
    pub(super) vault_root: PathBuf,
    pub(super) detection: PathBuf,
    pub(super) recognition: PathBuf,
    pub(super) cache_max_bytes: u64,
}

/// The shared extractor the OCR runs go through, behind the mutex its `&mut self`
/// queue methods need.
pub(super) type SharedExtractor = Arc<Mutex<Box<dyn regolith_markdown_workspace::Extractor>>>;

/// The state of the OCR tab (item 19). `ocrs` loads its two models from files the user supplies; the extractor
/// is kept after the first run so a second extraction does not reload them (D352: the run
/// goes through the shared extract queue instead of a per-click engine), keyed by
/// [`OcrExtractorKey`] and cleared when a run reports the models did not load.
pub(super) struct OcrState {
    /// The text read from the last image, empty before the first run.
    pub(super) text: String,
    /// What happened, shown even when no model is configured.
    pub(super) status: String,
    /// The image the text came from.
    pub(super) path: Option<VaultPath>,
    /// The lazily built shared extractor for single-image OCR runs, with the key it
    /// was built under; `None` until a background build succeeds.
    pub(super) extractor: Option<(OcrExtractorKey, SharedExtractor)>,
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
    /// The session's revision when a copy was last saved (D23).
    pub(super) saved_revision: u64,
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
/// The default size of a group the board creates, in board pixels (canvas C6 groups, slice 1a):
/// large enough to hold cards around its centred creation point, small enough to stay a
/// container rather than a second board. Settled with the create command; resizing after
/// creation is the existing SE-handle gesture.
pub(super) const CANVAS_GROUP_WIDTH: i64 = 300;
pub(super) const CANVAS_GROUP_HEIGHT: i64 = 200;
/// The default size of a link card the board creates, in board pixels (canvas C6 link
/// cards, D337): the card's label is the address itself, so the 150x70 text/file default
/// would truncate most URLs; 200x90 (the seeded link fixture's size, inside the spec
/// example's 300x100) shows a typical address whole. Resizing after creation is the
/// existing SE-handle gesture.
pub(super) const CANVAS_LINK_WIDTH: i64 = 200;
pub(super) const CANVAS_LINK_HEIGHT: i64 = 90;
/// The least size a resize may commit, in board pixels (D5): deliberately the renderer display
/// minimums, so a committed size never draws inflated. A degenerate size already in a file is
/// only clamped when that node is resized (pan/zoom slice 3).
pub(super) const CANVAS_MIN_WIDTH: i64 = 24;
/// See [`CANVAS_MIN_WIDTH`].
pub(super) const CANVAS_MIN_HEIGHT: i64 = 18;
/// The resize handle's edge, in window pixels (pan/zoom slice 3): fixed on screen, not scaled,
/// so it stays grabbable at the least zoom and does not balloon at the most.
pub(super) const CANVAS_RESIZE_HANDLE_PX: f32 = 14.0;
/// How close, in window pixels, a press or the pointer must come to an edge's segment for it to
/// be the edge under them (C3): fixed on screen like the resize handle, tested in board-local
/// screen pixels after the view transform (which is where a window pixel is a window pixel).
pub(super) const CANVAS_EDGE_HIT_PX: f32 = 6.0;
/// An arrowhead's length in board pixels (C3, D8): the diagram surface's 8 px head
/// (`diagramtab::arrowhead` at its call site) as a board measure, so at 100 % the head is
/// exactly that precedent's size and it scales with zoom like the stroke does.
pub(super) const CANVAS_EDGE_ARROW_BOARD_PX: f32 = 8.0;
/// An edge stroke's screen width (D345, measured on the fitted-board seed): the board width
/// (2 normal / 3 hovered / 4 selected board px) times zoom, floored at 1 screen px — at a
/// sub-100 % fit pure scaling made a normal edge 0.4 px at 20 % and 0.2 px at the 10 % zoom
/// floor, a dotted ghost in the pane capture while the miniature (floored since C5a) stayed
/// solid. One rule for both surfaces; the floor bites only below 50 % (normal), so the
/// 100 % drawing is exactly as before.
pub(super) fn canvas_edge_screen_stroke(board_width: f32, scale: f32) -> f32 {
    (board_width * scale).max(1.0)
}
/// An arrowhead's screen length (D345): [`CANVAS_EDGE_ARROW_BOARD_PX`] times zoom, floored
/// at 4 screen px on both surfaces — the miniature's C5a floor, now the pane's too, so a
/// fitted-down board keeps legible heads instead of 1.6 px specks at 20 %.
pub(super) fn canvas_edge_screen_head(scale: f32) -> f32 {
    (CANVAS_EDGE_ARROW_BOARD_PX * scale).max(4.0)
}
/// The edge popover's size in window pixels (C3): chrome, not board content, so it does not
/// scale with zoom (D9's panel rule). The pane draws at this size and
/// [`CanvasTab::edge_popover_rect`] / [`canvas_popover_origin`] use the same numbers.
pub(super) const CANVAS_EDGE_POPOVER_W: f32 = 284.0;
/// See [`CANVAS_EDGE_POPOVER_W`].
pub(super) const CANVAS_EDGE_POPOVER_H: f32 = 176.0;
/// The node-colour popover's size in window pixels (D338): the edge popover's chrome
/// discipline (fixed, unscaled, clamped on-surface) without its label box or end toggles —
/// a colour-swatch row, a hex row, and a Done row at the same 28 px row height.
pub(super) const CANVAS_NODE_POPOVER_W: f32 = 284.0;
/// See [`CANVAS_NODE_POPOVER_W`].
pub(super) const CANVAS_NODE_POPOVER_H: f32 = 120.0;
/// The text a new text card starts with.
pub(super) const CANVAS_NEW_CARD_TEXT: &str = "New card";
/// The long edge, in pixels, a group background picture is made at through the media thumbnail
/// store (C6 groups, slice 1b): large enough to fill a board group at high zoom, one bucket so a
/// changed picture replaces itself under one key (`window/group_background.rs`).
pub(super) const GROUP_BACKGROUND_MAX_SIDE: u32 = 1024;
/// The most background tiles one group may draw (C6 groups, slice 1b): a 1 px tile in a large
/// group at high zoom would otherwise mint thousands of image elements per frame. Past the cap
/// the group keeps its plain fill; the cap is a guard, not a design number.
pub(super) const MAX_GROUP_BACKGROUND_TILES: usize = 512;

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

/// Whether a vault path is a note, which the note editor may open. Everything else (a board, a
/// drawing, a picture) has its own view: as text in the note editor, one key would change its source.
pub(super) fn is_note_path(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".md")
}

/// Whether a vault path is a loose text file (`.json`, `.txt`): it opens in the editable text tab
/// instead of the read-only attachment preview, matching File → New JSON file / New text file.
/// Compared case-insensitively, like the canvas and note extension tests.
pub(super) fn is_loose_text_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".json") || lower.ends_with(".txt")
}

/// Why the creation prompt refused a name (C4, ticket §6): the window resolves each variant
/// through the catalog (`canvas.new_*`) into the prompt's error slot, keeping the prompt open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CanvasNewNameError {
    /// Nothing (or only whitespace) was typed.
    Empty,
    /// The name is not one usable file name at the vault root: it carries a path separator or a
    /// control character, is a dot name (`.`/`..`/leading dot), or `VaultPath::new` refuses the
    /// candidate it makes.
    Invalid,
    /// A vault file already has this name, comparing case-insensitively. Carries the candidate,
    /// so the refusal can name it.
    AlreadyExists(String),
}

/// The `.canvas` file name the creation prompt creates from what was typed (C4, owner ruling 2):
/// `Ok(candidate)` to create at the vault root, or the refusal to show inline. Pure, so the table
/// of cases is unit-tested without a window.
///
/// Rules: trim; empty after trimming refuses. A name is one file name at the root, so any `/` or
/// `\` refuses (a subfolder board is a rename later, not a creation choice), as does a control
/// character. A leading dot refuses — `.`, `..`, `.hidden` and a bare `.canvas` (an empty stem)
/// alike: `VaultPath::new` accepts `.hidden`, but the vault ignores dot components, so a board
/// named that way would be created and never appear in the tree. The candidate is then validated
/// by `VaultPath::new` itself (the rename bar's check, `window.rs` `step_rename`), which refuses
/// empty components and `.`/`..` components. `.canvas` is appended when the typed name does not
/// already end with it (case-insensitively) and never doubled when it does. Collision is checked
/// against `existing` (every vault-relative file path) case-insensitively — on a case-sensitive
/// filesystem `Canvas.canvas` and `canvas.canvas` could coexist, but two boards differing only
/// by case would confuse the tree and any case-insensitive filesystem the vault moves to; the
/// atomic create in [`create_canvas_file_atomic`] is the backstop for a file the list missed.
/// The typed name is still one file name; the returned vault path carries `folder` (empty at
/// the vault root).
pub(super) fn new_canvas_name_in(
    folder: &str,
    input: &str,
    existing: &[String],
) -> Result<String, CanvasNewNameError> {
    let name = input.trim();
    if name.is_empty() {
        return Err(CanvasNewNameError::Empty);
    }
    if name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(|c| c.is_control())
    {
        return Err(CanvasNewNameError::Invalid);
    }
    let file_name = if name.to_ascii_lowercase().ends_with(".canvas") {
        name.to_string()
    } else {
        format!("{name}.canvas")
    };
    let candidate = if folder.is_empty() {
        file_name
    } else {
        format!("{folder}/{file_name}")
    };
    if VaultPath::new(&candidate).is_err() {
        return Err(CanvasNewNameError::Invalid);
    }
    if existing
        .iter()
        .any(|path| path.eq_ignore_ascii_case(&candidate))
    {
        return Err(CanvasNewNameError::AlreadyExists(candidate));
    }
    Ok(candidate)
}

/// Validate a typed link-card address (C6 link cards, D337): trimmed, then accepted only
/// when `crossvault::link_action` classifies it `External` — the same allowlist activation
/// uses, so a card can never be created pointing at an address its own double-click would
/// refuse. The accepted address is stored exactly as trimmed (case preserved, like
/// `add_file_card`'s path); duplicates are allowed, so no collision check exists here. Pure.
pub(super) fn new_link_card_url(input: &str) -> Result<String, LinkCardUrlError> {
    let url = input.trim();
    if url.is_empty() {
        return Err(LinkCardUrlError::Empty);
    }
    if crate::crossvault::link_action(url) != crate::crossvault::LinkAction::External {
        return Err(LinkCardUrlError::Invalid);
    }
    Ok(url.to_string())
}

/// Why a typed link address refused (D337): the prompt shows both as its inline refusal,
/// staying open with the typed text untouched (the create prompt's pattern).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkCardUrlError {
    /// Nothing (or only whitespace) was typed.
    Empty,
    /// Not an allowlisted web/mail address — a relative path, a `file:` URL (file cards
    /// exist for those), a scheme-relative or control-smuggled spelling, or any other scheme.
    Invalid,
}

/// Why the atomic create refused (C4, owner ruling 2/7): the prompt shows `AlreadyExists` as the
/// inline collision refusal; `Io` carries the OS reason for the failed message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CanvasCreateError {
    /// The file is there: never overwritten, never truncated.
    AlreadyExists,
    /// The write itself failed, as text.
    Io(String),
}

/// Create the new board's file, and only create it (C4, owner ruling 7): the smallest honest home
/// for the write, chosen from the audit's candidates (§1.4). The session save cannot create a
/// file — `Session::open_document` reads an existing file and `Session::save` writes by document
/// id (`crates/workspace/src/contract.rs`), so a brand-new path fails every save — and the vault's
/// create-only `save_inner` (`expected: None` refuses an existing file and writes atomically) is
/// `pub(crate)` to vault-core, unreachable from here without a trait change in two crates. This
/// direct write in the window is the diagram save's own precedent (`diagram.rs` scene save) made
/// create-only and synced: the bytes go to a unique temporary file in the same folder (the
/// D291 synced-write discipline of `themepref::write_atomic`/`foldstore`: write, `sync_all`,
/// rename, sync the folder), and the temp is then hard-linked to the target, which fails rather
/// than replaces when the target appeared since the prompt's collision check. The temp is removed
/// either way, so no half board and no leftover temp survive a refusal. `path` is caller-validated
/// (`new_canvas_name_in` ran `VaultPath::new`); the file appears in the tree because the caller
/// refreshes the vault list, whose `list()` walks the disk fresh.
///
/// P2: this writes a document the window built (`CanvasDoc::default()`), never a parsed note
/// re-serialised; no note is read here at all.
pub(super) fn create_canvas_file_atomic(
    vault_root: &std::path::Path,
    path: &VaultPath,
    text: &str,
) -> Result<(), CanvasCreateError> {
    use std::io::Write;
    if vault_root.as_os_str().is_empty() {
        return Err(CanvasCreateError::Io("no vault is open".to_string()));
    }
    let target = vault_root.join(path.as_str());
    if target.symlink_metadata().is_ok() {
        return Err(CanvasCreateError::AlreadyExists);
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = vault_root.join(format!(".{file_name}.tmp-{}-{n}", std::process::id()));
    let written = (|| -> Result<(), CanvasCreateError> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| CanvasCreateError::Io(format!("{}: {e}", temp.display())))?;
        file.write_all(text.as_bytes())
            .map_err(|e| CanvasCreateError::Io(format!("{}: {e}", temp.display())))?;
        file.sync_all()
            .map_err(|e| CanvasCreateError::Io(format!("{}: {e}", temp.display())))?;
        drop(file);
        match std::fs::hard_link(&temp, &target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(CanvasCreateError::AlreadyExists)
            }
            Err(_error) => {
                // Windows' rename replaces an existing destination. Where the file system has no
                // hard links (FAT/exFAT), claim the name exclusively before replacing our own empty
                // placeholder so an existing board is never overwritten.
                #[cfg(windows)]
                {
                    if target.symlink_metadata().is_ok() {
                        Err(CanvasCreateError::AlreadyExists)
                    } else {
                        crate::durable::rename_new_windows(&temp, &target).map_err(|e| {
                            if e.kind() == std::io::ErrorKind::AlreadyExists {
                                CanvasCreateError::AlreadyExists
                            } else {
                                CanvasCreateError::Io(format!("{}: {e}", target.display()))
                            }
                        })
                    }
                }
                #[cfg(not(windows))]
                {
                    Err(CanvasCreateError::Io(format!(
                        "{}: {_error}",
                        target.display()
                    )))
                }
            }
        }
    })();
    let _ = std::fs::remove_file(&temp);
    written?;
    // Best effort, like `themepref::write_atomic`: make the creation itself survive a crash.
    #[cfg(unix)]
    if let Ok(dir_file) = std::fs::File::open(vault_root) {
        let _ = dir_file.sync_all();
    }
    Ok(())
}

/// Where a new file card's top-left goes so the card is centred on the visible board (C4, owner
/// ruling 4): the measured client centre through [`CanvasViewport::to_board`], less half the
/// default frame. Pure. An unmeasured client (no paint yet, so no centre exists) falls back to
/// (60, 60), the first grid slot the text-card add has always used — a card there is on the board
/// at the identity view and the user can drag it, where a centre computed from a zero size would
/// put it at a negative board point nobody can see. The caller passes the sizes the board surface
/// last measured (`CanvasTab::client`).
pub(super) fn canvas_centre_top_left(
    client_w: f32,
    client_h: f32,
    view: CanvasViewport,
) -> (i64, i64) {
    canvas_centre_top_left_sized(
        client_w,
        client_h,
        view,
        CANVAS_CARD_WIDTH,
        CANVAS_CARD_HEIGHT,
    )
}

/// [`canvas_centre_top_left`] for a frame of the caller's size (C6 groups, slice 1a): the
/// group create centres its 300x200 frame on the visible board exactly as the file-card
/// create centres the default card frame, through the same view and the same unmeasured
/// fallback slot. Pure.
pub(super) fn canvas_centre_top_left_sized(
    client_w: f32,
    client_h: f32,
    view: CanvasViewport,
    frame_w: i64,
    frame_h: i64,
) -> (i64, i64) {
    if client_w <= 1.0 || client_h <= 1.0 || !client_w.is_finite() || !client_h.is_finite() {
        return (60, 60);
    }
    let (centre_x, centre_y) = view.to_board(client_w / 2.0, client_h / 2.0);
    (
        (centre_x - frame_w as f32 / 2.0).round() as i64,
        (centre_y - frame_h as f32 / 2.0).round() as i64,
    )
}

/// A drop point in board pixels as a card's top-left (C4, owner ruling 6): the pointer's board
/// point, rounded to the integers the document stores. Pure; non-finite input (never produced by
/// a real pointer) reads as the fallback slot rather than a NaN cast.
pub(super) fn canvas_drop_top_left(board_x: f32, board_y: f32) -> (i64, i64) {
    if !board_x.is_finite() || !board_y.is_finite() {
        return (60, 60);
    }
    (board_x.round() as i64, board_y.round() as i64)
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

/// What a board selection names (C3): a node or an edge, never both — one enum so Delete, the
/// toolbar enablement and undo have a single answer, instead of two fields that could disagree.
/// Carried in [`CanvasSnapshot`] like the node selection before it, so undoing an edge delete
/// restores the edge *and* its selection, exactly as undoing a card delete does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CanvasSelection {
    /// The selected node's id.
    Node(String),
    /// The selected edge's id.
    Edge(String),
}

impl CanvasSelection {
    /// The selected node's id, when the selection is a node.
    pub(super) fn node_id(&self) -> Option<&str> {
        match self {
            CanvasSelection::Node(id) => Some(id),
            CanvasSelection::Edge(_) => None,
        }
    }

    /// The selected edge's id, when the selection is an edge.
    pub(super) fn edge_id(&self) -> Option<&str> {
        match self {
            CanvasSelection::Node(_) => None,
            CanvasSelection::Edge(id) => Some(id),
        }
    }
}

/// The floating edge popover open on one edge (C3): the edge's document id and its two one-line
/// boxes — the label (committed on Enter/outside press, cancelled on Esc, the sidebar property
/// box's discipline) and the hex colour (applied on its Apply button or Enter). The document
/// holds neither text until a commit writes it through `set_edge_label` / `set_edge_colour`
/// (P2: the box never serializes itself). It travels with the tab through the stash/restore
/// swap like `editing`, and `restore` clears it so an undo cannot resurrect a stale popover.
#[derive(Clone)]
pub(super) struct CanvasEdgeEdit {
    /// The document id of the edge being edited.
    pub(super) id: String,
    /// The one-line label box.
    pub(super) label_input: Entity<crate::textbox::TextBox>,
    /// The one-line hex colour box.
    pub(super) hex_input: Entity<crate::textbox::TextBox>,
}

/// The floating node-colour popover's state (D338): the node id plus the hex box. Unlike
/// the edge popover it carries no pending document edit — swatches and a valid hex apply
/// immediately, one undo step each — so closing it (Done, Esc, or any commit-first path)
/// only drops this state. It travels with the tab like `edge_edit`, and `restore` clears
/// it so an undo cannot resurrect a stale popover.
#[derive(Clone)]
pub(super) struct CanvasNodeEdit {
    /// The document id of the node being coloured.
    pub(super) id: String,
    /// The one-line hex colour box.
    pub(super) hex_input: Entity<crate::textbox::TextBox>,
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
    /// The file the board was read from; `None` only for a board constructed directly in tests.
    /// Since C4 the Canvas command creates a `.canvas` file and opens it file-backed, so no
    /// product path builds a pathless board any more (the model keeps the capability, and the
    /// `req_canvas_2` unsaved-board test pins it as a direct-construction unit test).
    pub(super) path: Option<VaultPath>,
    /// The board's nodes (array order is z-order) and edges, as the file holds them.
    pub(super) doc: CanvasDoc,
    /// The highest card number handed out, so a new card's id and its log line stay monotonic even
    /// after a card is deleted.
    pub(super) next_id: u64,
    /// The selected node or edge, if any (C3: one enum, see [`CanvasSelection`]).
    pub(super) selected: Option<CanvasSelection>,
    /// The edge the pointer is over, if any (C3 hover): view state only, like `view` — it never
    /// enters `doc` or a snapshot, so hovering cannot dirty the board.
    pub(super) hovered_edge: Option<String>,
    /// The first node of a pending link, set by the Link button.
    pub(super) link_from: Option<String>,
    /// Where the pointer is, in board-local screen pixels, while a link is pending (C3 link
    /// preview): the preview segment's far end. View state only, like `hovered_edge`.
    pub(super) link_pointer: Option<(f32, f32)>,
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
    /// The floating edge popover currently open, if any (C3). Like `editing` it travels with
    /// the tab through the stash/restore swap, and `restore` clears it.
    pub(super) edge_edit: Option<CanvasEdgeEdit>,
    /// The floating node-colour popover currently open, if any (D338). Like `edge_edit`
    /// it travels with the tab through the stash/restore swap, and `restore` clears it.
    pub(super) node_edit: Option<CanvasNodeEdit>,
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
            .field("hovered_edge", &self.hovered_edge)
            .field("link_from", &self.link_from)
            .field("link_pointer", &self.link_pointer)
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
    /// The node or edge that was selected then, restored with the document.
    pub(super) selected: Option<CanvasSelection>,
}

/// How many structural changes one board remembers (Q9). A snapshot is the whole document, so the
/// bound is what keeps a long session's memory flat; the oldest step goes first.
pub(super) const CANVAS_UNDO_LIMIT: usize = 50;

/// What a save would do, decided before a byte is written (ticket §17 C2, Q10). The window reads
/// the board's file through the session and hands the text here, so the rule that refuses to
/// overwrite a board changed on disk has one answer, and a test can pin it without a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CanvasSavePlan {
    /// The board has no file: never written. Since C4 the command creates the file first, so this
    /// is the defensive arm for a directly-constructed board (tests), not a product state.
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

/// A rect's centre in board pixels.
pub(super) fn rect_centre(rect: &CanvasRect) -> (f32, f32) {
    (
        rect.x as f32 + rect.width as f32 / 2.0,
        rect.y as f32 + rect.height as f32 / 2.0,
    )
}

/// The side a rect at `from` should face toward `to` (C3 connect sides): the dominant
/// axis of the centre delta decides — horizontal on a tie (`|dx| >= |dy|`) — and its sign the
/// side (`dx > 0` faces right, `dy > 0` faces down). Equal points face nothing: `None`, and the
/// caller then writes no sides, as a degenerate link has no facing.
pub(super) fn facing_side(from: (f32, f32), to: (f32, f32)) -> Option<Side> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    if dx.abs() >= dy.abs() {
        Some(if dx > 0.0 { Side::Right } else { Side::Left })
    } else {
        Some(if dy > 0.0 { Side::Bottom } else { Side::Top })
    }
}

/// The facing sides for an edge from `from_rect` to `to_rect` (C3): each end's side faces the
/// other rect's centre, by [`facing_side`]'s rule — kind-blind, so a group target works exactly
/// like a card. Equal centres write no sides at all.
pub(super) fn facing_sides(
    from_rect: &CanvasRect,
    to_rect: &CanvasRect,
) -> (Option<Side>, Option<Side>) {
    let from_side = facing_side(rect_centre(from_rect), rect_centre(to_rect));
    // facing_side only ever returns the four spec sides, so the Other arm is unreachable; it
    // is folded into Bottom rather than inventing a fifth case.
    let to_side = from_side.as_ref().map(|side| match side {
        Side::Right => Side::Left,
        Side::Left => Side::Right,
        Side::Bottom => Side::Top,
        Side::Top | Side::Other(_) => Side::Bottom,
    });
    (from_side, to_side)
}

/// Where an edge meets a rect (C3): the midpoint of the named side, or the centre for `None`
/// and for any side this build does not know — the painter's long-standing endpoint rule,
/// stated once in board pixels for the painter, the hit test and the link preview alike.
pub(super) fn rect_side_point(rect: &CanvasRect, side: Option<&Side>) -> (f32, f32) {
    let (x, y) = (rect.x as f32, rect.y as f32);
    let (w, h) = (rect.width as f32, rect.height as f32);
    match side {
        Some(Side::Top) => (x + w / 2.0, y),
        Some(Side::Right) => (x + w, y + h / 2.0),
        Some(Side::Bottom) => (x + w / 2.0, y + h),
        Some(Side::Left) => (x, y + h / 2.0),
        _ => (x + w / 2.0, y + h / 2.0),
    }
}

/// The frame an edge endpoint reads for one node (C5a extraction): the node's real rect, or —
/// for an unknown node, whose raw value is the only frame it has — the rounded
/// `x`/`y`/`width`/`height` numbers the placeholder card draws from. Shared by
/// the full pane (`CanvasTab::edge_endpoint_board`) and the embed miniature
/// (`window/embed.rs`), so an edge ends at the same place on both surfaces. The node itself is
/// never touched: this only reads its raw numbers.
pub(super) fn canvas_node_frame(node: &CanvasNode) -> Option<CanvasRect> {
    if let Some(rect) = node.rect() {
        return Some(rect);
    }
    let CanvasNode::Unknown(value) = node else {
        return None;
    };
    let number = |key: &str, fallback: i64| {
        value
            .get(key)
            .and_then(|v| v.as_f64())
            .map(|v| v.round() as i64)
            .unwrap_or(fallback)
    };
    Some(CanvasRect::new(
        number("x", 0),
        number("y", 0),
        number("width", CANVAS_CARD_WIDTH),
        number("height", CANVAS_CARD_HEIGHT),
    ))
}

/// Where an edge ends at `node_id` on `side` in `doc`, in board pixels (C5a extraction of
/// [`CanvasTab::edge_endpoint_board`]): the side's midpoint by [`rect_side_point`] for a framed
/// node; an unknown node's raw-frame centre. `None` when the node is not on the board. The full
/// pane and the embed miniature share this one endpoint rule.
pub(super) fn canvas_edge_endpoint(
    doc: &CanvasDoc,
    node_id: &str,
    side: Option<&Side>,
) -> Option<(f32, f32)> {
    let node = doc.nodes.iter().find(|node| node.id() == node_id)?;
    let rect = canvas_node_frame(node)?;
    if matches!(node, CanvasNode::Unknown(_)) {
        return Some(rect_centre(&rect));
    }
    Some(rect_side_point(&rect, side))
}

/// The label and group flag the pane draws for a known node (C5a extraction): a text card's
/// Markdown (or the pane's `(empty card)` for a blank one), a file card's base name, a link
/// card's URL, a group card's label (or `Group`). An unknown node yields an empty label and
/// `false` — the pane draws those from [`canvas_unknown_label`] before ever asking here.
/// Whether a file card's path is broken (C6 broken cards, D340; ticket §8): the path is
/// not a vault-relative path a card could hold, or it names no file in the vault's file
/// list. The window's `files` list is sorted (built from the session walk), so membership
/// is one binary search. Pure, so the pane, the double-click routing, and the tests share
/// one answer.
pub(super) fn canvas_file_broken(files: &[VaultPath], path: &str) -> bool {
    match VaultPath::new(path) {
        Ok(valid) => files.binary_search(&valid).is_err(),
        Err(_) => true,
    }
}

pub(super) fn canvas_node_label(node: &CanvasNode) -> (String, bool) {
    match node {
        CanvasNode::Text(card) => (
            if card.text.trim().is_empty() {
                "(empty card)".to_string()
            } else {
                card.text.clone()
            },
            false,
        ),
        CanvasNode::File(card) => (
            card.file
                .rsplit('/')
                .next()
                .unwrap_or(card.file.as_str())
                .to_string(),
            false,
        ),
        CanvasNode::Link(card) => (card.url.clone(), false),
        CanvasNode::Group(card) => (
            card.label.clone().unwrap_or_else(|| "Group".to_string()),
            true,
        ),
        CanvasNode::Unknown(_) => (String::new(), false),
    }
}

/// The placeholder label of an unknown node (C5a extraction of the pane's inline wording): its
/// raw `type` (or `unknown`) and its string `id` when it carries one.
pub(super) fn canvas_unknown_label(node: &CanvasNode) -> String {
    let CanvasNode::Unknown(value) = node else {
        return String::new();
    };
    let kind = value
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let id = node.id();
    if id.is_empty() {
        format!("Unknown {kind} node")
    } else {
        format!("Unknown {kind} node {id}")
    }
}

/// The palette tokens [`canvas_export_raster`] paints with (D339): the pane's own tokens
/// passed in as arguments so the rasteriser stays headless-testable with sentinels (the
/// `canvas_colour_rgb` discipline). `presets` are 1 error, 2 warning, 3 success, 4 info,
/// 5 link, 6 accent — the same array the paint sites build.
pub(super) struct CanvasExportPalette {
    /// The board background (the raster's base fill and the dot grid's field).
    pub(super) background: u32,
    /// Card fills.
    pub(super) surface: u32,
    /// The plain card border.
    pub(super) border: u32,
    /// Group/unknown borders, group labels, unknown labels, and the dot grid.
    pub(super) border_subtle: u32,
    /// Card label ink.
    pub(super) text: u32,
    /// Muted label ink (groups and unknown placeholders).
    pub(super) muted: u32,
    /// The edge fallback stroke (a spec-less edge).
    pub(super) accent: u32,
    /// Preset colour tokens 1–6.
    pub(super) presets: [u32; 6],
}

fn export_pixel(colour: u32) -> [u8; 4] {
    [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8, 255]
}

/// Fill the float rectangle `(x, y, w, h)` in raster pixels, clipped to the raster (D339):
/// the export rasteriser's own fill, because media's `Rect` is unsigned and a card can sit
/// partly off-screen.
fn export_fill(
    raster: &mut regolith_markdown_media::Raster,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    colour: u32,
) {
    let x0 = x.floor().max(0.0) as i64;
    let y0 = y.floor().max(0.0) as i64;
    let x1 = (x + w).ceil().min(raster.width as f32) as i64;
    let y1 = (y + h).ceil().min(raster.height as f32) as i64;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let px = export_pixel(colour);
    for row in y0..y1 {
        let base = ((row as usize) * raster.width as usize) * 4;
        for col in x0..x1 {
            let i = base + (col as usize) * 4;
            raster.rgba[i..i + 4].copy_from_slice(&px);
        }
    }
}

/// Rasterise the *visible* board (D339, ticket §11) at the current view into a PNG-ready
/// raster: the pane's drawing rules at the measured client size — dot grid, group fills
/// behind, edges, then cards; D338 tints (node colour border, group fill-mix, an unknown
/// node's raw colour); labels from `canvas_node_label`/`canvas_unknown_label`, first line
/// only. Recorded fidelity gaps against the pane: text cards export their first line (the
/// pane face is a full Markdown editor), group background *pictures* are omitted (plain
/// fill — the embed miniature's precedented gap), and no selection/hover/editor chrome is
/// drawn. `None` when the client is unmeasured (≤1 px either way), mirroring the refuse
/// path in `drop_point`. Pure: no files, no window.
pub(super) fn canvas_export_raster(
    doc: &CanvasDoc,
    view: &CanvasViewport,
    client_w: f32,
    client_h: f32,
    palette: &CanvasExportPalette,
    text_px: f32,
) -> Option<regolith_markdown_media::Raster> {
    if !client_w.is_finite() || !client_h.is_finite() || client_w <= 1.0 || client_h <= 1.0 {
        return None;
    }
    let width = client_w.round().max(1.0) as u32;
    let height = client_h.round().max(1.0) as u32;
    let mut raster = regolith_markdown_media::Raster::from_fn(width, height, |_, _| {
        export_pixel(palette.background)
    });
    let scale = view.scale_or_one();
    // The dot grid (the pane's rule): dots on board points 12 px past each 24 px multiple,
    // 2 px squares in the subtle border token.
    let spacing = 24.0 * scale;
    if spacing > 0.0 {
        let dot_px = export_pixel(palette.border_subtle);
        let first_x = (12.0 * scale + view.pan_x).rem_euclid(spacing);
        let first_y = (12.0 * scale + view.pan_y).rem_euclid(spacing);
        let mut y = first_y;
        while y < height as f32 {
            let mut x = first_x;
            while x < width as f32 {
                let xi = x.floor() as i64;
                let yi = y.floor() as i64;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let (px, py) = (xi + dx, yi + dy);
                        if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
                            let i = ((py as usize) * width as usize + px as usize) * 4;
                            raster.rgba[i..i + 4].copy_from_slice(&dot_px);
                        }
                    }
                }
                x += spacing;
            }
            y += spacing;
        }
    }
    let stroke = (2.0 * scale).max(1.0);
    let line = |raster: &mut regolith_markdown_media::Raster,
                from: (f32, f32),
                to: (f32, f32),
                colour: u32| {
        regolith_markdown_media::draw(
            raster,
            &regolith_markdown_media::Annotation::Line {
                from,
                to,
                width: stroke,
                color: export_pixel(colour),
            },
        );
    };
    let stroke_rect = |raster: &mut regolith_markdown_media::Raster,
                       x: f32,
                       y: f32,
                       w: f32,
                       h: f32,
                       colour: u32| {
        let (x2, y2) = (x + w, y + h);
        line(raster, (x, y), (x2, y), colour);
        line(raster, (x2, y), (x2, y2), colour);
        line(raster, (x2, y2), (x, y2), colour);
        line(raster, (x, y2), (x, y), colour);
    };
    let label_size = (text_px * scale).max(1.0);
    let draw_label =
        |raster: &mut regolith_markdown_media::Raster, x: f32, y: f32, label: &str, colour: u32| {
            let text = crate::oneline::one_line(label);
            if text.is_empty() {
                return;
            }
            regolith_markdown_media::draw(
                raster,
                &regolith_markdown_media::Annotation::Text {
                    at: (x + 8.0 * scale, y + 8.0 * scale + label_size),
                    text,
                    size: label_size,
                    color: export_pixel(colour),
                },
            );
        };
    // Groups first (the pane's passes: groups → edges → cards).
    for node in &doc.nodes {
        let CanvasNode::Group(_) = node else {
            continue;
        };
        let Some(rect) = canvas_node_frame(node) else {
            continue;
        };
        let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
        let (w, h) = view.size(rect.width.max(24) as f32, rect.height.max(18) as f32);
        let tint = node
            .color()
            .map(|spec| canvas_colour_rgb(Some(spec), palette.border_subtle, palette.presets));
        let fill = match tint {
            Some(t) => mix(t, mix(palette.background, palette.surface, 0.5), 0.5),
            None => mix(palette.background, palette.surface, 0.5),
        };
        export_fill(&mut raster, left, top, w, h, fill);
        stroke_rect(
            &mut raster,
            left,
            top,
            w,
            h,
            tint.unwrap_or(palette.border_subtle),
        );
        let (label, _) = canvas_node_label(node);
        draw_label(&mut raster, left, top, &label, palette.muted);
    }
    // Edges: endpoints by the one rule; a dangling endpoint skips the edge (the pane's rule).
    for edge in &doc.edges {
        let (Some((bx1, by1)), Some((bx2, by2))) = (
            canvas_edge_endpoint(doc, &edge.from_node, edge.from_side.as_ref()),
            canvas_edge_endpoint(doc, &edge.to_node, edge.to_side.as_ref()),
        ) else {
            continue;
        };
        let (from, to) = (view.to_screen(bx1, by1), view.to_screen(bx2, by2));
        let colour = canvas_colour_rgb(edge.color.as_deref(), palette.accent, palette.presets);
        line(&mut raster, from, to, colour);
        let head = (8.0 * scale).max(4.0);
        if edge.to_shape() == &EdgeEnd::Arrow
            && let Some(tri) = crate::diagramtab::arrowhead(from, to, head)
        {
            for i in 0..3 {
                line(&mut raster, tri[i], tri[(i + 1) % 3], colour);
            }
        }
        if edge.from_shape() == &EdgeEnd::Arrow
            && let Some(tri) = crate::diagramtab::arrowhead(to, from, head)
        {
            for i in 0..3 {
                line(&mut raster, tri[i], tri[(i + 1) % 3], colour);
            }
        }
        let label = edge.label.as_deref().unwrap_or("");
        if !label.trim().is_empty() {
            let mid = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            let text = crate::oneline::one_line(label);
            if let Some((bx, _by, bw, _)) =
                regolith_markdown_media::text_box(&text, (0.0, 0.0), label_size)
            {
                draw_label(
                    &mut raster,
                    mid.0 - bw / 2.0 - bx - 8.0 * scale,
                    mid.1 - label_size,
                    label,
                    palette.muted,
                );
            }
        }
    }
    // Cards (and unknown placeholders) last, over every edge end — the pane's rule.
    for node in &doc.nodes {
        if matches!(node, CanvasNode::Group(_)) {
            continue;
        }
        let Some(rect) = canvas_node_frame(node) else {
            continue;
        };
        let is_unknown = matches!(node, CanvasNode::Unknown(_));
        let (label, _) = if is_unknown {
            (canvas_unknown_label(node), false)
        } else {
            canvas_node_label(node)
        };
        let kind_border = if is_unknown {
            palette.border_subtle
        } else {
            palette.border
        };
        let spec: Option<&str> = match node {
            CanvasNode::Unknown(value) => value.get("color").and_then(|c| c.as_str()),
            _ => node.color(),
        };
        let tint = spec.map(|s| canvas_colour_rgb(Some(s), kind_border, palette.presets));
        let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
        let (w, h) = view.size(
            rect.width.max(if is_unknown { 60 } else { 24 }) as f32,
            rect.height.max(if is_unknown { 30 } else { 18 }) as f32,
        );
        export_fill(&mut raster, left, top, w, h, palette.surface);
        stroke_rect(&mut raster, left, top, w, h, tint.unwrap_or(kind_border));
        draw_label(
            &mut raster,
            left,
            top,
            &label,
            if is_unknown {
                palette.muted
            } else {
                palette.text
            },
        );
    }
    Some(raster)
}

/// How a decoded group background picture is fitted into its group (C6 groups, slice 1b): the
/// drawing decision `backgroundStyle` resolves to, kept apart from the document's spelling so
/// the pane's three fits have one pure mapping to test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupBackgroundFit {
    /// Fill the whole group rectangle, cropping overflow (`cover`).
    Cover,
    /// Fit the whole picture inside the rectangle, preserving aspect (`ratio`).
    Ratio,
    /// Tile the picture at its natural size (`repeat`).
    Repeat,
}

/// Resolve a group's `backgroundStyle` to its fit (C6 groups, slice 1b). The format names no
/// default for an absent style (ticket §3's group row lists the values only, and `canvas.rs`
/// carries no default helper for it, unlike the edge ends' spec defaults), so absent settles as
/// `cover` here; an unrecognised spelling (`BackgroundStyle::Other`) draws as `cover` too — its
/// bytes stay untouched in the file until a set (writes `cover`) or a clear (removes both)
/// overwrites them.
pub(super) fn group_background_fit(style: Option<&BackgroundStyle>) -> GroupBackgroundFit {
    match style {
        Some(BackgroundStyle::Ratio) => GroupBackgroundFit::Ratio,
        Some(BackgroundStyle::Repeat) => GroupBackgroundFit::Repeat,
        _ => GroupBackgroundFit::Cover,
    }
}

/// The vault-relative background path a group draws from (C6 groups, slice 1b): the stored
/// spelling exactly, when it is one usable vault path — non-blank and [`VaultPath::new`]-valid
/// (no leading `/`, no `..`/`.`/empty component, no backslash). Anything else (absent, blank,
/// absolute or escaping the vault) answers `None`: the group draws its plain fill and no picture
/// is ever requested for a path outside the vault.
/// Every group's usable background source on a board (D343): `(group id, vault path)`
/// pairs in document order, through [`group_background_source`]'s filter (blank/absent/
/// absolute/escaping stored paths skipped, never requested). The one collection the pane
/// pre-pass and the embed miniature's prefetch/sweep both ask through, so the two surfaces
/// can never disagree about which groups carry a picture.
pub(super) fn group_background_sources(doc: &CanvasDoc) -> Vec<(String, String)> {
    doc.nodes
        .iter()
        .filter_map(|node| {
            let CanvasNode::Group(group) = node else {
                return None;
            };
            let path = group_background_source(group)?;
            Some((group.frame.id.clone(), path))
        })
        .collect()
}

pub(super) fn group_background_source(group: &GroupNode) -> Option<String> {
    let path = group.background.as_ref()?;
    if path.trim().is_empty() {
        return None;
    }
    VaultPath::new(path)
        .ok()
        .map(|path| path.as_str().to_string())
}

/// Whether a vault path names a file the media thumbnail store can decode as a group
/// background (C6 groups, slice 1b): the raster formats `media`'s thumbnail dispatch decodes
/// (PNG, JPEG, JPEG XL, WebP — `crates/media/src/thumbnail.rs` `decode_thumbnail`), by
/// extension, case-insensitively. PDF and SVG are out: the store has no decoder for them here,
/// so they never pass the picker filter and never draw.
pub(super) fn group_background_eligible(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "jxl" | "webp"
    )
}

/// The rows the Set-group-background picker lists (C6 groups, slice 1b): the vault's
/// [`group_background_eligible`] files whose path contains `query` when that is not empty,
/// sorted by path. The same query rule `overlays::files_matching` gives the other file pickers
/// (`files_with_extension`, `all_files`); only the extension predicate differs.
/// One closed board prepared for rename rewriting (D341): its path, its document as read,
/// and how many cards the rewrite changes. Preparation reads and rewrites in memory only;
/// the window writes after every board is prepared (mirrors the vault plan's
/// prepare-first discipline).
pub(super) struct PreparedCanvasRewrite {
    /// The board file to rewrite (never an open board's path).
    pub(super) path: VaultPath,
    /// The board as read, before the rewrite — the temp tab's `saved_doc` baseline.
    pub(super) doc: CanvasDoc,
    /// Cards the rewrite changes on this board.
    pub(super) cards: usize,
}

/// Prepare every closed board a rename touches (D341): each `.canvas` file in `files`
/// that is not an open board (`open_paths`) is read through `read` (UTF-8 text, `None`
/// when unreadable); boards that parse and carry a matching path come back prepared.
/// Unreadable/unparseable boards are counted in `skipped`, never prepared — a board the
/// app cannot safely rewrite must not block a rename (the vault plan's ambiguous-link
/// posture). Pure apart from the caller's `read` closure, so the tests drive it with a
/// map.
pub(super) fn prepare_canvas_rewrites(
    files: &[VaultPath],
    open_paths: &std::collections::BTreeSet<VaultPath>,
    from: &str,
    to: &str,
    read: impl Fn(&VaultPath) -> Option<String>,
) -> (Vec<PreparedCanvasRewrite>, usize) {
    let mut prepared = Vec::new();
    let mut skipped = 0;
    for path in files {
        if open_paths.contains(path) || !is_canvas_path(path.as_str()) {
            continue;
        }
        let Some(text) = read(path) else {
            skipped += 1;
            continue;
        };
        let doc = match CanvasDoc::parse(&text) {
            Ok(doc) => doc,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        // Probe on a clone: the prepared entry hands back the ORIGINAL document, so the
        // caller's temp tab starts clean (`saved_doc == doc`) and its own rewrite is the
        // change its save writes.
        let mut probe = doc.clone();
        let cards = probe.rewrite_file_paths(from, to);
        if cards > 0 {
            prepared.push(PreparedCanvasRewrite {
                path: path.clone(),
                doc,
                cards,
            });
        }
    }
    (prepared, skipped)
}

pub(super) fn group_background_files(files: &[String], query: &str) -> Vec<String> {
    let query = query.trim().to_ascii_lowercase();
    let mut out: Vec<String> = files
        .iter()
        .filter(|path| group_background_eligible(path))
        .filter(|path| query.is_empty() || path.to_ascii_lowercase().contains(&query))
        .cloned()
        .collect();
    out.sort();
    out
}

/// A PNG's pixel size from its header (C6 groups, slice 1b): the width and height `IHDR`
/// declares, or `None` for anything that is not a PNG with a positive size. The background
/// pictures the pane draws are the thumbnail store's PNGs, so this is where a `repeat` tile's
/// natural size comes from without decoding anything on the render path.
pub(super) fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (width > 0 && height > 0).then_some((width, height))
}

/// The tile origins, in box-local screen pixels, a `repeat` background draws at (C6 groups,
/// slice 1b): `(0, 0)` stepping by the tile size in both axes while the origin lies inside a
/// `box_w`×`box_h` box, so a tile starting inside the box draws (and is clipped at its edge) and
/// one starting on or past the far edge does not. `None` when any measure is not positive and
/// finite, or when the grid would exceed [`MAX_GROUP_BACKGROUND_TILES`] tiles — the caller then
/// keeps the group's plain fill.
pub(super) fn group_background_tiles(
    box_w: f32,
    box_h: f32,
    tile_w: f32,
    tile_h: f32,
) -> Option<Vec<(f32, f32)>> {
    if ![box_w, box_h, tile_w, tile_h]
        .iter()
        .all(|value| value.is_finite() && *value > 0.0)
    {
        return None;
    }
    let count = (box_w / tile_w).ceil() * (box_h / tile_h).ceil();
    if !count.is_finite() || count > MAX_GROUP_BACKGROUND_TILES as f32 {
        return None;
    }
    let mut out = Vec::with_capacity(count as usize);
    let mut y = 0.0;
    while y < box_h {
        let mut x = 0.0;
        while x < box_w {
            out.push((x, y));
            x += tile_w;
        }
        y += tile_h;
    }
    Some(out)
}

/// The distance from `(x, y)` to the segment `(x1, y1)..(x2, y2)` (C3 edge hit test): the
/// perpendicular distance inside the segment, the nearer endpoint's distance beyond either
/// end, and a point's distance to the single point of a zero-length segment.
pub(super) fn distance_to_segment(x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let len_sq = dx * dx + dy * dy;
    if len_sq == 0.0 {
        return ((x - x1) * (x - x1) + (y - y1) * (y - y1)).sqrt();
    }
    let t = (((x - x1) * dx + (y - y1) * dy) / len_sq).clamp(0.0, 1.0);
    let (px, py) = (x1 + t * dx, y1 + t * dy);
    ((x - px) * (x - px) + (y - py) * (y - py)).sqrt()
}

/// A colour spec's RGB (C3 edges, D338 nodes): `None` is the caller's fallback (the palette
/// accent at the edge paint site, the node's kind border at the node paint sites); a preset
/// `"1"`..`"6"` is one of the six palette tokens the caller passes in `presets`, chosen by
/// role at the paint site — 1 error, 2 warning, 3 success, 4 info, 5 link, 6 accent — so no
/// colour literal lives in the window code (D255); any other string is read as a hex colour
/// by the settings parser (`themepref::parse_hex_color`, alpha dropped: strokes and borders
/// are opaque), and a string that is neither a preset nor a hex colour falls back rather
/// than vanishing. The palette values arrive as arguments because this module stays
/// headless-testable without a theme.
pub(super) fn canvas_colour_rgb(spec: Option<&str>, fallback: u32, presets: [u32; 6]) -> u32 {
    let Some(spec) = spec else {
        return fallback;
    };
    match spec {
        "1" => presets[0],
        "2" => presets[1],
        "3" => presets[2],
        "4" => presets[3],
        "5" => presets[4],
        "6" => presets[5],
        other => crate::themepref::parse_hex_color(other).map_or(fallback, |c| {
            (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
        }),
    }
}

/// Where the edge popover's top-left goes for a midpoint at board-local screen `(mid_x, mid_y)`
/// (C3): centred on the midpoint, then clamped on-surface with a 12 px margin — the card
/// panel's clamp discipline, stated for a panel that must never spill off the board it floats
/// over. An unmeasured client (zero size, first frame) clamps to the margin corner.
pub(super) fn canvas_popover_origin(
    mid_x: f32,
    mid_y: f32,
    client_w: f32,
    client_h: f32,
) -> (f32, f32) {
    canvas_popover_origin_sized(
        mid_x,
        mid_y,
        client_w,
        client_h,
        CANVAS_EDGE_POPOVER_W,
        CANVAS_EDGE_POPOVER_H,
    )
}

/// [`canvas_popover_origin`] at a caller's popover size (D338's node-colour popover):
/// centred on the anchor point, clamped on-surface with the same 12 px margin.
pub(super) fn canvas_popover_origin_sized(
    mid_x: f32,
    mid_y: f32,
    client_w: f32,
    client_h: f32,
    popover_w: f32,
    popover_h: f32,
) -> (f32, f32) {
    let margin = 12.0;
    let max_x = (client_w - popover_w - margin).max(margin);
    let max_y = (client_h - popover_h - margin).max(margin);
    (
        (mid_x - popover_w / 2.0).clamp(margin, max_x),
        (mid_y - popover_h / 2.0).clamp(margin, max_y),
    )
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

/// How far a tree-row press must move before it is a drag onto the board, not a click that
/// opens the file (C4, owner ruling 6): the tab tear-off's 8 px axis threshold
/// (`tabs::should_tear_off`), so a plain click still opens exactly as before.
pub(super) const TREE_DRAG_THRESHOLD_PX: f32 = 8.0;

/// Whether the pointer moved past [`TREE_DRAG_THRESHOLD_PX`] from `start` on either axis — the
/// tear-off rule (`tabs.rs`): the bigger axis decides, so a mostly-horizontal drag onto the
/// board arms on its horizontal movement alone. Pure.
pub(super) fn tree_drag_past_threshold(start: (f32, f32), pointer: (f32, f32)) -> bool {
    (pointer.0 - start.0).abs() > TREE_DRAG_THRESHOLD_PX
        || (pointer.1 - start.1).abs() > TREE_DRAG_THRESHOLD_PX
}

/// A drag that began as a press on a tree file row (C4, owner ruling 6): the vault-relative path
/// and the row's basename (the ghost label's text), captured at the press. Capturing both at arm
/// time is the virtualized-row mitigation: the row element may unmount when the tree scrolls or
/// the frame rebuilds mid-drag, but the drag lives on the window, and neither the drop nor the
/// ghost reads the row again. `armed` latches: once past the threshold the press is a drag even
/// if the pointer comes back within it, so the click that follows a release over the row can be
/// suppressed instead of opening the file under the dropped card. Folder rows never create one.
#[derive(Clone, Debug)]
pub(super) struct TreeCanvasDrag {
    /// The vault-relative path of the dragged file.
    pub(super) path: String,
    /// The file's basename, for the pointer-following ghost label.
    pub(super) name: String,
    /// Where the press went down, in window pixels.
    pub(super) start: (f32, f32),
    /// Where the pointer was last seen, in window pixels (the ghost's anchor).
    pub(super) pointer: (f32, f32),
    /// Whether the press has moved past [`TREE_DRAG_THRESHOLD_PX`].
    pub(super) armed: bool,
}

impl TreeCanvasDrag {
    pub(super) fn new(path: &str, name: &str, start: (f32, f32)) -> TreeCanvasDrag {
        TreeCanvasDrag {
            path: path.to_string(),
            name: name.to_string(),
            start,
            pointer: start,
            armed: false,
        }
    }
}

/// A connection being dragged from a Mermaid node's socket. Coordinates are board-local pixels
/// (the diagram layout's coordinate space), captured from the pointer on press and move.
#[derive(Clone, Debug)]
pub(super) struct DiagramConnectDrag {
    pub(super) from: String,
    pub(super) start: (f32, f32),
    pub(super) pointer: (f32, f32),
    pub(super) hover_target: Option<String>,
    pub(super) moved: bool,
}

pub(super) const DIAGRAM_CONNECT_DRAG_THRESHOLD_PX: f32 = 5.0;

impl DiagramConnectDrag {
    pub(super) fn new(from: &str, pointer: (f32, f32)) -> Self {
        Self {
            from: from.to_string(),
            start: pointer,
            pointer,
            hover_target: None,
            moved: false,
        }
    }

    pub(super) fn update(&mut self, pointer: (f32, f32), hover_target: Option<String>) -> bool {
        let moved = self.moved
            || (pointer.0 - self.start.0).hypot(pointer.1 - self.start.1)
                > DIAGRAM_CONNECT_DRAG_THRESHOLD_PX;
        let changed =
            self.pointer != pointer || self.hover_target != hover_target || self.moved != moved;
        self.pointer = pointer;
        self.hover_target = hover_target;
        self.moved = moved;
        changed
    }
}

/// The click-to-connect flow the Add edge toolbar/menu action arms: pick a source node, then a
/// target node, so an edge is never made between two arbitrary nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DiagramConnectMode {
    PickSource,
    From(String),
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

    /// The selected node's id, when a node is selected (C3): the one answer for every
    /// node-only reader (the resize handle, drag arming, linking) — an edge selection reads
    /// as no node selected, so none of them can mistake an edge for its endpoint.
    pub(super) fn selected_node(&self) -> Option<&str> {
        self.selected.as_ref().and_then(CanvasSelection::node_id)
    }

    /// The selected edge's id, when an edge is selected (C3).
    pub(super) fn selected_edge(&self) -> Option<&str> {
        self.selected.as_ref().and_then(CanvasSelection::edge_id)
    }

    /// The selected node's id when the selection is a group (C6 groups, slice 1b): the one
    /// answer the set/clear background commands act on, so a text selection, an edge
    /// selection and no selection all read as "no group is selected" alike.
    pub(super) fn selected_group(&self) -> Option<&str> {
        let id = self.selected_node()?;
        matches!(
            self.doc.nodes.iter().find(|node| node.id() == id),
            Some(CanvasNode::Group(_))
        )
        .then_some(id)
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
        self.link_pointer = None;
        self.hovered_edge = None;
        self.drag = None;
        self.resize = None;
        self.pan_gesture = None;
        self.editing = None;
        self.edge_edit = None;
        self.node_edit = None;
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

    /// Where an edge ends at node `node_id` on `side`, in board pixels (C3): the side's
    /// midpoint by [`rect_side_point`] for a framed node; an unknown node's raw numbers give
    /// its fallback rect and the side is ignored (its centre) — a side spelling aimed at a
    /// frame this build does not interpret has nothing to aim at. `None` when the node is not
    /// on the board at all, which is also what drops a dangling edge from the drawing.
    pub(super) fn edge_endpoint_board(
        &self,
        node_id: &str,
        side: Option<&Side>,
    ) -> Option<(f32, f32)> {
        // The one endpoint rule (`canvas_edge_endpoint`): shared with the embed miniature (C5a).
        canvas_edge_endpoint(&self.doc, node_id, side)
    }

    /// The edge under a window point, if any (C3 hit test): the last edge (topmost in paint
    /// order) whose segment comes within [`CANVAS_EDGE_HIT_PX`] window pixels of the point.
    /// The point is made board-local against the measured surface origin first, like
    /// `resize_handle_hit`; before the surface is measured there is no hit. Endpoints go
    /// through the view, so the test is in screen pixels at every zoom.
    pub(super) fn edge_at(&self, window_pointer: (f32, f32)) -> Option<String> {
        let (origin_x, origin_y, client_w, client_h) = self.client.get();
        if client_w <= 1.0 || client_h <= 1.0 {
            return None;
        }
        let local = (window_pointer.0 - origin_x, window_pointer.1 - origin_y);
        let mut hit: Option<String> = None;
        for edge in &self.doc.edges {
            let (Some(from), Some(to)) = (
                self.edge_endpoint_board(&edge.from_node, edge.from_side.as_ref()),
                self.edge_endpoint_board(&edge.to_node, edge.to_side.as_ref()),
            ) else {
                continue;
            };
            let (from, to) = (
                self.view.to_screen(from.0, from.1),
                self.view.to_screen(to.0, to.1),
            );
            if distance_to_segment(local.0, local.1, from.0, from.1, to.0, to.1)
                <= CANVAS_EDGE_HIT_PX
            {
                hit = Some(edge.id.clone());
            }
        }
        hit
    }

    /// An edge's midpoint in board-local screen pixels (C3): where its label sits and where
    /// its popover anchors. `None` when either endpoint node is gone.
    pub(super) fn edge_midpoint_screen(&self, edge_id: &str) -> Option<(f32, f32)> {
        let edge = self.doc.edges.iter().find(|edge| edge.id == edge_id)?;
        let from = self.edge_endpoint_board(&edge.from_node, edge.from_side.as_ref())?;
        let to = self.edge_endpoint_board(&edge.to_node, edge.to_side.as_ref())?;
        let (from, to) = (
            self.view.to_screen(from.0, from.1),
            self.view.to_screen(to.0, to.1),
        );
        Some(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0))
    }

    /// A node's centre in board-local screen pixels (D338): where its colour popover
    /// anchors. `None` when the node is gone or has no frame (an unknown node without a
    /// readable raw frame — unreachable from the popover, which only opens on a selection,
    /// and selections only ever name framed kinds).
    pub(super) fn node_screen_centre(&self, node_id: &str) -> Option<(f32, f32)> {
        let node = self.doc.nodes.iter().find(|node| node.id() == node_id)?;
        let rect = node.rect()?;
        Some(self.view.to_screen(
            rect.x as f32 + rect.width as f32 / 2.0,
            rect.y as f32 + rect.height as f32 / 2.0,
        ))
    }

    /// The open edge popover's screen rect (board-local pixels): its midpoint clamped
    /// on-surface by [`canvas_popover_origin`] at the popover's fixed size — the same numbers
    /// the pane draws. The wheel guard (D3) reads it: a wheel over the popover must not zoom
    /// or pan the board under it.
    pub(super) fn edge_popover_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let edit = self.edge_edit.as_ref()?;
        let mid = self.edge_midpoint_screen(&edit.id)?;
        let (_, _, client_w, client_h) = self.client.get();
        let (x, y) = canvas_popover_origin(mid.0, mid.1, client_w, client_h);
        Some((x, y, CANVAS_EDGE_POPOVER_W, CANVAS_EDGE_POPOVER_H))
    }

    /// The link preview segment in board-local screen pixels (C3): from the pending source's
    /// endpoint to the tracked pointer. The source end previews the side [`link`] would write
    /// for a target whose centre sat where the pointer is — the same facing rule, so the
    /// rubber band leaves the card from the side the finished edge will use. `None` with no
    /// pending link, no tracked pointer, or a source with no frame.
    pub(super) fn link_preview_segment(&self) -> Option<(f32, f32, f32, f32)> {
        let from_id = self.link_from.as_ref()?;
        let pointer = self.link_pointer?;
        let rect = self.rect_of(from_id)?;
        let centre = rect_centre(&rect);
        let pointer_board = self.view.to_board(pointer.0, pointer.1);
        let start_board = rect_side_point(&rect, facing_side(centre, pointer_board).as_ref());
        let (start_x, start_y) = self.view.to_screen(start_board.0, start_board.1);
        Some((start_x, start_y, pointer.0, pointer.1))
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

    /// Write a group's label (C6 groups, slice 1a): the one writer of group labels, with
    /// `set_card_text`'s discipline — one board undo step for a real change, none (and
    /// `false`) when the id is absent, is not a group node, or the label is unchanged. The
    /// label the floating editor hands back is flattened to one line and trimmed, and an
    /// empty result clears the field (`None`, the key leaves the file) rather than writing
    /// `""` — an absent label draws the pane's `Group` fallback, an empty one would draw
    /// blank. The unchanged compare is on the trimmed spellings, so opening the editor and
    /// pressing Done without typing never takes a step, whatever padding the file carried.
    /// Only `label` is written: `background`, `backgroundStyle` and every unknown field on
    /// the group ride through untouched (P2).
    pub(super) fn set_group_label(&mut self, id: &str, label: &str) -> bool {
        let flat = crate::oneline::one_line(label);
        let label = flat.trim();
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(CanvasNode::Group(node)) => node.label.as_deref().unwrap_or("").trim() == label,
            _ => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::Group(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.label = if label.is_empty() {
            None
        } else {
            Some(label.to_string())
        };
        true
    }

    /// Write a group's background (C6 groups, slice 1b): the one writer of group backgrounds,
    /// with `set_group_label`'s discipline — one board undo step for a real change, none (and
    /// `false`) when the id is absent, is not a group node, the path is blank, or the group
    /// already carries this path at `cover`. The picker writes `cover`: style editing in-app
    /// is a later slice, so a re-set over a file's `ratio`/`repeat` picture is a real change
    /// (the style half moves) even at the same path. Only `background` and
    /// `backgroundStyle` are written — the label, the frame and every unknown field on the
    /// group ride through untouched (P2), and the path is stored exactly as given (the picker
    /// hands a vault-relative `VaultPath`).
    /// Point a file card at a located file (C6 broken cards, D340 — the Locate picker's
    /// write): the card's `file`, one board undo step for a real change, none (and
    /// `false`) when the node is absent, is not a file card, or already names that path.
    /// `subpath` is preserved verbatim: the primary Locate case is the same file renamed
    /// outside the app, and its `#heading` still applies (dropping user data unasked is
    /// the worse default; pinned by test). Every other field rides through untouched (P2).
    pub(super) fn set_card_file_path(&mut self, id: &str, path: &str) -> bool {
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(CanvasNode::File(node)) => node.file == path,
            _ => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::File(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.file = path.to_string();
        true
    }

    /// Rewrite this board's carried paths for a rename (D341): every file card and group
    /// background pointing at `from` (exact or folder-prefix) moves to `to`, as ONE board
    /// undo step when anything changes — zero matches take no step and leave the board
    /// clean. `saved_doc` is deliberately untouched, so a rewritten board reads dirty
    /// until it is saved (the dot/autosave machinery then does the right thing).
    /// Returns how many cards changed.
    pub(super) fn rewrite_file_paths(&mut self, from: &str, to: &str) -> usize {
        let mut probe = self.doc.clone();
        let cards = probe.rewrite_file_paths(from, to);
        if cards == 0 {
            return 0;
        }
        self.push_undo();
        self.doc.rewrite_file_paths(from, to)
    }

    pub(super) fn set_group_background(&mut self, id: &str, path: &str) -> bool {
        if path.trim().is_empty() {
            return false;
        }
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(CanvasNode::Group(node)) => {
                node.background.as_deref() == Some(path)
                    && node.background_style == Some(BackgroundStyle::Cover)
            }
            _ => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::Group(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.background = Some(path.to_string());
        node.background_style = Some(BackgroundStyle::Cover);
        true
    }

    /// Clear a group's background (C6 groups, slice 1b): remove `background` and
    /// `backgroundStyle` together as one board undo step, leaving the label, the frame and
    /// every unknown field untouched (P2). `false`, with no step, when the id is absent, is
    /// not a group node, or neither field is present — a style a file wrote with no picture
    /// still counts as present, so clearing it is the real change it looks like.
    pub(super) fn clear_group_background(&mut self, id: &str) -> bool {
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(CanvasNode::Group(node)) => {
                node.background.is_none() && node.background_style.is_none()
            }
            _ => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::Group(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.background = None;
        node.background_style = None;
        true
    }

    /// Write a group's background style (C6 groups, D344): only `backgroundStyle`, with
    /// `set_edge_colour`'s discipline — one board undo step for a real change, none (and
    /// `false`) when the id is absent, is not a group, or the style is already that value.
    /// The writer is path-blind like `clear_group_background`: a style on a pictureless
    /// group is a real, storable change (a file may carry one), and an explicit set over an
    /// `Other` spelling overwrites it — exactly D335's "preserved until an explicit set";
    /// label, frame, background path and unknown fields ride through untouched. The menu
    /// only ever passes `Cover`/`Ratio`/`Repeat`; the app never constructs `Other`.
    pub(super) fn set_group_background_style(&mut self, id: &str, style: BackgroundStyle) -> bool {
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(CanvasNode::Group(node)) => node.background_style.as_ref() == Some(&style),
            _ => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(CanvasNode::Group(node)) = self.doc.nodes.iter_mut().find(|node| node.id() == id)
        else {
            return false;
        };
        node.background_style = Some(style);
        true
    }

    /// Write an edge's label (C3): the one writer of edge labels, with `set_card_text`'s
    /// discipline — one board undo step for a real change, none (and `false`) when the edge is
    /// absent or the label is unchanged. The label is flattened to one line on the way in, and
    /// an empty label clears the field (`None`, the key leaves the file) rather than writing
    /// `""` — an absent label and an empty one draw identically, and the absent form is what
    /// every other tool writes for no label.
    pub(super) fn set_edge_label(&mut self, id: &str, label: &str) -> bool {
        let label = crate::oneline::one_line(label);
        let unchanged = match self.doc.edges.iter().find(|edge| edge.id == id) {
            Some(edge) => edge.label.as_deref().unwrap_or("") == label,
            None => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(edge) = self.doc.edges.iter_mut().find(|edge| edge.id == id) else {
            return false;
        };
        edge.label = if label.is_empty() { None } else { Some(label) };
        true
    }

    /// Write an edge's colour spec (C3): `None` clears it back to the default (accent stroke);
    /// `Some` stores the spec exactly as given — a preset `"1"`..`"6"` from a swatch, or a hex
    /// string the caller validated with `parse_hex_color` first. One undo step for a real
    /// change, none for an absent edge or an unchanged spec, like [`Self::set_edge_label`].
    pub(super) fn set_edge_colour(&mut self, id: &str, colour: Option<&str>) -> bool {
        let unchanged = match self.doc.edges.iter().find(|edge| edge.id == id) {
            Some(edge) => edge.color.as_deref() == colour,
            None => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(edge) = self.doc.edges.iter_mut().find(|edge| edge.id == id) else {
            return false;
        };
        edge.color = colour.map(ToString::to_string);
        true
    }

    /// Write a node's colour (C6 colours, D338): the node's `frame.color`, with
    /// `set_edge_colour`'s discipline — one board undo step for a real change, none (and
    /// `false`) when the node is absent, is an unknown node (no frame to write; its raw
    /// `"color"` key stays verbatim), or the spec is unchanged. `None` clears the colour
    /// (the key leaves the file). Only `frame.color` is written; every other field,
    /// including unknown ones, rides through untouched (P2).
    pub(super) fn set_node_colour(&mut self, id: &str, colour: Option<&str>) -> bool {
        let unchanged = match self.doc.nodes.iter().find(|node| node.id() == id) {
            Some(node) => {
                if node.frame().is_none() {
                    return false;
                }
                node.color() == colour
            }
            None => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(node) = self.doc.nodes.iter_mut().find(|node| node.id() == id) else {
            return false;
        };
        let Some(frame) = node.frame_mut() else {
            return false;
        };
        frame.color = colour.map(ToString::to_string);
        true
    }

    /// Bring a node to the front of the board's array (C6 z-order, D338): remove and push,
    /// one board undo step restoring the whole prior order. `false`, with no step, when the
    /// node is absent or already last. Selection names the node by id, so it follows the
    /// move for free; edges reference ids and are untouched. Honest semantics: paint in
    /// both surfaces is pass-based (groups, then edges, then cards — C3), so "front" is
    /// topmost *within its pass*; a group stays behind every card. Unknown nodes reorder
    /// mechanically with the rest (the operation is kind-agnostic array order).
    pub(super) fn bring_to_front(&mut self, id: &str) -> bool {
        let Some(position) = self.doc.nodes.iter().position(|node| node.id() == id) else {
            return false;
        };
        if position + 1 >= self.doc.nodes.len() {
            return false;
        }
        self.push_undo();
        let node = self.doc.nodes.remove(position);
        self.doc.nodes.push(node);
        true
    }

    /// Send a node to the back of the board's array (C6 z-order, D338): remove and insert
    /// at the front, one board undo step. `false`, with no step, when absent or already
    /// first. Pass-relative like [`Self::bring_to_front`]: a card sent to back stays above
    /// the edge layer and the groups.
    pub(super) fn send_to_back(&mut self, id: &str) -> bool {
        let Some(position) = self.doc.nodes.iter().position(|node| node.id() == id) else {
            return false;
        };
        if position == 0 {
            return false;
        }
        self.push_undo();
        let node = self.doc.nodes.remove(position);
        self.doc.nodes.insert(0, node);
        true
    }

    /// Write one end's shape (C3): `at_start` chooses `fromEnd` over `toEnd`; `arrow` stores an
    /// explicit `arrow`, otherwise an explicit `none` (the key is written even though `none` is
    /// the start's default — an explicit choice the file can show, and the same bytes a toggle
    /// off produces everywhere). One undo step for a real change, none otherwise, like
    /// [`Self::set_edge_label`]. An end the file spelled with a value this build does not know
    /// (`EdgeEnd::Other`) reads as no arrowhead, so toggling it on writes `arrow` over it.
    pub(super) fn set_edge_end(&mut self, id: &str, at_start: bool, arrow: bool) -> bool {
        let wanted = if arrow { EdgeEnd::Arrow } else { EdgeEnd::None };
        let unchanged = match self.doc.edges.iter().find(|edge| edge.id == id) {
            Some(edge) => {
                let current = if at_start {
                    edge.from_end.as_ref()
                } else {
                    edge.to_end.as_ref()
                };
                current == Some(&wanted)
            }
            None => return false,
        };
        if unchanged {
            return false;
        }
        self.push_undo();
        let Some(edge) = self.doc.edges.iter_mut().find(|edge| edge.id == id) else {
            return false;
        };
        if at_start {
            edge.from_end = Some(wanted);
        } else {
            edge.to_end = Some(wanted);
        }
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
        self.selected = Some(CanvasSelection::Node(id));
        number
    }

    /// Add a file card for `file` (a vault-relative path) with its top-left at (`x`, `y`) in
    /// board pixels and the default frame the text add uses (C4, owner ruling 4). The id comes
    /// from the same `card-N` counter as text cards (`free_card_number`), so the two adds share
    /// one monotonic sequence and one log shape. One undo step; the new card is selected and, as
    /// a later node in array order, topmost where it overlaps — overlap is allowed (ruling 6).
    /// Duplicates are allowed: nothing dedupes by path, and the open board itself may be named.
    /// Returns the new node's id.
    pub(super) fn add_file_card(&mut self, file: &str, x: i64, y: i64) -> String {
        self.push_undo();
        let (number, id) = self.free_card_number(self.next_id + 1);
        self.next_id = number;
        let frame = NodeFrame::new(
            id.clone(),
            CanvasRect::new(x, y, CANVAS_CARD_WIDTH, CANVAS_CARD_HEIGHT),
        );
        self.doc
            .nodes
            .push(CanvasNode::File(FileNode::new(frame, file)));
        self.selected = Some(CanvasSelection::Node(id.clone()));
        id
    }

    /// Add a group with its top-left at (`x`, `y`) in board pixels at the default group size
    /// ([`CANVAS_GROUP_WIDTH`] × [`CANVAS_GROUP_HEIGHT`], C6 groups slice 1a). The id comes from
    /// the same `card-N` counter as the card adds (`free_card_number`), so every create shares
    /// one monotonic sequence. One undo step; the new group is selected. Nesting needs nothing
    /// stored: the group is appended last, so it paints above every earlier group in the
    /// pane's groups pass and behind every card, and it is nested exactly when its rectangle
    /// sits inside another group's — JSON Canvas keeps containment geometric, with no parent
    /// field to write. The group starts unlabelled and with no background, the spec's absent
    /// forms. Returns the new node's id.
    pub(super) fn add_group(&mut self, x: i64, y: i64) -> String {
        self.push_undo();
        let (number, id) = self.free_card_number(self.next_id + 1);
        self.next_id = number;
        let frame = NodeFrame::new(
            id.clone(),
            CanvasRect::new(x, y, CANVAS_GROUP_WIDTH, CANVAS_GROUP_HEIGHT),
        );
        self.doc
            .nodes
            .push(CanvasNode::Group(GroupNode::new(frame)));
        self.selected = Some(CanvasSelection::Node(id.clone()));
        id
    }

    /// Add a link card for `url` (an already-validated address, stored verbatim) with its
    /// top-left at (`x`, `y`) in board pixels at the link default size
    /// ([`CANVAS_LINK_WIDTH`] × [`CANVAS_LINK_HEIGHT`], C6 link cards D337). The id comes
    /// from the same `card-N` counter as every other create. One undo step; the new card
    /// is selected. Duplicates are allowed: nothing dedupes by address. Returns the new
    /// node's id.
    pub(super) fn add_link_card(&mut self, url: &str, x: i64, y: i64) -> String {
        self.push_undo();
        let (number, id) = self.free_card_number(self.next_id + 1);
        self.next_id = number;
        let frame = NodeFrame::new(
            id.clone(),
            CanvasRect::new(x, y, CANVAS_LINK_WIDTH, CANVAS_LINK_HEIGHT),
        );
        self.doc
            .nodes
            .push(CanvasNode::Link(LinkNode::new(frame, url)));
        self.selected = Some(CanvasSelection::Node(id.clone()));
        id
    }

    /// Delete the selected node and every edge that touches it (item 12). Returns the deleted id.
    /// An edge selection is not a node: this answers `None` and leaves it be — the dispatcher
    /// [`Self::delete_selection`] is what toolbar and key deletes call.
    pub(super) fn delete_selected(&mut self) -> Option<String> {
        let Some(CanvasSelection::Node(id)) = self.selected.clone() else {
            return None;
        };
        if !self.doc.nodes.iter().any(|node| node.id() == id.as_str()) {
            // The selection named no node: nothing to delete, so nothing to remember either.
            self.selected = None;
            return Some(id);
        }
        // The snapshot is taken with the card still selected, so undoing the delete selects it again.
        self.push_undo();
        self.selected = None;
        self.doc.nodes.retain(|node| node.id() != id.as_str());
        self.doc
            .edges
            .retain(|edge| edge.from_node != id && edge.to_node != id);
        if self.link_from.as_deref() == Some(id.as_str()) {
            self.link_from = None;
            self.link_pointer = None;
        }
        self.drop_edge_transients();
        Some(id)
    }

    /// Delete the selected edge (C3). The mirror of [`Self::delete_selected`]: the snapshot is
    /// taken with the edge still selected, so undoing the delete brings back the edge *and* its
    /// selection. A node selection answers `None` untouched; a selection naming no edge clears
    /// and answers the id with nothing remembered, like the node case.
    pub(super) fn delete_selected_edge(&mut self) -> Option<String> {
        let Some(CanvasSelection::Edge(id)) = self.selected.clone() else {
            return None;
        };
        if !self.doc.edges.iter().any(|edge| edge.id == id.as_str()) {
            self.selected = None;
            return Some(id);
        }
        self.push_undo();
        self.selected = None;
        self.doc.edges.retain(|edge| edge.id != id.as_str());
        self.drop_edge_transients();
        Some(id)
    }

    /// Delete whichever the selection names (C3): the Delete key's and the toolbar button's one
    /// entry point, answering what it took so the caller logs the right line. One undo step.
    pub(super) fn delete_selection(&mut self) -> Option<CanvasSelection> {
        match self.selected.clone()? {
            CanvasSelection::Node(_) => self.delete_selected().map(CanvasSelection::Node),
            CanvasSelection::Edge(_) => self.delete_selected_edge().map(CanvasSelection::Edge),
        }
    }

    /// Drop the hover and the popover when the edge they name no longer exists (C3): a delete
    /// (of the edge, or of a node it touched) must not leave either pointing at a gone edge.
    fn drop_edge_transients(&mut self) {
        if self
            .hovered_edge
            .as_ref()
            .is_some_and(|id| !self.doc.edges.iter().any(|edge| &edge.id == id))
        {
            self.hovered_edge = None;
        }
        if self
            .edge_edit
            .as_ref()
            .is_some_and(|edit| !self.doc.edges.iter().any(|edge| edge.id == edit.id))
        {
            self.edge_edit = None;
        }
    }

    /// The Link button: remember the selected node, or join it to the next selected one (item 12).
    /// A completed edge carries the facing sides its two rects imply (C3, [`facing_sides`]):
    /// derived geometrically at completion, kind-blind, so a group target gets sides exactly
    /// like a card; equal centres (or a node with no frame) write no sides. Self-links and
    /// already-joined directed pairs are refused as before, and a completion with no node
    /// selected still cancels the pending link.
    pub(super) fn link(&mut self) -> CanvasLink {
        let Some(from) = self.link_from.take() else {
            self.link_from = self.selected_node().map(ToString::to_string);
            self.link_pointer = None;
            return if self.link_from.is_some() {
                CanvasLink::Started
            } else {
                CanvasLink::Ignored
            };
        };
        self.link_pointer = None;
        let Some(to) = self.selected_node().map(ToString::to_string) else {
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
        let (from_side, to_side) = match (self.rect_of(&from), self.rect_of(&to)) {
            (Some(from_rect), Some(to_rect)) => facing_sides(&from_rect, &to_rect),
            _ => (None, None),
        };
        self.push_undo();
        let mut edge = CanvasEdge::new(format!("edge-{number}"), from, to);
        edge.from_side = from_side;
        edge.to_side = to_side;
        self.doc.edges.push(edge);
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
        if self.selected_node() != Some(id)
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
    /// needs it.)
    pub(super) fn board_point(&self, window_x: f32, window_y: f32) -> (f32, f32) {
        let (origin_x, origin_y, _, _) = self.client.get();
        self.view.to_board(window_x - origin_x, window_y - origin_y)
    }

    /// The top-left a new file card gets when the picker adds it (C4, ruling 4): the centre of
    /// the visible board from the measured client cell, through the current view — see
    /// [`canvas_centre_top_left`] for the unmeasured fallback.
    pub(super) fn new_file_centre_top_left(&self) -> (i64, i64) {
        let (_, _, client_w, client_h) = self.client.get();
        canvas_centre_top_left(client_w, client_h, self.view)
    }

    /// The top-left a new group gets (C6 groups, slice 1a): the centre of the visible board
    /// from the measured client cell, through the current view, less half the default group
    /// frame — [`canvas_centre_top_left_sized`] with [`CANVAS_GROUP_WIDTH`] ×
    /// [`CANVAS_GROUP_HEIGHT`]. A centre inside an existing group therefore creates the new
    /// group geometrically nested inside it, with nothing extra to store.
    pub(super) fn new_group_centre_top_left(&self) -> (i64, i64) {
        let (_, _, client_w, client_h) = self.client.get();
        canvas_centre_top_left_sized(
            client_w,
            client_h,
            self.view,
            CANVAS_GROUP_WIDTH,
            CANVAS_GROUP_HEIGHT,
        )
    }

    /// The top-left a new link card gets (C6 link cards, D337): the centre of the visible
    /// board from the measured client cell, through the current view, less half the
    /// default link frame — [`canvas_centre_top_left_sized`] with [`CANVAS_LINK_WIDTH`] ×
    /// [`CANVAS_LINK_HEIGHT`], exactly as the group and file-card creates centre.
    pub(super) fn new_link_centre_top_left(&self) -> (i64, i64) {
        let (_, _, client_w, client_h) = self.client.get();
        canvas_centre_top_left_sized(
            client_w,
            client_h,
            self.view,
            CANVAS_LINK_WIDTH,
            CANVAS_LINK_HEIGHT,
        )
    }

    /// The topmost-drawn group containing the board point (`board_x`, `board_y`), if any (C6
    /// groups, slice 1a): the last group in document order whose rect holds the point. Paint
    /// order inside the pane's groups pass is document order, so the last containing group is
    /// the one drawn on top — the hit rule is that same order, never size or nesting depth.
    /// Containment is half-open, left/top inclusive and right/bottom exclusive, the one rule
    /// `screen_rect_contains` and the group-drag carry already use. Cards are not answered
    /// here: they paint above every group, so a press on a card inside a group is that card's
    /// press, handled by the pane before this rule is consulted for a group press.
    pub(super) fn topmost_group_at(&self, board_x: f32, board_y: f32) -> Option<String> {
        self.doc.nodes.iter().rev().find_map(|node| match node {
            CanvasNode::Group(group) => {
                let frame = &group.frame;
                let inside = board_x >= frame.x as f32
                    && board_x < frame.x as f32 + frame.width as f32
                    && board_y >= frame.y as f32
                    && board_y < frame.y as f32 + frame.height as f32;
                inside.then(|| frame.id.clone())
            }
            _ => None,
        })
    }

    /// Where a tree-drag release at a window point would place its card (C4, ruling 6): the
    /// point made board-local against the measured surface, refused (`None`) when the surface
    /// has not been measured or the point is outside it — the toolbar above the board, the tree
    /// to its left and the status bar below are all outside, and a drop there cancels. Inside,
    /// the card's top-left is the drop point itself ([`canvas_drop_top_left`]).
    pub(super) fn drop_point(&self, window_x: f32, window_y: f32) -> Option<(i64, i64)> {
        let (origin_x, origin_y, client_w, client_h) = self.client.get();
        if client_w <= 1.0
            || client_h <= 1.0
            || !client_w.is_finite()
            || !client_h.is_finite()
            || !window_x.is_finite()
            || !window_y.is_finite()
        {
            return None;
        }
        let local = (window_x - origin_x, window_y - origin_y);
        if local.0 < 0.0 || local.1 < 0.0 || local.0 >= client_w || local.1 >= client_h {
            return None;
        }
        let (board_x, board_y) = self.board_point(window_x, window_y);
        Some(canvas_drop_top_left(board_x, board_y))
    }
}

/// A frontmatter value as a single line for the frontmatter index (item 13).
pub(super) fn property_text(value: &regolith_markdown_syntax::PropertyValue) -> String {
    use regolith_markdown_syntax::PropertyValue as V;
    match value {
        V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
        V::List(items) => items.join(", "),
        V::TypedList(items) => items
            .iter()
            .map(|item| match item {
                V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
                V::List(list) => list.join(", "),
                V::TypedList(inner) => inner.len().to_string(),
                V::Number(n) => n.to_string(),
                V::Checkbox(b) => b.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", "),
        V::Number(n) => n.to_string(),
        V::Checkbox(b) => b.to_string(),
    }
}

/// Shared state for the navigation-panel tabs.
#[derive(Default)]
pub(super) struct PanelState {
    pub(super) rows: Vec<PanelRow>,
    pub(super) selected: Option<usize>,
    /// The tag the Tags panel is narrowed to, when it was opened from a sidebar tag row.
    pub(super) tag_filter: Option<String>,
    /// The box that narrows the list.
    pub(super) filter: Option<Entity<TextBox>>,
    /// Which tasks the Tasks view lists.
    pub(super) tasks_shown: crate::surfaces::TaskShow,
    /// D260: the frontmatter index, and its sort (`None` column = the Note column; `true` = ascending).
    pub(super) table: Option<crate::surfaces::FrontmatterIndex>,
    pub(super) sort: Option<(Option<usize>, bool)>,
}

/// State of the Calendar view: the month in view, the filter box and what the agenda shows.
pub(super) struct CalendarState {
    /// A date in the shown month (initially today). The month range is derived from it.
    pub(super) date: regolith_markdown_tasks::Date,
    /// The box that narrows the calendar.
    pub(super) filter: Option<Entity<TextBox>>,
    /// Whether appointment rows are shown.
    pub(super) show_appointments: bool,
    /// Whether task rows are shown.
    pub(super) show_tasks: bool,
    /// Which task states are shown.
    pub(super) task_scope: regolith_markdown_tasks::TaskScope,
}

/// State of the Todo view: the filter box and the task scope.
pub(super) struct TodoState {
    /// The box that narrows the lists.
    pub(super) filter: Option<Entity<TextBox>>,
    /// Which task states are shown.
    pub(super) task_scope: regolith_markdown_tasks::TaskScope,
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
    /// The entry whose Delete forever button was clicked once, and when: a second click on the same
    /// entry within four seconds deletes it (REQ-VLT-17).
    pub(super) delete_armed: Option<(String, std::time::Instant)>,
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
    /// Show how the version differs from the note now, not its whole text.
    pub(super) show_changes: bool,
    /// The comparison, and the version and note text it was made for.
    pub(super) compared: Option<(
        (usize, regolith_markdown_editor_core::Version),
        Vec<regolith_markdown_workspace::CompareRow>,
    )>,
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
        WorkspaceError::Vcs(error) => format!(
            "Could not {action} version history: {}",
            super::safety::vcs_reason(error)
        ),
        WorkspaceError::Vault(VaultError::Io(why)) | WorkspaceError::Io(why) => {
            format!("Could not {action} version history: {why}")
        }
        _ => format!("Could not {action} version history"),
    }
}

/// A top-level menu (A2). Menus are visible so the app's commands are discoverable, not only bound to keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuId {
    File,
    Edit,
    /// D357: in-note Find sits directly right of Edit, with its search options.
    Find,
    Insert,
    View,
    /// MENU-2 item 7 (D287): the graph has its own heading, one row group, no nested submenu.
    Graph,
    /// MENU-2: the format menus are top-level dropdowns directly right of Graph.
    Pdf,
    Mermaid,
    Excalidraw,
    Drawio,
    Canvas,
    /// Bases (`.base`) format menu, right of Canvas.
    Base,
    Note,
    Vault,
    Settings,
}

/// One in-note Find option (D357), toggled from the Find menu and the find bar alike. The values
/// live on `RootView` so the menu checkmarks and the bar chips read the same state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteFindOption {
    Case,
    WholeWord,
    Regex,
    Wrap,
}

/// One of the two save toggles in the top row (2026-12-10). They are exclusive: turning one on turns
/// the other off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveToggle {
    Autosave,
    Instant,
}

/// What a tab shows. A view (graph, PDF, and later settings/history/trash) is a first-class tab, not a mode
/// that replaces the note (owner order 2026-11-23, A1).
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
    Calendar,
    Todo,
    Templates,
    FrontmatterIndex,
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
    /// A `.base` YAML document shown as a rendered view or source.
    Base,
    /// The standing tab left when the last tab closes (TABS-1): no document, not drawn in the tab
    /// strip, never saved in the layout and never closable. It exists so the window keeps one
    /// active tab for the editor accessors and draws the "No note open" start surface.
    Start,
}

impl TabView {
    /// Whether the panel on the right, which is about the note in front, is drawn beside this page.
    pub(super) fn has_note_panel(self) -> bool {
        !matches!(
            self,
            TabView::Graph
                | TabView::Tasks
                | TabView::Calendar
                | TabView::Todo
                | TabView::FrontmatterIndex
                | TabView::Pdf
                | TabView::Trash
                | TabView::History
                | TabView::MermaidEditor
                | TabView::Excalidraw
                | TabView::Drawio
                | TabView::Base
        )
    }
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

    /// The Settings menu's row for the page.
    pub(super) fn menu_id(self) -> &'static str {
        match self {
            SettingsPage::Appearance => "menu.settings_appearance",
            SettingsPage::Editor => "menu.settings_editor",
            SettingsPage::Vault => "menu.settings_vault",
            SettingsPage::History => "menu.settings_history",
            SettingsPage::Help => "menu.settings_help",
        }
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
    /// This tab's editable draw.io document, while another tab is active.
    pub(super) drawio: Option<crate::drawiotab::DrawioTab>,
    /// This tab's rendered/source `.base` state, while another tab is active (or on the window when active).
    pub(super) base: Option<crate::basetab::BaseTab>,
    /// This tab's Mermaid source text box, swapped with the tab like the diagram state.
    pub(super) diagram_source_input: Option<Entity<crate::textbox::TextBox>>,
    /// This tab's Mermaid property/form text box, swapped with the tab.
    pub(super) diagram_property_input: Option<Entity<crate::textbox::TextBox>>,
    /// This tab's canvas board, while another tab is active (ticket §12, Q2 a). The active tab's is
    /// `RootView::canvas`, so two boards open at once behave like two notes.
    pub(super) canvas: Option<CanvasTab>,
    /// This tab's navigation-panel rows, while another tab is active (items 21/22/25).
    pub(super) panel: Option<PanelState>,
    /// This tab's Calendar state, while another tab is active.
    pub(super) calendar: Option<CalendarState>,
    /// This tab's Todo state, while another tab is active.
    pub(super) todo: Option<TodoState>,
    /// This tab's read-only cross-vault note, while another tab is active (D172, D180 audit).
    pub(super) foreign: Option<ForeignNoteState>,
    /// This tab's editable loose file, while another tab is active (D279, REQ-WIN-12).
    pub(super) loose: Option<LooseState>,
    /// The notes this tab showed before and after this one (Back and Forward).
    pub(super) trail: Trail,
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
        command("view.quick_switch", "Open", Some("Mod+P")),
        command(
            "view.command_palette",
            "Command palette",
            Some("Mod+Shift+P"),
        ),
        command("view.formatting", "Formatting toolbar", Some("Mod+Alt+B")),
        command("view.slash_menu", "Insert block", Some("Mod+Alt+I")),
        command("view.settings", "Settings", Some("Mod+Alt+S")),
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
/// in the application's cache folder (`<Data>/Cache/vault-caches/<vault>`), never inside the vault, so it is
/// only ever a starting point for the layout.
pub(super) fn read_layout_cache(root: &std::path::Path, key: &str) -> Option<Positions> {
    let path = crate::applog::vault_cache_dir(root).join(graphnav::layout_cache_rel_path(key));
    let text = std::fs::read_to_string(path).ok()?;
    let positions = positions_from_text(&text);
    (!positions.is_empty()).then_some(positions)
}

/// Writes a finished layout to the cache (REQ-GRPH-7). A failure is ignored: the cache is disposable.
pub(super) fn write_layout_cache(root: &std::path::Path, key: &str, positions: &Positions) {
    let path = crate::applog::vault_cache_dir(root).join(graphnav::layout_cache_rel_path(key));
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
    fn only_the_rows_in_view_are_built() {
        assert_eq!(rows_in_view(0., 260., 26., 5), 0..5);
        assert_eq!(rows_in_view(0., 260., 26., 9000), 0..19);
        assert_eq!(rows_in_view(2600., 260., 26., 9000), 92..119);
        // Scrolled further than the list is long, after rows were folded away.
        assert_eq!(rows_in_view(2600., 260., 26., 10), 10..10);
        assert_eq!(rows_in_view(0., 0., 26., 0), 0..0);
    }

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
        first.selected = Some(CanvasSelection::Node("a".to_string()));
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
        // And only a note reaches the note editor (D367).
        assert!(is_note_path("notes/Plan.md") && is_note_path("NOTES/PLAN.MD"));
        for other in [
            "Plan.canvas",
            "a.excalidraw",
            "a.drawio",
            "a.png",
            "a.md.bak",
            "md",
        ] {
            assert!(!is_note_path(other), "{other}");
        }
        // `.json` and `.txt` open as editable loose text tabs, never as the generic attachment.
        for path in [
            "notes/Sample.json",
            "NOTES/SAMPLE.JSON",
            "notes/Sample.txt",
            "notes/Sample.TXT",
        ] {
            assert!(is_loose_text_path(path), "{path}");
        }
        for other in [
            "Plan.md",
            "Plan.canvas",
            "a.pdf",
            "a.json.bak",
            "json",
            "a.txt.md",
        ] {
            assert!(!is_loose_text_path(other), "{other}");
        }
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

    /// C2 (Q10, ticket §6): a board with no file is never written. Since C4 the Canvas command
    /// creates the `.canvas` file first and opens it file-backed, so no product path constructs
    /// a pathless board any more (`CanvasTab::new(None, …)` appears only in these tests); the
    /// model keeps the capability and this test pins its refusal as a direct-construction unit
    /// test, unchanged.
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
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.delete_selected().as_deref(), Some("a"));
        assert!(tab.doc.edges.is_empty(), "the delete took the edge with it");

        assert!(tab.undo());
        assert_eq!(tab.doc, before, "the card and its edge are back");
        assert_eq!(tab.doc.edges.len(), 1);
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("because"));
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("a".to_string())),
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
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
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

    /// C3 (req_canvas_6): an edge colour spec maps None to the caller's fallback, presets
    /// "1".."6" to the six palette tokens in order, any other spelling through the hex parser,
    /// and anything unparseable back to the fallback (an unknown spec paints as the default,
    /// never as nothing). Sentinel token values stand in for the palette here.
    #[test]
    fn req_canvas_6_22_an_edge_colour_spec_maps_to_the_palette_or_fallback() {
        let presets = [11, 22, 33, 44, 55, 66];
        assert_eq!(
            canvas_colour_rgb(None, 99, presets),
            99,
            "no spec: the fallback"
        );
        for (index, spec) in ["1", "2", "3", "4", "5", "6"].into_iter().enumerate() {
            assert_eq!(
                canvas_colour_rgb(Some(spec), 99, presets),
                presets[index],
                "preset {spec} is token {index}"
            );
        }
        assert_eq!(
            canvas_colour_rgb(Some("#ff0000"), 99, presets),
            0xff0000,
            "a hex spec reads as its RGB"
        );
        assert_eq!(
            canvas_colour_rgb(Some("#abc"), 99, presets),
            0xaabbcc,
            "a short hex spec expands like the settings parser"
        );
        for bad in ["red", "#12", "7", "", "0"] {
            assert_eq!(
                canvas_colour_rgb(Some(bad), 99, presets),
                99,
                "{bad:?} is neither a preset nor a hex colour: the fallback"
            );
        }
    }

    /// C3 (req_canvas_6): facing sides follow the dominant axis of the centre delta, ties
    /// going horizontal, and equal centres face nothing.
    #[test]
    fn req_canvas_6_23_facing_sides_follow_the_dominant_centre_delta() {
        let from = CanvasRect::new(0, 0, 100, 100); // centre (50, 50)
        let cases = [
            // (target rect, from_side, to_side)
            (CanvasRect::new(300, 25, 100, 100), Side::Right, Side::Left), // right, slight down
            (CanvasRect::new(-300, 25, 100, 100), Side::Left, Side::Right), // left, slight down
            (CanvasRect::new(25, 300, 100, 100), Side::Bottom, Side::Top), // below, slight right
            (CanvasRect::new(25, -300, 100, 100), Side::Top, Side::Bottom), // above, slight right
            (CanvasRect::new(60, 300, 100, 100), Side::Bottom, Side::Top), // diagonal, vertical wins
            (CanvasRect::new(300, 60, 100, 100), Side::Right, Side::Left), // diagonal, horizontal wins
            (CanvasRect::new(100, 100, 100, 100), Side::Right, Side::Left), // exact tie: horizontal
        ];
        for (to, from_side, to_side) in cases {
            assert_eq!(
                facing_sides(&from, &to),
                (Some(from_side.clone()), Some(to_side.clone())),
                "target at ({}, {}): {from_side:?} -> {to_side:?}",
                to.x,
                to.y
            );
        }
        assert_eq!(
            facing_sides(&from, &from),
            (None, None),
            "equal centres face nothing and write no sides"
        );
        assert_eq!(facing_side((5.0, 5.0), (5.0, 5.0)), None);
    }

    /// C3 (req_canvas_6): an edge label write is one undo step when it changes the label, and
    /// no step (and no dirt) when it does not; an empty label clears the field.
    #[test]
    fn req_canvas_6_24_an_edge_label_write_is_one_undo_step_only_when_it_changes() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":100,"height":80},
                {"id":"b","type":"text","text":"two","x":200,"y":0,"width":100,"height":80}
              ],
              "edges":[{"id":"e","fromNode":"a","toNode":"b","label":"old"}]}"#,
        );
        assert!(tab.set_edge_label("e", "new"), "a real change writes");
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("new"));
        assert_eq!(tab.undo.len(), 1, "exactly one step");
        assert!(
            !tab.set_edge_label("e", "new"),
            "the same label again writes nothing"
        );
        assert_eq!(tab.undo.len(), 1, "and takes no second step");
        assert!(
            !tab.set_edge_label("gone", "x"),
            "a missing edge writes nothing"
        );
        assert_eq!(tab.undo.len(), 1);
        assert!(
            tab.set_edge_label("e", "two\nlines"),
            "flattened, then written"
        );
        assert_eq!(
            tab.doc.edges[0].label.as_deref(),
            Some("two lines"),
            "a label is one line: the break became a space"
        );
        assert!(tab.set_edge_label("e", ""), "clearing the label writes");
        assert_eq!(
            tab.doc.edges[0].label, None,
            "an empty label is the absent field, not an empty string"
        );
        assert!(tab.undo());
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("two lines"));
        assert!(tab.undo());
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("new"));
        assert!(tab.undo());
        assert_eq!(tab.doc.edges[0].label.as_deref(), Some("old"));
    }

    /// C3 (req_canvas_6): deleting the selected edge is one undo step, and undo brings back
    /// the edge *and* its selection — the node delete's restore, for the other variant.
    #[test]
    fn req_canvas_6_25_deleting_the_selected_edge_is_one_step_and_undo_restores_it_selected() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":100,"height":80},
                {"id":"b","type":"text","text":"two","x":200,"y":0,"width":100,"height":80}
              ],
              "edges":[{"id":"e","fromNode":"a","toNode":"b","label":"because"}]}"#,
        );
        let before = tab.doc.clone();
        tab.selected = Some(CanvasSelection::Edge("e".to_string()));
        assert_eq!(tab.delete_selected_edge().as_deref(), Some("e"));
        assert!(tab.doc.edges.is_empty(), "the edge went");
        assert_eq!(tab.selected, None, "its selection went with it");
        assert_eq!(tab.undo.len(), 1, "one step, like every structural change");

        assert!(tab.undo());
        assert_eq!(tab.doc, before, "the edge is back whole, label included");
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Edge("e".to_string())),
            "and selected again, as if the delete had never happened"
        );
        assert!(tab.redo());
        assert!(tab.doc.edges.is_empty(), "redo deletes it again");
        assert_eq!(tab.selected, None);
    }

    /// C3 (req_canvas_6): the selection enum round-trips through snapshots for both variants —
    /// a node delete restores a node selection, an edge delete (through the dispatcher) an
    /// edge selection, through the same history.
    #[test]
    fn req_canvas_6_26_both_selection_variants_survive_the_history() {
        let source = r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":100,"height":80},
                {"id":"b","type":"text","text":"two","x":200,"y":0,"width":100,"height":80}
              ],
              "edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#;
        let mut tab = board(source);
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(
            tab.delete_selection(),
            Some(CanvasSelection::Node("a".to_string())),
            "the dispatcher takes the node variant"
        );
        assert!(tab.undo());
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("a".to_string())),
            "the node selection round-trips"
        );

        let mut tab = board(source);
        tab.selected = Some(CanvasSelection::Edge("e".to_string()));
        assert_eq!(
            tab.selected_node(),
            None,
            "an edge selection is no node selection (the resize handle and link stay off)"
        );
        assert_eq!(tab.selected_edge(), Some("e"));
        assert_eq!(
            tab.delete_selection(),
            Some(CanvasSelection::Edge("e".to_string())),
            "the dispatcher takes the edge variant"
        );
        assert!(tab.doc.edges.is_empty());
        assert!(tab.undo());
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Edge("e".to_string())),
            "the edge selection round-trips"
        );
    }

    /// C3 (req_canvas_6): the segment distance behind the edge hit test — on the segment,
    /// off it inside the ends, beyond either end, a degenerate segment — and the board-level
    /// threshold at exactly [`CANVAS_EDGE_HIT_PX`], measured like the resize handle.
    #[test]
    fn req_canvas_6_27_the_edge_hit_test_uses_segment_distance_at_the_threshold() {
        assert_eq!(
            distance_to_segment(5.0, 0.0, 0.0, 0.0, 10.0, 0.0),
            0.0,
            "on the segment"
        );
        assert_eq!(
            distance_to_segment(5.0, 3.0, 0.0, 0.0, 10.0, 0.0),
            3.0,
            "off it, between the ends"
        );
        assert_eq!(
            distance_to_segment(15.0, 0.0, 0.0, 0.0, 10.0, 0.0),
            5.0,
            "beyond the far end: the endpoint's distance"
        );
        assert_eq!(
            distance_to_segment(-3.0, 4.0, 0.0, 0.0, 10.0, 0.0),
            5.0,
            "beyond the near end: the 3-4-5 endpoint distance"
        );
        assert_eq!(
            distance_to_segment(3.0, 4.0, 0.0, 0.0, 0.0, 0.0),
            5.0,
            "a zero-length segment is its single point"
        );

        // Board level: a (0,0,200x90) -> b (400,0,200x90), centres (100,45)..(500,45), at the
        // identity view over a surface at the window origin.
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":200,"height":90},
                {"id":"b","type":"text","text":"two","x":400,"y":0,"width":200,"height":90}
              ],
              "edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#,
        );
        tab.client.set((0.0, 0.0, 800.0, 600.0));
        tab.view = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        assert_eq!(
            tab.edge_at((300.0, 45.0 + CANVAS_EDGE_HIT_PX)),
            Some("e".to_string()),
            "exactly at the threshold hits"
        );
        assert_eq!(
            tab.edge_at((300.0, 45.0 + CANVAS_EDGE_HIT_PX + 1.0)),
            None,
            "one pixel past it misses"
        );
        tab.client.set((0.0, 0.0, 0.0, 0.0));
        assert_eq!(
            tab.edge_at((300.0, 45.0)),
            None,
            "no measured surface, no hit"
        );
    }

    /// C3 (req_canvas_6): a completed link writes the facing sides — for a file target and
    /// for a group alike — while self-links and directed duplicates stay refused.
    #[test]
    fn req_canvas_6_28_a_completed_link_writes_the_facing_sides() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":100,"height":100},
                {"id":"b","type":"file","file":"Welcome.md","x":300,"y":0,"width":100,"height":100},
                {"id":"g","type":"group","label":"G","x":0,"y":300,"width":200,"height":200}
              ]}"#,
        );
        // a's centre (50,50) -> b's (350,50): right faces left.
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("b".to_string()));
        assert_eq!(tab.link(), CanvasLink::Added);
        let edge = &tab.doc.edges[0];
        assert_eq!((edge.from_node.as_str(), edge.to_node.as_str()), ("a", "b"));
        assert_eq!(
            edge.from_side,
            Some(Side::Right),
            "the source's facing side is written"
        );
        assert_eq!(
            edge.to_side,
            Some(Side::Left),
            "the target's is its opposite"
        );

        // a (50,50) -> g's centre (100,400): below faces above, groups included.
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Added);
        let edge = &tab.doc.edges[1];
        assert_eq!((edge.from_node.as_str(), edge.to_node.as_str()), ("a", "g"));
        assert_eq!(edge.from_side, Some(Side::Bottom));
        assert_eq!(edge.to_side, Some(Side::Top));

        // The refusals are unchanged: a directed duplicate and a self-link add nothing.
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("b".to_string()));
        assert_eq!(tab.link(), CanvasLink::Ignored, "already joined that way");
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        assert_eq!(
            tab.link(),
            CanvasLink::Ignored,
            "a node does not link to itself"
        );
        assert_eq!(tab.doc.edges.len(), 2);
    }

    /// C4 (owner ruling 2): the creation prompt's name rules — suffix appended when missing,
    /// never doubled when typed, one file name at the vault root, and a case-insensitive
    /// collision refusal against the vault file list.
    #[test]
    fn req_canvas_6_29_a_new_canvas_name_is_validated_at_the_vault_root() {
        let existing = vec![
            "Welcome.md".to_string(),
            "Canvas.canvas".to_string(),
            "boards/Plan.canvas".to_string(),
        ];
        let free: Vec<String> = Vec::new();
        // Appended when missing, typed case preserved, never doubled.
        assert_eq!(
            new_canvas_name_in("", "My board", &free),
            Ok("My board.canvas".to_string())
        );
        assert_eq!(
            new_canvas_name_in("", "  My board  ", &free),
            Ok("My board.canvas".to_string()),
            "the name is trimmed"
        );
        assert_eq!(
            new_canvas_name_in("", "My board.canvas", &free),
            Ok("My board.canvas".to_string()),
            "a typed suffix is not doubled"
        );
        assert_eq!(
            new_canvas_name_in("", "My board.CANVAS", &free),
            Ok("My board.CANVAS".to_string()),
            "the suffix test is case-insensitive and the typed case is kept"
        );
        // Empty and whitespace refuse.
        assert_eq!(
            new_canvas_name_in("", "", &free),
            Err(CanvasNewNameError::Empty)
        );
        assert_eq!(
            new_canvas_name_in("", "   ", &free),
            Err(CanvasNewNameError::Empty)
        );
        // Separators, traversal and dot names refuse: the typed name is one file name.
        for bad in [
            "a/b", "a\\b", "..", "../x", ".", ".hidden", ".canvas", "x\ty",
        ] {
            assert_eq!(
                new_canvas_name_in("", bad, &free),
                Err(CanvasNewNameError::Invalid),
                "{bad:?} is not one usable file name"
            );
        }
        // Collision is case-insensitive against the vault list, and names the candidate.
        assert_eq!(
            new_canvas_name_in("", "Canvas", &existing),
            Err(CanvasNewNameError::AlreadyExists(
                "Canvas.canvas".to_string()
            ))
        );
        assert_eq!(
            new_canvas_name_in("", "canvas.CANVAS", &existing),
            Err(CanvasNewNameError::AlreadyExists(
                "canvas.CANVAS".to_string()
            )),
            "a differently-cased spelling of an existing board still collides"
        );
        // A merely similar name is free, and a board in a subfolder does not block the root name.
        assert_eq!(
            new_canvas_name_in("", "Canvas 2", &existing),
            Ok("Canvas 2.canvas".to_string())
        );
        assert_eq!(
            new_canvas_name_in("", "Plan", &existing),
            Ok("Plan.canvas".to_string()),
            "boards/Plan.canvas at the root is a different path"
        );
        // Folder-targeted creation (the folder right-click New submenu): the typed name is still
        // one file name, and the folder prefixes the candidate for validation and collision.
        assert_eq!(
            new_canvas_name_in("notes", "Board", &free),
            Ok("notes/Board.canvas".to_string())
        );
        assert_eq!(
            new_canvas_name_in("notes", "Board.canvas", &free),
            Ok("notes/Board.canvas".to_string()),
            "a typed suffix is not doubled inside a folder"
        );
        assert_eq!(
            new_canvas_name_in("boards", "Plan", &existing),
            Err(CanvasNewNameError::AlreadyExists(
                "boards/Plan.canvas".to_string()
            )),
            "collision is against the folder-qualified candidate"
        );
        assert_eq!(
            new_canvas_name_in("notes", "Plan", &existing),
            Ok("notes/Plan.canvas".to_string()),
            "the same name in another folder is free"
        );
        assert_eq!(
            new_canvas_name_in("notes", "a/b", &free),
            Err(CanvasNewNameError::Invalid),
            "a folder target does not allow a nested path in the typed name"
        );
    }

    /// C4 (owner ruling 4): a picked file card lands centred on the visible board — the client
    /// centre through the view, less half the default frame — at identity and at pan/zoom, and
    /// at the fallback slot before the surface is measured.
    #[test]
    fn req_canvas_6_30_a_picked_file_card_is_centred_on_the_visible_board() {
        // Identity view, 756x565 surface: centre (378, 282.5) less half of 150x70.
        assert_eq!(
            canvas_centre_top_left(756.0, 565.0, CanvasViewport::default()),
            (303, 248)
        );
        // Pan (10, 20) at 2x, 800x600 surface: screen centre (400, 300) is board
        // ((400-10)/2, (300-20)/2) = (195, 140); less half the frame is (120, 105).
        let view = CanvasViewport {
            pan_x: 10.0,
            pan_y: 20.0,
            scale: 2.0,
        };
        assert_eq!(canvas_centre_top_left(800.0, 600.0, view), (120, 105));
        // Unmeasured: the first grid slot, never a negative nowhere.
        assert_eq!(
            canvas_centre_top_left(0.0, 0.0, CanvasViewport::default()),
            (60, 60)
        );
        assert_eq!(
            canvas_centre_top_left(f32::NAN, 600.0, CanvasViewport::default()),
            (60, 60)
        );
        // Through the tab: the measured client cell and its view are the inputs.
        let tab = CanvasTab::new(None, CanvasDoc::default());
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        assert_eq!(tab.new_file_centre_top_left(), (303, 248));
    }

    /// C4 (owner ruling 6): a tree-drag drop converts through the measured surface and the
    /// current view at pan/zoom, and refuses points outside the surface (toolbar, tree, status
    /// bar) or before it is measured.
    #[test]
    fn req_canvas_6_31_a_tree_drop_lands_at_the_pointer_in_board_pixels() {
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        // Pan (58, 77.5) at 1x (the fitted canvas-file view): window (600, 400) is local
        // (338, 271), board (280, 193.5) -> top-left (280, 194).
        tab.view = CanvasViewport {
            pan_x: 58.0,
            pan_y: 77.5,
            scale: 1.0,
        };
        assert_eq!(tab.drop_point(600.0, 400.0), Some((280, 194)));
        // At 2x about the same surface the screen distance halves in board pixels: local
        // (338, 271) with pan (10, 20) is board (164, 125.5) -> (164, 126).
        tab.view = CanvasViewport {
            pan_x: 10.0,
            pan_y: 20.0,
            scale: 2.0,
        };
        assert_eq!(tab.drop_point(600.0, 400.0), Some((164, 126)));
        assert_eq!(canvas_drop_top_left(164.4, 125.6), (164, 126));
        // Outside the surface on every side refuses, as does an unmeasured one.
        assert_eq!(
            tab.drop_point(600.0, 128.0),
            None,
            "the toolbar above the board"
        );
        assert_eq!(tab.drop_point(261.0, 400.0), None, "the tree to its left");
        assert_eq!(tab.drop_point(1018.0, 400.0), None, "past the right edge");
        assert_eq!(tab.drop_point(600.0, 694.0), None, "the status bar below");
        let unmeasured = CanvasTab::new(None, CanvasDoc::default());
        assert_eq!(unmeasured.drop_point(600.0, 400.0), None);
    }

    /// C4 (owner rulings 4-6): a file card shares the text cards' `card-N` counter, takes the
    /// default frame at the given top-left, duplicates and the board itself are allowed, and the
    /// add is one undo step that selects the new card.
    #[test]
    fn req_canvas_6_32_a_file_card_shares_the_id_counter_and_one_undo_step() {
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        assert_eq!(tab.add_card(), 1, "the text add takes card-1");
        let file_id = tab.add_file_card("notes/Plan.md", 303, 248);
        assert_eq!(file_id, "card-2", "the file add continues the same counter");
        let CanvasNode::File(card) = &tab.doc.nodes[1] else {
            panic!("the second node is the file card: {:?}", tab.doc.nodes[1]);
        };
        assert_eq!(card.file, "notes/Plan.md");
        assert_eq!(card.subpath, None);
        assert_eq!(
            tab.doc.nodes[1].rect(),
            Some(CanvasRect {
                x: 303,
                y: 248,
                width: CANVAS_CARD_WIDTH,
                height: CANVAS_CARD_HEIGHT,
            })
        );
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("card-2".to_string())),
            "the new file card is selected"
        );
        // The same file again, and the board's own path, are both allowed (no dedupe).
        tab.add_file_card("notes/Plan.md", 10, 10);
        tab.add_file_card("boards/Plan.canvas", 20, 20);
        assert_eq!(tab.doc.nodes.len(), 4);
        // One undo step per add: undoing removes only the last card.
        assert!(tab.undo());
        assert_eq!(tab.doc.nodes.len(), 3);
        assert!(tab.doc.nodes.iter().all(|node| node.id() != "card-4"));
    }

    /// C4 (owner ruling 7): the creation write is create-only — it writes the board once, synced,
    /// and a second create at the same path refuses without touching the bytes or leaving its
    /// temporary file behind. (The prompt's list check is `req_canvas_6_29`; this is the backstop
    /// for a file that appears between the check and the write.)
    #[test]
    fn req_canvas_6_33_creating_a_canvas_file_never_overwrites() {
        use regolith_markdown_testkit::tempdir::TempDir;
        let dir = TempDir::new("canvas_create").expect("a scratch vault root");
        let root = dir.path().to_path_buf();
        let path = VaultPath::new("Canvas.canvas").expect("a vault path");
        let text = CanvasDoc::default().to_json_string();
        create_canvas_file_atomic(&root, &path, &text).expect("the first create writes the board");
        assert_eq!(
            std::fs::read_to_string(root.join("Canvas.canvas")).expect("the created board reads"),
            text,
            "the file holds exactly the empty board"
        );
        let other = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","text":"keep me","x":0,"y":0,"width":10,"height":10}]}"#,
        )
        .expect("the other board reads");
        assert_eq!(
            create_canvas_file_atomic(&root, &path, &other.to_json_string()),
            Err(CanvasCreateError::AlreadyExists),
            "a second create at the same path refuses"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("Canvas.canvas")).expect("the board still reads"),
            text,
            "the refused create left the first board's bytes untouched"
        );
        let entries: Vec<String> = std::fs::read_dir(&root)
            .expect("the vault root lists")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            entries,
            vec!["Canvas.canvas".to_string()],
            "no temporary file survives either create: {entries:?}"
        );
    }

    /// C4 (owner ruling 6): a tree press arms a drag only past the 8 px axis threshold (the tab
    /// tear-off rule), the arm latches, and the path and ghost name are captured at the press —
    /// the row may unmount mid-drag, the drag on the window does not read it again.
    #[test]
    fn req_canvas_6_34_a_tree_press_arms_a_drag_past_eight_pixels() {
        assert!(
            !tree_drag_past_threshold((100.0, 100.0), (108.0, 100.0)),
            "8 px is a click"
        );
        assert!(tree_drag_past_threshold((100.0, 100.0), (109.0, 100.0)));
        assert!(
            tree_drag_past_threshold((100.0, 100.0), (100.0, 91.0)),
            "either axis arms"
        );
        assert!(!tree_drag_past_threshold((100.0, 100.0), (104.0, 104.0)));
        let mut drag = TreeCanvasDrag::new("notes/Plan.md", "Plan.md", (100.0, 100.0));
        assert_eq!(drag.path, "notes/Plan.md");
        assert_eq!(drag.name, "Plan.md", "the ghost shows the basename");
        assert!(
            !drag.armed,
            "a press alone is not a drag: the click still opens the file"
        );
        drag.pointer = (105.0, 100.0);
        drag.armed |= tree_drag_past_threshold(drag.start, drag.pointer);
        assert!(!drag.armed);
        drag.pointer = (120.0, 100.0);
        drag.armed |= tree_drag_past_threshold(drag.start, drag.pointer);
        assert!(drag.armed, "past the threshold the press is a drag");
        drag.pointer = (100.0, 100.0);
        assert!(
            drag.armed,
            "coming back inside the threshold does not disarm it"
        );
    }

    /// C6 groups, slice 1a (req_canvas_9): creation placement — a new group is centred on
    /// the visible board at the settled default 300x200 through the current view (identity,
    /// pan/zoom, and the unmeasured fallback slot), shares the `card-N` counter, is selected,
    /// starts unlabelled with no background, and is one undo step.
    #[test]
    fn req_canvas_9_1_a_group_is_created_centred_at_the_default_size_and_selected() {
        assert_eq!((CANVAS_GROUP_WIDTH, CANVAS_GROUP_HEIGHT), (300, 200));
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        // Identity view: centre (378, 282.5) less half of 300x200 is (228, 183).
        assert_eq!(tab.new_group_centre_top_left(), (228, 183));
        // Pan (10, 20) at 2x on an 800x600 surface: centre board (195, 140) less (150, 100).
        tab.client.set((0.0, 0.0, 800.0, 600.0));
        tab.view = CanvasViewport {
            pan_x: 10.0,
            pan_y: 20.0,
            scale: 2.0,
        };
        assert_eq!(tab.new_group_centre_top_left(), (45, 40));
        // Unmeasured: the first grid slot, never a negative nowhere.
        let unmeasured = CanvasTab::new(None, CanvasDoc::default());
        assert_eq!(unmeasured.new_group_centre_top_left(), (60, 60));

        tab.view = CanvasViewport::default();
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        assert_eq!(tab.add_card(), 1, "the text add takes card-1");
        let (x, y) = tab.new_group_centre_top_left();
        let id = tab.add_group(x, y);
        assert_eq!(id, "card-2", "the group add continues the same counter");
        let CanvasNode::Group(group) = &tab.doc.nodes[1] else {
            panic!("the second node is the group: {:?}", tab.doc.nodes[1]);
        };
        assert_eq!(group.label, None, "a new group is unlabelled");
        assert_eq!(group.background, None, "a new group has no background");
        assert_eq!(group.background_style, None);
        assert_eq!(
            tab.doc.nodes[1].rect(),
            Some(CanvasRect::new(228, 183, 300, 200))
        );
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("card-2".to_string())),
            "the new group is selected"
        );
        assert!(
            tab.is_dirty(),
            "creating a group dirties the board like every add"
        );
        assert_eq!(
            tab.undo.len(),
            2,
            "one step for the card, one for the group"
        );
        assert!(tab.undo());
        assert_eq!(
            tab.doc.nodes.len(),
            1,
            "undoing the create removes only the group"
        );
        assert!(tab.doc.nodes.iter().all(|node| node.id() != "card-2"));
    }

    /// C6 groups, slice 1a (req_canvas_9): a label write is one undo step (flattened to one
    /// trimmed line), an unchanged write and writes to a non-group or missing node take no
    /// step, empty text clears the label to the absent form, and the group's background
    /// fields are never touched by a label write.
    #[test]
    fn req_canvas_9_2_a_group_label_write_is_one_undo_step_and_empty_clears_it() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Old","background":"img/paper.png","backgroundStyle":"cover","x":0,"y":0,"width":300,"height":200},
                {"id":"a","type":"text","text":"one","x":10,"y":10,"width":100,"height":80}
              ]}"#,
        );
        assert!(
            tab.set_group_label("g", "  New\nlabel  "),
            "a real change writes"
        );
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.label.as_deref(),
            Some("New label"),
            "flattened to one trimmed line"
        );
        assert_eq!(tab.undo.len(), 1, "exactly one step");
        assert!(
            !tab.set_group_label("g", "New label"),
            "the same label again writes nothing"
        );
        assert!(
            !tab.set_group_label("a", "not a group"),
            "a text card's text is not a group label"
        );
        assert!(
            !tab.set_group_label("gone", "x"),
            "a missing node writes nothing"
        );
        assert_eq!(tab.undo.len(), 1, "and no refused write takes a step");

        assert!(
            tab.set_group_label("g", "   "),
            "blank text is a real change"
        );
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.label, None, "empty commits as no label, never \"\"");
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
        assert_eq!(group.background_style, Some(BackgroundStyle::Cover));
        assert_eq!(tab.undo.len(), 2);
        assert!(
            !tab.set_group_label("g", ""),
            "already unlabelled: empty again writes nothing"
        );
        assert_eq!(tab.undo.len(), 2);

        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.label.as_deref(),
            Some("New label"),
            "undo restores the label"
        );
        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.label.as_deref(),
            Some("Old"),
            "and then the label before it"
        );
    }

    /// C6 groups, slice 1a (req_canvas_9): nested-group hit selection — the topmost-drawn
    /// containing group wins, where paint order is document order in the groups pass (the
    /// last containing group in the file, never the smallest or the deepest), with the
    /// half-open containment the carry and the screen hit tests already use. A point on a
    /// card with no group in it answers no group: cards paint above groups and keep their
    /// own presses.
    #[test]
    fn req_canvas_9_3_a_press_inside_nested_groups_selects_the_topmost_drawn_group() {
        let tab = board(
            r#"{"nodes":[
                {"id":"outer","type":"group","label":"outer","x":0,"y":0,"width":400,"height":300},
                {"id":"inner","type":"group","label":"inner","x":50,"y":50,"width":300,"height":200},
                {"id":"innermost","type":"group","label":"innermost","x":100,"y":100,"width":100,"height":80},
                {"id":"c","type":"text","text":"loose","x":500,"y":0,"width":100,"height":80}
              ]}"#,
        );
        let at = |tab: &CanvasTab, x: f32, y: f32| tab.topmost_group_at(x, y);
        assert_eq!(at(&tab, 120.0, 120.0).as_deref(), Some("innermost"));
        assert_eq!(at(&tab, 75.0, 75.0).as_deref(), Some("inner"));
        assert_eq!(at(&tab, 25.0, 25.0).as_deref(), Some("outer"));
        assert_eq!(
            at(&tab, 0.0, 0.0).as_deref(),
            Some("outer"),
            "left/top edges are inclusive"
        );
        assert_eq!(
            at(&tab, 400.0, 150.0),
            None,
            "the outer right edge is exclusive"
        );
        assert_eq!(
            at(&tab, 150.0, 250.0).as_deref(),
            Some("outer"),
            "the inner bottom edge is exclusive, the outer still holds the point"
        );
        assert_eq!(
            at(&tab, 200.0, 120.0).as_deref(),
            Some("inner"),
            "the innermost right edge is exclusive"
        );
        assert_eq!(at(&tab, 520.0, 20.0), None, "a loose card is not a group");

        // Reversed document order: the group drawn last (on top) wins even though it is the
        // outer one — the rule is paint order, not nesting depth.
        let reversed = board(
            r#"{"nodes":[
                {"id":"innermost","type":"group","label":"innermost","x":100,"y":100,"width":100,"height":80},
                {"id":"inner","type":"group","label":"inner","x":50,"y":50,"width":300,"height":200},
                {"id":"outer","type":"group","label":"outer","x":0,"y":0,"width":400,"height":300}
              ]}"#,
        );
        assert_eq!(at(&reversed, 120.0, 120.0).as_deref(), Some("outer"));
    }

    /// C6 groups, slice 1a (req_canvas_9): dragging a group carries the nested groups and
    /// cards whose centres it contains — carried groups keep every stored field but their
    /// position — as one undo step; resizing the group afterwards rewrites only the group's
    /// own size, leaving a nested group's whole stored node untouched (P2).
    #[test]
    fn req_canvas_9_4_a_group_drag_carries_nested_groups_and_preserves_their_fields() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Outer","background":"img/outer.png","backgroundStyle":"ratio","x-keep":{"pinned":true},"x":100,"y":100,"width":400,"height":300},
                {"id":"ng","type":"group","label":"Inner","background":"img/inner.png","backgroundStyle":"cover","x":150,"y":150,"width":200,"height":160},
                {"id":"deep","type":"text","text":"deep","x":180,"y":180,"width":80,"height":60},
                {"id":"shallow","type":"text","text":"shallow","x":420,"y":360,"width":80,"height":60},
                {"id":"out","type":"text","text":"out","x":600,"y":100,"width":80,"height":60}
              ]}"#,
        );
        tab.begin_drag("g", (0.0, 0.0));
        assert!(
            tab.drag_to((50.0, 30.0)),
            "the outer group moves by (+50,+30)"
        );
        assert!(tab.finish_drag());
        for (id, x, y) in [
            ("g", 150, 130),
            ("ng", 200, 180),
            ("deep", 230, 210),
            ("shallow", 470, 390),
            ("out", 600, 100),
        ] {
            let rect = tab.rect_of(id).expect("a framed node");
            assert_eq!((rect.x, rect.y), (x, y), "node {id} after the outer drag");
        }
        assert_eq!(tab.undo.len(), 1, "the whole carry is one step");
        let CanvasNode::Group(inner) = &tab.doc.nodes[1] else {
            panic!("the inner group: {:?}", tab.doc.nodes[1]);
        };
        assert_eq!(inner.label.as_deref(), Some("Inner"));
        assert_eq!(inner.background.as_deref(), Some("img/inner.png"));
        assert_eq!(inner.background_style, Some(BackgroundStyle::Cover));
        let CanvasNode::Group(outer) = &tab.doc.nodes[0] else {
            panic!("the outer group: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(outer.background.as_deref(), Some("img/outer.png"));
        assert_eq!(outer.background_style, Some(BackgroundStyle::Ratio));
        assert!(
            outer.frame.extra.contains_key("x-keep"),
            "an unknown field on the dragged group rides through untouched"
        );
        assert!(tab.undo());
        assert_eq!(
            tab.rect_of("ng").expect("a frame").x,
            150,
            "undo restores the carry"
        );

        // Resizing the outer group afterwards touches only its own size (P2): the nested
        // group's stored node is byte-for-byte the node it was.
        let inner_before = tab.doc.nodes[1].clone();
        tab.begin_resize("g", (0.0, 0.0));
        assert!(tab.resize_to((100.0, 50.0)));
        assert!(tab.finish_resize());
        let rect = tab.rect_of("g").expect("a frame");
        assert_eq!((rect.width, rect.height), (500, 350));
        assert_eq!(
            tab.doc.nodes[1], inner_before,
            "the nested group is untouched"
        );
        assert_eq!(
            tab.rect_of("deep").expect("a frame"),
            CanvasRect::new(180, 180, 80, 60),
            "a contained card neither moves nor resizes"
        );
    }

    /// C6 groups, slice 1a (req_canvas_9): Connect accepts a group at either end — and
    /// group-to-group, and group-to-contained-card — writing the facing sides like any
    /// card pair (the card-to-group half is pinned by `req_canvas_6_28`), with endpoints
    /// resolving to the group's side midpoint through the one shared endpoint rule and the
    /// link preview leaving the group from its facing side. The card-to-card refusals are
    /// unchanged for groups: a self-link and a directed duplicate add nothing.
    #[test]
    fn req_canvas_9_5_connect_accepts_a_group_at_either_end() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"G","x":0,"y":300,"width":200,"height":200},
                {"id":"a","type":"text","text":"one","x":0,"y":0,"width":100,"height":100},
                {"id":"g2","type":"group","label":"G2","x":400,"y":300,"width":200,"height":100},
                {"id":"c","type":"text","text":"in","x":20,"y":320,"width":80,"height":60}
              ]}"#,
        );
        // The preview leaves the pending group from its facing side: centre (100,400),
        // pointer at board (250,400) faces right, so the segment starts at (200,400).
        tab.link_from = Some("g".to_string());
        tab.link_pointer = Some((250.0, 400.0));
        assert_eq!(
            tab.link_preview_segment(),
            Some((200.0, 400.0, 250.0, 400.0)),
            "the preview starts on the group's right midpoint"
        );
        tab.link_from = None;
        tab.link_pointer = None;

        // Group -> card: g's centre (100,400) to a's (50,50) faces up/down.
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Added);
        let edge = &tab.doc.edges[0];
        assert_eq!((edge.from_node.as_str(), edge.to_node.as_str()), ("g", "a"));
        assert_eq!(edge.from_side, Some(Side::Top));
        assert_eq!(edge.to_side, Some(Side::Bottom));
        assert_eq!(
            tab.edge_endpoint_board("g", Some(&Side::Top)),
            Some((100.0, 300.0))
        );
        assert_eq!(
            tab.edge_endpoint_board("a", Some(&Side::Bottom)),
            Some((50.0, 100.0))
        );
        assert_eq!(
            canvas_edge_endpoint(&tab.doc, "g", Some(&Side::Right)),
            Some((200.0, 400.0)),
            "the shared endpoint rule ends on the group's side midpoint"
        );

        // Group -> group: centres (100,400) to (500,350) face right/left.
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("g2".to_string()));
        assert_eq!(tab.link(), CanvasLink::Added);
        let edge = &tab.doc.edges[1];
        assert_eq!(
            (edge.from_node.as_str(), edge.to_node.as_str()),
            ("g", "g2")
        );
        assert_eq!(edge.from_side, Some(Side::Right));
        assert_eq!(edge.to_side, Some(Side::Left));
        assert_eq!(
            tab.edge_endpoint_board("g2", Some(&Side::Left)),
            Some((400.0, 350.0))
        );

        // Group -> a card geometrically contained in it is an ordinary edge.
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("c".to_string()));
        assert_eq!(tab.link(), CanvasLink::Added);
        let edge = &tab.doc.edges[2];
        assert_eq!((edge.from_node.as_str(), edge.to_node.as_str()), ("g", "c"));
        assert_eq!(edge.from_side, Some(Side::Top));
        assert_eq!(edge.to_side, Some(Side::Bottom));

        // The refusals groups inherit unchanged: directed duplicate and self-link.
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.link(), CanvasLink::Ignored, "already joined that way");
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.link(), CanvasLink::Started);
        assert_eq!(
            tab.link(),
            CanvasLink::Ignored,
            "a group does not link to itself"
        );
        assert_eq!(tab.doc.edges.len(), 3);
    }

    /// C6 groups, slice 1a (req_canvas_9): preservation through a save — a group's label,
    /// background and backgroundStyle (and an unknown field on the group) round-trip the
    /// save plan untouched across a move, a re-label, and a label cleared to the absent
    /// form. Background lines are parsed back, not pattern-matched in the pretty text.
    #[test]
    fn req_canvas_9_6_a_group_round_trips_its_label_background_and_style_through_a_save() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        fn group_fields(
            doc: &CanvasDoc,
        ) -> (
            Option<String>,
            Option<String>,
            Option<regolith_markdown_diagram_view::canvas::BackgroundStyle>,
        ) {
            let CanvasNode::Group(group) = &doc.nodes[0] else {
                panic!("the first node is the group: {:?}", doc.nodes[0]);
            };
            (
                group.label.clone(),
                group.background.clone(),
                group.background_style.clone(),
            )
        }
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Ideas","background":"img/paper.png","backgroundStyle":"cover","x-keep":{"pinned":true},"x":100,"y":100,"width":400,"height":300},
                {"id":"a","type":"text","text":"in","x":150,"y":150,"width":100,"height":80}
              ]}"#,
        );
        // A move dirties the board, so the save plan writes it: the written board reads
        // back as this document, group fields and unknown field intact.
        tab.begin_drag("g", (0.0, 0.0));
        assert!(tab.drag_to((10.0, 10.0)));
        assert!(tab.finish_drag());
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a moved board is written: {other:?}"),
        };
        assert!(
            written.contains("\"backgroundStyle\""),
            "the key is written: {written}"
        );
        let read_back = CanvasDoc::parse(&written).expect("what a save writes is readable");
        assert_eq!(read_back, tab.doc, "the round trip keeps the whole board");
        assert_eq!(
            group_fields(&read_back),
            (
                Some("Ideas".to_string()),
                Some("img/paper.png".to_string()),
                Some(BackgroundStyle::Cover),
            )
        );
        let CanvasNode::Group(group) = &read_back.nodes[0] else {
            panic!("the group: {:?}", read_back.nodes[0]);
        };
        assert!(group.frame.extra.contains_key("x-keep"));

        // A re-label rewrites only the label: background and style ride through.
        assert!(tab.set_group_label("g", "Plans"));
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a relabelled board is written: {other:?}"),
        };
        let read_back = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(
            group_fields(&read_back),
            (
                Some("Plans".to_string()),
                Some("img/paper.png".to_string()),
                Some(BackgroundStyle::Cover),
            )
        );

        // Clearing the label drops the key, never writes an empty one; the rest stays.
        assert!(tab.set_group_label("g", ""));
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a cleared board is written: {other:?}"),
        };
        let read_back = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(
            group_fields(&read_back),
            (
                None,
                Some("img/paper.png".to_string()),
                Some(BackgroundStyle::Cover),
            )
        );
        let CanvasNode::Group(group) = &read_back.nodes[0] else {
            panic!("the group: {:?}", read_back.nodes[0]);
        };
        assert!(group.frame.extra.contains_key("x-keep"));
    }

    /// C6 groups, slice 1b (req_canvas_10): setting a background writes the path at `cover`
    /// as one undo step, preserving the label and every unknown field (P2), and the save
    /// round-trips it. An unchanged write (same path already at `cover`), a blank path, and
    /// writes to a non-group or missing node take no step; re-setting the same path over a
    /// file's `ratio` is a real change because the style half moves. Undo restores the path
    /// and style that were there.
    #[test]
    fn req_canvas_10_1_a_group_background_write_is_one_undo_step_at_cover_and_preserves_the_rest() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Ideas","background":"img/old.png","backgroundStyle":"ratio","x-keep":{"pinned":true},"x":0,"y":0,"width":300,"height":200},
                {"id":"a","type":"text","text":"one","x":10,"y":10,"width":100,"height":80}
              ]}"#,
        );
        assert!(
            tab.set_group_background("g", "img/paper.png"),
            "a real change writes"
        );
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
        assert_eq!(
            group.background_style,
            Some(BackgroundStyle::Cover),
            "the picker writes cover"
        );
        assert_eq!(
            group.label.as_deref(),
            Some("Ideas"),
            "the label is untouched"
        );
        assert!(
            group.frame.extra.contains_key("x-keep"),
            "an unknown field rides through untouched"
        );
        assert_eq!(tab.undo.len(), 1, "exactly one step");
        assert!(tab.is_dirty(), "setting a background dirties the board");

        assert!(
            !tab.set_group_background("g", "img/paper.png"),
            "the same path at cover again writes nothing"
        );
        assert!(
            !tab.set_group_background("g", "  "),
            "a blank path writes nothing"
        );
        assert!(
            !tab.set_group_background("a", "img/x.png"),
            "a text card has no background"
        );
        assert!(
            !tab.set_group_background("gone", "img/x.png"),
            "a missing node writes nothing"
        );
        assert_eq!(tab.undo.len(), 1, "and no refused write takes a step");

        // The written board round-trips the new background and the unknown field.
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a backgrounded board is written: {other:?}"),
        };
        let read_back = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(read_back, tab.doc, "the round trip keeps the whole board");

        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.background.as_deref(), Some("img/old.png"));
        assert_eq!(
            group.background_style,
            Some(BackgroundStyle::Ratio),
            "undo restores the file's own style too"
        );

        // Same path, style absent in the file: writing `cover` is still a real change.
        let mut bare = board(
            r#"{"nodes":[
                {"id":"g","type":"group","background":"img/paper.png","x":0,"y":0,"width":300,"height":200}
              ]}"#,
        );
        assert!(bare.set_group_background("g", "img/paper.png"));
        let CanvasNode::Group(group) = &bare.doc.nodes[0] else {
            panic!("a group node: {:?}", bare.doc.nodes[0]);
        };
        assert_eq!(group.background_style, Some(BackgroundStyle::Cover));
        assert_eq!(bare.undo.len(), 1);
    }

    /// C6 groups, slice 1b (req_canvas_10): clearing removes path and style together as one
    /// undo step, preserving the label and unknown fields; an already-clear group, a
    /// non-group and a missing node take no step, and a style written with no picture still
    /// counts as present. `selected_group` answers only a group selection — a card, an edge
    /// and no selection are all "no group".
    #[test]
    fn req_canvas_10_2_clearing_a_group_background_is_one_undo_step_and_selected_group_answers() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Ideas","background":"img/paper.png","backgroundStyle":"repeat","x-keep":1,"x":0,"y":0,"width":300,"height":200},
                {"id":"bare","type":"group","backgroundStyle":"ratio","x":400,"y":0,"width":300,"height":200},
                {"id":"a","type":"text","text":"one","x":10,"y":10,"width":100,"height":80}
              ],
              "edges":[{"id":"e","fromNode":"g","toNode":"a"}]}"#,
        );
        assert!(tab.clear_group_background("g"), "a real clear writes");
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.background, None, "the path leaves");
        assert_eq!(group.background_style, None, "the style leaves with it");
        assert_eq!(group.label.as_deref(), Some("Ideas"), "the label stays");
        assert!(group.frame.extra.contains_key("x-keep"));
        assert_eq!(tab.undo.len(), 1, "exactly one step");

        assert!(
            !tab.clear_group_background("g"),
            "already clear writes nothing"
        );
        assert!(
            tab.clear_group_background("bare"),
            "a style alone is present, so clearing it writes"
        );
        assert!(
            !tab.clear_group_background("a"),
            "a text card has no background"
        );
        assert!(
            !tab.clear_group_background("gone"),
            "a missing node writes nothing"
        );
        assert_eq!(tab.undo.len(), 2);

        // Both keys gone from the written board; the label and unknown field ride through.
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a cleared board is written: {other:?}"),
        };
        let read_back = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(read_back, tab.doc);
        assert!(
            !written.contains("background"),
            "neither key is written: {written}"
        );

        assert!(tab.undo());
        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
        assert_eq!(group.background_style, Some(BackgroundStyle::Repeat));

        // The selected-group answer the set/clear commands act on.
        tab.selected = None;
        assert_eq!(tab.selected_group(), None, "no selection");
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert_eq!(tab.selected_group(), None, "a card is not a group");
        tab.selected = Some(CanvasSelection::Edge("e".to_string()));
        assert_eq!(tab.selected_group(), None, "an edge is not a group");
        tab.selected = Some(CanvasSelection::Node("g".to_string()));
        assert_eq!(tab.selected_group(), Some("g"), "a group selection answers");
    }

    /// C6 groups, style editing (req_canvas_17, D344): writing a style touches only
    /// `backgroundStyle` as one undo step — the picture path, label, frame and unknown
    /// fields (P2) ride through; an explicit set over a file's unknown `Other` spelling is a
    /// real change that overwrites it, and undo restores that exact spelling. Same-style,
    /// non-group and missing writes take no step.
    #[test]
    fn req_canvas_17_1_a_group_background_style_write_is_one_undo_step_and_preserves_the_rest() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Ideas","background":"img/paper.png","backgroundStyle":"stretch","x-keep":{"pinned":true},"x":0,"y":0,"width":300,"height":200},
                {"id":"a","type":"text","text":"one","x":10,"y":10,"width":100,"height":80}
              ]}"#,
        );
        assert!(
            tab.set_group_background_style("g", BackgroundStyle::Ratio),
            "a real style change writes"
        );
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.background_style,
            Some(BackgroundStyle::Ratio),
            "the style alone moves"
        );
        assert_eq!(
            group.background.as_deref(),
            Some("img/paper.png"),
            "the picture path is untouched"
        );
        assert_eq!(
            group.label.as_deref(),
            Some("Ideas"),
            "the label is untouched"
        );
        assert!(
            group.frame.extra.contains_key("x-keep"),
            "an unknown field rides through untouched"
        );
        assert_eq!(tab.undo.len(), 1, "exactly one step");
        assert!(tab.is_dirty(), "a style change dirties the board");

        assert!(
            !tab.set_group_background_style("g", BackgroundStyle::Ratio),
            "the same style again writes nothing"
        );
        assert!(
            !tab.set_group_background_style("a", BackgroundStyle::Cover),
            "a text card has no background style"
        );
        assert!(
            !tab.set_group_background_style("gone", BackgroundStyle::Cover),
            "a missing node writes nothing"
        );
        assert_eq!(tab.undo.len(), 1, "and no refused write takes a step");

        // The written board round-trips with the new style and the unknown field.
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a styled board is written: {other:?}"),
        };
        let read_back = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(read_back, tab.doc, "the round trip keeps the whole board");

        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.background_style,
            Some(BackgroundStyle::Other("stretch".to_string())),
            "undo restores the file's unknown spelling exactly"
        );
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
    }

    /// C6 groups, style editing (req_canvas_17, D344): the writer is path-blind — a
    /// pictureless group accepts a style as a real change (a file may carry a style with no
    /// picture, the case clear already honours), undo removes it back to absent, and a
    /// group whose file style is absent takes `cover` as a change while a group already at
    /// the asked style takes no step.
    #[test]
    fn req_canvas_17_2_a_pictureless_group_accepts_a_style_and_absent_counts_as_a_change() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle;
        let mut tab = board(
            r#"{"nodes":[
                {"id":"bare","type":"group","label":"Bare","x":0,"y":0,"width":300,"height":200},
                {"id":"pic","type":"group","background":"img/paper.png","x":400,"y":0,"width":300,"height":200},
                {"id":"styled","type":"group","backgroundStyle":"cover","x":800,"y":0,"width":300,"height":200}
              ]}"#,
        );
        assert!(
            tab.set_group_background_style("bare", BackgroundStyle::Repeat),
            "no picture is needed for a style"
        );
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.background_style, Some(BackgroundStyle::Repeat));
        assert_eq!(group.background, None, "still no picture");
        assert_eq!(tab.undo.len(), 1);

        assert!(
            !tab.set_group_background_style("bare", BackgroundStyle::Repeat),
            "the same style again writes nothing"
        );
        assert!(
            tab.set_group_background_style("pic", BackgroundStyle::Cover),
            "an absent style takes cover as a real change"
        );
        assert!(
            !tab.set_group_background_style("styled", BackgroundStyle::Cover),
            "already cover writes nothing"
        );
        assert_eq!(tab.undo.len(), 2);

        assert!(tab.undo());
        assert!(tab.undo());
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("a group node: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(
            group.background_style, None,
            "undo restores the absent style"
        );
    }

    /// C6 groups, slice 1b (req_canvas_10): the style-to-fit mapping (absent and unknown both
    /// settle as `cover`, the settled default), the stored-path resolution (exactly as stored
    /// when it is a usable vault path, nothing for blank/absolute/escaping paths), and the
    /// picker's decoder filter (the thumbnail store's raster formats only, query as the other
    /// pickers apply it).
    #[test]
    fn req_canvas_10_3_a_background_style_maps_to_its_fit_and_a_stored_path_resolves_as_stored() {
        use regolith_markdown_diagram_view::canvas::BackgroundStyle as Style;
        assert_eq!(
            group_background_fit(Some(&Style::Cover)),
            GroupBackgroundFit::Cover
        );
        assert_eq!(
            group_background_fit(Some(&Style::Ratio)),
            GroupBackgroundFit::Ratio
        );
        assert_eq!(
            group_background_fit(Some(&Style::Repeat)),
            GroupBackgroundFit::Repeat
        );
        assert_eq!(
            group_background_fit(None),
            GroupBackgroundFit::Cover,
            "an absent style settles as cover"
        );
        assert_eq!(
            group_background_fit(Some(&Style::Other("stretch".to_string()))),
            GroupBackgroundFit::Cover,
            "an unknown spelling draws as cover and keeps its bytes"
        );

        let group = |background: Option<&str>| GroupNode {
            background: background.map(ToString::to_string),
            ..GroupNode::new(NodeFrame::new("g", CanvasRect::new(0, 0, 10, 10)))
        };
        assert_eq!(
            group_background_source(&group(Some("img/paper.png"))).as_deref(),
            Some("img/paper.png"),
            "a vault path resolves exactly as stored"
        );
        assert_eq!(
            group_background_source(&group(Some("paper.JPG"))).as_deref(),
            Some("paper.JPG")
        );
        for refused in [
            None,
            Some(""),
            Some("   "),
            Some("/etc/passwd.png"),
            Some("../x.png"),
            Some("a/../x.png"),
            Some("a\\x.png"),
            Some("./x.png"),
        ] {
            assert_eq!(
                group_background_source(&group(refused)),
                None,
                "no usable vault path: {refused:?}"
            );
        }

        for eligible in ["a.png", "a.PNG", "dir/b.jpg", "b.jpeg", "b.jxl", "b.webp"] {
            assert!(group_background_eligible(eligible), "{eligible}");
        }
        for refused in ["a.pdf", "a.svg", "a.gif", "note.md", "noext", "a.pngx"] {
            assert!(!group_background_eligible(refused), "{refused}");
        }

        let files: Vec<String> = ["img/B.png", "notes/a.md", "img/a.jpg", "doc.pdf", "z.webp"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            group_background_files(&files, ""),
            vec![
                "img/B.png".to_string(),
                "img/a.jpg".to_string(),
                "z.webp".to_string()
            ],
            "images only, sorted"
        );
        assert_eq!(
            group_background_files(&files, "IMG/A"),
            vec!["img/a.jpg".to_string()],
            "the query is a case-insensitive substring, as the other pickers"
        );
        assert!(group_background_files(&files, "paper").is_empty());
    }

    /// C6 colours (req_canvas_12, D338): a preset writes as one undo step, round-trips a
    /// save, and leaves unknown fields and a group background untouched.
    #[test]
    fn req_canvas_12_1_a_preset_node_colour_is_one_undo_step_and_round_trips() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"Ideas","background":"img/paper.png","backgroundStyle":"cover","x":100,"y":100,"width":400,"height":300},
                {"id":"a","type":"text","text":"in","x-keep":{"pinned":true},"x":150,"y":150,"width":100,"height":80}
              ]}"#,
        );
        assert!(!tab.is_dirty());
        assert!(tab.set_node_colour("a", Some("2")));
        assert!(tab.is_dirty());
        assert_eq!(tab.undo.len(), 1, "one step for the colour write");
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a dirty board plans a write: {other:?}"),
        };
        assert!(
            written.contains("\"color\": \"2\""),
            "preset stored: {written:?}"
        );
        assert!(
            written.contains("\"x-keep\""),
            "the unknown field rides through untouched: {written:?}"
        );
        assert!(
            written.contains("\"background\": \"img/paper.png\""),
            "the group background is untouched: {written:?}"
        );
        let read_back = CanvasDoc::parse(&written).expect("the written board reads");
        assert_eq!(read_back.nodes[1].color(), Some("2"));
        assert!(tab.undo());
        assert_eq!(tab.doc.nodes[1].color(), None, "undo removes the colour");
        assert!(tab.redo());
        assert_eq!(tab.doc.nodes[1].color(), Some("2"), "redo reapplies it");
    }

    /// C6 colours (req_canvas_12, D338): a hex spec is stored exactly as typed, and
    /// clearing (`None`) removes the key from the written board.
    #[test]
    fn req_canvas_12_2_a_hex_node_colour_is_stored_as_typed_and_clear_removes_it() {
        let mut tab = board(
            r#"{"nodes":[{"id":"a","type":"text","text":"in","x":0,"y":0,"width":100,"height":80}]}"#,
        );
        assert!(tab.set_node_colour("a", Some("#12ab34")));
        assert_eq!(tab.doc.nodes[0].color(), Some("#12ab34"), "stored as typed");
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a dirty board plans a write: {other:?}"),
        };
        assert!(
            written.contains("\"color\": \"#12ab34\""),
            "the hex is written exactly as typed: {written:?}"
        );
        assert!(tab.set_node_colour("a", None));
        assert_eq!(tab.doc.nodes[0].color(), None);
        assert!(
            !tab.is_dirty(),
            "clearing back to the on-disk board is clean again"
        );
        assert!(tab.undo());
        assert_eq!(
            tab.doc.nodes[0].color(),
            Some("#12ab34"),
            "undo restores the cleared hex"
        );
    }

    /// C6 colours (req_canvas_12, D338): refusals take no undo step — a missing id, an
    /// unknown node (no frame to write), and an unchanged spec.
    #[test]
    fn req_canvas_12_3_node_colour_refusals_take_no_step() {
        let mut tab = board(
            r##"{"nodes":[
                {"id":"a","type":"text","text":"in","color":"3","x":0,"y":0,"width":100,"height":80},
                {"id":"u","type":"future-thing","color":"#ff0000","x":120,"y":0,"width":80,"height":50}
              ]}"##,
        );
        assert!(
            !tab.set_node_colour("missing", Some("1")),
            "an absent id refuses"
        );
        assert!(
            !tab.set_node_colour("u", Some("1")),
            "an unknown node has no frame to write"
        );
        assert!(
            !tab.set_node_colour("a", Some("3")),
            "an unchanged spec refuses"
        );
        assert!(!tab.set_node_colour("a", Some("3")) && tab.undo.is_empty());
        assert!(!tab.is_dirty(), "no refusal dirtied the board");
    }

    /// C6 colours (req_canvas_12, D338): the shared spec resolver paints a node's stored
    /// spec through the palette presets, with the kind border as fallback (sentinels).
    #[test]
    fn req_canvas_12_4_a_node_colour_spec_resolves_through_the_palette_presets() {
        let presets = [10, 20, 30, 40, 50, 60];
        assert_eq!(
            canvas_colour_rgb(None, 99, presets),
            99,
            "no spec: the fallback"
        );
        assert_eq!(canvas_colour_rgb(Some("2"), 99, presets), 20, "preset 2");
        assert_eq!(canvas_colour_rgb(Some("6"), 99, presets), 60, "preset 6");
        assert_eq!(
            canvas_colour_rgb(Some("#0a141e"), 99, presets),
            0x0a141e,
            "a hex spec"
        );
        assert_eq!(
            canvas_colour_rgb(Some("not-a-colour"), 99, presets),
            99,
            "an unparseable spec from another tool falls back, never vanishes"
        );
    }

    /// C6 colours (req_canvas_12, D338): colouring a group leaves its label, background
    /// and style fields exactly as they were.
    #[test]
    fn req_canvas_12_5_a_group_colour_coexists_with_its_background_fields() {
        let mut tab = board(
            r#"{"nodes":[{"id":"g","type":"group","label":"Ideas","background":"img/paper.png","backgroundStyle":"repeat","x":0,"y":0,"width":300,"height":200}]}"#,
        );
        assert!(tab.set_node_colour("g", Some("4")));
        let CanvasNode::Group(group) = &tab.doc.nodes[0] else {
            panic!("the node is the group: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(group.frame.color.as_deref(), Some("4"));
        assert_eq!(group.label.as_deref(), Some("Ideas"));
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
        assert_eq!(group.background_style, Some(BackgroundStyle::Repeat));
    }

    /// C6 z-order (req_canvas_12, D338): bring-to-front reorders the array as one undo
    /// step; selection follows the node and edges are untouched.
    #[test]
    fn req_canvas_12_6_bring_to_front_reorders_as_one_undo_step() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"A","x":0,"y":0,"width":10,"height":10},
                {"id":"b","type":"text","text":"B","x":20,"y":0,"width":10,"height":10},
                {"id":"c","type":"text","text":"C","x":40,"y":0,"width":10,"height":10}
              ],
              "edges":[{"id":"e1","fromNode":"a","toNode":"b"}]}"#,
        );
        let edges_before = tab.doc.edges.clone();
        tab.selected = Some(CanvasSelection::Node("a".to_string()));
        assert!(tab.bring_to_front("a"));
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
        assert_eq!(
            tab.doc.edges, edges_before,
            "edges reference ids, untouched"
        );
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("a".to_string())),
            "selection follows the moved node"
        );
        assert_eq!(tab.undo.len(), 1);
        assert!(tab.undo());
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["a", "b", "c"], "undo restores the prior order");
        assert!(tab.redo());
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["b", "c", "a"], "redo reapplies the move");
    }

    /// C6 z-order (req_canvas_12, D338): send-to-back mirrors bring-to-front, and the
    /// already-front / already-back and missing-id cases refuse with no step.
    #[test]
    fn req_canvas_12_7_send_to_back_and_the_refusals_take_no_step() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"A","x":0,"y":0,"width":10,"height":10},
                {"id":"b","type":"text","text":"B","x":20,"y":0,"width":10,"height":10},
                {"id":"c","type":"text","text":"C","x":40,"y":0,"width":10,"height":10}
              ]}"#,
        );
        assert!(tab.send_to_back("c"));
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
        assert_eq!(tab.undo.len(), 1);
        assert!(!tab.bring_to_front("missing"), "an absent id refuses");
        assert!(!tab.send_to_back("missing"), "an absent id refuses");
        assert!(!tab.send_to_back("c"), "already at the back refuses");
        assert!(tab.bring_to_front("a"));
        assert!(!tab.bring_to_front("a"), "already at the front refuses");
        assert_eq!(tab.undo.len(), 2, "only the two real moves took steps");
        assert!(tab.undo());
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(
            ids,
            ["c", "a", "b"],
            "undo of the bring restores send-to-back order"
        );
    }

    /// C6 z-order (req_canvas_12, D338): a group moves within the array like every node
    /// (pass-relative paint is the pane's C3 behaviour; the model order is what moves).
    #[test]
    fn req_canvas_12_8_a_group_moves_within_the_array() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"G","x":0,"y":0,"width":100,"height":100},
                {"id":"a","type":"text","text":"A","x":10,"y":10,"width":10,"height":10}
              ]}"#,
        );
        assert!(tab.bring_to_front("g"));
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["a", "g"]);
        assert!(tab.send_to_back("g"));
        let ids: Vec<&str> = tab.doc.nodes.iter().map(|n| n.id()).collect();
        assert_eq!(ids, ["g", "a"]);
    }

    /// Export palette sentinels (req_canvas_13, D339): every token far from every other,
    /// so a pixel assertion names exactly one paint rule.
    fn export_palette() -> CanvasExportPalette {
        CanvasExportPalette {
            background: 0x101010,
            surface: 0xe0e0e0,
            border: 0x303030,
            border_subtle: 0x404040,
            text: 0x050505,
            muted: 0x606060,
            accent: 0x707070,
            presets: [0x111111, 0x222222, 0x333333, 0x444444, 0x555555, 0x666666],
        }
    }

    fn export_pixel_of(colour: u32) -> [u8; 4] {
        [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8, 255]
    }

    /// Export PNG (req_canvas_13, D339): a two-node + one-edge board rasterises with the
    /// pane's rules — background field, group fill, card surface, the node's preset border,
    /// the edge stroke — and encodes to a PNG with the raster's dimensions.
    #[test]
    fn req_canvas_13_1_the_visible_board_rasterises_with_the_pane_rules() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[
                {"id":"g","type":"group","label":"G","x":10,"y":10,"width":90,"height":60},
                {"id":"a","type":"text","text":"First","color":"2","x":120,"y":10,"width":70,"height":40}
              ],
              "edges":[{"id":"e1","fromNode":"g","toNode":"a","color":"3"}]}"#,
        )
        .expect("the board parses");
        let palette = export_palette();
        // Pan (5,5) keeps the dot grid (first dot at 17,17) off the sampled corners.
        let view = CanvasViewport {
            pan_x: 5.0,
            pan_y: 5.0,
            scale: 1.0,
        };
        let raster = canvas_export_raster(&doc, &view, 200.0, 120.0, &palette, 14.0)
            .expect("a measured client rasterises");
        assert_eq!((raster.width, raster.height), (200, 120));
        let at = |x: u32, y: u32| raster.pixel(x, y);
        assert_eq!(
            at(1, 1),
            export_pixel_of(palette.background),
            "the field is the background token"
        );
        // Group g at screen (15,15,90,60): its interior away from the label is the plain
        // group fill mix.
        let group_fill = mix(palette.background, palette.surface, 0.5);
        assert_eq!(
            at(60, 60),
            export_pixel_of(group_fill),
            "the group interior is the group fill"
        );
        // Card a at screen (125,15,70,40): interior surface, top border the preset-2 token.
        assert_eq!(
            at(160, 45),
            export_pixel_of(palette.surface),
            "the card interior is the surface token"
        );
        assert_eq!(
            at(160, 15),
            export_pixel_of(palette.presets[1]),
            "the card's top border is its preset colour"
        );
        // The edge runs centre-to-centre: g centre board (55,40) -> screen (60,45);
        // a centre board (155,30) -> screen (160,35). Its midpoint is the preset-3 stroke.
        assert_eq!(
            at(110, 40),
            export_pixel_of(palette.presets[2]),
            "a pixel on the edge segment is the edge colour"
        );
        // The PNG carries the raster's size in its IHDR.
        let png = regolith_markdown_media::encode_png(&raster);
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "PNG magic");
        let ihdr_w = u32::from_be_bytes(png[16..20].try_into().expect("IHDR width bytes"));
        let ihdr_h = u32::from_be_bytes(png[20..24].try_into().expect("IHDR height bytes"));
        assert_eq!((ihdr_w, ihdr_h), (200, 120), "IHDR dimensions");
        let decoded = regolith_markdown_media::decode_png(&png).expect("the PNG decodes");
        assert_eq!(decoded, raster, "the PNG round-trips pixel-exact");
    }

    /// Export PNG (req_canvas_13, D339): culling/clipping — a partly off-screen card clips
    /// at the raster edge without panicking, and a wholly off-screen tinted group
    /// contributes no pixel anywhere.
    #[test]
    fn req_canvas_13_2_offscreen_geometry_clips_and_culls() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"Half","x":-30,"y":10,"width":70,"height":40},
                {"id":"g","type":"group","label":"gone","color":"4","x":-400,"y":-300,"width":100,"height":80}
              ]}"#,
        )
        .expect("the board parses");
        let palette = export_palette();
        let view = CanvasViewport::default();
        let raster = canvas_export_raster(&doc, &view, 120.0, 90.0, &palette, 14.0)
            .expect("a measured client rasterises");
        // Card a spans screen x -30..40: its surface reaches the left edge (sampled clear
        // of its clipped label at the top-left).
        assert_eq!(
            raster.pixel(2, 45),
            export_pixel_of(palette.surface),
            "the clipped card paints to the raster edge"
        );
        // The off-screen group's tinted fill mix appears nowhere.
        let gone_fill = mix(
            palette.presets[3],
            mix(palette.background, palette.surface, 0.5),
            0.5,
        );
        let gone = export_pixel_of(gone_fill);
        assert!(
            !raster.rgba.as_chunks::<4>().0.iter().any(|px| px == &gone),
            "a culled group contributes no pixel"
        );
    }

    /// Export PNG (req_canvas_13, D339): an unknown node draws its placeholder (border
    /// tinted by its raw colour, read-only), and an edge to a missing node is skipped —
    /// no panic either way.
    #[test]
    fn req_canvas_13_3_unknown_placeholder_and_dangling_edge() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"Here","x":10,"y":10,"width":70,"height":40},
                {"id":"u","type":"future-thing","color":"2","x":100,"y":10,"width":70,"height":40}
              ],
              "edges":[
                {"id":"e1","fromNode":"a","toNode":"missing"},
                {"id":"e2","fromNode":"a","toNode":"u"}
              ]}"#,
        )
        .expect("the board parses");
        let palette = export_palette();
        let raster = canvas_export_raster(
            &doc,
            &CanvasViewport::default(),
            200.0,
            90.0,
            &palette,
            14.0,
        )
        .expect("a measured client rasterises");
        // The unknown placeholder's top border carries its raw colour's preset token.
        assert_eq!(
            raster.pixel(135, 10),
            export_pixel_of(palette.presets[1]),
            "the raw colour tints the placeholder border"
        );
        assert_eq!(
            raster.pixel(135, 30),
            export_pixel_of(palette.surface),
            "the placeholder interior is surface"
        );
    }

    /// Export PNG (req_canvas_13, D339): an unmeasured client (zero or ≤1 px) refuses —
    /// the handler's `None` path, no raster.
    #[test]
    fn req_canvas_13_4_an_unmeasured_client_refuses() {
        let doc = CanvasDoc::parse(r#"{"nodes":[]}"#).expect("the board parses");
        let palette = export_palette();
        let view = CanvasViewport::default();
        assert!(
            canvas_export_raster(&doc, &view, 0.0, 0.0, &palette, 14.0).is_none(),
            "zero client refuses"
        );
        assert!(
            canvas_export_raster(&doc, &view, 1.0, 90.0, &palette, 14.0).is_none(),
            "a 1px client refuses"
        );
        assert!(
            canvas_export_raster(&doc, &view, 120.0, 90.0, &palette, 14.0).is_some(),
            "a measured client rasterises even an empty board"
        );
    }

    /// C6 broken cards (req_canvas_14, D340): the broken predicate — a listed path is
    /// healthy; an unlisted, empty, absolute, or parent-escaping path is broken.
    #[test]
    fn req_canvas_14_1_a_card_path_is_broken_when_it_names_no_vault_file() {
        let files: Vec<VaultPath> = ["Welcome.md", "img/paper.png", "notes/Plan.md"]
            .iter()
            .map(|p| VaultPath::new(p).expect("a vault path"))
            .collect();
        assert!(!canvas_file_broken(&files, "Welcome.md"), "listed: healthy");
        assert!(
            !canvas_file_broken(&files, "notes/Plan.md"),
            "listed nested: healthy"
        );
        assert!(
            canvas_file_broken(&files, "Gone.md"),
            "unlisted: broken (the externally-renamed case)"
        );
        assert!(canvas_file_broken(&files, ""), "empty: broken");
        assert!(
            canvas_file_broken(&files, "/etc/passwd"),
            "absolute: broken"
        );
        assert!(
            canvas_file_broken(&files, "../outside.md"),
            "escaping: broken"
        );
        assert!(
            canvas_file_broken(&[], "Welcome.md"),
            "no vault files at all: broken"
        );
    }

    /// C6 broken cards (req_canvas_14, D340): locating writes the picked path as one undo
    /// step, preserving the subpath and every other field; refusals take no step.
    #[test]
    fn req_canvas_14_2_locating_a_card_is_one_undo_step_and_preserves_the_subpath() {
        let mut tab = board(
            r##"{"nodes":[
                {"id":"b","type":"file","file":"Gone.md","subpath":"#Head","x-keep":true,"x":10,"y":10,"width":100,"height":60},
                {"id":"a","type":"text","text":"note","x":150,"y":10,"width":100,"height":60}
              ]}"##,
        );
        assert!(!tab.is_dirty());
        assert!(tab.set_card_file_path("b", "Welcome.md"));
        assert!(tab.is_dirty());
        assert_eq!(tab.undo.len(), 1, "one step for the locate write");
        let CanvasNode::File(card) = &tab.doc.nodes[0] else {
            panic!("the node is the file card: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(card.file, "Welcome.md");
        assert_eq!(
            card.subpath.as_deref(),
            Some("#Head"),
            "the subpath survives the locate"
        );
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a dirty board plans a write: {other:?}"),
        };
        assert!(
            written.contains("\"file\": \"Welcome.md\""),
            "the located path reached the written board: {written:?}"
        );
        assert!(
            written.contains("\"x-keep\""),
            "the unknown field rides through untouched: {written:?}"
        );
        assert!(tab.undo());
        let CanvasNode::File(card) = &tab.doc.nodes[0] else {
            panic!("the node is the file card: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(card.file, "Gone.md", "undo restores the broken path");
        assert!(tab.redo());
    }

    /// C6 broken cards (req_canvas_14, D340): the locate writer refuses — same path, a
    /// missing id, a text card, a group — with no undo step and no dirt.
    #[test]
    fn req_canvas_14_3_locate_refusals_take_no_step() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"b","type":"file","file":"Welcome.md","x":10,"y":10,"width":100,"height":60},
                {"id":"a","type":"text","text":"note","x":150,"y":10,"width":100,"height":60},
                {"id":"g","type":"group","x":10,"y":120,"width":200,"height":100}
              ]}"#,
        );
        assert!(
            !tab.set_card_file_path("b", "Welcome.md"),
            "the same path refuses"
        );
        assert!(
            !tab.set_card_file_path("missing", "Welcome.md"),
            "an absent id refuses"
        );
        assert!(
            !tab.set_card_file_path("a", "Welcome.md"),
            "a text card refuses"
        );
        assert!(
            !tab.set_card_file_path("g", "Welcome.md"),
            "a group refuses"
        );
        assert!(tab.undo.is_empty(), "no refusal took a step");
        assert!(!tab.is_dirty(), "no refusal dirtied the board");
    }

    /// C6 rename rewriting (req_canvas_15, D341): the tab wrapper rewrites every pointing
    /// card as one undo step and leaves the board dirty; a zero-match board takes no step
    /// and stays clean; undo restores the old paths.
    #[test]
    fn req_canvas_15_1_a_tab_rewrite_is_one_undo_step_and_zero_match_is_clean() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"b","type":"file","file":"assets/paper.png","x":10,"y":10,"width":100,"height":60},
                {"id":"g","type":"group","background":"assets/paper.png","x":10,"y":120,"width":200,"height":100},
                {"id":"a","type":"text","text":"assets/paper.png","x":250,"y":10,"width":100,"height":60}
              ]}"#,
        );
        assert!(!tab.is_dirty());
        assert_eq!(tab.rewrite_file_paths("assets", "media"), 2);
        assert!(tab.is_dirty(), "a rewritten board is dirty vs saved_doc");
        assert_eq!(tab.undo.len(), 1, "one step for every card");
        let CanvasNode::File(card) = &tab.doc.nodes[0] else {
            panic!("node 0 is the file card: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(card.file, "media/paper.png");
        let CanvasNode::Group(group) = &tab.doc.nodes[1] else {
            panic!("node 1 is the group: {:?}", tab.doc.nodes[1]);
        };
        assert_eq!(group.background.as_deref(), Some("media/paper.png"));
        assert_eq!(tab.rewrite_file_paths("absent", "gone"), 0);
        assert_eq!(tab.undo.len(), 1, "a zero-match rewrite takes no step");
        assert!(tab.undo());
        let CanvasNode::File(card) = &tab.doc.nodes[0] else {
            panic!("node 0 is the file card: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(card.file, "assets/paper.png", "undo restores the old paths");
        assert!(tab.redo());
        let CanvasNode::File(card) = &tab.doc.nodes[0] else {
            panic!("node 0 is the file card: {:?}", tab.doc.nodes[0]);
        };
        assert_eq!(card.file, "media/paper.png", "redo reapplies the move");
    }

    /// C6 rename rewriting (req_canvas_15, D341): the closed-board prepare excludes open
    /// boards and non-boards, counts unparseable boards as skipped (never prepared), and
    /// hands back the ORIGINAL document — the temp-tab execution's clean baseline.
    #[test]
    fn req_canvas_15_2_prepare_excludes_open_and_skips_unparseable_boards() {
        let files: Vec<VaultPath> = [
            "open.canvas",
            "closed.canvas",
            "broken.canvas",
            "notes.md",
            "clean.canvas",
        ]
        .iter()
        .map(|p| VaultPath::new(p).expect("a vault path"))
        .collect();
        let open: std::collections::BTreeSet<VaultPath> =
            [VaultPath::new("open.canvas").expect("a vault path")]
                .into_iter()
                .collect();
        let texts: std::collections::HashMap<&str, &str> = [
            (
                "open.canvas",
                r#"{"nodes":[{"id":"b","type":"file","file":"assets/paper.png","x":0,"y":0,"width":10,"height":10}]}"#,
            ),
            (
                "closed.canvas",
                r#"{"nodes":[{"id":"b","type":"file","file":"assets/paper.png","x":0,"y":0,"width":10,"height":10}]}"#,
            ),
            ("broken.canvas", "this is not a board"),
            ("clean.canvas", r#"{"nodes":[]}"#),
        ]
        .into_iter()
        .collect();
        let (prepared, skipped) = prepare_canvas_rewrites(&files, &open, "assets", "media", |p| {
            texts.get(p.as_str()).map(|s| s.to_string())
        });
        assert_eq!(skipped, 1, "the unparseable board is skipped, not prepared");
        assert_eq!(
            prepared.len(),
            1,
            "only the closed matching board is prepared"
        );
        assert_eq!(prepared[0].path.as_str(), "closed.canvas");
        assert_eq!(prepared[0].cards, 1);
        let CanvasNode::File(card) = &prepared[0].doc.nodes[0] else {
            panic!(
                "the prepared node is the file card: {:?}",
                prepared[0].doc.nodes[0]
            );
        };
        assert_eq!(
            card.file, "assets/paper.png",
            "the prepared doc is the ORIGINAL (the caller's temp tab rewrites it)"
        );
    }

    /// Sub-1.0 fitted rendering (req_canvas_18, D345): edge stroke/head screen sizes are the
    /// board measures times zoom with floors (stroke 1 px, head 4 px) shared by pane and
    /// miniature — pure at 100 % and above the bite point, floored where scaling would
    /// vanish (the measured 20 % fit: a 0.4 px normal stroke before the floor).
    #[test]
    fn req_canvas_18_1_edge_screen_sizes_floor_at_small_zooms_and_are_pure_at_full_zoom() {
        // At 100 % the drawing is exactly today's: 2/3/4 px strokes, 8 px heads.
        assert_eq!(canvas_edge_screen_stroke(2.0, 1.0), 2.0);
        assert_eq!(canvas_edge_screen_stroke(3.0, 1.0), 3.0);
        assert_eq!(canvas_edge_screen_stroke(4.0, 1.0), 4.0);
        assert_eq!(canvas_edge_screen_head(1.0), 8.0);
        // The normal stroke reaches the floor exactly at 50 %.
        assert_eq!(canvas_edge_screen_stroke(2.0, 0.5), 1.0);
        assert_eq!(canvas_edge_screen_stroke(4.0, 0.5), 2.0);
        assert_eq!(canvas_edge_screen_head(0.5), 4.0);
        // The measured fitted board (20 %): pure scaling gave 0.4/0.6/0.8 px strokes and a
        // 1.6 px head; the floors give a solid 1 px stroke and a legible 4 px head.
        assert_eq!(canvas_edge_screen_stroke(2.0, 0.2), 1.0);
        assert_eq!(canvas_edge_screen_stroke(3.0, 0.2), 1.0);
        assert_eq!(canvas_edge_screen_stroke(4.0, 0.2), 1.0);
        assert_eq!(canvas_edge_screen_head(0.2), 4.0);
        // At the 10 % zoom floor the floors still hold, and zooming in past 100 % is unfloored.
        assert_eq!(canvas_edge_screen_stroke(2.0, 0.1), 1.0);
        assert_eq!(canvas_edge_screen_head(0.1), 4.0);
        assert_eq!(canvas_edge_screen_stroke(2.0, 2.0), 4.0);
        assert_eq!(canvas_edge_screen_head(2.0), 16.0);
    }

    /// C6 embed backgrounds (req_canvas_16, D343): the shared source collection — groups
    /// with usable paths only, in document order; blank, absolute, escaping, text-card and
    /// pictureless-group entries never appear (the pane and the embed tick ask through this
    /// one helper, so both surfaces request the same pictures).
    #[test]
    fn req_canvas_16_1_group_background_sources_are_the_usable_groups_in_order() {
        let doc = CanvasDoc::parse(
            r##"{"nodes":[
                {"id":"t","type":"text","text":"note","x":0,"y":0,"width":10,"height":10},
                {"id":"g1","type":"group","background":"img/paper.png","x":0,"y":20,"width":10,"height":10},
                {"id":"g2","type":"group","background":"","x":0,"y":40,"width":10,"height":10},
                {"id":"g3","type":"group","background":"/abs.png","x":0,"y":60,"width":10,"height":10},
                {"id":"g4","type":"group","background":"../up.png","x":0,"y":80,"width":10,"height":10},
                {"id":"g5","type":"group","x":0,"y":100,"width":10,"height":10},
                {"id":"g6","type":"group","background":"img/tile.jpg","x":0,"y":120,"width":10,"height":10}
              ]}"##,
        )
        .expect("the board parses");
        assert_eq!(
            group_background_sources(&doc),
            [
                ("g1".to_string(), "img/paper.png".to_string()),
                ("g6".to_string(), "img/tile.jpg".to_string()),
            ],
            "only the usable group backgrounds, in document order"
        );
    }

    /// C6 link cards (req_canvas_11, D337): a link card is created centred at the link
    /// default size, selected, one undo step, continuing the shared `card-N` counter, its
    /// address stored verbatim.
    #[test]
    fn req_canvas_11_1_a_link_card_is_created_centred_at_200x90_selected_and_one_undo_step() {
        assert_eq!((CANVAS_LINK_WIDTH, CANVAS_LINK_HEIGHT), (200, 90));
        let mut tab = CanvasTab::new(None, CanvasDoc::default());
        // Identity view on the measured surface: centre (378, 282.5) less half of 200x90.
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        assert_eq!(tab.new_link_centre_top_left(), (278, 238));
        // Pan (10, 20) at 2x on an 800x600 surface: centre board (195, 140) less (100, 45).
        tab.client.set((0.0, 0.0, 800.0, 600.0));
        tab.view = CanvasViewport {
            pan_x: 10.0,
            pan_y: 20.0,
            scale: 2.0,
        };
        assert_eq!(tab.new_link_centre_top_left(), (95, 95));
        let unmeasured = CanvasTab::new(None, CanvasDoc::default());
        assert_eq!(unmeasured.new_link_centre_top_left(), (60, 60));

        tab.view = CanvasViewport::default();
        tab.client.set((262.0, 129.0, 756.0, 565.0));
        assert_eq!(tab.add_card(), 1, "the text add takes card-1");
        let (x, y) = tab.new_link_centre_top_left();
        let id = tab.add_link_card("https://example.com/a?b=c", x, y);
        assert_eq!(id, "card-2", "the link add continues the same counter");
        let CanvasNode::Link(link) = &tab.doc.nodes[1] else {
            panic!("the second node is the link: {:?}", tab.doc.nodes[1]);
        };
        assert_eq!(link.url, "https://example.com/a?b=c", "stored verbatim");
        assert_eq!(
            tab.doc.nodes[1].rect(),
            Some(CanvasRect::new(278, 238, 200, 90))
        );
        assert_eq!(
            tab.selected,
            Some(CanvasSelection::Node("card-2".to_string())),
            "the new link card is selected"
        );
        assert!(tab.is_dirty(), "creating a link card dirties the board");
        assert_eq!(tab.undo.len(), 2, "one step for the card, one for the link");
        assert!(tab.undo());
        assert_eq!(tab.doc.nodes.len(), 1, "undoing removes only the link card");
        assert!(tab.doc.nodes.iter().all(|node| node.id() != "card-2"));
    }

    /// C6 link cards (req_canvas_11, D337): the typed address is trimmed and only an
    /// allowlisted web/mail address is stored — the same classification activation uses.
    #[test]
    fn req_canvas_11_2_a_link_address_is_trimmed_and_only_allowlisted_schemes_are_stored() {
        assert_eq!(
            new_link_card_url("  https://example.com/x  "),
            Ok("https://example.com/x".to_string()),
            "trimmed, stored as typed"
        );
        assert_eq!(
            new_link_card_url("HTTPS://Example.COM/X"),
            Ok("HTTPS://Example.COM/X".to_string()),
            "case preserved verbatim"
        );
        assert_eq!(
            new_link_card_url("mailto:someone@example.com"),
            Ok("mailto:someone@example.com".to_string())
        );
        for refused in [
            "",
            "   ",
            "javascript:alert(1)",
            "data:text/html,hi",
            "//evil.example/path",
            "file:///tmp/Note.md",
            "notes/Plan.md",
            "https://exa mple.com",
            "java\tscript:alert(1)",
            "smb://server/share",
        ] {
            assert_eq!(
                new_link_card_url(refused),
                Err(if refused.trim().is_empty() {
                    LinkCardUrlError::Empty
                } else {
                    LinkCardUrlError::Invalid
                }),
                "{refused:?}"
            );
        }
    }

    /// C6 link cards (req_canvas_11, D337): a stored link card round-trips a save — the
    /// window writer emits the `url` field and the address reads back identical.
    #[test]
    fn req_canvas_11_3_a_stored_link_round_trips_through_a_save() {
        let mut tab = board(
            r#"{"nodes":[
                {"id":"a","type":"text","text":"in","x":150,"y":150,"width":100,"height":80}
              ]}"#,
        );
        let id = tab.add_link_card("https://example.com/ref", 200, 180);
        assert_eq!(id, "card-1");
        let written = match tab.save_plan(on_disk(&tab)) {
            CanvasSavePlan::Write(text) => text,
            other => panic!("a dirty board plans a write: {other:?}"),
        };
        assert!(
            written.contains("\"type\": \"link\""),
            "the written board carries a link node: {written:?}"
        );
        assert!(
            written.contains("\"url\": \"https://example.com/ref\""),
            "and its address verbatim: {written:?}"
        );
        let read_back = CanvasDoc::parse(&written).expect("the written board reads");
        let CanvasNode::Link(link) = &read_back.nodes[1] else {
            panic!(
                "the second node reads back as a link: {:?}",
                read_back.nodes[1]
            );
        };
        assert_eq!(link.url, "https://example.com/ref");
        assert_eq!(link.frame.id, "card-1");
    }

    /// C6 groups, slice 1b (req_canvas_10): a cached PNG's header size (the `repeat` tile's
    /// natural size) and the tile grid itself — origins inside the box stepping by the tile,
    /// partial edge tiles included, invalid measures and an over-cap grid refused so the
    /// group keeps its plain fill.
    #[test]
    fn req_canvas_10_4_a_png_header_gives_the_tile_size_and_the_tile_grid_is_bounded() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&320u32.to_be_bytes());
        png.extend_from_slice(&200u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((320, 200)));
        assert_eq!(png_size(&png[..10]), None, "a truncated header");
        let mut not_png = png.clone();
        not_png[0] = 0;
        assert_eq!(png_size(&not_png), None, "a wrong signature");
        let mut zero = png.clone();
        zero[16..20].copy_from_slice(&[0, 0, 0, 0]);
        assert_eq!(png_size(&zero), None, "a zero width is no picture");

        // A 250x120 box at 100 px tiles: columns at 0/100/200, rows at 0/100; the partial
        // tiles at the right and bottom edges start inside the box, so they draw.
        assert_eq!(
            group_background_tiles(250.0, 120.0, 100.0, 100.0),
            Some(vec![
                (0.0, 0.0),
                (100.0, 0.0),
                (200.0, 0.0),
                (0.0, 100.0),
                (100.0, 100.0),
                (200.0, 100.0),
            ])
        );
        assert_eq!(
            group_background_tiles(100.0, 100.0, 100.0, 100.0),
            Some(vec![(0.0, 0.0)]),
            "a tile exactly the box is one tile"
        );
        for bad in [
            (0.0, 10.0, 5.0, 5.0),
            (10.0, 10.0, 0.0, 5.0),
            (-5.0, 10.0, 5.0, 5.0),
            (f32::NAN, 10.0, 5.0, 5.0),
        ] {
            assert_eq!(
                group_background_tiles(bad.0, bad.1, bad.2, bad.3),
                None,
                "{bad:?}"
            );
        }
        assert_eq!(
            group_background_tiles(100.0, 100.0, 1.0, 1.0),
            None,
            "10,000 tiles is past the cap: the plain fill draws instead"
        );
        let at_cap = group_background_tiles(32.0, 16.0, 1.0, 1.0)
            .expect("512 tiles is the cap, not past it");
        assert_eq!(at_cap.len(), MAX_GROUP_BACKGROUND_TILES);
    }
}
