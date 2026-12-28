//! Acceptance tests for `app-model` (task G0-6), written from the specification: REQ-CMD-1,
//! REQ-CMD-5 and REQ-SET-1 to 4, and the acceptance paragraph of 6.13: theme token validation,
//! a pseudo-locale that catches hard-coded strings, and (in `app-ui`) an RTL snapshot.
//!
//! Everything is `todo!()` until Gate 1 task B12, so every test fails until then and must pass
//! unedited afterwards. What needs a toolkit (the pseudo-locale scan of the interface sources, the
//! RTL snapshot, locale number and date formatting) stays pending. `[A]` marks expectations where the
//! specification is silent; they are listed in `docs/code_documentation/interfaces/app-model.md`.

use std::sync::{Arc, Mutex};

use regolith_markdown_app_model::{
    Catalog, Chord, CommandSpec, Conflict, Context, DispatchError, EnabledWhen, KeymapError,
    REQUIRED_COLOR_TOKENS, RegistryError, Rgba, SettingsError, Surface, Theme, ThemeError,
    ThemeKind, ThemeMode, ThemeProblem, Value, builtin_themes, chord_text, contrast_ratio,
    default_settings, format_message, is_rtl, known_settings, lookup, missing_messages, new_keymap,
    new_registry, overrides_from_toml, overrides_to_toml, parse_chord, parse_settings,
    pseudo_localize, resolve_setting, select_theme, theme_from_toml, theme_to_toml,
    theme_with_color, validate_theme,
};

// ---- helpers -------------------------------------------------------------------------------------------

fn spec(id: &str, label: &str, binding: Option<&str>, requires: &[&str]) -> CommandSpec {
    CommandSpec {
        id: id.to_string(),
        label: label.to_string(),
        default_binding: binding.map(str::to_string),
        enabled_when: EnabledWhen {
            requires: requires.iter().map(|s| s.to_string()).collect(),
            excludes: vec![],
        },
    }
}

fn chord(text: &str) -> Chord {
    parse_chord(text).expect("a valid chord")
}

fn text_specs() -> Vec<CommandSpec> {
    vec![
        spec("format.bold", "Bold", Some("Mod+B"), &["editor.focused"]),
        spec(
            "format.italic",
            "Italic",
            Some("Mod+I"),
            &["editor.focused"],
        ),
        spec("format.strike", "Strikethrough", None, &["editor.focused"]),
    ]
}

type Calls = Arc<Mutex<Vec<Surface>>>;

fn recorder() -> (Calls, Box<dyn FnMut(Surface) + Send>) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let sink = calls.clone();
    (calls, Box::new(move |s| sink.lock().expect("lock").push(s)))
}

// ---- REQ-CMD-1: the registry -------------------------------------------------------------------------------

#[test]
fn req_cmd_1_every_surface_dispatches_the_same_command() {
    let mut registry = new_registry();
    let (calls, handler) = recorder();
    registry
        .register(spec("format.bold", "Bold", Some("Mod+B"), &[]), handler)
        .expect("register");
    let ctx = Context::default();
    let surfaces = [
        Surface::Toolbar,
        Surface::Bubble,
        Surface::Slash,
        Surface::Palette,
        Surface::Menu,
        Surface::Hotkey,
    ];
    for s in surfaces {
        registry.dispatch("format.bold", &ctx, s).expect("dispatch");
    }
    assert_eq!(
        *calls.lock().expect("lock"),
        surfaces.to_vec(),
        "one handler, called once per dispatch, told where from"
    );
}

#[test]
fn req_cmd_1_ids_are_unique_and_well_formed() {
    let mut registry = new_registry();
    let (_, h1) = recorder();
    let (_, h2) = recorder();
    registry
        .register(spec("a.b", "A", None, &[]), h1)
        .expect("register");
    assert_eq!(
        registry.register(spec("a.b", "Again", None, &[]), h2),
        Err(RegistryError::Duplicate("a.b".to_string()))
    );
    for bad in ["", "Has Space", "UPPER", "slash/id", "ünï"] {
        let (_, h) = recorder();
        assert_eq!(
            registry.register(spec(bad, "x", None, &[]), h),
            Err(RegistryError::BadId(bad.to_string())),
            "{bad:?}"
        );
    }
    for ok in ["a", "a.b-c_d", "x1.y2"] {
        let (_, h) = recorder();
        assert_eq!(
            registry.register(spec(ok, "x", None, &[]), h),
            Ok(()),
            "{ok}"
        );
    }
}

#[test]
fn req_cmd_1_a_disabled_or_unknown_command_does_nothing() {
    let mut registry = new_registry();
    let (calls, handler) = recorder();
    registry
        .register(
            spec("format.bold", "Bold", None, &["editor.focused"]),
            handler,
        )
        .expect("register");
    let off = Context::default();
    let on = Context::with(&["editor.focused"]);
    assert!(!registry.is_enabled("format.bold", &off) && registry.is_enabled("format.bold", &on));
    assert_eq!(
        registry.dispatch("format.bold", &off, Surface::Palette),
        Err(DispatchError::Disabled("format.bold".to_string()))
    );
    assert_eq!(
        registry.dispatch("nope", &on, Surface::Palette),
        Err(DispatchError::Unknown("nope".to_string()))
    );
    assert!(!registry.is_enabled("nope", &on));
    assert!(
        calls.lock().expect("lock").is_empty(),
        "the handler never ran"
    );
    registry
        .dispatch("format.bold", &on, Surface::Palette)
        .expect("enabled now");
    assert_eq!(calls.lock().expect("lock").len(), 1);
}

