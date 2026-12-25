//! `FriendLocationCard` and `FriendsLocationCardItem`: one friend as a card
//! (or the dense one-line item) with the location, the status description,
//! the instance timer, the hover menu and the right-click menu.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, ElementId, Entity, FocusHandle, FontWeight, Hsla,
    SharedString, Window,
};
use vrcx_0_native_kit::components::{
    tab_stop_with, Activate, Button, ButtonSize, ButtonVariant, Expandable, Ring,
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
    summarize_location, world_dialog_target, CardLayout, ContentMode, DensityConfig, Tr,
};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::friend_actions;
use crate::entity::location::Location;
use crate::entity::user::{image_url, status_dot, UserStatusAvatar};
use crate::entity::UserHoverCard;
use crate::names::Names;
use crate::roster::{Friend, Kind, LocationTime, Place, Section};
use crate::session::Session;

/// The cards' [`CardModel`]s by friend, for one build of the page's rows.
pub type CardModels = Rc<RefCell<HashMap<String, Rc<CardModel>>>>;

/// The friends whose just-came-online highlight already has a redraw coming.
pub type Wakes = Rc<RefCell<HashSet<String>>>;

/// What every card of a page shares.
pub struct CardCtx {
    pub session: Entity<Session>,
    pub density: DensityConfig,
    pub texts: Rc<Texts>,
    pub models: CardModels,
    pub wakes: Wakes,
    pub names: Names,
    pub endpoint: String,
    pub current_user_id: String,
    /// `canSendInvite`.
    pub can_send_invite: bool,
    /// `isBoopingEnabled`.
    pub can_boop: bool,
    /// `showFriendsLocationsPeopleAvatarFrame`.
    pub show_frame: bool,
    /// `showFriendsLocationsPeopleNameplate`.
    pub show_nameplate: bool,
    /// `common.time_units_short.*`.
    pub short_units: TimeUnitLabels,
    pub colors: CardColors,
}

/// The palette entries a card is painted with, read once per frame.
pub struct CardColors {
    surface: Hsla,
    surface_hover: Hsla,
    border: Hsla,
    foreground: Hsla,
    muted: Hsla,
}

impl CardColors {
    pub fn load(cx: &App) -> Self {
        let p = theme(cx).palette();
        Self {
            surface: p.get("object-surface"),
            surface_hover: p.get("object-surface-hover"),
            border: p.get("border"),
            foreground: p.get("foreground"),
            muted: p.get("muted-foreground"),
        }
    }
}

/// `common.time_units_short.*`.
pub fn short_units(cx: &App) -> TimeUnitLabels {
    TimeUnitLabels {
        y: t("common.time_units_short.y", cx).to_string(),
        d: t("common.time_units_short.d", cx).to_string(),
        h: t("common.time_units_short.h", cx).to_string(),
        m: t("common.time_units_short.m", cx).to_string(),
        s: t("common.time_units_short.s", cx).to_string(),
    }
}

