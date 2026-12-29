//! Acceptance tests for Bases Slice 4 integration in notes: inline `base` fences and `.base`
//! embeds (`req_base_60`, `61`, `62`, `66`, `67`).
//! licence: AGPL-3.0-or-later (D102, D369).

use std::sync::Arc;
use std::time::{Duration, Instant};

use regolith_markdown_app_ui::basetab::{BaseTab, ParsedBaseEmbed, parse_base_embed};
use regolith_markdown_app_ui::blockviews::{
    BASE_EMBED_MAX_DEPTH, BASE_KIND, BaseEmbedResolution, BlockViews, CardAction, DRAWN_KINDS,
    base_block_output, base_embed_ambiguous_reason, base_embed_depth_allows,
    base_embed_missing_reason, base_embed_model, base_eval_context, drawn_blocks_in,
    evaluate_base_source, is_drawn_kind, resolve_base_embed,
};
use regolith_markdown_base::{
    EvalContext, FileCategory, FileRecord, LinkTarget, MemoryData, ViewSurface,
};
use regolith_markdown_blocks::BlockOutput;
use regolith_markdown_blocks::query::RowTarget;
use regolith_markdown_editor_core::{DecorationKind, Selection, WidgetKind, new_editor};
use regolith_markdown_syntax::{ParseOptions, PropertyValue, find_blocks, parse};
use regolith_markdown_vault_core::VaultPath;

const NOW_MS: i64 = 1_790_000_000_000;

fn note(path: &str, title: &str, status: &str, links_to: &[&str]) -> FileRecord {
    let mut record = FileRecord::new(path, FileCategory::Note);
    record.properties = vec![
        ("title".to_string(), PropertyValue::Text(title.to_string())),
        (
            "status".to_string(),
            PropertyValue::Text(status.to_string()),
        ),
    ];
    for target in links_to {
        record.links.push(LinkTarget {
            target_text: target.trim_end_matches(".md").to_string(),
            resolved: Some((*target).to_string()),
            embed: false,
            fragment: None,
            display: None,
        });
    }
    record
}

fn base_data(version: u64, beta_status: &str) -> MemoryData {
    let alpha = note("notes/Alpha.md", "Alpha", "open", &["Context.md"]);
    let beta = note("notes/Beta.md", "Beta", beta_status, &["Other.md"]);
    let context = note("Context.md", "Context", "open", &[]);
    let other = note("Other.md", "Other", "open", &[]);
    let base = FileRecord::new("Board.base", FileCategory::Base);
    let mut data = MemoryData::new(version, vec![alpha, beta, context, other, base]);
    data.compute_backlinks();
    data
}

const BOARD: &str = "filters: 'file.hasLink(this)'\nviews:\n  - type: table\n    name: Linked\n    order: [file.name, title]\n  - type: cards\n    name: Cards\n    order: [file.name, title]\n  - type: list\n    name: List\n    order: [file.name, title]\n  - type: kanban\n    name: Board\n    order: [file.name, title]\n    groupBy:\n      property: status\n      direction: ASC\n";

