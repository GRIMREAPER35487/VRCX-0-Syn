//! The friend list's cells (`FriendListColumns.tsx`).

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::dates::{time_to_text, DateFilter, TimeUnitLabels};
use vrcx_0_native_kit::entity_dialog::{favicon_url, monochrome_favicon};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::colour::name_colour;
use super::rows::FriendRow;
use crate::entity::text::{language_name, TimestampText};
use crate::entity::user::{image_url, status_dot, trust_color, user_status_dot, DotVariant};
use crate::roster::Trust;
use crate::session::Session;

/// `DATA_TABLE_EMPTY_VALUE`.
pub const EMPTY: &str = "\u{2014}";

/// The avatar's size: `--vrcx-0-table-row-height - 1rem`.
fn avatar_size(session: &Entity<Session>, cx: &App) -> f32 {
    if session.read(cx).pref_str("tableDensity") == "compact" {
        16.
    } else {
        24.
    }
}

/// A cell whose content sits at the end (`DATA_TABLE_NUMERIC_CELL_CLASS_NAME`).
pub fn end(child: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .w_full()
        .justify_end()
        .text_size(px(text::SM))
        .child(child)
        .into_any_element()
}

/// The `friendNumber` cell.
pub fn friend_number(row: &FriendRow) -> AnyElement {
    end(if row.friend_number != 0 {
        row.friend_number.to_string()
    } else {
        String::new()
    })
}

/// The `avatar` cell: the profile icon, or a person in a circle.
pub fn avatar(row: &FriendRow, session: &Entity<Session>, cx: &App) -> AnyElement {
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
    let endpoint = session.read(cx).endpoint.clone();
    let url = image_url(&row.icon_url, 128, &endpoint);
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .overflow_hidden()
        .child(if row.icon_url.is_empty() || url.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(url)
                .size_hint(size)
                .rounded(size / 2.)
                .fallback(fallback())
                .into_any_element()
        })
        .into_any_element()
}

/// The `displayName` cell: the name, in its random colour when that is on.
pub fn display_name(row: &FriendRow, session: &Entity<Session>, cx: &App) -> AnyElement {
    let (random, style) = {
        let s = session.read(cx);
        (
            s.pref_bool("randomUserColours", false),
            s.pref_str("randomUserColourStyle").to_string(),
        )
    };
    let id = row.key();
    let colour: Option<Hsla> =
        (random && !id.is_empty()).then(|| name_colour(&id, theme(cx).is_dark(), &style));
    div()
        .min_w_0()
        .truncate()
        .text_size(px(text::SM))
        .when_some(colour, |el, c| el.text_color(c))
        .child(row.display_name.clone())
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

/// `$trustClass`'s label when the record carries no `$trustLevel`.
fn trust_label_key(class: &str) -> Option<&'static str> {
    Some(match class {
        "x-tag-untrusted" => "view.settings.appearance.user_colors.trust_levels.visitor",
        "x-tag-basic" => "view.settings.appearance.user_colors.trust_levels.new_user",
        "x-tag-known" => "view.settings.appearance.user_colors.trust_levels.user",
        "x-tag-trusted" => "view.settings.appearance.user_colors.trust_levels.known_user",
        "x-tag-veteran" => "view.settings.appearance.user_colors.trust_levels.trusted_user",
        "x-tag-vip" => "view.settings.appearance.user_colors.trust_levels.vrchat_team",
        "x-tag-troll" => "view.settings.appearance.user_colors.trust_levels.nuisance",
        _ => return None,
    })
}

/// The label the rank column shows and sorts by.
pub fn rank_label(row: &FriendRow, cx: &App) -> String {
    if !row.trust_level.is_empty() {
        return row.trust_level.clone();
    }
    match trust_label_key(&row.trust_class) {
        Some(key) => t(key, cx).to_string(),
        None => String::new(),
    }
}

