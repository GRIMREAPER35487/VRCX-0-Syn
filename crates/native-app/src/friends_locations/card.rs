//! `FriendLocationCard` and `FriendsLocationCardItem`: one friend as a card
//! (or the dense one-line item) with the location, the status description,
//! the instance timer, the hover menu and the right-click menu.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, ElementId, Entity, FontWeight, Hsla,
    SharedString, Window,
};
use vrcx_0_native_kit::components::{
    tab_stop_with, Activate, Button, ButtonSize, ButtonVariant, Ring,
};
use vrcx_0_native_kit::dates::{time_to_text, TimeUnitLabels};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{
    Align, ContextMenu, DropdownMenu, MenuEntry, MenuItem, Side, Tipped,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::derive::Texts;
use super::model::{
    friend_group_name, friend_location_target, location_target, resolve_location_summary,
    summarize_location, world_dialog_target, CardLayout, ContentMode, DensityConfig, KnownNames,
    Tr,
};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::friend_actions;
use crate::entity::location::Location;
use crate::entity::user::{image_url, status_dot, UserStatusAvatar};
use crate::entity::UserHoverCard;
use crate::roster::{Friend, Kind, LocationTime, Place, Section};
use crate::session::Session;

/// What every card of a page shares.
#[derive(Clone)]
pub struct CardCtx {
    pub session: Entity<Session>,
    pub density: DensityConfig,
    pub texts: Rc<Texts>,
    pub current_user_id: String,
    /// `canSendInvite`.
    pub can_send_invite: bool,
    /// `isBoopingEnabled`.
    pub can_boop: bool,
    /// `friendsById`'s ids, for the self-invite rule.
    pub friend_ids: Rc<HashSet<String>>,
    /// `showFriendsLocationsPeopleAvatarFrame`.
    pub show_frame: bool,
    /// `showFriendsLocationsPeopleNameplate`.
    pub show_nameplate: bool,
}

/// Where the card says its friend is (`FriendsLocationCardItem` and the
/// first lines of `FriendLocationCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardLocation {
    /// `location.label`.
    pub label: String,
    /// `target.rawLocation`.
    pub raw: String,
    pub world_id: String,
    /// The game-log location (`localGameLocation`).
    pub local: String,
    /// `locationValue`.
    pub value: String,
    /// `travelingValue`.
    pub traveling_to: Option<String>,
    pub is_traveling: bool,
    pub group_hint: String,
    /// `useFriendLocationTimeEpoch`.
    pub epoch: Option<f64>,
}

/// The card's location model.
pub fn card_location(
    friend: &Friend,
    time: Option<&LocationTime>,
    tr: Option<Tr>,
    names: KnownNames,
) -> CardLocation {
    let local = time
        .filter(|t| t.source == "gameLog")
        .map(|t| t.location.trim().to_string())
        .unwrap_or_default();
    let (summary, target) = if local.is_empty() {
        (
            resolve_location_summary(friend, tr),
            friend_location_target(friend, ""),
        )
    } else {
        (
            summarize_location(&local, None, tr),
            location_target(&local),
        )
    };
    let presence = &friend.presence;
    let value = if !local.is_empty() {
        local.clone()
    } else if presence.kind == Kind::Active {
        String::new()
    } else {
        presence.location_tag(false, false)
    };
    let traveling_to = if local.is_empty() {
        Some(presence.traveling_tag()).filter(|t| !t.is_empty())
    } else {
        None
    };
    let is_traveling = traveling_to.is_some() && value == "traveling";
    // `resolveFriendLocationTimeEpoch`.
    let epoch = time
        .filter(|t| {
            (t.source == "gameLog" || presence.section() == Section::Online)
                && t.location.trim() == t.location
                && t.since_ms.is_some_and(|s| s > 0.)
        })
        .and_then(|t| t.since_ms);
    CardLocation {
        label: if summary.label.is_empty() {
            (names.world)(&target.world_id).unwrap_or_default()
        } else {
            summary.label
        },
        raw: target.raw_location.clone(),
        world_id: target.world_id,
        group_hint: if local.is_empty() {
            friend_group_name(Some(friend))
        } else {
            String::new()
        },
        local,
        value,
        traveling_to,
        is_traveling,
        epoch,
    }
}

