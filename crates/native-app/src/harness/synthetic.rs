//! A synthetic, made-up data set for the harness: the events the runtime
//! would send for a small account (a dozen friends, a feed, notifications,
//! a game session, a group instance), replayed through
//! `Session::apply_event` so the pages have content instead of empty
//! states. No real person, id or host is used; every id is of the
//! `usr_00000000-0000-4000-8000-0000000xxxxx` style and image URLs are empty.
//!
//! The session has no backend here, so rows the real app reads from the
//! database (feed, notifications, game log) only show where a page reads the
//! session's own state; their events are still sent in the exact shape the
//! runtime uses (they bump the revisions, the feed's `Online` entries feed
//! `useRecentlyOnline`).

use serde_json::{json, Value};

use super::fixture::{AVATAR_ID, FRIEND_ID, GROUP_ID, INSTANCE, USER_ID, WORLD_ID};
use crate::session::Session;

/// A synthetic API endpoint (the `.invalid` TLD never resolves).
const ENDPOINT: &str = "https://api.example.invalid/api/1";
/// A synthetic realtime endpoint.
const WEBSOCKET: &str = "wss://pipeline.example.invalid";
/// A public instance of a second world.
const PUBLIC_INSTANCE: &str = "wrld_00000000-0000-4000-8000-00000000a002:23456~region(eu)";
/// A group instance of [`GROUP_ID`] in a third world.
const GROUP_INSTANCE: &str = "wrld_00000000-0000-4000-8000-00000000a003:34567~group(grp_00000000-0000-4000-8000-00000000d001)~groupAccessType(members)~region(us)";
/// A hidden (friends+) instance of a fourth world.
const HIDDEN_INSTANCE: &str = "wrld_00000000-0000-4000-8000-00000000a004:45678~hidden(usr_00000000-0000-4000-8000-00000000f007)~region(jp)";

/// The harness's notion of "now".
const NOW: &str = "2026-12-08T12:00:00.000Z";

/// Epoch ms of an RFC 3339 timestamp (0 when it does not parse).
fn ms(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

/// `n`th friend id (`f001` is [`FRIEND_ID`]).
fn friend_id(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-00000000f{n:03x}")
}

/// The id of the `n`th synthetic notification.
fn note_id(n: u32) -> String {
    format!("not_00000000-0000-4000-8000-0000000{n:05x}")
}

/// A `ParsedLocation` as `PresencePlace` carries it (`parseLocation`).
fn place(tag: &str) -> Value {
    serde_json::to_value(vrcx_0_core::location::parse_location(tag)).unwrap_or(Value::Null)
}

/// `PresenceView::Online`.
fn online(tag: &str, since: &str) -> Value {
    json!({
        "kind": "online",
        "place": { "location": place(tag), "travelingTo": null },
        "platform": "standalonewindows",
        "onlineSinceMs": ms(since),
    })
}

/// `PresenceView::Online` on the way to `to`.
fn traveling(to: &str, since: &str) -> Value {
    json!({
        "kind": "online",
        "place": { "location": place("traveling"), "travelingTo": place(to) },
        "platform": "standalonewindows",
        "onlineSinceMs": ms(since),
    })
}

/// `PresenceView::Active` (on the website or the mobile app).
fn active() -> Value {
    json!({ "kind": "active", "platform": "web" })
}

/// `PresenceView::Offline`.
fn offline() -> Value {
    json!({ "kind": "offline", "sinceMs": null })
}

/// A `PresenceEntry`.
fn entry(view: Value) -> Value {
    json!({ "rev": 1, "view": view })
}

/// One synthetic friend: name, status, status text, trust class, last
/// login, presence view.
struct Friend {
    name: &'static str,
    status: &'static str,
    text: &'static str,
    trust: &'static str,
    last_login: &'static str,
    view: Value,
}

/// The twelve friends, `f001` first (see [`friend_id`]).
fn friends() -> Vec<Friend> {
    let f = |name, status, text, trust, last_login, view| Friend {
        name,
        status,
        text,
        trust,
        last_login,
        view,
    };
    vec![
        f(
            "Aria Vale",
            "join me",
            "Come say hi",
            "x-tag-trusted",
            "2026-12-08T09:30:00.000Z",
            online(INSTANCE, "2026-12-08T09:30:00.000Z"),
        ),
        f(
            "Bram Okoye",
            "active",
            "",
            "x-tag-known",
            "2026-12-08T10:15:00.000Z",
            online(PUBLIC_INSTANCE, "2026-12-08T10:15:00.000Z"),
        ),
        f(
            "Cleo Hart",
            "ask me",
            "Group night",
            "x-tag-veteran",
            "2026-12-08T08:05:00.000Z",
            online(GROUP_INSTANCE, "2026-12-08T08:05:00.000Z"),
        ),
        f(
            "Dax Moreno",
            "busy",
            "Do not disturb",
            "x-tag-basic",
            "2026-12-08T07:40:00.000Z",
            online("private", "2026-12-08T07:40:00.000Z"),
        ),
        f(
            "Elin Sato",
            "join me",
            "",
            "x-tag-known",
            "2026-12-08T11:20:00.000Z",
            traveling(PUBLIC_INSTANCE, "2026-12-08T11:20:00.000Z"),
        ),
        f(
            "Finn Larsen",
            "join me",
            "Building a world",
            "x-tag-trusted",
            "2026-12-08T09:45:00.000Z",
            online(INSTANCE, "2026-12-08T09:45:00.000Z"),
        ),
        f(
            "Gwen Ito",
            "ask me",
            "",
            "x-tag-untrusted",
            "2026-12-08T10:50:00.000Z",
            online(HIDDEN_INSTANCE, "2026-12-08T10:50:00.000Z"),
        ),
        f(
            "Hugo Berg",
            "active",
            "On the website",
            "x-tag-trusted",
            "2026-12-08T06:00:00.000Z",
            active(),
        ),
        f(
            "Iris Wen",
            "busy",
            "",
            "x-tag-known",
            "2026-12-07T22:10:00.000Z",
            active(),
        ),
        f(
            "Jonas Pike",
            "offline",
            "",
            "x-tag-basic",
            "2026-12-07T18:30:00.000Z",
            offline(),
        ),
        f(
            "Kira Moon",
            "offline",
            "Back soon",
            "x-tag-veteran",
            "2026-12-06T21:00:00.000Z",
            offline(),
        ),
        f(
            "Leo Marsh",
            "offline",
            "",
            "x-tag-untrusted",
            "2026-12-04T15:45:00.000Z",
            offline(),
        ),
    ]
}

/// The display name of the `n`th (1-based) friend, empty past the list.
fn friend_name(n: u32) -> &'static str {
    friends().get(n as usize - 1).map_or("", |f| f.name)
}

