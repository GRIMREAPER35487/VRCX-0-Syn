//! What the page does: refreshing, removing, moving and copying favourites,
//! managing the groups, ordering the local ones and the actions of one card
//! (`useFavoritesCollectionActions`, `useFavoritesBulkActions`,
//! `useFavoritesItemActions`, `useLocalFavoriteCustomOrder`).

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{Context, Focusable, SharedString, Window};
use serde_json::{json, Value};
use vrcx_0_application::favorites::{
    FavoriteRemoteDeleteInput, FavoriteRemoteGroupClearInput, FavoriteRemoteGroupSaveInput,
};
use vrcx_0_contracts::vrchat_api::VrchatResponse;
use vrcx_0_contracts::VrchatFavoriteType;
use vrcx_0_core::FavoriteGroupVisibility;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::sortable::{array_move, DragEnd};

use super::load::error_title;
use super::model::{group_type, GroupView, Item, SortValue, Source};
use super::transfer::{self, Mode};
use super::{bulk, load, FavoritesPage, Kind};
use crate::entity::actions::{self, toast, EntityActions};
use crate::entity::modal::{confirm, prompt, Confirm, Prompt};

/// The group the transfer's fallback saves into
/// (`FAVORITE_TRANSFER_RECOVERED_GROUP_NAME`).
const RECOVERED_GROUP_NAME: &str = "Recovered";

/// `toast.add({ type, title, description })`.
pub(crate) fn toast_with_description(
    kind: ToastKind,
    title: impl Into<SharedString>,
    description: &str,
    cx: &mut gpui::App,
) {
    let Some(toaster) = cx
        .try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
    else {
        return;
    };
    let title = title.into();
    toaster.update(cx, |toaster, cx| {
        let description = (!description.is_empty()).then_some(description);
        toaster.add(kind, title, description, cx);
    });
}

/// A VRChat response as an error text, or `Ok` for a 2xx without an API
/// error.
pub(crate) fn check_response(response: &VrchatResponse) -> Result<(), String> {
    crate::entity::json::parse_response(response.status, &response.data)
        .map(|_| ())
        .map_err(Option::unwrap_or_default)
}

/// `favoriteGroupType`.
fn favorite_type(kind: Kind, group: &GroupView) -> VrchatFavoriteType {
    VrchatFavoriteType::from_remote_type(&group_type(kind, &group.type_)).unwrap_or(match kind {
        Kind::Friend => VrchatFavoriteType::Friend,
        Kind::World => VrchatFavoriteType::World,
        Kind::Avatar => VrchatFavoriteType::Avatar,
    })
}

fn confirm_options(
    title: String,
    description: String,
    confirm_text: String,
    cx: &gpui::App,
) -> Confirm {
    Confirm {
        details: String::new(),
        title,
        description,
        confirm_text,
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    }
}

