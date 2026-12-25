//! What the gallery page does: `useGalleryAssetActions`,
//! `useGalleryInventoryActions` and `useGalleryBulkActions`.

use gpui::{Context, Window};
use serde_json::{json, Value};
use vrcx_0_application::remote::{MediaFileListParams, MediaFileTag};
use vrcx_0_application::social::VrchatCurrentUserUpdateInput;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::model::{
    self, extract_file_id, file_id, file_rows, merge_current_user_media_fields,
    profile_media_file_url, profile_media_update, run_bulk_delete, sort_prints, ListReply,
    ProfileField, Tab,
};
use super::{Favorites, GalleryPage};
use crate::entity::actions::{error_text, toast};
use crate::entity::json::response_json;
use crate::entity::modal::{confirm, Confirm};

/// `GALLERY_FILE_LIST_LIMIT`: `getFileList({ n: 100 })`.
const LIST_LIMIT: i32 = 100;

fn file_tag(tab: Tab) -> Option<MediaFileTag> {
    match tab {
        Tab::Gallery => Some(MediaFileTag::Gallery),
        Tab::Icons => Some(MediaFileTag::Icon),
        Tab::Prints => None,
    }
}

impl GalleryPage {
    /// A new sign-in: the lists start over and load again
    /// (`useEffect([currentEndpoint, currentUserId])`).
    pub(super) fn reset_for_target(&mut self, cx: &mut Context<Self>) {
        self.assets = Default::default();
        self.loading = [false; 3];
        self.selections = Default::default();
        self.profile = None;
        self.profile_error.clear();
        self.profile_loading = false;
        self.mutating.clear();
        self.favorite_mutating.clear();
        self.favorites = Favorites::default();
        if self.target.is_some() {
            self.refresh_all(cx);
            self.load_favorites(cx);
        }
        cx.notify();
    }

