//! What the page reads from the backend: the stored layout, the remote
//! favourites baseline, the local groups and custom order, the avatar
//! history and the world and avatar details.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, Global, WeakEntity};
use serde_json::{json, Value};
use vrcx_0_contracts::resolve_config_key;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::collections;
use super::data::{has_displayable_detail, DetailsStatus, FavData};
use super::model::{normalize_sort_value, Source};
use super::{bulk, FavoritesPage, Kind, LoadStatus, COACHMARK_CONFIG_KEY};
use crate::backend::Backend;
use crate::entity::actions::{error_text, toast};
use crate::session::Session;

/// Between two profile reads.
const PROFILE_SPACING: Duration = Duration::from_millis(500);
/// How long a 429 stops the profile reads.
const PROFILE_COOL_DOWN: Duration = Duration::from_secs(60);

/// What a `profile/{id}` reply gave.
#[derive(Debug, PartialEq)]
enum ProfileRead {
    Profile(Value),
    Failed,
    RateLimited,
}

fn profile_read(reply: Option<(i32, &str)>) -> ProfileRead {
    match reply {
        Some((429, _)) => ProfileRead::RateLimited,
        Some((200..=299, data)) => serde_json::from_str::<Value>(data)
            .ok()
            .filter(|p| {
                p.get("displayName")
                    .and_then(Value::as_str)
                    .is_some_and(|n| !n.is_empty())
            })
            .map_or(ProfileRead::Failed, ProfileRead::Profile),
        _ => ProfileRead::Failed,
    }
}

/// The profiles of the favourite users who are not friends, shared by every
/// favourites page and panel and read one at a time.
#[derive(Default)]
pub(super) struct Profiles {
    owner: String,
    /// Bumped for another account, which ends the running reads.
    generation: u64,
    known: HashMap<String, Value>,
    /// Not asked again until the next explicit refresh.
    failed: HashSet<String>,
    /// The one being read stays at the front.
    queue: VecDeque<String>,
    reading: bool,
    paused_until: Option<Instant>,
}

impl Global for Profiles {}

impl Profiles {
    fn switch_to(&mut self, owner: &str) {
        if self.owner != owner {
            *self = Self {
                owner: owner.to_string(),
                generation: self.generation + 1,
                ..Self::default()
            };
        }
    }

    fn enqueue(&mut self, ids: Vec<String>, now: Instant) {
        if self.paused_until.is_some_and(|until| now < until) {
            return;
        }
        for id in ids {
            if !self.known.contains_key(&id)
                && !self.failed.contains(&id)
                && !self.queue.contains(&id)
            {
                self.queue.push_back(id);
            }
        }
    }

    /// Takes the read of the front id. `false` ends the reads: after a 429
    /// the rest are dropped, to be asked for again later.
    fn settle(&mut self, read: ProfileRead, now: Instant) -> bool {
        if read == ProfileRead::RateLimited {
            self.queue.clear();
            self.paused_until = Some(now + PROFILE_COOL_DOWN);
            self.reading = false;
            return false;
        }
        if let Some(id) = self.queue.pop_front() {
            match read {
                ProfileRead::Profile(profile) => {
                    self.known.insert(id, profile);
                }
                _ => {
                    self.failed.insert(id);
                }
            }
        }
        true
    }

    /// Lets the failed ones be read again.
    pub(super) fn retry_failed(cx: &mut App) {
        let profiles = cx.default_global::<Self>();
        profiles.failed.clear();
        profiles.paused_until = None;
    }
}

/// The id to read next, or `None` to end these reads.
fn next_profile(session: &WeakEntity<Session>, generation: u64, cx: &mut App) -> Option<String> {
    let user = session
        .upgrade()
        .map(|s| s.read(cx).user_id.to_string())
        .unwrap_or_default();
    let profiles = cx.default_global::<Profiles>();
    if profiles.generation != generation {
        return None;
    }
    let id = profiles
        .queue
        .front()
        .filter(|_| user == profiles.owner)
        .cloned();
    if id.is_none() {
        profiles.queue.clear();
        profiles.reading = false;
    }
    id
}

