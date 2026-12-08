//! `useGroupGalleryEditor` and the editing dialogs of `GroupGalleryPanel`:
//! create or edit a gallery (name, description, members only), delete a
//! gallery, add an image to a gallery (the [`GalleryField`] picker) and
//! delete an image. `groupGalleries.ts` is the access model: who manages a
//! gallery, who submits to it and who deletes an image.
//!
//! Every call goes out only from a click on Save / Add image or from the
//! confirm of a delete. The panel (`photos_tab`) opens them with a
//! [`Target`] whose hooks reload the group (`onGalleriesChanged`) or the
//! photos (`onImagesChanged`).

use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Global, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatGroupGalleryCreateInput, VrchatGroupGalleryDeleteInput, VrchatGroupGalleryEditInput,
    VrchatGroupGalleryImageAddInput, VrchatGroupGalleryImageDeleteInput,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::forms::{field, field_group, field_row, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::gallery_field::GalleryField;
use super::{response_json, s};
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::entity::instance::has_group_permission;
use crate::entity::modal::{confirm, Confirm};
use crate::session::Session;

const FORM_DIALOG: &str = "group-gallery-form";
const IMAGE_DIALOG: &str = "group-gallery-add-image";
/// The name's `maxLength`.
const NAME_MAX: usize = 64;
/// The description's `maxLength`.
const DESCRIPTION_MAX: usize = 512;

type Host = Arc<DesktopRuntimeHostState>;
/// A reload hook (`onGalleriesChanged`, `onImagesChanged`).
pub(super) type Changed = Rc<dyn Fn(&mut App)>;

/// The group a panel edits and what to reload after a change.
#[derive(Clone)]
pub(super) struct Target {
    pub session: Entity<Session>,
    pub group_id: String,
    /// `group.name || group.id`: the dialogs' description.
    pub group_name: String,
    /// `onGalleriesChanged`: the group (its gallery list) loads again.
    pub galleries_changed: Changed,
    /// `onImagesChanged`: the photos load again.
    pub images_changed: Changed,
}

// ---------------------------------------------------------- Access

/// `GroupGalleryAccess`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Access {
    pub manage_all: bool,
    pub role_ids: Vec<String>,
    pub user_id: String,
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `groupGalleryAccess`: the owner, or a member with the
/// `group-galleries-manage` permission, manages every gallery.
pub(super) fn access(group: &Value, current_user_id: &str) -> Access {
    let owner = s(Some(group), "ownerId");
    Access {
        manage_all: (!current_user_id.is_empty() && owner == current_user_id)
            || has_group_permission(Some(group), "group-galleries-manage"),
        role_ids: strings(group.pointer("/myMember/roleIds")),
        user_id: current_user_id.to_string(),
    }
}

fn has_any_role(access: &Access, role_ids: Option<&Value>) -> bool {
    strings(role_ids)
        .iter()
        .any(|role| access.role_ids.contains(role))
}

/// `canManageGallery`.
pub(super) fn can_manage(access: &Access, gallery: &Value) -> bool {
    access.manage_all || has_any_role(access, gallery.get("roleIdsToManage"))
}

/// `canSubmitToGallery`.
pub(super) fn can_submit(access: &Access, gallery: &Value) -> bool {
    can_manage(access, gallery) || has_any_role(access, gallery.get("roleIdsToSubmit"))
}

/// `canDeleteGalleryImage`: a manager, or the one who submitted it.
pub(super) fn can_delete_image(access: &Access, gallery: &Value, row: &Value) -> bool {
    can_manage(access, gallery)
        || (!access.user_id.is_empty() && s(Some(row), "submittedByUserId") == access.user_id)
}

/// `groupGalleryVisibility`.
pub(super) fn visibility(gallery: &Value) -> &'static str {
    if !gallery
        .get("membersOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        "public"
    } else if gallery
        .get("roleIdsToView")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
    {
        "roles"
    } else {
        "members"
    }
}

/// The gallery form's request body (`submit`'s `params`).
fn form_params(name: &str, description: &str, members_only: bool) -> Value {
    json!({
        "name": name.trim(),
        "description": description.trim(),
        "membersOnly": members_only,
    })
}

