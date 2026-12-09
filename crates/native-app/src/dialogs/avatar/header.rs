//! `AvatarDialogOverviewSection`: the rail card (the image with the
//! platform dots, the name row, the author, `AvatarDialogHeaderActions`,
//! `AvatarDialogHeaderBadges`, the platform ratings, the description and
//! the id and URL facts).

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString, Window};
use vrcx_0_native_kit::components::{
    icon, separator, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::entity_dialog::{
    entity_action_item, entity_fact_action, entity_fact_list, EntityActionDropdown, EntityFactRow,
    EntityFactValue, EntityOverviewCard,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, MenuEntry};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, theme};

use super::{actions, available_platforms, owner_edit, platform_rows, s, strings, AvatarDialog};
use crate::entity::actions::{image_preview, open_user};
use crate::entity::user::image_url;

const RELAY_ORIGIN: &str = "https://open.vrcx-0.dev";
const BADGE_LIMIT: usize = 5;

/// `compactAvatarId`.
fn compact_avatar_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= 22 {
        return id.to_string();
    }
    let head: String = chars[..16].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}\u{2026}{tail}")
}

/// `compactAvatarUrl`.
fn compact_avatar_url(url: &str) -> String {
    let display = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let chars: Vec<char> = display.chars().collect();
    if chars.len() <= 26 {
        return display.to_string();
    }
    let head: String = chars[..20].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}\u{2026}{tail}")
}

/// `vrchatAvatarUrl`.
pub(super) fn avatar_url(id: &str) -> String {
    if id.is_empty() {
        String::new()
    } else {
        format!("https://vrchat.com/home/avatar/{}", urlencoding_segment(id))
    }
}

/// `encodeURIComponent` for an id.
fn urlencoding_segment(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `vrcxAvatarDeepLink`: `avtr_<uuid>` ids only.
fn vrcx_avatar_link(id: &str) -> String {
    let id = id.trim();
    let valid = id.strip_prefix("avtr_").is_some_and(|rest| {
        rest.len() == 36 && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    });
    if valid {
        format!("{RELAY_ORIGIN}/avatar/{id}")
    } else {
        String::new()
    }
}

/// `performanceRankClass`.
pub(super) fn rank_color(rating: &str, dark: bool, muted: Hsla) -> Hsla {
    let pick = |light: u32, dark_: u32| gpui::rgb(if dark { dark_ } else { light }).into();
    match rating {
        "Excellent" | "Good" => pick(0x15803d, 0x4ade80),
        "Medium" => pick(0xb45309, 0xfbbf24),
        "Poor" => pick(0xc2410c, 0xfb923c),
        "VeryPoor" => pick(0xb91c1c, 0xf87171),
        _ => muted,
    }
}

/// `dialog.avatar.performance.ranks.<rating>`, the rating itself when
/// there is no translation; a check mark with no rating.
pub(super) fn rank_label(rating: &str, cx: &App) -> String {
    if rating.is_empty() {
        return "\u{2713}".into();
    }
    let key = format!("dialog.avatar.performance.ranks.{rating}");
    let text = t(&key, cx).to_string();
    if text == key {
        rating.to_string()
    } else {
        text
    }
}

/// `contentTagLabel`.
fn content_tag_label(tag: &str, cx: &App) -> String {
    let key = format!("dialog.world.tags.{tag}");
    let text = t(&key, cx).to_string();
    if text == key {
        tag.strip_prefix("content_").unwrap_or(tag).to_string()
    } else {
        text
    }
}

/// `AvatarPlatformDots`.
fn platform_dots(d: &AvatarDialog, cx: &App) -> Option<AnyElement> {
    let (pc, quest, ios) = available_platforms(d.avatar.as_ref());
    if !quest && !ios {
        return None;
    }
    let p = theme(cx).palette().clone();
    let dot = |show: bool, key: &str, first: bool| {
        show.then(|| {
            div()
                .size(px(10.))
                .when(!first, |el| el.ml(px(-4.)))
                .rounded_full()
                .border_1()
                .border_color(p.alpha("background", 80.))
                .bg(p.get(key))
                .opacity(0.8)
        })
    };
    Some(
        div()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .flex()
            .children(dot(pc, "platform-pc", true))
            .children(dot(quest, "platform-quest", !pc))
            .children(dot(ios, "platform-ios", !pc && !quest))
            .into_any_element(),
    )
}

/// The image (`aspect-[4/3]`), opening the preview.
fn media(d: &AvatarDialog, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let endpoint = d.session.read(cx).endpoint.clone();
    let avatar = d.avatar.as_ref();
    let raw = [s(avatar, "imageUrl"), s(avatar, "thumbnailImageUrl")]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("");
    let shown = if raw.is_empty() {
        String::new()
    } else {
        image_url(raw, 512, &endpoint)
    };
    let preview = {
        let raw = [s(avatar, "imageUrl"), shown.as_str()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("");
        if raw.is_empty() {
            String::new()
        } else {
            image_url(raw, 1024, &endpoint)
        }
    };
    let title = {
        let name = d.avatar_title();
        if name.is_empty() {
            t("view.favorites.empty.avatar_fallback", cx).to_string()
        } else {
            name
        }
    };
    let clickable = !preview.is_empty();
    let body = div()
        .id("avatar-dialog-image")
        .relative()
        .w_full()
        .h(px(296. * 0.75))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .overflow_hidden()
        .bg(p.get("muted"))
        .when(clickable, |el| {
            el.cursor_pointer().on_click(move |_, window, cx| {
                image_preview((preview.clone(), title.clone()), window, cx)
            })
        })
        .child(if shown.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon("person-standing", 40., p.get("muted-foreground")))
                .into_any_element()
        } else {
            RemoteImage::new(shown)
                .size_hint(296.)
                .fallback(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("person-standing", 40., p.get("muted-foreground"))),
                )
                .rounded(8.)
                .into_any_element()
        });
    div()
        .relative()
        .child(body)
        .children(platform_dots(d, cx))
        .into_any_element()
}

