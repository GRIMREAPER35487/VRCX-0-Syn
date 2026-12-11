use super::*;
use serde_json::json;

fn world(value: Value) -> Map<String, Value> {
    let Value::Object(mut object) = value else {
        panic!("object expected")
    };
    shape_world_profile(&mut object);
    object
}

#[test]
fn shapes_raw_world_payloads() {
    let shaped = world(json!({
        "id": " wrld_123 ",
        "name": " Test  World ",
        "description": "  A world ＠home  ",
        "authorId": " usr_author ",
        "authorName": "",
        "releaseStatus": "",
        "thumbnailImageUrl": " thumb.png ",
        "imageUrl": " image.png ",
        "occupants": "12",
        "capacity": 40,
        "recommendedCapacity": "24 people",
        "favorites": 100.7,
        "visits": "2000",
        "popularity": "-7",
        "heat": "x",
        "tags": [" system_labs ", "", null],
        "created_at": "2026-01-01",
        "updatedAt": "2026-01-02",
        "platforms": ["standalonewindows", "quest"],
        "unityPackages": [
            { "platform": "android" },
            { "platformName": "ios" },
            { "assetVersion": { "platform": "windows" } }
        ],
        "instances": [["123", 4]]
    }));
    assert_eq!(shaped["id"], "wrld_123");
    assert_eq!(shaped["name"], "Test World");
    assert_eq!(shaped["description"], "A world @home");
    assert_eq!(shaped["authorId"], "usr_author");
    assert_eq!(shaped["authorName"], "usr_author");
    assert_eq!(shaped["releaseStatus"], "unknown");
    assert_eq!(shaped["thumbnailImageUrl"], "thumb.png");
    assert_eq!(shaped["imageUrl"], "image.png");
    assert_eq!(shaped["occupants"], 12);
    assert_eq!(shaped["capacity"], 40);
    assert_eq!(shaped["recommendedCapacity"], 24);
    assert_eq!(shaped["favorites"], 100);
    assert_eq!(shaped["visits"], 2000);
    assert_eq!(shaped["popularity"], -7);
    assert_eq!(shaped["heat"], 0);
    assert_eq!(shaped["tags"], json!(["system_labs"]));
    assert_eq!(shaped["isLabs"], true);
    assert_eq!(shaped["createdAt"], "2026-01-01");
    assert_eq!(shaped["updatedAt"], "2026-01-02");
    assert_eq!(shaped["publicationDate"], "");
    assert_eq!(shaped["platforms"], json!(["PC", "Quest", "iOS"]));
    assert_eq!(shaped["instances"], json!([["123", 4]]));
}

#[test]
fn keeps_null_publication_date_and_unknown_author_default() {
    let shaped = world(json!({ "publicationDate": null, "previewYoutubeId": null }));
    assert_eq!(shaped["publicationDate"], Value::Null);
    assert_eq!(shaped["previewYoutubeId"], Value::Null);
    assert_eq!(shaped["authorName"], "Unknown author");
    assert_eq!(shaped["platforms"], json!([]));
}

#[test]
fn shaping_twice_is_stable() {
    let once = world(json!({
        "id": "wrld_1",
        "name": "A ＃1",
        "unityPackages": [{ "platform": "android" }],
        "created_at": "2026-01-01"
    }));
    let twice = world(Value::Object(once.clone()));
    assert_eq!(once, twice);
}

#[test]
fn bio_symbols_match_vrcx() {
    assert_eq!(replace_bio_symbols("a＠b  c ⁄ d \n"), "a@b c / d");
}

#[test]
fn shapes_world_lists() {
    let body = shape_world_response_body(r#"[{"id":"wrld_a"}]"#).unwrap();
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value[0]["releaseStatus"], "unknown");
    assert!(shape_world_response_body("nope").is_none());
}

fn avatar(value: Value, extras: &AvatarExtras) -> Map<String, Value> {
    let Value::Object(mut object) = value else {
        panic!("object expected")
    };
    shape_avatar_profile(&mut object, extras);
    object
}

#[test]
fn shapes_avatars_and_keeps_nullable_metadata() {
    let shaped = avatar(
        json!({
            "id": "avtr_redacted",
            "name": " Avatar ＃1 ",
            "acknowledgements": null,
            "author_id": "usr_redacted",
            "author_name": "Author",
            "createdAt": "2026-01-01T00:00:00.000Z",
            "image_url": " img ",
            "listingDate": null,
            "styles": { "primary": "classic" },
            "unityPackages": [{ "platform": "standalonewindows" }, "junk", null],
            "version": "3",
            "$tags": [{ "tag": "kept" }]
        }),
        &AvatarExtras::default(),
    );
    assert_eq!(shaped["name"], "Avatar #1");
    assert_eq!(shaped["acknowledgements"], Value::Null);
    assert_eq!(shaped["listingDate"], Value::Null);
    assert_eq!(shaped["authorId"], "usr_redacted");
    assert_eq!(shaped["authorName"], "Author");
    assert_eq!(shaped["releaseStatus"], "unknown");
    assert_eq!(shaped["imageUrl"], "img");
    assert_eq!(shaped["thumbnailImageUrl"], "");
    assert_eq!(shaped["created_at"], "2026-01-01T00:00:00.000Z");
    assert_eq!(shaped["updated_at"], "");
    assert_eq!(shaped["version"], 3);
    assert_eq!(
        shaped["unityPackages"],
        json!([{ "platform": "standalonewindows" }])
    );
    assert_eq!(shaped["$tags"], json!([{ "tag": "kept", "color": null }]));
    assert_eq!(shaped["$timeSpent"], 0);
    assert_eq!(shaped["$memo"], "");
    assert_eq!(shaped["$isCached"], false);
}

