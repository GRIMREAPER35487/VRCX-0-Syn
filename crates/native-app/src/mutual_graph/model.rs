//! The graph's data (`lib/mutual-friends/mutualFriendsTypes.ts`,
//! `mutualFriendsGraphData.ts`, `mutualFriendsFilters.ts`,
//! `mutualFriendsSettings.ts`, `mutualFriendsPicker.ts`): the snapshot, the
//! base graph built from it, the view filters, the coverage numbers and the
//! layout settings with their limits.

use std::collections::{HashMap, HashSet};

use vrcx_0_contracts::mutual_graph::MutualGraphSnapshotOutput;

/// `MUTUAL_GRAPH_EMPTY_USER_ID`.
pub const EMPTY_USER_ID: &str = "usr_00000000-0000-0000-0000-000000000000";
/// `MUTUAL_GRAPH_EXCLUDED_FRIENDS_KEY` (`STORAGE_KEYS.mutualGraphExcludedFriends`).
pub const EXCLUDED_FRIENDS_KEY: &str = "VRCX_MutualGraphExcludedFriends";
/// `MUTUAL_GRAPH_MIN_DEGREE_LIMITS`.
pub const MIN_DEGREE_MIN: u32 = 0;
pub const MIN_DEGREE_MAX: u32 = 20;

/// `normalizeMutualFriendId`.
pub fn normalize_id(value: &str) -> String {
    value.trim().to_string()
}

/// `isValidMutualFriendId`.
pub fn is_valid_id(value: &str) -> bool {
    let id = value.trim();
    !id.is_empty() && id != EMPTY_USER_ID
}

/// `normalizeExcludedMutualFriendIds` for a list of strings.
pub fn normalize_ids<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    values
        .into_iter()
        .map(normalize_id)
        .filter(|id| is_valid_id(id))
        .collect()
}

/// `clampMutualGraphNumber`.
pub fn clamp_number(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if !value.is_finite() {
        return fallback;
    }
    value.clamp(min, max)
}

// ------------------------------------------------------------ Layout settings

/// `MutualFriendsLayoutSettings`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutSettings {
    pub layout_iterations: f64,
    pub layout_spacing: f64,
    pub edge_curvature: f64,
    pub community_separation: f64,
}

/// `MUTUAL_GRAPH_LAYOUT_DEFAULTS`.
pub const LAYOUT_DEFAULTS: LayoutSettings = LayoutSettings {
    layout_iterations: 800.,
    layout_spacing: 60.,
    edge_curvature: 0.1,
    community_separation: 0.5,
};

/// `MutualFriendsLayoutSettingKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutKey {
    Iterations,
    Spacing,
    Curvature,
    Separation,
}

impl LayoutKey {
    pub const ALL: [LayoutKey; 4] = [
        LayoutKey::Iterations,
        LayoutKey::Spacing,
        LayoutKey::Curvature,
        LayoutKey::Separation,
    ];

    /// `MUTUAL_GRAPH_LAYOUT_LIMITS[key]`.
    pub fn limits(self) -> (f64, f64) {
        match self {
            LayoutKey::Iterations => (300., 1500.),
            LayoutKey::Spacing => (8., 240.),
            LayoutKey::Curvature => (0., 0.2),
            LayoutKey::Separation => (0., 3.),
        }
    }

