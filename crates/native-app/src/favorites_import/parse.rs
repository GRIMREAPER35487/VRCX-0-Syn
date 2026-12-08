//! The pure parts of the favorites import page: which ids a pasted text
//! holds (`favoriteImportService`'s `TYPE_CONFIG` regexes), how a hydrated
//! row is named, detailed and pictured (`FavoriteImportPage`), the error
//! text, the group choices and the import target.

use std::collections::HashSet;

use serde_json::{json, Value};

/// `FavoriteEntityKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Friend,
    World,
    Avatar,
}

impl Kind {
    /// `normalizeKind`.
    pub fn parse(value: &str) -> Option<Kind> {
        match value {
            "friend" => Some(Kind::Friend),
            "world" => Some(Kind::World),
            "avatar" => Some(Kind::Avatar),
            _ => None,
        }
    }

    /// The kind as the backend and the translation keys spell it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Friend => "friend",
            Kind::World => "world",
            Kind::Avatar => "avatar",
        }
    }

    /// `TYPE_CONFIG[type].label`.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Friend => "Friend",
            Kind::World => "World",
            Kind::Avatar => "Avatar",
        }
    }

    /// The id's prefix (`usr_`, `wrld_`, `avtr_`).
    fn prefix(self) -> &'static str {
        match self {
            Kind::Friend => "usr_",
            Kind::World => "wrld_",
            Kind::Avatar => "avtr_",
        }
    }

    /// `BACK_ROUTE`: the nav key and the title's translation key.
    pub fn back_route(self) -> (&'static str, &'static str) {
        match self {
            Kind::World => ("favorite-worlds", "app.routes.favorite_worlds"),
            Kind::Avatar => ("favorite-avatars", "app.routes.favorite_avatars"),
            Kind::Friend => ("favorite-friends", "app.routes.favorite_friends"),
        }
    }

    /// The favourites baseline's list of remote groups.
    pub fn groups_key(self) -> &'static str {
        match self {
            Kind::Friend => "favoriteFriendGroups",
            Kind::Avatar => "favoriteAvatarGroups",
            Kind::World => "favoriteWorldGroups",
        }
    }
}

// ------------------------------------------------------------------- Ids

/// `[0-9A-Fa-f]{8}-(?:[0-9A-Fa-f]{4}-){3}[0-9A-Fa-f]{12}` at the start of
/// `text`: the length of the match.
fn uuid_len(text: &[u8]) -> Option<usize> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let mut at = 0;
    for (i, len) in GROUPS.iter().enumerate() {
        if i > 0 {
            if text.get(at) != Some(&b'-') {
                return None;
            }
            at += 1;
        }
        let part = text.get(at..at + len)?;
        if !part.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        at += len;
    }
    Some(at)
}

/// `extractIds`: every id of `kind` in `input` (the regex's global matches,
/// which do not overlap), without repeats, in order of appearance.
pub fn extract_ids(kind: Kind, input: &str) -> Vec<String> {
    let prefix = kind.prefix();
    let bytes = input.as_bytes();
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    let mut from = 0;
    while let Some(found) = input[from..].find(prefix) {
        let start = from + found;
        let body = start + prefix.len();
        match uuid_len(&bytes[body..]) {
            Some(len) => {
                let id = &input[start..body + len];
                if seen.insert(id) {
                    ids.push(id.to_string());
                }
                from = body + len;
            }
            None => from = start + 1,
        }
    }
    ids
}

/// `detectedCount`: the distinct ids in the text that no row holds yet.
pub fn detected_count(kind: Kind, input: &str, row_ids: &[&str]) -> usize {
    extract_ids(kind, input)
        .iter()
        .filter(|id| !row_ids.contains(&id.as_str()))
        .count()
}

// ------------------------------------------------------------------ Rows

/// `rowText`.
fn row_text(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string(),
    }
}

fn first_text(row: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| row_text(row, key))
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

/// `getRowName`.
pub fn row_name(kind: Kind, row: &Value, id: &str) -> String {
    let name = if kind == Kind::Friend {
        first_text(row, &["displayName", "username"])
    } else {
        row_text(row, "name")
    };
    if name.is_empty() {
        id.to_string()
    } else {
        name
    }
}

/// `getRowDetail`.
pub fn row_detail(kind: Kind, row: &Value) -> String {
    if kind == Kind::Friend {
        first_text(row, &["statusDescription", "status", "username"])
    } else {
        first_text(row, &["authorName", "authorId"])
    }
}

/// `getRowImage`.
pub fn row_image(row: &Value) -> String {
    first_text(row, &["thumbnailImageUrl", "imageUrl", "iconUrl"])
}

/// `buildError`: the subject line, the message and a blank line.
pub fn build_error(kind: Kind, id: &str, message: &str) -> String {
    let subject = if id.is_empty() {
        kind.label().to_string()
    } else {
        format!("{}Id: {id}", kind.label())
    };
    format!("{subject}\n{message}\n\n")
}

