//! `useMutualFriendGraphContext`: the cached mutual-friend snapshot of the
//! signed-in account as a base graph, its communities and whether the graph
//! still needs building. Read by the user dialog's ego graph and by the
//! player list's mutual-friends column. Reading the snapshot is a local
//! database read; nothing here fetches from VRChat.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{div, prelude::*, App, Context, ElementId, Entity, Stateful, Subscription, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::community::{assign, Assignment, GraphTheme};
use super::fetch::{self, FetchStatus, Progress};
use super::model::{
    build_base_graph, build_coverage, normalize_ids, Graph, LayoutKey, Node, Snapshot,
    EXCLUDED_FRIENDS_KEY,
};
use crate::revisions::{ConfigSeen, Seen, Topic};
use crate::roster::{Friend, Roster};
use crate::session::Session;

/// How often a [`GraphContext`] asks whether its copies are old: it is not
/// drawn, so nothing else would tell it.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);

/// The time `Session::set_config` gets to store a value before it is read
/// back.
pub const CONFIG_SETTLE: Duration = Duration::from_millis(200);

/// `useRoomMutualScanStore.running`: a player-list scan is querying
/// strangers' mutual friends. The graph page asks before it starts a fetch
/// then.
static ROOM_SCAN_RUNNING: AtomicBool = AtomicBool::new(false);

/// `useRoomMutualScanStore.getState().running`.
pub fn room_scan_running() -> bool {
    ROOM_SCAN_RUNNING.load(Ordering::Relaxed)
}

/// `useRoomMutualScanStore.getState().setRunning`.
pub fn set_room_scan_running(running: bool) {
    ROOM_SCAN_RUNNING.store(running, Ordering::Relaxed);
}

/// `sessionStartedRunIds` of `mutualGraphFetchService`: runs this session
/// started.
static SESSION_STARTED_RUNS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// `startMutualGraphFetch`'s `sessionStartedRunIds.add(runId)` (a zero run id
/// is not recorded).
pub fn record_fetch_started(run_id: u64) {
    if run_id == 0 {
        return;
    }
    let mut runs = SESSION_STARTED_RUNS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !runs.contains(&run_id) {
        runs.push(run_id);
    }
}

/// `wasMutualGraphFetchStartedInThisSession`.
pub fn was_fetch_started_in_this_session(run_id: u64) -> bool {
    SESSION_STARTED_RUNS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(&run_id)
}

/// `buildMutualFriendsCoverage`'s date parser.
fn parse_time_ms(value: &str) -> Option<f64> {
    vrcx_0_native_kit::dates::parse_date(value).map(|ts| ts.as_millisecond() as f64)
}

/// `needsGraphBuild` (before the fetching check): known friends, and fewer
/// than half of them fetched.
pub fn coverage_needs_build(friend_count: usize, fetched_count: usize) -> bool {
    friend_count > 0 && fetched_count * 2 < friend_count
}

