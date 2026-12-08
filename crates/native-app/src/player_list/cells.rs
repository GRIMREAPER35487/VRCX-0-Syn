//! The Player List's cells (`PlayerListColumns.tsx`): the avatar, the name
//! with its hover card, the rank, the status, the flags, the platform, the
//! languages, the bio links, the note and the group roles.

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString};
use vrcx_0_native_kit::components::{icon, spinner_sized};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::entity_dialog::{favicon_url, monochrome_favicon};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, Side};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::colour::name_colour;
use super::mutuals::Mutuals;
use super::rows::{trust_label_key, Row};
use crate::entity::hover_card::UserHoverCard;
use crate::entity::text::language_name;
use crate::entity::user::{status_dot, trust_color, user_status_dot, DotVariant, StatusDot};
use crate::mutual_graph::community::{hsla as mutual_hsla, GraphTheme};
use crate::roster::{Presence, Trust};
use crate::session::Session;

/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY: &str = "\u{2014}";

/// The avatar's size: `--vrcx-0-table-row-height - 1rem`.
fn avatar_size(session: &Entity<Session>, cx: &App) -> f32 {
    if session.read(cx).pref_str("tableDensity") == "compact" {
        16.
    } else {
        24.
    }
}

/// `AvatarCell`.
pub fn avatar(row: &Row, session: &Entity<Session>, cx: &App) -> AnyElement {
    let size = avatar_size(session, cx);
    let p = theme(cx).palette();
    let fallback = || {
        div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(p.get("muted"))
            .child(icon("user", 14., p.get("muted-foreground")))
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .overflow_hidden()
        .child(if row.avatar_url.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(row.avatar_url.clone())
                .size_hint(size)
                .rounded(size / 2.)
                .fallback(fallback())
                .into_any_element()
        })
        .into_any_element()
}

/// The timer cell: `timeToText(timerMs)` once the join time is known.
pub fn timer(row: &Row) -> AnyElement {
    div()
        .text_size(px(text::SM))
        .child(if row.joined_ms > 0. {
            time_to_text(row.timer_ms, false, &TimeUnitLabels::default(), " ")
        } else {
            String::new()
        })
        .into_any_element()
}

/// `DisplayNameCell`: the name (in its random colour when that is on) in a
/// user hover card.
pub fn display_name(row: &Row, session: &Entity<Session>, cx: &App) -> AnyElement {
    let (random, style) = {
        let s = session.read(cx);
        (
            s.pref_bool("randomUserColours", false),
            s.pref_str("randomUserColourStyle").to_string(),
        )
    };
    let colour: Option<Hsla> = (random && !row.user_id.is_empty())
        .then(|| name_colour(&row.user_id, theme(cx).is_dark(), &style));
    let name = div()
        .min_w_0()
        .truncate()
        .text_size(px(text::SM))
        .when_some(colour, |el, c| el.text_color(c))
        .child(row.display_name.clone());
    UserHoverCard::new(
        SharedString::from(format!("player-card-{}", row.key)),
        row.user_id.clone(),
        name,
    )
    .side(Side::Right)
    .align(Align::Start)
    .into_any_element()
}

/// The roster trust a `$trustClass` stands for.
fn trust_of_class(class: &str) -> Trust {
    match class.strip_prefix("x-tag-").unwrap_or(class) {
        "basic" => Trust::Basic,
        "known" => Trust::Known,
        "trusted" => Trust::Trusted,
        "veteran" => Trust::Veteran,
        "vip" => Trust::Vip,
        "troll" => Trust::Troll,
        _ => Trust::Untrusted,
    }
}

/// The `rank` cell: the trust label in the trust colour.
pub fn rank(row: &Row, session: &Entity<Session>, cx: &App) -> AnyElement {
    let label = match trust_label_key(&row.trust_class) {
        Some(key) => t(key, cx).to_string(),
        None => row.trust_level.clone(),
    };
    let colour = (!row.trust_class.is_empty()).then(|| {
        trust_color(
            trust_of_class(&row.trust_class),
            &session.read(cx).preferences,
        )
    });
    div()
        .truncate()
        .text_size(px(text::SM))
        .when_some(colour, |el, c| el.text_color(c))
        .child(label)
        .into_any_element()
}

/// `userStatusDotClassName`: the roster's presence dot, else the status's
/// solid one.
fn dot_of(row: &Row, cx: &App) -> Option<StatusDot> {
    let p = theme(cx).palette();
    if let Some(presence) = &row.presence {
        return status_dot(presence, &row.status, p);
    }
    let color = match crate::roster::status_of(&row.status) {
        "join me" => p.get("status-joinme"),
        "ask me" => p.get("status-askme"),
        "busy" => p.get("status-busy"),
        "offline" => p.get("status-offline"),
        "active" => p.get("status-online"),
        _ => return None,
    };
    let _: Option<&Presence> = None;
    Some(StatusDot {
        color,
        hollow: false,
    })
}

