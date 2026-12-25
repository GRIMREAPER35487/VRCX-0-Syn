//! The group dialog's `photos` tab: `GroupGalleryPanel` (the gallery tabs,
//! each one's description, visibility and image grid, the image preview and
//! the gallery editor's buttons: new / edit / delete gallery, add / delete
//! image, behind [`super::gallery_editor`]).

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FontWeight, ObjectFit, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupGalleryInput;
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Tabs,
};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::gallery_editor::{self, Target};
use super::{response_json, s, GroupDialog};
use crate::entity::actions::image_preview;
use crate::entity::json::first_text;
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

/// `gallerySignature`, with the names: each photo keeps its gallery's name,
/// so a rename reads them again.
fn gallery_signature(list: &[(String, String)]) -> String {
    list.iter()
        .map(|(id, name)| format!("{id}={name}"))
        .collect::<Vec<_>>()
        .join("|")
}

/// The rows after a load: a gallery that failed keeps the rows it had.
fn merge_failed(old: Vec<Photo>, mut new: Vec<Photo>, failed: &[String]) -> Vec<Photo> {
    if !failed.is_empty() {
        new.retain(|photo| !failed.contains(&photo.gallery_id));
        new.extend(
            old.into_iter()
                .filter(|photo| failed.contains(&photo.gallery_id)),
        );
    }
    new
}

impl GroupDialog {
    /// Reads the photos again if they were read before.
    pub(super) fn reload_loaded_photos(&mut self, cx: &mut Context<Self>) {
        if self.photos.status != Status::Idle {
            self.load_photos(cx);
        }
    }

