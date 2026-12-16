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
            "bio": "hi",
            "bioLinks": ["https://example.com", ""],
            "pronouns": "they/them",
            "currentAvatar": "avtr_b",
            "tags": ["system_trust_veteran", "language_eng", "system_supporter"],
            "friends": ["usr_a", "usr_b"],
            "date_joined": "2020-01-02"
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
    assert_eq!(profile["bioLinks"], json!(["https://example.com"]));
    assert_eq!(profile["friendCount"], 2);
    assert_eq!(profile["hasVrcPlus"], true);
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
