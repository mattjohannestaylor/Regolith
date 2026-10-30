//! Acceptance tests for `md-syntax` (task G0-6), written from the specification: the marker
//! contract of section 5.4, REQ-TBL-1 (table structure), REQ-LNK-5 (properties), REQ-LNK-6 (tags)
//! and the dialect rules of Appendix A, including the negative cases of A.9.
//!
//! The editor tier is reached through `parse`, the index-and-export tier through `scan`. Both are
//! `todo!()` until Gate 1; these tests fail until then and must pass unedited afterwards.

use std::sync::Arc;

use regolith_markdown_syntax::{
    Alignment, Attrs, ByteRange, Fold, LinkFragment, LinkKind, Node, NodeId, NodeKind,
    ParseOptions, PropertyValue, SyntaxSnapshot, parse, scan,
};
use regolith_markdown_testkit::rng::DEFAULT_SEED;
use regolith_markdown_testkit::roundtrip::{EditOp, generate_script, load_corpus};
use regolith_markdown_text_buffer::{Origin, Selection, TextBuffer, TextSource, Transaction, open};

fn tree(text: &str) -> Arc<dyn SyntaxSnapshot> {
    parse(text, &ParseOptions::default()).snapshot()
}

fn all_nodes(snap: &dyn SyntaxSnapshot) -> Vec<&Node> {
    (0..snap.node_count())
        .map(|i| snap.node(NodeId(i as u32)))
        .collect()
}

fn nodes_of<'a>(snap: &'a dyn SyntaxSnapshot, kind: NodeKind) -> Vec<&'a Node> {
    all_nodes(snap)
        .into_iter()
        .filter(|n| n.kind == kind)
        .collect()
}

fn only<'a>(snap: &'a dyn SyntaxSnapshot, kind: NodeKind) -> &'a Node {
    let found = nodes_of(snap, kind);
    assert_eq!(
        found.len(),
        1,
        "expected exactly one {kind:?}, found {}",
        found.len()
    );
    found[0]
}

fn slice<'a>(text: &'a str, range: &ByteRange) -> &'a str {
    &text[range.clone()]
}

fn text_of(buffer: &dyn TextBuffer) -> String {
    let source: &dyn TextSource = buffer.as_source();
    source.slice(0..source.len_bytes()).into_owned()
}

// ---- Marker contract (5.4): ranges of nodes and their concealable markers ----------------------

#[test]
fn marker_contract_inline_pairs() {
    // (source, kind, range, content_range, open marker, close marker)
    let cases: [(&str, NodeKind, ByteRange, ByteRange, ByteRange, ByteRange); 5] = [
        ("**bold**", NodeKind::Strong, 0..8, 2..6, 0..2, 6..8),
        ("*it*", NodeKind::Emphasis, 0..4, 1..3, 0..1, 3..4),
        ("~~gone~~", NodeKind::Strikethrough, 0..8, 2..6, 0..2, 6..8),
        ("==mark==", NodeKind::Highlight, 0..8, 2..6, 0..2, 6..8),
        ("`code`", NodeKind::InlineCode, 0..6, 1..5, 0..1, 5..6),
    ];
    for (text, kind, range, content, open_marker, close_marker) in cases {
        let t = tree(text);
        let n = only(t.as_ref(), kind);
        assert_eq!(n.range, range, "{text}: range");
        assert_eq!(n.content_range, content, "{text}: content");
        assert_eq!(n.open_markers, vec![open_marker], "{text}: open markers");
        assert_eq!(n.close_markers, vec![close_marker], "{text}: close markers");
    }
}