#[test]
fn applies_local_avatar_metadata() {
    let shaped = avatar(
        json!({ "id": " avtr_local ", "authorId": " usr_author ", "$memo": "stale" }),
        &AvatarExtras {
            local_tags: Some(json!([
                { "tag": " favorite ", "color": " #123456 " },
                { "tag": "", "color": "ignored" }
            ])),
            time_spent: Some(42),
            memo: Some(" local memo ".into()),
            cached: true,
        },
    );
    assert_eq!(shaped["id"], "avtr_local");
    assert_eq!(shaped["authorName"], "usr_author");
    assert_eq!(
        shaped["$tags"],
        json!([{ "tag": "favorite", "color": "#123456" }])
    );
    assert_eq!(shaped["$timeSpent"], 42);
    assert_eq!(shaped["$memo"], " local memo ");
    assert_eq!(shaped["$isCached"], true);

    let plain = avatar(
        json!({ "$memo": "stale", "$timeSpent": 9 }),
        &AvatarExtras::empty(false),
    );
    assert_eq!(plain["$memo"], "");
    assert_eq!(plain["$timeSpent"], 0);
}

fn group(value: Value) -> Map<String, Value> {
    let Value::Object(mut object) = value else {
        panic!("object expected")
    };
    shape_group_profile(&mut object);
    object
}

#[test]
fn shapes_group_fields_counts_roles_and_url() {
    let shaped = group(json!({
        "groupId": " grp_123 ",
        "name": " Test Group ",
        "description": "  Description ＃1  ",
        "rules": "  Rules  ",
        "shortCode": "VRCX",
        "discriminator": "1234",
        "bannerUrl": " banner.png ",
        "iconUrl": " icon.png ",
        "memberCount": "42",
        "onlineMemberCount": 7,
        "ownerId": " usr_owner ",
        "privacy": " public ",
        "membershipStatus": " member ",
        "languages": [" eng ", "", null],
        "links": [" https://example.test "],
        "tags": [" tag ", ""],
        "roles": [
            {
                "id": " role_1 ",
                "name": " Admin ",
                "description": " Full access ",
                "order": "1",
                "permissions": [" group-members-manage ", null, ""]
            },
            { "id": "role_2", "order": 2, "isManagementRole": true },
            null
        ]
    }));
    assert_eq!(shaped["id"], "grp_123");
    assert_eq!(shaped["name"], "Test Group");
    assert_eq!(shaped["displayName"], "Test Group");
    assert_eq!(shaped["description"], "Description #1");
    assert_eq!(shaped["rules"], "Rules");
    assert_eq!(shaped["url"], "https://vrc.group/VRCX.1234");
    assert_eq!(shaped["bannerUrl"], "banner.png");
    assert_eq!(shaped["memberCount"], 42);
    assert_eq!(shaped["onlineMemberCount"], 7);
    assert_eq!(shaped["ownerId"], "usr_owner");
    assert_eq!(shaped["ownerDisplayName"], "");
    assert_eq!(shaped["privacy"], "public");
    assert_eq!(shaped["membershipStatus"], "member");
    assert_eq!(shaped["languages"], json!(["eng"]));
    assert_eq!(shaped["links"], json!(["https://example.test"]));
    assert_eq!(shaped["tags"], json!(["tag"]));
    assert_eq!(
        shaped["roles"],
        json!([
            {
                "id": "role_1",
                "name": "Admin",
                "description": "Full access",
                "isManagementRole": false,
                "permissions": ["group-members-manage"]
            },
            {
                "id": "role_2",
                "name": "",
                "description": "",
                "order": 2,
                "isManagementRole": true,
                "permissions": []
            }
        ])
    );
    assert_eq!(shaped["isVerified"], false);
    assert_eq!(shaped["myMember"]["roleIds"], json!([]));
}

#[test]
fn keeps_nullable_group_membership_and_owner_fallbacks() {
    let shaped = group(json!({
        "id": "grp_redacted",
        "createdAt": { "malformed": true },
        "updatedAt": 42,
        "myMember": null,
        "memberCountSyncedAt": null,
        "owner": { "userId": "usr_owner", "username": " owner ＠name " },
        "galleries": [{ "id": "gal_redacted", "roleIdsToView": null }]
    }));
    assert_eq!(shaped["id"], "grp_redacted");
    assert_eq!(shaped["createdAt"], "");
    assert_eq!(shaped["updatedAt"], "");
    assert_eq!(shaped["myMember"], Value::Null);
    assert_eq!(shaped["memberCountSyncedAt"], "");
    assert_eq!(shaped["ownerId"], "usr_owner");
    assert_eq!(shaped["ownerDisplayName"], "owner @name");
    assert_eq!(shaped["galleries"][0]["roleIdsToView"], Value::Null);
}

#[test]
fn user_group_rows_use_the_group_id_not_the_membership_id() {
    let body = shape_group_response_body(
        r#"[{"id":"gmem_membership_1","groupId":"grp_real_1","name":"Real Group"}]"#,
    )
    .unwrap();
    let rows: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(rows[0]["id"], "grp_real_1");

    let once =
        group(json!({ "groupId": "grp_1", "name": "G", "shortCode": "A", "discriminator": "1" }));
    assert_eq!(group(Value::Object(once.clone())), once);
}
