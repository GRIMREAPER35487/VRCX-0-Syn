//! The graph layout (`graphLayoutWorker.ts`, `mutualFriendsSigmaGraph.ts`):
//! ForceAtlas2 (strong gravity, Barnes-Hut above a few hundred nodes, graphology's
//! speed adaptation), then noverlap, then the community separation push
//! that is applied to the stored base positions.

use std::collections::HashMap;

use super::model::{clamp_number, Graph, LayoutKey, LayoutSettings, LAYOUT_DEFAULTS};

const SPACING_MIN: f64 = 8.;
const SPACING_MAX: f64 = 240.;
const ITERATIONS_MIN: f64 = 300.;
const ITERATIONS_MAX: f64 = 1500.;
/// `DEFAULT_MIN_NODE_SIZE` and `MAX_NODE_SIZE`.
pub const MIN_NODE_SIZE: f64 = 4.;
pub const MAX_NODE_SIZE: f64 = 22.;
const BARNES_HUT_THETA: f64 = 0.8;
/// Below this many nodes the repulsion is summed over all pairs.
const DIRECT_LIMIT: usize = 300;

/// A node's drawn size from its degree (`buildSigmaGraph`'s `baseSize`).
pub fn node_sizes(graph: &Graph, min_size: f64) -> Vec<f64> {
    let max_degree = graph.nodes.iter().map(|n| n.degree).max().unwrap_or(0);
    graph
        .nodes
        .iter()
        .map(|n| {
            min_size
                + if max_degree > 0 {
                    f64::from(n.degree) / f64::from(max_degree) * (MAX_NODE_SIZE - min_size)
                } else {
                    0.
                }
        })
        .collect()
}

/// A small seeded generator (the worker uses `Math.random`).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// `initPositions`: random points in a disc.
fn init_positions(count: usize, rng: &mut Rng) -> Vec<(f64, f64)> {
    let radius = (50f64).max((count as f64).sqrt() * 30.);
    (0..count)
        .map(|_| {
            let angle = rng.next() * std::f64::consts::TAU;
            let distance = rng.next().sqrt() * radius;
            (angle.cos() * distance, angle.sin() * distance)
        })
        .collect()
}

/// `buildFallbackLayout`: nodes on a circle.
pub fn fallback_layout(count: usize) -> Vec<(f64, f64)> {
    let radius = (50f64).max((count.max(1) as f64).sqrt() * 30.);
    (0..count)
        .map(|i| {
            let angle = i as f64 / count.max(1) as f64 * std::f64::consts::TAU;
            (angle.cos() * radius, angle.sin() * radius)
        })
        .collect()
}

/// What a layout run needs, so it can move to a background thread.
#[derive(Clone, Debug)]
pub struct LayoutRequest {
    pub node_count: usize,
    pub links: Vec<(usize, usize)>,
    pub sizes: Vec<f64>,
    pub iterations: f64,
    pub spacing: f64,
    pub seed: u64,
}

/// `runLayout` (reinitialised, no jitter): the base positions.
pub fn run_layout(request: &LayoutRequest) -> Vec<(f64, f64)> {
    let count = request.node_count;
    if count < 2 {
        return fallback_layout(count);
    }
    let mut rng = Rng(request.seed | 1);
    let mut positions = init_positions(count, &mut rng);
    let iterations = clamp_number(
        request.iterations,
        ITERATIONS_MIN,
        ITERATIONS_MAX,
        ITERATIONS_MIN,
    ) as usize;
    let spacing = clamp_number(request.spacing, SPACING_MIN, SPACING_MAX, SPACING_MIN);
    let t = clamp_number(
        (spacing - SPACING_MIN) / (SPACING_MAX - SPACING_MIN),
        0.,
        1.,
        0.,
    );
    force_atlas2(
        &mut positions,
        &request.links,
        iterations,
        lerp(1.6, 0.6, t),
        spacing,
    );
    noverlap(
        &mut positions,
        &request.sizes,
        clamp_number(((count as f64).sqrt() * 6.).round(), 200., 600., 200.) as usize,
        lerp(1.05, 1.35, t),
        lerp(1., 8., t),
    );
    positions
}

// ----------------------------------------------------------------- ForceAtlas2

