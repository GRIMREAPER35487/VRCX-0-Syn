//! The Player List's data, as pure functions: the roster snapshot's rows
//! (`decorateCurrentUserInRoster`, `buildPlayerSourceRows`), the profile
//! each row shows (`resolveUserRef`, `normalizeUserRef`), the enriched row
//! (`enrichPlayerListRows`), the filters (`playerListFilters.ts`) and the
//! group roles (`playerListGroupRoles.ts`).

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use vrcx_0_native_kit::dates::parse_date;

use crate::roster::{Friend, Place, Presence, Roster, Trust};

// ------------------------------------------------------------ Snapshot

/// `CurrentInstanceRosterContext`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RosterContext {
    pub created_at: String,
    pub group_name: String,
    pub location: String,
    pub player_count: i64,
    pub player_facts_known: Option<bool>,
    pub world_id: String,
    pub world_name: String,
}

/// `CurrentInstanceRosterPlayer`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    pub id: String,
    pub user_id: String,
    pub display_name: String,
    pub joined_at_ms: f64,
    /// `PlayerListSourceRow.isMaster`.
    pub is_master: bool,
    /// `PlayerListSourceRow.isModerator`.
    pub is_moderator: bool,
}

/// `parseTimeMs`: a number of ms or a date text; 0 when neither.
pub fn parse_ms(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() {
        return 0.;
    }
    if let Ok(number) = text.parse::<f64>() {
        if number.is_finite() && number > 0. {
            return number;
        }
    }
    parse_date(text)
        .map(|ts| ts.as_millisecond() as f64)
        .filter(|ms| ms.is_finite())
        .unwrap_or(0.)
}

/// `isLiveLocation`.
pub fn is_live_location(location: &str) -> bool {
    let location = location.trim();
    if location.is_empty() {
        return false;
    }
    let place = Place::parse(location);
    !place.world_id.is_empty() && !place.is_offline && !place.is_private && !place.is_traveling
}

/// `hasUserIdPrefix`.
fn has_user_id_prefix(value: &str) -> bool {
    value.starts_with("usr_")
}

/// `normalizePlayerUserId`.
fn user_id_of(value: &str) -> String {
    let value = value.trim();
    if has_user_id_prefix(value) {
        value.to_string()
    } else {
        String::new()
    }
}

/// `comparePlayers` (`currentInstanceRosterRepository`): the join time,
/// then the name.
pub fn sort_players(players: &mut [Player]) {
    players.sort_by(|a, b| {
        a.joined_at_ms
            .partial_cmp(&b.joined_at_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let name = |p: &Player| {
                    if p.display_name.is_empty() {
                        p.user_id.clone()
                    } else {
                        p.display_name.clone()
                    }
                };
                crate::roster::locale_compare(&name(a), &name(b))
            })
    });
}

/// `decorateCurrentUserInRoster`: the current user first, under their own
/// name and id.
pub fn decorate_current_user(
    players: Vec<Player>,
    current_name: &str,
    current_id: &str,
    joined_at: &str,
) -> Vec<Player> {
    if current_id.is_empty() || current_name.is_empty() {
        return players;
    }
    let lower = current_name.to_lowercase();
    let is_current = |p: &Player| {
        p.user_id == current_id || (p.user_id.is_empty() && p.display_name.to_lowercase() == lower)
    };
    let Some(existing) = players.iter().find(|p| is_current(p)).cloned() else {
        return players;
    };
    let joined = parse_ms(joined_at);
    let mut out = vec![Player {
        id: current_id.to_string(),
        user_id: current_id.to_string(),
        display_name: current_name.to_string(),
        joined_at_ms: if existing.joined_at_ms > 0. {
            existing.joined_at_ms
        } else {
            joined
        },
        is_master: existing.is_master,
        is_moderator: existing.is_moderator,
    }];
    out.extend(players.into_iter().filter(|p| !is_current(p)));
    out
}

