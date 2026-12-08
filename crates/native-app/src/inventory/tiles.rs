//! `InventoryFileCard`, `InventoryItemCard` and `InventoryItemTile`: the
//! rows of the grid, built on `gallery::tiles::MediaAssetTile`.

use gpui::{AnyElement, App, IntoElement, SharedString, WeakEntity};
use serde_json::Value;
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter, DatePrefs};
use vrcx_0_native_kit::i18n::t;

use super::model::{
    decoration_type_label_key, is_archived, is_equipped_decoration, resolve_decoration_mutation,
    resolve_decoration_preview_url, resolve_description, resolve_image_url, resolve_name,
    resolve_type, Category, DecorationAction,
};
use super::InventoryPage;
use crate::entity::actions::image_preview;
use crate::gallery::emoji::emoji_image;
use crate::gallery::model::{file_id, latest_file_url, useful_display_name};
use crate::gallery::tiles::{short_asset_id, Fit, MediaAction, MediaAssetTile, MediaBadge};

/// What a tile needs from the page.
pub(super) struct TileEnv {
    pub page: WeakEntity<InventoryPage>,
    pub category: Category,
    /// `mutatingKey`.
    pub mutating: String,
    /// The signed-in user's id (`currentUserId`).
    pub user_id: String,
    /// `profileDecorationMutationPending`.
    pub decoration_pending: bool,
    pub prefs: DatePrefs,
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A JavaScript-truthy number field.
fn number_of(value: &Value, key: &str) -> Option<f64> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| *n != 0. && n.is_finite())
}

fn badge(label: impl Into<SharedString>) -> MediaBadge {
    MediaBadge {
        label: label.into(),
        icon: None,
        icon_color: None,
    }
}

/// `InventoryFileCard`: a custom emoji or sticker, the picture only.
pub(super) fn file_tile(
    env: &TileEnv,
    file: &Value,
    width: f32,
    height: f32,
    cx: &mut App,
) -> AnyElement {
    let id = file_id(file).to_string();
    let url = latest_file_url(file);
    let display = useful_display_name(file);
    let busy = env.mutating == format!("file:{id}");
    let emojis = env.category == Category::Emojis;
    let hide_name = matches!(env.category, Category::Emojis | Category::Stickers);

    let mut badges = Vec::new();
    if emojis {
        let loop_style = text_of(file, "loopStyle");
        if !loop_style.is_empty() {
            badges.push(badge(loop_style.to_string()));
        }
        let animation_style = text_of(file, "animationStyle");
        if !animation_style.is_empty() {
            badges.push(badge(animation_style.to_string()));
        }
        if let Some(fps) = number_of(file, "framesOverTime") {
            badges.push(badge(format!("{fps}{}", t("view.tools.label.fps", cx))));
        }
        if let Some(frames) = number_of(file, "frames") {
            badges.push(badge(format!(
                "{frames}{}",
                t("view.tools.label.frames", cx)
            )));
        }
    }

    let title = if display.is_empty() {
        short_asset_id(&id)
    } else {
        display.clone()
    };
    let preview_title = if display.is_empty() {
        id.clone()
    } else {
        display.clone()
    };
    let preview = {
        let url = url.clone();
        move |window: &mut gpui::Window, cx: &mut App| {
            image_preview((url.clone(), preview_title.clone()), window, cx)
        }
    };
    let delete = {
        let (page, id) = (env.page.clone(), id.clone());
        MediaAction::new("delete", t("common.actions.delete", cx))
            .icon("trash-2")
            .destructive()
            .disabled(busy)
            .on_select(move |window, cx| {
                let id = id.clone();
                let _ = page.update(cx, |page, cx| page.delete_file(id, window, cx));
            })
    };

    let mut tile = MediaAssetTile::new(
        SharedString::from(format!("inventory-file-{id}")),
        width,
        height,
    )
    .title(title)
    .subtitle(if display.is_empty() {
        String::new()
    } else {
        short_asset_id(&id)
    })
    .badges(badges)
    .image_url(url.clone())
    .fit(Fit::Contain)
    .placeholder("image")
    .menu_label(t("accessibility.more", cx))
    .on_preview(preview)
    .menu_actions([Some(delete)]);
    if hide_name {
        tile = tile.hide_content();
    }
    if emojis && !url.is_empty() {
        // `GalleryEmojiImage`: an animated emoji's sprite sheet.
        let frames = number_of(file, "frames").map(|n| n as i64).unwrap_or(0);
        let fps = number_of(file, "framesOverTime").map(|n| n as i64);
        let ping_pong = text_of(file, "loopStyle") == "pingpong";
        let element_id = SharedString::from(format!("inventory-emoji-{id}"));
        let url: SharedString = url.into();
        tile = tile.render_media(Box::new(move |_, _, window, cx| {
            emoji_image(element_id, url, frames, fps, ping_pong, window, cx)
        }));
    }
    tile.into_any_element()
}

