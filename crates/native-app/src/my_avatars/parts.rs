//! The pieces the grid, the table and the toolbar share
//! (`MyAvatarsViewParts.tsx`, `myAvatarsDisplay.ts`): tag badges, platform
//! badges, the visibility indicator, the name cell and the action menu.

use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, px, AnyElement, App, FontWeight, Hsla, Rgba, SharedString, Window};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::data_table::TableDensity;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, HoverCard, MenuEntry, MenuItem, Side};
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    action_disabled, available_platforms, parse_oklch, tag_badge_colors, Action, Avatar, Tag,
};
use crate::entity::actions::{self, AvatarTarget};

/// Runs a menu or card action for an avatar (the page's `handleAvatarAction`).
pub type Dispatch = Rc<dyn Fn(Action, Avatar, &mut Window, &mut App)>;

/// A CSS `oklch()` colour as a GPUI colour.
pub fn css_colour(css: &str) -> Option<Hsla> {
    let ([r, g, b], a) = parse_oklch(css)?;
    Some(Rgba { r, g, b, a }.into())
}

/// `top` over `bottom`, both straight (non-premultiplied) colours.
fn composite(top: Rgba, bottom: Rgba) -> Rgba {
    let a = top.a + bottom.a * (1. - top.a);
    if a <= 0. {
        return Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
    }
    let mix = |t: f32, b: f32| (t * top.a + b * bottom.a * (1. - top.a)) / a;
    Rgba {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a,
    }
}

/// `MY_AVATAR_TAG_BADGE_CLASS_NAME` with `resolveMyAvatarTagBadgeStyle`: a
/// small tag chip. `grid` is the card's variant, whose background is the
/// tag colour at 45% over the page colour at 82%
/// (`resolveMyAvatarGridTagBadgeStyle`).
pub fn tag_badge(
    entry: &Tag,
    font_size: Option<f32>,
    grid: bool,
    max_width: Option<f32>,
    cx: &App,
) -> gpui::Div {
    let (bg_css, fg_css) = tag_badge_colors(entry);
    let p = theme(cx).palette();
    let foreground = css_colour(&fg_css).unwrap_or_else(|| p.get("foreground"));
    let background = if grid {
        let tint = parse_oklch(&bg_css).map(|(c, _)| Rgba {
            r: c[0],
            g: c[1],
            b: c[2],
            a: 0.45,
        });
        let page: Rgba = p.get("background").into();
        match tint {
            Some(tint) => composite(
                tint,
                Rgba {
                    a: 0.82 * page.a,
                    ..page
                },
            )
            .into(),
            None => gpui::transparent_black(),
        }
    } else {
        css_colour(&bg_css).unwrap_or_else(gpui::transparent_black)
    };
    let size = font_size.unwrap_or(text::XS);
    div()
        .flex()
        .flex_none()
        .items_center()
        .min_w_0()
        .px(px(4.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(background)
        .text_color(foreground)
        .text_size(px(size))
        .line_height(px((size * 1.25).round()))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .when_some(max_width, |el, w| el.max_w(px(w)))
        .child(
            div()
                .truncate()
                .child(SharedString::from(entry.tag.clone())),
        )
}

/// `MyAvatarTagList`: two tags and a `+n` chip (its tooltip lists the rest).
pub fn tag_list(id: &str, tags: &[Tag], cx: &App) -> Option<AnyElement> {
    if tags.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let visible = tags.iter().take(2);
    let hidden: Vec<&Tag> = tags.iter().skip(2).collect();
    let mut row = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(4.))
        .overflow_hidden();
    for entry in visible {
        row = row.child(tag_badge(entry, None, false, Some(96.), cx));
    }
    if !hidden.is_empty() {
        let names = hidden
            .iter()
            .map(|t| t.tag.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let chip = div()
            .flex()
            .flex_none()
            .items_center()
            .px(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.get("border"))
            .text_size(px(text::XS))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("foreground"))
            .child(format!("+{}", hidden.len()));
        row = row.child(
            vrcx_0_native_kit::overlay::Tooltip::new(
                SharedString::from(format!("{id}-more")),
                chip,
                names,
            )
            .intent(),
        );
    }
    Some(row.into_any_element())
}

/// `PlatformBadges`: a monitor, goggles and phone icon for each platform
/// the avatar has, each with its name as a tooltip.
pub fn platform_badges(id: &str, avatar: &Avatar, cx: &App) -> AnyElement {
    let platforms = available_platforms(&avatar.packages);
    let color = theme(cx).palette().get("content-primary");
    let mut row = div().flex().items_center().gap(px(8.));
    for (show, name, glyph) in [
        (platforms.pc, "PC", "monitor"),
        (platforms.quest, "Android", "rectangle-goggles"),
        (platforms.ios, "iOS", "smartphone"),
    ] {
        if show {
            row = row.child(hint_tooltip(
                SharedString::from(format!("{id}-{name}")),
                div().flex().items_center().child(icon(glyph, 14., color)),
                name,
            ));
        }
    }
    row.into_any_element()
}

/// `AvatarPlatformDots`: a dot for each platform, shown when the avatar
/// has a Quest or iOS build.
pub fn platform_dots(avatar: &Avatar, cx: &App) -> Option<AnyElement> {
    let platforms = available_platforms(&avatar.packages);
    if !platforms.quest && !platforms.ios {
        return None;
    }
    let p = theme(cx).palette().clone();
    let mut first = true;
    let mut row = div().flex();
    for (show, key) in [
        (platforms.pc, "platform-pc"),
        (platforms.quest, "platform-quest"),
        (platforms.ios, "platform-ios"),
    ] {
        if !show {
            continue;
        }
        row = row.child(
            div()
                .size(px(10.))
                .when(!first, |el| el.ml(px(-4.)))
                .rounded_full()
                .border_1()
                .border_color(p.alpha("background", 80.))
                .bg(p.get(key))
                .opacity(0.8),
        );
        first = false;
    }
    Some(row.into_any_element())
}

/// `AvatarVisibilityIndicator`.
pub fn visibility_indicator(public: bool, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let label = t(
        if public {
            "dialog.avatar.tags.public"
        } else {
            "dialog.avatar.tags.private"
        },
        cx,
    );
    let tint = if public {
        // `text-emerald-500`.
        gpui::rgb(0x10b981).into()
    } else {
        p.get("muted-foreground")
    };
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex_none()
                .child(icon(if public { "globe-2" } else { "lock" }, 14., tint)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(text::SM))
                .text_color(p.alpha("foreground", 80.))
                .child(label),
        )
        .into_any_element()
}