/// Redraws once `user_id` no longer counts as just come online (`left` from
/// now). One timer per friend, however many frames are drawn meanwhile.
pub(super) fn redraw_when_over(
    wakes: &Wakes,
    user_id: &str,
    left: Duration,
    session: &Entity<Session>,
    cx: &App,
) {
    if !wakes.borrow_mut().insert(user_id.to_string()) {
        return;
    }
    let (wakes, user_id, session) = (wakes.clone(), user_id.to_string(), session.downgrade());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(left).await;
        wakes.borrow_mut().remove(&user_id);
        let _ = session.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

/// Where the card says its friend is (`FriendsLocationCardItem` and the
/// first lines of `FriendLocationCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardLocation {
    /// `location.label`; empty for a world, whose name the card looks up.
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
pub fn card_location(friend: &Friend, time: Option<&LocationTime>, tr: Option<Tr>) -> CardLocation {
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
        label: summary.label,
        raw: target.raw_location,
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

/// What a card shows and offers that only its friend decides. Parsing the
/// locations is most of a card's cost, so the page keeps these between frames
/// ([`CardModels`]); its rows' next build drops them all.
pub struct CardModel {
    /// Where the game log or the realtime events had the friend.
    time: Option<LocationTime>,
    /// The signed-in user.
    me: SharedString,
    friend_id: SharedString,
    display_name: SharedString,
    status_description: SharedString,
    location: CardLocation,
    /// The instance is a real one the signed-in user may invite themselves to.
    usable: bool,
    /// The location the launch actions use, trimmed, and its short name.
    launch_location: String,
    short_name: String,
    /// The world dialog's target; empty without a world.
    world_target: String,
}

impl CardModel {
    fn new(
        friend: &Friend,
        time: Option<&LocationTime>,
        me: &SharedString,
        is_friend: impl Fn(&str) -> bool,
        tr: Option<Tr>,
    ) -> Self {
        let location = card_location(friend, time, tr);
        let instance = if location.local.is_empty() {
            friend.presence.live_instance_tag(false)
        } else {
            location.local.clone()
        };
        let launch_location = location.raw.trim().to_string();
        Self {
            time: time.cloned(),
            me: me.clone(),
            friend_id: friend.id.clone().into(),
            display_name: friend.display_name.clone().into(),
            status_description: friend.status_description.clone().into(),
            usable: friend_actions::can_invite_self(&instance, me, is_friend, &[]),
            short_name: Place::parse(&launch_location).short_name,
            world_target: if location.world_id.is_empty() {
                String::new()
            } else {
                world_dialog_target(&location.raw, &location.world_id)
            },
            launch_location,
            location,
        }
    }

    /// The model kept for `friend`, or a new one.
    fn of(ctx: &CardCtx, friend: &Friend, cx: &App) -> Rc<Self> {
        let s = ctx.session.read(cx);
        let time = s.roster.location_times.get(&friend.id);
        let kept = ctx.models.borrow().get(&friend.id).cloned();
        if let Some(kept) = kept.filter(|m| m.time.as_ref() == time && m.me == s.user_id) {
            return kept;
        }
        let tr = |key: &str, params: &[(&str, String)]| ctx.texts.get(key, params);
        let model = Rc::new(Self::new(
            friend,
            time,
            &s.user_id,
            |id| s.roster.friends.contains_key(id),
            Some(&tr),
        ));
        ctx.models
            .borrow_mut()
            .insert(friend.id.clone(), model.clone());
        model
    }

    /// `location.label`, or the world's name once it is known.
    fn label(&self, names: &Names) -> String {
        if self.location.label.is_empty() && !self.location.world_id.is_empty() {
            names
                .known_world(&self.location.world_id)
                .unwrap_or_default()
        } else {
            self.location.label.clone()
        }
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
struct CardActions {
    session: Entity<Session>,
    names: Names,
    model: Rc<CardModel>,
    user_id: String,
    name: String,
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
        if self.model.world_target.is_empty() {
            return;
        }
        actions::open_world(
            WorldTarget {
                target: self.model.world_target.clone(),
                title: self.model.label(&self.names).trim().to_string(),
                ..WorldTarget::default()
            },
            window,
            cx,
        );
    }
}

/// The "more" button, telling its card whether its menu is open.
struct MoreTrigger {
    button: Tipped<Button>,
    open: Rc<Cell<bool>>,
}

impl IntoElement for MoreTrigger {
    type Element = <Tipped<Button> as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.button.into_element()
    }
}

impl Expandable for MoreTrigger {
    fn expanded(mut self, expanded: bool) -> Self {
        self.open.set(expanded);
        self.button = self.button.expanded(expanded);
        self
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
fn menu_entries(a: &Rc<CardActions>, context: bool, cx: &App) -> Vec<MenuEntry> {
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
            a.model.world_target.is_empty(),
            move |window, cx| a2.open_world(window, cx),
        ));
    }
    entries.push(MenuEntry::Separator);
    {
        let (location, short, session) = (
            a.model.launch_location.clone(),
            a.model.short_name.clone(),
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
            let (location, short) = (a.model.launch_location.clone(), a.model.short_name.clone());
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
            a.model.launch_location.clone(),
            a.model.short_name.clone(),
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
    let dot = status_dot(&friend.presence, &friend.status, theme(cx).palette());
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
        UserStatusAvatar::sized(image_url(&friend.icon_url, 64, endpoint), avatar_size).dot(dot);
    if let Some(frame) = frame {
        avatar = avatar.frame(frame);
    }
    (avatar, nameplate)
}

/// A card's own state while it is drawn.
struct CardState {
    hovered: bool,
    /// The pointer has been over it since it scrolled into view.
    pointed: bool,
    focus: FocusHandle,
    /// Its "more" menu was open when last drawn.
    menu_open: Rc<Cell<bool>>,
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
    let density = ctx.density;
    let dense = density.layout == CardLayout::Item;
    // Names the card within the list; the ids inside it only need to differ
    // from each other.
    let id = SharedString::from(format!("{row_key}:{}", friend.id));

    let model = CardModel::of(ctx, friend, cx);
    let location = &model.location;
    let recently = ctx.session.read(cx).recently_online(&friend.id);
    let is_current = friend.id.trim() == ctx.current_user_id.trim();
    let target_world = !location.world_id.is_empty();

    // Capabilities (`FriendsLocationCardItem`).
    let actions = Rc::new(CardActions {
        session: ctx.session.clone(),
        names: ctx.names.clone(),
        model: model.clone(),
        user_id: friend.id.trim().to_string(),
        name: if friend.display_name.is_empty() {
            friend.username.clone()
        } else {
            friend.display_name.clone()
        },
        use_location: !is_current && model.usable,
        send_invite: !is_current && ctx.can_send_invite,
        request_invite: !is_current,
        boop: !is_current && ctx.can_boop,
    });

    // Decorations play while hovered, just online or traveling.
    let state = window.use_keyed_state((ElementId::from(id.clone()), "card"), cx, |_, cx| {
        CardState {
            hovered: false,
            pointed: false,
            focus: cx.focus_handle(),
            menu_open: Rc::default(),
        }
    });
    let (hover_now, pointed, focus, menu_open) = {
        let s = state.read(cx);
        (s.hovered, s.pointed, s.focus.clone(), s.menu_open.clone())
    };
    if let Some(left) = recently {
        redraw_when_over(&ctx.wakes, &friend.id, left, &ctx.session, cx);
    }
    let active = hover_now || recently.is_some() || location.is_traveling;
    let colors = &ctx.colors;
    let (muted, foreground) = (colors.muted, colors.foreground);
    let (avatar, nameplate) = decorated_avatar(
        friend,
        AvatarSpec {
            id: &id,
            show_frame: ctx.show_frame,
            show_nameplate: ctx.show_nameplate,
            active,
            avatar_size: density.avatar_size,
            nameplate_radius: 8.,
            backdrop: if hover_now {
                colors.surface_hover
            } else {
                colors.surface
            },
            session: &ctx.session,
            endpoint: &ctx.endpoint,
        },
        window,
        cx,
    );
    let avatar_node = UserHoverCard::new("avatar-hover", model.friend_id.clone(), avatar);

    // Texts.
    let pending_offline = friend.presence.kind == Kind::PendingOffline;
    let status_node: Option<AnyElement> = (mode != ContentMode::Identity
        && density.show_status_description)
        .then(|| {
            if pending_offline {
                t("side_panel.pending_offline", cx)
            } else {
                model.status_description.clone()
            }
        })
        .filter(|text| !text.is_empty())
        .map(|text| {
            div()
                .min_w(px(0.))
                .w_full()
                .text_size(px(text::XS))
                .line_height(px(20.))
                .text_color(muted)
                .line_clamp(density.status_line_clamp.max(1))
                .child(text)
                .into_any_element()
        });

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
                    "title-hover",
                    model.friend_id.clone(),
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(density.title_font_size))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(foreground)
                        .child(model.display_name.clone()),
                )),
        )
        .children(location.epoch.map(|epoch| {
            div()
                .flex_none()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(muted)
                .child(timer_text(
                    epoch,
                    crate::session::now_ms(),
                    dense,
                    &ctx.short_units,
                ))
        }));

    let location_node: Option<AnyElement> = (mode == ContentMode::Full && display_instance_info)
        .then(|| model.label(&ctx.names))
        .filter(|label| {
            let offline_label = label.trim().eq_ignore_ascii_case("offline");
            !location.value.is_empty() || (!label.is_empty() && !offline_label)
        })
        .map(|label| {
            let inner: AnyElement = if location.value.is_empty() {
                div().child(label).into_any_element()
            } else {
                let mut node = Location::new("location", location.value.clone(), &ctx.session)
                    .hint(label)
                    .group_hint(location.group_hint.clone())
                    .link(target_world);
                if let Some(to) = location.traveling_to.clone() {
                    node = node.traveling(to);
                }
                // `stopPropagation`: a click on the location is not the card's.
                div()
                    .id("location-stop")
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

    // The hover "more" menu. Its button is transparent until the card is
    // hovered, so it is built only where someone can use it: once the pointer
    // has been there (its tooltip outlasts the hover), with the keyboard (Tab
    // reaches it; the first key press redraws before it is handled) or touch,
    // and while the menu is open.
    let card_actions = (pointed
        || menu_open.get()
        || window.last_input_was_keyboard()
        || window.last_input_was_touch()
        || focus.contains_focused(window, cx))
    .then(|| {
        let more_button = Button::new("more", "")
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
        let dropdown = DropdownMenu::deferred(
            "more-menu",
            MoreTrigger {
                button: Tipped::new("more-tip", more_button, t("accessibility.more", cx))
                    .side(Side::Top),
                open: menu_open,
            },
            {
                let actions = actions.clone();
                move |_, cx| menu_entries(&actions, false, cx)
            },
        )
        .align(Align::End)
        .width(224.);
        div()
            .id("actions")
            .absolute()
            .top(px(density.card_padding))
            .right(px(density.card_padding))
            .flex()
            .items_center()
            .gap(px(2.))
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(dropdown)
    });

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
        .id("card")
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .cursor_pointer()
        .hover({
            let hover = colors.surface_hover;
            move |s| s.bg(hover)
        })
        .when(pending_offline, |el| el.opacity(0.6))
        .on_hover(move |over, _, cx| {
            state.update(cx, |s, cx| {
                if s.hovered != *over {
                    s.hovered = *over;
                    s.pointed = true;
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
        .children(card_actions);

    // Focusable: Enter opens the profile (`onKeyDown`).
    let open: Activate = {
        let actions = actions.clone();
        Rc::new(move |window, cx| actions.open_user(window, cx))
    };
    let ring = Ring::standard(theme(cx).palette());
    let card = tab_stop_with(card, focus, ring, radius_md(), Some(open), window);

    let card = if pending_offline {
        crate::sidepanel::pending_offline_blink("pending-blink", card, &ctx.session, cx)
    } else {
        card.into_any_element()
    };

    ContextMenu::deferred(id, card, move |_, cx| menu_entries(&actions, true, cx))
        // `w-max min-w-56`.
        .min_width(224.)
        .fill()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::friends_locations::model::tests::friend;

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
        let loc = card_location(&f, Some(&t), None);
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
        let loc = card_location(&f, None, None);
        assert_eq!(loc.value, "traveling");
        assert_eq!(loc.traveling_to.as_deref(), Some("wrld_9:3"));
        assert!(loc.is_traveling);
        assert_eq!(loc.raw, "wrld_9:3");
        assert_eq!(loc.epoch, None);
    }

    #[test]
    fn active_friends_have_no_location_value() {
        let f = friend("usr_a", "active", "");
        assert_eq!(card_location(&f, None, None).value, "");
    }

    #[test]
    fn the_timer_needs_a_live_entry() {
        let f = friend("usr_a", "active", "");
        let t = time("wrld_1:2", 5., "realtime");
        assert_eq!(card_location(&f, Some(&t), None).epoch, None);
        let online = friend("usr_a", "online", "wrld_1:2");
        assert_eq!(card_location(&online, Some(&t), None).epoch, Some(5.));
    }

    #[test]
    fn a_card_offers_what_the_instance_allows() {
        let me = SharedString::from("usr_me");
        let model = |tag: &str, time: Option<&LocationTime>, owner_is_friend: bool| {
            let f = friend("usr_a", "online", tag);
            CardModel::new(&f, time, &me, |_| owner_is_friend, None)
        };
        let public = model("wrld_1:2~region(eu)", None, false);
        assert!(public.usable);
        assert_eq!(public.world_target, "wrld_1:2~region(eu)");
        assert_eq!(public.launch_location, "wrld_1:2~region(eu)");
        assert_eq!(public.location.label, "");
        let friends_only = "wrld_1:2~friends(usr_owner)";
        assert!(!model(friends_only, None, false).usable);
        assert!(model(friends_only, None, true).usable);
        let private = model("private", None, true);
        assert!(!private.usable);
        assert_eq!(private.world_target, "");
        assert_eq!(private.location.label, "Private");
        // Seen in our instance: its location counts.
        let seen = time("wrld_3:4", 5., "gameLog");
        let private = model("private", Some(&seen), false);
        assert!(private.usable);
        assert_eq!(private.world_target, "wrld_3:4");
        assert_eq!(private.time, Some(seen));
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
