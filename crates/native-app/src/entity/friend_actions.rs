//! Friend actions shared by the feed, the side panel and the user dialog:
//! where the current user can invite from (`useCurrentInviteContext`,
//! `shared/utils/invite.ts`), sending an invite there, requesting one
//! (`friendActionService.requestInviteFromFriend`), booping (through the
//! boop dialog's opener), and hiding users from the feed
//! (`add/removeFeedHiddenUserPreference`).

use std::collections::HashSet;

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_application::remote::RequestInviteRequest;
use vrcx_0_application::social::{NotificationActionStatus, NotificationInstanceInviteInput};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::actions::{self, toast};
use super::modal::{confirm, Confirm};
use crate::roster::{Kind, Place, Presence};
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

/// `checkCanInvite`: whether others can be invited into `location`.
pub fn can_invite(location: &str, user_id: &str, last_location: &str, instances: &[Value]) -> bool {
    if location.is_empty() {
        return false;
    }
    let l = Place::parse(location);
    if !l.is_real_instance || l.world_id.is_empty() || l.instance_id.is_empty() {
        return false;
    }
    if closed(location, instances) {
        return false;
    }
    if l.access_type == "public"
        || l.access_type == "group"
        || (!user_id.is_empty() && l.user_id == user_id)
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
    friends: &HashSet<String>,
    instances: &[Value],
) -> bool {
    if location.is_empty() {
        return false;
    }
    let l = Place::parse(location);
    if !l.is_real_instance || l.world_id.is_empty() || l.instance_id.is_empty() {
        return false;
    }
    if closed(location, instances) {
        return false;
    }
    if !user_id.is_empty() && l.user_id == user_id {
        return true;
    }
    if l.access_type == "invite" || l.access_type == "invite+" {
        return false;
    }
    if l.access_type == "friends" && (l.user_id.is_empty() || !friends.contains(&l.user_id)) {
        return false;
    }
    true
}

/// `resolveInviteLocation`: the game's instance while it runs (the
/// current user's location tag as a fallback), else the current user's
/// instance when they are online in a real one.
pub fn invite_location(session: &Session) -> String {
    let user = &session.current_user;
    let own_tag = user
        .get("$locationTag")
        .or_else(|| user.get("location"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if session.game_running {
        let current = session.current_location.trim();
        if !current.is_empty() && current != "traveling" {
            return current.to_string();
        }
        return own_tag;
    }
    let presence = user
        .get("$presence")
        .filter(|v| v.is_object())
        .map(Presence::from_view)
        .unwrap_or(Presence::OFFLINE);
    match (presence.kind, presence.location) {
        (Kind::Online, Some(place)) if place.is_real_instance => place.tag,
        _ => String::new(),
    }
}

/// `useCurrentInviteContext().canSendInvite`.
pub fn can_send_invite(session: &Session) -> bool {
    let location = invite_location(session);
    !location.is_empty()
        && can_invite(
            &location,
            &session.user_id,
            &location,
            &session.group_instances,
        )
}

/// The friend ids (`friendsById`), for [`can_invite_self`].
pub fn friend_ids(session: &Session) -> HashSet<String> {
    session.roster.friends.keys().cloned().collect()
}

fn error_text(error: impl ToString, fallback: &str, cx: &App) -> String {
    let message = error.to_string();
    if message.trim().is_empty() {
        t(fallback, cx).to_string()
    } else {
        message
    }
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
            let input = NotificationInstanceInviteInput {
                endpoint,
                receiver_user_id: user_id,
                instance_id: if place.tag.is_empty() {
                    location.clone()
                } else {
                    place.tag.clone()
                },
                world_id: place.world_id.clone(),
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
                        error_text(e, "view.feed.toast.failed_to_send_invite", cx),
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
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        h.vrchat_remote()
                            .request_invite(user_id, RequestInviteRequest { request_slot: None })
                            .await
                            .map_err(|e| e.to_string())
                    })
                    .await;
                cx.update(|cx| match result {
                    Some(Ok(_)) => toast(
                        ToastKind::Success,
                        t("common.friend_action.invite_request_sent", cx),
                        cx,
                    ),
                    Some(Err(e)) => toast(
                        ToastKind::Error,
                        error_text(e, "common.friend_action.failed_to_request_invite", cx),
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

        let bob: HashSet<String> = ["usr_bob".to_string()].into();
        assert!(can_invite_self(&public, me, &HashSet::new(), &[]));
        assert!(can_invite_self(&friends, me, &bob, &[]));
        assert!(!can_invite_self(&friends, me, &HashSet::new(), &[]));
        assert!(!can_invite_self(&invite, me, &bob, &[]));
        assert!(can_invite_self(&mine, me, &HashSet::new(), &[]));
    }
}
