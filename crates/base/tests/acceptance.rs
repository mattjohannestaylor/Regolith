//! Acceptance tests for `regolith-markdown-base` (Slice 0 and Slice 1 of the `.base` ticket).

use regolith_markdown_base::*;
use regolith_markdown_syntax::PropertyValue;

fn prop_text(s: &str) -> PropertyValue {
    PropertyValue::Text(s.to_string())
}

fn note(path: &str, props: Vec<(&str, PropertyValue)>, tags: &[&str]) -> FileRecord {
    let mut rec = FileRecord::new(path, FileCategory::Note);
    rec.size = 100;
    rec.mtime_ns = 1_700_000_000_000_000_000;
    rec.properties = props.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    rec.tags = tags.iter().map(|t| t.to_string()).collect();
    rec
}

fn memory(files: Vec<FileRecord>) -> MemoryData {
    let mut data = MemoryData::new(7, files);
    data.compute_backlinks();
    data
}

fn ctx() -> EvalContext {
    EvalContext::default()
}

fn ctx_with(this_path: Option<&str>) -> EvalContext {
    EvalContext {
        this_path: this_path.map(str::to_string),
        ..EvalContext::default()
    }
}

fn empty_source() -> &'static str {
    "views:\n  - type: table\n    name: View\n    order: [file.name]\n"
}

fn eval_on(
    source: &str,
    row: Option<&str>,
    expr: &str,
    data: &MemoryData,
    context: &EvalContext,
) -> Result<Value, EvalError> {
    let doc = parse_base_doc(source);
    let compiled = compile_doc(&doc, source);
    let snapshot = data.snapshot();
    eval_expression(expr, &doc, &compiled, &snapshot, context, row)
}

fn eval_value(expr: &str) -> Result<Value, EvalError> {
    let data = MemoryData::default();
    let context = EvalContext::default();
    eval_on(empty_source(), Some("x.md"), expr, &data, &context)
}

fn num(v: Value) -> f64 {
    match v {
        Value::Number(n) => n,
        other => panic!("expected number, got {:?}", other),
    }
}

fn bool_value(v: Value) -> bool {
    match v {
        Value::Bool(b) => b,
        other => panic!("expected bool, got {:?}", other),
    }
}

fn str_value(v: Value) -> String {
    match v {
        Value::String(s) => s,
        other => panic!("expected string, got {:?}", other),
    }
}

fn row_for<'a>(result: &'a BaseResult, path: &str) -> &'a ResultRow {
    result
        .rows
        .iter()
        .find(|r| r.path == path)
        .unwrap_or_else(|| {
            panic!(
                "row {path} not found in {:?}",
                result.rows.iter().map(|r| &r.path).collect::<Vec<_>>()
            )
        })
}

fn cell_for<'a>(result: &'a BaseResult, path: &str, property: &str) -> &'a Cell {
    row_for(result, path)
        .value(property)
        .unwrap_or_else(|| panic!("property {property} not evaluated for {path}"))
}

// ---- Slice 0 ------------------------------------------------------------------------------------

#[test]
fn req_base_1_parse_yaml_spans_and_preserve_source() {
    let src = "\u{feff}# header comment\r\nfilters: 'price > 1' # trailing\r\nformulas:\r\n  total: \"price * 2\"\r\nviews:\r\n  - type: table\r\n    name: View\r\n    order: [file.name, note.price]\r\n";
    let root = parse_yaml(src).expect("parse");
    let filters = root.get("filters").expect("filters");
    assert_eq!(filters.as_str(), Some("price > 1"));
    assert_eq!(&src[filters.span.range()], "'price > 1'");
    let formulas = root.get("formulas").expect("formulas");
    let total = formulas.get("total").expect("total");
    assert_eq!(total.as_str(), Some("price * 2"));
    assert_eq!(&src[total.span.range()], "\"price * 2\"");
    let views = root.get("views").expect("views");
    let view = &views.as_seq().expect("seq")[0];
    assert_eq!(view.get("type").and_then(YamlNode::as_str), Some("table"));
    assert_eq!(view.get("name").and_then(YamlNode::as_str), Some("View"));
    let order = view.get("order").expect("order");
    assert_eq!(order.as_seq().expect("seq").len(), 2);
    assert_eq!(&src[order.span.range()], "[file.name, note.price]");
    assert_eq!(filters.span.start, src.find("'price").expect("offset"));

    let doc = parse_base_doc(src);
    assert!(doc.bom, "UTF-8 BOM is tolerated and recorded");
    assert!(!doc.fatal);
    assert_eq!(doc.views.len(), 1);
    assert_eq!(doc.views[0].name, "View");
    assert_eq!(doc.views[0].order, vec!["file.name", "note.price"]);
}

#[test]
fn req_base_2_reject_malformed_yaml_with_line_and_column() {
    let err = parse_yaml("a: 1\na: 2\n").expect_err("duplicate key");
    assert!(err.message.contains("duplicate"));
    assert_eq!((err.line, err.col), (2, 1));

    let err = parse_yaml("a:\n\t- b\n").expect_err("tab indentation");
    assert!(err.message.contains("tab"));
    assert_eq!(err.line, 2);

    let err = parse_yaml("a: !tag value\n").expect_err("explicit tag");
    assert!(err.message.contains("tag"));
    assert_eq!(err.line, 1);

    let err = parse_yaml("a: &x 1\n<<: *x\n").expect_err("merge key");
    assert!(err.message.contains("merge"));
    assert_eq!(err.line, 2);

    let err = parse_yaml("a: [1, 2\n").expect_err("unterminated flow");
    assert!(err.line >= 1 && err.col >= 1);

    let doc = parse_base_doc("views:\n  - name: broken\n    order: [unclosed\n");
    assert!(doc.fatal);
    let diag = doc.diagnostics.first().expect("diagnostic");
    assert!(diag.line >= 1 && diag.col >= 1);
    assert!(diag.message.len() > 3);
}

#[test]
fn req_base_3_enforce_yaml_limits_and_alias_budget() {
    let huge = format!("a: {}", "x".repeat(YAML_MAX_BYTES));
    let err = parse_yaml(&huge).expect_err("too large");
    assert!(err.message.contains("larger"));

    let deep = format!(
        "a: {}1{}",
        "[".repeat(YAML_MAX_DEPTH + 5),
        "]".repeat(YAML_MAX_DEPTH + 5)
    );
    let err = parse_yaml(&deep).expect_err("too deep");
    assert!(err.message.contains("deeper"), "{}", err.message);

    let mut bomb = String::from("base: &a [1, 2, 3]\n");
    for i in 0..(YAML_MAX_ALIASES + 5) {
        bomb.push_str(&format!("k{i}: *a\n"));
    }
    let err = parse_yaml(&bomb).expect_err("alias budget");
    assert!(
        err.message.contains("alias") || err.message.contains("expanded"),
        "{}",
        err.message
    );

    let long_line = format!("a: {}", "y".repeat(YAML_MAX_LINE_BYTES + 1));
    let err = parse_yaml(&long_line).expect_err("long line");
    assert!(err.message.contains("longer"));

    // Malformed arbitrary UTF-8-ish text never panics.
    for text in [
        "\u{0}",
        "a: \u{1}",
        ":",
        "- - -",
        "{",
        "[",
        "a: |\n  x",
        "\u{feff}",
    ] {
        let _ = parse_yaml(text);
    }
}

#[test]
fn req_base_4_parse_expr_precedence_and_literals() {
    assert_eq!(num(eval_value("1 + 2 * 3").expect("eval")), 7.0);
    assert_eq!(num(eval_value("(1 + 2) * 3").expect("eval")), 9.0);
    assert_eq!(num(eval_value("10 - 2 - 3").expect("eval")), 5.0);
    assert_eq!(num(eval_value("2 * 3 + 4 * 5").expect("eval")), 26.0);
    assert_eq!(num(eval_value("-2 * 3").expect("eval")), -6.0);
    assert!(bool_value(
        eval_value("1 + 2 == 3 && !(false || false)").expect("eval")
    ));
    assert_eq!(str_value(eval_value("'x' + 1").expect("eval")), "x1");
    assert_eq!(
        str_value(eval_value("[1, 'a', true][1]").expect("eval")),
        "a"
    );
    assert_eq!(num(eval_value("{a: 1, b: 2}.b").expect("eval")), 2.0);
    assert!(bool_value(eval_value("2 < 3 && 3 >= 3").expect("eval")));
    assert!(bool_value(eval_value("null == null").expect("eval")));
    assert_eq!(
        eval_value("1 +")
            .expect_err("parse error")
            .to_string()
            .lines()
            .count(),
        1
    );
}

#[test]
fn req_base_5_parse_regex_and_multiline_strings() {
    let root = parse_yaml("a: |\n  first\n  second\nb: >-\n  one\n  two\nc: \"multi\\nline\"\n")
        .expect("parse");
    assert_eq!(
        root.get("a").and_then(YamlNode::as_str),
        Some("first\nsecond\n")
    );
    assert_eq!(root.get("b").and_then(YamlNode::as_str), Some("one two"));
    assert_eq!(
        root.get("c").and_then(YamlNode::as_str),
        Some("multi\nline")
    );

    assert!(bool_value(
        eval_value("/a\\/b/gi.matches(\"A/B\")").expect("regex")
    ));
    assert_eq!(
        num(eval_value("\"a\\nb\".length").expect("escaped newline")),
        3.0
    );
    assert!(bool_value(
        eval_value("/\\d+/.matches(\"abc123\")").expect("regex digits")
    ));
    let err = eval_value("/(unterminated/.matches(\"x\")").expect_err("bad regex");
    assert!(!err.short(0).is_empty());
}

#[test]
fn req_base_6_patch_edits_only_target_span_and_preserve_comments() {
    let source = "# top comment\r\nfilters: 'price > 1'\r\nformulas:\r\n  total: 'price * 2' # keep me\r\nunknown_plugin:\r\n  keep: true\r\nviews:\r\n  - type: table\r\n    name: View\r\n    rowHeight: medium\r\n    unknownViewKey: keep\r\n    order:\r\n      - note.name\r\n      - note.price\r\n";
    let changed = apply_edit(
        source,
        &EditAction::SetFormula {
            name: "total".to_string(),
            expr: Some("price * 3".to_string()),
        },
    )
    .expect("edit formula");
    assert!(changed.source.contains("# top comment\r\n"));
    assert!(
        changed
            .source
            .contains("  total: 'price * 3' # keep me\r\n")
    );
    assert!(
        changed
            .source
            .contains("unknown_plugin:\r\n  keep: true\r\n")
    );
    assert!(changed.source.contains("unknownViewKey: keep\r\n"));
    assert_eq!(changed.patches.len(), 1);
    let patched = parse_base_doc(&changed.source);
    assert!(!patched.fatal);
    assert_eq!(
        patched.formula("total").map(|f| f.expr.as_str()),
        Some("price * 3")
    );

    let taller = apply_edit(
        &changed.source,
        &EditAction::SetViewOption {
            view: 0,
            key: "rowHeight".to_string(),
            value: Some(EditScalar::String("tall".to_string())),
        },
    )
    .expect("set row height");
    assert!(taller.source.contains("rowHeight: tall\r\n"));
    assert!(taller.source.contains("# top comment\r\n"));

    let named = apply_edit(
        &taller.source,
        &EditAction::SetDisplayName {
            property: "price".to_string(),
            display_name: Some("Unit Price".to_string()),
        },
    )
    .expect("display name");
    let doc = parse_base_doc(&named.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.properties.len(), 1);
    assert_eq!(doc.properties[0].id, "note.price");
    assert_eq!(
        doc.properties[0].display_name.as_deref(),
        Some("Unit Price")
    );
    assert!(named.source.contains("unknownViewKey: keep\r\n"));

    let ordered = apply_edit(
        &named.source,
        &EditAction::SetViewOrder {
            view: 0,
            order: vec!["file.name".to_string(), "note.price".to_string()],
        },
    )
    .expect("set order");
    let doc = parse_base_doc(&ordered.source);
    assert_eq!(doc.views[0].order, vec!["file.name", "note.price"]);
    assert!(ordered.source.contains("# top comment\r\n"));

    let added = apply_edit(
        &ordered.source,
        &EditAction::AddView {
            view_type: "cards".to_string(),
            name: "Cards".to_string(),
            order: Some(vec!["file.name".to_string()]),
            at: None,
        },
    )
    .expect("add view");
    let doc = parse_base_doc(&added.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.views.len(), 2);
    assert_eq!(doc.views[1].view_type, ViewType::Cards);
    assert_eq!(doc.views[1].name, "Cards");

    let removed = apply_edit(
        &added.source,
        &EditAction::SetFormula {
            name: "total".to_string(),
            expr: None,
        },
    )
    .expect("remove formula");
    assert!(!removed.source.contains("total:"));
    assert!(removed.source.contains("# top comment\r\n"));
    // Applying a stale document is refused.
    assert!(
        plan_edit_with_doc(
            &added.source,
            &parse_base_doc(&removed.source),
            &EditAction::SetFormula {
                name: "total".to_string(),
                expr: Some("1".to_string())
            }
        )
        .is_err()
    );
}

#[test]
fn req_base_7_unknown_keys_survive_round_trip() {
    let source = "pluginTop:\n  a: 1\nproperties:\n  note.price:\n    displayName: Price\n    pluginExtra: keep\nviews:\n  - type: table\n    name: View\n    customLayout: {x: 1}\n    order: [file.name]\n";
    let doc = parse_base_doc(source);
    assert!(!doc.fatal);
    assert_eq!(doc.unknown_top.len(), 1);
    assert_eq!(doc.unknown_top[0].key, "pluginTop");
    assert_eq!(doc.properties[0].extra_keys, vec!["pluginExtra"]);
    assert!(doc.views[0].has_key("customLayout"));
    let edited = apply_edit(
        source,
        &EditAction::SetViewLimit {
            view: 0,
            limit: Some(5),
        },
    )
    .expect("limit");
    assert!(edited.source.contains("pluginTop:\n  a: 1\n"));
    assert!(edited.source.contains("pluginExtra: keep\n"));
    assert!(edited.source.contains("customLayout: {x: 1}\n"));
    let doc2 = parse_base_doc(&edited.source);
    assert_eq!(doc2.views[0].limit, Some(5));
    assert_eq!(doc2.unknown_top[0].key, "pluginTop");
}

// ---- Slice 1 ------------------------------------------------------------------------------------

#[test]
fn req_base_10_filters_global_and_view_are_anded() {
    let data = memory(vec![
        note(
            "a.md",
            vec![
                ("status", prop_text("open")),
                ("priority", PropertyValue::Number(2.0)),
            ],
            &[],
        ),
        note(
            "b.md",
            vec![
                ("status", prop_text("open")),
                ("priority", PropertyValue::Number(1.0)),
            ],
            &[],
        ),
        note(
            "c.md",
            vec![
                ("status", prop_text("done")),
                ("priority", PropertyValue::Number(3.0)),
            ],
            &[],
        ),
    ]);
    let source = "filters: 'status == \"open\"'\nviews:\n  - type: table\n    name: Open\n    filters: 'priority >= 2'\n    order: [file.name]\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    assert!(!result.fatal);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].path, "a.md");
    assert_eq!(result.total_matched, 1);
}

