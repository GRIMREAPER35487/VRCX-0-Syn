//! `ProfileMediaPanel` as the group dialog uses it (`Edit Banner and
//! Icon`): the account's gallery files and icons as tiles, one click uses
//! one as the group's banner or icon (`onUpdateProfile` with the profile
//! as the group holds it and that one file changed). It takes the place of
//! the tab panels until Back is clicked.
//!
//! Nothing is sent until a tile is clicked.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, ObjectFit, SharedString, Window};
use serde_json::Value;
use vrcx_0_application::remote::{MediaFileListParams, MediaFileTag};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_title, page_toolbar, page_toolbar_row,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};
use vrcx_0_native_kit::tile::{tile_check, TileShell};

use super::{actions, profile_edit, response_json, s, GroupDialog};
use crate::entity::actions::toast;
use crate::entity::json::first_text;
use crate::entity::user::image_url;

/// `GROUP_PROFILE_MEDIA_SECTIONS`: the profile field, the file tag, the
/// title key and the tile's "use" key.
struct Section {
    banner: bool,
    field: &'static str,
    tag: MediaFileTag,
    tag_name: &'static str,
    title_key: &'static str,
    use_key: &'static str,
}

const SECTIONS: [Section; 2] = [
    Section {
        banner: true,
        field: "bannerId",
        tag: MediaFileTag::Gallery,
        tag_name: "gallery",
        title_key: "dialog.group.label.banner",
        use_key: "dialog.group.actions.use_banner",
    },
    Section {
        banner: false,
        field: "iconId",
        tag: MediaFileTag::Icon,
        tag_name: "icon",
        title_key: "dialog.group.label.group_icon",
        use_key: "dialog.group.actions.use_group_icon",
    },
];

/// The panel's state, kept on the dialog (`GroupDialog::media`).
#[derive(Default)]
pub(super) struct MediaState {
    /// The files of each section, newest first.
    files: [Vec<Value>; 2],
    loading: [bool; 2],
    /// `mutatingKey`: `<field>:<file id>` while a tile's request is out.
    mutating: String,
}

// ---------------------------------------------------------- The model

