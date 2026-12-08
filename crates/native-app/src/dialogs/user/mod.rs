//! `openUserDialog`: the user dialog (`DialogHost` with
//! `UserDialogContent`, `UserDialogTabbedView`): the header rail
//! (`UserDialogHeaderSection`, [`header`]), the tab strip
//! (`UserDialogTabsSection`) and the Info tab (`UserDialogInfoTab`,
//! [`info_tab`]). The outward actions behind the header's menu live in
//! [`actions`].
//!
//! Ported beyond the header and Info tab: the Feed tab ([`feed_tab`]), the
//! group invite dialog ([`group_invite`]), group quick moderation
//! ([`group_moderation`]), report user ([`report`]), the self preference
//! toggles, edit social status and the fallback avatar entry.
//!
//! Not ported: the own-profile editor's languages, media, decorations and
//! background tabs (the details are `profile_edit`), the instance-history
//! page's user scope (`instance_history_tab` is its own list), and
//! `recordRecentAction`.
//!
//! It opens on the app's dialog stack ([`super::host`]), under the app's
//! alert dialogs and over the page.

mod actions;
mod activity_tab;
mod avatars_tab;
mod favorite_worlds_tab;
mod feed_tab;
mod group_invite;
mod group_moderation;
mod groups_tab;
mod header;
mod info_tab;
mod instance_history_tab;
mod mutual_tab;
mod parts;
mod profile_edit;
mod report;
mod vrchat_account;
mod worlds_tab;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, Pixels, SharedString, Size,
    Subscription, Window,
};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_scaffold, entity_dialog_tab_content, EntityDialogTabs,
    EntityDialogTwoColumnLayout, EntityRawJson,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::theme::theme;

use crate::entity::hover_card::AppSession;
use crate::roster::{Friend, Kind, Place, Presence};
use crate::session::Session;

/// `OWNER_USER_ID`.
pub(super) const OWNER_USER_ID: &str = "usr_63f57413-1470-4703-b655-50b7c0845414";

/// The user dialog's id on the dialog stack. A newer `openUserDialog`
/// replaces the open one (the web keeps a breadcrumb trail; see the
/// report).
const DIALOG_ID: &str = "user-dialog";

/// `w-[calc(100vw-2rem)] sm:w-[min(96vw,72rem)]`.
fn dialog_width(viewport: Size<Pixels>) -> f32 {
    let vw = f32::from(viewport.width);
    if vw >= 640. {
        (vw * 0.96).min(1152.)
    } else {
        vw - 32.
    }
}

/// `max-h-[90vh]`, as a fixed height.
fn dialog_height(viewport: Size<Pixels>) -> f32 {
    (f32::from(viewport.height) * 0.9).max(200.)
}

/// `openUserDialog({ userId, title })`.
pub fn open((user_id, title): (String, String), window: &mut Window, cx: &mut App) {
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let view = cx.new(|cx| UserDialog::new(user_id, title, session, cx));
    super::host::open(
        DIALOG_ID,
        view,
        super::host::DialogSpec::panel(dialog_width, dialog_height),
        window,
        cx,
    );
}

// ------------------------------------------------------------ State

/// `loadStatus`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load {
    Running,
    Ready,
    Error,
}

/// `representedGroupStatus` and the group.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Represented {
    Running,
    Ready(Option<Value>),
}

/// `moderationState`, `extendedModerationState`, `avatarOverrideState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Moderation {
    pub block: bool,
    pub mute: bool,
    pub interact_off: bool,
    pub mute_chat: bool,
    pub hide_avatar: bool,
    pub show_avatar: bool,
}

/// `UserDialogContent`'s state.
pub struct UserDialog {
    pub(super) session: Entity<Session>,
    pub(super) user_id: String,
    pub(super) title: String,
    pub(super) profile: Option<Value>,
    pub(super) load: Load,
    pub(super) detail: String,
    pub(super) memo: String,
    pub(super) moderation: Moderation,
    /// `userStats` (`GameLogUserStatsOutput`).
    pub(super) stats: Value,
    pub(super) represented: Represented,
    pub(super) tab: SharedString,
    /// `actionStatus`: `idle` or the running action.
    pub(super) action_status: String,
    /// The presence location whose instance and world were loaded.
    location_key: String,
    pub(super) instance: Option<Value>,
    pub(super) world: Option<Value>,
    /// The `profile/{id}` response (`getUserAppearanceProfile`); `users/{id}`
    /// no longer carries `bio`, `bioLinks` or `badges`.
    appearance: Option<Value>,
    /// `FavoriteActionSub`'s menu.
    pub(super) favorite: Entity<crate::entity::favorite_menu::FavoriteMenu>,
    generation: u64,
    /// Bumped each time the Feed tab opens, so it reloads (`active`).
    feed_epoch: u32,
    /// Bumped each time the hidden instance history tab opens, so it reloads.
    history_epoch: u32,
    /// The Activity and Mutual friends tab views, kept while the dialog is open.
    pub(super) tab_views: activity_tab::TabViews,
    _session: Subscription,
}

