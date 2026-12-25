//! What feeds the friend list: the session's roster and favourites, the
//! saved layout, and the local reads behind the rows (`useFriendListRows`,
//! `useFriendListTableState`, `useFriendListFilters`).

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::time::Duration;

use gpui::{App, Context};
use serde_json::{Map, Value};
use vrcx_0_contracts::game_log_query::{GameLogQuery, GameLogQueryOutput};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::data_table::{Sort, TableLayout};

use super::rows::{
    aggregate_user_stats, filter_rows, normalize_id, update_rows, Bio, Extra, Stats, UserStatsRow,
};
use super::state::{self, SavedLayout, COLUMN_IDS};
use super::{hidden_columns, sort_of, FriendListPage, LAYOUT_KEY};
use crate::entity::table_prefs;

/// `STATS_HYDRATION_DEBOUNCE_MS`.
const STATS_DEBOUNCE: Duration = Duration::from_millis(400);
/// The most new friends whose profile is asked for at once.
const FILL_PROFILES: usize = 10;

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
            self.read_layout(false, cx);
        }
        let current = self.user_and_endpoint(cx);
        self.shared.borrow_mut().can_unfriend = current.is_some();
        let user = current.map(|(user, _)| user).unwrap_or_default();
        if user != self.loaded_user {
            self.loaded_user = user.clone();
            self.built_for = (u64::MAX, 0);
            self.stats_asked.clear();
            self.stats_names.clear();
            self.sources.stats.clear();
            self.sources.bios.clear();
            self.memos.clear();
            self.notes.clear();
            self.filled.clear();
            self.listed.clear();
            if !user.is_empty() {
                self.load_local_data(user.clone(), cx);
                self.load_bios(user.clone(), cx);
            }
        }
        // `isFriendProfileLoadActive`: the stored bios are read again when
        // loading friend details starts and when it ends.
        let loading = super::profile_load::progress_of(self.profile_status(cx).as_ref()).active;
        if loading != self.profile_load_active {
            self.profile_load_active = loading;
            if !user.is_empty() {
                self.load_bios(user, cx);
            }
        }
        // `useFriendListFilters`: no favourites filter before they load.
        if self.favorites_only && !self.favorites_loaded(cx) {
            self.favorites_only = false;
        }
        // Ready before the page is first opened.
        if self.built_for.0 == u64::MAX && self.session.read(cx).roster.loaded {
            self.follow_roster(cx);
        }
        self.watch_mutual_run(cx);
        cx.notify();
    }

    /// The rows for the roster as it is now. Asked when the page is drawn: a
    /// friend event comes every second or so, and most find the page hidden.
    pub(super) fn follow_roster(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() || s.preferences.is_null() || self.loaded_user != s.user_id.as_str() {
            return;
        }
        let extras_changed = self.refresh_extras(cx);
        let revision = {
            let s = self.session.read(cx);
            (s.roster_revision, s.roster.favorites.len())
        };
        // Rows built before the records or the user changed are of no use.
        let all = extras_changed || self.built_for.0 == u64::MAX;
        let patched = if !extras_changed && revision.0 != self.built_for.0 {
            self.refresh_patched(cx)
        } else {
            HashSet::new()
        };
        if extras_changed || revision != self.built_for {
            self.built_for = revision;
            if all {
                self.rebuild_rows(cx);
            } else {
                self.update_rows(&patched, cx);
            }
            self.fill_new_friends(cx);
            self.refresh_stats(cx);
        }
    }

    /// A friend added while the app runs has no record in the baseline: its
    /// friend number is read from the friend log and the rest from the
    /// profile.
    fn fill_new_friends(&mut self, cx: &mut Context<Self>) {
        // Before the first baseline no friend has a record.
        if self.extras_sig.0 == usize::MAX || self.loaded_user.is_empty() {
            return;
        }
        let new: Vec<String> = {
            let roster = &self.session.read(cx).roster;
            if !roster.loaded {
                return;
            }
            let current: HashSet<String> =
                roster.friends.keys().map(|id| normalize_id(id)).collect();
            for gone in self.listed.difference(&current) {
                self.sources.extras.remove(gone);
                self.filled.remove(gone);
            }
            let new = missing_records(&current, &self.sources.extras, &self.filled);
            self.listed = current;
            new
        };
        if new.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.filled.extend(new.iter().cloned());
        let user = self.loaded_user.clone();
        let owner = user.clone();
        cx.spawn(async move |this, cx| {
            let numbers = backend
                .call(move |h| friend_numbers(h, owner))
                .await
                .unwrap_or_default();
            let mut records: HashMap<String, Extra> = HashMap::new();
            for id in new.iter().take(FILL_PROFILES) {
                let target = id.clone();
                let profile = backend
                    .call_async(move |h| async move {
                        h.get_user_via_cache(target, false, false, Some(true))
                            .await
                            .ok()
                            .filter(|r| (200..300).contains(&r.status))
                            .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                    })
                    .await
                    .flatten();
                if let Some(profile) = profile {
                    records.insert(id.clone(), Extra::from_record(&profile));
                }
            }
            let _ = this.update(cx, |page, cx| {
                if page.loaded_user != user {
                    return;
                }
                for id in new {
                    // A baseline that arrived meanwhile says more.
                    if page.sources.extras.contains_key(&id) {
                        continue;
                    }
                    let mut record = records.remove(&id).unwrap_or_default();
                    if let Some(number) = numbers.get(&id) {
                        record.friend_number = *number;
                    }
                    page.sources.extras.insert(id, record);
                }
                page.rebuild_rows(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The numbers the friend log had not written when a friend was added.
    fn refill_numbers(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let user = self.loaded_user.clone();
        let owner = user.clone();
        cx.spawn(async move |this, cx| {
            let numbers = backend
                .call(move |h| friend_numbers(h, owner))
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                if page.loaded_user != user {
                    return;
                }
                let mut changed = false;
                for (id, record) in page.sources.extras.iter_mut() {
                    if let Some(number) = numbers.get(id) {
                        if record.friend_number == 0 {
                            record.friend_number = *number;
                            changed = true;
                        }
                    }
                }
                if changed {
                    page.rebuild_rows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The record fields the roster does not keep, from the friend
    /// baseline the runtime last sent.
    fn refresh_extras(&mut self, cx: &mut Context<Self>) -> bool {
        let (extras, marks, sig) = {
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
                .map(|(key, record)| (record_id(key, record), Extra::from_record(record)))
                .collect();
            let marks = map
                .iter()
                .map(|(key, record)| (record_id(key, record), record_mark(record)))
                .collect();
            (extras, marks, sig)
        };
        self.sources.extras = extras;
        self.record_marks = marks;
        self.extras_sig = sig;
        // The new records may lack friends added after the baseline.
        self.filled.clear();
        true
    }

    /// A live profile update changes records in place, which the baseline's
    /// signature does not show: the changed ones are read again. Returns their
    /// ids, whose rows the caller builds again.
    fn refresh_patched(&mut self, cx: &App) -> HashSet<String> {
        let changed = {
            let s = self.session.read(cx);
            let Some(map) = s
                .phase_snapshot
                .pointer("/friendBaseline/snapshot/friendsById")
                .and_then(Value::as_object)
            else {
                return HashSet::new();
            };
            changed_records(map, &self.sources.extras, &self.record_marks)
        };
        let mut ids = HashSet::new();
        for (id, mark, mut record) in changed {
            if let Some(old) = self.sources.extras.get(&id) {
                // A friend added since the baseline has only what its
                // updates carried.
                keep_known(&mut record, old, self.filled.contains(&id));
            }
            self.record_marks.insert(id.clone(), mark);
            ids.insert(id.clone());
            self.sources.extras.insert(id, record);
        }
        ids
    }

    /// `rosterRows`: the roster in its order with the sources applied, then
    /// the filtered rows. Every row is built: call it when the sources
    /// changed.
    pub(super) fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        self.roster_rows.clear();
        self.update_rows(&HashSet::new(), cx);
    }

    /// The rows after a change of the roster: only those of the friends that
    /// changed and of `patched` are built again.
    fn update_rows(&mut self, patched: &HashSet<String>, cx: &mut Context<Self>) {
        let roster = &self.session.read(cx).roster;
        let friends = roster
            .order()
            .iter()
            .filter_map(|id| roster.friends.get(id));
        self.roster_rows = update_rows(friends, &self.sources, &self.roster_rows, patched);
        self.sync_table(cx);
    }

    /// `filteredRows` into the table, and the selection kept to the rows
    /// that are still listed.
    pub(super) fn sync_table(&mut self, cx: &mut Context<Self>) {
        let favorites: HashSet<String> = if self.favorites_only {
            let favorites = &self.session.read(cx).roster.favorites;
            favorites.iter().map(|id| normalize_id(id)).collect()
        } else {
            HashSet::new()
        };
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
            let mut shared = self.shared.borrow_mut();
            if !shared.selected.is_empty() {
                let visible: HashSet<String> = rows.iter().map(|row| row.key()).collect();
                shared.selected.retain(|id| visible.contains(id));
            }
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
        table_prefs::configured_page_sizes(&self.session.read(cx).preferences)
    }

    fn start_page_size(&self, cx: &App) -> usize {
        table_prefs::page_sizes_and_size(&self.session.read(cx).preferences, |_| {
            state::DEFAULT_PAGE_SIZES[1]
        })
        .1
    }

    /// What another view changed since the page was last drawn.
    pub(super) fn reload_changed(&mut self, cx: &mut Context<Self>) {
        if self.notes_seen.changed() && !self.loaded_user.is_empty() {
            self.load_local_data(self.loaded_user.clone(), cx);
        }
        if self.friend_log_seen.changed() && !self.loaded_user.is_empty() {
            self.refill_numbers(cx);
        }
        let logs = self.game_log_seen.changed();
        let graph = self.mutual_seen.changed();
        if (logs || graph) && !self.loaded_user.is_empty() {
            // With no friend's stats known, all are read again.
            self.stats_asked.clear();
            self.stats_names.clear();
            self.refresh_stats(cx);
        }
        if self.layout_seen.changed() && self.layout_requested {
            self.read_layout(true, cx);
        }
        // Opened again: the stats and stored bios are read again (local
        // reads), the old values staying until they arrive.
        if self.visit.reopened() && !self.loaded_user.is_empty() {
            self.stats_asked.clear();
            self.stats_names.clear();
            self.refresh_stats(cx);
            self.load_bios(self.loaded_user.clone(), cx);
        }
    }

    /// The saved layout (`readPersistedFriendListState`): its page size, or
    /// the preference when none is stored. A `reread` starts from the
    /// default layout, so that a reset elsewhere shows.
    fn read_layout(&mut self, reread: bool, cx: &mut Context<Self>) {
        if !reread {
            let size = self.start_page_size(cx);
            self.table.update(cx, |t, _| t.set_page_size(size));
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let values = table_prefs::load_config(&backend).await;
            let raw = table_prefs::config_value(&values, LAYOUT_KEY);
            let _ = this.update(cx, |page, cx| {
                let layout = raw.map(|r| SavedLayout::parse(&r)).unwrap_or_default();
                let bulk = page.shared.borrow().bulk;
                let default_size = page.start_page_size(cx);
                let size = layout.page_size.map_or(default_size, |n| {
                    let sizes = page.page_sizes(cx);
                    table_prefs::resolve_page_size(Some(n as i64), &sizes, default_size)
                });
                page.table.update(cx, |t, _| {
                    // Only a change: setting it goes back to the first page.
                    if t.rows_per_page() != size {
                        t.set_page_size(size);
                    }
                    if reread {
                        t.reset_layout();
                        // The checkbox column follows the bulk mode.
                        t.set_hidden(1, !bulk);
                    }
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
            page_size: table.page_size,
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
        self.layout_seen.mark();
    }

    // ----------------------------------------------------- Local data

    /// The memos and VRChat notes (`useFriendListRows`' first effect).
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
                        .memo_list_user_notes(OwnerId::new(owner))
                        .map(|rows| rows.into_iter().map(|r| (r.user_id, r.note)).collect())
                        .unwrap_or_default();
                    (memos, notes)
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.loaded_user != user {
                    return;
                }
                if let Some((memos, notes)) = data {
                    page.memos = by_normalized_id(memos);
                    page.notes = by_normalized_id(notes);
                    page.rebuild_rows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The stored profile bios (`appFriendProfileBioList`).
    fn load_bios(&mut self, user: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = user.clone();
        cx.spawn(async move |this, cx| {
            let bios = backend
                .call(move |h| h.local_data().profile_bio_list(OwnerId::new(owner)).ok())
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if page.loaded_user != user {
                    return;
                }
                if let Some(rows) = bios {
                    page.sources.bios = rows
                        .into_iter()
                        .map(|r| {
                            (
                                r.user_id,
                                Bio {
                                    bio: r.bio,
                                    bio_links: r.bio_links,
                                },
                            )
                        })
                        .collect();
                    page.rebuild_rows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The roster's friends in order as (id, display name).
    fn roster_friends(&self, cx: &App) -> Vec<(String, String)> {
        let roster = &self.session.read(cx).roster;
        roster
            .order()
            .iter()
            .filter_map(|id| roster.friends.get(id))
            .map(|f| (f.id.clone(), f.display_name.clone()))
            .collect()
    }

    /// `useFriendStatsHydration`: when the set of friends or a name changes
    /// (debounced), the stats of the added and renamed friends are read and
    /// those of removed friends dropped.
    fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        let roster = &self.session.read(cx).roster;
        let names = roster
            .order()
            .iter()
            .filter_map(|id| roster.friends.get(id))
            .map(|f| (f.id.as_str(), f.display_name.as_str()));
        if self.loaded_user.is_empty() || same_names(names, &self.stats_asked) {
            return;
        }
        let mut friends = self.roster_friends(cx);
        if friends.is_empty() {
            return;
        }
        self.stats_asked = friends.iter().cloned().collect();
        let (changed, removed) = changed_stats(&friends, &self.stats_names);
        if !removed.is_empty() {
            for id in &removed {
                self.stats_names.remove(id);
                self.sources.stats.remove(id);
            }
            self.rebuild_rows(cx);
        }
        if changed.is_empty() {
            return;
        }
        friends = changed;
        self.stats_request += 1;
        let request = self.stats_request;
        let user = self.loaded_user.clone();
        friends.sort();
        self.spawn_stats(user, friends, request, true, cx);
    }

    /// Reads the stats once the debounce has passed (`debounce`) or at once.
    fn spawn_stats(
        &mut self,
        user: String,
        friends: Vec<(String, String)>,
        request: u64,
        debounce: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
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
                    let aggregated = aggregate_user_stats(&rows, &friends);
                    let read: Vec<(String, Stats)> = friends
                        .iter()
                        .map(|(id, _)| {
                            let user_stats = aggregated.get(id).cloned().unwrap_or_default();
                            let (mutual_count, mutual_opted_out) =
                                mutual.get(id).copied().unwrap_or((0, false));
                            let stats = Stats {
                                join_count: user_stats.join_count,
                                last_seen: user_stats.last_seen,
                                time_spent: user_stats.time_spent,
                                mutual_count,
                                mutual_opted_out,
                            };
                            (id.clone(), stats)
                        })
                        .collect();
                    page.sources.stats.extend(read);
                    page.stats_names.extend(friends.iter().cloned());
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
            let friends = self.roster_friends(cx);
            self.stats_request += 1;
            let request = self.stats_request;
            let user = self.loaded_user.clone();
            self.spawn_stats(user, friends, request, false, cx);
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

/// The user id of a baseline record stored under `key`.
fn record_id(key: &str, record: &Value) -> String {
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .unwrap_or(key);
    normalize_id(id)
}

/// A hash of a record, without allocating.
fn record_mark(record: &Value) -> u64 {
    fn walk(value: &Value, state: &mut impl Hasher) {
        std::mem::discriminant(value).hash(state);
        match value {
            Value::Null => {}
            Value::Bool(b) => b.hash(state),
            Value::Number(n) => n.as_f64().map(f64::to_bits).hash(state),
            Value::String(s) => s.hash(state),
            Value::Array(a) => {
                a.len().hash(state);
                for item in a {
                    walk(item, state);
                }
            }
            Value::Object(o) => {
                o.len().hash(state);
                for (key, item) in o {
                    key.hash(state);
                    walk(item, state);
                }
            }
        }
    }
    let mut state = std::collections::hash_map::DefaultHasher::new();
    walk(record, &mut state);
    state.finish()
}

/// The already read records whose hash differs from the one they were read
/// with: (id, new hash, fields). Friends without a record are left to
/// `fill_new_friends`, which also finds their friend number.
fn changed_records(
    map: &Map<String, Value>,
    read: &HashMap<String, Extra>,
    marks: &HashMap<String, u64>,
) -> Vec<(String, u64, Extra)> {
    map.iter()
        .filter_map(|(key, record)| {
            let id = record_id(key, record);
            if !read.contains_key(&id) {
                return None;
            }
            let mark = record_mark(record);
            (marks.get(&id) != Some(&mark)).then(|| (id, mark, Extra::from_record(record)))
        })
        .collect()
}

/// What a record read again does not take away: the friend number filled
/// from the friend log and, for a `partial` record, the fields it lacks.
fn keep_known(record: &mut Extra, old: &Extra, partial: bool) {
    if record.friend_number == 0 {
        record.friend_number = old.friend_number;
    }
    if !partial {
        return;
    }
    if record.languages.is_empty() {
        record.languages.clone_from(&old.languages);
    }
    if record.bio.is_empty() {
        record.bio.clone_from(&old.bio);
    }
    if record.bio_links.is_empty() {
        record.bio_links.clone_from(&old.bio_links);
    }
    if record.date_joined.is_empty() {
        record.date_joined.clone_from(&old.date_joined);
    }
}

/// The friends with no record fields that have not been asked for.
fn missing_records(
    friends: &HashSet<String>,
    records: &HashMap<String, Extra>,
    asked: &HashSet<String>,
) -> Vec<String> {
    let mut missing: Vec<String> = friends
        .iter()
        .filter(|id| !id.is_empty() && !records.contains_key(*id) && !asked.contains(*id))
        .cloned()
        .collect();
    missing.sort();
    missing
}

/// The friend numbers of the friend log, by user id.
fn friend_numbers(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    owner: String,
) -> HashMap<String, i64> {
    h.local_data()
        .friend_log_current_list(owner)
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.friend_number > 0)
        .map(|row| (normalize_id(&row.user_id), row.friend_number))
        .collect()
}

/// The rows keyed by normalised user id, skipping the ones without an id.
fn by_normalized_id(rows: Vec<(String, String)>) -> HashMap<String, String> {
    rows.into_iter()
        .map(|(id, value)| (normalize_id(&id), value))
        .filter(|(id, _)| !id.is_empty())
        .collect()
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

/// Whether `friends` (id, name) are the ones of `asked`, each once.
fn same_names<'a>(
    friends: impl Iterator<Item = (&'a str, &'a str)>,
    asked: &HashMap<String, String>,
) -> bool {
    let mut count = 0;
    for (id, name) in friends {
        if asked.get(id).map(String::as_str) != Some(name) {
            return false;
        }
        count += 1;
    }
    count == asked.len()
}

/// The friends (id, name) whose stats are not loaded under that name, and
/// the loaded ids that are no longer friends.
fn changed_stats(
    friends: &[(String, String)],
    loaded: &HashMap<String, String>,
) -> (Vec<(String, String)>, Vec<String>) {
    let changed = friends
        .iter()
        .filter(|(id, name)| loaded.get(id) != Some(name))
        .cloned()
        .collect();
    let current: HashSet<&str> = friends.iter().map(|(id, _)| id.as_str()).collect();
    let removed = loaded
        .keys()
        .filter(|id| !current.contains(id.as_str()))
        .cloned()
        .collect();
    (changed, removed)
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::changed_stats;

    #[test]
    fn stats_are_read_for_renamed_and_added_friends_and_dropped_for_removed() {
        let pair = |id: &str, name: &str| (id.to_string(), name.to_string());
        let loaded = HashMap::from([pair("usr_a", "Alice"), pair("usr_b", "Bob")]);
        let (changed, removed) = changed_stats(
            &[pair("usr_a", "Renamed"), pair("usr_c", "Charlie")],
            &loaded,
        );
        assert_eq!(
            changed,
            [pair("usr_a", "Renamed"), pair("usr_c", "Charlie")]
        );
        assert_eq!(removed, ["usr_b"]);
    }

    #[test]
    fn stats_are_asked_for_again_when_a_friend_or_a_name_changes() {
        let asked = HashMap::from([
            ("a".to_string(), "Alice".to_string()),
            ("b".to_string(), "Bob".to_string()),
        ]);
        let same = |friends: &[(&str, &str)]| super::same_names(friends.iter().copied(), &asked);
        assert!(same(&[("b", "Bob"), ("a", "Alice")]));
        assert!(!same(&[("a", "Alice"), ("b", "Bobby")]));
        assert!(!same(&[("a", "Alice")]));
        assert!(!same(&[("a", "Alice"), ("b", "Bob"), ("c", "Cara")]));
    }

    #[test]
    fn only_changed_records_are_read_again_and_keep_their_number() {
        let map = |bio: &str| {
            serde_json::json!({
                "a": { "id": "a", "bio": bio },
                "b": { "id": "b", "bio": "same" },
                "new": { "id": "new" },
            })
        };
        let (before, after) = (map("old"), map("new bio"));
        let (before, after) = (before.as_object().unwrap(), after.as_object().unwrap());
        let read = HashMap::from([
            ("a".to_string(), super::Extra::default()),
            ("b".to_string(), super::Extra::default()),
        ]);
        let marks: HashMap<String, u64> = before
            .iter()
            .map(|(key, r)| (super::record_id(key, r), super::record_mark(r)))
            .collect();
        assert!(super::changed_records(before, &read, &marks).is_empty());
        let changed = super::changed_records(after, &read, &marks);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].0, "a");
        assert_eq!(changed[0].2.bio, "new bio");

        let old = super::Extra {
            friend_number: 7,
            bio: "kept".into(),
            ..Default::default()
        };
        let mut full = super::Extra::default();
        super::keep_known(&mut full, &old, false);
        assert_eq!((full.friend_number, full.bio.as_str()), (7, ""));
        let mut partial = super::Extra::default();
        super::keep_known(&mut partial, &old, true);
        assert_eq!(partial.bio, "kept");
    }

    #[test]
    fn only_friends_without_a_record_are_asked_for_once() {
        let ids = |list: &[&str]| -> std::collections::HashSet<String> {
            list.iter().map(|id| id.to_string()).collect()
        };
        let records = HashMap::from([("a".to_string(), super::Extra::default())]);
        let friends = ids(&["a", "b", "c"]);
        assert_eq!(
            super::missing_records(&friends, &records, &ids(&["c"])),
            ["b"]
        );
    }
}