struct Cell {
    x: f64,
    y: f64,
    size: f64,
    mass: f64,
    com_x: f64,
    com_y: f64,
    children: [usize; 4],
    body: Option<usize>,
}

impl Cell {
    fn new(x: f64, y: f64, size: f64) -> Self {
        Self {
            x,
            y,
            size,
            mass: 0.,
            com_x: 0.,
            com_y: 0.,
            children: [0; 4],
            body: None,
        }
    }
}

struct QuadTree {
    cells: Vec<Cell>,
}

impl QuadTree {
    fn build(positions: &[(f64, f64)], mass: &[f64]) -> Self {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for (x, y) in positions {
            min_x = min_x.min(*x);
            min_y = min_y.min(*y);
            max_x = max_x.max(*x);
            max_y = max_y.max(*y);
        }
        let size = (max_x - min_x).max(max_y - min_y).max(1e-9) * 1.0001;
        let mut tree = Self {
            cells: vec![Cell::new(min_x, min_y, size)],
        };
        for (i, (x, y)) in positions.iter().enumerate() {
            tree.insert(0, i, *x, *y, mass[i], positions, mass, 0);
        }
        tree
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        cell: usize,
        body: usize,
        x: f64,
        y: f64,
        m: f64,
        positions: &[(f64, f64)],
        mass: &[f64],
        depth: usize,
    ) {
        let total = self.cells[cell].mass + m;
        self.cells[cell].com_x = (self.cells[cell].com_x * self.cells[cell].mass + x * m) / total;
        self.cells[cell].com_y = (self.cells[cell].com_y * self.cells[cell].mass + y * m) / total;
        let was_empty = self.cells[cell].mass == 0.;
        self.cells[cell].mass = total;
        if was_empty {
            self.cells[cell].body = Some(body);
            return;
        }
        if depth >= 32 {
            // Coincident points stay summed in one cell.
            self.cells[cell].body = None;
            return;
        }
        if let Some(existing) = self.cells[cell].body.take() {
            let (ex, ey) = positions[existing];
            self.insert_child(
                cell,
                existing,
                ex,
                ey,
                mass[existing],
                positions,
                mass,
                depth,
            );
        }
        self.insert_child(cell, body, x, y, m, positions, mass, depth);
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_child(
        &mut self,
        cell: usize,
        body: usize,
        x: f64,
        y: f64,
        m: f64,
        positions: &[(f64, f64)],
        mass: &[f64],
        depth: usize,
    ) {
        let (cx, cy, half) = {
            let c = &self.cells[cell];
            (c.x + c.size / 2., c.y + c.size / 2., c.size / 2.)
        };
        let quadrant = usize::from(x >= cx) + 2 * usize::from(y >= cy);
        if self.cells[cell].children[quadrant] == 0 {
            let child = Cell::new(
                if quadrant & 1 == 1 { cx } else { cx - half },
                if quadrant & 2 == 2 { cy } else { cy - half },
                half,
            );
            self.cells.push(child);
            let at = self.cells.len() - 1;
            self.cells[cell].children[quadrant] = at;
        }
        let child = self.cells[cell].children[quadrant];
        self.insert(child, body, x, y, m, positions, mass, depth + 1);
    }

    /// The repulsion on body `i` at `(x, y)`: `scaling * mass_i * mass / d^2`
    /// along the offset, summed over the tree.
    fn repulsion(&self, i: usize, x: f64, y: f64, m: f64, scaling: f64) -> (f64, f64) {
        let (mut fx, mut fy) = (0., 0.);
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            let cell = &self.cells[at];
            if cell.mass == 0. {
                continue;
            }
            let leaf = cell.children.iter().all(|c| *c == 0);
            if leaf && cell.body == Some(i) {
                continue;
            }
            let dx = x - cell.com_x;
            let dy = y - cell.com_y;
            let d2 = dx * dx + dy * dy;
            if leaf || (d2 > 0. && cell.size * cell.size / d2 < BARNES_HUT_THETA * BARNES_HUT_THETA)
            {
                if d2 > 0. {
                    let factor = scaling * m * cell.mass / d2;
                    fx += dx * factor;
                    fy += dy * factor;
                }
                continue;
            }
            stack.extend(cell.children.iter().copied().filter(|c| *c != 0));
        }
        (fx, fy)
    }
}

