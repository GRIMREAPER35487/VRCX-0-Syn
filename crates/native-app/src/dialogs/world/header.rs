//! `WorldDialogOverviewSection`: the rail card (the image, the name and
//! author, `WorldOverviewActions`, the warning chips, `WorldRailStat`s and
//! `WorldRailMeter`s, the last visit and platforms, the description and
//! `WorldOverviewFacts`).

use gpui::{div, prelude::*, relative, AnyElement, App, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, separator, Badge, BadgeVariant, Button, ButtonSize};
use vrcx_0_native_kit::dates::{format_date_time, DateOptions, FormatStyle};
use vrcx_0_native_kit::entity_dialog::{
    entity_action_item, entity_action_sub, entity_fact_action, entity_fact_list,
    EntityActionDropdown, EntityFactRow, EntityFactValue, EntityOverviewCard,
};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, theme};

use super::{actions, group_digits, num, owner_edit, s, strings, WorldDialog};
use crate::entity::actions::{image_preview, open_user};
use crate::entity::text::{date_prefs, translatable_text, Density};
use crate::entity::user::image_url;

const RAIL_CHIP_LIMIT: usize = 5;

/// `compactWorldId` / `compactUrl`'s middle ellipsis.
fn compact(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 18 {
        return text.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}\u{2026}{tail}")
}

fn compact_url(url: &str) -> String {
    compact(
        url.strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or(url),
    )
}

/// `vrchatWorldUrl`.
pub(super) fn world_url(id: &str) -> String {
    if id.is_empty() {
        String::new()
    } else {
        format!("https://vrchat.com/home/world/{}", encode_segment(id))
    }
}

/// `vrcxWorldDeepLink`.
pub(super) fn vrcx_url(id: &str) -> String {
    if vrcx_0_core::vrchat_ids::is_world_id(id) {
        format!("https://open.vrcx-0.dev/world/{}", id.trim())
    } else {
        String::new()
    }
}

