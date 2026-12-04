//! Final shape of a VRChat user profile as the UI reads it: default fields
//! filled in, the default avatar image hidden, trust and platform derived.
//! Commands that return users apply this so the UI does not re-shape them.

use serde_json::{Map, Number, Value};

use crate::derived_keys;

pub const DEFAULT_AVATAR_FILE_ID: &str = "file_0e8c4e32-7444-44ea-ade4-313c010d4bae";

fn default_fields() -> [(&'static str, Value); 47] {
    [
        ("ageVerificationStatus", Value::String(String::new())),
        ("ageVerified", Value::Bool(false)),
        ("allowAvatarCopying", Value::Bool(false)),
        ("currentAvatarImageUrl", Value::String(String::new())),
        ("currentAvatarTags", Value::Array(Vec::new())),
        (
            "currentAvatarThumbnailImageUrl",
            Value::String(String::new()),
        ),
        ("date_joined", Value::String(String::new())),
        ("developerType", Value::String(String::new())),
        ("discordId", Value::String(String::new())),
        ("displayName", Value::String(String::new())),
        ("friendKey", Value::String(String::new())),
        ("friendRequestStatus", Value::String(String::new())),
        ("id", Value::String(String::new())),
        ("instanceId", Value::String(String::new())),
        ("isFriend", Value::Bool(false)),
        ("last_activity", Value::String(String::new())),
        ("last_login", Value::String(String::new())),
        ("last_mobile", Value::Null),
        ("last_platform", Value::String(String::new())),
        ("location", Value::String(String::new())),
        ("platform", Value::String(String::new())),
        ("note", Value::Null),
        ("state", Value::String(String::new())),
        ("status", Value::String(String::new())),
        ("statusDescription", Value::String(String::new())),
        ("tags", Value::Array(Vec::new())),
        ("travelingToInstance", Value::String(String::new())),
        ("travelingToLocation", Value::String(String::new())),
        ("travelingToWorld", Value::String(String::new())),
        ("worldId", Value::String(String::new())),
        ("fallbackAvatar", Value::String(String::new())),
        ("$location", Value::Object(Map::new())),
        ("$isVRCPlus", Value::Bool(false)),
        ("$isModerator", Value::Bool(false)),
        ("$isTroll", Value::Bool(false)),
        ("$isProbableTroll", Value::Bool(false)),
        ("$trustLevel", Value::String("Visitor".into())),
        ("$trustClass", Value::String("x-tag-untrusted".into())),
        ("$userColour", Value::String(String::new())),
        ("$trustSortNum", Value::from(1)),
        ("$languages", Value::Array(Vec::new())),
        ("$previousLocation", Value::String(String::new())),
        ("$customTag", Value::String(String::new())),
        ("$customTagColour", Value::String(String::new())),
        ("$friendNumber", Value::from(0)),
        ("$platform", Value::String(String::new())),
        ("$moderations", Value::Object(Map::new())),
    ]
}

fn str_field<'a>(object: &'a Map<String, Value>, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Hides the placeholder image VRChat reports for users on the default avatar.
pub fn strip_default_avatar_image(object: &mut Map<String, Value>) {
    if str_field(object, "currentAvatarImageUrl").contains(DEFAULT_AVATAR_FILE_ID) {
        object.insert("currentAvatarImageUrl".into(), Value::String(String::new()));
        object.insert(
            "currentAvatarThumbnailImageUrl".into(),
            Value::String(String::new()),
        );
    }
}

/// Shapes one user object in place. Trust fields and `$platform` already set
/// upstream (realtime facts) are kept; otherwise they are computed.
pub fn shape_user_profile(object: &mut Map<String, Value>) {
    let has_upstream_trust = !str_field(object, derived_keys::TRUST_CLASS).is_empty();
    let has_upstream_platform = !str_field(object, derived_keys::PLATFORM).is_empty();
    for (key, value) in default_fields() {
        object.entry(key).or_insert(value);
    }
    strip_default_avatar_image(object);

    if !has_upstream_trust {
        let tags = object
            .get("tags")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let trust = crate::trust::compute_trust_level(&tags, str_field(object, "developerType"));
        object.insert(derived_keys::TRUST_LEVEL.into(), trust.trust_level().into());
        object.insert(derived_keys::TRUST_CLASS.into(), trust.trust_class().into());
        object.insert(
            derived_keys::TRUST_SORT_NUM.into(),
            Number::from_f64(trust.trust_sort_num()).map_or(Value::Null, Value::Number),
        );
        object.insert(derived_keys::IS_MODERATOR.into(), trust.is_moderator.into());
        object.insert(derived_keys::IS_TROLL.into(), trust.is_troll.into());
        object.insert(
            derived_keys::IS_PROBABLE_TROLL.into(),
            trust.is_probable_troll.into(),
        );
    } else {
        // Same coercions the UI applied to upstream trust fields.
        let sort_num = object
            .get(derived_keys::TRUST_SORT_NUM)
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        object.insert(
            derived_keys::TRUST_SORT_NUM.into(),
            Number::from_f64(sort_num).map_or(Value::Null, Value::Number),
        );
        for key in [
            derived_keys::IS_MODERATOR,
            derived_keys::IS_TROLL,
            derived_keys::IS_PROBABLE_TROLL,
        ] {
            let flag = object.get(key) == Some(&Value::Bool(true));
            object.insert(key.into(), flag.into());
        }
        if !object
            .get(derived_keys::TRUST_LEVEL)
            .is_some_and(Value::is_string)
        {
            object.insert(derived_keys::TRUST_LEVEL.into(), "".into());
        }
    }

    if !has_upstream_platform {
        let platform = crate::trust::compute_user_platform(
            str_field(object, "platform"),
            str_field(object, "last_platform"),
        );
        object.insert(derived_keys::PLATFORM.into(), platform.into());
    }
}

/// Shapes a user, or each user in a list, inside a JSON response body.
/// Returns `None` when the body is not JSON or holds no user objects.
pub fn shape_user_response_body(body: &str) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(body).ok()?;
    match &mut value {
        Value::Object(object) => shape_user_profile(object),
        Value::Array(items) => {
            for item in items {
                if let Value::Object(object) = item {
                    shape_user_profile(object);
                }
            }
        }
        _ => return None,
    }
    serde_json::to_string(&value).ok()
}

#[cfg(test)]
mod tests;
