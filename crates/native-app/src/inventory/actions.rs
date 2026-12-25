//! What the page does: `useInventoryPageState`'s loading, deleting,
//! archiving, bundle consuming, profile decoration equipping and reward
//! redeeming, and `startInventoryBundleWatch`.

use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Window};
use serde_json::Value;
use vrcx_0_application::media::InventoryItemsCollectInput;
use vrcx_0_application::remote::{
    InventoryItemUpdateRequest, InventoryListParams, InventoryOrder, MediaFileListParams,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{
    bundle_ids_of, inventory_rows, merge_file_rows, resolve_decoration_mutation, scope_key,
    Category, DecorationAction, Source,
};
use super::InventoryPage;
use crate::entity::actions::{error_text, toast};
use crate::entity::json::response_json;
use crate::entity::modal::{confirm, prompt, Confirm, Prompt};
use crate::gallery::model::{file_id, ListReply};

/// `VRCHAT_API_DEFAULT_PAGE_SIZE`.
const PAGE_SIZE: i32 = 100;
/// `FIRST_CHECK_DELAY_MS`.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(60);
/// `CHECK_INTERVAL_MS`.
const CHECK_INTERVAL: Duration = Duration::from_secs(3 * 60 * 60);

/// Empties a decoration slot of the current user.
fn clear_slot(user: &mut Value, slot: &str) {
    if let Some(user) = user.as_object_mut() {
        user.insert(slot.to_string(), Value::String(String::new()));
    }
}

impl InventoryPage {
    /// A new sign-in: the lists start over and the active tab loads
    /// (`useEffect([currentAuthTargetKey])`), and the bundle watch starts
    /// again.
    pub(super) fn reset_for_target(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        self.loading.clear();
        self.mutating.clear();
        self.decoration_pending = false;
        if self.target.is_some() {
            let tab = self.active_sub_tab();
            self.refresh_scope(self.category, tab, cx);
        }
        self.restart_bundle_watch(cx);
        cx.notify();
    }

    /// `refreshScope`: loads a category's tab.
    pub(super) fn refresh_scope(&mut self, category: Category, tab: usize, cx: &mut Context<Self>) {
        let Some(def) = category.tabs().get(tab) else {
            return;
        };
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = scope_key(category, def);
        self.visit.mark();
        let request = self.requests.entry(key.clone()).or_default().begin();
        self.loading.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<Value>, String> = match def.source {
                Source::Empty => Ok(Vec::new()),
                // `loadInventoryFileRows`.
                Source::File => backend
                    .call_async(move |h| async move {
                        let mut lists = Vec::new();
                        for tag in def.file_tags {
                            let response = h
                                .vrchat_remote()
                                .media_files(MediaFileListParams {
                                    n: Some(PAGE_SIZE),
                                    tag: Some(*tag),
                                    ..Default::default()
                                })
                                .await
                                .map_err(|e| e.to_string())?;
                            let json = response_json(&response, "")?;
                            lists.push(json.as_array().cloned().unwrap_or_default());
                        }
                        Ok(merge_file_rows(lists))
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
                // `loadInventoryRows`.
                Source::Inventory => backend
                    .call_async(move |h| async move {
                        let input: InventoryItemsCollectInput =
                            serde_json::from_value(def.collect_input())
                                .map_err(|e| e.to_string())?;
                        let output = h
                            .media()
                            .collect_inventory_items(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(inventory_rows(
                            output.items.into_iter().map(|item| item.0).collect(),
                        ))
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
            };
            let _ = this.update(cx, |page, cx| {
                if !page.is_current(&target, cx) {
                    return;
                }
                let reply = page.requests.entry(key.clone()).or_default().reply(request);
                if reply == ListReply::Superseded {
                    return;
                }
                if reply == ListReply::Outdated {
                    page.refresh_scope(category, tab, cx);
                    return;
                }
                page.loading.remove(&key);
                match result {
                    Ok(rows) => {
                        page.rows.insert(key, Rc::new(rows));
                    }
                    Err(error) => {
                        let title = error_text(&error, "dialog.inventory.failed_to_load", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rows of a scope without the file.
    fn remove_file_row(&mut self, scope: &str, id: &str) {
        self.requests
            .entry(scope.to_string())
            .or_default()
            .rows_changed();
        if let Some(rows) = self.rows.get_mut(scope) {
            Rc::make_mut(rows).retain(|row| file_id(row) != id);
        }
    }

    /// `deleteFileAsset`: asks first.
    pub(super) fn delete_file(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.trim().to_string();
        let Some(target) = self.target.clone().filter(|_| !id.is_empty()) else {
            return;
        };
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "view.tools.modal.delete_value_item",
                &[("value", self.category.key().to_string())],
                cx,
            )
            .to_string(),
            description: id.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let scope = scope_key(self.category, self.active_tab());
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_delete_file(id, scope, target, cx));
            },
            window,
            cx,
        );
    }

    fn run_delete_file(
        &mut self,
        id: String,
        scope: String,
        target: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(&target, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!("file:{id}");
        self.mutating = key.clone();
        cx.notify();
        let file = id.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .delete_media_file(file)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if result.is_ok() {
                    page.changed_here(true, cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(()) => {
                            page.remove_file_row(&scope, &id);
                            toast(
                                ToastKind::Success,
                                t("view.tools.success.media_item_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            let title = error_text(
                                &error,
                                "view.tools.toast.failed_to_delete_media_item",
                                cx,
                            );
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `archiveInventoryItem`.
    pub(super) fn archive_inventory_item(
        &mut self,
        id: String,
        archived: bool,
        cx: &mut Context<Self>,
    ) {
        let id = id.trim().to_string();
        let Some(target) = self.target.clone().filter(|_| !id.is_empty()) else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!("inventory:{id}");
        self.mutating = key.clone();
        cx.notify();
        let (category, tab) = (self.category, self.active_sub_tab());
        let item = id;
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .update_inventory_item(
                            item,
                            InventoryItemUpdateRequest {
                                is_archived: archived,
                            },
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if result.is_ok() {
                    page.changed_here(false, cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(()) => {
                            toast(
                                ToastKind::Success,
                                t(
                                    if archived {
                                        "dialog.inventory.archived_success"
                                    } else {
                                        "dialog.inventory.unarchived_success"
                                    },
                                    cx,
                                ),
                                cx,
                            );
                            page.refresh_scope(category, tab, cx);
                        }
                        Err(error) => {
                            let title =
                                error_text(&error, "dialog.inventory.failed_to_archive", cx);
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `consumeInventoryBundle`: opens a bundle.
    pub(super) fn consume_inventory_bundle(&mut self, id: String, cx: &mut Context<Self>) {
        let id = id.trim().to_string();
        let Some(target) = self.target.clone().filter(|_| !id.is_empty()) else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!("inventory:{id}");
        self.mutating = key.clone();
        cx.notify();
        let (category, tab) = (self.category, self.active_sub_tab());
        let item = id;
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .consume_inventory_bundle(item)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if result.is_ok() {
                    page.changed_here(false, cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(()) => {
                            toast(
                                ToastKind::Success,
                                t("view.tools.label.inventory_bundle_consumed", cx),
                                cx,
                            );
                            page.refresh_bundles(cx);
                            page.refresh_scope(category, tab, cx);
                        }
                        Err(error) => {
                            let title = error_text(
                                &error,
                                "view.tools.toast.failed_to_consume_inventory_bundle",
                                cx,
                            );
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setProfileDecorationEquipped`: equips the decoration or, when it is
    /// in its slot, unequips it; then the decorations and the current user
    /// load again.
    pub(super) fn set_decoration_equipped(&mut self, item: Value, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(mutation) = resolve_decoration_mutation(&item, &target.0) else {
            return;
        };
        if self.decoration_pending {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.decoration_pending = true;
        let key = format!("inventory:{}", mutation.inventory_id);
        self.mutating = key.clone();
        cx.notify();
        let unequip = mutation.action == DecorationAction::Unequip;
        let slot = mutation.equip_slot.as_str();
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = backend
                .call_async(move |h| async move {
                    let remote = h.vrchat_remote();
                    let response = if unequip {
                        remote.unequip_profile_decoration(mutation.equip_slot).await
                    } else {
                        remote
                            .equip_profile_decoration(mutation.inventory_id, mutation.equip_slot)
                            .await
                    }
                    .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let succeeded = result.is_ok();
            let _ = this.update(cx, |page, cx| {
                if succeeded {
                    page.changed_here(false, cx);
                }
                // The session's decoration fields come from the profile
                // endpoint, which leaves an empty slot out.
                if succeeded && unequip && page.is_current(&target, cx) {
                    page.session.update(cx, |s, cx| {
                        clear_slot(&mut s.current_user, slot);
                        cx.notify();
                    });
                }
                if !page.is_current(&target, cx) {
                    return;
                }
                match result {
                    Ok(()) => {
                        toast(
                            ToastKind::Success,
                            t(
                                if unequip {
                                    "dialog.inventory.unequipped_success"
                                } else {
                                    "dialog.inventory.equipped_success"
                                },
                                cx,
                            ),
                            cx,
                        );
                        // `refreshScope('cosmetics', 'profile-decorations')`.
                        page.refresh_scope(Category::Cosmetics, 0, cx);
                    }
                    Err(error) => {
                        let title = error_text(
                            &error,
                            "dialog.inventory.failed_to_update_profile_decoration",
                            cx,
                        );
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
            if succeeded {
                // `refreshCurrentUser`: the user's new decoration shows.
                let _ = backend
                    .call_async(|h| async move { h.refresh_current_user().await.ok() })
                    .await;
            }
            let _ = this.update(cx, |page, cx| {
                if page.is_current(&target, cx) {
                    page.decoration_pending = false;
                    if page.mutating == key {
                        page.mutating.clear();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `redeemReward`: asks for the code first.
    pub(super) fn redeem_reward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let options = Prompt {
            title: t("prompt.redeem.header", cx).to_string(),
            description: t("prompt.redeem.description", cx).to_string(),
            input_value: String::new(),
            confirm_text: t("prompt.redeem.redeem", cx).to_string(),
            cancel_text: t("prompt.redeem.cancel", cx).to_string(),
        };
        let page = cx.weak_entity();
        prompt(
            options,
            move |code, _, cx| {
                let Some(code) = code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty())
                else {
                    return;
                };
                let _ = page.update(cx, |page, cx| page.run_redeem(code, target, cx));
            },
            window,
            cx,
        );
    }

    fn run_redeem(&mut self, code: String, target: (String, String), cx: &mut Context<Self>) {
        if !self.is_current(&target, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = "inventory:redeem".to_string();
        self.mutating = key.clone();
        cx.notify();
        let (category, tab) = (self.category, self.active_sub_tab());
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .redeem_reward(code)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if result.is_ok() {
                    page.changed_here(false, cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(()) => {
                            toast(ToastKind::Success, t("prompt.redeem.success", cx), cx);
                            page.refresh_scope(category, tab, cx);
                        }
                        Err(error) => {
                            let title =
                                error_text(&error, "view.tools.toast.failed_to_redeem_reward", cx);
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Bundles

    /// `refreshInventoryBundles`: the bundle listing into the store; the
    /// Tools page shows how many are unopened. Failures are ignored.
    pub(super) fn refresh_bundles(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .inventory_items(InventoryListParams {
                            n: Some(PAGE_SIZE),
                            offset: Some(0),
                            types: Some("bundle".into()),
                            order: Some(InventoryOrder::Newest),
                            ..Default::default()
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if let (Ok(json), true) = (result, page.is_current(&target, cx)) {
                    super::model::set_bundles(&target.0, bundle_ids_of(&json));
                    cx.notify();
                    // The nav's inventory dot reads the store.
                    cx.refresh_windows();
                }
            });
        })
        .detach();
    }

    /// `startInventoryBundleWatch`: the first check a minute after signing
    /// in, then every three hours; the store resets with the sign-in.
    fn restart_bundle_watch(&mut self, cx: &mut Context<Self>) {
        self.watch_generation += 1;
        let generation = self.watch_generation;
        super::model::reset_bundles();
        if self.target.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK_DELAY).await;
            loop {
                let alive = this
                    .update(cx, |page, cx| {
                        if page.watch_generation != generation {
                            return false;
                        }
                        page.refresh_bundles(cx);
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
                cx.background_executor().timer(CHECK_INTERVAL).await;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unequipped_slot_is_emptied() {
        let mut user = serde_json::json!({ "iconFrame": "old", "profileEffect": "kept" });
        clear_slot(&mut user, "iconFrame");
        assert_eq!(user["iconFrame"], "");
        assert_eq!(user["profileEffect"], "kept");
        let mut signed_out = Value::Null;
        clear_slot(&mut signed_out, "iconFrame");
        assert!(signed_out.is_null());
    }
}
