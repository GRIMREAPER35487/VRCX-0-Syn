//! The page's loads: the saved choices (`configRepository`), the overview
//! (`useActivityPageResource`), the heatmap (`useActivityHeatmap`), the
//! avatar ranking (`useActivityAvatarUsage`), the worlds
//! (`useActivityWorldNames`) and the faces (`useActivityUserAvatars`).

use std::time::{Duration, Instant};

use gpui::{App, Context};
use serde_json::Value;
use vrcx_0_contracts::activity_page::ActivityPageBuildInput;
use vrcx_0_contracts::activity_view::ActivityViewBuildInput;
use vrcx_0_contracts::resolve_config_key;
use vrcx_0_core::OwnerId;

use super::journey::JourneyState;
use super::journey_model::{self, PageMode};
use super::model::{self, normalize_companion_order, normalize_range, utc_offset_minutes, Range};
use super::{now_ms, ActivityPage, WorldInfo};
use crate::dialogs::instance_invite::model::profile_icon;
use crate::entity::user::image_url;
use crate::mutual_graph::model::EMPTY_USER_ID;

/// `AVATAR_LIMIT`.
const AVATAR_LIMIT: i64 = 10;

/// How old the data may be when the page is opened again with no new game
/// log line: other programs can write the database too.
const MAX_AGE: Duration = Duration::from_secs(60);

/// Whether an opened page should load again.
fn outdated(loaded_log_ms: f64, log_ms: f64, age: Duration) -> bool {
    loaded_log_ms != log_ms || age >= MAX_AGE
}