/// A `FriendRecord` for the `n`th (1-based) friend.
fn friend_record(n: u32, f: &Friend) -> Value {
    let username = f.name.to_lowercase().replace(' ', "_");
    json!({
        "id": friend_id(n),
        "displayName": f.name,
        "username": username,
        "status": f.status,
        "statusDescription": f.text,
        "iconUrl": "",
        "isFriend": true,
        "last_activity": f.last_login,
        "last_login": f.last_login,
        "last_platform": "standalonewindows",
        "date_joined": "2024-03-01",
        "$trustClass": f.trust,
        "tags": [],
        "bio": "A synthetic friend for the screenshot harness.",
    })
}

/// `FavoriteBaselineSnapshot`: two remote friend groups, one local group, a
/// favourite world and avatar.
fn favorites_snapshot() -> Value {
    let (a, f, c, e) = (friend_id(1), friend_id(6), friend_id(3), friend_id(5));
    let group = |key: &str, name: &str, kind: &str, count: usize| {
        json!({
            "assign": true, "key": key, "type": kind, "name": key,
            "displayName": name, "capacity": 150, "count": count,
            "visibility": "private",
        })
    };
    json!({
        "currentUserId": USER_ID,
        "favoriteLimits": { "maxFavoriteGroups": { "friend": 3, "world": 4, "avatar": 6 },
                            "maxFavoritesPerGroup": { "friend": 150, "world": 100, "avatar": 50 } },
        "favoritesSortOrder": [],
        "remoteFavoritesById": {},
        "favoriteFriendIds": [a, f, c],
        "groupedFavoriteFriendIdsByGroupKey": {
            "group_0": [a, f],
            "group_1": [c],
        },
        "favoriteWorldIds": [WORLD_ID],
        "groupedFavoriteWorldIdsByGroupKey": { "worlds1": [WORLD_ID] },
        "favoriteAvatarIds": [AVATAR_ID],
        "cachedFavoriteGroupsById": {},
        "favoriteFriendGroups": [
            group("group_0", "Best Friends", "friend", 2),
            group("group_1", "Raid Team", "friend", 1),
        ],
        "favoriteWorldGroups": [group("worlds1", "Hangouts", "world", 1)],
        "favoriteAvatarGroups": [group("avatars1", "Daily", "avatar", 1)],
        "localAvatarFavorites": {},
        "localFriendFavorites": { "1": [e, friend_id(9)] },
        "localAvatarFavoriteGroups": [],
        "localFriendFavoriteGroups": [
            { "id": 1, "kind": "friend", "name": "Gaming", "shared": false }
        ],
        "localAvatarFavoritesList": [],
        "localFriendFavoritesList": [],
        "detail": "",
    })
}

