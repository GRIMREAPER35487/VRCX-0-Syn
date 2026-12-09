//! The presence panel's instance owner and the users in the same instance
//! (`userDialogLocationOwner.ts`, `userDialogLocationUsers.ts`,
//! `useUserDialogLocationPanel`): the owner is resolved from the location
//! (else the instance record), the list shows the owner first (as the
//! instance creator), then the signed-in user and the friends in that
//! instance, by name, with how long each has been there.

use std::collections::HashMap;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::{s, UserDialog};
use crate::entity::actions::open_user;
use crate::entity::user::{image_url, status_dot, trust_color, UserListItem};
use crate::roster::{trust_of, Friend, Kind, LocationTime, Place, Trust};

/// `hasGroupIdPrefix`.
pub(super) fn is_group_id(id: &str) -> bool {
    id.trim().starts_with("grp_")
}

/// The first non-empty text, trimmed (`a || b || c` over strings).
fn first_text<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    values
        .into_iter()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `resolveOwnerId`: the owner (or creator, user or group) a record names,
/// else the fallbacks.
pub(super) fn resolve_owner_id(
    source: Option<&Value>,
    fallback_owner: &str,
    fallback_group: &str,
) -> String {
    let nested = |key: &str| source.and_then(|v| v.get(key)).filter(|v| v.is_object());
    let user_keys = ["id", "userId", "user_id"];
    let mut candidates: Vec<&str> = [
        "ownerUserId",
        "owner_user_id",
        "ownerId",
        "owner_id",
        "userId",
        "user_id",
        "creatorUserId",
        "creator_user_id",
    ]
    .iter()
    .map(|k| s(source, k))
    .collect();
    for key in ["ownerUser", "owner", "creatorUser", "user"] {
        let record = nested(key);
        candidates.extend(user_keys.iter().map(|k| s(record, k)));
    }
    candidates.extend([s(source, "groupId"), s(source, "group_id")]);
    let group = nested("group");
    candidates.extend(["id", "groupId", "group_id"].iter().map(|k| s(group, k)));
    candidates.extend([fallback_owner, fallback_group]);
    first_text(candidates)
}

/// `isSameInstanceLocation`: the same world and instance.
pub(super) fn same_instance(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (a, b) = (Place::parse(a), Place::parse(b));
    !a.world_id.is_empty()
        && a.world_id == b.world_id
        && !a.instance_id.is_empty()
        && a.instance_id == b.instance_id
}

/// The image fields of a user record, as `userImage` reads them.
fn record_image(record: &Value) -> String {
    [
        "profilePicOverrideThumbnail",
        "profilePicOverride",
        "userIcon",
        "currentAvatarThumbnailImageUrl",
        "currentAvatarImageUrl",
    ]
    .iter()
    .map(|k| s(Some(record), k))
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string()
}

/// One user in the list.
#[derive(Clone)]
pub(super) struct Member {
    id: String,
    name: String,
    icon: String,
    creator: bool,
    friend: bool,
    status: String,
    status_description: String,
    trust: Trust,
}

impl Member {
    fn from_record(record: &Value, id: &str, creator: bool) -> Self {
        let name = first_text([
            s(Some(record), "displayName"),
            s(Some(record), "username"),
            id,
        ]);
        Self {
            id: id.to_string(),
            name,
            icon: record_image(record),
            creator,
            friend: false,
            status: s(Some(record), "status").to_string(),
            status_description: s(Some(record), "statusDescription").to_string(),
            trust: trust_of(record),
        }
    }

    fn from_friend(friend: &Friend, creator: bool) -> Self {
        Self {
            id: friend.id.clone(),
            name: first_text([
                friend.display_name.as_str(),
                friend.username.as_str(),
                friend.id.as_str(),
            ]),
            icon: friend.icon_url.clone(),
            creator,
            friend: true,
            status: friend.status.clone(),
            status_description: friend.status_description.clone(),
            trust: friend.trust,
        }
    }
}

/// `sortLocationUsers`: by name, case-insensitively.
fn sort_members(members: &mut [Member]) {
    members.sort_by_key(|m| m.name.to_lowercase());
}