/// `AvatarDialogHeaderActions`' "More actions" menu.
fn action_menu(d: &AvatarDialog, this: &Entity<AvatarDialog>, cx: &App) -> AnyElement {
    let avatar = d.avatar.as_ref();
    let manage = d.can_manage(cx);
    let current = d.is_current_avatar(cx);
    let status = d.action_status.as_str();
    let public = s(avatar, "releaseStatus") == "public";
    let package_url = ["unityPackageUrl"]
        .into_iter()
        .map(|k| s(avatar, k).to_string())
        .chain(std::iter::once(
            s(avatar.and_then(|a| a.get("unityPackage")), "url").to_string(),
        ))
        .find(|v| !v.is_empty())
        .map(|u| u.replace("https://api.vrchat.cloud/", "https://vrchat.com/"))
        .unwrap_or_default();
    let has_imposter = avatar
        .and_then(|a| a.get("unityPackages"))
        .and_then(|v| v.as_array())
        .is_some_and(|a| a.iter().any(|p| s(Some(p), "variant") == "impostor"));

    let item = |label: SharedString, glyph: &str| entity_action_item(label).icon(glyph.to_string());
    let mut entries: Vec<MenuEntry> = Vec::new();
    {
        let this = this.clone();
        entries.push(
            item(t("common.actions.refresh", cx), "refresh-cw")
                .disabled(status == "refresh")
                .on_select(move |_, cx| actions::refresh(&this, cx))
                .into(),
        );
    }
    {
        let this = this.clone();
        entries.push(
            item(
                t("dialog.avatar.actions.select_fallback", cx),
                "person-standing",
            )
            .disabled(!d.can_select_fallback() || status == "fallback")
            .on_select(move |window, cx| actions::select_fallback(&this, window, cx))
            .into(),
        );
    }
    if manage {
        entries.push(MenuEntry::Separator);
        {
            let this = this.clone();
            entries.push(
                item(t("dialog.avatar.actions.edit_details", cx), "pencil")
                    .disabled(status != "idle")
                    .on_select(move |window, cx| owner_edit::edit_details(&this, window, cx))
                    .into(),
            );
        }
        {
            let this = this.clone();
            entries.push(
                item(t("dialog.avatar.actions.change_image", cx), "image")
                    .disabled(status == "image-upload")
                    .on_select(move |window, cx| owner_edit::change_image(&this, window, cx))
                    .into(),
            );
        }
        {
            let this = this.clone();
            entries.push(
                item(t("dialog.avatar.actions.change_content_tags", cx), "pencil")
                    .disabled(status == "tags")
                    .on_select(move |window, cx| owner_edit::change_content_tags(&this, window, cx))
                    .into(),
            );
        }
        let this = this.clone();
        entries.push(
            item(
                t(
                    if public {
                        "dialog.avatar.actions.make_private"
                    } else {
                        "dialog.avatar.actions.make_public"
                    },
                    cx,
                ),
                "person-standing",
            )
            .disabled(status == "release-status")
            .on_select(move |window, cx| actions::release_status(&this, !public, window, cx))
            .into(),
        );
    }
    if manage || !current {
        entries.push(MenuEntry::Separator);
    }
    if manage && !package_url.is_empty() {
        entries.push(
            item(t("dialog.avatar.actions.download_package", cx), "download")
                .on_select(move |_, cx| cx.open_url(&package_url))
                .into(),
        );
    }
    if manage {
        let this = this.clone();
        let (label_key, glyph, action) = if has_imposter {
            (
                "dialog.avatar.actions.regenerate_impostor",
                "refresh-cw",
                "regenerate",
            )
        } else {
            (
                "dialog.avatar.actions.create_impostor",
                "person-standing",
                "create",
            )
        };
        entries.push(
            item(t(label_key, cx), glyph)
                .disabled(status == "imposter")
                .on_select(move |window, cx| actions::imposter(&this, action, window, cx))
                .into(),
        );
    }
    if !current {
        let this = this.clone();
        let blocked = d.blocked;
        let mut block = item(
            t(
                if blocked {
                    "dialog.avatar.actions.unblock"
                } else {
                    "dialog.avatar.actions.block"
                },
                cx,
            ),
            "ban",
        )
        .disabled(status == "avatar-block")
        .on_select(move |window, cx| actions::set_block(&this, !blocked, window, cx));
        if blocked {
            block = block.destructive();
        }
        entries.push(block.into());
    }
    let cached = avatar
        .and_then(|a| a.get("$isCached"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if cached || manage {
        entries.push(MenuEntry::Separator);
    }
    if cached {
        let mut open = item(t("dialog.avatar.actions.open_cache", cx), "folder-open").on_select({
            let this = this.clone();
            move |_, cx| actions::open_cache(&this, cx)
        });
        if !d.cache_size.is_empty() {
            open = open.trailing_text(d.cache_size.clone());
        }
        entries.push(open.into());
        let this = this.clone();
        entries.push(
            item(
                t("dialog.avatar.actions.delete_cache_tooltip", cx),
                "trash-2",
            )
            .disabled(status == "cache")
            .on_select(move |_, cx| actions::delete_cache(&this, cx))
            .into(),
        );
    }
    if manage {
        if has_imposter {
            let this = this.clone();
            entries.push(
                item(t("dialog.avatar.actions.delete_impostor", cx), "trash-2")
                    .destructive()
                    .disabled(status == "imposter")
                    .on_select(move |window, cx| actions::imposter(&this, "delete", window, cx))
                    .into(),
            );
        }
        let this = this.clone();
        entries.push(
            item(t("common.actions.delete", cx), "trash-2")
                .destructive()
                .disabled(status == "delete")
                .on_select(move |window, cx| actions::delete(&this, window, cx))
                .into(),
        );
    }
    EntityActionDropdown::new("avatar-dialog-actions")
        .busy(status != "idle")
        .dangerous(d.blocked)
        .entries(entries)
        .into_any_element()
}

/// The name row (the lock for a private avatar, the name copying on click)
/// over the author.
fn title_block(d: &AvatarDialog, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let avatar = d.avatar.as_ref();
    let name = s(avatar, "name").to_string();
    let shown = if name.is_empty() {
        t("view.favorites.empty.avatar_fallback", cx).to_string()
    } else {
        name.clone()
    };
    let private = s(avatar, "releaseStatus") == "private";
    let author_id = s(avatar, "authorId").to_string();
    let author_name = s(avatar, "authorName").to_string();
    let name_el = {
        let base = div()
            .id("avatar-dialog-name")
            .flex_1()
            .min_w_0()
            .text_size(px(18.))
            .line_height(px(22.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_clamp(2)
            .child(shown);
        if name.is_empty() {
            base.into_any_element()
        } else {
            hint_tooltip(
                "avatar-dialog-name-tip",
                base.cursor_pointer().on_click(move |_, _, cx| {
                    actions::copy_avatar_text(&name, "dialog.avatar.info.name", cx)
                }),
                t("common.actions.copy", cx),
            )
            .into_any_element()
        }
    };
    div()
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
                .when(private, |el| {
                    el.child(hint_tooltip(
                        "avatar-dialog-private",
                        div().flex_none().mt(px(2.)).child(icon(
                            "lock",
                            20.,
                            p.get("card-foreground"),
                        )),
                        t("dialog.avatar.tags.private", cx),
                    ))
                })
                .child(name_el),
        )
        .when(!author_name.is_empty(), |el| {
            let muted = p.get("muted-foreground");
            let foreground = p.get("foreground");
            let clickable = !author_id.is_empty();
            let (id, title) = (author_id.clone(), author_name.clone());
            el.child(
                div()
                    .id("avatar-dialog-author")
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .text_color(muted)
                    .when(clickable, |el| {
                        el.cursor_pointer()
                            .hover(move |el| el.text_color(foreground))
                            .on_click(move |_, window, cx| {
                                open_user((id.clone(), title.clone()), window, cx)
                            })
                    })
                    .child(author_name),
            )
        })
        .into_any_element()
}

/// `AvatarDialogHeaderActions`: the select button, the favourite menu and
/// the "More actions" menu.
fn action_row(d: &AvatarDialog, this: &Entity<AvatarDialog>, cx: &App) -> AnyElement {
    let current = d.is_current_avatar(cx);
    let can_select = d.can_select(cx);
    let label = t(
        if current {
            "dialog.avatar.actions.current_avatar"
        } else {
            "dialog.avatar.actions.select"
        },
        cx,
    );
    let on_select = {
        let this = this.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| actions::select(&this, cx)
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            div().flex_1().min_w_0().child(
                Button::new("avatar-dialog-select", label)
                    .size(ButtonSize::Lg)
                    .variant(if can_select {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Outline
                    })
                    .icon(if current {
                        "circle-check"
                    } else {
                        "person-standing"
                    })
                    .disabled(!can_select || d.action_status == "selecting")
                    .on_click(on_select),
            ),
        )
        .child(
            // `FavoriteActionMenu`.
            d.favorite.clone(),
        )
        .child(action_menu(d, this, cx))
        .into_any_element()
}

/// `AvatarDialogHeaderBadges`.
fn badges(d: &AvatarDialog, cx: &App) -> Option<AnyElement> {
    let avatar = d.avatar.as_ref();
    let tags = strings(avatar, "tags");
    let content: Vec<String> = tags
        .iter()
        .filter(|tag| tag.starts_with("content_"))
        .map(|tag| content_tag_label(tag, cx))
        .collect();
    let imposter = avatar
        .and_then(|a| a.get("unityPackages"))
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().find(|p| s(Some(p), "variant") == "impostor"));
    let fallback = tags.iter().any(|tag| tag.to_lowercase().contains("quest"));
    let marketplace = !s(avatar, "productId").is_empty();
    let mut labels = content;
    if let Some(package) = imposter {
        let version = match package.get("impostorizerVersion") {
            Some(serde_json::Value::String(v)) => v.trim().to_string(),
            Some(serde_json::Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        let base = t("dialog.avatar.tags.impostor", cx);
        labels.push(if version.is_empty() {
            base.to_string()
        } else {
            format!("{base} v{version}")
        });
    }
    if fallback {
        labels.push(t("dialog.avatar.tags.fallback", cx).to_string());
    }
    if marketplace {
        labels.push(t("dialog.avatar.tags.marketplace", cx).to_string());
    }
    if !d.blocked && labels.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let hidden: Vec<String> = labels.iter().skip(BADGE_LIMIT).cloned().collect();
    let mut row = div().flex().flex_wrap().gap(px(6.));
    if d.blocked {
        row = row.child(
            Badge::new(t("dialog.avatar.error.blocked", cx)).variant(BadgeVariant::Destructive),
        );
    }
    for label in labels.into_iter().take(BADGE_LIMIT) {
        row = row.child(
            div()
                .max_w_full()
                .text_color(p.get("muted-foreground"))
                .child(Badge::new(label).variant(BadgeVariant::Outline)),
        );
    }
    if !hidden.is_empty() {
        row = row.child(hint_tooltip(
            "avatar-dialog-hidden-badges",
            div()
                .text_color(p.get("muted-foreground"))
                .child(Badge::new(format!("+{}", hidden.len())).variant(BadgeVariant::Outline)),
            hidden.join(", "),
        ));
    }
    Some(row.into_any_element())
}

/// The PC, Android and iOS ratings.
fn rail_platforms(d: &AvatarDialog, cx: &App) -> Option<AnyElement> {
    let rows = platform_rows(d.avatar.as_ref(), &d.analysis.records);
    if rows.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let (dark, muted) = (theme(cx).is_dark(), p.get("muted-foreground"));
    let mut list = entity_fact_list(cx)
        .border_t_1()
        .border_color(p.get("stroke-subtle"))
        .pt(px(12.));
    for row in rows {
        let color = rank_color(&row.rating, dark, muted);
        list = list.child(
            EntityFactRow::new(row.name).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(rank_label(&row.rating, cx))
                    .into_any_element(),
            ),
        );
    }
    Some(list.into_any_element())
}

/// `AvatarOverviewReferences`: id, URL and the VRCX-0 link.
fn references(d: &AvatarDialog, cx: &App) -> Option<AnyElement> {
    let avatar = d.avatar.as_ref();
    let id = s(avatar, "id").to_string();
    let url = avatar_url(&id);
    if id.is_empty() && url.is_empty() {
        return None;
    }
    let vrcx_url = if s(avatar, "releaseStatus") == "public" {
        vrcx_avatar_link(&id)
    } else {
        String::new()
    };
    let mut list = entity_fact_list(cx);
    if !id.is_empty() {
        let copy = id.clone();
        list = list.child(
            EntityFactRow::new(t("dialog.avatar.info.id", cx)).child(
                EntityFactValue::new("avatar-dialog-fact-id", compact_avatar_id(&id))
                    .title(id.clone())
                    .child(entity_fact_action(
                        "avatar-dialog-copy-id",
                        t("dialog.avatar.info.copy_id", cx),
                        "copy",
                        move |_, cx| actions::copy_avatar_text(&copy, "dialog.avatar.info.id", cx),
                    )),
            ),
        );
    }
    if !url.is_empty() {
        let (open, copy) = (url.clone(), url.clone());
        list = list.child(
            EntityFactRow::new(t("dialog.avatar.info.url", cx)).child(
                EntityFactValue::new("avatar-dialog-fact-url", compact_avatar_url(&url))
                    .title(url.clone())
                    .child(entity_fact_action(
                        "avatar-dialog-open-url",
                        t("common.actions.view_on_website", cx),
                        "external-link",
                        move |_, cx| cx.open_url(&open),
                    ))
                    .child(entity_fact_action(
                        "avatar-dialog-copy-url",
                        t("dialog.avatar.info.copy_url", cx),
                        "copy",
                        move |_, cx| actions::copy_avatar_text(&copy, "dialog.avatar.info.url", cx),
                    )),
            ),
        );
    }
    if !vrcx_url.is_empty() {
        let copy = vrcx_url.clone();
        let name = s(avatar, "name").to_string();
        let label = hint_tooltip(
            "avatar-dialog-vrcx-url-tip",
            div().child(t("dialog.avatar.info.vrcx_url", cx)),
            t("dialog.avatar.info.vrcx_url_description", cx),
        );
        list = list.child(
            EntityFactRow::new(label).child(
                EntityFactValue::new("avatar-dialog-fact-vrcx-url", compact_avatar_url(&vrcx_url))
                    .title(vrcx_url.clone())
                    .child(entity_fact_action(
                        "avatar-dialog-copy-vrcx-url",
                        t("dialog.avatar.info.copy_vrcx_url", cx),
                        "copy",
                        move |_, cx| {
                            let text = t_with(
                                "dialog.avatar.info.vrcx_share_text",
                                &[("name", name.clone()), ("url", copy.clone())],
                                cx,
                            );
                            actions::copy_avatar_text(&text, "dialog.avatar.info.vrcx_url", cx)
                        },
                    )),
            ),
        );
    }
    Some(list.into_any_element())
}

/// `AvatarDialogOverviewSection`.
pub(super) fn header(
    d: &AvatarDialog,
    this: &Entity<AvatarDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let avatar = d.avatar.as_ref();
    let description = s(avatar, "description");
    let description = (description != s(avatar, "name") && !description.is_empty())
        .then(|| description.to_string());
    let mut card = EntityOverviewCard::new().media(media(d, cx));
    card = card
        .child(title_block(d, cx))
        .child(action_row(d, this, cx))
        .children(badges(d, cx))
        .children(rail_platforms(d, cx));
    if let Some(text) = description {
        card = card.child(separator(cx)).child(
            div()
                .id("avatar-dialog-description")
                .max_h(px(112.))
                .smooth_scroll_y(window, cx)
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(p.get("muted-foreground"))
                .whitespace_normal()
                .child(text),
        );
    }
    card = card.child(separator(cx)).children(references(d, cx));
    card.into_any_element()
}