/// `AuthenticatedRuntimePhaseSnapshot`, ready: the friend and favorites
/// baselines and the realtime transport.
fn phase() -> Value {
    let list = friends();
    let mut friends_by_id = serde_json::Map::new();
    let mut presence_by_id = serde_json::Map::new();
    let (mut online_ids, mut active_ids, mut offline_ids) = (vec![], vec![], vec![]);
    for (i, f) in list.iter().enumerate() {
        let n = i as u32 + 1;
        let id = friend_id(n);
        friends_by_id.insert(id.clone(), friend_record(n, f));
        presence_by_id.insert(id.clone(), entry(f.view.clone()));
        match f.view["kind"].as_str() {
            Some("online") => online_ids.push(id),
            Some("active") => active_ids.push(id),
            _ => offline_ids.push(id),
        }
    }
    let step = || {
        json!({ "status": "ready", "attempt": 1, "retryDelaySeconds": null,
                          "detail": "", "lastError": null })
    };
    json!({
        "runId": 1,
        "authScopeGeneration": 1,
        "userId": USER_ID,
        "endpoint": ENDPOINT,
        "websocket": WEBSOCKET,
        "phase": "ready",
        "friends": step(),
        "favorites": step(),
        "realtime": step(),
        "realtimeHealth": { "interrupted": false, "disconnectedAt": null, "retryAt": null },
        "friendBaselineRevision": 1,
        "friendBaseline": {
            "userId": USER_ID,
            "stale": false,
            "count": list.len(),
            "detail": "",
            "friendLogChanged": false,
            "snapshot": {
                "currentUserId": USER_ID,
                "friendsById": friends_by_id,
                "presenceById": presence_by_id,
                "generation": 1,
                "ordering": {
                    "onlineIds": online_ids,
                    "activeIds": active_ids,
                    "offlineIds": offline_ids,
                },
            },
        },
        "favoritesBaseline": {
            "userId": USER_ID,
            "stale": false,
            "count": 4,
            "snapshot": favorites_snapshot(),
        },
        "realtimeTransport": { "generation": 1, "clientRunId": 1, "sessionGeneration": 1 },
        "updatedAt": NOW,
    })
}

/// The signed-in user's `currentUserSnapshot`.
fn current_user() -> Value {
    json!({
        "id": USER_ID,
        "displayName": "Fixture User",
        "username": "fixture_user",
        "status": "join me",
        "statusDescription": "Running the harness",
        "bio": "A synthetic account for the screenshot harness.",
        "currentAvatar": AVATAR_ID,
        "currentAvatarThumbnailImageUrl": "",
        "currentAvatarImageUrl": "",
        "userIcon": "",
        "profilePicOverride": "",
        "homeLocation": WORLD_ID,
        "state": "online",
        "last_login": "2026-12-08T09:00:00.000Z",
        "last_platform": "standalonewindows",
        "date_joined": "2023-01-15",
        "tags": ["system_trust_known", "system_supporter"],
        "$trustClass": "x-tag-known",
        "$isVRCPlus": true,
        "isBoopingEnabled": true,
        "friends": (1..=12).map(friend_id).collect::<Vec<_>>(),
        "onlineFriends": (1..=7).map(friend_id).collect::<Vec<_>>(),
        "activeFriends": [friend_id(8), friend_id(9)],
        "offlineFriends": [friend_id(10), friend_id(11), friend_id(12)],
    })
}

/// A `FeedLiveEntry`, `type` first; `fields` are merged over the common
/// `created_at` / `userId` / `displayName` / `ownerUserId`.
fn feed_entry(kind: &str, at: &str, friend: u32, fields: Value) -> Value {
    let mut entry = json!({
        "type": kind,
        "created_at": at,
        "userId": friend_id(friend),
        "displayName": friend_name(friend),
        "ownerUserId": USER_ID,
    });
    if let (Some(map), Some(extra)) = (entry.as_object_mut(), fields.as_object()) {
        map.extend(extra.clone());
    }
    entry
}