/// `buildPlayerSourceRows`.
pub struct SourceInput<'a> {
    pub players: &'a [Player],
    pub context: &'a RosterContext,
    pub game_running: bool,
    pub current_user_id: &'a str,
    pub current_user: &'a Value,
    pub current_location: &'a str,
    /// `currentLocationStartedAt`, ms.
    pub started_ms: f64,
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// The current user's name (`displayName`, else `username`).
pub fn current_name(current_user: &Value) -> String {
    let name = text_of(current_user, "displayName");
    if name.is_empty() {
        text_of(current_user, "username").to_string()
    } else {
        name.to_string()
    }
}

pub fn build_source_rows(input: &SourceInput) -> Vec<Player> {
    let mut rows: Vec<Player> = Vec::new();
    let mut known: HashSet<String> = HashSet::new();
    let mut observed_current = false;
    let current_key = input.current_user_id.trim();
    let current_lower = current_name(input.current_user).to_lowercase();
    let has_snapshot = input
        .current_user
        .as_object()
        .is_some_and(|o| !o.is_empty());
    let active = if input.current_location.is_empty() {
        input.context.location.as_str()
    } else {
        input.current_location
    };
    let can_use_live = input.game_running && active != "traveling" && is_live_location(active);
    if can_use_live {
        for row in input.players {
            let row_user = row.user_id.trim();
            let row_lower = row.display_name.trim().to_lowercase();
            if has_snapshot
                && !current_key.is_empty()
                && input.context.player_facts_known == Some(true)
                && !current_lower.is_empty()
                && (row_user == current_key || (row_user.is_empty() && row_lower == current_lower))
            {
                observed_current = true;
                continue;
            }
            let key = if !row_user.is_empty() {
                row_user.to_string()
            } else if !row.id.trim().is_empty() {
                row.id.trim().to_string()
            } else if !row_lower.is_empty() {
                format!("display:{row_lower}")
            } else {
                String::new()
            };
            if !key.is_empty() && known.contains(&key) {
                continue;
            }
            rows.push(row.clone());
            if !key.is_empty() {
                known.insert(key);
            }
        }
    }
    if observed_current
        && !current_key.is_empty()
        && has_snapshot
        && input.context.player_facts_known == Some(true)
        && can_use_live
        && !known.contains(current_key)
    {
        let joined = if input.started_ms > 0. {
            input.started_ms
        } else {
            parse_ms(&input.context.created_at)
        };
        let name = current_name(input.current_user);
        rows.insert(
            0,
            Player {
                id: current_key.to_string(),
                user_id: current_key.to_string(),
                display_name: if name.is_empty() {
                    current_key.to_string()
                } else {
                    name
                },
                joined_at_ms: joined,
                is_master: false,
                is_moderator: false,
            },
        );
    }
    rows
}

// ------------------------------------------------------------ Profile

/// `resolvePlatformMeta`: the label and the icon.
pub fn platform_meta(platform: &str) -> (String, Option<&'static str>) {
    let normalized = platform.trim().to_lowercase();
    match normalized.as_str() {
        "standalonewindows" | "pc" | "windows" => ("PC".into(), Some("monitor")),
        "android" | "quest" => ("Android".into(), Some("rectangle-goggles")),
        "ios" => ("iOS".into(), Some("apple")),
        _ => (normalized, None),
    }
}

/// `TRUST_COLOR_ENTRIES[*].labelKey` by `className`.
pub fn trust_label_key(class: &str) -> Option<&'static str> {
    Some(match class {
        "x-tag-untrusted" => "view.settings.appearance.user_colors.trust_levels.visitor",
        "x-tag-basic" => "view.settings.appearance.user_colors.trust_levels.new_user",
        "x-tag-known" => "view.settings.appearance.user_colors.trust_levels.user",
        "x-tag-trusted" => "view.settings.appearance.user_colors.trust_levels.known_user",
        "x-tag-veteran" => "view.settings.appearance.user_colors.trust_levels.trusted_user",
        "x-tag-vip" => "view.settings.appearance.user_colors.trust_levels.vrchat_team",
        "x-tag-troll" => "view.settings.appearance.user_colors.trust_levels.nuisance",
        _ => return None,
    })
}

