//! The game log's row and session helpers: `gameLogRows.ts` (detail text,
//! world and external targets, the row key, the session friends),
//! `gameLogSessionDurations.ts`, `gameLogState.ts` and the session DTOs
//! (`GameLogSessionDto` of the sessions query).

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use vrcx_0_contracts::game_log_query::GameLogRowOutput;
use vrcx_0_native_kit::data_table::LogFilterTarget;

use crate::roster::Place;

/// `GAME_LOG_FILTER_TYPES`, in menu order.
pub const FILTER_TYPES: [&str; 9] = [
    "Location",
    "OnPlayerJoined",
    "OnPlayerLeft",
    "PortalSpawn",
    "VideoPlay",
    "Event",
    "External",
    "StringLoad",
    "ImageLoad",
];
/// `GAME_LOG_SESSION_FILTER_TYPES`.
pub const SESSION_FILTER_TYPES: [&str; 3] = ["OnPlayerJoined", "OnPlayerLeft", "VideoPlay"];
/// `GAME_LOG_SESSION_PAGE_SIZE`, `GAME_LOG_SESSION_LIMIT_MAX`,
/// `GAME_LOG_SESSION_HEAD_QUERY_LIMIT`.
pub const SESSION_PAGE_SIZE: usize = 20;
pub const SESSION_LIMIT_MAX: usize = 1000;
/// `GAME_LOG_SESSION_DATE_RANGE_MAX_DAYS`.
pub const DATE_RANGE_MAX_DAYS: u32 = 7;
/// `GAME_LOG_LIVE_REFRESH_THROTTLE_MS`.
pub const LIVE_REFRESH_MS: u64 = 1000;
/// `GAME_LOG_DEFAULT_PAGE_SIZES`.
pub const DEFAULT_PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// `GAME_LOG_DETAILLESS_TYPES`.
pub fn is_detailless(kind: &str) -> bool {
    matches!(kind, "OnPlayerJoined" | "OnPlayerLeft" | "Notification")
}

fn opt(v: &Option<String>) -> String {
    v.as_deref().unwrap_or("").trim().to_string()
}

pub fn is_option_set(v: &Option<String>) -> bool {
    !opt(v).is_empty()
}

/// `normalizeGameLogId` of the row's type.
pub fn kind_of(row: &GameLogRowOutput) -> String {
    row.r#type.trim().to_string()
}

/// `describeGameLogDetail(row).primary` (the secondary is always empty).
pub fn describe_detail(row: &GameLogRowOutput) -> String {
    match kind_of(row).as_str() {
        "Location" => first(&[&row.world_name, &row.location]),
        "PortalSpawn" => first(&[&row.world_name, &row.instance_id]),
        "OnPlayerJoined" | "OnPlayerLeft" | "Notification" => String::new(),
        "VideoPlay" => {
            let label = first(&[&row.video_name, &row.video_url]);
            if is_option_set(&row.video_id) {
                format!("{}: {label}", opt(&row.video_id))
            } else {
                label
            }
        }
        "Event" => opt(&row.data),
        "External" => opt(&row.message),
        "StringLoad" | "ImageLoad" => opt(&row.resource_url),
        _ => first(&[&row.message, &row.data, &row.location]),
    }
}

