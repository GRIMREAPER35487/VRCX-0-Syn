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
//! The own-profile editor (details, languages, media, decorations and
//! background tabs) is [`profile_edit`]. The VRChat note and local memo
//! dialog is [`note_memo`]; the presence panel's instance owner and users
//! are [`location_panel`]; another user's current avatar is
//! [`current_avatar`]; the credits, friend status, tab counts and
//! friendship history are [`supplemental`].
//!
//! The instance history tab is [`instance_history_tab`]; recent actions
//! (`recordRecentAction`) are `crate::entity::recent_action`.
//!
//! It opens on the app's dialog stack ([`super::host`]), under the app's
//! alert dialogs and over the page.

mod actions;
mod activity_tab;
mod avatars_tab;
mod current_avatar;
mod favorite_worlds_tab;
mod feed_tab;
pub(crate) mod group_invite;
pub(crate) mod group_moderation;
mod groups_tab;
mod header;
mod info_tab;
mod instance_history_tab;
mod location_panel;
mod mutual_tab;
pub(crate) mod note_memo;
mod parts;
pub(crate) mod profile_edit;
pub(crate) mod report;
mod supplemental;
pub(crate) mod vrchat_account;
mod worlds_tab;

pub(super) use crate::entity::json::s;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use serde_json::{json, Value};
use vrcx_0_contracts::browse_history::BrowseHistoryEntityKind;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_scaffold, entity_dialog_tab_content, EntityDialogTabs,
    EntityDialogTwoColumnLayout, EntityRawJson,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

pub(crate) use avatars_tab::provider_search;

use crate::entity::hover_card::AppSession;
use crate::revisions::{Seen, Topic};
use crate::roster::{Friend, Kind, Place, Presence};
use crate::session::Session;

/// `OWNER_USER_ID`.
pub(super) const OWNER_USER_ID: &str = "usr_63f57413-1470-4703-b655-50b7c0845414";

/// The user dialog's id on the dialog stack. A newer `openUserDialog`
/// replaces the open one (the web keeps a breadcrumb trail; see the
/// report).
const DIALOG_ID: &str = "user-dialog";

/// `openUserDialog({ userId, title })`.
pub fn open((user_id, title): (String, String), window: &mut Window, cx: &mut App) {
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    // `openEntityDialog`: the same user again is not reopened; a dialog that
    // covers theirs gives way to it.
    if super::host::is_open(DIALOG_ID, cx)
        && cx
            .try_global::<ActiveUser>()
            .is_some_and(|active| active.0 == user_id)
    {
        if !super::host::raise(DIALOG_ID, window, cx) {
            let text = t("dialog.user.toast.already_viewing_user", cx);
            crate::entity::actions::toast(vrcx_0_native_kit::panels::ToastKind::Info, text, cx);
        }
        return;
    }
    let active = user_id.clone();
    let history_title = if title.trim() == user_id {
        ""
    } else {
        title.as_str()
    };
    crate::browse_history::record(
        &session,
        BrowseHistoryEntityKind::User,
        &user_id,
        history_title,
        "",
        true,
        cx,
    );
    let view = cx.new(|cx| UserDialog::new(user_id, title, session, cx));
    let id = active.clone();
    let mut spec = super::host::DialogSpec::panel(
        super::host::entity_dialog_width,
        super::host::entity_dialog_height,
    );
    spec.on_close = Some(Box::new(move |_, cx| {
        // A replaced dialog's close must not clear the newer one's id.
        if cx.try_global::<ActiveUser>().is_some_and(|a| a.0 == id) {
            cx.set_global(ActiveUser(String::new()));
        }
    }));
    super::host::open(DIALOG_ID, view, spec, window, cx);
    cx.set_global(ActiveUser(active));
}

/// How long group changes settle before the dialog reads them again.
const GROUPS_SETTLE: Duration = Duration::from_secs(1);

/// The id of the user the open user dialog shows.
struct ActiveUser(String);