/// A profile as the table reads it (`PlayerListProfileRecord` after
/// `normalizeUserRef`).
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub display_name: String,
    pub trust_level: String,
    pub trust_class: String,
    pub trust_sort: f64,
    pub platform: String,
    pub status: String,
    pub status_description: String,
    pub icon_url: String,
    pub languages: Vec<(String, String)>,
    pub bio_links: Vec<String>,
    pub note: String,
    pub blocked: bool,
    pub muted: bool,
    pub avatar_interaction_disabled: bool,
    pub chat_muted: bool,
    pub timeout: f64,
    pub age_verified: bool,
    pub presence: Option<Presence>,
    pub home_location: String,
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `normalizeProfileLanguageRows`: `$languages`, `languages`, then the
/// `language_*` tags, as key and display name.
fn language_rows(profile: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |entry: &Value| {
        let raw = match entry {
            Value::String(text) => text.as_str(),
            Value::Object(_) => ["key", "id", "value", "label", "name"]
                .into_iter()
                .map(|k| text_of(entry, k))
                .find(|v| !v.is_empty())
                .unwrap_or(""),
            _ => "",
        };
        let key = raw.trim().to_lowercase();
        let key = key.strip_prefix("language_").unwrap_or(&key).to_string();
        if key.is_empty() || rows.iter().any(|(k, _)| *k == key) {
            return;
        }
        let name = if entry.is_object() {
            ["value", "label", "name"]
                .into_iter()
                .map(|k| text_of(entry, k))
                .find(|v| !v.is_empty())
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        let name = if name.is_empty() {
            crate::entity::text::language_name(&key)
        } else {
            name
        };
        rows.push((key, name));
    };
    for field in ["$languages", "languages"] {
        if let Some(list) = profile.get(field).and_then(Value::as_array) {
            list.iter().for_each(&mut add);
        }
    }
    if let Some(tags) = profile.get("tags").and_then(Value::as_array) {
        for tag in tags.iter().filter_map(Value::as_str) {
            if tag.trim().to_lowercase().starts_with("language_") {
                add(&Value::String(tag.trim().to_lowercase()));
            }
        }
    }
    rows
}

fn moderation_flag(profile: &Value, key: &str) -> bool {
    ["$moderations", "moderations"].iter().any(|field| {
        profile
            .get(field)
            .and_then(|m| m.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    })
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `homeLocation` (`getHomeWorldId`): a world id from a location text or
/// a record.
fn home_world_id(profile: &Value) -> String {
    let home = profile
        .get("$homeLocation")
        .filter(|v| !v.is_null())
        .or_else(|| profile.get("homeLocation"));
    match home {
        Some(Value::String(text)) => {
            let place = Place::parse(text);
            if place.world_id.is_empty() {
                text.clone()
            } else {
                place.world_id
            }
        }
        Some(record @ Value::Object(_)) => ["worldId", "id", "location"]
            .into_iter()
            .map(|k| text_of(record, k))
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

impl Profile {
    /// `normalizeUserRef` over an API user, a roster record or the
    /// current user's snapshot.
    pub fn from_value(value: &Value) -> Self {
        let tags = strings(value, "tags");
        let upstream = !text_of(value, "$trustClass").is_empty();
        let (trust_level, trust_class, trust_sort) = if upstream {
            (
                text_of(value, "$trustLevel").to_string(),
                text_of(value, "$trustClass").to_string(),
                number(value.get("$trustSortNum")).unwrap_or(0.),
            )
        } else {
            let info =
                vrcx_0_core::trust::compute_trust_level(&tags, text_of(value, "developerType"));
            (
                info.trust_level().to_string(),
                info.trust_class().to_string(),
                info.trust_sort_num(),
            )
        };
        let note = value
            .get("note")
            .and_then(Value::as_str)
            .or_else(|| value.get("memo").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let name = {
            let n = text_of(value, "displayName");
            if n.is_empty() {
                text_of(value, "username")
            } else {
                n
            }
        };
        let timeout = number(value.get("timeoutTime"))
            .or_else(|| number(value.pointer("/$moderations/timeoutTime")))
            .or_else(|| number(value.pointer("/moderations/timeoutTime")))
            .unwrap_or(0.);
        Self {
            display_name: name.to_string(),
            trust_level,
            trust_class,
            trust_sort,
            platform: text_of(value, "$platform").to_string(),
            status: text_of(value, "status").to_string(),
            status_description: text_of(value, "statusDescription").to_string(),
            icon_url: text_of(value, "iconUrl").to_string(),
            languages: language_rows(value),
            bio_links: strings(value, "bioLinks"),
            note,
            blocked: moderation_flag(value, "isBlocked"),
            muted: moderation_flag(value, "isMuted"),
            avatar_interaction_disabled: moderation_flag(value, "isAvatarInteractionDisabled"),
            chat_muted: value
                .get("isChatBoxMuted")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || moderation_flag(value, "isChatBoxMuted"),
            timeout,
            age_verified: text_of(value, "ageVerificationStatus") == "18+",
            presence: None,
            home_location: home_world_id(value),
        }
    }

    /// A roster record on its own (`normalizeUserRef(friend)`).
    pub fn from_friend(friend: &Friend) -> Self {
        let class = format!("x-tag-{}", friend.trust.key());
        Self {
            display_name: friend.display_name.clone(),
            trust_level: String::new(),
            trust_sort: trust_sort_of(friend.trust),
            trust_class: class,
            status: friend.status.clone(),
            status_description: friend.status_description.clone(),
            icon_url: friend.icon_url.clone(),
            presence: Some(friend.presence.clone()),
            ..Self::default()
        }
    }

    /// `mergePresenceIntoProfile`: the roster's presence, status and
    /// status text win over the fetched profile's.
    fn with_presence(mut self, friend: &Friend) -> Self {
        self.status = friend.status.clone();
        self.status_description = friend.status_description.clone();
        self.presence = Some(friend.presence.clone());
        self
    }
}

/// `trustSortNum` of a roster trust (`computeTrustLevel`).
fn trust_sort_of(trust: Trust) -> f64 {
    match trust {
        Trust::Untrusted => 1.,
        Trust::Basic => 2.,
        Trust::Known => 3.,
        Trust::Trusted => 4.,
        Trust::Veteran => 5.,
        Trust::Vip => 5.3,
        Trust::Troll => 1.1,
    }
}

// ------------------------------------------------------------ Rows

/// `moderationSeverity`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    #[default]
    None,
    Blocked,
    Muted,
}

/// A group role (`PlayerGroupRole`).
#[derive(Clone, Debug, PartialEq)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub order: Option<f64>,
}

/// `PlayerListRow`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub key: String,
    pub user_id: String,
    pub display_name: String,
    pub joined_ms: f64,
    pub timer_ms: f64,
    pub avatar_url: String,
    pub trust_level: String,
    pub trust_class: String,
    pub trust_sort: f64,
    pub platform_label: String,
    pub platform_icon: Option<&'static str>,
    pub status: String,
    pub status_description: String,
    pub presence: Option<Presence>,
    pub languages: Vec<(String, String)>,
    pub bio_links: Vec<String>,
    pub note: String,
    pub is_current_user: bool,
    pub is_friend: bool,
    pub is_favorite: bool,
    pub favorite_groups: String,
    /// `isMaster`, from the source row.
    pub is_master: bool,
    /// `isModerator`, from the source row.
    pub is_moderator: bool,
    pub is_blocked: bool,
    pub is_muted: bool,
    pub avatar_interaction_disabled: bool,
    pub chat_muted: bool,
    pub timeout: i64,
    pub severity: Severity,
    pub age_verified: bool,
    pub group_roles: Option<Vec<Role>>,
    /// `mutuals`: the mutual-friends column's cell, once the scan is on.
    pub mutuals: Option<super::mutuals::Mutuals>,
}

/// What `enrichPlayerListRows` reads besides the rows.
pub struct EnrichInput<'a> {
    pub clock_now: f64,
    pub current_user_id: &'a str,
    pub current_user: &'a Value,
    pub roster: &'a Roster,
    pub favorite_group_items: &'a [(String, String)],
    pub endpoint: &'a str,
    pub profiles: &'a HashMap<String, Value>,
    /// Local moderation by user id: blocked, muted.
    pub moderation: &'a HashMap<String, (bool, bool)>,
}

/// `favoriteFriendGroupNames`.
fn favorite_group_names(roster: &Roster, items: &[(String, String)], user_id: &str) -> String {
    if user_id.is_empty() {
        return String::new();
    }
    let mut names: Vec<&str> = Vec::new();
    let mut remote_found = false;
    for (key, label) in items {
        if let Some(local) = key.strip_prefix("local:") {
            if roster
                .local_favorites
                .get(local)
                .is_some_and(|ids| ids.iter().any(|id| id == user_id))
            {
                names.push(label);
            }
        } else if !remote_found
            && roster
                .favorite_groups
                .get(key)
                .is_some_and(|ids| ids.iter().any(|id| id == user_id))
        {
            remote_found = true;
            if !label.trim().is_empty() {
                names.push(label);
            }
        }
    }
    names.join(", ")
}

/// `enrichPlayerListRows`.
pub fn enrich(rows: &[Player], input: &EnrichInput) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let user_id = user_id_of(&row.user_id);
            let friend = (!user_id.is_empty())
                .then(|| input.roster.friends.get(&user_id))
                .flatten();
            let moderation = input.moderation.get(&user_id).copied().unwrap_or_default();
            let is_current = !user_id.is_empty() && user_id == input.current_user_id;
            // `resolveUserRef`.
            let profile: Option<Profile> = if is_current {
                input
                    .current_user
                    .is_object()
                    .then(|| Profile::from_value(input.current_user))
            } else if let Some(fetched) = input.profiles.get(&user_id) {
                let profile = Profile::from_value(fetched);
                Some(match friend {
                    Some(friend) => profile.with_presence(friend),
                    None => profile,
                })
            } else {
                friend.map(Profile::from_friend)
            };
            let profile_ref = profile.as_ref();
            let display_name = [
                row.display_name.trim(),
                profile_ref.map_or("", |p| p.display_name.as_str()),
                user_id.as_str(),
            ]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
            let platform =
                profile_ref.map_or_else(|| (String::new(), None), |p| platform_meta(&p.platform));
            let is_blocked = profile_ref.is_some_and(|p| p.blocked) || moderation.0;
            let is_muted = profile_ref.is_some_and(|p| p.muted) || moderation.1;
            let severity = if user_id.is_empty() {
                Severity::None
            } else if is_blocked {
                Severity::Blocked
            } else if is_muted {
                Severity::Muted
            } else {
                Severity::None
            };
            let is_favorite = !user_id.is_empty() && input.roster.favorites.contains(&user_id);
            let p = profile_ref.cloned().unwrap_or_default();
            let timer = if row.joined_at_ms > 0. {
                (input.clock_now - row.joined_at_ms).max(0.)
            } else {
                0.
            };
            Row {
                key: format!(
                    "{}:{}",
                    if user_id.is_empty() {
                        &row.id
                    } else {
                        &user_id
                    },
                    display_name
                ),
                user_id: user_id.clone(),
                display_name,
                joined_ms: row.joined_at_ms,
                timer_ms: timer,
                avatar_url: if p.icon_url.is_empty() {
                    String::new()
                } else {
                    crate::entity::user::image_url(&p.icon_url, 128, input.endpoint)
                },
                trust_level: p.trust_level,
                trust_class: p.trust_class,
                trust_sort: p.trust_sort,
                platform_label: platform.0,
                platform_icon: platform.1,
                status: p.status,
                status_description: p.status_description,
                presence: p.presence,
                languages: p.languages,
                bio_links: p.bio_links,
                note: p.note,
                is_current_user: is_current,
                is_friend: friend.is_some(),
                is_favorite,
                favorite_groups: if is_favorite {
                    favorite_group_names(input.roster, input.favorite_group_items, &user_id)
                } else {
                    String::new()
                },
                is_master: row.is_master,
                is_moderator: row.is_moderator,
                is_blocked,
                is_muted,
                avatar_interaction_disabled: p.avatar_interaction_disabled,
                chat_muted: p.chat_muted,
                timeout: p.timeout as i64,
                severity,
                age_verified: p.age_verified,
                group_roles: None,
                mutuals: None,
            }
        })
        .collect()
}

