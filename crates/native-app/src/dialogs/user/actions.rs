//! The user dialog's outward actions (`useUserDialogActions`,
//! `useUserInviteActions`, `useUserModerationActions`,
//! `useUserDialogMemoState`, `useUserDialogClipboardActions`): each behind
//! the confirm the web shows, then the same backend call, with
//! `actionStatus` set while it runs.

use std::future::Future;
use std::sync::Arc;

use gpui::{App, Context, Entity, Window};
use serde_json::{json, Value};
use vrcx_0_application::remote::RequestInviteRequest;
use vrcx_0_application::social::{
    NotificationActionStatus, NotificationHideExpireInput, NotificationInstanceInviteInput,
    NotificationTarget, SocialFriendMutationInput, SocialFriendMutationOutcome,
    SocialFriendMutationStatus, SocialFriendRequestAcceptInput, SocialFriendRequestCancelInput,
    SocialFriendRequestNotificationAcceptStatus,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::MenuEntry;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::{s, UserDialog};
use crate::entity::actions::{copy_text, error_text, toast};
use crate::entity::favorite_menu::{FavoriteKind, FavoriteMenu, FavoriteMenuStyle};
use crate::entity::friend_actions;
use crate::entity::json::{is_vrc_plus, response_json};
use crate::entity::modal::{confirm, Confirm};
use crate::entity::recent_action::{self, Action as RecentAction};
use crate::revisions::{self, Topic};
use crate::roster::Place;

type Host = Arc<DesktopRuntimeHostState>;
type Done<T> = Box<dyn FnOnce(Result<T, String>, &mut UserDialog, &mut Context<UserDialog>)>;

/// Sets `actionStatus` when idle; false when something is running.
fn begin(this: &Entity<UserDialog>, status: &str, cx: &mut App) -> bool {
    this.update(cx, |d, cx| {
        if d.busy() {
            return false;
        }
        d.action_status = status.to_string();
        cx.notify();
        true
    })
}

fn finish(d: &mut UserDialog, cx: &mut Context<UserDialog>) {
    d.action_status = "idle".into();
    cx.notify();
}

/// Runs `f` on the backend, then `after` (what the rest of the app is told,
/// also when the dialog was closed meanwhile) and `done` on the dialog (if
/// still open).
fn run<T, F, Fut>(
    this: &Entity<UserDialog>,
    f: F,
    after: impl FnOnce(&Result<T, String>, &mut App) + 'static,
    done: Done<T>,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    let backend = this.read(cx).session.read(cx).backend.clone();
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let result = match backend {
            Some(backend) => backend
                .call_async(f)
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        cx.update(|cx| {
            after(&result, cx);
            let _ = weak.update(cx, |d, cx| done(result, d, cx));
        });
    })
    .detach();
}

fn label(d: &UserDialog) -> String {
    match s(d.profile.as_ref(), "displayName") {
        "" => d.user_id.clone(),
        name => name.to_string(),
    }
}

/// `confirm(...)`, then `then` when accepted; resets `actionStatus` when
/// cancelled.
fn confirm_then(
    this: &Entity<UserDialog>,
    options: Confirm,
    then: impl FnOnce(&Entity<UserDialog>, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                then(&this, cx);
            } else {
                this.update(cx, finish);
            }
        },
        window,
        cx,
    );
}

/// `copyUserText`: `dialog.user.dynamic.value_copied`.
pub(super) fn copy_user_text(text: &str, label_key: &str, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    let value = t(label_key, cx).to_string();
    let message = t_with("dialog.user.dynamic.value_copied", &[("value", value)], cx);
    copy_text(text, message, cx);
}

/// `openDiscordProfile`.
pub(super) fn open_discord(this: &Entity<UserDialog>, discord_id: String, cx: &mut App) {
    run(
        this,
        move |_| async move {
            vrcx_0_host_desktop::shell_actions::open_discord_profile(&discord_id)
                .map_err(|e| e.to_string())
        },
        |result, cx| {
            if let Err(e) = result {
                toast(ToastKind::Error, e.clone(), cx);
            }
        },
        Box::new(|_, _, _| {}),
        cx,
    );
}