    /// The config key (`STORAGE_KEYS.mutualGraph*`).
    pub fn storage_key(self) -> &'static str {
        match self {
            LayoutKey::Iterations => "VRCX_0_MutualGraphLayoutIterations",
            LayoutKey::Spacing => "VRCX_0_MutualGraphLayoutSpacing",
            LayoutKey::Curvature => "VRCX_0_MutualGraphEdgeCurvature",
            LayoutKey::Separation => "VRCX_0_MutualGraphCommunitySeparation",
        }
    }

    /// The decimals a stored value keeps (`layoutSettingConfig`).
    fn decimals(self) -> Option<i32> {
        match self {
            LayoutKey::Curvature => Some(2),
            LayoutKey::Separation => Some(1),
            _ => None,
        }
    }

    /// `layoutControls[key].step`.
    pub fn step(self) -> f64 {
        match self {
            LayoutKey::Iterations => 100.,
            LayoutKey::Spacing => 1.,
            LayoutKey::Curvature => 0.01,
            LayoutKey::Separation => 0.1,
        }
    }

    /// `layoutControls[key].format`.
    pub fn format(self, value: f64) -> String {
        match self {
            LayoutKey::Iterations | LayoutKey::Spacing => format!("{value}"),
            LayoutKey::Curvature => format!("{value:.2}"),
            LayoutKey::Separation => format!("{value:.1}"),
        }
    }

    /// The translation keys of the label and the help text.
    pub fn text_keys(self) -> (&'static str, &'static str) {
        match self {
            LayoutKey::Iterations => (
                "view.charts.mutual_friend.settings.layout_iterations",
                "view.charts.mutual_friend.settings.layout_iterations_help",
            ),
            LayoutKey::Spacing => (
                "view.charts.mutual_friend.settings.layout_spacing",
                "view.charts.mutual_friend.settings.layout_spacing_help",
            ),
            LayoutKey::Curvature => (
                "view.charts.mutual_friend.settings.edge_curvature",
                "view.charts.mutual_friend.settings.edge_curvature_help",
            ),
            LayoutKey::Separation => (
                "view.charts.mutual_friend.settings.community_separation",
                "view.charts.mutual_friend.settings.community_separation_help",
            ),
        }
    }
}

impl LayoutSettings {
    pub fn get(&self, key: LayoutKey) -> f64 {
        match key {
            LayoutKey::Iterations => self.layout_iterations,
            LayoutKey::Spacing => self.layout_spacing,
            LayoutKey::Curvature => self.edge_curvature,
            LayoutKey::Separation => self.community_separation,
        }
    }

    pub fn set(&mut self, key: LayoutKey, value: f64) {
        let value = normalize_layout_setting(key, value);
        match key {
            LayoutKey::Iterations => self.layout_iterations = value,
            LayoutKey::Spacing => self.layout_spacing = value,
            LayoutKey::Curvature => self.edge_curvature = value,
            LayoutKey::Separation => self.community_separation = value,
        }
    }
}

/// `normalizeLayoutSetting`: clamped, and rounded to the setting's decimals.
pub fn normalize_layout_setting(key: LayoutKey, value: f64) -> f64 {
    let (min, max) = key.limits();
    let fallback = LAYOUT_DEFAULTS.get(key);
    let next = clamp_number(value, min, max, fallback);
    match key.decimals() {
        Some(decimals) => {
            let factor = 10f64.powi(decimals);
            (next * factor).round() / factor
        }
        None => next,
    }
}

// ------------------------------------------------------------------ Snapshot

/// `MutualFriendNodeMeta`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeMeta {
    pub last_fetched_at: Option<String>,
    pub opted_out: bool,
    pub total_count: Option<u32>,
}

/// `getSnapshot`'s result: each friend's mutual ids in insertion order, and
/// the fetch metadata.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub entries: Vec<(String, Vec<String>)>,
    pub meta: HashMap<String, NodeMeta>,
}

impl Snapshot {
    /// `mutualGraphPersistenceRepository.getSnapshot`'s shaping of
    /// `appMutualGraphSnapshotGet`.
    pub fn from_output(out: &MutualGraphSnapshotOutput) -> Self {
        let mut entries: Vec<(String, Vec<String>)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for friend_id in &out.friend_ids {
            if !friend_id.is_empty() && !index.contains_key(friend_id) {
                index.insert(friend_id.clone(), entries.len());
                entries.push((friend_id.clone(), Vec::new()));
            }
        }
        for row in &out.links {
            if row.friend_id.is_empty() || row.mutual_id.is_empty() {
                continue;
            }
            let at = *index.entry(row.friend_id.clone()).or_insert_with(|| {
                entries.push((row.friend_id.clone(), Vec::new()));
                entries.len() - 1
            });
            entries[at].1.push(row.mutual_id.clone());
        }
        let mut meta = HashMap::new();
        for row in &out.meta {
            if row.friend_id.is_empty() {
                continue;
            }
            meta.insert(
                row.friend_id.clone(),
                NodeMeta {
                    last_fetched_at: (!row.last_fetched_at.is_empty())
                        .then(|| row.last_fetched_at.clone()),
                    opted_out: row.opted_out,
                    total_count: row.total_count,
                },
            );
        }
        Self { entries, meta }
    }
}