#[test]
fn marker_contract_headings() {
    let text = "# Title\n";
    let t = tree(text);
    let h = only(t.as_ref(), NodeKind::Heading);
    assert_eq!(
        h.range,
        0..7,
        "a block's range excludes its final line break"
    );
    assert_eq!(h.content_range, 2..7);
    assert_eq!(
        h.open_markers,
        vec![0..2],
        "the marker range includes the space after it"
    );
    assert_eq!(
        h.attrs,
        Attrs::Heading {
            level: 1,
            setext: false
        }
    );

    let t = tree("### Three\n");
    let h = only(t.as_ref(), NodeKind::Heading);
    assert_eq!(h.open_markers, vec![0..4]);
    assert_eq!(
        h.attrs,
        Attrs::Heading {
            level: 3,
            setext: false
        }
    );

    let setext = "Title\n=====\n";
    let t = tree(setext);
    let h = only(t.as_ref(), NodeKind::Heading);
    assert_eq!(
        h.attrs,
        Attrs::Heading {
            level: 1,
            setext: true
        }
    );
    assert_eq!(h.content_range, 0..5);
    assert!(h.open_markers.is_empty());
    assert_eq!(
        h.close_markers,
        vec![6..11],
        "the underline is a closing marker"
    );
}

#[test]
fn marker_contract_links_and_images() {
    let text = "[text](https://x.y)";
    let t = tree(text);
    let l = only(t.as_ref(), NodeKind::Link);
    assert_eq!(l.range, 0..19);
    assert_eq!(l.content_range, 1..5);
    assert_eq!(l.open_markers, vec![0..1]);
    assert_eq!(
        l.close_markers,
        vec![5..19],
        "the closing marker is `](url)`"
    );
    match &l.attrs {
        Attrs::Link {
            destination: Some(d),
            ..
        } => assert_eq!(slice(text, d), "https://x.y"),
        other => panic!("link attrs: {other:?}"),
    }

    let text = "![alt](pic.png)";
    let t = tree(text);
    let i = only(t.as_ref(), NodeKind::Image);
    assert_eq!(i.range, 0..15);
    assert_eq!(i.open_markers, vec![0..2]);
    assert_eq!(i.close_markers, vec![5..15]);
    match &i.attrs {
        Attrs::Image {
            alt,
            destination: Some(d),
        } => {
            assert_eq!(slice(text, alt), "alt");
            assert_eq!(slice(text, d), "pic.png");
        }
        other => panic!("image attrs: {other:?}"),
    }
}

#[test]
fn marker_contract_list_items_and_task_boxes() {
    let text = "- [x] done\n";
    let t = tree(text);
    let item = only(t.as_ref(), NodeKind::ListItem);
    assert_eq!(item.range, 0..10);
    assert_eq!(item.open_markers, vec![0..2]);
    let sub = item
        .substitution
        .as_ref()
        .expect("an unrevealed bullet shows a glyph");
    assert_eq!(sub.marker, 0..1);
    assert!(!sub.text.is_empty());
    let boxed = only(t.as_ref(), NodeKind::TaskCheckbox);
    assert_eq!(boxed.range, 2..5);
    assert_eq!(boxed.attrs, Attrs::TaskCheckbox { status: 'x' });
    assert!(
        boxed.substitution.is_some(),
        "the box is drawn as a widget glyph"
    );
    assert_eq!(boxed.parent, Some(item.id));

    for (text, status) in [
        ("- [ ] a\n", ' '),
        ("- [/] a\n", '/'),
        ("- [-] a\n", '-'),
        ("- [>] a\n", '>'),
        ("- [X] a\n", 'X'),
    ] {
        let t = tree(text);
        assert_eq!(
            only(t.as_ref(), NodeKind::TaskCheckbox).attrs,
            Attrs::TaskCheckbox { status },
            "{text}"
        );
    }

    let t = tree("12. twelve\n");
    let item = only(t.as_ref(), NodeKind::ListItem);
    assert_eq!(
        item.attrs,
        Attrs::ListItem {
            ordered: true,
            number: Some(12)
        }
    );
    assert_eq!(item.open_markers, vec![0..4]);
    assert!(
        item.substitution.is_none(),
        "ordered markers are shown as written"
    );
}