impl gpui::Global for ActiveUser {}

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
    /// The tab views that keep their data while the dialog is open.
    pub(super) tab_views: activity_tab::TabViews,
    /// `getFriendStatus`: `isFriend`, `incomingRequest`, `outgoingRequest`
    /// of a non-friend, merged into the profile.
    friend_status: Option<Value>,
    /// `useEconomyBalance`: the signed-in user's VRC credits, and the last
    /// `realtimeEconomyBalance` balance applied to it.
    pub(super) credits: Option<f64>,
    credits_event: Option<i64>,
    /// `remoteTabCounts` (`appUserDialogTabCountsGet`).
    pub(super) tab_counts: TabCounts,
    /// The friend log's relationship events for this user, newest first
    /// (`relationshipHistory`), and the date of the latest `Friend` one.
    pub(super) relationship: Vec<Relationship>,
    friended_log: String,
    /// The presence instance's owner (`resolveOwnerId`) and, when it is a
    /// user the roster and profile do not know, their profile.
    pub(super) owner_id: String,
    pub(super) owner_user: Option<Value>,
    /// The friends in the presence instance, from the last frame.
    here: RefCell<Option<(location_panel::HereKey, Rc<location_panel::Here>)>>,
    /// The profile's current avatar was already looked up.
    avatar_hydrated: bool,
    /// The signed-in user's record as last seen, on your own dialog.
    current_seen: Value,
    /// Game log deletes and imports, for the play stats.
    game_log_seen: Seen,
    /// What other screens change while the dialog is open.
    notes_seen: Seen,
    moderation_seen: Seen,
    log_seen: Seen,
    groups_seen: Seen,
    worlds_seen: Seen,
    avatars_seen: Seen,
    /// Whether the roster last listed this user as a friend; `None` until
    /// the roster has loaded.
    friend_seen: Option<bool>,
    /// The newest reload of each, so older replies are dropped.
    pub(super) status_request: u64,
    pub(super) groups_request: u64,
    notes_request: u64,
    moderation_request: u64,
    _session: Subscription,
}

/// `UserDialogTabCounts`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TabCounts {
    pub mutual: Option<u32>,
    pub groups: Option<u32>,
    pub worlds: Option<u32>,
    pub favorite_worlds: Option<u32>,
    pub avatars: Option<u32>,
}

impl TabCounts {
    /// These counts, with `before`'s where a count failed.
    fn or(self, before: Self) -> Self {
        Self {
            mutual: self.mutual.or(before.mutual),
            groups: self.groups.or(before.groups),
            worlds: self.worlds.or(before.worlds),
            favorite_worlds: self.favorite_worlds.or(before.favorite_worlds),
            avatars: self.avatars.or(before.avatars),
        }
    }

    /// The count `formatUserDialogTabCount` shows for a tab.
    fn of(&self, tab: &str) -> Option<u32> {
        match tab {
            "mutual" => self.mutual,
            "groups" => self.groups,
            "worlds" => self.worlds,
            "favorite-worlds" => self.favorite_worlds,
            "avatars" => self.avatars,
            _ => None,
        }
    }
}

/// `UserDialogRelationshipEvent`: a `Friend` or `Unfriend` log row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Relationship {
    pub row_id: i64,
    pub unfriend: bool,
    pub created_at: String,
}

