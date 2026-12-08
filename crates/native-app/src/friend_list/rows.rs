//! The friend list's rows (`friendListRows.ts`, `friendListDisplay.ts`,
//! `useFriendListRows`, `friendStats.ts`): a roster friend with the record
//! fields, bio, stats and mutual counts the columns read, the search over
//! them and the status ranking.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::roster::{Friend, Kind, Presence, Section, Trust};

/// `FRIEND_LIST_DEFAULT_SEARCH_FILTER_IDS`.
const DEFAULT_SEARCH_FILTERS: [&str; 6] = ["displayName", "rank", "status", "note", "memo", "bio"];

/// A friend as the table shows it (`FriendListRow`).
#[derive(Clone, Debug, Default)]
pub struct FriendRow {
    pub id: String,
    pub display_name: String,
    pub username: String,
    pub status: String,
    pub status_description: String,
    pub icon_url: String,
    pub presence: Option<Presence>,
    /// `$friendNumber`.
    pub friend_number: i64,
    /// `$trustLevel`, `$trustClass` and `$trustSortNum`.
    pub trust_level: String,
    pub trust_class: String,
    pub trust: Option<Trust>,
    pub trust_sort: f64,
    pub languages: Vec<(String, String)>,
    pub bio: String,
    pub bio_links: Vec<String>,
    /// The VRChat note and the local memo on the record.
    pub note: String,
    pub memo: String,
    pub date_joined: String,
    pub last_activity: String,
    pub last_login: String,
    /// `$joinCount`, `$lastSeen`, `$timeSpent`.
    pub join_count: i64,
    pub last_seen: String,
    pub time_spent: i64,
    /// `$mutualCount`, `$mutualOptedOut`.
    pub mutual_count: i64,
    pub mutual_opted_out: bool,
}

impl FriendRow {
    /// `normalizeFriendListId`.
    pub fn key(&self) -> String {
        normalize_id(&self.id)
    }

    /// The name `aria-label`s and the user dialog use: display name, else
    /// username.
    pub fn title(&self) -> String {
        let name = normalize_id(&self.display_name);
        if name.is_empty() {
            normalize_id(&self.username)
        } else {
            name
        }
    }
}

/// `normalizeFriendListId`.
pub fn normalize_id(value: &str) -> String {
    value.trim().to_string()
}

/// The record fields the roster's `Friend` does not keep: read from the
/// friend baseline's record.
#[derive(Clone, Debug, Default)]
pub struct Extra {
    pub friend_number: i64,
    pub trust_level: String,
    pub trust_class: String,
    pub trust_sort: Option<f64>,
    pub languages: Vec<(String, String)>,
    pub bio: String,
    pub bio_links: Vec<String>,
    pub note: String,
    pub memo: String,
    pub date_joined: String,
}