/// graphology's `forceAtlas2.assign` with `strongGravityMode`,
/// `slowDown: 2` and the Barnes-Hut approximation for larger graphs.
pub fn force_atlas2(
    positions: &mut [(f64, f64)],
    links: &[(usize, usize)],
    iterations: usize,
    gravity: f64,
    scaling_ratio: f64,
) {
    let n = positions.len();
    if n == 0 {
        return;
    }
    let slow_down = 2.;
    let jitter_tolerance = 1.;
    let mut degree = vec![0usize; n];
    for (s, t) in links {
        degree[*s] += 1;
        degree[*t] += 1;
    }
    let mass: Vec<f64> = degree.iter().map(|d| *d as f64 + 1.).collect();
    let mut old_force = vec![(0f64, 0f64); n];
    let mut speed_efficiency = 1.;
    for _ in 0..iterations {
        let mut force = vec![(0f64, 0f64); n];
        // Repulsion.
        if n <= DIRECT_LIMIT {
            for i in 0..n {
                for j in (i + 1)..n {
                    let dx = positions[i].0 - positions[j].0;
                    let dy = positions[i].1 - positions[j].1;
                    let d2 = dx * dx + dy * dy;
                    if d2 > 0. {
                        let factor = scaling_ratio * mass[i] * mass[j] / d2;
                        force[i].0 += dx * factor;
                        force[i].1 += dy * factor;
                        force[j].0 -= dx * factor;
                        force[j].1 -= dy * factor;
                    }
                }
            }
        } else {
            let tree = QuadTree::build(positions, &mass);
            for i in 0..n {
                let (fx, fy) =
                    tree.repulsion(i, positions[i].0, positions[i].1, mass[i], scaling_ratio);
                force[i].0 += fx;
                force[i].1 += fy;
            }
        }
        // Strong gravity.
        for i in 0..n {
            let factor = scaling_ratio * mass[i] * gravity;
            force[i].0 -= positions[i].0 * factor;
            force[i].1 -= positions[i].1 * factor;
        }
        // Attraction along links.
        for (s, t) in links {
            let dx = positions[*s].0 - positions[*t].0;
            let dy = positions[*s].1 - positions[*t].1;
            force[*s].0 -= dx;
            force[*s].1 -= dy;
            force[*t].0 += dx;
            force[*t].1 += dy;
        }
        // Speed adaptation.
        let mut total_swinging = 0.;
        let mut total_traction = 0.;
        for i in 0..n {
            let (fx, fy) = force[i];
            let (ox, oy) = old_force[i];
            total_swinging += mass[i] * ((ox - fx).powi(2) + (oy - fy).powi(2)).sqrt();
            total_traction += mass[i] * ((ox + fx).powi(2) + (oy + fy).powi(2)).sqrt() / 2.;
        }
        let optimal_tolerance = 0.05 * (n as f64).sqrt();
        let min_jitter = optimal_tolerance.sqrt();
        let mut jitter = jitter_tolerance
            * min_jitter.max(10f64.min(optimal_tolerance * total_traction / (n as f64).powi(2)));
        let min_efficiency = 0.05;
        if total_traction > 0. && total_swinging / total_traction > 2. {
            if speed_efficiency > min_efficiency {
                speed_efficiency *= 0.5;
            }
            jitter = jitter.max(jitter_tolerance);
        }
        let target_efficiency = if total_swinging > 0. {
            jitter * total_traction / total_swinging
        } else {
            f64::INFINITY
        };
        if total_swinging > jitter * total_traction {
            if speed_efficiency > min_efficiency {
                speed_efficiency *= 0.7;
            }
        } else if speed_efficiency < 1000. {
            speed_efficiency *= 1.3;
        }
        let max_rise = 0.5;
        speed_efficiency += (target_efficiency - speed_efficiency).min(max_rise * speed_efficiency);
        // Move.
        for i in 0..n {
            let (fx, fy) = force[i];
            let (ox, oy) = old_force[i];
            let swinging = mass[i] * ((ox - fx).powi(2) + (oy - fy).powi(2)).sqrt();
            let factor = speed_efficiency / (1. + (speed_efficiency * swinging).sqrt());
            positions[i].0 += fx * factor / slow_down;
            positions[i].1 += fy * factor / slow_down;
        }
        old_force = force;
    }
}

