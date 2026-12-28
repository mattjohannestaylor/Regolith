//! Acceptance tests for `graph` (task G0-6), written from the specification: REQ-GRPH-1 to 4 and 7
//! (the headless parts of 6.16). The other GRPH requirements are drawing and interaction in `app-ui`.
//!
//! `build_graph`, `new_layout` and the cache text functions are `todo!()` until Gate 1 task B6, so
//! every test fails until then and must pass unedited afterwards. The filters are checked against a
//! naive reference written here, on seeded random graphs; the local graph against a breadth-first
//! reference. Where the specification is silent the expectation is marked `[A]` and listed in
//! `docs/code_documentation/interfaces/graph.md`.

use regolith_markdown_graph::{
    CancelToken, Direction, Edge, EdgeKind, Filter, GraphData, LayoutOptions, Node, NodeKind,
    Point, Positions, build_graph, new_layout, positions_from_text, positions_to_text,
};
use regolith_markdown_testkit::Rng;

// ---- random graphs and reference implementations ---------------------------------------------------

const WORDS: [&str; 6] = ["alpha", "Beta", "gamma", "delta", "Epsilon", "zeta"];
const TAGS: [&str; 3] = ["a", "b", "c"];

fn random_graph(seed: u64, n: usize, m: usize) -> GraphData {
    let mut rng = Rng::new(seed);
    let mut nodes = Vec::new();
    for i in 0..n {
        let (kind, id) = match rng.below(10) {
            0 => (NodeKind::Attachment, format!("img/f{i}.png")),
            1 => (NodeKind::Tag, format!("#t{i}")),
            2 => (NodeKind::Ghost, format!("?g{i}")),
            _ => (NodeKind::Note, format!("dir{}/n{i}.md", rng.below(3))),
        };
        let tags = if kind == NodeKind::Note {
            TAGS.iter()
                .filter(|_| rng.chance(1, 3))
                .map(|t| t.to_string())
                .collect()
        } else {
            vec![]
        };
        let label = format!("{} {}", rng.pick(&WORDS), i);
        nodes.push(Node {
            id,
            kind,
            label,
            tags,
        });
    }
    let kinds = [EdgeKind::Wikilink, EdgeKind::Markdown, EdgeKind::Embed];
    let mut edges = Vec::new();
    while edges.len() < m {
        let (a, b) = (rng.index(n), rng.index(n));
        if a != b {
            edges.push(Edge {
                from: nodes[a].id.clone(),
                to: nodes[b].id.clone(),
                kind: *rng.pick(&kinds),
            });
        }
    }
    GraphData { nodes, edges }
}

fn random_filter(rng: &mut Rng) -> Filter {
    Filter {
        text: if rng.chance(1, 3) {
            rng.pick(&["alpha", "ETA", "1", "zz"]).to_string()
        } else {
            String::new()
        },
        path_prefix: if rng.chance(1, 3) {
            Some(format!("dir{}/", rng.below(3)))
        } else {
            None
        },
        tags: if rng.chance(1, 3) {
            vec![rng.pick(&TAGS).to_string()]
        } else {
            vec![]
        },
        show_attachments: rng.chance(1, 2),
        show_tags: rng.chance(1, 2),
        show_unresolved: rng.chance(1, 2),
        show_orphans: rng.chance(1, 2),
        edge_kinds: if rng.chance(1, 3) {
            Some(vec![EdgeKind::Wikilink, EdgeKind::Embed])
        } else {
            None
        },
    }
}

