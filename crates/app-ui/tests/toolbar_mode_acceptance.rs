//! Acceptance tests for the fixed two-row, mode-aware formatting toolbar (owner, 2026-12-29).
//! licence: AGPL-3.0-or-later (D102, D369).

use std::path::Path;

use regolith_markdown_app_ui::{
    FORMAT_BAR_BEFORE_HEIGHT, FORMAT_BAR_BEFORE_ROW_HEIGHT, FORMAT_BAR_BUTTON_SIZE, FORMAT_BAR_GAP,
    FORMAT_BAR_GROUP_GAP, FORMAT_BAR_HEIGHT, FORMAT_BAR_ICON_SIZE, FORMAT_BAR_LABEL_LINE,
    FORMAT_BAR_PADDING_Y, FORMAT_BAR_ROW_HEIGHT, FORMAT_BAR_SCALE, FORMAT_BUTTON_MIN,
    FORMAT_ROW_ONE_GROUPS, FORMAT_ROW_TWO_MARKDOWN_GROUPS, ToolbarMode, english_catalog,
    format_buttons, format_groups, format_row_one_groups, format_row_two_groups,
    mode_toolbar_groups, toolbar_lines,
};

fn toolbar() -> Vec<(&'static str, usize)> {
    format_groups()
        .iter()
        .map(|g| {
            let count = format_buttons().iter().filter(|b| b.group == g.id).count();
            (g.id, count)
        })
        .collect()
}

fn window_source() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut source = std::fs::read_to_string(root.join("window.rs")).expect("window source");
    let mut children: Vec<_> = std::fs::read_dir(root.join("window"))
        .expect("window children")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    children.sort();
    for child in children {
        source.push_str(&std::fs::read_to_string(&child).expect("window child source"));
    }
    source
}

#[test]
fn req_cmd_2_the_formatting_bar_is_always_a_fixed_two_row_bar() {
    let groups = toolbar();
    for unit in [0.9_f32, 1.0, 1.25, 1.5, 2.0] {
        for bar in [700.0_f32, 960.0, 1280.0, 1920.0, 2560.0, 3840.0] {
            let layout = toolbar_lines(&groups, bar, unit);
            assert_eq!(layout.lines.len(), 2, "{bar} at {unit}: always two rows");
            assert_eq!(
                layout.lines[0].as_slice(),
                FORMAT_ROW_ONE_GROUPS,
                "{bar} at {unit}: row 1 never moves or collapses"
            );
            assert_eq!(layout.button.len(), 2);
            assert!(
                layout.button.iter().all(|width| *width >= 1.0),
                "{bar} at {unit}: every row gets a positive button width"
            );
            // Row 2 is the Markdown group list in order, minus only whole overflowed groups.
            let wanted: Vec<&str> = FORMAT_ROW_TWO_MARKDOWN_GROUPS
                .iter()
                .copied()
                .filter(|id| !layout.moved.contains(id))
                .collect();
            assert_eq!(layout.lines[1], wanted, "{bar} at {unit}");
            assert!(
                layout
                    .moved
                    .iter()
                    .all(|id| FORMAT_ROW_TWO_MARKDOWN_GROUPS.contains(id))
            );
        }
    }
    // The rows distribute the available width: a wider window gives every button a wider box.
    let narrow = toolbar_lines(&groups, 1600.0, 1.0);
    let wide = toolbar_lines(&groups, 2400.0, 1.0);
    assert!(narrow.moved.is_empty() && wide.moved.is_empty());
    assert!(wide.button[0] > narrow.button[0]);
    assert!(wide.button[1] > narrow.button[1]);
    assert!(wide.button[0] >= FORMAT_BAR_BUTTON_SIZE);
    assert!(wide.button[1] >= FORMAT_BAR_BUTTON_SIZE);
    // At 1280 px and 125 % the blocks group leaves so every row-2 button stays clickable.
    assert_eq!(toolbar_lines(&groups, 1263.0, 1.25).moved, ["blocks"]);
    const { assert!(FORMAT_BUTTON_MIN >= 20.0) };
}

