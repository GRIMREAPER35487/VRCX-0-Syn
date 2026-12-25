//! The avatar actions (`useMyAvatarsActions.ts`): wear, tags, release
//! status, impostor and the shared `applyAvatarUpdate`.

use serde_json::{json, Value};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use std::rc::Rc;

use gpui::{App, Context, Window};

use super::model::{tag_patch_entries, Action, Avatar, Tag};
use super::{current_avatar_id, tags_dialog, Host, MyAvatarsPage};
use crate::dialogs::avatar::{self as avatar_dialog, Saved};
use crate::entity::actions::error_text;
use crate::entity::actions::toast;
use crate::entity::json::{response_error, response_json, s};
use crate::entity::modal::{confirm, Confirm};

/// `selectCurrentAvatar`: the VRChat call, which must answer with the
/// current user.
async fn select_call(h: Host, avatar_id: String) -> Result<bool, String> {
    let outcome = h
        .avatars()
        .select(avatar_id)
        .await
        .map_err(|e| e.to_string())?;
    let response = &outcome.response;
    if let Some(message) = response_error(
        response.status,
        &response.data,
        "VRChat avatar request failed",
    ) {
        return Err(message);
    }
    if !outcome.applied {
        return Ok(false);
    }
    let user: Value = serde_json::from_str(&outcome.response.data).unwrap_or(Value::Null);
    let id = user.get("id").and_then(Value::as_str).unwrap_or_default();
    if id.is_empty() {
        return Err("VRChat avatar selection returned an invalid current user.".into());
    }
    Ok(true)
}

/// `myAvatarRepository.saveAvatar`: the avatar after the change.
async fn save_call(h: Host, avatar_id: String, params: Value) -> Result<Value, String> {
    let params = serde_json::from_value(params).map_err(|e| e.to_string())?;
    let response = h
        .avatars()
        .save(avatar_id, params)
        .await
        .map_err(|e| e.to_string())?;
    response_json(&response, "VRChat avatar request failed")
}

/// The editors My Avatars opens in the avatar dialog's place.
enum Editor {
    Details,
    ContentTags,
}