#[test]
fn marker_contract_callouts() {
    let text = "> [!tip]- Title\n> body\n";
    let t = tree(text);
    let c = only(t.as_ref(), NodeKind::Callout);
    match &c.attrs {
        Attrs::Callout {
            callout_type,
            fold,
            title,
        } => {
            assert_eq!(slice(text, callout_type), "tip");
            assert_eq!(*fold, Fold::Closed);
            assert_eq!(slice(text, title.as_ref().expect("a title")), "Title");
        }
        other => panic!("callout attrs: {other:?}"),
    }
    assert!(
        nodes_of(t.as_ref(), NodeKind::BlockQuote).is_empty(),
        "a callout is not also a plain quote"
    );
    let t = tree("> [!note]+\n> open\n");
    match &only(t.as_ref(), NodeKind::Callout).attrs {
        Attrs::Callout { fold, title, .. } => {
            assert_eq!((*fold, title.is_none()), (Fold::Open, true))
        }
        other => panic!("callout attrs: {other:?}"),
    }
}

#[test]
fn marker_contract_fenced_code() {
    let text = "```rust\nfn x() {}\n```\n";
    let t = tree(text);
    let c = only(t.as_ref(), NodeKind::CodeBlock);
    assert_eq!(c.range, 0..21);
    assert_eq!(c.open_markers, vec![0..7]);
    assert_eq!(c.content_range, 8..18);
    assert_eq!(c.close_markers, vec![18..21]);
    match &c.attrs {
        Attrs::CodeBlock {
            language: Some(l),
            fenced: true,
        } => assert_eq!(slice(text, l), "rust"),
        other => panic!("code attrs: {other:?}"),
    }
}

#[test]
fn marker_contract_wikilinks_embeds_tags_and_block_ids() {
    let text = "[[Note#Head|alias]]";
    let t = tree(text);
    let w = only(t.as_ref(), NodeKind::Wikilink);
    assert_eq!(
        (
            w.range.clone(),
            w.open_markers.clone(),
            w.close_markers.clone()
        ),
        (0..19, vec![0..2], vec![17..19])
    );
    match &w.attrs {
        Attrs::Wikilink(target) => {
            assert_eq!(slice(text, &target.target), "Note");
            assert_eq!(
                slice(text, target.fragment.as_ref().expect("fragment")),
                "Head"
            );
            assert_eq!(slice(text, target.alias.as_ref().expect("alias")), "alias");
        }
        other => panic!("wikilink attrs: {other:?}"),
    }

    let text = "![[img.png|300]]";
    let t = tree(text);
    let e = only(t.as_ref(), NodeKind::Embed);
    assert_eq!(
        (
            e.range.clone(),
            e.open_markers.clone(),
            e.close_markers.clone()
        ),
        (0..16, vec![0..3], vec![14..16])
    );
    match &e.attrs {
        Attrs::Embed(target) => {
            assert_eq!(slice(text, &target.target), "img.png");
            assert_eq!(slice(text, target.alias.as_ref().expect("size")), "300");
        }
        other => panic!("embed attrs: {other:?}"),
    }

    let text = "see #tag/nested here";
    let t = tree(text);
    match &only(t.as_ref(), NodeKind::Tag).attrs {
        Attrs::Tag { name } => assert_eq!(slice(text, name), "tag/nested"),
        other => panic!("tag attrs: {other:?}"),
    }

    let text = "paragraph text ^blk-1";
    let t = tree(text);
    match &only(t.as_ref(), NodeKind::BlockId).attrs {
        Attrs::BlockId { id } => assert_eq!(slice(text, id), "blk-1"),
        other => panic!("block id attrs: {other:?}"),
    }
}

#[test]
fn marker_contract_frontmatter_and_inline_footnotes() {
    let text = "---\ntitle: x\n---\nbody\n";
    let t = tree(text);
    let f = only(t.as_ref(), NodeKind::Frontmatter);
    assert_eq!(slice(text, &f.range), "---\ntitle: x\n---");

    let text = "x^[note]";
    let t = tree(text);
    let n = only(t.as_ref(), NodeKind::InlineFootnote);
    assert_eq!((n.range.clone(), n.content_range.clone()), (1..8, 3..7));
}

