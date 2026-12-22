//! Finishes a friend record as the roster UI holds it: identity fallbacks,
//! `tags`, trust, friend number and `$platform` (from presence). Run when a
//! roster snapshot or patch is sent, so the UI stores entries as they come.

use serde_json::Value;

use crate::derived_keys;
use crate::friends::FriendRecord;
use crate::presence::PresenceView;
use crate::text::first_non_empty;
use crate::trust::{compute_trust_level, compute_user_platform};

fn presence_platform(view: &PresenceView) -> &str {
    match view {
        PresenceView::Online { platform, .. }
        | PresenceView::PendingOffline { platform, .. }
        | PresenceView::Active { platform } => platform,
        PresenceView::Offline { .. } => "",
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn friend_number(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|n| n as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn finish_roster_record(record: &mut FriendRecord, user_id: &str, view: &PresenceView) {
    if record.id.trim().is_empty() {
        record.id = user_id.trim().to_string();
    }
    if record.display_name.trim().is_empty() {
        record.display_name =
            first_non_empty([record.username.as_str(), record.id.as_str()]).into();
    }
    let extra = &mut record.extra;
    if !extra.get("tags").is_some_and(Value::is_array) {
        extra.insert("tags".into(), Value::Array(Vec::new()));
    }
    let tags = string_list(extra.get("tags"));
    let developer_type = extra
        .get("developerType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let trust = compute_trust_level(&tags, developer_type);
    let has_level = extra
        .get(derived_keys::TRUST_LEVEL)
        .and_then(Value::as_str)
        .is_some_and(|level| !level.is_empty());
    if !has_level {
        extra.insert(derived_keys::TRUST_LEVEL.into(), trust.trust_level().into());
    }
    let defaults = [
        (derived_keys::TRUST_CLASS, Value::from(trust.trust_class())),
        (
            derived_keys::TRUST_SORT_NUM,
            Value::from(trust.trust_sort_num()),
        ),
        (derived_keys::IS_MODERATOR, Value::from(trust.is_moderator)),
        (derived_keys::IS_TROLL, Value::from(trust.is_troll)),
        (
            derived_keys::IS_PROBABLE_TROLL,
            Value::from(trust.is_probable_troll),
        ),
    ];
    for (key, value) in defaults {
        extra.entry(key).or_insert(value);
    }
    let number = friend_number(extra.get(derived_keys::FRIEND_NUMBER));
    extra.insert(derived_keys::FRIEND_NUMBER.into(), number.into());
    let platform = compute_user_platform(presence_platform(view), &record.last_platform);
    extra.insert(derived_keys::PLATFORM.into(), platform.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn finished(value: Value, user_id: &str, view: &PresenceView) -> Value {
        let mut record: FriendRecord = serde_json::from_value(value).unwrap();
        finish_roster_record(&mut record, user_id, view);
        serde_json::to_value(record).unwrap()
    }

    #[test]
    fn platform_comes_from_presence_or_last_platform() {
        let friend = json!({ "id": "usr_a", "last_platform": "android" });
        let active = PresenceView::Active {
            platform: "standalonewindows".into(),
        };
        assert_eq!(
            finished(friend.clone(), "usr_a", &active)["$platform"],
            "standalonewindows"
        );
        let web = PresenceView::Active {
            platform: "web".into(),
        };
        let entry = finished(friend.clone(), "usr_a", &web);
        assert_eq!(entry["$platform"], "android");
        assert_eq!(entry["last_platform"], "android");
        assert_eq!(
            finished(friend, "usr_a", &PresenceView::Offline { since_ms: None })["$platform"],
            "android"
        );
    }

    #[test]
    fn fills_missing_identity_tags_trust_and_number() {
        let entry = finished(
            json!({ "username": "name", "$friendNumber": "12" }),
            "usr_b",
            &PresenceView::Offline { since_ms: None },
        );
        assert_eq!(entry["id"], "usr_b");
        assert_eq!(entry["displayName"], "name");
        assert_eq!(entry["tags"], json!([]));
        assert_eq!(entry["$friendNumber"], 12);
        assert_eq!(entry["$trustLevel"], "Visitor");
        assert_eq!(entry["$isTroll"], false);
        assert!(entry.get("$trustClass").is_some());
    }

    #[test]
    fn keeps_trust_the_backend_already_derived() {
        let entry = finished(
            json!({
                "id": "usr_c",
                "displayName": "C",
                "tags": ["system_trust_veteran"],
                "$trustLevel": "Trusted User",
                "$trustClass": "x-tag-veteran",
                "$friendNumber": 3
            }),
            "usr_c",
            &PresenceView::Offline { since_ms: None },
        );
        assert_eq!(entry["$trustLevel"], "Trusted User");
        assert_eq!(entry["$trustClass"], "x-tag-veteran");
        assert_eq!(entry["$friendNumber"], 3);
    }
}
