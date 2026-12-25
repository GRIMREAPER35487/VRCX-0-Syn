//! The Notification page's row actions (`useNotificationActions.ts`,
//! `notificationActionService.ts`, `vrcNotificationService.ts`'s
//! `markVrcNotificationRead`, `notificationCenterUtils.ts`'s `openSender`):
//! each behind the confirm the web shows, then the same backend call, with
//! the row's key held while it runs (`runExclusive`).

use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, WeakEntity, Window};
use serde_json::Value;
use vrcx_0_application::social::{
    NotificationActionOutcome, NotificationActionStatus, NotificationHideExpireInput,
    NotificationInviteResponseInput, NotificationMarkSeenBatchInput, NotificationMarkSeenBatchItem,
    NotificationMarkSeenItemState, NotificationRequestInviteAcceptInput, NotificationRespondInput,
    NotificationTarget, SocialFriendMutationStatus, SocialFriendRequestAcceptInput,
    SocialFriendRequestNotificationAcceptStatus,
};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_core::json::RawJson;
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::model::{self, field, Row};
use super::{NotificationsPage, NOTIFICATION_LIST_LOAD_LIMIT};
use crate::dialogs::invite_messages::pick::{OnUse, PickOptions};
use crate::entity::actions::error_text;
use crate::entity::actions::{self as entity_actions, toast, AvatarTarget, WorldTarget};
use crate::entity::friend_actions;
use crate::entity::json::is_vrc_plus;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};
use crate::roster::Place;

/// `UPLOAD_TIMEOUT_MS` of `withUploadTimeout`.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

type Host = Arc<DesktopRuntimeHostState>;
pub(super) type Page = WeakEntity<NotificationsPage>;

/// `toNotificationTarget`.
fn target(row: &Row) -> NotificationTarget {
    NotificationTarget {
        id: row.id.trim().to_string(),
        version: row.version,
        notification_type: row.r#type.trim().to_string(),
        sender_user_id: row.sender_user_id.trim().to_string(),
    }
}

/// `unwrapNotificationActionOutcome`.
fn unwrap_outcome(outcome: NotificationActionOutcome) -> Result<(), String> {
    match outcome.status {
        NotificationActionStatus::RemoteFailed => Err(outcome
            .remote_error
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "VRChat notification request failed".into())),
        NotificationActionStatus::RemoteOkLocalFailed => Err(outcome
            .local_error
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "Notification local update failed.".into())),
        _ => Ok(()),
    }
}

fn or_stopped(result: Option<Result<(), String>>) -> Result<(), String> {
    result.unwrap_or_else(|| Err(String::new()))
}