impl FavoritesPage {
    /// Reads the favourites again after a change.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.load_remote(cx);
        self.load_local(cx);
        self.load_custom_order(cx);
    }

    /// The sort the toolbar chose (`usePersistedPreference`).
    pub(crate) fn set_sort(&mut self, sort: SortValue, cx: &mut Context<Self>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        self.persist_sort(cx);
        self.rebuild(cx);
    }

    // ------------------------------------------------------------ Refresh

    /// `handleRefresh`: the favourites baseline again (and, for avatars,
    /// the history).
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_with(false, cx);
    }

    /// `reconcilePendingFavoriteRevision`: a remote change came without its
    /// details (a bulk removal, a move), so 400 ms after the last such event
    /// the baseline is fetched again, silently, by one page for all
    /// ([`super::RefreshClaim`]).
    pub(crate) fn schedule_pending_refresh(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.favorites_remote_refresh_pending || !s.favorites_refresh.wanted() {
            return;
        }
        self.pending_refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.pending_refresh = None;
                if page.session.read(cx).favorites_remote_refresh_pending {
                    page.refresh_with(true, cx);
                }
            });
        }));
    }

    /// `refreshFavorites({ silent })`: silent is the pending remote change's
    /// refetch, which takes the session's claim and skips the success toast
    /// and the local world details.
    fn refresh_with(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        let session = self.session.clone();
        let (backend, user, asked) = {
            let s = session.read(cx);
            (
                s.backend.clone(),
                s.user_id.clone(),
                s.favorites_refresh.asked(),
            )
        };
        let Some(backend) = backend else {
            return;
        };
        if silent && !session.update(cx, |s, _| s.favorites_refresh.claim()) {
            return;
        }
        self.refreshing = true;
        cx.notify();
        let kind = self.kind;
        if !silent {
            // The refresh button reads details and profiles again.
            self.avatar_read = None;
            load::Profiles::retry_failed(cx);
        }
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let output = h
                        .refresh_social_baseline()
                        .await
                        .map_err(|e| e.to_string())?;
                    if kind == Kind::World && !silent {
                        if let Err(error) = h.refresh_local_world_favorite_details().await {
                            tracing::warn!("Local world details refresh failed: {error}");
                        }
                    }
                    Ok::<_, String>(output.favorites_snapshot.map(|s| s.into_value()))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()))
                .map(|snapshot| snapshot.filter(Value::is_object));
            // One update, so the pages' observers run once all is in place.
            cx.update(move |cx| {
                let current = session.read(cx).user_id == user;
                // The session's part is done even if this page is gone.
                session.update(cx, |s, cx| {
                    if silent {
                        s.favorites_refresh.release();
                    }
                    let Ok(snapshot) = &result else {
                        return;
                    };
                    if !current {
                        return;
                    }
                    // `acknowledge(revision)`: only if nothing newer came.
                    if s.favorites_refresh.asked() == asked {
                        s.favorites_remote_refresh_pending = false;
                    }
                    if let Some(snapshot) = snapshot {
                        s.replace_favorites_baseline(snapshot);
                        cx.notify();
                    }
                });
                let _ = this.update(cx, |page, cx| {
                    page.refreshing = false;
                    match result {
                        Ok(snapshot) if current => {
                            if let Some(snapshot) = snapshot {
                                // Seen: the session's bump is this refresh.
                                page.favorites_revision = page.session.read(cx).favorites_revision;
                                page.apply_remote(&snapshot, cx);
                            } else {
                                page.load_remote(cx);
                            }
                            page.load_local(cx);
                            page.load_custom_order(cx);
                            if page.kind == Kind::Avatar {
                                page.load_history(cx);
                            }
                            if !silent {
                                toast(
                                    ToastKind::Success,
                                    t("view.favorite.success.favorites_refreshed", cx),
                                    cx,
                                );
                            }
                        }
                        // Another account signed in meanwhile.
                        Ok(_) => {}
                        Err(message) => {
                            let title = error_title(
                                &message,
                                "view.favorites.toast.failed_to_refresh_favorites",
                                cx,
                            );
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                    // A change that came while this ran.
                    page.schedule_pending_refresh(cx);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Removing

    /// `handleRemoveLocalFavorite` / `handleRemoveRemoteFavorite`: confirm,
    /// then remove one favourite.
    pub(crate) fn remove_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing.is_some() || item.source == Source::History {
            return;
        }
        let local = item.source == Source::Local;
        let title = if local {
            t("view.favorites.modal.remove_local_favorite", cx)
        } else {
            t("view.favorites.modal.remove_vrchat_favorite", cx)
        };
        let value = if item.title.is_empty() {
            t("view.favorites.empty.favorite_fallback", cx).to_string()
        } else {
            item.title.clone()
        };
        let value2 = if item.group_label.is_empty() {
            t("view.favorites.empty.favorites_fallback", cx).to_string()
        } else {
            item.group_label.clone()
        };
        let description = t_with(
            "view.favorites.dynamic.remove_value_from_value",
            &[("value", value), ("value2", value2)],
            cx,
        );
        self.removing = Some(item.key.clone());
        cx.notify();
        let options = confirm_options(
            title.to_string(),
            description.to_string(),
            t("common.actions.remove", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _window, cx| {
                let _ = page.update(cx, |page, cx| {
                    if ok {
                        page.run_remove(item, cx);
                    } else {
                        page.removing = None;
                        cx.notify();
                    }
                });
            },
            window,
            cx,
        );
    }

    fn run_remove(&mut self, item: Item, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.removing = None;
            return;
        };
        let local = item.source == Source::Local;
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    if local {
                        let group_id = item.group_key.trim().parse::<i64>().unwrap_or(0);
                        h.local_data()
                            .favorite_remove_local(kind.entity_kind(), item.id.clone(), group_id)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    } else {
                        let response = h
                            .favorite_delete_remote(FavoriteRemoteDeleteInput {
                                object_id: item.id.clone(),
                            })
                            .await
                            .map_err(|e| e.to_string())?;
                        check_response(&response)
                    }
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.removing = None;
                match result {
                    Ok(()) => {
                        let key = if local {
                            "view.favorite.success.local_favorite_removed"
                        } else {
                            "view.favorite.success.vrchat_favorite_removed"
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                        page.reload(cx);
                    }
                    Err(message) => {
                        let fallback = if local {
                            "view.favorites.toast.failed_to_remove_local_favorite"
                        } else {
                            "view.favorites.toast.failed_to_remove_vrchat_favorite"
                        };
                        let title = error_title(&message, fallback, cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `bulkRemoveSelection`.
    pub(crate) fn bulk_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.selected_items();
        if items.is_empty() || self.busy {
            return;
        }
        let options = confirm_options(
            t_with(
                "view.favorites.modal.delete_value_favorites",
                &[("value", items.len().to_string())],
                cx,
            )
            .to_string(),
            t("view.favorites.modal.this_action_cannot_be_undone", cx).to_string(),
            t("common.actions.delete", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _window, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.run_bulk_remove(items, cx));
                }
            },
            window,
            cx,
        );
    }

    fn run_bulk_remove(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let input = match bulk::bulk_remove_input(&items, self.kind) {
            Ok(input) => input,
            Err(message) => {
                toast(ToastKind::Error, message, cx);
                return;
            }
        };
        self.busy = true;
        cx.notify();
        let count = items.len();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let output = h
                        .remove_favorite_selection(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(output).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.busy = false;
                match result {
                    Ok(output) => {
                        let removed = bulk::bulk_remove_successful_keys(&output);
                        Rc::make_mut(&mut page.selected).retain(|k| !removed.contains(k));
                        let count_of =
                            |key: &str| output.get(key).and_then(Value::as_u64).unwrap_or_default();
                        let (succeeded, failed) = (count_of("succeeded"), count_of("failed"));
                        if failed == 0 {
                            toast(
                                ToastKind::Success,
                                t("view.favorite.success.selected_favorites_removed", cx),
                                cx,
                            );
                        } else {
                            toast(
                                ToastKind::Error,
                                t_with(
                                    "view.favorites.dynamic.removed_value_value_failed",
                                    &[
                                        ("value", succeeded.to_string()),
                                        ("value2", failed.to_string()),
                                    ],
                                    cx,
                                ),
                                cx,
                            );
                        }
                        page.reload(cx);
                    }
                    Err(message) => {
                        let title = if message.trim().is_empty() {
                            t_with(
                                "view.favorites.dynamic.removed_value_value_failed",
                                &[("value", "0".to_string()), ("value2", count.to_string())],
                                cx,
                            )
                            .to_string()
                        } else {
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Transfer

    /// The groups the selection can be copied to.
    pub(crate) fn copy_targets(&self, selected: &[Item]) -> Vec<GroupView> {
        transfer::copy_targets(
            &self.view.remote_groups,
            &self.view.local_groups,
            self.source,
            &self.group_key,
            selected,
            &self.data.remote_by_entity(),
        )
    }

    /// The groups the selection can be moved to.
    pub(crate) fn move_targets(&self, selected: &[Item]) -> Vec<GroupView> {
        transfer::move_targets(
            &self.view.remote_groups,
            &self.view.local_groups,
            self.source,
            &self.group_key,
            selected,
            &self.data.remote_by_entity(),
        )
    }

    /// `describeFavoriteTransferNotices`.
    fn transfer_notices(summary: &transfer::StatusSummary, cx: &gpui::App) -> Vec<String> {
        let mut notices = Vec::new();
        let mut add = |key: &str, count: usize, extra: Option<&str>| {
            if count == 0 {
                return;
            }
            let mut params = vec![("value", count.to_string())];
            if let Some(extra) = extra {
                params.push(("value2", extra.to_string()));
            }
            notices.push(t_with(key, &params, cx).to_string());
        };
        add(
            "view.favorites.dynamic.restored_value_to_source_after_failed_move",
            summary.restored_to_source,
            None,
        );
        add(
            "view.favorites.dynamic.saved_value_to_local_fallback_group",
            summary.saved_to_local_fallback,
            Some(RECOVERED_GROUP_NAME),
        );
        add(
            "view.favorites.dynamic.target_added_value_source_delete_failed",
            summary.target_added_source_delete_failed,
            None,
        );
        add(
            "view.favorites.dynamic.skipped_value_already_present",
            summary.skipped_already_present,
            None,
        );
        notices
    }

    /// `bulkTransferSelection`.
    pub(crate) fn transfer_selection(
        &mut self,
        target: GroupView,
        mode: Mode,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected_items();
        if selected.is_empty() || self.busy {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let batches: Vec<Value> = transfer::group_by_source_group(&selected)
            .iter()
            .map(|batch| {
                let source = transfer::resolve_source_group(
                    &batch[0],
                    &self.view.remote_groups,
                    &self.view.local_groups,
                );
                transfer::transfer_input(self.kind, mode, &source, &target, batch)
            })
            .collect();
        self.busy = true;
        cx.notify();
        let total = selected.len();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(json!({ "batches": batches }))
                        .map_err(|e| e.to_string())?;
                    let output = h
                        .transfer_favorite_selection(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(output).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.busy = false;
                let output = result.unwrap_or_else(|message| {
                    json!({
                        "total": total, "succeeded": 0, "failed": total,
                        "items": [], "lastError": (!message.trim().is_empty()).then_some(message),
                    })
                });
                page.finish_transfer(&output, &selected, mode, cx);
                page.reload(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_transfer(
        &mut self,
        output: &Value,
        selected: &[Item],
        mode: Mode,
        cx: &mut Context<Self>,
    ) {
        let count_of =
            |key: &str| output.get(key).and_then(Value::as_u64).unwrap_or_default() as usize;
        let (succeeded, failed) = (count_of("succeeded"), count_of("failed"));
        let results: Vec<transfer::TransferResult> = output
            .get("items")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .map(transfer::TransferResult::from_value)
                    .collect()
            })
            .unwrap_or_default();
        if succeeded > 0 {
            let done: HashSet<String> = transfer::successful_keys(&results).into_iter().collect();
            Rc::make_mut(&mut self.selected).retain(|k| !done.contains(k));
        }
        let summary = transfer::summarize(&results);
        let notices = Self::transfer_notices(&summary, cx);
        let notice_description = notices.join("\n");
        let key = match mode {
            Mode::Copy => "view.favorites.dynamic.copied_value_favorites",
            Mode::Move => "view.favorites.dynamic.moved_value_favorites",
        };
        let success = t_with(key, &[("value", summary.succeeded.to_string())], cx);
        if failed == 0 && notices.is_empty() {
            toast(ToastKind::Success, success, cx);
            return;
        }
        if failed == 0 {
            toast_with_description(ToastKind::Warning, success, &notice_description, cx);
            return;
        }
        let fallback = output
            .get("lastError")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                t("view.favorites.toast.failed_to_move_selected_favorites", cx).to_string()
            });
        let failures: Vec<transfer::TransferResult> = results
            .iter()
            .filter(|r| r.status == "failed")
            .cloned()
            .collect();
        let failure_description = transfer::failure_description(&failures, selected, &fallback, 3);
        let description = [notice_description, failure_description]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let title = t_with(
            "view.favorites.dynamic.transferred_value_value_failed",
            &[
                ("value", succeeded.to_string()),
                ("value2", failed.to_string()),
            ],
            cx,
        );
        toast_with_description(ToastKind::Error, title, &description, cx);
    }

    /// `handleCopyIds`: the selected ids, one per line.
    pub(crate) fn copy_ids(&mut self, cx: &mut Context<Self>) {
        let items = self.selected_items();
        if items.is_empty() {
            return;
        }
        let text: String = items.iter().map(|i| format!("{}\n", i.id)).collect();
        actions::copy_text(
            &text,
            t("view.favorite.success.copied_selected_favorite_ids", cx),
            cx,
        );
    }

    // ------------------------------------------------------------ Remote groups

    /// `handleRemoteGroupRename`.
    pub(crate) fn rename_remote_group(
        &mut self,
        group: GroupView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = Prompt {
            title: t("view.favorites.modal.change_favorite_group_name", cx).to_string(),
            description: t("view.favorites.modal.enter_the_new_display_name", cx).to_string(),
            input_value: if group.label.is_empty() {
                group.name.clone()
            } else {
                group.label.clone()
            },
            confirm_text: t("view.favorites.modal.change", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
        };
        let page = cx.weak_entity();
        prompt(
            options,
            move |value, _window, cx| {
                let Some(value) = value else { return };
                let name = value.trim().to_string();
                if name.is_empty() || name == group.label {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    page.save_remote_group(group, Some(name), None, cx)
                });
            },
            window,
            cx,
        );
    }

    /// `handleRemoteGroupVisibility`.
    pub(crate) fn set_group_visibility(
        &mut self,
        group: GroupView,
        visibility: &str,
        cx: &mut Context<Self>,
    ) {
        if group.visibility == visibility {
            return;
        }
        let visibility = match visibility {
            "public" => FavoriteGroupVisibility::Public,
            "friends" => FavoriteGroupVisibility::Friends,
            _ => FavoriteGroupVisibility::Private,
        };
        self.save_remote_group(group, None, Some(visibility), cx);
    }

    fn save_remote_group(
        &mut self,
        group: GroupView,
        display_name: Option<String>,
        visibility: Option<FavoriteGroupVisibility>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let renaming = display_name.is_some();
        let input_kind = favorite_type(self.kind, &group);
        let name = group.name;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .favorite_group_save_remote(FavoriteRemoteGroupSaveInput {
                            kind: input_kind,
                            group: name,
                            display_name,
                            visibility,
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    check_response(&response)
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => {
                    let key = if renaming {
                        "view.favorite.label.favorite_group_renamed"
                    } else {
                        "view.favorite.label.group_visibility_changed"
                    };
                    toast(ToastKind::Success, t(key, cx), cx);
                    page.load_remote(cx);
                }
                Err(message) => {
                    let fallback = if renaming {
                        "view.favorites.toast.failed_to_rename_favorite_group"
                    } else {
                        "view.favorites.toast.failed_to_change_group_visibility"
                    };
                    let title = error_title(&message, fallback, cx);
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    /// `handleRemoteGroupClear`: confirm, then clear the group.
    pub(crate) fn clear_remote_group(
        &mut self,
        group: GroupView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = confirm_options(
            t("view.favorites.modal.clear_favorite_group", cx).to_string(),
            t(
                "view.favorites.modal.remove_all_favorites_from_this_group",
                cx,
            )
            .to_string(),
            t("common.actions.clear", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _window, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.run_clear_remote(group, cx));
                }
            },
            window,
            cx,
        );
    }

    fn run_clear_remote(&mut self, group: GroupView, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let input_kind = favorite_type(self.kind, &group);
        let name = group.name;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .favorite_group_clear_remote(FavoriteRemoteGroupClearInput {
                            kind: input_kind,
                            group: name,
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    check_response(&response)
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => {
                    toast(
                        ToastKind::Success,
                        t("view.favorite.success.favorite_group_cleared", cx),
                        cx,
                    );
                    page.reload(cx);
                }
                Err(message) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_clear_favorite_group",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Local groups

    fn local_group_exists(&self, name: &str, except: Option<i64>) -> bool {
        self.data
            .local_groups
            .iter()
            .any(|(id, n)| Some(*id) != except && n.trim() == name)
    }

    /// `handleRenameLocalGroup`.
    pub(crate) fn rename_local_group(
        &mut self,
        group: GroupView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(group_id) = group.key.trim().parse::<i64>() else {
            return;
        };
        let options = Prompt {
            title: t("view.favorites.modal.rename_local_favorite_group", cx).to_string(),
            description: t("view.favorites.modal.enter_the_new_local_group_name", cx).to_string(),
            input_value: group.label.clone(),
            confirm_text: t("common.actions.save", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
        };
        let page = cx.weak_entity();
        prompt(
            options,
            move |value, _window, cx| {
                let Some(value) = value else { return };
                let name = value.trim().to_string();
                if name.is_empty() || name == group.label {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    if page.local_group_exists(&name, Some(group_id)) {
                        toast(
                            ToastKind::Error,
                            t_with(
                                "view.favorites.dynamic.local_group_value_already_exists",
                                &[("value", name)],
                                cx,
                            ),
                            cx,
                        );
                        return;
                    }
                    page.run_rename_local(group_id, name, cx);
                });
            },
            window,
            cx,
        );
    }

    fn run_rename_local(&mut self, group_id: i64, name: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.favorite_local_group_rename(kind.entity_kind(), group_id, name)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => {
                    toast(
                        ToastKind::Success,
                        t("view.favorite.label.local_favorite_group_renamed", cx),
                        cx,
                    );
                    page.reload(cx);
                }
                Err(message) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_rename_local_favorite_group",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    /// `handleDeleteLocalGroup`.
    pub(crate) fn delete_local_group(
        &mut self,
        group: GroupView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(group_id) = group.key.trim().parse::<i64>() else {
            return;
        };
        let options = confirm_options(
            t("view.favorites.modal.delete_local_favorite_group", cx).to_string(),
            t_with(
                "view.favorites.modal.delete_value",
                &[("value", group.label)],
                cx,
            )
            .to_string(),
            t("common.actions.delete", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _window, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.run_delete_local(group_id, cx));
                }
            },
            window,
            cx,
        );
    }

    fn run_delete_local(&mut self, group_id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.favorite_local_group_delete(kind.entity_kind(), group_id)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => {
                    if page.source == Source::Local && page.group_key == group_id.to_string() {
                        page.group_key.clear();
                    }
                    toast(
                        ToastKind::Success,
                        t("view.favorite.success.local_favorite_group_deleted", cx),
                        cx,
                    );
                    page.reload(cx);
                }
                Err(message) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_delete_local_favorite_group",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    /// Opens the new-group field.
    pub(crate) fn start_create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating_group = true;
        self.new_group
            .update(cx, |s, cx| s.set_value("", window, cx));
        let focus = self.new_group.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Enter in the new-group field: creates the group.
    pub(crate) fn confirm_create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.creating_group {
            return;
        }
        let name = self.new_group.read(cx).value().trim().to_string();
        self.creating_group = false;
        self.new_group
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
        if name.is_empty() {
            return;
        }
        if self.local_group_exists(&name, None) {
            toast(
                ToastKind::Error,
                t_with(
                    "view.favorites.dynamic.local_group_value_already_exists",
                    &[("value", name)],
                    cx,
                ),
                cx,
            );
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.favorite_local_group_create(kind.entity_kind(), name)
                        .map(|g| g.id)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(id) => {
                    page.restore = Some((Source::Local, id.to_string()));
                    page.restore_pending = true;
                    page.reload(cx);
                }
                Err(message) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_create_local_favorite_group",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    /// Escape in the new-group field.
    pub(crate) fn cancel_create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating_group = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The new-group field lost focus: text confirms, empty cancels.
    pub(crate) fn blur_create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.creating_group {
            return;
        }
        if self.new_group.read(cx).value().trim().is_empty() {
            self.creating_group = false;
            cx.notify();
        } else {
            self.confirm_create_group(window, cx);
        }
    }

    /// The local groups were dragged into a new order.
    pub(crate) fn on_rail_drag_end(&mut self, end: &DragEnd, cx: &mut Context<Self>) {
        let ids: Vec<SharedString> = self
            .data
            .local_groups
            .iter()
            .map(|(id, _)| SharedString::from(id.to_string()))
            .collect();
        let Some((from, to)) = end.moved(&ids) else {
            return;
        };
        array_move(&mut self.data.local_groups, from, to);
        self.rebuild(cx);
        let order: Vec<i64> = self.data.local_groups.iter().map(|(id, _)| *id).collect();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.favorite_local_group_reorder(kind.entity_kind(), order)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => page.order_saved(),
                Err(message) => {
                    let title =
                        error_title(&message, "view.favorites.toast.failed_to_save_order", cx);
                    toast(ToastKind::Error, title, cx);
                    page.load_local(cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Custom order

    /// The ids of the cards in the grid, in order.
    fn content_ids(&self) -> Vec<String> {
        self.content.iter().map(|i| i.id.clone()).collect()
    }

    /// A card was dragged to a new place (order editing).
    pub(crate) fn on_card_drag_end(&mut self, end: &DragEnd, cx: &mut Context<Self>) {
        if !self.order_editing() {
            return;
        }
        let keys: Vec<SharedString> = self
            .content
            .iter()
            .map(|i| SharedString::from(i.key.clone()))
            .collect();
        let Some((from, to)) = end.moved(&keys) else {
            return;
        };
        let mut ids = self.content_ids();
        array_move(&mut ids, from, to);
        self.save_order(ids, cx);
    }

    /// `moveFavoritesToEdge` for the selection.
    pub(crate) fn move_selection_to_edge(&mut self, top: bool, cx: &mut Context<Self>) {
        if !self.can_save_order() || self.selected.is_empty() {
            return;
        }
        let picked: HashSet<String> = self.selected_items().into_iter().map(|i| i.id).collect();
        let ids = bulk::move_to_edge(&self.content_ids(), &picked, top);
        self.save_order(ids, cx);
    }

    /// `saveCustomOrder`: keeps the order at once and stores it.
    fn save_order(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Ok(group_id) = self.group_key.trim().parse::<i64>() else {
            return;
        };
        self.data
            .custom_order
            .insert(self.group_key.clone(), ids.clone());
        self.rebuild(cx);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.favorite_local_reorder(kind.entity_kind(), group_id, ids)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => page.order_saved(),
                Err(message) => {
                    let title =
                        error_title(&message, "view.favorites.toast.failed_to_save_order", cx);
                    toast(ToastKind::Error, title, cx);
                    page.load_custom_order(cx);
                }
            });
        })
        .detach();
    }

    /// Tells the other view of the favourites to read the order again.
    fn order_saved(&mut self) {
        crate::revisions::storage_written(super::ORDER_REVISION_KEY);
        self.order_seen.mark();
    }

    /// The order button: edits the custom order, or leaves it.
    pub(crate) fn toggle_order_editing(&mut self, cx: &mut Context<Self>) {
        if !self.can_save_order() {
            return;
        }
        self.editing_order = !self.editing_order;
        cx.notify();
    }

    // ------------------------------------------------------------ Avatar history

    /// `handleAvatarHistoryClear`.
    pub(crate) fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = confirm_options(
            t("view.favorites.modal.clear_avatar_history", cx).to_string(),
            t("view.favorites.modal.clear_local_avatar_history", cx).to_string(),
            t("common.actions.clear", cx).to_string(),
            cx,
        );
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _window, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.run_clear_history(cx));
                }
            },
            window,
            cx,
        );
    }

    fn run_clear_history(&mut self, cx: &mut Context<Self>) {
        let (backend, user_id) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let Some(backend) = backend else { return };
        cx.spawn(async move |this, cx| {
            let cleared_for = user_id.clone();
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .avatar_history_clear(user_id)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| match result {
                Ok(()) => {
                    // Not another user's history, if the account changed.
                    if page.history_is_for(&cleared_for) {
                        // A load in flight may have read the old entries.
                        page.drop_history_loads();
                        page.data.avatar_history.clear();
                        if page.source == Source::History {
                            page.group_key.clear();
                        }
                        page.rebuild(cx);
                    }
                    // The other view of this page reads it again.
                    crate::revisions::bump(crate::revisions::Topic::Avatars, cx);
                    toast(
                        ToastKind::Success,
                        t("view.favorite.success.avatar_history_cleared", cx),
                        cx,
                    );
                }
                Err(message) => {
                    let title = error_title(
                        &message,
                        "view.favorites.toast.failed_to_clear_avatar_history",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Card actions

    /// `selectAvatar`: wears the avatar.
    pub(crate) fn select_avatar(&mut self, avatar_id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let outcome = h
                        .avatars()
                        .select(avatar_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    check_response(&outcome.response)?;
                    if !outcome.applied {
                        return Ok(false);
                    }
                    let user: Value =
                        serde_json::from_str(&outcome.response.data).unwrap_or(Value::Null);
                    if user
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .is_empty()
                    {
                        return Err(
                            "VRChat avatar selection returned an invalid current user.".to_string()
                        );
                    }
                    Ok(true)
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |_, cx| match result {
                Ok(true) => toast(
                    ToastKind::Success,
                    t("view.favorite.success.avatar_selected", cx),
                    cx,
                ),
                Ok(false) => {}
                Err(message) => {
                    let title =
                        error_title(&message, "view.favorites.toast.failed_to_select_avatar", cx);
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    }

    /// `copy VRCX share link`: the world's also registers the share.
    pub(crate) fn copy_share_link(&mut self, item: &Item, cx: &mut Context<Self>) {
        let (entity, scope) = match self.kind {
            Kind::World => ("world", "dialog.world"),
            Kind::Avatar => ("avatar", "dialog.avatar"),
            Kind::Friend => return,
        };
        let url = format!("https://open.vrcx-0.dev/{entity}/{}", item.id);
        let name = if item.title.is_empty() {
            item.id.clone()
        } else {
            item.title.clone()
        };
        let text = t_with(
            &format!("{scope}.info.vrcx_share_text"),
            &[("name", name), ("url", url)],
            cx,
        );
        let success = t_with(
            &format!("{scope}.dynamic.value_copied"),
            &[(
                "value",
                t(&format!("{scope}.info.vrcx_url"), cx).to_string(),
            )],
            cx,
        );
        actions::copy_text(&text, success, cx);
        if self.kind == Kind::World {
            if let Some(backend) = self.session.read(cx).backend.clone() {
                let id = item.id.clone();
                cx.spawn(async move |_, _| {
                    backend
                        .call_async(move |h| async move { h.register_world_open_share(id).await })
                        .await;
                })
                .detach();
            }
        }
    }

    /// The Import button.
    pub(crate) fn open_import(&self, window: &mut Window, cx: &mut Context<Self>) {
        actions::navigate(format!("favorite-import-{}", self.kind.key()), window, cx);
    }

    /// `view.favorite.search`: finds more favourites to add.
    pub(crate) fn open_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        // `navigate('/search?tab=${searchTab}')`: friends search the user tab.
        let tab = match self.kind {
            Kind::Friend => "user",
            other => other.key(),
        };
        crate::route_params::navigate_with("search", &[("tab", tab)], window, cx);
    }
}