/// The `rank` cell: the trust level in the trust colour.
pub fn rank(row: &FriendRow, session: &Entity<Session>, cx: &App) -> AnyElement {
    let colour = (!row.trust_class.is_empty()).then(|| {
        trust_color(
            row.trust
                .unwrap_or_else(|| trust_of_class(&row.trust_class)),
            &session.read(cx).preferences,
        )
    });
    div()
        .truncate()
        .text_size(px(text::SM))
        .when_some(colour, |el, c| el.text_color(c))
        .child(rank_label(row, cx))
        .into_any_element()
}

/// The `status` cell: the dot and the status text.
pub fn status(row: &FriendRow, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let dot = row
        .presence
        .as_ref()
        .and_then(|presence| status_dot(presence, &row.status, p));
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .when_some(dot, |el, dot| {
            el.child(user_status_dot(dot, 10., DotVariant::Inline, p))
        })
        .when(!super::rows::status_label(row).is_empty(), |el| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::SM))
                    .child(super::rows::status_label(row)),
            )
        })
        .into_any_element()
}

/// `LanguageCodeBadge`.
fn language_badge(row_key: &str, key: &str, native: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let code = key.to_uppercase();
    let name = language_name(key);
    let native = native.trim();
    let tip = if !native.is_empty() && native != name {
        format!("{name} \u{b7} {native} ({code})")
    } else {
        format!("{name} ({code})")
    };
    hint_tooltip(
        SharedString::from(format!("fl-lang-{row_key}-{key}")),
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

/// The `language` cell.
pub fn languages(row: &FriendRow, cx: &App) -> AnyElement {
    let id = row.key();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .children(
            row.languages
                .iter()
                .map(|(key, name)| language_badge(&id, key, name, cx)),
        )
        .into_any_element()
}

/// The `bioLink` cell: a favicon button per link; each opens the link.
pub fn bio_links(row: &FriendRow, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("content-secondary");
    let dark = theme(cx).is_dark();
    let id = row.key();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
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
                SharedString::from(format!("fl-link-{id}-{i}")),
                div()
                    .id(SharedString::from(format!("fl-link-btn-{id}-{i}")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|st| st.opacity(0.7))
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

/// The `joinCount` cell.
pub fn join_count(row: &FriendRow) -> AnyElement {
    end(if row.join_count != 0 {
        row.join_count.to_string()
    } else {
        EMPTY.to_string()
    })
}

/// The `timeTogether` cell.
pub fn time_together(row: &FriendRow) -> AnyElement {
    end(if row.time_spent != 0 {
        time_to_text(
            row.time_spent as f64,
            false,
            &TimeUnitLabels::default(),
            " ",
        )
    } else {
        EMPTY.to_string()
    })
}

/// A metadata timestamp cell (`lastSeen`, `lastActivity`, `lastLogin`):
/// the long date, no tooltip.
pub fn timestamp(id: String, value: &str, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .text_size(px(text::SM))
        .text_color(muted)
        .child(
            TimestampText::new(id, value.to_string())
                .format(DateFilter::Long)
                .tooltip(false)
                .empty_text(EMPTY),
        )
        .into_any_element()
}

/// The `dateJoined` cell.
pub fn date_joined(row: &FriendRow, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .text_size(px(text::SM))
        .text_color(muted)
        .child(row.date_joined.clone())
        .into_any_element()
}

/// The `mutualFriends` cell: the count and, when the friend opted out, an
/// eye-off icon with a hint.
pub fn mutual_friends(row: &FriendRow, cx: &App) -> AnyElement {
    if row.mutual_count == 0 && !row.mutual_opted_out {
        return div().into_any_element();
    }
    let muted = theme(cx).palette().get("muted-foreground");
    let count = if row.mutual_count != 0 {
        row.mutual_count.to_string()
    } else {
        String::new()
    };
    let key = row.key();
    end(div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.))
        .child(count)
        .when(row.mutual_opted_out, |el| {
            el.child(hint_tooltip(
                SharedString::from(format!("fl-mutual-{key}")),
                div().flex().child(icon("eye-off", 14., muted)),
                t("table.friendList.mutualOptedOut", cx),
            ))
        }))
}
