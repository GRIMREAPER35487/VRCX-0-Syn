//! `GroupPostEditorDialog` with `useGroupDialogPosts`: the post create and
//! edit dialog, and the post delete confirm. Each calls the group API only
//! on its click (Create / Edit Post, or the confirm's Delete).

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatGroupPostCreateInput, VrchatGroupPostDeleteInput, VrchatGroupPostEditInput,
};
use vrcx_0_native_kit::components::{
    Button, ButtonSize, ButtonVariant, Checkbox, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::forms::{field, field_row, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

use super::gallery_field::GalleryField;
use super::{response_json, s, GroupDialog};
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};

const DIALOG_ID: &str = "group-post-editor";

/// `sm:max-w-2xl`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    672f32.min(f32::from(viewport.width) - 32.)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Create,
    Edit,
}

/// `createGroupPost`.
pub(super) fn open_create(group: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    open(group, Mode::Create, &Value::Null, window, cx);
}

/// `editGroupPost(post)`.
pub(super) fn open_edit(
    group: &Entity<GroupDialog>,
    post: &Value,
    window: &mut Window,
    cx: &mut App,
) {
    open(group, Mode::Edit, post, window, cx);
}

fn open(group: &Entity<GroupDialog>, mode: Mode, post: &Value, window: &mut Window, cx: &mut App) {
    let group = group.clone();
    let post = post.clone();
    let state = cx.new(|cx| PostEditor::new(group, mode, &post, window, cx));
    let footer_state = state.clone();
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(dialog_width)
            .footer(move |_, cx| footer(&footer_state, cx)),
        window,
        cx,
    );
}

