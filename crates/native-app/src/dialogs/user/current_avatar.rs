//! `userDialogCurrentAvatar.ts`: the profile's current avatar is hydrated
//! when it lacks a usable name or image (`shouldHydrateCurrentAvatar`): the
//! avatar profile is fetched (`getCurrentAvatarDetails`, falling back to
//! the user's own avatar of that id, then to the name stored in the image's
//! file metadata) and merged into the profile (`mergeCurrentAvatarProfile`).

use std::sync::Arc;

use serde_json::{json, Map, Value};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::s;

type Host = Arc<DesktopRuntimeHostState>;

fn text(v: Option<&Value>, k: &str) -> String {
    s(v, k).to_string()
}

fn has_value(v: Option<&Value>, k: &str) -> bool {
    match v.and_then(|v| v.get(k)) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `hasRefreshValue` on a record's field.
fn map_has(map: &Map<String, Value>, key: &str) -> bool {
    match map.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `isUnknownAvatarName`.
fn is_unknown_name(value: &str) -> bool {
    let name = value.trim().to_lowercase();
    name.is_empty() || name == "-" || name == "unknown" || name == "unknown avatar"
}

fn profile_avatar_name(profile: Option<&Value>) -> String {
    let name = text(profile, "currentAvatarName");
    if name.is_empty() {
        text(profile, "avatarName")
    } else {
        name
    }
}

/// `hasUsefulAvatarName`.
fn has_useful_name(avatar: Option<&Value>) -> bool {
    avatar.is_some_and(|a| a.is_object() && !is_unknown_name(s(Some(a), "name")))
}

/// `hasUsefulAvatarDetails`.
fn has_useful_details(avatar: Option<&Value>) -> bool {
    avatar.is_some_and(|a| {
        a.is_object()
            && (!is_unknown_name(s(Some(a), "name"))
                || has_value(Some(a), "imageUrl")
                || has_value(Some(a), "thumbnailImageUrl"))
    })
}

/// `shouldHydrateCurrentAvatar`.
pub(super) fn should_hydrate(profile: &Value) -> bool {
    let p = Some(profile);
    !text(p, "currentAvatar").is_empty()
        && (is_unknown_name(&profile_avatar_name(p))
            || (!has_value(p, "currentAvatarImageUrl")
                && !has_value(p, "currentAvatarThumbnailImageUrl")))
}

/// `mergeCurrentAvatarProfile`: the avatar's name and images where the
/// profile's are unknown or missing; the profile as it was when the ids do
/// not match.
pub(super) fn merge_current_avatar(profile: &Value, avatar: &Value) -> Value {
    if !profile.is_object() || !avatar.is_object() {
        return profile.clone();
    }
    let avatar_id = text(Some(avatar), "id");
    let mut current = text(Some(profile), "currentAvatar");
    if current.is_empty() {
        current = avatar_id.clone();
    }
    if current.is_empty() || avatar_id.is_empty() || current != avatar_id {
        return profile.clone();
    }
    let mut next: Map<String, Value> = profile.as_object().cloned().unwrap_or_default();
    if text(Some(profile), "currentAvatar").is_empty() {
        next.insert("currentAvatar".into(), Value::String(avatar_id));
    }
    let name_unknown = is_unknown_name(&profile_avatar_name(Some(profile)));
    let name = text(Some(avatar), "name");
    if !name.is_empty() && name_unknown {
        next.insert("currentAvatarName".into(), Value::String(name));
    }
    let first = |a: &str, b: &str| {
        let value = text(Some(avatar), a);
        if value.is_empty() {
            text(Some(avatar), b)
        } else {
            value
        }
    };
    let thumbnail = first("thumbnailImageUrl", "imageUrl");
    if !thumbnail.is_empty() && (name_unknown || !map_has(&next, "currentAvatarThumbnailImageUrl"))
    {
        next.insert(
            "currentAvatarThumbnailImageUrl".into(),
            Value::String(thumbnail),
        );
    }
    let image = first("imageUrl", "thumbnailImageUrl");
    if !image.is_empty() && (name_unknown || !map_has(&next, "currentAvatarImageUrl")) {
        next.insert("currentAvatarImageUrl".into(), Value::String(image));
    }
    Value::Object(next)
}

/// `getCurrentAvatarDetails`.
pub(super) async fn details(h: Host, avatar_id: String, profile: Value) -> Option<Value> {
    let by_profile = async {
        let input = serde_json::from_value(json!({
            "avatarId": avatar_id,
            "full": true,
            "fresh": true,
            "withLocalData": true,
            "allowCachedFallback": true,
        }))
        .ok()?;
        h.local_data()
            .avatar_get(input)
            .await
            .ok()?
            .map(|r| r.into_value())
            .filter(Value::is_object)
    }
    .await;
    if has_useful_name(by_profile.as_ref()) {
        return by_profile;
    }
    let by_id = async {
        let input = serde_json::from_value(json!({ "avatarId": avatar_id })).ok()?;
        h.avatars()
            .my_avatar_by_id(input)
            .await
            .ok()
            .flatten()
            .filter(Value::is_object)
    }
    .await;
    if has_useful_name(by_id.as_ref()) {
        return by_id;
    }
    let pick = |keys: [(&Option<Value>, &str); 4], own: [&str; 2]| -> String {
        own.iter()
            .map(|k| text(Some(&profile), k))
            .chain(keys.iter().map(|(v, k)| text(v.as_ref(), k)))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    };
    let image_url = pick(
        [
            (&by_profile, "imageUrl"),
            (&by_profile, "thumbnailImageUrl"),
            (&by_id, "imageUrl"),
            (&by_id, "thumbnailImageUrl"),
        ],
        ["currentAvatarImageUrl", "currentAvatarThumbnailImageUrl"],
    );
    if !image_url.is_empty() {
        let name = h
            .local_data()
            .file_metadata_get(image_url.clone())
            .await
            .and_then(|f| f.avatar_name)
            .map(|n| n.trim().to_string())
            .unwrap_or_default();
        if !is_unknown_name(&name) {
            let base = by_profile.clone().or_else(|| by_id.clone());
            let field = |own: &str, a: &str, b: &str| {
                [
                    text(Some(&profile), own),
                    text(by_profile.as_ref(), a),
                    text(by_id.as_ref(), b),
                ]
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or_else(|| image_url.clone())
            };
            let mut merged = base
                .and_then(|b| b.as_object().cloned())
                .unwrap_or_default();
            merged.insert("id".into(), Value::String(avatar_id));
            merged.insert("name".into(), Value::String(name));
            merged.insert(
                "imageUrl".into(),
                Value::String(field("currentAvatarImageUrl", "imageUrl", "imageUrl")),
            );
            merged.insert(
                "thumbnailImageUrl".into(),
                Value::String(field(
                    "currentAvatarThumbnailImageUrl",
                    "thumbnailImageUrl",
                    "thumbnailImageUrl",
                )),
            );
            return Some(Value::Object(merged));
        }
    }
    if has_useful_details(by_id.as_ref()) {
        by_id
    } else {
        by_profile.or(by_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_name_and_image_fields_are_hydrated() {
        let profile = json!({
            "id": "usr_target",
            "currentAvatar": "avtr_current",
            "currentAvatarName": "Unknown Avatar",
            "currentAvatarImageUrl": "https://example.test/old.png",
        });
        let merged = merge_current_avatar(
            &profile,
            &json!({
                "id": "avtr_current",
                "name": "Known Avatar",
                "imageUrl": "https://example.test/full.png",
                "thumbnailImageUrl": "https://example.test/thumb.png",
            }),
        );
        assert_eq!(
            merged,
            json!({
                "id": "usr_target",
                "currentAvatar": "avtr_current",
                "currentAvatarName": "Known Avatar",
                "currentAvatarImageUrl": "https://example.test/full.png",
                "currentAvatarThumbnailImageUrl": "https://example.test/thumb.png",
            })
        );
    }

    #[test]
    fn the_profile_is_kept_when_the_avatar_ids_differ() {
        let profile = json!({
            "id": "usr_target",
            "currentAvatar": "avtr_current",
            "currentAvatarName": "Current Avatar",
        });
        assert_eq!(
            merge_current_avatar(&profile, &json!({ "id": "avtr_other", "name": "Other" })),
            profile
        );
    }

    #[test]
    fn hydration_wants_a_name_or_an_image() {
        assert!(should_hydrate(&json!({ "currentAvatar": "avtr_a" })));
        assert!(should_hydrate(&json!({
            "currentAvatar": "avtr_a",
            "currentAvatarName": "Unknown",
            "currentAvatarImageUrl": "u",
        })));
        assert!(!should_hydrate(&json!({
            "currentAvatar": "avtr_a",
            "currentAvatarName": "Fox",
            "currentAvatarImageUrl": "u",
        })));
        assert!(!should_hydrate(&json!({ "currentAvatarName": "" })));
    }
}