#[test]
fn req_base_11_not_group_is_none_of_conditions() {
    let data = memory(vec![
        note(
            "both_false.md",
            vec![
                ("a", PropertyValue::Checkbox(false)),
                ("b", PropertyValue::Checkbox(false)),
            ],
            &[],
        ),
        note(
            "a_true.md",
            vec![
                ("a", PropertyValue::Checkbox(true)),
                ("b", PropertyValue::Checkbox(false)),
            ],
            &[],
        ),
        note(
            "both_true.md",
            vec![
                ("a", PropertyValue::Checkbox(true)),
                ("b", PropertyValue::Checkbox(true)),
            ],
            &[],
        ),
    ]);
    let source = "filters:\n  not:\n    - 'a'\n    - 'b'\nviews:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    let paths: Vec<&str> = result.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["both_false.md"],
        "not:[A,B] is !(A || B), not !(A && B)"
    );

    let and_empty =
        "filters:\n  and: []\nviews:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let result = evaluate_source(and_empty, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 3, "empty and is true");
    let or_empty =
        "filters:\n  or: []\nviews:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let result = evaluate_source(or_empty, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 0, "empty or is false");
    let not_empty =
        "filters:\n  not: []\nviews:\n  - type: table\n    name: View\n    order: [file.name]\n";
    let result = evaluate_source(not_empty, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 3, "empty not is true");
}

#[test]
fn req_base_12_note_file_formula_and_this_properties() {
    let mut item = note(
        "notes/Item.md",
        vec![
            ("price", PropertyValue::Number(10.0)),
            ("total pages", PropertyValue::Number(42.0)),
        ],
        &[],
    );
    item.links.push(LinkTarget {
        target_text: "Other".to_string(),
        resolved: Some("notes/Other.md".to_string()),
        embed: false,
        fragment: None,
        display: None,
    });
    let mut other = note("notes/Other.md", vec![], &[]);
    other.mtime_ns = 2_000_000_000_000_000_000;
    let context_note = note("Context.md", vec![("title", prop_text("Ctx"))], &[]);
    let data = memory(vec![item, other, context_note]);
    let source = "formulas:\n  double: 'price * 2'\n  via_note: 'note.price + 1'\n  pages: 'note[\"total pages\"]'\n  label: 'file.name + \"!\"'\nviews:\n  - type: table\n    name: View\n    order: [price, note.price, formula.double, formula.via_note, formula.pages, formula.label, file.folder]\n  - type: table\n    name: This\n    order: [this.file.name, this.title, file.name]\n";
    let options = EvaluateOptions {
        view: Some("View".to_string()),
        search: None,
    };
    let result = evaluate_source(source, &data, &options, &ctx_with(Some("Context.md")));
    assert_eq!(result.rows.len(), 3);
    let item_result = &result;
    assert_eq!(
        num(cell_for(item_result, "notes/Item.md", "price")
            .value
            .clone()),
        10.0
    );
    assert_eq!(
        num(cell_for(item_result, "notes/Item.md", "note.price")
            .value
            .clone()),
        10.0
    );
    assert_eq!(
        num(cell_for(item_result, "notes/Item.md", "formula.double")
            .value
            .clone()),
        20.0
    );
    assert_eq!(
        num(cell_for(item_result, "notes/Item.md", "formula.via_note")
            .value
            .clone()),
        11.0
    );
    assert_eq!(
        num(cell_for(item_result, "notes/Item.md", "formula.pages")
            .value
            .clone()),
        42.0
    );
    assert_eq!(
        str_value(
            cell_for(item_result, "notes/Item.md", "formula.label")
                .value
                .clone()
        ),
        "Item.md!"
    );
    assert_eq!(
        str_value(
            cell_for(item_result, "notes/Item.md", "file.folder")
                .value
                .clone()
        ),
        "notes"
    );

    let this_options = EvaluateOptions {
        view: Some("This".to_string()),
        search: None,
    };
    let result = evaluate_source(source, &data, &this_options, &ctx_with(Some("Context.md")));
    for row in &result.rows {
        assert_eq!(
            str_value(cell_for(&result, &row.path, "this.file.name").value.clone()),
            "Context.md"
        );
        assert_eq!(
            str_value(cell_for(&result, &row.path, "this.title").value.clone()),
            "Ctx"
        );
    }
}

#[test]
fn req_base_13_file_properties_tags_links_embeds_backlinks() {
    let mut a = note(
        "notes/A.md",
        vec![("price", PropertyValue::Number(5.0))],
        &["project/alpha"],
    );
    a.created_ns = None;
    a.mtime_ns = 1_700_000_000_000_000_000;
    a.links.push(LinkTarget {
        target_text: "B".to_string(),
        resolved: Some("notes/B.md".to_string()),
        embed: false,
        fragment: None,
        display: None,
    });
    a.embeds.push(LinkTarget {
        target_text: "img.png".to_string(),
        resolved: Some("img.png".to_string()),
        embed: true,
        fragment: None,
        display: None,
    });
    let mut b = note("notes/B.md", vec![], &[]);
    b.links.push(LinkTarget {
        target_text: "A".to_string(),
        resolved: Some("notes/A.md".to_string()),
        embed: false,
        fragment: None,
        display: None,
    });
    let img = FileRecord::new("img.png", FileCategory::Image);
    let data = memory(vec![a, b, img]);

    let source = "formulas:\n  has_project: 'file.hasTag(\"project\")'\n  has_alpha: 'file.hasTag(\"project/alpha\")'\n  tags_len: 'file.tags.length'\n  links_len: 'file.links.length'\n  embeds_len: 'file.embeds.length'\n  backlinks_len: 'file.backlinks.length'\n  in_notes: 'file.inFolder(\"notes\")'\n  has_link_b: 'file.hasLink(\"B.md\")'\n  has_prop: 'file.hasProperty(\"price\")'\n  prop_price: 'file.properties.price'\n  self_name: 'file.file.name'\n  as_link: 'file.asLink().asFile().name'\n  ctime_year: 'file.ctime.year'\n  link_links_to: 'file.links[0].linksTo(file(\"notes/A.md\"))'\n  backlink_name: 'file(\"notes/B.md\").backlinks[0].asFile().name'\n  ext: 'file.ext'\nviews:\n  - type: table\n    name: View\n    order: [file.name, formula.has_project, formula.has_alpha, formula.tags_len, formula.links_len, formula.embeds_len, formula.backlinks_len, formula.in_notes, formula.has_link_b, formula.has_prop, formula.prop_price, formula.self_name, formula.as_link, formula.ctime_year, formula.link_links_to, formula.backlink_name, formula.ext]\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 3);

    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.has_project")
            .value
            .clone()
    ));
    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.has_alpha")
            .value
            .clone()
    ));
    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.has_link_b")
            .value
            .clone()
    ));
    assert!(!bool_value(
        cell_for(&result, "notes/B.md", "formula.has_project")
            .value
            .clone()
    ));
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.tags_len")
            .value
            .clone()),
        1.0
    );
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.links_len")
            .value
            .clone()),
        1.0
    );
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.embeds_len")
            .value
            .clone()),
        1.0
    );
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.backlinks_len")
            .value
            .clone()),
        1.0
    );
    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.in_notes")
            .value
            .clone()
    ));
    assert!(!bool_value(
        cell_for(&result, "img.png", "formula.in_notes")
            .value
            .clone()
    ));
    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.has_prop")
            .value
            .clone()
    ));
    assert!(!bool_value(
        cell_for(&result, "notes/B.md", "formula.has_prop")
            .value
            .clone()
    ));
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.prop_price")
            .value
            .clone()),
        5.0
    );
    assert_eq!(
        str_value(
            cell_for(&result, "notes/A.md", "formula.self_name")
                .value
                .clone()
        ),
        "A.md"
    );
    assert_eq!(
        str_value(
            cell_for(&result, "notes/A.md", "formula.as_link")
                .value
                .clone()
        ),
        "A.md"
    );
    assert_eq!(
        num(cell_for(&result, "notes/A.md", "formula.ctime_year")
            .value
            .clone()),
        2023.0,
        "ctime falls back to mtime when birth time is absent"
    );
    assert!(bool_value(
        cell_for(&result, "notes/A.md", "formula.link_links_to")
            .value
            .clone()
    ));
    assert_eq!(
        str_value(
            cell_for(&result, "notes/B.md", "formula.backlink_name")
                .value
                .clone()
        ),
        "A.md"
    );
    assert_eq!(
        str_value(cell_for(&result, "notes/A.md", "formula.ext").value.clone()),
        "md"
    );
}

#[test]
fn req_base_14_all_global_and_string_number_list_functions() {
    assert_eq!(num(eval_value("if(true, 1, 2)").expect("if")), 1.0);
    assert_eq!(
        num(eval_value("if(false, missingFn(), 2)").expect("if lazy")),
        2.0
    );
    assert_eq!(num(eval_value("min(3, 1, 2)").expect("min")), 1.0);
    assert_eq!(num(eval_value("max([3, 1, 2])").expect("max list")), 3.0);
    assert_eq!(num(eval_value("number(\"42\")").expect("number")), 42.0);
    match eval_value("number(\"nope\")").expect("number NaN") {
        Value::Number(n) => assert!(n.is_nan()),
        other => panic!("{other:?}"),
    }
    assert_eq!(num(eval_value("list(1).length").expect("list")), 1.0);
    assert_eq!(
        str_value(
            eval_value("[1, 2, 3].filter(value > 1).map(value * 2).join(\",\")").expect("callback")
        ),
        "4,6"
    );
    assert_eq!(
        num(eval_value("[1, 2, 3].reduce(acc + value, 0)").expect("reduce")),
        6.0
    );
    assert_eq!(num(eval_value("[1, 2, 3, 4].mean()").expect("mean")), 2.5);
    assert_eq!(
        num(eval_value("[1, 2, 3, 4].median()").expect("median")),
        2.5
    );
    assert_eq!(num(eval_value("[2, 4].stddev()").expect("stddev")), 1.0);
    assert_eq!(
        num(eval_value("[1, 1, 2].unique().length").expect("unique")),
        2.0
    );
    assert_eq!(
        str_value(eval_value("[[1, 2], [3]].flat().join(\"-\")").expect("flat")),
        "1-2-3"
    );
    assert_eq!(
        str_value(eval_value("[3, 1, 2].sort().join(\",\")").expect("sort")),
        "1,2,3"
    );
    assert!(bool_value(
        eval_value("\"Hello world\".contains(\"world\")").expect("contains")
    ));
    assert!(bool_value(
        eval_value("\"abc\".containsAll([\"a\", \"c\"])").expect("containsAll")
    ));
    assert!(bool_value(
        eval_value("\"abc\".containsAny(\"x\", \"b\")").expect("containsAny")
    ));
    assert_eq!(
        str_value(eval_value("\"  Hi There  \".trim().lower()").expect("trim lower")),
        "hi there"
    );
    assert_eq!(
        str_value(eval_value("\"hello world\".title()").expect("title")),
        "Hello World"
    );
    assert_eq!(
        str_value(eval_value("\"ab\".repeat(3)").expect("repeat")),
        "ababab"
    );
    assert_eq!(
        str_value(eval_value("\"abc\".reverse()").expect("reverse")),
        "cba"
    );
    assert_eq!(
        str_value(eval_value("\"abcdef\".slice(1, -1)").expect("slice")),
        "bcde"
    );
    assert_eq!(
        str_value(eval_value("\"a,b,c\".split(\",\").join(\"|\")").expect("split")),
        "a|b|c"
    );
    assert_eq!(
        str_value(eval_value("\"x\".replace(\"x\", \"y\")").expect("replace")),
        "y"
    );
    assert_eq!(num(eval_value("(-2.5).abs()").expect("abs")), 2.5);
    assert_eq!(num(eval_value("2.4.ceil()").expect("ceil")), 3.0);
    assert_eq!(num(eval_value("2.6.floor()").expect("floor")), 2.0);
    assert_eq!(num(eval_value("1.26.round(1)").expect("round")), 1.3);
    assert_eq!(
        str_value(eval_value("1.234.toFixed(2)").expect("toFixed")),
        "1.23"
    );
    assert_eq!(
        str_value(eval_value("escapeHTML(\"<a>\")").expect("escapeHTML")),
        "&lt;a&gt;"
    );
    assert!(bool_value(
        eval_value("html(\"<b>x</b>\").isType(\"html\")").expect("html type")
    ));
    assert!(bool_value(
        eval_value("icon(\"star\").isType(\"icon\")").expect("icon type")
    ));
    assert_eq!(
        str_value(eval_value("image(\"a.png\").toString()").expect("image string")),
        "a.png"
    );
    assert!(bool_value(
        eval_value("[].isType(\"list\")").expect("list type")
    ));

    let mut b = note("notes/B.md", vec![], &[]);
    b.mtime_ns = 1;
    let data = memory(vec![b]);
    let ctx = EvalContext::default();
    match eval_on(
        empty_source(),
        Some("notes/B.md"),
        "link(\"notes/B.md\").asFile().name",
        &data,
        &ctx,
    )
    .expect("link")
    {
        Value::String(s) => assert_eq!(s, "B.md"),
        other => panic!("{other:?}"),
    }
    match eval_on(
        empty_source(),
        Some("notes/B.md"),
        "file(\"notes/B.md\").name",
        &data,
        &ctx,
    )
    .expect("file()")
    {
        Value::String(s) => assert_eq!(s, "B.md"),
        other => panic!("{other:?}"),
    }
    assert!(
        eval_on(
            empty_source(),
            Some("notes/B.md"),
            "file(\"../escape.md\")",
            &data,
            &ctx
        )
        .is_err()
    );
}

#[test]
fn req_base_15_date_duration_arithmetic_and_moment_format() {
    let midnight = DateValue::from_local(2026, 3, 8, 0, 0, 0, 0, 0, false)
        .expect("date")
        .epoch_ms;
    let context = EvalContext {
        now_ms: midnight,
        offset_secs: 0,
        ..EvalContext::default()
    };
    let data = MemoryData::default();
    let eval =
        |expr: &str| eval_on(empty_source(), Some("x.md"), expr, &data, &context).expect(expr);

    assert_eq!(
        format_value(&eval("date(\"2026-01-31\") + duration(\"1M\")")),
        "2026-02-28"
    );
    assert_eq!(
        num(eval("(date(\"2026-03-01\") - date(\"2026-02-28\")).days")),
        1.0
    );
    assert_eq!(num(eval("duration(\"1d 2h\").hours")), 26.0);
    assert_eq!(num(eval("(duration(\"5h\") * 2).hours")), 10.0);
    assert!(
        eval_on(
            empty_source(),
            Some("x.md"),
            "2 * duration(\"5h\")",
            &data,
            &context
        )
        .is_err()
    );
    assert_eq!(
        str_value(eval(
            "date(\"2026-01-01T12:30:00+02:00\").format(\"YYYY-MM-DD HH:mm\")"
        )),
        "2026-01-01 12:30"
    );
    assert_eq!(
        str_value(eval("date(\"2026-01-01\").format(\"YYYY/MM/DD dddd MMM\")")),
        "2026/01/01 Thursday Jan"
    );
    assert_eq!(
        str_value(eval("today().format(\"YYYY-MM-DD\")")),
        "2026-03-08"
    );
    assert_eq!(num(eval("now().hour")), 0.0);
    assert_eq!(str_value(eval("date(\"2026-03-08\").time()")), "00:00");
    assert_eq!(
        str_value(eval("date(\"2026-03-09\").relative()")),
        "in 1 day"
    );
    assert!(
        eval_on(
            empty_source(),
            Some("x.md"),
            "date(\"2023-02-29\")",
            &data,
            &context
        )
        .is_err()
    );
    assert_eq!(format_value(&eval("date(\"2024-02-29\")")), "2024-02-29");
    assert_eq!(num(eval("date(\"2026-01-01\").year")), 2026.0);
    assert_eq!(num(eval("date(\"2026-01-01\").month")), 1.0);
    assert_eq!(num(eval("date(\"2026-01-01\").day")), 1.0);
    assert!(!bool_value(eval("date(\"2026-01-01\").isEmpty()")));
}