/// `encodeURIComponent` for an id.
fn encode_segment(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// `replaceVrcPackageUrl(firstText(unityPackageUrl, unityPackage.url))`.
fn package_url(world: Option<&Value>) -> String {
    let own = s(world, "unityPackageUrl");
    let nested = s(world.and_then(|w| w.get("unityPackage")), "url");
    let url = if own.is_empty() { nested } else { own };
    url.replace("https://api.vrchat.cloud/", "https://vrchat.com/")
}

/// `platformDisplayName`.
pub(super) fn platform_name(platform: &str) -> &str {
    if platform == "Quest" {
        "Android"
    } else {
        platform
    }
}

/// `Intl.NumberFormat` with `notation: 'compact'`, one fraction digit.
fn compact_number(n: f64) -> String {
    let (div, suffix) = if n >= 1e9 {
        (1e9, "B")
    } else if n >= 1e6 {
        (1e6, "M")
    } else if n >= 1e3 {
        (1e3, "K")
    } else {
        return group_digits(n as i64);
    };
    let scaled = (n / div * 10.).round() / 10.;
    if scaled.fract() == 0. {
        format!("{}{suffix}", scaled as i64)
    } else {
        format!("{scaled}{suffix}")
    }
}

/// The tags `visibleWorldTags` returns: key and label.
pub(super) struct VisibleTags {
    pub warnings: Vec<(String, String)>,
    pub restrictions: Vec<(String, String)>,
    pub attributes: Vec<(String, String)>,
}

/// `contentTagLabel`.
fn content_tag_label(tag: &str, cx: &App) -> String {
    let key = format!("dialog.world.tags.{tag}");
    let localized = t(&key, cx).to_string();
    if localized == key {
        tag.strip_prefix("content_").unwrap_or(tag).to_string()
    } else {
        localized
    }
}

/// `visibleWorldTags`.
pub(super) fn visible_tags(world: Option<&Value>, cx: &App) -> VisibleTags {
    const FEATURES: [(&str, &str, &str); 9] = [
        (
            "feature_avatar_scaling_disabled",
            "dialog.world.tags.avatar_scaling_disabled",
            "Avatar scaling disabled",
        ),
        (
            "feature_focus_view_disabled",
            "dialog.world.tags.focus_view_disabled",
            "Focus view disabled",
        ),
        (
            "feature_emoji_disabled",
            "dialog.world.tags.emoji_disabled",
            "Emoji disabled",
        ),
        (
            "feature_stickers_disabled",
            "dialog.world.tags.stickers_disabled",
            "Stickers disabled",
        ),
        (
            "feature_pedestals_disabled",
            "dialog.world.tags.pedestals_disabled",
            "Pedestals disabled",
        ),
        (
            "feature_prints_disabled",
            "dialog.world.tags.prints_disabled",
            "Prints disabled",
        ),
        (
            "feature_drones_disabled",
            "dialog.world.tags.drones_disabled",
            "Drones disabled",
        ),
        (
            "feature_props_disabled",
            "dialog.world.tags.props_disabled",
            "Items disabled",
        ),
        (
            "feature_third_person_view_disabled",
            "dialog.world.tags.third_person_view_disabled",
            "Third person disabled",
        ),
    ];
    let tags = strings(world, "tags");
    let mut out = VisibleTags {
        warnings: Vec::new(),
        restrictions: Vec::new(),
        attributes: Vec::new(),
    };
    for (tag, key, fallback) in FEATURES {
        if !tags.iter().any(|t| t == tag) {
            continue;
        }
        let localized = t(key, cx).to_string();
        let label = if localized == key {
            fallback.to_string()
        } else {
            localized
        };
        if !out.restrictions.iter().any(|(k, _)| k == tag) {
            out.restrictions.push((tag.to_string(), label));
        }
    }
    if tags.iter().any(|t| t == "debug_allowed") {
        out.attributes.push((
            "debug_allowed".into(),
            t("dialog.world.tags.debug_allowed", cx).to_string(),
        ));
    }
    if !package_url(world).is_empty() {
        out.attributes.push((
            "future_proofing".into(),
            t("dialog.world.tags.future_proofing", cx).to_string(),
        ));
    }
    for tag in tags.iter().filter(|t| t.starts_with("content_")) {
        if !out.warnings.iter().any(|(k, _)| k == tag) {
            out.warnings.push((tag.clone(), content_tag_label(tag, cx)));
        }
    }
    out
}

/// `WorldRailStat`: an icon, the value and its label; nothing for 0.
fn rail_stat(
    id: &'static str,
    glyph: &str,
    label: SharedString,
    display: Option<(String, String)>,
    detail: Option<String>,
    cx: &App,
) -> Option<AnyElement> {
    let (display, exact) = display?;
    let muted = theme(cx).palette().get("muted-foreground");
    let tip = match detail {
        Some(d) if !d.is_empty() => format!("{label} {exact} \u{b7} {d}"),
        _ => format!("{label} {exact}"),
    };
    Some(
        hint_tooltip(
            id,
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .child(icon(glyph, 14., muted))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(display),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(muted)
                        .child(label),
                ),
            tip,
        )
        .into_any_element(),
    )
}

/// `WorldRailMeter`.
fn rail_meter(id: &'static str, label: SharedString, value: f64, cx: &App) -> Option<AnyElement> {
    if value <= 0. {
        return None;
    }
    let p = theme(cx).palette().clone();
    let score = value.clamp(0., 10.);
    Some(
        hint_tooltip(
            id,
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .child(
                    div()
                        .w(px(56.))
                        .flex_none()
                        .truncate()
                        .text_color(p.get("muted-foreground"))
                        .child(label.clone()),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w(px(32.))
                        .h(px(6.))
                        .overflow_hidden()
                        .rounded_full()
                        .bg(p.get("muted"))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(score as f32 / 10.))
                                .rounded_full()
                                .bg(p.get("primary")),
                        ),
                ),
            format!("{label} {score}/10"),
        )
        .into_any_element(),
    )
}