impl ActivityPage {
    /// Loads what the current mode needs once the session is ready and
    /// the saved choices are read; again when the inputs change.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let (owner, ready) = {
            let s = self.session.read(cx);
            (s.user_id.to_string(), s.ready() && !s.preferences.is_null())
        };
        if !ready {
            if !self.owner.is_empty() {
                self.reset_owner(String::new());
            }
            cx.notify();
            return;
        }
        if !self.saved_started {
            self.saved_started = true;
            self.owner = owner;
            self.mark_records();
            self.read_saved(cx);
            return;
        }
        if owner != self.owner {
            self.reset_owner(owner);
        }
        match self.mode {
            Some(PageMode::Overview) => {
                self.journey_leave();
                self.ensure_overview(cx);
                self.ensure_heat(cx);
                self.ensure_avatars(cx);
            }
            Some(PageMode::Journey) => {
                self.overview_leave();
                self.ensure_journey(cx);
            }
            None => {}
        }
        cx.notify();
    }

    /// Another user (or none): the window and the date range start over.
    fn reset_owner(&mut self, owner: String) {
        self.owner = owner;
        self.window_override = None;
        self.journey_range = Default::default();
        self.overview_leave();
        self.heat_key = None;
        self.heat_force = false;
        self.heat_raw.clear();
        self.heat_normalized.clear();
        self.avatar_key = None;
        self.avatars.clear();
        // Mutual friends are read as the signed-in account.
        self.mutuals.clear();
        self.mutuals_requested.clear();
        self.journey = JourneyState::default();
        self.mark_records();
    }

    // -------------------------------------------------------- Changes

    /// Another account's records are read from scratch anyway (the session
    /// reports them changed with the account).
    fn mark_records(&mut self) {
        self.log_seen.mark();
        self.friend_log_seen.mark();
    }

    /// Called when the page is drawn: loads again what changed elsewhere,
    /// and what was recorded while the page was not open. An open page does
    /// not follow the running game (the web page loads when it is mounted).
    pub(super) fn check_changes(&mut self, cx: &mut Context<Self>) {
        // Each is asked, so that none reports the same change next frame.
        let records = self.log_seen.changed() | self.friend_log_seen.changed();
        let names = self.avatars_seen.changed() | self.worlds_seen.changed();
        let photos = self.photos_seen.changed();
        let reopened = self.visit.reopened();
        let first = !std::mem::replace(&mut self.drawn, true);
        let loading = match self.mode {
            Some(PageMode::Journey) => self.journey.is_loading(&self.owner),
            _ => self.loading,
        };
        let missed = (first || reopened)
            && !loading
            && outdated(
                self.loaded_log_ms,
                self.session.read(cx).status.last_game_log_ms,
                self.loaded_at.elapsed(),
            );
        if records {
            self.reload_data(true, cx);
        } else if names || missed {
            self.reload_data(false, cx);
        } else if photos {
            self.reload_journey_quietly(cx);
        }
    }

    /// Loads the current mode again, keeping what is shown until the answer
    /// is there. `removed`: records may be gone, which the heatmap's saved
    /// sessions do not notice, so they are added up again. (The overview's
    /// cache does: its source cursor moves with deletes.)
    fn reload_data(&mut self, removed: bool, cx: &mut Context<Self>) {
        if self.owner.is_empty() || !self.saved_started {
            return;
        }
        self.mark_loaded(cx);
        self.heat_key = None;
        self.heat_force |= removed;
        self.avatar_key = None;
        self.worlds_requested.clear();
        match self.mode {
            Some(PageMode::Overview) => {
                if self.overview_key.is_some() {
                    self.load_overview(false, cx);
                }
                self.ensure_heat(cx);
                self.ensure_avatars(cx);
            }
            Some(PageMode::Journey) => self.reload_journey_quietly(cx),
            None => {}
        }
    }

    /// The Refresh button: everything the current view shows.
    pub(super) fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.mark_loaded(cx);
        self.heat_key = None;
        self.heat_force = true;
        self.avatar_key = None;
        self.worlds_requested.clear();
        self.faces_requested.clear();
        self.mutuals_requested.clear();
        match self.mode {
            Some(PageMode::Journey) => self.refresh_journey(cx),
            _ => {
                self.load_overview(true, cx);
                self.ensure_heat(cx);
                self.ensure_avatars(cx);
            }
        }
    }

    /// What the data about to be loaded is as new as.
    fn mark_loaded(&mut self, cx: &App) {
        self.loaded_at = Instant::now();
        self.loaded_log_ms = self.session.read(cx).status.last_game_log_ms;
    }

    /// `ownerUserId === ''`: the overview resource drops its view.
    fn overview_leave(&mut self) {
        if self.overview_key.is_some() || self.view.is_some() {
            self.overview_request += 1;
            self.overview_key = None;
            self.view = None;
            self.loading = false;
            self.error.clear();
        }
    }

    /// The journey resource drops its feed (`journeyOwnerId === ''`).
    fn journey_leave(&mut self) {
        if self.journey.active() {
            let nonce = self.journey.nonce;
            self.journey = JourneyState::default();
            self.journey.nonce = nonce;
        }
    }

    // -------------------------------------------------------- Saved

    /// The reads of `ActivityPageImpl`'s first effect and the density.
    fn read_saved(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.saved_started = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let get = |key: &str| {
                let key = resolve_config_key(key);
                values
                    .iter()
                    .find(|e| e.key == key)
                    .map(|e| e.value.clone())
            };
            let mode = journey_model::normalize_mode(get(journey_model::KEY_MODE).as_deref());
            let range = normalize_range(get(model::KEY_RANGE).as_deref());
            let order = normalize_companion_order(get(model::KEY_COMPANION_ORDER).as_deref());
            let show_home = get(model::KEY_SHOW_HOME).is_some_and(|v| v == "true");
            let density =
                journey_model::normalize_density(get(journey_model::KEY_DENSITY).as_deref());
            let _ = this.update(cx, |page, cx| {
                page.mode = Some(mode);
                page.range = range;
                page.order = order;
                page.show_home = show_home;
                page.density = density;
                page.sync(cx);
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Overview

    fn overview_input(&self, force: bool) -> ActivityPageBuildInput {
        let (range_days, window_to_ms) = match self.window_override {
            Some(w) => (w.range_days, Some(w.window_to_ms)),
            None => (self.range.days(), None),
        };
        ActivityPageBuildInput {
            owner_user_id: OwnerId::new(self.owner.clone()),
            range_days,
            utc_offset_minutes: utc_offset_minutes(),
            now_ms: now_ms(),
            window_to_ms,
            companion_order: self.order,
            force_refresh: force,
        }
    }

    /// The overview, when its inputs differ from the last load.
    fn ensure_overview(&mut self, cx: &mut Context<Self>) {
        if self.owner.is_empty() {
            self.overview_leave();
            return;
        }
        let input = self.overview_input(false);
        let key = (
            self.owner.clone(),
            input.range_days,
            input.window_to_ms,
            input.companion_order,
        );
        if self.overview_key.as_ref() == Some(&key) {
            return;
        }
        self.overview_key = Some(key);
        self.mark_loaded(cx);
        self.load_overview(false, cx);
    }

    /// `load(forceRefresh)`.
    pub(super) fn load_overview(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.owner.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.overview_request += 1;
        let request = self.overview_request;
        self.loading = true;
        self.error.clear();
        let input = self.overview_input(force);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .activity_page_view(input)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                if page.overview_request != request {
                    return;
                }
                page.loading = false;
                match result {
                    Ok(view) => {
                        page.view = Some(view);
                        page.after_view(cx);
                    }
                    Err(error) => page.error = error,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The names, faces and mutual friends the new view shows.
    fn after_view(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.view else {
            return;
        };
        let worlds: Vec<String> = view.worlds.top.iter().map(|r| r.world_id.clone()).collect();
        let people: Vec<String> = view
            .people
            .companions
            .iter()
            .chain(&view.people.strangers)
            .map(|r| r.user_id.clone())
            .collect();
        let strangers: Vec<String> = view
            .people
            .strangers
            .iter()
            .map(|r| r.user_id.clone())
            .collect();
        self.request_worlds(worlds, cx);
        self.request_faces(people, cx);
        self.request_mutuals(strangers, cx);
    }

    // -------------------------------------------------------- Heatmap

    /// `useActivityHeatmap`: the self activity view of the range; none
    /// while a custom window is shown.
    fn ensure_heat(&mut self, cx: &mut Context<Self>) {
        let key = (!self.owner.is_empty() && self.window_override.is_none())
            .then(|| (self.owner.clone(), self.range));
        if key == self.heat_key {
            return;
        }
        self.heat_key = key.clone();
        self.heat_request += 1;
        let request = self.heat_request;
        let Some((owner, range)) = key else {
            self.heat_raw.clear();
            self.heat_normalized.clear();
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let force = std::mem::take(&mut self.heat_force);
        cx.spawn(async move |this, cx| {
            let input = ActivityViewBuildInput {
                owner_user_id: OwnerId::new(owner.clone()),
                target_user_id: owner,
                is_self: true,
                range_days: range.days(),
                utc_offset_minutes: utc_offset_minutes(),
                now_ms: now_ms(),
                force_refresh: force,
            };
            let raw = backend
                .call(move |h| h.local_data().activity_view(input).ok())
                .await
                .flatten()
                .map(|v| v.raw_buckets);
            let _ = this.update(cx, |page, cx| {
                if page.heat_request != request {
                    return;
                }
                page.heat_raw = raw.unwrap_or_default();
                page.heat_normalized = model::normalize_heatmap_buckets(&page.heat_raw);
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Avatars

    /// `useActivityAvatarUsage`: the ranking, for all time.
    fn ensure_avatars(&mut self, cx: &mut Context<Self>) {
        let enabled =
            !self.owner.is_empty() && self.range == Range::All && self.window_override.is_none();
        if !enabled || self.avatar_key.as_ref() == Some(&self.owner) {
            return;
        }
        self.avatar_key = Some(self.owner.clone());
        self.avatar_request += 1;
        let request = self.avatar_request;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let owner = self.owner.clone();
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .avatar_usage_ranking(owner, AVATAR_LIMIT)
                        .ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if page.avatar_request != request || page.avatar_key.is_none() {
                    return;
                }
                if let Some(rows) = rows {
                    page.avatars = rows;
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Worlds

    /// `useActivityWorldNames`: the local summaries of worlds not asked
    /// for yet.
    pub(super) fn request_worlds(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| !id.is_empty() && self.worlds_requested.insert(id.clone()))
            .collect();
        if ids.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let local = backend
                .call(move |h| h.local_data().world_summaries_get(ids).ok())
                .await
                .flatten()
                .unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                for (id, row) in local {
                    if row.name.is_empty() {
                        continue;
                    }
                    page.worlds.insert(
                        id,
                        WorldInfo {
                            thumbnail: if row.thumbnail_image_url.is_empty() {
                                row.image_url.clone()
                            } else {
                                row.thumbnail_image_url.clone()
                            },
                            image: if row.image_url.is_empty() {
                                row.thumbnail_image_url.clone()
                            } else {
                                row.image_url.clone()
                            },
                            name: row.name,
                        },
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A world's name: the local summary, the row's own name, then the
    /// app's world lookup.
    pub(super) fn world_name(&self, world_id: &str, row_name: &str, cx: &mut App) -> String {
        if let Some(info) = self.worlds.get(world_id) {
            return info.name.clone();
        }
        if !row_name.is_empty() {
            return row_name.to_string();
        }
        let session = self.session.clone();
        let names = session.read(cx).names.clone();
        names
            .world(world_id, &session, cx)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| world_id.to_string())
    }

    /// A world's picture (`thumbnail` or the large `image`).
    pub(super) fn world_picture(&self, world_id: &str, large: bool, cx: &mut App) -> String {
        if let Some(info) = self.worlds.get(world_id) {
            let url = if large { &info.image } else { &info.thumbnail };
            if !url.is_empty() {
                return url.clone();
            }
        }
        if world_id.is_empty() {
            return String::new();
        }
        let session = self.session.clone();
        let names = session.read(cx).names.clone();
        names
            .world_thumbnail(world_id, &session, cx)
            .unwrap_or_default()
    }

    // -------------------------------------------------------- Faces

    /// `useActivityUserAvatars`' lookup: the friend's icon, else the
    /// fetched one.
    pub(super) fn face_url(&self, user_id: &str, cx: &App) -> String {
        let s = self.session.read(cx);
        if let Some(friend) = s.roster.friends.get(user_id) {
            if !friend.icon_url.is_empty() {
                let url = image_url(&friend.icon_url, 128, &s.endpoint);
                if !url.is_empty() {
                    return url;
                }
            }
        }
        self.faces.get(user_id).cloned().unwrap_or_default()
    }

    /// Fetches the profile of people the roster has no icon for.
    pub(super) fn request_faces(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| {
                !id.is_empty()
                    && self.face_url(id, cx).is_empty()
                    && self.faces_requested.insert(id.clone())
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        let (backend, endpoint) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.endpoint.clone())
        };
        let Some(backend) = backend else {
            return;
        };
        cx.spawn(async move |this, cx| {
            for id in ids {
                let uid = id.clone();
                let profile = backend
                    .call_async(move |h| async move {
                        h.get_user_via_cache(uid, false, false, None)
                            .await
                            .ok()
                            .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                    })
                    .await
                    .flatten();
                let raw = profile.as_ref().map(profile_icon).unwrap_or_default();
                if raw.is_empty() {
                    continue;
                }
                let url = image_url(&raw, 128, &endpoint);
                let _ = this.update(cx, |page, cx| {
                    page.faces.insert(id, url);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // -------------------------------------------------------- Mutuals

    /// `useUserMutualFriends(userId, true)` of each stranger.
    pub(super) fn request_mutuals(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| !id.is_empty() && self.mutuals_requested.insert(id.clone()))
            .collect();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        for id in ids {
            let uid = id.clone();
            let backend = backend.clone();
            let owner = self.owner.clone();
            cx.spawn(async move |this, cx| {
                let rows = backend
                    .call_async(move |h| async move {
                        h.local_data()
                            .user_mutual_friends_list(
                                vrcx_0_application::social::UserMutualFriendsListInput {
                                    user_id: uid,
                                },
                            )
                            .await
                            .ok()
                    })
                    .await
                    .flatten();
                let list = rows.map(|out| mutual_faces(out.rows.iter().map(|r| r.as_value())));
                let _ = this.update(cx, |page, cx| {
                    if page.owner != owner {
                        return;
                    }
                    match list {
                        Some(list) => {
                            page.mutuals.insert(id, Some(list));
                        }
                        // Asked again with the next view; rows read before
                        // stay.
                        None => {
                            page.mutuals_requested.remove(&id);
                            page.mutuals.entry(id).or_insert(None);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

/// The id, name and picture of each mutual friend, once each. Those who do
/// not share who they are (`mutualFriendIdsOf`) are left out.
fn mutual_faces<'a>(rows: impl Iterator<Item = &'a Value>) -> Vec<(String, String, String)> {
    let mut seen = std::collections::HashSet::new();
    rows.filter_map(|r| {
        let text = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = text("id");
        (!id.is_empty() && id != EMPTY_USER_ID && seen.insert(id.clone())).then(|| {
            let name = match text("displayName") {
                n if n.is_empty() => id.clone(),
                n => n,
            };
            (id, name, text("iconUrl"))
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opened_page_loads_again_after_new_lines_or_a_while() {
        let secs = Duration::from_secs;
        assert!(!outdated(5., 5., secs(10)));
        assert!(outdated(5., 6., secs(10)));
        assert!(outdated(5., 5., secs(60)));
    }

    #[test]
    fn hidden_mutual_friends_are_left_out() {
        let rows = [
            serde_json::json!({ "id": EMPTY_USER_ID }),
            serde_json::json!({ "id": "usr_a" }),
            serde_json::json!({ "id": "usr_a" }),
        ];
        let faces = mutual_faces(rows.iter());
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].1, "usr_a");
    }
}
