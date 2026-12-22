//! The notification center (`VrcNotificationCenterHost.tsx`,
//! `drawer/NotificationDrawerList.tsx`, `drawer/NotificationDrawerRow.tsx`,
//! `drawer/NotificationDrawerRowParts.tsx`): a right-hand inset sheet over
//! the shell with the past day's notifications grouped as Needs action,
//! Activity and System, with the same row actions as the Notification page.
//!
//! `setVrcNotificationCenterOpen` is [`set_open`] / [`toggle`]; opening runs
//! `refreshVrcNotificationsForCurrentUser`. The shell calls [`install`] once
//! with the session, [`drawer`] every frame (above the page, below
//! `dialogs::host::host` so the invite message and boop dialogs draw over
//! it) and [`toggle`] from the bell.
//!
//! The rows, loading and actions are a second [`NotificationsPage`] (the
//! WebView's store is shared; here each surface keeps its own copy and they
//! follow the same `notifications_revision`); this file only draws it as the
//! drawer.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Global, SharedString,
    Subscription, Task, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_filter, format_relative_time, parse_date, DateFilter, MinUnit, RelativeStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::{
    hint_tooltip, Align, DialogHandle, DropdownMenu, HoverCard, MenuItem, Side, Tooltip,
};
use vrcx_0_native_kit::panels::Sheet;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{text, theme};

use super::actions::{self, sender_name};
use super::center_model::{self, Entry, Groups};
use super::model::{self, field, Actor, Bucket, EmojiKind, Fold, Row, Template};
use super::rows::perform;
use super::{Load, NotificationsPage};
use crate::entity::actions::{self as entity_actions, WorldTarget};
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::session::{MarkAllRowState, Session};

/// `sm:max-w-[40rem]`.
const MAX_WIDTH: f32 = 640.;

// --------------------------------------------------------------- Global

struct CenterGlobal {
    session: Entity<Session>,
    open: bool,
    /// The sheet's open state while `open`: Escape, the backdrop and the
    /// header's close button close it, and the next frame mirrors that into
    /// `open`.
    handle: Option<DialogHandle>,
    /// Opened since the last frame: the drawer refreshes.
    refresh: bool,
    drawer: Option<Entity<Drawer>>,
}

impl Global for CenterGlobal {}

/// Registers the center and starts the session-long notification work (the
/// sign-in sync, the unseen count, the tray and taskbar dots) and the
/// desktop notification click handler. Call once with the session.
pub fn install(session: &Entity<Session>, cx: &mut App) {
    cx.set_global(CenterGlobal {
        session: session.clone(),
        open: false,
        handle: None,
        refresh: false,
        drawer: None,
    });
    super::tracker::start(session, cx);
    crate::entity::recent_action::start(session, cx);
    crate::platform::notification_activation::start(session, cx);
}

/// `isCenterOpen`.
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<CenterGlobal>().is_some_and(|g| g.open)
}

/// `setVrcNotificationCenterOpen(open)`: opening reads VRChat's notifications
/// again.
pub fn set_open(open: bool, cx: &mut App) {
    if let Some(g) = cx.try_global::<CenterGlobal>() {
        if g.open == open {
            return;
        }
        let g = cx.global_mut::<CenterGlobal>();
        g.open = open;
        g.handle = open.then(|| DialogHandle::new(true));
        g.refresh = open;
        cx.refresh_windows();
    }
}

/// `markAllVrcNotificationsSeen`'s first step for callers outside the
/// notification pages (the title bar bell, the nav's "mark all read"):
/// the group changes in the drawer's recent lists leave the drawer. Call it
/// before `mark_all_notifications_seen`.
pub fn hide_drawer_group_changes(cx: &mut App) {
    let page = cx
        .try_global::<CenterGlobal>()
        .and_then(|g| g.drawer.clone())
        .map(|drawer| drawer.read(cx).page.clone());
    if let Some(page) = page {
        page.update(cx, |page, cx| page.hide_recent_group_changes(cx));
    }
}

/// `recentLocalCount`: group changes still in the drawer, which "mark all
/// read" can clear (`selectCanMarkAllSeen` counts them).
pub fn drawer_recent_local_count(cx: &App) -> usize {
    let Some(page) = cx
        .try_global::<CenterGlobal>()
        .and_then(|g| g.drawer.as_ref())
        .map(|drawer| drawer.read(cx).page.clone())
    else {
        return 0;
    };
    let page = page.read(cx);
    let owner = page.session.read(cx).user_id.to_string();
    super::with_drawer_hidden(&owner, cx, |hidden| {
        center_model::recent_local_count(&page.source, hidden, vrcx_0_native_kit::dates::now_ms())
    })
}

/// The bell: `setVrcNotificationCenterOpen(!isVrcNotificationCenterOpen)`.
pub fn toggle(_window: &mut Window, cx: &mut App) {
    set_open(!is_open(cx), cx);
}

/// The drawer, while it is open. Call it every frame.
pub fn drawer(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let g = cx.try_global::<CenterGlobal>()?;
    if !g.open {
        return None;
    }
    let session = g.session.clone();
    let existing = g.drawer.clone();
    let handle = g.handle.clone().filter(DialogHandle::is_open);
    let Some(handle) = handle else {
        // Closed by Escape, the backdrop or the close button.
        let g = cx.global_mut::<CenterGlobal>();
        g.open = false;
        g.handle = None;
        return None;
    };
    let drawer = match existing {
        Some(drawer) => drawer,
        None => {
            let page = cx.new(|cx| NotificationsPage::new(session, window, cx));
            page.update(cx, |page, _| page.drawer = true);
            let drawer = cx.new(|cx| Drawer::new(page, cx));
            cx.global_mut::<CenterGlobal>().drawer = Some(drawer.clone());
            // A new page loads on its own, then syncs like a reopened one.
            cx.global_mut::<CenterGlobal>().refresh = true;
            drawer
        }
    };
    drawer.update(cx, |d, _| d.handle = handle);
    if std::mem::take(&mut cx.global_mut::<CenterGlobal>().refresh) {
        drawer.update(cx, |d, cx| d.refresh(cx));
    }
    Some(drawer.into_any_element())
}

