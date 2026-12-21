//! `UserDialogHeaderSection`: the rail card (`UserDialogHeaderMedia`, the
//! name row with `UserDialogHeaderActions`, the incoming request banner,
//! `UserDialogHeaderFlags` with `UserRelationshipBadges`,
//! `UserDialogHeaderAttributes`, `PreviousDisplayNamesBadge`, the
//! languages, `UserDialogHeaderMediaBadges`, the status and
//! `UserDialogHeaderFacts`).

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, Hsla, SharedString, Window};
use serde_json::{json, Value};
use vrcx_0_core::trust::compute_trust_level;
use vrcx_0_native_kit::components::{
    icon, separator, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{
    format_date_time, time_to_text, DateOptions, FormatStyle, TimeUnitLabels,
};
use vrcx_0_native_kit::entity_dialog::{
    entity_action_item, entity_action_sub, entity_fact_action, entity_fact_list,
    entity_link_fact_row, EntityActionDropdown, EntityFactRow, EntityFactValue, EntityOverviewCard,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, HoverCard, MenuEntry, MenuItem};
use vrcx_0_native_kit::page::{toolbar_segmented, SegmentOption};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, theme, Palette};

use super::actions;
use super::{b, s, Load, UserDialog, OWNER_USER_ID};
use crate::entity::actions::image_preview;
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::instance::language_name;
use crate::entity::recent_action::Action as RecentAction;
use crate::entity::text::date_prefs;
use crate::entity::user::{image_url, status_dot, user_status_dot, DotVariant};
use crate::roster::{status_of, Kind};
use crate::session::now_ms;

/// `compactUserId`.
pub(super) fn compact_user_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= 18 {
        return id.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}\u{2026}{tail}")
}

/// `compactUrl`.
pub(super) fn compact_url(url: &str) -> String {
    let display = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    compact_user_id(display)
}

/// `vrchatUserUrl`.
pub(super) fn user_url(id: &str) -> String {
    if id.is_empty() {
        String::new()
    } else {
        format!("https://vrchat.com/home/user/{id}")
    }
}

/// `resolvePlatformMeta` with `computeUserPlatform`: label and icon.
pub(super) fn platform_meta(profile: Option<&Value>) -> (String, Option<&'static str>) {
    let mut platform = s(profile, "$platform").to_string();
    if platform.is_empty() {
        platform = match s(profile, "platform") {
            "" | "web" => s(profile, "last_platform").to_string(),
            p => p.to_string(),
        };
    }
    match platform.to_lowercase().as_str() {
        "standalonewindows" | "pc" | "windows" => ("PC".into(), Some("monitor")),
        "android" | "quest" => ("Android".into(), Some("rectangle-goggles")),
        "ios" => ("iOS".into(), Some("apple")),
        "" => ("Unknown".into(), None),
        other => (other.to_string(), None),
    }
}

/// `$trustLevel`, else `computeTrustLevel`.
fn trust_level(profile: Option<&Value>) -> String {
    let level = s(profile, "$trustLevel");
    if !level.is_empty() {
        return level.to_string();
    }
    let tags: Vec<String> = profile
        .and_then(|p| p.get("tags"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    compute_trust_level(&tags, s(profile, "developerType"))
        .trust_level()
        .to_string()
}

/// `resolveStatusStateText`.
pub(super) fn status_state_key(kind: Kind, status: &str) -> &'static str {
    let status = status_of(status);
    if matches!(kind, Kind::Offline | Kind::PendingOffline) || status == "offline" {
        return "dialog.user.status.offline";
    }
    match status {
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        _ if kind == Kind::Active => "dialog.user.status.active",
        _ => "dialog.user.status.online",
    }
}

/// The first non-empty string among `keys` (`a || b || c`).
fn first_s<'a>(v: Option<&'a Value>, keys: &[&str]) -> &'a str {
    keys.iter()
        .map(|k| s(v, k))
        .find(|v| !v.is_empty())
        .unwrap_or("")
}

/// `mergePreviousDisplayNames`: the profile's past names and the game
/// log's, without the current name, newest first as given.
pub(super) fn previous_names(d: &UserDialog) -> Vec<(String, String)> {
    let p = d.profile.as_ref();
    let current = s(p, "displayName").to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    let sources = [
        p.and_then(|p| p.get("previousDisplayNames")),
        p.and_then(|p| p.get("pastDisplayNames")),
        d.stats.get("previousDisplayNames"),
    ];
    for rows in sources.into_iter().flatten().filter_map(Value::as_array) {
        for row in rows {
            let (name, at) = match row {
                Value::String(name) => (name.trim().to_string(), String::new()),
                row => (
                    first_s(Some(row), &["displayName", "name"]).to_string(),
                    first_s(Some(row), &["updated_at", "updatedAt", "date"]).to_string(),
                ),
            };
            if name.is_empty() || name == current || out.iter().any(|(n, _)| *n == name) {
                continue;
            }
            out.push((name, at));
        }
    }
    out
}