// --------------------------------------------------------------------- Graph

/// `MutualFriendNode`.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub last_fetched_at: Option<String>,
    pub opted_out: bool,
    pub degree: u32,
    pub mutual_count: u32,
}

/// `MutualFriendGraph`: links are node indexes (`source`, `target`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<(usize, usize)>,
}

/// `buildMutualFriendsBaseGraph`.
pub fn build_base_graph(
    snapshot: &Snapshot,
    labels: &HashMap<String, String>,
    excluded: &[String],
) -> Graph {
    let excluded: HashSet<String> = excluded
        .iter()
        .map(|id| normalize_id(id))
        .filter(|id| !id.is_empty())
        .collect();
    let mut nodes: Vec<Node> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut total_count: HashMap<usize, u32> = HashMap::new();
    let mut edge_index: HashMap<(usize, usize), usize> = HashMap::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();

    let mut ensure =
        |id: &str, nodes: &mut Vec<Node>, index: &mut HashMap<String, usize>| -> Option<usize> {
            let id = normalize_id(id);
            if !is_valid_id(&id) || excluded.contains(&id) {
                return None;
            }
            if let Some(at) = index.get(&id) {
                return Some(*at);
            }
            let meta = snapshot.meta.get(&id);
            let label = labels
                .get(&id)
                .filter(|label| !label.is_empty())
                .cloned()
                .unwrap_or_else(|| id.clone());
            let at = nodes.len();
            if let Some(count) = meta.and_then(|m| m.total_count) {
                total_count.insert(at, count);
            }
            nodes.push(Node {
                label,
                last_fetched_at: meta.and_then(|m| m.last_fetched_at.clone()),
                opted_out: meta.is_some_and(|m| m.opted_out),
                degree: 0,
                mutual_count: 0,
                id: id.clone(),
            });
            index.insert(id, at);
            Some(at)
        };

    for (friend_id, mutual_ids) in &snapshot.entries {
        let Some(source) = ensure(friend_id, &mut nodes, &mut index) else {
            continue;
        };
        for mutual_id in mutual_ids {
            let Some(target) = ensure(mutual_id, &mut nodes, &mut index) else {
                continue;
            };
            if target == source {
                continue;
            }
            let key = (source.min(target), source.max(target));
            match edge_index.get(&key) {
                Some(at) => edges[*at] = (source, target),
                None => {
                    edge_index.insert(key, edges.len());
                    edges.push((source, target));
                }
            }
        }
    }

    for (source, target) in &edges {
        nodes[*source].degree += 1;
        nodes[*target].degree += 1;
    }
    for (at, node) in nodes.iter_mut().enumerate() {
        node.mutual_count = total_count.get(&at).copied().unwrap_or(node.degree);
    }

    // Nodes sorted by degree, highest first (stable); links follow.
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| nodes[*b].degree.cmp(&nodes[*a].degree));
    let mut remap = vec![0usize; nodes.len()];
    for (new, old) in order.iter().enumerate() {
        remap[*old] = new;
    }
    let sorted: Vec<Node> = order.iter().map(|old| nodes[*old].clone()).collect();
    let links = edges.iter().map(|(s, t)| (remap[*s], remap[*t])).collect();
    Graph {
        nodes: sorted,
        links,
    }
}

/// `MutualFriendsCoverage`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    pub friend_count: usize,
    pub fetched_count: usize,
    pub unavailable_count: usize,
    pub last_fetched_at: Option<String>,
}

/// `buildMutualFriendsCoverage`.
pub fn build_coverage(
    meta: &HashMap<String, NodeMeta>,
    friend_ids: &[String],
    parse_time: impl Fn(&str) -> Option<f64>,
) -> Coverage {
    let mut coverage = Coverage::default();
    let mut latest = f64::NEG_INFINITY;
    for friend_id in friend_ids {
        let id = normalize_id(friend_id);
        if !is_valid_id(&id) {
            continue;
        }
        coverage.friend_count += 1;
        let Some(metadata) = meta.get(&id) else {
            continue;
        };
        if metadata.opted_out {
            coverage.unavailable_count += 1;
        }
        let Some(fetched_at) = metadata.last_fetched_at.as_ref() else {
            continue;
        };
        coverage.fetched_count += 1;
        if let Some(time) = parse_time(fetched_at) {
            if time > latest {
                latest = time;
                coverage.last_fetched_at = Some(fetched_at.clone());
            }
        }
    }
    coverage
}