/// `getLatestFileUrl`: the newest version's file URL.
pub(super) fn latest_file_url(file: &Value) -> String {
    file.get("versions")
        .and_then(Value::as_array)
        .and_then(|versions| versions.last())
        .and_then(|version| version.get("file"))
        .and_then(|file| file.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `/^file_[\w-]+_blob$/i`.
fn is_blob_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .strip_prefix("file_")
        .and_then(|rest| rest.strip_suffix("_blob"))
        .is_some_and(|middle| {
            !middle.is_empty()
                && middle
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

/// `getUsefulDisplayName`: the file's own name unless it only repeats the
/// id or is a `file_..._blob` upload name.
pub(super) fn useful_display_name(file: &Value) -> String {
    let id = s(Some(file), "id");
    let visible = first_text([s(Some(file), "displayName"), s(Some(file), "name")]);
    if visible.is_empty() || visible == id || is_blob_name(&visible) {
        String::new()
    } else {
        visible
    }
}

// ---------------------------------------------------------- The state

impl GroupDialog {
    /// `onEditProfileMedia`: shows the panel and loads its files.
    pub(super) fn open_media(&mut self, cx: &mut Context<Self>) {
        if self.media.is_some() {
            return;
        }
        self.media = Some(MediaState::default());
        for index in 0..SECTIONS.len() {
            self.load_media(index, cx);
        }
        cx.notify();
    }

    /// The uploaded images changed: the open panel lists them again.
    pub(super) fn reload_media(&mut self, cx: &mut Context<Self>) {
        if self.media.is_some() {
            for index in 0..SECTIONS.len() {
                self.load_media(index, cx);
            }
        }
    }

    /// `onBack`.
    pub(super) fn close_media(&mut self, cx: &mut Context<Self>) {
        self.media = None;
        cx.notify();
    }

    /// `refreshSection`: `getFileList({ n: 100, tag })`, newest first.
    fn load_media(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if let Some(state) = self.media.as_mut() {
            state.loading[index] = true;
        }
        let tag = SECTIONS[index].tag;
        let tag_name = SECTIONS[index].tag_name;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .media_files(MediaFileListParams {
                            n: Some(100),
                            tag: Some(tag),
                            ..Default::default()
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat file request failed")
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                let Some(state) = d.media.as_mut() else {
                    return;
                };
                state.loading[index] = false;
                match result {
                    // A failure keeps the files already listed.
                    Ok(Value::Array(files)) => {
                        state.files[index] = files.into_iter().rev().collect()
                    }
                    Ok(_) => state.files[index] = Vec::new(),
                    Err(message) => {
                        let title = if message.trim().is_empty() {
                            t_with(
                                "view.tools.toast.failed_to_load_value",
                                &[("value", tag_name.to_string())],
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
}

/// `applyProfileMedia`: `onUpdateProfile({ ...profileUpdate, [field]:
/// fileId })`; the tile is busy until it is done. Called from a click, not
/// from inside an update of the dialog.
fn use_media(this: &Entity<GroupDialog>, banner: bool, field: &str, file_id: &str, cx: &mut App) {
    let Some(group) = this.read(cx).group.clone() else {
        return;
    };
    let Some(params) = profile_edit::media_update(&group, banner, file_id) else {
        return;
    };
    let key = format!("{field}:{file_id}");
    this.update(cx, |d, cx| {
        if let Some(state) = d.media.as_mut() {
            state.mutating = key.clone();
        }
        cx.notify();
    });
    let target = this.clone();
    let done_target = this.clone();
    actions::update_profile(
        &target,
        params,
        move |_, cx| {
            done_target.update(cx, |d, cx| {
                if let Some(state) = d.media.as_mut() {
                    if state.mutating == key {
                        state.mutating.clear();
                    }
                }
                cx.notify();
            });
        },
        cx,
    );
}

// ---------------------------------------------------------- The view

/// One file's tile (`ProfileMediaThumbnail`).
#[allow(clippy::too_many_arguments)]
fn thumbnail(
    section: &Section,
    file: &Value,
    index: usize,
    current: &str,
    disabled: bool,
    mutating: &str,
    this: &Entity<GroupDialog>,
    wide: bool,
    endpoint: &str,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let id = s(Some(file), "id").to_string();
    let url = latest_file_url(file);
    let display = useful_display_name(file);
    let is_current = !id.is_empty() && id == current;
    let is_mutating = mutating == format!("{}:{id}", section.field);
    let inert = disabled || is_mutating || is_current;
    // `size-20 sm:size-24` for icons; `h-20 w-[6.667rem] sm:h-24 sm:w-32`
    // for the banner.
    let (w, h): (f32, f32) = if section.banner {
        if wide {
            (128., 96.)
        } else {
            (106.67, 80.)
        }
    } else if wide {
        (96., 96.)
    } else {
        (80., 80.)
    };
    let image: AnyElement = if url.is_empty() {
        icon("image", 16., p.get("muted-foreground")).into_any_element()
    } else {
        AnimatedImage::new(
            SharedString::from(format!("group-media-{}-img-{index}", section.field)),
            image_url(&url, 256, endpoint),
        )
        .fit(ObjectFit::Cover)
        .size_hint(w.max(h))
        .into_any_element()
    };
    let body = div()
        .flex()
        .size_full()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(p.get("muted"))
        .text_color(p.get("muted-foreground"))
        .child(image);
    let mut tile = TileShell::new(
        SharedString::from(format!("group-media-{}-{index}", section.field)),
        is_current,
        cx,
    )
    .inert(inert)
    .size_full()
    .p(px(0.))
    .child(body);
    if is_current {
        tile = tile.child(tile_check(cx));
    }
    let (banner, field) = (section.banner, section.field);
    if !inert {
        let this = this.clone();
        let file_id = id.clone();
        tile = tile.on_activate(move |_, cx| use_media(&this, banner, field, &file_id, cx));
    }
    let title = format!(
        "{}: {}",
        t(section.use_key, cx),
        if display.is_empty() { &id } else { &display }
    );
    hint_tooltip(
        SharedString::from(format!("group-media-{}-tip-{index}", section.field)),
        div()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .when(inert, |el| el.opacity(0.64))
            .child(tile),
        title,
    )
    .into_any_element()
}

/// The panel itself (`ProfileMediaPanel`).
pub(super) fn media_panel(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let Some(state) = d.media.as_ref() else {
        return div().into_any_element();
    };
    let wide = css(window.viewport_size().width) >= 640.;
    let endpoint = d.session.read(cx).endpoint.clone();
    let busy = d.busy();
    let disabled = busy || !state.mutating.is_empty();
    let group = d.group.as_ref();

    let toolbar = page_toolbar().child(
        page_toolbar_row()
            .child(page_back_button(
                "group-media-back",
                t("common.actions.back", cx),
                {
                    let this = this.clone();
                    move |_, _, cx| this.update(cx, |d, cx| d.close_media(cx))
                },
                cx,
            ))
            .child(div().min_w_0().child(page_title(
                t("dialog.group.actions.edit_profile_media", cx),
                cx,
            ))),
    );

    let cards: Vec<AnyElement> = SECTIONS
        .iter()
        .enumerate()
        .map(|(section_index, section)| {
            let current = s(group, section.field);
            let files = &state.files[section_index];
            let content: AnyElement = if state.loading[section_index] && files.is_empty() {
                loading_state(
                    SharedString::from(format!("group-media-loading-{}", section.tag_name)),
                    "",
                    EmptyVariant::Bare,
                    cx,
                )
                .min_h(px(128.))
                .into_any_element()
            } else if files.is_empty() {
                let description = t("dialog.user.profile_media.empty_description", cx);
                empty_state(
                    t("dialog.user.profile_media.empty_title", cx),
                    Some(description.as_ref()),
                    EmptyVariant::Bare,
                    cx,
                )
                .icon("image")
                .min_h(px(128.))
                .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(files.iter().enumerate().map(|(i, file)| {
                        thumbnail(
                            section,
                            file,
                            i,
                            current,
                            disabled,
                            &state.mutating,
                            this,
                            wide,
                            &endpoint,
                            cx,
                        )
                    }))
                    .into_any_element()
            };
            // `bg-card/40 flex min-w-0 flex-col gap-3 rounded-lg border p-3`.
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(12.))
                .p(px(12.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("card", 40.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(text::BASE))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(t(section.title_key, cx)),
                )
                .child(content)
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(12.))
        .child(toolbar)
        .child(
            div()
                .id("group-media-scroll")
                .flex_1()
                .min_h_0()
                .smooth_scroll_y(window, cx)
                .pr(px(4.))
                .child(div().flex().flex_col().gap(px(12.)).children(cards)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_latest_version_gives_the_url() {
        let file = json!({
            "versions": [
                { "file": { "url": "https://old" } },
                { "file": { "url": "https://new" } },
            ]
        });
        assert_eq!(latest_file_url(&file), "https://new");
        assert_eq!(latest_file_url(&json!({ "versions": [] })), "");
        assert_eq!(latest_file_url(&json!({})), "");
    }

    #[test]
    fn upload_names_are_not_useful_display_names() {
        assert_eq!(
            useful_display_name(&json!({ "id": "file_1", "displayName": "My banner" })),
            "My banner"
        );
        assert_eq!(
            useful_display_name(&json!({ "id": "file_1", "name": "Named" })),
            "Named"
        );
        assert_eq!(
            useful_display_name(&json!({ "id": "file_1", "displayName": "file_1" })),
            ""
        );
        assert_eq!(
            useful_display_name(&json!({ "id": "file_1", "name": "file_ab-12_blob" })),
            ""
        );
        assert_eq!(
            useful_display_name(&json!({ "id": "file_1", "name": "FILE_AB_BLOB" })),
            ""
        );
        assert_eq!(useful_display_name(&json!({ "id": "file_1" })), "");
    }
}