/// `buildUserDialogLocationUsers` for `location`: the owner first, then the
/// signed-in user (when in that instance) and the friends in it.
pub(super) fn members(d: &UserDialog, location: &str, cx: &App) -> Vec<Member> {
    let session = d.session.read(cx);
    let me_id = session.user_id.to_string();
    let owner_id = d.owner_id.clone();
    let owner_user = !owner_id.is_empty() && !is_group_id(&owner_id);
    let mut others: Vec<Member> = Vec::new();
    // The signed-in user, when the game (or their presence) is in it.
    let my_location = if session.current_location.trim().is_empty() {
        first_text([
            s(Some(&session.current_user), "$locationTag"),
            s(Some(&session.current_user), "location"),
        ])
    } else {
        session.current_location.clone()
    };
    let me_here = !me_id.is_empty() && same_instance(&my_location, location);
    if me_here && me_id != owner_id {
        others.push(Member::from_record(&session.current_user, &me_id, false));
    }
    for friend in session.roster.friends.values() {
        if friend.id == owner_id || friend.id == me_id || friend.presence.kind != Kind::Online {
            continue;
        }
        if same_instance(&friend.presence.location_tag(true, false), location) {
            others.push(Member::from_friend(friend, false));
        }
    }
    sort_members(&mut others);
    let mut rows = Vec::with_capacity(others.len() + 1);
    if owner_user {
        let owner = if let Some(friend) = session.roster.friends.get(&owner_id) {
            Member::from_friend(friend, true)
        } else if owner_id == me_id {
            Member::from_record(&session.current_user, &owner_id, true)
        } else if let Some(profile) = d
            .profile
            .as_ref()
            .filter(|p| s(Some(*p), "id") == owner_id)
            .or(d.owner_user.as_ref())
        {
            Member::from_record(profile, &owner_id, true)
        } else {
            Member::from_record(&Value::Null, &owner_id, true)
        };
        rows.push(owner);
    }
    rows.extend(others);
    rows
}

/// `userStatusLabel`.
fn status_text(member: &Member, cx: &App) -> String {
    if !member.status_description.trim().is_empty() {
        return member.status_description.clone();
    }
    let key = match member.status.trim().to_lowercase().as_str() {
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "active" => "dialog.user.status.active",
        "offline" => "dialog.user.status.offline",
        _ => "dialog.user.status.online",
    };
    t(key, cx).to_string()
}

/// `FriendLocationTimer`: how long the user has been in the instance, else
/// their status.
fn duration(
    member: &Member,
    location: &str,
    times: &HashMap<String, LocationTime>,
    cx: &App,
) -> AnyElement {
    let since = times
        .get(&member.id)
        .filter(|entry| same_instance(&entry.location, location))
        .and_then(|entry| entry.since_ms)
        .filter(|since| *since > 0.);
    match since {
        Some(since) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as f64)
                .unwrap_or(since);
            let elapsed = (now - since).max(0.);
            let sub_minute = elapsed < 60_000.;
            let step = if sub_minute { 30_000. } else { 60_000. };
            div()
                .truncate()
                .child(time_to_text(
                    (elapsed / step).floor() * step,
                    sub_minute,
                    &TimeUnitLabels::default(),
                    " ",
                ))
                .into_any_element()
        }
        None => div()
            .truncate()
            .child(status_text(member, cx))
            .into_any_element(),
    }
}

/// The users in the same instance (`EntityList` `kind="user"` with
/// `showInstanceDuration`), `-mx-2 max-h-60 min-h-10 overflow-auto`.
pub(super) fn users_list(
    d: &UserDialog,
    location: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let rows = members(d, location, cx);
    if rows.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let (prefs, endpoint, times) = {
        let session = d.session.read(cx);
        (
            session.preferences.clone(),
            session.endpoint.clone(),
            session.roster.location_times.clone(),
        )
    };
    let creator_label: SharedString = t("dialog.user.info.instance_creator", cx);
    let cells: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let friend = d.session.read(cx).roster.friends.get(&member.id).cloned();
            let mut item = UserListItem::new(
                SharedString::from(format!("user-dialog-location-user-{index}")),
                if member.name.is_empty() {
                    "\u{2014}".to_string()
                } else {
                    member.name.clone()
                },
            )
            .user_id(member.id.clone())
            .name_color(trust_color(member.trust, &prefs));
            if !member.icon.is_empty() {
                item = item.image(image_url(&member.icon, 64, &endpoint));
            }
            if let Some(friend) = friend.as_ref().filter(|_| member.friend) {
                item = item.dot(status_dot(&friend.presence, &friend.status, &p));
            }
            if member.creator {
                item = item
                    .prefix(hint_tooltip(
                        SharedString::from(format!("user-dialog-location-creator-{index}")),
                        icon("crown", 14., p.get("muted-foreground")),
                        creator_label.clone(),
                    ))
                    .subline(div().truncate().child(creator_label.clone()));
            } else {
                item = item.subline(duration(member, location, &times, cx));
            }
            let (id, name) = (member.id.clone(), member.name.clone());
            item.on_open(move |_, window, cx| open_user((id.clone(), name.clone()), window, cx))
                .into_any_element()
        })
        .collect();
    let grid = super::worlds_tab::auto_grid(
        "user-dialog-location-users-grid",
        176.,
        4.,
        cells,
        window,
        cx,
    );
    Some(
        div()
            .id("user-dialog-location-users")
            .mx(px(-8.))
            .min_h(px(40.))
            .max_h(px(240.))
            .smooth_scroll_y(window, cx)
            .rounded(radius_md())
            .child(grid)
            .into_any_element(),
    )
}