#[test]
fn req_base_16_regex_functions_and_limits() {
    assert_eq!(
        str_value(eval_value("\"a-b-c\".replace(/-/g, \"_\")").expect("replace g")),
        "a_b_c"
    );
    assert_eq!(
        str_value(eval_value("\"a-b-c\".replace(/-/, \"_\")").expect("replace first")),
        "a_b-c"
    );
    assert_eq!(
        str_value(
            eval_value("\"2026-01-02\".replace(/(\\d{4})-(\\d{2})-(\\d{2})/, \"$3/$2/$1\")")
                .expect("captures")
        ),
        "02/01/2026"
    );
    assert_eq!(
        str_value(eval_value("\"a1b22\".split(/\\d+/).join(\"|\")").expect("split regex")),
        "a|b|"
    );
    assert!(bool_value(
        eval_value("/abc/.matches(\"xxabcxx\")").expect("matches")
    ));
    assert!(!bool_value(
        eval_value("/\\d+/.matches(\"abc\")").expect("no match")
    ));

    let err = eval_value("/(abc/.matches(\"x\")").expect_err("invalid regex");
    assert!(err.to_string().contains("regular expression") || err.to_string().contains("regex"));
    let err = eval_value("/(?=a)/.matches(\"a\")").expect_err("lookaround");
    assert!(err.to_string().contains("lookaround"));
    let long = format!("/{}/.matches(\"x\")", "a".repeat(2100));
    assert!(eval_value(&long).is_err());

    // Step budget and cancellation stop pathological evaluation with an error, not a hang.
    let mut context = EvalContext::default();
    context.limits.max_steps = 5;
    let data = MemoryData::default();
    let err = eval_on(
        empty_source(),
        Some("x.md"),
        "[1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map(value + 1).length",
        &data,
        &context,
    )
    .expect_err("budget");
    assert!(matches!(err, EvalError::BudgetExceeded));

    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let context = EvalContext {
        cancel: Some(cancel),
        ..EvalContext::default()
    };
    let err = eval_on(empty_source(), Some("x.md"), "1 + 1", &data, &context).expect_err("cancel");
    assert!(matches!(err, EvalError::Cancelled));
}

#[test]
fn req_base_17_sort_multikey_invalid_direction_ignored() {
    let data = memory(vec![
        note(
            "a.md",
            vec![
                ("price", PropertyValue::Number(10.0)),
                ("name", prop_text("Beta")),
            ],
            &[],
        ),
        note(
            "b.md",
            vec![
                ("price", PropertyValue::Number(5.0)),
                ("name", prop_text("Alpha")),
            ],
            &[],
        ),
        note(
            "c.md",
            vec![
                ("price", PropertyValue::Number(10.0)),
                ("name", prop_text("Alpha")),
            ],
            &[],
        ),
    ]);
    let source = "views:\n  - type: table\n    name: Sorted\n    order: [file.name, price, name]\n    sort:\n      - property: price\n        direction: ASC\n      - property: name\n        direction: DESC\n  - type: table\n    name: Bad\n    order: [file.name]\n    sort:\n      - property: price\n        direction: asc\n";
    let result = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Sorted".to_string()),
            search: None,
        },
        &ctx(),
    );
    let paths: Vec<&str> = result.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, vec!["b.md", "a.md", "c.md"]);

    let bad = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Bad".to_string()),
            search: None,
        },
        &ctx(),
    );
    let paths: Vec<&str> = bad.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["a.md", "b.md", "c.md"],
        "invalid sort entry ignored"
    );
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.message.contains("invalid direction")),
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn req_base_18_group_order_null_and_empty_list() {
    let data = memory(vec![
        note("a.md", vec![("cat", prop_text("A"))], &[]),
        note("b.md", vec![("cat", prop_text("B"))], &[]),
        note("c.md", vec![], &[]),
    ]);
    let source = "views:\n  - type: table\n    name: Grouped\n    order: [file.name]\n    groupBy:\n      property: cat\n      direction: ASC\n    groupOrder:\n      - null\n      - C\n      - A\n      - B\n  - type: table\n    name: Hidden\n    order: [file.name]\n    groupBy:\n      property: cat\n      direction: ASC\n    groupOrder: []\n";
    let result = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Grouped".to_string()),
            search: None,
        },
        &ctx(),
    );
    let labels: Vec<&str> = result.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, vec!["None", "C", "A", "B"]);
    assert!(result.groups[0].key.is_none());
    assert_eq!(result.groups[0].rows.len(), 1);
    assert!(result.groups[1].explicit_empty);
    assert!(result.groups[1].rows.is_empty());
    assert_eq!(result.rows.len(), 3);
    let paths: Vec<&str> = result.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, vec!["c.md", "a.md", "b.md"]);

    let hidden = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Hidden".to_string()),
            search: None,
        },
        &ctx(),
    );
    assert!(hidden.groups.is_empty());
    assert!(hidden.rows.is_empty());
    assert_eq!(hidden.total_matched, 3);
}

#[test]
fn req_base_19_limit_and_counts() {
    let data = memory(vec![
        note("a.md", vec![], &[]),
        note("b.md", vec![], &[]),
        note("c.md", vec![], &[]),
    ]);
    let source = "views:\n  - type: table\n    name: Limited\n    order: [file.name]\n    limit: 1\n  - type: table\n    name: Zero\n    order: [file.name]\n    limit: 0\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.visible_count, 1);
    assert_eq!(result.total_matched, 3);
    assert_eq!(result.limit, Some(1));
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 1 of 3"),
        "{:?}",
        result.notice
    );

    let zero = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Zero".to_string()),
            search: None,
        },
        &ctx(),
    );
    assert_eq!(zero.rows.len(), 0);
    assert_eq!(zero.total_matched, 3);
    assert!(
        zero.notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 0 of 3"),
        "{:?}",
        zero.notice
    );
}

#[test]
fn req_base_20_builtin_and_custom_summaries() {
    let data = memory(vec![
        note(
            "a.md",
            vec![
                ("price", PropertyValue::Number(1.0)),
                ("flag", PropertyValue::Checkbox(true)),
                ("date", PropertyValue::Date("2026-01-01".to_string())),
                ("text", prop_text("x")),
            ],
            &[],
        ),
        note(
            "b.md",
            vec![
                ("price", PropertyValue::Number(2.0)),
                ("flag", PropertyValue::Checkbox(false)),
                ("date", PropertyValue::Date("2026-03-01".to_string())),
                ("text", prop_text("")),
            ],
            &[],
        ),
        note(
            "c.md",
            vec![
                ("price", PropertyValue::Number(3.0)),
                ("flag", PropertyValue::Checkbox(true)),
                ("date", PropertyValue::Date("2026-02-01".to_string())),
            ],
            &[],
        ),
    ]);
    let source = "summaries:\n  twice: 'values.mean() * 2'\nviews:\n  - type: table\n    name: View\n    order: [price, text]\n    summaries:\n      price: twice\n";
    let doc = parse_base_doc(source);
    let compiled = compile_doc(&doc, source);
    let snapshot = data.snapshot();
    let context = ctx();
    let evaluator = Evaluator::new(&doc, &compiled, &snapshot, &context);
    let vals = vec![Value::Number(1.0), Value::Number(2.0), Value::Number(3.0)];
    let eval_summary = |name: &str, values: &[Value]| {
        evaluate_summary_value(name, values, &compiled, &evaluator, &context).expect(name)
    };
    assert_eq!(num(eval_summary("Sum", &vals)), 6.0);
    assert_eq!(num(eval_summary("Average", &vals)), 2.0);
    assert_eq!(num(eval_summary("Min", &vals)), 1.0);
    assert_eq!(num(eval_summary("Max", &vals)), 3.0);
    assert_eq!(num(eval_summary("Range", &vals)), 2.0);
    assert_eq!(num(eval_summary("Median", &vals)), 2.0);
    assert!((num(eval_summary("Stddev", &vals)) - (2.0f64 / 3.0).sqrt()).abs() < 1e-9);
    assert_eq!(eval_summary("Sum", &[]), Value::Null);
    assert_eq!(eval_summary("Average", &[]), Value::Null);
    assert_eq!(
        num(eval_summary(
            "Checked",
            &[Value::Bool(true), Value::Bool(false), Value::Bool(true)]
        )),
        2.0
    );
    assert_eq!(
        num(eval_summary(
            "Unchecked",
            &[Value::Bool(true), Value::Bool(false), Value::Bool(true)]
        )),
        1.0
    );
    assert_eq!(
        num(eval_summary(
            "Empty",
            &[
                Value::Null,
                Value::String(String::new()),
                Value::String("x".into())
            ]
        )),
        2.0
    );
    assert_eq!(
        num(eval_summary(
            "Filled",
            &[
                Value::Null,
                Value::String(String::new()),
                Value::String("x".into())
            ]
        )),
        1.0
    );
    assert_eq!(
        num(eval_summary(
            "Unique",
            &[
                Value::String("a".into()),
                Value::String("a".into()),
                Value::String("b".into())
            ]
        )),
        2.0
    );
    let d1 = Value::Date(DateValue::from_local(2026, 1, 1, 0, 0, 0, 0, 0, true).expect("d1"));
    let d2 = Value::Date(DateValue::from_local(2026, 3, 1, 0, 0, 0, 0, 0, true).expect("d2"));
    assert_eq!(
        format_value(&eval_summary("Earliest", &[d2.clone(), d1.clone()])),
        "2026-01-01"
    );
    assert_eq!(
        format_value(&eval_summary("Latest", &[d2.clone(), d1.clone()])),
        "2026-03-01"
    );
    assert_eq!(
        eval_summary("Range", &[d1.clone(), d2.clone()]).duration_days(),
        59.0
    );

    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    let summary = result
        .summaries
        .iter()
        .find(|s| s.summary == "twice")
        .expect("summary");
    assert_eq!(num(summary.cell.value.clone()), 4.0);
}

trait DurationDays {
    fn duration_days(self) -> f64;
}

impl DurationDays for Value {
    fn duration_days(self) -> f64 {
        match self {
            Value::Duration(d) => d.millis as f64 / 86_400_000.0,
            other => panic!("expected duration, got {other:?}"),
        }
    }
}

#[test]
fn req_base_21_formula_cycle_and_missing_ref_diagnostics() {
    let data = memory(vec![note("a.md", vec![], &[])]);
    let source = "formulas:\n  a: 'formula.b'\n  b: 'formula.a'\n  c: 'formula.missing'\n  ok: '1 + 1'\nviews:\n  - type: table\n    name: View\n    order: [formula.a, formula.c, formula.ok]\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    assert!(!result.fatal);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains("circular formula reference")),
        "{:?}",
        result.diagnostics
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains("missing formula")),
        "{:?}",
        result.diagnostics
    );
    let a = cell_for(&result, "a.md", "formula.a");
    assert!(a.is_error(), "{:?}", a);
    assert!(a.error.as_deref().unwrap_or("").contains("circular"));
    let c = cell_for(&result, "a.md", "formula.c");
    assert!(c.is_error(), "{:?}", c);
    let ok = cell_for(&result, "a.md", "formula.ok");
    assert_eq!(num(ok.value.clone()), 2.0);
}

