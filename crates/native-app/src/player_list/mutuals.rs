//! The player list's mutual-friends column and scan
//! (`usePlayerListMutuals.ts`, `PlayerListMutualScan.tsx`).
//!
//! The column stays out of the table until the toolbar's scan button is
//! pressed. A scan asks VRChat for the mutual friends of each stranger in
//! the room (people who are neither friends nor the current user); friends
//! are read from the cached friends graph, whose circles name the circle
//! the strangers' mutual friends mostly belong to.

use std::collections::{HashMap, HashSet, VecDeque};

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Global, Hsla, SharedString};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::page::toolbar_icon_button;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::rows::Row;
use super::{PlayerListPage, COL_MUTUAL};
use crate::entity::user::image_url;
use crate::mutual_graph::community::{hsla, Assignment, Community, GraphTheme};
use crate::mutual_graph::context::{
    build_hint, room_scan_running, set_room_scan_running, GraphContext,
};
use crate::mutual_graph::model::Node;
use crate::mutual_graph::strangers::{
    dominant_mutual_friend_community, mutual_friend_ids_of, named_community_of,
    summarize_room_mutual_circles,
};

/// `CELL_AVATAR_LIMIT`.
pub const CELL_AVATAR_LIMIT: usize = 3;
/// `STRANGER_STATE_FLUSH_MS`.
const FLUSH_MS: u64 = 250;
/// How many strangers are asked about at once.
const PARALLEL: usize = 3;
/// The pictures' size in the cell (`userImage(user, 64)`).
const AVATAR_RESOLUTION: u32 = 64;

/// `MutualFriendAvatar`.
#[derive(Clone, Debug, PartialEq)]
pub struct Avatar {
    pub name: String,
    pub image_url: String,
}

/// `PlayerListMutuals`.
#[derive(Clone, Debug, PartialEq)]
pub enum Mutuals {
    Idle,
    Loading,
    Unavailable,
    Ready {
        count: usize,
        friends: Vec<Avatar>,
        community: Option<Community>,
    },
}

impl Mutuals {
    /// The `mutualFriends` column's sort value: the count once ready.
    pub fn sort_count(&self) -> Option<usize> {
        match self {
            Mutuals::Ready { count, .. } => Some(*count),
            _ => None,
        }
    }
}

/// A stranger's `userMutualFriendsQueryOptions` state: the rows, or that
/// the query failed.
#[derive(Clone, Debug)]
pub enum Stranger {
    Rows(Vec<Value>),
    Failed,
}

/// The query cache (`staleTime: Infinity`): kept for the whole run, so
/// results survive moving between rooms.
#[derive(Default)]
pub struct StrangerCache {
    /// The signed-in user the answers are for.
    owner: String,
    answers: HashMap<String, Stranger>,
}

impl Global for StrangerCache {}

impl StrangerCache {
    /// Another account has other mutual friends: its answers start empty.
    fn belong_to(&mut self, owner: &str) {
        if self.owner != owner {
            self.owner = owner.to_string();
            self.answers.clear();
        }
    }
}

// ------------------------------------------------------------ Pure parts

/// The first `CELL_AVATAR_LIMIT` mutual friends' pictures.
fn cell_avatars(ids: &[String], avatar: &dyn Fn(&str) -> Avatar) -> Vec<Avatar> {
    ids.iter()
        .take(CELL_AVATAR_LIMIT)
        .map(|id| avatar(id))
        .collect()
}

/// A friend's cell (`row.isFriend` branch): nothing fetched is idle, an
/// opted-out friend unavailable.
pub fn friend_mutuals(
    node: Option<&Node>,
    ids: &[String],
    community: Option<&Community>,
    avatar: &dyn Fn(&str) -> Avatar,
) -> Mutuals {
    match node {
        Some(node) if node.last_fetched_at.is_some() => {
            if node.opted_out {
                Mutuals::Unavailable
            } else {
                Mutuals::Ready {
                    count: node.mutual_count as usize,
                    friends: cell_avatars(ids, avatar),
                    community: community.cloned(),
                }
            }
        }
        _ => Mutuals::Idle,
    }
}