/// `normalizeProfileLanguageRows`: the `language_*` tags.
fn languages(profile: Option<&Value>) -> Vec<String> {
    profile
        .and_then(|p| p.get("tags"))
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .filter_map(|t| t.strip_prefix("language_"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `HeaderRowIcon`.
fn row_icon(name: &str, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .size(px(16.))
        .items_center()
        .justify_center()
        .opacity(0.7)
        .child(icon(name, 14., color))
}

/// `HeaderMetaRow`.
fn meta_row(icon_name: Option<&str>, color: Hsla, children: Vec<AnyElement>) -> gpui::Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .when_some(icon_name, |el, name| el.child(row_icon(name, color)))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap_x(px(4.))
                .gap_y(px(2.))
                .children(children),
        )
}

fn dot_sep() -> AnyElement {
    div().mx(px(4.)).opacity(0.5).child("·").into_any_element()
}

/// `UserRelationshipBadges`: friend / request received / request sent,
/// then blocked, muted, avatar hidden.
fn relationship_badges(d: &UserDialog, hide_received: bool, cx: &App) -> Vec<AnyElement> {
    let p = theme(cx).palette().clone();
    let (incoming, outgoing) = d.friend_request();
    let m = d.moderation;
    let mut keys: Vec<(&str, &str, u8)> = Vec::new();
    if d.is_friend(cx) {
        keys.push(("user-check", "dialog.user.relationship.friend", 0));
    } else if incoming {
        if !hide_received {
            keys.push(("user-plus", "dialog.user.relationship.request_received", 1));
        }
    } else if outgoing {
        keys.push(("send", "dialog.user.relationship.request_sent", 1));
    }
    if m.block {
        keys.push(("ban", "dialog.user.error.blocked", 2));
    }
    if m.mute {
        keys.push(("volume-x", "dialog.user.label.muted", 2));
    }
    if m.hide_avatar {
        keys.push(("eye-off", "dialog.user.relationship.avatar_hidden", 1));
    }
    if m.interact_off {
        keys.push(("hand", "dialog.user.relationship.interaction_off", 1));
    }
    if m.mute_chat {
        keys.push((
            "message-square-x",
            "dialog.user.relationship.chatbox_muted",
            1,
        ));
    }
    keys.into_iter()
        .map(|(icon_name, key, variant)| {
            let (bg, fg, border) = match variant {
                0 => (
                    p.get("secondary"),
                    p.get("secondary-foreground"),
                    gpui::transparent_black(),
                ),
                1 => (
                    gpui::transparent_black(),
                    p.get("foreground"),
                    p.get("border"),
                ),
                _ => (
                    p.alpha("destructive", 10.),
                    p.get("destructive"),
                    gpui::transparent_black(),
                ),
            };
            chip(
                icon(icon_name, 12., fg).into_any_element(),
                t(key, cx),
                bg,
                fg,
                border,
            )
        })
        .collect()
}

/// `badge.tsx` with an optional leading icon.
fn chip(lead: AnyElement, label: SharedString, bg: Hsla, fg: Hsla, border: Hsla) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(20.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .child(lead)
        .child(label)
        .into_any_element()
}

/// `UserDialogHeaderFlags`.
fn flags(d: &UserDialog, hide_received: bool, cx: &App) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let profile = d.profile.as_ref();
    let mut items = relationship_badges(d, hide_received, cx);
    if b(profile, "$isTroll") {
        items.push(
            Badge::new(t(
                "view.settings.appearance.user_colors.trust_levels.nuisance",
                cx,
            ))
            .variant(BadgeVariant::Destructive)
            .into_any_element(),
        );
    }
    if b(profile, "$isProbableTroll") {
        items.push(
            Badge::new(t("view.favorite.avatars.almost_nuisance", cx))
                .variant(BadgeVariant::Outline)
                .into_any_element(),
        );
    }
    if b(profile, "$isModerator") {
        let fg = p.get("secondary-foreground");
        items.push(chip(
            icon("shield-check", 12., fg).into_any_element(),
            t("dialog.user.label.moderator", cx),
            p.get("secondary"),
            fg,
            gpui::transparent_black(),
        ));
    }
    let tag = s(profile, "$customTag");
    if !tag.is_empty() {
        let colour = crate::entity::user::hex(s(profile, "$customTagColour"));
        let fg = colour.unwrap_or_else(|| p.get("foreground"));
        items.push(chip(
            div().into_any_element(),
            tag.to_string().into(),
            gpui::transparent_black(),
            fg,
            colour.unwrap_or_else(|| p.get("border")),
        ));
    }
    (!items.is_empty()).then(|| {
        div()
            .flex()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(6.))
            .children(items)
            .into_any_element()
    })
}

/// `UserDialogHeaderAttributes`: trust · 18+ · creator · platform · #n.
fn attributes(d: &UserDialog, cx: &App) -> Vec<AnyElement> {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let profile = d.profile.as_ref();
    let mut items: Vec<(&str, SharedString, AnyElement)> = vec![(
        "trust",
        t("dialog.user.label.trust_level", cx),
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(row_icon("shield-check", muted))
            .child(div().min_w_0().truncate().child(trust_level(profile)))
            .into_any_element(),
    )];
    let inline = |name: &str, text: String| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .child(icon(name, 14., muted))
            .child(text)
            .into_any_element()
    };
    let age = s(profile, "ageVerificationStatus");
    if b(profile, "ageVerified") && !age.is_empty() {
        items.push((
            "age-verified",
            t("dialog.user.label.age_verified", cx),
            inline(
                "badge-check",
                if age == "18+" {
                    "18+".into()
                } else {
                    String::new()
                },
            ),
        ));
    }
    if b(profile, "isEconomyCreator") {
        items.push((
            "economy-creator",
            t("dialog.user.label.economy_creator_hint", cx),
            inline(
                "palette",
                t("dialog.user.label.economy_creator", cx).to_string(),
            ),
        ));
    }
    let (platform, platform_icon) = platform_meta(profile);
    items.push((
        "platform",
        t("dialog.user.label.platform", cx),
        match platform_icon {
            Some(name) => inline(name, platform),
            None => div().child(platform).into_any_element(),
        },
    ));
    if d.is_friend(cx) {
        let n = profile
            .and_then(|p| p.get("$friendNumber").or_else(|| p.get("friendNumber")))
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0.);
        if n > 0. {
            items.push((
                "friend-number",
                t("dialog.user.label.friend_number", cx),
                inline("user-round-check", format!("#{n}")),
            ));
        }
    }
    let count = items.len();
    items
        .into_iter()
        .enumerate()
        .map(|(i, (key, hint, node))| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .child(hint_tooltip(
                    SharedString::from(format!("user-dialog-attr-{key}")),
                    div().flex().min_w_0().items_center().child(node),
                    hint,
                ))
                .when(i + 1 < count, |el| el.child(dot_sep()))
                .into_any_element()
        })
        .collect()
}