/// `a || b || c` over trimmed optional strings.
fn first(values: &[&Option<String>]) -> String {
    values
        .iter()
        .map(|v| opt(v))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

fn has_world(tag: &str) -> bool {
    !tag.is_empty() && !Place::parse(tag).world_id.is_empty()
}

/// `resolveGameLogWorldTarget`.
pub fn world_target(row: &GameLogRowOutput) -> String {
    world_target_of(
        &kind_of(row),
        &opt(&row.location),
        &opt(&row.instance_id),
        &opt(&row.world_id),
    )
}

/// `resolveGameLogWorldTarget` over its parts (a session has no
/// instance id).
pub fn world_target_of(kind: &str, location: &str, instance_id: &str, world_id: &str) -> String {
    if kind == "PortalSpawn" {
        let portal = if instance_id.is_empty() {
            location
        } else {
            instance_id
        };
        if has_world(portal) {
            return portal.to_string();
        }
    }
    if has_world(location) {
        return location.to_string();
    }
    if !world_id.is_empty() {
        return world_id.to_string();
    }
    if has_world(instance_id) {
        instance_id.to_string()
    } else {
        String::new()
    }
}

/// `resolveGameLogWorldId`.
pub fn world_id(row: &GameLogRowOutput) -> String {
    let target = world_target(row);
    let parsed = Place::parse(&target).world_id;
    if parsed.is_empty() {
        opt(&row.world_id)
    } else {
        parsed
    }
}

/// `getGameLogLocationTarget`.
pub fn location_target(row: &GameLogRowOutput) -> String {
    let location = opt(&row.location);
    let instance = opt(&row.instance_id);
    if kind_of(row) == "PortalSpawn" {
        return if instance.is_empty() {
            location
        } else {
            instance
        };
    }
    if location.is_empty() {
        instance
    } else {
        location
    }
}

/// `getGameLogExternalTarget` over its parts.
pub fn external_target_of(
    kind: &str,
    video_id: &str,
    video_name: &str,
    video_url: &str,
    resource_url: &str,
) -> String {
    match kind {
        "VideoPlay" => {
            if video_id == "LSMedia" || (video_id == "PopcornPalace" && video_url == video_name) {
                String::new()
            } else {
                video_url.to_string()
            }
        }
        "StringLoad" | "ImageLoad" => resource_url.to_string(),
        _ => String::new(),
    }
}

/// `getGameLogExternalTarget`.
pub fn external_target(row: &GameLogRowOutput) -> String {
    external_target_of(
        &kind_of(row),
        &opt(&row.video_id),
        &opt(&row.video_name),
        &opt(&row.video_url),
        &opt(&row.resource_url),
    )
}

/// `getGameLogCopyTarget`.
pub fn copy_target(row: &GameLogRowOutput) -> String {
    let kind = kind_of(row);
    if is_detailless(&kind) {
        return String::new();
    }
    match kind.as_str() {
        "Event" => opt(&row.data),
        "VideoPlay" => first(&[&row.video_url, &row.video_name, &row.data]),
        "StringLoad" | "ImageLoad" => opt(&row.resource_url),
        _ => first(&[&row.data, &row.message]),
    }
}

/// `canDeleteGameLogRow`.
pub fn can_delete(row: &GameLogRowOutput) -> bool {
    let kind = kind_of(row);
    !kind.is_empty()
        && !matches!(
            kind.as_str(),
            "OnPlayerJoined" | "OnPlayerLeft" | "Location" | "PortalSpawn"
        )
}

/// `getGameLogRowKey`.
pub fn row_key(row: &GameLogRowOutput) -> String {
    [
        kind_of(row),
        row.created_at.trim().to_string(),
        opt(&row.video_url),
        opt(&row.data),
        opt(&row.message),
        opt(&row.resource_url),
        opt(&row.location),
        row.row_id.to_string(),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(":")
}

/// `getGameLogRowKey`'s partner, `getRowId`: `${type}:${rowId}`.
pub fn table_row_id(row: &GameLogRowOutput) -> String {
    format!("{}:{}", row.r#type, row.row_id)
}

/// `resolveGameLogFilterType`.
pub fn resolve_filter_type(kind: &str) -> &str {
    match kind {
        "JoinGroup" => "OnPlayerJoined",
        "LeftGroup" => "OnPlayerLeft",
        other => other,
    }
}

/// `getGameLogRowFilterTarget`; the label is filled by the caller.
pub fn filter_target(row: &GameLogRowOutput, kind_label: String) -> LogFilterTarget {
    let kind = kind_of(row);
    let located = matches!(kind.as_str(), "Location" | "PortalSpawn");
    LogFilterTarget {
        user_id: opt(&row.user_id),
        user_name: opt(&row.display_name),
        kind_label: if kind.is_empty() {
            String::new()
        } else {
            kind_label
        },
        world_id: if located {
            world_id(row)
        } else {
            String::new()
        },
        world_name: if located {
            opt(&row.world_name)
        } else {
            String::new()
        },
        kind,
    }
}

// ------------------------------------------------------------ Sessions

fn d_false() -> bool {
    false
}

/// `GameLogSessionMemberDto`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    pub display_name: String,
    pub user_id: String,
    #[serde(rename = "created_at")]
    pub created_at: String,
    #[serde(default = "d_false")]
    pub is_favorite: bool,
}

/// `GameLogSessionEventDto`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "created_at")]
    pub created_at: String,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
    pub video_url: Option<String>,
    pub video_name: Option<String>,
    pub video_id: Option<String>,
    pub play_count: Option<i64>,
    pub count: Option<i64>,
    pub members: Option<Vec<Member>>,
}

/// `GameLogSessionPlayerDurationRowDto`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DurationRow {
    pub display_name: String,
    pub user_id: String,
    pub time: i64,
}

