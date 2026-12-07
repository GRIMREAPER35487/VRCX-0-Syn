//! The feed's cells (`FeedTableParts`, `FeedDetailCell`,
//! `FeedExpandedRow`): the user link and its menu, the type indicator,
//! the detail (a location link, a status change, an avatar, a bio), and
//! the expanded comparison under a row.

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, FontWeight, HighlightStyle, Hsla, SharedString,
    StrikethroughStyle, StyledText, Window,
};
use vrcx_0_contracts::feed::FeedRowOutput;
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::data_table::{log_filter_menu_items, LogFilterCommands, LogFilterTarget};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{ContextMenu, MenuEntry, MenuItem, Side, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::theme::{radius_lg, text, theme, Palette};

use super::avatar_author::avatar_info;
use super::diff::{word_diff, Mark};
use crate::entity::friend_actions;
use crate::entity::location::Location;
use crate::entity::{actions, actions::WorldTarget};
use crate::roster::{status_of, Place};
use crate::session::Session;

pub const UNKNOWN: &str = "Unknown";

fn s(v: &Option<String>) -> String {
    v.as_deref().unwrap_or("").trim().to_string()
}

fn is_user_id(value: &str) -> bool {
    value.starts_with("usr_") && value.len() > 4
}

/// `resolveFeedUserId`.
pub fn user_id_of(row: &FeedRowOutput) -> String {
    let direct = s(&row.user_id);
    if !direct.is_empty() {
        return direct;
    }
    let name = s(&row.display_name);
    if is_user_id(&name) {
        name
    } else {
        String::new()
    }
}

/// `resolveDisplayNameCandidate`.
fn candidate(value: &str, user_id: &str) -> String {
    let v = value.trim();
    if v.is_empty() || v == user_id || v == UNKNOWN || is_user_id(v) {
        String::new()
    } else {
        v.to_string()
    }
}

/// `resolveFeedUserDisplayName`: the row's own name first, then the
/// friend record's, else "Unknown".
pub fn display_name(row: &FeedRowOutput, session: &Session) -> String {
    let user_id = user_id_of(row);
    let own = candidate(&s(&row.display_name), &user_id);
    if !own.is_empty() {
        return own;
    }
    let friend = session
        .roster
        .friends
        .get(&user_id)
        .map(|f| {
            if f.display_name.is_empty() {
                f.username.clone()
            } else {
                f.display_name.clone()
            }
        })
        .unwrap_or_default();
    let friend = candidate(&friend, &user_id);
    if friend.is_empty() {
        UNKNOWN.into()
    } else {
        friend
    }
}

/// `resolveFeedLocationForDisplay`: an Online row's "offline" is none.
pub fn shown_location(row: &FeedRowOutput) -> String {
    let location = s(&row.location);
    let state = location.to_lowercase();
    let offline = state == "offline" || state == "offline:offline" || state.starts_with("offline ");
    if row.r#type.as_deref() == Some("Online") && offline {
        String::new()
    } else {
        location
    }
}