/// `unfriendUser`.
pub(super) fn unfriend(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if !d.is_friend(cx) || d.is_current_user(cx) {
        return;
    }
    let name = d
        .friend(cx)
        .map(|f| f.display_name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| label(d));
    let user_id = d.user_id.clone();
    if !begin(this, "unfriend", cx) {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t("dialog.user.modal.unfriend_user", cx).to_string(),
        description: t_with(
            "dialog.user.consequence.unfriend",
            &[("name", name.clone())],
            cx,
        )
        .to_string(),
        confirm_text: t("dialog.user.actions.unfriend", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    confirm_then(
        this,
        options,
        move |this, cx| {
            let input = SocialFriendMutationInput {
                target_user_id: user_id,
                target_display_name: name.clone(),
            };
            run::<SocialFriendMutationOutcome, _, _>(
                this,
                move |h| async move { h.social().unfriend(input).await.map_err(|e| e.to_string()) },
                move |result, cx| match result {
                    Ok(outcome) => {
                        revisions::bump(Topic::FriendLog, cx);
                        if outcome.status == SocialFriendMutationStatus::RemoteOkLocalFailed {
                            let text = t(
                                "dialog.user.toast.applied_on_vrchat_but_local_update_failed",
                                cx,
                            );
                            toast(ToastKind::Warning, text, cx);
                        } else {
                            let text = t_with(
                                "dialog.user.dynamic.unfriended_value",
                                &[("value", name)],
                                cx,
                            );
                            toast(ToastKind::Success, text, cx);
                        }
                    }
                    Err(e) => {
                        let text = error_text(e, "dialog.user.toast.failed_to_unfriend_user", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                },
                Box::new(|result, d, cx| {
                    if result.is_ok() {
                        if let Some(p) = d.profile.as_mut().and_then(Value::as_object_mut) {
                            p.insert("isFriend".into(), json!(false));
                            p.insert("friendRequestStatus".into(), json!(""));
                        }
                        d.sync_friend_menu(cx);
                    }
                    finish(d, cx);
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `findIncomingFriendRequestNotification`'s row as a target.
fn incoming_request(
    h: &DesktopRuntimeHostState,
    owner: &str,
    sender: &str,
) -> Option<NotificationTarget> {
    let query = serde_json::from_value(json!({
        "userId": owner,
        "filters": ["friendRequest"],
        "limit": 50000,
        "perTableLimit": 50000,
    }))
    .ok()?;
    let rows = h.local_data().notification_list_query(query).ok()?;
    rows.into_iter()
        .filter_map(|row| serde_json::to_value(row).ok())
        .find(|row| {
            s(Some(row), "type") == "friendRequest"
                && !row.get("expired").and_then(Value::as_bool).unwrap_or(false)
                && s(Some(row), "senderUserId") == sender
        })
        .map(|row| NotificationTarget {
            id: s(Some(&row), "id").to_string(),
            version: row.get("version").and_then(Value::as_i64).unwrap_or(0),
            notification_type: "friendRequest".into(),
            sender_user_id: sender.to_string(),
        })
}

/// What a friend request action did.
enum RequestResult {
    /// The incoming request is gone (`friend_request_is_no_longer_active`).
    Inactive,
    Done(bool),
}

fn patch_request(d: &mut UserDialog, is_friend: Option<bool>, outgoing: bool) {
    if let Some(p) = d.profile.as_mut().and_then(Value::as_object_mut) {
        if let Some(is_friend) = is_friend {
            p.insert("isFriend".into(), json!(is_friend));
        }
        p.insert(
            "friendRequestStatus".into(),
            json!(if outgoing { "outgoing" } else { "" }),
        );
        p.insert("incomingRequest".into(), json!(false));
        p.insert("outgoingRequest".into(), json!(outgoing));
    }
}

/// `updateFriendRequest(action)`: send, accept, decline or cancel.
pub(super) fn friend_request(
    this: &Entity<UserDialog>,
    action: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    let d = this.read(cx);
    if d.is_current_user(cx) || d.is_friend(cx) {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let owner = d.session.read(cx).user_id.to_string();
    let endpoint = d.session.read(cx).endpoint.clone();
    let display_name = s(d.profile.as_ref(), "displayName").to_string();
    let label_key = match action {
        "accept" => "dialog.user.actions.accept_friend_request",
        "decline" => "dialog.user.actions.decline_friend_request",
        "cancel" => "dialog.user.actions.cancel_friend_request",
        _ => "dialog.user.actions.send_friend_request",
    };
    let confirm_key = match action {
        "accept" => "common.actions.accept",
        "decline" => "common.actions.decline",
        _ => label_key,
    };
    if !begin(this, &format!("friend-request:{action}"), cx) {
        return;
    }
    let action_label = t(label_key, cx).to_string();
    let options = Confirm {
        details: String::new(),
        title: t_with(
            "dialog.user.dynamic.value",
            &[("value", action_label.clone())],
            cx,
        )
        .to_string(),
        description: name,
        confirm_text: t(confirm_key, cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: action == "decline" || action == "cancel",
    };
    confirm_then(
        this,
        options,
        move |this, cx| {
            let (session, user) = {
                let d = this.read(cx);
                (d.session.clone(), d.user_id.clone())
            };
            run(
                this,
                move |h| async move {
                    match action {
                        "accept" => {
                            let Some(target) = incoming_request(&h, &owner, &user_id) else {
                                return Ok(RequestResult::Inactive);
                            };
                            let output = h
                                .social()
                                .accept_friend_request_notification(
                                    SocialFriendRequestAcceptInput {
                                        notification_id: target.id,
                                        target_user_id: user_id,
                                        target_display_name: display_name,
                                    },
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                            if output.status
                                == SocialFriendRequestNotificationAcceptStatus::NotFound
                            {
                                return Ok(RequestResult::Inactive);
                            }
                            let local_failed = output.outcome.is_some_and(|o| {
                                o.status == SocialFriendMutationStatus::RemoteOkLocalFailed
                            });
                            Ok(RequestResult::Done(local_failed))
                        }
                        "send" => {
                            let outcome = h
                                .social()
                                .send_friend_request(SocialFriendMutationInput {
                                    target_user_id: user_id,
                                    target_display_name: display_name,
                                })
                                .await
                                .map_err(|e| e.to_string())?;
                            Ok(RequestResult::Done(
                                outcome.status == SocialFriendMutationStatus::RemoteOkLocalFailed,
                            ))
                        }
                        _ => {
                            let incoming = if action == "decline" {
                                let found = incoming_request(&h, &owner, &user_id);
                                if found.is_none() {
                                    return Ok(RequestResult::Inactive);
                                }
                                found
                            } else {
                                None
                            };
                            if let Some(target) = incoming {
                                let target_id = target.id.clone();
                                let owner_id = owner.clone();
                                let outcome = h
                                    .social()
                                    .hide_and_expire_notification(NotificationHideExpireInput {
                                        owner_user_id: vrcx_0_core::OwnerId::new(owner),
                                        endpoint,
                                        target,
                                    })
                                    .await
                                    .map_err(|e| e.to_string())?;
                                // The 404 path: the request is gone on
                                // VRChat, so `expireNotificationLocally`.
                                if outcome.status == NotificationActionStatus::AlreadyResolved {
                                    let _ = h.local_data().notification_expire(owner_id, target_id);
                                    return Ok(RequestResult::Inactive);
                                }
                                if outcome.status != NotificationActionStatus::Applied {
                                    return Err(outcome
                                        .remote_error
                                        .or(outcome.local_error)
                                        .unwrap_or_else(|| {
                                            "VRChat notification request failed".into()
                                        }));
                                }
                                return Ok(RequestResult::Done(false));
                            }
                            let outcome = h
                                .social()
                                .cancel_friend_request(SocialFriendRequestCancelInput {
                                    target_user_id: user_id,
                                    target_display_name: display_name,
                                    notification_id: String::new(),
                                })
                                .await
                                .map_err(|e| e.to_string())?;
                            Ok(RequestResult::Done(
                                outcome.status == SocialFriendMutationStatus::RemoteOkLocalFailed,
                            ))
                        }
                    }
                },
                move |result, cx| match result {
                    Ok(RequestResult::Inactive) => {
                        crate::notifications::notify_changed(&session, cx);
                        let text = t("dialog.user.empty.friend_request_is_no_longer_active", cx);
                        toast(ToastKind::Info, text, cx);
                    }
                    Ok(RequestResult::Done(local_failed)) => {
                        revisions::bump(Topic::FriendLog, cx);
                        if action == "accept" || action == "decline" {
                            crate::notifications::notify_changed(&session, cx);
                        }
                        if action == "send" {
                            recent_action::record(
                                &session,
                                &user,
                                RecentAction::SendFriendRequest,
                                cx,
                            );
                        }
                        let key = if *local_failed {
                            "dialog.user.toast.applied_on_vrchat_but_local_update_failed"
                        } else {
                            match action {
                                "accept" => "dialog.user.toast.friend_request_accepted",
                                "send" => "dialog.user.toast.friend_request_sent",
                                "decline" => "dialog.user.toast.friend_request_declined",
                                _ => "dialog.user.toast.friend_request_cancelled",
                            }
                        };
                        let kind = if *local_failed {
                            ToastKind::Warning
                        } else {
                            ToastKind::Success
                        };
                        toast(kind, t(key, cx), cx);
                    }
                    Err(e) => {
                        let fallback = t_with(
                            "dialog.user.toast.value_failed",
                            &[("value", action_label)],
                            cx,
                        );
                        let text = if e.trim().is_empty() {
                            fallback.to_string()
                        } else {
                            e.clone()
                        };
                        toast(ToastKind::Error, text, cx);
                    }
                },
                Box::new(move |result, d, cx| {
                    if let Ok(outcome) = result {
                        match outcome {
                            RequestResult::Inactive => patch_request(d, None, false),
                            RequestResult::Done(_) => match action {
                                "accept" => patch_request(d, Some(true), false),
                                "send" => patch_request(d, Some(false), true),
                                _ => patch_request(d, None, false),
                            },
                        }
                        d.sync_friend_menu(cx);
                    }
                    finish(d, cx);
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `setUserModeration(type, enabled)`: block or mute.
pub(super) fn moderation(
    this: &Entity<UserDialog>,
    kind: &'static str,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    set_moderation(this, kind, enabled, false, window, cx)
}

/// `setExtendedUserModeration(type, enabled)`: `interactOff`, `muteChat`.
pub(super) fn extended_moderation(
    this: &Entity<UserDialog>,
    kind: &'static str,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    set_moderation(this, kind, enabled, true, window, cx)
}

fn set_moderation(
    this: &Entity<UserDialog>,
    kind: &'static str,
    enabled: bool,
    extended: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let d = this.read(cx);
    if d.is_current_user(cx)
        || (!extended && enabled && super::b(d.profile.as_ref(), "$isModerator"))
    {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let label_key = match (kind, enabled) {
        ("block", true) => "dialog.user.actions.moderation_block",
        ("block", false) => "dialog.user.actions.moderation_unblock",
        ("mute", true) => "dialog.user.actions.moderation_mute",
        ("mute", false) => "dialog.user.actions.moderation_unmute",
        ("interactOff", true) => "dialog.user.actions.moderation_disable_avatar_interaction",
        ("interactOff", false) => "dialog.user.actions.moderation_enable_avatar_interaction",
        ("muteChat", true) => "dialog.user.actions.moderation_disable_chatbox",
        _ => "dialog.user.actions.moderation_enable_chatbox",
    };
    if !begin(
        this,
        &format!("{kind}:{}", if enabled { "enable" } else { "disable" }),
        cx,
    ) {
        return;
    }
    let action_label = t(label_key, cx).to_string();
    let title_key = if extended {
        "dialog.user.dynamic.value"
    } else {
        "dialog.user.dynamic.value_user"
    };
    let consequence = format!(
        "dialog.user.consequence.{kind}_{}",
        if enabled { "on" } else { "off" }
    );
    let options = Confirm {
        details: String::new(),
        title: t_with(title_key, &[("value", action_label.clone())], cx).to_string(),
        description: t_with(&consequence, &[("name", name.clone())], cx).to_string(),
        confirm_text: action_label.clone(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: enabled,
    };
    confirm_then(
        this,
        options,
        move |this, cx| {
            let input = json!({
                "targetUserId": user_id,
                "targetDisplayName": name,
                "type": kind,
                "enabled": enabled,
            });
            run::<Option<(bool, bool)>, _, _>(
                this,
                move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let out = h
                        .social()
                        .moderation_update(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(out.local.map(|l| (l.block, l.mute)))
                },
                move |result, cx| match result {
                    Ok(_) => {
                        revisions::bump(Topic::Moderation, cx);
                        let text = t_with(
                            "dialog.user.dynamic.value_request_sent",
                            &[("value", action_label)],
                            cx,
                        );
                        toast(ToastKind::Success, text, cx);
                    }
                    Err(e) => {
                        let key = if extended {
                            "dialog.user.toast.failed_to_value"
                        } else {
                            "dialog.user.toast.failed_to_value_user"
                        };
                        let fallback = t_with(key, &[("value", action_label.to_lowercase())], cx);
                        let text = if e.trim().is_empty() {
                            fallback.to_string()
                        } else {
                            e.clone()
                        };
                        toast(ToastKind::Error, text, cx);
                    }
                },
                Box::new(move |result, d, cx| {
                    if let Ok(local) = result {
                        // Shown here; the bump is not read back.
                        d.moderation_seen.mark();
                        match kind {
                            "block" | "mute" => {
                                let (block, mute) = local.unwrap_or(if kind == "block" {
                                    (enabled, d.moderation.mute)
                                } else {
                                    (d.moderation.block, enabled)
                                });
                                d.moderation.block = block;
                                d.moderation.mute = mute;
                            }
                            "interactOff" => d.moderation.interact_off = enabled,
                            _ => d.moderation.mute_chat = enabled,
                        }
                    }
                    finish(d, cx);
                }),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `setAvatarOverrideModeration(type)`: hide, show, or reset (no confirm,
/// as on the web).
pub(super) fn avatar_override(this: &Entity<UserDialog>, hide: bool, cx: &mut App) {
    let d = this.read(cx);
    let owner = d.session.read(cx).user_id.to_string();
    if owner.is_empty() || d.is_current_user(cx) {
        return;
    }
    let user_id = d.user_id.clone();
    let next: i32 = match (hide, d.moderation.hide_avatar, d.moderation.show_avatar) {
        (true, true, _) | (false, _, true) => 0,
        (true, false, _) => 4,
        (false, _, false) => 5,
    };
    let label_key = match (hide, next) {
        (true, 0) => "dialog.user.actions.reset_hidden_avatar",
        (true, _) => "dialog.user.actions.moderation_hide_avatar",
        (false, 0) => "dialog.user.actions.reset_shown_avatar",
        (false, _) => "dialog.user.actions.moderation_show_avatar",
    };
    if !begin(this, &format!("avatar-override:{next}"), cx) {
        return;
    }
    let action_label = t(label_key, cx).to_string();
    run(
        this,
        move |_| async move {
            vrcx_0_host_desktop::local_player_moderations::set_vrchat_user_moderation(
                &owner, &user_id, next,
            )
            .map_err(|_| String::new())
        },
        move |result, cx| {
            if let Ok(true) = result {
                revisions::bump(Topic::Moderation, cx);
                let text = t_with(
                    "dialog.user.dynamic.value_updated",
                    &[("value", action_label)],
                    cx,
                );
                toast(ToastKind::Success, text, cx);
            } else {
                let text = t("dialog.user.toast.failed_to_update_avatar_moderation", cx);
                toast(ToastKind::Error, text, cx);
            }
        },
        Box::new(move |result, d, cx| {
            if let Ok(true) = result {
                d.moderation_seen.mark();
                d.moderation.hide_avatar = next == 4;
                d.moderation.show_avatar = next == 5;
            }
            finish(d, cx);
        }),
        cx,
    );
}

/// Sends the instance invite; a remote failure is an error.
async fn send_invite_notification(
    h: &DesktopRuntimeHostState,
    input: NotificationInstanceInviteInput,
) -> Result<(), String> {
    let outcome = h
        .social()
        .send_instance_invite_notification(input)
        .await
        .map_err(|e| e.to_string())?;
    if outcome.status == NotificationActionStatus::RemoteFailed {
        return Err(outcome
            .remote_error
            .unwrap_or_else(|| "VRChat notification request failed".into()));
    }
    Ok(())
}

/// `sendUserInvite()`: confirm, then invite to the current instance.
pub(super) fn invite(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.is_current_user(cx) || !d.is_friend(cx) || d.busy() {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let s_ = d.session.read(cx);
    let location = friend_actions::invite_location(s_);
    let (owner, endpoint) = (s_.user_id.to_string(), s_.endpoint.clone());
    if location.is_empty()
        || !friend_actions::can_invite(&location, &owner, &location, &s_.group_instances)
    {
        let text = t(
            "dialog.user.error.cannot_invite_from_the_current_instance_type",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let place = Place::parse(&location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        let text = t(
            "dialog.user.error.cannot_invite_current_location_is_not_a_concrete_instance",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let options = Confirm {
        details: String::new(),
        title: t("dialog.user.modal.send_invite", cx).to_string(),
        description: name,
        confirm_text: t("dialog.user.actions.invite", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "invite", cx) {
                return;
            }
            let input = NotificationInstanceInviteInput {
                endpoint,
                receiver_user_id: user_id,
                instance_id: if place.tag.is_empty() {
                    location
                } else {
                    place.tag.clone()
                },
                world_id: place.world_id.clone(),
                world_name: String::new(),
                message_slot: None,
                image_data: String::new(),
                rsvp: Some(true),
            };
            let (session, user) = {
                let d = this.read(cx);
                (d.session.clone(), d.user_id.clone())
            };
            run(
                &this,
                move |h| async move { send_invite_notification(&h, input).await },
                move |result, cx| match result {
                    Ok(()) => {
                        recent_action::record(&session, &user, RecentAction::Invite, cx);
                        toast(ToastKind::Success, t("message.invite.sent", cx), cx)
                    }
                    Err(e) => {
                        let text = error_text(e, "dialog.user.toast.failed_to_send_invite", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                },
                Box::new(|_, d, cx| finish(d, cx)),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `sendUserInviteRequest()`: confirm, then `request_invite`.
pub(super) fn request_invite(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.is_current_user(cx) || !d.is_friend(cx) || d.busy() {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let options = Confirm {
        details: String::new(),
        title: t("dialog.user.modal.request_invite", cx).to_string(),
        description: name,
        confirm_text: t("dialog.user.actions.request_invite", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: false,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "invite-request", cx) {
                return;
            }
            let (session, user) = {
                let d = this.read(cx);
                (d.session.clone(), d.user_id.clone())
            };
            run(
                &this,
                move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .request_invite(user_id, RequestInviteRequest { request_slot: None })
                        .await
                        .map_err(|e| e.to_string())?;
                    // A rejected request is still `Ok` here.
                    response_json(&response, "").map(|_| ())
                },
                move |result, cx| match result {
                    Ok(()) => {
                        recent_action::record(&session, &user, RecentAction::RequestInvite, cx);
                        toast(
                            ToastKind::Success,
                            t("common.friend_action.invite_request_sent", cx),
                            cx,
                        )
                    }
                    Err(e) => {
                        let text =
                            error_text(e, "common.friend_action.failed_to_request_invite", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                },
                Box::new(|_, d, cx| finish(d, cx)),
                cx,
            );
        },
        window,
        cx,
    );
}

/// `sendUserBoop`: the boop dialog, through its opener.
pub(super) fn boop(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.is_current_user(cx) || !d.is_friend(cx) || d.busy() {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    friend_actions::boop(&user_id, &name, window, cx);
}

/// `editMemo`: the note and memo dialog ([`super::note_memo`]); what it saves
/// lands in the profile (`setBaseProfile`) and the memo, when the dialog
/// still shows that user.
pub(super) fn edit_memo(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let user_id = s(d.profile.as_ref(), "id").to_string();
    if user_id.is_empty() {
        return;
    }
    let note = super::note_memo::clamp_note(
        d.profile
            .as_ref()
            .and_then(|p| p.get("note"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let (label, memo) = (label(d), d.memo.clone());
    let weak = this.downgrade();
    super::note_memo::open(
        user_id,
        label,
        note,
        memo,
        std::rc::Rc::new(move |saved_user, note, memo, cx| {
            let saved_user = saved_user.to_string();
            let _ = weak.update(cx, |d, cx| {
                if d.user_id != saved_user {
                    return;
                }
                // Shown here already; a reload would only race it.
                d.notes_seen.mark();
                if let Some(memo) = memo {
                    d.memo = memo;
                }
                if let (Some(note), Some(profile)) = (note, d.profile.as_mut()) {
                    if let Some(map) = profile.as_object_mut() {
                        map.insert("note".into(), Value::String(note));
                    }
                }
                cx.notify();
            });
        }),
        window,
        cx,
    );
}

/// `<FavoriteActionSub kind="friend" entityId={profile.id} entity={profile}
/// localOnly={!isFriend} />` (`UserDialogHeaderActions`): the dialog's menu,
/// created once with the dialog.
pub(super) fn new_favorite_menu(cx: &mut App) -> Entity<FavoriteMenu> {
    FavoriteMenu::new(
        "user-dialog-favorite",
        FavoriteMenuStyle::Button,
        FavoriteKind::Friend,
        "",
        true,
        cx,
    )
}

/// Points the menu at the open profile; call when the profile loads or the
/// friendship changes.
pub(super) fn sync_favorite_menu(
    menu: &Entity<FavoriteMenu>,
    user_id: &str,
    profile: Option<&Value>,
    is_friend: bool,
    cx: &mut App,
) {
    FavoriteMenu::set_target(menu, user_id, profile.cloned(), cx);
    FavoriteMenu::set_local_only(menu, !is_friend, cx);
}

/// The "Favorite" submenu row (`FavoriteActionSub`).
pub(super) fn favorite_entry(menu: &Entity<FavoriteMenu>, cx: &App) -> Option<MenuEntry> {
    FavoriteMenu::sub_entry(menu, cx)
}

/// `showAvatarAuthor`: the profile of the avatar the user wears, then the
/// author's user dialog.
pub(super) fn show_avatar_author(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let avatar_id = s(d.profile.as_ref(), "currentAvatar").to_string();
    if avatar_id.is_empty() {
        return;
    }
    let session = d.session.clone();
    let Some(request) = crate::dialogs::avatar::AvatarDialog::fetch(&session, avatar_id, false, cx)
    else {
        let text = t("dialog.user.toast.failed_to_load_avatar_author", cx);
        return toast(ToastKind::Error, text, cx);
    };
    window
        .spawn(cx, async move |cx| {
            let result = request.await;
            let _ = cx.update(|window, cx| match result {
                Ok(avatar) => {
                    let author = s(Some(&avatar), "authorId").to_string();
                    if author.is_empty() {
                        let text = t("dialog.user.error.avatar_author_unavailable", cx);
                        return toast(ToastKind::Error, text, cx);
                    }
                    let name = s(Some(&avatar), "authorName").to_string();
                    crate::entity::actions::open_user((author, name), window, cx);
                }
                Err(e) => {
                    let text = error_text(&e, "dialog.user.toast.failed_to_load_avatar_author", cx);
                    toast(ToastKind::Error, text, cx);
                }
            });
        })
        .detach();
}

/// `onInviteToGroup`: opens the group invite dialog; nothing is sent until
/// its Invite button.
pub(super) fn group_invite(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let (id, name) = (d.user_id.clone(), label(d));
    super::group_invite::open(id, name, window, cx);
}

/// `openGroupModerationForUser`: another user, nothing running.
pub(super) fn group_moderation(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.user_id.is_empty() || d.is_current_user(cx) || d.busy() {
        return;
    }
    let endpoint = d.session.read(cx).endpoint.clone();
    let icon = s(d.profile.as_ref(), "iconUrl");
    let image = if icon.is_empty() {
        String::new()
    } else {
        crate::entity::user::image_url(icon, 512, &endpoint)
    };
    let (id, name) = (d.user_id.clone(), label(d));
    super::group_moderation::open(id, name, image, window, cx);
}

/// `onReportUser`: opens the report dialog; nothing is sent until Report.
pub(super) fn report_user(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let (id, name) = (d.user_id.clone(), label(d));
    super::report::open(id, name, window, cx);
}

/// `toggleSelfAvatarCopying` / `toggleSelfBooping` /
/// `toggleSelfSharedConnections` / `toggleSelfAgeVerification` /
/// `toggleSelfDiscordConnections`:
/// `saveCurrentUserPatch` behind the "self-profile" action status. The
/// header only calls this from the toggle's click.
pub(super) fn save_self_setting(
    this: &Entity<UserDialog>,
    patch: Value,
    success_key: &'static str,
    error_key: &'static str,
    cx: &mut App,
) {
    if !begin(this, "self-profile", cx) {
        return;
    }
    let session = this.read(cx).session.clone();
    let keys: Vec<String> = patch
        .as_object()
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    let task = super::super::social_status::save_user(&session, patch, success_key, error_key, cx);
    let weak = this.downgrade();
    cx.spawn(async move |cx| {
        let saved = task.await;
        let _ = weak.update(cx, |d, cx| {
            // `applyCurrentUserSnapshot`: the shown profile takes the saved
            // values.
            if saved && d.is_current_user(cx) {
                let current = &d.session.read(cx).current_user;
                if let Some(profile) = d.profile.as_mut().and_then(Value::as_object_mut) {
                    for key in &keys {
                        if let Some(value) = current.get(key) {
                            profile.insert(key.clone(), value.clone());
                        }
                    }
                }
            }
            finish(d, cx);
        });
    })
    .detach();
}

/// `InviteContext`, as `buildInviteContext({ requireCurrentUser: true })`
/// resolves it: the location to invite to.
struct InviteContext {
    endpoint: String,
    place: Place,
    invite_location: String,
}

/// `sendUserInvite({ withMessage: true })`: the message picker; the invite
/// is only sent when a template is used.
pub(super) fn invite_with_message(this: &Entity<UserDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    if d.is_current_user(cx) || !d.is_friend(cx) || d.busy() {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let session = d.session.clone();
    let s_ = session.read(cx);
    if s_.user_id.is_empty() {
        let text = t(
            "dialog.user.error.cannot_load_message_templates_no_current_user_session_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let location = friend_actions::invite_location(s_);
    if location.is_empty() {
        let text = t(
            "dialog.user.error.cannot_invite_no_current_vrchat_location_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    if !friend_actions::can_invite(&location, &s_.user_id, &location, &s_.group_instances) {
        let text = t(
            "dialog.user.error.cannot_invite_from_the_current_instance_type",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let place = Place::parse(&location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        let text = t(
            "dialog.user.error.cannot_invite_current_location_is_not_a_concrete_instance",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let context = std::rc::Rc::new(InviteContext {
        endpoint: s_.endpoint.clone(),
        invite_location: if place.tag.is_empty() {
            location
        } else {
            place.tag.clone()
        },
        place,
    });
    let allow_image = is_vrc_plus(&s_.current_user);
    let this = this.clone();
    let on_use: crate::dialogs::invite_messages::pick::OnUse = std::rc::Rc::new(move |used, cx| {
        if !begin(&this, "invite", cx) {
            return cx.spawn(async move |_| Ok::<bool, String>(false));
        }
        let backend = this.read(cx).session.read(cx).backend.clone();
        let recent_session = this.read(cx).session.clone();
        let recent_user = user_id.clone();
        let weak = this.downgrade();
        let input = NotificationInstanceInviteInput {
            endpoint: context.endpoint.clone(),
            receiver_user_id: user_id.clone(),
            instance_id: context.invite_location.clone(),
            world_id: context.place.world_id.clone(),
            world_name: String::new(),
            message_slot: Some(used.row.slot as i32),
            image_data: used.image_data.trim().to_string(),
            rsvp: Some(true),
        };
        cx.spawn(async move |cx| {
            let result: Result<(), String> = match backend {
                Some(backend) => backend
                    .call_async(move |h| async move { send_invite_notification(&h, input).await })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into())),
                None => Err("not signed in".into()),
            };
            let sent = result.is_ok();
            cx.update(|cx| {
                match result {
                    Ok(()) => {
                        recent_action::record(
                            &recent_session,
                            &recent_user,
                            RecentAction::InviteMessage,
                            cx,
                        );
                        toast(
                            ToastKind::Success,
                            t("dialog.user.toast.invite_message_sent", cx),
                            cx,
                        )
                    }
                    Err(e) => {
                        let text = error_text(&e, "dialog.user.toast.failed_to_send_invite", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                }
                if let Some(this) = weak.upgrade() {
                    this.update(cx, finish);
                }
            });
            Ok::<bool, String>(sent)
        })
    });
    open_message_picker(
        &session,
        vrcx_0_contracts::vrchat_requests::InviteMessageType::Message,
        name,
        allow_image,
        on_use,
        window,
        cx,
    );
}

/// `sendUserInviteRequest({ withMessage: true })`.
pub(super) fn request_invite_with_message(
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) {
    let d = this.read(cx);
    if d.is_current_user(cx) || !d.is_friend(cx) || d.busy() {
        return;
    }
    let (user_id, name) = (d.user_id.clone(), label(d));
    let session = d.session.clone();
    let s_ = session.read(cx);
    if s_.user_id.is_empty() {
        let text = t(
            "dialog.user.error.cannot_load_message_templates_no_current_user_session_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let allow_image = is_vrc_plus(&s_.current_user);
    let this = this.clone();
    let on_use: crate::dialogs::invite_messages::pick::OnUse = std::rc::Rc::new(move |used, cx| {
        if !begin(&this, "request-invite", cx) {
            return cx.spawn(async move |_| Ok::<bool, String>(false));
        }
        let backend = this.read(cx).session.read(cx).backend.clone();
        let recent_session = this.read(cx).session.clone();
        let weak = this.downgrade();
        let user_id = user_id.clone();
        let recent_user = user_id.clone();
        let params = RequestInviteRequest {
            request_slot: Some(used.row.slot as i32),
        };
        let image_data = used.image_data.trim().to_string();
        cx.spawn(async move |cx| {
            let result: Result<(), String> = match backend {
                Some(backend) => backend
                    .call_async(move |h| async move {
                        let response = if image_data.is_empty() {
                            h.vrchat_remote().request_invite(user_id, params).await
                        } else {
                            h.vrchat_remote()
                                .request_invite_photo(user_id, params, image_data)
                                .await
                        };
                        let response = response.map_err(|e| e.to_string())?;
                        response_json(&response, "").map(|_| ())
                    })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into())),
                None => Err("not signed in".into()),
            };
            let sent = result.is_ok();
            cx.update(|cx| {
                match result {
                    Ok(()) => {
                        recent_action::record(
                            &recent_session,
                            &recent_user,
                            RecentAction::RequestInviteMessage,
                            cx,
                        );
                        toast(
                            ToastKind::Success,
                            t("dialog.user.toast.invite_request_message_sent", cx),
                            cx,
                        )
                    }
                    Err(e) => {
                        let text =
                            error_text(&e, "common.friend_action.failed_to_request_invite", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                }
                if let Some(this) = weak.upgrade() {
                    this.update(cx, finish);
                }
            });
            Ok::<bool, String>(sent)
        })
    });
    open_message_picker(
        &session,
        vrcx_0_contracts::vrchat_requests::InviteMessageType::Request,
        name,
        allow_image,
        on_use,
        window,
        cx,
    );
}

/// `InviteMessageDialog` with `allowEdit={false}`.
fn open_message_picker(
    session: &Entity<crate::session::Session>,
    message_type: vrcx_0_contracts::vrchat_requests::InviteMessageType,
    target_label: String,
    allow_image_upload: bool,
    on_use: crate::dialogs::invite_messages::pick::OnUse,
    window: &mut Window,
    cx: &mut App,
) {
    crate::dialogs::invite_messages::pick::open(
        session,
        crate::dialogs::invite_messages::pick::PickOptions {
            message_type,
            target_label: Some(target_label),
            allow_edit: false,
            allow_image_upload,
            on_use,
        },
        window,
        cx,
    );
}

/// `toggleBadgeVisibility` / `toggleBadgeShowcased`:
/// `appVrchatCurrentUserBadgeUpdate`, then the profile reloads. Only the
/// toggle buttons of the self badge card call this.
pub(super) fn toggle_badge(
    this: &Entity<UserDialog>,
    badge_id: String,
    hidden: bool,
    showcased: bool,
    cx: &mut App,
) {
    let d = this.read(cx);
    let badge_id = badge_id.trim().to_string();
    if !d.is_current_user(cx) || badge_id.is_empty() || !begin(this, "self-profile", cx) {
        return;
    }
    run::<(), _, _>(
        this,
        move |h| async move {
            let input: vrcx_0_application::social::VrchatCurrentUserBadgeInput =
                serde_json::from_value(json!({
                    "badgeId": badge_id,
                    "hidden": hidden,
                    "showcased": showcased,
                }))
                .map_err(|e| e.to_string())?;
            let response = h
                .current_user_mutations()
                .update_badge(input)
                .await
                .map_err(|e| e.to_string())?;
            super::parts::response_ok(response.status, &response.data)
        },
        |result, cx| match result {
            Ok(()) => toast(ToastKind::Success, t("message.badge.updated", cx), cx),
            Err(e) => {
                let text = error_text(e, "dialog.user.toast.failed_to_update_badge", cx);
                toast(ToastKind::Error, text, cx);
            }
        },
        Box::new(|result, d, cx| {
            if result.is_ok() {
                d.load(true, cx);
            }
            finish(d, cx);
        }),
        cx,
    );
}
