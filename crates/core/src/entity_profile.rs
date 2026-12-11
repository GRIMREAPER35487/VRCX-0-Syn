//! Final shape of VRChat world (and later avatar) payloads as the UI reads
//! them, with the same coercions the UI used to apply: VRCX's look-alike
//! symbol cleanup, trimmed ids, integer counts, platform names.

use serde_json::{Map, Value};

/// VRCX `replaceBioSymbols`: undo VRChat's look-alike symbols, collapse runs
/// of spaces and trim the end.
pub fn replace_bio_symbols(text: &str) -> String {
    let restored = crate::avatar::restore_file_name_symbols(text);
    let mut collapsed = String::with_capacity(restored.len());
    let mut previous_space = false;
    for ch in restored.chars() {
        if ch == ' ' {
            if !previous_space {
                collapsed.push(ch);
            }
            previous_space = true;
        } else {
            collapsed.push(ch);
            previous_space = false;
        }
    }
    collapsed.trim_end().to_string()
}

/// JS `String(value ?? '').trim()` for scalars; objects yield their id.
pub(crate) fn entity_id(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Object(object)) => entity_id(
            [
                "id",
                "worldId",
                "world_id",
                "userId",
                "user_id",
                "avatarId",
                "avatar_id",
                "groupId",
                "group_id",
            ]
            .iter()
            .find_map(|key| object.get(*key).filter(|value| !value.is_null())),
        ),
        _ => String::new(),
    }
}

fn trimmed_string(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

/// JS `parseInt(String(value ?? ''), 10)`, 0 when not a number.
pub(crate) fn parse_int(value: Option<&Value>) -> i64 {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => return 0,
    };
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let end = digits
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end]
        .parse::<i64>()
        .map(|number| sign * number)
        .unwrap_or(0)
}

pub(crate) fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .map(|value| entity_id(Some(value)))
                .filter(|text| !text.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `created_at ?? createdAt`, kept only when it is a string.
fn timestamp(object: &Map<String, Value>, snake: &str, camel: &str) -> String {
    let value = object
        .get(snake)
        .filter(|value| !value.is_null())
        .or_else(|| object.get(camel));
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_default()
}

/// Display platforms (`PC`, `Quest`, `iOS`) from `platforms` and unity packages.
pub fn world_platforms(object: &Map<String, Value>) -> Vec<&'static str> {
    let mut candidates: Vec<Option<&Value>> = Vec::new();
    if let Some(platforms) = object.get("platforms").and_then(Value::as_array) {
        candidates.extend(platforms.iter().map(Some));
    }
    if let Some(packages) = object.get("unityPackages").and_then(Value::as_array) {
        for package in packages.iter().filter_map(Value::as_object) {
            candidates.push(package.get("platform"));
            candidates.push(package.get("platformName"));
            candidates.push(
                package
                    .get("assetVersion")
                    .and_then(Value::as_object)
                    .and_then(|asset| asset.get("platform")),
            );
        }
    }
    let (mut pc, mut quest, mut ios) = (false, false, false);
    for candidate in candidates {
        match entity_id(candidate).to_lowercase().as_str() {
            "standalonewindows" | "pc" | "windows" => pc = true,
            "android" | "quest" => quest = true,
            "ios" => ios = true,
            _ => {}
        }
    }
    [(pc, "PC"), (quest, "Quest"), (ios, "iOS")]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
}