/// `FriendInstanceTimer`'s text: stepped by 30s under a minute, then by
/// the minute; the short form uses the short unit labels, no separator.
pub fn timer_text(epoch: f64, now: f64, short: bool, short_labels: &TimeUnitLabels) -> String {
    let elapsed = (now - epoch).max(0.);
    let sub_minute = elapsed < 60_000.;
    let step = if sub_minute { 30_000. } else { 60_000. };
    let displayed = (elapsed / step).floor() * step;
    if short {
        time_to_text(displayed, sub_minute, short_labels, "")
    } else {
        time_to_text(displayed, sub_minute, &TimeUnitLabels::default(), " ")
    }
}

/// What a card's menus do.
#[derive(Clone)]
struct CardActions {
    session: Entity<Session>,
    user_id: String,
    name: String,
    raw_location: String,
    short_name: String,
    /// The world dialog's target and title, when there is a world.
    world: Option<(String, String)>,
    use_location: bool,
    send_invite: bool,
    request_invite: bool,
    boop: bool,
}

impl CardActions {
    fn open_user(&self, window: &mut Window, cx: &mut App) {
        actions::open_user((self.user_id.clone(), self.name.clone()), window, cx);
    }

    fn open_world(&self, window: &mut Window, cx: &mut App) {
        if let Some((target, title)) = self.world.clone() {
            actions::open_world(
                WorldTarget {
                    target,
                    title,
                    ..WorldTarget::default()
                },
                window,
                cx,
            );
        }
    }
}

fn item(
    label: impl Into<SharedString>,
    glyph: Option<&'static str>,
    disabled: bool,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> MenuEntry {
    let mut item = MenuItem::new(label).disabled(disabled).on_select(f);
    if let Some(glyph) = glyph {
        item = item.icon(glyph);
    }
    item.into()
}

/// The hover menu (`cardActions`) and the right-click menu share the user,
/// world, self-invite and invite rows; the right-click one adds the launch
/// modes.
fn menu_entries(a: &CardActions, context: bool, cx: &App) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    {
        let a = a.clone();
        entries.push(item(
            t("table.playerList.user", cx),
            Some("user"),
            false,
            move |window, cx| a.open_user(window, cx),
        ));
    }
    {
        let a2 = a.clone();
        entries.push(item(
            t("view.friend_list.label.world", cx),
            Some("globe"),
            a.world.is_none(),
            move |window, cx| a2.open_world(window, cx),
        ));
    }
    entries.push(MenuEntry::Separator);
    {
        let (location, short, session) = (
            a.raw_location.clone(),
            a.short_name.clone(),
            a.session.clone(),
        );
        entries.push(item(
            t(
                if context {
                    "dialog.instance.action.open_in_game"
                } else {
                    "dialog.launch.open_ingame"
                },
                cx,
            ),
            Some(if context {
                "gamepad-2"
            } else {
                "external-link"
            }),
            !a.use_location,
            move |_, cx| actions::open_in_game(&location, &short, &session, cx),
        ));
    }
    if context {
        for (desktop, key, glyph) in [
            (false, "dialog.launch.tile.vr", "rectangle-goggles"),
            (true, "dialog.launch.tile.desktop", "monitor"),
        ] {
            let (location, short) = (a.raw_location.clone(), a.short_name.clone());
            entries.push(item(
                t(key, cx),
                Some(glyph),
                !a.use_location,
                move |window, cx| {
                    actions::launch((location.clone(), short.clone(), desktop), window, cx)
                },
            ));
        }
        entries.push(MenuEntry::Separator);
    }
    {
        let (location, short, session) = (
            a.raw_location.clone(),
            a.short_name.clone(),
            a.session.clone(),
        );
        entries.push(item(
            t("dialog.launch.self_invite", cx),
            Some("external-link"),
            !a.use_location,
            move |_, cx| actions::self_invite(&location, &short, &session, cx),
        ));
    }
    entries.push(MenuEntry::Separator);
    {
        let (id, name, session) = (a.user_id.clone(), a.name.clone(), a.session.clone());
        entries.push(item(
            t("dialog.user.actions.invite", cx),
            None,
            !a.send_invite,
            move |window, cx| friend_actions::send_invite(&id, &name, &session, window, cx),
        ));
    }
    {
        let (id, name, session) = (a.user_id.clone(), a.name.clone(), a.session.clone());
        entries.push(item(
            t("dialog.user.actions.request_invite", cx),
            None,
            !a.request_invite,
            move |window, cx| friend_actions::request_invite(&id, &name, &session, window, cx),
        ));
    }
    {
        let (id, name) = (a.user_id.clone(), a.name.clone());
        entries.push(item(
            t("dialog.user.actions.send_boop", cx),
            None,
            !a.boop,
            move |window, cx| friend_actions::boop(&id, &name, window, cx),
        ));
    }
    entries
}