/// `WorldOverviewActions`'s menu.
fn action_menu(d: &WorldDialog, this: &Entity<WorldDialog>, cx: &App) -> AnyElement {
    let status = d.action_status.clone();
    let is = |name: &str| status == name;
    let world = d.world.as_ref();
    let game_running = d.session.read(cx).game_running;
    let can_manage = d.can_manage(cx);
    let can_update_home = !d.current_user_id(cx).is_empty() && !d.world_id().is_empty();
    let is_home = d.is_home_world(cx);
    let package = package_url(world);
    let item = |label: SharedString, glyph: &str| entity_action_item(label).icon(glyph.to_string());
    let on = |f: fn(&Entity<WorldDialog>, &mut App)| {
        let this = this.clone();
        move |_: &mut Window, cx: &mut App| f(&this, cx)
    };
    let on_w = |f: fn(&Entity<WorldDialog>, &mut Window, &mut App)| {
        let this = this.clone();
        move |window: &mut Window, cx: &mut App| f(&this, window, cx)
    };
    let new_instance = |follow_up: bool| {
        let this = this.clone();
        move |window: &mut Window, cx: &mut App| {
            actions::new_instance(&this, follow_up, None, window, cx)
        }
    };

    let mut entries: Vec<MenuEntry> = Vec::new();
    entries.push(
        item(t("common.actions.refresh", cx), "refresh-cw")
            .disabled(is("refresh"))
            .on_select(on(actions::refresh))
            .into(),
    );
    entries.push(MenuEntry::Separator);
    entries.push(
        item(t("dialog.world.actions.new_instance", cx), "flag")
            .disabled(is("new-instance"))
            .on_select(new_instance(false))
            .into(),
    );
    entries.push(
        item(
            t(
                if game_running {
                    "dialog.world.actions.new_instance_and_open_ingame"
                } else {
                    "dialog.world.actions.new_instance_and_self_invite"
                },
                cx,
            ),
            "message-square",
        )
        .disabled(is("new-instance"))
        .on_select(new_instance(true))
        .into(),
    );
    entries.push(
        item(
            t(
                if is_home {
                    "dialog.world.actions.reset_home"
                } else {
                    "dialog.world.actions.make_home"
                },
                cx,
            ),
            "home",
        )
        .disabled(!can_update_home || is("home"))
        .on_select(on_w(actions::home))
        .into(),
    );
    {
        let this = this.clone();
        entries.push(
            item(
                t("dialog.world.actions.show_previous_instances", cx),
                "history",
            )
            .disabled(d.previous.is_empty())
            .on_select(move |_, cx| this.update(cx, |d, cx| d.set_tab("visit-history", cx)))
            .into(),
        );
    }
    if !d.world_id().is_empty() && !d.current_user_id(cx).is_empty() {
        entries.push(MenuEntry::Separator);
        for (value, glyph, key) in [
            ("like", "thumbs-up", "dialog.world.actions.like"),
            ("dislike", "thumbs-down", "dialog.world.actions.dislike"),
        ] {
            let checked = d.rating.as_ref().and_then(|r| r.as_deref()) == Some(value);
            let this = this.clone();
            entries.push(
                item(t(key, cx), glyph)
                    .checked(checked)
                    .disabled(d.rating.is_none() || d.rating_busy)
                    .on_select(move |_, cx| {
                        actions::set_rating(&this, (!checked).then_some(value), cx)
                    })
                    .into(),
            );
        }
    }
    if can_manage {
        entries.push(MenuEntry::Separator);
        let mut manage: Vec<MenuEntry> = vec![
            item(t("dialog.world.actions.edit_details", cx), "pencil")
                .disabled(is("save-world"))
                .on_select(on_w(owner_edit::edit_details))
                .into(),
            item(t("dialog.world.actions.change_image", cx), "image")
                .disabled(is("image-upload"))
                .on_select(on_w(owner_edit::change_image))
                .into(),
            item(
                t("dialog.world.actions.change_warnings_settings_tags", cx),
                "settings",
            )
            .disabled(is("save-world"))
            .on_select(on_w(owner_edit::edit_tags))
            .into(),
            item(
                t(
                    "dialog.world.actions.change_allowed_video_player_domains",
                    cx,
                ),
                "link",
            )
            .disabled(is("save-world"))
            .on_select(on_w(owner_edit::edit_domains))
            .into(),
        ];
        if !package.is_empty() {
            let url = package;
            manage.push(
                item(t("dialog.world.actions.download_package", cx), "download")
                    .on_select(move |_, cx| cx.open_url(&url))
                    .into(),
            );
        }
        manage.push(MenuEntry::Separator);
        let published = d.is_published();
        let this_publish = this.clone();
        manage.push(
            item(
                t(
                    if published {
                        "dialog.world.actions.unpublish"
                    } else {
                        "dialog.world.actions.publish_to_labs"
                    },
                    cx,
                ),
                "eye",
            )
            .disabled(is("publish-world"))
            .on_select(move |window, cx| actions::publish(&this_publish, !published, window, cx))
            .into(),
        );
        entries.push(
            entity_action_sub(t("dialog.world.actions.manage_world", cx), manage)
                .icon("pencil")
                .into(),
        );
    }
    if d.cache.in_cache || d.has_persist {
        entries.push(MenuEntry::Separator);
        let mut local: Vec<MenuEntry> = Vec::new();
        if d.cache.in_cache {
            let mut open = item(t("dialog.world.actions.open_cache", cx), "folder-open")
                .on_select(on(actions::open_cache));
            if !d.cache.size.is_empty() {
                open = open.trailing_text(d.cache.size.clone());
            }
            local.push(open.into());
            local.push(
                item(
                    t("dialog.world.actions.delete_cache_tooltip", cx),
                    "trash-2",
                )
                .disabled(is("cache"))
                .on_select(on(actions::delete_cache))
                .into(),
            );
        }
        if d.has_persist {
            local.push(
                item(
                    t("dialog.world.actions.delete_persistent_data", cx),
                    "database",
                )
                .disabled(is("persistent-data"))
                .on_select(on_w(actions::delete_persistent))
                .into(),
            );
        }
        entries.push(
            entity_action_sub(t("dialog.world.actions.local_records", cx), local)
                .icon("folder-open")
                .into(),
        );
    }
    if can_manage {
        entries.push(MenuEntry::Separator);
        entries.push(
            item(t("common.actions.delete", cx), "trash-2")
                .destructive()
                .disabled(is("delete"))
                .on_select(on_w(actions::delete_world))
                .into(),
        );
    }
    EntityActionDropdown::new("world-dialog-actions")
        .busy(d.busy())
        .entries(entries)
        .into_any_element()
}