#[test]
fn req_cmd_2_row_one_is_fixed_and_row_two_changes_with_the_mode() {
    assert_eq!(format_row_one_groups(), &["history", "text"][..]);
    assert_eq!(
        format_row_two_groups(ToolbarMode::Markdown),
        FORMAT_ROW_TWO_MARKDOWN_GROUPS.to_vec()
    );
    let catalog = english_catalog();
    let has_key = |key: &str| catalog.messages.iter().any(|(id, _)| id == key);

    // Every fixed row-1 control is present in the shared list, and every mode can explain a
    // disabled basic command with a catalog string.
    let row_one: Vec<&str> = format_buttons()
        .iter()
        .filter(|b| FORMAT_ROW_ONE_GROUPS.contains(&b.group))
        .map(|b| b.id)
        .collect();
    for &id in &row_one {
        assert!(has_key(
            ToolbarMode::Pdf
                .row_one_unavailable_reason(id)
                .unwrap_or("format.unavailable.mode")
        ));
    }
    assert!(has_key("format.unavailable.mode"));
    assert!(has_key("format.unavailable.no_history"));
    for mode in [
        ToolbarMode::Mermaid,
        ToolbarMode::Excalidraw,
        ToolbarMode::Base,
        ToolbarMode::Drawio,
    ] {
        assert!(mode.routes_undo_redo());
        assert!(mode.row_one_unavailable_reason("format.undo").is_none());
        assert!(mode.row_one_unavailable_reason("format.redo").is_none());
        assert_eq!(
            mode.row_one_unavailable_reason("format.bold"),
            Some("format.unavailable.mode")
        );
    }
    assert!(!ToolbarMode::Pdf.routes_undo_redo());
    assert_eq!(
        ToolbarMode::Pdf.row_one_unavailable_reason("format.undo"),
        Some("format.unavailable.no_history")
    );

    // Row 2 switches to each mode's own group set; labels and static controls have catalog keys.
    for mode in [
        ToolbarMode::Pdf,
        ToolbarMode::Mermaid,
        ToolbarMode::Excalidraw,
        ToolbarMode::Base,
        ToolbarMode::Drawio,
    ] {
        let groups = mode_toolbar_groups(mode);
        assert!(
            !groups.is_empty(),
            "{mode:?} has mode-specific row 2 groups"
        );
        assert_eq!(
            format_row_two_groups(mode),
            groups.iter().map(|g| g.id).collect::<Vec<_>>()
        );
        for group in groups {
            assert!(has_key(group.label_key), "{mode:?} group {}", group.id);
            assert!(!group.controls.is_empty(), "{mode:?} group {}", group.id);
            for &(control, label_key) in group.controls {
                assert!(has_key(label_key), "{mode:?} control {control}");
            }
        }
        let row_two = format_row_two_groups(mode);
        assert!(
            row_two
                .iter()
                .all(|id| !FORMAT_ROW_TWO_MARKDOWN_GROUPS.contains(id)),
            "{mode:?} replaces the Markdown groups"
        );
    }
    // No duplicate undo/redo controls remain in Base or draw.io row 2: row 1 routes to them.
    for mode in [ToolbarMode::Base, ToolbarMode::Drawio] {
        for group in mode_toolbar_groups(mode) {
            for &(control, _) in group.controls {
                assert!(
                    !control.ends_with("-undo") && !control.ends_with("-redo"),
                    "{mode:?} row 2 duplicates undo/redo: {control}"
                );
            }
        }
    }
    // The old per-pane toolbars are gone from the panes; their controls live in row 2.
    let source = window_source();
    for old in [
        ".id(\"pdf-edit-bar\")",
        ".id(\"diagram-toolbar\")",
        ".id(\"base-toolbar\")",
        ".id(\"drawio-toolbar\")",
    ] {
        assert!(
            !source.contains(old),
            "old per-pane toolbar still drawn: {old}"
        );
    }
    for moved in [
        "pdf_toolbar_groups",
        "diagram_toolbar_groups",
        "base_toolbar_groups",
        "drawio_toolbar_groups",
        "mode_toolbar_row",
    ] {
        assert!(source.contains(moved), "missing mode row builder {moved}");
    }
    // The control ids and log markers used by the XTEST/UI coverage survive.
    for id in [
        "drawio-undo",
        "drawio-redo",
        "drawio-add-shape",
        "drawio-add-edge",
        "drawio-page-tab",
        "drawio-page-duplicate",
        "diagram-add-node",
        "diagram-add-edge",
        "diagram-source",
        "diagram-save-scene",
        "pdf-edit-{:?}",
        "base-save",
        "base-mode",
    ] {
        assert!(source.contains(id), "missing existing control id {id}");
    }
}