/// What [`decorated_avatar`] needs besides the friend: the element id
/// prefix, the page's decoration toggles, whether the decorations play, the
/// avatar's size, the nameplate's corner radius and the colour under the row
/// (the nameplate's fade is painted in it, so it must follow the hover).
pub(super) struct AvatarSpec<'a> {
    pub id: &'a str,
    pub show_frame: bool,
    pub show_nameplate: bool,
    pub active: bool,
    pub avatar_size: f32,
    pub nameplate_radius: f32,
    pub backdrop: Hsla,
    pub session: &'a Entity<Session>,
    pub endpoint: &'a str,
}

/// A friend's status avatar with its profile icon frame, and the nameplate
/// to lay behind the row (`FriendsLocationCardItem` and `FriendChip`).
pub(super) fn decorated_avatar(
    friend: &Friend,
    spec: AvatarSpec,
    window: &mut Window,
    cx: &mut App,
) -> (UserStatusAvatar, Option<AnyElement>) {
    let p = theme(cx).palette().clone();
    let AvatarSpec {
        id,
        show_frame,
        show_nameplate,
        active,
        avatar_size,
        nameplate_radius,
        backdrop,
        session,
        endpoint,
    } = spec;
    let frame_id = if show_frame {
        friend.icon_frame.trim()
    } else {
        ""
    };
    let nameplate_id = if show_nameplate {
        friend.nameplate.trim()
    } else {
        ""
    };
    let frame = (!frame_id.is_empty())
        .then(|| {
            profile_avatar_frame(
                SharedString::from(format!("{id}-frame")),
                frame_id,
                active,
                avatar_size,
                session,
                window,
                cx,
            )
        })
        .flatten();
    let nameplate = (!nameplate_id.is_empty())
        .then(|| {
            profile_nameplate(
                SharedString::from(format!("{id}-nameplate")),
                nameplate_id,
                active,
                backdrop,
                nameplate_radius,
                session,
                window,
                cx,
            )
        })
        .flatten();
    let mut avatar =
        UserStatusAvatar::sized(image_url(&friend.icon_url, 64, endpoint), avatar_size)
            .dot(status_dot(&friend.presence, &friend.status, &p));
    if let Some(frame) = frame {
        avatar = avatar.frame(frame);
    }
    (avatar, nameplate)
}

