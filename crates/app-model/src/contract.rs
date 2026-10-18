//! The `app-model` interface contract (task G0-5; REQ-CMD-1, REQ-CMD-5, REQ-SET-1 to REQ-SET-4). A
//! compiling sketch; prose and rationale are in `docs/contributor/interfaces/app-model.md`.
//!
//! `app-model` has no workspace dependencies (section 4.2). It holds the application's vocabulary
//! with no toolkit in it: the command registry every surface dispatches through, keymaps, layered
//! settings, themes as token files, and message catalogs. `app-ui` draws and reads these; nothing
//! here knows what a window is. (REQ-CMD-3 and REQ-CMD-4, what each command does to the text, belong
//! to `md-transforms`; REQ-CMD-2, the toolbar and menus, to `app-ui`.)
//!
//! Platforms: Linux now, Windows 11 later (D48). Default key bindings use `Mod`, which is Ctrl on
//! both, so one table serves both.

use std::collections::BTreeSet;

// ---- commands (REQ-CMD-1) ------------------------------------------------------------------------

/// What is true right now, for enabled-when predicates: a set of flag names such as `editor.focused`,
/// `selection.nonempty`, `pdf.open`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Context {
    /// The flags that hold.
    pub flags: BTreeSet<String>,
}

impl Context {
    /// A context with these flags.
    pub fn with(flags: &[&str]) -> Context {
        Context {
            flags: flags.iter().map(|f| f.to_string()).collect(),
        }
    }
}

/// When a command is enabled: all of `requires` hold and none of `excludes` do. The default is
/// always.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct EnabledWhen {
    /// Flags that must hold.
    pub requires: Vec<String>,
    /// Flags that must not hold.
    pub excludes: Vec<String>,
}

impl EnabledWhen {
    /// Evaluate against a context.
    pub fn eval(&self, ctx: &Context) -> bool {
        self.requires.iter().all(|f| ctx.flags.contains(f))
            && !self.excludes.iter().any(|f| ctx.flags.contains(f))
    }
}

/// A registered command (REQ-CMD-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// A stable dotted id such as `format.bold`: lowercase ASCII letters, digits, `.`, `-` and `_`.
    pub id: String,
    /// The label shown in menus and the palette. Looked up in the message catalog by the UI.
    pub label: String,
    /// The default binding, such as `Mod+B`, or none.
    pub default_binding: Option<String>,
    /// When it is enabled.
    pub enabled_when: EnabledWhen,
}

/// Where a dispatch came from. Every surface dispatches the same command (REQ-CMD-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The fixed toolbar.
    Toolbar,
    /// The floating bubble on a selection.
    Bubble,
    /// The `/` slash menu.
    Slash,
    /// The command palette.
    Palette,
    /// A menu.
    Menu,
    /// A keyboard shortcut.
    Hotkey,
}

/// Why a command could not be registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// A command with this id exists.
    Duplicate(String),
    /// The id is empty or uses characters outside the allowed set.
    BadId(String),
}

/// Why a dispatch did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchError {
    /// No such command.
    Unknown(String),
    /// The command exists and is disabled in this context. The handler was not called.
    Disabled(String),
}

/// A command handler. It learns which surface called it.
pub type Handler = Box<dyn FnMut(Surface) + Send>;

/// One row of the palette (REQ-CMD-2: the palette shows shortcuts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteItem {
    /// The command id.
    pub id: String,
    /// Its label.
    pub label: String,
    /// Its current binding as text (user overrides included), if any.
    pub shortcut: Option<String>,
}

/// The command registry.
pub trait Registry {
    /// Register a command and its handler.
    fn register(&mut self, spec: CommandSpec, handler: Handler) -> Result<(), RegistryError>;

    /// A command's spec.
    fn get(&self, id: &str) -> Option<&CommandSpec>;

    /// All commands, sorted by id.
    fn commands(&self) -> Vec<&CommandSpec>;

    /// Whether a command is enabled in `ctx`. `false` for an unknown id.
    fn is_enabled(&self, id: &str, ctx: &Context) -> bool;

    /// Run a command from a surface: the same code path for every surface. The handler is called
    /// exactly once on success, never when disabled or unknown.
    fn dispatch(&mut self, id: &str, ctx: &Context, surface: Surface) -> Result<(), DispatchError>;

    /// The palette for `query`: enabled commands whose label contains the query, ignoring case,
    /// sorted by label then id `[A]`, each with its shortcut from `keymap`. An empty query lists
    /// every enabled command.
    fn palette(&self, query: &str, ctx: &Context, keymap: &dyn Keymap) -> Vec<PaletteItem>;
}