// --------------------------------------------------------------- Drawer

struct Drawer {
    page: Entity<NotificationsPage>,
    handle: DialogHandle,
    /// A queue-ready countdown is on screen: redraw every second.
    ticking: bool,
    last_tick: Instant,
    _tick: Task<()>,
    _sub: Subscription,
}

impl Drawer {
    fn new(page: Entity<NotificationsPage>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&page, |_, _, cx| cx.notify());
        // `useExpiryCountdown` and `useMinuteNowMs`.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let alive = this.update(cx, |d, cx| {
                if d.ticking || d.last_tick.elapsed() >= Duration::from_secs(60) {
                    d.last_tick = Instant::now();
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        });
        Self {
            page,
            handle: DialogHandle::new(true),
            ticking: false,
            last_tick: Instant::now(),
            _tick: tick,
            _sub: sub,
        }
    }

    /// Opened again: `refreshVrcNotificationsForCurrentUser`.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.page.update(cx, |page, cx| page.refresh(cx));
    }
}

impl gpui::Render for Drawer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page.clone();
        let (header, list, ticking) = page.update(cx, |page, pcx| page.render_drawer(window, pcx));
        self.ticking = ticking;

        // `SheetContent variant="inset" showCloseButton={false}
        // sm:max-w-[40rem] p-0 gap-0` holding the `SheetHeader` and the list.
        Sheet::new(&self.handle, t("side_panel.notification_center.title", cx))
            .inset()
            .no_close_button()
            .max_width(MAX_WIDTH)
            .header(header)
            .content(div().flex().flex_col().flex_1().min_h(px(0.)).child(list))
    }
}

// ----------------------------------------------------------------- Rows

/// `usesAvatar`.
fn uses_avatar(row: &Row) -> bool {
    (is_friend_notification(row) || row.r#type == "message")
        && !model::has_group_prefix(&row.sender_user_id)
}

/// The translate callback the notification model takes.
fn translator(cx: &App) -> impl Fn(&str, &[(&str, String)]) -> String + '_ {
    move |key, params| {
        if params.is_empty() {
            t(key, cx).to_string()
        } else {
            t_with(key, params, cx).to_string()
        }
    }
}

/// The row's `createdAt`, else its legacy `created_at`.
fn created_of(row: &Row) -> &str {
    if row.created_at.is_empty() {
        row.created_at_legacy.as_str()
    } else {
        row.created_at.as_str()
    }
}

/// `getNotificationMessage`: the title, body and the details' texts.
fn raw_message(row: &Row, cx: &App) -> String {
    let tr = translator(cx);
    [
        row.title.clone(),
        model::body_text(row, &tr),
        field(&row.details, "inviteMessage"),
        field(&row.details, "requestMessage"),
        field(&row.details, "responseMessage"),
        field(&row.details, "worldName"),
    ]
    .into_iter()
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

/// `getNotificationTypeLabel`.
fn type_label_of(view: &model::View, row: &Row, cx: &App) -> String {
    let label = t(&view.type_label_key, cx).to_string();
    if label == view.type_label_key {
        if row.r#type.is_empty() {
            "unknown".to_string()
        } else {
            row.r#type.clone()
        }
    } else {
        label
    }
}

/// `NotificationLocationLine`: the invite's world, a queue notice's or a
/// closed instance's location.
fn location_of(row: &Row) -> Option<(String, String, String)> {
    let named = |key: &str| {
        let value = field(&row.details, key);
        if value.is_empty() {
            field(&row.data, key)
        } else {
            value
        }
    };
    if row.r#type == "invite" && !field(&row.details, "worldId").is_empty() {
        return Some((
            field(&row.details, "worldId"),
            field(&row.details, "worldName"),
            field(&row.details, "groupName"),
        ));
    }
    if matches!(row.r#type.as_str(), "group.queueReady" | "instance.closed")
        && !row.location.is_empty()
    {
        return Some((row.location.clone(), named("worldName"), named("groupName")));
    }
    None
}

/// `isGroupNotification`.
fn is_group_notification(row: &Row) -> bool {
    model::has_group_prefix(&row.sender_user_id)
        || row.r#type.starts_with("group.")
        || row.r#type == "groupChange"
}

/// `isFriendNotification`.
fn is_friend_notification(row: &Row) -> bool {
    matches!(
        row.r#type.as_str(),
        "invite"
            | "requestInvite"
            | "inviteResponse"
            | "requestInviteResponse"
            | "friendRequest"
            | "ignoredFriendRequest"
            | "boop"
    )
}