// -------------------------------------------------------------------- Noverlap

/// graphology's noverlap: nodes closer than their sizes (times `ratio`, plus
/// `margin`) are pushed apart until none overlap or `max_iterations` pass.
pub fn noverlap(
    positions: &mut [(f64, f64)],
    sizes: &[f64],
    max_iterations: usize,
    ratio: f64,
    margin: f64,
) {
    let n = positions.len();
    if n < 2 {
        return;
    }
    let max_size = sizes.iter().cloned().fold(0., f64::max);
    let cell = ((max_size * ratio + margin) * 2.).max(1.);
    let speed = 3.;
    let expansion = 1.1;
    for _ in 0..max_iterations {
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, (x, y)) in positions.iter().enumerate() {
            grid.entry(((x / cell).floor() as i64, (y / cell).floor() as i64))
                .or_default()
                .push(i);
        }
        let mut shift = vec![(0f64, 0f64); n];
        let mut any = false;
        for i in 0..n {
            let (x, y) = positions[i];
            let (gx, gy) = ((x / cell).floor() as i64, (y / cell).floor() as i64);
            for ox in -1..=1 {
                for oy in -1..=1 {
                    let Some(bucket) = grid.get(&(gx + ox, gy + oy)) else {
                        continue;
                    };
                    for &j in bucket {
                        if j <= i {
                            continue;
                        }
                        let dx = positions[j].0 - x;
                        let dy = positions[j].1 - y;
                        let reach = (sizes[i] + sizes[j]) * ratio + margin;
                        let d2 = dx * dx + dy * dy;
                        if d2 >= reach * reach {
                            continue;
                        }
                        any = true;
                        let d = d2.sqrt();
                        let (ux, uy) = if d > 1e-9 {
                            (dx / d, dy / d)
                        } else {
                            // Coincident: separate along a fixed axis.
                            (1., 0.)
                        };
                        let push = (reach - d) / 2. * expansion * speed / 3.;
                        shift[i].0 -= ux * push;
                        shift[i].1 -= uy * push;
                        shift[j].0 += ux * push;
                        shift[j].1 += uy * push;
                    }
                }
            }
        }
        if !any {
            break;
        }
        for i in 0..n {
            positions[i].0 += shift[i].0;
            positions[i].1 += shift[i].1;
        }
    }
}

// ------------------------------------------------------- Community separation