/// Create an empty registry.
///
/// Not implemented yet: Gate 1 task B12.
pub fn new_registry() -> Box<dyn Registry> {
    todo!("B12: app-model (Gate 1, section 8.5)")
}

// ---- keymaps (REQ-CMD-5) ---------------------------------------------------------------------------

/// A key chord in canonical form.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    /// Ctrl is held (`Mod` means Ctrl).
    pub ctrl: bool,
    /// Alt is held.
    pub alt: bool,
    /// Shift is held.
    pub shift: bool,
    /// The Super (Windows or logo) key is held.
    pub logo: bool,
    /// The key: one uppercase letter or digit, or a name such as `Enter`, `Escape`, `Tab`, `Space`,
    /// `Backspace`, `Delete`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`,
    /// `F1` to `F24`, or a punctuation mark such as `,` or `/`.
    pub key: String,
}

/// Why a key binding could not be read or set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeymapError {
    /// The chord text is not valid.
    BadChord(String),
    /// No such command.
    UnknownCommand(String),
    /// The hotkeys file is not valid.
    BadFile(String),
}

/// Read a chord: parts joined by `+`, modifiers in any order and any case (`ctrl`, `alt`, `shift`,
/// `super`, `mod`), then the key. `Mod+b` is Ctrl and `B`. Exactly one key; a chord with no key or
/// two keys is an error. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn parse_chord(text: &str) -> Result<Chord, KeymapError> {
    let _ = text;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Write a chord canonically: `Ctrl+Alt+Shift+Super+Key`, only the modifiers that are held, in that
/// order, so equal chords have equal text. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn chord_text(chord: &Chord) -> String {
    let _ = chord;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Two or more commands on one chord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The chord.
    pub chord: Chord,
    /// The commands that share it, sorted by id.
    pub commands: Vec<String>,
}

/// The keymap: defaults from the commands plus the user's overrides (REQ-CMD-5).
pub trait Keymap {
    /// The chord of a command now, `None` if it has none or the user unbound it.
    fn binding(&self, command: &str) -> Option<Chord>;

    /// The command a chord runs. `None` if nothing is bound to it or it is in conflict `[A]`.
    fn resolve(&self, chord: &Chord) -> Option<String>;

    /// Bind a command to a chord, or unbind it with `None` (the default stays off until `reset`).
    /// Returns the conflicts the change leaves; the binding is made anyway so the user can see and
    /// fix both sides `[A]`.
    fn set_binding(
        &mut self,
        command: &str,
        chord: Option<Chord>,
    ) -> Result<Vec<Conflict>, KeymapError>;

    /// Go back to the command's default.
    fn reset(&mut self, command: &str) -> Result<(), KeymapError>;

    /// Every chord with more than one command, sorted by chord.
    fn conflicts(&self) -> Vec<Conflict>;

    /// The user's changes only, sorted by command id: what goes in `.regolith/hotkeys.toml`.
    fn overrides(&self) -> Vec<(String, Option<Chord>)>;

    /// A printable cheat sheet: a Markdown table `| Command | Shortcut |` with one row per bound
    /// command, sorted by label, then id.
    fn cheat_sheet(&self) -> String;
}

/// Build a keymap. Overrides for unknown commands are kept but have no effect `[A]`. A default
/// binding that does not parse is ignored.
///
/// Not implemented yet: Gate 1 task B12.
pub fn new_keymap(
    commands: &[CommandSpec],
    overrides: &[(String, Option<Chord>)],
) -> Box<dyn Keymap> {
    let _ = (commands, overrides);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Write overrides as `hotkeys.toml`: a `[bindings]` table with `"command.id" = "Ctrl+K"`, and an
/// empty string for an unbound command. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn overrides_to_toml(overrides: &[(String, Option<Chord>)]) -> String {
    let _ = overrides;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Read `hotkeys.toml`. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn overrides_from_toml(text: &str) -> Result<Vec<(String, Option<Chord>)>, KeymapError> {
    let _ = text;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

// ---- settings (REQ-SET-1, REQ-SET-3) ----------------------------------------------------------------

/// A setting's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A switch.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A number with a fraction.
    Float(f64),
    /// Text.
    Str(String),
    /// A list.
    List(Vec<Value>),
}

/// Why settings could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    /// The text is not valid TOML.
    Parse(String),
}

