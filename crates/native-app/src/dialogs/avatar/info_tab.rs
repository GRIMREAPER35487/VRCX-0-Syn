//! `AvatarDialogInfoTab` and `AvatarDialogGalleryTab`.

use gpui::{div, prelude::*, AnyElement, App, Entity, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, spinner, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{format_date_filter, time_to_text, DateFilter, TimeUnitLabels};
use vrcx_0_native_kit::entity_dialog::{
    entity_dialog_tab_content, entity_info_section, entity_info_sections, EntityInfoBlock,
    EntityInfoGrid, GridSpan,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::header::rank_label;
use super::{actions, gallery, platform_rows, s, strings, AvatarDialog, GalleryLoad};
use crate::entity::actions::{image_preview, open_user};
use crate::entity::memo::{entity_memo_textarea, SaveMemo};
use crate::entity::text::date_prefs;

const DASH: &str = "\u{2014}";

/// `AvatarDialogTagList`: outline badges, `trim_prefix` taken off each.
fn tag_list(tags: &[String], trim_prefix: &str) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .children(tags.iter().map(|tag| {
            let label = if trim_prefix.is_empty() {
                tag.clone()
            } else {
                tag.replacen(trim_prefix, "", 1)
            };
            Badge::new(label).variant(BadgeVariant::Outline)
        }))
        .into_any_element()
}

/// `getCurrentAvatarLiveWearTime` (`avatarWearTimeService.ts`): the stored
/// `$timeSpent` plus, while the game runs and this is the avatar the user
/// wears now, the time since `$previousAvatarSwapTime`.
fn current_avatar_live_wear_time(
    avatar_id: &str,
    base: f64,
    game_running: bool,
    current_user: &Value,
    now_ms: f64,
) -> f64 {
    let avatar_id = avatar_id.trim();
    let worn = current_user
        .get("currentAvatar")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if avatar_id.is_empty() || !game_running || worn != avatar_id {
        return base;
    }
    let started = current_user
        .get("$previousAvatarSwapTime")
        .and_then(Value::as_f64)
        .filter(|t| t.is_finite() && *t > 0.)
        .unwrap_or(0.);
    if started == 0. {
        return base;
    }
    base + (now_ms - started).max(0.)
}

/// `getAttributes`: the styles and the future-proofing note.
fn attributes(d: &AvatarDialog, cx: &App) -> Vec<String> {
    let avatar = d.avatar.as_ref();
    let styles = avatar.and_then(|a| a.get("styles"));
    let styles = ["primary", "secondary"]
        .into_iter()
        .map(|k| s(styles, k))
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let future_proof = !s(avatar, "unityPackageUrl").is_empty()
        || !s(avatar.and_then(|a| a.get("unityPackage")), "url").is_empty();
    let mut out = Vec::new();
    if !styles.is_empty() {
        out.push(format!(
            "{} {styles}",
            t("view.favorite.avatars.styles", cx)
        ));
    }
    if future_proof {
        out.push(t("dialog.avatar.tags.future_proofing", cx).to_string());
    }
    out
}

/// A `created_at` / `updated_at` as `formatDateFilter(value, 'long')`.
fn long_date(d: &AvatarDialog, value: &str, cx: &App) -> String {
    format_date_filter(value, DateFilter::Long, &date_prefs(d.session.read(cx)))
}

/// `AvatarDialogInfoTab`.
pub(super) fn info_tab(
    d: &AvatarDialog,
    this: &Entity<AvatarDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let avatar = d.avatar.as_ref();
    let mut sections = entity_info_sections();
    if !d.detail.is_empty() {
        sections = sections.child(
            div()
                .p(px(10.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(14.))
                .child(d.detail.clone()),
        );
    }

    // Personal: the memo, the time spent and the local tags.
    let on_save: SaveMemo = {
        let this = this.clone();
        std::rc::Rc::new(move |memo, cx| actions::save_memo(&this, memo, cx))
    };
    let mut personal = EntityInfoGrid::new("avatar-dialog-personal").item(
        GridSpan::Full,
        entity_memo_textarea(
            "avatar-dialog-memo",
            t("dialog.avatar.info.memo", cx),
            &d.memo,
            &t("dialog.avatar.info.memo_placeholder", cx),
            Some(on_save),
            window,
            cx,
        ),
    );
    let base_time_spent = avatar
        .and_then(|a| a.get("$timeSpent"))
        .and_then(Value::as_f64)
        .unwrap_or(0.);
    let time_spent = {
        let session = d.session.read(cx);
        current_avatar_live_wear_time(
            &d.avatar_id,
            base_time_spent,
            session.game_running,
            &session.current_user,
            chrono::Utc::now().timestamp_millis() as f64,
        )
    };
    if time_spent > 0. {
        personal = personal.block(
            EntityInfoBlock::new(
                "avatar-dialog-time-spent",
                t("dialog.avatar.info.time_spent", cx),
            )
            .value(time_to_text(
                time_spent,
                false,
                &TimeUnitLabels::default(),
                " ",
            )),
        );
    }
    let local_tags: Vec<String> = avatar
        .and_then(|a| a.get("$tags"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|row| s(Some(row), "tag").to_string())
                .filter(|tag| !tag.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if !local_tags.is_empty() {
        personal = personal.block(
            EntityInfoBlock::new(
                "avatar-dialog-local-tags",
                t("dialog.avatar.label.local_tags", cx),
            )
            .full()
            .child(tag_list(&local_tags, "")),
        );
    }
    sections = sections.child(entity_info_section(
        t("dialog.avatar.info.sections.personal", cx),
        personal,
        cx,
    ));

    // Details: author, version and dates.
    let author_name = s(avatar, "authorName");
    let author_id = s(avatar, "authorId").to_string();
    let mut author = EntityInfoBlock::new("avatar-dialog-author", t("table.import.author", cx))
        .value(if author_name.is_empty() {
            DASH
        } else {
            author_name
        });
    if !author_id.is_empty() {
        let title = author_name.to_string();
        author = author
            .on_click(move |window, cx| open_user((author_id.clone(), title.clone()), window, cx));
    }
    let mut details = EntityInfoGrid::new("avatar-dialog-details").block(author);
    let version = match avatar.and_then(|a| a.get("version")) {
        Some(Value::Number(n)) if n.as_f64() != Some(0.) => n.to_string(),
        Some(Value::String(v)) if !v.is_empty() && v != "0" => v.clone(),
        _ => String::new(),
    };
    if !version.is_empty() {
        details = details.block(
            EntityInfoBlock::new("avatar-dialog-version", t("dialog.avatar.info.version", cx))
                .value(version),
        );
    }
    let first = |keys: [&str; 2]| {
        keys.into_iter()
            .map(|k| s(avatar, k))
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let updated = first(["updated_at", "updatedAt"]);
    if !updated.is_empty() {
        details = details.block(
            EntityInfoBlock::new(
                "avatar-dialog-updated",
                t("dialog.avatar.info.last_updated", cx),
            )
            .value(long_date(d, &updated, cx)),
        );
    }
    let created = first(["created_at", "createdAt"]);
    if !created.is_empty() {
        details = details.block(
            EntityInfoBlock::new(
                "avatar-dialog-created",
                t("dialog.avatar.info.created_at", cx),
            )
            .value(long_date(d, &created, cx)),
        );
    }
    let page = super::header::avatar_url(s(avatar, "id"));
    if let Some(block) = super::listings::listings_block(d, &page, cx) {
        details = details.block(block);
    }
    sections = sections.child(entity_info_section(
        t("dialog.avatar.info.sections.details", cx),
        details,
        cx,
    ));

    // Performance: the ratings.
    let rows = platform_rows(avatar, &d.analysis.records);
    if !rows.is_empty() {
        let (dark, muted) = (theme(cx).is_dark(), p.get("muted-foreground"));
        let mut grid = EntityInfoGrid::new("avatar-dialog-performance");
        for row in rows {
            let label = match row.key {
                "pc" => "dialog.avatar.info.pc_performance",
                "android" => "dialog.avatar.info.android_performance",
                _ => "dialog.avatar.info.ios_performance",
            };
            let color = super::header::rank_color(&row.rating, dark, muted);
            let value: SharedString = if row.rating.is_empty() {
                DASH.into()
            } else {
                rank_label(&row.rating, cx).into()
            };
            let size = super::performance_data::PLATFORMS
                .iter()
                .find(|platform| platform.key() == row.key)
                .map(|platform| {
                    s(d.analysis.records.get(platform.analysis_key()), "_fileSize").to_string()
                })
                .unwrap_or_default();
            let mut block = EntityInfoBlock::new(
                SharedString::from(format!("avatar-dialog-perf-{}", row.key)),
                t(label, cx),
            )
            .value_element(div().text_color(color).child(value));
            if !size.is_empty() {
                block = block.hint(size);
            }
            if d.show_performance_tab() {
                let this = this.clone();
                block = block.on_click(move |_, cx| {
                    this.update(cx, |d, cx| {
                        d.tab = "performance".into();
                        cx.notify();
                    })
                });
            }
            grid = grid.block(block);
        }
        sections = sections.child(entity_info_section(
            t("dialog.avatar.info.sections.performance", cx),
            grid,
            cx,
        ));
    }

    // Tags: attributes, author tags and VRChat's own.
    let tags = strings(avatar, "tags");
    let attrs = attributes(d, cx);
    let author_tags: Vec<String> = tags
        .iter()
        .filter(|tag| tag.starts_with("author_tag_"))
        .cloned()
        .collect();
    let other_tags: Vec<String> = tags
        .iter()
        .filter(|tag| !tag.starts_with("content_") && !tag.starts_with("author_tag_"))
        .cloned()
        .collect();
    if !attrs.is_empty() || !author_tags.is_empty() || !other_tags.is_empty() {
        let mut grid = EntityInfoGrid::new("avatar-dialog-tags");
        let groups: [(&'static str, &str, &[String], &str); 3] = [
            (
                "avatar-dialog-attributes",
                "dialog.avatar.info.attributes",
                &attrs,
                "",
            ),
            (
                "avatar-dialog-author-tags",
                "dialog.world.info.author_tags",
                &author_tags,
                "author_tag_",
            ),
            (
                "avatar-dialog-vrchat-tags",
                "dialog.avatar.label.vrchat_tags",
                &other_tags,
                "",
            ),
        ];
        for (id, key, tags, trim) in groups {
            if !tags.is_empty() {
                grid = grid.block(
                    EntityInfoBlock::new(id, t(key, cx))
                        .full()
                        .child(tag_list(tags, trim)),
                );
            }
        }
        sections = sections.child(entity_info_section(
            t("dialog.avatar.info.sections.tags", cx),
            grid,
            cx,
        ));
    }
    entity_dialog_tab_content("avatar-dialog-info", window, cx)
        .child(sections)
        .into_any_element()
}

/// `AvatarDialogGalleryTab`: the image, the paging and the count, and for
/// the avatar's owner the upload button and the move and delete controls.
pub(super) fn gallery_tab(
    d: &AvatarDialog,
    this: &Entity<AvatarDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let count = d.gallery_images.len();
    let manage = d.can_manage(cx);
    let edit_disabled = d.busy();
    let loading = matches!(d.gallery, GalleryLoad::Idle | GalleryLoad::Running);
    let body: AnyElement = match d.gallery {
        GalleryLoad::Idle | GalleryLoad::Running => div()
            .flex()
            .min_h(px(96.))
            .items_center()
            .justify_center()
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .child(spinner("avatar-dialog-gallery-loading", cx))
            .into_any_element(),
        _ if count == 0 => div()
            .p(px(16.))
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .text_size(px(13.))
            .text_color(muted)
            .child(t("dialog.avatar.empty.no_gallery_images", cx))
            .into_any_element(),
        _ => {
            let index = d.gallery_index.min(count - 1);
            let url = d.gallery_images[index].clone();
            let title = {
                let name = d.avatar_title();
                if name.is_empty() {
                    t("view.favorites.empty.avatar_fallback", cx).to_string()
                } else {
                    name
                }
            };
            let page = |id: &'static str, label: SharedString, step: isize| {
                let this = this.clone();
                Button::new(id, label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Outline)
                    .disabled(count <= 1)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| {
                            let n = d.gallery_images.len() as isize;
                            if n > 0 {
                                d.gallery_index =
                                    ((d.gallery_index as isize + step + n) % n) as usize;
                                cx.notify();
                            }
                        })
                    })
            };
            let image = div()
                .id("avatar-dialog-gallery-image")
                .h(px(208.))
                .w_full()
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .overflow_hidden()
                .bg(p.alpha("muted", 20.))
                .cursor_pointer()
                .on_click({
                    let url = url.clone();
                    move |_, window, cx| image_preview((url.clone(), title.clone()), window, cx)
                })
                .child(
                    RemoteImage::new(url).size_hint(296.).fallback(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("image", 32., muted)),
                    ),
                );
            // `canManageAvatar`'s controls over the image's corner.
            let controls = manage.then(|| {
                let (earlier, later, delete) = (this.clone(), this.clone(), this.clone());
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.alpha("background", 85.))
                    .p(px(4.))
                    .child(
                        Button::new(
                            "avatar-dialog-gallery-earlier",
                            t("dialog.avatar.info.gallery_move_earlier", cx),
                        )
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Ghost)
                        .disabled(edit_disabled || index == 0)
                        .on_click(move |_, _, cx| gallery::move_image(&earlier, -1, cx)),
                    )
                    .child(
                        Button::new(
                            "avatar-dialog-gallery-later",
                            t("dialog.avatar.info.gallery_move_later", cx),
                        )
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Ghost)
                        .disabled(edit_disabled || index + 1 >= count)
                        .on_click(move |_, _, cx| gallery::move_image(&later, 1, cx)),
                    )
                    .child(hint_tooltip(
                        "avatar-dialog-gallery-delete-tip",
                        Button::new("avatar-dialog-gallery-delete", "")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .icon("trash-2")
                            .disabled(edit_disabled)
                            .on_click(move |_, window, cx| {
                                gallery::delete_image(&delete, window, cx)
                            }),
                        t("dialog.avatar.info.gallery_delete_image", cx),
                    ))
            });
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().relative().child(image).children(controls))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(muted)
                        .child(page(
                            "avatar-dialog-gallery-prev",
                            t("table.pagination.previous", cx),
                            -1,
                        ))
                        .child(format!("{} / {count}", index + 1))
                        .child(page(
                            "avatar-dialog-gallery-next",
                            t("table.pagination.next", cx),
                            1,
                        )),
                )
                .into_any_element()
        }
    };
    let upload = manage.then(|| {
        let this = this.clone();
        Button::new(
            "avatar-dialog-gallery-upload",
            t("dialog.screenshot_metadata.upload", cx),
        )
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Outline)
        .icon("upload")
        .disabled(d.action_status == "gallery-upload" || loading)
        .on_click(move |_, window, cx| gallery::upload(&this, window, cx))
    });
    let grid = EntityInfoGrid::new("avatar-dialog-gallery-grid").block(
        EntityInfoBlock::new("avatar-dialog-gallery", t("dialog.avatar.info.gallery", cx))
            .full()
            .child(
                div()
                    .mt(px(8.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(upload)
                    .child(body),
            ),
    );
    entity_dialog_tab_content("avatar-dialog-gallery", window, cx)
        .child(grid)
        .into_any_element()
}

#[cfg(test)]
mod wear_time_tests {
    use super::current_avatar_live_wear_time as live;
    use serde_json::json;

    #[test]
    fn adds_live_time_only_for_the_running_current_avatar() {
        let user = json!({"currentAvatar": "avtr_live", "$previousAvatarSwapTime": 1000.});
        assert_eq!(live(" avtr_live ", 250., true, &user, 3500.), 2750.);
        assert_eq!(live("avtr_other", 250., true, &user, 3500.), 250.);
        assert_eq!(live("avtr_live", 250., true, &user, 500.), 250.);
        assert_eq!(live("avtr_live", 250., false, &user, 3500.), 250.);
        let unset = json!({"currentAvatar": "avtr_live"});
        assert_eq!(live("avtr_live", 250., true, &unset, 3500.), 250.);
    }
}