/// `getFeedRowFilterTarget`.
pub fn filter_target(row: &FeedRowOutput, session: &Session, cx: &App) -> LogFilterTarget {
    let kind = s(&row.r#type);
    let located = matches!(kind.as_str(), "GPS" | "Online" | "Offline");
    LogFilterTarget {
        user_id: user_id_of(row),
        user_name: display_name(row, session),
        kind_label: if kind.is_empty() {
            String::new()
        } else {
            t(&format!("view.feed.filters.{kind}"), cx).to_string()
        },
        world_id: if located {
            Place::parse(&shown_location(row)).world_id
        } else {
            String::new()
        },
        world_name: s(&row.world_name),
        kind,
    }
}

/// `FeedTypeIndicator`: the type's 14px icon and its muted label.
pub fn type_cell(kind: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let (name, color): (&str, Hsla) = match kind {
        "GPS" => ("map-pin", gpui::rgb(0x0ea5e9).into()),
        "Online" => ("log-in", p.get("status-online")),
        "Offline" => ("log-out", gpui::rgb(0x94a3b8).into()),
        "Status" => ("pencil-line", muted.opacity(0.7)),
        "Avatar" => ("person-standing", muted.opacity(0.7)),
        "Bio" => ("file-text", muted.opacity(0.7)),
        _ => ("", muted),
    };
    let label = if kind.is_empty() {
        SharedString::default()
    } else {
        t(&format!("view.feed.filters.{kind}"), cx)
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .when(!name.is_empty(), |el| el.child(icon(name, 14., color)))
        .child(div().truncate().text_color(muted).child(label))
        .into_any_element()
}

/// `resolveFeedStatusMeta`'s dot colour.
fn status_color(status: &str, p: &Palette) -> Option<Hsla> {
    match status_of(status) {
        "active" => Some(p.get("status-online")),
        "join me" => Some(p.get("status-joinme")),
        "ask me" => Some(p.get("status-askme")),
        "busy" => Some(p.get("status-busy")),
        _ => None,
    }
}

/// `userStatusLabel` for a status string.
fn status_label(status: &str, cx: &App) -> String {
    let key = match status_of(status) {
        "active" => "dialog.user.status.online",
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "offline" => "dialog.user.status.offline",
        _ => return status.to_string(),
    };
    t(key, cx).to_string()
}

/// `FeedStatusBadge`: a `size-2.5` dot (titled with the status when there
/// is no label) and an optional muted label.
fn status_badge(id: SharedString, status: &str, label: Option<String>, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let dot = status_color(status, p).map(|c| {
        let dot = div().flex_none().size(px(10.)).rounded_full().bg(c);
        if label.is_none() {
            Tooltip::new(id, dot, status_label(status, cx)).into_any_element()
        } else {
            dot.into_any_element()
        }
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .children(dot)
        .when_some(label, |el, label| {
            el.child(
                div()
                    .truncate()
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
        })
        .into_any_element()
}

/// `FeedUserLink`: the name as a link opening the user dialog, with the
/// friend actions and the row filters on right-click.
pub fn user_link(
    id: SharedString,
    row: &FeedRowOutput,
    session: &Entity<Session>,
    commands: &LogFilterCommands,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let s_ = session.read(cx);
    let user_id = user_id_of(row);
    let name = display_name(row, s_);
    let open = {
        let (user_id, name) = (user_id.clone(), name.clone());
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            if !user_id.is_empty() {
                actions::open_user((user_id.clone(), name.clone()), window, cx)
            }
        }
    };
    let link = div()
        .id(SharedString::from(format!("{id}-link")))
        .max_w_full()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .when(!user_id.is_empty(), |el| {
            el.cursor_pointer()
                .hover(|st| st.text_color(p.get("content-primary")))
                .on_click(open)
        })
        .when(user_id.is_empty(), |el| el.opacity(0.5))
        .child(name.clone());
    let (session, commands) = (session.clone(), commands.clone());
    let target = filter_target(row, s_, cx);
    let row = row.clone();
    ContextMenu::deferred(id, link, move |_, cx| {
        user_menu(&row, &target, &session, &commands, cx)
    })
    .width(224.)
    .into_any_element()
}

fn user_menu(
    row: &FeedRowOutput,
    target: &LogFilterTarget,
    session: &Entity<Session>,
    commands: &LogFilterCommands,
    cx: &App,
) -> Vec<MenuEntry> {
    let s_ = session.read(cx);
    let user_id = user_id_of(row);
    let name = display_name(row, s_);
    let friend = s_.roster.friends.get(&user_id);
    // `resolveFriendPresenceLocation(friend, { preferTraveling: true })`.
    let location = friend
        .map(|f| f.presence.location_tag(true, false))
        .unwrap_or_default();
    let place = Place::parse(&location);
    let world_target = place.world_id.clone();
    let world_dialog_target = if place.is_real_instance && !place.tag.is_empty() {
        place.tag.clone()
    } else {
        world_target.clone()
    };
    let group_target = place.group_id.clone();
    let is_me = !user_id.is_empty() && user_id == s_.user_id.as_ref();
    let can_use = !is_me
        && place.is_real_instance
        && !place.world_id.is_empty()
        && !place.instance_id.is_empty()
        && friend_actions::can_invite_self(
            &location,
            &s_.user_id,
            &friend_actions::friend_ids(s_),
            &s_.group_instances,
        );
    let hidden = friend_actions::feed_hidden_users(s_).contains(&user_id);
    let hide_all = s_.pref_bool("feedHiddenUsersHideAll", false);
    let can_invite = friend_actions::can_send_invite(s_);
    let can_boop = s_
        .current_user
        .get("isBoopingEnabled")
        .and_then(serde_json::Value::as_bool)
        == Some(true);
    let world_title = friend
        .map(|_| String::new())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| world_target.clone());
    let short = place.short_name.clone();

    let mut entries: Vec<MenuEntry> = Vec::new();
    {
        let (user_id, name) = (user_id.clone(), name.clone());
        entries.push(
            MenuItem::new(t("table.playerList.user", cx))
                .icon("user")
                .disabled(user_id.is_empty())
                .on_select(move |window, cx| {
                    actions::open_user((user_id.clone(), name.clone()), window, cx)
                })
                .into(),
        );
    }
    entries.push(
        MenuItem::new(t("table.playerList.location", cx))
            .icon("globe")
            .disabled(world_target.is_empty())
            .on_select(move |window, cx| {
                actions::open_world(
                    WorldTarget {
                        target: world_dialog_target.clone(),
                        title: world_title.clone(),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
            .into(),
    );
    entries.push(
        MenuItem::new(t("side_panel.groups", cx))
            .icon("users")
            .disabled(group_target.is_empty())
            .on_select(move |window, cx| {
                actions::open_group((group_target.clone(), String::new()), window, cx)
            })
            .into(),
    );
    entries.push(MenuEntry::Separator);
    // `LaunchModeContextMenuGroup`.
    {
        let (l, sh, sess) = (location.clone(), short.clone(), session.clone());
        let usable =
            place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty();
        entries.push(
            MenuItem::new(t("dialog.instance.action.open_in_game", cx))
                .icon("gamepad-2")
                .disabled(!usable)
                .on_select(move |_, cx| actions::open_in_game(&l, &sh, &sess, cx))
                .into(),
        );
        for (desktop, key, glyph) in [
            (false, "dialog.launch.tile.vr", "rectangle-goggles"),
            (true, "dialog.launch.tile.desktop", "monitor"),
        ] {
            let (l, sh) = (location.clone(), short.clone());
            entries.push(
                MenuItem::new(t(key, cx))
                    .icon(glyph)
                    .disabled(!can_use)
                    .on_select(move |window, cx| {
                        actions::launch((l.clone(), sh.clone(), desktop), window, cx)
                    })
                    .into(),
            );
        }
    }
    entries.push(MenuEntry::Separator);
    {
        let (l, sh, sess) = (location.clone(), short.clone(), session.clone());
        entries.push(
            MenuItem::new(t("dialog.launch.self_invite", cx))
                .icon("external-link")
                .disabled(!can_use)
                .on_select(move |_, cx| actions::self_invite(&l, &sh, &sess, cx))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    {
        let (u, n, sess) = (user_id.clone(), name.clone(), session.clone());
        entries.push(
            MenuItem::new(t("dialog.user.actions.invite", cx))
                .icon("external-link")
                .disabled(is_me || !can_invite)
                .on_select(move |window, cx| friend_actions::send_invite(&u, &n, &sess, window, cx))
                .into(),
        );
        let (u, n, sess) = (user_id.clone(), name.clone(), session.clone());
        entries.push(
            MenuItem::new(t("dialog.user.actions.request_invite", cx))
                .icon("external-link")
                .disabled(is_me)
                .on_select(move |window, cx| {
                    friend_actions::request_invite(&u, &n, &sess, window, cx)
                })
                .into(),
        );
        let (u, n) = (user_id.clone(), name.clone());
        entries.push(
            MenuItem::new(t("dialog.user.actions.send_boop", cx))
                .icon("external-link")
                .disabled(is_me || !can_boop)
                .on_select(move |window, cx| friend_actions::boop(&u, &n, window, cx))
                .into(),
        );
    }
    entries.push(MenuEntry::Separator);
    if !is_me {
        let key = match (hide_all, hidden) {
            (true, true) => "view.feed.context.unhide_user_all",
            (true, false) => "view.feed.context.hide_user_all",
            (false, true) => "view.feed.context.unhide_user",
            (false, false) => "view.feed.context.hide_user",
        };
        let (u, sess) = (user_id.clone(), session.clone());
        entries.push(
            MenuItem::new(t(key, cx))
                .icon(if hidden { "eye" } else { "eye-off" })
                .disabled(user_id.is_empty())
                .on_select(move |_, cx| friend_actions::set_feed_hidden(&u, !hidden, &sess, cx))
                .into(),
        );
        entries.push(MenuEntry::Separator);
    }
    {
        let n = name.clone();
        entries.push(
            MenuItem::new(t("dialog.user.info.copy_display_name", cx))
                .icon("copy")
                .disabled(name.is_empty())
                .on_select(move |_, cx| {
                    let what = t("dialog.user.info.display_name", cx).to_string();
                    let message = t_with("view.feed.dynamic.value_copied", &[("value", what)], cx);
                    actions::copy_text(n.trim(), message, cx)
                })
                .into(),
        );
    }
    let user_only = LogFilterTarget {
        user_id: target.user_id.clone(),
        user_name: if name.is_empty() {
            UNKNOWN.into()
        } else {
            name
        },
        ..Default::default()
    };
    entries.extend(log_filter_menu_items(&user_only, commands, cx));
    entries
}

/// `FeedLocationLink`: the shared `Location` with its menu, launch actions
/// and the world filters, the world name at `text-foreground/85`.
fn location_link(
    id: SharedString,
    location: &str,
    world_name: &str,
    group_name: &str,
    session: &Entity<Session>,
    commands: Option<&LogFilterCommands>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let place = Place::parse(location);
    let target = if location.is_empty() {
        place.world_id.clone()
    } else {
        location.to_string()
    };
    let extra = commands
        .map(|c| {
            let world = LogFilterTarget {
                world_id: place.world_id.clone(),
                world_name: world_name.to_string(),
                ..Default::default()
            };
            log_filter_menu_items(&world, c, cx)
        })
        .unwrap_or_default();
    div()
        .min_w(px(0.))
        .max_w_full()
        .text_size(px(text::SM))
        .text_color(p.get("muted-foreground"))
        .child(
            Location::new(id, target, session)
                .hint(world_name)
                .group_hint(group_name)
                .context_menu()
                .launch_actions()
                .disable_tooltip()
                .previous_instances_disabled(place.world_id.is_empty())
                .world_name_style(p.get("foreground").opacity(0.85), FontWeight::NORMAL)
                .extra_entries(extra),
        )
        .into_any_element()
}

/// `AvatarInfoLine`: the name (or "unknown avatar", or "Resolving avatar
/// info" while the file metadata loads), a lock when it is the user's own,
/// and the tags. The name opens the avatar's author.
#[allow(clippy::too_many_arguments)]
fn avatar_line(
    id: SharedString,
    session: &Entity<Session>,
    image_url: &str,
    name: &str,
    tags: &Option<Vec<String>>,
    owner: &str,
    user: &str,
    show_tags: bool,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let info = avatar_info(session, image_url, name, owner, cx);
    let (owner, user) = (info.owner.clone(), user.trim().to_string());
    let own = !owner.is_empty() && !user.is_empty() && owner == user;
    let label = if info.resolving {
        "Resolving avatar info".to_string()
    } else if info.name.is_empty() {
        t("dialog.user.info.unknown_avatar", cx).to_string()
    } else {
        info.name.clone()
    };
    let clickable = !image_url.trim().is_empty();
    let title = info.name.clone();
    let (resolving, failed) = (info.resolving, info.failed);
    let unavailable = t("view.feed.error.avatar_author_unavailable", cx).to_string();
    let private = t("view.feed.error.avatar_is_private_or_not_found", cx).to_string();
    let unresolved = t("view.feed.toast.failed_to_resolve_avatar_author", cx).to_string();
    let author = owner.clone();
    let tags = tags
        .as_ref()
        .filter(|t| show_tags && !t.is_empty())
        .map(|t| {
            t.iter()
                .map(|tag| tag.replacen("content_", "", 1))
                .collect::<Vec<_>>()
                .join(", ")
        });
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w(px(0.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .text_color(muted)
                .child(
                    div()
                        .id(id)
                        .truncate()
                        .when(clickable, |el| {
                            el.cursor_pointer().on_click(move |_, window, cx| {
                                if resolving {
                                    return;
                                }
                                let warn = |text: &str, kind: ToastKind, cx: &mut App| {
                                    actions::toast(kind, text.to_string(), cx)
                                };
                                if failed {
                                    warn(&unresolved, ToastKind::Error, cx);
                                } else if author.is_empty() {
                                    warn(&unavailable, ToastKind::Warning, cx);
                                } else if author == user {
                                    warn(&private, ToastKind::Warning, cx);
                                } else {
                                    actions::open_user((author.clone(), title.clone()), window, cx);
                                }
                            })
                        })
                        .child(label),
                )
                .when(own, |el| el.child(icon("lock", 16., muted))),
        )
        .when_some(tags, |el, tags| {
            el.child(
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(tags),
            )
        })
        .into_any_element()
}

/// `FeedDetailCell`.
pub fn detail_cell(
    id: SharedString,
    row: &FeedRowOutput,
    session: &Entity<Session>,
    commands: &LogFilterCommands,
    cx: &App,
) -> AnyElement {
    match row.r#type.as_deref().unwrap_or("") {
        "GPS" | "Online" | "Offline" => location_link(
            id,
            &shown_location(row),
            &s(&row.world_name),
            &s(&row.group_name),
            session,
            Some(commands),
            cx,
        ),
        "Status" => {
            let p = theme(cx).palette();
            if s(&row.status_description) == s(&row.previous_status_description) {
                let (prev, next) = (s(&row.previous_status), s(&row.status));
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(
                        format!("{id}-prev").into(),
                        &prev,
                        Some(status_label(&prev, cx)),
                        cx,
                    ))
                    .child(icon("arrow-right", 16., p.get("muted-foreground")))
                    .child(status_badge(
                        format!("{id}-next").into(),
                        &next,
                        Some(status_label(&next, cx)),
                        cx,
                    ))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(
                        format!("{id}-dot").into(),
                        &s(&row.status),
                        None,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(s(&row.status_description)),
                    )
                    .into_any_element()
            }
        }
        "Avatar" => avatar_line(
            id,
            session,
            &s(&row.current_avatar_image_url),
            &s(&row.avatar_name),
            &row.current_avatar_tags,
            &s(&row.owner_id),
            &s(&row.user_id),
            false,
            cx,
        ),
        "Bio" => div()
            .truncate()
            .child(s(&row.bio).replace('\n', " "))
            .into_any_element(),
        _ => div().into_any_element(),
    }
}

/// `ExpandedRowShell`: `ml-2.5 border-l-2 py-3 pl-7 text-sm`.
fn shell(content: impl IntoElement, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    div()
        .ml(px(10.))
        .border_l_2()
        .border_color(p.get("border"))
        .py(px(12.))
        .pl(px(28.))
        .text_size(px(text::SM))
        .child(content)
        .into_any_element()
}

/// `LocationColumn`: a caption, the world's thumbnail (`h-42 w-56`) and
/// its location link, the full location in a tooltip.
fn location_column(
    id: SharedString,
    caption: String,
    location: &str,
    world_name: &str,
    group_name: &str,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let place = Place::parse(location);
    let names = session.read(cx).names.clone();
    let thumb = names.world_thumbnail(&place.world_id, session, cx);
    let text_name = if !world_name.is_empty() && world_name != place.world_id {
        world_name.to_string()
    } else {
        names
            .world(&place.world_id, session, cx)
            .unwrap_or_else(|| place.world_id.clone())
    };
    let group = names
        .group(&place.group_id, session, cx)
        .or_else(|| (!group_name.is_empty()).then(|| group_name.to_string()))
        .unwrap_or_default();
    let full = if text_name.is_empty() {
        String::new()
    } else {
        let mut full = text_name;
        if !place.instance_name.is_empty() {
            full.push_str(&format!(" · #{}", place.instance_name));
        }
        if !group.is_empty() {
            full.push_str(&format!(" ({group})"));
        }
        full
    };
    let image = div()
        .w(px(224.))
        .h(px(168.))
        .flex_none()
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted"))
        .overflow_hidden()
        .when_some(thumb, |el, url| {
            el.child(RemoteImage::new(SharedString::from(url)).rounded(8.))
        });
    let body = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_w(px(0.))
        .child(image)
        .child(location_link(
            format!("{id}-link").into(),
            location,
            world_name,
            group_name,
            session,
            None,
            cx,
        ));
    let body = if full.is_empty() {
        body.into_any_element()
    } else {
        Tooltip::new(format!("{id}-tip"), body, full).into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w(px(224.))
        .min_w(px(0.))
        .child(
            div()
                .truncate()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(caption),
        )
        .child(body)
        .into_any_element()
}

/// `AvatarColumn`: label, the image (`h-30 w-40`, opening the preview)
/// and the avatar line.
#[allow(clippy::too_many_arguments)]
fn avatar_column(
    id: SharedString,
    label: String,
    thumb: String,
    full: String,
    name: &str,
    tags: &Option<Vec<String>>,
    owner: &str,
    user: &str,
    session: &Entity<Session>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    let line_id: SharedString = format!("{id}-author").into();
    let line_url = full.clone();
    let title = if name.is_empty() {
        label.clone()
    } else {
        name.to_string()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w(px(160.))
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(label),
        )
        .child(
            div()
                .id(id)
                .w(px(160.))
                .h(px(120.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("muted"))
                .overflow_hidden()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    actions::image_preview((full.clone(), title.clone()), window, cx)
                })
                .child(RemoteImage::new(SharedString::from(thumb)).rounded(8.)),
        )
        .child(avatar_line(
            line_id, session, &line_url, name, tags, owner, user, true, cx,
        ))
        .into_any_element()
}

/// Text with the diff's ranges highlighted: removed on `destructive/10`
/// struck through, added on `primary/10`.
fn diff_text(old: &str, new: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let (shown, marks) = word_diff(old, new);
    let highlights: Vec<_> = marks
        .into_iter()
        .map(|(range, mark)| {
            let style = match mark {
                Mark::Added => HighlightStyle {
                    color: Some(p.get("primary")),
                    background_color: Some(p.alpha("primary", 10.)),
                    ..Default::default()
                },
                Mark::Removed => HighlightStyle {
                    color: Some(p.get("destructive")),
                    background_color: Some(p.alpha("destructive", 10.)),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(p.get("destructive")),
                    }),
                    ..Default::default()
                },
            };
            (range, style)
        })
        .collect();
    div()
        .max_w(px(640.))
        .line_height(px(24.))
        .child(StyledText::new(shown).with_highlights(highlights))
        .into_any_element()
}

/// `FeedExpandedRow`.
pub fn expanded_cell(
    id: SharedString,
    row: &FeedRowOutput,
    session: &Entity<Session>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let arrow = || icon("arrow-right", 16., muted).flex_none();
    match row.r#type.as_deref().unwrap_or("") {
        "GPS" => {
            let previous = t("view.feed.label.previous_location", cx).to_string();
            let caption = match row.time.filter(|t| *t > 0) {
                Some(ms) => {
                    let duration = time_to_text(ms as f64, false, &TimeUnitLabels::default(), " ");
                    format!(
                        "{previous} · {}",
                        t_with("view.feed.label.stayed", &[("duration", duration)], cx)
                    )
                }
                None => previous,
            };
            let before = location_column(
                format!("{id}-prev").into(),
                caption,
                &s(&row.previous_location),
                "",
                "",
                session,
                cx,
            );
            let after = location_column(
                format!("{id}-next").into(),
                t("view.feed.label.current_location", cx).to_string(),
                &shown_location(row),
                &s(&row.world_name),
                &s(&row.group_name),
                session,
                cx,
            );
            shell(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(before)
                    .child(arrow())
                    .child(after),
                cx,
            )
        }
        "Status" => {
            let side = |status: String, text: String, mark: Mark, key: &str, cx: &App| {
                let (fg, bg) = match mark {
                    Mark::Removed => (p.get("destructive"), p.alpha("destructive", 10.)),
                    Mark::Added => (p.get("primary"), p.alpha("primary", 10.)),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w(px(0.))
                    .child(status_badge(
                        format!("{id}-{key}").into(),
                        &status,
                        None,
                        cx,
                    ))
                    .child(
                        div()
                            .px(px(2.))
                            .rounded(px(4.))
                            .bg(bg)
                            .text_color(fg)
                            .when(mark == Mark::Removed, |el| el.line_through())
                            .child(text),
                    )
            };
            shell(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .max_w(px(672.))
                    .child(side(
                        s(&row.previous_status),
                        s(&row.previous_status_description),
                        Mark::Removed,
                        "prev",
                        cx,
                    ))
                    .child(arrow())
                    .child(side(
                        s(&row.status),
                        s(&row.status_description),
                        Mark::Added,
                        "next",
                        cx,
                    )),
                cx,
            )
        }
        "Avatar" => {
            let pick = |a: &Option<String>, b: &Option<String>| {
                let a = s(a);
                if a.is_empty() {
                    s(b)
                } else {
                    a
                }
            };
            let prev = pick(
                &row.previous_current_avatar_thumbnail_image_url,
                &row.previous_current_avatar_image_url,
            );
            let next = pick(
                &row.current_avatar_thumbnail_image_url,
                &row.current_avatar_image_url,
            );
            let prev_label = t("view.feed.label.previous_avatar", cx).to_string();
            let next_label = t("dialog.avatar.actions.current_avatar", cx).to_string();
            let user = s(&row.user_id);
            let before = (!prev.is_empty()).then(|| {
                let full = pick(&row.previous_current_avatar_image_url, &Some(prev.clone()));
                avatar_column(
                    format!("{id}-prev").into(),
                    prev_label,
                    prev.clone(),
                    full,
                    &s(&row.previous_avatar_name),
                    &row.previous_current_avatar_tags,
                    &s(&row.previous_owner_id),
                    &user,
                    session,
                    cx,
                )
            });
            let after = (!next.is_empty()).then(|| {
                let full = pick(&row.current_avatar_image_url, &Some(next.clone()));
                avatar_column(
                    format!("{id}-next").into(),
                    next_label,
                    next.clone(),
                    full,
                    &s(&row.avatar_name),
                    &row.current_avatar_tags,
                    &s(&row.owner_id),
                    &user,
                    session,
                    cx,
                )
            });
            shell(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .children(before)
                    .child(arrow())
                    .children(after),
                cx,
            )
        }
        "Bio" => {
            use vrcx_0_core::entity_profile::replace_bio_symbols;
            let old = replace_bio_symbols(&s(&row.previous_bio));
            let new = replace_bio_symbols(&s(&row.bio));
            shell(diff_text(&old, &new, cx), cx)
        }
        _ => div().into_any_element(),
    }
}

/// `FeedListTime` / the table's `DateCell`: the time (or short date when
/// searching), the long date in a tooltip on the right.
pub fn time_cell(
    id: SharedString,
    row: &FeedRowOutput,
    format: vrcx_0_native_kit::dates::DateFilter,
) -> AnyElement {
    crate::entity::text::TimestampText::new(id, s(&row.created_at))
        .format(format)
        .tooltip_side(Side::Right)
        .into_any_element()
}