/// The `realtimeFeedProjection` upserts: a mix of every common kind over
/// the last two days of the harness's clock.
fn feed_upserts() -> Vec<Value> {
    let gps = |at: &str, friend: u32, world: &str, to: &str, from: &str| {
        feed_entry(
            "GPS",
            at,
            friend,
            json!({ "location": to, "worldName": world, "previousLocation": from,
                    "time": 1_800_000, "groupName": "", "worldId": to.split(':').next() }),
        )
    };
    let presence = |kind: &str, at: &str, friend: u32, world: &str, location: &str| {
        feed_entry(
            kind,
            at,
            friend,
            json!({ "location": location, "worldName": world, "groupName": "",
                    "time": 5_400_000 }),
        )
    };
    let status = |at: &str, friend: u32, now: &str, text: &str, was: &str, was_text: &str| {
        feed_entry(
            "Status",
            at,
            friend,
            json!({ "status": now, "statusDescription": text, "previousStatus": was,
                    "previousStatusDescription": was_text }),
        )
    };
    let entries = vec![
        presence("Online", "2026-12-07T08:12:00.000Z", 4, "", "private"),
        gps(
            "2026-12-07T09:02:00.000Z",
            2,
            "Synthetic Cafe",
            PUBLIC_INSTANCE,
            "private",
        ),
        status(
            "2026-12-07T10:30:00.000Z",
            3,
            "ask me",
            "Group night",
            "join me",
            "",
        ),
        presence(
            "Offline",
            "2026-12-07T11:45:00.000Z",
            10,
            "Synthetic Cafe",
            PUBLIC_INSTANCE,
        ),
        feed_entry(
            "Bio",
            "2026-12-07T13:20:00.000Z",
            8,
            json!({ "bio": "Now with more synthetic data", "previousBio": "Hello" }),
        ),
        presence("Online", "2026-12-07T15:05:00.000Z", 9, "", "private"),
        gps(
            "2026-12-07T16:40:00.000Z",
            6,
            "Fixture Plaza",
            INSTANCE,
            PUBLIC_INSTANCE,
        ),
        feed_entry(
            "Avatar",
            "2026-12-07T18:10:00.000Z",
            5,
            json!({ "ownerId": friend_id(5), "previousOwnerId": friend_id(5),
                    "avatarName": "Fox Mk II", "previousAvatarName": "Fox Mk I",
                    "currentAvatarImageUrl": "", "previousCurrentAvatarImageUrl": "" }),
        ),
        status(
            "2026-12-07T19:25:00.000Z",
            4,
            "busy",
            "Do not disturb",
            "active",
            "",
        ),
        presence(
            "Offline",
            "2026-12-07T21:50:00.000Z",
            9,
            "Hangout Hall",
            "private",
        ),
        presence("Online", "2026-12-08T06:55:00.000Z", 8, "", "offline"),
        gps(
            "2026-12-08T07:40:00.000Z",
            4,
            "Hidden Atrium",
            "private",
            PUBLIC_INSTANCE,
        ),
        presence(
            "Online",
            "2026-12-08T08:05:00.000Z",
            3,
            "Synthetic Grove",
            GROUP_INSTANCE,
        ),
        feed_entry(
            "Bio",
            "2026-12-08T08:50:00.000Z",
            2,
            json!({ "bio": "Cafe regular", "previousBio": "" }),
        ),
        gps(
            "2026-12-08T09:30:00.000Z",
            1,
            "Fixture Plaza",
            INSTANCE,
            "private",
        ),
        feed_entry(
            "Avatar",
            "2026-12-08T10:00:00.000Z",
            7,
            json!({ "ownerId": friend_id(7), "previousOwnerId": friend_id(2),
                    "avatarName": "Lantern Spirit", "previousAvatarName": "Plain Robot",
                    "currentAvatarImageUrl": "", "previousCurrentAvatarImageUrl": "" }),
        ),
        status(
            "2026-12-08T10:35:00.000Z",
            1,
            "join me",
            "Come say hi",
            "active",
            "",
        ),
        gps(
            "2026-12-08T10:50:00.000Z",
            7,
            "Hidden Atrium",
            HIDDEN_INSTANCE,
            "private",
        ),
        presence("Online", "2026-12-08T11:20:00.000Z", 5, "", "traveling"),
        feed_entry(
            "Bio",
            "2026-12-08T11:40:00.000Z",
            6,
            json!({ "bio": "Always building", "previousBio": "Building" }),
        ),
    ];
    entries
        .into_iter()
        .enumerate()
        .map(|(i, entry)| json!({ "sequence": i + 1, "entry": entry }))
        .collect()
}

/// A `NotificationRow` as the projection carries it.
fn notification(
    n: u32,
    version: u8,
    kind: &str,
    sender: u32,
    message: &str,
    seen: bool,
    at: &str,
) -> Value {
    json!({
        "id": note_id(n),
        "version": version,
        "type": kind,
        "senderUserId": friend_id(sender),
        "senderUsername": friend_name(sender),
        "receiverUserId": USER_ID,
        "message": message,
        "title": "",
        "imageUrl": "",
        "link": "",
        "linkText": "",
        "seen": seen,
        "expired": false,
        "created_at": at,
        "createdAt": at,
        "details": {},
        "data": {},
        "responses": [],
    })
}

/// A `RealtimeNotificationUpsert` for `row`.
fn notification_upsert(row: Value, notify_menu: bool) -> Value {
    json!({
        "notification": row,
        "insertDefaults": null,
        "notifyMenu": notify_menu,
        "deliverRuntime": false,
        "runAutomation": false,
    })
}