fn wait_for(
    views: &mut BlockViews,
    id: &str,
    done: impl Fn(&regolith_markdown_app_ui::blockviews::CardState) -> bool,
) -> regolith_markdown_app_ui::blockviews::CardState {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        views.pump(Instant::now());
        if let Some(card) = views.card(id)
            && done(card)
        {
            return card.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the card never reached the state asked for"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn req_base_60_inline_base_fence_evaluates_in_note_context() {
    let data = base_data(1, "open");
    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    views.set_base_data(Some(Arc::new(data.clone())));
    views.set_this_path(Some("Context.md".to_string()));
    let id = views
        .request(BASE_KIND, BOARD, 600)
        .expect("an inline base fence is drawn in place");
    assert!(views.wants_data());
    assert!(views.wants_base_data());
    views.take_new_requests();
    let card = wait_for(&mut views, &id, |card| card.ready && !card.refreshing);
    assert_eq!(card.role, "table");
    assert!(
        card.alt.contains("Base view Linked"),
        "the card names the evaluated view: {}",
        card.alt
    );
    assert_eq!(
        card.rows.len(),
        1,
        "only Alpha links to the containing note"
    );
    assert!(
        card.rows[0].cells.iter().any(|cell| cell.contains("Alpha")),
        "the row names the matching note: {:?}",
        card.rows[0].cells
    );
    assert_eq!(
        card.rows[0].open,
        Some(CardAction::Open(RowTarget::Note {
            path: "notes/Alpha.md".to_string()
        })),
        "a base row is a clickable note target"
    );

    // A note that no row links to still evaluates safely, with the empty state.
    let empty = "filters: 'file.name == \"missing.md\"'\nviews:\n  - type: table\n    name: Empty\n    order: [file.name]\n";
    let empty_id = views
        .request(BASE_KIND, empty, 600)
        .expect("an empty inline base still draws a card");
    views.take_new_requests();
    let empty_card = wait_for(&mut views, &empty_id, |card| card.ready && !card.refreshing);
    assert_eq!(empty_card.rows.len(), 1);
    assert!(
        empty_card.rows[0]
            .cells
            .iter()
            .any(|cell| cell.contains("No rows")),
        "the empty state is a readable row: {:?}",
        empty_card.rows[0].cells
    );

    // Malformed YAML becomes a readable error card, never a panic.
    let broken = "views:\n  - name: broken\n    order: [unclosed\n";
    let broken_id = views
        .request(BASE_KIND, broken, 600)
        .expect("a malformed base still gets an error card");
    views.take_new_requests();
    let error_card = wait_for(&mut views, &broken_id, |card| {
        card.ready && !card.refreshing
    });
    assert_eq!(error_card.role, "alert");
    assert!(
        error_card.alt.to_ascii_lowercase().contains("error"),
        "the error card explains itself: {}",
        error_card.alt
    );
    assert!(error_card.rows.is_empty());

    // Direct conversion keeps the same error/empty contract for callers that do not wait.
    let direct = base_block_output(BOARD, Some(&data), Some("Context.md"), NOW_MS);
    assert!(matches!(direct, BlockOutput::Query(_)));
    let error = base_block_output(broken, Some(&data), Some("Context.md"), NOW_MS);
    assert!(matches!(error, BlockOutput::Error(_)));
    let no_data = base_block_output(BOARD, None, Some("Context.md"), NOW_MS);
    assert!(matches!(no_data, BlockOutput::Error(_)));
}

#[test]
fn req_base_61_base_embed_first_view_and_fragment() {
    let data = base_data(1, "open");
    let parsed = parse_base_embed("Board.base#Cards|480x320");
    assert_eq!(
        parsed,
        ParsedBaseEmbed {
            target: "Board.base".to_string(),
            fragment: Some("Cards".to_string()),
            width: Some(480.0),
            height: Some(320.0),
        }
    );

    // No fragment selects the first view.
    let first = base_embed_model("Board.base", Some("Context.md"), None, BOARD, &data, NOW_MS)
        .expect("the first view evaluates");
    assert_eq!(first.view_name, "Linked");
    assert_eq!(first.view_kind, "table");
    assert_eq!(first.visible_count, 1);
    assert_eq!(first.rows.len(), 1);
    assert_eq!(first.rows[0].target.as_deref(), Some("notes/Alpha.md"));
    assert!(
        first.rows[0]
            .cells
            .iter()
            .any(|cell| cell.contains("Alpha"))
    );

    // A fragment selects the named view, case-insensitively, with the other surfaces.
    let cards = base_embed_model(
        "Board.base",
        Some("Context.md"),
        parsed.fragment.as_deref(),
        BOARD,
        &data,
        NOW_MS,
    )
    .expect("the Cards fragment evaluates");
    assert_eq!(cards.view_name, "Cards");
    assert_eq!(cards.view_kind, "cards");
    assert!(cards.columns.iter().any(|column| column == "Title"));
    assert_eq!(cards.rows[0].target.as_deref(), Some("notes/Alpha.md"));

    let list = base_embed_model(
        "Board.base",
        Some("Context.md"),
        Some("list"),
        BOARD,
        &data,
        NOW_MS,
    )
    .expect("the List fragment evaluates");
    assert_eq!(list.view_name, "List");
    assert_eq!(list.view_kind, "list");
    assert_eq!(list.rows[0].target.as_deref(), Some("notes/Alpha.md"));
    assert!(list.rows[0].cells[0].contains("Alpha"));

    // An unknown fragment falls back to the first view and carries a readable notice.
    let missing = base_embed_model(
        "Board.base",
        Some("Context.md"),
        Some("Nope"),
        BOARD,
        &data,
        NOW_MS,
    )
    .expect("an unknown fragment still shows the default view");
    assert_eq!(missing.view_name, "Linked");
    assert!(
        missing
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("was not found")),
        "the notice names the missing view: {:?}",
        missing.notice
    );
}