// ------------------------------------------------------------ Filters

/// `PlayerListFilterScope`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Friend,
    Favorite,
    Restricted,
}

pub const SCOPES: [Scope; 4] = [
    Scope::All,
    Scope::Friend,
    Scope::Favorite,
    Scope::Restricted,
];

/// `isRestrictedPlayer`.
fn is_restricted(row: &Row) -> bool {
    row.is_blocked
        || row.is_muted
        || row.avatar_interaction_disabled
        || row.chat_muted
        || row.timeout > 0
}

fn in_scope(row: &Row, scope: Scope) -> bool {
    match scope {
        Scope::All => true,
        Scope::Friend => row.is_friend,
        Scope::Favorite => row.is_favorite,
        Scope::Restricted => is_restricted(row),
    }
}

/// `filterPlayerListRows`.
pub fn filter_rows(rows: &[Row], query: &str, scope: Scope) -> Vec<Row> {
    let query = query.to_lowercase();
    rows.iter()
        .filter(|row| {
            in_scope(row, scope)
                && (query.is_empty()
                    || [&row.display_name, &row.user_id, &row.note]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&query)))
        })
        .cloned()
        .collect()
}

/// `countPlayerListScopes`, in [`SCOPES`] order.
pub fn count_scopes(rows: &[Row]) -> [usize; 4] {
    let mut counts = [0; 4];
    for row in rows {
        for (i, scope) in SCOPES.iter().enumerate() {
            if in_scope(row, *scope) {
                counts[i] += 1;
            }
        }
    }
    counts
}