/// What the hover card shows, taken before it opens.
struct Hover {
    actor_image: String,
    person: bool,
    fallback_icon: &'static str,
    title: String,
    type_label: String,
    location: Option<(String, String, String)>,
    headline: String,
    message: String,
    friend_message: String,
    absolute: String,
    kind: HoverKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverKind {
    Group,
    Friend,
    Other,
}

impl Hover {
    /// `NotificationHoverContent`.
    fn render(&self, session: &Entity<Session>, id: &str, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let avatar = {
            let radius = if self.person { 14. } else { 6. };
            let icon_name = if self.person {
                "user"
            } else {
                self.fallback_icon
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .overflow_hidden()
                .bg(p.get("muted"))
                .rounded(px(radius))
                .child(if self.actor_image.is_empty() {
                    icon(icon_name, 16., muted).into_any_element()
                } else {
                    RemoteImage::new(SharedString::from(self.actor_image.clone()))
                        .size_hint(28.)
                        .rounded(radius)
                        .fallback(icon(icon_name, 16., muted))
                        .into_any_element()
                })
        };
        let header = div()
            .flex()
            .items_center()
            .min_w(px(0.))
            .gap(px(8.))
            .mb(px(8.))
            .child(avatar)
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .map(|el| {
                        if self.title.is_empty() {
                            el.child(self.type_label.clone())
                        } else {
                            el.child(self.title.clone()).child(
                                div()
                                    .text_color(muted)
                                    .font_weight(FontWeight::NORMAL)
                                    .child(format!(" \u{b7} {}", self.type_label)),
                            )
                        }
                    }),
            );
        let location_line = |show: bool| {
            self.location
                .as_ref()
                .filter(|_| show)
                .map(|(location, world, group)| {
                    div().mb(px(4.)).text_size(px(text::XS)).child(
                        Location::new(
                            SharedString::from(format!("ncard-loc-{id}")),
                            location.clone(),
                            session,
                        )
                        .hint(world.clone())
                        .group_hint(group.clone())
                        .link(true),
                    )
                })
        };
        let small = |text_value: &str| {
            div()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE + 2.))
                .text_color(muted)
                .child(text_value.to_string())
        };
        let headline = || {
            (!self.headline.is_empty()).then(|| {
                div()
                    .mb(px(4.))
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.headline.clone())
            })
        };
        let body = match self.kind {
            HoverKind::Group => div()
                .flex()
                .flex_col()
                .child(header)
                .children(headline())
                .when(!self.message.is_empty(), |el| {
                    el.child(small(&self.message))
                }),
            HoverKind::Friend => div()
                .flex()
                .flex_col()
                .child(header)
                .children(location_line(true))
                .when(!self.friend_message.is_empty(), |el| {
                    el.child(small(&self.friend_message))
                }),
            HoverKind::Other => div()
                .flex()
                .flex_col()
                .child(header)
                .children(location_line(self.type_label_is_closed()))
                .children(headline())
                .when(!self.message.is_empty(), |el| {
                    el.child(small(&self.message))
                }),
        };
        body.when(!self.absolute.is_empty(), |el| {
            el.child(div().my(px(8.)).h(px(1.)).w_full().bg(p.get("border")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::XS))
                        .text_color(muted)
                        .child(icon("calendar-days", 14., muted))
                        .child(self.absolute.clone()),
                )
        })
        .into_any_element()
    }

    /// Only a closed instance shows its location in the generic card.
    fn type_label_is_closed(&self) -> bool {
        self.kind == HoverKind::Other && self.location.is_some()
    }
}

impl NotificationsPage {
    /// The view model of `row`.
    fn drawer_view(&self, row: &Row, cx: &App) -> model::View {
        let endpoint = self.session.read(cx).endpoint.clone();
        let unknown = t("view.notification.feed.unknown", cx).to_string();
        let tr = translator(cx);
        model::to_view(row, &unknown, &endpoint, &tr)
    }

    /// `getNotificationRelativeTime`.
    fn relative_time(&self, row: &Row, cx: &App) -> String {
        let prefs = date_prefs(self.session.read(cx));
        let created = created_of(row);
        if created.is_empty() {
            return String::new();
        }
        parse_date(&chrono::Utc::now().to_rfc3339())
            .map(|now| {
                format_relative_time(
                    created,
                    now,
                    &prefs.locale(),
                    RelativeStyle::Long,
                    MinUnit::Minute,
                )
            })
            .unwrap_or_default()
    }

    /// `getNotificationAbsoluteTime`, else `formatNotificationTime`.
    fn absolute_time(&self, row: &Row, cx: &App) -> String {
        let prefs = date_prefs(self.session.read(cx));
        let created = created_of(row);
        if created.is_empty() {
            return String::new();
        }
        let long = format_date_filter(created, DateFilter::Long, &prefs);
        if long != "-" {
            return long;
        }
        let short = format_date_filter(created, DateFilter::Short, &prefs);
        if short == "-" {
            String::new()
        } else {
            short
        }
    }

    /// `NotificationDrawerRow`.
    fn render_drawer_row(
        &self,
        row: &Rc<Row>,
        unseen: bool,
        nested: bool,
        border: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, dark) = {
            let t = theme(cx);
            (t.palette().clone(), t.is_dark())
        };
        let page = cx.entity().downgrade();
        let session = self.session.clone();
        let (endpoint, current_user, can_invite) = {
            let s = self.session.read(cx);
            (
                s.endpoint.clone(),
                s.user_id.to_string(),
                crate::entity::friend_actions::can_send_invite(s),
            )
        };
        let id = row.id.clone();
        let pending = self.pending.contains(&id);
        let view = self.drawer_view(row, cx);
        let type_label = type_label_of(&view, row, cx);
        let relative = self.relative_time(row, cx);
        let absolute = self.absolute_time(row, cx);
        let expired = view.expired;
        let kind = row.r#type.as_str();
        let is_action = model::lifecycle_bucket(kind) == Bucket::Action;
        let is_boop = kind == "boop";
        let is_queue_ready = kind == "group.queueReady";
        let show_avatar = uses_avatar(row);
        let is_broadcast = view.template == Template::Broadcast;
        let sender = if is_broadcast {
            match view.actor.name() {
                "" => t("view.notification.feed.unknown_sender", cx).to_string(),
                name => name.to_string(),
            }
        } else {
            sender_name(row)
        };
        let headline = if is_broadcast {
            if view.headline.is_empty() {
                row.title.trim().to_string()
            } else {
                view.headline.clone()
            }
        } else {
            String::new()
        };
        let message = if is_boop || is_broadcast {
            view.body.clone()
        } else {
            raw_message(row, cx)
        };
        let preview = if message == type_label || (is_broadcast && message == headline) {
            String::new()
        } else {
            message.clone()
        };
        let actor = if show_avatar || matches!(view.actor, Actor::Group { .. }) {
            view.actor.clone()
        } else {
            Actor::System {
                name: String::new(),
            }
        };

