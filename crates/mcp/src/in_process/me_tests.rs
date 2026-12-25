use std::sync::Arc;

use serde_json::{json, Map};

use super::*;
use crate::test_support::{test_runtime_with_database, TestMcpOwnContent};

fn own_content() -> TestMcpOwnContent {
    TestMcpOwnContent {
        user: Some(json!({
            "id": "usr_owner",
            "displayName": "Owner",
            "status": "join me",
            "statusDescription": "building worlds",
            "pronouns": "they/them",
            "currentAvatar": "avtr_b",
            "tags": ["system_trust_veteran", "language_eng", "system_supporter"],
            "friends": ["usr_a", "usr_b"],
            "date_joined": "2020-01-02"
        })),
        profile: Some(json!({
            "id": "usr_owner",
            "bio": "hi",
            "bioLinks": ["https://example.com", ""],
            "pronouns": "they/them"
        })),
        avatars: vec![
            json!({
                "id": "avtr_a", "name": "Fox", "releaseStatus": "public",
                "updated_at": "2026-01-01T00:00:00Z",
                "unityPackages": [
                    { "platform": "standalonewindows", "performanceRating": "Good" },
                    { "platform": "android", "performanceRating": "Poor" }
                ]
            }),
            json!({
                "id": "avtr_b", "name": "Cat", "releaseStatus": "private",
                "updated_at": "2026-03-01T00:00:00Z",
                "unityPackages": [{ "platform": "standalonewindows" }]
            }),
        ],
        worlds: vec![
            json!({
                "id": "wrld_a", "name": "Quiet Loft", "releaseStatus": "public",
                "visits": 1000, "favorites": 50, "occupants": 3,
                "tags": ["author_tag_chill", "system_approved"],
                "publicationDate": "2025-05-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z"
            }),
            json!({
                "id": "wrld_b", "name": "Test Room", "releaseStatus": "private",
                "visits": 4, "favorites": 0, "publicationDate": "none",
                "updated_at": "2026-02-01T00:00:00Z"
            }),
        ],
        ..Default::default()
    }
}

async fn call(name: &'static str, arguments: Value) -> Value {
    let (_dir, mut runtime, _db) =
        test_runtime_with_database("in-process-me", "usr_owner").unwrap();
    runtime.own_content = Arc::new(own_content());
    let tools = spawn_in_process_tools(runtime).await.unwrap();
    let arguments: Map<String, Value> = arguments.as_object().cloned().unwrap_or_default();
    let outcome = tools.call_tool(name, Some(arguments)).await.unwrap();
    assert!(!outcome.is_error, "{}", outcome.text);
    outcome.structured.expect("structured tool result")
}

#[tokio::test]
async fn my_profile_projects_the_current_user() {
    let profile = call("get_my_profile", json!({})).await;
    assert_eq!(profile["displayName"], "Owner");
    assert_eq!(profile["statusDescription"], "building worlds");
    assert_eq!(profile["trustRank"], "Trusted User");
    assert_eq!(profile["languages"], json!(["eng"]));
    assert_eq!(profile["bio"], "hi");
    assert_eq!(profile["bioLinks"], json!(["https://example.com"]));
    assert_eq!(profile.get("bioNote"), None);
    assert_eq!(profile["friendCount"], 2);
    assert_eq!(profile["hasVrcPlus"], true);
}

#[tokio::test]
async fn my_profile_says_when_the_bio_could_not_be_read() {
    let (_dir, mut runtime, _db) =
        test_runtime_with_database("in-process-me-no-page", "usr_owner").unwrap();
    runtime.own_content = Arc::new(TestMcpOwnContent {
        profile: None,
        ..own_content()
    });
    let tools = spawn_in_process_tools(runtime).await.unwrap();
    let outcome = tools
        .call_tool("get_my_profile", Some(Map::new()))
        .await
        .unwrap();
    let profile = outcome.structured.expect("structured tool result");
    assert_eq!(profile.get("bio"), None);
    assert_eq!(profile.get("bioLinks"), None);
    assert!(profile["bioNote"].as_str().unwrap().contains("unknown"));
}

#[tokio::test]
async fn friend_profile_reads_the_stored_bio_without_a_change_in_the_window() {
    let (_dir, runtime, db) =
        test_runtime_with_database("in-process-friend-bio", "usr_owner").unwrap();
    vrcx_0_persistence::profile_bio::profile_bio_upsert(
        &db,
        &vrcx_0_core::OwnerId::new("usr_owner"),
        "usr_friend",
        &vrcx_0_persistence::profile_bio::ProfileBioRecord {
            bio: "stored bio".into(),
            bio_links: Vec::new(),
            checked_at: "2026-09-18T00:00:00Z".into(),
        },
    )
    .unwrap();
    let tools = spawn_in_process_tools(runtime).await.unwrap();
    let arguments: Map<String, Value> = json!({ "user": "usr_friend" })
        .as_object()
        .cloned()
        .unwrap();
    let outcome = tools
        .call_tool("get_friend_profile", Some(arguments))
        .await
        .unwrap();
    assert!(!outcome.is_error, "{}", outcome.text);
    let profile = outcome.structured.expect("structured tool result");
    assert_eq!(profile["current"]["bio"], "stored bio");
}