#[test]
fn marker_contract_tables() {
    let text = "| a | b |\n|---|:-:|\n| 1 | 2 |\n";
    let t = tree(text);
    let table = only(t.as_ref(), NodeKind::Table);
    assert_eq!(table.range, 0..29);
    match &table.attrs {
        Attrs::Table(attrs) => {
            assert_eq!(
                (attrs.columns, attrs.rows),
                (2, 2),
                "the delimiter row is not a row"
            );
            assert_eq!(attrs.alignments, vec![Alignment::None, Alignment::Center]);
            let cell_text: Vec<Vec<&str>> = attrs
                .cells
                .iter()
                .map(|r| r.iter().map(|c| slice(text, c)).collect())
                .collect();
            assert_eq!(cell_text, vec![vec!["a", "b"], vec!["1", "2"]]);
        }
        other => panic!("table attrs: {other:?}"),
    }
}

#[test]
fn marker_contract_tree_invariants_hold_for_the_whole_corpus() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let t = tree(text);
        let root = t.node(t.root());
        assert_eq!(root.kind, NodeKind::Document, "{}", f.name);
        assert_eq!(
            root.range,
            0..text.len(),
            "{}: the document node covers the whole text",
            f.name
        );
        assert_eq!(root.parent, None);
        for (i, n) in all_nodes(t.as_ref()).into_iter().enumerate() {
            let at = format!("{} node {i} {:?}", f.name, n.kind);
            assert_eq!(n.id, NodeId(i as u32), "{at}: ids are positions");
            assert!(
                n.range.start <= n.range.end && n.range.end <= text.len(),
                "{at}: range inside the text"
            );
            assert!(
                text.is_char_boundary(n.range.start) && text.is_char_boundary(n.range.end),
                "{at}: character boundaries"
            );
            assert!(
                n.range.start <= n.content_range.start && n.content_range.end <= n.range.end,
                "{at}: content inside range"
            );
            for m in &n.open_markers {
                assert!(
                    n.range.start <= m.start && m.end <= n.content_range.start,
                    "{at}: open marker {m:?} before the content"
                );
            }
            for m in &n.close_markers {
                assert!(
                    n.content_range.end <= m.start && m.end <= n.range.end,
                    "{at}: close marker {m:?} after the content"
                );
            }
            let mut previous_end = n.range.start;
            for child_id in &n.children {
                let child = t.node(*child_id);
                assert_eq!(child.parent, Some(n.id), "{at}: parent link");
                assert!(
                    child.range.start >= previous_end,
                    "{at}: children in order without overlap"
                );
                assert!(child.range.end <= n.range.end, "{at}: child inside parent");
                previous_end = child.range.end;
            }
        }
    }
}

#[test]
fn marker_contract_deepest_node_at_finds_the_innermost_node() {
    let text = "a **b *c* d** e";
    let t = tree(text);
    let at_c = t.node(t.deepest_node_at(7));
    assert_eq!(
        slice(text, &at_c.range),
        "c",
        "the text node inside the emphasis"
    );
    let mut kinds = Vec::new();
    let mut id = Some(at_c.id);
    while let Some(i) = id {
        kinds.push(t.node(i).kind);
        id = t.node(i).parent;
    }
    assert!(
        kinds.contains(&NodeKind::Emphasis)
            && kinds.contains(&NodeKind::Strong)
            && kinds.contains(&NodeKind::Paragraph)
    );
    let at_end = t.node(t.deepest_node_at(text.len())).kind;
    assert!(
        matches!(at_end, NodeKind::Paragraph | NodeKind::Document),
        "the end of the text is in an enclosing node, not a leaf: {at_end:?}"
    );
}

