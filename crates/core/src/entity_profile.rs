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

#[cfg(test)]
mod tests;
