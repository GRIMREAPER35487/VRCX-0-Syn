//! The friend roster the side panel lists: `friendRosterStore` (records with
//! their `$presence`, the backend's section order), the favourites from
//! `favoriteStore`, and `FriendsSidebar`'s row building
//! (`friendsSidebarModel.ts`, `friendsSidebarVirtualRowBuilder.ts`,
//! `sameInstanceFriends.ts`, the comparators in `shared/utils/compare.ts`
//! and `friend.ts`).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde_json::Value;
use vrcx_0_core::location::{is_real_instance, LocationRef};

use crate::confusables::to_search_key;

/// `$presence.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Online,
    PendingOffline,
    Active,
    Offline,
}

/// A parsed location as the presence carries it (`ParsedLocation`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub tag: String,
    pub is_offline: bool,
    pub is_private: bool,
    pub is_traveling: bool,
    pub is_real_instance: bool,
    pub world_id: String,
    pub instance_id: String,
    pub access_type_name: String,
    /// `accessType`: public, friends, friends+, invite, invite+, group.
    pub access_type: String,
    /// The instance owner's id (`~private(usr_…)`, `~friends(…)`).
    pub user_id: String,
    pub region: String,
    pub group_id: String,
    pub strict: bool,
    pub age_gate: bool,
    pub instance_name: String,
    pub short_name: String,
    pub group_access_type: String,
}

impl Place {
    fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let s = |k: &str| str_field(v, k);
        let b = |k: &str| o.get(k).and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            tag: s("tag"),
            is_offline: b("isOffline"),
            is_private: b("isPrivate"),
            is_traveling: b("isTraveling"),
            is_real_instance: b("isRealInstance"),
            world_id: s("worldId"),
            instance_id: s("instanceId"),
            access_type_name: s("accessTypeName"),
            access_type: s("accessType"),
            user_id: s("userId"),
            region: s("region"),
            group_id: s("groupId"),
            strict: b("strict"),
            age_gate: b("ageGate"),
            instance_name: s("instanceName"),
            short_name: s("shortName"),
            group_access_type: s("groupAccessType"),
        })
    }

    /// `parseLocation(tag)`.
    pub fn parse(tag: &str) -> Self {
        let parsed = LocationRef::parse(tag);
        let id = |id: Option<&str>| id.unwrap_or_default().to_string();
        Self {
            tag: parsed.tag.to_string(),
            is_offline: parsed.is_offline,
            is_private: parsed.is_private,
            is_traveling: parsed.is_traveling,
            is_real_instance: parsed.is_real_instance,
            world_id: parsed.world_id.to_string(),
            instance_id: parsed.instance_id.to_string(),
            access_type_name: parsed.access_type_name.to_string(),
            access_type: parsed.access_type.to_string(),
            user_id: id(parsed.user_id),
            region: parsed.region.to_string(),
            group_id: id(parsed.group_id),
            strict: parsed.strict,
            age_gate: parsed.age_gate,
            instance_name: parsed.instance_name.to_string(),
            short_name: parsed.short_name.to_string(),
            group_access_type: id(parsed.group_access_type),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Presence {
    pub kind: Kind,
    pub location: Option<Place>,
    pub traveling_to: Option<Place>,
    pub online_since_ms: Option<f64>,
    /// When we saw an offline friend leave (`sinceMs`).
    pub offline_since_ms: Option<i64>,
}

impl Presence {
    pub const OFFLINE: Presence = Presence {
        kind: Kind::Offline,
        location: None,
        traveling_to: None,
        online_since_ms: None,
        offline_since_ms: None,
    };

    pub fn from_view(view: &Value) -> Self {
        let kind = match view.get("kind").and_then(Value::as_str) {
            Some("online") => Kind::Online,
            Some("pendingOffline") => Kind::PendingOffline,
            Some("active") => Kind::Active,
            _ => Kind::Offline,
        };
        let place = view.get("place");
        Self {
            kind,
            location: place
                .and_then(|p| p.get("location"))
                .and_then(Place::from_value),
            traveling_to: place
                .and_then(|p| p.get("travelingTo"))
                .and_then(Place::from_value),
            online_since_ms: view.get("onlineSinceMs").and_then(Value::as_f64),
            offline_since_ms: (kind == Kind::Offline)
                .then(|| view.get("sinceMs").and_then(Value::as_i64))
                .flatten(),
        }
    }

    /// `presenceSection`.
    pub fn section(&self) -> Section {
        match self.kind {
            Kind::Online | Kind::PendingOffline => Section::Online,
            Kind::Active => Section::Active,
            Kind::Offline => Section::Offline,
        }
    }

    /// `presencePlace(view)?.location` (online and pending-offline only).
    fn place(&self) -> Option<&Place> {
        matches!(self.kind, Kind::Online | Kind::PendingOffline)
            .then_some(self.location.as_ref())
            .flatten()
    }

    /// `presenceLocationTag`.
    pub fn location_tag(&self, prefer_traveling: bool, require_instance: bool) -> String {
        self.location_tag_ref(prefer_traveling, require_instance)
            .to_string()
    }

    /// [`Presence::location_tag`] without the copy, for loops over the roster.
    pub fn location_tag_ref(&self, prefer_traveling: bool, require_instance: bool) -> &str {
        let Some(location) = self.place() else {
            return if require_instance { "" } else { "offline" };
        };
        if location.is_private {
            return if require_instance { "" } else { "private" };
        }
        if location.is_traveling {
            if let Some(to) = self
                .traveling_to
                .as_ref()
                .filter(|t| prefer_traveling && t.is_real_instance)
            {
                return &to.tag;
            }
            return if require_instance { "" } else { "traveling" };
        }
        if !location.is_real_instance
            || (require_instance
                && (location.world_id.is_empty() || location.instance_id.is_empty()))
        {
            return "";
        }
        &location.tag
    }

    /// `presenceTravelingTag`.
    pub fn traveling_tag(&self) -> String {
        match (self.place(), &self.traveling_to) {
            (Some(l), Some(to)) if l.is_traveling && to.is_real_instance => to.tag.clone(),
            _ => String::new(),
        }
    }

    /// `presenceLiveInstanceTag`.
    pub fn live_instance_tag(&self, prefer_traveling: bool) -> String {
        if self.kind == Kind::Online {
            self.location_tag(prefer_traveling, true)
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Online,
    Active,
    Offline,
}

/// `TrustColorKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Untrusted,
    Basic,
    Known,
    Trusted,
    Veteran,
    Vip,
    Troll,
}

impl Trust {
    pub fn key(self) -> &'static str {
        match self {
            Trust::Untrusted => "untrusted",
            Trust::Basic => "basic",
            Trust::Known => "known",
            Trust::Trusted => "trusted",
            Trust::Veteran => "veteran",
            Trust::Vip => "vip",
            Trust::Troll => "troll",
        }
    }

    /// The trust a `$trustClass` key (`known`, `x-tag-known`'s tail) names.
    pub fn from_key(key: &str) -> Option<Trust> {
        Some(match key {
            "untrusted" => Trust::Untrusted,
            "basic" => Trust::Basic,
            "known" => Trust::Known,
            "trusted" => Trust::Trusted,
            "veteran" => Trust::Veteran,
            "vip" => Trust::Vip,
            "troll" => Trust::Troll,
            _ => return None,
        })
    }

    /// The roster trust a `$trustClass` stands for (visitor when unknown).
    pub fn of_class(class: &str) -> Trust {
        Trust::from_key(class.strip_prefix("x-tag-").unwrap_or(class)).unwrap_or(Trust::Untrusted)
    }

    /// `TRUST_COLOR_ENTRIES[*].labelKey`.
    pub fn label_key(self) -> &'static str {
        match self {
            Trust::Untrusted => "view.settings.appearance.user_colors.trust_levels.visitor",
            Trust::Basic => "view.settings.appearance.user_colors.trust_levels.new_user",
            Trust::Known => "view.settings.appearance.user_colors.trust_levels.user",
            Trust::Trusted => "view.settings.appearance.user_colors.trust_levels.known_user",
            Trust::Veteran => "view.settings.appearance.user_colors.trust_levels.trusted_user",
            Trust::Vip => "view.settings.appearance.user_colors.trust_levels.vrchat_team",
            Trust::Troll => "view.settings.appearance.user_colors.trust_levels.nuisance",
        }
    }

    /// `TRUST_COLOR_ENTRIES[*].labelKey` by `className` (`x-tag-*` only).
    pub fn class_label_key(class: &str) -> Option<&'static str> {
        class
            .strip_prefix("x-tag-")
            .and_then(Trust::from_key)
            .map(Trust::label_key)
    }
}