#[test]
fn marker_contract_incremental_update_equals_a_full_reparse() {
    // R6: differential test. After every edit the incrementally updated tree is identical to a
    // fresh parse of the same text, node ids included.
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        .take(10)
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let script = generate_script(DEFAULT_SEED, text, 60);
        let mut buffer = open(text.as_bytes()).expect("open");
        let mut service = parse(text, &ParseOptions::default());
        for (i, op) in script.ops.iter().enumerate() {
            let applied = match op {
                EditOp::Edit {
                    start, end, text, ..
                } => buffer
                    .apply(Transaction::single(
                        *start..*end,
                        text,
                        Selection::caret(*start),
                        Origin::Command,
                    ))
                    .expect("valid operation"),
                EditOp::Undo => match buffer.undo() {
                    Some(a) => a,
                    None => continue,
                },
                EditOp::Redo => match buffer.redo() {
                    Some(a) => a,
                    None => continue,
                },
                EditOp::Reload { text } => buffer.reload(text.as_bytes()).expect("reload"),
            };
            let change = service.apply(buffer.as_source(), &applied);
            assert_eq!(change.version, buffer.version());
            let current = text_of(&*buffer);
            let fresh = tree(&current);
            let updated = service.snapshot();
            assert_eq!(
                updated.node_count(),
                fresh.node_count(),
                "{} after operation {i}",
                f.name
            );
            for n in 0..fresh.node_count() {
                assert_eq!(
                    updated.node(NodeId(n as u32)),
                    fresh.node(NodeId(n as u32)),
                    "{} operation {i} node {n}",
                    f.name
                );
            }
        }
    }
}

// ---- Appendix A.9: constructs inside code, math, comments and HTML are not recognized ----------

#[test]
fn appendix_a9_contained_constructs_are_not_recognized_in_the_tree() {
    let files = load_corpus().expect("read the F6 corpus");
    let f = files
        .iter()
        .find(|f| f.name == "90-negative-contained.md")
        .expect("negative corpus file");
    let text = std::str::from_utf8(&f.bytes).expect("utf-8");
    let t = tree(text);
    for kind in [
        NodeKind::Wikilink,
        NodeKind::Embed,
        NodeKind::Tag,
        NodeKind::BlockId,
        NodeKind::Highlight,
        NodeKind::Comment,
        NodeKind::InlineMath,
    ] {
        assert!(
            nodes_of(t.as_ref(), kind).is_empty(),
            "{kind:?} must not be recognized inside code, HTML or as plain currency"
        );
    }
}

#[test]
fn appendix_a9_contained_constructs_are_not_recognized_by_the_scanner() {
    let files = load_corpus().expect("read the F6 corpus");
    let f = files
        .iter()
        .find(|f| f.name == "90-negative-contained.md")
        .expect("negative corpus file");
    let s = scan(std::str::from_utf8(&f.bytes).expect("utf-8"));
    assert!(s.links.is_empty(), "links: {:?}", s.links);
    assert!(s.tags.is_empty(), "tags: {:?}", s.tags);
    assert!(s.block_ids.is_empty(), "block ids: {:?}", s.block_ids);
}

// ---- Index-and-export tier: REQ-LNK-1 data, REQ-LNK-5, REQ-LNK-6 -------------------------------