        let mut ordered = super::rows::ordered_actions(row, &current_user, can_invite, cx);
        // A group change can be cleared from the drawer (`scope: 'local'`).
        if kind == "groupChange" {
            ordered.push(super::rows::Action {
                key: "clear-from-drawer".into(),
                label: t("side_panel.notification_center.clear", cx).to_string(),
                icon: "x",
                kind: super::rows::Kind::ClearFromDrawer,
            });
        }
        let inline_count = if kind == "friendRequest" { 3 } else { 2 };
        let inline: Vec<_> = ordered.iter().take(inline_count).cloned().collect();
        let overflow: Vec<_> = ordered.iter().skip(inline_count).cloned().collect();
        let show_menu_mark_read = unseen
            && kind != "friendRequest"
            && !ordered.iter().any(|a| a.key == "mark-seen")
            && !model::has_dismiss_response(row);
        let show_delete = model::show_delete_log(row);
        let has_menu = show_menu_mark_read || !overflow.is_empty() || show_delete;
        let show_dot = unseen && !expired;

        let countdown = if is_queue_ready {
            center_model::remaining_ms(&row.expires_at, vrcx_0_native_kit::dates::now_ms())
                .map(center_model::format_countdown)
                .unwrap_or_default()
        } else {
            String::new()
        };
        let location = location_of(row);

        let muted = p.get("muted-foreground");
        let group = SharedString::from(format!("drow-{id}"));