#[test]
fn req_base_22_view_models_table_list_cards_kanban() {
    let mut a = note(
        "a.md",
        vec![
            ("title", prop_text("Alpha")),
            ("price", PropertyValue::Number(2.0)),
            ("cover", prop_text("#ff0000")),
            ("priority", prop_text("High")),
        ],
        &[],
    );
    a.mtime_ns = 1;
    let mut b = note(
        "b.md",
        vec![
            ("title", prop_text("Beta")),
            ("price", PropertyValue::Number(5.0)),
            ("cover", prop_text("img.png")),
            ("priority", prop_text("Low")),
        ],
        &[],
    );
    b.mtime_ns = 2;
    let mut c = note(
        "c.md",
        vec![
            ("title", prop_text("Gamma")),
            ("price", PropertyValue::Number(3.0)),
            ("cover", prop_text("https://example.invalid/x.png")),
            ("priority", prop_text("High")),
        ],
        &[],
    );
    c.mtime_ns = 3;
    let data = memory(vec![a, b, c]);
    let source = "properties:\n  note.title:\n    displayName: Name\nviews:\n  - type: table\n    name: Table\n    order: [note.title, price]\n    rowHeight: tall\n    columnSize:\n      price: 120\n  - type: cards\n    name: Cards\n    order: [note.title, price]\n    cardSize: 900\n    image: cover\n    imageFit: contain\n    imageAspectRatio: 1.5\n  - type: list\n    name: List\n    order: [note.title, price]\n    markers: numbers\n    indentProperties: false\n    separator: \" | \"\n  - type: kanban\n    name: Board\n    order: [note.title, price]\n    groupBy:\n      property: priority\n      direction: ASC\n    columnWidth: 320\n  - type: kanban\n    name: FolderBoard\n    order: [note.title]\n    groupBy:\n      property: file.folder\n      direction: ASC\n  - type: kanban\n    name: FormulaBoard\n    order: [note.title]\n    groupBy:\n      property: formula.score\n      direction: ASC\n  - type: map\n    name: Map\n  - type: plugin-custom\n    name: Plugin\n";
    let doc = parse_base_doc(source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);

    let eval = |name: &str| {
        let result = evaluate_source(
            source,
            &data,
            &EvaluateOptions {
                view: Some(name.to_string()),
                search: None,
            },
            &ctx(),
        );
        (result, doc.clone())
    };

    let (result, doc) = eval("Table");
    let view = doc.view_by_name("Table").expect("table view");
    match build_surface(&result, &doc, view) {
        ViewSurface::Table(table) => {
            assert_eq!(table.row_height, RowHeight::Tall);
            assert_eq!(table.columns[0].title, "Name");
            assert_eq!(table.rows.len(), 3);
            assert_eq!(table.column_widths.get("note.price"), Some(&120.0));
        }
        other => panic!("{other:?}"),
    }

    let (result, doc) = eval("Cards");
    let view = doc.view_by_name("Cards").expect("cards");
    match build_surface(&result, &doc, view) {
        ViewSurface::Cards(cards) => {
            assert_eq!(cards.card_size, 800.0);
            assert_eq!(cards.image_fit, ImageFit::Contain);
            assert_eq!(cards.aspect_ratio, 1.5);
            let a = cards
                .cards
                .iter()
                .find(|c| c.path == "a.md")
                .expect("a card");
            assert_eq!(a.title, "Alpha");
            assert!(matches!(a.cover, Cover::Color(CssColor::Hex(0xff0000ff))));
            let b = cards
                .cards
                .iter()
                .find(|c| c.path == "b.md")
                .expect("b card");
            assert_eq!(b.cover, Cover::LocalImage("img.png".to_string()));
            let c = cards
                .cards
                .iter()
                .find(|c| c.path == "c.md")
                .expect("c card");
            assert!(
                matches!(c.cover, Cover::RemoteImage(_)),
                "remote URLs are represented, never fetched"
            );
        }
        other => panic!("{other:?}"),
    }

    let (result, doc) = eval("List");
    let view = doc.view_by_name("List").expect("list");
    match build_surface(&result, &doc, view) {
        ViewSurface::List(list) => {
            assert_eq!(list.markers, ListMarkers::Numbers);
            assert_eq!(list.separator, " | ");
            assert!(!list.indent_properties);
            assert!(list.items[0].line.contains(" | "));
        }
        other => panic!("{other:?}"),
    }

    let (result, doc) = eval("Board");
    let view = doc.view_by_name("Board").expect("kanban");
    match build_surface(&result, &doc, view) {
        ViewSurface::Kanban(board) => {
            assert_eq!(board.column_width, 320.0);
            let labels: Vec<&str> = board.columns.iter().map(|c| c.label.as_str()).collect();
            assert!(labels.contains(&"High"));
            assert!(labels.contains(&"Low"));
            assert_eq!(
                board.move_kind,
                KanbanMove::NoteProperty("priority".to_string())
            );
            assert!(board.columns[0].movable);
        }
        other => panic!("{other:?}"),
    }
    let (result, doc) = eval("FolderBoard");
    let view = doc.view_by_name("FolderBoard").expect("folder board");
    match build_surface(&result, &doc, view) {
        ViewSurface::Kanban(board) => assert_eq!(board.move_kind, KanbanMove::Folder),
        other => panic!("{other:?}"),
    }
    let (result, doc) = eval("FormulaBoard");
    let view = doc.view_by_name("FormulaBoard").expect("formula board");
    match build_surface(&result, &doc, view) {
        ViewSurface::Kanban(board) => {
            assert_eq!(board.move_kind, KanbanMove::Disabled);
            assert!(board.move_blocked.is_some());
        }
        other => panic!("{other:?}"),
    }

    let (result, doc) = eval("Map");
    assert!(!result.supported);
    assert!(
        result
            .unsupported_reason
            .as_deref()
            .unwrap_or("")
            .contains("Maps")
    );
    let view = doc.view_by_name("Map").expect("map");
    assert!(matches!(
        build_surface(&result, &doc, view),
        ViewSurface::Unsupported { .. }
    ));

    let (result, doc) = eval("Plugin");
    assert!(!result.supported);
    let view = doc.view_by_name("Plugin").expect("plugin");
    match build_surface(&result, &doc, view) {
        ViewSurface::Unsupported {
            reason, view_type, ..
        } => {
            assert_eq!(view_type, "plugin-custom");
            assert!(reason.contains("Unsupported"));
        }
        other => panic!("{other:?}"),
    }

    assert_eq!(parse_css_color("#abc"), Some(CssColor::Hex(0xaabbccff)));
    assert_eq!(
        parse_css_color("rgb(1, 2, 3)"),
        Some(CssColor::Rgba(1, 2, 3, 255))
    );
    assert_eq!(
        parse_css_color("teal"),
        Some(CssColor::Named("teal".to_string()))
    );
    assert_eq!(
        parse_css_color("var(--accent)"),
        Some(CssColor::ThemeVar("--accent".to_string()))
    );
    assert_eq!(parse_css_color("url(javascript:alert(1))"), None);
    assert_eq!(
        safe_image_source("https://example.invalid/a.png"),
        Some(ImageSource::Remote(
            "https://example.invalid/a.png".to_string()
        ))
    );
    assert_eq!(safe_image_source("../outside.png"), None);
}

#[test]
fn req_base_23_csv_tsv_quotes_newlines_unicode() {
    let data = memory(vec![
        note(
            "a.md",
            vec![
                ("title", prop_text("He said \"hi\", ok\nnext")),
                ("price", PropertyValue::Number(2.5)),
                ("formula", prop_text("=SUM(1)")),
            ],
            &[],
        ),
        note(
            "b.md",
            vec![
                ("title", prop_text("Café 日本")),
                ("price", PropertyValue::Number(3.0)),
                ("formula", prop_text("-1")),
            ],
            &[],
        ),
    ]);
    let source = "views:\n  - type: table\n    name: View\n    order: [note.title, price, formula]\n  - type: table\n    name: Grouped\n    order: [note.title]\n    groupBy:\n      property: note.title\n      direction: ASC\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    let csv = result_csv(&result, &CsvOptions::default());
    assert!(csv.starts_with("title,price,formula\r\n"), "{csv:?}");
    assert!(
        csv.contains("\"He said \"\"hi\"\", ok\nnext\",2.5,=SUM(1)\r\n"),
        "{csv:?}"
    );
    assert!(csv.contains("Café 日本,3,-1\r\n"), "{csv:?}");

    let safe = result_csv(
        &result,
        &CsvOptions {
            neutralize_formulas: true,
            ..CsvOptions::default()
        },
    );
    assert!(safe.contains("'=SUM(1)"), "{safe:?}");
    assert!(safe.contains("'-1"), "{safe:?}");

    let tsv = result_tsv(&result, false);
    assert!(tsv.starts_with("title\tprice\tformula\n"));
    assert!(
        tsv.contains("\"He said \"\"hi\"\", ok\nnext\"\t2.5\t=SUM(1)"),
        "{tsv:?}"
    );

    let grouped = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: Some("Grouped".to_string()),
            search: None,
        },
        &ctx(),
    );
    let csv = result_csv(
        &grouped,
        &CsvOptions {
            include_groups: true,
            ..CsvOptions::default()
        },
    );
    assert!(csv.starts_with("Group,title\r\n"), "{csv:?}");
}

#[test]
fn req_base_24_formula_errors_do_not_panic() {
    let data = memory(vec![
        note("a.md", vec![("price", PropertyValue::Number(10.0))], &[]),
        note("b.md", vec![("price", PropertyValue::Number(20.0))], &[]),
    ]);
    let source = "formulas:\n  parse_bad: '1 +'\n  unknown_fn: 'missingFn(1)'\n  null_err: 'null.trim()'\n  divzero: 'price / 0'\n  ok: 'price * 2'\nviews:\n  - type: table\n    name: View\n    order: [formula.parse_bad, formula.unknown_fn, formula.null_err, formula.divzero, formula.ok]\n";
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(result.rows.len(), 2);
    for path in ["a.md", "b.md"] {
        assert!(cell_for(&result, path, "formula.parse_bad").is_error());
        assert!(cell_for(&result, path, "formula.unknown_fn").is_error());
        assert!(cell_for(&result, path, "formula.null_err").is_error());
        match &cell_for(&result, path, "formula.divzero").value {
            Value::Number(n) => assert!(n.is_infinite()),
            other => panic!("{other:?}"),
        }
        assert!(!cell_for(&result, path, "formula.ok").is_error());
    }
    assert_eq!(
        num(cell_for(&result, "a.md", "formula.ok").value.clone()),
        20.0
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains("unknown function")),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn req_base_8_clean_fixture_vault_parses_and_preserves_unknowns() {
    let board = include_str!("../../../fixtures/vaults/base-parity/Board.base");
    let doc = parse_base_doc(board);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.source_len, board.len());
    assert_eq!(doc.views.len(), 4);
    assert_eq!(doc.views[0].name, "All");
    assert_eq!(doc.views[1].view_type, ViewType::Cards);
    assert_eq!(doc.views[2].view_type, ViewType::List);
    assert_eq!(doc.views[3].view_type, ViewType::Kanban);
    assert!(doc.unknown_top.iter().any(|u| u.key == "unknownTopLevel"));
    assert!(doc.formulas.iter().any(|f| f.name == "label"));
    assert!(
        doc.properties
            .iter()
            .any(|p| p.id == "note.status" && p.display_name.as_deref() == Some("Status"))
    );

    let windows = include_bytes!("../../../fixtures/vaults/base-parity/Windows.base");
    assert!(
        windows.starts_with(&[0xEF, 0xBB, 0xBF]),
        "Windows.base needs a UTF-8 BOM"
    );
    let windows_text = std::str::from_utf8(windows).expect("utf-8 fixture");
    let parsed_windows = parse_base_doc(windows_text);
    assert!(!parsed_windows.fatal, "{:?}", parsed_windows.diagnostics);
    assert!(parsed_windows.bom);
    assert_eq!(parsed_windows.views[0].name, "Windows");
    assert!(windows_text.contains("\r\n"));
    let edited = apply_edit(
        windows_text,
        &EditAction::SetViewName {
            view: 0,
            name: "Windows Renamed".to_string(),
        },
    )
    .expect("edit BOM fixture");
    assert!(edited.source.starts_with('\u{feff}'));
    assert!(edited.source.contains("name: Windows Renamed"));
    assert!(edited.source.contains("\r\n"));

    let unknown = include_str!("../../../fixtures/vaults/base-parity/Unknown.base");
    let parsed_unknown = parse_base_doc(unknown);
    assert!(!parsed_unknown.fatal, "{:?}", parsed_unknown.diagnostics);
    assert_eq!(parsed_unknown.views[0].view_type, ViewType::Map);
    assert!(parsed_unknown.views[0].has_key("pluginSetting"));

    let welcome = include_str!("../../../fixtures/vaults/base-parity/Notes/Welcome.md");
    assert!(welcome.contains("tags: [home, project/alpha]"));
    let café = include_str!("../../../fixtures/vaults/base-parity/Notes/Unicode café.md");
    assert!(café.contains("Café notes"));
    let pixel = include_str!("../../../fixtures/vaults/base-parity/Files/pixel.svg");
    assert!(pixel.contains("<svg"));
}

#[test]
fn req_base_25_local_timezone_dst_arithmetic_and_parsing() {
    let zone = jiff::tz::TimeZone::get("America/New_York").expect("tzdb");
    // 2026-03-08 02:00 is the US spring-forward wall time.
    let now_ms = jiff::civil::date(2026, 3, 7)
        .at(23, 30, 0, 0)
        .to_zoned(zone.clone())
        .expect("zoned")
        .timestamp()
        .as_millisecond();
    let context = EvalContext::zoned(now_ms, zone);
    let data = MemoryData::default();
    let eval = |expr: &str| eval_on(empty_source(), Some("x.md"), expr, &data, &context);

    // Local civil dates resolve offsets at their own wall time (EST -5, EDT -4).
    assert_eq!(num(eval("date(\"2026-03-07 12:00\").hour").unwrap()), 12.0);
    // A nonexistent wall time in the spring-forward gap moves forward compatibly.
    assert_eq!(num(eval("date(\"2026-03-08 02:30\").hour").unwrap()), 3.0);
    // A fixed 48 hours across spring-forward advances local clock time by one hour.
    assert_eq!(
        num(eval("(date(\"2026-03-07 12:00\") + duration(\"2d\")).hour").unwrap()),
        13.0
    );
    // Calendar month arithmetic keeps the local wall time through the DST change.
    assert_eq!(
        num(eval("(date(\"2026-02-14 09:00\") + duration(\"1M\")).hour").unwrap()),
        9.0
    );
    // Local `today()` at 2026-03-07 23:30 EST is still March 7.
    assert_eq!(num(eval("today().day").unwrap()), 7.0);
    // Explicit offsets are preserved rather than reinterpreted in the local zone.
    assert_eq!(
        num(eval("date(\"2026-03-08T12:00:00Z\").hour").unwrap()),
        12.0
    );
}