/// A friend record (`FriendRecord` with `$presence`), the fields the side
/// panel reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Friend {
    pub id: String,
    pub display_name: String,
    pub username: String,
    pub status: String,
    pub status_description: String,
    pub icon_url: String,
    pub last_activity: String,
    pub last_login: String,
    pub trust: Trust,
    pub is_friend: bool,
    pub nameplate: String,
    pub icon_frame: String,
    pub profile_effect: String,
    pub presence: Presence,
}

fn str_field(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// The string items of a JSON array (empty when absent or not an array).
fn string_array(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// `resolveTrustColorKey`: moderators are vip, trolls troll, else the
/// `$trustClass` (`x-tag-known` and so on).
pub fn trust_of(record: &Value) -> Trust {
    let flag = |k: &str| record.get(k).and_then(Value::as_bool).unwrap_or(false);
    if flag("$isModerator") {
        return Trust::Vip;
    }
    if flag("$isTroll") || flag("$isProbableTroll") {
        return Trust::Troll;
    }
    let class = record
        .get("$trustClass")
        .or_else(|| record.get("trustClass"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Trust::of_class(class)
}

impl Friend {
    pub fn from_record(record: &Value, presence: Option<&Value>) -> Option<Self> {
        let id = str_field(record, "id");
        if id.is_empty() {
            return None;
        }
        Some(Self {
            display_name: str_field(record, "displayName"),
            username: str_field(record, "username"),
            status: str_field(record, "status"),
            status_description: str_field(record, "statusDescription"),
            icon_url: str_field(record, "iconUrl"),
            last_activity: str_field(record, "last_activity"),
            last_login: str_field(record, "last_login"),
            trust: trust_of(record),
            is_friend: record
                .get("isFriend")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            nameplate: str_field(record, "nameplateEffect"),
            icon_frame: str_field(record, "iconFrame"),
            profile_effect: str_field(record, "profileEffect"),
            presence: presence
                .map(Presence::from_view)
                .unwrap_or(Presence::OFFLINE),
            id,
        })
    }

    /// `friendName` in `getFriendsSortFunction`.
    fn sort_name(&self) -> &str {
        [
            self.display_name.as_str(),
            self.username.as_str(),
            self.id.as_str(),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("")
    }

    /// The row's name: display name, username, id, or "Unknown".
    pub fn shown_name(&self) -> &str {
        let name = self.sort_name();
        if name.is_empty() {
            "Unknown"
        } else {
            name
        }
    }
}

// ---------------------------------------------------------------- Sorting

/// `normalizeUserStatus` + `userStatusFromValue`.
pub fn status_of(value: &str) -> &'static str {
    match value.trim().to_lowercase().as_str() {
        "join me" => "join me",
        "active" => "active",
        "ask me" => "ask me",
        "busy" => "busy",
        "offline" => "offline",
        _ => "",
    }
}

/// `sortStatus`: join me, active, ask me, busy, offline, then the
/// unknown ones (which tie with everything in the WebView; `sort_by` may refuse
/// that with a panic).
pub fn sort_status(a: &str, b: &str) -> Ordering {
    let rank = |s: &str| match s {
        "join me" => 0,
        "active" => 1,
        "ask me" => 2,
        "busy" => 3,
        "offline" => 4,
        _ => 5,
    };
    rank(a).cmp(&rank(b))
}

/// `String.prototype.localeCompare` as ICU's root collation orders plain
/// names: case-insensitively first, then lower case before upper.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    // No copies: a big roster is sorted several times per friend event.
    let folded = if a.is_ascii() && b.is_ascii() {
        let fold = |b: u8| b.to_ascii_lowercase();
        a.bytes().map(fold).cmp(b.bytes().map(fold))
    } else {
        let left = a.chars().flat_map(char::to_lowercase);
        left.cmp(b.chars().flat_map(char::to_lowercase))
    };
    folded.then_with(|| b.cmp(a))
}

/// `compareActivityValues` on strings: later first, empty last. (The WebView
/// puts an empty value after the other one whichever side it is on, which
/// `sort_by` may refuse with a panic.)
fn compare_activity(a: &str, b: &str) -> Ordering {
    b.cmp(a)
}

/// The comparator `getFriendsSortFunction(methods, context)` builds.
pub fn sort_friends(
    rows: &mut [&Friend],
    methods: &[String],
    stay_since: &dyn Fn(&str) -> Option<f64>,
) {
    if methods.is_empty() {
        return;
    }
    rows.sort_by(|a, b| {
        for method in methods {
            let res = compare_by(method, a, b, stay_since);
            if res != Ordering::Equal {
                return res;
            }
        }
        Ordering::Equal
    });
}

fn is_online(f: &Friend) -> bool {
    f.presence.section() == Section::Online
}

/// `lastActiveValue`: when we saw an offline friend leave, else the
/// profile's `last_activity`, which every profile fetch updates.
fn last_active(f: &Friend) -> Cow<'_, str> {
    f.presence
        .offline_since_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map_or(Cow::Borrowed(&f.last_activity), |left| {
            Cow::Owned(left.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        })
}

fn compare_by(
    method: &str,
    a: &Friend,
    b: &Friend,
    stay_since: &dyn Fn(&str) -> Option<f64>,
) -> Ordering {
    match method {
        "Sort Alphabetically" => locale_compare(a.sort_name(), b.sort_name()),
        "Sort Private to Bottom" => {
            let private = |f: &Friend| f.presence.place().is_some_and(|p| p.is_private);
            match (private(a), private(b)) {
                (x, y) if x == y => Ordering::Equal,
                (true, _) => Ordering::Greater,
                _ => Ordering::Less,
            }
        }
        "Sort by Status" => {
            let off = |f: &Friend| f.presence.kind == Kind::Offline;
            match (off(a), off(b)) {
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (true, true) => Ordering::Equal,
                _ if a.status == b.status => Ordering::Equal,
                _ => sort_status(&a.status, &b.status),
            }
        }
        "Sort by Last Active" => {
            // Two values compare only within one kind: the online ones, by
            // when they came online, go first.
            match (is_online(a), is_online(b)) {
                (true, true) => {
                    let since = |f: &Friend| f.presence.online_since_ms.unwrap_or(0.);
                    let (x, y) = (since(a), since(b));
                    y.total_cmp(&x).then_with(|| {
                        if x == 0. {
                            return Ordering::Equal;
                        }
                        compare_activity(&a.last_login, &b.last_login)
                    })
                }
                (false, false) => compare_activity(&last_active(a), &last_active(b)),
                (x, y) => y.cmp(&x),
            }
        }
        // `lastSeen` comes from the friend log; without it every friend
        // ties, as the WebView does before that loads.
        "Sort by Last Seen" => Ordering::Equal,
        "Sort by Time in Instance" => {
            // Travelling, then the latest arrival first; those that do not
            // compare (no known time, not online, leaving) come after.
            let key = |f: &Friend| {
                let since = stay_since(&f.id).filter(|since| !since.is_nan());
                match f.presence.kind {
                    Kind::Online if f.presence.place().is_some_and(|p| p.is_traveling) => (0, 0.),
                    Kind::Online => since.map_or((2, 0.), |since| (1, since)),
                    Kind::PendingOffline => (4, 0.),
                    _ => (3, 0.),
                }
            };
            let ((x, a_since), (y, b_since)) = (key(a), key(b));
            x.cmp(&y).then_with(|| b_since.total_cmp(&a_since))
        }
        "Sort by Location" => {
            // Only the online ones compare: they go first.
            if !is_online(a) || !is_online(b) {
                return is_online(b).cmp(&is_online(a));
            }
            fn tag(f: &Friend) -> &str {
                f.presence.place().map_or("", |p| p.tag.as_str())
            }
            locale_compare(tag(a), tag(b))
        }
        _ => Ordering::Equal,
    }
}

/// `activeStatusRank` + `compareByActiveStatus`.
pub fn compare_active_status(a: &Friend, b: &Friend) -> Ordering {
    let rank = |f: &Friend| match status_of(&f.status) {
        s @ ("join me" | "ask me" | "busy") => s,
        _ => "active",
    };
    sort_status(rank(a), rank(b))
}

// ---------------------------------------------------------------- Roster

/// `friendLocationTimeStore` entries: where a friend is and since when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocationTime {
    pub location: String,
    pub since_ms: Option<f64>,
    /// `gameLog` (seen in our instance) or `realtime`.
    pub source: String,
}

#[derive(Default)]
pub struct Roster {
    pub friends: HashMap<String, Friend>,
    /// Insertion order (`Object.keys(friendsById)`).
    order: Vec<String>,
    /// The backend's section order.
    sections: [Vec<String>; 3],
    /// `sections` then `order`, each id once: what [`Roster::ordering`] walks.
    /// [`Roster::merge_order`] follows every change to those two.
    merged: Vec<String>,
    pub location_times: HashMap<String, LocationTime>,
    /// `favoriteFriendIds` and the local favourites.
    pub favorites: HashSet<String>,
    /// `groupedFavoriteFriendIdsByGroupKey`.
    pub favorite_groups: HashMap<String, Vec<String>>,
    /// `favoriteFriendGroups[].key`, in order.
    pub remote_group_keys: Vec<String>,
    /// `localFriendFavoriteGroups[].id`, in order.
    pub local_group_ids: Vec<String>,
    /// `localFriendFavorites`: local group id to member ids.
    pub local_favorites: HashMap<String, Vec<String>>,
    pub loaded: bool,
}

impl Roster {
    /// `friendBaseline.snapshot`: replaces the roster.
    pub fn apply_baseline(&mut self, snapshot: &Value) {
        self.friends.clear();
        self.order.clear();
        let presence = snapshot.get("presenceById");
        if let Some(map) = snapshot.get("friendsById").and_then(Value::as_object) {
            for (raw_id, record) in map {
                let view = presence
                    .and_then(|p| p.get(raw_id))
                    .and_then(|e| e.get("view"));
                if let Some(friend) = Friend::from_record(record, view) {
                    self.order.push(friend.id.clone());
                    self.friends.insert(friend.id.clone(), friend);
                }
            }
        }
        let ids = |k: &str| string_array(snapshot.pointer(&format!("/ordering/{k}")));
        self.sections = [ids("onlineIds"), ids("activeIds"), ids("offlineIds")];
        self.merge_order();
        self.loaded = true;
    }

    fn merge_order(&mut self) {
        let mut placed: HashSet<&str> = HashSet::with_capacity(self.order.len());
        self.merged = self
            .sections
            .iter()
            .flatten()
            .chain(&self.order)
            .filter(|id| placed.insert(id.as_str()))
            .cloned()
            .collect();
    }

    /// `realtimeFriendProjection`: record/presence patches and removals.
    pub fn apply_projection(&mut self, payload: &Value) {
        let mut order_changed = false;
        for patch in payload
            .get("patches")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = str_field(patch, "userId");
            let record = patch.get("record");
            let view = patch.get("presence").and_then(|p| p.get("view"));
            let existing = self.friends.get(&id).cloned();
            let next = match (record.filter(|r| r.is_object()), existing) {
                (Some(record), prev) => Friend::from_record(record, view).map(|mut f| {
                    if view.is_none() {
                        if let Some(prev) = prev {
                            f.presence = prev.presence;
                        }
                    }
                    f
                }),
                (None, Some(mut prev)) => {
                    if let Some(view) = view {
                        prev.presence = Presence::from_view(view);
                    }
                    Some(prev)
                }
                (None, None) => None,
            };
            if let Some(friend) = next {
                if !self.friends.contains_key(&friend.id) {
                    order_changed = true;
                    self.order.push(friend.id.clone());
                }
                self.friends.insert(friend.id.clone(), friend);
            }
        }
        for removal in payload
            .get("removals")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = removal
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| str_field(removal, "userId"));
            self.friends.remove(&id);
            self.order.retain(|o| o != &id);
            order_changed = true;
        }
        if order_changed {
            self.merge_order();
        }
        if let Some(times) = payload
            .get("locationTimeSnapshot")
            .and_then(Value::as_array)
        {
            for t in times {
                self.location_times.insert(
                    str_field(t, "userId"),
                    LocationTime {
                        location: str_field(t, "location"),
                        since_ms: t.get("sinceMs").and_then(Value::as_f64),
                        source: str_field(t, "source"),
                    },
                );
            }
        }
        if payload
            .get("patches")
            .and_then(Value::as_array)
            .is_some_and(|p| !p.is_empty())
        {
            self.loaded = true;
        }
    }

    /// `favoritesBaseline.snapshot`.
    pub fn apply_favorites(&mut self, snapshot: &Value) {
        let ids = string_array;
        let mut set: HashSet<String> = ids(snapshot.get("favoriteFriendIds")).into_iter().collect();
        // `buildFavoriteIdSet`: the local favourite groups' members too.
        if let Some(local) = snapshot
            .get("localFriendFavorites")
            .and_then(Value::as_object)
        {
            for members in local.values() {
                set.extend(ids(Some(members)));
            }
        }
        self.favorites = set;
        self.favorite_groups = snapshot
            .get("groupedFavoriteFriendIdsByGroupKey")
            .and_then(Value::as_object)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), ids(Some(v)))).collect())
            .unwrap_or_default();
        let field = |v: &Value, k: &str| match v.get(k) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let list = |k: &str, field_name: &str| -> Vec<String> {
            snapshot
                .get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|g| field(g, field_name))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        self.remote_group_keys = list("favoriteFriendGroups", "key");
        self.local_group_ids = list("localFriendFavoriteGroups", "id");
        self.local_favorites = snapshot
            .get("localFriendFavorites")
            .and_then(Value::as_object)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), ids(Some(v)))).collect())
            .unwrap_or_default();
    }

    /// `buildFeedFavoriteIdSet`: the members of the chosen favourite
    /// groups (`localFavoriteFriendsGroups`; all groups when none of the
    /// chosen ones exist), remote and `local:<id>`.
    pub fn grouped_favorite_ids(&self, selected: &[String]) -> Vec<String> {
        let all: Vec<String> = self
            .remote_group_keys
            .iter()
            .cloned()
            .chain(self.local_group_ids.iter().map(|id| format!("local:{id}")))
            .collect();
        let chosen: Vec<&String> = selected.iter().filter(|k| all.contains(k)).collect();
        let keys: Vec<&String> = if chosen.is_empty() {
            all.iter().collect()
        } else {
            chosen
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for key in keys {
            let members = match key.strip_prefix("local:") {
                Some(id) => self.local_favorites.get(id),
                None => self.favorite_groups.get(key),
            };
            for id in members.into_iter().flatten() {
                let id = id.trim();
                if !id.is_empty() && seen.insert(id.to_string()) {
                    out.push(id.to_string());
                }
            }
        }
        out
    }

    /// `orderedFriendIds`: insertion order.
    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// `rosterOrdering`: the backend's order, then anyone it missed, each in
    /// the section their presence puts them now.
    pub fn ordering(&self) -> [Vec<&Friend>; 3] {
        let mut buckets: [Vec<&Friend>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for f in self.merged.iter().filter_map(|id| self.friends.get(id)) {
            let i = match f.presence.section() {
                Section::Online => 0,
                Section::Active => 1,
                Section::Offline => 2,
            };
            buckets[i].push(f);
        }
        buckets
    }
}

// ---------------------------------------------------------------- Rows

/// Side panel preferences (`SidebarPreferences`) and open sections.
#[derive(Clone, Debug)]
pub struct Prefs {
    pub group_by_instance: bool,
    pub hide_friends_in_same_instance: bool,
    pub same_instance_above_favorites: bool,
    pub compact_rows: bool,
    pub sort_methods: Vec<String>,
    /// `sidebarFavoriteGroups`: favourite group keys to show (all when
    /// empty).
    pub favorite_groups: Vec<String>,
    pub open: HashMap<&'static str, bool>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            group_by_instance: true,
            hide_friends_in_same_instance: false,
            same_instance_above_favorites: false,
            compact_rows: false,
            sort_methods: vec![
                "Sort Private to Bottom".into(),
                "Sort by Status".into(),
                "Sort Alphabetically".into(),
            ],
            favorite_groups: Vec::new(),
            open: [
                ("favorites", true),
                ("online", true),
                ("active", false),
                ("offline", true),
                ("sameInstance", true),
            ]
            .into_iter()
            .collect(),
        }
    }
}

