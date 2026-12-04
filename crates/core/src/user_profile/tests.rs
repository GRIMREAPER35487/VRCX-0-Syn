use super::*;
use serde_json::json;

fn shaped(value: Value) -> Map<String, Value> {
    let Value::Object(mut object) = value else {
        panic!("object expected")
    };
    shape_user_profile(&mut object);
    object
}

#[test]
fn fills_defaults_and_derives_trust_and_platform() {
    let user = shaped(json!({
        "id": "usr_123",
        "displayName": "User",
        "tags": ["system_trust_trusted", "admin_moderator"],
        "developerType": "none",
        "platform": "web",
        "last_platform": "android"
    }));
    assert_eq!(user["id"], "usr_123");
    assert_eq!(user["currentAvatarTags"], json!([]));
    assert_eq!(user["$trustLevel"], "Known User");
    assert_eq!(user["$trustClass"], "x-tag-trusted");
    assert_eq!(user["$trustSortNum"], json!(4.3));
    assert_eq!(user["$isModerator"], true);
    assert_eq!(user["$isTroll"], false);
    assert_eq!(user["$isProbableTroll"], false);
    assert_eq!(user["$platform"], "android");
}

#[test]
fn keeps_omitted_fields_absent_and_explicit_values() {
    let user = shaped(json!({ "id": "usr_target" }));
    for field in ["bio", "bioLinks", "pronouns", "badges", "iconUrl"] {
        assert!(!user.contains_key(field), "{field}");
    }
    let cleared = shaped(json!({
        "id": "usr_target",
        "bio": "",
        "bioLinks": [],
        "last_mobile": null,
        "status": "busy",
        "$travelingToLocation": { "worldId": "wrld_x" }
    }));
    assert_eq!(cleared["bio"], "");
    assert_eq!(cleared["bioLinks"], json!([]));
    assert_eq!(cleared["last_mobile"], Value::Null);
    assert_eq!(cleared["status"], "busy");
    assert_eq!(cleared["$travelingToLocation"]["worldId"], "wrld_x");
}

#[test]
fn keeps_upstream_trust_and_platform() {
    let user = shaped(json!({
        "tags": [],
        "$trustClass": "x-tag-veteran",
        "$trustLevel": "Trusted User",
        "$trustSortNum": "5",
        "$isTroll": "yes",
        "$platform": "standalonewindows"
    }));
    assert_eq!(user["$trustClass"], "x-tag-veteran");
    assert_eq!(user["$trustLevel"], "Trusted User");
    assert_eq!(user["$trustSortNum"], json!(0.0));
    assert_eq!(user["$isTroll"], false);
    assert_eq!(user["$platform"], "standalonewindows");
}

#[test]
fn strips_default_avatar_image() {
    let user = shaped(json!({
        "currentAvatarImageUrl": format!("https://api.vrchat.cloud/api/1/file/{DEFAULT_AVATAR_FILE_ID}/1/file"),
        "currentAvatarThumbnailImageUrl": "https://thumb"
    }));
    assert_eq!(user["currentAvatarImageUrl"], "");
    assert_eq!(user["currentAvatarThumbnailImageUrl"], "");

    let user = shaped(json!({ "currentAvatarImageUrl": "https://img" }));
    assert_eq!(user["currentAvatarImageUrl"], "https://img");
}

#[test]
fn shapes_response_bodies() {
    let body = shape_user_response_body(r#"[{"id":"usr_a"},1]"#).unwrap();
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value[0]["$trustLevel"], "Visitor");
    assert_eq!(value[1], 1);
    assert!(shape_user_response_body("not json").is_none());
    assert!(shape_user_response_body("\"text\"").is_none());
}
