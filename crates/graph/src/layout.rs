//! Force-directed layout (REQ-GRPH-3, REQ-GRPH-4, REQ-GRPH-7).
#![allow(clippy::needless_range_loop)] // index loops over parallel arrays read clearer here
//!
//! Fruchterman-Reingold forces with a cooling cap on how far a node moves in one step, a weak pull to
//! the middle so that components stay together, and Barnes-Hut approximation of the repulsion on larger
//! graphs. Everything is deterministic: no hash order, no threads, a seeded generator.

use std::collections::HashMap;

use crate::contract::{
    CancelToken, GraphData, Layout, LayoutOptions, Point, Positions, RunReport, StepReport,
};

const COOLING: f32 = 0.98;
const GRAVITY: f32 = 0.02;
/// The pull on a node without links. Nothing else holds it, so with the common pull such nodes form a wide
/// ring, and the linked notes in the middle shrink to a knot when the whole graph is shown (U32).
const LOOSE_GRAVITY: f32 = 0.1;
/// Graphs up to this size use exact pairwise repulsion.
const EXACT_LIMIT: usize = 200;

struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A float in [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

pub(crate) struct LayoutImpl {
    ids: Vec<String>,
    pos: Vec<Point>,
    pinned: Vec<bool>,
    edges: Vec<(usize, usize)>,
    raw_edges: Vec<(String, String)>,
    options: LayoutOptions,
    temperature: f32,
    settled: bool,
    rng: SplitMix,
}

fn edge_pairs(data: &GraphData) -> Vec<(String, String)> {
    data.edges
        .iter()
        .map(|e| (e.from.clone(), e.to.clone()))
        .collect()
}

fn resolve_edges(ids: &[String], raw: &[(String, String)]) -> Vec<(usize, usize)> {
    let index: HashMap<&str, usize> = ids
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    raw.iter()
        .filter_map(|(a, b)| {
            let (a, b) = (*index.get(a.as_str())?, *index.get(b.as_str())?);
            (a != b).then_some((a, b))
        })
        .collect()
}

pub(crate) fn create(
    data: &GraphData,
    previous: Option<&Positions>,
    options: &LayoutOptions,
) -> Box<dyn Layout> {
    let ids: Vec<String> = data.nodes.iter().map(|n| n.id.clone()).collect();
    let raw_edges = edge_pairs(data);
    let edges = resolve_edges(&ids, &raw_edges);
    let known: HashMap<&str, Point> = previous
        .map(|p| p.iter().map(|(id, pt)| (id.as_str(), *pt)).collect())
        .unwrap_or_default();
    let mut layout = LayoutImpl {
        pos: vec![Point::default(); ids.len()],
        pinned: vec![false; ids.len()],
        ids,
        edges,
        raw_edges,
        options: options.clone(),
        temperature: options.ideal_edge_length,
        settled: false,
        rng: SplitMix(options.seed ^ 0xA5A5_5A5A_1234_5678),
    };
    let n = layout.ids.len();
    let radius = options.ideal_edge_length * (n as f32).sqrt().max(1.0);
    let mut placed = vec![false; n];
    let mut all_known = n > 0;
    for i in 0..n {
        if let Some(p) = known.get(layout.ids[i].as_str()) {
            layout.pos[i] = *p;
            placed[i] = true;
        } else {
            all_known = false;
        }
    }
    // Nodes the cache does not know: next to a placed neighbour, else somewhere in a disk.
    for i in 0..n {
        if placed[i] {
            continue;
        }
        let anchor = layout.edges.iter().find_map(|&(a, b)| {
            if a == i && placed[b] {
                Some(b)
            } else if b == i && placed[a] {
                Some(a)
            } else {
                None
            }
        });
        layout.pos[i] = match anchor {
            Some(j) => layout.near(layout.pos[j]),
            None => {
                let angle = layout.rng.unit() * std::f32::consts::TAU;
                let r = radius * layout.rng.unit().sqrt();
                Point {
                    x: r * angle.cos(),
                    y: r * angle.sin(),
                }
            }
        };
        placed[i] = true;
    }
    if previous.is_some() && n > 0 {
        layout.temperature = if all_known {
            options.ideal_edge_length * 0.02
        } else {
            options.ideal_edge_length * 0.25
        };
    }
    layout.settled = n == 0;
    Box::new(layout)
}

impl LayoutImpl {
    /// A point within one edge length of `p`.
    fn near(&mut self, p: Point) -> Point {
        let angle = self.rng.unit() * std::f32::consts::TAU;
        let r = self.options.ideal_edge_length * (0.5 + 0.5 * self.rng.unit());
        Point {
            x: p.x + r * angle.cos(),
            y: p.y + r * angle.sin(),
        }
    }

    fn forces(&self) -> Vec<(f32, f32)> {
        let n = self.pos.len();
        let k = self.options.ideal_edge_length;
        let mut f = vec![(0.0f32, 0.0f32); n];
        // Repulsion.
        if n <= EXACT_LIMIT {
            for i in 0..n {
                for j in i + 1..n {
                    let (dx, dy, d) = self.delta(i, j);
                    let mag = k * k / d;
                    let (ux, uy) = (dx / d, dy / d);
                    f[i].0 += ux * mag;
                    f[i].1 += uy * mag;
                    f[j].0 -= ux * mag;
                    f[j].1 -= uy * mag;
                }
            }
        } else {
            let tree = QuadTree::build(&self.pos);
            for (i, fi) in f.iter_mut().enumerate() {
                let (fx, fy) = tree.repulsion(i, self.pos[i], k, self.options.theta);
                fi.0 += fx;
                fi.1 += fy;
            }
        }
        // Attraction along edges.
        for &(a, b) in &self.edges {
            let (dx, dy, d) = self.delta(a, b);
            let mag = d * d / k;
            let (ux, uy) = (dx / d, dy / d);
            f[a].0 -= ux * mag;
            f[a].1 -= uy * mag;
            f[b].0 += ux * mag;
            f[b].1 += uy * mag;
        }
        // A weak pull to the middle.
        let mut linked = vec![false; n];
        for &(a, b) in &self.edges {
            linked[a] = true;
            linked[b] = true;
        }
        for (i, fi) in f.iter_mut().enumerate() {
            let pull = if linked[i] { GRAVITY } else { LOOSE_GRAVITY };
            fi.0 -= self.pos[i].x * pull;
            fi.1 -= self.pos[i].y * pull;
        }
        f
    }

    /// The vector from node `i` to node `j` and its length, never zero.
    fn delta(&self, i: usize, j: usize) -> (f32, f32, f32) {
        let mut dx = self.pos[i].x - self.pos[j].x;
        let mut dy = self.pos[i].y - self.pos[j].y;
        let mut d = (dx * dx + dy * dy).sqrt();
        if d < 1e-3 {
            dx = 0.01 * ((i % 7) as f32 + 1.0);
            dy = 0.01 * ((j % 5) as f32 + 1.0);
            d = (dx * dx + dy * dy).sqrt();
        }
        (dx, dy, d)
    }
}

impl Layout for LayoutImpl {
    fn positions(&self) -> Positions {
        self.ids
            .iter()
            .cloned()
            .zip(self.pos.iter().copied())
            .collect()
    }

    fn step(&mut self) -> StepReport {
        if self.settled {
            return StepReport {
                max_move: 0.0,
                settled: true,
            };
        }
        let f = self.forces();
        let mut max_move = 0.0f32;
        for (i, (fx, fy)) in f.into_iter().enumerate() {
            if self.pinned[i] {
                continue;
            }
            let len = (fx * fx + fy * fy).sqrt();
            if len > 0.0 {
                let m = len.min(self.temperature);
                self.pos[i].x += fx / len * m;
                self.pos[i].y += fy / len * m;
                max_move = max_move.max(m);
            }
        }
        self.temperature *= COOLING;
        if max_move < self.options.settle_threshold {
            self.settled = true;
        }
        StepReport {
            max_move,
            settled: self.settled,
        }
    }

    fn run(&mut self, cancel: &CancelToken, max_steps: u32) -> RunReport {
        let mut steps = 0;
        while steps < max_steps {
            if cancel.is_cancelled() {
                return RunReport {
                    steps,
                    settled: self.settled,
                    cancelled: true,
                };
            }
            if self.settled {
                break;
            }
            self.step();
            steps += 1;
        }
        RunReport {
            steps,
            settled: self.settled,
            cancelled: false,
        }
    }

    fn is_settled(&self) -> bool {
        self.settled
    }

    fn update(&mut self, data: &GraphData) {
        let ids: Vec<String> = data.nodes.iter().map(|n| n.id.clone()).collect();
        let raw = edge_pairs(data);
        if ids == self.ids && raw == self.raw_edges {
            return;
        }
        let old: HashMap<String, (Point, bool)> = self
            .ids
            .iter()
            .cloned()
            .zip(self.pos.iter().copied().zip(self.pinned.iter().copied()))
            .collect();
        let edges = resolve_edges(&ids, &raw);
        let n = ids.len();
        let mut pos = vec![Point::default(); n];
        let mut pinned = vec![false; n];
        let mut placed = vec![false; n];
        for i in 0..n {
            if let Some((p, pin)) = old.get(&ids[i]) {
                pos[i] = *p;
                pinned[i] = *pin;
                placed[i] = true;
            }
        }
        self.ids = ids;
        self.edges = edges;
        self.raw_edges = raw;
        for i in 0..n {
            if placed[i] {
                continue;
            }
            let anchor = self.edges.iter().find_map(|&(a, b)| {
                if a == i && placed[b] {
                    Some(b)
                } else if b == i && placed[a] {
                    Some(a)
                } else {
                    None
                }
            });
            pos[i] = match anchor {
                Some(j) => self.near(pos[j]),
                None => {
                    let angle = self.rng.unit() * std::f32::consts::TAU;
                    let r = self.options.ideal_edge_length
                        * (n as f32).sqrt().max(1.0)
                        * self.rng.unit().sqrt();
                    Point {
                        x: r * angle.cos(),
                        y: r * angle.sin(),
                    }
                }
            };
            placed[i] = true;
        }
        self.pos = pos;
        self.pinned = pinned;
        // A small reheat: with a cooling of 0.98 a node can travel about 50 times the temperature, so
        // 0.02 of an edge length lets the new nodes find their place while settled ones stay put (REQ-GRPH-4).
        self.temperature = self.options.ideal_edge_length * 0.02;
        self.settled = n == 0;
    }

    fn pin(&mut self, id: &str, to: Point) {
        if let Some(i) = self.ids.iter().position(|x| x == id) {
            self.pos[i] = to;
            self.pinned[i] = true;
            self.settled = false;
            self.temperature = self.temperature.max(self.options.ideal_edge_length * 0.25);
        }
    }

    fn unpin(&mut self, id: &str) {
        if let Some(i) = self.ids.iter().position(|x| x == id)
            && self.pinned[i]
        {
            self.pinned[i] = false;
            self.settled = false;
            self.temperature = self.temperature.max(self.options.ideal_edge_length * 0.25);
        }
    }

    fn hit_test(&self, at: Point, radius: f32) -> Option<String> {
        let mut best: Option<(f32, usize)> = None;
        for (i, p) in self.pos.iter().enumerate() {
            let d = ((p.x - at.x).powi(2) + (p.y - at.y).powi(2)).sqrt();
            if d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| self.ids[i].clone())
    }
}

/// A quadtree with the centre of mass of each cell, for Barnes-Hut repulsion.
struct QuadTree {
    cells: Vec<Cell>,
}

struct Cell {
    mass: f32,
    cx: f32,
    cy: f32,
    size: f32,
    /// Index of the only body of a leaf with one body.
    body: Option<usize>,
    children: [Option<usize>; 4],
}

impl QuadTree {
    fn build(points: &[Point]) -> QuadTree {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in points {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        let size = (x1 - x0).max(y1 - y0).max(1.0);
        let mut tree = QuadTree { cells: Vec::new() };
        let all: Vec<usize> = (0..points.len()).collect();
        tree.insert_group(points, all, x0, y0, size, 0);
        tree
    }

    fn insert_group(
        &mut self,
        pts: &[Point],
        bodies: Vec<usize>,
        x0: f32,
        y0: f32,
        size: f32,
        depth: u32,
    ) -> usize {
        let id = self.cells.len();
        let mass = bodies.len() as f32;
        let (sx, sy) = bodies.iter().fold((0.0f32, 0.0f32), |(ax, ay), &b| {
            (ax + pts[b].x, ay + pts[b].y)
        });
        self.cells.push(Cell {
            mass,
            cx: sx / mass.max(1.0),
            cy: sy / mass.max(1.0),
            size,
            body: if bodies.len() == 1 {
                Some(bodies[0])
            } else {
                None
            },
            children: [None; 4],
        });
        if bodies.len() > 1 && depth < 24 {
            let half = size / 2.0;
            let (mx, my) = (x0 + half, y0 + half);
            let mut quads: [Vec<usize>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for &b in &bodies {
                let q = usize::from(pts[b].x >= mx) + 2 * usize::from(pts[b].y >= my);
                quads[q].push(b);
            }
            for (q, group) in quads.into_iter().enumerate() {
                if group.is_empty() {
                    continue;
                }
                let qx = x0 + if q % 2 == 1 { half } else { 0.0 };
                let qy = y0 + if q / 2 == 1 { half } else { 0.0 };
                let child = self.insert_group(pts, group, qx, qy, half, depth + 1);
                self.cells[id].children[q] = Some(child);
            }
        }
        id
    }

    fn repulsion(&self, i: usize, at: Point, k: f32, theta: f32) -> (f32, f32) {
        let mut total = (0.0f32, 0.0f32);
        if self.cells.is_empty() {
            return total;
        }
        let mut stack = vec![0usize];
        while let Some(c) = stack.pop() {
            let cell = &self.cells[c];
            if cell.body == Some(i) {
                continue;
            }
            let mut dx = at.x - cell.cx;
            let mut dy = at.y - cell.cy;
            let mut d = (dx * dx + dy * dy).sqrt();
            let leaf = cell.children.iter().all(Option::is_none);
            if leaf || cell.size / d.max(1e-3) < theta {
                if d < 1e-3 {
                    dx = 0.01 * ((i % 7) as f32 + 1.0);
                    dy = 0.01;
                    d = (dx * dx + dy * dy).sqrt();
                }
                let mag = k * k / d * cell.mass;
                total.0 += dx / d * mag;
                total.1 += dy / d * mag;
            } else {
                stack.extend(cell.children.iter().flatten().copied());
            }
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Edge, EdgeKind, Node, NodeKind};

    fn ring(n: usize) -> GraphData {
        let nodes: Vec<Node> = (0..n)
            .map(|i| Node {
                id: format!("n{i}"),
                kind: NodeKind::Note,
                label: format!("n{i}"),
                tags: vec![],
            })
            .collect();
        let edges = (0..n)
            .map(|i| Edge {
                from: format!("n{i}"),
                to: format!("n{}", (i + 1) % n),
                kind: EdgeKind::Wikilink,
            })
            .collect();
        GraphData { nodes, edges }
    }

    #[test]
    fn a_small_ring_settles_deterministically() {
        let run = || {
            let mut l = create(&ring(12), None, &LayoutOptions::default());
            let r = l.run(&CancelToken::new(), 5_000);
            assert!(r.settled);
            l.positions()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn large_graphs_use_the_tree_and_still_move() {
        let mut l = create(&ring(400), None, &LayoutOptions::default());
        let before = l.positions();
        l.step();
        assert_ne!(before, l.positions());
    }
}