#[test]
fn req_base_62_base_embed_size_depth_missing_and_refresh() {
    // Sizing: bare, width-only and width x height forms.
    let bare = parse_base_embed("Board.base");
    assert_eq!((bare.width, bare.height), (None, None));
    let width_only = parse_base_embed("Board.base|420");
    assert_eq!((width_only.width, width_only.height), (Some(420.0), None));
    let both = parse_base_embed("Board.base#View|480x320");
    assert_eq!((both.width, both.height), (Some(480.0), Some(320.0)));
    let invalid = parse_base_embed("Board.base|wide");
    assert_eq!((invalid.width, invalid.height), (None, None));

    // Depth cap matches the canvas embed's exclusive cap of 3.
    assert_eq!(BASE_EMBED_MAX_DEPTH, 3);
    assert!(base_embed_depth_allows(0));
    assert!(base_embed_depth_allows(1));
    assert!(base_embed_depth_allows(2));
    assert!(!base_embed_depth_allows(3));
    assert!(!base_embed_depth_allows(9));

    // Missing, ambiguous and unique resolution, pure over the file list.
    let files: Vec<VaultPath> = [
        "Board.base",
        "sub/Other.base",
        "a/Dup.base",
        "b/Dup.base",
        "Board.md",
    ]
    .iter()
    .map(|path| VaultPath::new(path).expect("vault path"))
    .collect();
    assert_eq!(
        resolve_base_embed(&files, "Board.base"),
        BaseEmbedResolution::Found(VaultPath::new("Board.base").unwrap())
    );
    assert_eq!(
        resolve_base_embed(&files, "Other.base"),
        BaseEmbedResolution::Found(VaultPath::new("sub/Other.base").unwrap())
    );
    match resolve_base_embed(&files, "Dup.base") {
        BaseEmbedResolution::Ambiguous { matches, .. } => {
            assert_eq!(
                matches,
                vec!["a/Dup.base".to_string(), "b/Dup.base".to_string()]
            );
        }
        other => panic!("ambiguous base name resolved as {other:?}"),
    }
    assert_eq!(
        resolve_base_embed(&files, "Missing.base"),
        BaseEmbedResolution::Missing
    );
    assert!(base_embed_missing_reason("Missing.base").contains("Missing.base"));
    let ambiguous_reason =
        base_embed_ambiguous_reason("Dup.base", &["a/Dup.base".into(), "b/Dup.base".into()]);
    assert!(
        ambiguous_reason.contains("Dup.base")
            && ambiguous_reason.contains("a/Dup.base")
            && ambiguous_reason.contains("b/Dup.base")
    );

    // Base-error placeholder: a malformed base refuses to evaluate with a readable reason.
    let data = base_data(1, "open");
    let broken = "views:\n  - name: broken\n    order: [unclosed\n";
    let failure = base_embed_model(
        "Board.base",
        Some("Context.md"),
        None,
        broken,
        &data,
        NOW_MS,
    )
    .expect_err("malformed base YAML is a base error, not a panic");
    assert!(
        failure.reason().to_ascii_lowercase().contains("line"),
        "the error names its source position: {}",
        failure.reason()
    );

    // Refresh: the model follows changed data and changed source on the next evaluation.
    let open_source = "filters: 'status == \"open\"'\nviews:\n  - type: table\n    name: Open\n    order: [file.name]\n";
    let first = base_embed_model(
        "Board.base",
        Some("Context.md"),
        None,
        open_source,
        &data,
        NOW_MS,
    )
    .expect("open rows");
    assert_eq!(first.visible_count, 4);

    let closed_data = base_data(2, "done");
    let after_data = base_embed_model(
        "Board.base",
        Some("Context.md"),
        None,
        open_source,
        &closed_data,
        NOW_MS,
    )
    .expect("refreshed rows");
    assert_eq!(after_data.visible_count, 3);
    assert!(
        after_data
            .rows
            .iter()
            .all(|row| row.target.as_deref() != Some("notes/Beta.md"))
    );

    let changed_source = "filters: 'status == \"done\"'\nviews:\n  - type: table\n    name: Done\n    order: [file.name]\n";
    let after_source = base_embed_model(
        "Board.base",
        Some("Context.md"),
        None,
        changed_source,
        &closed_data,
        NOW_MS,
    )
    .expect("refreshed source");
    assert_eq!(after_source.view_name, "Done");
    assert_eq!(after_source.rows.len(), 1);
    assert_eq!(
        after_source.rows[0].target.as_deref(),
        Some("notes/Beta.md")
    );

    // Inline base cards resubmit when the base snapshot version changes, keeping the old drawing
    // until the new one arrives and then showing the new rows.
    let mut views = BlockViews::new("light", Duration::from_secs(30), 16);
    views.set_base_data(Some(Arc::new(data)));
    views.set_this_path(Some("Context.md".to_string()));
    let id = views
        .request(BASE_KIND, open_source, 600)
        .expect("inline base");
    views.take_new_requests();
    let before = wait_for(&mut views, &id, |card| card.ready && !card.refreshing);
    assert_eq!(before.rows.len(), 4, "four open notes before the change");
    views.set_base_data(Some(Arc::new(closed_data)));
    assert_eq!(views.base_data_version(), Some(2));
    views.sync_queries();
    let after = wait_for(&mut views, &id, |card| {
        card.ready && !card.refreshing && card.rows.len() == 3
    });
    assert_eq!(after.rows.len(), 3, "the closed note left the card");
}