/// The filter rules of the contract, written the slow, obvious way.
fn reference_filter(data: &GraphData, f: &Filter) -> GraphData {
    let keep = |n: &Node| -> bool {
        let kind_ok = match n.kind {
            NodeKind::Note => true,
            NodeKind::Attachment => f.show_attachments,
            NodeKind::Tag => f.show_tags,
            NodeKind::Ghost => f.show_unresolved,
        };
        let text_ok = f.text.is_empty() || n.label.to_lowercase().contains(&f.text.to_lowercase());
        let path_ok = match (&f.path_prefix, n.kind) {
            (Some(prefix), NodeKind::Note | NodeKind::Attachment) => {
                n.id.starts_with(prefix.as_str())
            }
            _ => true,
        };
        let tags_ok = f.tags.is_empty()
            || n.kind != NodeKind::Note
            || n.tags.iter().any(|t| f.tags.contains(t));
        kind_ok && text_ok && path_ok && tags_ok
    };
    let mut nodes: Vec<Node> = data.nodes.iter().filter(|n| keep(n)).cloned().collect();
    let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    let edges: Vec<Edge> = data
        .edges
        .iter()
        .filter(|e| ids.contains(&e.from.as_str()) && ids.contains(&e.to.as_str()))
        .filter(|e| {
            f.edge_kinds
                .as_ref()
                .is_none_or(|kinds| kinds.contains(&e.kind))
        })
        .cloned()
        .collect();
    if !f.show_orphans {
        nodes.retain(|n| edges.iter().any(|e| e.from == n.id || e.to == n.id));
    }
    GraphData { nodes, edges }
}

/// Breadth-first, the slow, obvious way.
fn reference_local(data: &GraphData, center: &str, depth: u32, direction: Direction) -> GraphData {
    if !data.nodes.iter().any(|n| n.id == center) {
        return GraphData::default();
    }
    let mut seen = vec![center.to_string()];
    let mut frontier = vec![center.to_string()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for id in &frontier {
            for e in &data.edges {
                let out =
                    matches!(direction, Direction::Outgoing | Direction::Both) && &e.from == id;
                let inc = matches!(direction, Direction::Incoming | Direction::Both) && &e.to == id;
                let other = if out {
                    Some(&e.to)
                } else if inc {
                    Some(&e.from)
                } else {
                    None
                };
                if let Some(o) = other
                    && !seen.contains(o)
                {
                    seen.push(o.clone());
                    next.push(o.clone());
                }
            }
        }
        frontier = next;
    }
    GraphData {
        nodes: data
            .nodes
            .iter()
            .filter(|n| seen.contains(&n.id))
            .cloned()
            .collect(),
        edges: data
            .edges
            .iter()
            .filter(|e| seen.contains(&e.from) && seen.contains(&e.to))
            .cloned()
            .collect(),
    }
}

// ---- REQ-GRPH-1: the global graph ----------------------------------------------------------------

#[test]
fn req_grph_1_filters_match_a_naive_reference_on_random_graphs() {
    for seed in 0..40u64 {
        let data = random_graph(seed, 60, 150);
        let graph = build_graph(data.clone());
        let mut rng = Rng::new(1_000 + seed);
        for round in 0..5 {
            let filter = random_filter(&mut rng);
            assert_eq!(
                graph.filtered(&filter),
                reference_filter(&data, &filter),
                "seed {seed}, round {round}, filter {filter:?}"
            );
        }
    }
}

#[test]
fn req_grph_1_the_default_view_shows_notes_and_their_links_only() {
    let data = random_graph(7, 50, 120);
    let graph = build_graph(data.clone());
    let view = graph.filtered(&Filter::default());
    assert!(
        view.nodes.iter().all(|n| n.kind == NodeKind::Note),
        "attachments, tags and ghosts are opt-in"
    );
    assert!(
        view.edges
            .iter()
            .all(|e| view.nodes.iter().any(|n| n.id == e.from)
                && view.nodes.iter().any(|n| n.id == e.to))
    );
    assert_eq!(
        graph.filtered(&Filter::default()),
        reference_filter(&data, &Filter::default())
    );
}