#[test]
fn req_cmd_2_the_formatting_bar_height_is_exactly_25_percent_shorter() {
    assert!((FORMAT_BAR_SCALE - 0.75).abs() < 0.001);
    assert!((FORMAT_BAR_BEFORE_ROW_HEIGHT - 48.25).abs() < 0.001);
    assert!((FORMAT_BAR_BEFORE_HEIGHT - 108.5).abs() < 0.001);
    assert!((FORMAT_BAR_ROW_HEIGHT - 36.1875).abs() < 0.001);
    assert!((FORMAT_BAR_HEIGHT - 81.375).abs() < 0.001);
    assert!((FORMAT_BAR_HEIGHT - FORMAT_BAR_BEFORE_HEIGHT * 0.75).abs() < 0.001);
    assert!((FORMAT_BAR_BUTTON_SIZE - 24.375).abs() < 0.001);
    assert!((FORMAT_BAR_ICON_SIZE - 15.0).abs() < 0.001);
    assert!((FORMAT_BAR_LABEL_LINE - 10.3125).abs() < 0.001);
    assert!((FORMAT_BAR_GROUP_GAP - 1.5).abs() < 0.001);
    assert!((FORMAT_BAR_GAP - 3.0).abs() < 0.001);
    assert!((FORMAT_BAR_PADDING_Y - 3.0).abs() < 0.001);
    // Every vertical measure scales by ui_scale.
    for unit in [0.5_f32, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0] {
        let before = FORMAT_BAR_BEFORE_HEIGHT * unit;
        let after = FORMAT_BAR_HEIGHT * unit;
        assert!(
            (after - before * 0.75).abs() < 0.001,
            "ui_scale {unit}: {after} vs 75 % of {before}"
        );
    }
    const { assert!(FORMAT_BAR_BUTTON_SIZE >= 24.0, "clickable height at 100 %") };
}

// ---- contract-to-builder correspondence -----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(String),
    Punct(char),
}

struct Call {
    name: String,
    args: Vec<Vec<Tok>>,
}

struct BuilderGroup {
    label_key: String,
    controls: Vec<(String, Vec<String>)>,
}

fn ident(tok: &Tok) -> Option<&str> {
    match tok {
        Tok::Ident(name) => Some(name),
        _ => None,
    }
}

fn is_punct(tok: &Tok, expected: char) -> bool {
    matches!(tok, Tok::Punct(found) if *found == expected)
}

fn as_string(tokens: &[Tok]) -> Option<&str> {
    match tokens {
        [Tok::Str(text)] => Some(text.as_str()),
        _ => None,
    }
}

fn tokenize(source: &str) -> Vec<Tok> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == b'"' {
            i += 1;
            let mut text = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 1;
                    if i < bytes.len() {
                        let escaped = bytes[i] as char;
                        text.push(match escaped {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            other => other,
                        });
                        i += 1;
                    }
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    let ch = source[i..].chars().next().expect("a character");
                    text.push(ch);
                    i += ch.len_utf8();
                }
            }
            out.push(Tok::Str(text));
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Ident(source[start..i].to_string()));
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                i += 1;
            }
            out.push(Tok::Num(source[start..i].to_string()));
            continue;
        }
        if b == b'\'' && i + 2 < bytes.len() && (bytes[i + 1] == b'\\' || bytes[i + 2] == b'\'') {
            i += 1;
            if i < bytes.len() && bytes[i] == b'\\' {
                i += 1;
            }
            i += 1;
            if i < bytes.len() && bytes[i] == b'\'' {
                i += 1;
            }
            out.push(Tok::Punct('\''));
            continue;
        }
        let ch = source[i..].chars().next().expect("a character");
        out.push(Tok::Punct(ch));
        i += ch.len_utf8();
    }
    out
}