/// A `GroupInstanceRecord` of [`GROUP_ID`] at [`GROUP_INSTANCE`].
fn group_instance() -> Value {
    let world = "wrld_00000000-0000-4000-8000-00000000a003";
    json!({
        "id": "34567~group",
        "instanceId": "34567~group(grp_00000000-0000-4000-8000-00000000d001)~groupAccessType(members)~region(us)",
        "worldId": world,
        "location": GROUP_INSTANCE,
        "tag": GROUP_INSTANCE,
        "groupId": GROUP_ID,
        "ownerId": GROUP_ID,
        "type": "group",
        "groupAccessType": "members",
        "region": "us",
        "active": true,
        "full": false,
        "closedAt": null,
        "queueEnabled": false,
        "capacity": 40,
        "recommendedCapacity": 24,
        "n_users": 7,
        "userCount": 7,
        "friendCount": 1,
        "users": [],
        "world": { "id": world, "name": "Synthetic Grove", "thumbnailImageUrl": "",
                   "imageUrl": "", "capacity": 40 },
        "group": { "groupId": GROUP_ID, "name": "Fixture Collective", "iconUrl": "",
                   "bannerUrl": "" },
        "groupName": "Fixture Collective",
    })
}

/// A `GameLogProjection` in [`INSTANCE`] after the game log said `kind`.
fn game_log(kind: &str, at: &str, players: &[u32]) -> Value {
    let list = friends();
    let players: Vec<Value> = players
        .iter()
        .map(|n| {
            let name = list.get(*n as usize - 1).map_or("", |f| f.name);
            json!({ "userId": friend_id(*n), "displayName": name,
                    "joinTimeMs": ms("2026-12-08T11:05:00.000Z") })
        })
        .collect();
    json!({
        "currentLocation": INSTANCE,
        "currentWorldId": WORLD_ID,
        "currentWorldName": "Fixture Plaza",
        "currentDestination": "",
        "currentLocationStartedAt": "2026-12-08T11:00:00.000Z",
        "currentLocationPlayerIds": players.iter().map(|p| p["userId"].clone()).collect::<Vec<_>>(),
        "currentLocationPlayers": players,
        "lastGameLogAt": at,
        "lastGameLogType": kind,
    })
}