impl Prefs {
    pub fn is_open(&self, id: &str) -> bool {
        self.open.get(id).copied().unwrap_or(true)
    }
}

/// `SidebarVirtualRow`.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Section {
        id: &'static str,
        title_key: &'static str,
        count: Option<usize>,
        open: bool,
    },
    InstanceHeader {
        location: String,
        count: usize,
        current: bool,
    },
    Friend {
        id: String,
        section: &'static str,
        grouped: bool,
    },
    Skeleton,
    Footer,
}

/// `normalizeSidebarFilterQuery`.
pub fn normalize_query(query: &str) -> String {
    to_search_key(query.trim())
}

/// `friendMatchesSidebarFilterQuery`, on a [`normalize_query`] query.
pub fn matches_query(f: &Friend, query: &str) -> bool {
    query.is_empty()
        || [&f.display_name, &f.username]
            .iter()
            .any(|v| to_search_key(v).contains(query))
}

/// `list` sorted by the chosen sort methods.
pub fn sorted_by<'a>(mut list: Vec<&'a Friend>, roster: &Roster, prefs: &Prefs) -> Vec<&'a Friend> {
    let stay = |id: &str| roster.location_times.get(id).and_then(|t| t.since_ms);
    sort_friends(&mut list, &prefs.sort_methods, &stay);
    list
}