    /// `loadTab('photos')`: `getAllGroupGallery` for each gallery
    /// (`Promise.allSettled`: a gallery that fails has no rows).
    fn load_photos(&mut self, cx: &mut Context<Self>) {
        let list = galleries(self.group.as_ref());
        self.photos.signature = gallery_signature(&list);
        self.photos.status = Status::Running;
        self.photos.generation += 1;
        let generation = self.photos.generation;
        let group_id = self.group_id.clone();
        self.run(
            cx,
            move |h| async move {
                let mut rows: Vec<Photo> = Vec::new();
                let mut failed: Vec<String> = Vec::new();
                for (gallery_id, gallery_name) in list {
                    for page in 0..MAX_PAGES {
                        let input = VrchatGroupGalleryInput {
                            group_id: group_id.clone(),
                            gallery_id: gallery_id.clone(),
                            n: PAGE_SIZE,
                            offset: page * PAGE_SIZE,
                        };
                        let Ok(response) = h.groups().gallery(input).await else {
                            failed.push(gallery_id.clone());
                            break;
                        };
                        let Ok(json) = response_json(&response, "") else {
                            failed.push(gallery_id.clone());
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
                (rows, failed)
            },
            move |d, (rows, failed), cx| {
                if d.photos.generation != generation {
                    return;
                }
                let old = std::mem::take(&mut d.photos.rows);
                d.photos.rows = merge_failed(old, rows, &failed);
                d.photos.status = Status::Ready;
                cx.notify();
            },
        );
    }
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
    first_text([file_url, &fallback])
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
    let label = if label.is_empty() {
        "\u{2014}".to_string()
    } else {
        label
    };
    if photo.gallery_name.is_empty() {
        label.to_string()
    } else {
        format!("{}: {label}", photo.gallery_name)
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
    let signature = gallery_signature(&list);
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
    let content: AnyElement = if d.photos.status != Status::Ready && d.photos.rows.is_empty() {
        loading_state(
            "group-photos-loading",
            t("dialog.group.loading.loading", cx),
            EmptyVariant::Panel,
            cx,
        )
        .min_h(px(128.))
        .into_any_element()
    } else if list.is_empty() {
        let access = d
            .group
            .as_ref()
            .map(|g| gallery_editor::access(g, &d.current_user_id(cx)));
        let target = gallery_target(d, this);
        let create = access
            .as_ref()
            .is_some_and(|a| a.manage_all)
            .then(|| create_button(&target, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(create)
            .child(empty(cx))
            .into_any_element()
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
        let access = d
            .group
            .as_ref()
            .map(|g| gallery_editor::access(g, &d.current_user_id(cx)));
        let target = gallery_target(d, this);
        let rows: Vec<&Photo> = d
            .photos
            .rows
            .iter()
            .filter(|r| r.gallery_id == *gallery_id)
            .collect();
        let width = css(window.viewport_size().width);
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
            let max_height = css(window.viewport_size().height) * 0.6;
            div()
                .id("group-photos-grid")
                .grid()
                .grid_cols(columns)
                .gap(px(16.))
                .max_h(px(max_height))
                .smooth_scroll_y(window, cx)
                .p(px(4.))
                .pt(px(8.))
                .children(rows.iter().enumerate().map(|(index, photo)| {
                    let raw = raw_image(&photo.row);
                    let image = image_url(&raw, 256, &endpoint);
                    let preview_title = row_label(photo);
                    let preview_url = if raw.is_empty() {
                        String::new()
                    } else {
                        image_url(&raw, 1024, &endpoint)
                    };
                    let inner = div()
                        .id(("group-photo", index))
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
                        });
                    let delete = access
                        .as_ref()
                        .filter(|a| gallery_editor::can_delete_image(a, &gallery, &photo.row));
                    let delete_button = delete.map(|_| {
                        let target = target.clone();
                        let row = photo.row.clone();
                        let gallery_id = photo.gallery_id.clone();
                        div().flex().justify_end().p(px(4.)).child(
                            Button::new(
                                ("group-photo-delete", index),
                                t("dialog.group.gallery.delete_image", cx),
                            )
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .icon("trash-2")
                            .disabled(gallery_editor::saving(cx))
                            .on_click(move |_, window, cx| {
                                gallery_editor::remove_image(&target, &row, &gallery_id, window, cx)
                            }),
                        )
                    });
                    div()
                        .id(("group-photo-wrap", index))
                        .min_w_0()
                        .overflow_hidden()
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .child(inner)
                        .children(delete_button)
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
                    &format!(
                        "dialog.group.gallery.visibility_{}",
                        super::gallery_editor::visibility(&gallery)
                    ),
                    cx,
                ))
                .variant(BadgeVariant::Outline),
            );
        let toolbar = gallery_toolbar(access.as_ref(), &gallery, &target, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(8.)).child(tabs))
            .child(info)
            .children(toolbar)
            .child(grid)
            .into_any_element()
    };
    entity_dialog_tab_content("group-dialog-photos", window, cx)
        .child(content)
        .into_any_element()
}

/// The editor's target: the group, and what to reload after a change
/// (`onGalleriesChanged` loads the group, `onImagesChanged` the photos).
fn gallery_target(d: &GroupDialog, this: &Entity<GroupDialog>) -> Target {
    let group = d.group.as_ref();
    let name = s(group, "name");
    let name = if name.is_empty() {
        d.group_id.as_str()
    } else {
        name
    };
    let (on_galleries, on_images) = (this.clone(), this.clone());
    Target {
        session: d.session.clone(),
        group_id: d.group_id.clone(),
        group_name: name.to_string(),
        // The editor announced the change; this dialog reads what it shows.
        galleries_changed: std::rc::Rc::new(move |cx| {
            on_galleries.update(cx, |d, cx| {
                d.groups_seen.mark();
                d.load_group(cx);
            })
        }),
        images_changed: std::rc::Rc::new(move |cx| {
            on_images.update(cx, |d, cx| {
                d.groups_seen.mark();
                d.reload_loaded_photos(cx);
                cx.notify();
            })
        }),
    }
}

fn create_gallery_button(target: &Target, busy: bool, cx: &gpui::App) -> Button {
    let target = target.clone();
    Button::new("group-gallery-create", t("dialog.group.gallery.create", cx))
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .icon("plus")
        .disabled(busy)
        .on_click(move |_, window, cx| gallery_editor::open_form(&target, None, window, cx))
}

fn create_button(target: &Target, cx: &gpui::App) -> AnyElement {
    div()
        .flex()
        .justify_end()
        .child(create_gallery_button(
            target,
            gallery_editor::saving(cx),
            cx,
        ))
        .into_any_element()
}

/// `GroupGalleryPanel`'s buttons: new gallery and delete (managers of the
/// group), edit (managers of this gallery), add image (who may submit).
fn gallery_toolbar(
    access: Option<&gallery_editor::Access>,
    gallery: &Value,
    target: &Target,
    cx: &gpui::App,
) -> Option<AnyElement> {
    let access = access?;
    let busy = gallery_editor::saving(cx);
    let mut row = div().flex().flex_wrap().justify_end().gap(px(8.));
    let mut any = false;
    if access.manage_all {
        any = true;
        row = row.child(create_gallery_button(target, busy, cx));
    }
    if gallery_editor::can_submit(access, gallery) {
        any = true;
        let (target, gallery) = (target.clone(), gallery.clone());
        row = row.child(
            Button::new(
                "group-gallery-add-image",
                t("dialog.group.gallery.add_image", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("image-plus")
            .disabled(busy)
            .on_click(move |_, window, cx| {
                gallery_editor::open_add_image(&target, &gallery, window, cx)
            }),
        );
    }
    if gallery_editor::can_manage(access, gallery) {
        any = true;
        let (edit_target, edit_gallery) = (target.clone(), gallery.clone());
        row = row.child(
            Button::new("group-gallery-edit", t("dialog.group.gallery.edit", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("pencil")
                .disabled(busy)
                .on_click(move |_, window, cx| {
                    gallery_editor::open_form(&edit_target, Some(&edit_gallery), window, cx)
                }),
        );
    }
    // Only group-wide gallery managers delete a gallery.
    if access.manage_all {
        let (del_target, del_gallery) = (target.clone(), gallery.clone());
        row = row.child(
            Button::new("group-gallery-delete", t("dialog.group.gallery.delete", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("trash-2")
                .disabled(busy)
                .on_click(move |_, window, cx| {
                    gallery_editor::remove_gallery(&del_target, &del_gallery, window, cx)
                }),
        );
    }
    any.then(|| row.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_a_gallery_changes_the_signature() {
        let list = |name: &str| vec![("gal_1".to_string(), name.to_string())];
        assert_ne!(
            gallery_signature(&list("Old")),
            gallery_signature(&list("New"))
        );
    }

    #[test]
    fn a_gallery_that_fails_to_reload_keeps_its_rows() {
        let photo = |gallery: &str, id: &str| Photo {
            gallery_id: gallery.into(),
            gallery_name: String::new(),
            row: serde_json::json!({ "id": id }),
        };
        let merged = merge_failed(
            vec![photo("a", "old_a"), photo("b", "old_b")],
            vec![photo("a", "new_a")],
            &["b".to_string()],
        );
        let ids: Vec<_> = merged.iter().map(|p| s(Some(&p.row), "id")).collect();
        assert_eq!(ids, ["new_a", "old_b"]);
    }
}
