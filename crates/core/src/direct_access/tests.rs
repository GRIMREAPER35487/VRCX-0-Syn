use serde_json::json;

use super::*;

const WORLD_ID: &str = "wrld_12345678-1234-1234-1234-1234567890ab";
const AVATAR_ID: &str = "avtr_12345678-1234-1234-1234-1234567890ab";
const INSTANCE_ID: &str = "12345~hidden(usr_owner)";
const INSTANCE_ID_ENCODED: &str = "12345~hidden%28usr_owner%29";

fn location() -> String {
    format!("{WORLD_ID}:{INSTANCE_ID}")
}

fn world(world_id: &str, launch: Option<(&str, &str)>) -> DirectAccessTarget {
    DirectAccessTarget::World {
        world_id: world_id.to_string(),
        title: String::new(),
        launch: launch.map(|(short_name, launch_token)| InstanceLaunchTarget {
            location: location(),
            short_name: short_name.to_string(),
            launch_token: launch_token.to_string(),
        }),
    }
}

fn target(input: &str) -> Option<DirectAccessTarget> {
    parse_direct_access(input).target
}

#[test]
fn relay_instance_links_keep_short_name_and_token() {
    let link = format!(
        "{VRCX_OPEN_RELAY_ORIGIN}/instance/{WORLD_ID}?instanceId={INSTANCE_ID_ENCODED}&launchToken=secureToken"
    );
    let found = parse_direct_access(&link);
    assert!(found.detected);
    assert_eq!(
        found.target,
        Some(world(WORLD_ID, Some(("", "secureToken"))))
    );

    let link = format!(
        "{VRCX_OPEN_RELAY_ORIGIN}/instance/{WORLD_ID}?instanceId={INSTANCE_ID_ENCODED}&shortName=inviteToken"
    );
    assert_eq!(
        target(&link),
        Some(world(WORLD_ID, Some(("inviteToken", ""))))
    );
}

#[test]
fn launch_urls_open_the_world_and_the_instance() {
    for input in [
        format!("vrchat://launch?id={WORLD_ID}%3A{INSTANCE_ID_ENCODED}&shortName=freshTok"),
        format!(
            "https://vrchat.com/home/launch?worldId={WORLD_ID}&instanceId={INSTANCE_ID_ENCODED}&shortName=freshTok"
        ),
        format!("{}&shortName=freshTok", location()),
    ] {
        let found = parse_direct_access(&input);
        assert!(found.detected, "{input}");
        assert_eq!(found.target, Some(world(WORLD_ID, Some(("freshTok", "")))), "{input}");
    }
}

#[test]
fn world_only_inputs_open_no_launch_dialog() {
    for input in [
        WORLD_ID.to_string(),
        format!("https://vrchat.com/home/world/{WORLD_ID}"),
        format!("https://vrchat.com/home/launch?worldId={WORLD_ID}&instanceId="),
        format!("https://vrchat.com/home/launch?worldId={WORLD_ID}&instanceId=%3Abad"),
        format!("vrchat://launch?id={WORLD_ID}"),
        format!("{WORLD_ID}:"),
    ] {
        assert_eq!(target(&input), Some(world(WORLD_ID, None)), "{input}");
    }
}

#[test]
fn short_links_need_a_lookup_and_bare_ones_are_not_detected() {
    let found = parse_direct_access("https://vrch.at/AbCd1234");
    assert!(found.detected);
    assert_eq!(
        found.target,
        Some(DirectAccessTarget::InstanceShortName {
            short_name: "AbCd1234".into()
        })
    );
    assert!(!parse_direct_access("https://vrch.at/AbCd1234extra").detected);
    let bare = parse_direct_access("abcd1234");
    assert!(!bare.detected);
    assert!(bare.target.is_some());
}

#[test]
fn short_name_responses_resolve_to_the_instance_or_the_world() {
    let json =
        json!({ "location": location(), "shortName": "resolved", "world": { "name": "World" } });
    assert_eq!(
        instance_from_short_name(&json, "AbCd1234"),
        Some(DirectAccessTarget::World {
            world_id: WORLD_ID.into(),
            title: "World".into(),
            launch: Some(InstanceLaunchTarget {
                location: location(),
                short_name: "resolved".into(),
                launch_token: String::new(),
            }),
        })
    );
    for location in [WORLD_ID, "invalid-location"] {
        let json = json!({ "location": location, "world": { "id": WORLD_ID } });
        let Some(DirectAccessTarget::World {
            world_id, launch, ..
        }) = instance_from_short_name(&json, "AbCd1234")
        else {
            panic!("expected a world for {location}");
        };
        assert_eq!(world_id, WORLD_ID);
        assert!(launch.is_none());
    }
    assert_eq!(instance_from_short_name(&json!({}), "AbCd1234"), None);
}

#[test]
fn detects_links_and_prefixed_ids() {
    for input in [
        format!("https://vrchat.com/home/world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev/world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev/avatar/{AVATAR_ID}"),
        format!("https://vrchat.com/home/launch?worldId={WORLD_ID}"),
        format!("https://vrchat.com/home/launch?worldId={WORLD_ID}&instanceId=x"),
        "https://vrchat.com/home/user/usr_id".into(),
        "https://vrchat.com/home/avatar/avtr_id".into(),
        "https://vrchat.com/home/group/grp_id".into(),
        "https://vrch.at/abcd1234".into(),
        "https://vrc.group/vrcx.1234".into(),
        format!("vrchat://launch?id={WORLD_ID}%3A{INSTANCE_ID_ENCODED}"),
        location(),
        WORLD_ID.into(),
        "usr_12345678-1234-1234-1234-1234567890ab".into(),
        AVATAR_ID.into(),
        "grp_12345678-1234-1234-1234-1234567890ab".into(),
        "vrcx.1234".into(),
    ] {
        assert!(parse_direct_access(&input).detected, "{input}");
    }
}

