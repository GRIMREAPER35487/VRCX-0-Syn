//! The Notification feed's rows (`NotificationRow.tsx`,
//! `NotificationRowParts.tsx`, `NotificationMessage.tsx`,
//! `NotificationGroupSummary.tsx`, `NotificationGroupBranch.tsx`) and the
//! action list a row offers (`notificationRowActions.ts`).

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_clock, format_date_filter, format_relative_time, parse_date, DateFilter, MinUnit,
    RelativeStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, DropdownMenu, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::actions::{self, Page};
use super::model::{self, field, Actor, EmojiKind, Row, Template};
use super::NotificationsPage;
use crate::entity::location::Location;
use crate::entity::text::date_prefs;

/// What an action button does.
#[derive(Clone)]
pub(super) enum Kind {
    AcceptFriend,
    AcceptRequestInvite,
    /// `onSendInviteResponseWithMessage`, for the message type.
    DeclineWithMessage(InviteMessageType),
    ReplyBoop,
    Response(Value),
    Hide,
    MarkSeen,
    /// `clear-from-drawer` (a group change in the drawer).
    ClearFromDrawer,
    /// `open-moderation`: the join request's group in group moderation.
    OpenModeration(String),
}

/// `NotificationRowAction`.
#[derive(Clone)]
pub(super) struct Action {
    pub key: String,
    pub label: String,
    pub icon: &'static str,
    pub kind: Kind,
}

impl Action {
    /// `scope: 'local'`: acts on this app only (the drawer clear and
    /// opening moderation).
    pub fn is_local(&self) -> bool {
        matches!(self.kind, Kind::ClearFromDrawer | Kind::OpenModeration(_))
    }
}

/// The translator `model::to_view` takes: plain lookup without params.
fn translate(key: &str, params: &[(&str, String)], cx: &App) -> String {
    if params.is_empty() {
        t(key, cx).to_string()
    } else {
        t_with(key, params, cx).to_string()
    }
}

/// `getResponseLabel`.
fn response_label(response: &Value, cx: &App) -> String {
    let text = field(response, "text");
    if let Some(key) = model::response_text_key(&text) {
        return t(key, cx).to_string();
    }
    if !text.is_empty() {
        return text;
    }
    let kind = field(response, "type");
    if kind.is_empty() {
        "Respond".into()
    } else {
        kind
    }
}

/// `getResponseIcon`.
fn response_icon(response: &Value, notification_type: &str) -> &'static str {
    if field(response, "type") == "link" {
        return "link";
    }
    match field(response, "icon").as_str() {
        "check" => {
            if field(response, "type") == "delete" {
                "check-check"
            } else {
                "check"
            }
        }
        "cancel" => "x",
        "ban" => "ban",
        "bell-slash" => "bell-off",
        "reply" => {
            if notification_type == "boop" {
                "message-circle"
            } else {
                "reply"
            }
        }
        _ => "tag",
    }
}