/// `sortActiveRows`: the chosen methods, then by active status.
pub fn sorted_active<'a>(list: Vec<&'a Friend>, roster: &Roster, prefs: &Prefs) -> Vec<&'a Friend> {
    let mut list = sorted_by(list, roster, prefs);
    list.sort_by(|a, b| compare_active_status(a, b));
    list
}

/// `buildFriendsSidebarVirtualRows` for the Friends tab.
pub fn build_rows(roster: &Roster, prefs: &Prefs, query: &str, current_location: &str) -> Vec<Row> {
    let query = normalize_query(query);
    let [online, active, offline] = roster.ordering();
    fn keep<'a>(list: Vec<&'a Friend>, query: &str) -> Vec<&'a Friend> {
        list.into_iter()
            .filter(|f| matches_query(f, query))
            .collect()
    }
    let (online, active, offline) = (
        keep(online, &query),
        keep(active, &query),
        keep(offline, &query),
    );
    let all: Vec<&Friend> = online
        .iter()
        .chain(&active)
        .chain(&offline)
        .copied()
        .collect();
    let sorted = |list| sorted_by(list, roster, prefs);

    if !roster.loaded && all.is_empty() {
        let mut rows = vec![Row::Skeleton; 6];
        rows.push(Row::Footer);
        return rows;
    }

    // Same-instance groups (`buildSameInstanceFriendGroups`).
    let groups = if prefs.group_by_instance {
        let placed = all.iter().copied().filter(|f| has_location(f, roster));
        same_instance_groups(&sorted(placed.collect()), roster, current_location)
    } else {
        Vec::new()
    };
    let same_ids: HashSet<&str> = groups
        .iter()
        .flat_map(|(_, list, _)| list.iter().map(|f| f.id.as_str()))
        .collect();
    let hidden =
        |f: &&Friend| prefs.hide_friends_in_same_instance && same_ids.contains(f.id.as_str());

    // `selectedFavoriteIds`: the members of the `sidebarFavoriteGroups`
    // that exist (all groups when none does); with no groups at all, every
    // favourite.
    let has_groups = !roster.remote_group_keys.is_empty() || !roster.local_group_ids.is_empty();
    let selected: HashSet<String> = if has_groups {
        roster
            .grouped_favorite_ids(&prefs.favorite_groups)
            .into_iter()
            .collect()
    } else {
        roster.favorites.clone()
    };
    // `excludedFavoriteIds`: what leaves the online list.
    let excluded = if prefs.favorite_groups.is_empty() {
        &roster.favorites
    } else {
        &selected
    };
    let favorite_rows = sorted(
        all.iter()
            .copied()
            .filter(|f| {
                selected.contains(&f.id) && f.presence.section() == Section::Online && !hidden(f)
            })
            .collect(),
    );
    let online_rows = sorted(
        online
            .into_iter()
            .filter(|f| !excluded.contains(&f.id) && !hidden(f))
            .collect(),
    );
    let active_rows = sorted_active(
        active.into_iter().filter(|f| !hidden(f)).collect(),
        roster,
        prefs,
    );
    let offline_rows = sorted_by(
        offline.into_iter().filter(|f| !hidden(f)).collect(),
        roster,
        prefs,
    );

    let mut rows = Vec::new();
    let friends = |rows: &mut Vec<Row>, section: &'static str, list: &[&Friend], grouped: bool| {
        rows.extend(list.iter().map(|f| Row::Friend {
            id: f.id.clone(),
            section,
            grouped,
        }));
    };
    let push_same = |rows: &mut Vec<Row>| {
        if groups.is_empty() {
            return;
        }
        let open = prefs.is_open("sameInstance");
        rows.push(Row::Section {
            id: "sameInstance",
            title_key: "side_panel.same_instance",
            count: None,
            open,
        });
        if open {
            for (location, list, current) in &groups {
                rows.push(Row::InstanceHeader {
                    location: location.clone(),
                    count: list.len(),
                    current: *current,
                });
                friends(rows, "sameInstance", list, true);
            }
        }
    };
    let push_favorites = |rows: &mut Vec<Row>| {
        if favorite_rows.is_empty() {
            return;
        }
        let open = prefs.is_open("favorites");
        rows.push(Row::Section {
            id: "favorites",
            title_key: "side_panel.favorite",
            count: Some(favorite_rows.len()),
            open,
        });
        if open {
            friends(rows, "favorites", &favorite_rows, false);
        }
    };
    if prefs.same_instance_above_favorites {
        push_same(&mut rows);
        push_favorites(&mut rows);
    } else {
        push_favorites(&mut rows);
        push_same(&mut rows);
    }
    for (id, key, list) in [
        ("online", "side_panel.online", &online_rows),
        ("active", "side_panel.active", &active_rows),
        ("offline", "side_panel.offline", &offline_rows),
    ] {
        let open = prefs.is_open(id);
        rows.push(Row::Section {
            id,
            title_key: key,
            count: Some(list.len()),
            open,
        });
        if open {
            friends(&mut rows, id, list, false);
        }
    }
    if all.is_empty() && roster.loaded {
        rows.extend(std::iter::repeat_n(Row::Skeleton, 4));
    }
    rows.push(Row::Footer);
    rows
}

