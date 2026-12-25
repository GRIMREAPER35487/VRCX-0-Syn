//! The group dialog's outward actions (`useGroupDialogState`'s `joinGroup`,
//! `leaveGroup`, `deleteGroup`, `cancelJoinRequest`, `refreshGroup`,
//! `updateGroupRepresentation`, `updateGroupMemberProps`, `updateGroupBlock`
//! and `GroupDialogTabbedView`'s `inviteUserToGroup`): each behind the
//! confirm the web shows, then the same backend call, with `actionStatus`
//! set while it runs. `SavedGroupFavoriteButton`'s local collection edits
//! are here too.

use std::future::Future;
use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, Window};
use serde_json::Value;
use vrcx_0_application::social::{
    VrchatGroupIdInput, VrchatGroupMemberPropsInput, VrchatGroupRepresentationInput,
    VrchatGroupUpdateInput, VrchatGroupUserInput,
};
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_contracts::vrchat_requests::{
    GroupMemberPatch, GroupMemberVisibility, GroupProfileUpdate,
};
use vrcx_0_contracts::{
    SavedGroupCollectionCreateInput, SavedGroupFavoriteAddInput, SavedGroupFavoriteRemoveInput,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::{fetch_group, response_json, s, Collection, GroupDialog, DIALOG_ID};
use crate::entity::actions::{copy_text, error_text, toast};
use crate::entity::modal::{confirm, prompt, Confirm, Prompt};
use crate::revisions::Topic;

type Host = Arc<DesktopRuntimeHostState>;

/// Sets `actionStatus` when idle; false when something is running.
fn begin(this: &Entity<GroupDialog>, status: &str, cx: &mut App) -> bool {
    this.update(cx, |d, cx| {
        if d.busy() {
            return false;
        }
        d.action_status = status.to_string();
        cx.notify();
        true
    })
}

fn finish(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.action_status = "idle".into();
    cx.notify();
}

/// The group's name, else its id (`group?.name || group?.id`).
fn name_or_id(d: &GroupDialog) -> String {
    let g = d.group.as_ref();
    crate::entity::compare::name_or_id(s(g, "name"), s(g, "id"))
}

/// `copyGroupText`: `dialog.group.dynamic.value_copied`.
pub(super) fn copy_group_text(text: &str, label_key: &str, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    let value = t(label_key, cx).to_string();
    let message = t_with("dialog.group.dynamic.value_copied", &[("value", value)], cx);
    copy_text(text, message, cx);
}

/// Runs `f` on the backend, then `done` on the dialog.
fn run_here<T, F, Fut>(
    this: &Entity<GroupDialog>,
    f: F,
    done: impl FnOnce(&mut GroupDialog, T, &mut Context<GroupDialog>) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    this.update(cx, |d, cx| d.run_change(cx, f, done));
}

/// A group request's response body, or its failure.
fn group_json<E: ToString>(response: Result<VrchatResponse, E>) -> Result<Value, String> {
    let response = response.map_err(|e| e.to_string())?;
    response_json(&response, "VRChat group request failed")
}

/// What follows a [`perform`] that succeeded.
#[derive(Default)]
#[allow(clippy::type_complexity)]
struct Then {
    /// `bumpMyGroupsRevision()`: My Groups reloads when next drawn.
    bump_my_groups: bool,
    /// How the mutation's reply changes the shown group when the refresh
    /// yields none.
    reply: Reply,
    /// Runs with whether the action went through (after the dialog's own
    /// update, so it may update other entities and windows).
    done: Option<Box<dyn FnOnce(bool, &mut App)>>,
}

impl Then {
    fn bump() -> Self {
        Self {
            bump_my_groups: true,
            ..Self::default()
        }
    }
}

/// What a mutation's reply is, for a group that could not be read again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Reply {
    /// Nothing of the group: it stays as shown.
    #[default]
    Other,
    /// Your new member record (`join`).
    Joined,
    /// An acknowledgement of leaving.
    Left,
    /// The changed group (`update`).
    Group,
}