/// The synthetic runtime events in replay order. Mirrors, in order: the
/// `authenticatedRuntimePhase` snapshot (roster and favorites baselines,
/// `friendRosterStore` / `favoriteStore`), `authenticatedSessionProjection`
/// and `realtimeCurrentUserProjection` (`auth.currentUserSnapshot`),
/// `realtimeFriendProjection`, the realtime feed and notification
/// projections, the game log, group instances, VRChat status, the websocket
/// and game-running state, and the ancillary toggles the status bar reads.
pub fn events() -> Vec<(String, Value)> {
    let e = |name: &str, payload: Value| (name.to_string(), payload);
    let (now_playing_at, started) = ("2026-12-08T11:30:00.000Z", "2026-12-08T10:55:00.000Z");
    vec![
        // `handleAuthenticatedRuntimePhase`: roster + favorites baselines,
        // websocket ready.
        e("authenticatedRuntimePhase", phase()),
        // `handleAuthenticatedSessionProjection`.
        e(
            "authenticatedSessionProjection",
            json!({ "revision": 1, "session": {
                "authScopeGeneration": 1,
                "userId": USER_ID,
                "displayName": "Fixture User",
                "endpoint": ENDPOINT,
                "websocket": WEBSOCKET,
                "currentUserSnapshot": current_user(),
            } }),
        ),
        // `handleRealtimeCurrentUserProjection`: a status change.
        e(
            "realtimeCurrentUserProjection",
            json!({ "generation": 2,
                    "patch": { "status": "join me", "statusDescription": "Running the harness" },
                    "gameStatePatch": null }),
        ),
        e(
            "realtimeWsStatus",
            json!({ "status": "connected", "websocketDomain": "pipeline.example.invalid",
                    "at": NOW, "clientRunId": 1, "generation": 1, "sessionGeneration": 1,
                    "reason": null, "statusCode": null }),
        ),
        // `handleRealtimeFriendProjection`: where the online friends have been
        // since, and one friend's status change.
        e(
            "realtimeFriendProjection",
            json!({
                "generation": 2,
                "baselineRevision": 1,
                "patches": [{
                    "userId": friend_id(2),
                    "record": { "id": friend_id(2), "displayName": "Bram Okoye",
                                "username": "bram_okoye", "status": "join me",
                                "statusDescription": "Open lobby", "iconUrl": "",
                                "isFriend": true, "last_login": "2026-12-08T10:15:00.000Z",
                                "$trustClass": "x-tag-known" },
                    "presence": entry(online(PUBLIC_INSTANCE, "2026-12-08T10:15:00.000Z")),
                }],
                "removals": [],
                "locationTimeSnapshot": [
                    { "userId": FRIEND_ID, "location": INSTANCE,
                      "sinceMs": ms("2026-12-08T11:05:00.000Z"), "source": "gameLog" },
                    { "userId": friend_id(6), "location": INSTANCE,
                      "sinceMs": ms("2026-12-08T11:10:00.000Z"), "source": "gameLog" },
                    { "userId": friend_id(2), "location": PUBLIC_INSTANCE,
                      "sinceMs": ms("2026-12-08T10:15:00.000Z"), "source": "realtime" },
                    { "userId": friend_id(3), "location": GROUP_INSTANCE,
                      "sinceMs": ms("2026-12-08T08:05:00.000Z"), "source": "realtime" },
                ],
                "friendLogChanged": false,
            }),
        ),
        // `handleRealtimeFeedProjection` (the signed-in user's entries).
        e(
            "realtimeFeedProjection",
            json!({ "generation": 1, "ownerUserId": USER_ID,
                    "upserts": feed_upserts(), "patches": [] }),
        ),
        // `handleRealtimeNotificationProjection`: unread and read rows.
        e(
            "realtimeNotificationProjection",
            json!({
                "generation": 1,
                "upserts": [
                    notification_upsert(
                        notification(1, 1, "friendRequest", 12, "", false, "2026-12-08T11:50:00.000Z"),
                        true,
                    ),
                    notification_upsert(
                        notification(2, 1, "invite", 1, "Come join the plaza", false,
                                     "2026-12-08T11:30:00.000Z"),
                        true,
                    ),
                    notification_upsert(
                        notification(3, 2, "group.announcement", 3, "Raid night moved to 20:00",
                                     false, "2026-12-08T09:15:00.000Z"),
                        true,
                    ),
                    notification_upsert(
                        notification(4, 1, "requestInvite", 2, "Can I come over?", true,
                                     "2026-12-07T20:00:00.000Z"),
                        false,
                    ),
                    notification_upsert(
                        notification(5, 2, "group.informative", 3, "Welcome to Fixture Collective",
                                     true, "2026-12-07T08:30:00.000Z"),
                        false,
                    ),
                ],
                "expiredIds": [],
                "seenIds": [note_id(4), note_id(5)],
                "clearMenuIfNoUnseen": false,
            }),
        ),
        // `applyRuntimeGameLogProjection`: a location, then players.
        e(
            "gameLogProjection",
            game_log("location", "2026-12-08T11:00:00.000Z", &[]),
        ),
        e(
            "gameLogProjection",
            game_log("OnPlayerJoined", "2026-12-08T11:05:00.000Z", &[1, 6]),
        ),
        e(
            "gameLogProjection",
            game_log("OnPlayerLeft", "2026-12-08T11:25:00.000Z", &[1]),
        ),
        e(
            "gameLogProjection",
            game_log("VideoPlay", now_playing_at, &[1]),
        ),
        // `handleGameLogSideEffect`: the video player's track.
        e(
            "gameLogSideEffect",
            json!({ "kind": "nowPlaying", "payload": {
                "url": "fixture://synthetic-track",
                "title": "Synthetic Song",
                "startedAt": now_playing_at,
                "length": 240.0,
                "paused": false,
            } }),
        ),
        // `useGroupInstancesStore`.
        e(
            "runtimeGroupInstancesProjection",
            json!({ "status": "ready", "userId": USER_ID, "endpoint": ENDPOINT,
                    "fetchedAt": NOW, "error": null,
                    "instances": [group_instance()], "groupOrder": [GROUP_ID] }),
        ),
        e(
            "vrcStatus",
            json!({ "status": "All Systems Operational", "indicator": "none",
                    "summary": "", "updatedAt": NOW, "lastFetchedAt": NOW,
                    "pollingIntervalMs": 300_000, "refreshing": false, "error": "" }),
        ),
        // `handleGameRunningUpdate` (a `HostSessionProjection`).
        e(
            "updateIsGameRunning",
            json!({ "isGameRunning": true, "isSteamVRRunning": false,
                    "lastGameStartedAt": started, "lastGameStateChangedAt": started,
                    "generation": 1, "gameChanged": true, "steamvrChanged": false,
                    "changedAt": started }),
        ),
        // The status bar toggles read these from `ancillary`.
        e(
            "desktopWidgetState",
            json!({ "supported": true, "enabled": false, "pinned": false, "clickThrough": false }),
        ),
        e(
            "notificationDoNotDisturbState",
            json!({ "mode": "off", "endsAt": null }),
        ),
        e(
            "gameIsolationState",
            json!({ "revision": 1, "enabled": false, "localGameAccount": null }),
        ),
        // `useEconomyBalance`'s realtime balance.
        e(
            "realtimeEconomyBalance",
            json!({ "userId": USER_ID, "walletBalance": 1250 }),
        ),
    ]
}