#[test]
fn req_lnk_2_scan_reports_every_link_form_with_its_exact_range() {
    let text = "[[Note]] [[Note|Alias]] [[Note#Heading#Sub]] [[Note#^blk]] [[#Local]] ![[img.png|300]] ![[doc.pdf#page=3]] [t](a%20b.md) [e](https://example.com) ![i](pic.png) [a](<My Note.md>)\n";
    let s = scan(text);
    let got: Vec<(LinkKind, &str, Option<LinkFragment>, Option<&str>, &str)> = s
        .links
        .iter()
        .map(|l| {
            (
                l.kind,
                l.target.as_str(),
                l.fragment.clone(),
                l.alias.as_deref(),
                slice(text, &l.range),
            )
        })
        .collect();
    let expected: Vec<(LinkKind, &str, Option<LinkFragment>, Option<&str>, &str)> = vec![
        (LinkKind::Wikilink, "Note", None, None, "[[Note]]"),
        (
            LinkKind::Wikilink,
            "Note",
            None,
            Some("Alias"),
            "[[Note|Alias]]",
        ),
        (
            LinkKind::Wikilink,
            "Note",
            Some(LinkFragment::Heading(vec![
                "Heading".to_string(),
                "Sub".to_string(),
            ])),
            None,
            "[[Note#Heading#Sub]]",
        ),
        (
            LinkKind::Wikilink,
            "Note",
            Some(LinkFragment::Block("blk".to_string())),
            None,
            "[[Note#^blk]]",
        ),
        (
            LinkKind::Wikilink,
            "",
            Some(LinkFragment::Heading(vec!["Local".to_string()])),
            None,
            "[[#Local]]",
        ),
        (
            LinkKind::Embed,
            "img.png",
            None,
            Some("300"),
            "![[img.png|300]]",
        ),
        (
            LinkKind::Embed,
            "doc.pdf",
            Some(LinkFragment::Page(3)),
            None,
            "![[doc.pdf#page=3]]",
        ),
        (
            LinkKind::Markdown,
            "a b.md",
            None,
            Some("t"),
            "[t](a%20b.md)",
        ),
        (
            LinkKind::Markdown,
            "pic.png",
            None,
            Some("i"),
            "![i](pic.png)",
        ),
        (
            LinkKind::Markdown,
            "My Note.md",
            None,
            Some("a"),
            "[a](<My Note.md>)",
        ),
    ];
    assert_eq!(
        got, expected,
        "external URLs are not links, and every other form is reported in order"
    );
}

#[test]
fn req_lnk_5_properties_are_typed_and_carry_exact_line_spans() {
    let text = "---\ntitle: A title\ntags: [alpha, beta/nested]\naliases:\n  - First\n  - Second\nrating: 4\ndone: true\ndue: 2026-10-12\ncreated: 2026-10-10T09:30:00\nrelated: \"[[Another Note]]\"\n---\nbody\n";
    let s = scan(text);
    let fm = s.frontmatter.expect("frontmatter");
    assert!(
        slice(text, &fm.range).starts_with("---\n") && slice(text, &fm.range).ends_with("\n---")
    );
    let by_key = |k: &str| {
        fm.properties
            .iter()
            .find(|p| p.key == k)
            .unwrap_or_else(|| panic!("no property {k}"))
    };
    assert_eq!(
        by_key("title").value,
        PropertyValue::Text("A title".to_string())
    );
    assert_eq!(
        by_key("tags").value,
        PropertyValue::List(vec!["alpha".to_string(), "beta/nested".to_string()])
    );
    assert_eq!(
        by_key("aliases").value,
        PropertyValue::List(vec!["First".to_string(), "Second".to_string()])
    );
    assert_eq!(by_key("rating").value, PropertyValue::Number(4.0));
    assert_eq!(by_key("done").value, PropertyValue::Checkbox(true));
    assert_eq!(
        by_key("due").value,
        PropertyValue::Date("2026-10-12".to_string())
    );
    assert_eq!(
        by_key("created").value,
        PropertyValue::DateTime("2026-10-10T09:30:00".to_string())
    );
    assert_eq!(
        by_key("related").value,
        PropertyValue::Text("[[Another Note]]".to_string())
    );
    // Targeted edits (5.8): replacing exactly `lines` changes one key and nothing else.
    assert_eq!(slice(text, &by_key("title").lines), "title: A title");
    assert_eq!(
        slice(text, &by_key("aliases").lines),
        "aliases:\n  - First\n  - Second"
    );
    assert_eq!(slice(text, &by_key("title").key_range), "title");
    assert_eq!(
        fm.properties
            .iter()
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>(),
        [
            "title", "tags", "aliases", "rating", "done", "due", "created", "related"
        ]
    );
    let in_fm: Vec<&str> = s
        .links
        .iter()
        .filter(|l| l.in_frontmatter)
        .map(|l| l.target.as_str())
        .collect();
    assert_eq!(
        in_fm,
        ["Another Note"],
        "a wikilink in a property value is a link (REQ-VLT-7)"
    );
}