/// Puts what `reply` says about the change onto the shown `group`, which
/// keeps everything the reply doesn't name.
fn apply_reply(group: &mut Value, kind: Reply, reply: &Value) {
    let Some(group) = group.as_object_mut() else {
        return;
    };
    match kind {
        Reply::Other => {}
        Reply::Joined => {
            let status = s(Some(reply), "membershipStatus");
            if !status.is_empty() {
                group.insert("membershipStatus".into(), status.into());
                group.insert("myMember".into(), reply.clone());
            }
        }
        Reply::Left => {
            group.remove("myMember");
            group.insert("membershipStatus".into(), "inactive".into());
        }
        Reply::Group => {
            let Some(reply) = reply.as_object() else {
                return;
            };
            // Derived from the name and short code, so derived again.
            if reply.contains_key("name") {
                group.remove("displayName");
            }
            group.extend(reply.iter().map(|(k, v)| (k.clone(), v.clone())));
            vrcx_0_core::entity_profile::shape_group_profile(group);
        }
    }
}

/// The shared tail of the web's actions: `call` (the mutation), then
/// `refreshGroupProfile()` (a forced profile fetch), then the success
/// toast. A failing refresh is an error when `refresh_required` (every
/// action but join, leave and the profile update), else the shown group takes
/// what the mutation's reply says ([`Reply`]). The caller has set
/// `actionStatus`.
fn perform<F, Fut>(
    this: &Entity<GroupDialog>,
    fail_key: &'static str,
    refresh_required: bool,
    success: impl FnOnce(&Value, &App) -> String + 'static,
    call: F,
    cx: &mut App,
) where
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Value, String>> + Send + 'static,
{
    perform_then(
        this,
        fail_key,
        refresh_required,
        Then::default(),
        success,
        call,
        cx,
    );
}

/// [`perform`], with what follows it.
fn perform_then<F, Fut>(
    this: &Entity<GroupDialog>,
    fail_key: &'static str,
    refresh_required: bool,
    then: Then,
    success: impl FnOnce(&Value, &App) -> String + 'static,
    call: F,
    cx: &mut App,
) where
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Value, String>> + Send + 'static,
{
    let id = this.read(cx).group_id.clone();
    let wanted = id.clone();
    run_here(
        this,
        move |h| async move {
            match call(h.clone()).await {
                Ok(json) => {
                    let refreshed = fetch_group(h, id).await;
                    (Ok(json), Some(refreshed))
                }
                Err(e) => (Err(e), None),
            }
        },
        move |d,
              (mutated, refreshed): (Result<Value, String>, Option<Result<Value, String>>),
              cx| {
            finish(d, cx);
            let ok = 'run: {
                if d.group_id != wanted {
                    break 'run false;
                }
                let json = match mutated {
                    Ok(json) => json,
                    Err(e) => {
                        let text = error_text(&e, fail_key, cx);
                        toast(ToastKind::Error, text, cx);
                        break 'run false;
                    }
                };
                // The change went through whatever the refresh says.
                if then.bump_my_groups {
                    let me = d.current_user_id(cx);
                    crate::revisions::note_members(&d.group_id, [me]);
                }
                d.announce(cx);
                d.group_request += 1;
                if then.bump_my_groups {
                    crate::my_groups::notify_changed();
                }
                d.reload_tabs(cx);
                match refreshed {
                    Some(Ok(group)) if group.is_object() => d.group = Some(group),
                    Some(Err(e)) if refresh_required => {
                        let text = error_text(&e, fail_key, cx);
                        toast(ToastKind::Error, text, cx);
                        break 'run false;
                    }
                    _ => {
                        if let Some(group) = d.group.as_mut() {
                            apply_reply(group, then.reply, &json);
                        }
                    }
                }
                d.note_group(cx);
                super::members_tab::sync_staff(d, cx);
                let text = success(&json, cx);
                toast(ToastKind::Success, text, cx);
                true
            };
            if let Some(done) = then.done {
                cx.defer(move |cx| done(ok, cx));
            }
        },
        cx,
    );
}