// ---------------------------------------------------------- Running

/// `saving`: one gallery change at a time.
#[derive(Default)]
struct Saving(bool);

impl Global for Saving {}

/// `editor.saving`: the panel disables its buttons while it is true.
pub(super) fn saving(cx: &App) -> bool {
    cx.try_global::<Saving>().is_some_and(|s| s.0)
}

/// `run(failureKey, action)`: `call`, then the success toast (the key
/// `success` picks from the response) or the failure toast; `done` runs
/// with whether it went through. Does nothing while another change runs.
fn run<F, Fut>(
    target: &Target,
    fail_key: &'static str,
    call: F,
    success: impl FnOnce(&Value) -> &'static str + 'static,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) where
    F: FnOnce(Host) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Value, String>> + Send + 'static,
{
    if saving(cx) {
        return;
    }
    let Some(backend) = target.session.read(cx).backend.clone() else {
        return;
    };
    cx.set_global(Saving(true));
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(call)
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| {
            cx.set_global(Saving(false));
            match result {
                Ok(json) => {
                    toast(ToastKind::Success, t(success(&json), cx), cx);
                    done(true, cx);
                }
                Err(message) => {
                    let title = user_facing_error(&message, &t(fail_key, cx));
                    toast(ToastKind::Error, title, cx);
                    done(false, cx);
                }
            }
        });
    })
    .detach();
}