/// `MutualGraphBuildHint`: "No mutual friend graph yet, Build it". Runs
/// `before_navigate`, then opens the graph page with `fetch=1`
/// (`MUTUAL_GRAPH_AUTO_FETCH_PARAM`).
pub fn build_hint(
    id: impl Into<ElementId>,
    before_navigate: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<gpui::Div> {
    let p = theme(cx).palette().clone();
    let foreground = p.get("foreground");
    div()
        .id(id)
        .flex_none()
        .cursor_pointer()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(p.get("muted-foreground"))
        .hover(move |s| s.text_color(foreground))
        .on_click(move |_, window, cx| {
            before_navigate(window, cx);
            crate::route_params::navigate_with("charts-mutual", &[("fetch", "1")], window, cx);
        })
        .child(t("mutual_graph_hint.build", cx))
}

/// The context's model. `enabled` gates the snapshot read like the hook's
/// `enabled` argument does.
pub struct GraphContext {
    session: Entity<Session>,
    with_communities: bool,
    enabled: bool,
    user_id: String,
    labels: HashMap<String, String>,
    roster_revision: u64,
    excluded: Vec<String>,
    config_loaded: bool,
    snapshot: Option<Snapshot>,
    /// `snapshot.entries` by friend id.
    mutual_ids: HashMap<String, Vec<String>>,
    load_generation: u64,
    /// The `(user, completed run)` the snapshot was last asked for.
    loaded_for: Option<(String, u64)>,
    completed_run: u64,
    fetching: bool,
    needs_build: bool,
    /// Snapshots saved elsewhere, and the excluded friends.
    snapshot_seen: Seen,
    excluded_seen: ConfigSeen,
    graph: Graph,
    node_index: HashMap<String, usize>,
    assignment: Assignment,
    _subscription: Subscription,
}

/// `useMutualFriendLabels`: the name a friend goes by in the graph.
pub(super) fn friend_label<'a>(id: &'a str, friend: &'a Friend) -> &'a str {
    [friend.display_name.as_str(), friend.username.as_str(), id]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or("")
}

/// Whether `labels` still names every friend: asked on every friend event,
/// so nothing is copied.
pub(super) fn labels_current(roster: &Roster, labels: &HashMap<String, String>) -> bool {
    labels.len() == roster.friends.len()
        && roster.friends.iter().all(|(id, f)| {
            labels
                .get(id)
                .is_some_and(|label| label == friend_label(id, f))
        })
}

impl GraphContext {
    pub fn new(
        session: Entity<Session>,
        with_communities: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&session, |this, _, cx| this.sync(cx));
        let mut context = Self {
            session,
            with_communities,
            enabled,
            user_id: String::new(),
            labels: HashMap::new(),
            roster_revision: u64::MAX,
            excluded: Vec::new(),
            config_loaded: false,
            snapshot: None,
            mutual_ids: HashMap::new(),
            load_generation: 0,
            loaded_for: None,
            completed_run: 0,
            fetching: false,
            needs_build: false,
            snapshot_seen: Seen::new(Topic::MutualGraph),
            excluded_seen: ConfigSeen::new(&[EXCLUDED_FRIENDS_KEY]),
            graph: Graph::default(),
            node_index: HashMap::new(),
            assignment: Assignment::default(),
            _subscription: subscription,
        };
        context.sync(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FOLLOW_EVERY).await;
            if this.update(cx, |context, cx| context.follow(cx)).is_err() {
                break;
            }
        })
        .detach();
        context
    }

    /// Reads again what was saved elsewhere.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.excluded_seen.changed() {
            self.load_excluded(cx);
        }
        if self.snapshot_seen.changed() {
            // Read now when enabled, else when it is next enabled.
            self.loaded_for = None;
            self.sync(cx);
        }
    }

    /// The hook's `enabled` argument.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.sync(cx);
        }
    }

    // ------------------------------------------------------------ Reads

    /// `nodeById.get(id)`.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.node_index.get(id).map(|i| &self.graph.nodes[*i])
    }

    /// `snapshot.get(id)`: the friend's mutual friend ids as fetched.
    pub fn mutual_ids_of(&self, id: &str) -> Option<&Vec<String>> {
        self.mutual_ids.get(id)
    }

    /// `communityIndexById`.
    pub fn community_index(&self, id: &str) -> Option<usize> {
        self.assignment.community_of.get(id).copied()
    }

    /// `communityIndexById` and `communities` (with communities enabled).
    pub fn assignment(&self) -> &Assignment {
        &self.assignment
    }

    /// `isGraphFetching`.
    pub fn is_graph_fetching(&self) -> bool {
        self.fetching
    }

    /// `needsGraphBuild`: fewer than half of the friends are fetched and no
    /// fetch is running.
    pub fn needs_graph_build(&self) -> bool {
        self.needs_build && !self.fetching
    }

    /// The links as id pairs (`graph.links` of the hook).
    pub fn link_ids(&self) -> impl Iterator<Item = (&str, &str)> {
        self.graph.links.iter().map(|(s, t)| {
            (
                self.graph.nodes[*s].id.as_str(),
                self.graph.nodes[*t].id.as_str(),
            )
        })
    }

    // ------------------------------------------------------------ Session

    fn friend_labels(&self, cx: &App) -> HashMap<String, String> {
        let friends = &self.session.read(cx).roster.friends;
        friends
            .iter()
            .map(|(id, f)| (id.clone(), friend_label(id, f).to_string()))
            .collect()
    }

    /// Follows the session: the account, the friends' names, the stored
    /// exclusions and the runtime's fetch status.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let (user_id, has_backend, revision, status) = {
            let s = self.session.read(cx);
            (
                s.user_id.to_string(),
                s.backend.is_some(),
                s.roster_revision,
                s.ancillary
                    .get("mutualGraphFetchStatus")
                    .and_then(FetchStatus::from_value),
            )
        };
        let mut changed = false;
        if has_backend && !self.config_loaded {
            self.config_loaded = true;
            self.load_excluded(cx);
        }
        if user_id != self.user_id {
            self.user_id = user_id;
            self.loaded_for = None;
            self.completed_run = 0;
            self.snapshot = None;
            self.mutual_ids.clear();
            changed = true;
        }
        if revision != self.roster_revision {
            self.roster_revision = revision;
            let current = labels_current(&self.session.read(cx).roster, &self.labels);
            if !current {
                self.labels = self.friend_labels(cx);
                changed = true;
            }
        }
        let fetching = status
            .as_ref()
            .is_some_and(|s| Progress::of(s, &self.user_id).is_fetching);
        if fetching != self.fetching {
            self.fetching = fetching;
            changed = true;
        }
        if let Some(status) = &status {
            // `completedRunId`: a finished run re-reads the snapshot.
            self.completed_run = if status.status == "completed" && status.belongs_to(&self.user_id)
            {
                status.run_id
            } else {
                0
            };
        }
        if self.enabled && !self.user_id.is_empty() && has_backend {
            let key = (self.user_id.clone(), self.completed_run);
            if self.loaded_for.as_ref() != Some(&key) {
                self.loaded_for = Some(key);
                self.read_snapshot(cx);
            }
        }
        if changed {
            self.rebuild(cx);
        }
    }

    /// The stored excluded friends (`useMutualFriendsExclusionStore`).
    fn load_excluded(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CONFIG_SETTLE).await;
            let raw = backend
                .call(|h| h.config_string(EXCLUDED_FRIENDS_KEY, ""))
                .await;
            let Some(raw) = raw else {
                return;
            };
            let _ = this.update(cx, |context, cx| {
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) {
                    context.excluded =
                        normalize_ids(items.iter().filter_map(Value::as_str).collect::<Vec<_>>());
                    context.rebuild(cx);
                }
            });
        })
        .detach();
    }

    /// `mutualGraphPersistenceRepository.getSnapshot`.
    fn read_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.load_generation += 1;
        let generation = self.load_generation;
        let owner = self.user_id.clone();
        cx.spawn(async move |this, cx| {
            let result = fetch::load_snapshot(&backend, owner.clone()).await;
            let _ = this.update(cx, |context, cx| {
                if context.load_generation != generation || context.user_id != owner {
                    return;
                }
                // A failed read leaves the previous snapshot.
                if let Ok(output) = result {
                    let snapshot = Snapshot::from_output(&output);
                    context.mutual_ids = snapshot.entries.iter().cloned().collect();
                    context.snapshot = Some(snapshot);
                    context.rebuild(cx);
                }
            });
        })
        .detach();
    }

    /// `baseGraph`, `assignment`, `nodeById` and `needsGraphBuild`.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        match &self.snapshot {
            Some(snapshot) => {
                self.graph = build_base_graph(snapshot, &self.labels, &self.excluded);
                self.node_index = self
                    .graph
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id.clone(), i))
                    .collect();
                self.assignment = if self.with_communities {
                    assign(&self.graph, GraphTheme::new(true).palette.len())
                } else {
                    Assignment::default()
                };
                let friend_ids: Vec<String> = self.session.read(cx).roster.order().to_vec();
                let coverage = build_coverage(&snapshot.meta, &friend_ids, parse_time_ms);
                self.needs_build =
                    coverage_needs_build(coverage.friend_count, coverage.fetched_count);
            }
            None => {
                self.graph = Graph::default();
                self.node_index.clear();
                self.assignment = Assignment::default();
                self.needs_build = false;
            }
        }
        cx.notify();
    }
}

/// The stored layout settings (`useMutualFriendsLayoutSettings`): the
/// defaults with each stored value that parses.
pub async fn load_layout_settings(
    backend: &crate::backend::Backend,
) -> Option<Vec<(LayoutKey, String)>> {
    backend
        .call(|h| {
            LayoutKey::ALL
                .iter()
                .map(|k| (*k, h.config_string(k.storage_key(), "")))
                .collect::<Vec<_>>()
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_build_below_half_coverage() {
        assert!(!coverage_needs_build(0, 0));
        assert!(coverage_needs_build(10, 4));
        assert!(!coverage_needs_build(10, 5));
        assert!(coverage_needs_build(1, 0));
    }

    #[test]
    fn started_runs_are_remembered() {
        assert!(!was_fetch_started_in_this_session(9_001));
        record_fetch_started(9_001);
        record_fetch_started(9_001);
        record_fetch_started(0);
        assert!(was_fetch_started_in_this_session(9_001));
        assert!(!was_fetch_started_in_this_session(0));
    }

    #[test]
    fn room_scan_flag_round_trips() {
        set_room_scan_running(true);
        assert!(room_scan_running());
        set_room_scan_running(false);
        assert!(!room_scan_running());
    }
}
