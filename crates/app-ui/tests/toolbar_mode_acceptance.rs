//! Acceptance tests for the fixed two-row, mode-aware formatting toolbar (owner, 2026-12-29;
//! one ordered flow wrapped across both rows, owner, 2026-12-30).
//! licence: AGPL-3.0-or-later (D102, D369).

use std::path::Path;

use regolith_markdown_app_ui::{
    FORMAT_BAR_BEFORE_HEIGHT, FORMAT_BAR_BEFORE_ROW_HEIGHT, FORMAT_BAR_BUTTON_SIZE, FORMAT_BAR_GAP,
    FORMAT_BAR_GROUP_GAP, FORMAT_BAR_HEIGHT, FORMAT_BAR_ICON_SIZE, FORMAT_BAR_LABEL_LINE,
    FORMAT_BAR_PADDING_Y, FORMAT_BAR_ROW_HEIGHT, FORMAT_BAR_SCALE, FORMAT_BUTTON_MIN, FORMAT_GAP,
    FORMAT_MARKDOWN_GROUPS, FORMAT_SEPARATOR, FORMAT_UNIVERSAL_GROUPS, ToolbarMode, ToolbarSection,
    drawio_button_width, drawio_toolbar_lines, english_catalog, format_buttons, format_flow,
    format_groups, format_mode_groups, format_universal_groups, mode_toolbar_groups, toolbar_lines,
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
    let flow = format_flow(&groups);
    let overflow_order = ["blocks", "insert", "lists", "table"];
    let position = |id: &str| overflow_order.iter().position(|candidate| *candidate == id);
    for unit in [0.9_f32, 1.0, 1.25, 1.5, 2.0] {
        for bar in [700.0_f32, 960.0, 1280.0, 1920.0, 2560.0, 3840.0] {
            let layout = toolbar_lines(&flow, bar, unit);
            assert_eq!(layout.lines.len(), 2, "{bar} at {unit}: always two rows");
            assert!(
                layout.moved.iter().all(|id| position(id).is_some()),
                "{bar} at {unit}: only whole per-mode groups overflow"
            );
            assert!(
                layout
                    .moved
                    .windows(2)
                    .all(|pair| position(pair[0]) < position(pair[1])),
                "{bar} at {unit}: overflow keeps the documented group order"
            );
            assert!(
                layout.lines[0].controls.abs_diff(layout.lines[1].controls) <= 1,
                "{bar} at {unit}: both rows carry balanced control counts"
            );
            let active: Vec<(usize, usize)> = flow
                .iter()
                .enumerate()
                .filter(|(_, group)| !layout.moved.contains(&group.id))
                .flat_map(|(index, group)| (0..group.controls).map(move |control| (index, control)))
                .collect();
            let mut shown = Vec::new();
            for line in &layout.lines {
                assert!(line.controls > 0, "{bar} at {unit}: both rows stay present");
                assert!(
                    line.button >= 1.0,
                    "{bar} at {unit}: every row gets a positive control width"
                );
                for segment in &line.segments {
                    let group = &flow[segment.group];
                    assert_eq!(segment.id, group.id);
                    assert_eq!(segment.section, group.section);
                    assert!(segment.start < segment.end && segment.end <= group.controls);
                    assert_eq!(segment.continuation, segment.start > 0);
                    assert!(
                        !segment.divider_before || segment.section == ToolbarSection::Mode,
                        "{bar} at {unit}: the universal/mode divider precedes a mode segment"
                    );
                    for control in segment.start..segment.end {
                        shown.push((segment.group, control));
                    }
                }
                assert!(line.button >= (FORMAT_BUTTON_MIN * unit).floor());
            }
            assert_eq!(
                shown, active,
                "{bar} at {unit}: every active control in flow order, with no drops or reordering"
            );
            let first_row = &layout.lines[0].segments;
            let second_row = &layout.lines[1].segments;
            if let (Some(left), Some(right)) = (first_row.last(), second_row.first())
                && left.id == right.id
            {
                assert!(
                    right.continuation && right.start == left.end,
                    "{bar} at {unit}: a group split across the rows repeats its label"
                );
            }
        }
    }
    // Pinned Markdown wrap at 1920x1080: universal history/text first, then two balanced rows
    // that split blocks at a control boundary and continue its label on the second row.
    let markdown = toolbar_lines(&flow, 1920.0, 1.0);
    assert!(markdown.moved.is_empty());
    assert_eq!(markdown.lines.len(), 2);
    assert_eq!(markdown.lines[0].controls, 31);
    assert_eq!(markdown.lines[1].controls, 31);
    let ids = |line: &regolith_markdown_app_ui::ToolbarRowLayout<'_>| -> Vec<String> {
        line.segments
            .iter()
            .map(|segment| segment.id.to_string())
            .collect()
    };
    assert_eq!(
        ids(&markdown.lines[0]),
        ["history", "text", "headings", "lists", "blocks"]
    );
    assert!(markdown.lines[0].segments[2].divider_before);
    let split = markdown.lines[0].segments.last().expect("blocks segment");
    assert_eq!((split.id, split.start, split.end), ("blocks", 0, 3));
    assert_eq!(ids(&markdown.lines[1]), ["blocks", "insert", "table"]);
    assert_eq!(
        (
            markdown.lines[1].segments[0].id,
            markdown.lines[1].segments[0].start,
            markdown.lines[1].segments[0].continuation
        ),
        ("blocks", 3, true)
    );
    // Every non-Markdown mode joins the same ordered flow after the universal groups.
    for mode in [
        ToolbarMode::Pdf,
        ToolbarMode::Mermaid,
        ToolbarMode::Excalidraw,
        ToolbarMode::Base,
        ToolbarMode::Drawio,
        ToolbarMode::Canvas,
    ] {
        let universal: Vec<(&'static str, usize)> = FORMAT_UNIVERSAL_GROUPS
            .iter()
            .map(|id| {
                let count = format_buttons().iter().filter(|b| b.group == *id).count();
                (*id, count)
            })
            .collect();
        let mode_counts: Vec<(&'static str, usize)> = mode_toolbar_groups(mode)
            .iter()
            .map(|group| (group.id, group.controls.len()))
            .collect();
        let mode_groups: Vec<(&'static str, usize)> =
            universal.into_iter().chain(mode_counts).collect();
        let mode_flow = format_flow(&mode_groups);
        for (bar, unit) in [(700.0, 1.0), (1280.0, 1.25), (1920.0, 1.0), (2560.0, 1.0)] {
            let layout = toolbar_lines(&mode_flow, bar, unit);
            assert_eq!(layout.lines.len(), 2, "{mode:?} at {bar}: always two rows");
            let shown: Vec<&str> = layout
                .lines
                .iter()
                .flat_map(|line| line.segments.iter().map(|segment| segment.id))
                .collect();
            let active: Vec<&str> = mode_flow
                .iter()
                .map(|group| group.id)
                .filter(|id| !layout.moved.contains(id))
                .collect();
            for id in active {
                assert!(
                    shown.contains(&id),
                    "{mode:?} at {bar}: active group {id} is not drawn"
                );
            }
        }
    }
    // The rows distribute the available width: a wider window gives every control a wider box.
    let narrow = toolbar_lines(&flow, 1600.0, 1.0);
    let wide = toolbar_lines(&flow, 2400.0, 1.0);
    assert!(narrow.moved.is_empty() && wide.moved.is_empty());
    assert!(wide.lines[0].button > narrow.lines[0].button);
    assert!(wide.lines[1].button > narrow.lines[1].button);
    assert!(wide.lines[0].button >= FORMAT_BAR_BUTTON_SIZE);
    assert!(wide.lines[1].button >= FORMAT_BAR_BUTTON_SIZE);
    // Narrow enough and all four movable per-mode overflow groups leave, in order; the
    // universal history/text controls stay on the two rows, as does Headings, which is not in
    // the documented overflow candidates.
    let narrow = toolbar_lines(&flow, 300.0, 1.0);
    assert_eq!(narrow.moved, ["blocks", "insert", "lists", "table"]);
    assert_eq!(narrow.lines.len(), 2);
    let mut kept: Vec<&str> = narrow
        .lines
        .iter()
        .flat_map(|line| line.segments.iter().map(|segment| segment.id))
        .collect();
    kept.dedup();
    assert_eq!(kept, ["history", "text", "headings"]);
    const { assert!(FORMAT_BUTTON_MIN >= 20.0) };
}

#[test]
fn req_cmd_2_row_one_is_fixed_and_row_two_changes_with_the_mode() {
    assert_eq!(format_universal_groups(), &["history", "text"][..]);
    assert_eq!(
        format_mode_groups(ToolbarMode::Markdown),
        FORMAT_MARKDOWN_GROUPS.to_vec()
    );
    let markdown_flow = format_flow(&toolbar());
    assert_eq!(
        markdown_flow
            .iter()
            .filter(|group| group.section == ToolbarSection::Universal)
            .map(|group| group.id)
            .collect::<Vec<_>>(),
        format_universal_groups()
    );
    assert!(
        markdown_flow
            .iter()
            .position(|group| group.section == ToolbarSection::Mode)
            > markdown_flow
                .iter()
                .rposition(|group| group.section == ToolbarSection::Universal)
    );
    let catalog = english_catalog();
    let has_key = |key: &str| catalog.messages.iter().any(|(id, _)| id == key);

    // Every universal control is present in the shared list, and every mode can explain a
    // disabled basic command with a catalog string.
    let universal: Vec<&str> = format_buttons()
        .iter()
        .filter(|b| FORMAT_UNIVERSAL_GROUPS.contains(&b.group))
        .map(|b| b.id)
        .collect();
    for &id in &universal {
        assert!(has_key(
            ToolbarMode::Pdf
                .universal_unavailable_reason(id)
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
        ToolbarMode::Canvas,
    ] {
        assert!(mode.routes_undo_redo());
        assert!(mode.universal_unavailable_reason("format.undo").is_none());
        assert!(mode.universal_unavailable_reason("format.redo").is_none());
        assert_eq!(
            mode.universal_unavailable_reason("format.bold"),
            Some("format.unavailable.mode")
        );
    }
    assert!(!ToolbarMode::Pdf.routes_undo_redo());
    assert_eq!(
        ToolbarMode::Pdf.universal_unavailable_reason("format.undo"),
        Some("format.unavailable.no_history")
    );

    // The per-mode section switches to each mode's own group set; labels and static controls
    // have catalog keys.
    for mode in [
        ToolbarMode::Pdf,
        ToolbarMode::Mermaid,
        ToolbarMode::Excalidraw,
        ToolbarMode::Base,
        ToolbarMode::Drawio,
        ToolbarMode::Canvas,
    ] {
        let groups = mode_toolbar_groups(mode);
        assert!(
            !groups.is_empty(),
            "{mode:?} has mode-specific toolbar groups"
        );
        assert_eq!(
            format_mode_groups(mode),
            groups.iter().map(|g| g.id).collect::<Vec<_>>()
        );
        for group in groups {
            assert!(has_key(group.label_key), "{mode:?} group {}", group.id);
            assert!(!group.controls.is_empty(), "{mode:?} group {}", group.id);
            for &(control, label_key) in group.controls {
                assert!(has_key(label_key), "{mode:?} control {control}");
            }
        }
        let mode_groups = format_mode_groups(mode);
        assert!(
            mode_groups
                .iter()
                .all(|id| !FORMAT_MARKDOWN_GROUPS.contains(id)),
            "{mode:?} replaces the Markdown groups"
        );
        let mode_flow = format_flow(
            &format_groups()
                .iter()
                .map(|group| (group.id, 1))
                .chain(groups.iter().map(|group| (group.id, 1)))
                .collect::<Vec<_>>(),
        );
        assert!(
            mode_flow
                .iter()
                .take(FORMAT_UNIVERSAL_GROUPS.len())
                .all(|group| group.section == ToolbarSection::Universal),
            "{mode:?}: universal groups stay first"
        );
        assert!(
            mode_flow
                .iter()
                .skip(FORMAT_UNIVERSAL_GROUPS.len())
                .all(|group| group.section == ToolbarSection::Mode),
            "{mode:?}: mode groups follow the divider"
        );
    }
    // No duplicate undo/redo controls remain in Base, draw.io or Canvas mode groups: the
    // universal section routes to them.
    for mode in [ToolbarMode::Base, ToolbarMode::Drawio, ToolbarMode::Canvas] {
        for group in mode_toolbar_groups(mode) {
            for &(control, _) in group.controls {
                assert!(
                    !control.ends_with("-undo") && !control.ends_with("-redo"),
                    "{mode:?} mode group duplicates undo/redo: {control}"
                );
            }
        }
    }
    // The old per-pane toolbars are gone from the panes; their controls live in the shared flow.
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
        "canvas_toolbar_groups",
        "toolbar_lines",
    ] {
        assert!(source.contains(moved), "missing flow builder {moved}");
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
        "canvas-add",
        "canvas-add-file",
        "canvas-add-link",
        "canvas-add-group",
        "canvas-link",
        "canvas-delete",
        "canvas-set-node-colour",
        "canvas-bring-front",
        "canvas-send-back",
        "canvas-group-background",
        "canvas-zoom-out",
        "canvas-zoom-in",
        "canvas-zoom-fit",
        "canvas-export-png",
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
        ToolbarMode::Canvas => {
            let body = fn_body(source, "canvas_toolbar_groups");
            let tokens = tokenize(&body);
            let binds = bindings(&tokens);
            parse_mode_groups(&tokens)
                .into_iter()
                .map(|(label_key, var)| {
                    let init = lookup(&binds, &var)
                        .unwrap_or_else(|| panic!("canvas toolbar group {var}"));
                    let controls = direct_controls(init, &binds, &["item"], mode);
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

/// The draw.io toolbar is compact and two rows at 1920x1080: each label button keeps its
/// label-sized width, the two rows are balanced by those widths instead of being stretched to fill
/// the window, every control appears once in flow order, and page tabs are no longer inline in
/// the shared toolbar (they live in the pane's page strip).
#[test]
fn req_cmd_2_drawio_toolbar_uses_compact_two_row_layout() {
    let catalog = english_catalog();
    let label = |key: &str| {
        catalog
            .messages
            .iter()
            .find(|(id, _)| id == key)
            .map(|(_, text)| text.as_str())
            .unwrap_or_else(|| panic!("catalog has {key}"))
    };
    let drawio = mode_toolbar_groups(ToolbarMode::Drawio);
    assert_eq!(
        drawio.iter().map(|group| group.id).collect::<Vec<_>>(),
        ["drawio.file", "drawio.edit", "drawio.view", "drawio.pages"],
        "draw.io groups are static; page tabs live in the pane strip"
    );
    assert!(drawio.iter().all(|group| !group.controls.is_empty()));
    let groups: Vec<(&'static str, usize)> = format_groups()
        .iter()
        .filter(|group| FORMAT_UNIVERSAL_GROUPS.contains(&group.id))
        .map(|group| {
            (
                group.id,
                format_buttons()
                    .iter()
                    .filter(|button| button.group == group.id)
                    .count(),
            )
        })
        .chain(
            drawio
                .iter()
                .map(|group| (group.label_key, group.controls.len())),
        )
        .collect();
    let flow = format_flow(&groups);
    let mut widths = Vec::new();
    for group in &flow {
        if group.section == ToolbarSection::Universal {
            widths.extend(std::iter::repeat_n(FORMAT_BAR_BUTTON_SIZE, group.controls));
        } else {
            let spec = drawio
                .iter()
                .find(|spec| spec.label_key == group.id)
                .expect("draw.io group in contract");
            for &(_, label_key) in spec.controls {
                widths.push(drawio_button_width(label(label_key)));
            }
        }
    }
    assert_eq!(widths.len(), flow.iter().map(|g| g.controls).sum::<usize>());
    assert!(drawio_button_width("Save") < drawio_button_width("Bring to front"));
    assert!(drawio_button_width("Bring to front") <= 141.0);
    assert!(drawio_button_width("Save") <= 55.0);
    for unit in [0.9_f32, 1.0, 1.25, 1.5] {
        let bar = 1900.0 * unit;
        let scaled: Vec<f32> = widths.iter().map(|w| w * unit).collect();
        let layout = drawio_toolbar_lines(&flow, &scaled, bar, unit);
        assert_eq!(layout.lines.len(), 2, "unit {unit}: two compact rows");
        assert!(layout.moved.is_empty());
        let mut shown = Vec::new();
        let mut total_widths = Vec::new();
        for line in &layout.lines {
            assert!(line.controls > 0);
            let mut row_width = 0.0;
            let mut cursor = 0usize;
            for segment in &line.segments {
                // Position of this segment's group in the flow's flattened control order.
                let group_start: usize = flow.iter().take(segment.group).map(|g| g.controls).sum();
                let start = group_start + segment.start;
                let end = group_start + segment.end;
                let segment_width: f32 = widths[start..end].iter().map(|w| w * unit).sum();
                row_width += segment_width;
                let count = segment.end - segment.start;
                row_width += count.saturating_sub(1) as f32 * FORMAT_GAP * unit;
                for control in segment.start..segment.end {
                    shown.push((segment.group, control));
                }
                cursor += count;
            }
            assert_eq!(cursor, line.controls);
            let separators = line.segments.len().saturating_sub(1)
                + usize::from(
                    line.segments
                        .first()
                        .is_some_and(|segment| segment.divider_before),
                );
            row_width += separators as f32 * FORMAT_SEPARATOR * unit;
            assert!(
                row_width <= bar,
                "unit {unit}: row is {row_width} px, wider than the {bar} px bar"
            );
            assert!(
                row_width <= bar * 0.75,
                "unit {unit}: row is {row_width} px, not compact against {bar} px"
            );
            total_widths.push(row_width);
        }
        assert!(
            (total_widths[0] - total_widths[1]).abs() <= 220.0 * unit,
            "unit {unit}: rows balanced by width, got {total_widths:?}"
        );
        let active: Vec<(usize, usize)> = flow
            .iter()
            .enumerate()
            .flat_map(|(index, group)| (0..group.controls).map(move |control| (index, control)))
            .collect();
        assert_eq!(
            shown, active,
            "unit {unit}: every control once in flow order"
        );
        // Edit is split at the balanced boundary, repeating its label on the second row.
        assert_eq!(
            layout.lines[0].segments.last().map(|s| s.id),
            Some("toolbar.group.edit")
        );
        assert_eq!(
            layout.lines[1].segments.first().map(|s| s.id),
            Some("toolbar.group.edit")
        );
        assert!(layout.lines[1].segments[0].continuation);
    }
    // The shared untouched layout still gives Markdown the equal-slot fill at 1920.
    let markdown = format_flow(&toolbar());
    let markdown_layout = toolbar_lines(&markdown, 1920.0, 1.0);
    assert!(markdown_layout.lines[0].button > FORMAT_BAR_BUTTON_SIZE);
}