// ------------------------------------------------------------ Group roles

/// `playerGroupRoster`: the group's owner and roles.
#[derive(Clone, Debug, Default)]
pub struct GroupRoster {
    pub owner_id: String,
    pub roles: Vec<Role>,
}

pub fn group_roster(group: &Value) -> GroupRoster {
    let roles = group
        .get("roles")
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter_map(|role| {
                    let id = role.get("id")?.as_str()?;
                    let name = role.get("name")?.as_str()?;
                    Some(Role {
                        id: id.to_string(),
                        name: name.to_string(),
                        order: role
                            .get("order")
                            .and_then(Value::as_f64)
                            .filter(|n| n.is_finite()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    GroupRoster {
        owner_id: text_of(group, "ownerId").to_string(),
        roles,
    }
}

/// `playerGroupRoles`: `None` until the member's roles are known.
pub fn group_roles(
    roster: &GroupRoster,
    role_ids: Option<&[String]>,
    user_id: &str,
) -> Option<Vec<Role>> {
    let role_ids = role_ids?;
    let mut roles: Vec<Role> = roster
        .roles
        .iter()
        .filter(|role| {
            role_ids.contains(&role.id) || (roster.owner_id == user_id && role.order == Some(0.))
        })
        .cloned()
        .collect();
    roles.sort_by(|a, b| {
        a.order
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&b.order.unwrap_or(f64::INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Some(roles)
}

/// `playerGroupRoleOrder`: the sort key; `None` while unknown.
pub fn group_role_order(roles: Option<&Vec<Role>>) -> Option<f64> {
    let roles = roles?;
    if roles.is_empty() {
        Some(9_007_199_254_740_991.)
    } else {
        roles.iter().find_map(|role| role.order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(user: &str, name: &str, joined: f64) -> Player {
        Player {
            id: if user.is_empty() {
                format!("display:{name}")
            } else {
                user.into()
            },
            user_id: user.into(),
            display_name: name.into(),
            joined_at_ms: joined,
            is_master: false,
            is_moderator: false,
        }
    }

    #[test]
    fn live_locations_need_a_real_world() {
        assert!(is_live_location("wrld_a:123~private(usr_x)"));
        assert!(!is_live_location("traveling"));
        assert!(!is_live_location("offline"));
        assert!(!is_live_location(""));
    }

    #[test]
    fn current_user_goes_first_and_is_not_repeated() {
        let players = vec![
            player("usr_b", "Bee", 20.),
            player("usr_me", "Me", 0.),
            player("usr_a", "Ay", 10.),
        ];
        let out = decorate_current_user(players, "Me", "usr_me", "1970-01-01T00:00:00.100Z");
        assert_eq!(out[0].user_id, "usr_me");
        assert_eq!(out[0].joined_at_ms, 100.);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn source_rows_replace_the_current_user_with_the_snapshot() {
        let me = serde_json::json!({ "displayName": "Me", "id": "usr_me" });
        let context = RosterContext {
            location: "wrld_a:123".into(),
            player_facts_known: Some(true),
            ..RosterContext::default()
        };
        let players = vec![player("usr_me", "Me", 5.), player("usr_a", "Ay", 10.)];
        let rows = build_source_rows(&SourceInput {
            players: &players,
            context: &context,
            game_running: true,
            current_user_id: "usr_me",
            current_user: &me,
            current_location: "wrld_a:123",
            started_ms: 99.,
        });
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].user_id, "usr_me");
        assert_eq!(rows[0].joined_at_ms, 99.);
        // Not running: nothing.
        let none = build_source_rows(&SourceInput {
            players: &players,
            context: &context,
            game_running: false,
            current_user_id: "usr_me",
            current_user: &me,
            current_location: "wrld_a:123",
            started_ms: 99.,
        });
        assert!(none.is_empty());
    }

    #[test]
    fn filters_follow_the_scope_and_the_query() {
        let mut a = Row {
            display_name: "Alice".into(),
            user_id: "usr_a".into(),
            is_friend: true,
            ..Row::default()
        };
        let b = Row {
            display_name: "Bob".into(),
            user_id: "usr_b".into(),
            note: "likes ALICE".into(),
            is_muted: true,
            ..Row::default()
        };
        a.is_favorite = true;
        let rows = vec![a, b];
        assert_eq!(count_scopes(&rows), [2, 1, 1, 1]);
        assert_eq!(filter_rows(&rows, "alice", Scope::All).len(), 2);
        assert_eq!(filter_rows(&rows, "alice", Scope::Restricted).len(), 1);
        assert_eq!(
            filter_rows(&rows, "", Scope::Friend)[0].display_name,
            "Alice"
        );
    }

    #[test]
    fn group_roles_sort_by_order_and_the_owner_has_the_top_role() {
        let roster = group_roster(&serde_json::json!({
            "ownerId": "usr_o",
            "roles": [
                { "id": "r2", "name": "Mod", "order": 1 },
                { "id": "r1", "name": "Owner", "order": 0 },
                { "id": "r3", "name": "Fan" }
            ]
        }));
        let ids = vec!["r3".to_string(), "r2".to_string()];
        let roles = group_roles(&roster, Some(&ids), "usr_x").unwrap();
        assert_eq!(
            roles.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Mod", "Fan"]
        );
        let owner = group_roles(&roster, Some(&ids), "usr_o").unwrap();
        assert_eq!(owner[0].name, "Owner");
        assert!(group_roles(&roster, None, "usr_x").is_none());
        assert_eq!(group_role_order(Some(&roles)), Some(1.));
        assert_eq!(
            group_role_order(Some(&Vec::new())),
            Some(9_007_199_254_740_991.)
        );
    }

    #[test]
    fn languages_come_from_fields_then_tags() {
        let profile = serde_json::json!({
            "$languages": ["en"],
            "tags": ["system_trust_basic", "language_ja", "language_en"]
        });
        let langs = language_rows(&profile);
        assert_eq!(
            langs.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
            ["en", "ja"]
        );
    }
}