pub fn shape_world_profile(object: &mut Map<String, Value>) {
    let tags = string_array(object.get("tags"));
    let author_id = entity_id(object.get("authorId"));
    let author_name = [entity_id(object.get("authorName")), author_id.clone()]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "Unknown author".into());
    let release_status = Some(entity_id(object.get("releaseStatus")))
        .filter(|status| !status.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let publication_date = match object.get("publicationDate") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(date)) => Value::String(date.clone()),
        _ => Value::String(String::new()),
    };

    let shaped: [(&str, Value); 21] = [
        ("id", entity_id(object.get("id")).into()),
        (
            "name",
            replace_bio_symbols(&entity_id(object.get("name"))).into(),
        ),
        (
            "description",
            replace_bio_symbols(&trimmed_string(object.get("description"))).into(),
        ),
        ("authorId", author_id.into()),
        ("authorName", author_name.into()),
        ("releaseStatus", release_status.into()),
        (
            "thumbnailImageUrl",
            trimmed_string(object.get("thumbnailImageUrl")).into(),
        ),
        ("imageUrl", trimmed_string(object.get("imageUrl")).into()),
        ("occupants", parse_int(object.get("occupants")).into()),
        ("capacity", parse_int(object.get("capacity")).into()),
        (
            "recommendedCapacity",
            parse_int(object.get("recommendedCapacity")).into(),
        ),
        ("favorites", parse_int(object.get("favorites")).into()),
        ("visits", parse_int(object.get("visits")).into()),
        ("popularity", parse_int(object.get("popularity")).into()),
        ("heat", parse_int(object.get("heat")).into()),
        ("isLabs", tags.iter().any(|tag| tag == "system_labs").into()),
        ("tags", tags.into()),
        (
            "createdAt",
            timestamp(object, "created_at", "createdAt").into(),
        ),
        (
            "updatedAt",
            timestamp(object, "updated_at", "updatedAt").into(),
        ),
        ("publicationDate", publication_date),
        ("platforms", world_platforms(object).into()),
    ];
    for (key, value) in shaped {
        object.insert(key.into(), value);
    }
}

/// Shapes a world, or each world in a list, inside a JSON response body.
pub fn shape_world_response_body(body: &str) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(body).ok()?;
    match &mut value {
        Value::Object(object) => shape_world_profile(object),
        Value::Array(items) => {
            for item in items {
                if let Value::Object(object) = item {
                    shape_world_profile(object);
                }
            }
        }
        _ => return None,
    }
    serde_json::to_string(&value).ok()
}

/// Local data merged into an avatar. `None` falls back to the avatar's own
/// `$tags` / `$timeSpent` / `$memo` (JS `??`).
#[derive(Clone, Debug, Default)]
pub struct AvatarExtras {
    pub local_tags: Option<Value>,
    pub time_spent: Option<i64>,
    pub memo: Option<String>,
    pub cached: bool,
}

impl AvatarExtras {
    /// Extras for a plain read: no local data, which hides any stale values.
    pub fn empty(cached: bool) -> Self {
        Self {
            local_tags: Some(Value::Array(Vec::new())),
            time_spent: Some(0),
            memo: Some(String::new()),
            cached,
        }
    }
}

/// JS `a ?? b` on two keys.
fn either<'a>(object: &'a Map<String, Value>, first: &str, second: &str) -> Option<&'a Value> {
    object
        .get(first)
        .filter(|value| !value.is_null())
        .or_else(|| object.get(second))
}