/// `buildOrderedActions`.
pub(super) fn ordered_actions(
    row: &Row,
    current_user: &str,
    can_invite_from_current_location: bool,
    cx: &App,
) -> Vec<Action> {
    let kind = row.r#type.as_str();
    let remote_sender = row.sender_user_id != current_user;
    let can_reply_to_boop = remote_sender && kind == "boop" && !row.sender_user_id.is_empty();
    if !remote_sender || (model::is_expired(row) && !can_reply_to_boop) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if kind == "group.joinRequest" {
        let group_id = model::notification_group_id(row);
        if model::has_group_prefix(&group_id) {
            out.push(Action {
                key: "open-moderation".into(),
                label: t("view.notification.actions.open_moderation", cx).to_string(),
                icon: "shield",
                kind: Kind::OpenModeration(group_id),
            });
        }
    }
    if kind == "friendRequest" {
        out.push(Action {
            key: "accept".into(),
            label: t("view.notification.actions.accept", cx).to_string(),
            icon: "check",
            kind: Kind::AcceptFriend,
        });
    }
    if kind == "requestInvite" && can_invite_from_current_location {
        out.push(Action {
            key: "invite".into(),
            label: t("view.notification.actions.invite", cx).to_string(),
            icon: "send",
            kind: Kind::AcceptRequestInvite,
        });
    }
    if kind == "invite" {
        out.push(Action {
            key: "decline-with-message".into(),
            label: t("view.notification.actions.decline_with_message", cx).to_string(),
            icon: "message-circle",
            kind: Kind::DeclineWithMessage(InviteMessageType::Response),
        });
    }
    if kind == "requestInvite" {
        out.push(Action {
            key: "decline-with-message-request".into(),
            label: t("view.notification.actions.decline_with_message", cx).to_string(),
            icon: "message-circle",
            kind: Kind::DeclineWithMessage(InviteMessageType::RequestResponse),
        });
    }
    if can_reply_to_boop {
        out.push(Action {
            key: "reply-boop".into(),
            label: t("view.notification.action.send_boop", cx).to_string(),
            icon: "reply",
            kind: Kind::ReplyBoop,
        });
    }
    for response in row.responses.as_array().into_iter().flatten() {
        let tail = {
            let text = field(response, "text");
            if text.is_empty() {
                field(response, "data")
            } else {
                text
            }
        };
        out.push(Action {
            key: format!("response:{}:{tail}", field(response, "type")),
            label: response_label(response, cx),
            icon: response_icon(response, kind),
            kind: Kind::Response(response.clone()),
        });
    }
    if model::can_decline(row) {
        let friend = kind == "friendRequest";
        out.push(Action {
            key: if friend { "ignore" } else { "decline" }.into(),
            label: t(
                if friend {
                    "view.notification.actions.ignore"
                } else {
                    "view.notification.actions.decline"
                },
                cx,
            )
            .to_string(),
            icon: if friend { "bell-off" } else { "x" },
            kind: Kind::Hide,
        });
    }
    if model::is_unread_invite(row)
        || ((kind == "friendRequest" || kind == "boop") && model::is_unseen(row))
    {
        out.push(Action {
            key: "mark-seen".into(),
            label: t("view.notification.action.mark_seen", cx).to_string(),
            icon: "check-check",
            kind: Kind::MarkSeen,
        });
    }
    out
}

/// Runs an action (the `onClick` of `NotificationRowAction`).
pub(super) fn perform(kind: &Kind, page: &Page, row: Rc<Row>, window: &mut Window, cx: &mut App) {
    match kind {
        Kind::AcceptFriend => actions::accept_friend_request(page, row, window, cx),
        Kind::AcceptRequestInvite => actions::accept_request_invite(page, row, window, cx),
        Kind::DeclineWithMessage(message_type) => {
            actions::send_invite_response_with_message(page, row, *message_type, window, cx)
        }
        Kind::ReplyBoop => actions::send_notification_response(
            page,
            row,
            serde_json::json!({ "icon": "reply", "type": "reply" }),
            window,
            cx,
        ),
        Kind::Response(response) => {
            actions::send_notification_response(page, row, response.clone(), window, cx)
        }
        Kind::Hide => actions::hide_notification(page, row, false, window, cx),
        Kind::MarkSeen => actions::mark_seen(page, row, cx),
        Kind::ClearFromDrawer => actions::clear_from_drawer(page, row, cx),
        Kind::OpenModeration(group_id) => actions::open_group_moderation(group_id, window, cx),
    }
}

impl NotificationsPage {
    /// `useNotificationActorImage`: the notification's own picture, else the
    /// friend roster's, else a cached profile's.
    pub(super) fn actor_image(&self, actor: &Actor, cx: &App) -> String {
        if !actor.image().is_empty() {
            return actor.image().to_string();
        }
        let s = self.session.read(cx);
        let id = match actor {
            Actor::User { id, .. } => id,
            // A group's icon, from its profile.
            Actor::Group { id, .. } => return self.group_image(id, &s.endpoint),
            Actor::System { .. } => return String::new(),
        };
        if let Some(friend) = s.roster.friends.get(id.as_str()) {
            return crate::entity::user::image_url(&friend.icon_url, 64, &s.endpoint);
        }
        if let Some(url) = self.profiles.borrow().get(id.as_str()) {
            return crate::entity::user::image_url(url, 64, &s.endpoint);
        }
        if model::is_user_id(id) {
            self.missing.borrow_mut().push(id.clone());
        }
        String::new()
    }