#[test]
fn req_base_80_view_layout_keys_are_order_independent() {
    let source = "views:\n  - name: Cards\n    cardSize: 240\n    image: note.cover\n    imageFit: contain\n    imageAspectRatio: 1.5\n    type: cards\n  - name: List\n    markers: numbers\n    indentProperties: true\n    separator: \" - \"\n    type: list\n  - name: Kanban\n    columnWidth: 300\n    image: note.cover\n    type: kanban\n  - name: Table\n    rowHeight: tall\n    columnSize:\n      note.price: 120\n    type: table\n";
    let doc = parse_base_doc(source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    let cards = &doc.views[0];
    assert_eq!(cards.view_type, ViewType::Cards);
    assert_eq!(cards.layout.card_size, Some(240.0));
    assert_eq!(cards.layout.image.as_deref(), Some("note.cover"));
    assert_eq!(cards.layout.image_fit, Some(ImageFit::Contain));
    assert_eq!(cards.layout.image_aspect_ratio, Some(1.5));
    let list = &doc.views[1];
    assert_eq!(list.view_type, ViewType::List);
    assert_eq!(list.layout.markers, Some(ListMarkers::Numbers));
    assert_eq!(list.layout.indent_properties, Some(true));
    assert_eq!(list.layout.separator.as_deref(), Some(" - "));
    let kanban = &doc.views[2];
    assert_eq!(kanban.view_type, ViewType::Kanban);
    assert_eq!(kanban.layout.column_width, Some(300.0));
    assert_eq!(kanban.layout.image.as_deref(), Some("note.cover"));
    let table = &doc.views[3];
    assert_eq!(table.view_type, ViewType::Table);
    assert_eq!(table.layout.row_height, Some(RowHeight::Tall));
    assert_eq!(
        table.layout.column_size,
        vec![("note.price".to_string(), 120.0)]
    );
}

#[test]
fn req_base_81_stale_same_length_doc_and_flow_views_are_refused() {
    let first = "views:\n  - type: table\n    name: One\n";
    let second = "views:\n  - type: table\n    name: Two\n";
    assert_eq!(first.len(), second.len());
    let stale = parse_base_doc(first);
    let err = plan_edit_with_doc(
        second,
        &stale,
        &EditAction::SetViewName {
            view: 0,
            name: "Three".to_string(),
        },
    )
    .expect_err("same-length stale doc must be refused");
    assert!(err.message.contains("stale"), "{err}");

    let flow = "views: [{type: table, name: One}, {type: table, name: Two}]\n";
    let remove_err = apply_edit(flow, &EditAction::RemoveView { view: 0 })
        .expect_err("flow views must be refused");
    assert!(remove_err.message.contains("flow-style"), "{remove_err}");
    let move_err = apply_edit(flow, &EditAction::MoveView { from: 0, to: 1 })
        .expect_err("flow views must be refused");
    assert!(move_err.message.contains("flow-style"), "{move_err}");
}

#[test]
fn req_base_82_explicit_offsets_survive_zero_offset_and_arithmetic() {
    let london = jiff::tz::TimeZone::get("Europe/London").expect("tzdb");
    // Winter context offset is 0; a summer Z timestamp must stay 12:00 UTC, not become London wall.
    let parsed = parse_date_zoned("2026-07-01T12:00:00Z", 0, Some(&london)).expect("parse Z");
    assert_eq!(parsed.hour(), 12);
    assert_eq!(parsed.offset_secs, 0);
    assert!(parsed.explicit_offset);
    let plus_zero =
        parse_date_zoned("2026-07-01T12:00:00+00:00", 0, Some(&london)).expect("parse +00:00");
    assert_eq!(plus_zero.hour(), 12);
    assert_eq!(plus_zero.offset_secs, 0);
    let compact = parse_date("2026-07-01T12:00+0200", 0).expect("parse +0200");
    assert_eq!(compact.hour(), 12);
    assert_eq!(compact.offset_secs, 2 * 3600);
    let stripped = parse_date("2026-07-01T12:34:56+02:00", 0)
        .unwrap()
        .strip_time_zoned(Some(&london));
    assert_eq!(stripped.hour(), 0);
    assert_eq!(stripped.offset_secs, 2 * 3600);
    assert!(stripped.explicit_offset);
    let added = parse_date("2026-07-01T12:00:00+02:00", 0)
        .unwrap()
        .add_duration_zoned(
            DurationValue {
                months: 1,
                millis: 0,
            },
            1,
            Some(&london),
        );
    assert_eq!(added.hour(), 12);
    assert_eq!(added.day(), 1);
    assert_eq!(added.offset_secs, 2 * 3600);

    let zone_ctx = EvalContext::zoned(
        jiff::civil::date(2026, 1, 15)
            .at(12, 0, 0, 0)
            .to_zoned(london.clone())
            .unwrap()
            .timestamp()
            .as_millisecond(),
        london,
    );
    let val = eval_on(
        empty_source(),
        Some("x.md"),
        "date(\"2026-07-01T12:00:00Z\").hour",
        &MemoryData::default(),
        &zone_ctx,
    )
    .unwrap();
    assert_eq!(num(val), 12.0);
}

#[test]
fn req_base_83_frontmatter_typed_lists_links_and_index_data() {
    use regolith_markdown_index::{IndexOptions, IndexSource, SourceFile, open_index};
    use std::sync::Mutex;

    let scanned = regolith_markdown_syntax::scan(
        "---\nnums: [1, true, \"two\", 2026-01-02]\nname: \"[[Alice|Alias]]\"\n---\n",
    );
    let props = scanned.frontmatter.expect("frontmatter").properties;
    let nums = &props.iter().find(|p| p.key == "nums").unwrap().value;
    match nums {
        PropertyValue::TypedList(items) => {
            assert_eq!(items[0], PropertyValue::Number(1.0));
            assert_eq!(items[1], PropertyValue::Checkbox(true));
            assert_eq!(items[2], PropertyValue::Text("two".to_string()));
            assert_eq!(items[3], PropertyValue::Date("2026-01-02".to_string()));
        }
        other => panic!("expected TypedList, got {other:?}"),
    }
    let link = property_value_to_value(&PropertyValue::Text("[[Alice|Alias]]".to_string()), 0);
    match link {
        Value::Link(l) => {
            assert_eq!(l.target, "Alice");
            assert_eq!(l.display.as_deref(), Some("Alias"));
        }
        other => panic!("expected link, got {other:?}"),
    }

    struct MemSource {
        files: Mutex<Vec<(String, Vec<u8>, i128)>>,
    }
    impl IndexSource for MemSource {
        fn files(&self) -> Result<Vec<SourceFile>, regolith_markdown_index::IndexError> {
            let files = self.files.lock().unwrap();
            Ok(files
                .iter()
                .map(|(path, bytes, mtime)| SourceFile {
                    path: path.clone(),
                    size: bytes.len() as u64,
                    mtime_ns: *mtime,
                    created_ns: Some(*mtime),
                })
                .collect())
        }
        fn read(&self, path: &str) -> Result<Vec<u8>, regolith_markdown_index::IndexError> {
            let files = self.files.lock().unwrap();
            files
                .iter()
                .find(|(p, _, _)| p == path)
                .map(|(_, b, _)| b.clone())
                .ok_or_else(|| regolith_markdown_index::IndexError::NotFound(path.to_string()))
        }
    }
    let note_text = "---\ntags: [team]\nauthor: \"[[Alice]]\"\ncover: \"[[Files/pixel.svg]]\"\nnums: [1, 2.5, false]\nnested:\n  day: 2026-01-02\n  who: \"[[Bob]]\"\n---\n# Alice\n";
    let source = MemSource {
        files: Mutex::new(vec![
            ("Alice.md".to_string(), note_text.as_bytes().to_vec(), 10),
            ("Files/pixel.svg".to_string(), b"<svg/>".to_vec(), 10),
        ]),
    };
    let mut index = open_index(Box::new(source), &IndexOptions::default()).expect("open index");
    index.reconcile().expect("reconcile");
    let data = IndexBaseData::new(index.as_ref());
    let base = "filters: 'note.author == this'\nviews:\n  - type: table\n    name: View\n    order: [file.name, note.author, note.nums, note.nested, note.cover]\n";
    let context = EvalContext {
        this_path: Some("Alice.md".to_string()),
        ..EvalContext::default()
    };
    let result = evaluate_source(base, &data, &EvaluateOptions::default(), &context);
    assert!(!result.fatal, "{:?}", result.diagnostics);
    assert_eq!(result.rows.len(), 1, "{:?}", result.diagnostics);
    let row = row_for(&result, "Alice.md");
    let nums_cell = row.value("note.nums").expect("nums cell");
    match &nums_cell.value {
        Value::List(items) => {
            assert_eq!(items[0], Value::Number(1.0));
            assert_eq!(items[1], Value::Number(2.5));
            assert_eq!(items[2], Value::Bool(false));
        }
        other => panic!("nums: {other:?}"),
    }
    match &row.value("note.author").expect("author").value {
        Value::Link(l) => assert_eq!(l.target, "Alice"),
        other => panic!("author: {other:?}"),
    }
    match &row.value("note.nested").expect("nested").value {
        Value::Object(fields) => {
            let day = fields.iter().find(|(k, _)| k == "day").unwrap();
            assert!(matches!(day.1, Value::Date(_)), "{:?}", day.1);
            let who = fields.iter().find(|(k, _)| k == "who").unwrap();
            assert!(matches!(who.1, Value::Link(_)), "{:?}", who.1);
        }
        other => panic!("nested: {other:?}"),
    }
    match &row.value("note.cover").expect("cover").value {
        Value::Link(l) => assert_eq!(l.target, "Files/pixel.svg"),
        other => panic!("cover: {other:?}"),
    }
}

#[test]
fn req_base_84_search_before_limit_diacritics_and_summary_override() {
    let data = memory(vec![
        note("a.md", vec![], &[]),
        note(
            "b.md",
            vec![
                ("name", prop_text("Café Łódź")),
                ("n", PropertyValue::Number(2.0)),
            ],
            &[],
        ),
        note(
            "c.md",
            vec![
                ("name", prop_text("Other")),
                ("n", PropertyValue::Number(4.0)),
            ],
            &[],
        ),
    ]);
    let source =
        "views:\n  - type: table\n    name: V\n    order: [file.name, note.name]\n    limit: 1\n";
    let result = evaluate_source(
        source,
        &data,
        &EvaluateOptions {
            view: None,
            search: Some("cafe lodz".to_string()),
        },
        &ctx(),
    );
    assert_eq!(result.rows.len(), 1, "search must run before limit");
    assert_eq!(result.rows[0].path, "b.md");
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("Showing 1 of 1"),
        "{:?}",
        result.notice
    );

    let no_limit = evaluate_source(
        "views:\n  - type: table\n    name: V\n    order: [file.name, note.name]\n",
        &data,
        &EvaluateOptions {
            view: None,
            search: Some("other".to_string()),
        },
        &ctx(),
    );
    assert_eq!(no_limit.rows.len(), 1);
    assert!(
        no_limit.notice.is_some(),
        "search notice expected without limit"
    );

    // A custom summary named like a built-in overrides it case-insensitively.
    let summary_source = "summaries:\n  SUM: 'values.length'\nviews:\n  - type: table\n    name: V\n    order: [note.n]\n    summaries:\n      note.n: sum\n";
    let doc = parse_base_doc(summary_source);
    let compiled = compile_doc(&doc, summary_source);
    assert!(compiled.summaries.contains_key("SUM"));
    let res = evaluate_source(summary_source, &data, &EvaluateOptions::default(), &ctx());
    let summary = res
        .summaries
        .iter()
        .find(|s| s.property == "note.n")
        .unwrap();
    assert_eq!(summary.cell.value, Value::Number(3.0));
}

#[test]
fn req_base_85_image_sources_reject_unsafe_schemes_and_yaml_columns_count_chars() {
    for bad in [
        "javascript:alert(1)",
        "data:text/html,x",
        "file:///etc/passwd",
        "C:/Windows/win.ini",
        "../secret.png",
        "/etc/passwd",
        "a/../../b.png",
        "a\\b.png",
    ] {
        assert!(safe_image_source(bad).is_none(), "{bad} should be rejected");
    }
    assert!(matches!(
        safe_image_source("Files/pixel.svg"),
        Some(ImageSource::Local(_))
    ));
    assert!(matches!(
        safe_image_source("https://example.com/a.png"),
        Some(ImageSource::Remote(_))
    ));
    assert!(matches!(
        Cover::from_value(&Value::File("../secret.png".to_string())),
        Cover::None
    ));
    let err = eval_value("image(\"javascript:alert(1)\")").expect_err("image must refuse scheme");
    assert!(err.to_string().contains("image()"), "{err}");

    // Columns count characters, not bytes; a BOM does not shift line 1's first column.
    let map = SourceMap::new("ééx");
    assert_eq!(
        map.line_col(4).col,
        3,
        "byte offset 4 is the third character"
    );
    let bom = SourceMap::new("\u{feff}key: x");
    assert_eq!(bom.line_col(3).col, 1, "{:?}", bom.line_col(3));
    assert_eq!(bom.line_col(4).col, 2, "{:?}", bom.line_col(4));
    // A parse error after non-ASCII on the same line reports character columns.
    let bad = "éé: [1, 2";
    let err = parse_yaml(bad).expect_err("unterminated flow");
    assert_eq!(err.col, SourceMap::new(bad).line_col(err.span.start).col);
    assert_eq!(err.col, 10, "character column, not byte column: {err:?}");
    let bad_bom = "\u{feff}é: [1";
    let err_bom = parse_yaml(bad_bom).expect_err("unterminated flow with BOM");
    assert_eq!(
        err_bom.col,
        SourceMap::new(bad_bom).line_col(err_bom.span.start).col
    );

    // Time budget: an injected clock past the limit stops evaluation with partial results.
    let mut context = ctx();
    context.limits.max_time_ms = 10;
    context.clock = Some(EvalClock::new(|| 50));
    let timed = evaluate_source(
        "filters: 'price > 0'\nviews:\n  - type: table\n    name: V\n    order: [file.name]\n",
        &data_for_timing(),
        &EvaluateOptions::default(),
        &context,
    );
    assert!(timed.partial, "time budget should produce partial results");
}

fn data_for_timing() -> MemoryData {
    memory(vec![note(
        "a.md",
        vec![("price", PropertyValue::Number(1.0))],
        &[],
    )])
}

#[test]
fn req_base_86_filter_row_and_column_size_edits_preserve_other_bytes() {
    let source = "# top comment\nfilters:\n  and:\n    - 'a > 1'\n    - 'b < 2' # keep\nviews:\n  - type: table\n    name: V\n    unknownKey: keep\n    columnSize:\n      note.a: 100\n      note.b: 120\n    order: [note.a, note.b]\n";
    let updated = apply_edit(
        source,
        &EditAction::SetFilterRow {
            target: FilterTarget::Global,
            index: 1,
            expr: "b < 3".to_string(),
        },
    )
    .expect("set row");
    assert!(updated.source.contains("# top comment"));
    assert!(updated.source.contains("# keep"));
    assert!(updated.source.contains("\n    - 'b < 3'"));
    assert!(updated.source.contains("unknownKey: keep"));
    let doc = parse_base_doc(&updated.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert!(matches!(
        doc.filters,
        Some(FilterNode::Group { ref items, .. }) if matches!(&items[1], FilterNode::Expr { expr, .. } if expr == "b < 3")
    ));

    let added = apply_edit(
        source,
        &EditAction::AddFilterRow {
            target: FilterTarget::Global,
            expr: "c == true".to_string(),
            at: Some(0),
        },
    )
    .expect("add row");
    let doc = parse_base_doc(&added.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.filters.as_ref().map(FilterNode::leaf_count), Some(3));
    assert!(added.source.contains("unknownKey: keep"));
    assert!(added.source.contains("# keep"));

    let first_view = "views:\n  - type: table\n    name: V\n    filters: 'x > 0'\n";
    let converted = apply_edit(
        first_view,
        &EditAction::AddFilterRow {
            target: FilterTarget::View(0),
            expr: "y > 0".to_string(),
            at: None,
        },
    )
    .expect("convert string filter");
    let doc = parse_base_doc(&converted.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(
        doc.views[0].filters.as_ref().map(FilterNode::leaf_count),
        Some(2)
    );

    let moved = apply_edit(
        source,
        &EditAction::MoveFilterRow {
            from: FilterTarget::Global,
            index: 0,
            to: FilterTarget::View(0),
            to_index: Some(0),
        },
    )
    .expect("move row across lists");
    let doc = parse_base_doc(&moved.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.filters.as_ref().map(FilterNode::leaf_count), Some(1));
    assert_eq!(
        doc.views[0].filters.as_ref().map(FilterNode::leaf_count),
        Some(1)
    );
    assert!(moved.source.contains("unknownKey: keep"));

    let removed = apply_edit(
        source,
        &EditAction::RemoveFilterRow {
            target: FilterTarget::Global,
            index: 1,
        },
    )
    .expect("remove row");
    let doc = parse_base_doc(&removed.source);
    assert!(!doc.fatal, "{:?}", doc.diagnostics);
    assert_eq!(doc.filters.as_ref().map(FilterNode::leaf_count), Some(1));

    let sized = apply_edit(
        source,
        &EditAction::SetColumnSize {
            view: 0,
            property: "note.a".to_string(),
            width: Some(150.0),
        },
    )
    .expect("resize column");
    assert!(sized.source.contains("note.a: 150"));
    assert!(sized.source.contains("note.b: 120"));
    assert!(sized.source.contains("unknownKey: keep"));
    let doc = parse_base_doc(&sized.source);
    assert_eq!(
        doc.views[0].layout.column_size[0],
        ("note.a".to_string(), 150.0)
    );

    let added_col = apply_edit(
        source,
        &EditAction::SetColumnSize {
            view: 0,
            property: "note.c".to_string(),
            width: Some(80.0),
        },
    )
    .expect("add column width");
    let doc = parse_base_doc(&added_col.source);
    assert_eq!(doc.views[0].layout.column_size.len(), 3);
    assert!(
        doc.views[0]
            .layout
            .column_size
            .iter()
            .any(|(k, v)| k == "note.c" && *v == 80.0)
    );

    let removed_col = apply_edit(
        source,
        &EditAction::SetColumnSize {
            view: 0,
            property: "note.b".to_string(),
            width: None,
        },
    )
    .expect("remove column width");
    let doc = parse_base_doc(&removed_col.source);
    assert_eq!(
        doc.views[0].layout.column_size,
        vec![("note.a".to_string(), 100.0)]
    );
    assert!(removed_col.source.contains("unknownKey: keep"));

    let flow = "filters: {and: ['a', 'b']}\nviews:\n  - type: table\n    name: V\n    columnSize: {note.a: 10}\n";
    let flow_set = apply_edit(
        flow,
        &EditAction::SetFilterRow {
            target: FilterTarget::Global,
            index: 1,
            expr: "c".to_string(),
        },
    )
    .expect("flow row");
    assert!(flow_set.source.contains("and: ['a', \"c\"]"));
    let flow_col = apply_edit(
        flow,
        &EditAction::SetColumnSize {
            view: 0,
            property: "note.b".to_string(),
            width: Some(20.0),
        },
    )
    .expect("flow column size");
    let doc = parse_base_doc(&flow_col.source);
    assert_eq!(doc.views[0].layout.column_size.len(), 2);
}

// ---- Slice 5 hardening and fixture coverage ------------------------------------------------

fn base_fixture_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vaults/base-parity")
}

fn collect_fixture_files(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read fixture dir {}: {e}", dir.display()))
        .map(|e| e.expect("dir entry"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        if path.is_dir() {
            collect_fixture_files(&path, &rel, out);
        } else {
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("read fixture {}: {e}", path.display()));
            out.push((rel, bytes));
        }
    }
}

fn fixture_files() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    collect_fixture_files(&base_fixture_dir(), "", &mut out);
    out
}