fn fn_body(source: &str, name: &str) -> String {
    let needle = format!("fn {name}(");
    let at = source
        .find(&needle)
        .unwrap_or_else(|| panic!("no function {name}"));
    let open = source[at..]
        .find('{')
        .map(|offset| at + offset)
        .unwrap_or_else(|| panic!("no opening brace for {name}"));
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'\'' if i + 2 < bytes.len() && (bytes[i + 1] == b'\\' || bytes[i + 2] == b'\'') => {
                i += 1;
                if i < bytes.len() && bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
                if i < bytes.len() && bytes[i] == b'\'' {
                    i += 1;
                }
            }
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return source[open..i].to_string();
                }
            }
            _ => i += 1,
        }
    }
    panic!("unclosed function {name}");
}

fn parse_call(tokens: &[Tok], open: usize) -> (Vec<Vec<Tok>>, usize) {
    let mut args = Vec::new();
    let mut current = Vec::new();
    let mut depth = 0i32;
    let mut i = open + 1;
    while i < tokens.len() {
        match &tokens[i] {
            Tok::Punct('(') | Tok::Punct('[') | Tok::Punct('{') => {
                depth += 1;
                current.push(tokens[i].clone());
            }
            Tok::Punct(')') if depth == 0 => {
                if !current.is_empty() {
                    args.push(current);
                }
                return (args, i);
            }
            Tok::Punct(')') | Tok::Punct(']') | Tok::Punct('}') => {
                depth -= 1;
                current.push(tokens[i].clone());
            }
            Tok::Punct(',') if depth == 0 => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(tokens[i].clone()),
        }
        i += 1;
    }
    (args, tokens.len().saturating_sub(1))
}

fn find_calls(tokens: &[Tok], names: &[&str]) -> Vec<Call> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        if let Tok::Ident(name) = &tokens[i]
            && names.contains(&name.as_str())
            && matches!(tokens.get(i + 1), Some(Tok::Punct('(')))
        {
            let (args, end) = parse_call(tokens, i + 1);
            out.push(Call {
                name: name.to_string(),
                args,
            });
            i = end + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn bindings(tokens: &[Tok]) -> Vec<(String, Vec<Tok>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        if ident(&tokens[i]) == Some("let") {
            let mut j = i + 1;
            if matches!(tokens.get(j), Some(Tok::Ident(word)) if word.as_str() == "mut") {
                j += 1;
            }
            let Some(name) = tokens.get(j).and_then(|tok| ident(tok)) else {
                i += 1;
                continue;
            };
            let name = name.to_string();
            j += 1;
            let mut depth = 0i32;
            while j < tokens.len() {
                if matches!(
                    &tokens[j],
                    Tok::Punct('(') | Tok::Punct('[') | Tok::Punct('{')
                ) {
                    depth += 1;
                } else if matches!(
                    &tokens[j],
                    Tok::Punct(')') | Tok::Punct(']') | Tok::Punct('}')
                ) {
                    depth -= 1;
                } else if is_punct(&tokens[j], '=') && depth == 0 {
                    j += 1;
                    break;
                } else if is_punct(&tokens[j], ';') && depth == 0 {
                    break;
                }
                j += 1;
            }
            let start = j;
            depth = 0;
            while j < tokens.len() {
                if matches!(
                    &tokens[j],
                    Tok::Punct('(') | Tok::Punct('[') | Tok::Punct('{')
                ) {
                    depth += 1;
                } else if matches!(
                    &tokens[j],
                    Tok::Punct(')') | Tok::Punct(']') | Tok::Punct('}')
                ) {
                    if depth > 0 {
                        depth -= 1;
                    }
                } else if is_punct(&tokens[j], ';') && depth == 0 {
                    break;
                }
                j += 1;
            }
            out.push((name, tokens[start..j].to_vec()));
            i = if j < tokens.len() { j + 1 } else { j };
            continue;
        }
        i += 1;
    }
    out
}

fn lookup<'a>(bindings: &'a [(String, Vec<Tok>)], name: &str) -> Option<&'a [Tok]> {
    bindings
        .iter()
        .rev()
        .find(|(found, _)| found == name)
        .map(|(_, init)| init.as_slice())
}