/// `openAvatarDetails`.
pub fn open_details(avatar: &Avatar, window: &mut Window, cx: &mut App) {
    if avatar.id.is_empty() {
        return;
    }
    actions::open_avatar(
        AvatarTarget {
            avatar_id: avatar.id.clone(),
            title: avatar.name.clone(),
            seed: Some(avatar.raw.clone()),
        },
        window,
        cx,
    );
}

/// The table's row height (`--vrcx-0-table-row-height`).
fn row_height(cx: &App) -> f32 {
    if cx.try_global::<TableDensity>().is_some_and(|d| d.compact) {
        32.
    } else {
        40.
    }
}

/// `MyAvatarNameCell`: the thumbnail, the name (a hover card shows the
/// picture larger) and a globe on public avatars.
pub fn name_cell(avatar: &Avatar, window: &mut Window, cx: &mut App) -> AnyElement {
    let _ = window;
    let p = theme(cx).palette().clone();
    let name: SharedString = if avatar.name.is_empty() {
        t("view.my_avatars.label.untitled_avatar", cx)
    } else {
        avatar.name.clone().into()
    };
    let picture = avatar.picture().to_string();
    // `h-[calc(var(--vrcx-0-table-row-height)-1rem)]`, 4:3.
    let thumb_h = row_height(cx) - 16.;
    let thumb_w = (thumb_h * 4. / 3.).round();
    let muted = p.get("muted-foreground");
    let thumb = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .mr(px(4.))
        .w(px(thumb_w))
        .h(px(thumb_h))
        .overflow_hidden()
        .rounded(px(4.))
        .bg(p.get("muted"))
        .child(if picture.is_empty() {
            icon("person-standing", 14., muted).into_any_element()
        } else {
            RemoteImage::new(picture.clone())
                .size_hint(thumb_w.max(thumb_h))
                .rounded(4.)
                .into_any_element()
        });
    let id = format!("my-avatar-name-{}", avatar.id);
    let open = avatar.clone();
    let button = div()
        .id(SharedString::from(format!("{id}-open")))
        .min_w_0()
        .truncate()
        .cursor_pointer()
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            open_details(&open, window, cx);
        })
        .child(name.clone());
    let card_name = name.clone();
    let card_picture = picture;
    let hover = HoverCard::new(SharedString::from(format!("{id}-hover")), button)
        .side(Side::Right)
        .side_offset(8.)
        .delays(Duration::from_millis(400), Duration::from_millis(100))
        .width(256.)
        .content(move |_, cx| {
            let p = theme(cx).palette().clone();
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(((256. - 20.) * 3. / 4.) as f32))
                        .overflow_hidden()
                        .rounded(px(6.))
                        .bg(p.get("muted"))
                        .child(if card_picture.is_empty() {
                            icon("person-standing", 24., p.get("muted-foreground"))
                                .into_any_element()
                        } else {
                            RemoteImage::new(card_picture.clone())
                                .size_hint(256.)
                                .rounded(6.)
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(card_name.clone()),
                )
        });
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(thumb)
        .child(div().min_w_0().flex_shrink(1.).child(hover))
        .when(avatar.is_public(), |el| {
            el.child(
                div()
                    .flex_none()
                    .child(icon("globe-2", 14., gpui::rgb(0x10b981).into())),
            )
        })
        .into_any_element()
}