#[test]
fn req_base_66_this_context_tab_embed_inline() {
    let data = base_data(1, "open");
    let context_source =
        "views:\n  - type: table\n    name: View\n    order: [file.name, this.file.path]\n";
    let path_of_row = |row: &regolith_markdown_base::ResultRow| -> String {
        row.value("this.file.path")
            .map(|cell| cell.display())
            .unwrap_or_default()
    };

    // In a Base tab, `this` is the base file itself.
    let mut tab = BaseTab::open(VaultPath::new("Board.base").unwrap(), context_source);
    let tab_ctx = base_eval_context(Some("Board.base"), NOW_MS);
    let tab_result = tab.evaluate(&data, &tab_ctx);
    assert!(
        !tab_result.rows.is_empty(),
        "the tab view evaluates the vault"
    );
    assert!(
        tab_result
            .rows
            .iter()
            .all(|row| path_of_row(row) == "Board.base"),
        "tab `this` is the base file"
    );

    // Inline `base` block and `.base` embed: `this` is the containing note.
    let (inline_result, inline_surface) =
        evaluate_base_source(context_source, None, &data, Some("Context.md"), NOW_MS)
            .expect("inline context evaluates");
    assert!(matches!(inline_surface, ViewSurface::Table(_)));
    assert!(!inline_result.rows.is_empty());
    assert!(
        inline_result
            .rows
            .iter()
            .all(|row| path_of_row(row) == "Context.md"),
        "inline `this` is the containing note"
    );
    let embed = base_embed_model(
        "Board.base",
        Some("Other.md"),
        None,
        context_source,
        &data,
        NOW_MS,
    )
    .expect("embed context evaluates");
    assert_eq!(embed.this_path.as_deref(), Some("Other.md"));
    assert!(
        embed
            .rows
            .iter()
            .all(|row| { row.cells.iter().any(|cell| cell == "Other.md") }),
        "embed `this` is the embedding note"
    );

    // The same base filtered by `file.hasLink(this)` changes its rows with the context file.
    let linked_to_context =
        base_embed_model("Board.base", Some("Context.md"), None, BOARD, &data, NOW_MS)
            .expect("context rows");
    assert_eq!(linked_to_context.visible_count, 1);
    assert_eq!(
        linked_to_context.rows[0].target.as_deref(),
        Some("notes/Alpha.md")
    );
    let linked_to_other =
        base_embed_model("Board.base", Some("Other.md"), None, BOARD, &data, NOW_MS)
            .expect("other context rows");
    assert_eq!(linked_to_other.visible_count, 1);
    assert_eq!(
        linked_to_other.rows[0].target.as_deref(),
        Some("notes/Beta.md")
    );

    // The EvalContext helper carries `this_path` into the injected context.
    let ctx: EvalContext = base_eval_context(Some("notes/Embed.md"), NOW_MS);
    assert_eq!(ctx.this_path.as_deref(), Some("notes/Embed.md"));
    assert_eq!(ctx.now_ms, NOW_MS);
}

