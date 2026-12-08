//! Colours and communities: `mutualFriendsPalette.ts`,
//! `mutualFriendsSigmaColors.ts` and `mutualFriendsCommunities.ts`
//! (graphology's Louvain, ported as a deterministic modularity optimisation
//! with the same ranking and naming rules).

use std::collections::HashMap;

use gpui::Hsla;

use super::model::Graph;

/// A colour as `[r, g, b]` in 0..255 and an alpha in 0..1.
pub type Rgba = [f32; 4];

const FALLBACK: Rgba = [148., 163., 184., 1.];

/// `parseGraphColor`: `#rgb`, `#rrggbb`, `#rrggbbaa` or `rgb[a](...)`.
pub fn parse_color(value: &str) -> Rgba {
    let input = value.trim();
    if let Some(hex) = input.strip_prefix('#') {
        let byte = |s: &str| u8::from_str_radix(s, 16).ok().map(f32::from);
        let double = |c: &str| byte(&format!("{c}{c}"));
        return match hex.len() {
            3 => (|| {
                Some([
                    double(&hex[0..1])?,
                    double(&hex[1..2])?,
                    double(&hex[2..3])?,
                    1.,
                ])
            })()
            .unwrap_or(FALLBACK),
            6 | 8 => (|| {
                let alpha = if hex.len() == 8 {
                    byte(&hex[6..8])? / 255.
                } else {
                    1.
                };
                Some([
                    byte(&hex[0..2])?,
                    byte(&hex[2..4])?,
                    byte(&hex[4..6])?,
                    alpha,
                ])
            })()
            .unwrap_or(FALLBACK),
            _ => FALLBACK,
        };
    }
    let Some(start) = input.find('(') else {
        return FALLBACK;
    };
    let Some(end) = input.rfind(')') else {
        return FALLBACK;
    };
    let parts: Vec<f32> = input[start + 1..end]
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter_map(|p| p.parse::<f32>().ok())
        .collect();
    if parts.len() < 3 {
        return FALLBACK;
    }
    [
        parts[0],
        parts[1],
        parts[2],
        parts.get(3).copied().unwrap_or(1.),
    ]
}

/// `mixGraphColors`.
pub fn mix(from: Rgba, to: Rgba, progress: f32) -> Rgba {
    let ratio = progress.clamp(0., 1.);
    let channel = |i: usize| (from[i] + (to[i] - from[i]) * ratio).round();
    [
        channel(0),
        channel(1),
        channel(2),
        from[3] + (to[3] - from[3]) * ratio,
    ]
}

/// The colour as GPUI's.
pub fn hsla(color: Rgba) -> Hsla {
    gpui::Rgba {
        r: color[0] / 255.,
        g: color[1] / 255.,
        b: color[2] / 255.,
        a: color[3],
    }
    .into()
}

/// The colour with its alpha scaled.
pub fn fade(color: Rgba, alpha: f32) -> Rgba {
    [color[0], color[1], color[2], color[3] * alpha]
}

const DARK_PALETTE: [&str; 9] = [
    "#7c8cf8", "#5ec98d", "#e8b45c", "#ef7a83", "#5fb6e0", "#b085e8", "#4ec9c0", "#f0925e",
    "#e984c4",
];
const LIGHT_PALETTE: [&str; 9] = [
    "#4f5fd9", "#2f9e63", "#c08321", "#d2545f", "#2f8fc4", "#8a5cd0", "#1f9a92", "#cf6b32",
    "#c85aa0",
];
/// `MUTUAL_GRAPH_NAMED_COMMUNITY_LIMIT`.
pub const NAMED_COMMUNITY_LIMIT: usize = 6;

/// `buildMutualFriendsGraphTheme`.
#[derive(Clone, Debug)]
pub struct GraphTheme {
    pub palette: Vec<Rgba>,
    pub neutral: Rgba,
    pub background: Rgba,
    pub edge: Rgba,
    pub edge_cross: Rgba,
    pub edge_active: Rgba,
    pub label: Rgba,
}

impl GraphTheme {
    pub fn new(dark: bool) -> Self {
        let palette = if dark { &DARK_PALETTE } else { &LIGHT_PALETTE };
        let pick = |dark_value: &str, light_value: &str| {
            parse_color(if dark { dark_value } else { light_value })
        };
        Self {
            palette: palette.iter().map(|c| parse_color(c)).collect(),
            neutral: pick("#6b7280", "#a1a8b3"),
            background: pick("#0a0a0a", "#ffffff"),
            edge: pick("#242c37", "#dfe4ea"),
            edge_cross: pick("#4d5f78", "#a3b0c2"),
            edge_active: pick("#8fa3bd", "#64748b"),
            label: pick("#e2e8f0", "#111827"),
        }
    }

    /// `communityColor`.
    pub fn community_color(&self, index: i64, named: bool) -> Rgba {
        if !named || self.palette.is_empty() || index < 0 {
            return self.neutral;
        }
        self.palette
            .get(index as usize)
            .copied()
            .unwrap_or(self.neutral)
    }
}