// ------------------------------------------------------------------- Filters

/// `MutualFriendsViewFilters`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewFilters {
    pub search_query: String,
    pub min_degree: u32,
    pub focused_community: Option<usize>,
}

impl ViewFilters {
    /// `hasActiveFilters` on the page.
    pub fn is_active(&self) -> bool {
        !self.search_query.is_empty() || self.min_degree > 0 || self.focused_community.is_some()
    }
}

fn keep_links_between(links: &[(usize, usize)], kept: &HashSet<usize>) -> Vec<(usize, usize)> {
    links
        .iter()
        .copied()
        .filter(|(s, t)| kept.contains(s) && kept.contains(t))
        .collect()
}

fn matches_search(node: &Node, query: &str) -> bool {
    node.label.to_lowercase().contains(query) || node.id.to_lowercase().contains(query)
}

/// `applyMutualFriendsViewFilters`. The result's indexes refer to its own
/// nodes; `kept` in the second value maps each to its index in `base`.
pub fn apply_view_filters(
    base: &Graph,
    filters: &ViewFilters,
    community_of: &HashMap<String, usize>,
) -> (Graph, Vec<usize>) {
    let mut nodes: Vec<usize> = (0..base.nodes.len()).collect();
    if let Some(focused) = filters.focused_community {
        nodes.retain(|n| community_of.get(&base.nodes[*n].id) == Some(&focused));
    }
    if filters.min_degree > 0 {
        nodes.retain(|n| base.nodes[*n].degree >= filters.min_degree);
    }
    let mut kept: HashSet<usize> = nodes.iter().copied().collect();
    let mut links = keep_links_between(&base.links, &kept);

    let query = filters.search_query.trim().to_lowercase();
    if !query.is_empty() {
        let matched: HashSet<usize> = nodes
            .iter()
            .copied()
            .filter(|n| matches_search(&base.nodes[*n], &query))
            .collect();
        if matched.is_empty() {
            return (Graph::default(), Vec::new());
        }
        let mut neighborhood = matched.clone();
        for (s, t) in &links {
            if matched.contains(s) || matched.contains(t) {
                neighborhood.insert(*s);
                neighborhood.insert(*t);
            }
        }
        kept = neighborhood;
        nodes.retain(|n| kept.contains(n));
        links = keep_links_between(&links, &kept);
    }

    let mut remap: HashMap<usize, usize> = HashMap::new();
    for (new, old) in nodes.iter().enumerate() {
        remap.insert(*old, new);
    }
    let graph = Graph {
        nodes: nodes.iter().map(|n| base.nodes[*n].clone()).collect(),
        links: links.iter().map(|(s, t)| (remap[s], remap[t])).collect(),
    };
    (graph, nodes)
}

/// `isMutualFriendNodeUnavailable`.
pub fn is_unavailable(node: &Node) -> bool {
    node.opted_out || node.last_fetched_at.is_none()
}

/// `MutualFriendsIsolatedCounts`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IsolatedCounts {
    pub no_connections: usize,
    pub unavailable: usize,
}

/// `countIsolatedMutualFriendNodes`.
pub fn count_isolated(graph: &Graph) -> IsolatedCounts {
    let mut counts = IsolatedCounts::default();
    for node in graph.nodes.iter().filter(|n| n.degree == 0) {
        if is_unavailable(node) {
            counts.unavailable += 1;
        } else {
            counts.no_connections += 1;
        }
    }
    counts
}

/// `countUnknownMutualFriendNodes`.
pub fn count_unknown(graph: &Graph) -> usize {
    graph.nodes.iter().filter(|n| is_unavailable(n)).count()
}

// -------------------------------------------------------------------- Picker

/// `MutualFriendPickerOption`.
#[derive(Clone, Debug, PartialEq)]
pub struct PickerOption {
    pub value: String,
    pub label: String,
    pub search: String,
    pub icon_url: String,
}