    /// `NotificationPersonAvatar` or `NotificationIconDisc`.
    pub(super) fn actor_avatar(&self, row: &Row, actor: &Actor, size: f32, cx: &App) -> gpui::Div {
        let p = theme(cx).palette().clone();
        let image = self.actor_image(actor, cx);
        let muted = p.get("muted-foreground");
        let user = matches!(actor, Actor::User { .. });
        let radius = if user { size / 2. } else { 6. };
        let fallback = if user { "user" } else { model::disc_icon(row) };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .overflow_hidden()
            .bg(p.get("muted"))
            .when(user, |el| el.rounded_full())
            .when(!user, |el| el.rounded(px(6.)))
            .child(if image.is_empty() {
                icon(fallback, 16., muted).into_any_element()
            } else {
                RemoteImage::new(SharedString::from(image))
                    .size_hint(size)
                    .rounded(radius)
                    .fallback(icon(fallback, 16., muted))
                    .into_any_element()
            })
    }

    /// One feed row (`NotificationRow`).
    pub(super) fn render_row(
        &self,
        row: &Rc<Row>,
        nested: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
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
        let new_this_session = self.session_unread.contains(&id);
        let unknown = t("view.notification.feed.unknown", cx).to_string();
        let view = model::to_view(row, &unknown, &endpoint, &|key, params| {
            translate(key, params, cx)
        });
        let type_label = {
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
        };
        let actor_name = match &view.actor {
            Actor::System { name } => name.clone(),
            actor if actor.name().is_empty() => {
                t("view.notification.feed.unknown_sender", cx).to_string()
            }
            actor => actor.name().to_string(),
        };
        let prefs = date_prefs(self.session.read(cx));
        let clock = format_clock(view.created_at.as_str(), &prefs, false);
        let absolute = format_date_filter(view.created_at.as_str(), DateFilter::Long, &prefs);

        let ordered = ordered_actions(row, &current_user, can_invite, cx);
        let inline_count = if row.r#type == "friendRequest" { 3 } else { 2 };
        let inline: Vec<Action> = ordered.iter().take(inline_count).cloned().collect();
        let overflow: Vec<Action> = ordered.iter().skip(inline_count).cloned().collect();
        let now_ms = vrcx_0_native_kit::dates::now_ms();
        let expires_ms = parse_date(&row.expires_at).map(|t| t.as_millisecond());
        let expires_label = match expires_ms {
            Some(at) if !inline.is_empty() && !view.expired && at > now_ms => {
                let relative = parse_date(&chrono::Utc::now().to_rfc3339())
                    .map(|now| {
                        format_relative_time(
                            at,
                            now,
                            &prefs.locale(),
                            RelativeStyle::Short,
                            MinUnit::Minute,
                        )
                    })
                    .unwrap_or_default();
                t_with(
                    "view.notification.feed.expires_in",
                    &[("time", relative)],
                    cx,
                )
                .to_string()
            }
            _ => String::new(),
        };
        let show_menu_mark_read = view.unseen
            && row.r#type != "friendRequest"
            && !ordered.iter().any(|a| a.key == "mark-seen")
            && !model::has_dismiss_response(row);
        let show_delete = model::show_delete_log(row);
        let has_menu = show_menu_mark_read || !overflow.is_empty() || show_delete;

        let muted = p.get("muted-foreground");
        let group = SharedString::from(format!("nrow-{id}"));
        let has_headline = !view.headline.is_empty();
        let body = if view.body == type_label || view.body == view.headline {
            String::new()
        } else {
            view.body.clone()
        };
        // `NotificationText`: a broadcast offers translation.
        let content = self.notification_text(
            &row.id,
            view.template == Template::Broadcast,
            &view.headline,
            &body,
            &group,
            cx,
        );
        let translated = content.is_translated;

        // The actor's avatar, which opens the sender.
        let avatar = {
            let row = row.clone();
            div()
                .id(SharedString::from(format!("nrow-avatar-{id}")))
                .flex_none()
                .cursor_pointer()
                .child(self.actor_avatar(&row, &view.actor, 36., cx))
                .on_click(move |_, window, cx| actions::open_sender(&row, window, cx))
        };

        // Name and type.
        let name_button = (!actor_name.is_empty()).then(|| {
            let row = row.clone();
            div()
                .id(SharedString::from(format!("nrow-name-{id}")))
                .max_w(px(224.))
                .truncate()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(if has_headline { text::XS } else { text::SM }))
                .when(has_headline, |el| el.text_color(muted))
                .hover(|s| s.opacity(0.7))
                .child(actor_name.clone())
                .on_click(move |_, window, cx| actions::open_sender(&row, window, cx))
        });
        let type_text = div()
            .min_w(px(0.))
            .truncate()
            .when(!actor_name.is_empty(), |el| {
                el.flex_none()
                    .text_size(px(text::XS))
                    .text_color(muted.opacity(0.6))
            })
            .when(actor_name.is_empty(), |el| {
                el.text_size(px(text::SM)).font_weight(FontWeight::MEDIUM)
            })
            .child(type_label);

