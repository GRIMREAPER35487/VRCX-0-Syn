//! The presence panel's instance owner and the users in the same instance
//! (`userDialogLocationOwner.ts`, `userDialogLocationUsers.ts`,
//! `useUserDialogLocationPanel`): the owner is resolved from the location
//! (else the instance record), the list shows the owner first (as the
//! instance creator), then the signed-in user and the friends in that
//! instance, by name, with how long each has been there.

use std::collections::HashMap;
use std::rc::Rc;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{now_ms, time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::{s, UserDialog};
use crate::dialogs::group::cached;
use crate::dialogs::world::same_instance;
use crate::entity::actions::open_user;
use crate::entity::json::first_text;
use crate::entity::user::{image_url, person_icon, status_dot, trust_color, UserListItem};
use crate::roster::{trust_of, Friend, Kind, LocationTime, Place, Roster, Trust};

/// `hasGroupIdPrefix`.
pub(super) fn is_group_id(id: &str) -> bool {
    id.trim().starts_with("grp_")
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

/// One user in the list.
struct Member {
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
            icon: person_icon(record).to_string(),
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

/// The roster's part of the panel, kept until the roster or the shown
/// location changes: finding it walks every friend.
pub(super) struct Here {
    /// The friends whose location is the shown one (the action bar's count).
    pub friend_count: usize,
    /// The online friends in the instance, by name, less the owner and the
    /// signed-in user.
    members: Vec<Member>,
}

/// What [`Here`] was built from.
#[derive(PartialEq)]
pub(super) struct HereKey {
    roster_revision: u64,
    location: String,
    owner_id: String,
    me_id: String,
}

impl Here {
    fn new(roster: &Roster, key: &HereKey) -> Self {
        let mut members = Vec::new();
        let mut friend_count = 0;
        for friend in roster.friends.values() {
            let presence = &friend.presence;
            if presence
                .location
                .as_ref()
                .is_some_and(|l| l.tag == key.location)
            {
                friend_count += 1;
            }
            if friend.id != key.owner_id
                && friend.id != key.me_id
                && presence.kind == Kind::Online
                && same_instance(presence.location_tag_ref(true, false), &key.location)
            {
                members.push(Member::from_friend(friend, false));
            }
        }
        sort_members(&mut members);
        Self {
            friend_count,
            members,
        }
    }
}

/// The friends at `location`, from the last frame while nothing changed.
pub(super) fn here(d: &UserDialog, location: &str, cx: &App) -> Rc<Here> {
    let session = d.session.read(cx);
    let key = HereKey {
        roster_revision: session.roster_revision,
        location: location.to_string(),
        owner_id: d.owner_id.clone(),
        me_id: session.user_id.to_string(),
    };
    cached(&mut d.here.borrow_mut(), key, |key| {
        Here::new(&session.roster, key)
    })
}

/// The signed-in user, when the game (or their presence) is in `location`
/// and they are not its owner.
fn me_member(d: &UserDialog, location: &str, cx: &App) -> Option<Member> {
    let session = d.session.read(cx);
    let me_id: &str = &session.user_id;
    if me_id.is_empty() || me_id == d.owner_id {
        return None;
    }
    let user = Some(&session.current_user);
    let my_location = if session.current_location.trim().is_empty() {
        first_text([s(user, "$locationTag"), s(user, "location")])
    } else {
        session.current_location.clone()
    };
    same_instance(&my_location, location)
        .then(|| Member::from_record(&session.current_user, me_id, false))
}

/// The instance's owner, when it is a user.
fn owner_member(d: &UserDialog, cx: &App) -> Option<Member> {
    let owner_id = &d.owner_id;
    if owner_id.is_empty() || is_group_id(owner_id) {
        return None;
    }
    let session = d.session.read(cx);
    if let Some(friend) = session.roster.friends.get(owner_id) {
        return Some(Member::from_friend(friend, true));
    }
    let record = if owner_id.as_str() == &*session.user_id {
        Some(&session.current_user)
    } else {
        d.profile
            .as_ref()
            .filter(|p| s(Some(*p), "id") == owner_id)
            .or(d.owner_user.as_ref())
    };
    Some(Member::from_record(
        record.unwrap_or(&Value::Null),
        owner_id,
        true,
    ))
}

/// `buildUserDialogLocationUsers`: the owner first, then the signed-in user
/// and the friends by name (the user before a friend of the same name).
fn arrange<'a>(
    friends: &'a [Member],
    me: Option<&'a Member>,
    owner: Option<&'a Member>,
) -> Vec<&'a Member> {
    let mut rows: Vec<&Member> = friends.iter().collect();
    if let Some(me) = me {
        let name = me.name.to_lowercase();
        let at = rows.partition_point(|m| m.name.to_lowercase() < name);
        rows.insert(at, me);
    }
    if let Some(owner) = owner {
        rows.insert(0, owner);
    }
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
            let elapsed = (now_ms() as f64 - since).max(0.);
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
    here: &Here,
    location: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (me, owner) = (me_member(d, location, cx), owner_member(d, cx));
    let rows = arrange(&here.members, me.as_ref(), owner.as_ref());
    if rows.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let creator_label: SharedString = t("dialog.user.info.instance_creator", cx);
    let session = d.session.read(cx);
    let roster = &session.roster;
    let cells: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let mut item = UserListItem::new(
                SharedString::from(format!("user-dialog-location-user-{index}")),
                if member.name.is_empty() {
                    "\u{2014}".to_string()
                } else {
                    member.name.clone()
                },
            )
            .user_id(member.id.clone())
            .name_color(trust_color(member.trust, &session.preferences));
            if !member.icon.is_empty() {
                item = item.image(image_url(&member.icon, 64, &session.endpoint));
            }
            let friend = member
                .friend
                .then(|| roster.friends.get(&member.id))
                .flatten();
            if let Some(friend) = friend {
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
                item = item.subline(duration(member, location, &roster.location_times, cx));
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

    fn make(id: &str, name: &str) -> Member {
        Member {
            id: id.into(),
            name: name.into(),
            icon: String::new(),
            creator: false,
            friend: false,
            status: String::new(),
            status_description: String::new(),
            trust: Trust::Untrusted,
        }
    }

    #[test]
    fn members_sort_by_name_ignoring_case() {
        let mut rows = vec![make("1", "beta"), make("2", "Alpha"), make("3", "charlie")];
        sort_members(&mut rows);
        let names: Vec<_> = rows.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "beta", "charlie"]);
    }

    #[test]
    fn the_owner_leads_and_you_sort_among_the_friends() {
        let friends = [make("a", "Alpha"), make("b", "beta"), make("c", "charlie")];
        let (me, owner) = (make("me", "Beta"), make("own", "zulu"));
        let ids = |rows: Vec<&Member>| -> Vec<String> {
            rows.into_iter().map(|m| m.id.clone()).collect()
        };
        assert_eq!(
            ids(arrange(&friends, Some(&me), Some(&owner))),
            ["own", "a", "me", "b", "c"]
        );
        assert_eq!(ids(arrange(&friends, None, None)), ["a", "b", "c"]);
        assert_eq!(ids(arrange(&[], Some(&me), None)), ["me"]);
    }
}