struct FixtureSource {
    files: Vec<(String, Vec<u8>)>,
}

impl regolith_markdown_index::IndexSource for FixtureSource {
    fn files(
        &self,
    ) -> Result<Vec<regolith_markdown_index::SourceFile>, regolith_markdown_index::IndexError> {
        Ok(self
            .files
            .iter()
            .enumerate()
            .map(|(i, (path, bytes))| regolith_markdown_index::SourceFile {
                path: path.clone(),
                size: bytes.len() as u64,
                mtime_ns: 1_700_000_000_000_000_000 + i as i128,
                created_ns: Some(1_600_000_000_000_000_000 + i as i128),
            })
            .collect())
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, regolith_markdown_index::IndexError> {
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| regolith_markdown_index::IndexError::NotFound(path.to_string()))
    }
}

/// Verify that reapplying `patches` produces `edited` and that every byte outside the patched
/// ranges is identical to `source` in order.
fn assert_patches_preserve_unrelated(source: &str, edited: &str, patches: &[Patch]) {
    let mut sorted: Vec<&Patch> = patches.iter().collect();
    sorted.sort_by_key(|p| (p.range.start, p.range.end));
    let mut src_pos = 0usize;
    let mut dst_pos = 0usize;
    for patch in &sorted {
        assert!(
            patch.range.start >= src_pos && patch.range.end <= source.len(),
            "overlapping or out-of-range patch {:?}",
            patch.range
        );
        assert!(
            source.is_char_boundary(patch.range.start) && source.is_char_boundary(patch.range.end),
            "patch range not on UTF-8 boundaries: {:?}",
            patch.range
        );
        let untouched = patch.range.start - src_pos;
        assert_eq!(
            &source.as_bytes()[src_pos..patch.range.start],
            &edited.as_bytes()[dst_pos..dst_pos + untouched],
            "unrelated bytes changed before patch {:?}",
            patch.range
        );
        dst_pos += untouched + patch.replacement.len();
        src_pos = patch.range.end;
    }
    assert_eq!(
        &source.as_bytes()[src_pos..],
        &edited.as_bytes()[dst_pos..],
        "unrelated suffix bytes changed"
    );
    assert_eq!(
        apply_patches(source, patches).expect("patches reapply"),
        edited,
        "patches must reproduce the edited source"
    );
}

fn lcg_next(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed >> 33
}

#[test]
fn req_base_70_yaml_expression_fuzz_no_panic() {
    let yaml_corpus = [
        "",
        "\u{feff}",
        "# only a comment\n",
        "views: []\n",
        "views: null\n",
        "views:\n  - type: table\n    order: [a, b\n",
        "a: &x [1, 2]\nk: *x\n",
        "a: !tag x\n",
        "<<: *x\n",
        "a: |\n  block\n",
        "é: [1, {b: [2, 3]}]\n",
        "views:\n  - type: cards\n    cardSize: .nan\n",
        "filters:\n  and:\n    - '1 +'\nviews: []\n",
        "\u{0}\u{1}\u{7f}",
        "a:\n\t- b\n",
        "a: 1\na: 2\n",
        "filters:\n  and: ['a', {or: ['b', 'c']}]\nviews: []\n",
        "views:\n  - type: unknown-plugin\n    plugin: {a: [1, 2]}\n",
    ];
    for text in yaml_corpus {
        let doc = parse_base_doc(text);
        for d in &doc.diagnostics {
            assert!(d.line >= 1 && d.col >= 1, "{text:?}: {d:?}");
        }
        let _ = parse_yaml(text);
    }

    // Node count limit (100,000 nodes) and alias expansion budget (100,000 expanded nodes).
    let mut many_nodes = String::from("a: [");
    let chunk = "0, ".repeat(500);
    for i in 0..201 {
        if i > 0 {
            many_nodes.push('\n');
        }
        many_nodes.push_str(&chunk);
    }
    many_nodes.push_str("0]\n");
    let err = parse_yaml(&many_nodes).expect_err("node budget");
    assert!(
        err.message.contains("node"),
        "expected node budget diagnostic, got {}",
        err.message
    );
    let anchor_items = (0..3_000)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let mut expanded = format!("anchor: &big [{}]\n", anchor_items);
    for i in 0..40 {
        expanded.push_str(&format!("k{i}: *big\n"));
    }
    let err = parse_yaml(&expanded).expect_err("expanded node budget");
    assert!(
        err.message.contains("expansion") || err.message.contains("node"),
        "expected expansion budget diagnostic, got {}",
        err.message
    );

    let yaml_alphabet: Vec<char> = "ab01 \n\r\t-:[]{}'\"\\#&*!|>%é🚀\u{feff}".chars().collect();
    let mut seed = 0x1234_5678_9abc_def0u64;
    for _ in 0..250 {
        let len = (lcg_next(&mut seed) as usize) % 120;
        let mut text = String::new();
        for _ in 0..len {
            let idx = (lcg_next(&mut seed) as usize) % yaml_alphabet.len();
            text.push(yaml_alphabet[idx]);
        }
        let doc = parse_base_doc(&text);
        for d in &doc.diagnostics {
            assert!(d.line >= 1 && d.col >= 1, "{text:?}: {d:?}");
        }
        let _ = parse_yaml(&text);
        let _ = parse_expr(&text);
    }

    let mut row = FileRecord::new("a.md", FileCategory::Note);
    row.properties = vec![
        ("price".to_string(), PropertyValue::Number(2.0)),
        ("name".to_string(), prop_text("Café")),
    ];
    row.tags = vec!["team".to_string()];
    let data = MemoryData::new(1, vec![row]);
    let mut context = EvalContext::fixed(1_700_000_000_000, 0);
    context.limits = EvalLimits {
        max_steps: 20_000,
        max_rows: 10,
        max_recursion: 24,
        max_diagnostics: 20,
        max_time_ms: 1_000,
    };
    let doc = parse_base_doc(empty_source());
    let compiled = compile_doc(&doc, empty_source());
    let snapshot = data.snapshot();
    let expr_corpus = [
        "1 + 2 * 3",
        "'a' + 1",
        "if(true, 1, missing())",
        "[1,2,3].map(value * 2).join(',')",
        "/[a-z]+/gi.matches('ABC')",
        "'abc'.replace(/(a)/, '$1$1')",
        "note.price / 0",
        "null.x.y",
        "missing.property",
        "file.hasTag('team')",
        "date('2026-02-30')",
        "duration('1M 2d').days",
        "image('javascript:alert(1)')",
        "[[1,2],[3]].flat()",
        "{a: 1}.keys()",
        "1 % 0",
        "number('x')",
        "λ",
        "é + 'x'",
        "file('../../etc/passwd')",
        "html('<script>x</script>')",
    ];
    for expr in expr_corpus {
        let _ = parse_expr(expr);
        let _ = eval_expression(expr, &doc, &compiled, &snapshot, &context, Some("a.md"));
    }
    let expr_alphabet: Vec<char> = "abc019 +-*/%<>!=&|?:.,()[]{}'\"\\/#@_λé🚀 \n"
        .chars()
        .collect();
    let mut seed = 0x0f0f_1234_5678_9abcu64;
    for _ in 0..150 {
        let len = (lcg_next(&mut seed) as usize) % 64;
        let mut text = String::new();
        for _ in 0..len {
            let idx = (lcg_next(&mut seed) as usize) % expr_alphabet.len();
            text.push(expr_alphabet[idx]);
        }
        let _ = parse_expr(&text);
        let _ = eval_expression(&text, &doc, &compiled, &snapshot, &context, Some("a.md"));
    }

    let base_corpus = [
        "filters: 'note.price > 0'\nviews:\n  - type: table\n    name: V\n    order: [file.name, note.price]\n",
        "formulas:\n  a: 'b'\n  b: 'a'\nviews:\n  - type: table\n    name: V\n    order: [formula.a]\n",
        "filters: 'true'\nviews:\n  - type: cards\n    name: V\n    cardSize: 1000\n",
        "views:\n  - type: map\n    name: M\n",
        "views:\n  - type: table\n    name: V\n    limit: 0\n    order: [file.name]\n",
    ];
    for source in base_corpus {
        let result = evaluate_source(source, &data, &EvaluateOptions::default(), &context);
        for d in &result.diagnostics {
            assert!(d.line >= 1 && d.col >= 1, "{source:?}: {d:?}");
        }
    }

    let bad_sources = [
        "",
        ":",
        "views:\n  - [",
        "views: []\n",
        "\u{feff}views:\r\n  - type: table\r\n",
    ];
    let actions = [
        EditAction::SetViewLimit {
            view: 0,
            limit: Some(1),
        },
        EditAction::AddView {
            view_type: "table".to_string(),
            name: "Added".to_string(),
            order: None,
            at: None,
        },
        EditAction::SetFormula {
            name: "f".to_string(),
            expr: Some("1".to_string()),
        },
        EditAction::SetFilter {
            target: FilterTarget::Global,
            filter: Some("true".to_string()),
        },
    ];
    for source in bad_sources {
        for action in &actions {
            if let Ok(result) = apply_edit(source, action) {
                let parsed = parse_base_doc(&result.source);
                assert!(
                    !parsed.fatal,
                    "{source:?} + {action:?}: {:?}",
                    parsed.diagnostics
                );
                assert_patches_preserve_unrelated(source, &result.source, &result.patches);
            }
        }
    }

    // Deep expression nesting is refused with a diagnostic rather than exhausting the stack.
    let deep_parens = format!("{}1{}", "(".repeat(200), ")".repeat(200));
    let err = parse_expr(&deep_parens).expect_err("parenthesis depth limit");
    assert!(err.message.contains("deeply"), "{}", err.message);
    let deep_unary = format!("{}true", "!".repeat(200));
    let err = parse_expr(&deep_unary).expect_err("unary depth limit");
    assert!(err.message.contains("deeply"), "{}", err.message);

    // Deterministic seeded random and regex flag validation.
    assert!(eval_value("/a/zz.matches(\"a\")").is_err());
    assert!(eval_value("/a/ii.matches(\"a\")").is_err());
    let first = num(eval_value("random()").expect("random one"));
    let second = num(eval_value("random()").expect("random two"));
    assert_eq!(
        first, second,
        "random() is deterministic for a fixed row seed"
    );
    assert!((0.0..1.0).contains(&first));
}