/// `refreshGroup`.
pub(super) fn refresh(this: &Entity<GroupDialog>, cx: &mut App) {
    if !begin(this, "refresh", cx) {
        return;
    }
    let id = this.read(cx).group_id.clone();
    let wanted = id.clone();
    run_here(
        this,
        move |h| fetch_group(h, id),
        move |d, result, cx| {
            finish(d, cx);
            if d.group_id != wanted {
                return;
            }
            match result {
                Ok(group) if group.is_object() => {
                    d.group_request += 1;
                    d.group = Some(group);
                    d.load = super::Load::Ready;
                    d.note_group(cx);
                    super::members_tab::sync_staff(d, cx);
                    d.retry_posts();
                    toast(
                        ToastKind::Success,
                        t("dialog.group.success.group_refreshed", cx),
                        cx,
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    let text = error_text(&e, "dialog.group.toast.failed_to_refresh_group", cx);
                    toast(ToastKind::Error, text, cx);
                }
            }
        },
        cx,
    );
}

/// `joinGroup`.
pub(super) fn join(this: &Entity<GroupDialog>, cx: &mut App) {
    let (id, can_join) = {
        let d = this.read(cx);
        (d.group_id.clone(), d.view(cx).can_join)
    };
    if !can_join || !begin(this, "join", cx) {
        return;
    }
    perform_then(
        this,
        "dialog.group.toast.failed_to_join_group",
        false,
        Then {
            reply: Reply::Joined,
            ..Then::bump()
        },
        |json, cx| {
            let next = s(Some(json), "membershipStatus").to_lowercase();
            if next == "requested" {
                t("message.group.join_request_sent", cx).to_string()
            } else {
                t("message.group.joined", cx).to_string()
            }
        },
        move |h| async move { group_json(h.groups().join(VrchatGroupIdInput { group_id: id }).await) },
        cx,
    );
}

/// `leaveGroup`: confirm, then leave.
pub(super) fn leave(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let (id, label, can_leave) = {
        let d = this.read(cx);
        (d.group_id.clone(), name_or_id(d), d.view(cx).can_leave)
    };
    if !can_leave || !begin(this, "leave", cx) {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t("dialog.group.modal.leave_group", cx).to_string(),
        description: t_with("dialog.group.dynamic.leave_value", &[("value", label)], cx)
            .to_string(),
        confirm_text: t("dialog.group.modal.leave", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                this.update(cx, finish);
                return;
            }
            perform_then(
                &this,
                "dialog.group.toast.failed_to_leave_group",
                false,
                Then {
                    reply: Reply::Left,
                    ..Then::bump()
                },
                |_, cx| t("dialog.group.label.group_left", cx).to_string(),
                move |h| async move {
                    group_json(h.groups().leave(VrchatGroupIdInput { group_id: id }).await)
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `deleteGroup`: confirm, `appVrchatGroupDelete`, then close the dialog.
pub(super) fn delete(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let (id, label, can_delete) = {
        let d = this.read(cx);
        (d.group_id.clone(), name_or_id(d), d.view(cx).can_delete)
    };
    if !can_delete || !begin(this, "delete", cx) {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t("dialog.group.modal.delete_group", cx).to_string(),
        description: t_with("dialog.group.dynamic.delete_value", &[("value", label)], cx)
            .to_string(),
        confirm_text: t("dialog.group.modal.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let handle = window.window_handle();
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                this.update(cx, finish);
                return;
            }
            run_here(
                &this,
                move |h| async move {
                    group_json(h.groups().delete(VrchatGroupIdInput { group_id: id }).await)
                        .map(|_| ())
                },
                move |d, result: Result<(), String>, cx| {
                    finish(d, cx);
                    match result {
                        Ok(()) => {
                            d.announce(cx);
                            crate::my_groups::notify_changed();
                            let deleted = d.group_id.clone();
                            toast(
                                ToastKind::Success,
                                t("dialog.group.toast.group_deleted", cx),
                                cx,
                            );
                            cx.defer(move |cx| {
                                // Not a dialog opened for another group since.
                                if cx
                                    .try_global::<super::ActiveGroup>()
                                    .is_some_and(|active| active.0 != deleted)
                                {
                                    return;
                                }
                                let _ = cx.update_window(handle, |_, window, cx| {
                                    super::super::host::close(DIALOG_ID, window, cx)
                                });
                            });
                        }
                        Err(e) => {
                            let text =
                                error_text(&e, "dialog.group.toast.failed_to_delete_group", cx);
                            toast(ToastKind::Error, text, cx);
                        }
                    }
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `cancelJoinRequest`.
pub(super) fn cancel_request(this: &Entity<GroupDialog>, cx: &mut App) {
    let (id, requested) = {
        let d = this.read(cx);
        (d.group_id.clone(), d.view(cx).member_status == "requested")
    };
    if !requested || !begin(this, "cancel-request", cx) {
        return;
    }
    perform(
        this,
        "dialog.group.toast.failed_to_cancel_group_join_request",
        true,
        |_, cx| t("dialog.group.success.group_join_request_cancelled", cx).to_string(),
        move |h| async move {
            group_json(
                h.groups()
                    .cancel_request(VrchatGroupIdInput { group_id: id })
                    .await,
            )
        },
        cx,
    );
}

/// `updateGroupRepresentation`.
pub(super) fn represent(this: &Entity<GroupDialog>, enabled: bool, cx: &mut App) {
    let (id, is_member) = {
        let d = this.read(cx);
        (d.group_id.clone(), d.view(cx).is_member)
    };
    if !is_member || !begin(this, "represent", cx) {
        return;
    }
    perform_then(
        this,
        "dialog.group.toast.failed_to_update_group_representation",
        true,
        Then::bump(),
        move |_, cx| {
            t(
                if enabled {
                    "dialog.group.toast.group_represented"
                } else {
                    "dialog.group.toast.group_unrepresented"
                },
                cx,
            )
            .to_string()
        },
        move |h| async move {
            group_json(
                h.groups()
                    .set_representation(VrchatGroupRepresentationInput {
                        group_id: id,
                        is_representing: enabled,
                    })
                    .await,
            )
        },
        cx,
    );
}

/// `updateGroupMemberProps`: `label_key` is the success toast's key.
fn member_props(
    this: &Entity<GroupDialog>,
    params: GroupMemberPatch,
    label_key: &'static str,
    cx: &mut App,
) {
    let (id, user_id, is_member) = {
        let d = this.read(cx);
        (
            d.group_id.clone(),
            d.current_user_id(cx),
            d.view(cx).is_member,
        )
    };
    if !is_member || user_id.is_empty() || !begin(this, "member-props", cx) {
        return;
    }
    perform_then(
        this,
        "dialog.group.toast.failed_to_update_group_member_settings",
        true,
        Then::bump(),
        move |_, cx| t(label_key, cx).to_string(),
        move |h| async move {
            group_json(
                h.groups()
                    .set_member_props(VrchatGroupMemberPropsInput {
                        group_id: id,
                        user_id,
                        params,
                    })
                    .await,
            )
        },
        cx,
    );
}

/// `onSubscribe`: `isSubscribedToAnnouncements`.
pub(super) fn subscribe(this: &Entity<GroupDialog>, enabled: bool, cx: &mut App) {
    member_props(
        this,
        GroupMemberPatch {
            is_subscribed_to_announcements: Some(enabled),
            ..GroupMemberPatch::default()
        },
        if enabled {
            "dialog.group.label.subscribed_to_announcements"
        } else {
            "dialog.group.members.unsubscribed_announcements"
        },
        cx,
    );
}

/// `onVisibility`: `visibility`.
pub(super) fn visibility(this: &Entity<GroupDialog>, value: GroupMemberVisibility, cx: &mut App) {
    member_props(
        this,
        GroupMemberPatch {
            visibility: Some(value),
            ..GroupMemberPatch::default()
        },
        "message.group.visibility_updated",
        cx,
    );
}

/// `updateGroupBlock`: confirm first, then block or unblock.
pub(super) fn block(this: &Entity<GroupDialog>, enabled: bool, window: &mut Window, cx: &mut App) {
    let (id, label, user_id, is_member) = {
        let d = this.read(cx);
        (
            d.group_id.clone(),
            name_or_id(d),
            d.current_user_id(cx),
            d.view(cx).is_member,
        )
    };
    if is_member || user_id.is_empty() || this.read(cx).busy() {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t(
            if enabled {
                "dialog.group.modal.block_group"
            } else {
                "dialog.group.modal.unblock_group"
            },
            cx,
        )
        .to_string(),
        description: label,
        confirm_text: t(
            if enabled {
                "dialog.group.actions.block"
            } else {
                "dialog.group.actions.unblock"
            },
            cx,
        )
        .to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: enabled,
    };
    let this = this.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok || !begin(&this, "block", cx) {
                return;
            }
            perform(
                &this,
                "dialog.group.toast.failed_to_update_group_block_state",
                true,
                move |_, cx| {
                    t(
                        if enabled {
                            "dialog.group.toast.group_blocked"
                        } else {
                            "dialog.group.toast.group_unblocked"
                        },
                        cx,
                    )
                    .to_string()
                },
                move |h| async move {
                    group_json(if enabled {
                        h.groups().block(VrchatGroupIdInput { group_id: id }).await
                    } else {
                        h.groups()
                            .unblock(VrchatGroupUserInput {
                                group_id: id,
                                user_id,
                            })
                            .await
                    })
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `inviteUserToGroup`: prompt for a user id, then `appVrchatGroupInviteSend`.
pub(super) fn invite(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let id = this.read(cx).group_id.clone();
    let options = Prompt {
        title: t("dialog.group.modal.invite_to_group", cx).to_string(),
        description: t("dialog.group.modal.enter_the_vrchat_user_id_to_invite", cx).to_string(),
        input_value: String::new(),
        confirm_text: t("dialog.invite_to_group.invite", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
    };
    let this = this.clone();
    prompt(
        options,
        move |value, _, cx| {
            let Some(user_id) = value.map(|v| v.trim().to_string()) else {
                return;
            };
            run_here(
                &this,
                move |h| async move {
                    if id.is_empty() || user_id.is_empty() {
                        return Err(
                            "GroupProfileRepository.sendGroupInvite requires group and user ids."
                                .to_string(),
                        );
                    }
                    group_json(
                        h.groups()
                            .send_invite(VrchatGroupUserInput {
                                group_id: id,
                                user_id,
                            })
                            .await,
                    )
                    .map(|_| ())
                },
                |d, result: Result<(), String>, cx| match result {
                    Ok(()) => {
                        d.announce(cx);
                        toast(
                            ToastKind::Success,
                            t("dialog.group.success.group_invite_sent", cx),
                            cx,
                        );
                    }
                    Err(e) => {
                        let text =
                            error_text(&e, "dialog.group.toast.failed_to_send_group_invite", cx);
                        toast(ToastKind::Error, text, cx);
                    }
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `openGroupOwner`: the owner's user dialog.
pub(super) fn open_owner(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let d = this.read(cx);
    let owner_id = s(d.group.as_ref(), "ownerId").to_string();
    if owner_id.is_empty() {
        return;
    }
    let name = d.view(cx).owner_display_name;
    let label = if name != owner_id {
        name
    } else {
        String::new()
    };
    crate::entity::actions::open_user((owner_id, label), window, cx);
}

// ------------------------------------------------------------ Profile

/// `updateGroupProfile`: `appVrchatGroupUpdate`, then the profile again.
/// `done` runs with whether it was saved. Nothing goes out until the
/// profile editor's Save (or the media panel's tile) is clicked.
pub(super) fn update_profile(
    this: &Entity<GroupDialog>,
    params: GroupProfileUpdate,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    let id = this.read(cx).group_id.clone();
    if !begin(this, "profile", cx) {
        cx.defer(move |cx| done(false, cx));
        return;
    }
    perform_then(
        this,
        "dialog.group.toast.failed_to_update_group_profile",
        false,
        Then {
            bump_my_groups: true,
            reply: Reply::Group,
            done: Some(Box::new(done)),
        },
        |_, cx| t("dialog.group.toast.group_profile_updated", cx).to_string(),
        move |h| async move {
            group_json(
                h.groups()
                    .update(VrchatGroupUpdateInput {
                        group_id: id,
                        params,
                    })
                    .await,
            )
        },
        cx,
    );
}

/// `onOpenModeration`: `closeDialog()` then `navigate('/tools/group-moderation/<id>')`.
pub(super) fn open_moderation(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let group_id = this.read(cx).group_id.clone();
    super::super::host::close(DIALOG_ID, window, cx);
    crate::route_params::navigate_with(
        "tool-group-moderation",
        &[("groupId", group_id.as_str())],
        window,
        cx,
    );
}

// ------------------------------------------------------------ Saved groups

/// `SavedGroupFavoriteButton.load`: `appSavedGroupFavoritesGet`.
pub(super) fn load_saved(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.run(
        cx,
        |h| async move {
            h.local_data()
                .saved_group_favorites_snapshot()
                .map(|snapshot| {
                    snapshot
                        .collections
                        .into_iter()
                        .map(|c| Collection {
                            id: c.id,
                            name: c.name,
                            group_ids: c.group_ids,
                        })
                        .collect::<Vec<_>>()
                })
                .map_err(|e| e.to_string())
        },
        |d, result: Result<Vec<Collection>, String>, cx| match result {
            Ok(saved) => {
                d.saved = saved;
                cx.notify();
            }
            Err(e) => toast(ToastKind::Error, e, cx),
        },
    );
}

/// `SavedGroupFavoriteButton.mutate`: busy while `operation` runs, then
/// reload.
fn mutate_saved<F, Fut>(this: &Entity<GroupDialog>, operation: F, cx: &mut App)
where
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    this.update(cx, |d, cx| {
        d.saved_busy = true;
        cx.notify();
    });
    run_here(
        this,
        operation,
        |d, result: Result<(), String>, cx| {
            d.saved_busy = false;
            match result {
                // `window.dispatchEvent(SAVED_GROUP_FAVORITES_CHANGED_EVENT)`.
                Ok(()) => {
                    crate::saved_groups::notify_changed();
                    crate::revisions::bump(Topic::SavedGroups, cx);
                    d.saved_seen.mark();
                }
                Err(e) => toast(ToastKind::Error, e, cx),
            }
            load_saved(d, cx);
            cx.notify();
        },
        cx,
    );
}

/// `appSavedGroupFavoriteAdd`.
pub(super) fn add_to_collection(this: &Entity<GroupDialog>, collection_id: String, cx: &mut App) {
    let group_id = this.read(cx).group_id.clone();
    mutate_saved(
        this,
        move |h| async move {
            h.local_data()
                .saved_group_favorite_add(SavedGroupFavoriteAddInput {
                    collection_id,
                    group_id,
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        cx,
    );
}

/// `appSavedGroupFavoriteRemove`.
pub(super) fn remove_from_collection(this: &Entity<GroupDialog>, cx: &mut App) {
    let group_id = this.read(cx).group_id.clone();
    mutate_saved(
        this,
        move |h| async move {
            h.local_data()
                .saved_group_favorite_remove(SavedGroupFavoriteRemoveInput { group_id })
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        cx,
    );
}

/// `createAndAdd`: prompt for a name, create the collection, then add the
/// group to the one that was not there before.
pub(super) fn create_and_add(this: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    let options = Prompt {
        title: t("saved_group_favorites.new_collection", cx).to_string(),
        description: t("saved_group_favorites.empty_collections", cx).to_string(),
        input_value: String::new(),
        confirm_text: t("common.actions.confirm", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
    };
    let this = this.clone();
    prompt(
        options,
        move |value, _, cx| {
            let Some(name) = value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
            else {
                return;
            };
            let group_id = this.read(cx).group_id.clone();
            let previous: Vec<String> = this.read(cx).saved.iter().map(|c| c.id.clone()).collect();
            mutate_saved(
                &this,
                move |h| async move {
                    let local = h.local_data();
                    local
                        .saved_group_collection_create(SavedGroupCollectionCreateInput { name })
                        .map_err(|e| e.to_string())?;
                    let snapshot = local
                        .saved_group_favorites_snapshot()
                        .map_err(|e| e.to_string())?;
                    let collection = snapshot
                        .collections
                        .into_iter()
                        .find(|c| !previous.contains(&c.id))
                        .ok_or_else(|| "Saved group collection was not created.".to_string())?;
                    local
                        .saved_group_favorite_add(SavedGroupFavoriteAddInput {
                            collection_id: collection.id,
                            group_id,
                        })
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
                cx,
            );
        },
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reply_changes_only_what_it_names() {
        let shown = json!({ "id": "grp_a", "name": "Old", "displayName": "Old", "roles": [{ "id": "grol_a" }] });
        let mut group = shown.clone();
        apply_reply(
            &mut group,
            Reply::Joined,
            &json!({ "userId": "usr_a", "membershipStatus": "member" }),
        );
        assert_eq!(group["name"], "Old");
        assert_eq!(group["membershipStatus"], "member");
        assert_eq!(group["myMember"]["userId"], "usr_a");

        apply_reply(&mut group, Reply::Left, &json!({ "success": true }));
        assert_eq!(group["membershipStatus"], "inactive");
        assert!(group.get("myMember").is_none());
        assert_eq!(group["roles"][0]["id"], "grol_a");

        let mut group = shown.clone();
        apply_reply(&mut group, Reply::Group, &json!({ "name": "New" }));
        assert_eq!(group["name"], "New");
        assert_eq!(group["displayName"], "New");
        assert_eq!(group["roles"][0]["id"], "grol_a");

        let mut group = shown.clone();
        apply_reply(&mut group, Reply::Other, &json!({ "name": "" }));
        assert_eq!(group, shown);
    }
}