/// `applyMutualFriendsCommunitySeparation`: each community moves away from
/// the graph's centre by `separation * 80`; with no separation the base
/// positions are used as they are. `community[i]` is node i's community
/// (-1 when unassigned).
pub fn separate_communities(
    base: &[(f64, f64)],
    community: &[i64],
    settings: &LayoutSettings,
) -> Vec<(f64, f64)> {
    let separation = clamp_number(
        settings.community_separation,
        LayoutKey::Separation.limits().0,
        LayoutKey::Separation.limits().1,
        LAYOUT_DEFAULTS.community_separation,
    );
    if separation <= 0. {
        return base.to_vec();
    }
    let mut buckets: Vec<(i64, Vec<usize>)> = Vec::new();
    let mut at: HashMap<i64, usize> = HashMap::new();
    for (i, c) in community.iter().enumerate() {
        match at.get(c) {
            Some(b) => buckets[*b].1.push(i),
            None => {
                at.insert(*c, buckets.len());
                buckets.push((*c, vec![i]));
            }
        }
    }
    let total = base.len().max(1) as f64;
    let centres: Vec<(f64, f64)> = buckets
        .iter()
        .map(|(_, members)| {
            let len = members.len().max(1) as f64;
            let (sx, sy) = members
                .iter()
                .fold((0., 0.), |(sx, sy), m| (sx + base[*m].0, sy + base[*m].1));
            (sx / len, sy / len)
        })
        .collect();
    let (gx, gy) =
        buckets
            .iter()
            .zip(&centres)
            .fold((0., 0.), |(gx, gy), ((_, members), (cx, cy))| {
                let len = members.len() as f64;
                (gx + cx * len, gy + cy * len)
            });
    let (gx, gy) = (gx / total, gy / total);
    let mut out = base.to_vec();
    for ((_, members), (cx, cy)) in buckets.iter().zip(&centres) {
        let dx = cx - gx;
        let dy = cy - gy;
        let distance = (dx * dx + dy * dy).sqrt();
        let distance = if distance == 0. { 1. } else { distance };
        let push_x = dx / distance * separation * 80.;
        let push_y = dy / distance * separation * 80.;
        for m in members {
            out[*m].0 += push_x;
            out[*m].1 += push_y;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(count: usize, links: Vec<(usize, usize)>) -> LayoutRequest {
        LayoutRequest {
            node_count: count,
            links,
            sizes: vec![6.; count],
            iterations: 300.,
            spacing: 60.,
            seed: 7,
        }
    }

    fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
    }

    #[test]
    fn layout_is_finite_deterministic_and_overlap_free() {
        let links: Vec<(usize, usize)> = (0..19).map(|i| (i, i + 1)).collect();
        let r = request(20, links);
        let a = run_layout(&r);
        let b = run_layout(&r);
        assert_eq!(a, b);
        assert!(a.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
        for i in 0..a.len() {
            for j in (i + 1)..a.len() {
                assert!(dist(a[i], a[j]) >= 11.9, "{i} {j} overlap");
            }
        }
    }

    #[test]
    fn linked_nodes_end_up_nearer_than_unlinked() {
        let mut links: Vec<(usize, usize)> = Vec::new();
        for i in 0..5 {
            for j in (i + 1)..5 {
                links.push((i, j));
                links.push((i + 5, j + 5));
            }
        }
        let mut a = init_positions(10, &mut Rng(7 | 1));
        force_atlas2(&mut a, &links, 300, 0.05, 2.);
        let (mut inside, mut ni, mut across, mut na) = (0., 0., 0., 0.);
        for i in 0..10 {
            for j in (i + 1)..10 {
                if (i < 5) == (j < 5) {
                    inside += dist(a[i], a[j]);
                    ni += 1.;
                } else {
                    across += dist(a[i], a[j]);
                    na += 1.;
                }
            }
        }
        let (inside, across) = (inside / ni, across / na);
        assert!(inside < across, "{inside} !< {across}");
    }

    #[test]
    fn barnes_hut_path_runs_for_large_graphs() {
        let count = 400;
        let links: Vec<(usize, usize)> = (1..count).map(|i| (i / 2, i)).collect();
        let mut r = request(count, links);
        r.iterations = 300.;
        let positions = run_layout(&r);
        assert_eq!(positions.len(), count);
        assert!(positions
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite()));
    }

    #[test]
    fn tiny_graphs_use_the_fallback() {
        assert!(run_layout(&request(0, vec![])).is_empty());
        let one = run_layout(&request(1, vec![]));
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn noverlap_separates_coincident_nodes() {
        let mut p = vec![(0., 0.), (0., 0.), (1., 0.)];
        noverlap(&mut p, &[5., 5., 5.], 300, 1., 1.);
        assert!(dist(p[0], p[1]) >= 10.9);
        assert!(dist(p[1], p[2]) >= 10.9);
    }

    #[test]
    fn separation_pushes_communities_apart_and_zero_keeps_base() {
        let base = vec![(-10., 0.), (-12., 0.), (10., 0.), (12., 0.)];
        let community = vec![0, 0, 1, 1];
        let mut settings = LAYOUT_DEFAULTS;
        settings.community_separation = 0.;
        assert_eq!(separate_communities(&base, &community, &settings), base);
        settings.community_separation = 1.;
        let out = separate_communities(&base, &community, &settings);
        assert_eq!(out[0].0, -10. - 80.);
        assert_eq!(out[3].0, 12. + 80.);
        assert_eq!(out[0].1, 0.);
    }

    #[test]
    fn sizes_scale_with_degree() {
        use crate::mutual_graph::model::{Graph, Node};
        let node = |degree| Node {
            id: String::new(),
            label: String::new(),
            last_fetched_at: None,
            opted_out: false,
            degree,
            mutual_count: degree,
        };
        let g = Graph {
            nodes: vec![node(10), node(0)],
            links: vec![],
        };
        assert_eq!(node_sizes(&g, MIN_NODE_SIZE), vec![22., 4.]);
    }
}