#[test]
fn req_base_71_patch_generator_never_corrupts_unrelated_bytes() {
    let source = "# header comment\nfilters:\n  and:\n    - 'a > 1'\n    - 'b < 2' # keep filter comment\nformulas:\n  f: '1 + 1' # formula comment\nsummaries:\n  total: 'values.length'\nproperties:\n  note.a:\n    displayName: A\n    pluginExtra: keep-property\nviews:\n  - type: table\n    name: One\n    order: [note.a, note.b]\n    sort:\n      - property: note.a\n        direction: ASC\n        pluginSort: keep-sort\n    groupBy:\n      property: note.a\n      direction: ASC\n      pluginGroup: keep-group\n    groupOrder: [alpha, beta]\n    summaries:\n      note.a: Filled\n    limit: 5\n    rowHeight: short\n    unknownViewKey: keep-view\n  - type: cards\n    name: Cards\n    cardSize: 200\n";

    let actions = [
        EditAction::SetDisplayName {
            property: "price".to_string(),
            display_name: Some("Unit Price".to_string()),
        },
        EditAction::SetDisplayName {
            property: "note.a".to_string(),
            display_name: None,
        },
        EditAction::SetFormula {
            name: "f".to_string(),
            expr: Some("2 + 2".to_string()),
        },
        EditAction::SetFormula {
            name: "f".to_string(),
            expr: None,
        },
        EditAction::SetSummary {
            name: "total".to_string(),
            expr: Some("values.length + 1".to_string()),
        },
        EditAction::SetSummary {
            name: "total".to_string(),
            expr: None,
        },
        EditAction::SetViewName {
            view: 0,
            name: "Renamed View".to_string(),
        },
        EditAction::SetViewType {
            view: 1,
            view_type: "table".to_string(),
        },
        EditAction::AddView {
            view_type: "list".to_string(),
            name: "Added View".to_string(),
            order: Some(vec!["file.name".to_string()]),
            at: Some(1),
        },
        EditAction::RemoveView { view: 1 },
        EditAction::MoveView { from: 0, to: 1 },
        EditAction::SetViewOrder {
            view: 0,
            order: vec!["note.b".to_string(), "note.a".to_string()],
        },
        EditAction::SetViewSort {
            view: 0,
            sort: vec![SortInput::new("note.b", Direction::Desc)],
        },
        EditAction::SetViewSort {
            view: 0,
            sort: Vec::new(),
        },
        EditAction::SetViewGroupBy {
            view: 0,
            group_by: Some(("note.b".to_string(), Direction::Desc)),
        },
        EditAction::SetViewGroupBy {
            view: 0,
            group_by: None,
        },
        EditAction::SetViewGroupOrder {
            view: 0,
            group_order: Some(vec![
                GroupOrderValue::String("alpha".to_string()),
                GroupOrderValue::Null,
                GroupOrderValue::Number(2.0),
                GroupOrderValue::Bool(true),
            ]),
        },
        EditAction::SetViewGroupOrder {
            view: 0,
            group_order: Some(Vec::new()),
        },
        EditAction::SetViewGroupOrder {
            view: 0,
            group_order: None,
        },
        EditAction::SetViewLimit {
            view: 0,
            limit: Some(7),
        },
        EditAction::SetViewLimit {
            view: 0,
            limit: None,
        },
        EditAction::SetViewSummary {
            view: 0,
            property: "note.a".to_string(),
            summary: Some("Unique".to_string()),
        },
        EditAction::SetViewSummary {
            view: 0,
            property: "note.a".to_string(),
            summary: None,
        },
        EditAction::SetViewOption {
            view: 0,
            key: "rowHeight".to_string(),
            value: Some(EditScalar::String("tall".to_string())),
        },
        EditAction::SetViewOption {
            view: 0,
            key: "rowHeight".to_string(),
            value: Some(EditScalar::Number(2.0)),
        },
        EditAction::SetViewOption {
            view: 0,
            key: "rowHeight".to_string(),
            value: None,
        },
        EditAction::SetFilter {
            target: FilterTarget::Global,
            filter: Some("note.a > 0".to_string()),
        },
        EditAction::SetFilter {
            target: FilterTarget::View(0),
            filter: Some("note.b < 10".to_string()),
        },
        EditAction::AddFilterRow {
            target: FilterTarget::Global,
            expr: "note.c == true".to_string(),
            at: Some(0),
        },
        EditAction::SetFilterRow {
            target: FilterTarget::Global,
            index: 1,
            expr: "b < 3".to_string(),
        },
        EditAction::RemoveFilterRow {
            target: FilterTarget::Global,
            index: 1,
        },
        EditAction::MoveFilterRow {
            from: FilterTarget::Global,
            index: 0,
            to: FilterTarget::View(0),
            to_index: Some(0),
        },
        EditAction::SetColumnSize {
            view: 0,
            property: "note.a".to_string(),
            width: Some(150.0),
        },
        EditAction::SetColumnSize {
            view: 0,
            property: "note.a".to_string(),
            width: None,
        },
    ];
    for action in &actions {
        let result =
            apply_edit(source, action).unwrap_or_else(|e| panic!("action {action:?} failed: {e}"));
        assert_patches_preserve_unrelated(source, &result.source, &result.patches);
        let parsed = parse_base_doc(&result.source);
        assert!(!parsed.fatal, "{action:?}: {:?}", parsed.diagnostics);
        assert!(
            result.source.contains("# header comment"),
            "{action:?} lost the header comment"
        );
        assert!(
            result.source.contains("unknownViewKey: keep-view"),
            "{action:?} lost an unknown view key"
        );
        assert!(
            result.source.contains("pluginExtra: keep-property"),
            "{action:?} lost a property config extra key"
        );
    }

    // Sort and groupBy updates preserve unknown fields inside the edited blocks.
    let sorted = apply_edit(
        source,
        &EditAction::SetViewSort {
            view: 0,
            sort: vec![SortInput::new("note.b", Direction::Desc)],
        },
    )
    .expect("sort update");
    assert!(
        sorted.source.contains("pluginSort: keep-sort"),
        "{}",
        sorted.source
    );
    assert!(
        sorted.source.contains("direction: DESC"),
        "{}",
        sorted.source
    );
    let extended = apply_edit(
        source,
        &EditAction::SetViewSort {
            view: 0,
            sort: vec![
                SortInput::new("note.a", Direction::Asc),
                SortInput::new("note.b", Direction::Desc),
            ],
        },
    )
    .expect("sort append");
    assert_patches_preserve_unrelated(source, &extended.source, &extended.patches);
    let extended_doc = parse_base_doc(&extended.source);
    assert_eq!(extended_doc.views[0].sort.len(), 2);
    assert!(extended.source.contains("pluginSort: keep-sort"));
    let shrunk = apply_edit(
        &extended.source,
        &EditAction::SetViewSort {
            view: 0,
            sort: vec![SortInput::new("note.b", Direction::Desc)],
        },
    )
    .expect("sort shrink");
    assert_patches_preserve_unrelated(&extended.source, &shrunk.source, &shrunk.patches);
    let shrunk_doc = parse_base_doc(&shrunk.source);
    assert_eq!(shrunk_doc.views[0].sort.len(), 1);
    assert_eq!(shrunk_doc.views[0].sort[0].property, "note.b");
    assert!(shrunk.source.contains("pluginSort: keep-sort"));
    let grouped = apply_edit(
        source,
        &EditAction::SetViewGroupBy {
            view: 0,
            group_by: Some(("note.b".to_string(), Direction::Desc)),
        },
    )
    .expect("groupBy update");
    assert!(
        grouped.source.contains("pluginGroup: keep-group"),
        "{}",
        grouped.source
    );
    assert!(
        grouped.source.contains("property: note.b"),
        "{}",
        grouped.source
    );
    assert!(
        grouped.source.contains("direction: DESC"),
        "{}",
        grouped.source
    );

    let empty_views = apply_edit(
        "views: []\n",
        &EditAction::AddView {
            view_type: "table".to_string(),
            name: "First".to_string(),
            order: Some(vec!["file.name".to_string()]),
            at: None,
        },
    )
    .expect("add view to empty flow list");
    assert_patches_preserve_unrelated("views: []\n", &empty_views.source, &empty_views.patches);
    let parsed_empty = parse_base_doc(&empty_views.source);
    assert_eq!(parsed_empty.views.len(), 1);
    assert_eq!(parsed_empty.views[0].name, "First");
    assert_eq!(parsed_empty.views[0].order, vec!["file.name"]);

    let flow_source = "filters: {and: ['a', 'b']}\nviews:\n  - type: table\n    name: V\n    sort: [{property: note.a, direction: ASC, pluginSort: keep}]\n    groupBy: {property: note.a, direction: ASC, pluginGroup: keep}\n    columnSize: {note.a: 10}\n";
    let flow_sorted = apply_edit(
        flow_source,
        &EditAction::SetViewSort {
            view: 0,
            sort: vec![SortInput::new("note.b", Direction::Desc)],
        },
    )
    .expect("flow sort update");
    assert!(
        flow_sorted.source.contains("pluginSort: keep"),
        "{}",
        flow_sorted.source
    );
    assert_patches_preserve_unrelated(flow_source, &flow_sorted.source, &flow_sorted.patches);
    let flow_grouped = apply_edit(
        flow_source,
        &EditAction::SetViewGroupBy {
            view: 0,
            group_by: Some(("note.b".to_string(), Direction::Desc)),
        },
    )
    .expect("flow groupBy update");
    assert!(
        flow_grouped.source.contains("pluginGroup: keep"),
        "{}",
        flow_grouped.source
    );
    assert_patches_preserve_unrelated(flow_source, &flow_grouped.source, &flow_grouped.patches);

    // Every clean fixture parses and accepts a minimal edit that touches only its target bytes.
    let skip_parse_failure = ["Malformed.base", "Duplicate.base"];
    let mut checked_base_fixtures = 0usize;
    for (path, bytes) in fixture_files() {
        let is_base = path.to_ascii_lowercase().ends_with(".base");
        if !is_base {
            continue;
        }
        let text = std::str::from_utf8(&bytes)
            .unwrap_or_else(|e| panic!("fixture {path} is not UTF-8: {e}"));
        let doc = parse_base_doc(text);
        if skip_parse_failure.contains(&path.as_str()) {
            assert!(doc.fatal, "{path} should be malformed");
            assert!(
                apply_edit(
                    text,
                    &EditAction::SetViewLimit {
                        view: 0,
                        limit: Some(1),
                    }
                )
                .is_err(),
                "{path} must refuse edits while malformed"
            );
            continue;
        }
        assert!(!doc.fatal, "{path}: {:?}", doc.diagnostics);
        assert_patches_preserve_unrelated(text, &apply_patches(text, &[]).unwrap(), &[]);
        if !doc.views.is_empty() {
            let edited = apply_edit(
                text,
                &EditAction::SetViewLimit {
                    view: 0,
                    limit: Some(7),
                },
            )
            .unwrap_or_else(|e| panic!("edit {path} failed: {e}"));
            assert_patches_preserve_unrelated(text, &edited.source, &edited.patches);
            let parsed = parse_base_doc(&edited.source);
            assert!(!parsed.fatal, "{path}: {:?}", parsed.diagnostics);
            assert_eq!(parsed.views[0].limit, Some(7), "{path}");
            checked_base_fixtures += 1;
        }
        if path == "Windows.base" {
            assert!(text.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]));
            assert!(text.contains("\r\n"));
            let edited = apply_edit(
                text,
                &EditAction::SetViewName {
                    view: 0,
                    name: "Windows Renamed".to_string(),
                },
            )
            .expect("edit BOM/CRLF fixture");
            assert_patches_preserve_unrelated(text, &edited.source, &edited.patches);
            assert!(edited.source.starts_with('\u{feff}'));
            assert!(edited.source.contains("\r\n"));
            assert!(edited.source.contains("name: Windows Renamed"));
        }
    }
    assert!(
        checked_base_fixtures >= 6,
        "expected clean .base fixtures, got {checked_base_fixtures}"
    );
}

#[test]
fn req_base_72_formula_and_filter_budgets_cancel() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let data = memory(vec![
        note(
            "a.md",
            vec![
                ("n", PropertyValue::Number(1.0)),
                ("status", prop_text("active")),
            ],
            &[],
        ),
        note(
            "b.md",
            vec![
                ("n", PropertyValue::Number(2.0)),
                ("status", prop_text("active")),
            ],
            &[],
        ),
    ]);
    let filter_source =
        "filters: 'note.n > 0'\nviews:\n  - type: table\n    name: V\n    order: [file.name]\n";
    let formula_source = "formulas:\n  plus: 'note.n + 1'\nviews:\n  - type: table\n    name: V\n    order: [file.name, formula.plus]\n";

    let cancel = Arc::new(AtomicBool::new(true));
    let mut context = ctx();
    context.cancel = Some(cancel.clone());
    let cancelled_filter =
        evaluate_source(filter_source, &data, &EvaluateOptions::default(), &context);
    assert!(cancelled_filter.partial);
    assert_eq!(cancelled_filter.rows.len(), 0);
    assert!(
        cancelled_filter
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("cancelled"),
        "{:?}",
        cancelled_filter.notice
    );
    let cancelled_formula =
        evaluate_source(formula_source, &data, &EvaluateOptions::default(), &context);
    assert!(cancelled_formula.partial);
    assert!(cancelled_formula.rows.is_empty());

    // Step budget stops a filter and a formula with a partial notice.
    let mut step_ctx = ctx();
    step_ctx.limits = EvalLimits {
        max_steps: 1,
        max_rows: 100,
        max_recursion: 32,
        max_diagnostics: 20,
        max_time_ms: 1_000,
    };
    let step_filter = evaluate_source(filter_source, &data, &EvaluateOptions::default(), &step_ctx);
    assert!(step_filter.partial, "{:?}", step_filter.notice);
    assert!(
        step_filter
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("step budget"),
        "{:?}",
        step_filter.notice
    );
    let step_formula = evaluate_source(
        formula_source,
        &data,
        &EvaluateOptions::default(),
        &step_ctx,
    );
    assert!(step_formula.partial, "{:?}", step_formula.notice);

    // Injected monotonic clock stops work with a time-budget partial result (no real clock read).
    let counter = Arc::new(AtomicU64::new(0));
    let counter_clock = Arc::clone(&counter);
    let mut time_ctx = ctx();
    time_ctx.limits.max_time_ms = 5;
    time_ctx.clock = Some(EvalClock::new(move || {
        counter_clock.fetch_add(1, Ordering::Relaxed)
    }));
    let timed_filter =
        evaluate_source(filter_source, &data, &EvaluateOptions::default(), &time_ctx);
    assert!(timed_filter.partial);
    assert!(counter.load(Ordering::Relaxed) > 0, "clock was consulted");
    assert!(
        timed_filter
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("time budget"),
        "{:?}",
        timed_filter.notice
    );
    let counter = Arc::new(AtomicU64::new(0));
    let counter_clock = Arc::clone(&counter);
    let mut time_ctx = ctx();
    time_ctx.limits.max_time_ms = 5;
    time_ctx.clock = Some(EvalClock::new(move || {
        counter_clock.fetch_add(1, Ordering::Relaxed)
    }));
    let timed_formula = evaluate_source(
        formula_source,
        &data,
        &EvaluateOptions::default(),
        &time_ctx,
    );
    assert!(timed_formula.partial);
    assert!(
        timed_formula
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("time budget"),
        "{:?}",
        timed_formula.notice
    );

    // A custom summary that exceeds the time budget also removes partial and stops cleanly, even
    // when no row work happened first.
    let summary_source = "summaries:\n  slow: 'values.length'\nviews:\n  - type: table\n    name: V\n    order: [file.name]\n    summaries:\n      file.name: slow\n";
    let mut summary_ctx = ctx();
    summary_ctx.limits.max_time_ms = 1;
    summary_ctx.clock = Some(EvalClock::new(|| 100));
    let stopped_summary = evaluate_source(
        summary_source,
        &MemoryData::default(),
        &EvaluateOptions::default(),
        &summary_ctx,
    );
    assert!(stopped_summary.partial, "{:?}", stopped_summary.notice);
    assert!(
        stopped_summary
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("stopped"),
        "{:?}",
        stopped_summary.notice
    );
    assert!(
        stopped_summary
            .diagnostics
            .iter()
            .any(|d| d.message.contains("summary")),
        "{:?}",
        stopped_summary.diagnostics
    );

    // The row cap counts scanned rows, including rows rejected by a filter, and marks partial.
    let many = MemoryData::new(
        1,
        (0..10)
            .map(|i| {
                note(
                    &format!("n{i}.md"),
                    vec![("n", PropertyValue::Number(0.0))],
                    &[],
                )
            })
            .collect(),
    );
    let mut cap_ctx = ctx();
    cap_ctx.limits.max_rows = 4;
    let capped = evaluate_source(
        "filters: 'note.n > 5'\nviews:\n  - type: table\n    name: V\n    order: [file.name]\n",
        &many,
        &EvaluateOptions::default(),
        &cap_ctx,
    );
    assert!(capped.partial);
    assert!(capped.rows.is_empty());
    assert!(
        capped.notice.as_deref().unwrap_or("").contains("row limit"),
        "{:?}",
        capped.notice
    );
}