impl MyAvatarsPage {
    /// `handleAvatarAction`.
    pub(super) fn handle_action(
        &mut self,
        action: Action,
        avatar: Avatar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Details => super::parts::open_details(&avatar, window, cx),
            Action::Wear => self.wear(avatar, cx),
            Action::ManageTags => tags_dialog::open(cx.weak_entity(), &avatar, window, cx),
            Action::MakePrivate | Action::MakePublic => {
                self.toggle_release_status(avatar, window, cx)
            }
            Action::CreateImpostor => self.create_impostor(avatar, window, cx),
            Action::EditDetails => self.open_editor(avatar, Editor::Details, window, cx),
            Action::ChangeContentTags => self.open_editor(avatar, Editor::ContentTags, window, cx),
            Action::ChangeImage => self.begin_image_upload(avatar, window, cx),
        }
    }

    /// `applyAvatarUpdate` and `setDetail` for an editor's saved avatar, as
    /// the avatar editors call it.
    fn editor_saved(
        &self,
        detail_key: Option<&'static str>,
        only_this: bool,
        cx: &Context<Self>,
    ) -> Saved {
        let page = cx.weak_entity();
        Rc::new(move |avatar: Value, cx: &mut App| {
            let _ = page.update(cx, |p, cx| {
                p.apply_avatar_update(&avatar, cx);
                // The editor bumped just before; with only this avatar
                // changed, the patched row is current.
                if only_this {
                    p.avatars_seen.mark();
                }
                if let Some(key) = detail_key {
                    p.detail = t(key, cx).to_string();
                }
                cx.notify();
            });
        })
    }

    /// `openAvatarEditDetails` and `openAvatarContentTags`: the avatar's
    /// own dialog closes first.
    fn open_editor(
        &mut self,
        avatar: Avatar,
        editor: Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if avatar.id.is_empty() {
            return;
        }
        avatar_dialog::close_active(&avatar.id, window, cx);
        match editor {
            Editor::Details => {
                let saved = self.editor_saved(
                    Some("dialog.avatar.success.avatar_details_updated"),
                    true,
                    cx,
                );
                avatar_dialog::open_details(avatar.raw.clone(), saved, window, cx);
            }
            Editor::ContentTags => {
                // The tag editor can change other avatars too: load again.
                let saved = self.editor_saved(
                    Some("dialog.avatar.success.avatar_content_tags_updated"),
                    false,
                    cx,
                );
                avatar_dialog::open_content_tags(avatar.raw.clone(), saved, window, cx);
            }
        }
    }

    /// `beginAvatarImageUpload`, then `confirmAvatarImageUpload`: the file
    /// picker, the crop dialog and the upload.
    fn begin_image_upload(&mut self, avatar: Avatar, window: &mut Window, cx: &mut Context<Self>) {
        let id = avatar.id.trim().to_string();
        let Some(target) = self.auth_target(cx) else {
            return;
        };
        if id.is_empty() {
            return;
        }
        avatar_dialog::close_active(&id, window, cx);
        let page = cx.weak_entity();
        let set_uploading = |page: gpui::WeakEntity<Self>, id: Option<String>| {
            Rc::new(move |cx: &mut App| {
                let id = id.clone();
                let _ = page.update(cx, |p, cx| {
                    let mut busy = p.busy.borrow_mut();
                    match &id {
                        Some(id) => busy.uploading = id.clone(),
                        None => busy.uploading.clear(),
                    }
                    drop(busy);
                    cx.notify();
                });
            }) as Rc<dyn Fn(&mut App)>
        };
        // The avatar the upload answers with only counts for the session
        // that started it (`isRuntimeAuthTarget`).
        let saved: Saved = {
            let page = page.clone();
            Rc::new(move |avatar: Value, cx: &mut App| {
                let _ = page.update(cx, |p, cx| {
                    if p.auth_target(cx).as_ref() == Some(&target) {
                        p.apply_avatar_update(&avatar, cx);
                        p.avatars_seen.mark();
                    }
                });
            })
        };
        let mut raw = avatar.raw;
        if let Some(map) = raw.as_object_mut() {
            map.entry("id").or_insert(Value::String(id.clone()));
        }
        avatar_dialog::change_image(
            raw,
            set_uploading(page.clone(), Some(id.clone())),
            set_uploading(page, None),
            saved,
            window,
            cx,
        );
    }

    fn set_updating(&mut self, id: &str, cx: &mut Context<Self>) {
        self.busy.borrow_mut().updating = id.to_string();
        cx.notify();
    }

    /// Shows `message` as the page's detail line and as a toast.
    fn announce(&mut self, kind: ToastKind, message: String, cx: &mut Context<Self>) {
        self.detail = message.clone();
        toast(kind, message, cx);
    }

    fn clear_updating(&mut self, id: &str, cx: &mut Context<Self>) {
        {
            let mut busy = self.busy.borrow_mut();
            if busy.updating == id {
                busy.updating.clear();
            }
        }
        cx.notify();
    }

    /// `applyAvatarUpdate`: the saved record over the row, keeping the
    /// local tags and time spent.
    pub(super) fn apply_avatar_update(&mut self, next: &Value, cx: &mut Context<Self>) {
        let id = s(Some(next), "id");
        if id.is_empty() {
            return;
        }
        let mut changed = false;
        for entry in &mut self.avatars {
            if entry.id == id {
                if let Some(merged) = entry.merged(next) {
                    *entry = merged;
                    changed = true;
                }
            }
        }
        if changed {
            self.sync_table(cx);
        }
    }

    /// `wearAvatar`.
    fn wear(&mut self, avatar: Avatar, cx: &mut Context<Self>) {
        let id = avatar.id.trim().to_string();
        let Some(target) = self.auth_target(cx) else {
            return;
        };
        if id.is_empty() || id == current_avatar_id(&self.session, cx) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.set_updating(&id, cx);
        let call_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { select_call(h, call_id).await })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.clear_updating(&id, cx);
                if page.auth_target(cx).as_ref() != Some(&target) {
                    return;
                }
                match result {
                    Ok(true) => {
                        page.detail.clear();
                        let text = t("view.my_avatars.success.avatar_selected", cx);
                        toast(ToastKind::Success, text, cx);
                    }
                    Ok(false) => {}
                    Err(e) => {
                        let message =
                            error_text(&e, "view.my_avatars.toast.failed_to_select_avatar", cx);
                        page.announce(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `saveAvatarPatch`.
    fn save_patch(
        &mut self,
        avatar: &Avatar,
        params: Value,
        success_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let id = avatar.id.trim().to_string();
        let Some(target) = self.auth_target(cx) else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if id.is_empty() {
            return;
        }
        self.set_updating(&id, cx);
        let call_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { save_call(h, call_id, params).await })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.clear_updating(&id, cx);
                if page.auth_target(cx).as_ref() != Some(&target) {
                    return;
                }
                match result {
                    Ok(saved) => {
                        page.apply_avatar_update(&saved, cx);
                        page.publish_change(cx);
                        let message = t(success_key, cx).to_string();
                        page.announce(ToastKind::Success, message, cx);
                    }
                    Err(e) => {
                        let message =
                            error_text(&e, "view.my_avatars.toast.failed_to_update_avatar", cx);
                        page.announce(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `toggleAvatarReleaseStatus`.
    fn toggle_release_status(
        &mut self,
        avatar: Avatar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let make_public = !avatar.is_public();
        let options = Confirm {
            details: String::new(),
            title: t(
                if make_public {
                    "view.my_avatars.modal.make_avatar_public"
                } else {
                    "view.my_avatars.modal.make_avatar_private"
                },
                cx,
            )
            .to_string(),
            description: avatar.label().to_string(),
            confirm_text: t(
                if make_public {
                    "view.my_avatars.label.make_public"
                } else {
                    "view.my_avatars.label.make_private"
                },
                cx,
            )
            .to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: false,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |p, cx| {
                    p.save_patch(
                        &avatar,
                        json!({
                            "id": avatar.id,
                            "releaseStatus": if make_public { "public" } else { "private" },
                        }),
                        if make_public {
                            "view.my_avatars.label.avatar_made_public"
                        } else {
                            "view.my_avatars.label.avatar_made_private"
                        },
                        cx,
                    )
                });
            },
            window,
            cx,
        );
    }

    /// `createAvatarImpostor`.
    fn create_impostor(&mut self, avatar: Avatar, window: &mut Window, cx: &mut Context<Self>) {
        let id = avatar.id.trim().to_string();
        if id.is_empty() || self.auth_target(cx).is_none() {
            return;
        }
        let options = Confirm {
            details: String::new(),
            title: t("view.my_avatars.modal.create_impostor", cx).to_string(),
            description: avatar.label().to_string(),
            confirm_text: t("view.my_avatars.modal.create", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: false,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |p, cx| p.run_create_impostor(id, cx));
                }
            },
            window,
            cx,
        );
    }

    fn run_create_impostor(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(target) = self.auth_target(cx) else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.set_updating(&id, cx);
        let call_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .avatars()
                        .create_impostor(call_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat avatar request failed").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                page.clear_updating(&id, cx);
                if page.auth_target(cx).as_ref() != Some(&target) {
                    return;
                }
                match result {
                    Ok(()) => {
                        page.publish_change(cx);
                        let message =
                            t("view.my_avatars.label.impostor_queued_for_creation", cx).to_string();
                        page.announce(ToastKind::Success, message, cx);
                    }
                    Err(e) => {
                        let message =
                            error_text(&e, "view.my_avatars.toast.failed_to_create_impostor", cx);
                        page.announce(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleSaveAvatarTags`: the local tags go to the database; the row
    /// takes the normalised tags and the dialog closes.
    pub(super) fn save_tags(
        &mut self,
        avatar_id: String,
        tags: Vec<Tag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let (previous, name) = self
            .avatars
            .iter()
            .find(|a| a.id == avatar_id)
            .map(|a| (a.tags.clone(), a.name.clone()))
            .unwrap_or_default();
        let previous = tag_patch_entries(&previous);
        let next = tag_patch_entries(&tags);
        let entries = |tags: &[Tag]| -> Vec<Value> {
            tags.iter()
                .map(|t| json!({ "tag": t.tag, "color": t.color }))
                .collect()
        };
        let input = json!({
            "previousEntries": entries(&previous),
            "nextEntries": entries(&next),
        });
        self.busy.borrow_mut().saving_tags = avatar_id.clone();
        cx.notify();
        let call_id = avatar_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    h.local_data()
                        .avatar_tags_patch(call_id, input)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update_in(cx, |page, window, cx| {
                {
                    let mut busy = page.busy.borrow_mut();
                    if busy.saving_tags == avatar_id {
                        busy.saving_tags.clear();
                    }
                }
                match result {
                    Ok(()) => {
                        for entry in &mut page.avatars {
                            if entry.id == avatar_id {
                                entry.tags = next.clone();
                            }
                        }
                        page.sync_table(cx);
                        page.publish_change(cx);
                        page.detail = t_with(
                            "view.my_avatars.dynamic.updated_local_tags_for_value",
                            &[(
                                "value",
                                if name.is_empty() {
                                    avatar_id.clone()
                                } else {
                                    name.clone()
                                },
                            )],
                            cx,
                        )
                        .to_string();
                        tags_dialog::close(window, cx);
                    }
                    Err(e) => {
                        page.detail = error_text(
                            &e,
                            "view.my_avatars.toast.failed_to_update_avatar_tags",
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
