//! The group dialog's `photos` tab: `GroupGalleryPanel` (display only: the
//! gallery tabs, each one's description, visibility and image grid, and
//! the image preview). The gallery editor (create / edit / delete a
//! gallery, add / delete an image: `useGroupGalleryEditor`,
//! `GroupGalleryImageField`) is outward, so it is not ported.

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, FontWeight, ObjectFit, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupGalleryInput;
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Tabs};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::{response_json, s, GroupDialog};
use crate::entity::actions::image_preview;
use crate::entity::user::image_url;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Status {
    #[default]
    Idle,
    Running,
    Ready,
}

/// A `GroupGalleryPhotoRow`: the file row with `$galleryId` and
/// `$galleryName`.
struct Photo {
    gallery_id: String,
    gallery_name: String,
    row: Value,
}

/// This tab's state, kept on the dialog (`GroupDialog::photos`).
#[derive(Default)]
pub(super) struct PhotosState {
    status: Status,
    rows: Vec<Photo>,
    /// `gallerySignature`: the galleries the rows were loaded for.
    signature: String,
    /// `selectedGallery`.
    selected: String,
    generation: u64,
}

/// `VRCHAT_API_DEFAULT_PAGE_SIZE` and `VRCHAT_PROFILE_MAX_PAGES`.
const PAGE_SIZE: i32 = 100;
const MAX_PAGES: i32 = 50;

/// `group.galleries` with an id: `(id, name)`.
fn galleries(group: Option<&Value>) -> Vec<(String, String)> {
    group
        .and_then(|g| g.get("galleries"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let id = s(Some(g), "id");
            if id.is_empty() {
                return None;
            }
            let name = s(Some(g), "name");
            Some((
                id.to_string(),
                if name.is_empty() { id } else { name }.to_string(),
            ))
        })
        .collect()
}

impl GroupDialog {
    /// `loadTab('photos')`: `getAllGroupGallery` for each gallery
    /// (`Promise.allSettled`: a gallery that fails has no rows).
    fn load_photos(&mut self, cx: &mut Context<Self>) {
        let list = galleries(self.group.as_ref());
        self.photos.signature = list
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>()
            .join("|");
        self.photos.status = Status::Running;
        self.photos.generation += 1;
        let generation = self.photos.generation;
        let group_id = self.group_id.clone();
        self.run(
            cx,
            move |h| async move {
                let mut rows: Vec<Photo> = Vec::new();
                for (gallery_id, gallery_name) in list {
                    for page in 0..MAX_PAGES {
                        let input = VrchatGroupGalleryInput {
                            group_id: group_id.clone(),
                            gallery_id: gallery_id.clone(),
                            n: PAGE_SIZE,
                            offset: page * PAGE_SIZE,
                        };
                        let Ok(response) = h.groups().gallery(input).await else {
                            break;
                        };
                        let Ok(json) = response_json(&response, "") else {
                            break;
                        };
                        // `responseRows(json, 'files')`.
                        let page_rows: Vec<Value> = match &json {
                            Value::Array(a) => a.clone(),
                            other => other
                                .get("files")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default(),
                        };
                        let count = page_rows.len() as i32;
                        rows.extend(page_rows.into_iter().map(|row| Photo {
                            gallery_id: gallery_id.clone(),
                            gallery_name: gallery_name.clone(),
                            row,
                        }));
                        if count < PAGE_SIZE {
                            break;
                        }
                    }
                }
                rows
            },
            move |d, rows, cx| {
                if d.photos.generation != generation {
                    return;
                }
                d.photos.rows = rows;
                d.photos.status = Status::Ready;
                cx.notify();
            },
        );
    }
}

/// `firstText`: the first non-empty string.
fn first_text<'a>(values: impl IntoIterator<Item = &'a str>) -> &'a str {
    values.into_iter().find(|v| !v.is_empty()).unwrap_or("")
}

/// `getGroupRowRawImage`.
pub(super) fn raw_image(row: &Value) -> String {
    let latest = row
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|v| v.last());
    let file_url = s(latest.and_then(|v| v.get("file")), "url");
    let fallback = first_text([
        s(Some(row), "imageUrl"),
        s(Some(row), "thumbnailImageUrl"),
        s(Some(row), "iconUrl"),
        s(Some(row), "fileUrl"),
        s(Some(row), "url"),
    ]);
    first_text([file_url, fallback]).to_string()
}

/// `getGroupRowLabel`.
fn row_label(photo: &Photo) -> String {
    let row = Some(&photo.row);
    let user = photo.row.get("user").filter(|u| u.is_object());
    let label = first_text([
        s(row, "title"),
        s(user, "displayName"),
        s(row, "displayName"),
        s(row, "name"),
        s(row, "imageUrl"),
    ]);
    let label = if label.is_empty() { "\u{2014}" } else { label };
    if photo.gallery_name.is_empty() {
        label.to_string()
    } else {
        format!("{}: {label}", photo.gallery_name)
    }
}