/// A stranger's cell from the rows `getAllMutualFriends` returned.
pub fn stranger_mutuals(
    rows: &[Value],
    assignment: &Assignment,
    avatar: &dyn Fn(&str) -> Avatar,
) -> Mutuals {
    let ids = mutual_friend_ids_of(rows.iter().map(|r| r.get("id").and_then(Value::as_str)));
    Mutuals::Ready {
        count: rows.len(),
        friends: cell_avatars(&ids, avatar),
        community: dominant_mutual_friend_community(
            &ids,
            &assignment.community_of,
            &assignment.communities,
        )
        .cloned(),
    }
}

/// The scan's summary (`summary`): the strangers sharing friends with the
/// user and the circles they share most.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub matched: usize,
    pub circles: Vec<Community>,
}

/// `summary`'s computation over the strangers' cells.
pub fn summarize(stranger_ids: &[String], mutuals: &HashMap<String, Mutuals>) -> Summary {
    let matched: Vec<Option<&Community>> = stranger_ids
        .iter()
        .filter_map(|id| match mutuals.get(id) {
            Some(Mutuals::Ready {
                count, community, ..
            }) if *count > 0 => Some(community.as_ref()),
            _ => None,
        })
        .collect();
    Summary {
        matched: matched.len(),
        circles: summarize_room_mutual_circles(&matched)
            .into_iter()
            .cloned()
            .collect(),
    }
}

/// The strangers of a room: players that are neither friends nor the
/// current user, once each, in order.
pub fn stranger_ids_of(rows: &[Row]) -> Vec<String> {
    let mut seen = HashSet::new();
    rows.iter()
        .filter(|r| !r.user_id.is_empty() && !r.is_friend && !r.is_current_user)
        .filter(|r| seen.insert(r.user_id.clone()))
        .map(|r| r.user_id.clone())
        .collect()
}

/// A mutual friend row's picture (`userImage`).
fn row_image(row: &Value) -> &str {
    [
        "iconUrl",
        "userIcon",
        "profilePicOverride",
        "currentAvatarThumbnailImageUrl",
    ]
    .iter()
    .filter_map(|k| row.get(*k).and_then(Value::as_str))
    .find(|s| !s.is_empty())
    .unwrap_or("")
}

// ----------------------------------------------------------------- State

/// A scan in progress (`RoomScan`).
struct Active {
    context: String,
    ids: Vec<String>,
    queue: VecDeque<String>,
    inflight: usize,
}

/// `usePlayerListMutuals`' state.
pub struct MutualScan {
    pub context: Entity<GraphContext>,
    /// `shownContext`, `completedContext`.
    shown: Option<String>,
    completed: Option<String>,
    active: Option<Active>,
    /// Scans are told apart so a stopped one's answers are dropped.
    generation: u64,
    flush_pending: bool,
    /// The strangers of the current rows.
    stranger_ids: Vec<String>,
    /// The signed-in user the shown and finished scans are of.
    owner: String,
}

impl MutualScan {
    pub fn new(context: Entity<GraphContext>) -> Self {
        Self {
            context,
            shown: None,
            completed: None,
            active: None,
            generation: 0,
            flush_pending: false,
            stranger_ids: Vec::new(),
            owner: String::new(),
        }
    }
}

fn cache_of(cx: &App) -> Option<&StrangerCache> {
    cx.try_global::<StrangerCache>()
}

impl PlayerListPage {
    /// `columnVisible`.
    pub(super) fn mutual_column_visible(&self) -> bool {
        self.mutuals.shown.as_deref() == Some(self.location.as_str())
    }

    /// `scanCompleted`.
    fn mutual_completed(&self) -> bool {
        self.mutuals.completed.as_deref() == Some(self.location.as_str())
    }

