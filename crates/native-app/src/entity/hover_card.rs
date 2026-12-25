//! `UserHoverCard`: a card about a user that opens after the pointer rests
//! on their name or avatar (`UserHoverCard`, `UserHoverCardContent`,
//! `useUserHoverCardData`, `userHoverCardModel`, `UserHoverCardMutuals`,
//! `UserRelationshipBadges`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_core::trust::compute_trust_level;
use vrcx_0_native_kit::components::{icon, skeleton_box};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{Align, HoverCard, Side};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme, Palette};

use super::actions::{self, WorldTarget};
use super::decorations::{profile_avatar_frame, profile_effect, profile_nameplate};
use super::location::Location;
use super::user::{image_url, status_dot, trust_color, user_status_dot, DotVariant, StatusDot};
use crate::entity::format::finite_json_number as number;
use crate::entity::json::s;
use crate::revisions::{Seen, Topic};
use crate::roster::{status_of, Friend, Kind, Place, Presence, Trust};
use crate::session::now_ms;
use crate::session::Session;

// ------------------------------------------------------------ Model

/// `UserHoverCardVariant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    InInstance,
    Private,
    Active,
    Offline,
    ProfileOnly,
}

/// `normalizeInstanceCounts`: users, capacity, full.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Population {
    pub users: f64,
    pub capacity: f64,
    pub full: bool,
}

/// `normalizeInstanceCounts`.
pub fn instance_counts(json: &Value) -> Option<Population> {
    let users = ["userCount", "occupants", "n_users"]
        .iter()
        .find_map(|k| number(json.get(*k)).filter(|n| *n >= 0.))?;
    Some(Population {
        users,
        capacity: ["capacity", "recommendedCapacity"]
            .iter()
            .find_map(|k| number(json.get(*k)))
            .unwrap_or(0.),
        full: json.get("hasCapacityForYou") == Some(&Value::Bool(false)),
    })
}

/// `presenceStatusKey` + `userStatusLabelKey`.
fn status_label_key(presence: &Presence, status: &str) -> &'static str {
    let status = status_of(status);
    if matches!(presence.kind, Kind::Offline | Kind::PendingOffline) || status == "offline" {
        return "dialog.user.status.offline";
    }
    match status {
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        _ if presence.kind == Kind::Active => "dialog.user.status.active",
        _ => "dialog.user.status.online",
    }
}