/// A problem found when checking a settings layer. Problems never stop a file from loading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingIssue {
    /// The dotted key.
    pub key: String,
    /// What is wrong, in a plain sentence.
    pub problem: String,
}

/// One layer of settings: defaults, user-global, or vault (REQ-SET-1). Keys are dotted paths such as
/// `fonts.prose`.
pub trait SettingsDoc {
    /// A value, `None` if the layer does not set it.
    fn get(&self, key: &str) -> Option<Value>;

    /// Set a value, creating tables as needed. Everything else in the document is left exactly as it
    /// was, including keys this version does not know.
    fn set(&mut self, key: &str, value: Value);

    /// Remove a value. Returns whether it was there.
    fn remove(&mut self, key: &str) -> bool;

    /// The document as TOML. Keys the application does not know are preserved (REQ-SET-1), and so
    /// are the comments and layout of lines that were not changed `[A]`.
    fn to_toml(&self) -> String;

    /// Check the known keys: wrong type or out of range. Unknown keys are never issues.
    fn validate(&self) -> Vec<SettingIssue>;
}

/// Read a settings layer from TOML.
///
/// Not implemented yet: Gate 1 task B12.
pub fn parse_settings(text: &str) -> Result<Box<dyn SettingsDoc>, SettingsError> {
    let _ = text;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The built-in defaults as a layer: every key of [`known_settings`] with its default.
///
/// Not implemented yet: Gate 1 task B12.
pub fn default_settings() -> Box<dyn SettingsDoc> {
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The effective value of `key`: the highest layer that sets it. `layers` run from lowest to highest
/// precedence: defaults, user-global, vault (REQ-SET-1). A layer with a value of the wrong type for a
/// known key is skipped for that key `[A]`.
///
/// Not implemented yet: Gate 1 task B12.
pub fn resolve_setting(layers: &[&dyn SettingsDoc], key: &str) -> Option<Value> {
    let _ = (layers, key);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// A known setting.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingSpec {
    /// The dotted key.
    pub key: &'static str,
    /// The default.
    pub default: Value,
    /// Smallest allowed number, for numeric settings.
    pub min: Option<f64>,
    /// Largest allowed number, for numeric settings.
    pub max: Option<f64>,
}

/// The settings this contract fixes (REQ-SET-2, REQ-SET-3): `appearance.theme` (`auto`, default),
/// `appearance.ui_scale` (1.0, from 0.5 to 3.0), `appearance.reduced_motion` (false), `fonts.prose`,
/// `fonts.code` and `fonts.ui` (each `""`, meaning the system default, and independent of each
/// other), and `editor.line_length` (80 characters, 0 for no limit, up to 400). More follow with
/// their features. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn known_settings() -> Vec<SettingSpec> {
    todo!("B12: app-model (Gate 1, section 8.5)")
}

// ---- themes (REQ-SET-2) ------------------------------------------------------------------------------

/// A color, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 opaque.
    pub a: u8,
}

/// What a theme is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    /// A light theme.
    Light,
    /// A dark theme.
    Dark,
    /// A high-contrast theme (HC-7).
    HighContrast,
}

/// A theme: a token file (REQ-SET-2). Tokens are names, not widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// A stable id.
    pub id: String,
    /// What it is for.
    pub kind: ThemeKind,
    /// Color tokens by name. [`REQUIRED_COLOR_TOKENS`] must all be present.
    pub colors: Vec<(String, Rgba)>,
    /// The type scale: font sizes in points, smallest to largest, at least five steps.
    pub type_scale: Vec<f32>,
    /// The spacing scale in logical pixels, smallest to largest, at least five steps.
    pub spacing_scale: Vec<f32>,
    /// The code theme name for syntax highlighting.
    pub code_theme: String,
}

/// The color tokens every theme defines.
pub const REQUIRED_COLOR_TOKENS: [&str; 10] = [
    "background",
    "surface",
    "text",
    "text-muted",
    "accent",
    "border",
    "selection",
    "link",
    "error",
    "focus-ring",
];

/// Whether to follow the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Follow the system.
    Auto,
}

/// Why a theme file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    /// Not valid TOML, or a key of the wrong type.
    Parse(String),
}