#[test]
fn req_lnk_6_tags_follow_the_appendix_a_rules() {
    let text = "# Heading\na #tag and #nested/tag-x_y #y2026 #2026 word#attached https://e.com/#anchor `#code` #café\n";
    let s = scan(text);
    let inline: Vec<&str> = s
        .tags
        .iter()
        .filter(|t| !t.from_frontmatter)
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(inline, ["tag", "nested/tag-x_y", "y2026", "café"]);
    for t in s.tags.iter().filter(|t| !t.from_frontmatter) {
        assert!(
            slice(text, &t.range).starts_with('#'),
            "the range includes the #"
        );
    }
    assert_eq!(s.headings.len(), 1, "a heading is not a tag");
}

#[test]
fn req_lnk_6_frontmatter_tags_join_inline_tags() {
    let s = scan("---\ntags: [alpha, beta/nested]\n---\ntext #inline\n");
    let names: Vec<(&str, bool)> = s
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.from_frontmatter))
        .collect();
    assert!(
        names.contains(&("alpha", true))
            && names.contains(&("beta/nested", true))
            && names.contains(&("inline", false)),
        "{names:?}"
    );
}

#[test]
fn req_lnk_7_scan_lists_headings_block_ids_and_callouts_for_completion() {
    let text =
        "# One\n## Two ##\nSetext\n=====\n\npara ^p-1\n\n- item ^i2\n\n> [!Tip]- Title\n> body\n";
    let s = scan(text);
    let headings: Vec<(u8, &str)> = s
        .headings
        .iter()
        .map(|h| (h.level, h.text.as_str()))
        .collect();
    assert_eq!(headings, [(1, "One"), (2, "Two"), (1, "Setext")]);
    let ids: Vec<(&str, &str)> = s
        .block_ids
        .iter()
        .map(|b| (b.id.as_str(), slice(text, &b.range)))
        .collect();
    assert_eq!(ids, [("p-1", "^p-1"), ("i2", "^i2")]);
    assert_eq!(s.callouts.len(), 1);
    assert_eq!(
        s.callouts[0].callout_type, "tip",
        "the type is reported lower-cased"
    );
    assert_eq!(s.callouts[0].fold, Fold::Closed);
    assert_eq!(s.callouts[0].title.as_deref(), Some("Title"));
}

// ---- REQ-TBL-1 and REQ-TBL-6: table structure ---------------------------------------------------

#[test]
fn req_tbl_1_escaped_pipes_and_line_breaks_stay_inside_their_cells() {
    let text = "| Code | Note |\n|---|---|\n| `a \\| b` | x<br>y |\n";
    let t = tree(text);
    match &only(t.as_ref(), NodeKind::Table).attrs {
        Attrs::Table(attrs) => {
            assert_eq!(attrs.columns, 2);
            assert_eq!(
                slice(text, &attrs.cells[1][0]),
                "`a \\| b`",
                "an escaped pipe does not split a cell"
            );
            assert_eq!(slice(text, &attrs.cells[1][1]), "x<br>y");
        }
        other => panic!("table attrs: {other:?}"),
    }
}

#[test]
fn req_tbl_6_ragged_rows_are_reported_as_they_are() {
    let text = "| One | Two | Three |\n|---|---|---|\n| only one |\n| a | b | c | d |\n";
    let t = tree(text);
    match &only(t.as_ref(), NodeKind::Table).attrs {
        Attrs::Table(attrs) => {
            assert_eq!(attrs.columns, 3);
            assert_eq!(
                attrs.cells[1].len(),
                1,
                "a short row keeps its own length; nothing is padded"
            );
            assert_eq!(attrs.cells[2].len(), 4, "a long row keeps its extra cell");
        }
        other => panic!("table attrs: {other:?}"),
    }
}