#[test]
fn req_base_67_base_block_kind_registry_and_editor_decoration() {
    use regolith_markdown_syntax::{BLOCK_KINDS, block_info, block_kind};

    // The closed registry recognises `base` (case-insensitively) and only registered kinds.
    assert!(BLOCK_KINDS.contains(&"base"));
    assert_eq!(block_kind("base"), Some("base"));
    assert_eq!(block_kind("BASE"), Some("base"));
    let info = block_info("base extra").expect("base info");
    assert_eq!(info.kind, "base");
    assert!(info.extra_words);
    assert_eq!(block_kind("python"), None);

    // Block discovery finds the fence and reports its kind/source range.
    let text =
        "Intro\n\n```base\nviews:\n  - type: table\n    name: View\n    order: [file.name]\n```\n";
    let snapshot = parse(text, &ParseOptions::default());
    let found = find_blocks(text, snapshot.snapshot().as_ref());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, "base");
    assert!(found[0].closed);
    let source = &text[found[0].content_range.clone()];
    assert!(source.contains("order: [file.name]"));

    // The app draws it in place and its block scanner recognises the fence.
    assert!(DRAWN_KINDS.contains(&"base"));
    assert!(is_drawn_kind(BASE_KIND));
    assert!(!is_drawn_kind("python"));
    let drawn = drawn_blocks_in(text);
    assert_eq!(drawn.len(), 1);
    assert!(
        drawn
            .iter()
            .any(|(kind, body)| kind == "base" && body.contains("order: [file.name]")),
        "{drawn:?}"
    );

    // Editor decoration: a `base` fence away from the caret is a Block widget with kind `base`,
    // and moving the selection inside the fence reveals the source (no widget).
    let mut editor = new_editor(text);
    let decorations = editor.decorations(0..text.len());
    let block_decoration = decorations.iter().find(|decoration| {
        matches!(
            &decoration.kind,
            DecorationKind::BlockWidget(WidgetKind::Block("base"))
        )
    });
    let Some(block_decoration) = block_decoration else {
        panic!("the base fence has a Block(\"base\") decoration: {decorations:?}");
    };
    assert_eq!(block_decoration.range, found[0].range);

    let inside = found[0].range.start + 4;
    editor.set_selections(vec![Selection::caret(inside)]);
    let revealed = editor.decorations(0..text.len());
    assert!(
        !revealed.iter().any(|decoration| matches!(
            &decoration.kind,
            DecorationKind::BlockWidget(WidgetKind::Block("base"))
        )),
        "a caret inside the base fence returns the source text"
    );
}