/// A problem with a theme. Validation reports all of them at once.
#[derive(Clone, Debug, PartialEq)]
pub enum ThemeProblem {
    /// A required token is missing.
    MissingToken(String),
    /// The text/background contrast is below the minimum for the theme's kind: 4.5 for light and dark,
    /// 7.0 for high contrast `[A]` (WCAG AA and AAA).
    LowContrast {
        /// The pair, such as `text on background`.
        pair: String,
        /// The ratio found.
        ratio: f64,
    },
    /// A scale has fewer than five steps or is not increasing.
    BadScale(String),
    /// A color token is not opaque where it must be (`background`, `surface`, `text`).
    NotOpaque(String),
}

/// The WCAG contrast ratio of two opaque colors, from 1.0 to 21.0. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    let _ = (a, b);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Check a theme (REQ-SET-2: theme token validation). Empty means valid. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn validate_theme(theme: &Theme) -> Vec<ThemeProblem> {
    let _ = theme;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Read a theme from its token file: `id`, `kind` (`light`, `dark`, `high-contrast`), `code_theme`,
/// `type_scale`, `spacing_scale`, and a `[colors]` table of `name = "#rrggbb"` or `"#rrggbbaa"`.
///
/// Not implemented yet: Gate 1 task B12.
pub fn theme_from_toml(text: &str) -> Result<Theme, ThemeError> {
    let _ = text;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The themes that ship: light, dark and high contrast, in that order (REQ-SET-2). Each is valid and
/// also defines the terminal-style palette tokens `cursor` and `ansi-0` to `ansi-15` (REQ-VIS-5).
///
/// Not implemented yet: Gate 1 task B12.
pub fn builtin_themes() -> Vec<Theme> {
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Pick the theme to show. A system high-contrast request wins over the mode; otherwise `Light` and
/// `Dark` pick the first built-in of that kind and `Auto` follows `system_dark`. `themes` is searched
/// in order. `None` if no theme has the kind needed.
///
/// Not implemented yet: Gate 1 task B12.
pub fn select_theme<'a>(
    mode: ThemeMode,
    system_dark: bool,
    system_high_contrast: bool,
    themes: &'a [Theme],
) -> Option<&'a Theme> {
    let _ = (mode, system_dark, system_high_contrast, themes);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

// ---- message catalogs (REQ-SET-4) -----------------------------------------------------------------------

/// A message catalog for one locale: message ids to text with `{name}` placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    /// The locale tag, such as `en`, `fr`, `ar`, or the pseudo-locale `en-XA`.
    pub locale: String,
    /// Message id and text, sorted by id.
    pub messages: Vec<(String, String)>,
}

/// Fill in a message: each `{name}` is replaced by the argument of that name; a placeholder with no
/// argument stays as written; `{{` and `}}` are literal braces `[A]`. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn format_message(template: &str, args: &[(&str, &str)]) -> String {
    let _ = (template, args);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The message for `id`, `None` if the catalog lacks it. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn lookup<'a>(catalog: &'a Catalog, id: &str) -> Option<&'a str> {
    let _ = (catalog, id);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The pseudo-locale (`en-XA`) of a catalog: every letter of the text becomes an accented lookalike,
/// the text is wrapped in `[` and `]`, and placeholders such as `{name}` are untouched. A string in
/// the interface that does not look like this was hard-coded (REQ-SET-4). Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn pseudo_localize(catalog: &Catalog) -> Catalog {
    let _ = catalog;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// The ids `base` has that `other` lacks, sorted. Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn missing_messages(base: &Catalog, other: &Catalog) -> Vec<String> {
    let _ = (base, other);
    todo!("B12: app-model (Gate 1, section 8.5)")
}

/// Whether a locale is written right to left, so the interface mirrors (Arabic, Hebrew, Persian and
/// Urdu; the region and script parts of the tag are ignored). Pure.
///
/// Not implemented yet: Gate 1 task B12.
pub fn is_rtl(locale: &str) -> bool {
    let _ = locale;
    todo!("B12: app-model (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_when_needs_all_requires_and_no_excludes() {
        let w = EnabledWhen {
            requires: vec!["editor.focused".to_string()],
            excludes: vec!["readonly".to_string()],
        };
        assert!(w.eval(&Context::with(&["editor.focused"])));
        assert!(!w.eval(&Context::with(&["editor.focused", "readonly"])));
        assert!(!w.eval(&Context::with(&[])));
        assert!(
            EnabledWhen::default().eval(&Context::default()),
            "no condition means always"
        );
    }

    #[test]
    fn required_color_tokens_are_unique() {
        let set: BTreeSet<&str> = REQUIRED_COLOR_TOKENS.iter().copied().collect();
        assert_eq!(set.len(), REQUIRED_COLOR_TOKENS.len());
    }
}