/// `GameLogSessionDto`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionDto {
    pub id: Option<i64>,
    #[serde(rename = "created_at")]
    pub created_at: String,
    pub location: String,
    pub world_id: String,
    pub world_name: String,
    pub group_name: String,
    pub duration: Option<i64>,
    pub player_duration_rows: Vec<DurationRow>,
    pub remote: bool,
    pub events: Vec<Event>,
}

/// `getGameLogSessionKey`.
pub fn session_key(session: &SessionDto) -> String {
    [
        session.id.map(|i| i.to_string()).unwrap_or_default(),
        session.created_at.trim().to_string(),
        session.location.trim().to_string(),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(":")
}

/// `resolveGameLogSessionDuration`.
pub fn session_duration(session: &SessionDto) -> i64 {
    session.duration.filter(|d| *d > 0).unwrap_or(0)
}

/// `playerDurationKey`.
pub fn player_key(user_id: &str, display_name: &str) -> String {
    let id = user_id.trim();
    if !id.is_empty() {
        return format!("id:{id}");
    }
    let name = display_name.trim().to_uppercase();
    if name.is_empty() {
        String::new()
    } else {
        format!("name:{name}")
    }
}

/// `GameLogSessionDurationDetails`.
#[derive(Clone, Debug, Default)]
pub struct Durations {
    pub by_key: HashMap<String, i64>,
    pub max_ms: i64,
}

impl Durations {
    /// `getGameLogSessionPlayerDuration`.
    pub fn of(&self, user_id: &str, display_name: &str) -> i64 {
        let key = player_key(user_id, display_name);
        if key.is_empty() {
            0
        } else {
            self.by_key.get(&key).copied().unwrap_or(0)
        }
    }
}

/// `buildGameLogSessionDurationDetails`.
pub fn build_durations(rows: &[DurationRow]) -> Durations {
    let mut by_key: HashMap<String, i64> = HashMap::new();
    for row in rows {
        let key = player_key(&row.user_id, &row.display_name);
        if key.is_empty() || row.time <= 0 {
            continue;
        }
        *by_key.entry(key).or_insert(0) += row.time;
    }
    let max_ms = by_key.values().copied().max().unwrap_or(0).max(0);
    Durations { by_key, max_ms }
}

/// `buildSessionCounts`: distinct players and played videos.
pub fn session_counts(session: &SessionDto) -> (usize, i64) {
    let mut players: HashSet<String> = HashSet::new();
    let mut videos = 0;
    let mut add = |user_id: &str, name: &str| {
        let id = if user_id.is_empty() { name } else { user_id };
        if !id.is_empty() {
            players.insert(id.to_string());
        }
    };
    for row in &session.player_duration_rows {
        add(&row.user_id, &row.display_name);
    }
    for event in &session.events {
        if event.kind == "VideoPlay" {
            videos += event.play_count.unwrap_or(1).max(1);
            continue;
        }
        add(
            event.user_id.as_deref().unwrap_or(""),
            event.display_name.as_deref().unwrap_or(""),
        );
        for member in event.members.iter().flatten() {
            add(&member.user_id, &member.display_name);
        }
    }
    (players.len(), videos)
}

/// What `collectGameLogSessionFriends` yields.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionFriend {
    pub user_id: String,
    pub display_name: String,
    pub is_favorite: bool,
}