/// `AvatarActionMenuItems`: the avatar's name, then details and select,
/// then (for avatars of your own) the editing and visibility items.
pub fn action_entries(
    avatar: &Avatar,
    active: bool,
    disabled: bool,
    dispatch: &Dispatch,
    cx: &App,
) -> Vec<MenuEntry> {
    let item = |label: SharedString, glyph: &'static str, action: Action, off: bool| {
        let dispatch = dispatch.clone();
        let avatar = avatar.clone();
        MenuItem::new(label)
            .icon(glyph)
            .disabled(off)
            .on_select(move |window, cx| dispatch(action, avatar.clone(), window, cx))
    };
    let title: SharedString = if !avatar.name.is_empty() {
        avatar.name.clone().into()
    } else if !avatar.id.is_empty() {
        avatar.id.clone().into()
    } else {
        t("view.my_avatars.label.untitled_avatar", cx)
    };
    let public = avatar.is_public();
    let mut entries = vec![
        MenuEntry::Label(title),
        MenuEntry::Separator,
        item(
            t("common.actions.view_details", cx),
            "eye",
            Action::Details,
            false,
        )
        .into(),
        item(
            t("dialog.avatar.actions.select", cx),
            "check",
            Action::Wear,
            disabled || active,
        )
        .into(),
    ];
    if !avatar.licensed {
        entries.push(MenuEntry::Separator);
        entries.push(
            item(
                t("dialog.avatar.actions.manage_tags", cx),
                "tags",
                Action::ManageTags,
                disabled,
            )
            .into(),
        );
        entries.push(
            item(
                t("dialog.avatar.actions.edit_details", cx),
                "pencil",
                Action::EditDetails,
                // The avatar editors are not ported yet: shown, disabled.
                true,
            )
            .into(),
        );
        entries.push(
            item(
                t("dialog.avatar.actions.change_content_tags", cx),
                "shield-check",
                Action::ChangeContentTags,
                // The avatar editors are not ported yet: shown, disabled.
                true,
            )
            .into(),
        );
        entries.push(
            item(
                t("dialog.avatar.actions.change_image", cx),
                "image",
                Action::ChangeImage,
                // The avatar editors are not ported yet: shown, disabled.
                true,
            )
            .into(),
        );
        entries.push(MenuEntry::Separator);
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
                if public { "lock" } else { "globe" },
                if public {
                    Action::MakePrivate
                } else {
                    Action::MakePublic
                },
                disabled,
            )
            .into(),
        );
        entries.push(
            item(
                t("dialog.avatar.actions.create_impostor", cx),
                "scan-face",
                Action::CreateImpostor,
                disabled,
            )
            .into(),
        );
    }
    entries
}

/// Whether the avatar's actions are off while it is busy or has no id.
pub fn disabled_for(avatar: &Avatar, busy_id: bool) -> bool {
    action_disabled(avatar, busy_id)
}