/// `resolveTrust` for a profile from the API: its `tags` and
/// `developerType` (`computeTrustLevel`), or the roster's flags.
fn profile_trust(profile: &Value) -> Trust {
    if profile.get("$trustClass").is_some() {
        return crate::roster::trust_of(profile);
    }
    let tags: Vec<String> = profile
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let developer = profile
        .get("developerType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let info = compute_trust_level(&tags, developer);
    if info.is_moderator {
        return Trust::Vip;
    }
    if info.is_troll || info.is_probable_troll {
        return Trust::Troll;
    }
    match info.rank.class_name() {
        "x-tag-veteran" => Trust::Veteran,
        "x-tag-trusted" => Trust::Trusted,
        "x-tag-known" => Trust::Known,
        "x-tag-basic" => Trust::Basic,
        _ => Trust::Untrusted,
    }
}

/// `buildUserHoverCardModel`.
#[derive(Clone, Debug, PartialEq)]
pub struct CardModel {
    pub variant: Variant,
    pub display_name: String,
    pub icon_url: String,
    pub trust: Trust,
    pub status_key: &'static str,
    pub dot: Option<(Kind, String)>,
    pub status_description: String,
    pub note: String,
    pub icon_frame: String,
    pub profile_effect: String,
    pub nameplate: String,
    pub online_for_ms: f64,
    pub last_online_ago_ms: f64,
    pub location: String,
    pub world_id: String,
    pub instance_id: String,
    pub tag: String,
    pub is_real_instance: bool,
    pub is_traveling: bool,
}

/// The model from the roster's friend (`seed`), the fetched profile, and
/// where the game log saw them (`localLocation`).
pub fn card_model(
    seed: Option<&Friend>,
    profile: Option<&Value>,
    local_location: &str,
    now_ms: f64,
) -> CardModel {
    let presence = seed.map(|f| f.presence.clone());
    let has_presence = presence.is_some();
    let status = match s(profile, "status") {
        "" => seed.map(|f| f.status.clone()).unwrap_or_default(),
        status => status.to_string(),
    };
    let raw_location = if !local_location.is_empty() {
        local_location.to_string()
    } else {
        presence
            .as_ref()
            .map(|p| p.location_tag(false, false))
            .unwrap_or_default()
    };
    let is_traveling = raw_location == "traveling";
    let traveling_to = presence
        .as_ref()
        .map(|p| p.traveling_tag())
        .unwrap_or_default();
    let effective = if is_traveling {
        traveling_to
    } else {
        raw_location
    };
    let parsed = Place::parse(&effective);
    let section = presence.as_ref().map(|p| p.section());
    let variant = if !has_presence {
        Variant::ProfileOnly
    } else if section == Some(crate::roster::Section::Offline) {
        Variant::Offline
    } else if parsed.is_real_instance || (is_traveling && !parsed.world_id.is_empty()) {
        Variant::InInstance
    } else if parsed.is_private || effective == "private" {
        Variant::Private
    } else if section == Some(crate::roster::Section::Active) {
        Variant::Active
    } else {
        Variant::Private
    };
    let offline = section == Some(crate::roster::Section::Offline);
    let status_key = match &presence {
        Some(p) if !offline => status_label_key(p, &status),
        _ => "",
    };
    let pick = |key: &str, seed_value: Option<&str>| -> String {
        match s(profile, key) {
            "" => seed_value.unwrap_or("").trim().to_string(),
            v => v.to_string(),
        }
    };
    let display_name = {
        let name = pick("displayName", seed.map(|f| f.display_name.as_str()));
        if name.is_empty() {
            pick("username", seed.map(|f| f.username.as_str()))
        } else {
            name
        }
    };
    let trust = match (profile, seed) {
        (Some(profile), _) => profile_trust(profile),
        (None, Some(friend)) => friend.trust,
        _ => Trust::Untrusted,
    };
    let online_for_ms = match &presence {
        Some(p) if matches!(p.kind, Kind::Online | Kind::PendingOffline) => p
            .online_since_ms
            .filter(|since| *since <= now_ms)
            .map(|since| now_ms - since)
            .unwrap_or(0.),
        _ => 0.,
    };
    let last_online_ago_ms = if variant == Variant::Offline {
        let last = profile
            .and_then(|p| p.get("last_login"))
            .and_then(|v| match v {
                Value::String(s) => {
                    vrcx_0_native_kit::dates::parse_date(s).map(|ts| ts.as_millisecond() as f64)
                }
                Value::Number(n) => n.as_f64(),
                _ => None,
            })
            .or_else(|| {
                seed.and_then(|f| vrcx_0_native_kit::dates::parse_date(&f.last_login))
                    .map(|ts| ts.as_millisecond() as f64)
            });
        match last {
            Some(at) if at > 0. && at <= now_ms => now_ms - at,
            _ => 0.,
        }
    } else {
        0.
    };
    CardModel {
        variant,
        display_name,
        icon_url: pick("iconUrl", seed.map(|f| f.icon_url.as_str())),
        trust,
        status_key,
        dot: presence.as_ref().map(|p| (p.kind, status.clone())),
        status_description: pick(
            "statusDescription",
            seed.map(|f| f.status_description.as_str()),
        ),
        note: s(profile, "note").to_string(),
        icon_frame: pick("iconFrame", seed.map(|f| f.icon_frame.as_str())),
        profile_effect: pick("profileEffect", seed.map(|f| f.profile_effect.as_str())),
        nameplate: pick("nameplateEffect", seed.map(|f| f.nameplate.as_str())),
        online_for_ms,
        last_online_ago_ms,
        location: effective,
        world_id: parsed.world_id.trim().to_string(),
        instance_id: parsed.instance_id.trim().to_string(),
        tag: parsed.tag.trim().to_string(),
        is_real_instance: parsed.is_real_instance,
        is_traveling,
    }
}

/// `deriveUserRelationshipBadges` (`UserRelationshipBadgeKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Friend,
    RequestReceived,
    RequestSent,
    Blocked,
    Muted,
    AvatarHidden,
}