/// Reads the queued profiles.
fn read_profiles(session: Entity<Session>, backend: Backend, generation: u64, cx: &mut App) {
    let session = session.downgrade();
    cx.spawn(async move |cx| {
        while let Some(id) = cx.update(|cx| next_profile(&session, generation, cx)) {
            let reply = backend
                .call_async(
                    move |h| async move { h.vrchat_remote().user_profile(id, false).await.ok() },
                )
                .await
                .flatten();
            let read = profile_read(reply.as_ref().map(|r| (r.status, r.data.as_str())));
            let go_on = cx.update(|cx| {
                let profiles = cx.default_global::<Profiles>();
                profiles.generation == generation && profiles.settle(read, Instant::now())
            });
            if !go_on {
                break;
            }
            cx.background_executor().timer(PROFILE_SPACING).await;
        }
    })
    .detach();
}

/// The avatars read again in their dialog, which the pages holding their own
/// copy take over, numbered in the order they came.
#[derive(Default)]
struct RefreshedAvatars {
    latest: u64,
    by_id: HashMap<String, (u64, Value)>,
}

impl Global for RefreshedAvatars {}

/// An avatar was read again elsewhere: every favorites page shows it so.
pub fn avatar_refreshed(avatar: &Value, cx: &mut App) {
    let id = avatar.get("id").and_then(Value::as_str).unwrap_or_default();
    if id.is_empty() || !has_displayable_detail(Some(avatar)) {
        return;
    }
    let refreshed = cx.default_global::<RefreshedAvatars>();
    refreshed.latest += 1;
    refreshed
        .by_id
        .insert(id.to_string(), (refreshed.latest, avatar.clone()));
    cx.refresh_windows();
}

pub(super) fn latest_refreshed_avatar(cx: &App) -> u64 {
    cx.try_global::<RefreshedAvatars>().map_or(0, |r| r.latest)
}

/// Puts `avatar` over the copies held of it. A favorite with none yet (VRChat
/// did not list it) gets it as the cached one. True when anything changed.
fn take_refreshed_avatar(data: &mut FavData, id: &str, avatar: &Value) -> bool {
    let mut held = false;
    for copies in [&mut data.details, &mut data.avatar_fallbacks] {
        if let Some(copy) = copies.get_mut(id) {
            match (copy.as_object_mut(), avatar.as_object()) {
                (Some(copy), Some(avatar)) => {
                    copy.extend(avatar.iter().map(|(k, v)| (k.clone(), v.clone())));
                }
                _ => *copy = avatar.clone(),
            }
            held = true;
        }
    }
    let shown = || {
        collections::avatar_detail_ids(Kind::Avatar, &data.favorite_avatar_ids, &data.local_members)
            .iter()
            .any(|shown| shown.trim() == id)
    };
    if !held && shown() {
        data.avatar_fallbacks.insert(id.to_string(), avatar.clone());
        held = true;
    }
    held
}

/// The avatar favorites whose details were read, or are being read.
pub(super) struct AvatarRead {
    ids: HashSet<String>,
    running: bool,
}

impl AvatarRead {
    fn covers(&self, favorites: &[String]) -> bool {
        favorites.iter().all(|id| self.ids.contains(id))
    }
}

/// The ids of a local favourite row for `kind`.
fn row_entity_id(kind: Kind, row: &vrcx_0_contracts::FavoriteRow) -> String {
    match kind {
        Kind::Friend => row.user_id.as_deref(),
        Kind::Avatar => row.avatar_id.as_deref(),
        Kind::World => row.world_id.as_deref(),
    }
    .unwrap_or("")
    .trim()
    .to_string()
}

/// Drops the details of the `favorites` the reply no longer holds.
fn drop_gone_details(
    details: &mut HashMap<String, Value>,
    favorites: &[String],
    reply: &serde_json::Map<String, Value>,
) {
    for id in favorites.iter().map(|id| id.trim()) {
        if !reply.contains_key(id) {
            details.remove(id);
        }
    }
}

/// The avatars to read from the cache: those with nothing to show, and the
/// local-only ones, whose kept details no reply renews.
fn missing_avatar_details(
    ids: &[String],
    favorites: &[String],
    details: &HashMap<String, Value>,
) -> Vec<String> {
    ids.iter()
        .filter(|id| !favorites.contains(id) || !has_displayable_detail(details.get(*id)))
        .cloned()
        .collect()
}

/// A message for an error, or the text of `fallback_key`.
pub(crate) fn error_title(message: &str, fallback_key: &str, cx: &gpui::App) -> String {
    error_text(message, fallback_key, cx)
}