        // Headline, message and the emoji.
        let message_text = (!content.message.is_empty())
            .then(|| self.message(row, &content.message, has_headline, translated, cx));
        let headline = (has_headline && !content.headline.is_empty()).then(|| {
            div()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .when(!translated, |el| el.line_clamp(2))
                .child(content.headline.clone())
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
            let body = if url.is_empty() {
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
            };
            if emoji.kind == EmojiKind::Custom {
                let (row, endpoint) = (row.clone(), endpoint.clone());
                div()
                    .id(SharedString::from(format!("nrow-emoji-{id}")))
                    .flex_none()
                    .cursor_pointer()
                    .child(body)
                    .on_click(move |_, window, cx| {
                        actions::open_image_preview(&row, &endpoint, window, cx)
                    })
                    .into_any_element()
            } else {
                body
            }
        });
        let text_block = (has_headline || !body.is_empty() || emoji.is_some()).then(|| {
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
                        .gap(px(4.))
                        .children(content.meta)
                        .children(headline)
                        .children(message_text)
                        .children(content.error),
                )
                .children(emoji)
                .children(content.action)
        });

        // The meta line: time, expiry, expired badge, place, link.
        let clock_el = hint_tooltip(
            SharedString::from(format!("nrow-time-{id}")),
            div()
                .flex_none()
                .text_size(px(text::XS))
                .text_color(muted.opacity(0.6))
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(clock),
            absolute,
        );
        let location = view.context.as_ref().map(|c| {
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(text::XS))
                .text_color(muted.opacity(0.8))
                .child(
                    Location::new(format!("nrow-loc-{id}"), c.location.clone(), &self.session)
                        .hint(c.world_name.clone())
                        .group_hint(c.group_name.clone())
                        .link(false),
                )
        });
        let link = view.link.as_ref().filter(|l| !l.text.is_empty()).map(|l| {
            let href = l.href.clone();
            Button::new(
                SharedString::from(format!("nrow-link-{id}")),
                l.text.clone(),
            )
            .variant(ButtonVariant::Link)
            .size(ButtonSize::Xs)
            .icon(model::link_icon(&l.href))
            .on_click(move |_, window, cx| actions::open_link(&href, window, cx))
        });

        // Inline actions, revealed on hover.
        let inline_el = (!inline.is_empty()).then(|| {
            let scope_vrchat = t("view.notification.action_scope.vrchat", cx);
            let scope_local = t("view.notification.action_scope.local", cx);
            let buttons = inline.iter().map(|action| {
                let (page, row, kind) = (page.clone(), row.clone(), action.kind.clone());
                let scope = if action.is_local() {
                    scope_local.clone()
                } else {
                    scope_vrchat.clone()
                };
                hint_tooltip(
                    SharedString::from(format!("nrow-act-tip-{id}-{}", action.key)),
                    Button::new(
                        SharedString::from(format!("nrow-act-{id}-{}", action.key)),
                        action.label.clone(),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .disabled(pending)
                    .on_click(move |_, window, cx| perform(&kind, &page, row.clone(), window, cx)),
                    scope,
                )
            });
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
                        SharedString::from(format!("nrow-busy-{id}")),
                        14.,
                        muted,
                    ))
                })
                .children(buttons)
        });

        let meta = div()
            .mt(px(2.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .items_center()
                    .gap(px(12.))
                    .child(clock_el)
                    .when(!expires_label.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .text_color(muted)
                                .child(expires_label.clone()),
                        )
                    })
                    .when(view.expired, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .rounded_full()
                                .border_1()
                                .border_color(p.get("border").opacity(0.6))
                                .px(px(6.))
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .text_color(muted.opacity(0.7))
                                .child(t("view.notification.feed.expired", cx)),
                        )
                    })
                    .children(location)
                    .children(link),
            )
            .children(inline_el);

        // The right column: the menu and the media thumbnail.
        let menu = has_menu.then(|| {
            let scope_vrchat = t("view.notification.action_scope.vrchat", cx);
            let scope_local = t("view.notification.action_scope.local", cx);
            let mut menu = DropdownMenu::new(
                SharedString::from(format!("nrow-menu-{id}")),
                Button::new(SharedString::from(format!("nrow-more-{id}")), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .icon("more-horizontal")
                    .title(t("side_panel.notification_center.more_actions", cx)),
            )
            .align(vrcx_0_native_kit::overlay::Align::End);
            if show_menu_mark_read {
                let (page, row) = (page.clone(), row.clone());
                menu = menu.entry(
                    MenuItem::new(t("view.notification.action.mark_seen", cx))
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
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(menu)
        });
        let media = (!view.media.is_empty()).then(|| {
            let (row, ep) = (row.clone(), endpoint.clone());
            div()
                .id(SharedString::from(format!("nrow-media-{id}")))
                .flex_none()
                .size(px(40.))
                .rounded(px(6.))
                .overflow_hidden()
                .cursor_pointer()
                .child(
                    RemoteImage::new(SharedString::from(crate::entity::user::image_url(
                        &view.media,
                        64,
                        &endpoint,
                    )))
                    .size_hint(40.)
                    .rounded(6.),
                )
                .on_click(move |_, window, cx| actions::open_image_preview(&row, &ep, window, cx))
        });

        let surface = if new_this_session {
            (
                p.get("state-selected-surface"),
                p.get("state-selected-hover-surface"),
            )
        } else {
            (gpui::transparent_black(), p.get("state-hover-surface"))
        };
        let hover = surface.1;
        div()
            .id(SharedString::from(format!("nrow-{id}")))
            .group(group.clone())
            .flex()
            .items_start()
            .gap(px(12.))
            .w_full()
            .rounded(px(8.))
            .px(px(8.))
            .py(px(10.))
            .bg(surface.0)
            .hover(move |s| s.bg(hover))
            // The unread dot: filled while unseen, an outline while new.
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(px(8.))
                    .mt(px(6.))
                    .when(!nested && view.unseen, |el| {
                        el.child(div().size(px(8.)).rounded_full().bg(p.get("primary")))
                    })
                    .when(!nested && !view.unseen && new_this_session, |el| {
                        el.child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .border_1()
                                .border_color(p.get("primary")),
                        )
                    }),
            )
            .child(avatar)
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
                            .children(name_button)
                            .child(type_text),
                    )
                    .children(text_block)
                    .child(meta),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .items_end()
                    .gap(px(6.))
                    .pt(px(2.))
                    .child(div().size(px(24.)).children(menu))
                    .children(media),
            )
            .into_any_element()
    }

    /// `NotificationMessage`: the text, with a group invite's manager name
    /// as a link to their profile.
    pub(super) fn message(
        &self,
        row: &Row,
        body: &str,
        has_headline: bool,
        translated: bool,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette();
        let foreground = p.get("foreground");
        let color = if has_headline {
            p.get("muted-foreground")
        } else {
            p.get("foreground").opacity(0.85)
        };
        let base = div()
            .min_w(px(0.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(color);
        let user_id = row.sender_user_id.trim().to_string();
        let name = match row.data.get("managerUserDisplayName") {
            Some(Value::String(s)) => s.trim().to_string(),
            _ => row.sender_username.trim().to_string(),
        };
        let index = if name.is_empty() {
            None
        } else {
            body.find(&name)
        };
        match index {
            Some(i) if row.r#type == "group.invite" && model::is_user_id(&user_id) => {
                let (before, after) = (body[..i].to_string(), body[i + name.len()..].to_string());
                let title = name.clone();
                base.flex()
                    .flex_wrap()
                    .child(before)
                    .child(
                        div()
                            .id(SharedString::from(format!("nrow-manager-{}", row.id)))
                            .cursor_pointer()
                            .font_weight(FontWeight::MEDIUM)
                            .hover(move |s| s.text_color(foreground))
                            .child(name)
                            .on_click(move |_, window, cx| {
                                crate::entity::actions::open_user(
                                    (user_id.clone(), title.clone()),
                                    window,
                                    cx,
                                )
                            }),
                    )
                    .child(after)
                    .into_any_element()
            }
            _ => base
                .when(!translated, |el| el.line_clamp(2))
                .child(body.to_string())
                .into_any_element(),
        }
    }

    /// `NotificationGroupSummary` (page variant): the stacked avatars of the
    /// group's actors, a title, the newest time and a toggle.
    pub(super) fn render_group_summary(
        &self,
        rows: &[Rc<Row>],
        run_key: &str,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();
        let endpoint = self.session.read(cx).endpoint.clone();
        let unknown = t("view.notification.feed.unknown", cx).to_string();
        let views: Vec<model::View> = rows
            .iter()
            .map(|r| {
                model::to_view(r, &unknown, &endpoint, &|key, params| {
                    translate(key, params, cx)
                })
            })
            .collect();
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
        let type_label = {
            let label = t(&views[0].type_label_key, cx).to_string();
            if label == views[0].type_label_key {
                rows[0].r#type.clone()
            } else {
                label
            }
        };
        let has_unseen = views.iter().any(|v| v.unseen);
        let new_this_session = rows.iter().any(|r| self.session_unread.contains(&r.id));
        let prefs = date_prefs(self.session.read(cx));
        let time = format_clock(views[0].created_at.as_str(), &prefs, false);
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
            .id(SharedString::from(format!("ngroup-{run_key}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .rounded(px(8.))
            .px(px(8.))
            .py(px(10.))
            .cursor_pointer()
            .bg(surface.0)
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_center()
                            .self_start()
                            .w(px(8.))
                            .pt(px(6.))
                            .when(has_unseen, |el| {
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

    /// `NotificationGroupBranch` (page variant): the expanded rows with the
    /// tree line down their left side.
    pub(super) fn render_group_branch(
        &self,
        rows: &[Rc<Row>],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let border = theme(cx).palette().get("border");
        let last = rows.len().saturating_sub(1);
        let items: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let inner = self.render_row(row, true, cx);
                let mut wrap = div().relative().pl(px(40.));
                if i == last {
                    // The elbow: `h-7 w-3.5 rounded-bl-md border-b border-l`.
                    wrap = wrap.child(
                        div()
                            .absolute()
                            .top(px(0.))
                            .left(px(46.))
                            .h(px(28.))
                            .w(px(14.))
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
                                .left(px(46.))
                                .w(px(1.))
                                .bg(border),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(28.))
                                .left(px(46.))
                                .h(px(1.))
                                .w(px(14.))
                                .bg(border),
                        );
                }
                wrap.child(inner).into_any_element()
            })
            .collect();
        div().flex().flex_col().children(items).into_any_element()
    }
}