#[test]
fn req_grph_1_degree_and_neighbours_count_both_directions() {
    let node = |id: &str| Node {
        id: id.to_string(),
        kind: NodeKind::Note,
        label: id.to_string(),
        tags: vec![],
    };
    let edge = |a: &str, b: &str| Edge {
        from: a.to_string(),
        to: b.to_string(),
        kind: EdgeKind::Wikilink,
    };
    let data = GraphData {
        nodes: vec![node("a"), node("b"), node("c"), node("d")],
        edges: vec![
            edge("a", "b"),
            edge("c", "a"),
            edge("a", "ghost"),
            edge("b", "c"),
        ],
    };
    let g = build_graph(data);
    assert_eq!(g.edge_count(), 3, "an edge to an unknown node is ignored");
    assert_eq!(g.degree("a"), Some(2));
    assert_eq!(g.degree("d"), Some(0));
    assert_eq!(g.degree("nope"), None);
    assert_eq!(g.neighbors("a", Direction::Outgoing), vec!["b".to_string()]);
    assert_eq!(g.neighbors("a", Direction::Incoming), vec!["c".to_string()]);
    assert_eq!(
        g.neighbors("a", Direction::Both),
        vec!["b".to_string(), "c".to_string()],
        "input order, no duplicates"
    );
}

// ---- REQ-GRPH-2: the local graph -----------------------------------------------------------------

#[test]
fn req_grph_2_the_local_graph_matches_a_breadth_first_reference() {
    for seed in 0..30u64 {
        let data = random_graph(500 + seed, 50, 90);
        let graph = build_graph(data.clone());
        let center = data.nodes[(seed as usize * 7) % data.nodes.len()]
            .id
            .clone();
        for depth in 0..4 {
            for direction in [Direction::Incoming, Direction::Outgoing, Direction::Both] {
                assert_eq!(
                    graph.local(&center, depth, direction),
                    reference_local(&data, &center, depth, direction),
                    "seed {seed} {center} depth {depth} {direction:?}"
                );
            }
        }
    }
}

#[test]
fn req_grph_2_depth_zero_is_the_centre_and_an_unknown_centre_is_empty() {
    let data = random_graph(3, 20, 40);
    let graph = build_graph(data.clone());
    let center = &data.nodes[0].id;
    let only = graph.local(center, 0, Direction::Both);
    assert_eq!(only.nodes.len(), 1);
    assert_eq!(&only.nodes[0].id, center);
    assert_eq!(
        graph.local("no such node", 2, Direction::Both),
        GraphData::default()
    );
}

// ---- REQ-GRPH-3: layout is deterministic, settles, is cancellable --------------------------------

fn ring_with_chords(n: usize) -> GraphData {
    let nodes: Vec<Node> = (0..n)
        .map(|i| Node {
            id: format!("n{i}.md"),
            kind: NodeKind::Note,
            label: format!("n{i}"),
            tags: vec![],
        })
        .collect();
    let mut edges = Vec::new();
    for i in 0..n {
        edges.push(Edge {
            from: nodes[i].id.clone(),
            to: nodes[(i + 1) % n].id.clone(),
            kind: EdgeKind::Wikilink,
        });
        if i % 4 == 0 {
            edges.push(Edge {
                from: nodes[i].id.clone(),
                to: nodes[(i + n / 2) % n].id.clone(),
                kind: EdgeKind::Markdown,
            });
        }
    }
    GraphData { nodes, edges }
}

fn settled(data: &GraphData, options: &LayoutOptions) -> Positions {
    let mut layout = new_layout(data, None, options);
    let report = layout.run(&CancelToken::new(), 5_000);
    assert!(
        report.settled && !report.cancelled,
        "a small graph settles: {report:?}"
    );
    layout.positions()
}

#[test]
fn req_grph_3_the_same_graph_and_seed_give_the_same_layout_bit_for_bit() {
    let data = ring_with_chords(40);
    let options = LayoutOptions::default();
    let (a, b) = (settled(&data, &options), settled(&data, &options));
    assert_eq!(a, b);
    assert_eq!(a.len(), 40);
    assert!(
        a.iter().zip(&data.nodes).all(|((id, _), n)| *id == n.id),
        "positions come in node order"
    );
    let other = settled(&data, &LayoutOptions { seed: 2, ..options });
    assert_ne!(a, other, "a different seed gives a different layout");
}

// INV-PERF: a settled layout does no work, so a caller that stops redrawing on `settled` uses no CPU.
#[test]
fn req_grph_3_a_settled_layout_does_no_work_and_moves_nothing() {
    let data = ring_with_chords(30);
    let mut layout = new_layout(&data, None, &LayoutOptions::default());
    assert!(
        !layout.is_settled(),
        "a new layout from nothing has to move first"
    );
    layout.run(&CancelToken::new(), 5_000);
    assert!(layout.is_settled());
    let before = layout.positions();
    for _ in 0..10 {
        let step = layout.step();
        assert!(step.settled && step.max_move == 0.0, "no work, no redraw");
    }
    assert_eq!(layout.positions(), before);
}