#[test]
fn rejects_name_like_tokens_queries_and_malformed_links() {
    for input in ["Kagamine", "abcd1234", "MapleNagis"] {
        assert!(!parse_direct_access(input).detected, "{input}");
    }
    for input in [
        String::new(),
        "   ".into(),
        "hello world".into(),
        "https://vrchat.com/home".into(),
        "https://open.vrcx-0.dev/world/wrld_invalid".into(),
        format!("http://open.vrcx-0.dev/world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev.example.com/world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev//world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev/world/{WORLD_ID}/extra"),
        format!("Open world: https://open.vrcx-0.dev/world/{WORLD_ID}"),
        format!("https://open.vrcx-0.dev/avatar/{WORLD_ID}"),
        "https://example.com/x".into(),
    ] {
        let found = parse_direct_access(&input);
        assert!(!found.detected, "{input}");
        assert_eq!(found.target, None, "{input}");
    }
}

#[test]
fn share_links_and_ids_open_their_dialogs() {
    assert_eq!(
        target(&format!("https://open.vrcx-0.dev/world/{WORLD_ID}")),
        Some(world(WORLD_ID, None))
    );
    assert_eq!(
        target(&format!("https://open.vrcx-0.dev/avatar/{AVATAR_ID}")),
        Some(DirectAccessTarget::Avatar {
            avatar_id: AVATAR_ID.into()
        })
    );
    assert_eq!(
        target("MapleNagis"),
        Some(DirectAccessTarget::User {
            user_id: "MapleNagis".into()
        })
    );
}

#[test]
fn group_codes_match_with_their_original_casing() {
    assert_eq!(
        target("https://vrc.group/VRCX.1234"),
        Some(DirectAccessTarget::GroupShortCode {
            short_code: "VRCX.1234".into()
        })
    );
    let json = json!([
        { "id": "grp_other", "shortCode": "VRCX", "discriminator": "9999" },
        { "id": "grp_12345678-1234-1234-1234-1234567890ab", "name": "VRCX Group", "shortCode": "VRCX", "discriminator": "1234" }
    ]);
    let Some(DirectAccessTarget::Group {
        group_id,
        title,
        seed,
    }) = group_from_short_code(&json, "VRCX.1234")
    else {
        panic!("expected a group");
    };
    assert_eq!(group_id, "grp_12345678-1234-1234-1234-1234567890ab");
    assert_eq!(title, "VRCX Group");
    assert!(seed.is_some());
    assert_eq!(group_from_short_code(&json, "vrcx.1234"), None);
}

#[test]
fn launch_url_location_reads_vrchat_launch_links() {
    assert_eq!(
        launch_url_location(&format!(
            "https://vrchat.com/home/launch?worldId={WORLD_ID}&instanceId={INSTANCE_ID_ENCODED}&shortName=t"
        )),
        format!("{}&shortName=t", location())
    );
    assert_eq!(launch_url_location("not a url"), "not a url");
}

#[test]
fn relay_instance_links_round_trip_encoded_tokens() {
    let instance_id = "12345~private(usr_12345678-1234-1234-1234-1234567890ab)~canRequestInvite~region(jp)~nonce(abc)";
    // as built by the UI's vrcxInstanceDeepLink (URLSearchParams encoding)
    let link = format!(
        "{VRCX_OPEN_RELAY_ORIGIN}/instance/{WORLD_ID}?instanceId=12345%7Eprivate%28usr_12345678-1234-1234-1234-1234567890ab%29%7EcanRequestInvite%7Eregion%28jp%29%7Enonce%28abc%29&shortName=token%2Bwith%2Fsymbols%3D&launchToken=secure%2Ftoken%2Bvalue%3D"
    );
    assert_eq!(
        relay_instance_link(&link),
        Some((
            WORLD_ID.to_string(),
            instance_id.to_string(),
            "token+with/symbols=".to_string(),
            "secure/token+value=".to_string()
        ))
    );
}

#[test]
fn relay_instance_links_reject_ambiguous_or_malformed_input() {
    let base = format!("{VRCX_OPEN_RELAY_ORIGIN}/instance/{WORLD_ID}");
    for link in [
        base.clone(),
        format!("{base}?instanceId="),
        format!("{base}?instanceId=123&instanceId=456"),
        format!("{base}?instanceId=123&shortName=a&shortName=b"),
        format!("{base}?instanceId=123&launchToken=a&launchToken=b"),
        format!("{base}?instanceId=123&launchToken=token%00"),
        format!("{base}?instanceId=123%26shortName%3Devil"),
        format!("{base}?instanceId=123%0a"),
        format!("{base}?instanceId=123#fragment"),
        format!("{base}/extra?instanceId=123"),
        format!(
            "{}?instanceId=123",
            base.replace("open.vrcx-0.dev", "open.vrcx-0.dev.evil")
        ),
    ] {
        assert_eq!(relay_instance_link(&link), None, "{link}");
        assert!(!parse_direct_access(&link).detected, "{link}");
    }
}