    /// `refreshTab`.
    pub(super) fn refresh_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.loading[tab.index()] = true;
        let request = self.list_requests[tab.index()].begin();
        cx.notify();
        let user_id = target.0.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<Value>, String> = backend
                .call_async(move |h| async move {
                    let remote = h.vrchat_remote();
                    match file_tag(tab) {
                        Some(tag) => {
                            let response = remote
                                .media_files(MediaFileListParams {
                                    n: Some(LIST_LIMIT),
                                    tag: Some(tag),
                                    ..Default::default()
                                })
                                .await
                                .map_err(|e| e.to_string())?;
                            let json = response_json(&response, "")?;
                            Ok(file_rows(&json))
                        }
                        None => {
                            let response = remote
                                .prints(user_id, LIST_LIMIT)
                                .await
                                .map_err(|e| e.to_string())?;
                            let json = response_json(&response, "")?;
                            let mut rows = json.as_array().cloned().unwrap_or_default();
                            sort_prints(&mut rows);
                            Ok(rows)
                        }
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if !page.is_current(&target, cx) {
                    return;
                }
                let reply = page.list_requests[tab.index()].reply(request);
                if reply == ListReply::Superseded {
                    return;
                }
                page.loading[tab.index()] = false;
                if reply == ListReply::Outdated {
                    page.refresh_tab(tab, cx);
                    return;
                }
                match result {
                    Ok(rows) => {
                        page.assets[tab.index()] = rows;
                        page.retain_selection(tab);
                    }
                    Err(error) => {
                        let title = if !error.is_empty() {
                            error
                        } else if tab == Tab::Prints {
                            t("view.tools.toast.failed_to_load_prints", cx).to_string()
                        } else {
                            t_with(
                                "view.tools.toast.failed_to_load_value",
                                &[("value", tab.key().to_string())],
                                cx,
                            )
                            .to_string()
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `refreshAll` (the file tabs and the prints) and the media profile.
    pub(super) fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.visit.mark();
        for tab in model::TAB_ORDER {
            self.refresh_tab(tab, cx);
        }
        self.refresh_profile(cx);
    }

    /// `useGalleryRuntimeState`'s `getUserAppearanceProfile({ asSelf })`.
    pub(super) fn refresh_profile(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.profile_loading = self.profile.is_none();
        self.profile_request += 1;
        let request = self.profile_request;
        cx.notify();
        let user_id = target.0.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .user_profile(user_id, true)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if !page.is_current(&target, cx) || page.profile_request != request {
                    return;
                }
                page.profile_loading = false;
                match result {
                    Ok(profile) => {
                        page.profile = Some(if profile.is_object() {
                            profile
                        } else {
                            json!({})
                        });
                        page.profile_error.clear();
                    }
                    // A failed reload keeps what is shown.
                    Err(error) if page.profile.is_none() => page.profile_error = error,
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `getPrintFavorites` into the favourites state.
    pub(super) fn load_favorites(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.favorites_request += 1;
        let request = self.favorites_request;
        cx.spawn(async move |this, cx| {
            let state = backend
                .call(|h| h.media().print_favorites().ok().map(Favorites::from_state))
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                let newest = page.favorites_request == request;
                if let Some(state) = state.filter(|_| newest && page.is_current(&target, cx)) {
                    page.favorites = state;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `deleteFileAsset`.
    pub(super) fn delete_file(
        &mut self,
        tab: Tab,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.trim().to_string();
        let Some(target) = self.target.clone().filter(|_| !id.is_empty()) else {
            return;
        };
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "view.tools.modal.delete_value_item",
                &[("value", tab.key().to_string())],
                cx,
            )
            .to_string(),
            description: id.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_delete_file(tab, id, target, cx));
            },
            window,
            cx,
        );
    }

    fn run_delete_file(
        &mut self,
        tab: Tab,
        id: String,
        target: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(&target, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!("{}:{id}", tab.key());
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
                    page.changed_here(cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(()) => {
                            page.remove_asset(tab, &id);
                            toast(
                                ToastKind::Success,
                                t("view.tools.success.media_item_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            toast(
                                ToastKind::Error,
                                error_text(
                                    &error,
                                    "view.tools.toast.failed_to_delete_media_item",
                                    cx,
                                ),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `deletePrint`.
    pub(super) fn delete_print(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.trim().to_string();
        let Some(target) = self.target.clone().filter(|_| !id.is_empty()) else {
            return;
        };
        let options = Confirm {
            details: String::new(),
            title: t("view.tools.modal.delete_print", cx).to_string(),
            description: id.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_delete_print(id, target, cx));
            },
            window,
            cx,
        );
    }

    fn run_delete_print(&mut self, id: String, target: (String, String), cx: &mut Context<Self>) {
        if !self.is_current(&target, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!("prints:{id}");
        self.mutating = key.clone();
        cx.notify();
        let print = id.clone();
        cx.spawn(async move |this, cx| {
            // The print goes, then its favourite mark.
            let result: Result<Option<Favorites>, String> = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .delete_print(print.clone())
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")?;
                    Ok(h.media()
                        .set_print_favorite(&print, false)
                        .ok()
                        .map(Favorites::from_state))
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if result.is_ok() {
                    page.changed_here(cx);
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(state) => {
                            page.favorites_request += 1;
                            page.remove_asset(Tab::Prints, &id);
                            match state {
                                Some(state) => page.favorites = state,
                                None => page.favorites.ids.retain(|f| f != &id),
                            }
                            toast(
                                ToastKind::Success,
                                t("view.tools.success.print_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            toast(
                                ToastKind::Error,
                                error_text(&error, "view.tools.toast.failed_to_delete_print", cx),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setProfileField`: the banner or the profile icon, or `""` to clear.
    pub(super) fn set_profile_field(
        &mut self,
        field: ProfileField,
        file: String,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target.clone() else {
            toast(
                ToastKind::Error,
                t("view.tools.empty.no_current_user_is_available", cx),
                cx,
            );
            return;
        };
        let file = file.trim().to_string();
        let endpoint = self.session.read(cx).endpoint.clone();
        let next = profile_media_file_url(&endpoint, &file);
        if let Some(profile) = &self.profile {
            let current = profile
                .get(field.url_field())
                .and_then(Value::as_str)
                .unwrap_or("");
            if file == extract_file_id(current) {
                return;
            }
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = format!(
            "{}:{}",
            field.key(),
            if file.is_empty() { "clear" } else { &file }
        );
        self.mutating = key.clone();
        cx.notify();
        let params = profile_media_update(field, &next);
        let user_id = target.0.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<Value, String> = backend
                .call_async(move |h| async move {
                    let input: VrchatCurrentUserUpdateInput =
                        serde_json::from_value(json!({ "params": params }))
                            .map_err(|e| e.to_string())?;
                    let response = h
                        .current_user_mutations()
                        .update_user(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")?;
                    let response = h
                        .vrchat_remote()
                        .user_profile(user_id, true)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.mutating == key {
                    page.mutating.clear();
                }
                if page.is_current(&target, cx) {
                    match result {
                        Ok(profile) => {
                            let merged = profile.clone();
                            page.session.update(cx, |s, cx| {
                                merge_current_user_media_fields(&mut s.current_user, &merged);
                                cx.notify();
                            });
                            // An older read of the profile must not undo it.
                            page.profile_request += 1;
                            page.profile_loading = false;
                            page.profile = Some(profile);
                            page.profile_error.clear();
                            let key = match field {
                                ProfileField::UserIcon => "message.gallery.profile_icon_changed",
                                ProfileField::Banner => "message.gallery.profile_pic_changed",
                            };
                            toast(ToastKind::Success, t(key, cx), cx);
                        }
                        Err(error) => {
                            toast(
                                ToastKind::Error,
                                error_text(
                                    &error,
                                    "view.tools.toast.failed_to_update_profile_media",
                                    cx,
                                ),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleFavoriteToggle`.
    pub(super) fn toggle_favorite(&mut self, id: String, favorite: bool, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.favorite_mutating = id.clone();
        cx.notify();
        let print = id.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<Favorites, String> = backend
                .call(move |h| {
                    h.media()
                        .set_print_favorite(&print, favorite)
                        .map(Favorites::from_state)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                if page.favorite_mutating == id {
                    page.favorite_mutating.clear();
                }
                match result {
                    Ok(state) => {
                        let kept = state.ids.contains(&id);
                        let max = state.max;
                        if page.is_current(&target, cx) {
                            page.favorites_request += 1;
                            page.favorites = state;
                        }
                        page.changed_here(cx);
                        if favorite && !kept {
                            toast(
                                ToastKind::Error,
                                t_with(
                                    "view.tools.prints_favorites.favorite_limit_toast",
                                    &[("max", max.to_string())],
                                    cx,
                                ),
                                cx,
                            );
                        } else {
                            toast(
                                ToastKind::Success,
                                t(
                                    if favorite {
                                        "view.tools.prints_favorites.favorited_toast"
                                    } else {
                                        "view.tools.prints_favorites.unfavorited_toast"
                                    },
                                    cx,
                                ),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        toast(
                            ToastKind::Error,
                            error_text(
                                &error,
                                "view.tools.toast.failed_to_update_print_favorite",
                                cx,
                            ),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setFavoriteSelection`.
    pub(super) fn bulk_favorite(
        &mut self,
        ids: Vec<String>,
        favorite: bool,
        cx: &mut Context<Self>,
    ) {
        if self.bulk_running || ids.is_empty() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.bulk_running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<(Favorites, u32, u32), String> = backend
                .call(move |h| {
                    h.media()
                        .set_print_favorites(&ids, favorite)
                        .map(|r| (Favorites::from_state(r.state), r.applied, r.skipped))
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |page, cx| {
                page.bulk_running = false;
                match result {
                    Ok((state, applied, skipped)) => {
                        let max = state.max;
                        if page.is_current(&target, cx) {
                            page.favorites_request += 1;
                            page.favorites = state;
                        }
                        page.changed_here(cx);
                        if skipped > 0 {
                            toast(
                                ToastKind::Warning,
                                t_with(
                                    "view.tools.gallery_selection.favorite_skipped_toast",
                                    &[("count", skipped.to_string()), ("max", max.to_string())],
                                    cx,
                                ),
                                cx,
                            );
                        } else {
                            toast(
                                ToastKind::Success,
                                t_with(
                                    if favorite {
                                        "view.tools.gallery_selection.favorited_toast"
                                    } else {
                                        "view.tools.gallery_selection.unfavorited_toast"
                                    },
                                    &[("count", applied.to_string())],
                                    cx,
                                ),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        toast(
                            ToastKind::Error,
                            error_text(
                                &error,
                                "view.tools.toast.failed_to_update_print_favorite",
                                cx,
                            ),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `deleteSelection`: confirms, then deletes the assets one by one with
    /// the progress in the selection bar (and its Cancel).
    pub(super) fn bulk_delete(
        &mut self,
        tab: Tab,
        ids: Vec<String>,
        locked: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bulk_running || ids.is_empty() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "view.tools.gallery_selection.confirm_delete_title",
                &[("count", ids.len().to_string())],
                cx,
            )
            .to_string(),
            description: if locked > 0 {
                t_with(
                    "view.tools.gallery_selection.confirm_delete_locked",
                    &[("count", locked.to_string())],
                    cx,
                )
                .to_string()
            } else {
                t("view.favorites.modal.this_action_cannot_be_undone", cx).to_string()
            },
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| page.run_bulk_delete(tab, ids, target, cx));
            },
            window,
            cx,
        );
    }

    fn run_bulk_delete(
        &mut self,
        tab: Tab,
        ids: Vec<String>,
        target: (String, String),
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(&target, cx) || self.bulk_running {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.bulk_running = true;
        self.bulk_cancel.set(false);
        self.bulk_progress = Some((0, ids.len()));
        cx.notify();
        let total = ids.len();
        cx.spawn(async move |this, cx| {
            let cancelled = this
                .update(cx, |page, _| page.bulk_cancel.clone())
                .unwrap_or_default();
            let outcome = {
                let delete = |id: String| {
                    let backend = backend.clone();
                    async move {
                        backend
                            .call_async(move |h| async move {
                                let remote = h.vrchat_remote();
                                let response = if tab == Tab::Prints {
                                    remote.delete_print(id).await
                                } else {
                                    remote.delete_media_file(id).await
                                }
                                .map_err(|e| e.to_string())?;
                                response_json(&response, "").map(|_| ())
                            })
                            .await
                            .unwrap_or_else(|| Err(String::new()))
                    }
                };
                // The callbacks reach the page through the async context, so
                // they queue their updates and the loop applies them.
                let mut deleted_ids: Vec<String> = Vec::new();
                let mut done = 0usize;
                let mut outcome = model::BulkOutcome::default();
                let mut remaining = ids.as_slice();
                // One asset per run so the page can show each step.
                while let Some((first, rest)) = remaining.split_first() {
                    remaining = rest;
                    let valid = this
                        .update(cx, |page, cx| page.is_current(&target, cx))
                        .unwrap_or(false);
                    let step = run_bulk_delete(
                        std::slice::from_ref(first),
                        &delete,
                        || cancelled.get(),
                        || valid,
                        |id| deleted_ids.push(id.to_string()),
                        |_| {},
                    )
                    .await;
                    outcome.deleted += step.deleted;
                    outcome.failed += step.failed;
                    if !step.last_error.is_empty() {
                        outcome.last_error = step.last_error;
                    }
                    let stop = step.cancelled || !valid;
                    if !stop {
                        done += 1;
                    }
                    // Cancel can land while a delete is in flight: what it
                    // deleted leaves the grid before the loop stops.
                    let finished = std::mem::take(&mut deleted_ids);
                    let _ = this.update(cx, |page, cx| {
                        for id in &finished {
                            page.remove_asset(tab, id);
                        }
                        page.bulk_progress = Some((done, total));
                        cx.notify();
                    });
                    if stop {
                        outcome.cancelled = step.cancelled;
                        break;
                    }
                }
                outcome
            };
            let _ = this.update(cx, |page, cx| {
                page.bulk_running = false;
                page.bulk_progress = None;
                if outcome.deleted > 0 {
                    page.favorites_request += 1;
                    page.changed_here(cx);
                }
                let scoped = page.is_current(&target, cx);
                if outcome.cancelled {
                    toast(
                        ToastKind::Warning,
                        t_with(
                            "view.tools.gallery_selection.delete_cancelled_toast",
                            &[("count", outcome.deleted.to_string())],
                            cx,
                        ),
                        cx,
                    );
                } else if outcome.failed > 0 {
                    toast(
                        ToastKind::Error,
                        t_with(
                            "view.tools.gallery_selection.delete_partial_toast",
                            &[
                                ("failed", outcome.failed.to_string()),
                                ("succeeded", outcome.deleted.to_string()),
                                ("reason", outcome.last_error.clone()),
                            ],
                            cx,
                        ),
                        cx,
                    );
                } else if scoped {
                    toast(
                        ToastKind::Success,
                        t_with(
                            "view.tools.gallery_selection.deleted_toast",
                            &[("count", outcome.deleted.to_string())],
                            cx,
                        ),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `removeAsset`.
    pub(super) fn remove_asset(&mut self, tab: Tab, id: &str) {
        self.list_requests[tab.index()].rows_changed();
        self.assets[tab.index()].retain(|row| file_id(row) != id);
        self.retain_selection(tab);
    }

    /// The selection keeps only what is still listed.
    pub(super) fn retain_selection(&mut self, tab: Tab) {
        let keys = self.visible_keys(tab);
        self.selections[tab.index()].retain_available(&keys);
    }
}