#[test]
fn req_cmd_1_the_palette_lists_enabled_commands_with_their_shortcuts() {
    let mut registry = new_registry();
    let specs = vec![
        spec("view.zoom", "Zoom", None, &["pdf.open"]),
        spec("format.italic", "Italic", Some("Mod+I"), &[]),
        spec("format.bold", "Bold", Some("Mod+B"), &[]),
    ];
    for s in &specs {
        let (_, h) = recorder();
        registry.register(s.clone(), h).expect("register");
    }
    assert_eq!(
        registry
            .commands()
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["format.bold", "format.italic", "view.zoom"],
        "sorted by id"
    );
    let mut keymap = new_keymap(&specs, &[]);
    let items = registry.palette("", &Context::default(), &*keymap);
    assert_eq!(
        items
            .iter()
            .map(|i| (i.id.as_str(), i.shortcut.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("format.bold", Some("Ctrl+B")),
            ("format.italic", Some("Ctrl+I"))
        ],
        "disabled commands are left out; sorted by label"
    );
    assert_eq!(
        registry
            .palette("ITAL", &Context::default(), &*keymap)
            .len(),
        1,
        "case is ignored"
    );
    let with_pdf = registry.palette("zoom", &Context::with(&["pdf.open"]), &*keymap);
    assert_eq!((with_pdf.len(), with_pdf[0].shortcut.clone()), (1, None));
    keymap
        .set_binding("format.bold", Some(chord("Ctrl+Shift+B")))
        .expect("rebind");
    let after = registry.palette("bold", &Context::default(), &*keymap);
    assert_eq!(
        after[0].shortcut.as_deref(),
        Some("Ctrl+Shift+B"),
        "the palette shows the user's binding"
    );
}

// ---- REQ-CMD-5: keymaps ----------------------------------------------------------------------------------------

#[test]
fn req_cmd_5_chords_parse_in_any_case_and_are_written_canonically() {
    for (input, expected) in [
        ("ctrl+b", "Ctrl+B"),
        ("Mod+Shift+p", "Ctrl+Shift+P"),
        ("shift+ctrl+alt+super+f5", "Ctrl+Alt+Shift+Super+F5"),
        ("Alt+Ctrl+Delete", "Ctrl+Alt+Delete"),
        ("Ctrl+,", "Ctrl+,"),
        ("mod+enter", "Ctrl+Enter"),
        ("F12", "F12"),
        ("Ctrl+7", "Ctrl+7"),
    ] {
        assert_eq!(chord_text(&chord(input)), expected, "{input}");
    }
    assert_eq!(chord("Mod+B"), chord("ctrl+b"), "Mod is Ctrl (D48)");
    for bad in ["", "Ctrl+", "Ctrl+A+B", "Ctrl+Foo", "+", "Ctrl+Ctrl"] {
        assert!(
            matches!(parse_chord(bad), Err(KeymapError::BadChord(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn req_cmd_5_defaults_overrides_unbinding_and_reset() {
    let mut km = new_keymap(&text_specs(), &[]);
    assert_eq!(km.binding("format.bold"), Some(chord("Ctrl+B")));
    assert_eq!(
        km.resolve(&chord("Ctrl+B")),
        Some("format.bold".to_string())
    );
    assert_eq!(km.binding("format.strike"), None);
    assert_eq!(
        km.set_binding("format.italic", Some(chord("Ctrl+K"))),
        Ok(vec![])
    );
    assert_eq!(
        km.resolve(&chord("Ctrl+K")),
        Some("format.italic".to_string())
    );
    assert_eq!(
        km.resolve(&chord("Ctrl+I")),
        None,
        "the old default is free"
    );
    assert_eq!(km.set_binding("format.bold", None), Ok(vec![]));
    assert_eq!(
        (km.binding("format.bold"), km.resolve(&chord("Ctrl+B"))),
        (None, None),
        "unbound stays unbound"
    );
    assert_eq!(
        km.overrides(),
        vec![
            ("format.bold".to_string(), None),
            ("format.italic".to_string(), Some(chord("Ctrl+K")))
        ],
        "only changes, sorted by id"
    );
    km.reset("format.bold").expect("reset");
    assert_eq!(km.binding("format.bold"), Some(chord("Ctrl+B")));
    assert_eq!(km.overrides().len(), 1);
    assert_eq!(
        km.set_binding("nope", None),
        Err(KeymapError::UnknownCommand("nope".to_string()))
    );
    assert_eq!(
        km.reset("nope"),
        Err(KeymapError::UnknownCommand("nope".to_string()))
    );
}

#[test]
fn req_cmd_5_conflicts_are_detected_and_an_ambiguous_chord_runs_nothing() {
    let mut km = new_keymap(&text_specs(), &[]);
    assert!(km.conflicts().is_empty());
    let found = km
        .set_binding("format.italic", Some(chord("Ctrl+B")))
        .expect("the binding is made anyway");
    let expected = vec![Conflict {
        chord: chord("Ctrl+B"),
        commands: vec!["format.bold".to_string(), "format.italic".to_string()],
    }];
    assert_eq!(found, expected);
    assert_eq!(km.conflicts(), expected);
    assert_eq!(
        km.resolve(&chord("Ctrl+B")),
        None,
        "[A] a chord in conflict runs neither command"
    );
    km.reset("format.italic").expect("reset");
    assert!(km.conflicts().is_empty());
    assert_eq!(
        km.resolve(&chord("Ctrl+B")),
        Some("format.bold".to_string())
    );
}

#[test]
fn req_cmd_5_two_commands_with_the_same_default_conflict_from_the_start() {
    let specs = vec![
        spec("a.one", "One", Some("Mod+J"), &[]),
        spec("b.two", "Two", Some("ctrl+j"), &[]),
    ];
    let km = new_keymap(&specs, &[]);
    assert_eq!(
        km.conflicts(),
        vec![Conflict {
            chord: chord("Ctrl+J"),
            commands: vec!["a.one".to_string(), "b.two".to_string()]
        }]
    );
}

#[test]
fn req_cmd_5_the_cheat_sheet_lists_every_bound_command() {
    let mut km = new_keymap(&text_specs(), &[]);
    assert_eq!(
        km.cheat_sheet(),
        "| Command | Shortcut |\n|---|---|\n| Bold | Ctrl+B |\n| Italic | Ctrl+I |\n",
        "unbound commands are left out; sorted by label"
    );
    km.set_binding("format.italic", None).expect("unbind");
    km.set_binding("format.strike", Some(chord("Ctrl+Shift+X")))
        .expect("bind");
    assert_eq!(
        km.cheat_sheet(),
        "| Command | Shortcut |\n|---|---|\n| Bold | Ctrl+B |\n| Strikethrough | Ctrl+Shift+X |\n"
    );
}

#[test]
fn req_cmd_5_overrides_survive_a_round_trip_through_hotkeys_toml() {
    let overrides = vec![
        ("format.bold".to_string(), Some(chord("Ctrl+Shift+B"))),
        ("format.italic".to_string(), None),
    ];
    let toml = overrides_to_toml(&overrides);
    assert!(toml.contains("[bindings]"), "{toml}");
    assert_eq!(overrides_from_toml(&toml), Ok(overrides.clone()));
    assert_eq!(overrides_from_toml(&overrides_to_toml(&[])), Ok(vec![]));
    let km = new_keymap(&text_specs(), &overrides);
    assert_eq!(km.binding("format.bold"), Some(chord("Ctrl+Shift+B")));
    assert_eq!(km.binding("format.italic"), None);
    assert!(matches!(
        overrides_from_toml("[[[ nope"),
        Err(KeymapError::BadFile(_))
    ));
    assert!(matches!(
        overrides_from_toml("[bindings]\n\"format.bold\" = \"Ctrl+\"\n"),
        Err(KeymapError::BadChord(_))
    ));
    // A binding written twice is a bad file, not the last copy silently winning
    // over the first (audit D3, the opposite shadow from settings).
    assert!(matches!(
        overrides_from_toml(
            "[bindings]\n\"format.bold\" = \"Ctrl+B\"\n\"format.bold\" = \"Ctrl+Shift+B\"\n"
        ),
        Err(KeymapError::BadFile(_))
    ));
}

// ---- REQ-SET-1 and REQ-SET-3: settings -------------------------------------------------------------------------------

#[test]
fn req_set_1_the_known_settings_have_valid_defaults() {
    let known = known_settings();
    let mut keys: Vec<&str> = known.iter().map(|k| k.key).collect();
    let n = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), n, "keys are unique");
    for expected in [
        "appearance.theme",
        "appearance.ui_scale",
        "appearance.text_scale",
        "appearance.reduced_motion",
        "fonts.prose",
        "fonts.code",
        "fonts.ui",
        "editor.line_length",
        "blocks.timeout_ms",
        "blocks.query.limit_default",
    ] {
        assert!(keys.contains(&expected), "{expected}");
    }
    let defaults = default_settings();
    for k in &known {
        assert_eq!(defaults.get(k.key), Some(k.default.clone()), "{}", k.key);
    }
    assert!(defaults.validate().is_empty());
    let by = |key: &str| {
        known
            .iter()
            .find(|k| k.key == key)
            .expect("known")
            .default
            .clone()
    };
    assert_eq!(by("appearance.theme"), Value::Str("auto".to_string()));
    assert_eq!(by("appearance.ui_scale"), Value::Float(1.0));
    assert_eq!(by("appearance.text_scale"), Value::Float(1.0));
    assert_eq!(by("appearance.reduced_motion"), Value::Bool(false));
    assert_eq!(by("editor.line_length"), Value::Int(80));
    assert_eq!(by("blocks.timeout_ms"), Value::Int(2000));
    assert_eq!(by("blocks.query.limit_default"), Value::Int(200));
    assert_eq!(
        (by("fonts.prose"), by("fonts.code"), by("fonts.ui")),
        (
            Value::Str(String::new()),
            Value::Str(String::new()),
            Value::Str(String::new())
        )
    );
}

#[test]
fn req_set_1_precedence_is_defaults_then_user_then_vault() {
    let defaults = default_settings();
    let user =
        parse_settings("[fonts]\nprose = \"Georgia\"\ncode = \"Fira Code\"\n").expect("user layer");
    let vault = parse_settings("[fonts]\nprose = \"Charter\"\n").expect("vault layer");
    let all: [&dyn regolith_markdown_app_model::SettingsDoc; 3] = [&*defaults, &*user, &*vault];
    assert_eq!(
        resolve_setting(&all, "fonts.prose"),
        Some(Value::Str("Charter".to_string())),
        "the vault wins"
    );
    assert_eq!(
        resolve_setting(&all, "fonts.code"),
        Some(Value::Str("Fira Code".to_string())),
        "the user layer over the defaults"
    );
    assert_eq!(
        resolve_setting(&all, "fonts.ui"),
        Some(Value::Str(String::new())),
        "the three fonts are independent (REQ-SET-3)"
    );
    assert_eq!(resolve_setting(&all, "nope.nothing"), None);
    assert_eq!(
        resolve_setting(&all[..2], "fonts.prose"),
        Some(Value::Str("Georgia".to_string())),
        "without a vault layer, the user's"
    );
}

#[test]
fn req_set_1_unknown_keys_and_comments_survive_an_edit() {
    let text = "# my settings\nfuture_flag = true\n\n[appearance]\n# keep me\nui_scale = 1.5\n\n[experimental]\nthing = \"x\"\n";
    let mut doc = parse_settings(text).expect("parse");
    assert_eq!(doc.get("appearance.ui_scale"), Some(Value::Float(1.5)));
    doc.set("appearance.ui_scale", Value::Float(2.0));
    let out = doc.to_toml();
    let again = parse_settings(&out).expect("the output parses");
    assert_eq!(again.get("future_flag"), Some(Value::Bool(true)));
    assert_eq!(
        again.get("experimental.thing"),
        Some(Value::Str("x".to_string()))
    );
    assert_eq!(again.get("appearance.ui_scale"), Some(Value::Float(2.0)));
    for kept in ["# my settings", "# keep me", "future_flag = true"] {
        assert!(
            out.contains(kept),
            "[A] untouched lines stay as they were: {kept} in {out}"
        );
    }
}

#[test]
fn req_set_1_values_can_be_set_and_removed_and_a_bad_file_is_an_error() {
    let mut doc = parse_settings("").expect("an empty file is fine");
    assert_eq!(doc.get("fonts.prose"), None);
    doc.set("fonts.prose", Value::Str("Charter".to_string()));
    doc.set("editor.line_length", Value::Int(100));
    doc.set(
        "lists.tags",
        Value::List(vec![
            Value::Str("a".to_string()),
            Value::Str("b".to_string()),
        ]),
    );
    let round = parse_settings(&doc.to_toml()).expect("parse");
    assert_eq!(
        round.get("fonts.prose"),
        Some(Value::Str("Charter".to_string()))
    );
    assert_eq!(
        round.get("lists.tags"),
        Some(Value::List(vec![
            Value::Str("a".to_string()),
            Value::Str("b".to_string())
        ]))
    );
    assert!(doc.remove("fonts.prose") && !doc.remove("fonts.prose"));
    assert_eq!(doc.get("fonts.prose"), None);
    assert!(matches!(
        parse_settings("[[["),
        Err(SettingsError::Parse(_))
    ));
}

#[test]
fn req_set_1_a_duplicate_key_is_a_parse_error_not_a_silent_shadow() {
    // TOML forbids a key twice in one table (audit D3): settings read the first
    // copy, so keeping the second would leave a stale value the user can see but
    // the app never uses. The error names the key.
    let dup = "[appearance]\ntheme = \"dark\"\ntheme = \"light\"\n";
    match parse_settings(dup) {
        Err(SettingsError::Parse(message)) => {
            assert!(message.contains("duplicate key"), "{message}");
            assert!(message.contains("appearance.theme"), "{message}");
        }
        Ok(_) => panic!("a duplicate key must not parse"),
    }
    // The same leaf under different tables is not a duplicate.
    assert!(
        parse_settings("theme = \"dark\"\n[appearance]\ntheme = \"light\"\n").is_ok(),
        "one leaf per table parses"
    );
}

#[test]
fn req_set_1_wrong_types_and_out_of_range_values_are_reported_but_the_file_still_loads() {
    let text = "[appearance]\nui_scale = 9.0\nreduced_motion = \"yes\"\n[editor]\nline_length = 1000\n[unknown]\nx = 1\n";
    let layer = parse_settings(text).expect("loads");
    let mut keys: Vec<String> = layer.validate().into_iter().map(|i| i.key).collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "appearance.reduced_motion",
            "appearance.ui_scale",
            "editor.line_length"
        ],
        "unknown keys are never issues"
    );
    assert!(layer.validate().iter().all(|i| !i.problem.is_empty()));
    let defaults = default_settings();
    let both: [&dyn regolith_markdown_app_model::SettingsDoc; 2] = [&*defaults, &*layer];
    assert_eq!(
        resolve_setting(&both, "appearance.reduced_motion"),
        Some(Value::Bool(false)),
        "[A] a value of the wrong type is skipped"
    );
}

// ---- REQ-SET-5: interface scaling (SET-5) ---------------------------------------------------------------------------

#[test]
fn req_set_5_both_scale_keys_are_known_and_share_one_range() {
    let known = known_settings();
    let spec = |key: &str| {
        known
            .iter()
            .find(|k| k.key == key)
            .unwrap_or_else(|| panic!("{key} is known"))
    };
    for key in ["appearance.text_scale", "appearance.ui_scale"] {
        let s = spec(key);
        assert_eq!(s.default, Value::Float(1.0), "{key} defaults to 100 %");
        assert_eq!((s.min, s.max), (Some(0.5), Some(3.0)), "{key}");
    }
    // A value inside the range is kept and one outside it is reported, like every other setting.
    let ok = parse_settings("[appearance]\ntext_scale = 1.25\nui_scale = 0.9\n").expect("loads");
    assert_eq!(ok.get("appearance.text_scale"), Some(Value::Float(1.25)));
    assert_eq!(ok.get("appearance.ui_scale"), Some(Value::Float(0.9)));
    assert!(ok.validate().is_empty(), "1.25 and 0.9 are in range");
    let bad = parse_settings("[appearance]\ntext_scale = 4.0\nui_scale = 0.1\n").expect("loads");
    let mut keys: Vec<String> = bad.validate().into_iter().map(|i| i.key).collect();
    keys.sort();
    assert_eq!(keys, ["appearance.text_scale", "appearance.ui_scale"]);
}

// ---- REQ-SET-2: themes ----------------------------------------------------------------------------------------------

fn color(theme: &Theme, name: &str) -> Rgba {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| *c)
        .unwrap_or_else(|| panic!("token {name}"))
}

fn set_color(theme: &mut Theme, name: &str, value: Rgba) {
    for (n, c) in theme.colors.iter_mut() {
        if n == name {
            *c = value;
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

#[test]
fn req_set_2_the_dark_theme_ships_and_is_high_contrast() {
    // D213 (owner): dark only, and the dark theme is the high-contrast theme.
    let themes = builtin_themes();
    assert_eq!(themes.len(), 1, "one theme ships");
    let theme = &themes[0];
    assert_eq!(
        (theme.id.as_str(), theme.kind),
        ("dark", ThemeKind::HighContrast)
    );
    assert!(
        validate_theme(theme).is_empty(),
        "{}: {:?}",
        theme.id,
        validate_theme(theme)
    );
    for token in REQUIRED_COLOR_TOKENS {
        color(theme, token);
    }
    let ratio = contrast_ratio(color(theme, "text"), color(theme, "background"));
    assert!(ratio >= 7.0, "text on background is {ratio}");
    // The action colours are distinguishable from the surface and from each other in hue.
    for token in ["ansi-2", "ansi-3", "ansi-4", "ansi-9"] {
        let ratio = contrast_ratio(color(theme, token), color(theme, "background"));
        assert!(ratio >= 7.0, "{token} on background is {ratio}");
    }
    let border = contrast_ratio(color(theme, "border"), color(theme, "background"));
    assert!(border >= 3.0, "border on background is {border}");
    // No light theme can be selected, even when the system is light.
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Auto] {
        let chosen = select_theme(mode, false, false, &themes).expect("the theme");
        assert_eq!(chosen.id, "dark", "dark is chosen for {mode:?}");
    }
}

#[test]
fn req_set_2_contrast_follows_the_wcag_formula() {
    let (black, white) = (rgb(0, 0, 0), rgb(255, 255, 255));
    assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-6);
    assert!((contrast_ratio(white, white) - 1.0).abs() < 1e-9);
    assert_eq!(
        contrast_ratio(black, white),
        contrast_ratio(white, black),
        "order does not matter"
    );
    assert!(
        (contrast_ratio(rgb(0x77, 0x77, 0x77), white) - 4.48).abs() < 0.01,
        "#777777 on white is the textbook 4.48"
    );
}

#[test]
fn req_set_2_validation_reports_every_problem_at_once() {
    let themes = builtin_themes();
    let mut t = themes[0].clone();
    t.colors.retain(|(n, _)| n != "link");
    assert_eq!(
        validate_theme(&t),
        vec![ThemeProblem::MissingToken("link".to_string())]
    );
    let mut t = themes[0].clone();
    set_color(&mut t, "text", rgb(0xfa, 0xfa, 0xfa));
    set_color(
        &mut t,
        "background",
        Rgba {
            a: 128,
            ..rgb(255, 255, 255)
        },
    );
    let problems = validate_theme(&t);
    assert!(
        problems.contains(&ThemeProblem::NotOpaque("background".to_string())),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(
            |p| matches!(p, ThemeProblem::LowContrast { pair, .. } if pair == "text on background")
        ),
        "{problems:?}"
    );
    let mut t = themes[0].clone();
    t.type_scale = vec![24.0, 18.0, 15.0, 13.0, 11.0];
    t.spacing_scale = vec![2.0, 4.0];
    let problems = validate_theme(&t);
    assert!(
        problems.contains(&ThemeProblem::BadScale("type_scale".to_string()))
            && problems.contains(&ThemeProblem::BadScale("spacing_scale".to_string())),
        "{problems:?}"
    );
    let mut hc = themes[0].clone();
    set_color(&mut hc, "text", rgb(0x77, 0x77, 0x77));
    assert!(
        validate_theme(&hc)
            .iter()
            .any(|p| matches!(p, ThemeProblem::LowContrast { .. })),
        "the dark theme needs AAA text"
    );
}

const PAPER: &str = "id = \"paper\"\nkind = \"dark\"\ncode_theme = \"github\"\ntype_scale = [11.0, 13.0, 15.0, 18.0, 24.0]\nspacing_scale = [2.0, 4.0, 8.0, 16.0, 32.0]\n\n[colors]\nbackground = \"#101010\"\nsurface = \"#181818\"\ntext = \"#f5f5f5\"\n\"text-muted\" = \"#c8c8c8\"\naccent = \"#ff2b3b\"\nborder = \"#8a5a62\"\nselection = \"#7a0f1f80\"\nlink = \"#ffb3b3\"\nerror = \"#ff8a8a\"\n\"focus-ring\" = \"#ffe0d6\"\n";

#[test]
fn req_set_2_a_theme_is_read_from_its_token_file() {
    let t = theme_from_toml(PAPER).expect("parse");
    assert_eq!(
        (t.id.as_str(), t.kind, t.code_theme.as_str()),
        ("paper", ThemeKind::Dark, "github")
    );
    assert_eq!(
        color(&t, "selection"),
        Rgba {
            r: 122,
            g: 15,
            b: 31,
            a: 128
        }
    );
    assert_eq!(color(&t, "background"), rgb(0x10, 0x10, 0x10));
    assert_eq!(t.type_scale, vec![11.0, 13.0, 15.0, 18.0, 24.0]);
    assert!(validate_theme(&t).is_empty());
    for (label, bad) in [
        (
            "unknown kind",
            PAPER.replace("kind = \"dark\"", "kind = \"sepia\""),
        ),
        (
            "a light theme is refused",
            PAPER.replace("kind = \"dark\"", "kind = \"light\""),
        ),
        ("short color", PAPER.replace("#f5f5f5", "#fff")),
        ("not a color", PAPER.replace("#181818", "grey")),
        ("not toml", "[[[".to_string()),
    ] {
        assert!(
            matches!(theme_from_toml(&bad), Err(ThemeError::Parse(_))),
            "{label}"
        );
    }
    let bare = theme_from_toml("id = \"bare\"\nkind = \"dark\"\ncode_theme = \"x\"\ntype_scale = [1.0, 2.0, 3.0, 4.0, 5.0]\nspacing_scale = [1.0, 2.0, 3.0, 4.0, 5.0]\n").expect("a theme without colors still parses");
    assert_eq!(
        validate_theme(&bare)
            .iter()
            .filter(|p| matches!(p, ThemeProblem::MissingToken(_)))
            .count(),
        10,
        "validation, not parsing, says what is missing"
    );
}

#[test]
fn req_set_2_unknown_theme_keys_and_tables_are_refused() {
    let with = |keys: &str| PAPER.replace("\n[colors]\n", &format!("\n{keys}\n[colors]\n"));
    for (label, bad) in [
        ("unknown top-level key", format!("{PAPER}surprise = true\n")),
        ("unknown key before colors", with("surprise = true")),
        (
            "unknown table",
            format!("{PAPER}\n[extra]\nvalue = \"x\"\n"),
        ),
    ] {
        assert!(
            matches!(theme_from_toml(&bad), Err(ThemeError::Parse(_))),
            "{label}"
        );
    }
}

#[test]
fn req_set_2_radius_and_motion_are_tokens_and_a_bad_scale_is_refused() {
    // D233: radius and motion live in the same token file as colour, type and spacing, above the
    // `[colors]` table like the scales.
    let with = |keys: &str| PAPER.replace("\n[colors]\n", &format!("\n{keys}\n[colors]\n"));
    let t = theme_from_toml(&with("radius = 6.0\nmotion_ms = [100.0, 150.0, 250.0]"))
        .expect("parse radius and motion");
    assert_eq!(t.radius, 6.0);
    assert_eq!(t.motion_ms, vec![100.0, 150.0, 250.0]);
    assert!(validate_theme(&t).is_empty());
    assert_eq!(theme_from_toml(&theme_to_toml(&t)).expect("round trip"), t);

    // A file that predates the keys keeps the shipped defaults instead of becoming invalid.
    let old = theme_from_toml(PAPER).expect("parse an old file");
    assert_eq!(old.radius, 2.0, "the shipped radius is a crisp 2 px");
    assert_eq!(old.motion_ms, vec![120.0, 180.0, 280.0]);

    // A negative radius and a motion list that is not ascending are refused, not silently drawn.
    for (label, bad) in [
        ("radius", with("radius = -2.0")),
        ("motion", with("motion_ms = [300.0, 100.0, 200.0]")),
        ("short motion", with("motion_ms = [100.0, 200.0]")),
    ] {
        let theme = theme_from_toml(&bad).expect("still parses");
        assert!(
            validate_theme(&theme)
                .iter()
                .any(|p| matches!(p, ThemeProblem::BadScale(_))),
            "{label} must be a bad scale"
        );
    }
}

#[test]
fn req_set_2_the_dark_theme_is_chosen_for_every_mode_and_the_system() {
    // D213: there is no light or auto theme. The mode and the system request are kept only so old
    // settings files still parse; the one dark theme is always the answer.
    let themes = builtin_themes();
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Auto] {
        for dark in [false, true] {
            for hc in [false, true] {
                let chosen = select_theme(mode, dark, hc, &themes).expect("the one theme");
                assert_eq!(chosen.id, "dark", "{mode:?} dark={dark} hc={hc}");
                assert_eq!(chosen.kind, ThemeKind::HighContrast);
            }
        }
    }
    assert!(
        select_theme(ThemeMode::Dark, false, false, &[]).is_none(),
        "no themes means no choice"
    );
}

// ---- REQ-SET-4: message catalogs ------------------------------------------------------------------------------------------

fn catalog(locale: &str, messages: &[(&str, &str)]) -> Catalog {
    Catalog {
        locale: locale.to_string(),
        messages: messages
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

#[test]
fn req_set_4_messages_are_filled_in_by_name() {
    assert_eq!(
        format_message(
            "Hello {name}, you have {count} notes",
            &[("name", "Ann"), ("count", "3")]
        ),
        "Hello Ann, you have 3 notes"
    );
    assert_eq!(
        format_message("{count} notes", &[]),
        "{count} notes",
        "a placeholder without an argument stays visible"
    );
    assert_eq!(
        format_message("{{literal}} {name}", &[("name", "Ann")]),
        "{literal} Ann"
    );
    assert_eq!(format_message("{a}{a}", &[("a", "x")]), "xx");
    let en = catalog("en", &[("menu.open", "Open"), ("menu.save", "Save")]);
    assert_eq!(lookup(&en, "menu.save"), Some("Save"));
    assert_eq!(lookup(&en, "menu.nope"), None);
}

#[test]
fn req_set_4_the_pseudo_locale_leaves_no_plain_letters_and_keeps_placeholders() {
    let en = catalog(
        "en",
        &[
            ("a.title", "Open {name}"),
            ("b.msg", "Save"),
            ("c.count", "{count} notes in {{braces}}"),
        ],
    );
    let pseudo = pseudo_localize(&en);
    assert_eq!(pseudo.locale, "en-XA");
    assert_eq!(
        pseudo
            .messages
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>(),
        vec!["a.title", "b.msg", "c.count"],
        "same ids"
    );
    for (id, text) in &pseudo.messages {
        assert!(text.starts_with('[') && text.ends_with(']'), "{id}: {text}");
        let stripped = text
            .replace("{name}", "")
            .replace("{count}", "")
            .replace("{{", "")
            .replace("}}", "");
        assert!(
            !stripped.chars().any(|c| c.is_ascii_alphabetic()),
            "{id}: every letter is accented, so a hard-coded string shows: {text}"
        );
    }
    assert!(
        lookup(&pseudo, "a.title")
            .expect("message")
            .contains("{name}")
    );
    let filled = format_message(
        lookup(&pseudo, "a.title").expect("message"),
        &[("name", "X")],
    );
    assert!(
        filled.contains('X') && !filled.contains("{name}"),
        "placeholders still work: {filled}"
    );
}

#[test]
fn req_set_4_missing_translations_are_listed() {
    let base = catalog("en", &[("a", "A"), ("b", "B"), ("c", "C")]);
    let fr = catalog("fr", &[("a", "A!")]);
    assert_eq!(missing_messages(&base, &fr), vec!["b", "c"]);
    assert!(missing_messages(&base, &base).is_empty());
}

#[test]
fn req_set_4_right_to_left_locales_are_recognized() {
    for rtl in ["ar", "he", "fa", "ur", "ar-EG", "he-IL", "AR", "fa-IR"] {
        assert!(is_rtl(rtl), "{rtl}");
    }
    for ltr in ["en", "fr-CA", "de", "ja", "en-XA", ""] {
        assert!(!is_rtl(ltr), "{ltr:?}");
    }
}

// ---- REQ-SET-4: English locale data (D58) --------------------------------------------------------------

#[test]
fn req_set_4_dates_numbers_and_plurals_follow_the_english_locale() {
    use regolith_markdown_app_model::{EN_CA, EN_GB, EN_US, PluralCategory, locale};
    assert_eq!(locale("en-US"), Some(EN_US));
    assert_eq!(locale("EN_gb"), Some(EN_GB));
    assert_eq!(locale(" en-ca "), Some(EN_CA));
    assert_eq!(locale("en"), Some(EN_US), "plain English is US English");
    assert_eq!(locale("fr-FR"), None, "version 1 ships English only");
    // Dates.
    assert_eq!(EN_US.short_date(2026, 10, 25), "10/25/2026");
    assert_eq!(EN_GB.short_date(2026, 10, 25), "25/10/2026");
    assert_eq!(EN_CA.short_date(2026, 10, 25), "2026-10-25");
    assert_eq!(EN_US.long_date(2026, 10, 5), "October 5, 2026");
    assert_eq!(EN_GB.long_date(2026, 10, 5), "5 October 2026");
    assert_eq!(EN_CA.long_date(2026, 10, 5), "October 5, 2026");
    // Time.
    assert_eq!(EN_US.time(15, 5), "3:05 PM");
    assert_eq!(EN_US.time(0, 7), "12:07 AM");
    assert_eq!(EN_US.time(12, 0), "12:00 PM");
    assert_eq!(EN_CA.time(15, 5), "3:05 p.m.");
    assert_eq!(EN_GB.time(15, 5), "15:05");
    assert_eq!(EN_GB.time(0, 7), "00:07");
    // The week and the names.
    assert_eq!(
        (
            EN_US.first_weekday,
            EN_GB.first_weekday,
            EN_CA.first_weekday
        ),
        (0, 1, 0)
    );
    assert_eq!(EN_GB.month_name(1), Some("January"));
    assert_eq!(EN_US.month_name(12), Some("December"));
    assert_eq!((EN_US.month_name(0), EN_US.month_name(13)), (None, None));
    assert_eq!(EN_CA.weekday_name(0), Some("Sunday"));
    assert_eq!(EN_CA.weekday_name(6), Some("Saturday"));
    assert_eq!(EN_CA.weekday_name(7), None);
    // Numbers.
    assert_eq!(EN_US.number(1_234_567), "1,234,567");
    assert_eq!(EN_GB.number(-1234), "-1,234");
    assert_eq!(EN_CA.number(12), "12");
    assert_eq!(EN_US.decimal(1234.5678, 2), "1,234.57");
    assert_eq!(EN_US.decimal(-1234.5, 1), "-1,234.5");
    assert_eq!(EN_US.decimal(7.0, 0), "7");
    assert_eq!(
        EN_US.decimal(1e20, 2),
        "100,000,000,000,000,000,000.00",
        "a whole part past i64 is grouped, not read as 0"
    );
    assert_eq!(EN_US.decimal(f64::INFINITY, 2), "inf");
    assert_eq!(EN_US.decimal(f64::NAN, 2), "NaN");
    // Plurals.
    assert_eq!(EN_US.plural(1), PluralCategory::One);
    for n in [0, 2, 5, 100] {
        assert_eq!(EN_GB.plural(n), PluralCategory::Other);
    }
}

#[test]
fn req_blk_16_the_block_settings_are_known_bounded_and_settable() {
    // REQ-BLK-16 and 6.18.12 WP 11: `blocks.timeout_ms` (default 2 s) and `blocks.query.limit_default`
    // (default 200) are settings with ranges. Written, not compiled (D54).
    let mut doc = default_settings();
    doc.set("blocks.timeout_ms", Value::Int(5000));
    doc.set("blocks.query.limit_default", Value::Int(50));
    assert_eq!(doc.get("blocks.timeout_ms"), Some(Value::Int(5000)));
    assert_eq!(doc.get("blocks.query.limit_default"), Some(Value::Int(50)));
    assert!(doc.validate().is_empty());
    doc.set("blocks.timeout_ms", Value::Int(10));
    doc.set("blocks.query.limit_default", Value::Int(0));
    let issues = doc.validate();
    assert_eq!(issues.len(), 2, "{issues:?}");
}

// ---- REQ-ED-9: the performance budgets of 7.5 (0.2.30) ----------------------------------------------

#[test]
fn req_ed_9_the_budgets_of_section_7_5_are_one_table() {
    use regolith_markdown_app_model::{BUDGETS, Bound, Unit, budget, within_budget};
    // The table has the 19 metrics of the specification, and four of them are assumptions (`[A]`).
    assert_eq!(BUDGETS.len(), 19, "every metric of 7.5 is in the table");
    assert_eq!(
        BUDGETS.iter().filter(|b| b.assumed).count(),
        4,
        "the four [A] budgets are marked"
    );
    // The numbers the specification gives.
    assert_eq!(
        budget("open_note_1mb").map(|b| (b.limit, b.unit)),
        Some((300.0, Unit::Milliseconds))
    );
    assert_eq!(budget("key_latency_p99_1mb").map(|b| b.limit), Some(16.0));
    assert_eq!(
        budget("idle_rss_10k").map(|b| (b.limit, b.unit)),
        Some((150.0, Unit::Megabytes))
    );
    assert_eq!(
        budget("scroll_fps").map(|b| b.bound),
        Some(Bound::AtLeast),
        "scroll is a frame-rate floor"
    );
    // Measurements are compared with the right bound.
    assert_eq!(within_budget("open_note_1mb", 250.0), Some(true));
    assert_eq!(within_budget("open_note_1mb", 320.0), Some(false));
    assert_eq!(
        within_budget("scroll_fps", 59.0),
        Some(false),
        "below 60 fps is a miss"
    );
    assert_eq!(within_budget("scroll_fps", 60.0), Some(true));
    assert_eq!(
        within_budget("open_note_1mb", f64::NAN),
        None,
        "a measurement that is not a number is not judged"
    );
    assert_eq!(within_budget("no_such_metric", 1.0), None);
}

// ---- REQ-QRY-7: the query default limit from settings (0.2.37) ----------------------------------------

#[test]
fn req_qry_7_the_query_default_limit_is_read_through_the_settings_layers() {
    use regolith_markdown_app_model::{default_settings, parse_settings, query_limit_default};
    let defaults = default_settings();
    assert_eq!(
        query_limit_default(&[&*defaults]),
        Some(200),
        "the default is 200 rows"
    );
    let user =
        parse_settings("[blocks.query]\nlimit_default = 40\n").expect("the user layer parses");
    assert_eq!(
        query_limit_default(&[&*user, &*defaults]),
        Some(40),
        "the user layer wins"
    );
    let bad = parse_settings("[blocks.query]\nlimit_default = 0\n").expect("parses");
    assert_eq!(
        query_limit_default(&[&*bad]),
        None,
        "zero is not a usable limit"
    );
}

// ---- individual colours and theme files (D150) ----------------------------------------------------------

#[test]
fn req_set_2_an_individual_token_can_be_changed_and_the_theme_survives_a_file_round_trip() {
    let original = &builtin_themes()[0];
    let changed =
        theme_with_color(original, "accent", rgb(0xff, 0x8a, 0x8a)).expect("a token the theme has");
    assert_eq!(color(&changed, "accent"), rgb(0xff, 0x8a, 0x8a));
    assert_eq!(
        color(&changed, "background"),
        color(original, "background"),
        "only the named token changes"
    );
    assert!(
        theme_with_color(original, "not-a-token", rgb(0, 0, 0)).is_err(),
        "an unknown token is an error, not a new token"
    );
    let text = theme_to_toml(&changed);
    let reloaded = theme_from_toml(&text).expect("our own TOML parses");
    assert_eq!(reloaded, changed, "a saved theme reopens unchanged");
    assert!(
        validate_theme(&reloaded).is_empty(),
        "the edited theme still validates"
    );
    // The translucent selection token keeps its alpha through the round trip.
    let with_alpha = theme_from_toml(PAPER).expect("parse the sample");
    assert_eq!(
        theme_from_toml(&theme_to_toml(&with_alpha)).expect("round trip"),
        with_alpha
    );
}
