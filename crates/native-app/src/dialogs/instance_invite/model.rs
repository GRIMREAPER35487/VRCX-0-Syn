//! `inviteDialogModel.ts`: what the invite dialog lists and the favourite
//! groups it can add, as pure functions over the friend roster.

use std::collections::HashMap;

use serde_json::Value;

use crate::roster::{Roster, Section};

/// `normalizeString`.
pub fn normalize_id(value: &str) -> String {
    value.trim().to_string()
}

/// `onlineFriendIdsFromGroup`: the unique ids (trimmed, in order) of
/// friends whose presence section is online.
pub fn online_friend_ids_from_group(user_ids: &[String], roster: &Roster) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in user_ids {
        let id = normalize_id(id);
        if id.is_empty() || out.contains(&id) {
            continue;
        }
        if roster
            .friends
            .get(&id)
            .is_some_and(|f| f.presence.section() == Section::Online)
        {
            out.push(id);
        }
    }
    out
}

/// `displayNameForUser`: the current user's display name or username, a
/// friend's display name or username, else the id.
pub fn display_name_for_user(user_id: &str, roster: &Roster, current_user: &Value) -> String {
    let text = |k: &str| {
        current_user
            .get(k)
            .and_then(Value::as_str)
            .map(normalize_id)
            .unwrap_or_default()
    };
    if text("id") == user_id {
        return [text("displayName"), text("username")]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_else(|| user_id.to_string());
    }
    match roster.friends.get(user_id) {
        Some(f) => [normalize_id(&f.display_name), normalize_id(&f.username)]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_else(|| user_id.to_string()),
        None => user_id.to_string(),
    }
}

/// `pushUniqueLabel`.
pub fn push_unique_label(labels: &mut Vec<String>, label: &str) {
    let label = normalize_id(label);
    if !label.is_empty() && !labels.contains(&label) {
        labels.push(label);
    }
}

/// The favourite friend groups: the remote ones' key and label, then the
/// local ones as `local:<id>` and their name (`favorite_group_items`).
pub type GroupItems = [(String, String)];

/// The members of a favourite group item: the remote group's key, or
/// `local:<id>`.
fn members<'a>(key: &str, roster: &'a Roster) -> &'a [String] {
    let list = match key.strip_prefix("local:") {
        Some(id) => roster.local_favorites.get(id),
        None => roster.favorite_groups.get(key),
    };
    list.map(Vec::as_slice).unwrap_or(&[])
}

/// `buildFavoriteGroupLabelsByUserId`: each user's favourite group labels,
/// remote groups first, without repeats.
pub fn favorite_group_labels_by_user_id(
    items: &GroupItems,
    roster: &Roster,
) -> HashMap<String, Vec<String>> {
    let mut labels: HashMap<String, Vec<String>> = HashMap::new();
    for (key, label) in items {
        let label = if label.trim().is_empty() && !key.starts_with("local:") {
            key.as_str()
        } else {
            label.as_str()
        };
        for user_id in members(key, roster) {
            let user_id = normalize_id(user_id);
            if user_id.is_empty() {
                continue;
            }
            push_unique_label(labels.entry(user_id).or_default(), label);
        }
    }
    labels
}

/// `buildFriendsInCurrentInstanceIds`: the unique known friends among the
/// players of the current instance (online or not).
pub fn friends_in_current_instance_ids(player_ids: &[String], roster: &Roster) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in player_ids {
        let id = normalize_id(id);
        if !id.is_empty() && roster.friends.contains_key(&id) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// One favourite group of the "Add Favorite Friends" menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavoriteGroup {
    pub key: String,
    pub label: String,
    pub user_ids: Vec<String>,
}

/// `buildFavoriteGroupItems`: the groups with online friends, remote
/// (`remote:<key>`) and local (`local:<id>`).
pub fn favorite_group_items(
    items: &GroupItems,
    roster: &Roster,
) -> (Vec<FavoriteGroup>, Vec<FavoriteGroup>) {
    let (mut remote, mut local) = (Vec::new(), Vec::new());
    for (key, label) in items {
        let user_ids = online_friend_ids_from_group(members(key, roster), roster);
        if user_ids.is_empty() {
            continue;
        }
        if key.starts_with("local:") {
            local.push(FavoriteGroup {
                key: key.clone(),
                label: label.clone(),
                user_ids,
            });
        } else {
            let label = if normalize_id(label).is_empty() {
                key.clone()
            } else {
                normalize_id(label)
            };
            remote.push(FavoriteGroup {
                key: format!("remote:{key}"),
                label,
                user_ids,
            });
        }
    }
    (remote, local)
}