/// `deriveUserRelationshipBadges` with `resolveFriendRequestState`.
pub fn relationship_badges(
    is_friend: bool,
    profile: Option<&Value>,
    moderation: Moderation,
) -> Vec<Badge> {
    let request = s(profile, "friendRequestStatus").to_lowercase();
    let flag = |k: &str| {
        profile
            .and_then(|p| p.get(k))
            .is_some_and(|v| v.as_bool().unwrap_or(!v.is_null()))
    };
    let incoming = flag("incomingRequest") || request.contains("incoming");
    let outgoing = flag("outgoingRequest") || request.contains("outgoing");
    let mut badges = Vec::new();
    if is_friend {
        badges.push(Badge::Friend);
    } else if incoming {
        badges.push(Badge::RequestReceived);
    } else if outgoing {
        badges.push(Badge::RequestSent);
    }
    if moderation.block {
        badges.push(Badge::Blocked);
    }
    if moderation.mute {
        badges.push(Badge::Muted);
    }
    if moderation.hide_avatar {
        badges.push(Badge::AvatarHidden);
    }
    badges
}

/// `UserRelationshipBadges`: a `Badge` per key with its icon.
fn badge_chip(badge: Badge, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let (icon_name, key, variant) = match badge {
        Badge::Friend => ("user-check", "dialog.user.relationship.friend", 0),
        Badge::RequestReceived => ("user-plus", "dialog.user.relationship.request_received", 1),
        Badge::RequestSent => ("send", "dialog.user.relationship.request_sent", 1),
        Badge::Blocked => ("ban", "dialog.user.error.blocked", 2),
        Badge::Muted => ("volume-x", "dialog.user.label.muted", 2),
        Badge::AvatarHidden => ("eye-off", "dialog.user.relationship.avatar_hidden", 1),
    };
    // `badge.tsx`: secondary, outline, destructive.
    let (bg, fg, border) = match variant {
        0 => (
            p.get("secondary"),
            p.get("secondary-foreground"),
            gpui::transparent_black(),
        ),
        1 => (
            gpui::transparent_black(),
            p.get("foreground"),
            p.get("border"),
        ),
        _ => (
            p.alpha("destructive", 10.),
            p.get("destructive"),
            gpui::transparent_black(),
        ),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(20.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .child(icon(icon_name, 12., fg))
        .child(t(key, cx))
        .into_any_element()
}

// ------------------------------------------------------------ Data

/// Local and avatar moderation (`useUserHoverCardData`'s moderation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moderation {
    pub block: bool,
    pub mute: bool,
    pub hide_avatar: bool,
}

/// `useUserMutualFriends`.
#[derive(Clone, Debug, PartialEq)]
enum Mutuals {
    Loading,
    Failed,
    Rows(Vec<(String, String, String)>),
}

/// What the card loads when it opens.
#[derive(Clone)]
struct CardData {
    profile: Option<Value>,
    profile_loading: bool,
    profile_failed: bool,
    memo: String,
    moderation: Moderation,
    world_thumb: String,
    population: Option<Population>,
    population_loading: bool,
    mutuals: Mutuals,
    location_started: bool,
    /// Notes, memos and moderations changed while the card is open.
    seen: Rc<RefCell<(Seen, Seen)>>,
}

impl CardData {
    fn new(
        user_id: String,
        is_friend: bool,
        show_mutuals: bool,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (backend, owner) = {
            let s = session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let Some(backend) = backend else {
            return Self::empty(false);
        };
        // Profile.
        let b = backend.clone();
        let uid = user_id.clone();
        cx.spawn(async move |this, cx| {
            let profile = b
                .call_async(move |h| async move {
                    h.get_user_via_cache(uid, false, false, Some(is_friend))
                        .await
                        .ok()
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                // A failed reload keeps the profile that is shown.
                if profile.is_some() {
                    d.profile = profile;
                }
                d.profile_failed = d.profile.is_none();
                d.profile_loading = false;
                cx.notify();
            });
        })
        .detach();
        // Memo.
        let b = backend.clone();
        let uid = user_id.clone();
        cx.spawn(async move |this, cx| {
            let memo = b
                .call(move |h| h.local_data().memo_get_user(uid).ok().flatten())
                .await
                .flatten()
                .map(|m| m.memo.trim().to_string())
                .unwrap_or_default();
            let _ = this.update(cx, |d, cx| {
                d.memo = memo;
                cx.notify();
            });
        })
        .detach();
        // Moderation, not for yourself.
        if !owner.is_empty() && owner != user_id {
            let b = backend.clone();
            let uid = user_id.clone();
            cx.spawn(async move |this, cx| {
                let (local, avatar) = b
                    .call(move |h| {
                        let local = h
                            .local_data()
                            .local_moderation_get(vrcx_0_core::OwnerId::new(owner.clone()), uid.clone())
                            .ok()
                            .flatten();
                        let avatar = vrcx_0_host_desktop::local_player_moderations::get_vrchat_user_moderation(
                            &owner, &uid,
                        )
                        .unwrap_or(0);
                        (local, avatar)
                    })
                    .await
                    .unwrap_or((None, 0));
                let _ = this.update(cx, |d, cx| {
                    d.moderation = Moderation {
                        block: local.as_ref().is_some_and(|l| l.block),
                        mute: local.as_ref().is_some_and(|l| l.mute),
                        hide_avatar: avatar == 4,
                    };
                    cx.notify();
                });
            })
            .detach();
        }
        // Mutual friends, for people who are not friends.
        if show_mutuals {
            let b = backend;
            let uid = user_id;
            cx.spawn(async move |this, cx| {
                let rows = b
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
                let _ = this.update(cx, |d, cx| {
                    d.mutuals = match rows {
                        Some(out) => {
                            let mut seen = std::collections::HashSet::new();
                            Mutuals::Rows(
                                out.rows
                                    .iter()
                                    .map(|r| r.as_value())
                                    .filter_map(|r| {
                                        let id = s(Some(r), "id").to_string();
                                        (!id.is_empty() && seen.insert(id.clone())).then(|| {
                                            let name = match s(Some(r), "displayName") {
                                                "" => id.clone(),
                                                n => n.to_string(),
                                            };
                                            (id, name, s(Some(r), "iconUrl").to_string())
                                        })
                                    })
                                    .collect(),
                            )
                        }
                        None => Mutuals::Failed,
                    };
                    cx.notify();
                });
            })
            .detach();
        }
        Self::empty(true)
    }

    fn empty(loading: bool) -> Self {
        Self {
            profile: None,
            profile_loading: loading,
            profile_failed: false,
            memo: String::new(),
            moderation: Moderation::default(),
            world_thumb: String::new(),
            population: None,
            population_loading: false,
            mutuals: Mutuals::Loading,
            location_started: false,
            seen: Rc::new(RefCell::new((
                Seen::new(Topic::Notes),
                Seen::new(Topic::Moderation),
            ))),
        }
    }

    /// Whether a note, memo or moderation changed since the last call.
    fn stale(&self) -> bool {
        let mut seen = self.seen.borrow_mut();
        let (notes, moderation) = (seen.0.changed(), seen.1.changed());
        notes || moderation
    }

    /// The world's thumbnail and the instance's population, once the
    /// location is known.
    fn load_location(
        &mut self,
        model: &CardModel,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) {
        if self.location_started {
            return;
        }
        self.location_started = true;
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        if !model.world_id.is_empty() {
            let b = backend.clone();
            let world_id = model.world_id.clone();
            cx.spawn(async move |this, cx| {
                let world = b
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
                    let raw = match s(world.as_ref(), "thumbnailImageUrl") {
                        "" => s(world.as_ref(), "imageUrl"),
                        url => url,
                    };
                    d.world_thumb = if raw.is_empty() {
                        String::new()
                    } else {
                        image_url(raw, 512, "")
                    };
                    cx.notify();
                });
            })
            .detach();
        }
        if model.is_real_instance && !model.world_id.is_empty() && !model.instance_id.is_empty() {
            self.population_loading = true;
            let (world_id, instance_id) = (model.world_id.clone(), model.instance_id.clone());
            cx.spawn(async move |this, cx| {
                let json = backend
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
                    d.population = json.as_ref().and_then(instance_counts);
                    d.population_loading = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

// ------------------------------------------------------------ Element

/// `UserHoverCard`: wraps `trigger`; the card opens on the `side` (left)
/// after 500ms and closes 120ms after the pointer leaves, `w-72 p-0`, 8px
/// away.
#[derive(IntoElement)]
pub struct UserHoverCard {
    id: ElementId,
    user_id: SharedString,
    trigger: AnyElement,
    side: Side,
    align: Align,
}

impl UserHoverCard {
    pub fn new(
        id: impl Into<ElementId>,
        user_id: impl Into<SharedString>,
        trigger: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            user_id: user_id.into(),
            trigger: trigger.into_any_element(),
            side: Side::Left,
            align: Align::Center,
        }
    }
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
}

/// The app's session, for pieces that have no view of their own.
pub struct AppSession(pub Entity<Session>);
impl gpui::Global for AppSession {}

impl RenderOnce for UserHoverCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let user_id = self.user_id.trim().to_string();
        let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
            return self.trigger;
        };
        if user_id.is_empty() {
            return self.trigger;
        }
        let id = self.id.clone();
        HoverCard::new(self.id, self.trigger)
            .side(self.side)
            .align(self.align)
            .side_offset(8.)
            .delays(Duration::from_millis(500), Duration::from_millis(120))
            .width(288.)
            .padding(0.)
            .content(move |window, cx| card_content(id.clone(), &user_id, &session, window, cx))
            .into_any_element()
    }
}

/// `NoteLine`.
fn note_line(icon_name: &str, label: SharedString, text: String, p: &Palette) -> AnyElement {
    div()
        .flex()
        .items_start()
        .min_w_0()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .pt(px(1.))
                .text_size(px(11.))
                .text_color(p.alpha("muted-foreground", 70.))
                .child(icon(icon_name, 14., p.get("muted-foreground")).opacity(0.7))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(p.alpha("foreground", 80.))
                .child(text),
        )
        .into_any_element()
}

