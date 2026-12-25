//! Friend actions shared by the feed, the side panel and the user dialog:
//! where the current user can invite from (`useCurrentInviteContext`,
//! `shared/utils/invite.ts`), sending an invite there, requesting one
//! (`friendActionService.requestInviteFromFriend`), booping (through the
//! boop dialog's opener), and hiding users from the feed
//! (`add/removeFeedHiddenUserPreference`).

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_application::remote::RequestInviteRequest;
use vrcx_0_application::social::{NotificationActionStatus, NotificationInstanceInviteInput};
use vrcx_0_core::location::LocationRef;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::actions::{self, toast};
use super::json::response_json;
use super::modal::{confirm, Confirm};
use super::recent_action::{self, Action as RecentAction};
use crate::roster::Place;
use crate::session::Session;

fn closed(location: &str, instances: &[Value]) -> bool {
    super::location::find_cached_instance(instances, location)
        .and_then(|i| {
            i.get("closedAt")
                .or_else(|| i.get("ref").and_then(|r| r.get("closedAt")))
        })
        .is_some_and(|v| match v {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::String(s) => !s.is_empty(),
            _ => true,
        })
}

/// The parsed `location` when it is a concrete instance that is not closed.
fn open_instance<'a>(location: &'a str, instances: &[Value]) -> Option<LocationRef<'a>> {
    if location.is_empty() {
        return None;
    }
    let l = LocationRef::parse(location);
    let concrete = l.is_real_instance && !l.world_id.is_empty() && !l.instance_id.is_empty();
    (concrete && !closed(location, instances)).then_some(l)
}

/// `checkCanInvite`: whether others can be invited into `location`.
pub fn can_invite(location: &str, user_id: &str, last_location: &str, instances: &[Value]) -> bool {
    let Some(l) = open_instance(location, instances) else {
        return false;
    };
    if l.access_type == "public"
        || l.access_type == "group"
        || (!user_id.is_empty() && l.user_id == Some(user_id))
    {
        return true;
    }
    if l.access_type == "invite" || l.access_type == "friends" {
        return false;
    }
    last_location == location
}

/// `checkCanInviteSelf`: whether the current user can self-invite into
/// `location`.
pub fn can_invite_self(
    location: &str,
    user_id: &str,
    is_friend: impl Fn(&str) -> bool,
    instances: &[Value],
) -> bool {
    let Some(l) = open_instance(location, instances) else {
        return false;
    };
    if !user_id.is_empty() && l.user_id == Some(user_id) {
        return true;
    }
    if l.access_type == "invite" || l.access_type == "invite+" {
        return false;
    }
    let owner = l.user_id.unwrap_or_default();
    l.access_type != "friends" || (!owner.is_empty() && is_friend(owner))
}

/// `resolveInviteLocation`: the game's instance while it runs (the
/// current user's location tag as a fallback), else the current user's
/// instance when they are online in a real one.
pub fn invite_location(session: &Session) -> String {
    invite_location_ref(session).to_string()
}

fn invite_location_ref(session: &Session) -> &str {
    if session.game_running {
        game_location(&session.current_location, &session.current_user)
    } else {
        presence_location(&session.current_user)
    }
}