    /// Drops the last account's scan and answers. Whether the account
    /// changed.
    pub(super) fn follow_account(&mut self, owner: &str, cx: &mut Context<Self>) -> bool {
        cx.default_global::<StrangerCache>().belong_to(owner);
        if self.mutuals.owner == owner {
            return false;
        }
        let switched = !self.mutuals.owner.is_empty();
        self.mutuals.owner = owner.to_string();
        if switched {
            if self.mutuals.active.take().is_some() {
                set_room_scan_running(false);
            }
            self.mutuals.generation += 1;
            self.mutuals.shown = None;
            self.mutuals.completed = None;
        }
        switched
    }

    /// `pendingIds`: strangers without an answer.
    fn pending_stranger_ids(&self, cx: &App) -> Vec<String> {
        let cache = cache_of(cx);
        self.mutuals
            .stranger_ids
            .iter()
            .filter(|id| !cache.is_some_and(|c| c.answers.contains_key(*id)))
            .cloned()
            .collect()
    }

    /// `canStart`.
    fn can_start_mutual(&self, cx: &App) -> bool {
        !room_scan_running()
            && !self.mutuals.context.read(cx).is_graph_fetching()
            && (!self.pending_stranger_ids(cx).is_empty() || !self.mutual_column_visible())
    }

    /// The graph context reads the snapshot while the column is shown or a
    /// scan runs or finished (`useMutualFriendGraphContext(enabled)`).
    fn sync_mutual_context(&self, cx: &mut Context<Self>) {
        let enabled = self.mutual_column_visible()
            || self.mutuals.active.is_some()
            || self.mutual_completed();
        self.mutuals
            .context
            .update(cx, |context, cx| context.set_enabled(enabled, cx));
    }

    /// The column is in the table only while the results are shown.
    pub(super) fn sync_mutual_column(&self, cx: &mut Context<Self>) {
        let hidden = !self.mutual_column_visible();
        if self.table.read(cx).is_hidden(COL_MUTUAL) == hidden {
            return;
        }
        self.table.update(cx, |table, cx| {
            if hidden
                && table
                    .sorting()
                    .is_some_and(|(id, _)| &*id == "mutualFriends")
            {
                table.set_sort(COL_MUTUAL, None);
            }
            table.set_hidden(COL_MUTUAL, hidden);
            cx.notify();
        });
    }