        // Text, with the translation controls of a broadcast.
        let content =
            self.notification_text(&row.id, is_broadcast, &headline, &preview, &group, cx);
        let translated = content.is_translated;
        let headline_el = (!content.headline.is_empty()).then(|| {
            div()
                .mt(px(4.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .when(show_dot, |el| el.font_weight(FontWeight::MEDIUM))
                .when(!translated, |el| el.line_clamp(2))
                .child(content.headline.clone())
        });
        let message_el = (!content.message.is_empty()).then(|| {
            div()
                .mt(px(2.))
                .child(self.message(row, &content.message, true, translated, cx))
        });
        let emoji = view.emoji.as_ref().map(|emoji| {
            let fallback = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(6.))
                .bg(p.get("muted"))
                .child(icon("smile", 16., muted));
            let url = if emoji.kind == EmojiKind::Inventory {
                self.inventory_emoji_image(row.sender_user_id.trim(), &emoji.id, &endpoint)
            } else {
                emoji.image_url.clone()
            };
            if url.is_empty() {
                fallback.into_any_element()
            } else {
                div()
                    .flex_none()
                    .size(px(28.))
                    .child(
                        RemoteImage::new(SharedString::from(url))
                            .size_hint(28.)
                            .rounded(6.)
                            .fallback(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .child(icon("smile", 16., muted)),
                            ),
                    )
                    .into_any_element()
            }
        });
        let text_block =
            (headline_el.is_some() || message_el.is_some() || emoji.is_some()).then(|| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .children(content.meta)
                            .children(headline_el)
                            .children(message_el)
                            .children(content.error),
                    )
                    .children(emoji)
                    .children(content.action)
            });

        // The avatar and the unread dot.
        let image = self.actor_image(&actor, cx);
        let avatar = {
            let row = row.clone();
            div()
                .id(SharedString::from(format!("drow-avatar-{id}")))
                .flex_none()
                .cursor_pointer()
                .child(self.actor_avatar(&row, &actor, 36., cx))
                .on_click(move |_, window, cx| actions::open_sender(&row, window, cx))
        };
        let mark_state = self.session.read(cx).mark_all_row_state(&row.id);
        let failed_tip = t("side_panel.notification_center.mark_read_failed", cx);
        let dot = div()
            .flex()
            .flex_none()
            .justify_center()
            .w(px(8.))
            .mt(px(6.))
            .when(mark_state == Some(MarkAllRowState::Failed), |el| {
                // `TriangleAlertIcon` `size-3 -translate-y-0.5 text-amber-500`.
                el.child(
                    div().mt(px(-2.)).child(
                        Tooltip::new(
                            SharedString::from(format!("drow-failed-{id}")),
                            icon("triangle-alert", 12., gpui::rgb(0xf59e0b).into()),
                            failed_tip,
                        )
                        .intent(),
                    ),
                )
            })
            .when(
                mark_state != Some(MarkAllRowState::Failed)
                    && !nested
                    && (show_dot || mark_state == Some(MarkAllRowState::Active)),
                |el| el.child(div().size(px(8.)).rounded_full().bg(p.get("primary"))),
            );

        // The sender and the type.
        let name_button = (!sender.is_empty()).then(|| {
            let row = row.clone();
            div()
                .id(SharedString::from(format!("drow-name-{id}")))
                .max_w_full()
                .min_w(px(0.))
                .truncate()
                .cursor_pointer()
                .when(is_broadcast, |el| {
                    el.text_size(px(text::XS)).text_color(muted)
                })
                .when(!is_broadcast, |el| {
                    el.text_size(px(text::SM))
                        .when(show_dot, |el| el.font_weight(FontWeight::MEDIUM))
                })
                .hover(|s| s.opacity(0.8))
                .child(sender.clone())
                .on_click(move |_, window, cx| actions::open_sender(&row, window, cx))
        });
        let type_el: AnyElement = if is_broadcast {
            div()
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(format!("\u{b7} {type_label}"))
                .into_any_element()
        } else if sender.is_empty() {
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(text::SM))
                .when(show_dot, |el| el.font_weight(FontWeight::MEDIUM))
                .child(type_label.clone())
                .into_any_element()
        } else {
            // `Badge className="border-0 ..."`.
            let (bg, fg) = if is_boop {
                // `bg-violet-500/15 text-violet-700 dark:bg-violet-400/15 dark:text-violet-300`.
                let tint: gpui::Hsla = gpui::rgb(if dark { 0xa78bfa } else { 0x8b5cf6 }).into();
                let text: gpui::Hsla = gpui::rgb(if dark { 0xc4b5fd } else { 0x6d28d9 }).into();
                (tint.opacity(0.15), text)
            } else if is_action {
                (p.alpha("status-joinme", 14.), p.get("status-joinme"))
            } else {
                (p.get("muted"), muted)
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(20.))
                .px(px(6.))
                .rounded(px(6.))
                .bg(bg)
                .text_color(fg)
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .child(type_label.clone())
                .into_any_element()
        };

        // The "more" menu, revealed on hover.
        let menu = has_menu.then(|| {
            let scope_vrchat = t("view.notification.action_scope.vrchat", cx);
            let scope_local = t("view.notification.action_scope.local", cx);
            let mut menu = DropdownMenu::new(
                SharedString::from(format!("drow-menu-{id}")),
                Button::new(SharedString::from(format!("drow-more-{id}")), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .icon("more-horizontal")
                    .title(t("side_panel.notification_center.more_actions", cx)),
            )
            .align(Align::End)
            .min_width(224.);
            if show_menu_mark_read {
                let (page, row) = (page.clone(), row.clone());
                menu = menu.entry(
                    MenuItem::new(t("side_panel.notification_center.mark_as_read", cx))
                        .icon("check-check")
                        .subtext(scope_vrchat.clone())
                        .on_select(move |_, cx| actions::mark_seen(&page, row.clone(), cx)),
                );
            }
            for action in &overflow {
                let (page, row, kind) = (page.clone(), row.clone(), action.kind.clone());
                let scope = if action.is_local() {
                    scope_local.clone()
                } else {
                    scope_vrchat.clone()
                };
                menu = menu.entry(
                    MenuItem::new(action.label.clone())
                        .icon(action.icon)
                        .subtext(scope)
                        .on_select(move |window, cx| {
                            perform(&kind, &page, row.clone(), window, cx)
                        }),
                );
            }
            if show_delete {
                if show_menu_mark_read || !overflow.is_empty() {
                    menu = menu.separator();
                }
                let (page, row) = (page.clone(), row.clone());
                menu = menu.entry(
                    MenuItem::new(t("view.notification.actions.delete_log", cx))
                        .icon("trash-2")
                        .destructive()
                        .subtext(scope_local)
                        .on_select(move |window, cx| {
                            let skip = window.modifiers().shift;
                            actions::delete_notification(&page, row.clone(), skip, window, cx)
                        }),
                );
            }
            div()
                .absolute()
                .top(px(-4.))
                .right_0()
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(menu)
        });

        // The bottom line: the time, the place and the actions.
        let time_el = (!relative.is_empty()).then(|| {
            hint_tooltip(
                SharedString::from(format!("drow-time-{id}")),
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(relative.clone()),
                absolute.clone(),
            )
        });
        let location_el = location.clone().map(|(place, world, group_name)| {
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(text::XS))
                .child(
                    Location::new(
                        SharedString::from(format!("drow-loc-{id}")),
                        place,
                        &session,
                    )
                    .hint(world)
                    .group_hint(group_name)
                    .link(true),
                )
        });
        let join = is_queue_ready.then(|| {
            let (place, world) = location
                .clone()
                .map(|(place, world, _)| (place, world))
                .unwrap_or_default();
            let askme = p.get("status-askme");
            div()
                .id(SharedString::from(format!("drow-join-{id}")))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(px(24.))
                .px(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .bg(p.alpha("status-askme", 14.))
                .text_color(askme)
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .child(t("side_panel.notification_center.join_now", cx))
                .when(!countdown.is_empty(), |el| {
                    el.child(
                        div()
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(countdown.clone()),
                    )
                })
                .on_click(move |_, window, cx| {
                    // `joinQueueReady`: the world dialog.
                    if !place.trim().is_empty() {
                        entity_actions::open_world(
                            WorldTarget {
                                target: place.trim().to_string(),
                                title: world.clone(),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }
                })
        });
        let scope_vrchat = t("view.notification.action_scope.vrchat", cx);
        let scope_local = t("view.notification.action_scope.local", cx);
        let inline_buttons = inline.iter().map(|action| {
            let scope = if action.is_local() {
                scope_local.clone()
            } else {
                scope_vrchat.clone()
            };
            let (page, row, kind) = (page.clone(), row.clone(), action.kind.clone());
            hint_tooltip(
                SharedString::from(format!("drow-act-tip-{id}-{}", action.key)),
                Button::new(
                    SharedString::from(format!("drow-act-{id}-{}", action.key)),
                    action.label.clone(),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .disabled(pending)
                .on_click(move |_, window, cx| perform(&kind, &page, row.clone(), window, cx)),
                scope,
            )
        });
        let has_actions = join.is_some() || !inline.is_empty();
        let actions_el = has_actions.then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .when(!pending, |el| {
                    el.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                })
                .when(pending, |el| {
                    el.child(spinner_sized(
                        SharedString::from(format!("drow-busy-{id}")),
                        14.,
                        muted,
                    ))
                })
                .children(join)
                .children(inline_buttons)
        });
        let bottom = (!relative.is_empty() || location.is_some() || has_actions).then(|| {
            div()
                .mt(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .children(time_el)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .children(location_el),
                )
                .children(actions_el)
        });

        let hover = Hover {
            actor_image: image,
            person: show_avatar,
            fallback_icon: model::disc_icon(row),
            title: sender.trim().to_string(),
            type_label,
            location: if kind == "instance.closed" || is_friend_notification(row) {
                location
            } else {
                None
            },
            headline: {
                let title = field(&row.data, "announcementTitle");

                if title.is_empty() {
                    row.title.clone()
                } else {
                    title
                }
            },
            message: if is_group_notification(row) {
                view.body
            } else {
                message
            },
            friend_message: [
                row.message.clone(),
                field(&row.details, "inviteMessage"),
                field(&row.details, "requestMessage"),
                field(&row.details, "responseMessage"),
            ]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default(),
            absolute,
            kind: if is_group_notification(row) {
                HoverKind::Group
            } else if is_friend_notification(row) {
                HoverKind::Friend
            } else {
                HoverKind::Other
            },
        };
        let hover_session = session;
        let hover_id = id.clone();

        let row_el = div()
            .id(SharedString::from(format!("drow-{id}")))
            .group(group.clone())
            .relative()
            .flex()
            .items_start()
            .gap(px(12.))
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .when(mark_state == Some(MarkAllRowState::Queued), |el| {
                el.opacity(0.6)
            })
            .when(border, |el| {
                el.border_b_1().border_color(p.alpha("border", 50.))
            })
            .hover({
                let hover = p.get("state-hover-surface");
                move |s| s.bg(hover)
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(px(6.))
                    .child(dot)
                    .child(avatar),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_start()
                            .min_w(px(0.))
                            .gap(px(8.))
                            .when(has_menu, |el| el.pr(px(32.)))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .items_center()
                                    .gap_x(px(8.))
                                    .gap_y(px(4.))
                                    .children(name_button)
                                    .child(type_el),
                            )
                            .children(menu),
                    )
                    .children(text_block)
                    .children(bottom),
            );

        HoverCard::new(SharedString::from(format!("drow-card-{id}")), row_el)
            .side(Side::Left)
            .side_offset(8.)
            .delays(Duration::from_millis(400), Duration::from_millis(100))
            .width(384.)
            .padding(12.)
            .content(move |_, cx| hover.render(&hover_session, &hover_id, cx))
            .into_any_element()
    }

    /// `NotificationGroupSummary` (drawer variant): `px-4 py-3`, the newest
    /// row's relative time, a bottom border while collapsed.
    fn render_drawer_group_summary(
        &self,
        rows: &[Rc<Row>],
        unseen: bool,
        run_key: &str,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
        let views: Vec<model::View> = rows.iter().map(|r| self.drawer_view(r, cx)).collect();
        let mut actors: Vec<(String, Actor, usize)> = Vec::new();
        for (ix, v) in views.iter().enumerate() {
            let key = v.actor.key();
            if !actors.iter().any(|(k, _, _)| *k == key) {
                actors.push((key, v.actor.clone(), ix));
            }
        }
        let name = actors
            .first()
            .map(|(_, a, _)| a.name().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| t("view.notification.feed.unknown_sender", cx).to_string());
        let title = t_with(
            if actors.len() > 1 {
                "view.notification.feed.group.from_people"
            } else {
                "view.notification.feed.group.from_actor"
            },
            &[("name", name), ("count", rows.len().to_string())],
            cx,
        );
        let type_label = type_label_of(&views[0], &rows[0], cx);
        let new_this_session = rows.iter().any(|r| self.session_unread.contains(&r.id));
        let time = self.relative_time(&rows[0], cx);
        let muted = p.get("muted-foreground");
        let background = p.get("background");
        let surface = if new_this_session {
            (
                p.get("state-selected-surface"),
                p.get("state-selected-hover-surface"),
            )
        } else {
            (gpui::transparent_black(), p.get("state-hover-surface"))
        };
        let hover = surface.1;
        let avatars: Vec<AnyElement> = actors
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, (_, actor, ix))| {
                div()
                    .when(i > 0, |el| el.ml(px(-12.)))
                    .rounded(px(if matches!(actor, Actor::User { .. }) {
                        22.
                    } else {
                        8.
                    }))
                    .border_2()
                    .border_color(background)
                    .child(self.actor_avatar(&rows[*ix], actor, 36., cx))
                    .into_any_element()
            })
            .collect();
        let toggle_key = run_key.to_string();
        div()
            .id(SharedString::from(format!("dgroup-{run_key}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .cursor_pointer()
            .bg(surface.0)
            .when(!expanded, |el| {
                el.border_b_1().border_color(p.alpha("border", 50.))
            })
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_center()
                            .self_start()
                            .w(px(8.))
                            .pt(px(6.))
                            .when(unseen, |el| {
                                el.child(div().size(px(8.)).rounded_full().bg(p.get("primary")))
                            }),
                    )
                    .child(div().flex().flex_none().children(avatars)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w(px(0.))
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(text::XS))
                                    .text_color(muted.opacity(0.6))
                                    .child(type_label),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(muted.opacity(0.6))
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(time),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t(
                        if expanded {
                            "view.notification.feed.group.collapse"
                        } else {
                            "view.notification.feed.group.expand"
                        },
                        cx,
                    ))
                    .child(icon(
                        if expanded {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        14.,
                        muted,
                    )),
            )
            .on_click(move |_, _, cx| {
                let key = toggle_key.clone();
                let _ = page.update(cx, |p, cx| {
                    if !p.expanded.remove(&key) {
                        p.expanded.insert(key);
                    }
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// `NotificationGroupBranch` (drawer variant): `pl-12`, the tree line at
    /// 54px, a 16px elbow and ticks 30px down.
    fn render_drawer_branch(&self, items: Vec<AnyElement>, cx: &App) -> AnyElement {
        let border = theme(cx).palette().get("border");
        let last = items.len().saturating_sub(1);
        let wrapped: Vec<AnyElement> = items
            .into_iter()
            .enumerate()
            .map(|(i, inner)| {
                let mut wrap = div().relative().pl(px(48.));
                if i == last {
                    wrap = wrap.child(
                        div()
                            .absolute()
                            .top(px(0.))
                            .left(px(54.))
                            .h(px(30.))
                            .w(px(16.))
                            .rounded_bl(px(6.))
                            .border_b_1()
                            .border_l_1()
                            .border_color(border),
                    );
                } else {
                    wrap = wrap
                        .child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .bottom(px(0.))
                                .left(px(54.))
                                .w(px(1.))
                                .bg(border),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(30.))
                                .left(px(54.))
                                .h(px(1.))
                                .w(px(16.))
                                .bg(border),
                        );
                }
                wrap.child(inner).into_any_element()
            })
            .collect();
        div().flex().flex_col().children(wrapped).into_any_element()
    }

    /// `NotificationDrawerList`.
    fn drawer_list(
        &mut self,
        groups: &Groups,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let mut children: Vec<AnyElement> = Vec::new();
        if groups.is_empty() {
            children.push(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(32.))
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(t("side_panel.notification_center.no_new_notifications", cx))
                    .into_any_element(),
            );
        }
        for bucket in center_model::ORDER {
            let entries = groups.get(bucket);
            if entries.is_empty() {
                continue;
            }
            let label = t(
                match bucket {
                    Bucket::Action => "side_panel.notification_center.group_action",
                    Bucket::Activity => "side_panel.notification_center.group_activity",
                    Bucket::System => "side_panel.notification_center.group_system",
                },
                cx,
            );
            let keys: Vec<(String, String, bool)> = entries
                .iter()
                .map(|e| {
                    let row = &self.source[e.ix];
                    (
                        row.group_key.clone().unwrap_or_default(),
                        row.id.clone(),
                        e.unseen,
                    )
                })
                .collect();
            let folds = center_model::fold_gathering(&keys);
            let count = folds.len();
            let mut section: Vec<AnyElement> = Vec::new();
            for (n, fold) in folds.into_iter().enumerate() {
                match fold {
                    Fold::Single(pos) => {
                        let Entry { ix, unseen } = entries[pos];
                        let row = self.source[ix].clone();
                        section.push(self.render_drawer_row(
                            &row,
                            unseen,
                            false,
                            n + 1 < count,
                            cx,
                        ));
                    }
                    Fold::Group { run_key, items } => {
                        let rows: Vec<Rc<Row>> = items
                            .iter()
                            .map(|&pos| self.source[entries[pos].ix].clone())
                            .collect();
                        let any_unseen = items.iter().any(|&pos| entries[pos].unseen);
                        let open = self.expanded.contains(&run_key);
                        let mut group: Vec<AnyElement> =
                            vec![self.render_drawer_group_summary(
                                &rows, any_unseen, &run_key, open, cx,
                            )];
                        if open {
                            let nested: Vec<AnyElement> = items
                                .iter()
                                .map(|&pos| {
                                    let row = self.source[entries[pos].ix].clone();
                                    self.render_drawer_row(
                                        &row,
                                        entries[pos].unseen,
                                        true,
                                        false,
                                        cx,
                                    )
                                })
                                .collect();
                            group.push(self.render_drawer_branch(nested, cx));
                        }
                        section.push(
                            div()
                                .when(open, |el| {
                                    el.border_b_1().border_color(p.alpha("border", 50.))
                                })
                                .children(group)
                                .into_any_element(),
                        );
                    }
                }
            }
            children.push(
                div()
                    .mb(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(16.))
                            .py(px(6.))
                            .text_size(px(text::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(label)
                            .child(format!("({})", entries.len())),
                    )
                    .children(section)
                    .into_any_element(),
            );
        }
        // `onNavigateToTable`.
        children.push(
            div()
                .id("ncenter-view-more")
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .w_full()
                .px(px(16.))
                .py(px(12.))
                .cursor_pointer()
                .text_size(px(text::XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .hover({
                    let hover = p.get("state-hover-surface");
                    let fg = p.get("foreground");
                    move |s| s.bg(hover).text_color(fg)
                })
                .child(t("side_panel.notification_center.view_more", cx))
                .child(icon("chevron-right", 14., muted))
                .on_click(|_, window, cx| {
                    set_open(false, cx);
                    entity_actions::navigate("notification".to_string(), window, cx);
                })
                .into_any_element(),
        );

        let handle = self.scroll.clone();
        let thumb = p.get("border");
        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(
                div()
                    .id("ncenter-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .py(px(8.))
                    .children(children),
            )
            .child(smooth_wheel(
                "ncenter-smooth",
                ScrollTarget::Handle(handle.clone()),
                window,
                cx,
            ))
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(&handle)
                        .axis(ScrollbarAxis::Vertical)
                        .id("ncenter-bar")
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(|s| {
                            let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                                t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                            };
                            s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                                .thumb(t)
                                .thumb_hover(t)
                                .thumb_active(t)
                        }),
                ),
            )
            .into_any_element()
    }

    /// `SheetHeader`: the title with the unseen count, mark all read, the
    /// overflow menu (refresh, history) and close.
    fn drawer_header(&self, unseen: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
        let muted = p.get("muted-foreground");
        let (mark_progress, bar_percent) = {
            let progress = self.session.read(cx).mark_all_progress.clone();
            let percent = if self.bar_finishing {
                Some(100.)
            } else {
                progress.as_ref().map(|pr| {
                    if pr.total > 0 {
                        pr.done as f32 / pr.total as f32 * 100.
                    } else {
                        0.
                    }
                })
            };
            (progress, percent)
        };
        let mark_label = t(
            if self.marking_all {
                "side_panel.notification_center.marking_all_read"
            } else {
                "side_panel.notification_center.mark_all_read"
            },
            cx,
        );
        // Shown only when there is something to mark; its label is the
        // progress while marking.
        let mark_all = (self.can_mark_all || self.marking_all).then(|| {
            let page = page.clone();
            let label = match &mark_progress {
                Some(progress) if self.marking_all => {
                    SharedString::from(format!("{} / {}", progress.done, progress.total))
                }
                _ => mark_label,
            };
            div().mr(px(4.)).child(
                Button::new("ncenter-mark-all", label)
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .icon("check-check")
                    .loading(self.marking_all)
                    .disabled(self.marking_all)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.mark_all_seen(cx));
                    }),
            )
        });
        let loading = self.load == Load::Running;
        let more = {
            let page = page.clone();
            DropdownMenu::new(
                "ncenter-more",
                Button::new("ncenter-more-button", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon(if loading {
                        "loader-circle"
                    } else {
                        "more-horizontal"
                    })
                    .title(t("side_panel.notification_center.more_actions", cx)),
            )
            .align(Align::End)
            .min_width(192.)
            .entry(
                MenuItem::new(t("common.actions.refresh", cx))
                    .icon("refresh-cw")
                    .disabled(loading)
                    .on_select(move |_, cx| {
                        let _ = page.update(cx, |p, cx| p.refresh(cx));
                    }),
            )
            .entry(
                MenuItem::new(t("side_panel.notification_center.view_history", cx))
                    .icon("history")
                    .on_select(|window, cx| {
                        set_open(false, cx);
                        entity_actions::navigate("notification".to_string(), window, cx);
                    }),
            )
        };
        let close = Button::new("ncenter-close", "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon("x")
            .title(t("common.actions.close", cx))
            .on_click(|_, _, cx| set_open(false, cx));
        let detail = (!self.detail.is_empty()).then(|| {
            let retry = (self.load == Load::Error).then(|| {
                let page = page.clone();
                Button::new("ncenter-retry", t("common.action.retry", cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.refresh(cx));
                    })
            });
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(4.))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(user_facing_error(
                    &self.detail,
                    &t("view.notifications.toast.failed_to_load_notifications", cx),
                ))
                .children(retry)
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon("bell", 16., muted))
                            .child(t("side_panel.notification_center.title", cx))
                            .when(unseen > 0, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .h(px(20.))
                                        .min_w(px(20.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(p.get("primary"))
                                        .text_color(p.get("primary-foreground"))
                                        .text_size(px(text::XS))
                                        .font_weight(FontWeight::MEDIUM)
                                        .font_features(vrcx_0_native_kit::theme::text_features(&[
                                            "tnum",
                                        ]))
                                        .child(unseen.to_string()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .children(mark_all)
                            .child(more)
                            .child(close),
                    ),
            )
            .children(detail)
            .children(bar_percent.map(|percent| {
                // `role="progressbar"`: `-bottom-px h-0.5`, fading out as it
                // finishes.
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .left(px(0.))
                    .h(px(2.))
                    .w(gpui::relative(percent / 100.))
                    .bg(p.get("primary"))
                    .when(self.bar_finishing, |el| el.opacity(0.))
            }))
            .into_any_element()
    }

    /// The drawer's contents (`SheetContent`): the header, the list and
    /// whether a queue-ready countdown is showing, which needs a
    /// redraw every second.
    fn render_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement, bool) {
        self.last_render = Instant::now();
        self.sync_revision(cx);
        self.missing.borrow_mut().clear();
        self.media.begin_frame();
        let now_ms = vrcx_0_native_kit::dates::now_ms();
        let owner = self.session.read(cx).user_id.to_string();
        let groups = super::with_drawer_hidden(&owner, cx, |hidden| {
            center_model::groups(&self.source, hidden, now_ms)
        });
        let unseen = self.source.iter().filter(|r| model::is_unseen(r)).count();
        let ticking = groups
            .action
            .iter()
            .any(|e| self.source[e.ix].r#type == "group.queueReady");
        let header = self.drawer_header(unseen, cx);
        let list = self.drawer_list(&groups, window, cx);
        let missing = std::mem::take(&mut *self.missing.borrow_mut());
        if !missing.is_empty() {
            self.fetch_profiles(missing, cx);
        }
        self.fetch_media(cx);
        (header, list, ticking)
    }
}