/// `PreviousDisplayNamesBadge`.
fn previous_names_badge(names: Vec<(String, String)>, cx: &App) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let first = names.first()?.0.clone();
    let count = names.len();
    let muted = p.get("muted-foreground");
    let copy_first = first.clone();
    let trigger = div()
        .id("user-dialog-previous-names")
        .flex()
        .items_center()
        .gap(px(4.))
        .max_w(px(208.))
        .px(px(4.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(muted)
        .hover(|el| el.bg(p.get("muted")))
        .on_click(move |_, _, cx| {
            actions::copy_user_text(&copy_first, "dialog.user.info.display_name", cx)
        })
        .child(icon("history", 12., muted))
        .child(div().min_w_0().truncate().child(first))
        .when(count > 1, |el| {
            el.child(
                div()
                    .flex_none()
                    .opacity(0.7)
                    .child(format!("+{}", count - 1)),
            )
        });
    let card = HoverCard::new("user-dialog-previous-names-card", trigger)
        .width(288.)
        .padding(0.)
        .content(move |window, cx| {
            let p = theme(cx).palette().clone();
            let rows = names.iter().enumerate().map(|(i, (name, at))| {
                let copy = name.clone();
                div()
                    .id(("user-dialog-previous-name", i))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(radius_md())
                    .cursor_pointer()
                    .hover(|el| el.bg(p.get("accent")))
                    .on_click(move |_, _, cx| {
                        actions::copy_user_text(&copy, "dialog.user.info.display_name", cx)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .when(!at.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(13.))
                                .text_color(p.get("muted-foreground"))
                                .child(at.chars().take(10).collect::<String>()),
                        )
                    })
                    .child(icon("copy", 14., p.get("muted-foreground")))
            });
            div()
                .flex()
                .flex_col()
                .text_size(px(14.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(p.get("border"))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(t("dialog.user.label.previous_display_names", cx)),
                        )
                        .child(
                            Badge::new(names.len().to_string()).variant(BadgeVariant::Secondary),
                        ),
                )
                .child(
                    div()
                        .id("user-dialog-previous-name-list")
                        .flex()
                        .flex_col()
                        .max_h(px(256.))
                        .smooth_scroll_y(window, cx)
                        .p(px(4.))
                        .children(rows),
                )
        });
    Some(card.into_any_element())
}

/// `UserDialogHeaderMediaBadges`: the profile's badges, each a hover card
/// with its image (opening the preview), name, description and assigned
/// date; on your own profile the card also toggles the badge's visibility
/// (`onToggleBadgeShowcased` / `onToggleBadgeVisibility`).
fn media_badges(d: &UserDialog, this: &Entity<UserDialog>, cx: &App) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let endpoint = d.session.read(cx).endpoint.clone();
    let title = d.profile_title();
    let profile_id = s(d.profile.as_ref(), "id").to_string();
    let me = d.is_current_user(cx);
    let busy = d.busy();
    let prefs = date_prefs(d.session.read(cx));
    let badges = d.profile.as_ref()?.get("badges")?.as_array()?;
    let items: Vec<AnyElement> = badges
        .iter()
        .enumerate()
        .filter_map(|(i, badge)| {
            let image = Some(first_s(
                Some(badge),
                &["badgeImageUrl", "imageUrl", "iconUrl", "image"],
            ))
            .filter(|u| !u.is_empty())
            .map(|u| image_url(u, 128, &endpoint))
            .unwrap_or_default();
            let badge_id = first_s(Some(badge), &["badgeId", "id"]).to_string();
            let raw_name = first_s(Some(badge), &["badgeName", "name"]);
            // `isRenderableBadge`.
            if image.is_empty() && raw_name.is_empty() && badge_id.is_empty() {
                return None;
            }
            // `resolveBadgeName`.
            let name = [raw_name, title.as_str(), profile_id.as_str()]
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or("")
                .to_string();
            let description = s(Some(badge), "badgeDescription").to_string();
            let assigned = s(Some(badge), "assignedAt").to_string();
            let assigned_text = (!assigned.is_empty()).then(|| {
                vrcx_0_native_kit::dates::format_date_filter(
                    assigned.as_str(),
                    vrcx_0_native_kit::dates::DateFilter::Long,
                    &prefs,
                )
            });
            let hidden = b(Some(badge), "hidden");
            let showcased = b(Some(badge), "showcased");
            let visible = showcased && !hidden;
            let label = if name.is_empty() {
                badge_id.clone()
            } else {
                name.clone()
            };
            let trigger = if image.is_empty() {
                div()
                    .id(("user-dialog-badge", i))
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .max_w(px(128.))
                    .px(px(8.))
                    .rounded(radius_md())
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(!visible, |el| el.opacity(0.6))
                    .child(div().min_w_0().truncate().child(label.clone()))
                    .into_any_element()
            } else {
                div()
                    .id(("user-dialog-badge", i))
                    .size(px(32.))
                    .flex_none()
                    .rounded(radius_md())
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .cursor_pointer()
                    .when(!visible, |el| el.opacity(0.6))
                    .child(RemoteImage::new(image.clone()).size_hint(32.).rounded(6.))
                    .into_any_element()
            };
            let this = this.clone();
            let card = HoverCard::new(("user-dialog-badge-card", i), trigger)
                .width(320.)
                .padding(0.)
                .content(move |_, cx| {
                    let p = theme(cx).palette().clone();
                    let preview = (image.clone(), name.clone());
                    let head: AnyElement = if image.is_empty() {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_h(px(96.))
                            .p(px(12.))
                            .bg(p.alpha("muted", 20.))
                            .child(Badge::new(label.clone()).variant(BadgeVariant::Outline))
                            .into_any_element()
                    } else {
                        div()
                            .id(("user-dialog-badge-preview", i))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .h(px(160.))
                            .p(px(12.))
                            .bg(p.alpha("muted", 20.))
                            .cursor_pointer()
                            .when(!visible, |el| el.opacity(0.6))
                            .on_click(move |_, window, cx| {
                                image_preview(preview.clone(), window, cx)
                            })
                            .child(RemoteImage::new(image.clone()).size_hint(160.).rounded(6.))
                            .into_any_element()
                    };
                    let mut info = div().flex().min_w_0().flex_col().gap(px(4.)).child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    );
                    if !description.is_empty() {
                        info = info.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.get("muted-foreground"))
                                .child(description.clone()),
                        );
                    }
                    let mut body = div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .p(px(12.))
                        .text_size(px(14.))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_start()
                                .justify_between()
                                .gap(px(12.))
                                .child(info)
                                .when(!visible, |el| {
                                    el.child(
                                        Badge::new(t("dialog.user.badges.hidden", cx))
                                            .variant(BadgeVariant::Outline),
                                    )
                                }),
                        );
                    if let Some(text) = assigned_text.clone() {
                        body = body.child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .text_color(p.get("muted-foreground"))
                                .child(t("dialog.user.badges.assigned", cx))
                                .child(div().min_w_0().truncate().child(text)),
                        );
                    }
                    if me {
                        let (show_this, hide_this) = (this.clone(), this.clone());
                        let (show_id, hide_id) = (badge_id.clone(), badge_id.clone());
                        let toggles = toolbar_segmented(
                            ("user-dialog-badge-visibility", i),
                            &[
                                SegmentOption::new(t("dialog.user.badges.visible", cx)).icon("eye"),
                                SegmentOption::new(t("dialog.user.badges.hidden", cx))
                                    .icon("eye-off"),
                            ],
                            Some(if visible { 0 } else { 1 }),
                            false,
                            move |index, _, cx| {
                                if busy {
                                    return;
                                }
                                match (index, visible) {
                                    // `onToggleBadgeShowcased(badge, true)`.
                                    (0, false) => actions::toggle_badge(
                                        &show_this,
                                        show_id.clone(),
                                        false,
                                        true,
                                        cx,
                                    ),
                                    // `onToggleBadgeVisibility(badge, true)`.
                                    (1, true) => actions::toggle_badge(
                                        &hide_this,
                                        hide_id.clone(),
                                        true,
                                        false,
                                        cx,
                                    ),
                                    _ => {}
                                }
                            },
                        );
                        body = body
                            .child(separator(cx))
                            .child(div().flex().w_full().child(toggles));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(head)
                        .child(body)
                });
            Some(card.into_any_element())
        })
        .collect();
    (!items.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(items)
            .into_any_element()
    })
}