/// `[{ tag, color }]` with trimmed tags, empty colours as null, blank tags dropped.
pub fn local_tags(value: Option<&Value>) -> Value {
    let tags = value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let entry = entry.as_object();
                    let field = |key: &str| trimmed_string(entry.and_then(|entry| entry.get(key)));
                    let tag = field("tag");
                    let color = field("color");
                    (!tag.is_empty()).then(|| {
                        serde_json::json!({
                            "tag": tag,
                            "color": if color.is_empty() { Value::Null } else { Value::String(color) },
                        })
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(tags)
}

pub fn shape_avatar_profile(object: &mut Map<String, Value>, extras: &AvatarExtras) {
    let author_id = entity_id(either(object, "authorId", "author_id"));
    let author_name = [
        entity_id(either(object, "authorName", "author_name")),
        author_id.clone(),
    ]
    .into_iter()
    .find(|name| !name.is_empty())
    .unwrap_or_else(|| "Unknown author".into());
    let release_status = Some(entity_id(either(object, "releaseStatus", "release_status")))
        .filter(|status| !status.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let unity_packages = object
        .get("unityPackages")
        .and_then(Value::as_array)
        .map(|packages| {
            packages
                .iter()
                .filter(|package| package.is_object() || package.is_array())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let tags = match &extras.local_tags {
        Some(tags) => local_tags(Some(tags)),
        None => local_tags(object.get("$tags")),
    };
    let time_spent = extras
        .time_spent
        .unwrap_or_else(|| parse_int(object.get("$timeSpent")))
        .max(0);
    let memo = extras.memo.clone().unwrap_or_else(|| {
        object
            .get("$memo")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    });

    let shaped: [(&str, Value); 17] = [
        ("id", entity_id(object.get("id")).into()),
        (
            "name",
            replace_bio_symbols(&trimmed_string(object.get("name"))).into(),
        ),
        (
            "description",
            replace_bio_symbols(&trimmed_string(object.get("description"))).into(),
        ),
        ("authorId", author_id.into()),
        ("authorName", author_name.into()),
        ("releaseStatus", release_status.into()),
        (
            "thumbnailImageUrl",
            trimmed_string(either(object, "thumbnailImageUrl", "thumbnail_image_url")).into(),
        ),
        (
            "imageUrl",
            trimmed_string(either(object, "imageUrl", "image_url")).into(),
        ),
        (
            "created_at",
            timestamp(object, "created_at", "createdAt").into(),
        ),
        (
            "updated_at",
            timestamp(object, "updated_at", "updatedAt").into(),
        ),
        ("version", parse_int(object.get("version")).into()),
        ("tags", string_array(object.get("tags")).into()),
        ("unityPackages", Value::Array(unity_packages)),
        ("$tags", tags),
        ("$timeSpent", time_spent.into()),
        ("$memo", memo.into()),
        ("$isCached", extras.cached.into()),
    ];
    for (key, value) in shaped {
        object.insert(key.into(), value);
    }
}

/// Shapes an avatar, or each avatar in a list, inside a JSON response body.
pub fn shape_avatar_response_body(body: &str) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(body).ok()?;
    let extras = AvatarExtras::default();
    match &mut value {
        Value::Object(object) => shape_avatar_profile(object, &extras),
        Value::Array(items) => {
            for item in items {
                if let Value::Object(object) = item {
                    shape_avatar_profile(object, &extras);
                }
            }
        }
        _ => return None,
    }
    serde_json::to_string(&value).ok()
}

fn group_default_fields() -> Vec<(&'static str, Value)> {
    let empty = || Value::String(String::new());
    let list = || Value::Array(Vec::new());
    let my_member = serde_json::json!({
        "bannedAt": null,
        "groupId": "",
        "has2FA": false,
        "id": "",
        "isRepresenting": false,
        "isSubscribedToAnnouncements": false,
        "joinedAt": "",
        "managerNotes": "",
        "membershipStatus": "",
        "permissions": [],
        "roleIds": [],
        "userId": "",
        "visibility": "",
        "_created_at": "",
        "_id": "",
        "_updated_at": ""
    });
    vec![
        ("id", empty()),
        ("name", empty()),
        ("shortCode", empty()),
        ("description", empty()),
        ("bannerId", empty()),
        ("bannerUrl", empty()),
        ("createdAt", empty()),
        ("discriminator", empty()),
        ("galleries", list()),
        ("iconId", empty()),
        ("iconUrl", empty()),
        ("isVerified", false.into()),
        ("joinState", empty()),
        ("languages", list()),
        ("links", list()),
        ("memberCount", 0.into()),
        ("memberCountSyncedAt", empty()),
        ("membershipStatus", empty()),
        ("onlineMemberCount", 0.into()),
        ("ownerId", empty()),
        ("privacy", empty()),
        ("rules", Value::Null),
        ("tags", list()),
        ("initialRoleIds", list()),
        ("myMember", my_member),
        ("updatedAt", empty()),
        ("roles", list()),
        ("$memberId", empty()),
        ("groupId", empty()),
        ("isRepresenting", false.into()),
        ("memberVisibility", false.into()),
        ("mutualGroup", false.into()),
        ("$languages", list()),
    ]
}

/// Group ids: trimmed strings or numbers; anything else is empty.
fn group_id(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => return String::new(),
    };
    if text == "[object Object]" {
        String::new()
    } else {
        text
    }
}

/// Display text: trimmed, look-alike symbols restored.
fn group_text(value: Option<&Value>) -> String {
    let Some(text) = value.and_then(Value::as_str) else {
        return String::new();
    };
    let text = text.trim();
    if text == "[object Object]" {
        return String::new();
    }
    replace_bio_symbols(text).trim().to_string()
}

/// JS truthiness, for `a || b` between JSON values.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

fn either_truthy<'a>(
    object: &'a Map<String, Value>,
    first: &str,
    second: &str,
) -> Option<&'a Value> {
    let value = object.get(first);
    if truthy(value) {
        value
    } else {
        object.get(second)
    }
}

fn first_text(candidates: impl IntoIterator<Item = String>) -> String {
    candidates
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

fn group_roles(value: Option<&Value>) -> Value {
    let roles = value
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter_map(Value::as_object)
                .map(|role| {
                    let mut role = role.clone();
                    let id = group_id(role.get("id"));
                    let name = group_text(role.get("name"));
                    let description = group_text(role.get("description"));
                    let permissions = string_array(role.get("permissions"));
                    let is_management = role.get("isManagementRole") == Some(&Value::Bool(true));
                    if !role.get("order").is_some_and(Value::is_number) {
                        role.remove("order");
                    }
                    role.insert("id".into(), id.into());
                    role.insert("name".into(), name.into());
                    role.insert("description".into(), description.into());
                    role.insert("isManagementRole".into(), is_management.into());
                    role.insert("permissions".into(), permissions.into());
                    Value::Object(role)
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(roles)
}

pub fn shape_group_profile(object: &mut Map<String, Value>) {
    for (key, value) in group_default_fields() {
        object.entry(key).or_insert(value);
    }
    let owner = object
        .get("owner")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let short_code = trimmed_string(object.get("shortCode"));
    let discriminator = trimmed_string(object.get("discriminator"));
    let owner_id = first_text([
        group_id(object.get("ownerId")),
        group_id(owner.get("id")),
        group_id(owner.get("userId")),
        group_id(owner.get("user_id")),
    ]);
    let owner_display_name = first_text([
        group_text(object.get("ownerDisplayName")),
        group_text(object.get("ownerName")),
        group_text(owner.get("displayName")),
        group_text(owner.get("username")),
        group_text(owner.get("name")),
    ]);
    let url = if !short_code.is_empty() && !discriminator.is_empty() {
        format!("https://vrc.group/{short_code}.{discriminator}")
    } else {
        String::new()
    };
    let string_or_empty = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };

    let shaped: [(&str, Value); 23] = [
        (
            "id",
            group_id(either_truthy(object, "groupId", "id")).into(),
        ),
        ("name", group_text(object.get("name")).into()),
        (
            "displayName",
            group_text(either_truthy(object, "displayName", "name")).into(),
        ),
        ("description", group_text(object.get("description")).into()),
        ("rules", group_text(object.get("rules")).into()),
        ("bannerUrl", trimmed_string(object.get("bannerUrl")).into()),
        ("iconUrl", trimmed_string(object.get("iconUrl")).into()),
        ("createdAt", string_or_empty("createdAt").into()),
        ("updatedAt", string_or_empty("updatedAt").into()),
        ("memberCount", parse_int(object.get("memberCount")).into()),
        (
            "onlineMemberCount",
            parse_int(object.get("onlineMemberCount")).into(),
        ),
        ("privacy", trimmed_string(object.get("privacy")).into()),
        (
            "membershipStatus",
            trimmed_string(object.get("membershipStatus")).into(),
        ),
        (
            "memberCountSyncedAt",
            string_or_empty("memberCountSyncedAt").into(),
        ),
        ("languages", string_array(object.get("languages")).into()),
        ("links", string_array(object.get("links")).into()),
        ("tags", string_array(object.get("tags")).into()),
        ("roles", group_roles(object.get("roles"))),
        ("shortCode", short_code.into()),
        ("discriminator", discriminator.into()),
        ("ownerId", owner_id.into()),
        ("ownerDisplayName", owner_display_name.into()),
        ("url", url.into()),
    ];
    for (key, value) in shaped {
        object.insert(key.into(), value);
    }
}

/// Shapes a group, or each group in a list, inside a JSON response body.
pub fn shape_group_response_body(body: &str) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(body).ok()?;
    match &mut value {
        Value::Object(object) => shape_group_profile(object),
        Value::Array(items) => {
            for item in items {
                if let Value::Object(object) = item {
                    shape_group_profile(object);
                }
            }
        }
        _ => return None,
    }
    serde_json::to_string(&value).ok()
}

#[cfg(test)]
mod tests;
