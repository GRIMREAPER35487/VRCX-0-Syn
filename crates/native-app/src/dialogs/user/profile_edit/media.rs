//! `UserProfileMediaPicker`: the Profile Icon and Banner tabs. The account's
//! icon (or gallery) files as tiles, one click uses one; the avatar's own
//! picture is the first tile and, for the banner, a solid colour is the
//! second.
//!
//! The files load when the tab opens. Nothing is sent until a tile is
//! clicked or Apply Color is pressed.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::InputState;
use serde_json::Value;
use vrcx_0_application::remote::{MediaFileListParams, MediaFileTag};
use vrcx_0_native_kit::components::{alert, AlertVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::loading_state;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, theme};
use vrcx_0_native_kit::tile::{SelectableTile, TilePreview};

use super::super::parts;
use super::colors::{color_field, field_color};
use super::model::{banner_color_update, current_selection, DEFAULT_BANNER_COLOR};
use super::service::{self, Update};
use crate::entity::actions::toast;
use crate::entity::json::response_json;
use crate::entity::user::{hex, image_url};
use crate::gallery::model::{
    is_vrc_plus, latest_file_url, profile_media_file_url, profile_media_update,
    usable_without_vrc_plus, ProfileField,
};
use crate::revisions::{Seen, Topic};
use crate::session::Session;

const AVATAR_PENDING_KEY: &str = "avatar";
const COLOR_PENDING_KEY: &str = "color";

pub(super) struct MediaPicker {
    session: Entity<Session>,
    field: ProfileField,
    files: Vec<Value>,
    loading: bool,
    /// `pendingKey`.
    pending: String,
    /// `colorDraft`, as a hex field.
    color: Entity<InputState>,
    /// `showColorEditor`.
    show_color_editor: bool,
    /// The saved banner colour the field and editor were last set from.
    saved_color: String,
    /// Images uploaded or deleted elsewhere.
    gallery_seen: Seen,
    request: u64,
    _subs: Vec<Subscription>,
}

