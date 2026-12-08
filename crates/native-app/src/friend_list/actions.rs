//! The friend list's outward actions (`useFriendListRowActions`): unfriend
//! one friend, unfriend the selection, load friend details and load mutual
//! friends. Each unfriend sits behind a confirmation.

use gpui::{Context, Window};
use vrcx_0_application::social::{
    MutualGraphFetchStartInput, SocialFriendMutationInput, SocialFriendMutationStatus,
    SocialUnfriendBatchInput, SocialUnfriendBatchItemState, SocialUnfriendBatchTarget,
};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::rows::{normalize_id, FriendRow};
use super::{friends_text, FriendListPage};
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};

/// The error text of a failed call, or `fallback` when it has none.
fn error_or(message: Option<String>, fallback: String) -> String {
    match message {
        Some(m) if !m.trim().is_empty() => m,
        _ => fallback,
    }
}

impl FriendListPage {
    /// `confirmDeleteFriend`: asks, then `deleteFriendById`.
    pub(super) fn confirm_delete_friend(
        &mut self,
        friend: FriendRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = friend.key();
        if id.is_empty() {
            return;
        }
        let description = if friend.display_name.is_empty() {
            id.clone()
        } else {
            friend.display_name.clone()
        };
        let options = Confirm {
            title: t("view.friends.modal.unfriend_user", cx).to_string(),
            description,
            confirm_text: t("view.friends.modal.unfriend", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.entity().downgrade();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |p, cx| p.delete_friend_by_id(id, cx));
                }
            },
            window,
            cx,
        );
    }

    /// `deleteFriendById`: `appSocialUnfriend`, then the toast. The
    /// signed-in user and endpoint must still be the ones it started for.
    fn delete_friend_by_id(&mut self, id: String, cx: &mut Context<Self>) {
        let id = normalize_id(&id);
        let Some((owner, endpoint)) = self.user_and_endpoint(cx) else {
            return;
        };
        let name = {
            let roster = &self.session.read(cx).roster;
            match roster.friends.get(&id) {
                Some(friend) => friend.display_name.clone(),
                None => return,
            }
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if id.is_empty() {
            return;
        }
        self.shared.borrow_mut().deleting.insert(id.clone());
        cx.notify();
        let input = SocialFriendMutationInput {
            target_user_id: id.clone(),
            target_display_name: name.trim().to_string(),
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.social().unfriend(input).await.map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.shared.borrow_mut().deleting.remove(&id);
                // The user or endpoint changed while it ran: nothing to
                // report on.
                if page.user_and_endpoint(cx) == Some((owner, endpoint)) {
                    let label = if name.is_empty() { id.clone() } else { name };
                    match result {
                        Ok(outcome) => {
                            page.shared.borrow_mut().selected.remove(&id);
                            if outcome.status == SocialFriendMutationStatus::RemoteOkLocalFailed {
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
                                    t_with(
                                        "view.friends.dynamic.unfriended_value",
                                        &[("value", label)],
                                        cx,
                                    ),
                                    cx,
                                );
                            }
                        }
                        Err(message) => {
                            let fallback = t_with(
                                "view.friends.toast.failed_to_unfriend_value",
                                &[("value", label)],
                                cx,
                            )
                            .to_string();
                            toast(ToastKind::Error, error_or(Some(message), fallback), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `bulkUnfriendSelected`: asks (the first 30 names), then
    /// `appSocialUnfriendSelection`.
    pub(super) fn bulk_unfriend_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((owner, endpoint)) = self.user_and_endpoint(cx) else {
            return;
        };
        if endpoint.is_empty() || self.bulk_deleting {
            return;
        }
        let selected = self.shared.borrow().selected.clone();
        let rows: Vec<FriendRow> = self
            .table
            .read(cx)
            .rows()
            .iter()
            .filter(|r| selected.contains(&r.key()))
            .cloned()
            .collect();
        if rows.is_empty() {
            return;
        }
        let description = rows
            .iter()
            .map(|r| {
                if r.display_name.is_empty() {
                    r.key()
                } else {
                    r.display_name.clone()
                }
            })
            .take(30)
            .collect::<Vec<_>>()
            .join("\n");
        let options = Confirm {
            title: friends_text(
                "view.friends.dynamic.unfriend_value_friends",
                rows.len(),
                cx,
            ),
            description,
            confirm_text: t("view.friends.modal.unfriend", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.entity().downgrade();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |p, cx| p.run_bulk_unfriend(rows, owner, endpoint, cx));
                }
            },
            window,
            cx,
        );
    }

    /// The body of `bulkUnfriendSelected` after the confirmation.
    fn run_bulk_unfriend(
        &mut self,
        rows: Vec<FriendRow>,
        owner: String,
        endpoint: String,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.bulk_run += 1;
        let run = self.bulk_run;
        self.bulk_deleting = true;
        let targets: Vec<SocialUnfriendBatchTarget> = {
            let mut seen = std::collections::HashSet::new();
            rows.iter()
                .filter(|r| seen.insert(r.key()))
                .map(|r| SocialUnfriendBatchTarget {
                    user_id: r.key(),
                    display_name: r.display_name.trim().to_string(),
                })
                .collect()
        };
        let target_ids: Vec<String> = targets.iter().map(|t| t.user_id.clone()).collect();
        self.shared
            .borrow_mut()
            .deleting
            .extend(target_ids.iter().cloned());
        cx.notify();
        let names: std::collections::HashMap<String, String> = rows
            .iter()
            .map(|r| (r.key(), r.display_name.clone()))
            .collect();
        let count = rows.len();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.social()
                        .unfriend_selection(SocialUnfriendBatchInput { targets })
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                // A newer run owns the flags now.
                if page.bulk_run == run {
                    {
                        let mut shared = page.shared.borrow_mut();
                        for id in &target_ids {
                            shared.deleting.remove(id);
                        }
                    }
                    page.bulk_deleting = false;
                }
                let same_scope = page.bulk_run == run
                    && page.user_and_endpoint(cx) == Some((owner.clone(), endpoint));
                if same_scope {
                    match result {
                        Ok(batch) => {
                            if !batch.scope_changed && batch.owner_user_id.as_str() == owner {
                                page.report_bulk(batch.items, &names, cx);
                            }
                        }
                        Err(message) => {
                            let fallback = friends_text(
                                "view.friends.toast.failed_to_unfriend_value",
                                count,
                                cx,
                            );
                            toast(ToastKind::Error, error_or(Some(message), fallback), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The toasts of a finished batch, and the removed friends dropped from
    /// the selection.
    fn report_bulk(
        &mut self,
        items: Vec<vrcx_0_application::social::SocialUnfriendBatchItemResult>,
        names: &std::collections::HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let mut removed = std::collections::HashSet::new();
        for item in items {
            if matches!(
                item.state,
                SocialUnfriendBatchItemState::Applied
                    | SocialUnfriendBatchItemState::RemoteOkLocalFailed
            ) {
                if item.state == SocialUnfriendBatchItemState::RemoteOkLocalFailed {
                    toast(
                        ToastKind::Warning,
                        t(
                            "dialog.user.toast.applied_on_vrchat_but_local_update_failed",
                            cx,
                        ),
                        cx,
                    );
                }
                removed.insert(item.user_id);
                continue;
            }
            let label = names
                .get(&item.user_id)
                .filter(|n| !n.is_empty())
                .cloned()
                .unwrap_or_else(|| item.user_id.clone());
            let fallback = t_with(
                "view.friends.toast.failed_to_unfriend_value",
                &[("value", label)],
                cx,
            )
            .to_string();
            toast(ToastKind::Error, error_or(Some(item.message), fallback), cx);
        }
        if !removed.is_empty() {
            {
                let mut shared = self.shared.borrow_mut();
                for id in &removed {
                    shared.selected.remove(id);
                }
            }
            toast(
                ToastKind::Success,
                friends_text(
                    "view.friends.dynamic.unfriended_value_friends",
                    removed.len(),
                    cx,
                ),
                cx,
            );
        }
    }

    /// `loadFriendUserDetails`: `appFriendProfileLoadStart`. While a load
    /// runs the web opens its progress dialog; there is none here, the
    /// toolbar button shows the spinner instead.
    pub(super) fn load_friend_details(&mut self, cx: &mut Context<Self>) {
        if self.is_loading_details(cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(|h| {
                    h.start_friend_profile_bulk_load()
                        .map_err(|e| e.to_string())
                        .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                match result {
                    Ok(payload) => {
                        let n = |k: &str| payload.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
                        if payload.get("status").and_then(|v| v.as_str()) == Some("completed")
                            && n("processed") == n("total")
                            && n("loaded") == 0
                            && n("failed") == 0
                        {
                            toast(
                                ToastKind::Success,
                                t(
                                    "view.friend_list.label.friend_details_are_already_loaded",
                                    cx,
                                ),
                                cx,
                            );
                        }
                        page.profile_local = Some(payload);
                    }
                    Err(_) => toast(
                        ToastKind::Error,
                        t("view.friend_list.error.failed_to_load_friend_details", cx),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadMutualFriends`: `appMutualGraphFetchStart` for every friend.
    pub(super) fn load_mutual_friends(&mut self, cx: &mut Context<Self>) {
        let Some((owner, endpoint)) = self.user_and_endpoint(cx) else {
            return;
        };
        if self.is_mutual_fetching(cx) {
            return;
        }
        let opted_out = self
            .session
            .read(cx)
            .current_user
            .get("hasSharedConnectionsOptOut")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if opted_out {
            toast(
                ToastKind::Warning,
                t(
                    "view.friend_list.label.shared_connections_are_opted_out_for_the_current_account",
                    cx,
                ),
                cx,
            );
            return;
        }
        let friend_ids: Vec<String> = self
            .roster_rows
            .iter()
            .map(FriendRow::key)
            .filter(|id| !id.is_empty())
            .collect();
        if friend_ids.is_empty() {
            toast(
                ToastKind::Info,
                t(
                    "view.friend_list.empty.no_friends_are_available_for_mutual_friends_loading",
                    cx,
                ),
                cx,
            );
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.mutual_progress = (0, friend_ids.len() as u64);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .mutual_graph_fetch_start(MutualGraphFetchStartInput {
                            owner_user_id: OwnerId::new(owner),
                            endpoint,
                            friend_ids,
                        })
                        .map_err(|e| e.to_string())
                        .and_then(|s| serde_json::to_value(s).map_err(|e| e.to_string()))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                match result {
                    Ok(status) => {
                        page.mutual_local = Some(status);
                        toast(
                            ToastKind::Info,
                            t("view.charts.mutual_friend.prompt.message", cx),
                            cx,
                        );
                    }
                    Err(message) => {
                        let fallback =
                            t("view.charts.toast.failed_to_fetch_mutual_friends_graph", cx)
                                .to_string();
                        toast(ToastKind::Error, error_or(Some(message), fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