/// The key of a card's data. Rows are keyed by position, so the user is part
/// of it: another one moved under the pointer starts fresh.
fn data_key(id: &ElementId, user_id: &str) -> ElementId {
    ElementId::NamedChild(
        std::sync::Arc::new(id.clone()),
        format!("data-{user_id}").into(),
    )
}

/// `UserHoverCardContent`.
fn card_content(
    id: ElementId,
    user_id: &str,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (seed, is_friend, current_user, local_location, location_time, prefs) = {
        let s = session.read(cx);
        let seed = s.roster.friends.get(user_id).cloned();
        let time = s.roster.location_times.get(user_id).cloned();
        let local = time
            .as_ref()
            .filter(|t| t.source == "gameLog")
            .map(|t| t.location.trim().to_string())
            .unwrap_or_default();
        (
            seed,
            s.roster.friends.contains_key(user_id),
            s.user_id.to_string(),
            local,
            time,
            s.preferences.clone(),
        )
    };
    let show_mutuals = !is_friend && user_id != current_user;
    let data = window.use_keyed_state(data_key(&id, user_id), cx, {
        let (uid, session) = (user_id.to_string(), session.clone());
        move |_, cx| CardData::new(uid, is_friend, show_mutuals, &session, cx)
    });
    let now = now_ms();
    if data.read(cx).stale() {
        let (uid, session) = (user_id.to_string(), session.clone());
        data.update(cx, |d, cx| {
            // What is shown stays until the new read arrives.
            let old = d.clone();
            *d = CardData::new(uid, is_friend, show_mutuals, &session, cx);
            d.profile = old.profile;
            d.memo = old.memo;
            d.moderation = old.moderation;
            d.mutuals = old.mutuals;
            d.world_thumb = old.world_thumb;
            d.population = old.population;
            d.population_loading = old.population_loading;
            d.location_started = old.location_started;
        });
    }
    let d = data.read(cx).clone();
    let model = card_model(seed.as_ref(), d.profile.as_ref(), &local_location, now);
    if !d.location_started && !model.world_id.is_empty() {
        let (model, session) = (model.clone(), session.clone());
        data.update(cx, |d, cx| d.load_location(&model, &session, cx));
    }
    let d = data.read(cx).clone();
    let has_seed = seed.is_some();
    if d.profile_loading && d.profile.is_none() && !has_seed {
        // Loading skeleton.
        let bar = |w: gpui::DefiniteLength, h: f32| div().h(px(h)).w(w).rounded(px(6.));
        return div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_h(px(112.))
            .w_full()
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(skeleton_box(
                        (id.clone(), "sk-avatar"),
                        div().size(px(40.)).rounded_full(),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(6.))
                            .child(skeleton_box(
                                (id.clone(), "sk-name"),
                                bar(px(112.).into(), 14.),
                                cx,
                            ))
                            .child(skeleton_box(
                                (id.clone(), "sk-trust"),
                                bar(px(64.).into(), 12.),
                                cx,
                            )),
                    ),
            )
            .child(skeleton_box(
                (id.clone(), "sk-1"),
                bar(gpui::relative(1.), 12.),
                cx,
            ))
            .child(skeleton_box(
                (id, "sk-2"),
                bar(gpui::relative(2. / 3.), 12.),
                cx,
            ))
            .into_any_element();
    }

    // `configKeys`: the frame defaults on, the effect and nameplate off.
    let pref = |k: &str, default: bool| prefs.get(k).and_then(Value::as_bool).unwrap_or(default);
    let gated = |k: &str, default: bool, value: &String| {
        if pref(k, default) {
            value.clone()
        } else {
            String::new()
        }
    };
    let icon_frame = gated("showHoverCardAvatarFrame", true, &model.icon_frame);
    let effect = gated("showHoverCardProfileEffect", false, &model.profile_effect);
    let nameplate = gated("showHoverCardNameplate", false, &model.nameplate);
    let name_color = trust_color(model.trust, &prefs);
    let trust_label = t(model.trust.label_key(), cx);
    let status_text = if model.status_key.is_empty() {
        SharedString::default()
    } else {
        t(model.status_key, cx)
    };
    let dot: Option<StatusDot> = model.dot.as_ref().and_then(|(kind, status)| {
        let presence = Presence {
            kind: *kind,
            ..Presence::OFFLINE
        };
        status_dot(&presence, status, &p)
    });
    let has_description = !model.status_description.is_empty();
    let inline_status = !status_text.is_empty() && !has_description;
    let world_target = if model.tag.is_empty() {
        model.world_id.clone()
    } else {
        model.tag.clone()
    };
    let display_name = if model.display_name.is_empty() {
        t("user_hover_card.unknown_user", cx).to_string()
    } else {
        model.display_name.clone()
    };
    let (avatar_url, preview_url) = {
        let endpoint = &session.read(cx).endpoint;
        (
            image_url(&model.icon_url, 128, endpoint),
            image_url(&model.icon_url, 512, endpoint),
        )
    };
    let muted = p.get("muted-foreground");
    let sub = |name: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into());

    let mut body = div().flex().flex_col().gap(px(10.)).p(px(12.));

    // Header: avatar, name, trust, online for.
    let avatar = {
        let preview = preview_url;
        let title = display_name.clone();
        div()
            .id(sub("avatar"))
            .relative()
            .flex()
            .flex_none()
            .size(px(40.))
            .rounded_full()
            .when(!model.icon_url.is_empty(), |el| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    actions::image_preview((preview.clone(), title.clone()), window, cx)
                })
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size_full()
                    .overflow_hidden()
                    .rounded_full()
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("muted"))
                    .child(
                        RemoteImage::new(avatar_url)
                            .size_hint(40.)
                            .rounded(20.)
                            .fallback(icon("user", 20., muted)),
                    ),
            )
            .children(profile_avatar_frame(
                sub("frame"),
                &icon_frame,
                true,
                40.,
                session,
                window,
                cx,
            ))
            .when_some(dot, |el, dot| {
                el.child(
                    user_status_dot(dot, 15., DotVariant::Avatar, &p)
                        .absolute()
                        .right(px(-2.))
                        .bottom(px(-2.)),
                )
            })
    };
    let name = {
        let (uid, title) = (user_id.to_string(), display_name.clone());
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(sub("name"))
                    .w_full()
                    .truncate()
                    .cursor_pointer()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(name_color)
                    .child(display_name)
                    .on_click(move |_, window, cx| {
                        actions::open_user((uid.clone(), title.clone()), window, cx)
                    }),
            )
            .when(!trust_label.is_empty(), |el| {
                el.child(
                    div()
                        .truncate()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(muted)
                        .child(trust_label.clone()),
                )
            })
    };
    let online_for = (model.online_for_ms > 0.).then(|| {
        let text = time_to_text(model.online_for_ms, false, &TimeUnitLabels::default(), " ");
        let title = t_with(
            "dialog.user.info.estimated_online_for",
            &[("duration", text.clone())],
            cx,
        );
        div()
            .id(sub("online-for"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .text_size(px(11.))
            .text_color(p.alpha("muted-foreground", 80.))
            .child(icon("clock", 12., muted).opacity(0.56))
            .child(text)
            .tooltip(vrcx_0_native_kit::components::title_tip(title))
    });
    let header_backdrop = p.get("popover");
    body = body.child(
        div()
            .relative()
            .mx(px(-6.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(radius_lg())
            .children(profile_nameplate(
                sub("nameplate"),
                &nameplate,
                true,
                header_backdrop,
                10.,
                session,
                window,
                cx,
            ))
            .child(avatar)
            .child(name)
            .children(online_for),
    );

    // Relationship badges.
    let badges = if user_id == current_user {
        Vec::new()
    } else {
        relationship_badges(is_friend, d.profile.as_ref(), d.moderation)
    };
    if !badges.is_empty() {
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .min_w_0()
                .gap(px(6.))
                .children(badges.into_iter().map(|b| badge_chip(b, cx))),
        );
    }
    if d.profile_failed && d.profile.is_none() && !has_seed {
        body = body.child(
            div()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(t("user_hover_card.load_failed", cx)),
        );
    }
    if inline_status || has_description {
        body = body.child(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(6.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .when_some(dot.filter(|_| inline_status), |el, dot| {
                    el.child(user_status_dot(dot, 8., DotVariant::Inline, &p))
                })
                .when(inline_status, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .text_color(p.alpha("foreground", 90.))
                            .child(status_text.clone()),
                    )
                })
                .when(has_description, |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(model.status_description.clone()),
                    )
                }),
        );
    }
    if model.variant == Variant::InInstance {
        let epoch = location_time
            .as_ref()
            .filter(|t| {
                t.location.trim() == model.location
                    && (t.source == "gameLog"
                        || seed.as_ref().is_some_and(|f| {
                            f.presence.section() == crate::roster::Section::Online
                        }))
            })
            .and_then(|t| t.since_ms)
            .filter(|s| *s > 0.);
        let population: Option<AnyElement> = match (d.population, d.population_loading) {
            (Some(pop), _) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(p.alpha("foreground", 90.))
                    .child(icon("users", 14., muted))
                    .child(if pop.capacity > 0. {
                        format!("{}/{}", pop.users, pop.capacity)
                    } else {
                        pop.users.to_string()
                    })
                    .into_any_element(),
            ),
            (None, true) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("users", 14., muted))
                    .child(skeleton_box(
                        sub("sk-pop"),
                        div().h(px(12.)).w(px(36.)).rounded(px(6.)),
                        cx,
                    ))
                    .into_any_element(),
            ),
            _ => None,
        };
        let timer = epoch.map(|since| {
            let elapsed = (now - since).max(0.);
            let sub_minute = elapsed < 60_000.;
            let step = if sub_minute { 30_000. } else { 60_000. };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(p.alpha("foreground", 90.))
                .child(icon("clock", 14., muted))
                .when(model.is_traveling, |el| {
                    el.child(vrcx_0_native_kit::components::spinner_sized(
                        sub("travel"),
                        12.,
                        muted,
                    ))
                })
                .child(time_to_text(
                    (elapsed / step).floor() * step,
                    sub_minute,
                    &TimeUnitLabels::default(),
                    " ",
                ))
        });
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    Location::new(
                        format!("hover-{user_id}-location"),
                        model.location.clone(),
                        session,
                    )
                    .disable_tooltip()
                    .world_name_style(p.get("foreground"), FontWeight::MEDIUM)
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .children(population)
                        .children(timer),
                ),
        );
    }
    if model.variant == Variant::Private {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(icon("lock", 14., muted))
                .child(t("user_hover_card.in_private_world", cx)),
        );
    }
    if model.variant == Variant::Offline && model.last_online_ago_ms > 0. {
        let ago = time_to_text(
            model.last_online_ago_ms,
            false,
            &TimeUnitLabels::default(),
            " ",
        );
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(icon("map-pin", 14., muted))
                .child(div().min_w_0().truncate().child(t_with(
                    "user_hover_card.last_online",
                    &[("duration", ago)],
                    cx,
                ))),
        );
    }
    if show_mutuals {
        body = body.child(mutuals_section(
            &d.mutuals,
            &session.read(cx).endpoint,
            &id,
            &p,
            cx,
        ));
    }
    if !d.memo.is_empty() || !model.note.is_empty() {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .border_t_1()
                .border_color(p.get("border"))
                .pt(px(10.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .when(!d.memo.is_empty(), |el| {
                    el.child(note_line(
                        "sticky-note",
                        t("user_hover_card.note_local", cx),
                        d.memo.clone(),
                        &p,
                    ))
                })
                .when(!model.note.is_empty(), |el| {
                    el.child(note_line(
                        "cloud",
                        t("user_hover_card.note_synced", cx),
                        model.note.clone(),
                        &p,
                    ))
                }),
        );
    }

    let banner = (model.variant == Variant::InInstance).then(|| {
        let target = world_target.clone();
        let thumb = d.world_thumb.clone();
        div()
            .id(sub("banner"))
            .flex()
            .items_center()
            .justify_center()
            .h(px(112.))
            .w_full()
            .overflow_hidden()
            .bg(p.get("muted"))
            .when(!target.is_empty(), |el| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    actions::open_world(
                        WorldTarget {
                            target: target.clone(),
                            ..WorldTarget::default()
                        },
                        window,
                        cx,
                    )
                })
            })
            .child(
                RemoteImage::new(thumb)
                    .size_hint(200.)
                    .fallback(icon("image", 28., muted).opacity(0.5)),
            )
    });
    div()
        .relative()
        .w_full()
        .children(profile_effect(
            sub("effect"),
            &effect,
            true,
            288.,
            session,
            window,
            cx,
        ))
        .children(banner)
        .child(body)
        .into_any_element()
}