impl FavoritesPage {
    /// The stored sort, selected group and share coachmark flag.
    pub(crate) fn load_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.restore_pending = false;
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(move |h| {
                    (
                        h.config_string(&resolve_config_key(kind.sort_config_key()), "date"),
                        h.config_string(&resolve_config_key(kind.group_config_key()), ""),
                        h.config_bool(&resolve_config_key(COACHMARK_CONFIG_KEY), false),
                    )
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                let Some((sort, group, seen)) = stored else {
                    page.restore_pending = false;
                    return;
                };
                page.sort = normalize_sort_value(page.kind, &sort);
                let target = serde_json::from_str::<Value>(&group).ok().and_then(|v| {
                    let key = v.get("key")?.as_str()?.to_string();
                    let source = Source::parse(v.get("source")?.as_str()?)?;
                    (!key.is_empty()).then_some((source, key))
                });
                match target {
                    Some(target) if page.restore_pending => page.restore = Some(target),
                    _ => page.restore_pending = false,
                }
                page.coachmark_open = page.kind == Kind::World && !seen;
                page.rebuild(cx);
            });
        })
        .detach();
    }

    /// Stores the sort (`usePersistedPreference`).
    pub(crate) fn persist_sort(&mut self, cx: &mut Context<Self>) {
        let value = self.sort.key().to_string();
        let key = self.kind.sort_config_key();
        self.session
            .update(cx, |s, cx| s.set_config(vec![(key, value)], cx));
        self.saved_seen.mark();
    }

    /// Stores the selected group once the stored one is dealt with.
    pub(crate) fn persist_group(&mut self, cx: &mut Context<Self>) {
        if self.restore_pending || self.group_key.is_empty() {
            return;
        }
        let value = json!({ "key": self.group_key, "source": self.source.key() }).to_string();
        let key = self.kind.group_config_key();
        self.session
            .update(cx, |s, cx| s.set_config(vec![(key, value)], cx));
        self.saved_seen.mark();
    }

    /// Marks the share coachmark as seen.
    pub(crate) fn dismiss_coachmark(&mut self, cx: &mut Context<Self>) {
        self.coachmark_open = false;
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(COACHMARK_CONFIG_KEY, "true".to_string())], cx)
        });
        self.saved_seen.mark();
        cx.notify();
    }

    /// Reads everything the page shows.
    pub(crate) fn load_all(&mut self, cx: &mut Context<Self>) {
        self.load_remote(cx);
        self.load_local(cx);
        self.load_custom_order(cx);
        if self.kind == Kind::Avatar {
            self.load_history(cx);
        }
    }

    /// Reads the remote favourites from the runtime's baseline (no request
    /// to VRChat).
    pub(crate) fn load_remote(&mut self, cx: &mut Context<Self>) {
        // The session's copy has the `favoritesChanged` patches the runtime's
        // cached baseline lacks (a removed favourite stays there until the
        // next baseline).
        if let Some(snapshot) = self.session.read(cx).favorites_snapshot() {
            self.apply_remote(&snapshot, cx);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(|h| {
                    serde_json::to_value(h.backend_runtime_combined_snapshot())
                        .ok()?
                        .pointer("/authenticatedRuntimePhase/favoritesBaseline/snapshot")
                        .cloned()
                })
                .await
                .flatten()
                .filter(Value::is_object);
            let _ = this.update(cx, |page, cx| match snapshot {
                Some(snapshot) => page.apply_remote(&snapshot, cx),
                // Signed in but the baseline is not loaded yet: stay
                // loading; `favorites_revision` reloads the page when it
                // arrives.
                None if page.session.read(cx).favorites_revision == 0 => {
                    page.status = LoadStatus::Running;
                    cx.notify();
                }
                None => {
                    page.status = LoadStatus::Error(
                        t(
                            "view.favorite.label.the_favorites_baseline_did_not_finish_loading",
                            cx,
                        )
                        .to_string(),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Takes a baseline snapshot as the remote favourites.
    pub(crate) fn apply_remote(&mut self, snapshot: &Value, cx: &mut Context<Self>) {
        self.data.apply_snapshot(self.kind, snapshot);
        self.status = LoadStatus::Ready;
        self.rebuild(cx);
        self.request_details(cx);
        self.fetch_unknown_users(cx);
    }

    /// `userProfileRepository.getUserProfile` for the favourite users who
    /// are neither friends nor known yet ([`Profiles`]).
    pub(crate) fn fetch_unknown_users(&mut self, cx: &mut Context<Self>) {
        if self.kind != Kind::Friend {
            return;
        }
        let (session, backend, me, friends) = {
            let s = self.session.read(cx);
            // An empty roster would ask for everyone.
            if !s.roster.loaded || s.user_id.is_empty() {
                return;
            }
            (
                self.session.clone(),
                s.backend.clone(),
                s.user_id.to_string(),
                s.roster
                    .friends
                    .keys()
                    .cloned()
                    .collect::<HashSet<String>>(),
            )
        };
        let Some(backend) = backend else {
            return;
        };
        let ids: Vec<String> = collections::friend_fact_ids(
            self.kind,
            &self.data.grouped_friend_ids,
            &self.data.local_members,
        )
        .into_iter()
        .filter(|id| {
            *id != me && !friends.contains(id) && !self.data.fetched_users.contains_key(id)
        })
        .collect();
        if ids.is_empty() {
            return;
        }
        let profiles = cx.default_global::<Profiles>();
        profiles.switch_to(&me);
        profiles.enqueue(ids, Instant::now());
        let start = !profiles.reading && !profiles.queue.is_empty();
        profiles.reading |= start;
        let generation = profiles.generation;
        if start {
            read_profiles(session, backend, generation, cx);
        }
        self.take_profiles(cx);
    }

    /// Copies the profiles read so far into the page.
    pub(crate) fn take_profiles(&mut self, cx: &mut Context<Self>) {
        if self.kind != Kind::Friend {
            return;
        }
        let Some(profiles) = cx.try_global::<Profiles>() else {
            return;
        };
        if profiles.owner != self.session.read(cx).user_id.as_ref() {
            return;
        }
        let new: Vec<(String, Value)> = profiles
            .known
            .iter()
            .filter(|(id, _)| !self.data.fetched_users.contains_key(*id))
            .map(|(id, profile)| (id.clone(), profile.clone()))
            .collect();
        if !new.is_empty() {
            self.data.fetched_users.extend(new);
            self.rebuild(cx);
        }
    }

    /// Reads the local groups and their members (`loadLocalWorldFavoritesSnapshot`
    /// for any kind): newest first.
    pub(crate) fn load_local(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let loaded = backend
                .call(move |h| {
                    let snapshot = h
                        .local_data()
                        .favorite_snapshot(kind.entity_kind())
                        .map_err(|e| e.to_string())?;
                    let mut members: HashMap<String, Vec<String>> = snapshot
                        .groups
                        .iter()
                        .map(|g| (g.id.to_string(), Vec::new()))
                        .collect();
                    for row in &snapshot.favorites {
                        let id = row_entity_id(kind, row);
                        if let Some(ids) = members.get_mut(&row.group_id.to_string()) {
                            if !id.is_empty() && !ids.contains(&id) {
                                ids.insert(0, id);
                            }
                        }
                    }
                    let groups: Vec<(i64, String)> = snapshot
                        .groups
                        .iter()
                        .map(|g| (g.id, g.name.clone()))
                        .collect();
                    Ok::<_, String>((groups, members))
                })
                .await;
            let _ = this.update(cx, |page, cx| match loaded {
                Some(Ok((groups, members))) => {
                    page.data.local_groups = groups;
                    page.data.local_members = members;
                    page.rebuild(cx);
                    page.request_details(cx);
                    page.fetch_unknown_users(cx);
                }
                Some(Err(message)) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_refresh_favorites",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
                None => {}
            });
        })
        .detach();
    }

    /// `useLocalFavoriteCustomOrder`'s read.
    pub(crate) fn load_custom_order(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .favorite_custom_order(kind.entity_kind())
                        .map(|rows| {
                            rows.iter()
                                .map(|row| (row.group_id, row_entity_id(kind, row)))
                                .collect::<Vec<_>>()
                        })
                })
                .await;
            let _ = this.update(cx, |page, cx| match rows {
                Some(Ok(rows)) => {
                    page.data.custom_order = bulk::custom_order_by_group(&rows);
                    page.rebuild(cx);
                }
                Some(Err(error)) => {
                    tracing::warn!("Failed to load local favorite order: {error}");
                }
                None => {}
            });
        })
        .detach();
    }

    /// `avatarLocalRepository.getAvatarHistory`.
    pub(crate) fn load_history(&mut self, cx: &mut Context<Self>) {
        let (backend, user_id) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let Some(backend) = backend else {
            return;
        };
        if user_id.is_empty() || self.history_loading {
            return;
        }
        self.history_loading = true;
        self.history_request += 1;
        let request = self.history_request;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .avatar_history_list(user_id, 500)
                        .map_err(|e| e.to_string())
                        .and_then(|rows| serde_json::to_value(rows).map_err(|e| e.to_string()))
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                // The user changed or the history was cleared meanwhile.
                if page.history_request != request {
                    return;
                }
                page.history_loading = false;
                match rows {
                    Some(Ok(Value::Array(rows))) => {
                        page.data.avatar_history = rows;
                        page.rebuild(cx);
                    }
                    Some(Err(message)) => {
                        let title = error_title(
                            &message,
                            "view.favorites.toast.failed_to_refresh_avatar_history",
                            cx,
                        );
                        toast(ToastKind::Error, title, cx);
                        cx.notify();
                    }
                    _ => cx.notify(),
                }
            });
        })
        .detach();
    }

    /// `useFavoriteRemoteDetails` (worlds and avatars): hydrates the details
    /// of every remote favourite (and local world), then the cached avatars
    /// it could not.
    pub(crate) fn request_details(&mut self, cx: &mut Context<Self>) {
        self.fetch_details(false, cx);
    }

    /// The details read again while the shown ones stay as they are.
    pub(crate) fn refresh_details(&mut self, cx: &mut Context<Self>) {
        self.fetch_details(true, cx);
    }

    fn fetch_details(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.kind == Kind::Friend || self.status != LoadStatus::Ready {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        let favorites = if kind == Kind::World {
            self.data.favorite_world_ids.clone()
        } else {
            self.data.favorite_avatar_ids.clone()
        };
        let mut requested = favorites.clone();
        if kind == Kind::World {
            let mut group_keys: Vec<&String> = self.data.local_members.keys().collect();
            group_keys.sort();
            for key in group_keys {
                requested.extend(self.data.local_members[key].iter().cloned());
            }
        }
        let normalize = |ids: Vec<String>| {
            let mut out: Vec<String> = Vec::new();
            for id in ids {
                let id = id.trim().to_string();
                if !id.is_empty() && !out.contains(&id) {
                    out.push(id);
                }
            }
            out
        };
        let requested = normalize(requested);
        // Local avatars still resolve from the cache with no VRChat favorite.
        if requested.is_empty()
            && collections::avatar_detail_ids(
                kind,
                &self.data.favorite_avatar_ids,
                &self.data.local_members,
            )
            .is_empty()
        {
            // Drops the reply of a read still running.
            self.details_seq += 1;
            self.avatar_read = None;
            self.data.details_status = DetailsStatus::Ready;
            self.rebuild(cx);
            return;
        }
        let favorite_ids = normalize(favorites);
        // Removing or moving avatar favorites needs no new read: the details
        // held still cover them. A refresh (`quiet`) always reads.
        let held = self
            .avatar_read
            .as_ref()
            .filter(|read| !quiet && read.covers(&favorite_ids));
        // The running read's reply brings them.
        if held.is_some_and(|read| read.running) {
            return;
        }
        let covered = held.is_some();
        self.details_seq += 1;
        let seq = self.details_seq;
        if kind == Kind::Avatar && !covered {
            self.avatar_read = Some(AvatarRead {
                ids: favorite_ids.iter().cloned().collect(),
                running: !requested.is_empty(),
            });
        }
        let avatar_tags = collections::avatar_tags(kind, &self.data.remote);
        let group_tags = collections::world_group_tags(kind, &self.data.remote, &self.group_key);
        if !covered && !(quiet && self.data.details_status == DetailsStatus::Ready) {
            self.data.details_status = DetailsStatus::Running;
            self.rebuild(cx);
        }
        let nothing_remote = covered || requested.is_empty();
        // An avatar refreshed while this read runs is newer than its reply.
        let refreshed_before = latest_refreshed_avatar(cx);
        cx.spawn(async move |this, cx| {
            let input = json!({
                "kind": kind.key(),
                "favoriteIds": favorite_ids,
                "requestedIds": requested,
                "avatarTags": if kind == Kind::Avatar { avatar_tags } else { Vec::new() },
                "groupTags": if kind == Kind::World { group_tags } else { Vec::new() },
            });
            let hydrated = if nothing_remote {
                None
            } else {
                backend
                    .call_async(move |h| async move {
                        let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                        let output = h
                            .hydrate_favorite_details(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        serde_json::to_value(output).map_err(|e| e.to_string())
                    })
                    .await
            };
            let loaded = this
                .update(cx, |page, cx| {
                    if page.details_seq != seq {
                        return false;
                    }
                    if kind == Kind::Avatar && !nothing_remote {
                        if !matches!(hydrated, Some(Ok(_))) {
                            // Failed: the next change reads again.
                            page.avatar_read = None;
                        } else if let Some(read) = &mut page.avatar_read {
                            read.running = false;
                        }
                    }
                    match &hydrated {
                        Some(Ok(output)) => {
                            page.apply_details(output);
                            page.take_refreshed_avatars(refreshed_before, cx);
                        }
                        _ => {
                            page.data.details_status = DetailsStatus::Ready;
                            if let Some(Err(message)) = &hydrated {
                                tracing::warn!("Favorite details failed: {message}");
                            }
                        }
                    }
                    page.rebuild(cx);
                    true
                })
                .unwrap_or(false);
            if !loaded || kind != Kind::Avatar {
                return;
            }
            // Avatars VRChat could not show come from the cache.
            let missing = this
                .update(cx, |page, _| {
                    // As they are now: the local groups may have loaded since.
                    let local_avatar_ids = collections::avatar_detail_ids(
                        kind,
                        &page.data.favorite_avatar_ids,
                        &page.data.local_members,
                    );
                    missing_avatar_details(
                        &local_avatar_ids,
                        &page.data.favorite_avatar_ids,
                        &page.data.details,
                    )
                })
                .unwrap_or_default();
            if missing.is_empty() {
                let _ = this.update(cx, |page, cx| {
                    if page.details_seq == seq && !page.data.avatar_fallbacks.is_empty() {
                        page.data.avatar_fallbacks.clear();
                        page.rebuild(cx);
                    }
                });
                return;
            }
            let cached = backend
                .call_async(move |h| async move {
                    h.local_data()
                        .avatar_resolve_summaries(missing)
                        .await
                        .into_iter()
                        .map(|(id, value)| (id, value.into_value()))
                        .collect::<HashMap<String, Value>>()
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.details_seq != seq {
                    return;
                }
                if let Some(cached) = cached {
                    page.data.avatar_fallbacks = cached
                        .into_iter()
                        .filter(|(_, v)| has_displayable_detail(Some(v)))
                        .collect();
                    page.take_refreshed_avatars(refreshed_before, cx);
                    page.rebuild(cx);
                }
            });
        })
        .detach();
    }

    /// Takes over the avatars refreshed after number `since`.
    pub(super) fn take_refreshed_avatars(&mut self, since: u64, cx: &App) -> bool {
        if self.kind != Kind::Avatar {
            return false;
        }
        let Some(refreshed) = cx.try_global::<RefreshedAvatars>() else {
            return false;
        };
        let mut changed = false;
        for (id, (number, avatar)) in &refreshed.by_id {
            if *number > since {
                changed |= take_refreshed_avatar(&mut self.data, id, avatar);
            }
        }
        changed
    }

    /// Takes a hydrate output (`mapDetailsById`, `mapAvailabilityById`).
    fn apply_details(&mut self, output: &Value) {
        if let Some(by_id) = output.get("detailsById").and_then(Value::as_object) {
            // A VRChat favorite avatar that no longer comes back is deleted
            // or hidden: its old details go.
            if self.kind == Kind::Avatar {
                drop_gone_details(
                    &mut self.data.details,
                    &self.data.favorite_avatar_ids,
                    by_id,
                );
            }
        }
        if let Some(by_id) = output.get("detailsById").and_then(Value::as_object) {
            for (key, detail) in by_id {
                if !detail.is_object() {
                    continue;
                }
                let id = detail
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .unwrap_or(key)
                    .to_string();
                self.data.details.insert(id, detail.clone());
            }
        }
        if let Some(availability) = output.get("availabilityById").and_then(Value::as_object) {
            for (id, value) in availability {
                if let Some(value) = value.as_str() {
                    self.data.availability.insert(id.clone(), value.to_string());
                }
            }
        }
        self.data.details_status = DetailsStatus::Ready;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(name: &str) -> Value {
        json!({ "name": name, "thumbnailImageUrl": "https://x/y" })
    }

    #[test]
    fn removed_avatar_favorites_need_no_new_read() {
        let read = AvatarRead {
            ids: HashSet::from(["avtr_a".to_string(), "avtr_b".to_string()]),
            running: false,
        };
        assert!(read.covers(&["avtr_b".to_string()]));
        assert!(read.covers(&[]));
        assert!(!read.covers(&["avtr_c".to_string()]));
    }

    #[test]
    fn a_refreshed_avatar_replaces_every_copy_held_of_it() {
        let old = json!({ "id": "avtr_a", "name": "Old", "thumbnailImageUrl": "x", "kept": 1 });
        let new = json!({ "id": "avtr_a", "name": "New", "thumbnailImageUrl": "y" });
        let mut data = FavData::default();
        data.details.insert("avtr_a".into(), old.clone());
        data.avatar_fallbacks.insert("avtr_a".into(), old);
        assert!(take_refreshed_avatar(&mut data, "avtr_a", &new));
        for copy in [&data.details["avtr_a"], &data.avatar_fallbacks["avtr_a"]] {
            assert_eq!((&copy["name"], &copy["kept"]), (&json!("New"), &json!(1)));
        }

        // Not a favorite: nothing is kept.
        assert!(!take_refreshed_avatar(&mut data, "avtr_b", &detail("B")));
        data.favorite_avatar_ids.push("avtr_b".into());
        assert!(take_refreshed_avatar(&mut data, "avtr_b", &detail("B")));
        assert_eq!(data.avatar_fallbacks["avtr_b"]["name"], "B");
    }

    #[test]
    fn a_429_drops_the_queued_profiles_and_pauses() {
        let now = Instant::now();
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let mut profiles = Profiles::default();
        profiles.switch_to("usr_me");
        profiles.enqueue(ids(&["usr_a", "usr_b", "usr_a"]), now);
        assert_eq!(profiles.queue, ["usr_a", "usr_b"]);
        let read = profile_read(Some((200, r#"{"displayName":"A"}"#)));
        assert!(profiles.settle(read, now));
        assert!(!profiles.settle(profile_read(Some((429, "{}"))), now));
        assert!(profiles.queue.is_empty());
        assert!(profiles.failed.is_empty());
        profiles.enqueue(ids(&["usr_a", "usr_b"]), now);
        assert!(profiles.queue.is_empty(), "paused");
        profiles.enqueue(ids(&["usr_a", "usr_b"]), now + PROFILE_COOL_DOWN);
        assert_eq!(profiles.queue, ["usr_b"], "usr_a is known");
        assert!(profiles.settle(profile_read(Some((404, "{}"))), now));
        profiles.enqueue(ids(&["usr_b"]), now + PROFILE_COOL_DOWN);
        assert!(profiles.queue.is_empty(), "failed");
        let generation = profiles.generation;
        profiles.switch_to("usr_other");
        assert!(profiles.known.is_empty() && profiles.generation > generation);
    }

    #[test]
    fn a_moved_avatar_is_read_from_the_cache() {
        let ids = vec!["avtr_remote".to_string(), "avtr_moved".to_string()];
        let favorites = vec!["avtr_remote".to_string()];
        let details = HashMap::from([
            ("avtr_remote".to_string(), detail("a")),
            ("avtr_moved".to_string(), detail("b")),
        ]);
        assert_eq!(
            missing_avatar_details(&ids, &favorites, &details),
            ["avtr_moved"]
        );
    }

    #[test]
    fn only_favorites_missing_from_the_reply_lose_their_details() {
        let mut details = HashMap::from([
            ("avtr_kept".to_string(), detail("a")),
            ("avtr_gone".to_string(), detail("b")),
            ("avtr_local".to_string(), detail("c")),
        ]);
        let favorites = vec!["avtr_kept".to_string(), "avtr_gone".to_string()];
        let reply = serde_json::Map::from_iter([("avtr_kept".to_string(), detail("a"))]);
        drop_gone_details(&mut details, &favorites, &reply);
        assert!(details.contains_key("avtr_kept"));
        assert!(details.contains_key("avtr_local"));
        assert!(!details.contains_key("avtr_gone"));
    }
}