fn confirm_delete(
    title: String,
    description: String,
    on_ok: impl FnOnce(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let options = Confirm {
        title,
        description,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    confirm(
        options,
        move |ok, _, cx| {
            if ok {
                on_ok(cx);
            }
        },
        window,
        cx,
    );
}

/// `removeGallery`: confirms, then `appVrchatGroupGalleryDelete`.
pub(super) fn remove_gallery(target: &Target, gallery: &Value, window: &mut Window, cx: &mut App) {
    let gallery_id = s(Some(gallery), "id").to_string();
    if target.group_id.is_empty() || gallery_id.is_empty() || saving(cx) {
        return;
    }
    let name = [s(Some(gallery), "name"), s(Some(gallery), "id")]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string();
    let description = t_with(
        "dialog.group.gallery.delete_confirm_description",
        &[("name", name)],
        cx,
    )
    .to_string();
    let target = target.clone();
    confirm_delete(
        t("dialog.group.gallery.delete_confirm", cx).to_string(),
        description,
        move |cx| {
            let group_id = target.group_id.clone();
            let changed = target.galleries_changed.clone();
            run(
                &target,
                "dialog.group.gallery.delete_failed",
                move |h| async move {
                    let input: VrchatGroupGalleryDeleteInput = serde_json::from_value(
                        json!({ "groupId": group_id, "galleryId": gallery_id }),
                    )
                    .map_err(|e| e.to_string())?;
                    let response = h
                        .groups()
                        .delete_gallery(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                },
                |_| "dialog.group.gallery.deleted",
                move |ok, cx| {
                    if ok {
                        changed(cx);
                    }
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `removeImage`: confirms, then `appVrchatGroupGalleryImageDelete`.
/// `row` is the photo's file row; its gallery is its `galleryId` or
/// `$galleryId`, else `fallback_gallery_id`.
pub(super) fn remove_image(
    target: &Target,
    row: &Value,
    fallback_gallery_id: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let gallery_id = [
        s(Some(row), "galleryId"),
        s(Some(row), "$galleryId"),
        fallback_gallery_id,
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string();
    let image_id = s(Some(row), "id").to_string();
    if target.group_id.is_empty() || gallery_id.is_empty() || image_id.is_empty() || saving(cx) {
        return;
    }
    let target = target.clone();
    confirm_delete(
        t("dialog.group.gallery.delete_image_confirm", cx).to_string(),
        String::new(),
        move |cx| {
            let group_id = target.group_id.clone();
            let changed = target.images_changed.clone();
            run(
                &target,
                "dialog.group.gallery.delete_failed",
                move |h| async move {
                    let input: VrchatGroupGalleryImageDeleteInput = serde_json::from_value(json!({
                        "groupId": group_id,
                        "galleryId": gallery_id,
                        "imageId": image_id,
                    }))
                    .map_err(|e| e.to_string())?;
                    let response = h
                        .groups()
                        .delete_gallery_image(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                },
                |_| "dialog.group.gallery.image_deleted",
                move |ok, cx| {
                    if ok {
                        changed(cx);
                    }
                },
                cx,
            );
        },
        window,
        cx,
    );
}

// ---------------------------------------------------------- Form dialog

/// `sm:max-w-lg`.
fn form_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-2xl`.
fn image_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    672f32.min(f32::from(viewport.width) - 32.)
}

/// `openCreate` (no gallery) / `openEdit(gallery)`: the gallery form.
pub(super) fn open_form(
    target: &Target,
    gallery: Option<&Value>,
    window: &mut Window,
    cx: &mut App,
) {
    let target = target.clone();
    let gallery = gallery.cloned();
    let state = cx.new(|cx| GalleryForm::new(target, gallery.as_ref(), window, cx));
    let footer_state = state.clone();
    host::open(
        FORM_DIALOG,
        state,
        host::DialogSpec::popover(form_width).footer(move |_, cx| form_footer(&footer_state, cx)),
        window,
        cx,
    );
}

struct GalleryForm {
    target: Target,
    /// `form.galleryId`: empty creates.
    gallery_id: String,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    members_only: bool,
    saving: bool,
}

impl GalleryForm {
    fn new(
        target: Target,
        gallery: Option<&Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let g = gallery;
        let name = input_state("", s(g, "name"), window, cx);
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let description = textarea_state("", window, cx);
        let text_value = g
            .and_then(|g| g.get("description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        description.update(cx, |st, cx| st.set_value(text_value, window, cx));
        Self {
            target,
            gallery_id: s(g, "id").to_string(),
            name,
            description,
            members_only: g
                .and_then(|g| g.get("membersOnly"))
                .and_then(Value::as_bool)
                == Some(true),
            saving: false,
        }
    }

    fn name_value(&self, cx: &App) -> String {
        self.name.read(cx).value().chars().take(NAME_MAX).collect()
    }

    /// `submit(form)`: create, or edit when the form has a gallery.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.target.group_id.is_empty() || self.saving || self.name_value(cx).trim().is_empty() {
            return;
        }
        let Some(backend) = self.target.session.read(cx).backend.clone() else {
            return;
        };
        if saving(cx) {
            return;
        }
        let params = form_params(
            &self.name_value(cx),
            &self
                .description
                .read(cx)
                .value()
                .chars()
                .take(DESCRIPTION_MAX)
                .collect::<String>(),
            self.members_only,
        );
        let group_id = self.target.group_id.clone();
        let gallery_id = self.gallery_id.clone();
        let edit = !gallery_id.is_empty();
        self.saving = true;
        cx.set_global(Saving(true));
        cx.notify();
        let changed = self.target.galleries_changed.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = if edit {
                        let input: VrchatGroupGalleryEditInput = serde_json::from_value(json!({
                            "groupId": group_id,
                            "galleryId": gallery_id,
                            "params": params,
                        }))
                        .map_err(|e| e.to_string())?;
                        h.groups().edit_gallery(input).await
                    } else {
                        let input: VrchatGroupGalleryCreateInput = serde_json::from_value(json!({
                            "groupId": group_id,
                            "params": params,
                        }))
                        .map_err(|e| e.to_string())?;
                        h.groups().create_gallery(input).await
                    }
                    .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                cx.set_global(Saving(false));
                match result {
                    Ok(()) => {
                        let key = if edit {
                            "dialog.group.gallery.saved"
                        } else {
                            "dialog.group.gallery.created"
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                        host::close(FORM_DIALOG, window, cx);
                        changed(cx);
                    }
                    Err(message) => {
                        let title =
                            user_facing_error(&message, &t("dialog.group.gallery.save_failed", cx));
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for GalleryForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let saving = self.saving;
        let edit = !self.gallery_id.is_empty();
        let toggle = this.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(16.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(
                                if edit {
                                    "dialog.group.gallery.edit"
                                } else {
                                    "dialog.group.gallery.create"
                                },
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(self.target.group_name.clone()),
                    ),
            )
            .child(
                field_group()
                    .gap(px(16.))
                    .child(
                        field()
                            .child(label(t("dialog.group.gallery.name", cx), cx))
                            .child(TextInput::new(&self.name).disabled(saving)),
                    )
                    .child(
                        field()
                            .child(label(t("dialog.group.gallery.description", cx), cx))
                            .child(text_area(&self.description, window, cx)),
                    )
                    .child(
                        field_row()
                            .child(
                                Checkbox::new("group-gallery-members-only", self.members_only)
                                    .disabled(saving)
                                    .on_change(move |on, _, cx| {
                                        toggle.update(cx, |d, cx| {
                                            d.members_only = on;
                                            cx.notify();
                                        })
                                    }),
                            )
                            .child(label(t("dialog.group.gallery.members_only", cx), cx)),
                    ),
            )
    }
}

/// `DialogFooter`: Cancel (secondary) and Save.
fn form_footer(state: &Entity<GalleryForm>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let form = state.read(cx);
    let saving = form.saving;
    let blank = form.name_value(cx).trim().is_empty();
    let submit = state.clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("group-gallery-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .disabled(saving)
                .on_click(|_, window, cx| host::close(FORM_DIALOG, window, cx)),
        )
        .child(
            Button::new("group-gallery-save", t("common.actions.save", cx))
                .size(ButtonSize::Sm)
                .disabled(saving || blank)
                .on_click(move |_, window, cx| submit.update(cx, |d, cx| d.submit(window, cx))),
        )
        .into_any_element()
}

// ---------------------------------------------------------- Add image

/// `openAddImage(gallery)`: pick one of your gallery files for the gallery.
pub(super) fn open_add_image(target: &Target, gallery: &Value, window: &mut Window, cx: &mut App) {
    let target = target.clone();
    let gallery = gallery.clone();
    let state = cx.new(|cx| AddImage::new(target, &gallery, window, cx));
    let footer_state = state.clone();
    host::open(
        IMAGE_DIALOG,
        state,
        host::DialogSpec::popover(image_width).footer(move |_, cx| image_footer(&footer_state, cx)),
        window,
        cx,
    );
}

struct AddImage {
    target: Target,
    gallery_id: String,
    /// `imageGallery.name || imageGallery.id`.
    gallery_name: String,
    picker: Entity<GalleryField>,
    saving: bool,
}

impl AddImage {
    fn new(target: Target, gallery: &Value, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = target.session.clone();
        let picker =
            cx.new(|cx| GalleryField::new("group-gallery-add-image", session, "", window, cx));
        cx.observe(&picker, |_, _, cx| cx.notify()).detach();
        let g = Some(gallery);
        Self {
            target,
            gallery_id: s(g, "id").to_string(),
            gallery_name: [s(g, "name"), s(g, "id")]
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or("")
                .to_string(),
            picker,
            saving: false,
        }
    }

    fn file_id(&self, cx: &App) -> String {
        self.picker.read(cx).image_id(cx).trim().to_string()
    }

    /// `addImage`: `appVrchatGroupGalleryImageAdd`; a response with
    /// `approved: false` waits for approval.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file_id = self.file_id(cx);
        if self.target.group_id.is_empty()
            || self.gallery_id.is_empty()
            || file_id.is_empty()
            || self.saving
            || saving(cx)
        {
            return;
        }
        let Some(backend) = self.target.session.read(cx).backend.clone() else {
            return;
        };
        let group_id = self.target.group_id.clone();
        let gallery_id = self.gallery_id.clone();
        self.saving = true;
        self.picker.update(cx, |p, cx| {
            p.disabled = true;
            cx.notify();
        });
        cx.set_global(Saving(true));
        cx.notify();
        let changed = self.target.images_changed.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input: VrchatGroupGalleryImageAddInput = serde_json::from_value(json!({
                        "groupId": group_id,
                        "galleryId": gallery_id,
                        "fileId": file_id,
                    }))
                    .map_err(|e| e.to_string())?;
                    let response = h
                        .groups()
                        .add_gallery_image(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                d.picker.update(cx, |p, cx| {
                    p.disabled = false;
                    cx.notify();
                });
                cx.set_global(Saving(false));
                match result {
                    Ok(json) => {
                        let key = if json.get("approved").and_then(Value::as_bool) == Some(false) {
                            "dialog.group.gallery.image_pending_approval"
                        } else {
                            "dialog.group.gallery.image_added"
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                        host::close(IMAGE_DIALOG, window, cx);
                        changed(cx);
                    }
                    Err(message) => {
                        let title =
                            user_facing_error(&message, &t("dialog.group.gallery.save_failed", cx));
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AddImage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(16.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t("dialog.group.gallery.add_image", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(self.gallery_name.clone()),
                    ),
            )
            .child(self.picker.clone())
    }
}

/// `DialogFooter`: Cancel (secondary) and Add image.
fn image_footer(state: &Entity<AddImage>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let d = state.read(cx);
    let saving = d.saving;
    let empty = d.file_id(cx).is_empty();
    let submit = state.clone();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("group-gallery-image-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .disabled(saving)
                .on_click(|_, window, cx| host::close(IMAGE_DIALOG, window, cx)),
        )
        .child(
            Button::new(
                "group-gallery-image-add",
                t("dialog.group.gallery.add_image", cx),
            )
            .size(ButtonSize::Sm)
            .disabled(saving || empty)
            .on_click(move |_, window, cx| submit.update(cx, |d, cx| d.submit(window, cx))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gallery() -> Value {
        json!({
            "id": "ggal_1",
            "roleIdsToManage": ["grol_mod"],
            "roleIdsToSubmit": ["grol_artist"],
        })
    }

    fn group(patch: Value) -> Value {
        let mut base = json!({ "id": "grp_1", "ownerId": "usr_owner" });
        base.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        base
    }

    #[test]
    fn owners_and_managers_manage_and_submitters_only_add() {
        let gallery = gallery();
        let owner = access(&group(json!({})), "usr_owner");
        let moderator = access(
            &group(json!({ "myMember": { "roleIds": ["grol_mod"] } })),
            "usr_mod",
        );
        let artist = access(
            &group(json!({ "myMember": { "roleIds": ["grol_artist"] } })),
            "usr_artist",
        );
        let member = access(
            &group(json!({ "myMember": { "roleIds": [] } })),
            "usr_member",
        );
        assert!(owner.manage_all);
        assert!(can_manage(&moderator, &gallery));
        assert!(!moderator.manage_all);
        assert!(!can_manage(&artist, &gallery));
        assert!(can_submit(&artist, &gallery));
        assert!(!can_submit(&member, &gallery));
    }

    #[test]
    fn the_role_permission_grants_gallery_management() {
        let access = access(
            &group(json!({
                "myMember": { "roleIds": ["grol_staff"] },
                "roles": [{ "id": "grol_staff", "permissions": ["group-galleries-manage"] }],
            })),
            "usr_staff",
        );
        assert!(access.manage_all);
    }

    #[test]
    fn submitters_delete_only_their_own_images() {
        let gallery = gallery();
        let artist = access(
            &group(json!({ "myMember": { "roleIds": ["grol_artist"] } })),
            "usr_artist",
        );
        assert!(can_delete_image(
            &artist,
            &gallery,
            &json!({ "submittedByUserId": "usr_artist" })
        ));
        assert!(!can_delete_image(
            &artist,
            &gallery,
            &json!({ "submittedByUserId": "usr_other" })
        ));
    }

    #[test]
    fn visibility_reads_members_only_and_view_roles() {
        assert_eq!(visibility(&json!({ "id": "a" })), "public");
        assert_eq!(
            visibility(&json!({ "id": "a", "membersOnly": true })),
            "members"
        );
        assert_eq!(
            visibility(&json!({
                "id": "a",
                "membersOnly": true,
                "roleIdsToView": ["grol_1"],
            })),
            "roles"
        );
    }

    #[test]
    fn the_form_params_are_trimmed() {
        assert_eq!(
            form_params("  Art ", " nice\n", true),
            json!({ "name": "Art", "description": "nice", "membersOnly": true })
        );
    }
}