/// `UserDialogHeaderMedia`.
fn media(d: &UserDialog, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let session = d.session.clone();
    let endpoint = session.read(cx).endpoint.clone();
    let profile = d.profile.as_ref();
    let title = d.profile_title();
    // `resolveUserDialogBannerColor`, `resolveUserDialogBannerUrl`.
    let banner_type = s(profile, "bannerType");
    let colour_hex = s(profile, "bannerColor");
    let banner_color = (banner_type == "color"
        && colour_hex.len() == 6
        && colour_hex.chars().all(|c| c.is_ascii_hexdigit()))
    .then(|| crate::entity::user::hex(&format!("#{colour_hex}")))
    .flatten();
    let banner_raw = match banner_type {
        "color" => "",
        "avatarBanner" => first_s(profile, &["bannerUrl", "currentAvatarImageUrl"]),
        _ => first_s(profile, &["bannerUrl", "bannerCustomUrl"]),
    };
    let sized_url = |raw: &str, size: u32| {
        if raw.is_empty() {
            String::new()
        } else {
            image_url(raw, size, &endpoint)
        }
    };
    let banner = sized_url(banner_raw, 1024);
    let icon_raw = s(profile, "iconUrl");
    let icon_url = sized_url(icon_raw, 512);
    let banner_fallback = sized_url(icon_raw, 1024);
    let initial = title
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let placeholder = |size: f32| {
        div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(gpui::white())
            .bg(p.get("muted"))
            .text_color(p.get("muted-foreground"))
            .text_size(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(if initial.is_empty() {
                icon("user", size / 2., p.get("muted-foreground")).into_any_element()
            } else {
                initial.clone().into_any_element()
            })
    };
    let has_media = banner_color.is_some() || !banner.is_empty() || !icon_url.is_empty();
    if !has_media && d.load != Load::Running {
        return div()
            .flex()
            .h(px(64.))
            .w_full()
            .items_center()
            .px(px(12.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("muted"))
            .child(placeholder(44.))
            .into_any_element();
    }
    let shown = if banner.is_empty() {
        banner_fallback.clone()
    } else {
        banner
    };
    let clickable = banner_color.is_none() && !shown.is_empty();
    let banner_el = div()
        .id("user-dialog-banner")
        .w_full()
        .relative()
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .overflow_hidden()
        .bg(banner_color.unwrap_or_else(|| p.get("muted")))
        .when(clickable, |el| {
            let (url, title) = (shown.clone(), title.clone());
            el.cursor_pointer().on_click(move |_, window, cx| {
                image_preview((url.clone(), title.clone()), window, cx)
            })
        })
        .when(banner_color.is_none() && !shown.is_empty(), |el| {
            let fallback = RemoteImage::new(banner_fallback.clone())
                .size_hint(320.)
                .rounded(8.);
            el.child(
                RemoteImage::new(shown.clone())
                    .size_hint(320.)
                    .fallback(fallback)
                    .rounded(8.),
            )
        });
    // `aspect-[4/3]`: the rail is 320px wide less the card's padding.
    let banner_el = banner_el.h(px(296. * 0.75));
    let frame = profile_avatar_frame(
        "user-dialog-icon-frame",
        s(profile, "iconFrame"),
        true,
        64.,
        &session,
        window,
        cx,
    );
    let icon_el = if icon_url.is_empty() {
        placeholder(64.).into_any_element()
    } else {
        let (url, title) = (icon_url.clone(), title);
        div()
            .relative()
            .size(px(64.))
            .child(
                div()
                    .id("user-dialog-user-icon")
                    .size_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.alpha("background", 90.))
                    .when(frame.is_none(), |el| {
                        el.border_2().border_color(gpui::white())
                    })
                    .cursor_pointer()
                    .tooltip(vrcx_0_native_kit::components::title_tip(t(
                        "dialog.user.action.open_user_icon",
                        cx,
                    )))
                    .on_click(move |_, window, cx| {
                        // Not the banner under it too.
                        cx.stop_propagation();
                        image_preview((url.clone(), title.clone()), window, cx)
                    })
                    .child(RemoteImage::new(icon_url).size_hint(64.).rounded(32.)),
            )
            .children(frame)
            .into_any_element()
    };
    div()
        .relative()
        .child(banner_el)
        .child(
            div()
                .absolute()
                .bottom(px(12.))
                .left(px(12.))
                .child(icon_el),
        )
        .into_any_element()
}

/// `UserDialogHeaderActions`: the "More actions" menu.
fn action_menu(d: &UserDialog, this: &Entity<UserDialog>, cx: &App) -> AnyElement {
    let me = d.is_current_user(cx);
    let friend = d.is_friend(cx);
    let (incoming, outgoing) = d.friend_request();
    let disabled = d.busy();
    let m = d.moderation;
    let profile = d.profile.as_ref();
    let session = d.session.read(cx);
    let standing = s(Some(&session.current_user), "accountStanding").to_string();
    let standing_alert = me && !standing.is_empty() && standing != "good";
    let can_invite = crate::entity::friend_actions::can_send_invite(session);
    let can_boop = b(Some(&session.current_user), "isBoopingEnabled");
    let avatar_target = s(profile, "currentAvatar").to_string();
    let fallback_avatar = s(profile, "fallbackAvatar").to_string();
    let is_moderator = b(profile, "$isModerator");

    let item = |label: SharedString, glyph: &str| entity_action_item(label).icon(glyph.to_string());
    // `recentDialogShortcut(actionType)`: a clock while the action is within
    // its cooldown.
    let recent = |action: RecentAction| {
        crate::entity::recent_action::is_recent(session, &d.user_id, action, cx)
    };
    let clock = |item: MenuItem, recent: bool| {
        if recent {
            item.trailing_icon("clock")
        } else {
            item
        }
    };
    let on = |f: fn(&Entity<UserDialog>, &mut Window, &mut App)| {
        let this = this.clone();
        move |window: &mut Window, cx: &mut App| f(&this, window, cx)
    };
    let mut entries: Vec<MenuEntry> = Vec::new();
    if !me {
        // `FavoriteActionSub`.
        if let Some(entry) = actions::favorite_entry(&d.favorite, cx) {
            entries.push(entry);
            entries.push(MenuEntry::Separator);
        }
    }
    {
        let this = this.clone();
        entries.push(
            item(t("common.actions.refresh", cx), "refresh-cw")
                .disabled(d.load == Load::Running)
                .on_select(move |_, cx| this.update(cx, |d, cx| d.load(true, cx)))
                .into(),
        );
    }
    entries.push(
        item(t("dialog.user.actions.edit_note_memo", cx), "notebook-pen")
            .on_select(on(actions::edit_memo))
            .into(),
    );
    if !avatar_target.is_empty() {
        entries.push(
            item(t("dialog.user.actions.show_avatar_author", cx), "user")
                .on_select(on(actions::show_avatar_author))
                .into(),
        );
    }
    if !fallback_avatar.is_empty() {
        let fallback_id = fallback_avatar;
        entries.push(
            item(t("dialog.user.actions.show_fallback_avatar", cx), "user")
                .on_select(move |window, cx| {
                    crate::entity::actions::open_avatar(
                        crate::entity::actions::AvatarTarget {
                            avatar_id: fallback_id.clone(),
                            title: "Fallback Avatar".into(),
                            seed: None,
                        },
                        window,
                        cx,
                    )
                })
                .into(),
        );
    }
    if !me {
        entries.push(
            item(
                t("dialog.user.actions.show_previous_instances", cx),
                "history",
            )
            .on_select({
                let this = this.clone();
                move |_, cx| this.update(cx, |d, cx| d.open_history(cx))
            })
            .into(),
        );
    }
    if me {
        entries.push(MenuEntry::Separator);
        entries.push(
            item(t("dialog.user.action.edit_social_status", cx), "pencil")
                .disabled(disabled)
                .on_select(super::super::social_status::open)
                .into(),
        );
        entries.push(
            item(t("dialog.user.actions.edit_profile", cx), "pencil")
                .disabled(disabled)
                .on_select(super::profile_edit::open)
                .into(),
        );
        entries.push(
            item(
                t("dialog.user.actions.vrchat_account", cx),
                if standing_alert {
                    "shield-alert"
                } else {
                    "user-cog"
                },
            )
            .on_select(super::vrchat_account::open)
            .into(),
        );
    }
    if !me {
        entries.push(MenuEntry::Separator);
        let request = |action: &'static str| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                actions::friend_request(&this, action, window, cx)
            }
        };
        if !friend && incoming {
            entries.push(
                item(
                    t("dialog.user.actions.accept_friend_request", cx),
                    "user-check",
                )
                .disabled(disabled)
                .on_select(request("accept"))
                .into(),
            );
            entries.push(
                item(
                    t("dialog.user.actions.decline_friend_request", cx),
                    "user-x",
                )
                .destructive()
                .disabled(disabled)
                .on_select(request("decline"))
                .into(),
            );
        } else if !friend && outgoing {
            entries.push(
                item(t("dialog.user.actions.cancel_friend_request", cx), "x")
                    .disabled(disabled)
                    .on_select(request("cancel"))
                    .into(),
            );
        } else if !friend {
            entries.push(
                clock(
                    item(
                        t("dialog.user.actions.send_friend_request", cx),
                        "user-plus",
                    )
                    .disabled(disabled)
                    .on_select(request("send")),
                    recent(RecentAction::SendFriendRequest),
                )
                .into(),
            );
        }
        if friend {
            entries.push(
                clock(
                    item(t("dialog.user.actions.invite", cx), "mail-plus")
                        .disabled(disabled || !can_invite)
                        .on_select(on(actions::invite)),
                    recent(RecentAction::Invite),
                )
                .into(),
            );
            entries.push(
                clock(
                    item(t("dialog.invite_message.header", cx), "message-square-plus")
                        .disabled(disabled || !can_invite)
                        .on_select(on(actions::invite_with_message)),
                    recent(RecentAction::InviteMessage),
                )
                .into(),
            );
            entries.push(
                clock(
                    item(t("dialog.user.actions.request_invite", cx), "mail-question")
                        .disabled(disabled)
                        .on_select(on(actions::request_invite)),
                    recent(RecentAction::RequestInvite),
                )
                .into(),
            );
            entries.push(
                clock(
                    item(
                        t("dialog.invite_request_message.header", cx),
                        "message-square-text",
                    )
                    .disabled(disabled)
                    .on_select(on(actions::request_invite_with_message)),
                    recent(RecentAction::RequestInviteMessage),
                )
                .into(),
            );
            entries.push(
                item(
                    t("dialog.user.actions.send_boop", cx),
                    "mouse-pointer-click",
                )
                .disabled(disabled || !can_boop)
                .on_select(on(actions::boop))
                .into(),
            );
        }
        entries.push(MenuEntry::Separator);
        entries.push(
            entity_action_sub(
                t("dialog.user.actions.group_actions", cx),
                [
                    item(t("dialog.user.actions.invite_to_group", cx), "users-round")
                        .disabled(disabled)
                        .on_select(on(actions::group_invite)),
                    item(t("dialog.user.actions.group_moderation", cx), "settings")
                        .disabled(disabled)
                        .on_select(on(actions::group_moderation)),
                ],
            )
            .icon("users-round")
            .disabled(disabled)
            .into(),
        );
        let moderate = |kind: &'static str, enabled: bool| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                actions::moderation(&this, kind, enabled, window, cx)
            }
        };
        let extended = |kind: &'static str, enabled: bool| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                actions::extended_moderation(&this, kind, enabled, window, cx)
            }
        };
        let avatar = |hide: bool| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| actions::avatar_override(&this, hide, cx)
        };
        let mut block = item(
            t(
                if m.block {
                    "dialog.user.actions.moderation_unblock"
                } else {
                    "dialog.user.actions.moderation_block"
                },
                cx,
            ),
            "ban",
        )
        .disabled(disabled || (!m.block && is_moderator))
        .on_select(moderate("block", !m.block));
        if !m.block {
            block = block.destructive();
        }
        let mut moderation: Vec<MenuItem> = vec![
            block,
            item(
                t(
                    if m.mute {
                        "dialog.user.actions.moderation_unmute"
                    } else {
                        "dialog.user.actions.moderation_mute"
                    },
                    cx,
                ),
                "volume-x",
            )
            .disabled(disabled || (!m.mute && is_moderator))
            .on_select(moderate("mute", !m.mute)),
        ];
        if m.hide_avatar || m.show_avatar {
            moderation.push(
                item(
                    t("dialog.user.actions.reset_avatar_visibility", cx),
                    "rotate-ccw",
                )
                .disabled(disabled)
                .on_select(avatar(m.hide_avatar)),
            );
        } else {
            moderation.push(
                item(
                    t("dialog.user.actions.moderation_hide_avatar", cx),
                    "eye-off",
                )
                .disabled(disabled)
                .on_select(avatar(true)),
            );
            moderation.push(
                item(t("dialog.user.actions.moderation_show_avatar", cx), "eye")
                    .disabled(disabled)
                    .on_select(avatar(false)),
            );
        }
        moderation.push(
            item(
                t(
                    if m.interact_off {
                        "dialog.user.actions.moderation_enable_avatar_interaction"
                    } else {
                        "dialog.user.actions.moderation_disable_avatar_interaction"
                    },
                    cx,
                ),
                "hand",
            )
            .disabled(disabled)
            .on_select(extended("interactOff", !m.interact_off)),
        );
        moderation.push(
            item(
                t(
                    if m.mute_chat {
                        "dialog.user.actions.moderation_enable_chatbox"
                    } else {
                        "dialog.user.actions.moderation_disable_chatbox"
                    },
                    cx,
                ),
                "message-square-x",
            )
            .disabled(disabled)
            .on_select(extended("muteChat", !m.mute_chat)),
        );
        entries.push(
            entity_action_sub(t("dialog.user.actions.moderation_actions", cx), moderation)
                .icon("shield")
                .disabled(disabled)
                .into(),
        );
        entries.push(MenuEntry::Separator);
        if friend {
            entries.push(
                item(t("dialog.user.actions.unfriend", cx), "user-round-minus")
                    .destructive()
                    .disabled(disabled)
                    .on_select(on(actions::unfriend))
                    .into(),
            );
        }
        entries.push(
            item(t("dialog.user.actions.report_user", cx), "flag")
                .destructive()
                .disabled(disabled)
                .on_select(on(actions::report_user))
                .into(),
        );
    }
    EntityActionDropdown::new("user-dialog-actions")
        .busy(d.load == Load::Running || disabled)
        .dangerous(m.block)
        .indicator(incoming || outgoing || standing_alert)
        .entries(entries)
        .into_any_element()
}