#[test]
fn req_grph_3_a_cancelled_run_stops_before_it_starts_work() {
    let data = ring_with_chords(60);
    let mut layout = new_layout(&data, None, &LayoutOptions::default());
    let token = CancelToken::new();
    token.cancel();
    let report = layout.run(&token, 5_000);
    assert!(
        report.cancelled && report.steps == 0 && !report.settled,
        "{report:?}"
    );
}

#[test]
fn req_grph_3_edges_pull_connected_nodes_closer_than_unconnected_ones() {
    // Two triangles joined by one edge: members of a triangle end up nearer each other than to the other one.
    let node = |i: usize| Node {
        id: format!("n{i}"),
        kind: NodeKind::Note,
        label: format!("n{i}"),
        tags: vec![],
    };
    let edge = |a: usize, b: usize| Edge {
        from: format!("n{a}"),
        to: format!("n{b}"),
        kind: EdgeKind::Wikilink,
    };
    let data = GraphData {
        nodes: (0..6).map(node).collect(),
        edges: vec![
            edge(0, 1),
            edge(1, 2),
            edge(2, 0),
            edge(3, 4),
            edge(4, 5),
            edge(5, 3),
            edge(2, 3),
        ],
    };
    let p = settled(&data, &LayoutOptions::default());
    let d =
        |a: usize, b: usize| ((p[a].1.x - p[b].1.x).powi(2) + (p[a].1.y - p[b].1.y).powi(2)).sqrt();
    assert!(d(0, 1) < d(0, 4) && d(0, 1) < d(1, 5), "[A] clusters form");
}

// ---- REQ-GRPH-4: incremental updates --------------------------------------------------------------

#[test]
fn req_grph_4_an_update_keeps_positions_and_nodes_barely_move_afterwards() {
    let data = ring_with_chords(30);
    let options = LayoutOptions::default();
    let mut layout = new_layout(&data, None, &options);
    layout.run(&CancelToken::new(), 5_000);
    let before = layout.positions();
    let mut grown = data.clone();
    for i in 0..3 {
        grown.nodes.push(Node {
            id: format!("new{i}.md"),
            kind: NodeKind::Note,
            label: format!("new{i}"),
            tags: vec![],
        });
        grown.edges.push(Edge {
            from: format!("new{i}.md"),
            to: format!("n{}.md", i * 5),
            kind: EdgeKind::Wikilink,
        });
    }
    layout.update(&grown);
    assert!(!layout.is_settled(), "something changed");
    let right_after = layout.positions();
    assert_eq!(
        &right_after[..30],
        &before[..],
        "unchanged nodes have not moved yet: they do not jump"
    );
    for i in 0..3 {
        let anchor = before[i * 5].1;
        let p = right_after[30 + i].1;
        let dist = ((p.x - anchor.x).powi(2) + (p.y - anchor.y).powi(2)).sqrt();
        assert!(
            dist <= 2.0 * options.ideal_edge_length,
            "a new node starts next to its neighbour: {dist}"
        );
    }
    layout.run(&CancelToken::new(), 5_000);
    let after = layout.positions();
    let mean: f32 = (0..30)
        .map(|i| {
            ((after[i].1.x - before[i].1.x).powi(2) + (after[i].1.y - before[i].1.y).powi(2)).sqrt()
        })
        .sum::<f32>()
        / 30.0;
    assert!(
        mean < options.ideal_edge_length,
        "the old nodes moved {mean} on average: no reshuffle"
    );
}

