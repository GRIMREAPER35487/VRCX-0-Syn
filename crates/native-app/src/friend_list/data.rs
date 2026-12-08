//! What feeds the friend list: the session's roster and favourites, the
//! saved layout, and the local reads behind the rows (`useFriendListRows`,
//! `useFriendListTableState`, `useFriendListFilters`).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{App, Context};
use serde_json::Value;
use vrcx_0_contracts::game_log_query::{GameLogQuery, GameLogQueryOutput};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::data_table::{Sort, TableLayout};

use super::rows::{
    aggregate_user_stats, build_row, filter_rows, normalize_id, Bio, Extra, FriendRow, Stats,
    UserStatsRow,
};
use super::state::{self, SavedLayout, COLUMN_IDS};
use super::{hidden_columns, sort_of, FriendListPage, LAYOUT_KEY};

/// `STATS_HYDRATION_DEBOUNCE_MS`.
const STATS_DEBOUNCE: Duration = Duration::from_millis(400);

impl FriendListPage {
    /// The signed-in user and endpoint.
    pub(super) fn user_and_endpoint(&self, cx: &App) -> Option<(String, String)> {
        let s = self.session.read(cx);
        (s.ready() && !s.user_id.is_empty()).then(|| (s.user_id.to_string(), s.endpoint.clone()))
    }

    /// `isFavoritesLoaded`: the favourites snapshot has arrived.
    pub(super) fn favorites_loaded(&self, cx: &App) -> bool {
        let r = &self.session.read(cx).roster;
        !r.favorites.is_empty() || !r.remote_group_keys.is_empty() || !r.local_group_ids.is_empty()
    }

    /// Everything the session drives: the saved layout, the memos, notes
    /// and bios of the signed-in user, the rows and their stats.
    pub(super) fn on_session(&mut self, cx: &mut Context<Self>) {
        let (ready, prefs_ready) = {
            let s = self.session.read(cx);
            (s.ready(), !s.preferences.is_null())
        };
        if !ready || !prefs_ready {
            return;
        }
        if !self.layout_requested {
            self.layout_requested = true;
            self.read_layout(cx);
        }
        let current = self.user_and_endpoint(cx);
        let can = current.is_some();
        {
            let mut shared = self.shared.borrow_mut();
            if shared.can_unfriend != can {
                shared.can_unfriend = can;
            }
        }
        let user = current.map(|(user, _)| user).unwrap_or_default();
        if user != self.loaded_user {
            self.loaded_user = user.clone();
            self.stats_key.clear();
            self.sources.stats.clear();
            self.sources.bios.clear();
            self.memos.clear();
            self.notes.clear();
            if !user.is_empty() {
                self.load_local_data(user, cx);
            }
        }
        // `useFriendListFilters`: no favourites filter before they load.
        if self.favorites_only && !self.favorites_loaded(cx) {
            self.favorites_only = false;
        }
        let extras_changed = self.refresh_extras(cx);
        let revision = {
            let r = &self.session.read(cx).roster;
            (self.session.read(cx).roster_revision, r.favorites.len())
        };
        if extras_changed || revision != self.built_for {
            self.built_for = revision;
            self.rebuild_rows(cx);
        }
        self.refresh_stats(cx);
        self.watch_mutual_run(cx);
        cx.notify();
    }

    /// The record fields the roster does not keep, from the friend
    /// baseline the runtime last sent.
    fn refresh_extras(&mut self, cx: &mut Context<Self>) -> bool {
        let (extras, sig) = {
            let s = self.session.read(cx);
            let Some(map) = s
                .phase_snapshot
                .pointer("/friendBaseline/snapshot/friendsById")
                .and_then(Value::as_object)
            else {
                return false;
            };
            let updated = s
                .phase_snapshot
                .get("updatedAt")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let sig = (map.len(), updated);
            if sig == self.extras_sig {
                return false;
            }
            let extras: HashMap<String, Extra> = map
                .iter()
                .map(|(key, record)| {
                    let id = record
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .unwrap_or(key);
                    (normalize_id(id), Extra::from_record(record))
                })
                .collect();
            (extras, sig)
        };
        self.sources.extras = extras;
        self.extras_sig = sig;
        true
    }