impl UserDialog {
    /// `loadLocationOwner`: the owner of the presence instance, from the
    /// location, else the instance record. A user owner that the roster, the
    /// profile and the session do not know is fetched; a group needs
    /// nothing (its name is the instance's `groupName`).
    pub(super) fn load_owner(
        &mut self,
        key: String,
        place: &Place,
        instance: Option<&Value>,
        cx: &mut Context<Self>,
    ) {
        let owner_id = if place.user_id.is_empty() && place.group_id.is_empty() {
            resolve_owner_id(instance, "", "")
        } else {
            resolve_owner_id(None, &place.user_id, &place.group_id)
        };
        self.owner_id = owner_id.clone();
        self.owner_user = None;
        if owner_id.is_empty() || is_group_id(&owner_id) {
            return;
        }
        // The instance record's owner user, when it carries one.
        let seed = instance
            .and_then(|i| {
                ["ownerUser", "owner", "creatorUser", "user"]
                    .iter()
                    .filter_map(|k| i.get(*k))
                    .find(|v| v.is_object() && s(Some(*v), "id") == owner_id)
            })
            .cloned();
        let known = {
            let session = self.session.read(cx);
            session.roster.friends.contains_key(&owner_id)
                || owner_id == session.user_id.as_ref()
                || s(self.profile.as_ref(), "id") == owner_id
        };
        if known {
            return;
        }
        if seed.is_some() {
            self.owner_user = seed;
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let id = owner_id.clone();
            let profile = backend
                .call_async(move |h| async move {
                    h.get_user_via_cache(id, false, false, None)
                        .await
                        .ok()
                        .and_then(|r| serde_json::from_str::<Value>(&r.data).ok())
                })
                .await
                .flatten()
                .filter(Value::is_object);
            let _ = this.update(cx, |d, cx| {
                if d.location_key == key && d.owner_id == owner_id {
                    d.owner_user = profile;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_owner_comes_from_the_record_before_the_fallbacks() {
        let instance = json!({ "ownerId": "usr_a", "userId": "usr_b" });
        assert_eq!(resolve_owner_id(Some(&instance), "usr_c", "grp_d"), "usr_a");
        assert_eq!(resolve_owner_id(None, "usr_c", "grp_d"), "usr_c");
        assert_eq!(resolve_owner_id(None, "", "grp_d"), "grp_d");
        assert_eq!(resolve_owner_id(None, "", ""), "");
    }

    #[test]
    fn nested_owner_records_and_groups_are_read() {
        let nested = json!({ "ownerUser": { "id": "usr_n" }, "groupId": "grp_g" });
        assert_eq!(resolve_owner_id(Some(&nested), "", ""), "usr_n");
        let group = json!({ "group": { "id": "grp_x" } });
        assert_eq!(resolve_owner_id(Some(&group), "usr_c", ""), "grp_x");
        assert!(is_group_id("grp_x"));
        assert!(!is_group_id("usr_x"));
    }

    #[test]
    fn instances_match_by_world_and_instance() {
        // `instanceId` is the whole tag after the world, so a different
        // access suffix is a different instance (`isSameInstanceLocation`).
        assert!(!same_instance("wrld_a:1~hidden(usr_x)", "wrld_a:1"));
        assert!(same_instance(
            " wrld_a:1~hidden(usr_x)",
            "wrld_a:1~hidden(usr_x)"
        ));
        assert!(!same_instance("wrld_a:1", "wrld_a:2"));
        assert!(!same_instance("", "wrld_a:1"));
        assert!(same_instance("wrld_a:1", "wrld_a:1"));
    }

    #[test]
    fn members_sort_by_name_ignoring_case() {
        let make = |name: &str| Member {
            id: name.into(),
            name: name.into(),
            icon: String::new(),
            creator: false,
            friend: false,
            status: String::new(),
            status_description: String::new(),
            trust: Trust::Untrusted,
        };
        let mut rows = vec![make("beta"), make("Alpha"), make("charlie")];
        sort_members(&mut rows);
        let names: Vec<_> = rows.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "beta", "charlie"]);
    }
}