/// The signed-in user of a `--big` run.
pub fn big_user(roster: &[Value]) -> Value {
    let ids = |state: Option<&str>| {
        roster
            .iter()
            .filter(|f| state.is_none_or(|s| f["state"] == s))
            .map(|f| f["id"].clone())
            .collect::<Vec<_>>()
    };
    let mut user = current_user();
    user["friends"] = ids(None).into();
    user["onlineFriends"] = ids(Some("online")).into();
    user["activeFriends"] = ids(Some("active")).into();
    user["offlineFriends"] = ids(Some("offline")).into();
    user
}

/// The backend's roster of a `--big` run: `FriendBaselineEntry` by user id.
pub fn big_friends(roster: &[Value]) -> Value {
    let entries = roster.iter().map(|f| {
        let mut entry = big_record(f);
        entry["state"] = f["state"].clone();
        entry["location"] = f["location"].clone();
        entry["platform"] = "standalonewindows".into();
        (f["id"].as_str().unwrap_or_default().to_string(), entry)
    });
    Value::Object(entries.collect())
}

fn big_record(f: &Value) -> Value {
    json!({
        "id": f["id"], "displayName": f["displayName"], "username": "",
        "status": if f["state"] == "offline" { json!("offline") } else { f["status"].clone() },
        "statusDescription": f["statusDescription"], "iconUrl": "", "isFriend": true,
        "last_activity": f["lastSeen"], "last_login": f["lastSeen"],
        "last_platform": "standalonewindows", "date_joined": "2021-03-01",
        "$trustClass": "x-tag-trusted", "tags": [], "bio": "",
    })
}

fn big_view(f: &Value) -> Value {
    match f["state"].as_str() {
        Some("online") => online(
            f["location"].as_str().unwrap_or("private"),
            "2026-12-08T09:30:00.000Z",
        ),
        Some("active") => active(),
        _ => offline(),
    }
}

/// [`events`] with the roster and favorites of a `--big` run.
pub fn big_events(roster: &[Value]) -> Vec<(String, Value)> {
    let map = |f: fn(&Value) -> Value| {
        let entries = roster
            .iter()
            .map(|r| (r["id"].as_str().unwrap_or_default().to_string(), f(r)));
        Value::Object(entries.collect())
    };
    let user = big_user(roster);
    let mut phase = phase();
    let baseline = &mut phase["friendBaseline"];
    baseline["count"] = roster.len().into();
    baseline["snapshot"]["friendsById"] = map(big_record);
    baseline["snapshot"]["presenceById"] = map(|f| entry(big_view(f)));
    baseline["snapshot"]["ordering"] = json!({
        "onlineIds": user["onlineFriends"], "activeIds": user["activeFriends"],
        "offlineIds": user["offlineFriends"],
    });
    let id = |i: usize| roster[i % roster.len()]["id"].clone();
    // Four full groups of 150 on VRChat; twenty local ones of 100, as the
    // `big_profile` example stored them.
    let remote: Vec<(String, Vec<Value>)> = (0..4)
        .map(|g| {
            (
                format!("group_{g}"),
                (0..150).map(|i| id(g * 150 + i)).collect(),
            )
        })
        .collect();
    let favorites = &mut phase["favoritesBaseline"]["snapshot"];
    favorites["favoriteFriendIds"] = remote.iter().flat_map(|(_, ids)| ids.clone()).collect();
    favorites["groupedFavoriteFriendIdsByGroupKey"] = remote
        .iter()
        .map(|(key, ids)| (key.clone(), Value::from(ids.clone())))
        .collect::<serde_json::Map<_, _>>()
        .into();
    favorites["favoriteFriendGroups"] = remote
        .iter()
        .map(|(key, ids)| {
            json!({ "assign": true, "key": key, "type": "friend", "name": key,
                    "displayName": format!("VRChat {key}"), "capacity": 150,
                    "count": ids.len(), "visibility": "private" })
        })
        .collect();
    favorites["localFriendFavorites"] = (0..20)
        .map(|g| {
            let ids: Vec<Value> = (0..100).map(|i| id((g * 131 + i) % 1_400)).collect();
            ((g + 1).to_string(), Value::from(ids))
        })
        .collect::<serde_json::Map<_, _>>()
        .into();
    favorites["localFriendFavoriteGroups"] = (0..20)
        .map(|g| {
            json!({ "id": g + 1, "kind": "friend", "name": format!("Local friends {g}"),
                    "shared": false })
        })
        .collect();
    events()
        .into_iter()
        .filter(|(name, _)| name != "realtimeFriendProjection")
        .map(|(name, payload)| match name.as_str() {
            "authenticatedRuntimePhase" => (name, std::mem::take(&mut phase)),
            "authenticatedSessionProjection" => {
                let mut payload = payload;
                payload["session"]["currentUserSnapshot"] = user.clone();
                (name, payload)
            }
            _ => (name, payload),
        })
        .collect()
}