fn parse_mode_groups(tokens: &[Tok]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        if ident(&tokens[i]) == Some("ModeToolbarGroup")
            && matches!(tokens.get(i + 1), Some(Tok::Punct('{')))
        {
            let mut j = i + 2;
            let mut depth = 0i32;
            let mut label = None;
            let mut items = None;
            while j < tokens.len() {
                match &tokens[j] {
                    Tok::Punct('{') => depth += 1,
                    Tok::Punct('}') if depth == 0 => {
                        j += 1;
                        break;
                    }
                    Tok::Punct('}') => depth -= 1,
                    Tok::Ident(word) if depth == 0 && word.as_str() == "label_key" => {
                        if matches!(tokens.get(j + 1), Some(Tok::Punct(':')))
                            && let Some(Tok::Str(value)) = tokens.get(j + 2)
                        {
                            label = Some(value.to_string());
                        }
                    }
                    Tok::Ident(word) if depth == 0 && word.as_str() == "items" => {
                        if matches!(tokens.get(j + 1), Some(Tok::Punct(':'))) {
                            if let Some(Tok::Ident(value)) = tokens.get(j + 2) {
                                items = Some(value.to_string());
                            }
                        } else if matches!(
                            tokens.get(j + 1),
                            Some(Tok::Punct(',')) | Some(Tok::Punct('}'))
                        ) {
                            items = Some("items".to_string());
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if let (Some(label_key), Some(items)) = (label, items) {
                out.push((label_key, items));
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn strings_in(tokens: &[Tok]) -> Vec<String> {
    tokens
        .iter()
        .filter_map(|tok| match tok {
            Tok::Str(text) => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

fn resolve_label_expr(expr: &[Tok], binds: &[(String, Vec<Tok>)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < expr.len() {
        match &expr[i] {
            Tok::Str(text) => {
                out.push(text.to_string());
                i += 1;
            }
            Tok::Ident(name) => {
                if let Some(Tok::Num(index)) = expr.get(i + 2)
                    && matches!(expr.get(i + 1), Some(Tok::Punct('[')))
                    && matches!(expr.get(i + 3), Some(Tok::Punct(']')))
                {
                    if let Some(init) = lookup(binds, name)
                        && let Ok(index) = index.parse::<usize>()
                    {
                        let keys = strings_in(init);
                        if let Some(key) = keys.get(index) {
                            out.push(key.to_string());
                        }
                    }
                    i += 4;
                    continue;
                }
                if let Some(init) = lookup(binds, name) {
                    out.extend(strings_in(init));
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

fn debug_format_id(expr: &[Tok]) -> Option<String> {
    let format = expr.iter().find_map(|tok| match tok {
        Tok::Str(text) => Some(text.to_string()),
        _ => None,
    })?;
    let mut variant = None;
    for i in 0..expr.len() {
        let Some(name) = ident(&expr[i]) else {
            continue;
        };
        if name != "PdfEditOp" && name != "PdfToolCluster" {
            continue;
        }
        if i + 3 < expr.len()
            && is_punct(&expr[i + 1], ':')
            && is_punct(&expr[i + 2], ':')
            && let Some(found) = ident(&expr[i + 3])
        {
            variant = Some(found.to_string());
        }
    }
    let variant = variant?;
    Some(format.replace("{:?}", variant.as_str()))
}

fn contains_ident(tokens: &[Tok], name: &str) -> bool {
    tokens.iter().any(|tok| ident(tok) == Some(name))
}

fn direct_controls(
    init: &[Tok],
    binds: &[(String, Vec<Tok>)],
    names: &[&str],
    mode: ToolbarMode,
) -> Vec<(String, Vec<String>)> {
    let mut controls = Vec::new();
    for call in find_calls(init, names) {
        match call.name.as_str() {
            "item" => {
                let id = as_string(&call.args[1])
                    .unwrap_or_else(|| panic!("{mode:?} item id"))
                    .to_string();
                let label = as_string(&call.args[2])
                    .unwrap_or_else(|| panic!("{mode:?} item label"))
                    .to_string();
                controls.push((id, vec![label]));
            }
            "button" if mode != ToolbarMode::Pdf => {
                let id = as_string(&call.args[1])
                    .unwrap_or_else(|| panic!("{mode:?} button id"))
                    .to_string();
                let labels = resolve_label_expr(&call.args[2], binds);
                controls.push((id, labels));
            }
            "plain" | "toggle" => {
                let id = as_string(&call.args[1])
                    .unwrap_or_else(|| panic!("{mode:?} {} id", call.name))
                    .to_string();
                let labels = resolve_label_expr(&call.args[3], binds);
                controls.push((id, labels));
            }
            "button" => {
                let id = as_string(&call.args[1])
                    .unwrap_or_else(|| panic!("{mode:?} pdf button id"))
                    .to_string();
                let label_expr = if contains_ident(&call.args[2], "Label") {
                    &call.args[2]
                } else {
                    &call.args[4]
                };
                let labels = resolve_label_expr(label_expr, binds);
                controls.push((id, labels));
            }
            "direct" => {
                let id = debug_format_id(&call.args[1]).expect("pdf edit control id");
                let labels = resolve_label_expr(&call.args[2], binds);
                controls.push((id, labels));
            }
            "pdf_cluster_chevron" => {
                let id = debug_format_id(&call.args[1]).expect("pdf cluster control id");
                controls.push((id, vec!["pdf.more_tools".to_string()]));
            }
            other => panic!("{mode:?} unexpected toolbar builder call {other}"),
        }
    }
    controls
}

fn builder_groups(mode: ToolbarMode, source: &str) -> Vec<BuilderGroup> {
    match mode {
        ToolbarMode::Markdown => Vec::new(),
        ToolbarMode::Base => {
            let body = fn_body(source, "base_toolbar_groups");
            let tokens = tokenize(&body);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, var)| {
                    let init =
                        lookup(&binds, &var).unwrap_or_else(|| panic!("base toolbar group {var}"));
                    let controls = direct_controls(init, &binds, &["item"], mode);
                    BuilderGroup {
                        label_key,
                        controls,
                    }
                })
                .collect()
        }
        ToolbarMode::Drawio => {
            let body = fn_body(source, "drawio_toolbar_groups");
            let tokens = tokenize(&body);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, var)| {
                    let init = lookup(&binds, &var)
                        .unwrap_or_else(|| panic!("drawio toolbar group {var}"));
                    let controls = direct_controls(init, &binds, &["button"], mode);
                    BuilderGroup {
                        label_key,
                        controls,
                    }
                })
                .collect()
        }
        ToolbarMode::Pdf => {
            let body = fn_body(source, "pdf_toolbar_groups");
            let tokens = tokenize(&body);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, var)| {
                    let init =
                        lookup(&binds, &var).unwrap_or_else(|| panic!("pdf toolbar group {var}"));
                    let controls = direct_controls(
                        init,
                        &binds,
                        &["plain", "toggle", "button", "direct", "pdf_cluster_chevron"],
                        mode,
                    );
                    BuilderGroup {
                        label_key,
                        controls,
                    }
                })
                .collect()
        }
        ToolbarMode::Mermaid => {
            let body = fn_body(source, "diagram_toolbar_groups");
            let split = body
                .find("let capabilities = state.parsed")
                .expect("mermaid branch");
            let branch = &body[split..];
            let tokens = tokenize(branch);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, _var)| {
                    let controls = direct_controls(&tokens, &binds, &["button"], mode);
                    BuilderGroup {
                        label_key,
                        controls,
                    }
                })
                .collect()
        }
        ToolbarMode::Excalidraw => {
            let body = fn_body(source, "diagram_toolbar_groups");
            let split = body
                .find("let capabilities = state.parsed")
                .expect("mermaid branch");
            let branch = &body[..split];
            let tokens = tokenize(branch);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, var)| {
                    let init = lookup(&binds, &var)
                        .unwrap_or_else(|| panic!("excalidraw toolbar group {var}"));
                    let controls = direct_controls(init, &binds, &["button"], mode);
                    BuilderGroup {
                        label_key,
                        controls,
                    }
                })
                .collect()
        }
    }
}

#[test]
fn req_cmd_2_mode_contract_controls_match_the_rendered_window_builders() {
    let source = window_source();
    let catalog = english_catalog();
    let has_key = |key: &str| catalog.messages.iter().any(|(id, _)| id == key);

    // Every rendered control comes from the builder functions; contract entries must match those
    // ids, labels and group order exactly, not just a couple of sampled ids.
    assert!(
        fn_body(&source, "pdf_cluster_chevron").contains("self.msg(\"pdf.more_tools\")"),
        "PDF cluster chevrons render the shared more-tools label"
    );
    for mode in ToolbarMode::ALL {
        let contract = mode_toolbar_groups(mode);
        let built = builder_groups(mode, &source);
        if mode == ToolbarMode::Markdown {
            assert!(contract.is_empty());
            assert!(built.is_empty());
            continue;
        }
        assert_eq!(built.len(), contract.len(), "{mode:?}: group count");
        for (index, (spec, built_group)) in contract.iter().zip(&built).enumerate() {
            assert_eq!(
                built_group.label_key, spec.label_key,
                "{mode:?}: group {index} label"
            );
            assert!(
                has_key(built_group.label_key.as_str()),
                "{mode:?}: group label"
            );
            let contract_ids: Vec<&str> = spec.controls.iter().map(|(id, _)| *id).collect();
            let built_ids: Vec<&str> = built_group
                .controls
                .iter()
                .map(|(id, _)| id.as_str())
                .collect();
            assert_eq!(
                built_ids, contract_ids,
                "{mode:?}: group {} controls in drawing order",
                spec.id
            );
            for ((control_id, label_key), (built_id, labels)) in
                spec.controls.iter().zip(&built_group.controls)
            {
                assert_eq!(*control_id, built_id.as_str(), "{mode:?}: {control_id}");
                assert!(
                    !labels.is_empty(),
                    "{mode:?} {built_id}: builder renders no label key"
                );
                assert!(
                    labels.iter().any(|key| key.as_str() == *label_key),
                    "{mode:?} {built_id}: contract label {label_key} is not rendered; builder uses {labels:?}"
                );
                assert!(
                    has_key(label_key),
                    "{mode:?} {built_id}: missing catalog label {label_key}"
                );
                for label in labels {
                    assert!(
                        has_key(label.as_str()),
                        "{mode:?} {built_id}: rendered label {label} is not in the catalog"
                    );
                }
            }
        }
    }

    // The two large mode rows are pinned in full order, so dropping either the contract entry or
    // the rendered button fails even if both sides are edited together.
    let expected_base = [
        "base-save",
        "base-mode",
        "base-search",
        "base-filter",
        "base-sort",
        "base-group",
        "base-summary",
        "base-view-type",
        "base-add-view",
        "base-row-height",
        "base-markers",
        "base-image-fit",
        "base-copy",
        "base-export",
        "base-new-note",
        "base-edit-cell",
        "base-toggle-checkbox",
        "base-kanban-next",
    ];
    let base_ids: Vec<&str> = mode_toolbar_groups(ToolbarMode::Base)
        .iter()
        .flat_map(|group| group.controls.iter().map(|(id, _)| *id))
        .collect();
    assert_eq!(base_ids, expected_base, "all 18 Base row-2 ids in order");
    let built_base = builder_groups(ToolbarMode::Base, &source);
    let built_base_ids: Vec<&str> = built_base
        .iter()
        .flat_map(|group| group.controls.iter().map(|(id, _)| id.as_str()))
        .collect();
    assert_eq!(
        built_base_ids, expected_base,
        "the Base builder renders all 18 row-2 ids in order"
    );

    let expected_drawio = [
        "drawio-export-svg",
        "drawio-export-png",
        "drawio-save",
        "drawio-add-shape",
        "drawio-add-edge",
        "drawio-delete",
        "drawio-group",
        "drawio-ungroup",
        "drawio-front",
        "drawio-back",
        "drawio-style",
        "drawio-zoom-out",
        "drawio-zoom-in",
        "drawio-zoom-fit",
        "drawio-page-add",
        "drawio-page-rename",
        "drawio-page-delete",
        "drawio-page-duplicate",
    ];
    let drawio_ids: Vec<&str> = mode_toolbar_groups(ToolbarMode::Drawio)
        .iter()
        .flat_map(|group| group.controls.iter().map(|(id, _)| *id))
        .collect();
    assert_eq!(
        drawio_ids, expected_drawio,
        "all draw.io row-2 ids including page duplicate, in order"
    );
    let built_drawio = builder_groups(ToolbarMode::Drawio, &source);
    let built_drawio_ids: Vec<&str> = built_drawio
        .iter()
        .flat_map(|group| group.controls.iter().map(|(id, _)| id.as_str()))
        .collect();
    assert_eq!(
        built_drawio_ids, expected_drawio,
        "the draw.io builder renders all row-2 ids including page duplicate, in order"
    );
}