/// `groupGalleryVisibility`.
fn visibility(gallery: &Value) -> &'static str {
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

/// `GroupDialogTabPanels`' `photos` tab: `GroupGalleryPanel`.
pub(super) fn photos_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    let list = galleries(d.group.as_ref());
    let signature = list
        .iter()
        .map(|(id, _)| id.as_str())
        .collect::<Vec<_>>()
        .join("|");
    if d.photos.status == Status::Idle
        || (d.photos.status == Status::Ready && d.photos.signature != signature)
    {
        d.load_photos(cx);
    }
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let title = t("dialog.group.gallery.header", cx);
    let empty = |cx: &gpui::App| {
        empty_state(title.clone(), None, EmptyVariant::Panel, cx)
            .bordered()
            .min_h(px(128.))
            .into_any_element()
    };
    let content: AnyElement = if d.photos.status != Status::Ready {
        loading_state(
            "group-photos-loading",
            t("dialog.group.loading.loading", cx),
            EmptyVariant::Panel,
            cx,
        )
        .min_h(px(128.))
        .into_any_element()
    } else if list.is_empty() {
        empty(cx)
    } else {
        let active = list
            .iter()
            .position(|(id, _)| *id == d.photos.selected)
            .unwrap_or(0);
        let (gallery_id, _) = &list[active];
        let gallery = d
            .group
            .as_ref()
            .and_then(|g| g.get("galleries"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|g| s(Some(g), "id") == gallery_id))
            .cloned()
            .unwrap_or(Value::Null);
        let count = |id: &str| d.photos.rows.iter().filter(|r| r.gallery_id == id).count();
        let tabs = Tabs::new(
            "group-photos-tabs",
            list.iter()
                .map(|(_, name)| SharedString::from(name.clone())),
        )
        .counts(list.iter().map(|(id, _)| Some(count(id))))
        .selected(active)
        .on_select({
            let this = this.clone();
            let ids: Vec<String> = list.iter().map(|(id, _)| id.clone()).collect();
            move |i, _, cx| {
                if let Some(id) = ids.get(i) {
                    this.update(cx, |d, cx| {
                        d.photos.selected = id.clone();
                        cx.notify();
                    });
                }
            }
        });
        let endpoint = d.session.read(cx).endpoint.clone();
        let rows: Vec<&Photo> = d
            .photos
            .rows
            .iter()
            .filter(|r| r.gallery_id == *gallery_id)
            .collect();
        let width = f32::from(window.viewport_size().width);
        let columns = if width >= 1024. {
            3
        } else if width >= 640. {
            2
        } else {
            1
        };
        let grid: AnyElement = if rows.is_empty() {
            empty(cx)
        } else {
            let max_height = f32::from(window.viewport_size().height) * 0.6;
            div()
                .id("group-photos-grid")
                .grid()
                .grid_cols(columns)
                .gap(px(16.))
                .max_h(px(max_height))
                .overflow_y_scroll()
                .p(px(4.))
                .pt(px(8.))
                .children(rows.iter().enumerate().map(|(index, photo)| {
                    let image = image_url(&raw_image(&photo.row), 256, &endpoint);
                    let label = row_label(photo);
                    let raw = raw_image(&photo.row);
                    let preview_title = label.clone();
                    let preview_url = if raw.is_empty() {
                        String::new()
                    } else {
                        image_url(&raw, 1024, &endpoint)
                    };
                    div()
                        .id(("group-photo", index))
                        .min_w_0()
                        .overflow_hidden()
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.get("state-hover-surface")))
                        .on_click(move |_, window, cx| {
                            if !preview_url.is_empty() {
                                image_preview(
                                    (preview_url.clone(), preview_title.clone()),
                                    window,
                                    cx,
                                );
                            }
                        })
                        .child(if image.is_empty() {
                            // `bg-muted flex h-52 w-full items-center justify-center`.
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(208.))
                                .w_full()
                                .bg(p.get("muted"))
                                .child(icon("image", 16., muted))
                                .into_any_element()
                        } else {
                            // `max-h-52 w-full object-contain`.
                            div()
                                .h(px(208.))
                                .w_full()
                                .child(
                                    AnimatedImage::new(("group-photo-image", index), image)
                                        .fit(ObjectFit::Contain)
                                        .size_hint(256.),
                                )
                                .into_any_element()
                        })
                }))
                .into_any_element()
        };
        let description = s(Some(&gallery), "description").to_string();
        let info = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(muted)
                    .child(description),
            )
            .child(
                Badge::new(t(
                    &format!("dialog.group.gallery.visibility_{}", visibility(&gallery)),
                    cx,
                ))
                .variant(BadgeVariant::Outline),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(8.)).child(tabs))
            .child(info)
            .child(grid)
            .into_any_element()
    };
    entity_dialog_tab_content("group-dialog-photos")
        .child(content)
        .into_any_element()
}