/// The ids the picker offers (`selectableUserIds`): the current user, then
/// the online and active friends, without repeats.
pub fn selectable_user_ids(current_user_id: &str, roster: &Roster) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    if !current_user_id.is_empty() {
        ids.push(current_user_id.to_string());
    }
    let [online, active, _] = roster.ordering();
    for friend in online.into_iter().chain(active) {
        let id = normalize_id(&friend.id);
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// A profile's icon (`userIcon`, `profilePicOverride`, then the avatar's
/// thumbnail), the `iconUrl` the repositories derive.
pub fn profile_icon(profile: &Value) -> String {
    [
        "userIcon",
        "profilePicOverride",
        "currentAvatarThumbnailImageUrl",
    ]
    .iter()
    .find_map(|k| {
        profile
            .get(*k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    })
    .unwrap_or("")
    .to_string()
}

/// `friendOptionMatches`: every whitespace-separated token of the query is
/// in the option's search text, case-blind.
pub fn option_matches(search: &str, query: &str) -> bool {
    let text = search.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|token| text.contains(token))
}

/// The badge `FriendMultiSelectOption.badge` shows: the first favourite
/// group and `+n` for the rest.
pub fn group_badge(labels: Option<&Vec<String>>) -> String {
    let Some((first, rest)) = labels.and_then(|l| l.split_first()) else {
        return String::new();
    };
    if rest.is_empty() {
        first.clone()
    } else {
        format!("{first} +{}", rest.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn roster() -> Roster {
        let mut roster = Roster::default();
        roster.apply_baseline(&json!({
            "friendsById": {
                "usr_online_display": {"id": "usr_online_display", "displayName": "Online Display"},
                "usr_online_username": {"id": "usr_online_username", "username": "Online Username"},
                "usr_offline": {"id": "usr_offline"},
                "usr_name_only": {"id": "usr_name_only"},
            },
            "presenceById": {
                "usr_online_display": {"view": {"kind": "online"}},
                "usr_online_username": {"view": {"kind": "pendingOffline"}},
                "usr_offline": {"view": {"kind": "offline"}},
                "usr_name_only": {"view": {"kind": "online"}},
            },
            "ordering": {
                "onlineIds": ["usr_online_display", "usr_online_username", "usr_name_only"],
                "activeIds": ["usr_offline"],
                "offlineIds": [],
            },
        }));
        roster
    }

    fn items(roster: &mut Roster) -> Vec<(String, String)> {
        roster.apply_favorites(&json!({
            "favoriteFriendGroups": [
                {"key": "group_remote", "displayName": "Remote Group"},
                {"key": "group_duplicate", "displayName": "Shared Group"},
            ],
            "groupedFavoriteFriendIdsByGroupKey": {
                "group_remote": ["usr_online_display", " usr_online_username ", ""],
                "group_duplicate": ["usr_online_display"],
            },
            "localFriendFavoriteGroups": [
                {"id": 1, "name": "Local Group"},
                {"id": 2, "name": "Shared Group"},
            ],
            "localFriendFavorites": {
                "1": ["usr_online_display", "usr_name_only"],
                "2": ["usr_online_display"],
            },
        }));
        vec![
            ("group_remote".into(), "Remote Group".into()),
            ("group_duplicate".into(), "Shared Group".into()),
            ("local:1".into(), "Local Group".into()),
            ("local:2".into(), "Shared Group".into()),
        ]
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn keeps_unique_online_friend_ids_in_input_order() {
        let r = roster();
        let input = ids(&[
            " usr_online_display ",
            "usr_online_username",
            "usr_online_display",
            "usr_offline",
            "",
            "usr_missing",
        ]);
        assert_eq!(
            online_friend_ids_from_group(&input, &r),
            ids(&["usr_online_display", "usr_online_username"])
        );
    }

    #[test]
    fn resolves_display_names_through_self_and_friend_fallbacks() {
        let r = roster();
        let me = |v: Value| display_name_for_user("usr_self", &r, &v);
        assert_eq!(
            me(json!({"id": "usr_self", "displayName": "Self Display", "username": "self_name"})),
            "Self Display"
        );
        assert_eq!(
            me(json!({"id": "usr_self", "username": "self_name"})),
            "self_name"
        );
        assert_eq!(me(json!({"id": "usr_self"})), "usr_self");
        let none = Value::Null;
        assert_eq!(
            display_name_for_user("usr_online_display", &r, &none),
            "Online Display"
        );
        assert_eq!(
            display_name_for_user("usr_online_username", &r, &none),
            "Online Username"
        );
        assert_eq!(
            display_name_for_user("usr_unknown", &r, &none),
            "usr_unknown"
        );
    }

    #[test]
    fn pushes_unique_non_empty_labels_in_insertion_order() {
        let mut labels = vec!["Existing".to_string()];
        for label in [" New ", "Existing", "", "", "Another"] {
            push_unique_label(&mut labels, label);
        }
        assert_eq!(labels, ids(&["Existing", "New", "Another"]));
    }

    #[test]
    fn builds_favorite_group_labels_per_user() {
        let mut r = roster();
        let groups = items(&mut r);
        let labels = favorite_group_labels_by_user_id(&groups, &r);
        assert_eq!(
            labels["usr_online_display"],
            ids(&["Remote Group", "Shared Group", "Local Group"])
        );
        assert_eq!(labels["usr_online_username"], ids(&["Remote Group"]));
        assert_eq!(labels["usr_name_only"], ids(&["Local Group"]));
        assert_eq!(labels.len(), 3);
    }

    #[test]
    fn keeps_known_friends_in_the_current_instance_online_or_not() {
        let r = roster();
        let input = ids(&[
            " usr_online_display ",
            "usr_online_display",
            "usr_offline",
            "usr_missing",
            "",
        ]);
        assert_eq!(
            friends_in_current_instance_ids(&input, &r),
            ids(&["usr_online_display", "usr_offline"])
        );
    }

    #[test]
    fn builds_favorite_group_menu_items_with_online_friends() {
        let mut r = roster();
        r.apply_favorites(&json!({
            "favoriteFriendGroups": [
                {"key": "remote_online", "displayName": "Remote Online"},
                {"key": "remote_empty", "displayName": "Remote Empty"},
            ],
            "groupedFavoriteFriendIdsByGroupKey": {
                "remote_online": ["usr_online_display", "usr_offline", "usr_online_username", "usr_online_display"],
                "remote_empty": ["usr_offline"],
            },
            "localFriendFavoriteGroups": [
                {"id": 3, "name": "Local Online"},
                {"id": 4, "name": "Local Empty"},
            ],
            "localFriendFavorites": {
                "3": ["usr_name_only", "usr_missing"],
                "4": ["usr_offline"],
            },
        }));
        let groups = vec![
            ("remote_online".to_string(), "Remote Online".to_string()),
            ("remote_empty".to_string(), "Remote Empty".to_string()),
            ("local:3".to_string(), "Local Online".to_string()),
            ("local:4".to_string(), "Local Empty".to_string()),
        ];
        let (remote, local) = favorite_group_items(&groups, &r);
        assert_eq!(
            remote,
            vec![FavoriteGroup {
                key: "remote:remote_online".into(),
                label: "Remote Online".into(),
                user_ids: ids(&["usr_online_display", "usr_online_username"]),
            }]
        );
        assert_eq!(
            local,
            vec![FavoriteGroup {
                key: "local:3".into(),
                label: "Local Online".into(),
                user_ids: ids(&["usr_name_only"]),
            }]
        );
    }

    #[test]
    fn no_groups_means_no_menu_items() {
        let r = roster();
        let (remote, local) = favorite_group_items(&[], &r);
        assert!(remote.is_empty() && local.is_empty());
    }

    #[test]
    fn selectable_ids_start_with_me_then_online_and_active() {
        let r = roster();
        assert_eq!(
            selectable_user_ids("usr_me", &r),
            ids(&[
                "usr_me",
                "usr_online_display",
                "usr_online_username",
                "usr_name_only"
            ])
        );
        // Sections come from each friend's presence, so an offline friend
        // listed among the active ids is not selectable.
        assert_eq!(selectable_user_ids("", &r).len(), 3);
    }

    #[test]
    fn search_needs_every_token() {
        assert!(option_matches("Online Display usr_a", "online usr_a"));
        assert!(option_matches("Online Display usr_a", "  "));
        assert!(!option_matches("Online Display usr_a", "online zzz"));
    }

    #[test]
    fn badge_shows_the_first_group_and_the_rest_count() {
        assert_eq!(group_badge(None), "");
        assert_eq!(group_badge(Some(&ids(&["A"]))), "A");
        assert_eq!(group_badge(Some(&ids(&["A", "B", "C"]))), "A +2");
    }

    #[test]
    fn profile_icon_prefers_the_user_icon() {
        let p = json!({"currentAvatarThumbnailImageUrl": "c", "profilePicOverride": "p"});
        assert_eq!(profile_icon(&p), "p");
        assert_eq!(
            profile_icon(&json!({"userIcon": "u", "profilePicOverride": "p"})),
            "u"
        );
        assert_eq!(profile_icon(&json!({})), "");
    }
}