/// The name row: nameplate, status dot, the name (copies on click), the
/// developer gem, and the actions menu.
fn title_row(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let session = d.session.clone();
    let profile = d.profile.as_ref();
    let presence = d.presence(cx);
    let status = s(profile, "status").to_string();
    let state_text = t(status_state_key(presence.kind, &status), cx);
    let dot = status_dot(&presence, &status, &p);
    let title = d.profile_title();
    let copyable = first_s(profile, &["displayName", "username"]).to_string();
    let show_nameplate = session
        .read(cx)
        .pref_bool("showUserDialogNameplateEffect", true);
    let nameplate = if show_nameplate {
        profile_nameplate(
            "user-dialog-nameplate",
            s(profile, "nameplateEffect"),
            true,
            p.get("card"),
            6.,
            &session,
            window,
            cx,
        )
    } else {
        None
    };
    let has_plate = nameplate.is_some();
    let name_color = if has_plate {
        gpui::white()
    } else {
        p.get("card-foreground")
    };
    let dot_el = div()
        .id("user-dialog-status-dot")
        .flex()
        .flex_none()
        .size(px(16.))
        .items_center()
        .justify_center()
        .tooltip(vrcx_0_native_kit::components::title_tip(state_text))
        .children(dot.map(|dot| user_status_dot(dot, 10., DotVariant::Inline, &p)));
    // `AutoFitDisplayName`: 18px, shrinking to 12px for long names.
    let len = title.chars().count() as f32;
    let font = if len > 18. {
        (18. * 18. / len).max(12.)
    } else {
        18.
    };
    let name_el = if copyable.is_empty() {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(font))
            .child(title)
            .into_any_element()
    } else {
        // The tooltip's own root does not shrink: a box that may holds it.
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(hint_tooltip(
                "user-dialog-name-tip",
                div()
                    .id("user-dialog-name")
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .text_size(px(font))
                    .on_click(move |_, _, cx| {
                        actions::copy_user_text(&copyable, "dialog.user.info.display_name", cx)
                    })
                    .child(title),
                t("common.actions.copy", cx),
            ))
            .into_any_element()
    };
    let gem = (d.user_id == OWNER_USER_ID).then(|| {
        hint_tooltip(
            "user-dialog-owner",
            div()
                .flex_none()
                .child(icon("gem", 16., gpui::rgb(0x60a5fa).into())),
            t("dialog.user.badges.developer", cx),
        )
    });
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(36.))
                .ml(px(-6.))
                .rounded(px(6.))
                .overflow_hidden()
                .children(nameplate)
                .child(
                    div()
                        .relative()
                        .flex()
                        .min_h(px(36.))
                        .min_w_0()
                        .items_center()
                        .gap_x(px(8.))
                        .px(px(6.))
                        .py(px(4.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(gpui::relative(1.25))
                        .text_color(name_color)
                        .child(dot_el)
                        .child(name_el)
                        .children(gem),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(action_menu(d, this, cx)),
        )
        .into_any_element()
}

/// `HeaderPreferenceRow`: the value is a ghost button when it toggles.
fn preference_row(
    id: &'static str,
    label: SharedString,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> EntityFactRow {
    let p = theme(cx).palette().clone();
    let value = t(
        if checked {
            "dialog.user.info.avatar_cloning_allow"
        } else {
            "dialog.user.info.avatar_cloning_deny"
        },
        cx,
    );
    EntityFactRow::new(label).child(
        div()
            .id(id)
            .min_w_0()
            .px(px(4.))
            .text_xs()
            .text_color(p.get("muted-foreground"))
            .truncate()
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .hover(|s| s.text_color(p.get("foreground")))
                    .on_click(move |_, _, cx| on_toggle(cx))
            })
            .child(value),
    )
}