#[tokio::test]
async fn my_avatars_mark_the_worn_one_and_filter_by_release_status() {
    let all = call("get_my_avatars", json!({})).await;
    assert_eq!(all["total"], 2);
    // Newest update first.
    assert_eq!(all["avatars"][0]["id"], "avtr_b");
    assert_eq!(all["avatars"][0]["isCurrent"], true);
    assert_eq!(all["avatars"][1]["platforms"], json!(["PC", "Android"]));
    assert_eq!(
        all["avatars"][1]["performance"][1],
        json!({ "platform": "Android", "rating": "Poor" })
    );

    let public = call("get_my_avatars", json!({ "releaseStatus": "public" })).await;
    assert_eq!(public["total"], 1);
    assert_eq!(public["avatars"][0]["name"], "Fox");
}

#[tokio::test]
async fn my_worlds_sort_by_visits_and_match_a_name_fragment() {
    let by_visits = call("get_my_worlds", json!({ "sort": "visits" })).await;
    assert_eq!(by_visits["worlds"][0]["id"], "wrld_a");
    assert_eq!(by_visits["worlds"][0]["favoriteRatePercent"], 5.0);
    assert_eq!(by_visits["worlds"][0]["tags"], json!(["chill"]));
    assert_eq!(by_visits["worlds"][1]["publicationDate"], Value::Null);

    let matched = call("get_my_worlds", json!({ "query": "test" })).await;
    assert_eq!(matched["total"], 1);
    assert_eq!(matched["worlds"][0]["name"], "Test Room");
}

/// Calls `name` with writes allowed or not; returns the result (or the
/// error text) and the `update_avatar` calls the port saw.
async fn call_edit(
    arguments: Value,
    writes_allowed: bool,
) -> (
    Result<Value, String>,
    Vec<crate::test_support::AvatarUpdate>,
) {
    let (_dir, mut runtime, _db) =
        test_runtime_with_database("in-process-me-edit", "usr_owner").unwrap();
    let content = Arc::new(own_content());
    runtime.own_content = content.clone();
    if writes_allowed {
        runtime.caller = crate::runtime::McpCaller::Assistant;
    }
    let tools = spawn_in_process_tools(runtime).await.unwrap();
    let arguments: Map<String, Value> = arguments.as_object().cloned().unwrap_or_default();
    let outcome = tools
        .call_tool("update_my_avatar", Some(arguments))
        .await
        .unwrap();
    let result = if outcome.is_error {
        Err(outcome.text)
    } else {
        Ok(outcome.structured.expect("structured tool result"))
    };
    let updates = content.updates.lock().unwrap().clone();
    (result, updates)
}

#[tokio::test]
async fn update_my_avatar_previews_by_default() {
    let (result, updates) = call_edit(
        json!({ "avatarId": "avtr_a", "name": "Red Fox", "description": "A fox." }),
        true,
    )
    .await;
    let out = result.unwrap();
    assert_eq!(out["dryRun"], true);
    assert_eq!(out["changed"], json!(["name", "description"]));
    assert_eq!(out["before"]["name"], "Fox");
    assert_eq!(
        out["after"],
        json!({ "name": "Red Fox", "description": "A fox." })
    );
    assert!(updates.is_empty());
}

#[tokio::test]
async fn update_my_avatar_saves_only_what_changed() {
    let (result, updates) = call_edit(
        json!({ "avatarId": "avtr_a", "name": " Fox ", "description": "New", "dryRun": false }),
        true,
    )
    .await;
    let out = result.unwrap();
    assert_eq!(out["dryRun"], false);
    assert_eq!(out["changed"], json!(["description"]));
    assert_eq!(out["after"]["description"], "New");
    assert_eq!(updates, vec![("avtr_a".into(), None, Some("New".into()))]);
}

#[tokio::test]
async fn update_my_avatar_needs_writes_enabled() {
    let (result, updates) = call_edit(
        json!({ "avatarId": "avtr_a", "name": "Red Fox", "dryRun": false }),
        false,
    )
    .await;
    let out = result.unwrap();
    assert_eq!(out["dryRun"], true);
    assert!(out["caveats"].to_string().contains("writes are disabled"));
    assert!(updates.is_empty());
}

#[tokio::test]
async fn update_my_avatar_refuses_other_avatars_and_blank_names() {
    let (result, _) = call_edit(
        json!({ "avatarId": "avtr_someone_else", "name": "Mine now", "dryRun": false }),
        true,
    )
    .await;
    assert!(result
        .unwrap_err()
        .contains("not one of your uploaded avatars"));

    let (result, _) = call_edit(json!({ "avatarId": "avtr_a", "name": "  " }), true).await;
    assert!(result.unwrap_err().contains("cannot be blank"));

    let (result, _) = call_edit(json!({ "avatarId": "avtr_a" }), true).await;
    assert!(result.unwrap_err().contains("needs a name"));
}