/// What the picker reads of a roster friend.
#[derive(Clone, Debug, Default)]
pub struct FriendInfo {
    pub display_name: String,
    pub username: String,
    pub icon_url: String,
}

/// `truncateMutualFriendLabel`.
pub fn truncate_label(value: &str, max_length: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= max_length {
        value.to_string()
    } else {
        let mut text: String = chars[..max_length.saturating_sub(1)].iter().collect();
        text.push('…');
        text
    }
}

/// `buildMutualFriendExcludePickerOptions`, sorted by label.
pub fn build_exclude_picker_options(
    snapshot: &Snapshot,
    friends: &HashMap<String, FriendInfo>,
    current_user_id: &str,
    compare: impl Fn(&str, &str) -> std::cmp::Ordering,
) -> Vec<PickerOption> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut items: Vec<PickerOption> = Vec::new();
    let mut push = |user_id: &str| {
        let id = normalize_id(user_id);
        if !is_valid_id(&id) || id == current_user_id || seen.contains(&id) {
            return;
        }
        let user = friends.get(&id);
        let username = user.map(|u| u.username.as_str()).unwrap_or("");
        let display = user.map(|u| u.display_name.as_str()).unwrap_or("");
        let label = if !display.is_empty() {
            display.to_string()
        } else if !username.is_empty() {
            username.to_string()
        } else {
            "User".to_string()
        };
        let search = [label.as_str(), username, id.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        seen.insert(id.clone());
        items.push(PickerOption {
            icon_url: user.map(|u| u.icon_url.clone()).unwrap_or_default(),
            value: id,
            label,
            search,
        });
    };
    for (friend_id, mutual_ids) in &snapshot.entries {
        push(friend_id);
        for mutual_id in mutual_ids {
            push(mutual_id);
        }
    }
    items.sort_by(|a, b| compare(&a.label, &b.label));
    items
}