// ---------------------------------------------------------------- Groups

/// One VRChat favourite group of the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteGroup {
    pub key: String,
    pub name: String,
    pub display_name: String,
    /// `group.type` (`friend`, `avatar`, `world`, `vrcPlusWorld`).
    pub kind: String,
    pub count: Option<i64>,
    pub capacity: Option<i64>,
}

impl RemoteGroup {
    /// The select's label: `${displayName || name} (${count}/${capacity})`.
    pub fn label(&self) -> String {
        let name = if self.display_name.is_empty() {
            &self.name
        } else {
            &self.display_name
        };
        match (self.count, self.capacity) {
            (Some(count), Some(capacity)) => format!("{name} ({count}/{capacity})"),
            (None, Some(capacity)) => format!("{name} (0/{capacity})"),
            (Some(count), None) => format!("{name} ({count})"),
            (None, None) => name.clone(),
        }
    }

    /// `disabled`: the group is full.
    pub fn full(&self) -> bool {
        matches!((self.count, self.capacity), (Some(c), Some(cap)) if c >= cap)
    }
}

fn json_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// `favoriteXGroups` of the baseline snapshot, each group's count taken from
/// the remote records' `$groupKey` (`recomputeGroupCounts`).
pub fn remote_groups(snapshot: &Value, kind: Kind) -> Vec<RemoteGroup> {
    let mut counts = std::collections::HashMap::<String, i64>::new();
    if let Some(records) = snapshot
        .get("remoteFavoritesById")
        .and_then(Value::as_object)
    {
        for record in records.values() {
            let key = json_text(record.get("$groupKey"));
            if !key.is_empty() {
                *counts.entry(key).or_default() += 1;
            }
        }
    }
    snapshot
        .get(kind.groups_key())
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .map(|group| {
                    let key = json_text(group.get("key"));
                    let count = if counts.is_empty() {
                        group.get("count").and_then(Value::as_i64)
                    } else {
                        Some(counts.get(&key).copied().unwrap_or(0))
                    };
                    RemoteGroup {
                        name: json_text(group.get("name")),
                        display_name: json_text(group.get("displayName")),
                        kind: json_text(group.get("type")),
                        count,
                        capacity: group.get("capacity").and_then(Value::as_i64),
                        key,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `normalizeFavoriteType`: the group's type when it is a favourite type,
/// else the page's kind.
pub fn favorite_type(group_type: &str, kind: Kind) -> &str {
    match group_type {
        "avatar" | "world" | "vrcPlusWorld" | "friend" => group_type,
        _ => kind.name(),
    }
}

/// The `FavoriteImportTarget` of `importFavoriteImportRows`: the chosen
/// remote group when it exists, else the chosen local group, else none.
pub fn import_target(
    kind: Kind,
    remote_name: &str,
    remote_groups: &[RemoteGroup],
    local_group: Option<i64>,
) -> Option<Value> {
    let remote = (!remote_name.is_empty())
        .then(|| remote_groups.iter().find(|g| g.name == remote_name))
        .flatten();
    if let Some(group) = remote {
        return Some(json!({
            "location": "remote",
            "group": group.name,
            "favoriteType": favorite_type(&group.kind, kind),
        }));
    }
    local_group.map(|id| {
        json!({
            "location": "local",
            "group": id.to_string(),
            "favoriteType": Value::Null,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVATAR: &str = "avtr_0a1b2c3d-1234-5678-9abc-def012345678";
    const AVATAR_B: &str = "avtr_FFFFFFFF-0000-0000-0000-000000000001";
    const WORLD: &str = "wrld_0a1b2c3d-1234-5678-9abc-def012345678";
    const USER: &str = "usr_0a1b2c3d-1234-5678-9abc-def012345678";

    #[test]
    fn kinds_parse_only_the_three_names() {
        assert_eq!(Kind::parse("world"), Some(Kind::World));
        assert_eq!(Kind::parse("friend"), Some(Kind::Friend));
        assert_eq!(Kind::parse("avatar"), Some(Kind::Avatar));
        assert_eq!(Kind::parse("group"), None);
        assert_eq!(Kind::parse(""), None);
    }

    #[test]
    fn ids_are_found_in_any_text_and_deduplicated() {
        let text = format!("{AVATAR}, junk\n{AVATAR_B};{AVATAR} {WORLD} {USER}");
        assert_eq!(extract_ids(Kind::Avatar, &text), [AVATAR, AVATAR_B]);
        assert_eq!(extract_ids(Kind::World, &text), [WORLD]);
        assert_eq!(extract_ids(Kind::Friend, &text), [USER]);
    }

    #[test]
    fn malformed_ids_are_skipped() {
        // Too short, a non-hex digit, wrong dashes.
        let text = "avtr_0a1b2c3d-1234-5678-9abc-def01234567 \
                    avtr_0a1b2c3d-1234-5678-9abc-def01234567g \
                    avtr_0a1b2c3d_1234-5678-9abc-def012345678";
        assert!(extract_ids(Kind::Avatar, text).is_empty());
        assert!(extract_ids(Kind::Avatar, "").is_empty());
    }

    #[test]
    fn an_id_inside_a_longer_word_still_matches() {
        let text = format!("x{AVATAR}y");
        assert_eq!(extract_ids(Kind::Avatar, &text), [AVATAR]);
    }

    #[test]
    fn a_failed_prefix_does_not_hide_a_later_id() {
        let text = format!("avtr_avtr_nope {AVATAR}");
        assert_eq!(extract_ids(Kind::Avatar, &text), [AVATAR]);
    }

    #[test]
    fn detected_count_leaves_out_rows_already_listed() {
        let text = format!("{AVATAR} {AVATAR_B}");
        assert_eq!(detected_count(Kind::Avatar, &text, &[]), 2);
        assert_eq!(detected_count(Kind::Avatar, &text, &[AVATAR]), 1);
        assert_eq!(detected_count(Kind::Avatar, &text, &[AVATAR, AVATAR_B]), 0);
    }

    #[test]
    fn rows_are_named_detailed_and_pictured() {
        let friend = json!({ "displayName": "", "username": "alice", "status": "busy" });
        assert_eq!(row_name(Kind::Friend, &friend, "usr_1"), "alice");
        assert_eq!(row_detail(Kind::Friend, &friend), "busy");
        let friend = json!({ "statusDescription": "hi", "status": "busy" });
        assert_eq!(row_detail(Kind::Friend, &friend), "hi");
        assert_eq!(row_name(Kind::Friend, &friend, "usr_1"), "usr_1");

        let world = json!({ "name": "Home", "authorName": "", "authorId": "usr_9",
            "thumbnailImageUrl": "", "imageUrl": "http://x/i.png" });
        assert_eq!(row_name(Kind::World, &world, "wrld_1"), "Home");
        assert_eq!(row_detail(Kind::World, &world), "usr_9");
        assert_eq!(row_image(&world), "http://x/i.png");
        assert_eq!(row_name(Kind::Avatar, &json!({}), "avtr_1"), "avtr_1");
        assert_eq!(row_image(&json!({})), "");
    }

    #[test]
    fn errors_name_the_entity() {
        assert_eq!(
            build_error(Kind::World, "wrld_1", "Not found"),
            "WorldId: wrld_1\nNot found\n\n"
        );
        assert_eq!(build_error(Kind::Avatar, "", "Boom"), "Avatar\nBoom\n\n");
    }

    fn snapshot() -> Value {
        json!({
            "favoriteWorldGroups": [
                { "key": "world:worlds1", "name": "worlds1", "displayName": "Cozy",
                  "type": "world", "capacity": 2 },
                { "key": "vrcPlusWorld:vrcPlusWorld1", "name": "vrcPlusWorld1",
                  "type": "vrcPlusWorld", "capacity": 100 },
            ],
            "remoteFavoritesById": {
                "fvrt_1": { "$groupKey": "world:worlds1" },
                "fvrt_2": { "$groupKey": "world:worlds1" },
            },
        })
    }

    #[test]
    fn remote_groups_count_their_records() {
        let groups = remote_groups(&snapshot(), Kind::World);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].label(), "Cozy (2/2)");
        assert!(groups[0].full());
        assert_eq!(groups[1].label(), "vrcPlusWorld1 (0/100)");
        assert!(!groups[1].full());
        assert!(remote_groups(&snapshot(), Kind::Friend).is_empty());
    }

    #[test]
    fn the_import_target_prefers_the_remote_group() {
        let groups = remote_groups(&snapshot(), Kind::World);
        let target = import_target(Kind::World, "vrcPlusWorld1", &groups, Some(7)).unwrap();
        assert_eq!(
            target,
            json!({ "location": "remote", "group": "vrcPlusWorld1",
                "favoriteType": "vrcPlusWorld" })
        );
        let local = import_target(Kind::World, "", &groups, Some(7)).unwrap();
        assert_eq!(
            local,
            json!({ "location": "local", "group": "7", "favoriteType": null })
        );
        // A remote name that is not a group falls back to the local one.
        assert!(import_target(Kind::World, "gone", &groups, Some(7)).is_some());
        assert!(import_target(Kind::World, "gone", &groups, None).is_none());
        assert!(import_target(Kind::World, "", &groups, None).is_none());
    }

    #[test]
    fn unknown_group_types_fall_back_to_the_kind() {
        assert_eq!(favorite_type("vrcPlusWorld", Kind::World), "vrcPlusWorld");
        assert_eq!(favorite_type("", Kind::Avatar), "avatar");
        assert_eq!(favorite_type("other", Kind::Friend), "friend");
    }
}