/// `InventoryItemCard` with `InventoryItemTile`.
pub(super) fn item_tile(
    env: &TileEnv,
    item: &Value,
    width: f32,
    height: f32,
    cx: &mut App,
) -> AnyElement {
    let id = text_of(item, "id").to_string();
    let image = resolve_image_url(item);
    let name = resolve_name(item);
    let description = resolve_description(item);
    let item_type = resolve_type(item);
    let archived = is_archived(item);
    let type_label_key = decoration_type_label_key(&item_type);
    let mutation = resolve_decoration_mutation(item, &env.user_id);
    let preview_url = if type_label_key.is_some() {
        resolve_decoration_preview_url(item)
    } else {
        image.clone()
    };
    let busy = env.mutating == format!("inventory:{id}");
    let created = {
        let created = text_of(item, "created_at");
        if created.is_empty() {
            text_of(item, "createdAt")
        } else {
            created
        }
    };
    let timestamp = if created.is_empty() {
        String::new()
    } else {
        format_date_filter(created, DateFilter::Long, &env.prefs)
    };
    let title = if name.is_empty() {
        short_asset_id(&id)
    } else {
        name.clone()
    };

    let primary = if item_type == "bundle" {
        let (page, id) = (env.page.clone(), id.clone());
        Some(
            MediaAction::new(
                "consume-bundle",
                t("dialog.gallery_icons.consume_bundle", cx),
            )
            .icon("gift")
            .disabled(busy)
            .on_select(move |_, cx| {
                let id = id.clone();
                let _ = page.update(cx, |page, cx| page.consume_inventory_bundle(id, cx));
            }),
        )
    } else {
        mutation.as_ref().map(|mutation| {
            let page = env.page.clone();
            let item = item.clone();
            MediaAction::new(
                "profile-decoration",
                t(
                    if mutation.action == DecorationAction::Unequip {
                        "dialog.inventory.unequip"
                    } else {
                        "dialog.inventory.equip"
                    },
                    cx,
                ),
            )
            .disabled(busy || env.decoration_pending)
            .on_select(move |_, cx| {
                let item = item.clone();
                let _ = page.update(cx, |page, cx| page.set_decoration_equipped(item, cx));
            })
        })
    };

    let mut badges = Vec::new();
    if !item_type.is_empty() {
        badges.push(badge(match type_label_key {
            Some(key) => t(key, cx),
            None => SharedString::from(item_type.clone()),
        }));
    }
    if archived {
        badges.push(badge(t("dialog.inventory.archived", cx)));
    }

    let preview = {
        let title = if name.is_empty() { id.clone() } else { name };
        move |window: &mut gpui::Window, cx: &mut App| {
            if !preview_url.is_empty() {
                image_preview((preview_url.clone(), title.clone()), window, cx);
            }
        }
    };
    let archive = {
        let (page, id) = (env.page.clone(), id.clone());
        MediaAction::new(
            if archived { "unarchive" } else { "archive" },
            t(
                if archived {
                    "dialog.inventory.unarchive"
                } else {
                    "dialog.inventory.archive"
                },
                cx,
            ),
        )
        .icon(if archived { "rotate-ccw" } else { "archive" })
        .disabled(busy)
        .on_select(move |_, cx| {
            let id = id.clone();
            let _ = page.update(cx, |page, cx| {
                page.archive_inventory_item(id, !archived, cx)
            });
        })
    };

    let mut tile = MediaAssetTile::new(
        SharedString::from(format!("inventory-item-{id}")),
        width,
        height,
    )
    .title(title)
    .badges(badges)
    .image_url(image)
    .fit(Fit::Contain)
    .placeholder("package")
    .current(
        is_equipped_decoration(item),
        t("dialog.inventory.equipped", cx),
    )
    .menu_label(t("accessibility.more", cx))
    .on_preview(preview)
    .primary_action(primary)
    .menu_actions([Some(archive)]);
    // `meta`: the description, then the timestamp.
    if !description.is_empty() {
        tile = tile.meta(description.clone(), description);
    }
    if !timestamp.is_empty() {
        tile = tile.meta(timestamp.clone(), timestamp);
    }
    tile.into_any_element()
}