/// `WorldOverviewActions`: New Instance, the favourites menu and "More
/// actions".
fn actions_row(d: &WorldDialog, this: &Entity<WorldDialog>, cx: &App) -> AnyElement {
    let new_instance = {
        let this = this.clone();
        Button::new(
            "world-dialog-new-instance",
            t("dialog.world.actions.new_instance", cx),
        )
        .icon("flag")
        .size(ButtonSize::Lg)
        .disabled(d.action_status == "new-instance")
        .on_click(move |_, window, cx| actions::new_instance(&this, false, None, window, cx))
    };
    // `FavoriteActionMenu`.
    let favorite = d.favorite.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().child(new_instance))
        .child(favorite)
        .child(action_menu(d, this, cx))
        .into_any_element()
}

/// `WorldOverviewFacts`.
fn facts(d: &WorldDialog, this: &Entity<WorldDialog>, cx: &App) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let id = d.world_id();
    let url = world_url(&id);
    if id.is_empty() && url.is_empty() {
        return None;
    }
    let mut list = entity_fact_list(cx)
        .border_t_1()
        .border_color(p.get("stroke-subtle"))
        .pt(px(12.));
    if !id.is_empty() {
        let copy = id.clone();
        list = list.child(
            EntityFactRow::new(t("dialog.world.info.id", cx)).child(
                EntityFactValue::new("world-dialog-fact-id", compact(&id))
                    .title(id.clone())
                    .child(entity_fact_action(
                        "world-dialog-copy-id",
                        t("dialog.world.info.copy_id", cx),
                        "copy",
                        move |_, cx| actions::copy_world_text(&copy, "dialog.world.info.id", cx),
                    )),
            ),
        );
    }
    if !url.is_empty() {
        let (open, copy) = (url.clone(), url.clone());
        list = list.child(
            EntityFactRow::new(t("dialog.world.info.url", cx)).child(
                EntityFactValue::new("world-dialog-fact-url", compact_url(&url))
                    .title(url.clone())
                    .child(entity_fact_action(
                        "world-dialog-open-url",
                        t("common.actions.view_on_website", cx),
                        "external-link",
                        move |_, cx| cx.open_url(&open),
                    ))
                    .child(entity_fact_action(
                        "world-dialog-copy-url",
                        t("dialog.world.info.copy_url", cx),
                        "copy",
                        move |_, cx| actions::copy_world_text(&copy, "dialog.world.info.url", cx),
                    )),
            ),
        );
    }
    let vrcx = vrcx_url(&id);
    if !vrcx.is_empty() {
        let this = this.clone();
        list = list.child(
            EntityFactRow::new(hint_tooltip(
                "world-dialog-vrcx-url-tip",
                div()
                    .child(t("dialog.world.info.vrcx_url", cx))
                    .border_b_1()
                    .border_color(p.get("muted-foreground")),
                t("dialog.world.info.vrcx_url_description", cx),
            ))
            .child(
                EntityFactValue::new("world-dialog-fact-vrcx", compact_url(&vrcx))
                    .title(vrcx.clone())
                    .child(entity_fact_action(
                        "world-dialog-copy-vrcx",
                        t("dialog.world.info.copy_vrcx_url", cx),
                        "copy",
                        move |_, cx| actions::copy_vrcx_url(&this, cx),
                    )),
            ),
        );
    }
    Some(list.into_any_element())
}