impl MediaPicker {
    pub fn new(
        session: Entity<Session>,
        field: ProfileField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let banner = field == ProfileField::Banner;
        let selection = current_selection(banner, &session.read(cx).current_user);
        let initial = if selection.color.is_empty() {
            DEFAULT_BANNER_COLOR.to_string()
        } else {
            selection.color.clone()
        };
        let color = input_state("#rrggbb", &initial, window, cx);
        let subs = vec![
            // The profile can arrive after the tab is built.
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.follow_saved(window, cx);
                cx.notify();
            }),
            cx.observe(&color, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            session,
            field,
            files: Vec::new(),
            loading: true,
            pending: String::new(),
            color,
            show_color_editor: !selection.color.is_empty(),
            saved_color: selection.color,
            gallery_seen: Seen::new(Topic::Gallery),
            request: 0,
            _subs: subs,
        };
        this.load(cx);
        this
    }

    /// Takes a changed saved banner colour; other session changes keep what
    /// is typed.
    fn follow_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = current_selection(self.banner(), &self.session.read(cx).current_user);
        if selection.color == self.saved_color {
            return;
        }
        self.saved_color = selection.color;
        self.show_color_editor = !self.saved_color.is_empty();
        if self.show_color_editor {
            let color = self.saved_color.clone();
            self.color
                .update(cx, |s, cx| s.set_value(color, window, cx));
        }
    }

    fn banner(&self) -> bool {
        self.field == ProfileField::Banner
    }

    /// `getFileList({ n: 100, tag })`, newest first.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.loading = false;
            return;
        };
        let (tag, tag_name) = if self.banner() {
            (MediaFileTag::Gallery, "gallery")
        } else {
            (MediaFileTag::Icon, "icon")
        };
        self.request += 1;
        let request = self.request;
        cx.spawn(async move |this, cx| {
            let result = parts::call(Some(backend), move |h| async move {
                let response = h
                    .vrchat_remote()
                    .media_files(MediaFileListParams {
                        n: Some(100),
                        tag: Some(tag),
                        ..Default::default()
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                response_json(&response, "")
            })
            .await;
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                match result {
                    Ok(Value::Array(files)) => d.files = files.into_iter().rev().collect(),
                    Ok(_) => d.files = Vec::new(),
                    Err(message) => {
                        let title: SharedString = if message.trim().is_empty() {
                            t_with(
                                "view.tools.toast.failed_to_load_value",
                                &[("value", tag_name.to_string())],
                                cx,
                            )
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

    /// `run(key, task)` around `updateSelfProfileMedia`.
    fn update(
        &mut self,
        key: &str,
        params: Value,
        success_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        if !self.pending.is_empty() {
            return;
        }
        self.pending = key.to_string();
        cx.notify();
        let session = self.session.clone();
        let this = cx.weak_entity();
        service::update_profile(
            &session,
            Update {
                params,
                success_key,
                fail_key: "view.tools.toast.failed_to_update_profile_media",
                refresh_user: false,
            },
            move |_, cx| {
                let _ = this.update(cx, |d, cx| {
                    d.pending.clear();
                    cx.notify();
                });
            },
            cx,
        );
    }

    /// `setSelfProfileMediaField(field, fileId)`; an empty id is the avatar.
    fn set_file(&mut self, key: &str, file_id: &str, cx: &mut Context<Self>) {
        let endpoint = self.session.read(cx).endpoint.clone();
        let url = profile_media_file_url(&endpoint, file_id.trim());
        let success_key = if self.banner() {
            "message.gallery.profile_pic_changed"
        } else {
            "message.gallery.profile_icon_changed"
        };
        self.update(key, profile_media_update(self.field, &url), success_key, cx);
    }

    /// `setSelfBannerColor(hexColor)`.
    fn apply_color(&mut self, hex_color: &str, cx: &mut Context<Self>) {
        self.update(
            COLOR_PENDING_KEY,
            banner_color_update(hex_color),
            "message.gallery.profile_pic_changed",
            cx,
        );
    }
}

impl Render for MediaPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.gallery_seen.changed() {
            self.load(cx);
        }
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let banner = self.banner();
        let (profile, endpoint) = {
            let s = self.session.read(cx);
            (s.current_user.clone(), s.endpoint.clone())
        };
        let vrc_plus = is_vrc_plus(&profile);
        let selection = current_selection(banner, &profile);
        let pending = !self.pending.is_empty();
        let locked = |file: &Value| !vrc_plus && !usable_without_vrc_plus(self.field, file);
        let has_locked = self.files.iter().any(locked);
        let wide = css(window.viewport_size().width) >= 640.;
        let columns = match (banner, wide) {
            (true, false) => 2,
            (true, true) => 3,
            (false, false) => 3,
            (false, true) => 4,
        };
        // `aspect-[4/3]` or `aspect-square`.
        let aspect = if banner { 4. / 3. } else { 1. };
        let draft = field_color(&self.color, cx);
        let preview_color = draft
            .clone()
            .or_else(|| (!selection.color.is_empty()).then(|| selection.color.clone()))
            .unwrap_or_else(|| DEFAULT_BANNER_COLOR.to_string());

        let avatar_url = {
            let text = |key: &str| profile.get(key).and_then(Value::as_str).unwrap_or("");
            let source = if banner {
                text("currentAvatarImageUrl")
            } else {
                text("currentAvatarThumbnailImageUrl")
            };
            if source.is_empty() {
                String::new()
            } else {
                image_url(source, 512, &endpoint)
            }
        };

        let mut tiles: Vec<AnyElement> = Vec::new();
        let avatar_target = this.clone();
        tiles.push(
            SelectableTile::new(
                "profile-media-avatar",
                t("dialog.user.profile_edit.avatar_image", cx),
                TilePreview::Image(avatar_url.into()),
            )
            .show_label(true)
            .cover()
            .aspect(aspect)
            .current(selection.avatar)
            .busy(self.pending == AVATAR_PENDING_KEY)
            .inert(pending || selection.avatar)
            .on_click(move |_, cx| {
                avatar_target.update(cx, |d, cx| {
                    d.show_color_editor = false;
                    d.set_file(AVATAR_PENDING_KEY, "", cx);
                })
            })
            .into_any_element(),
        );
        if banner {
            let color_target = this.clone();
            let swatch = hex(&preview_color).unwrap_or_else(|| p.get("muted"));
            tiles.push(
                SelectableTile::new(
                    "profile-media-color",
                    t("dialog.user.profile_edit.solid_color", cx),
                    TilePreview::Empty {
                        fallback_icon: false,
                    },
                )
                .show_label(true)
                .aspect(aspect)
                .surface(move |surface| surface.bg(swatch))
                .current(
                    !selection.color.is_empty()
                        && draft.as_deref() == Some(selection.color.as_str()),
                )
                .busy(self.pending == COLOR_PENDING_KEY)
                .inert(pending)
                .on_click(move |_, cx| {
                    color_target.update(cx, |d, cx| {
                        d.show_color_editor = true;
                        cx.notify();
                    })
                })
                .into_any_element(),
            );
        }
        if !self.loading {
            let hint = t("dialog.inventory.requires_vrc_plus", cx);
            for (index, file) in self.files.iter().enumerate() {
                let is_locked = locked(file);
                let id = file
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let is_current = selection.file_id == id;
                let label = if is_locked {
                    hint.clone()
                } else if banner {
                    t("dialog.gallery_icons.use_banner", cx)
                } else {
                    t("dialog.gallery_icons.use_profile_icon", cx)
                };
                let url = latest_file_url(file);
                let image = if url.is_empty() {
                    String::new()
                } else {
                    image_url(&url, 256, &endpoint)
                };
                let target = this.clone();
                let pick = id.clone();
                tiles.push(
                    SelectableTile::new(
                        SharedString::from(format!("profile-media-file-{index}")),
                        label,
                        TilePreview::Image(image.into()),
                    )
                    .cover()
                    .aspect(aspect)
                    .current(is_current)
                    .locked(is_locked, true)
                    .busy(self.pending == id)
                    .inert(pending || is_locked || is_current)
                    .on_click(move |_, cx| {
                        let pick = pick.clone();
                        target.update(cx, |d, cx| {
                            d.show_color_editor = false;
                            d.set_file(&pick, &pick, cx);
                        })
                    })
                    .into_any_element(),
                );
            }
        }

        let notice = has_locked.then(|| {
            alert(
                t("dialog.gallery_icons.locked_title", cx),
                t("dialog.gallery_icons.locked_description", cx),
                AlertVariant::Default,
                cx,
            )
        });
        // `border-border bg-muted/20 flex flex-wrap items-center gap-2
        // rounded-lg border p-2`.
        let editor = (banner && self.show_color_editor).then(|| {
            let apply_target = this.clone();
            let apply_color = draft.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 20.))
                .child(color_field(
                    t("dialog.user.profile_edit.solid_color", cx),
                    &self.color,
                    pending,
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    Button::new(
                        "profile-media-apply-color",
                        t("dialog.user.profile_edit.apply_color", cx),
                    )
                    .variant(ButtonVariant::Default)
                    .size(ButtonSize::Sm)
                    .disabled(
                        pending
                            || apply_color.is_none()
                            || apply_color.as_deref() == Some(selection.color.as_str()),
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(color) = apply_color.clone() {
                            apply_target.update(cx, |d, cx| d.apply_color(&color, cx));
                        }
                    }),
                )
        });
        let loading = self.loading.then(|| {
            loading_state("profile-media-loading", "", EmptyVariant::Bare, cx).min_h(px(128.))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(notice)
            .children(editor)
            .child(div().grid().grid_cols(columns).gap(px(8.)).children(tiles))
            .children(loading)
    }
}

/// The media picker as the tab's body.
pub(super) fn media_picker(
    session: &Entity<Session>,
    field: ProfileField,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MediaPicker> {
    let session = session.clone();
    cx.new(|cx| MediaPicker::new(session, field, window, cx))
}