/// `deleteGroupPost(post)`: confirms, deletes, drops the row.
pub(super) fn delete_post(
    group: &Entity<GroupDialog>,
    post: &Value,
    window: &mut Window,
    cx: &mut App,
) {
    let post_id = s(Some(post), "id").to_string();
    let title = {
        let own = s(Some(post), "title");
        if own.is_empty() {
            let name = s(group.read(cx).group.as_ref(), "name");
            if name.is_empty() { "Group" } else { name }.to_string()
        } else {
            own.to_string()
        }
    };
    let options = Confirm {
        title: t("dialog.group.modal.delete_group_post", cx).to_string(),
        description: title,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let group = group.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let (backend, group_id) = {
                let g = group.read(cx);
                (g.session.read(cx).backend.clone(), g.group_id.clone())
            };
            let Some(backend) = backend else { return };
            let id = post_id.clone();
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        let input: VrchatGroupPostDeleteInput =
                            serde_json::from_value(json!({ "groupId": group_id, "postId": id }))
                                .map_err(|e| e.to_string())?;
                        let response = h
                            .groups()
                            .delete_post(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        response_json(&response, "").map(|_| ())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new()));
                cx.update(|cx| match result {
                    Ok(()) => {
                        group.update(cx, |d, cx| {
                            d.posts_remove(&post_id);
                            cx.notify();
                        });
                        toast(
                            ToastKind::Success,
                            t("dialog.group.success.group_post_deleted", cx),
                            cx,
                        );
                    }
                    Err(message) => {
                        let title: SharedString = if message.is_empty() {
                            t("dialog.group.toast.failed_to_delete_group_post", cx)
                        } else {
                            message.into()
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

struct PostEditor {
    group: Entity<GroupDialog>,
    mode: Mode,
    post_id: String,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    gallery: Entity<GalleryField>,
    send_notification: bool,
    public: bool,
    role_ids: Vec<String>,
    roles: Vec<(String, String)>,
    group_name: String,
    submitting: bool,
}

impl PostEditor {
    fn new(
        group: Entity<GroupDialog>,
        mode: Mode,
        post: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = group.read(cx).session.clone();
        let (group_name, roles) = {
            let g = group.read(cx).group.clone();
            let g = g.as_ref();
            let roles = g
                .and_then(|g| g.get("roles"))
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .map(|r| {
                            (
                                s(Some(r), "id").to_string(),
                                {
                                    let name = s(Some(r), "name");
                                    if name.is_empty() {
                                        s(Some(r), "id")
                                    } else {
                                        name
                                    }
                                }
                                .to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let name = s(g, "name");
            (
                if name.is_empty() { "Group" } else { name }.to_string(),
                roles,
            )
        };
        let p = Some(post);
        let title = input_state("", s(p, "title"), window, cx);
        cx.observe(&title, |_, _, cx| cx.notify()).detach();
        let text = textarea_state("", window, cx);
        text.update(cx, |st, cx| {
            st.set_value(s(p, "text").to_string(), window, cx)
        });
        let image = s(p, "imageId").to_string();
        let gallery =
            cx.new(|cx| GalleryField::new("group-post-image", session, &image, window, cx));
        cx.observe(&gallery, |_, _, cx| cx.notify()).detach();
        let edit = mode == Mode::Edit;
        Self {
            group,
            mode,
            post_id: s(p, "id").to_string(),
            title,
            text,
            gallery,
            send_notification: if edit {
                post.get("sendNotification")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            } else {
                true
            },
            public: edit && s(p, "visibility") == "public",
            role_ids: if edit {
                post.get("roleIds")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            roles,
            group_name,
            submitting: false,
        }
    }

    /// `submitGroupPost`.
    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let title = self.title.read(cx).value().trim().to_string();
        let body = self.text.read(cx).value().trim().to_string();
        if title.is_empty() || body.is_empty() {
            toast(
                ToastKind::Warning,
                t("dialog.group.error.title_and_text_are_required", cx),
                cx,
            );
            return;
        }
        let (backend, group_id) = {
            let g = self.group.read(cx);
            (g.session.read(cx).backend.clone(), g.group_id.clone())
        };
        let Some(backend) = backend else { return };
        self.submitting = true;
        cx.notify();
        let image = self.gallery.read(cx).image_id(cx);
        let role_ids = if self.public {
            Vec::new()
        } else {
            self.role_ids.clone()
        };
        let params = json!({
            "title": title,
            "text": body,
            "sendNotification": self.send_notification,
            "visibility": if self.public { "public" } else { "group" },
            "roleIds": role_ids,
            "imageId": if image.is_empty() { Value::Null } else { Value::String(image) },
        });
        let edit = self.mode == Mode::Edit;
        let post_id = self.post_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = if edit {
                        let input: VrchatGroupPostEditInput = serde_json::from_value(
                            json!({ "groupId": group_id, "postId": post_id, "params": params }),
                        )
                        .map_err(|e| e.to_string())?;
                        h.groups().edit_post(input).await
                    } else {
                        let input: VrchatGroupPostCreateInput = serde_json::from_value(
                            json!({ "groupId": group_id, "params": params }),
                        )
                        .map_err(|e| e.to_string())?;
                        h.groups().create_post(input).await
                    }
                    .map_err(|e| e.to_string())?;
                    response_json(&response, "").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                d.submitting = false;
                match result {
                    Ok(()) => {
                        let group = d.group.clone();
                        if let Some(window) = cx.active_window() {
                            let _ = window.update(cx, |_, window, cx| {
                                super::super::host::close(DIALOG_ID, window, cx)
                            });
                        }
                        // `loadTab('posts', { force })`, then `onPostsSaved`
                        // (the posts tab).
                        group.update(cx, |g, cx| {
                            g.reload_posts(cx);
                            g.set_tab("posts", cx);
                        });
                        let key = if edit {
                            "dialog.group.toast.group_post_updated"
                        } else {
                            "dialog.group.toast.group_post_created"
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                    }
                    Err(message) => {
                        let title: SharedString = if message.is_empty() {
                            t("dialog.group.toast.failed_to_save_group_post", cx)
                        } else {
                            message.into()
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PostEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let submitting = self.submitting;
        let edit = self.mode == Mode::Edit;
        let notify = (!edit).then(|| {
            let this = this.clone();
            field_row()
                .child(
                    Checkbox::new("group-post-send-notification", self.send_notification)
                        .disabled(submitting)
                        .on_change(move |on, _, cx| {
                            this.update(cx, |e, cx| {
                                e.send_notification = on;
                                cx.notify();
                            })
                        }),
                )
                .child(label(t("dialog.shared_feed_filters.notification", cx), cx))
        });
        let visibility = {
            let this = this.clone();
            ToggleGroup::new("group-post-visibility", ["Public", "Group"])
                .variant(ToggleGroupVariant::Outline)
                .separators()
                .selected(Some(usize::from(!self.public)))
                .disabled_items([submitting; 2])
                .on_select(move |i, _, cx| {
                    this.update(cx, |e, cx| {
                        e.public = i == 0;
                        cx.notify();
                    })
                })
        };
        let roles = (!self.public).then(|| {
            let body: AnyElement = if self.roles.is_empty() {
                div()
                    .flex()
                    .min_h(px(80.))
                    .items_center()
                    .justify_center()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .text_size(px(14.))
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.group.empty.no_roles", cx))
                    .into_any_element()
            } else {
                div()
                    .id("group-post-roles")
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .max_h(px(192.))
                    .smooth_scroll_y(window, cx)
                    .p(px(8.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .children(self.roles.iter().enumerate().map(|(i, (id, name))| {
                        let this = this.clone();
                        let role = id.clone();
                        let usable = !id.is_empty();
                        div().w(px(280.)).min_w(px(0.)).child(
                            field_row()
                                .child(
                                    Checkbox::new(
                                        ("group-post-role", i),
                                        usable && self.role_ids.contains(id),
                                    )
                                    .disabled(submitting || !usable)
                                    .on_change(
                                        move |on, _, cx| {
                                            let role = role.clone();
                                            this.update(cx, |e, cx| {
                                                e.role_ids.retain(|r| *r != role);
                                                if on {
                                                    e.role_ids.push(role);
                                                }
                                                cx.notify();
                                            })
                                        },
                                    ),
                                )
                                .child(label(name.clone(), cx)),
                        )
                    }))
                    .into_any_element()
            };
            field()
                .child(label(t("dialog.group.info.roles", cx), cx))
                .child(body)
        });
        let max_h = (css(window.viewport_size().height) - 220.).max(200.);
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
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(if edit {
                                "Edit group post"
                            } else {
                                "Create group post"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(self.group_name.clone()),
                    ),
            )
            .child(
                div()
                    .id("group-post-editor-body")
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .max_h(px(max_h))
                    .smooth_scroll_y(window, cx)
                    .px(px(4.))
                    .pb(px(12.))
                    .child(
                        field()
                            .child(label(t("dialog.group_post_edit.title", cx), cx))
                            .child(TextInput::new(&self.title).disabled(submitting)),
                    )
                    .child(
                        field()
                            .child(label(t("table.notification.message", cx), cx))
                            .child(text_area(&self.text, window, cx)),
                    )
                    .children(notify)
                    .child(
                        field()
                            .child(label(t("dialog.group.posts.visibility", cx), cx))
                            .child(visibility),
                    )
                    .children(roles)
                    .child(self.gallery.clone()),
            )
    }
}

/// `DialogFooter`: Cancel (secondary) and Create / Edit Post.
fn footer(state: &Entity<PostEditor>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let e = state.read(cx);
    let (submitting, edit) = (e.submitting, e.mode == Mode::Edit);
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
            Button::new("group-post-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .disabled(submitting)
                .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new(
                "group-post-save",
                if edit { "Edit Post" } else { "Create Post" },
            )
            .size(ButtonSize::Sm)
            .disabled(submitting)
            .on_click(move |_, _, cx| submit.update(cx, |e, cx| e.submit(cx))),
        )
        .into_any_element()
}