/// `collectGameLogSessionFriends`: friends seen in the session, favourites
/// first.
pub fn session_friends(
    events: &[Event],
    favorites: &HashSet<String>,
    friends: &HashSet<String>,
) -> Vec<SessionFriend> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<SessionFriend> = Vec::new();
    for event in events {
        let members: Vec<(String, String)> = match &event.members {
            Some(m) if !m.is_empty() => m
                .iter()
                .map(|m| (m.user_id.trim().to_string(), m.display_name.clone()))
                .collect(),
            _ => vec![(
                event.user_id.as_deref().unwrap_or("").trim().to_string(),
                event.display_name.clone().unwrap_or_default(),
            )],
        };
        for (user_id, name) in members {
            if user_id.is_empty() || !friends.contains(&user_id) || !seen.insert(user_id.clone()) {
                continue;
            }
            out.push(SessionFriend {
                is_favorite: favorites.contains(&user_id),
                user_id,
                display_name: name,
            });
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.is_favorite));
    out
}

/// `resolveGameLogPageSize`: a size from `sizes`, the nearest to the
/// candidate when it is not one.
pub fn resolve_page_size(candidate: i64, sizes: &[usize], fallback: usize) -> usize {
    let first = sizes.first().copied().unwrap_or(DEFAULT_PAGE_SIZES[0]);
    let nearest = |value: usize| {
        sizes
            .iter()
            .copied()
            .reduce(|prev, size| {
                if size.abs_diff(value) < prev.abs_diff(value) {
                    size
                } else {
                    prev
                }
            })
            .unwrap_or(first)
    };
    if candidate > 0 {
        let c = candidate as usize;
        return if sizes.contains(&c) { c } else { nearest(c) };
    }
    if sizes.contains(&fallback) {
        fallback
    } else {
        nearest(fallback)
    }
}

/// `sanitizeGameLogPageSizes`.
pub fn sanitize_page_sizes(values: &[i64]) -> Vec<usize> {
    let mut sizes: Vec<usize> = values
        .iter()
        .filter(|n| **n > 0 && **n <= 1000)
        .map(|n| *n as usize)
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        DEFAULT_PAGE_SIZES.to_vec()
    } else {
        sizes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str) -> GameLogRowOutput {
        GameLogRowOutput {
            r#type: kind.into(),
            ..Default::default()
        }
    }

    #[test]
    fn details_follow_the_row_type() {
        let mut r = row("VideoPlay");
        r.video_id = Some("YouTube".into());
        r.video_name = Some("Song".into());
        assert_eq!(describe_detail(&r), "YouTube: Song");
        let mut r = row("Location");
        r.location = Some("wrld_x:1".into());
        assert_eq!(describe_detail(&r), "wrld_x:1");
        r.world_name = Some("Home".into());
        assert_eq!(describe_detail(&r), "Home");
        assert_eq!(describe_detail(&row("OnPlayerJoined")), "");
    }

    #[test]
    fn external_targets_skip_local_media() {
        assert_eq!(
            external_target_of("VideoPlay", "LSMedia", "a", "http://x", ""),
            ""
        );
        assert_eq!(
            external_target_of("VideoPlay", "YouTube", "a", "http://x", ""),
            "http://x"
        );
        assert_eq!(
            external_target_of("ImageLoad", "", "", "", "http://i"),
            "http://i"
        );
    }

    #[test]
    fn deleting_is_for_logged_things_only() {
        assert!(!can_delete(&row("Location")));
        assert!(can_delete(&row("Event")));
        assert!(!can_delete(&row("")));
    }

    #[test]
    fn durations_sum_per_player() {
        let rows = vec![
            DurationRow {
                display_name: "a".into(),
                user_id: "usr_1".into(),
                time: 10,
            },
            DurationRow {
                display_name: "A".into(),
                user_id: "usr_1".into(),
                time: 5,
            },
            DurationRow {
                display_name: "bob".into(),
                user_id: String::new(),
                time: 7,
            },
        ];
        let d = build_durations(&rows);
        assert_eq!(d.of("usr_1", ""), 15);
        assert_eq!(d.of("", "BOB"), 7);
        assert_eq!(d.max_ms, 15);
    }

    #[test]
    fn page_sizes_snap_to_the_nearest() {
        let sizes = DEFAULT_PAGE_SIZES.to_vec();
        assert_eq!(resolve_page_size(30, &sizes, 15), 25);
        assert_eq!(resolve_page_size(0, &sizes, 15), 15);
        assert_eq!(sanitize_page_sizes(&[]), DEFAULT_PAGE_SIZES.to_vec());
    }
}