/// The game's instance, else the current user's location tag.
fn game_location<'a>(current: &'a str, user: &'a Value) -> &'a str {
    let current = current.trim();
    if !current.is_empty() && current != "traveling" {
        return current;
    }
    user.get("$locationTag")
        .or_else(|| user.get("location"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

/// The real instance an online user's `$presence` names, else "". Read in
/// place: rows ask this while they draw.
fn presence_location(user: &Value) -> &str {
    user.get("$presence")
        .filter(|p| p.get("kind").and_then(Value::as_str) == Some("online"))
        .and_then(|p| p.get("place")?.get("location"))
        .filter(|l| l.get("isRealInstance").and_then(Value::as_bool) == Some(true))
        .and_then(|l| l.get("tag")?.as_str())
        .unwrap_or("")
}

/// `useCurrentInviteContext().canSendInvite`.
pub fn can_send_invite(session: &Session) -> bool {
    let location = invite_location_ref(session);
    !location.is_empty()
        && can_invite(
            location,
            &session.user_id,
            location,
            &session.group_instances,
        )
}

/// `useFeedFriendActions.sendFeedFriendInvite`: confirm, then invite
/// `user_id` to the current instance (`appNotificationInstanceInviteSend`
/// with `rsvp`).
pub fn send_invite(
    user_id: &str,
    name: &str,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) {
    let s = session.read(cx);
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() || user_id == s.user_id.as_ref() {
        return;
    }
    let location = invite_location(s);
    if location.is_empty() {
        let text = t(
            "view.feed.error.cannot_invite_no_current_vrchat_location_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    if !can_invite(&location, &s.user_id, &location, &s.group_instances) {
        let text = t(
            "view.feed.error.cannot_invite_from_the_current_instance_type",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let place = Place::parse(&location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        let text = t(
            "view.feed.error.cannot_invite_current_location_is_not_a_concrete_instance",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let endpoint = s.endpoint.clone();
    let session = session.clone();
    let options = Confirm {
        details: String::new(),
        title: t("view.feed.modal.send_invite", cx).to_string(),
        description: if name.is_empty() {
            "this user".into()
        } else {
            name.to_string()
        },
        confirm_text: t("view.feed.modal.invite", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let Some(backend) = session.read(cx).backend.clone() else {
                return;
            };
            // `recordRecentAction(friendId, 'Invite')`.
            let (recent_session, recent_user) = (session.clone(), user_id.clone());
            let input = NotificationInstanceInviteInput {
                endpoint,
                receiver_user_id: user_id,
                instance_id: if place.tag.is_empty() {
                    location.clone()
                } else {
                    place.tag.clone()
                },
                world_id: place.world_id,
                world_name: String::new(),
                message_slot: None,
                image_data: String::new(),
                rsvp: Some(true),
            };
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        h.social()
                            .send_instance_invite_notification(input)
                            .await
                            .map_err(|e| e.to_string())
                    })
                    .await;
                cx.update(|cx| match result {
                    // `outcome.status === 'remoteFailed'` throws.
                    Some(Ok(outcome))
                        if outcome.status != NotificationActionStatus::RemoteFailed =>
                    {
                        recent_action::record(
                            &recent_session,
                            &recent_user,
                            RecentAction::Invite,
                            cx,
                        );
                        toast(ToastKind::Success, t("message.invite.sent", cx), cx)
                    }
                    Some(Ok(outcome)) => {
                        let text = outcome
                            .remote_error
                            .unwrap_or_else(|| "VRChat notification request failed".into());
                        toast(ToastKind::Error, text, cx)
                    }
                    Some(Err(e)) => toast(
                        ToastKind::Error,
                        actions::error_text(&e, "view.feed.toast.failed_to_send_invite", cx),
                        cx,
                    ),
                    None => toast(
                        ToastKind::Error,
                        t("view.feed.toast.failed_to_send_invite", cx),
                        cx,
                    ),
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// `requestInviteFromFriend`: confirm, then `request_invite`.
pub fn request_invite(
    user_id: &str,
    label: &str,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) {
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() || user_id == session.read(cx).user_id.as_ref() {
        return;
    }
    let session = session.clone();
    let options = Confirm {
        details: String::new(),
        title: t("common.friend_action.request_invite_title", cx).to_string(),
        description: if label.is_empty() {
            user_id.clone()
        } else {
            label.to_string()
        },
        confirm_text: t("common.friend_action.request_invite_confirm", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let Some(backend) = session.read(cx).backend.clone() else {
                return;
            };
            // `recordRecentAction(friendId, 'Request Invite')`.
            let (recent_session, recent_user) = (session.clone(), user_id.clone());
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        let response = h
                            .vrchat_remote()
                            .request_invite(user_id, RequestInviteRequest { request_slot: None })
                            .await
                            .map_err(|e| e.to_string())?;
                        // A rejected request is still `Ok` here.
                        response_json(&response, "").map(|_| ())
                    })
                    .await;
                cx.update(|cx| match result {
                    Some(Ok(())) => {
                        recent_action::record(
                            &recent_session,
                            &recent_user,
                            RecentAction::RequestInvite,
                            cx,
                        );
                        toast(
                            ToastKind::Success,
                            t("common.friend_action.invite_request_sent", cx),
                            cx,
                        )
                    }
                    Some(Err(e)) => toast(
                        ToastKind::Error,
                        actions::error_text(
                            &e,
                            "common.friend_action.failed_to_request_invite",
                            cx,
                        ),
                        cx,
                    ),
                    None => toast(
                        ToastKind::Error,
                        t("common.friend_action.failed_to_request_invite", cx),
                        cx,
                    ),
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// `boopFriend`: the boop dialog (`boopPrompt`), through its opener.
pub fn boop(user_id: &str, label: &str, window: &mut Window, cx: &mut App) {
    if user_id.trim().is_empty() {
        return;
    }
    actions::boop((user_id.trim().to_string(), label.to_string()), window, cx);
}

/// `feedHiddenUsers`.
pub fn feed_hidden_users(session: &Session) -> Vec<String> {
    session
        .preferences
        .get("feedHiddenUsers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `add/removeFeedHiddenUserPreference`: saves `feedHiddenUsers` and
/// patches the preferences.
pub fn set_feed_hidden(user_id: &str, hidden: bool, session: &Entity<Session>, cx: &mut App) {
    let user_id = user_id.trim().to_string();
    if user_id.is_empty() {
        return;
    }
    let mut list = feed_hidden_users(session.read(cx));
    let had = list.contains(&user_id);
    if hidden == had {
        return;
    }
    if hidden {
        list.push(user_id);
    } else {
        list.retain(|u| *u != user_id);
    }
    let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    session.update(cx, |s, cx| {
        s.set_config(vec![("feedHiddenUsers", json)], cx);
        if let Some(o) = s.preferences.as_object_mut() {
            o.insert(
                "feedHiddenUsers".into(),
                Value::Array(list.into_iter().map(Value::String).collect()),
            );
        }
        cx.notify();
    });
}

/// `FriendActionItems`: View profile; open the friend's instance in game,
/// VR or desktop; self invite there; invite, request an invite, boop.
/// `location` is where the friend is (`friendLocation`).
pub fn friend_menu(
    user_id: &str,
    name: &str,
    location: &str,
    session: &Entity<Session>,
    cx: &App,
) -> Vec<vrcx_0_native_kit::overlay::MenuEntry> {
    use vrcx_0_native_kit::overlay::{MenuEntry, MenuItem};
    let s = session.read(cx);
    let place = Place::parse(location);
    // `canJoin` and `canUseFriendLocation`.
    let can_use = can_invite_self(
        location,
        &s.user_id,
        |id| s.roster.friends.contains_key(id),
        &s.group_instances,
    );
    let can_invite = can_send_invite(s);
    let is_me = user_id == s.user_id.as_ref();
    // `isActionRecent(friend.id, 'Invite' | 'Request Invite')`.
    let recent_invite = recent_action::is_recent(s, user_id, RecentAction::Invite, cx);
    let recent_request = recent_action::is_recent(s, user_id, RecentAction::RequestInvite, cx);
    let can_boop = s
        .current_user
        .get("isBoopingEnabled")
        .and_then(Value::as_bool)
        == Some(true);
    let short = place.short_name;
    let (user_id, name, location) = (user_id.to_string(), name.to_string(), location.to_string());

    let mut entries: Vec<MenuEntry> = Vec::new();
    {
        let (u, n) = (user_id.clone(), name.clone());
        entries.push(
            MenuItem::new(t("common.actions.view_profile", cx))
                .on_select(move |window, cx| actions::open_user((u.clone(), n.clone()), window, cx))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    // `LaunchModeContextMenuGroup`.
    {
        let (l, sh, sess) = (location.clone(), short.clone(), session.clone());
        entries.push(
            MenuItem::new(t("dialog.instance.action.open_in_game", cx))
                .icon("gamepad-2")
                .disabled(!can_use)
                .on_select(move |_, cx| actions::open_in_game(&l, &sh, &sess, cx))
                .into(),
        );
        for (desktop, key, glyph) in [
            (false, "dialog.launch.tile.vr", "rectangle-goggles"),
            (true, "dialog.launch.tile.desktop", "monitor"),
        ] {
            let (l, sh) = (location.clone(), short.clone());
            entries.push(
                MenuItem::new(t(key, cx))
                    .icon(glyph)
                    .disabled(!can_use)
                    .on_select(move |window, cx| {
                        actions::launch((l.clone(), sh.clone(), desktop), window, cx)
                    })
                    .into(),
            );
        }
    }
    entries.push(MenuEntry::Separator);
    {
        let (l, sh, sess) = (location, short, session.clone());
        entries.push(
            MenuItem::new(t("dialog.user.info.self_invite_tooltip", cx))
                .disabled(!can_use)
                .on_select(move |_, cx| actions::self_invite(&l, &sh, &sess, cx))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    {
        let (u, n, sess) = (user_id.clone(), name.clone(), session.clone());
        let mut invite = MenuItem::new(t("dialog.user.actions.invite", cx))
            .disabled(is_me || !can_invite)
            .on_select(move |window, cx| send_invite(&u, &n, &sess, window, cx));
        if recent_invite {
            invite = invite.trailing_icon("clock");
        }
        entries.push(invite.into());
        let (u, n, sess) = (user_id.clone(), name.clone(), session.clone());
        let mut request = MenuItem::new(t("dialog.user.actions.request_invite", cx))
            .disabled(is_me)
            .on_select(move |window, cx| request_invite(&u, &n, &sess, window, cx));
        if recent_request {
            request = request.trailing_icon("clock");
        }
        entries.push(request.into());
        let (u, n) = (user_id, name);
        entries.push(
            MenuItem::new(t("dialog.user.actions.send_boop", cx))
                .disabled(is_me || !can_boop)
                .on_select(move |window, cx| boop(&u, &n, window, cx))
                .into(),
        );
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

    #[test]
    fn invite_rules_follow_the_access_type() {
        let me = "usr_me";
        let public = format!("{W}:12345");
        let friends = format!("{W}:12345~friends(usr_bob)");
        let mine = format!("{W}:12345~private(usr_me)");
        let invite = format!("{W}:12345~private(usr_bob)");
        let hidden = format!("{W}:12345~hidden(usr_bob)");
        assert!(can_invite(&public, me, "", &[]));
        assert!(!can_invite(&friends, me, "", &[]));
        assert!(can_invite(&mine, me, "", &[]));
        assert!(!can_invite(&invite, me, &invite, &[]));
        assert!(!can_invite(&hidden, me, "", &[]));
        assert!(can_invite(&hidden, me, &hidden, &[]));
        assert!(!can_invite("offline", me, "", &[]));

        let bob = "usr_bob";
        assert!(can_invite_self(&public, me, |_| false, &[]));
        assert!(can_invite_self(&friends, me, |id| id == bob, &[]));
        assert!(!can_invite_self(&friends, me, |_| false, &[]));
        assert!(!can_invite_self(&invite, me, |id| id == bob, &[]));
        assert!(can_invite_self(&mine, me, |_| false, &[]));
    }

    #[test]
    fn the_invite_location_is_the_game_or_an_online_presence() {
        use serde_json::json;
        use vrcx_0_core::location::parse_location;

        let tag = format!("{W}:12345");
        let user = json!({ "$locationTag": " tagged ", "location": "other" });
        assert_eq!(game_location(" here ", &user), "here");
        assert_eq!(game_location("traveling", &user), "tagged");
        assert_eq!(game_location("", &json!({ "location": "other" })), "other");
        assert_eq!(game_location("", &Value::Null), "");

        let present = |kind: &str, tag: &str| {
            json!({ "$presence": { "kind": kind, "place": {
                "location": serde_json::to_value(parse_location(tag)).unwrap()
            } } })
        };
        assert_eq!(presence_location(&present("online", &tag)), tag);
        assert_eq!(presence_location(&present("pendingOffline", &tag)), "");
        assert_eq!(presence_location(&present("online", "private")), "");
        assert_eq!(presence_location(&json!({ "$presence": "online" })), "");
        assert_eq!(presence_location(&Value::Null), "");
    }
}