/// The location the game log knows for a friend, else "".
fn game_log_location<'a>(f: &Friend, roster: &'a Roster) -> &'a str {
    roster
        .location_times
        .get(&f.id)
        .filter(|t| t.source == "gameLog")
        .map_or("", |t| t.location.as_str())
}

/// Whether [`same_instance_groups`] can place a friend at all.
fn has_location(f: &Friend, roster: &Roster) -> bool {
    f.presence.kind == Kind::Online || !game_log_location(f, roster).is_empty()
}

/// `buildSameInstanceFriendGroups` (without the current user, so another
/// instance needs two friends; ours needs one).
fn same_instance_groups<'a>(
    sorted: &[&'a Friend],
    roster: &'a Roster,
    current_location: &str,
) -> Vec<(String, Vec<&'a Friend>, bool)> {
    let mut groups: Vec<(String, Vec<&'a Friend>)> = Vec::new();
    // Each location's group, `None` when it is not a real instance: a
    // location is parsed once.
    let mut group_of: HashMap<&str, Option<usize>> = HashMap::new();
    for f in sorted {
        let local = game_log_location(f, roster);
        if local.is_empty() && f.presence.kind != Kind::Online {
            continue;
        }
        let location = if !local.is_empty() {
            local
        } else if let Some(t) = roster.location_times.get(&f.id) {
            t.location.as_str()
        } else {
            // `live_instance_tag`: only online friends get here.
            f.presence.location_tag_ref(true, true)
        };
        let group = *group_of.entry(location).or_insert_with(|| {
            is_real_instance(location).then(|| {
                groups.push((location.to_string(), Vec::new()));
                groups.len() - 1
            })
        });
        if let Some(group) = group {
            groups[group].1.push(f);
        }
    }
    let mut out: Vec<(String, Vec<&Friend>, bool)> = groups
        .into_iter()
        .filter_map(|(location, list)| {
            let current = !current_location.is_empty() && location == current_location;
            (list.len() >= if current { 1 } else { 2 }).then_some((location, list, current))
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vrcx_0_core::location::parse_location;

    fn friend(id: &str, name: &str, status: &str, kind: &str, tag: &str) -> Value {
        json!({ "userId": id, "record": { "id": id, "displayName": name, "status": status },
            "presence": { "rev": 1, "view": if kind == "online" {
                json!({ "kind": "online", "platform": "standalonewindows", "onlineSinceMs": null,
                    "place": { "location": serde_json::to_value(parse_location(tag)).unwrap(), "travelingTo": null } })
            } else { json!({ "kind": kind }) } } })
    }

    #[test]
    fn sections_sort_and_favorites() {
        let mut roster = Roster::default();
        roster.apply_projection(&json!({ "patches": [
            friend("usr_b", "bob", "busy", "online", "private"),
            friend("usr_a", "Amy", "join me", "online", "private"),
            friend("usr_c", "cat", "ask me", "active", ""),
            friend("usr_d", "Dan", "active", "active", ""),
            friend("usr_e", "eve", "offline", "offline", ""),
            friend("usr_f", "Fay", "active", "online", "private"),
        ]}));
        roster.apply_favorites(&json!({ "favoriteFriendIds": ["usr_f"] }));
        let rows = build_rows(&roster, &Prefs::default(), "", "");
        let ids: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Section { id, count, .. } => format!("[{id} {}]", count.unwrap_or(0)),
                Row::Friend { id, .. } => id.clone(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            ids,
            [
                "[favorites 1]",
                "usr_f",
                "[online 2]",
                "usr_a",
                "usr_b",
                "[active 2]",
                "[offline 1]",
                "usr_e",
                "Footer"
            ]
        );
        let filtered = build_rows(&roster, &Prefs::default(), "  AM ", "");
        assert!(filtered.contains(&Row::Friend {
            id: "usr_a".into(),
            section: "online",
            grouped: false
        }));
        assert!(!filtered
            .iter()
            .any(|r| matches!(r, Row::Friend { id, .. } if id == "usr_b")));
    }

    #[test]
    fn favorite_rows_follow_the_chosen_remote_and_local_groups() {
        let mut roster = Roster::default();
        roster.apply_projection(&json!({ "patches": [
            friend("usr_a", "Amy", "active", "online", "private"),
            friend("usr_b", "Bob", "active", "online", "private"),
            friend("usr_c", "Cat", "active", "online", "private"),
        ]}));
        roster.apply_favorites(&json!({
            "favoriteFriendIds": ["usr_a"],
            "favoriteFriendGroups": [{ "key": "group_0" }],
            "groupedFavoriteFriendIdsByGroupKey": { "group_0": ["usr_a"] },
            "localFriendFavoriteGroups": [{ "id": "l1" }],
            "localFriendFavorites": { "l1": ["usr_b"] }
        }));
        let favorites = |chosen: &[&str]| -> Vec<String> {
            let prefs = Prefs {
                favorite_groups: chosen.iter().map(|k| k.to_string()).collect(),
                ..Prefs::default()
            };
            build_rows(&roster, &prefs, "", "")
                .into_iter()
                .filter_map(|r| match r {
                    Row::Friend {
                        id,
                        section: "favorites",
                        ..
                    } => Some(id),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(favorites(&["local:l1"]), ["usr_b"]);
        assert_eq!(favorites(&["group_0", "local:l1"]), ["usr_a", "usr_b"]);
        assert_eq!(favorites(&["local:l1", "gone"]), ["usr_b"]);
        assert_eq!(favorites(&["gone"]), ["usr_a", "usr_b"]);
        assert_eq!(favorites(&[]), ["usr_a", "usr_b"]);
    }

    #[test]
    fn active_rows_rank_by_status_and_same_instance_groups() {
        let mut roster = Roster::default();
        let tag = "wrld_1:123~region(us)";
        roster.apply_projection(&json!({ "patches": [
            friend("usr_c", "cat", "ask me", "active", ""),
            friend("usr_d", "Dan", "join me", "active", ""),
            friend("usr_x", "Xi", "active", "online", tag),
            friend("usr_y", "Yu", "active", "online", tag),
        ]}));
        let mut prefs = Prefs {
            hide_friends_in_same_instance: true,
            ..Prefs::default()
        };
        prefs.open.insert("active", true);
        let rows = build_rows(&roster, &prefs, "", "");
        assert!(matches!(
            &rows[0],
            Row::Section {
                id: "sameInstance",
                ..
            }
        ));
        assert!(matches!(
            &rows[1],
            Row::InstanceHeader {
                count: 2,
                current: false,
                ..
            }
        ));
        let active: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Friend {
                    id,
                    section: "active",
                    ..
                } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(active, ["usr_d", "usr_c"]);
        // Grouped friends leave the online list.
        assert!(rows.contains(&Row::Section {
            id: "online",
            title_key: "side_panel.online",
            count: Some(0),
            open: true
        }));
    }

    #[test]
    fn a_plain_query_matches_a_fancy_font_name() {
        let mut roster = Roster::default();
        roster.apply_projection(&json!({ "patches": [friend(
            "usr_a",
            "\u{ff2d}\u{1d586}\u{1d595}\u{1d591}\u{1d58a}",
            "active",
            "offline",
            "",
        )]}));
        let amy = &roster.friends["usr_a"];
        assert!(matches_query(amy, &normalize_query(" map ")));
        assert!(!matches_query(amy, &normalize_query("other")));
    }

    #[test]
    fn offline_friends_sort_by_when_they_were_seen_leaving() {
        let offline = |id: &str, status: &str, left: Option<i64>, at: &str| {
            let mut patch = friend(id, id, status, "offline", "");
            patch["record"]["last_activity"] = json!(at);
            patch["presence"]["view"]["sinceMs"] = json!(left);
            patch
        };
        // 2024-01-05 and 2024-01-04, both 00:00 UTC.
        let (late, early) = (Some(1_704_412_800_000), Some(1_704_326_400_000));
        let mut roster = Roster::default();
        roster.apply_projection(&json!({ "patches": [
            offline("usr_startup", "join me", None, "2024-01-02T00:00:00.000Z"),
            offline("usr_earlier", "active", early, "2024-01-06T00:00:00.000Z"),
            offline("usr_just_left", "busy", late, "2024-01-01T00:00:00.000Z"),
        ]}));
        let prefs = Prefs {
            sort_methods: vec!["Sort by Status".into(), "Sort by Last Active".into()],
            ..Prefs::default()
        };
        let [_, _, offline] = roster.ordering();
        let ids: Vec<String> = sorted_by(offline, &roster, &prefs)
            .iter()
            .map(|f| f.id.clone())
            .collect();
        assert_eq!(ids, ["usr_just_left", "usr_earlier", "usr_startup"]);
    }

    /// `sort_by` panics on an order that contradicts itself.
    #[test]
    fn every_sort_method_is_a_total_order() {
        let mut seed = 7u64;
        let mut random = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let mut roster = Roster::default();
        let patches: Vec<Value> = (0..60)
            .map(|i| {
                let kind = ["online", "active", "offline", "pendingOffline"][random(4) as usize];
                let status = ["join me", "active", "ask me", "busy", "", "offline"];
                let place = ["", "private", "traveling", "wrld_1:1", "wrld_2:2"];
                let (id, name) = (format!("usr_{i}"), format!("Name {}", random(20)));
                let mut patch = friend(
                    &id,
                    &name,
                    status[random(6) as usize],
                    kind,
                    place[random(5) as usize],
                );
                for field in ["last_activity", "last_login"] {
                    patch["record"][field] = match random(3) {
                        0 => json!(""),
                        n => json!(format!("2024-01-0{n}T00:00:00.000Z")),
                    };
                }
                if random(2) == 0 {
                    patch["presence"]["view"]["sinceMs"] = json!(random(4) * 1000);
                }
                patch
            })
            .collect();
        roster.apply_projection(&json!({ "patches": patches }));
        let friends: Vec<&Friend> = roster.friends.values().collect();
        let stay = |id: &str| match id.len() + id.as_bytes()[id.len() - 1] as usize % 3 {
            5 => None,
            n => Some(n as f64),
        };
        for method in [
            "Sort Alphabetically",
            "Sort Private to Bottom",
            "Sort by Status",
            "Sort by Last Active",
            "Sort by Last Seen",
            "Sort by Time in Instance",
            "Sort by Location",
        ] {
            let order = |a: &Friend, b: &Friend| compare_by(method, a, b, &stay);
            for a in &friends {
                for b in &friends {
                    assert_eq!(order(a, b), order(b, a).reverse(), "{method}");
                    for c in &friends {
                        if order(a, b).is_le() && order(b, c).is_le() {
                            assert!(order(a, c).is_le(), "{method}: {a:?} {b:?} {c:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn names_compare_by_letter_then_case() {
        assert_eq!(locale_compare("abc", "ABD"), Ordering::Less);
        assert_eq!(locale_compare("a", "A"), Ordering::Less);
        assert_eq!(locale_compare("\u{c9}a", "\u{e9}B"), Ordering::Less);
        assert_eq!(locale_compare("z", "\u{e9}"), Ordering::Less);
        assert_eq!(locale_compare("Same", "Same"), Ordering::Equal);
    }

    #[test]
    fn location_tags() {
        let p = Presence::from_view(&json!({ "kind": "online", "place": {
            "location": serde_json::to_value(parse_location("traveling")).unwrap(),
            "travelingTo": serde_json::to_value(parse_location("wrld_1:5")).unwrap() } }));
        assert_eq!(p.location_tag(false, false), "traveling");
        assert_eq!(p.traveling_tag(), "wrld_1:5");
        assert_eq!(Presence::OFFLINE.location_tag(false, false), "offline");
    }

    #[test]
    fn parsing_gives_what_the_presence_json_gives() {
        const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
        let instances = [
            "",
            ":",
            ":12345",
            ":1:2",
            ":12345~region(use)",
            ":12345~region(future)",
            ":12345~region(eu",
            ":12345~region",
            ":12345~private(usr_a)",
            ":12345~private(usr_a)~canRequestInvite~region(jp)",
            ":12345~private",
            ":12345~friends(usr_a)~region(eu)",
            ":12345~hidden(usr_a)~region(usw)~nonce(x)",
            ":12345~hidden(usr_a)~private(usr_b)~friends(usr_c)~group(grp_d)",
            ":12345~group(grp_a)~groupAccessType(members)",
            ":12345~group(grp_a)~groupAccessType(plus)~region(us)",
            ":12345~group(grp_a)~groupAccessType(public)~ageGate",
            ":12345~group(grp_a)~groupAccessType(future)",
            ":12345~groupAccessType(plus)",
            ":a name longer than twenty-four bytes~strict~ageGate~canRequestInvite",
        ];
        let mut tags: Vec<String> = [
            "",
            " ",
            ":",
            "offline",
            " offline ",
            "OFFLINE",
            "offline:offline",
            "private",
            "private:private",
            "traveling",
            "traveling:traveling",
            "Traveling",
            "local",
            "local:12345",
            "LOCAL:1",
            "loc\u{e9}l:1",
            "wrld_short&shortName=a:b",
        ]
        .iter()
        .map(|tag| tag.to_string())
        .collect();
        for instance in instances {
            tags.push(format!("{WORLD}{instance}"));
            tags.push(format!("  {WORLD}{instance}&shortName=ab12cd34 "));
        }
        for tag in tags {
            let json = serde_json::to_value(parse_location(&tag)).unwrap();
            assert_eq!(Some(Place::parse(&tag)), Place::from_value(&json), "{tag}");
        }
    }

    #[test]
    fn ordering_follows_friends_that_come_and_go() {
        let mut roster = Roster::default();
        roster.apply_baseline(&json!({
            "friendsById": {
                "usr_a": { "id": "usr_a" }, "usr_b": { "id": "usr_b" }, "usr_c": { "id": "usr_c" }
            },
            // `usr_d` is ordered before its record arrives; `usr_a` twice.
            "ordering": { "offlineIds": ["usr_d", "usr_b", "usr_a", "usr_a"] }
        }));
        let ids = |roster: &Roster| -> Vec<String> {
            let [_, _, offline] = roster.ordering();
            offline.iter().map(|f| f.id.clone()).collect()
        };
        assert_eq!(ids(&roster), ["usr_b", "usr_a", "usr_c"]);
        roster.apply_projection(&json!({ "patches": [
            friend("usr_d", "Dan", "", "offline", ""),
            friend("usr_e", "Eve", "", "offline", ""),
        ]}));
        assert_eq!(ids(&roster), ["usr_d", "usr_b", "usr_a", "usr_c", "usr_e"]);
        roster.apply_projection(&json!({ "removals": ["usr_b", { "userId": "usr_c" }] }));
        assert_eq!(ids(&roster), ["usr_d", "usr_a", "usr_e"]);
        roster.apply_projection(&json!({ "patches": [
            friend("usr_c", "Cat", "", "offline", ""),
            friend("usr_b", "Bob", "", "offline", ""),
        ]}));
        assert_eq!(ids(&roster), ["usr_d", "usr_b", "usr_a", "usr_e", "usr_c"]);
    }
}