/// `WorldDialogOverviewSection`.
pub(super) fn header(
    d: &WorldDialog,
    this: &Entity<WorldDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let foreground = p.get("foreground");
    let world = d.world.as_ref();
    let endpoint = d.session.read(cx).endpoint.clone();
    let name = s(world, "name").to_string();
    let title = if !name.is_empty() {
        name.clone()
    } else if !d.title.is_empty() {
        d.title.clone()
    } else {
        "World".to_string()
    };

    // The image (`imageUrl`, 512px), 4:3, opening its preview.
    let raw_image = [s(world, "imageUrl"), s(world, "thumbnailImageUrl")]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("");
    let image = if raw_image.is_empty() {
        String::new()
    } else {
        image_url(raw_image, 512, &endpoint)
    };
    let preview_url = if raw_image.is_empty() {
        String::new()
    } else {
        image_url(raw_image, 1024, &endpoint)
    };
    let media = {
        let preview_title = title.clone();
        div()
            .id("world-dialog-image")
            .flex()
            .w_full()
            .h(px(296. * 0.75))
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted"))
            .when(!image.is_empty(), |el| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    image_preview((preview_url.clone(), preview_title.clone()), window, cx)
                })
            })
            .child(if image.is_empty() {
                icon("globe", 40., muted).into_any_element()
            } else {
                RemoteImage::new(image)
                    .size_hint(296.)
                    .rounded(8.)
                    .into_any_element()
            })
    };

    // The name row.
    let is_home = d.is_home_world(cx);
    let labs = b_labs(world);
    let private = !labs && s(world, "releaseStatus") == "private";
    let author_id = s(world, "authorId").to_string();
    let author_name = s(world, "authorName").to_string();
    let name_el = if name.is_empty() {
        div().min_w_0().child(title).into_any_element()
    } else {
        let copy = name;
        // The tooltip's wrapper does not shrink: a box that may holds it.
        div()
            .min_w_0()
            .overflow_hidden()
            .child(hint_tooltip(
                "world-dialog-name-tip",
                div()
                    .id("world-dialog-name")
                    .min_w_0()
                    .cursor_pointer()
                    .child(title)
                    .on_click(move |_, _, cx| {
                        actions::copy_world_text(&copy, "dialog.world.info.name", cx)
                    }),
                t("common.actions.copy", cx),
            ))
            .into_any_element()
    };
    let title_block = div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_start()
                .gap(px(8.))
                .overflow_hidden()
                .text_size(px(18.))
                .line_height(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(is_home, |el| {
                    el.child(icon("home", 20., p.get("card-foreground")))
                })
                .when(private, |el| {
                    el.child(hint_tooltip(
                        "world-dialog-private",
                        div()
                            .flex_none()
                            .child(icon("lock", 20., p.get("card-foreground"))),
                        t("dialog.world.tags.private", cx),
                    ))
                })
                .child(name_el),
        )
        .when(!author_name.is_empty(), |el| {
            let (id, label) = (author_id.clone(), author_name.clone());
            el.child(
                div()
                    .id("world-dialog-author")
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .text_color(muted)
                    .when(!id.is_empty(), |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.text_color(foreground))
                            .on_click({
                                let label = label.clone();
                                move |_, window, cx| {
                                    open_user((id.clone(), label.clone()), window, cx)
                                }
                            })
                    })
                    .child(author_name.clone()),
            )
        });

    // The warning chips.
    let tags = visible_tags(world, cx);
    let mut chips: Vec<String> = Vec::new();
    if labs {
        chips.push(t("dialog.world.tags.labs", cx).to_string());
    }
    chips.extend(tags.warnings.iter().map(|(_, l)| l.clone()));
    chips.extend(tags.restrictions.iter().map(|(_, l)| l.clone()));
    let hidden: Vec<String> = chips.iter().skip(RAIL_CHIP_LIMIT).cloned().collect();
    let chip_row = (!chips.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(
                chips
                    .iter()
                    .take(RAIL_CHIP_LIMIT)
                    .map(|label| Badge::new(label.clone()).variant(BadgeVariant::Outline)),
            )
            .when(!hidden.is_empty(), |el| {
                el.child(hint_tooltip(
                    "world-dialog-chips-more",
                    Badge::new(format!("+{}", hidden.len())).variant(BadgeVariant::Outline),
                    hidden.join(", "),
                ))
            })
    });

    // The stats.
    let occupants = num(world, "occupants");
    let favorites = num(world, "favorites");
    let visits = num(world, "visits");
    let capacity = num(world, "capacity");
    let recommended = num(world, "recommendedCapacity");
    let favorite_rate = if visits > 0. && favorites > 0. {
        (favorites / visits * 100.).round() as i64
    } else {
        0
    };
    let count = |n: f64| (n > 0.).then(|| (compact_number(n), group_digits(n as i64)));
    let public_count = num(world, "publicOccupants") as i64;
    let private_count = num(world, "privateOccupants") as i64;
    let split = format!(
        "{} \u{b7} {}",
        t_count(
            "dialog.world.instances.public_count",
            public_count,
            &[("count", public_count.to_string())],
            cx
        ),
        t_count(
            "dialog.world.instances.private_count",
            private_count,
            &[("count", private_count.to_string())],
            cx
        ),
    );
    let capacity_text = if recommended > 0. && capacity > 0. {
        let text = format!("{}/{}", recommended as i64, capacity as i64);
        Some((text.clone(), text))
    } else if recommended > 0. || capacity > 0. {
        let n = if recommended > 0. {
            recommended
        } else {
            capacity
        };
        count(n)
    } else {
        None
    };
    let stats = div()
        .grid()
        .grid_cols(2)
        .gap_x(px(12.))
        .gap_y(px(8.))
        .text_size(px(14.))
        .children(rail_stat(
            "world-dialog-stat-online",
            "users",
            t("dialog.world.rail.online", cx),
            count(occupants),
            Some(split),
            cx,
        ))
        .children(rail_stat(
            "world-dialog-stat-favorites",
            "star",
            t("dialog.world.rail.favorites", cx),
            count(favorites),
            (favorite_rate > 0).then(|| favorite_rate_text(favorite_rate, cx)),
            cx,
        ))
        .children(rail_stat(
            "world-dialog-stat-visits",
            "footprints",
            t("dialog.world.rail.visits", cx),
            count(visits),
            None,
            cx,
        ))
        .children(rail_stat(
            "world-dialog-stat-capacity",
            "armchair",
            t("dialog.world.rail.capacity", cx),
            capacity_text,
            None,
            cx,
        ));

    let heat = num(world, "heat");
    let popularity = num(world, "popularity");
    let meters = (heat > 0. || popularity > 0.).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(rail_meter(
                "world-dialog-meter-heat",
                t("dialog.world.info.heat", cx),
                heat,
                cx,
            ))
            .children(rail_meter(
                "world-dialog-meter-popularity",
                t("dialog.world.info.popularity", cx),
                popularity,
                cx,
            ))
    });

    // The last visit and the platforms.
    let last = d
        .previous
        .first()
        .map(|r| r.created_at.clone())
        .unwrap_or_default();
    let last_text = if last.is_empty() {
        String::new()
    } else {
        let options = DateOptions {
            date_style: Some(FormatStyle::Medium),
            time_style: Some(FormatStyle::Short),
            ..DateOptions::new()
        };
        format_date_time(
            last.as_str(),
            &options,
            &date_prefs(d.session.read(cx)),
            None,
            "",
        )
    };
    let platforms = strings(world, "platforms");
    let visit_facts = (!last_text.is_empty() || !platforms.is_empty()).then(|| {
        let mut list = entity_fact_list(cx)
            .border_t_1()
            .border_color(p.get("stroke-subtle"))
            .pt(px(12.));
        if !last_text.is_empty() {
            list = list.child(
                EntityFactRow::new(t("dialog.world.rail.last_visited", cx))
                    .value(last_text.clone()),
            );
        }
        if !platforms.is_empty() {
            let count = platforms.len();
            list = list.child(
                EntityFactRow::new(t("dialog.world.info.platform", cx)).child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(4.))
                        .text_color(p.alpha("muted-foreground", 80.))
                        .children(platforms.iter().enumerate().map(|(i, platform)| {
                            let name = platform_name(platform).to_string();
                            let size =
                                super::file_analysis::size_for_platform(&d.analysis, platform);
                            // `HintTooltip`: the name and, once analysed, the size.
                            let hint = if size.is_empty() {
                                name.clone()
                            } else {
                                format!("{name} {size}")
                            };
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(4.))
                                .child(hint_tooltip(
                                    SharedString::from(format!("world-dialog-platform-tip-{i}")),
                                    div().cursor_default().child(name),
                                    hint,
                                ))
                                .when(i + 1 < count, |el| {
                                    el.child(div().opacity(0.5).child("\u{b7}"))
                                })
                        })),
                ),
            );
        }
        list
    });

    // The description.
    let description = s(world, "description").to_string();
    let description_block = (!description.is_empty()).then(|| {
        let parts = translatable_text(
            "world-dialog-description-translation",
            &description,
            &d.world_id(),
            Density::Icon,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(separator(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(muted)
                                    .child(t("dialog.world.info.description", cx)),
                            )
                            .children(parts.action),
                    )
                    .children(parts.meta)
                    .child(
                        div()
                            .id("world-dialog-description")
                            .max_h(px(112.))
                            .smooth_scroll_y(window, cx)
                            .text_size(px(14.))
                            .text_color(muted)
                            .child(parts.text),
                    )
                    .children(parts.error),
            )
    });

    let mut card = EntityOverviewCard::new().media(media);
    card = card.child(title_block);
    card = card.child(actions_row(d, this, cx));
    if let Some(row) = chip_row {
        card = card.child(row);
    }
    card = card.child(stats);
    if let Some(m) = meters {
        card = card.child(m);
    }
    if let Some(f) = visit_facts {
        card = card.child(f);
    }
    if let Some(desc) = description_block {
        card = card.child(desc);
    }
    if let Some(f) = facts(d, this, cx) {
        card = card.child(f);
    }
    if !d.detail.is_empty() {
        card = card.child(
            div()
                .text_size(px(13.))
                .text_color(muted)
                .child(d.detail.clone()),
        );
    }
    card.into_any_element()
}

fn b_labs(world: Option<&Value>) -> bool {
    super::b(world, "isLabs")
}

/// `dialog.world.info.favorite_rate`.
pub(super) fn favorite_rate_text(rate: i64, cx: &App) -> String {
    vrcx_0_native_kit::i18n::t_with(
        "dialog.world.info.favorite_rate",
        &[("rate", rate.to_string())],
        cx,
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_numbers() {
        assert_eq!(compact_number(950.), "950");
        assert_eq!(compact_number(1200.), "1.2K");
        assert_eq!(compact_number(2000.), "2K");
        assert_eq!(compact_number(1_500_000.), "1.5M");
    }

    #[test]
    fn urls() {
        assert_eq!(world_url("wrld_x"), "https://vrchat.com/home/world/wrld_x");
        assert_eq!(world_url(""), "");
        assert_eq!(
            compact("wrld_12345678-aaaa-bbbb-cccc-1234567890ab")
                .chars()
                .count(),
            17
        );
        assert_eq!(compact_url("https://vrchat.com/a"), "vrchat.com/a");
    }
}