pub(super) fn s<'a>(v: Option<&'a Value>, k: &str) -> &'a str {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

pub(super) fn b(v: Option<&Value>, k: &str) -> bool {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `PROFILE_ENDPOINT_FIELDS`: what `profile/{id}` owns over `users/{id}`.
const PROFILE_ENDPOINT_FIELDS: [&str; 25] = [
    "ageVerificationStatus",
    "ageVerified",
    "backgroundGradientBottom",
    "backgroundGradientTop",
    "backgroundTemplateId",
    "backgroundTextureId",
    "backgroundType",
    "badges",
    "bannerColor",
    "bannerCustomUrl",
    "bannerType",
    "bannerUrl",
    "bio",
    "bioLinks",
    "hasVrcPlus",
    "iconFrame",
    "iconType",
    "iconUrl",
    "isEconomyCreator",
    "nameplateEffect",
    "profileEffect",
    "pronouns",
    "themeId",
    "themes",
    "userIcon",
];

/// `mergeUserDialogProfileAppearance`: copy the profile-endpoint fields the
/// appearance response has.
fn merge_profile_endpoint_fields(profile: &mut Value, appearance: &Value) {
    let (Some(p), Some(a)) = (profile.as_object_mut(), appearance.as_object()) else {
        return;
    };
    for field in PROFILE_ENDPOINT_FIELDS {
        if let Some(v) = a.get(field) {
            p.insert(field.to_string(), v.clone());
        }
    }
}

/// `isOfflineLikeValue`.
pub(super) fn offline_like(value: &str) -> bool {
    let v = value.trim().to_lowercase();
    v.is_empty() || v == "offline" || v == "private" || v == "traveling"
}

impl UserDialog {
    fn new(
        user_id: String,
        title: String,
        session: Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&session, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            user_id,
            title,
            profile: None,
            load: Load::Running,
            detail: String::new(),
            memo: String::new(),
            moderation: Moderation::default(),
            stats: Value::Null,
            represented: Represented::Running,
            tab: "info".into(),
            action_status: "idle".into(),
            location_key: String::new(),
            instance: None,
            world: None,
            appearance: None,
            favorite: actions::new_favorite_menu(cx),
            generation: 0,
            feed_epoch: 0,
            history_epoch: 0,
            tab_views: Default::default(),
            _session: sub,
        };
        this.load(false, cx);
        this
    }

    pub(super) fn is_current_user(&self, cx: &App) -> bool {
        self.user_id == self.session.read(cx).user_id.as_ref()
    }

    pub(super) fn friend<'a>(&self, cx: &'a App) -> Option<&'a Friend> {
        self.session.read(cx).roster.friends.get(&self.user_id)
    }

    /// `isFriend`: in the roster, or the profile says so.
    pub(super) fn is_friend(&self, cx: &App) -> bool {
        !self.is_current_user(cx)
            && (self.friend(cx).is_some_and(|f| f.is_friend)
                || b(self.profile.as_ref(), "isFriend"))
    }

    pub(super) fn busy(&self) -> bool {
        self.action_status != "idle"
    }

    /// `resolveFriendRequestState`: incoming, outgoing.
    pub(super) fn friend_request(&self) -> (bool, bool) {
        let p = self.profile.as_ref();
        let status = s(p, "friendRequestStatus").to_lowercase();
        (
            b(p, "incomingRequest") || status.contains("incoming"),
            b(p, "outgoingRequest") || status.contains("outgoing"),
        )
    }

    /// The display name, else the username, else `User`.
    pub(super) fn profile_title(&self) -> String {
        let p = self.profile.as_ref();
        [s(p, "displayName"), s(p, "username"), self.title.trim()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("User")
            .to_string()
    }

    /// The presence: the roster's, else one read from the profile.
    pub(super) fn presence(&self, cx: &App) -> Presence {
        if let Some(friend) = self.friend(cx) {
            return friend.presence.clone();
        }
        let p = self.profile.as_ref();
        if let Some(view) = p.and_then(|p| p.get("$presence")).filter(|v| v.is_object()) {
            return Presence::from_view(view);
        }
        let state = s(p, "state").to_lowercase();
        let location = s(p, "location");
        let kind = if state == "active" {
            Kind::Active
        } else if state == "online"
            || (!offline_like(location) && location.contains(':'))
            || self.is_current_user(cx)
        {
            Kind::Online
        } else {
            Kind::Offline
        };
        Presence {
            kind,
            location: (!location.is_empty()).then(|| Place::parse(location)),
            traveling_to: None,
            online_since_ms: None,
        }
    }

    /// `presenceLocation`, `''` when offline-like.
    pub(super) fn presence_location(&self, cx: &App) -> String {
        let s_ = self.session.read(cx);
        let location = if self.is_current_user(cx) && s_.game_running {
            s_.current_location.clone()
        } else if let Some(friend) = self.friend(cx) {
            match (&friend.presence.kind, &friend.presence.location) {
                (Kind::Online, Some(place)) => place.tag.clone(),
                _ => String::new(),
            }
        } else {
            s(self.profile.as_ref(), "location").to_string()
        };
        if offline_like(&location) {
            String::new()
        } else {
            location
        }
    }

    /// `refreshProfile`, also the first load.
    pub(super) fn load(&mut self, force: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.load = Load::Running;
        self.represented = Represented::Running;
        self.location_key.clear();
        self.appearance = None;
        cx.notify();
        let (backend, owner, endpoint, current) = {
            let s = self.session.read(cx);
            (
                s.backend.clone(),
                s.user_id.to_string(),
                s.endpoint.clone(),
                s.current_user.clone(),
            )
        };
        let Some(backend) = backend else {
            self.load = Load::Error;
            self.detail = "not signed in".into();
            return;
        };
        let uid = self.user_id.clone();
        let is_me = uid == owner;
        if is_me && current.is_object() && self.profile.is_none() {
            self.profile = Some(current.clone());
        }
        let is_friend = self.is_friend(cx);

        // Profile.
        let (bk, id) = (backend.clone(), uid.clone());
        cx.spawn(async move |this, cx| {
            let result = bk
                .call_async(move |h| async move {
                    h.get_user_via_cache(id, force || is_me, true, Some(is_friend))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| {
                            serde_json::from_str::<Value>(&r.data).map_err(|e| e.to_string())
                        })
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                match result {
                    Ok(profile) if profile.is_object() => {
                        let mut profile = profile;
                        if is_me {
                            // `currentUserSnapshot` fields the API's user lacks.
                            if let (Some(p), Some(c)) =
                                (profile.as_object_mut(), current.as_object())
                            {
                                for (k, v) in c {
                                    p.entry(k.clone()).or_insert_with(|| v.clone());
                                }
                            }
                        }
                        if let Some(appearance) = &d.appearance {
                            merge_profile_endpoint_fields(&mut profile, appearance);
                        }
                        d.profile = Some(profile);
                        let (menu, friend) = (d.favorite.clone(), d.is_friend(cx));
                        actions::sync_favorite_menu(
                            &menu,
                            &d.user_id,
                            d.profile.as_ref(),
                            friend,
                            cx,
                        );
                        d.load = Load::Ready;
                        d.detail.clear();
                        d.load_stats(cx);
                    }
                    Ok(_) => {
                        d.load = Load::Error;
                    }
                    Err(e) => {
                        d.load = Load::Error;
                        d.detail = e;
                    }
                }
                cx.notify();
            });
        })
        .detach();

        // Appearance profile (`getUserAppearanceProfile`).
        let (bk, id) = (backend.clone(), uid.clone());
        cx.spawn(async move |this, cx| {
            let appearance = bk
                .call_async(move |h| async move {
                    h.vrchat_remote()
                        .user_profile(id, is_me)
                        .await
                        .ok()
                        .filter(|r| (200..300).contains(&r.status))
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten()
                .filter(Value::is_object);
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                let Some(appearance) = appearance else {
                    return;
                };
                if s(Some(&appearance), "id") != d.user_id.trim()
                    && !s(Some(&appearance), "id").is_empty()
                {
                    return;
                }
                if let Some(profile) = d.profile.as_mut() {
                    merge_profile_endpoint_fields(profile, &appearance);
                }
                d.appearance = Some(appearance);
                cx.notify();
            });
        })
        .detach();

        // Memo.
        let (bk, id) = (backend.clone(), uid.clone());
        cx.spawn(async move |this, cx| {
            let memo = bk
                .call(move |h| h.local_data().memo_get_user(id).ok().flatten())
                .await
                .flatten()
                .map(|m| m.memo)
                .unwrap_or_default();
            let _ = this.update(cx, |d, cx| {
                d.memo = memo;
                cx.notify();
            });
        })
        .detach();

        // Represented group.
        let (bk, id) = (backend.clone(), uid.clone());
        cx.spawn(async move |this, cx| {
            let group = bk
                .call_async(move |h| async move {
                    h.vrchat_remote()
                        .user_represented_group(id)
                        .await
                        .ok()
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten()
                .filter(Value::is_object);
            let _ = this.update(cx, |d, cx| {
                if d.generation == generation {
                    d.represented = Represented::Ready(group);
                    cx.notify();
                }
            });
        })
        .detach();

        if is_me || owner.is_empty() {
            self.moderation = Moderation::default();
            return;
        }
        // Local block and mute, and the avatar override.
        let (bk, id, own) = (backend.clone(), uid.clone(), owner.clone());
        cx.spawn(async move |this, cx| {
            let (local, avatar) = bk
                .call(move |h| {
                    let local = h
                        .local_data()
                        .local_moderation_get(vrcx_0_core::OwnerId::new(own.clone()), id.clone())
                        .ok()
                        .flatten();
                    let avatar =
                        vrcx_0_host_desktop::local_player_moderations::get_vrchat_user_moderation(
                            &own, &id,
                        )
                        .unwrap_or(0);
                    (local, avatar)
                })
                .await
                .unwrap_or((None, 0));
            let _ = this.update(cx, |d, cx| {
                d.moderation.block = local.as_ref().is_some_and(|l| l.block);
                d.moderation.mute = local.as_ref().is_some_and(|l| l.mute);
                d.moderation.hide_avatar = avatar == 4;
                d.moderation.show_avatar = avatar == 5;
                cx.notify();
            });
        })
        .detach();
        // `refreshModerationSync`: interaction and chatbox.
        let (bk, id) = (backend, uid);
        cx.spawn(async move |this, cx| {
            let rows = bk
                .call_async(move |h| async move {
                    let input =
                        serde_json::from_value(json!({ "userId": owner, "endpoint": endpoint }))
                            .map_err(|e| e.to_string())?;
                    h.social()
                        .moderation_refresh(input)
                        .await
                        .map_err(|e| e.to_string())
                        .map(|out| serde_json::to_value(out.rows).unwrap_or(Value::Null))
                })
                .await
                .and_then(Result::ok)
                .unwrap_or(Value::Null);
            let has = |kind: &str| {
                rows.as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|r| s(Some(r), "targetUserId") == id && s(Some(r), "type") == kind)
                })
            };
            let (interact_off, mute_chat) = (has("interactOff"), has("muteChat"));
            let _ = this.update(cx, |d, cx| {
                d.moderation.interact_off = interact_off;
                d.moderation.mute_chat = mute_chat;
                cx.notify();
            });
        })
        .detach();
    }

    /// `gameLogRepository.getUserStats`, once the name is known.
    fn load_stats(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let query = json!({
            "kind": "userStats",
            "params": {
                "userId": self.user_id,
                "displayName": s(self.profile.as_ref(), "displayName"),
                "inCurrentWorld": false,
            }
        });
        cx.spawn(async move |this, cx| {
            let stats = backend
                .call(move |h| {
                    let query = serde_json::from_value(query).ok()?;
                    let out = h.local_data().game_log_query(query).ok()?;
                    serde_json::to_value(out).ok()?.get("value").cloned()
                })
                .await
                .flatten()
                .unwrap_or(Value::Null);
            let _ = this.update(cx, |d, cx| {
                d.stats = stats;
                cx.notify();
            });
        })
        .detach();
    }

    /// The presence instance's record (`useUserDialogLocationPanel`) and
    /// its world (`useWorldSummaries`), when the location changes.
    fn load_location(&mut self, location: &str, cx: &mut Context<Self>) {
        if self.location_key == location {
            return;
        }
        self.location_key = location.to_string();
        self.instance = None;
        self.world = None;
        let place = Place::parse(location);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if place.world_id.is_empty() {
            return;
        }
        let key = location.to_string();
        let (bk, world_id) = (backend.clone(), place.world_id.clone());
        cx.spawn(async move |this, cx| {
            let world = bk
                .call_async(move |h| async move {
                    let input = vrcx_0_runtime_host_desktop::local_data::WorldGetInput {
                        world_id,
                        force: false,
                        full: false,
                    };
                    h.local_data()
                        .world_get(input)
                        .await
                        .ok()
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.location_key == key {
                    d.world = world;
                    cx.notify();
                }
            });
        })
        .detach();
        if place.is_real_instance && !place.instance_id.is_empty() {
            let key = location.to_string();
            let (world_id, instance_id) = (place.world_id, place.instance_id);
            cx.spawn(async move |this, cx| {
                let instance = backend
                    .call_async(move |h| async move {
                        h.vrchat_remote()
                            .instance_get(world_id, instance_id)
                            .await
                            .ok()
                            .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                    })
                    .await
                    .flatten();
                let _ = this.update(cx, |d, cx| {
                    if d.location_key == key {
                        d.instance = instance;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// `onOpenFeed`: the Feed tab.
    pub(super) fn open_feed(&mut self, cx: &mut Context<Self>) {
        self.feed_epoch += 1;
        self.tab = "feed".into();
        cx.notify();
    }

    /// `openInstanceHistory`: the hidden instance history tab.
    pub(super) fn open_history(&mut self, cx: &mut Context<Self>) {
        self.history_epoch += 1;
        self.tab = "instance-history".into();
        cx.notify();
    }

    /// `refreshLocationPanel`.
    pub(super) fn refresh_location(&mut self, cx: &mut Context<Self>) {
        let key = std::mem::take(&mut self.location_key);
        self.load_location(&key, cx);
    }

    /// `buildUserDialogTabs`: value, label key.
    fn tabs(&self, cx: &App) -> Vec<(&'static str, &'static str)> {
        let me = self.is_current_user(cx);
        let opt_out = b(
            Some(&self.session.read(cx).current_user),
            "hasSharedConnectionsOptOut",
        );
        let mut tabs = vec![("info", "dialog.user.info.header")];
        if !me && !opt_out {
            tabs.push(("mutual", "dialog.user.mutual_friends.header"));
        }
        tabs.push(("groups", "dialog.user.groups.header"));
        tabs.push(("worlds", "dialog.user.worlds.header"));
        if !me {
            tabs.push(("favorite-worlds", "dialog.user.favorite_worlds.header"));
        }
        tabs.push(("avatars", "dialog.user.avatars.header"));
        if !me {
            tabs.push(("activity", "dialog.user.activity.header"));
        }
        tabs.push(("json", "dialog.user.json.header"));
        tabs
    }

    fn tab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.tab.as_ref() {
            "info" => info_tab::info_tab(self, &this, window, cx),
            "worlds" => worlds_tab::worlds_tab(self, window, cx),
            "favorite-worlds" => favorite_worlds_tab::favorite_worlds_tab(self, window, cx),
            "groups" => groups_tab::groups_tab(self, window, cx),
            "activity" => activity_tab::activity_tab(self, cx),
            "mutual" => mutual_tab::mutual_tab(self, window, cx),
            "feed" => feed_tab::feed_tab(self, &this, window, cx),
            "avatars" => avatars_tab::avatars_tab(self, window, cx),
            "instance-history" => instance_history_tab::history_tab(self, &this, window, cx),
            "json" => entity_dialog_tab_content("user-dialog-json")
                .child(EntityRawJson::new(
                    "user-dialog-raw-json",
                    self.profile.clone().unwrap_or(Value::Null),
                ))
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.profile.is_none() {
            // `UserDialogProfileSkeleton` / `UserDialogEmptyState`.
            let content = if self.load == Load::Running {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("user-dialog-loading", cx))
                    .child(t("dialog.user.loading.loading_user_profile", cx))
                    .into_any_element()
            } else {
                let detail = if self.detail.is_empty() {
                    "VRCX-0 could not resolve a user snapshot for this dialog.".to_string()
                } else {
                    self.detail.clone()
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("user-x", 24., p.get("muted-foreground")))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.user.error.user_profile_unavailable", cx)),
                    )
                    .child(detail)
                    .into_any_element()
            };
            return div()
                .flex()
                .flex_1()
                .min_h(px(240.))
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(p.get("muted-foreground"))
                .child(content)
                .into_any_element();
        }
        let location = self.presence_location(cx);
        self.load_location(&location, cx);
        let this = cx.entity();
        let rail = header::header(self, &this, window, cx);
        let mut tabs = EntityDialogTabs::new("user-dialog-tabs", self.tab.clone()).on_change({
            let this = this.clone();
            move |value, _, cx| {
                this.update(cx, |d, cx| {
                    d.tab = value.clone();
                    cx.notify();
                })
            }
        });
        for (value, key) in self.tabs(cx) {
            tabs = tabs.tab(value, t(key, cx));
        }
        let panel = self.tab_panel(window, cx);
        entity_dialog_scaffold()
            .gap(px(12.))
            .child(EntityDialogTwoColumnLayout::new(
                "user-dialog-layout",
                rail,
                tabs.child(panel),
            ))
            .into_any_element()
    }
}

impl Render for UserDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.body(window, cx)
    }
}