    /// `rosterRows`: the roster in its order with the sources applied, then
    /// the filtered rows.
    pub(super) fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<FriendRow> = {
            let roster = &self.session.read(cx).roster;
            roster
                .order()
                .iter()
                .filter_map(|id| roster.friends.get(id))
                .map(|friend| build_row(friend, &self.sources))
                .collect()
        };
        self.roster_rows = rows;
        self.sync_table(cx);
    }

    /// `filteredRows` into the table, and the selection kept to the rows
    /// that are still listed.
    pub(super) fn sync_table(&mut self, cx: &mut Context<Self>) {
        let favorites: HashSet<String> = self
            .session
            .read(cx)
            .roster
            .favorites
            .iter()
            .map(|id| normalize_id(id))
            .collect();
        let rows = filter_rows(
            &self.roster_rows,
            self.favorites_only,
            &favorites,
            &self.query,
            &self.scopes,
            &self.memos,
            &self.notes,
        );
        {
            let visible: HashSet<String> = rows.iter().map(FriendRow::key).collect();
            let mut shared = self.shared.borrow_mut();
            shared.selected.retain(|id| visible.contains(id));
        }
        self.filtered = rows.len();
        self.table.update(cx, |t, _| t.set_rows(rows));
    }

    /// The search, scopes or favourites filter changed: back to page 1.
    pub(super) fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |t, _| t.first_page());
        self.sync_table(cx);
        cx.notify();
    }

    /// `useFriendListFilters`' favourites toggle.
    pub(super) fn toggle_favorites_only(&mut self, cx: &mut Context<Self>) {
        self.favorites_only = !self.favorites_only;
        self.filters_changed(cx);
    }

    /// A scope of the search toggled.
    pub(super) fn toggle_scope(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.scopes.remove(id) {
            self.scopes.insert(id.to_string());
        }
        self.filters_changed(cx);
    }

    // ---------------------------------------------------------- Layout

    /// `tablePageSizes` and the starting size (`tablePageSize`, 20).
    pub(super) fn page_sizes(&self, cx: &App) -> Vec<usize> {
        let prefs = &self.session.read(cx).preferences;
        let configured: Vec<i64> = prefs
            .get("tablePageSizes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        state::sanitize_page_sizes(&configured)
    }

    fn start_page_size(&self, cx: &App) -> usize {
        let sizes = self.page_sizes(cx);
        let size = self
            .session
            .read(cx)
            .preferences
            .get("tablePageSize")
            .and_then(Value::as_i64)
            .unwrap_or(20);
        state::resolve_page_size(Some(size), &sizes, state::DEFAULT_PAGE_SIZES[1])
    }

    /// The saved layout (`readPersistedFriendListState`) and the page size
    /// preference.
    fn read_layout(&mut self, cx: &mut Context<Self>) {
        let size = self.start_page_size(cx);
        self.page_size = size;
        self.table.update(cx, |t, _| t.set_page_size(size));
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let key = vrcx_0_contracts::resolve_config_key(LAYOUT_KEY);
            let raw = values
                .iter()
                .find(|e| e.key == key)
                .map(|e| e.value.clone());
            let _ = this.update(cx, |page, cx| {
                let layout = raw.map(|r| SavedLayout::parse(&r)).unwrap_or_default();
                page.table.update(cx, |t, _| {
                    for (c, id) in COLUMN_IDS.iter().enumerate() {
                        if state::HIDEABLE.contains(id) {
                            t.set_hidden(c, layout.hidden.iter().any(|h| h == id));
                        }
                    }
                    t.set_order_locked(layout.locked);
                    if !layout.order.is_empty() {
                        t.set_column_order(&layout.order);
                    }
                    for (id, width) in &layout.sizing {
                        t.set_width_of(id, *width as f32);
                    }
                    if let Some((id, desc)) = &layout.sort {
                        if let Some(c) = COLUMN_IDS.iter().position(|c| c == id) {
                            t.set_sort(c, Some(if *desc { Sort::Desc } else { Sort::Asc }));
                        }
                    }
                });
                page.saved_layout = Some(page.current_layout(cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn current_layout(&self, cx: &App) -> SavedLayout {
        let t = self.table.read(cx);
        let table = TableLayout::capture(t);
        SavedLayout {
            hidden: hidden_columns(t),
            sort: sort_of(t),
            locked: t.order_locked(),
            order: table.column_order,
            sizing: table.column_sizing,
        }
    }

    /// Stores the column menu's, sort and lock choices when they change
    /// (once read).
    pub(super) fn save_layout(&mut self, cx: &mut Context<Self>) {
        // The checkbox column follows the bulk mode (the layout reset shows
        // every column).
        let bulk = self.shared.borrow().bulk;
        if self.table.read(cx).is_hidden(1) == bulk {
            self.table.update(cx, |t, _| t.set_hidden(1, !bulk));
        }
        let Some(saved) = &self.saved_layout else {
            return;
        };
        let now = self.current_layout(cx);
        if *saved == now {
            return;
        }
        let json = now.to_json();
        self.saved_layout = Some(now);
        self.session
            .update(cx, |s, cx| s.set_config(vec![(LAYOUT_KEY, json)], cx));
    }

    // ----------------------------------------------------- Local data

    /// The memos, VRChat notes and profile bios (`useFriendListRows`'
    /// effects).
    fn load_local_data(&mut self, user: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = user.clone();
        cx.spawn(async move |this, cx| {
            let data = backend
                .call(move |h| {
                    let d = h.local_data();
                    let memos: Vec<(String, String)> = d
                        .memo_list_users()
                        .map(|rows| rows.into_iter().map(|r| (r.user_id, r.memo)).collect())
                        .unwrap_or_default();
                    let notes: Vec<(String, String)> = d
                        .memo_list_user_notes(OwnerId::new(owner.clone()))
                        .map(|rows| rows.into_iter().map(|r| (r.user_id, r.note)).collect())
                        .unwrap_or_default();
                    let bios: Vec<(String, Bio)> = d
                        .profile_bio_list(OwnerId::new(owner))
                        .map(|rows| {
                            rows.into_iter()
                                .map(|r| {
                                    (
                                        r.user_id,
                                        Bio {
                                            bio: r.bio,
                                            bio_links: r.bio_links,
                                        },
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (memos, notes, bios)
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.loaded_user != user {
                    return;
                }
                if let Some((memos, notes, bios)) = data {
                    page.memos = memos
                        .into_iter()
                        .map(|(id, memo)| (normalize_id(&id), memo))
                        .filter(|(id, _)| !id.is_empty())
                        .collect();
                    page.notes = notes
                        .into_iter()
                        .map(|(id, note)| (normalize_id(&id), note))
                        .filter(|(id, _)| !id.is_empty())
                        .collect();
                    page.sources.bios = bios.into_iter().collect();
                    page.rebuild_rows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `useFriendStatsHydration`: the stats are read again when the set of
    /// friends or a name changes (debounced).
    fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        let mut friends: Vec<(String, String)> = {
            let roster = &self.session.read(cx).roster;
            roster
                .order()
                .iter()
                .filter_map(|id| roster.friends.get(id))
                .map(|f| (f.id.clone(), f.display_name.clone()))
                .collect()
        };
        let mut key_parts: Vec<String> = friends
            .iter()
            .map(|(id, name)| format!("{id}:{name}"))
            .collect();
        key_parts.sort();
        let key = key_parts.join("\u{1}");
        if key == self.stats_key || self.loaded_user.is_empty() || key.is_empty() {
            return;
        }
        self.stats_key = key.clone();
        self.stats_request += 1;
        let request = self.stats_request;
        let user = self.loaded_user.clone();
        friends.sort();
        self.spawn_stats(user, friends, request, Some(key), cx);
    }

    /// Reads the stats once the debounce has passed (`delay`) or at once.
    fn spawn_stats(
        &mut self,
        user: String,
        friends: Vec<(String, String)>,
        request: u64,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let debounce = key.is_some();
        cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor().timer(STATS_DEBOUNCE).await;
                let stale = this
                    .update(cx, |page, _| page.stats_request != request)
                    .unwrap_or(true);
                if stale {
                    return;
                }
            }
            let owner = user.clone();
            let ids: Vec<String> = friends.iter().map(|(id, _)| id.clone()).collect();
            let names: Vec<String> = friends.iter().map(|(_, n)| n.clone()).collect();
            let loaded = backend
                .call(move |h| load_stats(h, &owner, ids, names))
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if page.stats_request != request || page.loaded_user != user {
                    return;
                }
                if let Some((rows, mutual)) = loaded {
                    let mut by_id: HashMap<String, Stats> = HashMap::new();
                    let aggregated = aggregate_user_stats(&rows, &friends);
                    for (id, _) in &friends {
                        let user_stats = aggregated.get(id).cloned().unwrap_or_default();
                        let (mutual_count, mutual_opted_out) =
                            mutual.get(id).copied().unwrap_or((0, false));
                        by_id.insert(
                            id.clone(),
                            Stats {
                                join_count: user_stats.join_count,
                                last_seen: user_stats.last_seen,
                                time_spent: user_stats.time_spent,
                                mutual_count,
                                mutual_opted_out,
                            },
                        );
                    }
                    page.sources.stats = by_id;
                    page.rebuild_rows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `applyCachedMutualFriendStats`: when a mutual-friend fetch of this
    /// user completes, the counts are read again.
    fn watch_mutual_run(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.mutual_status(cx) else {
            return;
        };
        let run = status.get("runId").and_then(Value::as_u64).unwrap_or(0);
        let owner = status
            .get("ownerUserId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let done = status.get("status").and_then(Value::as_str) == Some("completed");
        if run == 0 || run == self.handled_mutual_run || owner != self.loaded_user {
            return;
        }
        if done {
            self.handled_mutual_run = run;
            let friends: Vec<(String, String)> = {
                let roster = &self.session.read(cx).roster;
                roster
                    .order()
                    .iter()
                    .filter_map(|id| roster.friends.get(id))
                    .map(|f| (f.id.clone(), f.display_name.clone()))
                    .collect()
            };
            self.stats_request += 1;
            let request = self.stats_request;
            let user = self.loaded_user.clone();
            self.spawn_stats(user, friends, request, None, cx);
        } else if status.get("status").and_then(Value::as_str) == Some("error") {
            self.handled_mutual_run = run;
        }
    }

    /// The newest mutual-graph fetch status: the runtime's event, or what
    /// the start returned.
    pub(super) fn mutual_status(&self, cx: &App) -> Option<Value> {
        newest_status(
            self.session
                .read(cx)
                .ancillary
                .get("mutualGraphFetchStatus"),
            self.mutual_local.as_ref(),
        )
    }

    /// The newest friend-details load status.
    pub(super) fn profile_status(&self, cx: &App) -> Option<Value> {
        newest_status(
            self.session
                .read(cx)
                .ancillary
                .get("friendProfileLoadStatus"),
            self.profile_local.as_ref(),
        )
    }

    /// `isMutualFetching`.
    pub(super) fn is_mutual_fetching(&self, cx: &App) -> bool {
        let Some(status) = self.mutual_status(cx) else {
            return false;
        };
        status.get("ownerUserId").and_then(Value::as_str) == Some(self.loaded_user.as_str())
            && matches!(
                status.get("status").and_then(Value::as_str),
                Some("running") | Some("cancelling")
            )
    }

    /// `isLoadingUserDetails`.
    pub(super) fn is_loading_details(&self, cx: &App) -> bool {
        matches!(
            self.profile_status(cx)
                .and_then(|s| s.get("status").and_then(Value::as_str).map(String::from))
                .as_deref(),
            Some("running") | Some("cancelling")
        )
    }

    /// `mutualProgress` while fetching: the runtime's counts, else what
    /// the start set.
    pub(super) fn mutual_progress_now(&self, cx: &App) -> (u64, u64) {
        if self.is_mutual_fetching(cx) {
            if let Some(status) = self.mutual_status(cx) {
                let n = |k: &str| status.get(k).and_then(Value::as_u64).unwrap_or(0);
                return (n("processedFriends"), n("totalFriends"));
            }
        }
        self.mutual_progress
    }

    /// `useFriendListSelection`: the bulk mode, which clears the selection
    /// when it ends.
    pub(super) fn set_bulk_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        {
            let mut shared = self.shared.borrow_mut();
            shared.bulk = on;
            if !on {
                shared.selected.clear();
            }
        }
        // `columnVisibility.bulkSelect`: the checkbox column shows with it.
        self.table.update(cx, |t, _| t.set_hidden(1, !on));
        cx.notify();
    }

    /// `toggleSelectedFriend`.
    pub(super) fn toggle_selected(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = normalize_id(id);
        if id.is_empty() {
            return;
        }
        {
            let mut shared = self.shared.borrow_mut();
            if !shared.selected.remove(&id) {
                shared.selected.insert(id);
            }
        }
        cx.notify();
    }
}

/// The status with the greater run id (and, on a tie, the runtime's).
fn newest_status(event: Option<&Value>, local: Option<&Value>) -> Option<Value> {
    let run = |v: &Value| v.get("runId").and_then(Value::as_u64).unwrap_or(0);
    match (event.filter(|v| v.is_object()), local) {
        (Some(e), Some(l)) => Some(if run(l) > run(e) {
            l.clone()
        } else {
            e.clone()
        }),
        (Some(e), None) => Some(e.clone()),
        (None, Some(l)) => Some(l.clone()),
        (None, None) => None,
    }
}

type Loaded = (Vec<UserStatsRow>, HashMap<String, (i64, bool)>);

/// `loadFriendStats`: the game-log stats of the friends and their mutual
/// counts (`totalCount`, else the cached links).
fn load_stats(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    owner: &str,
    ids: Vec<String>,
    names: Vec<String>,
) -> Option<Loaded> {
    let data = h.local_data();
    let trimmed = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let rows = match data
        .game_log_query(GameLogQuery::AllUserStats {
            user_ids: trimmed(ids.clone()),
            display_names: trimmed(names),
        })
        .ok()?
    {
        GameLogQueryOutput::AllUserStats(rows) => rows,
        _ => Vec::new(),
    };
    let snapshot = data
        .mutual_graph_snapshot_get(owner.trim().to_string())
        .ok()?;
    let mut links: HashMap<&str, i64> = HashMap::new();
    for link in &snapshot.links {
        if !link.friend_id.is_empty() && !link.mutual_id.is_empty() {
            *links.entry(link.friend_id.as_str()).or_default() += 1;
        }
    }
    let meta: HashMap<&str, _> = snapshot
        .meta
        .iter()
        .map(|m| (m.friend_id.as_str(), m))
        .collect();
    let mutual = ids
        .iter()
        .map(|id| {
            let m = meta.get(id.as_str());
            let count = m
                .and_then(|m| m.total_count)
                .map(i64::from)
                .unwrap_or_else(|| links.get(id.as_str()).copied().unwrap_or(0));
            (id.clone(), (count, m.is_some_and(|m| m.opted_out)))
        })
        .collect();
    let rows = rows
        .into_iter()
        .map(|r| UserStatsRow {
            user_id: r.user_id,
            display_name: r.display_name,
            last_seen: r.last_seen,
            time_spent: r.time_spent,
            join_count: r.join_count,
        })
        .collect();
    Some((rows, mutual))
}