/// `MutualFriendCommunity`.
#[derive(Clone, Debug, PartialEq)]
pub struct Community {
    pub index: usize,
    pub size: usize,
    pub label: String,
    pub is_named: bool,
}

/// `MutualFriendCommunityAssignment`.
#[derive(Clone, Debug, Default)]
pub struct Assignment {
    pub community_of: HashMap<String, usize>,
    pub communities: Vec<Community>,
}

const MIN_NAMED_COMMUNITY_SIZE: usize = 2;

/// Louvain's two phases on an undirected, unweighted graph. Returns the
/// community number of each node (consecutive from 0, in order of first
/// appearance). Deterministic: nodes are visited in index order.
pub fn louvain(node_count: usize, links: &[(usize, usize)], resolution: f64) -> Vec<usize> {
    // Level 0 adjacency with weights; self loops carry twice their weight.
    let mut adjacency: Vec<HashMap<usize, f64>> = vec![HashMap::new(); node_count];
    for (s, t) in links {
        if s == t {
            continue;
        }
        *adjacency[*s].entry(*t).or_insert(0.) += 1.;
        *adjacency[*t].entry(*s).or_insert(0.) += 1.;
    }
    let total_weight: f64 = adjacency
        .iter()
        .map(|m| m.values().sum::<f64>())
        .sum::<f64>()
        / 2.;
    // `membership[i]`: the community of original node i at the current level.
    let mut membership: Vec<usize> = (0..node_count).collect();
    if total_weight == 0. {
        return membership;
    }
    let m2 = total_weight * 2.;
    let mut level_adj = adjacency;
    let mut level_self: Vec<f64> = vec![0.; node_count];
    let mut level_nodes: Vec<Vec<usize>> = (0..node_count).map(|i| vec![i]).collect();

    loop {
        let n = level_adj.len();
        let degree: Vec<f64> = (0..n)
            .map(|i| level_adj[i].values().sum::<f64>() + 2. * level_self[i])
            .collect();
        let mut community: Vec<usize> = (0..n).collect();
        let mut community_degree = degree.clone();
        let mut moved_any = false;
        loop {
            let mut moved = false;
            for node in 0..n {
                let current = community[node];
                // Weight from `node` to each neighbouring community.
                let mut to: HashMap<usize, f64> = HashMap::new();
                for (neighbour, weight) in &level_adj[node] {
                    *to.entry(community[*neighbour]).or_insert(0.) += weight;
                }
                community_degree[current] -= degree[node];
                let gain = |c: usize, weight: f64| {
                    weight - resolution * degree[node] * community_degree[c] / m2
                };
                let mut best = current;
                let mut best_gain = gain(current, to.get(&current).copied().unwrap_or(0.));
                let mut candidates: Vec<(&usize, &f64)> = to.iter().collect();
                candidates.sort_by_key(|(c, _)| **c);
                for (c, weight) in candidates {
                    let g = gain(*c, *weight);
                    if g > best_gain + 1e-12 {
                        best_gain = g;
                        best = *c;
                    }
                }
                community_degree[best] += degree[node];
                if best != current {
                    community[node] = best;
                    moved = true;
                    moved_any = true;
                }
            }
            if !moved {
                break;
            }
        }
        if !moved_any {
            break;
        }
        // Renumber and aggregate.
        let mut renumber: HashMap<usize, usize> = HashMap::new();
        for c in &community {
            let next = renumber.len();
            renumber.entry(*c).or_insert(next);
        }
        let count = renumber.len();
        let mut next_adj: Vec<HashMap<usize, f64>> = vec![HashMap::new(); count];
        let mut next_self = vec![0.; count];
        let mut next_nodes: Vec<Vec<usize>> = vec![Vec::new(); count];
        for node in 0..n {
            let c = renumber[&community[node]];
            next_self[c] += level_self[node];
            next_nodes[c].append(&mut level_nodes[node]);
            for (neighbour, weight) in &level_adj[node] {
                let other = renumber[&community[*neighbour]];
                if other == c {
                    // Each inside link is seen from both ends.
                    next_self[c] += weight / 2.;
                } else {
                    *next_adj[c].entry(other).or_insert(0.) += weight;
                }
            }
        }
        for (c, nodes) in next_nodes.iter().enumerate() {
            for original in nodes {
                membership[*original] = c;
            }
        }
        let done = count == n;
        level_adj = next_adj;
        level_self = next_self;
        level_nodes = next_nodes;
        if done {
            break;
        }
    }
    let mut renumber: HashMap<usize, usize> = HashMap::new();
    membership
        .iter()
        .map(|c| {
            let next = renumber.len();
            *renumber.entry(*c).or_insert(next)
        })
        .collect()
}

/// `assignMutualFriendCommunities`: communities ranked by size (larger
/// first, then by their raw id), the first few named, each labelled by its
/// best-connected member.
pub fn assign_communities(graph: &Graph, named_limit: usize, min_named: usize) -> Assignment {
    assign_communities_with(graph, named_limit, min_named, 1.)
}