/// A friend moving to another friend's instance, as the websocket reports it.
pub fn big_move(roster: &[Value], n: usize) -> (String, Value) {
    let online: Vec<&Value> = roster.iter().filter(|f| f["state"] == "online").collect();
    let who = online[n * 7 % online.len()];
    let to = online[n * 13 % online.len()];
    let mut moved = who.clone();
    moved["location"] = to["location"].clone();
    (
        "realtimeFriendProjection".into(),
        json!({
            "generation": 2, "baselineRevision": 1, "removals": [],
            "patches": [{ "userId": who["id"], "record": big_record(who),
                          "presence": entry(big_view(&moved)) }],
        }),
    )
}

pub const BIG_ENDPOINT: &str = ENDPOINT;
pub const BIG_WEBSOCKET: &str = WEBSOCKET;

/// Page state that does not come through an event. A backend session
/// loads `instanceJoinHistoryStore` (`loadInstanceJoinHistory`) from the game
/// log; here the first and last joins of the friends' other instances are
/// recorded directly (the current instance's come from `gameLogProjection`).
pub fn seed_state(session: &mut Session) {
    for (world_id, name) in [
        (WORLD_ID, "Fixture Plaza"),
        (
            "wrld_00000000-0000-4000-8000-00000000a002",
            "Synthetic Lounge",
        ),
        ("wrld_00000000-0000-4000-8000-00000000a003", "Test Grounds"),
        ("wrld_00000000-0000-4000-8000-00000000a004", "Quiet Garden"),
    ] {
        session.names.seed_world(world_id, name);
    }
    session.names.seed_group(GROUP_ID, "Fixture Group");
    for (location, first, last) in [
        (
            PUBLIC_INSTANCE,
            "2026-12-08T10:15:00.000Z",
            "2026-12-08T10:15:00.000Z",
        ),
        (
            GROUP_INSTANCE,
            "2026-12-07T20:00:00.000Z",
            "2026-12-08T08:10:00.000Z",
        ),
        (
            HIDDEN_INSTANCE,
            "2026-12-08T10:50:00.000Z",
            "2026-12-08T10:50:00.000Z",
        ),
    ] {
        session.record_instance_join(location, &Value::String(first.into()));
        session.record_instance_join(location, &Value::String(last.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The event names `Session::apply` has an arm for.
    const HANDLED: &[&str] = &[
        "authenticatedRuntimePhase",
        "gameLogSideEffect",
        "desktopWidgetState",
        "notificationDoNotDisturbState",
        "gameIsolationState",
        "chatboxConfig",
        "chatboxState",
        "mutualGraphFetchStatus",
        "friendProfileLoadStatus",
        "groupMembershipBatchProgress",
        "groupModerationBatchProgress",
        "favoriteImportStatus",
        "groupBanImportStatus",
        "heartRateState",
        "noteExportStatus",
        "screenshotExportProgress",
        "realtimeEconomyBalance",
        "appLauncherSnapshot",
        "profileBackupStatus",
        "profileRestoreProgress",
        "feedLoggerHealth",
        "feedLoggerSync",
        "communityThemeState",
        "backgroundImageState",
        "favoritesChanged",
        "notificationMarkAllSeenProgress",
        "realtimeNotificationProjection",
        "realtimeEntryCorrection",
        "realtimeProjectionSync",
        "vrcStatus",
        "updateIsGameRunning",
        "realtimeInstanceQueueProjection",
        "realtimeFeedProjection",
        "runtimeGroupInstancesProjection",
        "gameLogProjection",
        "realtimeFriendProjection",
        "authenticatedSessionProjection",
        "realtimeCurrentUserProjection",
        "realtimeWsStatus",
    ];

    #[test]
    fn every_event_is_handled_and_the_data_lands_in_the_session() {
        let events = events();
        for (name, payload) in &events {
            assert!(HANDLED.contains(&name.as_str()), "{name} has no arm");
            assert!(payload.is_object(), "{name} payload is not an object");
        }
        let mut session = Session::default();
        for (name, payload) in &events {
            session.apply_event(name, payload);
        }
        seed_state(&mut session);
        assert_eq!(session.user_id.to_string(), USER_ID);
        assert_eq!(session.roster.friends.len(), 12);
        assert_eq!(session.group_instance_count, 1);
        assert!(session.ws_connected && session.game_running);
        assert_eq!(session.current_location, INSTANCE);
        assert!(session.feed_revision > 0 && session.notifications_revision > 0);
        assert!(session.roster.favorites.contains(FRIEND_ID));
        assert!(!session.joined_at.is_empty());
    }
}