/// `UserHoverCardMutuals`: up to six avatars and three names.
fn mutuals_section(
    mutuals: &Mutuals,
    endpoint: &str,
    id: &ElementId,
    p: &Palette,
    cx: &App,
) -> AnyElement {
    let muted = p.get("muted-foreground");
    let row = || {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .border_t_1()
            .border_color(p.get("border"))
            .pt(px(10.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
    };
    match mutuals {
        Mutuals::Failed => row()
            .text_color(muted)
            .child(icon("lock", 14., muted))
            .child(t("view.charts.mutual_friend.label.mutuals_unavailable", cx))
            .into_any_element(),
        Mutuals::Loading => row()
            .child(icon("users-round", 14., muted))
            .child(skeleton_box(
                ElementId::NamedChild(std::sync::Arc::new(id.clone()), "sk-mutuals".into()),
                div().h(px(12.)).w(px(96.)).rounded(px(6.)),
                cx,
            ))
            .into_any_element(),
        Mutuals::Rows(rows) if rows.is_empty() => row()
            .text_color(muted)
            .child(icon("users-round", 14., muted))
            .child(t("user_hover_card.no_mutual_friends", cx))
            .into_any_element(),
        Mutuals::Rows(rows) => {
            let names = rows
                .iter()
                .take(3)
                .map(|(_, name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(&t("user_hover_card.name_separator", cx));
            let avatars = rows.iter().take(6).enumerate().map(|(i, (_, _, url))| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .when(i > 0, |el| el.ml(px(-6.)))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .border_2()
                    .border_color(p.get("popover"))
                    .child(
                        RemoteImage::new(SharedString::from(image_url(url, 64, endpoint)))
                            .size_hint(20.)
                            .rounded(10.)
                            .fallback(icon("user", 12., muted)),
                    )
            });
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .border_t_1()
                .border_color(p.get("border"))
                .pt(px(10.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(muted)
                        .child(icon("users-round", 14., muted))
                        .child(t_count(
                            "user_hover_card.mutual_friends",
                            rows.len() as i64,
                            &[("count", rows.len().to_string())],
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(8.))
                        .child(div().flex().flex_none().children(avatars))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.alpha("foreground", 80.))
                                .child(names),
                        ),
                )
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn card_data_is_keyed_by_row_and_user() {
        let row = ElementId::from(("member", 1usize));
        assert_eq!(data_key(&row, "usr_a"), data_key(&row, "usr_a"));
        assert_ne!(data_key(&row, "usr_a"), data_key(&row, "usr_b"));
    }

    #[test]
    fn counts_read_the_first_usable_number() {
        let pop = instance_counts(&json!({ "userCount": 3, "capacity": "16" })).unwrap();
        assert_eq!((pop.users, pop.capacity, pop.full), (3., 16., false));
        let full = instance_counts(&json!({ "n_users": 1, "hasCapacityForYou": false })).unwrap();
        assert!(full.full);
        assert!(instance_counts(&json!({ "userCount": -1 })).is_none());
    }

    #[test]
    fn badges_follow_derive_order() {
        let profile = json!({ "friendRequestStatus": "outgoing" });
        assert_eq!(
            relationship_badges(
                false,
                Some(&profile),
                Moderation {
                    block: true,
                    ..Moderation::default()
                }
            ),
            vec![Badge::RequestSent, Badge::Blocked]
        );
        assert_eq!(
            relationship_badges(true, Some(&profile), Moderation::default()),
            vec![Badge::Friend]
        );
    }

    #[test]
    fn profile_only_without_a_seed() {
        let profile = json!({ "displayName": "A", "tags": ["system_trust_known"] });
        let model = card_model(None, Some(&profile), "", 0.);
        assert_eq!(model.variant, Variant::ProfileOnly);
        assert_eq!(model.display_name, "A");
        assert_eq!(model.status_key, "");
    }
}