#[test]
fn req_grph_4_removing_nodes_removes_their_positions_and_an_identical_update_changes_nothing() {
    let data = ring_with_chords(20);
    let mut layout = new_layout(&data, None, &LayoutOptions::default());
    layout.run(&CancelToken::new(), 5_000);
    layout.update(&data);
    assert!(
        layout.is_settled(),
        "[A] an update that changes nothing leaves the layout settled"
    );
    let smaller = GraphData {
        nodes: data.nodes[..15].to_vec(),
        edges: data
            .edges
            .iter()
            .filter(|e| {
                data.nodes[..15].iter().any(|n| n.id == e.from)
                    && data.nodes[..15].iter().any(|n| n.id == e.to)
            })
            .cloned()
            .collect(),
    };
    layout.update(&smaller);
    assert_eq!(layout.positions().len(), 15);
}

#[test]
fn req_grph_4_a_pinned_node_stays_where_it_was_put_and_can_be_hit() {
    let data = ring_with_chords(12);
    let mut layout = new_layout(&data, None, &LayoutOptions::default());
    layout.pin(
        "n3.md",
        Point {
            x: 500.0,
            y: -400.0,
        },
    );
    layout.run(&CancelToken::new(), 2_000);
    let p = layout.positions();
    assert_eq!(
        p[3].1,
        Point {
            x: 500.0,
            y: -400.0
        },
        "pinned nodes do not move in steps"
    );
    assert_eq!(
        layout.hit_test(
            Point {
                x: 503.0,
                y: -398.0
            },
            10.0
        ),
        Some("n3.md".to_string())
    );
    assert_eq!(
        layout.hit_test(
            Point {
                x: 5_000.0,
                y: 5_000.0
            },
            10.0
        ),
        None
    );
    layout.unpin("n3.md");
    layout.run(&CancelToken::new(), 2_000);
    assert_ne!(
        layout.positions()[3].1,
        Point {
            x: 500.0,
            y: -400.0
        },
        "released, it is pulled back toward its neighbours"
    );
}

// ---- REQ-GRPH-7: the first frame comes from a cached layout ----------------------------------------

#[test]
fn req_grph_7_cached_positions_round_trip_exactly_and_damage_is_skipped() {
    let positions: Positions = vec![
        (
            "a.md".to_string(),
            Point {
                x: 0.1,
                y: -1234.5678,
            },
        ),
        (
            "notes/with space.md".to_string(),
            Point {
                x: 1.0e-7,
                y: 3.0e10,
            },
        ),
        ("#tag".to_string(), Point { x: -0.0, y: 42.0 }),
    ];
    let text = positions_to_text(&positions);
    assert_eq!(positions_from_text(&text), positions);
    let damaged = format!("{text}\nthis is not a position\n\u{0}\n");
    assert_eq!(
        positions_from_text(&damaged),
        positions,
        "a cache is only a hint: bad lines are skipped"
    );
    assert_eq!(positions_from_text(""), Positions::new());
}

#[test]
fn req_grph_7_a_layout_started_from_the_cache_shows_it_before_any_step() {
    let data = ring_with_chords(25);
    let options = LayoutOptions::default();
    let cached = settled(&data, &options);
    let layout = new_layout(&data, Some(&cached), &options);
    assert_eq!(
        layout.positions(),
        cached,
        "the first frame is the cached layout"
    );
    let mut layout = layout;
    let step = layout.step();
    assert!(
        step.max_move < options.ideal_edge_length * 0.1,
        "[A] and a cached settled layout barely moves: {step:?}"
    );
    // Nodes the cache does not know still get a position.
    let mut grown = data.clone();
    grown.nodes.push(Node {
        id: "fresh.md".to_string(),
        kind: NodeKind::Note,
        label: "fresh".to_string(),
        tags: vec![],
    });
    let layout = new_layout(&grown, Some(&cached), &options);
    let p = layout.positions();
    assert_eq!((p.len(), &p[..25]), (26, &cached[..]));
}

// ---- REQ-GRPH-7: the large-graph default -------------------------------------------------------------