fn text_of(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn strings_of(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `parseListNumber`: the leading integer of the value, else 0.
pub fn parse_list_number(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n
            .as_i64()
            .unwrap_or_else(|| n.as_f64().unwrap_or(0.) as i64),
        Value::String(s) => parse_leading_int(s),
        _ => 0,
    }
}

/// `Number.parseInt(text, 10) || 0`.
fn parse_leading_int(text: &str) -> i64 {
    let text = text.trim();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i64>().map_or(0, |n| n * sign)
}

/// `normalizeProfileLanguageRows`: `$languages`, `languages`, then the
/// `language_*` tags, as key and display name.
pub fn language_rows(profile: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |entry: &Value| {
        let raw = match entry {
            Value::String(text) => text.as_str(),
            Value::Object(_) => ["key", "id", "value", "label", "name"]
                .into_iter()
                .map(|k| entry.get(k).and_then(Value::as_str).unwrap_or(""))
                .find(|v| !v.trim().is_empty())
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
                .map(|k| entry.get(k).and_then(Value::as_str).unwrap_or("").trim())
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

impl Extra {
    pub fn from_record(record: &Value) -> Self {
        let number = record
            .get("$friendNumber")
            .filter(|v| !v.is_null())
            .or_else(|| record.get("friendNumber"))
            .map(parse_list_number)
            .unwrap_or(0);
        let memo = {
            let memo = text_of(record, "memo");
            if memo.is_empty() {
                text_of(record, "$memo")
            } else {
                memo
            }
        };
        Self {
            friend_number: number,
            trust_level: text_of(record, "$trustLevel"),
            trust_class: text_of(record, "$trustClass"),
            trust_sort: record.get("$trustSortNum").map(|v| match v {
                Value::Number(n) => n.as_f64().unwrap_or(0.),
                Value::String(s) => parse_leading_int(s) as f64,
                _ => 0.,
            }),
            languages: language_rows(record),
            bio: text_of(record, "bio"),
            bio_links: strings_of(record, "bioLinks"),
            note: text_of(record, "note"),
            memo,
            date_joined: text_of(record, "date_joined"),
        }
    }
}

/// `friendStats`: the join count, last seen and time together, and the
/// mutual count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub join_count: i64,
    pub last_seen: String,
    pub time_spent: i64,
    pub mutual_count: i64,
    pub mutual_opted_out: bool,
}

/// `FriendUserStatsRow`.
#[derive(Clone, Debug, Default)]
pub struct UserStatsRow {
    pub user_id: String,
    pub display_name: String,
    pub last_seen: String,
    pub time_spent: i64,
    pub join_count: i64,
}

/// What `aggregateFriendUserStats` makes of one friend.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserStats {
    pub last_seen: String,
    pub time_spent: i64,
    pub join_count: i64,
}

fn parse_date(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// `aggregateFriendUserStats`: the stats rows by user id, a row without an
/// id taking the one its display name belongs to.
pub fn aggregate_user_stats(
    rows: &[UserStatsRow],
    friends: &[(String, String)],
) -> HashMap<String, UserStats> {
    let mut data_by_name: HashMap<String, String> = HashMap::new();
    let mut friends_by_name: HashMap<String, String> = HashMap::new();
    let mut by_id: HashMap<String, UserStats> = HashMap::new();
    for row in rows {
        let name = row.display_name.trim();
        let id = row.user_id.trim();
        if !name.is_empty() && !id.is_empty() {
            data_by_name.insert(name.to_string(), id.to_string());
        }
    }
    for (id, name) in friends {
        let (name, id) = (name.trim(), id.trim());
        if !name.is_empty() && !id.is_empty() {
            friends_by_name.insert(name.to_string(), id.to_string());
        }
    }
    for row in rows {
        let name = row.display_name.trim();
        let id = [
            row.user_id.trim(),
            data_by_name.get(name).map_or("", String::as_str),
            friends_by_name.get(name).map_or("", String::as_str),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
        if id.is_empty() {
            continue;
        }
        match by_id.get_mut(&id) {
            None => {
                by_id.insert(
                    id,
                    UserStats {
                        last_seen: row.last_seen.clone(),
                        time_spent: row.time_spent,
                        join_count: row.join_count,
                    },
                );
            }
            Some(current) => {
                if let (Some(new), Some(old)) =
                    (parse_date(&row.last_seen), parse_date(&current.last_seen))
                {
                    if new > old {
                        current.last_seen = row.last_seen.clone();
                    }
                }
                current.time_spent += row.time_spent;
                current.join_count += row.join_count;
            }
        }
    }
    by_id
}

/// The bio of `appFriendProfileBioList`.
#[derive(Clone, Debug, Default)]
pub struct Bio {
    pub bio: String,
    pub bio_links: Vec<String>,
}

/// The data a row is built from beside the roster friend.
#[derive(Default)]
pub struct Sources {
    pub extras: HashMap<String, Extra>,
    pub stats: HashMap<String, Stats>,
    pub bios: HashMap<String, Bio>,
}

/// The trust sort number of a trust without a record (`$trustSortNum`).
fn trust_sort_of(trust: Trust) -> f64 {
    match trust {
        Trust::Untrusted => 0.,
        Trust::Basic => 1.,
        Trust::Known => 2.,
        Trust::Trusted => 3.,
        Trust::Veteran => 4.,
        Trust::Vip => 5.,
        Trust::Troll => -1.,
    }
}

/// `useFriendListRows`' `rosterRows`: the friend with its record fields,
/// profile bio and stats.
pub fn build_row(friend: &Friend, sources: &Sources) -> FriendRow {
    let extra = sources.extras.get(&friend.id);
    let bio = sources.bios.get(&friend.id);
    let stats = sources.stats.get(&friend.id);
    let record = extra.cloned().unwrap_or_default();
    let trust_class = if record.trust_class.is_empty() {
        format!("x-tag-{}", friend.trust.key())
    } else {
        record.trust_class.clone()
    };
    FriendRow {
        id: friend.id.clone(),
        display_name: friend.display_name.clone(),
        username: friend.username.clone(),
        status: friend.status.clone(),
        status_description: friend.status_description.clone(),
        icon_url: friend.icon_url.clone(),
        presence: Some(friend.presence.clone()),
        friend_number: record.friend_number,
        trust_level: record.trust_level,
        trust_class,
        trust: Some(friend.trust),
        trust_sort: record
            .trust_sort
            .unwrap_or_else(|| trust_sort_of(friend.trust)),
        languages: record.languages,
        bio: bio.map_or(record.bio.clone(), |b| b.bio.clone()),
        bio_links: bio.map_or(record.bio_links.clone(), |b| b.bio_links.clone()),
        note: record.note,
        memo: record.memo,
        date_joined: record.date_joined,
        last_activity: friend.last_activity.clone(),
        last_login: friend.last_login.clone(),
        join_count: stats.map_or(0, |s| s.join_count),
        last_seen: stats.map_or(String::new(), |s| s.last_seen.clone()),
        time_spent: stats.map_or(0, |s| s.time_spent),
        mutual_count: stats.map_or(0, |s| s.mutual_count),
        mutual_opted_out: stats.is_some_and(|s| s.mutual_opted_out),
    }
}

// ------------------------------------------------------------------ Status

/// `userStatusSortRank` of a row: join me, active (online), ask me, busy,
/// other, offline.
pub fn status_sort_rank(row: &FriendRow) -> u8 {
    let status = crate::roster::status_of(&row.status);
    let kind = row.presence.as_ref().map(|p| p.kind);
    if matches!(kind, Some(Kind::Offline) | Some(Kind::PendingOffline)) || status == "offline" {
        return 5;
    }
    match status {
        "join me" => 0,
        "ask me" => 2,
        "busy" => 3,
        _ => match kind {
            Some(Kind::Active) => 4,
            Some(_) => 1,
            None => 4,
        },
    }
}

/// `resolveFriendStatusMeta().label`: the status text.
pub fn status_label(row: &FriendRow) -> String {
    row.status_description.trim().to_string()
}

/// `presenceSection` as the search matches it.
fn section_name(presence: &Presence) -> &'static str {
    match presence.section() {
        Section::Online => "online",
        Section::Active => "active",
        Section::Offline => "offline",
    }
}

// ------------------------------------------------------------------ Search

/// `removeWhitespace`.
fn remove_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `matchesFriendListSearch`.
pub fn matches_search(
    friend: &FriendRow,
    query: &str,
    active_filters: &HashSet<String>,
    memos: &HashMap<String, String>,
    notes: &HashMap<String, String>,
) -> bool {
    if query.is_empty() {
        return true;
    }
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    let has = |id: &str| {
        if active_filters.is_empty() {
            DEFAULT_SEARCH_FILTERS.contains(&id)
        } else {
            active_filters.contains(id)
        }
    };
    let lowered = query.to_lowercase();
    let cleaned = remove_whitespace(&lowered);
    let uppercase = query.to_uppercase();
    let id = normalize_id(&friend.id);

    if has("displayName") {
        let condensed = remove_whitespace(&friend.display_name).to_lowercase();
        let normalized =
            crate::confusables::remove_confusables(&friend.display_name).to_lowercase();
        if condensed.contains(&cleaned) || normalized.contains(&cleaned) {
            return true;
        }
    }
    if has("username") && friend.username.to_lowercase().contains(&lowered) {
        return true;
    }
    if has("rank") && friend.trust_level.to_uppercase().contains(&uppercase) {
        return true;
    }
    if has("status") {
        let section = friend.presence.as_ref().map_or("", section_name);
        let text = format!(
            "{} {} {}",
            friend.status_description, friend.status, section
        )
        .to_lowercase();
        if text.contains(&lowered) {
            return true;
        }
    }
    if has("note") {
        let note = notes
            .get(&id)
            .filter(|n| !n.is_empty())
            .unwrap_or(&friend.note);
        if note.to_lowercase().contains(&lowered) {
            return true;
        }
    }
    if has("memo") {
        let memo = memos
            .get(&id)
            .filter(|n| !n.is_empty())
            .unwrap_or(&friend.memo);
        if memo.to_lowercase().contains(&lowered) {
            return true;
        }
    }
    if has("bio") {
        let bio = vrcx_0_core::entity_profile::replace_bio_symbols(&friend.bio);
        if std::iter::once(bio.as_str())
            .chain(friend.bio_links.iter().map(String::as_str))
            .any(|text| text.to_lowercase().contains(&lowered))
        {
            return true;
        }
    }
    false
}

/// `filterFriendListRows`.
pub fn filter_rows(
    roster: &[FriendRow],
    favorites_only: bool,
    favorites: &HashSet<String>,
    query: &str,
    active_filters: &HashSet<String>,
    memos: &HashMap<String, String>,
    notes: &HashMap<String, String>,
) -> Vec<FriendRow> {
    roster
        .iter()
        .filter(|friend| {
            if favorites_only && !favorites.contains(&normalize_id(&friend.id)) {
                return false;
            }
            matches_search(friend, query, active_filters, memos, notes)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::Presence;

    fn friend() -> FriendRow {
        FriendRow {
            id: "usr_friend".into(),
            display_name: "\u{ff21}\u{ff4c}\u{ff49}\u{ff43}\u{ff45} Star".into(),
            username: "alice_user".into(),
            trust_level: "Trusted".into(),
            status_description: "Working on avatars".into(),
            status: "active".into(),
            note: "old note".into(),
            memo: "local memo".into(),
            ..Default::default()
        }
    }

    fn filters(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn online() -> Presence {
        Presence {
            kind: Kind::Online,
            location: None,
            traveling_to: None,
            online_since_ms: None,
        }
    }

    #[test]
    fn matches_friends_by_the_search_filters_users_toggle() {
        let memos: HashMap<String, String> = [("usr_friend".into(), "raid buddy".into())].into();
        let notes: HashMap<String, String> = [("usr_friend".into(), "met at event".into())].into();
        let f = friend();
        let m = |q: &str, ids: &[&str]| matches_search(&f, q, &filters(ids), &memos, &notes);
        assert!(m("AliceStar", &[]));
        assert!(m("alice_user", &["username"]));
        assert!(m("trusted", &["rank"]));
        assert!(m("avatars", &["status"]));
        assert!(m("event", &["note"]));
        assert!(m("raid", &["memo"]));
        assert!(!m("missing", &["displayName"]));

        let pending = FriendRow {
            presence: Some(Presence {
                kind: Kind::PendingOffline,
                ..online()
            }),
            ..friend()
        };
        assert!(matches_search(
            &pending,
            "online",
            &filters(&["status"]),
            &memos,
            &notes
        ));
        let active = FriendRow {
            presence: Some(Presence {
                kind: Kind::Active,
                ..online()
            }),
            ..friend()
        };
        assert!(!matches_search(
            &active,
            "online",
            &filters(&["status"]),
            &memos,
            &notes
        ));
    }

    #[test]
    fn searches_bio_text_and_links_by_default() {
        let f = FriendRow {
            id: "usr_friend".into(),
            display_name: "Alice".into(),
            bio: "Weekend DJ \u{ff20} Club\u{2f8} Nova".into(),
            bio_links: vec!["https://twitter.com/alice_vr".into()],
            ..Default::default()
        };
        let empty = HashMap::new();
        let m = |q: &str, ids: &[&str]| matches_search(&f, q, &filters(ids), &empty, &empty);
        assert!(m("dj", &[]));
        assert!(m("@ club: nova", &["bio"]));
        assert!(m("twitter.com/alice", &["bio"]));
        assert!(!m("dj", &["displayName"]));
    }

    #[test]
    fn favorites_only_and_search_combine() {
        let row = |id: &str, name: &str, status: &str| FriendRow {
            id: id.into(),
            display_name: name.into(),
            status_description: status.into(),
            ..Default::default()
        };
        let rows = [
            row("usr_1", "Ava", "Quest worlds"),
            row("usr_2", "Ben", "Desktop worlds"),
            row("usr_3", "Cara", "Quest worlds"),
        ];
        let favorites = filters(&["usr_1", "usr_3"]);
        let empty = HashMap::new();
        let ids = |q: &str, scope: &[&str]| -> Vec<String> {
            filter_rows(&rows, true, &favorites, q, &filters(scope), &empty, &empty)
                .into_iter()
                .map(|r| r.id)
                .collect()
        };
        assert_eq!(ids("quest", &["status"]), ["usr_1", "usr_3"]);
        assert!(ids("ben", &["displayName"]).is_empty());
    }

    #[test]
    fn ids_and_friend_numbers_read_as_users_see_them() {
        assert_eq!(normalize_id(" usr_1 "), "usr_1");
        assert_eq!(parse_list_number(&Value::String("12".into())), 12);
        assert_eq!(parse_list_number(&serde_json::json!(7)), 7);
        assert_eq!(parse_list_number(&Value::Null), 0);
        let extra = Extra::from_record(&serde_json::json!({ "friendNumber": "7" }));
        assert_eq!(extra.friend_number, 7);
        let extra = Extra::from_record(&serde_json::json!({ "$friendNumber": 12 }));
        assert_eq!(extra.friend_number, 12);
    }

    #[test]
    fn status_ranks_join_me_active_ask_me_busy_then_offline() {
        let row = |status: &str, kind: Kind| FriendRow {
            status: status.into(),
            presence: Some(Presence { kind, ..online() }),
            ..Default::default()
        };
        let ranks: Vec<u8> = [
            row("join me", Kind::Online),
            row("active", Kind::Online),
            row("ask me", Kind::Online),
            row("busy", Kind::Online),
            row("active", Kind::Offline),
        ]
        .iter()
        .map(status_sort_rank)
        .collect();
        let mut sorted = ranks.clone();
        sorted.sort_unstable();
        assert_eq!(ranks, sorted);
        assert_eq!(ranks.iter().collect::<HashSet<_>>().len(), ranks.len());
    }

    #[test]
    fn status_label_is_the_description() {
        let row = FriendRow {
            status: "busy".into(),
            status_description: " Do not disturb ".into(),
            ..Default::default()
        };
        assert_eq!(status_label(&row), "Do not disturb");
        assert_eq!(status_label(&FriendRow::default()), "");
    }

    #[test]
    fn stats_aggregate_by_id_then_display_name() {
        let row = |id: &str, name: &str, seen: &str, spent: i64, joins: i64| UserStatsRow {
            user_id: id.into(),
            display_name: name.into(),
            last_seen: seen.into(),
            time_spent: spent,
            join_count: joins,
        };
        let rows = [
            row("usr_a", "Ann", "2026-01-01T00:00:00Z", 10, 1),
            row("", "Ann", "2026-02-01T00:00:00Z", 5, 2),
            row("", "Bob", "2026-01-05T00:00:00Z", 7, 1),
            row("", "Nobody", "2026-01-05T00:00:00Z", 7, 1),
        ];
        let friends = [
            ("usr_a".to_string(), "Ann".to_string()),
            ("usr_b".to_string(), "Bob".to_string()),
        ];
        let stats = aggregate_user_stats(&rows, &friends);
        assert_eq!(
            stats["usr_a"],
            UserStats {
                last_seen: "2026-02-01T00:00:00Z".into(),
                time_spent: 15,
                join_count: 3
            }
        );
        assert_eq!(stats["usr_b"].time_spent, 7);
        assert_eq!(stats.len(), 2);
    }

    #[test]
    fn languages_come_from_fields_then_tags() {
        let rows = language_rows(&serde_json::json!({
            "$languages": ["en"],
            "tags": ["language_ja", "system_trust_known", "language_en"]
        }));
        let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["en", "ja"]);
    }
}