/// [`assign_communities`] with Louvain's `resolution` (the user dialog's
/// ego graph uses 0.6).
pub fn assign_communities_with(
    graph: &Graph,
    named_limit: usize,
    min_named: usize,
    resolution: f64,
) -> Assignment {
    let mut assignment = Assignment::default();
    if graph.nodes.is_empty() {
        return assignment;
    }
    let raw: Vec<String> = if graph.links.is_empty() {
        vec!["isolated".to_string(); graph.nodes.len()]
    } else {
        louvain(graph.nodes.len(), &graph.links, resolution)
            .iter()
            .map(|c| c.to_string())
            .collect()
    };
    let mut members: Vec<(String, Vec<usize>)> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (node, id) in raw.iter().enumerate() {
        match at.get(id.as_str()) {
            Some(i) => members[*i].1.push(node),
            None => {
                at.insert(id, members.len());
                members.push((id.clone(), vec![node]));
            }
        }
    }
    members.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    for (index, (_, ids)) in members.iter().enumerate() {
        let anchor = ids
            .iter()
            .copied()
            .reduce(|best, c| {
                if graph.nodes[c].degree > graph.nodes[best].degree {
                    c
                } else {
                    best
                }
            })
            .unwrap_or(ids[0]);
        for node in ids {
            assignment
                .community_of
                .insert(graph.nodes[*node].id.clone(), index);
        }
        assignment.communities.push(Community {
            index,
            size: ids.len(),
            label: graph.nodes[anchor].label.clone(),
            is_named: index < named_limit && ids.len() >= min_named,
        });
    }
    assignment
}

/// [`assign_communities`] with the page's limits.
pub fn assign(graph: &Graph, palette_len: usize) -> Assignment {
    assign_communities(
        graph,
        NAMED_COMMUNITY_LIMIT.min(palette_len),
        MIN_NAMED_COMMUNITY_SIZE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutual_graph::model::{build_base_graph, Snapshot};

    fn two_cliques() -> Graph {
        let mut entries = Vec::new();
        for group in [["a", "b", "c", "d"], ["e", "f", "g", "h"]] {
            for (i, a) in group.iter().enumerate() {
                let rest: Vec<String> = group[i + 1..].iter().map(|s| s.to_string()).collect();
                entries.push((a.to_string(), rest));
            }
        }
        // A single bridge.
        entries.push(("d".into(), vec!["e".into()]));
        build_base_graph(
            &Snapshot {
                entries,
                meta: HashMap::new(),
            },
            &HashMap::new(),
            &[],
        )
    }

    #[test]
    fn louvain_splits_two_cliques() {
        let g = two_cliques();
        let c = assign(&g, 9);
        assert_eq!(c.communities.len(), 2);
        assert_eq!(c.communities[0].size, 4);
        assert!(c.communities.iter().all(|c| c.is_named));
        let same = |x: &str, y: &str| c.community_of[x] == c.community_of[y];
        assert!(same("a", "b") && same("a", "c") && same("e", "h"));
        assert!(!same("a", "e"));
    }

    #[test]
    fn isolated_nodes_form_one_unnamed_group_without_links() {
        let g = build_base_graph(
            &Snapshot {
                entries: vec![("a".into(), vec![]), ("b".into(), vec![])],
                meta: HashMap::new(),
            },
            &HashMap::new(),
            &[],
        );
        let c = assign(&g, 9);
        assert_eq!(c.communities.len(), 1);
        assert_eq!(c.communities[0].size, 2);
    }

    #[test]
    fn named_limit_and_min_size() {
        let g = two_cliques();
        let c = assign_communities(&g, 1, 2);
        assert!(c.communities[0].is_named);
        assert!(!c.communities[1].is_named);
        let c = assign_communities(&g, 5, 5);
        assert!(c.communities.iter().all(|c| !c.is_named));
    }

    #[test]
    fn colours_parse_and_mix() {
        assert_eq!(parse_color("#fff"), [255., 255., 255., 1.]);
        assert_eq!(parse_color("#7c8cf8"), [124., 140., 248., 1.]);
        assert_eq!(parse_color("rgba(1, 2, 3, 0.5)"), [1., 2., 3., 0.5]);
        assert_eq!(parse_color("nope"), FALLBACK);
        let mixed = mix([0., 0., 0., 1.], [100., 200., 50., 0.], 0.5);
        assert_eq!(mixed, [50., 100., 25., 0.5]);
    }

    #[test]
    fn community_colour_falls_back_to_neutral() {
        let theme = GraphTheme::new(true);
        assert_eq!(theme.community_color(0, true), theme.palette[0]);
        assert_eq!(theme.community_color(0, false), theme.neutral);
        assert_eq!(theme.community_color(-1, true), theme.neutral);
        assert_eq!(theme.community_color(99, true), theme.neutral);
    }
}