pub(super) fn b(v: Option<&Value>, k: &str) -> bool {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `PROFILE_ENDPOINT_FIELDS`: what `profile/{id}` owns over `users/{id}`.
pub(crate) const PROFILE_ENDPOINT_FIELDS: [&str; 25] = [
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

/// Copies onto `profile` the fields whose value differs between `before` and
/// `after`, and returns their keys. Nothing without all three records.
fn copy_changed(profile: &mut Value, before: &Value, after: &Value) -> Vec<String> {
    let (Some(profile), Some(before), Some(after)) = (
        profile.as_object_mut(),
        before.as_object(),
        after.as_object(),
    ) else {
        return Vec::new();
    };
    let mut changed = Vec::new();
    for (key, value) in after {
        if before.get(key) != Some(value) {
            profile.insert(key.clone(), value.clone());
            changed.push(key.clone());
        }
    }
    changed
}

/// `null`, `""` or `[]`: what shaping puts where a reply had nothing.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// Gives your own `profile` the fields of the signed-in user's record that it
/// lacks or holds only a blank default for.
fn fill_from_current(profile: &mut Value, current: &Value) {
    let (Some(profile), Some(current)) = (profile.as_object_mut(), current.as_object()) else {
        return;
    };
    for (key, value) in current {
        if profile
            .get(key)
            .is_none_or(|own| is_blank(own) && !is_blank(value))
        {
            profile.insert(key.clone(), value.clone());
        }
    }
}

/// What a change of the roster's friendship says, from the last one seen.
fn friendship_change(before: Option<bool>, now: bool) -> Option<bool> {
    before.filter(|before| *before != now).map(|_| now)
}

/// Whether a change moves all the tab counts: one to your own worlds or
/// avatars on your dialog. A group change moves only the group count
/// ([`UserDialog::reload_groups`]).
fn recount_tabs(me: bool, worlds: bool, avatars: bool) -> bool {
    me && (worlds || avatars)
}

/// The status and status message to show: the live friend's, else the
/// profile's (`overlayFriendPresence`).
fn overlay_status<'a>(
    friend: Option<(&'a str, &'a str)>,
    profile: Option<&'a Value>,
) -> (&'a str, &'a str) {
    match friend {
        Some((status, description)) if !status.is_empty() => (status, description),
        _ => (s(profile, "status"), s(profile, "statusDescription")),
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
        let sub = cx.observe(&session, |d, _, cx| {
            d.follow_current_user(cx);
            d.follow_friendship(cx);
            cx.notify();
        });
        let current_seen = session.read(cx).current_user.clone();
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
            friend_status: None,
            credits: None,
            credits_event: None,
            tab_counts: TabCounts::default(),
            relationship: Vec::new(),
            friended_log: String::new(),
            owner_id: String::new(),
            owner_user: None,
            here: RefCell::default(),
            avatar_hydrated: false,
            current_seen,
            game_log_seen: Seen::new(Topic::GameLog),
            notes_seen: Seen::new(Topic::Notes),
            moderation_seen: Seen::new(Topic::Moderation),
            log_seen: Seen::new(Topic::FriendLog),
            groups_seen: Seen::new(Topic::Groups),
            worlds_seen: Seen::new(Topic::Worlds),
            avatars_seen: Seen::new(Topic::Avatars),
            friend_seen: None,
            status_request: 0,
            groups_request: 0,
            notes_request: 0,
            moderation_request: 0,
            _session: sub,
        };
        this.follow_friendship(cx);
        // Only balances that arrive after the dialog opens apply to it.
        this.credits_event = this.balance_event(cx).map(|(_, balance)| balance);
        this.load(false, cx);
        this
    }

    pub(super) fn is_current_user(&self, cx: &App) -> bool {
        self.user_id == self.session.read(cx).user_id.as_ref()
    }

    /// `applyCurrentUserSnapshot`: your own dialog takes what changes on the
    /// signed-in user. Only the changed fields, since the loaded profile can
    /// hold fresher appearance fields.
    fn follow_current_user(&mut self, cx: &mut Context<Self>) {
        if !self.is_current_user(cx) {
            return;
        }
        let current = &self.session.read(cx).current_user;
        if *current == self.current_seen || s(Some(current), "id") != self.user_id {
            return;
        }
        let before = std::mem::replace(&mut self.current_seen, current.clone());
        let Some(profile) = self.profile.as_mut() else {
            return;
        };
        let changed = copy_changed(profile, &before, &self.current_seen);
        if changed.iter().any(|k| k == "currentAvatar") {
            // The names read for the avatar worn before.
            if let Some(map) = profile.as_object_mut() {
                for key in ["currentAvatarName", "avatarName"] {
                    if !changed.iter().any(|k| k == key) {
                        map.remove(key);
                    }
                }
            }
            self.avatar_hydrated = false;
            self.hydrate_current_avatar(self.generation, cx);
        }
    }

    /// The roster gained or lost this friend while the dialog is open.
    fn follow_friendship(&mut self, cx: &mut Context<Self>) {
        if self.is_current_user(cx) || !self.session.read(cx).roster.loaded {
            return;
        }
        let now = self.friend(cx).is_some_and(|f| f.is_friend);
        let change = friendship_change(self.friend_seen, now);
        self.friend_seen = Some(now);
        let Some(is_friend) = change else {
            return;
        };
        if let Some(profile) = self.profile.as_mut().and_then(Value::as_object_mut) {
            profile.insert("isFriend".into(), json!(is_friend));
            if is_friend {
                profile.insert("friendRequestStatus".into(), json!(""));
                profile.insert("incomingRequest".into(), json!(false));
                profile.insert("outgoingRequest".into(), json!(false));
            }
        }
        self.friend_status = None;
        self.sync_friend_menu(cx);
        self.reload_friendship(cx);
    }

    /// Points the Favorite submenu at the profile and its friendship.
    pub(super) fn sync_friend_menu(&self, cx: &mut Context<Self>) {
        let (menu, friend) = (self.favorite.clone(), self.is_friend(cx));
        actions::sync_favorite_menu(&menu, &self.user_id, self.profile.as_ref(), friend, cx);
    }

    /// The friend request state and the friendship history again.
    fn reload_friendship(&mut self, cx: &mut Context<Self>) {
        self.status_request += 1;
        self.load_friend_status(self.generation, cx);
        self.load_relationship(self.generation, cx);
    }

    /// The status and status message as they are now.
    pub(super) fn live_status<'a>(&'a self, cx: &'a App) -> (&'a str, &'a str) {
        overlay_status(
            self.friend(cx)
                .map(|f| (f.status.as_str(), f.status_description.as_str())),
            self.profile.as_ref(),
        )
    }

    /// The memo and VRChat note again, after one was edited elsewhere.
    fn reload_notes(&mut self, cx: &mut Context<Self>) {
        let (backend, owner) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let Some(backend) = backend else {
            return;
        };
        self.notes_request += 1;
        let request = self.notes_request;
        let id = self.user_id.clone();
        let other = id != owner;
        let is_friend = self.is_friend(cx);
        cx.spawn(async move |this, cx| {
            let memo_id = id.clone();
            let memo = backend
                .call(move |h| {
                    h.local_data()
                        .memo_get_user(memo_id)
                        .ok()
                        .map(|m| m.map(|m| m.memo).unwrap_or_default())
                })
                .await
                .flatten();
            // The note cache entry is dropped when a note is saved.
            let note = if other {
                backend
                    .call_async(move |h| async move {
                        h.get_user_via_cache(id, false, true, Some(is_friend))
                            .await
                            .ok()
                            .filter(|r| (200..300).contains(&r.status))
                            .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                            .filter(Value::is_object)
                            .map(|p| s(Some(&p), "note").to_string())
                    })
                    .await
                    .flatten()
            } else {
                None
            };
            let _ = this.update(cx, |d, cx| {
                if d.notes_request != request {
                    return;
                }
                if let Some(memo) = memo {
                    d.memo = memo;
                }
                if let (Some(note), Some(profile)) =
                    (note, d.profile.as_mut().and_then(Value::as_object_mut))
                {
                    profile.insert("note".into(), Value::String(note));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Local block and mute, the avatar override, and the interaction and
    /// chatbox moderations.
    fn load_moderation(&mut self, cx: &mut Context<Self>) {
        let (backend, owner, endpoint) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string(), s.endpoint.clone())
        };
        let uid = self.user_id.clone();
        let Some(backend) = backend else {
            return;
        };
        if uid == owner || owner.is_empty() {
            self.moderation = Moderation::default();
            return;
        }
        self.moderation_request += 1;
        let request = self.moderation_request;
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
                if d.moderation_request != request {
                    return;
                }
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
                .and_then(Result::ok);
            // A failed read keeps what is shown.
            let Some(rows) = rows else {
                return;
            };
            let has = |kind: &str| {
                rows.as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|r| s(Some(r), "targetUserId") == id && s(Some(r), "type") == kind)
                })
            };
            let (interact_off, mute_chat) = (has("interactOff"), has("muteChat"));
            let _ = this.update(cx, |d, cx| {
                if d.moderation_request != request {
                    return;
                }
                d.moderation.interact_off = interact_off;
                d.moderation.mute_chat = mute_chat;
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes what other screens changed since the dialog was last drawn.
    fn reload_changed(&mut self, cx: &mut Context<Self>) {
        let me = self.is_current_user(cx);
        if self.game_log_seen.changed() && self.profile.is_some() {
            self.load_stats(cx);
        }
        if self.notes_seen.changed() {
            self.reload_notes(cx);
        }
        if self.moderation_seen.changed() {
            self.load_moderation(cx);
        }
        if self.log_seen.changed() {
            self.reload_friendship(cx);
        }
        if self.groups_seen.changed() {
            self.reload_groups(cx);
        }
        let worlds = self.worlds_seen.changed();
        let avatars = self.avatars_seen.changed();
        if recount_tabs(me, worlds, avatars) {
            self.load_tab_counts(self.generation, true, cx);
        }
        if me && avatars {
            // The worn avatar's name and picture are read again.
            if let Some(profile) = self.profile.as_mut().and_then(Value::as_object_mut) {
                for key in ["currentAvatarName", "avatarName"] {
                    profile.remove(key);
                }
                self.avatar_hydrated = false;
                self.hydrate_current_avatar(self.generation, cx);
            }
        }
        if worlds && !self.location_key.is_empty() {
            self.refresh_location(cx);
        }
    }

    /// `enrichEntityDialogHistory` once the profile has a name.
    fn enrich_history(&self, cx: &mut Context<Self>) {
        let p = self.profile.as_ref();
        let title = [s(p, "displayName"), s(p, "username")]
            .into_iter()
            .find(|v| !v.is_empty());
        let Some(title) = title.filter(|_| !s(p, "id").is_empty()) else {
            return;
        };
        crate::browse_history::record(
            &self.session,
            BrowseHistoryEntityKind::User,
            &self.user_id,
            title,
            s(p, "iconUrl"),
            false,
            cx,
        );
    }

    /// The represented group (`representedGroup`).
    fn load_represented(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (generation, id) = (self.generation, self.user_id.clone());
        cx.spawn(async move |this, cx| {
            let group = backend
                .call_async(move |h| async move {
                    h.vrchat_remote()
                        .user_represented_group(id)
                        .await
                        .ok()
                        .filter(|r| (200..300).contains(&r.status))
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten()
                .filter(Value::is_object);
            let _ = this.update(cx, |d, cx| {
                // A read that fails keeps the group shown.
                if d.generation == generation
                    && (group.is_some() || d.represented == Represented::Running)
                {
                    d.represented = Represented::Ready(group);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The represented group and the group count again, once for a burst of
    /// group changes.
    fn reload_groups(&mut self, cx: &mut Context<Self>) {
        self.groups_request += 1;
        let (request, generation) = (self.groups_request, self.generation);
        let owner = self.session.read(cx).user_id.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(GROUPS_SETTLE).await;
            let _ = this.update(cx, |d, cx| {
                // A newer change, a reload or an account change drops this one.
                if d.groups_request == request
                    && d.generation == generation
                    && d.session.read(cx).user_id == owner
                {
                    d.load_represented(cx);
                    d.load_group_count(cx);
                }
            });
        })
        .detach();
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
            ..Presence::OFFLINE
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
        self.friend_status = None;
        self.avatar_hydrated = false;
        cx.notify();
        let (backend, owner, current) = {
            let s = self.session.read(cx);
            (
                s.backend.clone(),
                s.user_id.to_string(),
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
                    Ok(mut profile) if profile.is_object() => {
                        if is_me {
                            // `currentUserSnapshot` fields the API's user lacks.
                            fill_from_current(&mut profile, &current);
                        }
                        if let Some(appearance) = &d.appearance {
                            merge_profile_endpoint_fields(&mut profile, appearance);
                        }
                        if let Some(status) = &d.friend_status {
                            supplemental::merge_friend_status(&mut profile, status);
                        }
                        d.profile = Some(profile);
                        d.sync_friend_menu(cx);
                        d.load = Load::Ready;
                        d.detail.clear();
                        d.load_stats(cx);
                        d.hydrate_current_avatar(generation, cx);
                        d.enrich_history(cx);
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
                let id = s(Some(&appearance), "id");
                if !id.is_empty() && id != d.user_id.trim() {
                    return;
                }
                if let Some(profile) = d.profile.as_mut() {
                    merge_profile_endpoint_fields(profile, &appearance);
                }
                d.appearance = Some(appearance);
                d.enrich_history(cx);
                cx.notify();
            });
        })
        .detach();

        // Friend status, relationship history, tab counts and credits.
        self.load_friend_status(generation, cx);
        self.load_relationship(generation, cx);
        self.load_tab_counts(generation, false, cx);
        self.load_credits(cx);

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

        self.load_represented(cx);

        self.load_moderation(cx);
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
        self.owner_id.clear();
        self.owner_user = None;
        let place = Place::parse(location);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if place.world_id.is_empty() {
            return;
        }
        let key = location.to_string();
        // `loadLocationOwner`: from the location now, from the instance
        // record below when the location names no owner.
        self.load_owner(key.clone(), &place, None, cx);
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
            let owner_place = place.clone();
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
                        if d.owner_id.is_empty() {
                            let record = d.instance.clone();
                            d.load_owner(key, &owner_place, record.as_ref(), cx);
                        }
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

    /// `UserDialogTabsSection`'s label: the tab's name with its count
    /// (`formatUserDialogTabCount`), dimmed at zero.
    fn tab_label(&self, value: &str, key: &str, cx: &App) -> AnyElement {
        let label = t(key, cx);
        let mutual = || {
            self.profile
                .as_ref()
                .and_then(|p| {
                    p.get("mutualFriendCount")
                        .or_else(|| p.get("$mutualFriendCount"))
                })
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        let count = match value {
            "mutual" => self.tab_counts.mutual.or_else(mutual),
            other => self.tab_counts.of(other),
        };
        let Some((text, zero)) = supplemental::tab_count_text(count) else {
            return label.into_any_element();
        };
        let muted = theme(cx).palette().get("muted-foreground");
        // `items-baseline`: GPUI doesn't align text baselines across line
        // boxes, so centre the two and drop the 11px count by the
        // baseline difference to the label (about 1px).
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(label)
            .child(
                div()
                    .mt(px(1.))
                    .text_size(px(11.))
                    .line_height(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(muted)
                    .when(zero, |el| el.opacity(0.5))
                    .child(text),
            )
            .into_any_element()
    }

    fn tab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.tab.as_ref() {
            "info" => info_tab::info_tab(self, &this, window, cx),
            "worlds" => worlds_tab::worlds_tab(self, window, cx),
            "favorite-worlds" => favorite_worlds_tab::favorite_worlds_tab(self, window, cx),
            "groups" => groups_tab::groups_tab(self, window, cx),
            "activity" => activity_tab::activity_tab(self, window, cx),
            "mutual" => mutual_tab::mutual_tab(self, window, cx),
            "feed" => feed_tab::feed_tab(self, &this, window, cx),
            "avatars" => avatars_tab::avatars_tab(self, window, cx),
            "instance-history" => instance_history_tab::history_tab(self, &this, window, cx),
            "json" => entity_dialog_tab_content("user-dialog-json", window, cx)
                .child(EntityRawJson::new(
                    "user-dialog-raw-json",
                    crate::entity::json::format_json_vars(
                        &self.profile.clone().unwrap_or(Value::Null),
                    ),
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
        self.sync_balance(cx);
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
            tabs = tabs.tab(value, self.tab_label(value, key, cx));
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
        self.reload_changed(cx);
        self.body(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendship_changes_need_a_seen_roster() {
        assert_eq!(friendship_change(None, true), None);
        assert_eq!(friendship_change(Some(true), true), None);
        assert_eq!(friendship_change(Some(true), false), Some(false));
        assert_eq!(friendship_change(Some(false), true), Some(true));
    }

    #[test]
    fn only_your_own_content_recounts_every_tab() {
        assert!(recount_tabs(true, true, false));
        assert!(recount_tabs(true, false, true));
        assert!(!recount_tabs(false, true, true));
        assert!(!recount_tabs(true, false, false));
    }

    #[test]
    fn a_failed_count_keeps_the_one_shown() {
        let before = TabCounts {
            groups: Some(3),
            worlds: Some(5),
            ..TabCounts::default()
        };
        let after = TabCounts {
            groups: Some(4),
            ..TabCounts::default()
        };
        assert_eq!(
            after.or(before),
            TabCounts {
                groups: Some(4),
                worlds: Some(5),
                ..TabCounts::default()
            }
        );
    }

    #[test]
    fn your_record_fills_missing_and_blank_fields() {
        let mut profile = json!({
            "fallbackAvatar": "",
            "currentAvatarTags": [],
            "bio": "mine",
            "note": "",
        });
        fill_from_current(
            &mut profile,
            &json!({
                "fallbackAvatar": "avtr_a",
                "currentAvatarTags": ["content_horror"],
                "bio": "old",
                "note": null,
                "homeLocation": "wrld_a",
            }),
        );
        assert_eq!(
            profile,
            json!({
                "fallbackAvatar": "avtr_a",
                "currentAvatarTags": ["content_horror"],
                "bio": "mine",
                "note": "",
                "homeLocation": "wrld_a",
            })
        );
    }

    #[test]
    fn the_live_status_wins_over_the_profile() {
        let profile = json!({ "status": "active", "statusDescription": "old" });
        assert_eq!(
            overlay_status(Some(("busy", "")), Some(&profile)),
            ("busy", "")
        );
        assert_eq!(
            overlay_status(Some(("", "")), Some(&profile)),
            ("active", "old")
        );
        assert_eq!(overlay_status(None, Some(&profile)), ("active", "old"));
    }

    #[test]
    fn only_changed_fields_are_copied_onto_the_profile() {
        let mut profile = json!({ "bio": "fresh", "status": "active", "currentAvatar": "a" });
        let before = json!({ "bio": "stale", "status": "active", "currentAvatar": "a" });
        let after = json!({ "bio": "stale", "status": "busy", "currentAvatar": "a" });
        assert_eq!(copy_changed(&mut profile, &before, &after), ["status"]);
        assert_eq!(profile["bio"], "fresh");
        assert_eq!(profile["status"], "busy");
        assert!(copy_changed(&mut profile, &Value::Null, &after).is_empty());
    }
}