#[test]
fn req_grph_7_above_the_node_limit_the_default_hides_ghosts_attachments_and_tags_and_says_so() {
    use regolith_markdown_graph::{LARGE_GRAPH_NODES, apply_large_graph_default};
    let f = Filter {
        show_unresolved: true,
        show_attachments: true,
        show_tags: true,
        ..Default::default()
    };
    // At the limit nothing changes and nothing is said.
    let (same, notice) = apply_large_graph_default(&f, LARGE_GRAPH_NODES, LARGE_GRAPH_NODES);
    assert_eq!(same, f);
    assert!(notice.is_none());
    // Above the limit the three kinds are off and the notice names what was hidden.
    let (big, notice) = apply_large_graph_default(&f, 12_000, LARGE_GRAPH_NODES);
    assert!(!big.show_unresolved && !big.show_attachments && !big.show_tags);
    let notice = notice.expect("a notice above the limit");
    assert_eq!(notice.nodes, 12_000);
    assert_eq!(notice.threshold, LARGE_GRAPH_NODES);
    assert_eq!(notice.hidden, vec!["ghost", "attachment", "tag"]);
    // Kinds that were already off are not reported as hidden.
    let (_, notice) = apply_large_graph_default(&Filter::default(), 12_000, LARGE_GRAPH_NODES);
    assert!(notice.expect("notice").hidden.is_empty());
}

// ---- REQ-GRPH-3 / 7: measurements only, no budget (D152, D176) ---------------------------------------------------

#[test]
fn req_grph_3_layout_step_time_at_small_node_counts_is_measured_without_a_budget() {
    use std::time::Instant;

    for &n in &[50usize, 100, 150, 300] {
        let data = ring_with_chords(n);
        let mut layout = new_layout(&data, None, &LayoutOptions::default());
        let _ = layout.step(); // warm-up, excluded from the measurement
        const ROUNDS: u32 = 20;
        let mut max_move_sum = 0.0f64;
        let start = Instant::now();
        for _ in 0..ROUNDS {
            let step = layout.step();
            assert!(step.max_move.is_finite(), "a finite force step");
            max_move_sum += f64::from(step.max_move);
        }
        let elapsed = start.elapsed();
        let us_per_step = elapsed.as_secs_f64() * 1.0e6 / f64::from(ROUNDS);
        println!(
            "REQ-GRPH-3 measured: n={n}, {ROUNDS} steps in {:.3}ms => {us_per_step:.1}us/step; no threshold is asserted",
            elapsed.as_secs_f64() * 1.0e3
        );
        assert_eq!(layout.positions().len(), n);
        assert!(us_per_step.is_finite() && us_per_step > 0.0 && max_move_sum.is_finite());
    }
}

#[test]
fn req_grph_7_cached_first_frame_setup_time_is_measured_without_a_budget() {
    use std::time::Instant;

    let nodes: Vec<Node> = (0..10_000)
        .map(|i| Node {
            id: format!("n{i}.md"),
            kind: NodeKind::Note,
            label: format!("n{i}"),
            tags: vec![],
        })
        .collect();
    let edges: Vec<Edge> = (0..50_000)
        .map(|i| Edge {
            from: nodes[i % 10_000].id.clone(),
            to: nodes[(i * 7 + 1) % 10_000].id.clone(),
            kind: EdgeKind::Wikilink,
        })
        .collect();
    let data = GraphData { nodes, edges };
    let cached: Positions = data
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let v = i as f32 * 0.01;
            (n.id.clone(), Point { x: v, y: -v })
        })
        .collect();

    let start = Instant::now();
    let text = positions_to_text(&cached);
    let restored = positions_from_text(&text);
    let layout = new_layout(&data, Some(&restored), &LayoutOptions::default());
    let first_frame = layout.positions();
    let elapsed = start.elapsed();

    println!(
        "REQ-GRPH-7 measured: {} nodes / {} edges, {} bytes of cached text, first frame from cache in {:.3}ms ({} positions); no threshold is asserted",
        data.nodes.len(),
        data.edges.len(),
        text.len(),
        elapsed.as_secs_f64() * 1.0e3,
        first_frame.len()
    );
    assert_eq!(
        first_frame, restored,
        "the first frame is the cache exactly"
    );
    assert_eq!(first_frame.len(), 10_000);
    assert!(
        first_frame
            .iter()
            .all(|(_, p)| p.x.is_finite() && p.y.is_finite())
    );
    assert!(elapsed.as_nanos() > 0);
}