/// `FriendsLocationCardItem` and `FriendLocationCard`.
pub fn friend_card(
    ctx: &CardCtx,
    friend: &Friend,
    mode: ContentMode,
    display_instance_info: bool,
    row_key: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let density = ctx.density;
    let dense = density.layout == CardLayout::Item;
    let id = SharedString::from(format!("{row_key}:{}", friend.id));

    // The location.
    let (time, endpoint, recently, names) = {
        let s = ctx.session.read(cx);
        (
            s.roster.location_times.get(&friend.id).cloned(),
            s.endpoint.clone(),
            s.recently_online(&friend.id),
            s.names.clone(),
        )
    };
    let tr_fn = |key: &str, params: &[(&str, String)]| ctx.texts.get(key, params);
    let location = card_location(
        friend,
        time.as_ref(),
        Some(&tr_fn),
        KnownNames {
            world: &|id| names.known_world(id),
            group: &|id| names.known_group(id),
        },
    );
    let is_current = friend.id.trim() == ctx.current_user_id.trim();

    // Capabilities (`FriendsLocationCardItem`).
    let live_tag = friend.presence.live_instance_tag(false);
    let usable = {
        let loc = if location.local.is_empty() {
            live_tag
        } else {
            location.local
        };
        let place = Place::parse(&loc);
        let s = ctx.session.read(cx);
        place.is_real_instance
            && !place.world_id.is_empty()
            && !place.instance_id.is_empty()
            && friend_actions::can_invite_self(&loc, &s.user_id, &ctx.friend_ids, &[])
    };
    let target_world = !location.world_id.is_empty();
    let name = if friend.display_name.is_empty() {
        friend.username.clone()
    } else {
        friend.display_name.clone()
    };
    let launch_location = location.raw.trim().to_string();
    let short_name = Place::parse(&launch_location).short_name;
    let actions = CardActions {
        session: ctx.session.clone(),
        user_id: friend.id.trim().to_string(),
        name,
        raw_location: launch_location,
        short_name,
        world: target_world.then(|| {
            (
                world_dialog_target(&location.raw, &location.world_id),
                location.label.trim().to_string(),
            )
        }),
        use_location: !is_current && usable,
        send_invite: !is_current && ctx.can_send_invite,
        request_invite: !is_current,
        boop: !is_current && ctx.can_boop,
    };

    // Decorations play while hovered, just online or traveling.
    let hovered = window.use_keyed_state(
        SharedString::from(format!("{id}-hover-state")),
        cx,
        |_, _| false,
    );
    let hover_now = *hovered.read(cx);
    if let Some(left) = recently {
        let session = ctx.session.downgrade();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(left).await;
            let _ = session.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
    let active = hover_now || recently.is_some() || location.is_traveling;
    let (avatar, nameplate) = decorated_avatar(
        friend,
        AvatarSpec {
            id: &id,
            show_frame: ctx.show_frame,
            show_nameplate: ctx.show_nameplate,
            active,
            avatar_size: density.avatar_size,
            nameplate_radius: 8.,
            backdrop: p.get(if hover_now {
                "object-surface-hover"
            } else {
                "object-surface"
            }),
            session: &ctx.session,
            endpoint: &endpoint,
        },
        window,
        cx,
    );
    let avatar_node = UserHoverCard::new(
        SharedString::from(format!("{id}-avatar-hover")),
        friend.id.clone(),
        avatar,
    );

    // Texts.
    let pending_offline = friend.presence.kind == Kind::PendingOffline;
    let status_text = if pending_offline {
        t("side_panel.pending_offline", cx).to_string()
    } else {
        friend.status_description.clone()
    };
    let show_status =
        mode != ContentMode::Identity && density.show_status_description && !status_text.is_empty();
    let offline_label = location.label.trim().eq_ignore_ascii_case("offline");
    let show_location_info = mode == ContentMode::Full
        && display_instance_info
        && (!location.value.is_empty() || (!location.label.is_empty() && !offline_label));
    let (muted, foreground) = (p.get("muted-foreground"), p.get("foreground"));

    let title = div()
        .flex()
        .min_w(px(0.))
        .when(dense, |el| el.items_center().gap(px(8.)))
        .when(!dense, |el| el.flex_col().items_start())
        // The hover card's wrapper does not shrink: a box that may holds it.
        .child(
            div()
                .min_w(px(0.))
                .max_w_full()
                .overflow_hidden()
                .child(UserHoverCard::new(
                    SharedString::from(format!("{id}-title-hover")),
                    friend.id.clone(),
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(density.title_font_size))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(foreground)
                        .child(friend.display_name.clone()),
                )),
        )
        .children(location.epoch.map(|epoch| {
            let labels = TimeUnitLabels {
                y: t("common.time_units_short.y", cx).to_string(),
                d: t("common.time_units_short.d", cx).to_string(),
                h: t("common.time_units_short.h", cx).to_string(),
                m: t("common.time_units_short.m", cx).to_string(),
                s: t("common.time_units_short.s", cx).to_string(),
            };
            div()
                .flex_none()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(muted)
                .child(timer_text(epoch, crate::session::now_ms(), dense, &labels))
        }));

    let location_node: Option<AnyElement> = show_location_info.then(|| {
        let inner: AnyElement = if location.value.is_empty() {
            div().child(location.label.clone()).into_any_element()
        } else {
            let mut node = Location::new(
                SharedString::from(format!("{id}-location")),
                location.value.clone(),
                &ctx.session,
            )
            .hint(location.label.clone())
            .group_hint(location.group_hint.clone())
            .link(target_world);
            if let Some(to) = location.traveling_to.clone() {
                node = node.traveling(to);
            }
            // `stopPropagation`: a click on the location is not the card's.
            div()
                .id(SharedString::from(format!("{id}-location-stop")))
                .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
                .child(node)
                .into_any_element()
        };
        div()
            .min_w(px(0.))
            .w_full()
            .overflow_hidden()
            .text_size(px(text::XS))
            .line_height(px(16.))
            .text_color(if dense { muted } else { foreground })
            .line_clamp(density.location_line_clamp.max(1))
            .child(inner)
            .into_any_element()
    });
    let status_node: Option<AnyElement> = show_status.then(|| {
        div()
            .min_w(px(0.))
            .w_full()
            .text_size(px(text::XS))
            .line_height(px(20.))
            .text_color(muted)
            .line_clamp(density.status_line_clamp.max(1))
            .child(status_text.clone())
            .into_any_element()
    });

    // The hover "more" menu: a transparent button until the card is
    // hovered, so the open menu survives the pointer leaving.
    let more_button = Button::new(SharedString::from(format!("{id}-more")), "")
        .variant(if hover_now {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Ghost
        })
        .size(ButtonSize::IconXsMd)
        .icon("ellipsis")
        .text_color(if hover_now {
            foreground
        } else {
            gpui::transparent_black()
        });
    let dropdown = DropdownMenu::new(
        SharedString::from(format!("{id}-more-menu")),
        Tipped::new(
            SharedString::from(format!("{id}-more-tip")),
            more_button,
            t("accessibility.more", cx),
        )
        .side(Side::Top),
    )
    .align(Align::End)
    .width(224.)
    .entries(menu_entries(&actions, false, cx));
    let card_actions = div()
        .id(SharedString::from(format!("{id}-actions")))
        .absolute()
        .top(px(density.card_padding))
        .right(px(density.card_padding))
        .flex()
        .items_center()
        .gap(px(2.))
        .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
        .child(dropdown);

    let padding = density.card_padding;
    let gap = density.card_gap;
    let body: AnyElement = if dense {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap + 2.))
            .size_full()
            .p(px(padding))
            .child(
                div()
                    .flex_none()
                    .w(px(density.avatar_size))
                    .child(avatar_node),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .when(hover_now, |el| el.pr(px(28.)))
                    .child(title)
                    .children(location_node)
                    .children(status_node),
            )
            .into_any_element()
    } else {
        let has_content = location_node.is_some() || status_node.is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .size_full()
            .py(px(padding))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .px(px(padding))
                    .child(div().flex_none().child(avatar_node))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(4.))
                            .when(hover_now, |el| el.pr(px(28.)))
                            .child(title),
                    ),
            )
            .when(has_content, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .gap(px(density.card_inner_gap))
                        .px(px(padding))
                        .overflow_hidden()
                        .children(location_node)
                        .children(status_node),
                )
            })
            .into_any_element()
    };

    let card = div()
        .id(ElementId::from(id.clone()))
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("object-surface"))
        .cursor_pointer()
        .hover({
            let hover = p.get("object-surface-hover");
            move |s| s.bg(hover)
        })
        .when(pending_offline, |el| el.opacity(0.6))
        .on_hover(move |over, _, cx| {
            hovered.update(cx, |h, cx| {
                if *h != *over {
                    *h = *over;
                    cx.notify();
                }
            })
        })
        .on_click({
            let actions = actions.clone();
            move |_: &ClickEvent, window, cx| actions.open_user(window, cx)
        })
        .children(nameplate)
        .child(body)
        .child(card_actions);

    // Focusable: Enter opens the profile (`onKeyDown`).
    let focus = window
        .use_keyed_state(SharedString::from(format!("{id}-focus")), cx, |_, cx| {
            cx.focus_handle()
        })
        .read(cx)
        .clone();
    let open: Activate = {
        let actions = actions.clone();
        Rc::new(move |window, cx| actions.open_user(window, cx))
    };
    let card = tab_stop_with(
        card,
        focus,
        Ring::standard(&p),
        radius_md(),
        Some(open),
        window,
    );

    let card = if pending_offline {
        crate::sidepanel::pending_offline_blink(
            SharedString::from(format!("{id}-pending-blink")),
            card,
            &ctx.session,
            cx,
        )
    } else {
        card.into_any_element()
    };

    let menu_actions = actions;
    ContextMenu::deferred(
        SharedString::from(format!("{id}-menu")),
        card,
        move |_, cx| menu_entries(&menu_actions, true, cx),
    )
    // `w-max min-w-56`.
    .min_width(224.)
    .fill()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::friends_locations::model::tests::{friend, NO_NAMES};

    fn time(location: &str, since: f64, source: &str) -> LocationTime {
        LocationTime {
            location: location.into(),
            since_ms: Some(since),
            source: source.into(),
        }
    }

    #[test]
    fn a_game_log_location_beats_the_presence() {
        let f = friend("usr_a", "online", "private");
        let t = time("wrld_1:2", 5., "gameLog");
        let loc = card_location(&f, Some(&t), None, NO_NAMES);
        assert_eq!(loc.local, "wrld_1:2");
        assert_eq!(loc.value, "wrld_1:2");
        assert_eq!(loc.world_id, "wrld_1");
        assert_eq!(loc.raw, "wrld_1:2");
        assert_eq!(loc.traveling_to, None);
        assert_eq!(loc.epoch, Some(5.));
    }

    #[test]
    fn a_traveling_friend_shows_the_destination() {
        let f = friend("usr_a", "traveling", "wrld_9:3");
        let loc = card_location(&f, None, None, NO_NAMES);
        assert_eq!(loc.value, "traveling");
        assert_eq!(loc.traveling_to.as_deref(), Some("wrld_9:3"));
        assert!(loc.is_traveling);
        assert_eq!(loc.raw, "wrld_9:3");
        assert_eq!(loc.epoch, None);
    }

    #[test]
    fn active_friends_have_no_location_value() {
        let f = friend("usr_a", "active", "");
        assert_eq!(card_location(&f, None, None, NO_NAMES).value, "");
    }

    #[test]
    fn the_timer_needs_a_live_entry() {
        let f = friend("usr_a", "active", "");
        let t = time("wrld_1:2", 5., "realtime");
        assert_eq!(card_location(&f, Some(&t), None, NO_NAMES).epoch, None);
        let online = friend("usr_a", "online", "wrld_1:2");
        assert_eq!(
            card_location(&online, Some(&t), None, NO_NAMES).epoch,
            Some(5.)
        );
    }

    #[test]
    fn timer_text_steps() {
        let short = TimeUnitLabels::default();
        assert_eq!(timer_text(0., 10_000., false, &short), "0s");
        assert_eq!(timer_text(0., 45_000., false, &short), "30s");
        assert_eq!(timer_text(0., 125_000., false, &short), "2m");
        assert_eq!(timer_text(0., 3_700_000., true, &short), "1h1m");
        assert_eq!(timer_text(100., 0., false, &short), "0s");
    }
}