/// `StatusCell`.
pub fn status(row: &Row, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .when_some(dot_of(row, cx), |el, dot| {
            el.child(user_status_dot(dot, 10., DotVariant::Inline, p))
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(text::SM))
                .child(row.status_description.clone()),
        )
        .into_any_element()
}

/// `PlayerFlag`: an icon with a hint, and an optional suffix.
fn flag(
    id: String,
    name: &str,
    label: impl Into<SharedString>,
    color: Hsla,
    filled: bool,
    suffix: Option<String>,
) -> AnyElement {
    let glyph = if filled {
        format!("{name}-filled")
    } else {
        name.to_string()
    };
    hint_tooltip(
        SharedString::from(id),
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .child(icon(&glyph, 16., color))
            .when_some(suffix, |el, text| {
                el.child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(10.))
                        .line_height(px(10.))
                        .text_color(color)
                        .child(text),
                )
            }),
        label,
    )
    .into_any_element()
}

/// `PlayerIconCell`.
pub fn flags(row: &Row, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let orange: Hsla = gpui::rgb(0xfb923c).into();
    let amber: Hsla = gpui::rgb(0xfbbf24).into();
    let rose: Hsla = gpui::rgb(0xfb7185).into();
    let id = |name: &str| format!("player-flag-{}-{name}", row.key);
    let mut out: Vec<AnyElement> = Vec::new();
    if row.is_blocked {
        out.push(flag(
            id("blocked"),
            "ban",
            t("view.player_list.error.blocked", cx),
            p.get("destructive"),
            false,
            None,
        ));
    }
    if row.timeout > 0 {
        out.push(flag(
            id("timeout"),
            "timer-off",
            t("view.player_list.label.timeout", cx),
            orange,
            false,
            Some(format!("{}{}", row.timeout, t("common.time_units.s", cx))),
        ));
    }
    if row.is_muted {
        out.push(flag(
            id("muted"),
            "volume-x",
            t("view.player_list.label.muted", cx),
            orange,
            false,
            None,
        ));
    }
    if row.avatar_interaction_disabled {
        out.push(flag(
            id("hand"),
            "hand",
            t("view.player_list.label.avatar_interaction_disabled", cx),
            muted,
            false,
            None,
        ));
    }
    if row.chat_muted {
        out.push(flag(
            id("chat"),
            "message-square-x",
            t("view.player_list.label.chatbox_muted", cx),
            muted,
            false,
            None,
        ));
    }
    if row.is_master {
        out.push(flag(
            id("master"),
            "crown",
            t("view.player_list.label.instance_master", cx),
            amber,
            false,
            None,
        ));
    }
    if row.is_moderator {
        out.push(flag(
            id("moderator"),
            "shield-check",
            t("view.player_list.label.moderator", cx),
            gpui::rgb(0x38bdf8).into(),
            false,
            None,
        ));
    }
    if row.is_favorite {
        let label = t("view.player_list.label.favorite", cx).to_string();
        let label = if row.favorite_groups.is_empty() {
            label
        } else {
            format!("{label}: {}", row.favorite_groups)
        };
        out.push(flag(id("favorite"), "star", label, amber, true, None));
    } else if row.is_friend {
        out.push(flag(
            id("friend"),
            "heart",
            t("side_panel.notification_center.tab_friend", cx),
            rose,
            true,
            None,
        ));
    }
    if row.age_verified {
        out.push(flag(
            id("age"),
            "id-card",
            t("view.player_list.label.age_verified", cx),
            p.get("foreground"),
            false,
            None,
        ));
    }
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .children(out)
        .into_any_element()
}

/// `PlatformCell`: the platform's icon (else its label).
pub fn platform(row: &Row, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(text::SM))
        .text_color(muted)
        .child(match row.platform_icon {
            Some(name) => icon(name, 16., muted).into_any_element(),
            None => div().child(row.platform_label.clone()).into_any_element(),
        })
        .into_any_element()
}

/// `languageShortCode`: the key in capitals.
fn short_code(key: &str) -> String {
    key.to_uppercase()
}