/// `friendOptionMatches`: every whitespace-separated token is in the text.
pub fn option_matches(search: &str, query: &str) -> bool {
    let text = search.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|token| text.contains(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(entries: &[(&str, &[&str])]) -> Snapshot {
        Snapshot {
            entries: entries
                .iter()
                .map(|(f, m)| (f.to_string(), m.iter().map(|s| s.to_string()).collect()))
                .collect(),
            meta: HashMap::new(),
        }
    }

    #[test]
    fn base_graph_dedupes_edges_and_counts_degree() {
        let s = snap(&[("a", &["b", "c"]), ("b", &["a"]), ("c", &["a", "c"])]);
        let g = build_base_graph(&s, &HashMap::new(), &[]);
        assert_eq!(g.links.len(), 2);
        let degree = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().degree;
        assert_eq!((degree("a"), degree("b"), degree("c")), (2, 1, 1));
        assert_eq!(g.nodes[0].id, "a");
    }

    #[test]
    fn base_graph_skips_excluded_and_invalid_ids() {
        let s = snap(&[("a", &["b", EMPTY_USER_ID, " "]), ("b", &["a"])]);
        let g = build_base_graph(&s, &HashMap::new(), &["b".to_string()]);
        assert_eq!(g.nodes.len(), 1);
        assert!(g.links.is_empty());
    }

    #[test]
    fn base_graph_uses_total_count_and_labels() {
        let mut s = snap(&[("a", &["b"])]);
        s.meta.insert(
            "a".into(),
            NodeMeta {
                last_fetched_at: Some("2024-01-01T00:00:00Z".into()),
                opted_out: false,
                total_count: Some(40),
            },
        );
        let labels = HashMap::from([("a".to_string(), "Alice".to_string())]);
        let g = build_base_graph(&s, &labels, &[]);
        let a = g.nodes.iter().find(|n| n.id == "a").unwrap();
        assert_eq!((a.label.as_str(), a.mutual_count), ("Alice", 40));
        let b = g.nodes.iter().find(|n| n.id == "b").unwrap();
        assert_eq!((b.label.as_str(), b.mutual_count), ("b", 1));
    }

    #[test]
    fn filters_min_degree_and_search_neighbourhood() {
        let s = snap(&[("a", &["b", "c"]), ("d", &["e"])]);
        let g = build_base_graph(&s, &HashMap::new(), &[]);
        let communities = HashMap::new();
        let (min2, _) = apply_view_filters(
            &g,
            &ViewFilters {
                min_degree: 2,
                ..Default::default()
            },
            &communities,
        );
        assert_eq!(min2.nodes.len(), 1);
        assert!(min2.links.is_empty());

        let (found, kept) = apply_view_filters(
            &g,
            &ViewFilters {
                search_query: " B ".into(),
                ..Default::default()
            },
            &communities,
        );
        let mut ids: Vec<&str> = found.nodes.iter().map(|n| n.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(found.links.len(), 1);
        assert_eq!(kept.len(), 2);

        let (none, _) = apply_view_filters(
            &g,
            &ViewFilters {
                search_query: "zzz".into(),
                ..Default::default()
            },
            &communities,
        );
        assert!(none.nodes.is_empty());
    }

    #[test]
    fn filters_focused_community() {
        let s = snap(&[("a", &["b"]), ("c", &["d"])]);
        let g = build_base_graph(&s, &HashMap::new(), &[]);
        let communities: HashMap<String, usize> = [("a", 0), ("b", 0), ("c", 1), ("d", 1)]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        let (out, _) = apply_view_filters(
            &g,
            &ViewFilters {
                focused_community: Some(1),
                ..Default::default()
            },
            &communities,
        );
        assert_eq!(out.nodes.len(), 2);
        assert_eq!(out.links.len(), 1);
    }

    #[test]
    fn isolated_and_unknown_counts() {
        let mut s = snap(&[("a", &[]), ("b", &[])]);
        s.meta.insert(
            "a".into(),
            NodeMeta {
                last_fetched_at: Some("x".into()),
                ..Default::default()
            },
        );
        let g = build_base_graph(&s, &HashMap::new(), &[]);
        assert_eq!(
            count_isolated(&g),
            IsolatedCounts {
                no_connections: 1,
                unavailable: 1
            }
        );
        assert_eq!(count_unknown(&g), 1);
    }

    #[test]
    fn coverage_counts_and_latest() {
        let meta = HashMap::from([
            (
                "a".to_string(),
                NodeMeta {
                    last_fetched_at: Some("10".into()),
                    ..Default::default()
                },
            ),
            (
                "b".to_string(),
                NodeMeta {
                    last_fetched_at: Some("20".into()),
                    opted_out: true,
                    total_count: None,
                },
            ),
        ]);
        let ids: Vec<String> = ["a", "b", "c", EMPTY_USER_ID]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let c = build_coverage(&meta, &ids, |s| s.parse().ok());
        assert_eq!(c.friend_count, 3);
        assert_eq!(c.fetched_count, 2);
        assert_eq!(c.unavailable_count, 1);
        assert_eq!(c.last_fetched_at.as_deref(), Some("20"));
    }

    #[test]
    fn layout_settings_clamp_and_round() {
        assert_eq!(
            normalize_layout_setting(LayoutKey::Iterations, 5000.),
            1500.
        );
        assert_eq!(normalize_layout_setting(LayoutKey::Spacing, f64::NAN), 60.);
        assert_eq!(normalize_layout_setting(LayoutKey::Curvature, 0.1234), 0.12);
        assert_eq!(normalize_layout_setting(LayoutKey::Separation, 0.26), 0.3);
    }

    #[test]
    fn truncates_labels() {
        assert_eq!(truncate_label("abcdef", 6), "abcdef");
        assert_eq!(truncate_label("abcdefg", 6), "abcde…");
    }

    #[test]
    fn picker_options_skip_current_user_and_sort() {
        let s = snap(&[("b", &["a", "me"])]);
        let friends = HashMap::from([(
            "a".to_string(),
            FriendInfo {
                display_name: "Zed".into(),
                username: "zed1".into(),
                icon_url: String::new(),
            },
        )]);
        let options = build_exclude_picker_options(&s, &friends, "me", |a, b| a.cmp(b));
        let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["User", "Zed"]);
        assert_eq!(options[1].search, "Zed zed1 a");
        assert!(option_matches(&options[1].search, "zed A"));
        assert!(!option_matches(&options[1].search, "nope"));
    }
}