#[test]
fn req_base_73_large_group_and_summary_counts() {
    let total = 4_000usize;
    let mut files = Vec::with_capacity(total);
    for i in 0..total {
        let status = if i % 4 == 0 {
            "archived"
        } else if i % 2 == 0 {
            "draft"
        } else {
            "active"
        };
        let mut rec = note(
            &format!("notes/{i:05}.md"),
            vec![
                ("status", prop_text(status)),
                ("price", PropertyValue::Number((i % 10) as f64)),
            ],
            &[],
        );
        rec.mtime_ns = 1_700_000_000_000_000_000 + i as i128;
        files.push(rec);
    }
    let active_count = (0..total).filter(|i| *i % 2 == 1).count();
    let draft_count = (0..total).filter(|i| *i % 2 == 0 && *i % 4 != 0).count();
    let data = MemoryData::new(9, files);

    let grouped_source = "views:\n  - type: table\n    name: Grouped\n    order: [file.name, note.status, note.price]\n    groupBy:\n      property: note.status\n      direction: ASC\n    groupOrder: [active, draft, missing, null]\n    summaries:\n      note.price: Sum\n      note.status: Filled\n    limit: 150\n";
    let result = evaluate_source(grouped_source, &data, &EvaluateOptions::default(), &ctx());
    assert!(!result.fatal, "{:?}", result.diagnostics);
    assert_eq!(result.total_matched, total);
    assert_eq!(result.visible_count, 150);
    assert_eq!(result.rows.len(), 150);
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains(&format!("Showing 150 of {}", active_count + draft_count))
    );
    assert!(result.rows.iter().all(|r| r.path.starts_with("notes/")));
    assert!(result.rows.iter().all(|r| {
        r.value("note.status")
            .map(|c| c.display() == "active")
            .unwrap_or(false)
    }));
    let labels: Vec<&str> = result.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["active", "missing", "None"],
        "{:?}",
        result.groups
    );
    assert_eq!(result.groups[0].rows.len(), 150);
    assert_eq!(result.groups[1].rows.len(), 0);
    assert!(result.groups[1].explicit_empty);
    assert!(result.groups[2].explicit_empty);
    let expected_sum: f64 = (0..total)
        .filter(|i| *i % 2 == 1)
        .take(150)
        .map(|i| (i % 10) as f64)
        .sum();
    let overall_price = result
        .summaries
        .iter()
        .find(|s| s.property == "note.price")
        .expect("overall price summary");
    assert_eq!(num(overall_price.cell.value.clone()), expected_sum);
    let overall_status = result
        .summaries
        .iter()
        .find(|s| s.property == "note.status")
        .expect("overall status summary");
    assert_eq!(num(overall_status.cell.value.clone()), 150.0);
    let active_summary = result.groups[0]
        .summaries
        .iter()
        .find(|s| s.property == "note.price")
        .expect("active sum");
    assert_eq!(num(active_summary.cell.value.clone()), expected_sum);
    let empty_status = result.groups[1]
        .summaries
        .iter()
        .find(|s| s.property == "note.status")
        .expect("empty group filled");
    assert_eq!(num(empty_status.cell.value.clone()), 0.0);

    let all_groups_source = "views:\n  - type: table\n    name: AllGroups\n    order: [file.name, note.status, note.price]\n    groupBy:\n      property: note.status\n      direction: ASC\n    summaries:\n      note.price: Sum\n";
    let all_groups = evaluate_source(
        all_groups_source,
        &data,
        &EvaluateOptions::default(),
        &ctx(),
    );
    assert_eq!(all_groups.rows.len(), total);
    let labels: Vec<&str> = all_groups.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, vec!["active", "archived", "draft"]);
    let active_group = all_groups
        .groups
        .iter()
        .find(|g| g.label == "active")
        .unwrap();
    assert_eq!(active_group.rows.len(), active_count);
    let draft_group = all_groups
        .groups
        .iter()
        .find(|g| g.label == "draft")
        .unwrap();
    assert_eq!(draft_group.rows.len(), draft_count);
    let all_sum = all_groups
        .summaries
        .iter()
        .find(|s| s.property == "note.price")
        .unwrap();
    let expected_all: f64 = (0..total).map(|i| (i % 10) as f64).sum();
    assert_eq!(num(all_sum.cell.value.clone()), expected_all);

    let hidden_source = "views:\n  - type: table\n    name: Hidden\n    order: [file.name, note.status]\n    groupBy:\n      property: note.status\n      direction: ASC\n    groupOrder: []\n";
    let hidden = evaluate_source(hidden_source, &data, &EvaluateOptions::default(), &ctx());
    assert_eq!(hidden.rows.len(), 0);
    assert!(hidden.groups.is_empty());
}

#[test]
fn req_base_74_unicode_filename_property_link_cases() {
    let fixture_files = fixture_files();
    let mut index = regolith_markdown_index::open_index(
        Box::new(FixtureSource {
            files: fixture_files.clone(),
        }),
        &regolith_markdown_index::IndexOptions::default(),
    )
    .expect("open fixture index");
    index.reconcile().expect("reconcile fixture index");
    let data = IndexBaseData::new(index.as_ref());

    // Evaluate the real Board.base fixture through IndexBaseData.
    let board_text = fixture_files
        .iter()
        .find(|(p, _)| p == "Board.base")
        .map(|(_, b)| std::str::from_utf8(b).expect("Board.base utf8"))
        .expect("Board.base fixture");
    let board = evaluate_source(board_text, &data, &EvaluateOptions::default(), &ctx());
    assert!(!board.fatal, "{:?}", board.diagnostics);
    assert!(!board.has_errors(), "{:?}", board.diagnostics);
    let paths: Vec<&str> = board.rows.iter().map(|r| r.path.as_str()).collect();
    for expected in [
        "Notes/Welcome.md",
        "Notes/Projects.md",
        "Notes/Unicode café.md",
        "Notes/Bob.md",
    ] {
        assert!(
            paths.contains(&expected),
            "{expected} missing from {paths:?}"
        );
    }
    assert!(
        !paths.contains(&"Notes/Alice.md"),
        "archived note is filtered out"
    );
    let welcome = row_for(&board, "Notes/Welcome.md");
    assert_eq!(
        welcome.value("formula.label").expect("label").display(),
        "active / Welcome"
    );
    let detail_source = "views:\n  - type: table\n    name: Detail\n    order: [file.name, note.cover, note.numbers, note.mixed, note.nested, note.author, note.updated]\n";
    let details = evaluate_source(detail_source, &data, &EvaluateOptions::default(), &ctx());
    assert!(!details.fatal, "{:?}", details.diagnostics);
    match &row_for(&details, "Notes/Welcome.md")
        .value("note.cover")
        .expect("cover cell")
        .value
    {
        Value::Link(link) => assert_eq!(link.target, "Files/pixel.svg"),
        other => panic!("cover should be Link, got {other:?}"),
    }
    let projects = row_for(&details, "Notes/Projects.md");
    match &projects.value("note.numbers").expect("numbers").value {
        Value::List(items) => {
            assert_eq!(items.len(), 3);
            assert_eq!(items[0], Value::Number(1.0));
            assert_eq!(items[1], Value::Number(2.5));
            assert_eq!(items[2], Value::Number(3.0));
        }
        other => panic!("numbers should be a numeric list, got {other:?}"),
    }
    match &projects.value("note.mixed").expect("mixed").value {
        Value::List(items) => {
            assert_eq!(items[0], Value::Number(1.0));
            assert_eq!(items[1], Value::String("two".to_string()));
            assert_eq!(items[2], Value::Bool(true));
            assert!(matches!(&items[3], Value::Date(_)), "{:?}", items[3]);
        }
        other => panic!("mixed should be a typed list, got {other:?}"),
    }
    match &projects.value("note.nested").expect("nested").value {
        Value::Object(fields) => {
            let level = fields
                .iter()
                .find(|(k, _)| k == "level")
                .map(|(_, v)| v)
                .expect("level");
            assert_eq!(level, &Value::Number(2.0));
            let owner = fields
                .iter()
                .find(|(k, _)| k == "owner")
                .map(|(_, v)| v)
                .expect("owner");
            assert!(matches!(owner, Value::Link(_)), "{owner:?}");
            let due = fields
                .iter()
                .find(|(k, _)| k == "due")
                .map(|(_, v)| v)
                .expect("due");
            assert!(matches!(due, Value::Date(_)), "{due:?}");
            let list = fields
                .iter()
                .find(|(k, _)| k == "list")
                .map(|(_, v)| v)
                .expect("list");
            assert!(matches!(list, Value::List(_)), "{list:?}");
        }
        other => panic!("nested should be an object, got {other:?}"),
    }
    match &projects.value("note.author").expect("author").value {
        Value::Link(link) => assert_eq!(link.target, "Alice"),
        other => panic!("author should be Link, got {other:?}"),
    }
    assert!(matches!(
        &projects.value("note.updated").expect("updated").value,
        Value::Date(_)
    ));

    // Evaluate the all-files fixture: files of every kind, ctime from index, backlinks including
    // frontmatter links and links to attachments/base files.
    let all_text = fixture_files
        .iter()
        .find(|(p, _)| p == "AllFiles.base")
        .map(|(_, b)| std::str::from_utf8(b).expect("AllFiles.base utf8"))
        .expect("AllFiles.base fixture");
    let all = evaluate_source(all_text, &data, &EvaluateOptions::default(), &ctx());
    assert!(!all.fatal, "{:?}", all.diagnostics);
    let all_paths: Vec<&str> = all.rows.iter().map(|r| r.path.as_str()).collect();
    for expected in [
        "Board.base",
        "Uppercase.BASE",
        "Files/pixel.svg",
        "Notes/Welcome.md",
        "Notes/Unicode café.md",
    ] {
        assert!(
            all_paths.contains(&expected),
            "{expected} missing from {all_paths:?}"
        );
    }
    let base_row = row_for(&all, "Board.base");
    assert_eq!(
        str_value(base_row.value("file.ext").expect("ext").value.clone()),
        "base"
    );
    let base_backlinks = match &base_row
        .value("file.backlinks")
        .expect("base backlinks")
        .value
    {
        Value::List(items) => items.len(),
        other => panic!("base backlinks list expected, got {other:?}"),
    };
    assert!(base_backlinks >= 1, "links to a base file create backlinks");
    assert_eq!(
        str_value(
            row_for(&all, "Uppercase.BASE")
                .value("file.ext")
                .expect("ext")
                .value
                .clone()
        ),
        "base"
    );
    let pixel = row_for(&all, "Files/pixel.svg");
    assert_eq!(
        str_value(pixel.value("file.ext").expect("ext").value.clone()),
        "svg"
    );
    let backlinks = match &pixel.value("file.backlinks").expect("backlinks").value {
        Value::List(items) => items.len(),
        other => panic!("backlinks list expected, got {other:?}"),
    };
    assert!(
        backlinks >= 2,
        "frontmatter cover links create backlinks: {backlinks}"
    );
    let created_ok = matches!(
        &pixel.value("file.ctime").expect("ctime").value,
        Value::Date(_)
    );
    assert!(created_ok);
    let welcome_backlinks = row_for(&all, "Notes/Welcome.md");
    let welcome_backlink_count = match &welcome_backlinks
        .value("file.backlinks")
        .expect("welcome backlinks")
        .value
    {
        Value::List(items) => items.len(),
        other => panic!("backlinks list expected, got {other:?}"),
    };
    assert!(welcome_backlink_count >= 1);
    let projects_links = match &row_for(&all, "Notes/Projects.md")
        .value("file.links")
        .expect("projects links")
        .value
    {
        Value::List(items) => items.len(),
        other => panic!("links list expected, got {other:?}"),
    };
    assert!(
        projects_links >= 3,
        "frontmatter and body links are included: {projects_links}"
    );

    // Unicode filenames, property keys, links, tags and folder matching in expressions.
    let mut unicode = note(
        "Notes/Élève.md",
        vec![
            ("total pages", PropertyValue::Number(42.0)),
            ("clé", prop_text("valeur")),
            ("emoji 🚀", prop_text("yes")),
            ("author", prop_text("[[Notes/Alice]]")),
            ("self_link", prop_text("[[Notes/Élève]]")),
            ("title", prop_text("Élève")),
        ],
        &["Équipe/été"],
    );
    unicode.properties.push((
        "nums".to_string(),
        PropertyValue::TypedList(vec![
            PropertyValue::Number(1.0),
            PropertyValue::Checkbox(true),
            PropertyValue::Date("2026-01-02".to_string()),
        ]),
    ));
    let alice = note("Notes/Alice.md", vec![("title", prop_text("Alice"))], &[]);
    let mut link_from = note("Notes/Author.md", vec![], &[]);
    link_from.links.push(LinkTarget {
        target_text: "Élève".to_string(),
        resolved: Some("Notes/Élève.md".to_string()),
        embed: false,
        fragment: None,
        display: None,
    });
    let unicode_data = MemoryData::new(3, vec![unicode, alice, link_from]);
    let unicode_ctx = ctx_with(Some("Notes/Élève.md"));
    let eval = |expr: &str| {
        eval_on(
            empty_source(),
            Some("Notes/Élève.md"),
            expr,
            &unicode_data,
            &unicode_ctx,
        )
        .unwrap_or_else(|e| panic!("{expr}: {e}"))
    };
    assert_eq!(str_value(eval("file.name")), "Élève.md");
    assert_eq!(str_value(eval("file.basename")), "Élève");
    assert_eq!(str_value(eval("file.folder")), "Notes");
    assert_eq!(num(eval("note[\"total pages\"]")), 42.0);
    assert_eq!(str_value(eval("note.clé")), "valeur");
    assert_eq!(str_value(eval("note[\"emoji 🚀\"]")), "yes");
    assert_eq!(num(eval("note[\"total pages\"] + 1")), 43.0);
    assert!(bool_value(eval("note.self_link == this")));
    assert!(bool_value(eval("note.author == file(\"Notes/Alice.md\")")));
    assert!(!bool_value(eval("note.author == this")));
    assert!(bool_value(eval("file.hasTag(\"équipe\")")));
    assert!(bool_value(eval("file.hasTag(\"Équipe/été\")")));
    assert!(!bool_value(eval("file.hasTag(\"missing\")")));
    assert!(bool_value(eval("file.hasTag(\"missing\", \"équipe\")")));
    assert!(bool_value(eval("file.inFolder(\"notes\")")));
    assert!(!bool_value(eval("file.inFolder(\"elsewhere\")")));
    assert!(bool_value(eval(
        "file.properties.keys().contains(\"total pages\")"
    )));
    assert!(bool_value(eval("note.keys().contains(\"emoji 🚀\")")));
    assert_eq!(num(eval("note.nums.length")), 3.0);
    assert!(matches!(eval("note.nums[0]"), Value::Number(_)));
    assert!(matches!(eval("note.nums[2]"), Value::Date(_)));
    assert!(bool_value(eval(
        "file(\"Notes/Élève.md\").name == file.name"
    )));
    assert!(eval_value("image(\"C:\\\\Windows\\\\x.png\").toString()").is_err());
    assert!(bool_value(eval(
        "file.hasTag(\"missing\").isType(\"bool\")"
    )));

    // Link equality across path-qualified unresolved links and diacritic-insensitive search.
    let source =
        "views:\n  - type: table\n    name: V\n    order: [file.name, note.title, note.nums]\n";
    let found = evaluate_source(
        source,
        &unicode_data,
        &EvaluateOptions {
            view: None,
            search: Some("eleve".to_string()),
        },
        &ctx(),
    );
    assert_eq!(found.rows.len(), 1);
    assert_eq!(found.rows[0].path, "Notes/Élève.md");
    let found_cyrillic = {
        let rec = note("Notes/Ёлка.md", vec![("title", prop_text("Ёлка"))], &[]);
        let d = MemoryData::new(1, vec![rec]);
        evaluate_source(
            source,
            &d,
            &EvaluateOptions {
                view: None,
                search: Some("елка".to_string()),
            },
            &ctx(),
        )
    };
    assert_eq!(found_cyrillic.rows.len(), 1);
    let found_greek = {
        let rec = note("Notes/Άλφα.md", vec![("title", prop_text("Άλφα"))], &[]);
        let d = MemoryData::new(1, vec![rec]);
        evaluate_source(
            source,
            &d,
            &EvaluateOptions {
                view: None,
                search: Some("αλφα".to_string()),
            },
            &ctx(),
        )
    };
    assert_eq!(found_greek.rows.len(), 1);

    // Unicode and special characters in view/property edits round-trip through the parser.
    let edit_source = "views:\n  - type: table\n    name: \"Équipe 🚀\"\n    order: [file.name]\n";
    let edited = apply_edit(
        edit_source,
        &EditAction::SetViewName {
            view: 0,
            name: "Équipe 日本語".to_string(),
        },
    )
    .expect("unicode edit");
    assert_patches_preserve_unrelated(edit_source, &edited.source, &edited.patches);
    let doc = parse_base_doc(&edited.source);
    assert_eq!(doc.views[0].name, "Équipe 日本語");
    let escaped = apply_edit(
        &edited.source,
        &EditAction::SetViewName {
            view: 0,
            name: "quote \" and\nnewline".to_string(),
        },
    )
    .expect("quoted unicode edit");
    let doc = parse_base_doc(&escaped.source);
    assert_eq!(doc.views[0].name, "quote \" and\nnewline");
}