/// `LanguageCodeBadge`.
fn language_badge(row_key: &str, key: &str, native: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let code = short_code(key);
    let name = language_name(key);
    let native = native.trim();
    let tip = if !native.is_empty() && native != name {
        format!("{name} \u{b7} {native} ({code})")
    } else {
        format!("{name} ({code})")
    };
    hint_tooltip(
        SharedString::from(format!("player-lang-{row_key}-{key}")),
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(32.))
            .px(px(4.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.alpha("border", 70.))
            .bg(p.alpha("muted", 70.))
            .text_color(p.get("muted-foreground"))
            .font_family("Consolas")
            .text_size(px(10.))
            .line_height(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(code),
        tip,
    )
    .into_any_element()
}

/// `LanguageCell`.
pub fn languages(row: &Row, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .children(
            row.languages
                .iter()
                .map(|(key, name)| language_badge(&row.key, key, name, cx)),
        )
        .into_any_element()
}

/// `BioLinksCell`: a favicon button per link; each opens the link.
pub fn bio_links(row: &Row, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("content-secondary");
    let dark = theme(cx).is_dark();
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .children(row.bio_links.iter().enumerate().map(|(i, link)| {
            let fallback = icon("external-link", 14., muted);
            let white = dark && monochrome_favicon(link);
            let favicon = div()
                .size(px(14.))
                .flex_none()
                .when(white, |el| el.opacity(0.85))
                .child(match favicon_url(link) {
                    Some(src) => RemoteImage::new(src)
                        .size_hint(14.)
                        .silhouette(white)
                        .fallback(fallback)
                        .into_any_element(),
                    None => fallback.into_any_element(),
                });
            let open = link.clone();
            hint_tooltip(
                SharedString::from(format!("player-link-{}-{i}", row.key)),
                div()
                    .id(SharedString::from(format!(
                        "player-link-btn-{}-{i}",
                        row.key
                    )))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|st| st.bg(p.get("accent")))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.open_url(&open);
                    })
                    .child(favicon),
                link.clone(),
            )
            .into_any_element()
        }))
        .into_any_element()
}

/// The `note` cell.
pub fn note(row: &Row) -> AnyElement {
    div()
        .truncate()
        .text_size(px(text::SM))
        .child(row.note.clone())
        .into_any_element()
}

/// The `groupRoles` cell: the role names, "Everyone" with none, a dash
/// while unknown.
pub fn group_roles(row: &Row, cx: &App) -> AnyElement {
    let label = match &row.group_roles {
        None => EMPTY.to_string(),
        Some(roles) if roles.is_empty() => t("dialog.group.role_name.everyone", cx).to_string(),
        Some(roles) => roles
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(" \u{b7} "),
    };
    div()
        .truncate()
        .text_size(px(text::SM))
        .child(label)
        .into_any_element()
}

/// `MutualFriendsCell`: the first few mutual friends' pictures, a dot in the
/// colour of their circle and the count, with the names in a hint.
pub fn mutual_friends(row: &Row, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let Some(mutuals) = &row.mutuals else {
        return div().into_any_element();
    };
    match mutuals {
        Mutuals::Idle => div()
            .text_size(px(text::SM))
            .text_color(muted)
            .child(EMPTY)
            .into_any_element(),
        Mutuals::Loading => spinner_sized(
            SharedString::from(format!("player-mutual-loading-{}", row.key)),
            14.,
            muted,
        )
        .into_any_element(),
        Mutuals::Unavailable => flag(
            format!("player-flag-{}-mutuals", row.key),
            "lock",
            t("view.charts.mutual_friend.label.mutuals_unavailable", cx),
            muted,
            false,
            None,
        ),
        Mutuals::Ready {
            count,
            friends,
            community,
        } => {
            if *count == 0 {
                return div().into_any_element();
            }
            let names = friends
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
                .join(&t("user_hover_card.name_separator", cx));
            let tip = match community {
                Some(circle) => t_with(
                    "view.player_list.mutual_friends.cell_tooltip_circle",
                    &[
                        ("names", names),
                        ("count", count.to_string()),
                        ("circle", circle.label.clone()),
                    ],
                    cx,
                ),
                None => t_with(
                    "view.player_list.mutual_friends.cell_tooltip",
                    &[("names", names), ("count", count.to_string())],
                    cx,
                ),
            };
            let background = p.get("background");
            let stack =
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .children(friends.iter().enumerate().map(|(i, friend)| {
                        // `AvatarGroup`'s `-space-x-1.5` with a ring in the
                        // page colour around each picture.
                        let picture = div()
                            .size(px(20.))
                            .flex_none()
                            .rounded_full()
                            .overflow_hidden()
                            .bg(p.get("muted"))
                            .child(if friend.image_url.is_empty() {
                                div()
                                    .flex()
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("user", 12., muted))
                                    .into_any_element()
                            } else {
                                RemoteImage::new(friend.image_url.clone())
                                    .size_hint(20.)
                                    .rounded(10.)
                                    .into_any_element()
                            });
                        div()
                            .flex_none()
                            .p(px(2.))
                            .rounded_full()
                            .bg(background)
                            .when(i > 0, |el| el.ml(px(-10.)))
                            .child(picture)
                    }));
            let dot = community.as_ref().map(|circle| {
                let colour =
                    GraphTheme::new(theme(cx).is_dark()).community_color(circle.index as i64, true);
                div()
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(mutual_hsla(colour))
            });
            hint_tooltip(
                SharedString::from(format!("player-mutual-{}", row.key)),
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .child(stack)
                    .children(dot)
                    .child(div().text_size(px(text::SM)).child(count.to_string())),
                tip,
            )
            .into_any_element()
        }
    }
}