    /// `enrichedRows`: each row's `mutuals`.
    pub(super) fn apply_mutuals(&mut self, rows: &mut [Row], cx: &mut Context<Self>) {
        self.mutuals.stranger_ids = stranger_ids_of(rows);
        self.sync_mutual_context(cx);
        self.sync_mutual_column(cx);
        let context = self.mutuals.context.read(cx);
        let assignment = context.assignment();
        let session = self.session.read(cx);
        let endpoint = session.endpoint.as_str();
        let cache = cache_of(cx);
        let fetching: HashSet<&str> = self
            .mutuals
            .active
            .as_ref()
            .map(|a| a.ids.iter().map(String::as_str).collect())
            .unwrap_or_default();
        for row in rows.iter_mut() {
            if row.user_id.is_empty() || row.is_current_user {
                row.mutuals = None;
                continue;
            }
            // `toMutualFriendAvatar(id, friendsById[id] ?? source.get(id))`.
            let answer = cache.and_then(|c| c.answers.get(&row.user_id));
            let source: HashMap<&str, &Value> = match answer {
                Some(Stranger::Rows(rows)) => rows
                    .iter()
                    .filter_map(|r| Some((r.get("id")?.as_str()?, r)))
                    .collect(),
                _ => HashMap::new(),
            };
            let sized = |url: &str| {
                if url.is_empty() {
                    String::new()
                } else {
                    image_url(url, AVATAR_RESOLUTION, endpoint)
                }
            };
            let avatar = |id: &str| -> Avatar {
                if let Some(friend) = session.roster.friends.get(id) {
                    return Avatar {
                        name: if friend.display_name.is_empty() {
                            id.to_string()
                        } else {
                            friend.display_name.clone()
                        },
                        image_url: sized(&friend.icon_url),
                    };
                }
                let record = source.get(id);
                let name = record
                    .and_then(|r| r.get("displayName"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(id);
                let picture = record.map_or("", |r| row_image(r));
                Avatar {
                    name: name.to_string(),
                    image_url: sized(picture),
                }
            };
            row.mutuals = Some(if row.is_friend {
                let node = context.node(&row.user_id);
                let ids = context
                    .mutual_ids_of(&row.user_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let community = named_community_of(
                    context.community_index(&row.user_id),
                    &assignment.communities,
                );
                friend_mutuals(node, ids, community, &avatar)
            } else {
                match answer {
                    Some(Stranger::Rows(answer)) => stranger_mutuals(answer, assignment, &avatar),
                    Some(Stranger::Failed) => Mutuals::Unavailable,
                    None if fetching.contains(row.user_id.as_str()) => Mutuals::Loading,
                    None => Mutuals::Idle,
                }
            });
        }
    }

    // --------------------------------------------------------- Actions

    /// `scan.show`.
    fn show_mutuals(&mut self, cx: &mut Context<Self>) {
        self.mutuals.shown = Some(self.location.clone());
        self.rebuild(cx);
    }

    /// `scan.hide`.
    fn hide_mutuals(&mut self, cx: &mut Context<Self>) {
        self.mutuals.shown = None;
        self.rebuild(cx);
    }

    /// `startScan`.
    pub(super) fn start_mutual_scan(&mut self, cx: &mut Context<Self>) {
        if self.mutuals.active.is_some() || !self.can_start_mutual(cx) {
            return;
        }
        let pending = self.pending_stranger_ids(cx);
        let location = self.location.clone();
        if pending.is_empty() {
            self.mutuals.shown = Some(location.clone());
            self.mutuals.completed = Some(location);
            self.rebuild(cx);
            return;
        }
        self.mutuals.generation += 1;
        self.mutuals.active = Some(Active {
            context: location.clone(),
            ids: pending.clone(),
            queue: pending.into(),
            inflight: 0,
        });
        self.mutuals.shown = Some(location);
        set_room_scan_running(true);
        self.pump_mutual_scan(cx);
        self.rebuild(cx);
    }

    /// `stopScan`: drops the running scan and its answers still to come.
    pub(super) fn stop_mutual_scan(&mut self, cx: &mut Context<Self>) {
        if self.mutuals.active.take().is_none() {
            return;
        }
        self.mutuals.generation += 1;
        set_room_scan_running(false);
        // The rows still waiting for an answer stop spinning.
        self.rebuild(cx);
        cx.notify();
    }

    /// Asks about the next strangers, a few at a time.
    fn pump_mutual_scan(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let generation = self.mutuals.generation;
        while let Some(active) = self.mutuals.active.as_mut() {
            if active.inflight >= PARALLEL {
                break;
            }
            let Some(id) = active.queue.pop_front() else {
                break;
            };
            active.inflight += 1;
            let backend = backend.clone();
            let input = json!({ "userId": id });
            cx.spawn(async move |this, cx| {
                // `userProfileRepository.getAllMutualFriends`.
                let result: Result<Value, String> = backend
                    .call_async(move |h| async move {
                        let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                        let out = h
                            .local_data()
                            .user_mutual_friends_list(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        serde_json::to_value(out)
                            .map_err(|e| e.to_string())
                            .map(|v| v.get("rows").cloned().unwrap_or(Value::Null))
                    })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into()));
                let _ = this.update(cx, |page, cx| {
                    page.on_stranger_answer(generation, id, result, cx)
                });
            })
            .detach();
        }
    }

    /// One `fetchQuery` settled.
    fn on_stranger_answer(
        &mut self,
        generation: u64,
        id: String,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.mutuals.generation {
            return;
        }
        let answer = match result {
            Ok(rows) => Stranger::Rows(
                rows.as_array()
                    .map(|a| a.iter().filter(|r| r.is_object()).cloned().collect())
                    .unwrap_or_default(),
            ),
            Err(_) => Stranger::Failed,
        };
        cx.default_global::<StrangerCache>()
            .answers
            .insert(id, answer);
        let Some(active) = self.mutuals.active.as_mut() else {
            return;
        };
        active.inflight = active.inflight.saturating_sub(1);
        if active.queue.is_empty() && active.inflight == 0 {
            // `Promise.allSettled` resolved: `flushStrangerStates`.
            let context = active.context.clone();
            self.mutuals.active = None;
            self.mutuals.completed = Some(context);
            set_room_scan_running(false);
            self.rebuild(cx);
            return;
        }
        self.pump_mutual_scan(cx);
        self.schedule_mutual_flush(cx);
    }

    /// The stranger states reach the rows in batches.
    fn schedule_mutual_flush(&mut self, cx: &mut Context<Self>) {
        if self.mutuals.flush_pending {
            return;
        }
        self.mutuals.flush_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(FLUSH_MS))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.mutuals.flush_pending = false;
                page.rebuild(cx);
            });
        })
        .detach();
    }

    // --------------------------------------------------------- Toolbar

    /// `PlayerListMutualScan`.
    pub(super) fn mutual_scan_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let visible = self.mutual_column_visible();
        let completed = self.mutual_completed();
        let has_pending = !self.pending_stranger_ids(cx).is_empty();
        let can_start = self.can_start_mutual(cx);
        let (graph_fetching, needs_build) = {
            let context = self.mutuals.context.read(cx);
            (context.is_graph_fetching(), context.needs_graph_build())
        };
        let progress = self.mutuals.active.as_ref().map(|active| {
            let cache = cache_of(cx);
            let done = active
                .ids
                .iter()
                .filter(|id| cache.is_some_and(|c| c.answers.contains_key(*id)))
                .count();
            (done, active.ids.len())
        });
        let starts_query = !completed || has_pending;
        let query_label = if completed {
            t("view.player_list.mutual_friends.requery", cx)
        } else {
            t("view.player_list.mutual_friends.query", cx)
        };

        // `CollapsedMutualScan`.
        if progress.is_none() && !visible {
            let label = if !starts_query {
                t("view.player_list.mutual_friends.show", cx)
            } else {
                query_label
            };
            let disabled = starts_query && !can_start;
            let tip = if disabled && graph_fetching {
                t("view.player_list.mutual_friends.graph_fetch_running", cx)
            } else {
                label
            };
            return toolbar_icon_button(
                "player-list-mutual-scan",
                "users-round",
                tip,
                false,
                disabled,
                false,
                move |_, _, cx| {
                    let _ = page.update(cx, |page, cx| {
                        if starts_query {
                            page.start_mutual_scan(cx);
                        } else {
                            page.show_mutuals(cx);
                        }
                    });
                },
            )
            .into_any_element();
        }

        let p = theme(cx).palette().clone();
        let graph_theme = GraphTheme::new(theme(cx).is_dark());
        let summary = (completed && visible)
            .then(|| {
                let ids = &self.mutuals.stranger_ids;
                let by_id: HashMap<String, Mutuals> = self
                    .all_rows
                    .iter()
                    .filter_map(|r| Some((r.user_id.clone(), r.mutuals.clone()?)))
                    .collect();
                summarize(ids, &by_id)
            })
            .filter(|_| progress.is_none());
        let mut strip = div().flex().min_w_0().items_center().gap(px(8.));
        if needs_build && (progress.is_some() || completed) {
            let stop = page.clone();
            strip = strip.child(build_hint(
                "player-list-mutual-build-hint",
                move |_, cx| {
                    let _ = stop.update(cx, |page, cx| page.stop_mutual_scan(cx));
                },
                cx,
            ));
        }
        if let Some(summary) = summary {
            let muted = p.get("muted-foreground");
            let mut line = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .overflow_hidden()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(muted)
                .child(div().flex_none().child(t_with(
                    "view.player_list.mutual_friends.summary",
                    &[("count", summary.matched.to_string())],
                    cx,
                )));
            if !summary.circles.is_empty() {
                line = line.child(div().flex_none().child(format!(
                    "\u{b7} {}",
                    t("view.player_list.mutual_friends.circles_prefix", cx)
                )));
                for circle in &summary.circles {
                    let colour: Hsla = hsla(graph_theme.community_color(circle.index as i64, true));
                    line = line.child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.alpha("foreground", 80.))
                                    .child(circle.label.clone()),
                            ),
                    );
                }
                let suffix = t("view.player_list.mutual_friends.circles_suffix", cx);
                if !suffix.is_empty() {
                    line = line.child(div().flex_none().child(suffix));
                }
            }
            strip = strip.child(line);
        }
        match progress {
            Some((done, total)) => {
                let stop = page;
                // Beside the button: a `loading` one takes no clicks.
                strip = strip.child(spinner_sized(
                    "player-list-mutual-spinner",
                    16.,
                    p.get("muted-foreground"),
                ));
                strip = strip.child(
                    Button::new(
                        "player-list-mutual-stop",
                        SharedString::from(format!("{done}/{total}")),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon_end("x")
                    .title(t("view.charts.mutual_friend.actions.stop", cx))
                    .on_click(move |_, _, cx| {
                        let _ = stop.update(cx, |page, cx| page.stop_mutual_scan(cx));
                    }),
                );
            }
            None => {
                if has_pending {
                    let start = page.clone();
                    strip = strip.child(
                        Button::new("player-list-mutual-query", query_label)
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("users-round")
                            .disabled(!can_start)
                            .on_click(move |_, _, cx| {
                                let _ = start.update(cx, |page, cx| page.start_mutual_scan(cx));
                            }),
                    );
                }
                let hide = page;
                strip = strip.child(
                    Button::new(
                        "player-list-mutual-hide",
                        t("view.player_list.mutual_friends.hide", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("eye-off")
                    .on_click(move |_, _, cx| {
                        let _ = hide.update(cx, |page, cx| page.hide_mutuals(cx));
                    }),
                );
            }
        }
        strip.into_any_element()
    }
}

impl Drop for PlayerListPage {
    /// The scan's store is released when the page goes away.
    fn drop(&mut self) {
        if self.mutuals.active.is_some() {
            set_room_scan_running(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(count: u32, opted_out: bool, fetched: bool) -> Node {
        Node {
            id: "usr_f1".into(),
            label: "F1".into(),
            last_fetched_at: fetched.then(|| "2026-09-01T00:00:00.000Z".into()),
            opted_out,
            degree: 2,
            mutual_count: count,
        }
    }

    fn avatar(id: &str) -> Avatar {
        Avatar {
            name: id.to_uppercase(),
            image_url: String::new(),
        }
    }

    fn circle_assignment() -> Assignment {
        let mut assignment = Assignment::default();
        for id in ["usr_f1", "usr_f2", "usr_f3"] {
            assignment.community_of.insert(id.into(), 0);
        }
        assignment.communities.push(Community {
            index: 0,
            size: 3,
            label: "F1".into(),
            is_named: true,
        });
        assignment
    }

    fn rows(ids: &[&str]) -> Vec<Value> {
        ids.iter()
            .map(|id| json!({ "id": id, "displayName": id }))
            .collect()
    }

    #[test]
    fn a_friend_is_idle_until_fetched_and_unavailable_when_opted_out() {
        let ids = vec!["usr_f2".to_string(), "usr_f3".to_string()];
        assert_eq!(friend_mutuals(None, &ids, None, &avatar), Mutuals::Idle);
        assert_eq!(
            friend_mutuals(Some(&node(2, false, false)), &ids, None, &avatar),
            Mutuals::Idle
        );
        assert_eq!(
            friend_mutuals(Some(&node(2, true, true)), &ids, None, &avatar),
            Mutuals::Unavailable
        );
        let ready = friend_mutuals(Some(&node(2, false, true)), &ids, None, &avatar);
        match ready {
            Mutuals::Ready { count, friends, .. } => {
                assert_eq!(count, 2);
                assert_eq!(friends.len(), 2);
            }
            other => panic!("expected ready, got {other:?}"),
        }
    }

    #[test]
    fn a_cell_shows_at_most_three_avatars() {
        let ids: Vec<String> = (0..5).map(|i| format!("usr_{i}")).collect();
        let Mutuals::Ready { count, friends, .. } =
            friend_mutuals(Some(&node(5, false, true)), &ids, None, &avatar)
        else {
            panic!("ready");
        };
        assert_eq!(count, 5);
        assert_eq!(friends.len(), CELL_AVATAR_LIMIT);
    }

    #[test]
    fn a_strangers_circle_is_the_one_holding_most_of_their_friends() {
        let assignment = circle_assignment();
        let Mutuals::Ready {
            count, community, ..
        } = stranger_mutuals(&rows(&["usr_f1", "usr_f2"]), &assignment, &avatar)
        else {
            panic!("ready");
        };
        assert_eq!(count, 2);
        assert_eq!(community.map(|c| c.size), Some(3));
        // No mutual friends: ready with a count of zero.
        let Mutuals::Ready { count, .. } = stranger_mutuals(&[], &assignment, &avatar) else {
            panic!("ready");
        };
        assert_eq!(count, 0);
    }

    #[test]
    fn the_summary_counts_strangers_with_mutuals_and_names_the_shared_circle() {
        let assignment = circle_assignment();
        let mut by_id = HashMap::new();
        by_id.insert(
            "usr_s1".to_string(),
            stranger_mutuals(&rows(&["usr_f1", "usr_f2"]), &assignment, &avatar),
        );
        by_id.insert(
            "usr_s2".to_string(),
            stranger_mutuals(&rows(&["usr_f2", "usr_f3"]), &assignment, &avatar),
        );
        by_id.insert(
            "usr_s3".to_string(),
            stranger_mutuals(&[], &assignment, &avatar),
        );
        let ids: Vec<String> = ["usr_s1", "usr_s2", "usr_s3"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let summary = summarize(&ids, &by_id);
        assert_eq!(summary.matched, 2);
        assert_eq!(
            summary.circles.iter().map(|c| c.size).collect::<Vec<_>>(),
            vec![3]
        );
    }

    #[test]
    fn only_strangers_are_queried_once_each() {
        let row = |id: &str, friend: bool, current: bool| Row {
            user_id: id.into(),
            is_friend: friend,
            is_current_user: current,
            ..Row::default()
        };
        let rows = vec![
            row("usr_self", false, true),
            row("usr_f1", true, false),
            row("usr_s1", false, false),
            row("usr_s2", false, false),
            row("usr_s1", false, false),
            row("", false, false),
        ];
        assert_eq!(stranger_ids_of(&rows), vec!["usr_s1", "usr_s2"]);
    }

    #[test]
    fn only_a_ready_cell_sorts_by_its_count() {
        assert_eq!(Mutuals::Idle.sort_count(), None);
        assert_eq!(Mutuals::Unavailable.sort_count(), None);
        assert_eq!(
            Mutuals::Ready {
                count: 4,
                friends: Vec::new(),
                community: None
            }
            .sort_count(),
            Some(4)
        );
    }

    #[test]
    fn another_account_starts_without_answers() {
        let mut cache = super::StrangerCache::default();
        cache.belong_to("usr_a");
        cache
            .answers
            .insert("usr_x".into(), super::Stranger::Failed);
        cache.belong_to("usr_a");
        assert_eq!(cache.answers.len(), 1);
        cache.belong_to("usr_b");
        assert!(cache.answers.is_empty());
    }
}