/// The `ageVerificationStatus` a click saves (`toggleSelfAgeVerification`).
fn next_age_verification(current: &str) -> &'static str {
    if current == "18+" {
        "hidden"
    } else {
        "18+"
    }
}

/// `profile.isBoopingEnabled !== false`.
fn booping_on(profile: Option<&Value>) -> bool {
    profile
        .and_then(|p| p.get("isBoopingEnabled"))
        .and_then(Value::as_bool)
        != Some(false)
}

/// One self preference row; the click saves `patch` (`saveCurrentUserPatch`).
#[allow(clippy::too_many_arguments)]
fn self_toggle(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    id: &'static str,
    label_key: &'static str,
    checked: bool,
    patch: Value,
    success_key: &'static str,
    error_key: &'static str,
    cx: &App,
) -> EntityFactRow {
    let this = this.clone();
    preference_row(
        id,
        t(label_key, cx),
        checked,
        d.busy(),
        move |cx| actions::save_self_setting(&this, patch.clone(), success_key, error_key, cx),
        cx,
    )
}

/// `UserDialogHeaderFacts`.
fn facts(d: &UserDialog, this: &Entity<UserDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let profile = d.profile.as_ref();
    let id = s(profile, "id").to_string();
    let username = s(profile, "username");
    let username = (username != id && !username.is_empty()).then(|| username.to_string());
    let url = user_url(&id);
    let mut list = entity_fact_list(cx)
        .border_t_1()
        .border_color(p.get("stroke-subtle"))
        .pt(px(12.));
    if d.is_current_user(cx) {
        list = list
            .child(self_toggle(
                d,
                this,
                "user-dialog-pref-avatar-cloning",
                "dialog.user.info.avatar_cloning",
                b(profile, "allowAvatarCopying"),
                json!({ "allowAvatarCopying": !b(profile, "allowAvatarCopying") }),
                "dialog.user.success.avatar_cloning_setting_updated",
                "dialog.user.toast.failed_to_update_avatar_cloning_setting",
                cx,
            ))
            .child(self_toggle(
                d,
                this,
                "user-dialog-pref-booping",
                "dialog.user.info.booping",
                booping_on(profile),
                json!({ "isBoopingEnabled": !booping_on(profile) }),
                "dialog.user.success.booping_setting_updated",
                "dialog.user.toast.failed_to_update_booping_setting",
                cx,
            ))
            .child(self_toggle(
                d,
                this,
                "user-dialog-pref-shared-connections",
                "dialog.user.info.show_mutual_friends",
                !b(profile, "hasSharedConnectionsOptOut"),
                json!({ "hasSharedConnectionsOptOut": !b(profile, "hasSharedConnectionsOptOut") }),
                "dialog.user.success.shared_connections_setting_updated",
                "dialog.user.toast.failed_to_update_shared_connections_setting",
                cx,
            ))
            // `toggleSelfAgeVerification`, for age-verified accounts only.
            .children(b(profile, "ageVerified").then(|| {
                let shown = s(profile, "ageVerificationStatus");
                self_toggle(
                    d,
                    this,
                    "user-dialog-pref-age-verification",
                    "dialog.user.info.show_age_verification",
                    shown == "18+",
                    json!({ "ageVerificationStatus": next_age_verification(shown) }),
                    "dialog.user.success.age_verification_setting_updated",
                    "dialog.user.toast.failed_to_update_age_verification_setting",
                    cx,
                )
            }))
            .child(self_toggle(
                d,
                this,
                "user-dialog-pref-discord-connections",
                "dialog.user.info.show_discord_connections",
                !b(profile, "hasDiscordFriendsOptOut"),
                json!({ "hasDiscordFriendsOptOut": !b(profile, "hasDiscordFriendsOptOut") }),
                "dialog.user.success.discord_connections_setting_updated",
                "dialog.user.toast.failed_to_update_discord_connections_setting",
                cx,
            ));
    }
    if let Some(name) = username {
        let copy = name.clone();
        list = list.child(
            EntityFactRow::new(t("dialog.user.info.username", cx)).child(
                EntityFactValue::new("user-dialog-fact-username", name.clone())
                    .title(name)
                    .child(entity_fact_action(
                        "user-dialog-copy-username",
                        t("common.actions.copy", cx),
                        "copy",
                        move |_, cx| {
                            actions::copy_user_text(&copy, "dialog.user.info.username", cx)
                        },
                    )),
            ),
        );
    }
    if !id.is_empty() {
        let copy = id.clone();
        list = list.child(
            EntityFactRow::new(t("dialog.user.info.id", cx)).child(
                EntityFactValue::new("user-dialog-fact-id", compact_user_id(&id))
                    .title(id.clone())
                    .child(entity_fact_action(
                        "user-dialog-copy-id",
                        t("dialog.user.info.copy_id", cx),
                        "copy",
                        move |_, cx| actions::copy_user_text(&copy, "dialog.user.info.id", cx),
                    )),
            ),
        );
    }
    if !url.is_empty() {
        let (open, copy) = (url.clone(), url.clone());
        list = list.child(
            EntityFactRow::new(t("dialog.user.info.url", cx)).child(
                EntityFactValue::new("user-dialog-fact-url", compact_url(&url))
                    .title(url.clone())
                    .child(entity_fact_action(
                        "user-dialog-open-url",
                        t("common.actions.open_link", cx),
                        "external-link",
                        move |_, cx| cx.open_url(&open),
                    ))
                    .child(entity_fact_action(
                        "user-dialog-copy-url",
                        t("dialog.user.info.copy_url", cx),
                        "copy",
                        move |_, cx| actions::copy_user_text(&copy, "dialog.user.info.url", cx),
                    )),
            ),
        );
    }
    let joined = s(profile, "date_joined");
    if !joined.is_empty() {
        let prefs = date_prefs(d.session.read(cx));
        let options = DateOptions {
            date_style: Some(FormatStyle::Medium),
            ..DateOptions::new()
        };
        let text = format_date_time(joined, &options, &prefs, None, "");
        if !text.is_empty() {
            list =
                list.child(EntityFactRow::new(t("dialog.user.info.date_joined", cx)).value(text));
        }
    }
    let discord = s(profile, "discordId").to_string();
    if !discord.is_empty() {
        let this = this.clone();
        list = list.child(
            EntityFactRow::new("Discord").child(
                EntityFactValue::new("user-dialog-fact-discord", t("common.actions.open", cx))
                    .mono(false)
                    .child(entity_fact_action(
                        "user-dialog-open-discord",
                        t("dialog.user.tags.open_in_discord", cx),
                        "external-link",
                        move |_, cx| actions::open_discord(&this, discord.clone(), cx),
                    )),
            ),
        );
    }
    let links: Vec<String> = profile
        .and_then(|p| p.get("bioLinks"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    for (i, link) in links.iter().enumerate() {
        list = list.child(entity_link_fact_row(
            ("user-dialog-link", i),
            crate::entity::bio_link::fact(link),
            |link, _, cx| cx.open_url(link),
            |link, _, cx| actions::copy_user_text(link, "dialog.group.info.links", cx),
            cx,
        ));
    }
    list.into_any_element()
}

/// `UserDialogHeaderSection`.
pub(super) fn header(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p: Palette = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let profile = d.profile.as_ref();
    let me = d.is_current_user(cx);
    let (incoming, _) = d.friend_request();
    let show_banner = !me && !d.is_friend(cx) && incoming;
    let disabled = d.busy();

    let mut card = EntityOverviewCard::new().media(media(d, window, cx));
    card = card.child(title_row(d, this, window, cx));
    if show_banner {
        let request = |action: &'static str| {
            let this = this.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                actions::friend_request(&this, action, window, cx)
            }
        };
        card = card.child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(8.))
                .p(px(10.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("stroke-subtle"))
                .bg(p.alpha("muted", 40.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .child(row_icon("user-plus", p.get("foreground")))
                        .child(t("dialog.user.friend_request.incoming_banner", cx)),
                )
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("user-dialog-accept", t("common.actions.accept", cx))
                                    .size(ButtonSize::Sm)
                                    .disabled(disabled)
                                    .on_click(request("accept")),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("user-dialog-decline", t("common.actions.decline", cx))
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Outline)
                                    .disabled(disabled)
                                    .on_click(request("decline")),
                            ),
                        ),
                ),
        );
    }
    if !me {
        card = card.children(flags(d, show_banner, cx));
    }

    // Meta rows.
    let mut meta: Vec<AnyElement> = Vec::new();
    let presence = d.presence(cx);
    if matches!(presence.kind, Kind::Online | Kind::Active) {
        if let Some(since) = presence.online_since_ms.filter(|s| *s > 0.) {
            let ms = now_ms() - since;
            if ms > 0. {
                let text = time_to_text(ms, false, &TimeUnitLabels::default(), " ");
                meta.push(
                    meta_row(
                        Some("clock"),
                        muted,
                        vec![div()
                            .min_w_0()
                            .truncate()
                            .child(t_with(
                                "dialog.user.info.estimated_online_for",
                                &[("duration", text)],
                                cx,
                            ))
                            .into_any_element()],
                    )
                    .into_any_element(),
                );
            }
        }
    }
    meta.push(meta_row(None, muted, attributes(d, cx)).into_any_element());
    let pronouns = s(profile, "pronouns").to_string();
    let names = previous_names(d);
    if !pronouns.is_empty() || !names.is_empty() {
        let mut parts: Vec<AnyElement> = Vec::new();
        if !pronouns.is_empty() {
            parts.push(
                // As for the name: the box shrinks, the tooltip's root cannot.
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(hint_tooltip(
                        "user-dialog-pronouns",
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .child(row_icon("user-round", muted))
                            .child(div().min_w_0().truncate().child(pronouns.clone())),
                        t("dialog.user.pronouns", cx),
                    ))
                    .into_any_element(),
            );
        }
        parts.extend(previous_names_badge(names, cx));
        meta.push(
            meta_row(pronouns.is_empty().then_some("user-round"), muted, parts).into_any_element(),
        );
    }
    let langs = languages(profile);
    if !langs.is_empty() {
        let count = langs.len();
        let parts = langs
            .iter()
            .enumerate()
            .map(|(i, key)| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(language_name(key, cx))
                    .when(i + 1 < count, |el| el.child(dot_sep()))
                    .into_any_element()
            })
            .collect();
        meta.push(meta_row(Some("globe"), muted, parts).into_any_element());
    }
    card = card.child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(6.))
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(muted)
            .children(meta),
    );

    if let Some(badges) = media_badges(d, this, cx) {
        card = card.child(separator(cx)).child(badges);
    }
    let status = s(profile, "statusDescription").to_string();
    if !status.is_empty() {
        card = card.child(separator(cx)).child(
            div()
                .id("user-dialog-status-description")
                .flex()
                .min_w_0()
                .items_start()
                .gap(px(8.))
                .max_h(px(96.))
                .smooth_scroll_y(window, cx)
                .text_color(muted)
                .child(row_icon("pencil", muted).mt(px(2.)))
                .child(div().min_w_0().child(status))
                .when(me, |el| {
                    el.cursor_pointer()
                        .on_click(|_, window, cx| super::super::social_status::open(window, cx))
                }),
        );
    }
    if !d.detail.is_empty() {
        card = card.child(
            div()
                .text_size(px(13.))
                .text_color(muted)
                .child(d.detail.clone()),
        );
    }
    card = card.child(facts(d, this, cx));
    card.into_any_element()
}

#[cfg(test)]
mod age_verification_tests {
    use super::next_age_verification;

    #[test]
    fn the_age_verification_toggle_switches_both_ways() {
        assert_eq!(next_age_verification("18+"), "hidden");
        assert_eq!(next_age_verification("hidden"), "18+");
    }
}