impl NotificationsPage {
    /// `runExclusive`: nothing runs while the same row has an action going.
    fn exclusive<T, F, Fut>(
        &mut self,
        id: &str,
        task: F,
        done: impl FnOnce(&mut Self, Option<Result<T, String>>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        F: FnOnce(Host) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = id.to_string();
        if !id.is_empty() {
            if !self.pending.insert(id.clone()) {
                return;
            }
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let result = backend.call_async(task).await;
            let _ = this.update(cx, |page, cx| {
                page.pending.remove(&id);
                done(page, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn current_user(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// `markVrcNotificationRead` and `markSeen`: the row reads as seen at
    /// once, `appNotificationMarkSeenBatch` follows; a failure on VRChat's
    /// side keeps the local mark and warns.
    pub(super) fn mark_seen(&mut self, row: &Row, cx: &mut Context<Self>) {
        if !model::can_mark_read(row) || row.id.trim().is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let id = row.id.trim().to_string();
        let item = NotificationMarkSeenBatchItem {
            id: id.clone(),
            // `Number(notification.version) || 1`.
            version: if row.version == 0 { 1 } else { row.version },
        };
        self.pending_read.insert(id.clone());
        self.apply_seen(std::slice::from_ref(&id), cx);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.mark_notifications_seen_batch(NotificationMarkSeenBatchInput {
                        items: vec![item],
                    })
                    .await
                    .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.pending_read.remove(&id);
                match result {
                    Some(Ok(batch)) => {
                        super::notify_changed(&page.session, cx);
                        if batch
                            .items
                            .iter()
                            .any(|i| i.state == NotificationMarkSeenItemState::RemoteFailed)
                        {
                            page.session.update(cx, |s, cx| {
                                s.flag_read_failure(&id);
                                cx.notify();
                            });
                            toast(
                                ToastKind::Warning,
                                t("view.notifications.toast.marked_read_locally_only", cx),
                                cx,
                            );
                        }
                    }
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        toast(
                            ToastKind::Error,
                            error_text(
                                &message,
                                "view.notifications.toast.failed_to_mark_notification_as_seen",
                                cx,
                            ),
                            cx,
                        );
                        page.reload(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `markAllNotificationsSeenWithFeedback`: `mark_all_notifications_seen`
    /// over the rows the page loaded, then a reload.
    pub(super) fn mark_all_seen(&mut self, cx: &mut Context<Self>) {
        if self.marking_all || !self.can_mark_all {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        // `markAllVrcNotificationsSeen`: the drawer's group changes are
        // cleared from it first, then nothing more when there is nothing
        // to read or dismiss.
        self.hide_recent_group_changes(cx);
        if !super::has_mark_all_targets(&self.source) {
            return;
        }
        self.marking_all = true;
        self.session.update(cx, |s, cx| {
            s.start_mark_all();
            cx.notify();
        });
        // `Math.max(NOTIFICATION_LIST_LOAD_LIMIT, store.rows.length)`.
        let limit = NOTIFICATION_LIST_LOAD_LIMIT.max(self.source.len() as i64);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.mark_all_notifications_seen(limit)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.marking_all = false;
                let failed = match &result {
                    Some(Ok(done)) => done.failed_ids.clone(),
                    _ => Vec::new(),
                };
                page.session.update(cx, |s, cx| {
                    s.finish_mark_all(failed);
                    cx.notify();
                });
                page.finish_mark_all_bar(cx);
                if matches!(result, Some(Ok(_))) {
                    super::notify_changed(&page.session, cx);
                }
                match result {
                    Some(Ok(done)) if !done.failed_ids.is_empty() => toast(
                        ToastKind::Warning,
                        t(
                            "host.vrc_notification_center.toast.mark_all_seen_partially_failed",
                            cx,
                        ),
                        cx,
                    ),
                    Some(Ok(_)) => super::clear_menu_mark(&page.session, cx),
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        toast(
                            ToastKind::Error,
                            error_text(
                                &message,
                                "host.vrc_notification_center.toast.failed_to_mark_notifications_as_seen",
                                cx,
                            ),
                            cx,
                        );
                    }
                }
                page.reload(cx);
            });
        })
        .detach();
    }

    /// The body of `deleteNotification` after the confirm.
    fn run_delete(&mut self, row: &Row, cx: &mut Context<Self>) {
        let user = self.current_user(cx);
        let id = row.id.clone();
        self.exclusive(
            &row.id,
            move |h| async move {
                h.local_data()
                    .notification_delete(user, id)
                    .map_err(|e| e.to_string())
            },
            |page, result, cx| match result {
                Some(Ok(())) => {
                    super::notify_changed(&page.session, cx);
                    page.reload(cx);
                    toast(
                        ToastKind::Success,
                        t(
                            "view.notification.success.notification_log_entry_deleted",
                            cx,
                        ),
                        cx,
                    );
                }
                other => {
                    let message = other.and_then(Result::err).unwrap_or_default();
                    toast(
                        ToastKind::Error,
                        error_text(
                            &message,
                            "view.notifications.toast.failed_to_delete_notification",
                            cx,
                        ),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    /// The body of `hideNotification` after the confirm.
    fn run_hide(&mut self, row: &Row, cx: &mut Context<Self>) {
        let is_friend_request = row.r#type == "friendRequest";
        let input = NotificationHideExpireInput {
            owner_user_id: OwnerId::new(self.current_user(cx)),
            endpoint: String::new(),
            target: target(row),
        };
        self.exclusive(
            &row.id,
            move |h| async move {
                let outcome = h
                    .social()
                    .hide_and_expire_notification(input)
                    .await
                    .map_err(|e| e.to_string())?;
                unwrap_outcome(outcome)
            },
            move |page, result, cx| match or_stopped(result) {
                Ok(()) => {
                    super::notify_changed(&page.session, cx);
                    page.reload(cx);
                    toast(
                        ToastKind::Success,
                        t(
                            if is_friend_request {
                                "view.notification.success.friend_request_ignored"
                            } else {
                                "view.notification.success.notification_declined"
                            },
                            cx,
                        ),
                        cx,
                    );
                }
                Err(message) => toast(
                    ToastKind::Error,
                    error_text(
                        &message,
                        "view.notifications.toast.failed_to_decline_notification",
                        cx,
                    ),
                    cx,
                ),
            },
            cx,
        );
    }

    fn run_accept_friend(&mut self, row: &Row, cx: &mut Context<Self>) {
        let input = SocialFriendRequestAcceptInput {
            notification_id: row.id.trim().to_string(),
            target_user_id: row.sender_user_id.trim().to_string(),
            target_display_name: row.sender_username.trim().to_string(),
        };
        self.exclusive(
            &row.id,
            move |h| async move {
                h.social()
                    .accept_friend_request_notification(input)
                    .await
                    .map_err(|e| e.to_string())
            },
            |page, result, cx| match result {
                Some(Ok(output)) => {
                    super::notify_changed(&page.session, cx);
                    page.reload(cx);
                    if output.status == SocialFriendRequestNotificationAcceptStatus::NotFound {
                        return;
                    }
                    revisions::bump(Topic::FriendLog, cx);
                    let local_failed = output.outcome.is_some_and(|o| {
                        o.status == SocialFriendMutationStatus::RemoteOkLocalFailed
                    });
                    if local_failed {
                        toast(
                            ToastKind::Warning,
                            t(
                                "dialog.user.toast.applied_on_vrchat_but_local_update_failed",
                                cx,
                            ),
                            cx,
                        );
                    } else {
                        toast(
                            ToastKind::Success,
                            t("view.notification.success.friend_request_accepted", cx),
                            cx,
                        );
                    }
                }
                other => {
                    let message = other.and_then(Result::err).unwrap_or_default();
                    toast(
                        ToastKind::Error,
                        error_text(
                            &message,
                            "view.notifications.toast.failed_to_accept_friend_request",
                            cx,
                        ),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    fn run_accept_request_invite(
        &mut self,
        row: &Row,
        instance_id: String,
        world_id: String,
        cx: &mut Context<Self>,
    ) {
        let input = NotificationRequestInviteAcceptInput {
            owner_user_id: OwnerId::new(self.current_user(cx)),
            endpoint: String::new(),
            target: target(row),
            instance_id,
            world_id,
        };
        self.exclusive(
            &row.id,
            move |h| async move {
                let outcome = h
                    .social()
                    .accept_request_invite_notification(input)
                    .await
                    .map_err(|e| e.to_string())?;
                unwrap_outcome(outcome)
            },
            |page, result, cx| match or_stopped(result) {
                Ok(()) => {
                    super::notify_changed(&page.session, cx);
                    page.reload(cx);
                    toast(ToastKind::Success, t("message.invite.sent", cx), cx);
                }
                Err(message) => toast(
                    ToastKind::Error,
                    error_text(
                        &message,
                        "view.notifications.toast.failed_to_send_invite",
                        cx,
                    ),
                    cx,
                ),
            },
            cx,
        );
    }

    fn run_respond(&mut self, row: &Row, response: &Value, cx: &mut Context<Self>) {
        // `response?.data || ''`.
        let data = match response.get("data") {
            Some(Value::String(s)) => Value::String(s.clone()),
            Some(v) if !v.is_null() => v.clone(),
            _ => Value::String(String::new()),
        };
        let input = NotificationRespondInput {
            owner_user_id: OwnerId::new(self.current_user(cx)),
            endpoint: String::new(),
            target: target(row),
            response_type: field(response, "type"),
            response_data: RawJson(data),
        };
        // A group's invite or request: answering it can change your place.
        let of_group = row.r#type.starts_with("group.");
        self.exclusive(
            &row.id,
            move |h| async move {
                let outcome = h
                    .social()
                    .respond_and_expire_notification(input)
                    .await
                    .map_err(|e| e.to_string())?;
                unwrap_outcome(outcome)
            },
            move |page, result, cx| {
                // `await reload()` on both paths.
                page.reload(cx);
                match or_stopped(result) {
                    Ok(()) => {
                        super::notify_changed(&page.session, cx);
                        if of_group {
                            revisions::bump(Topic::Groups, cx);
                        }
                        toast(
                            ToastKind::Success,
                            t("view.notification.success.notification_response_sent", cx),
                            cx,
                        );
                    }
                    Err(message) => toast(
                        ToastKind::Error,
                        error_text(
                            &message,
                            "view.notifications.toast.failed_to_send_notification_response",
                            cx,
                        ),
                        cx,
                    ),
                }
            },
            cx,
        );
    }
}

fn sender_or_this_user(row: &Row) -> String {
    if row.sender_username.is_empty() {
        "this user".to_string()
    } else {
        row.sender_username.clone()
    }
}

fn confirm_options(
    title: String,
    description: String,
    confirm_text: String,
    destructive: bool,
) -> Confirm {
    Confirm {
        details: String::new(),
        title,
        description,
        confirm_text,
        cancel_text: String::new(),
        destructive,
    }
}

/// `markSeen`.
pub(super) fn mark_seen(page: &Page, row: Rc<Row>, cx: &mut App) {
    let _ = page.update(cx, |p, cx| p.mark_seen(&row, cx));
}

/// `onOpenGroupModeration`: closes the center, marks the group's join
/// request count stale and opens its moderation page.
pub(super) fn open_group_moderation(group_id: &str, window: &mut Window, cx: &mut App) {
    super::center::set_open(false, cx);
    crate::group_moderation_page::join_counts::invalidate_group(group_id, cx);
    crate::route_params::navigate_with(
        "tool-group-moderation",
        &[("groupId", group_id)],
        window,
        cx,
    );
}

/// `hideVrcNotificationsFromDrawer(notification.id)`: the row leaves the
/// drawer, kept on the Notification page.
pub(super) fn clear_from_drawer(page: &Page, row: Rc<Row>, cx: &mut App) {
    let _ = page.update(cx, |p, cx| p.hide_from_drawer(vec![row.id.clone()], cx));
}

/// `deleteNotification`: confirm (unless shift is held), then the local
/// log entry goes.
pub(super) fn delete_notification(
    page: &Page,
    row: Rc<Row>,
    skip_confirm: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let run = {
        let (page, row) = (page.clone(), row.clone());
        move |cx: &mut App| {
            let _ = page.update(cx, |p, cx| p.run_delete(&row, cx));
        }
    };
    if skip_confirm {
        return run(cx);
    }
    let value = type_label(&row.r#type, cx);
    let options = confirm_options(
        t("view.notifications.modal.delete_notification_log_entry", cx).to_string(),
        t_with(
            "view.notifications.modal.delete_the_local_value_log_entry",
            &[("value", value)],
            cx,
        )
        .to_string(),
        t("common.actions.delete", cx).to_string(),
        true,
    );
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                run(cx)
            }
        },
        window,
        cx,
    );
}

/// `acceptFriendRequest`.
pub(super) fn accept_friend_request(page: &Page, row: Rc<Row>, window: &mut Window, cx: &mut App) {
    let name = sender_or_this_user(&row);
    let description = format!(
        "{} {}",
        t_with(
            "view.notifications.dynamic.accept_the_friend_request_from_value",
            &[("value", name)],
            cx
        ),
        t(
            "view.notifications.modal.accept_friend_request_consequence",
            cx
        )
    );
    let options = confirm_options(
        t("view.notifications.modal.accept_friend_request", cx).to_string(),
        description,
        String::new(),
        false,
    );
    let page = page.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                let _ = page.update(cx, |p, cx| p.run_accept_friend(&row, cx));
            }
        },
        window,
        cx,
    );
}

/// `hideNotification`: ignore a friend request or decline another one.
pub(super) fn hide_notification(
    page: &Page,
    row: Rc<Row>,
    skip_confirm: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let run = {
        let (page, row) = (page.clone(), row.clone());
        move |cx: &mut App| {
            let _ = page.update(cx, |p, cx| p.run_hide(&row, cx));
        }
    };
    if skip_confirm {
        return run(cx);
    }
    let options = if row.r#type == "friendRequest" {
        confirm_options(
            t("view.notifications.modal.ignore_friend_request", cx).to_string(),
            t(
                "view.notifications.modal.ignore_friend_request_consequence",
                cx,
            )
            .to_string(),
            t("view.notifications.modal.ignore", cx).to_string(),
            false,
        )
    } else {
        let value = type_label(&row.r#type, cx);
        confirm_options(
            t("view.notifications.modal.decline_notification", cx).to_string(),
            format!(
                "{} {}",
                t_with(
                    "view.notifications.dynamic.decline_the_value_notification",
                    &[("value", value)],
                    cx
                ),
                t(
                    "view.notifications.modal.decline_notification_consequence",
                    cx
                )
            ),
            t("view.notifications.modal.decline", cx).to_string(),
            true,
        )
    };
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                run(cx)
            }
        },
        window,
        cx,
    );
}

/// `acceptRequestInvite`: needs a concrete instance you can invite from.
pub(super) fn accept_request_invite(page: &Page, row: Rc<Row>, window: &mut Window, cx: &mut App) {
    let Some((location, user_id, groups)) = page
        .read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            (
                friend_actions::invite_location(s),
                s.user_id.to_string(),
                s.group_instances.clone(),
            )
        })
        .ok()
    else {
        return;
    };
    if location.is_empty() {
        let text = t(
            "view.notification.error.cannot_invite_no_current_vrchat_location_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    if !friend_actions::can_invite(&location, &user_id, &location, &groups) {
        let text = t(
            "view.notification.error.cannot_invite_from_the_current_instance_type",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let place = Place::parse(&location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        let text = t(
            "view.notification.error.cannot_invite_current_location_is_not_a_concrete_instance",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    let name = sender_or_this_user(&row);
    let description = format!(
        "{} {}",
        t_with(
            "view.notifications.dynamic.send_an_invite_to_value",
            &[("value", name)],
            cx
        ),
        t("view.notifications.modal.send_invite_consequence", cx)
    );
    let options = confirm_options(
        t("view.notifications.modal.send_invite", cx).to_string(),
        description,
        String::new(),
        false,
    );
    let page = page.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                let (instance, world) = (location, place.world_id);
                let _ = page.update(cx, |p, cx| {
                    p.run_accept_request_invite(&row, instance, world, cx)
                });
            }
        },
        window,
        cx,
    );
}

/// `sendInviteResponseWithMessage` then the page's `InviteMessageDialog`:
/// the picker lists the user's `message_type` templates; using one sends
/// that reply (`sendInviteResponseSlot`, `appNotificationInviteResponseSend`)
/// and expires the notification. Nothing is sent until a template is used.
pub(super) fn send_invite_response_with_message(
    page: &Page,
    row: Rc<Row>,
    message_type: InviteMessageType,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((session, user, supporter)) = page
        .read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            (
                p.session.clone(),
                s.user_id.to_string(),
                is_vrc_plus(&s.current_user),
            )
        })
        .ok()
    else {
        return;
    };
    if user.is_empty() {
        let text = t(
            "view.notification.error.cannot_send_invite_response_no_current_user_session_is_available",
            cx,
        );
        return toast(ToastKind::Error, text, cx);
    }
    // `String(senderUsername || senderUserId || 'this user')`.
    let target_label = [&row.sender_username, &row.sender_user_id]
        .into_iter()
        .find(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| "this user".to_string());
    let on_use: OnUse = {
        let (page, row) = (page.clone(), row);
        Rc::new(move |used, cx| {
            let backend = page
                .read_with(cx, |p, cx| p.session.read(cx).backend.clone())
                .ok()
                .flatten();
            let input = NotificationInviteResponseInput {
                owner_user_id: OwnerId::new(user.clone()),
                endpoint: String::new(),
                target: target(&row),
                response_slot: used.row.slot as i32,
                image_data: used.image_data.trim().to_string(),
            };
            let sent_photo = !input.image_data.is_empty();
            let page = page.clone();
            cx.spawn(async move |cx| {
                let result: Result<(), String> = match backend {
                    Some(backend) => backend
                        .call_async(move |h| async move {
                            let send = h.social().send_invite_response_notification(input);
                            // `withUploadTimeout` wraps a photo reply only.
                            let sent = if sent_photo {
                                tokio::time::timeout(UPLOAD_TIMEOUT, send)
                                    .await
                                    .map_err(|_| "Upload timed out".to_string())?
                            } else {
                                send.await
                            };
                            unwrap_outcome(sent.map_err(|e| e.to_string())?)
                        })
                        .await
                        .unwrap_or_else(|| Err("runtime stopped".into())),
                    None => Err("not signed in".into()),
                };
                let sent = result.is_ok();
                cx.update(|cx| {
                    if sent {
                        let _ = page.update(cx, |p, cx| {
                            super::notify_changed(&p.session, cx);
                            p.reload(cx);
                        });
                        let key = if sent_photo {
                            "view.notifications.toast.invite_response_photo_sent"
                        } else {
                            "view.notifications.toast.invite_response_sent"
                        };
                        let text = t(key, cx);
                        toast(ToastKind::Success, text, cx);
                    }
                });
                result.map(|()| true)
            })
        })
    };
    crate::dialogs::invite_messages::pick::open(
        &session,
        PickOptions {
            message_type,
            target_label: Some(target_label),
            allow_edit: true,
            allow_image_upload: supporter,
            on_use,
        },
        window,
        cx,
    );
}

/// `sendNotificationResponse`: a link response opens the link, a boop reply
/// opens the boop dialog, the rest answer the notification.
pub(super) fn send_notification_response(
    page: &Page,
    row: Rc<Row>,
    response: Value,
    window: &mut Window,
    cx: &mut App,
) {
    if field(&response, "type") == "link" {
        let link = field(&response, "data");
        return open_link(&link, window, cx);
    }
    if model::opens_boop_reply(&row, &response) {
        return reply_boop(&row, window, cx);
    }
    let _ = page.update(cx, |p, cx| p.run_respond(&row, &response, cx));
}

/// `setBoopReplyRequest` then `sendBoopReply`: the native boop dialog
/// (`boopFriend`) takes the sender and sends the boop, which dismisses the
/// sender's boop notifications first (`deliverFriendBoop`).
pub(super) fn reply_boop(row: &Row, window: &mut Window, cx: &mut App) {
    if row.sender_user_id.trim().is_empty() {
        return;
    }
    let label = if row.sender_username.is_empty() {
        row.sender_user_id.clone()
    } else {
        row.sender_username.clone()
    };
    entity_actions::boop((row.sender_user_id.trim().to_string(), label), window, cx);
}

/// `openNotificationLink`.
pub(super) fn open_link(link: &str, window: &mut Window, cx: &mut App) {
    let value = link.trim();
    if value.is_empty() {
        return;
    }
    if let Some(user_id) = value.strip_prefix("user:") {
        return entity_actions::open_user((user_id.to_string(), String::new()), window, cx);
    }
    if let Some(group_id) = value.strip_prefix("group:") {
        return entity_actions::open_group((group_id.to_string(), String::new()), window, cx);
    }
    if let Some(rest) = value.strip_prefix("event:") {
        let group_id = rest.split(',').next().unwrap_or("");
        if !group_id.is_empty() {
            return entity_actions::open_group((group_id.to_string(), String::new()), window, cx);
        }
    }
    if let Some(world) = value.strip_prefix("world:") {
        return entity_actions::open_world(
            WorldTarget {
                target: model::normalize_world_target(world),
                title: String::new(),
                new_instance: None,
                defaults: None,
            },
            window,
            cx,
        );
    }
    if let Some(avatar_id) = value.strip_prefix("avatar:") {
        return entity_actions::open_avatar(
            AvatarTarget {
                avatar_id: avatar_id.to_string(),
                title: String::new(),
                seed: None,
            },
            window,
            cx,
        );
    }
    // `openExternalLink(value, { directAccess: true })`.
    if vrcx_0_core::direct_access::parse_direct_access(value).detected {
        entity_actions::direct_access(value.to_string(), window, cx);
    } else {
        cx.open_url(value);
    }
}

/// `getSenderName`.
pub(super) fn sender_name(row: &Row) -> String {
    [
        field(&row.details, "senderDisplayName"),
        field(&row.data, "senderDisplayName"),
        row.sender_username.clone(),
        row.title.clone(),
        field(&row.data, "groupName"),
        field(&row.details, "groupName"),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or_default()
}

/// `openSender`: the group or user dialog, else the notification's link.
pub(super) fn open_sender(row: &Row, window: &mut Window, cx: &mut App) {
    let user_id = row.sender_user_id.trim().to_string();
    let kind = row.r#type.as_str();
    if model::has_group_prefix(&user_id) || kind.starts_with("group.") || kind == "groupChange" {
        let group_id = if model::has_group_prefix(&user_id) {
            user_id.clone()
        } else {
            let id = field(&row.data, "groupId");
            if id.is_empty() {
                field(&row.details, "groupId")
            } else {
                id
            }
        };
        if !group_id.is_empty() {
            return entity_actions::open_group((group_id, sender_name(row)), window, cx);
        }
    }
    if !user_id.is_empty() {
        return entity_actions::open_user((user_id, sender_name(row)), window, cx);
    }
    if !row.link.trim().is_empty() {
        return open_link(&row.link, window, cx);
    }
    toast(
        ToastKind::Info,
        t(
            "view.notification.description.this_notification_does_not_expose_a_navigable_sender",
            cx,
        ),
        cx,
    );
}

/// `openNotificationImagePreview`.
pub(super) fn open_image_preview(row: &Row, endpoint: &str, window: &mut Window, cx: &mut App) {
    let url = {
        let d = field(&row.details, "imageUrl");
        if d.is_empty() {
            row.image_url.clone()
        } else {
            d
        }
    };
    if url.is_empty() || url.starts_with("default_") {
        return;
    }
    let title = [&row.title, &row.message, &row.r#type]
        .into_iter()
        .find(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| "Notification image".into());
    entity_actions::image_preview(
        (crate::entity::user::image_url(&url, 1024, endpoint), title),
        window,
        cx,
    );
}

/// `useNotificationTypeLabel`: the translated type, else the type itself.
pub(super) fn type_label(kind: &str, cx: &App) -> String {
    let fallback = if kind.is_empty() { "unknown" } else { kind };
    let key = model::type_label_key(fallback);
    let label = t(&key, cx).to_string();
    if label.is_empty() || label == key {
        fallback.to_string()
    } else {
        label
    }
}
