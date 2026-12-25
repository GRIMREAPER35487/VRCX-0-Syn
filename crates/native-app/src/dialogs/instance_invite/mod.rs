//! The invite-to-instance dialog (`InstanceInviteDialog.tsx`): pick the
//! online friends (and yourself) to invite to a location. The picker is
//! `FriendMultiSelectList`: the chosen users as chips over a search field
//! and a list of the online and active friends, each with the favourite
//! group they are in. The invites go out only on the Invite button, after
//! the confirm.
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover
//! dialog, so the confirm draws above it. Opened by the world dialog's new
//! instance form; the launch dialog (`LaunchDialogHost`) opens it too once
//! that host is ported.

pub(crate) mod model;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, Focusable as _, FontWeight,
    KeyDownEvent, ScrollHandle, SharedString, Stateful, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode, ScrollbarThumbStyle};
use gpui_component::Sizable as _;
use serde_json::Value;
use vrcx_0_application::social::{
    InstanceInviteBatchInput, InstanceInviteBatchResult, InstanceInviteItemState,
};
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, radius_sm, text, theme};
use vrcx_0_runtime_host_desktop::local_data::WorldGetInput;

use self::model::{
    display_name_for_user, favorite_group_items, favorite_group_labels_by_user_id,
    friends_in_current_instance_ids, group_badge, normalize_id, option_matches,
    selectable_user_ids,
};
use super::chrome::{band, width_2xl};
use super::host;
use crate::entity::actions::{error_text, toast};
use crate::entity::location::Location;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::user::{
    image_url, person_icon, user_list_item_text, AvatarSize, UserStatusAvatar,
};
use crate::roster::Place;
use crate::session::Session;

const DIALOG: &str = "instance-invite";

/// `FriendMultiSelectList`'s `limit`.
const LIMIT: usize = 100;

/// The kit's `ScrollArea` on a handle the caller keeps, so the arrow keys
/// can scroll to the highlighted row. `handle.scroll_to_item(i + 1)` shows
/// `items[i]`. Size and border the result like a `ScrollArea`.
pub(super) fn tracked_list(
    viewport: Stateful<Div>,
    handle: &ScrollHandle,
    items: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let thumb = theme(cx).palette().get("border");
    div()
        .relative()
        .border_color(thumb)
        .child(
            viewport
                .smooth_scroll_y_with(handle, window, cx)
                .children(items),
        )
        .child(
            div().absolute().inset_0().child(
                Scrollbar::new(handle)
                    .axis(ScrollbarAxis::Vertical)
                    .mode(ScrollbarMode::Always)
                    .viewport_from_layout()
                    .styles(move |s| {
                        let t = move |t: ScrollbarThumbStyle| {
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
}

/// What the dialog invites to (`location`, `launchToken`, `worldName`,
/// `endpoint`).
#[derive(Clone, Debug, Default)]
pub struct InviteTarget {
    pub location: String,
    pub launch_token: String,
    pub world_name: String,
    pub endpoint: String,
}

/// Opens the dialog (`<InstanceInviteDialog open location=... />`).
pub fn open(session: &Entity<Session>, target: InviteTarget, window: &mut Window, cx: &mut App) {
    let query = vrcx_0_native_kit::input::input_state(
        &t("dialog.invite.action.search_online_friends", cx),
        "",
        window,
        cx,
    );
    let dialog = cx.new(|cx| InviteDialog::new(session.clone(), target, query, window, cx));
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog.clone(),
        host::DialogSpec::popover(width_2xl).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
    // `autoFocus`.
    let input = dialog.read(cx).query.clone();
    input.update(cx, |s, cx| s.focus(window, cx));
    InviteDialog::load_world_name(&dialog, cx);
    InviteDialog::load_players(&dialog, cx);
}

/// One row of the picker (`FriendMultiSelectOption`).
struct Choice {
    value: String,
    label: String,
    search: String,
    icon: String,
    badge: String,
}

struct InviteDialog {
    session: Entity<Session>,
    target: InviteTarget,
    /// `selectedUserIds`.
    selected: Vec<String>,
    sending: bool,
    /// `resolvedWorldName`.
    world_name: String,
    /// `gameState.currentLocationPlayerIds`, with the location they are for.
    players: Vec<String>,
    players_for: String,
    /// The last game log line and request those were read for.
    players_log_ms: f64,
    players_request: u64,
    query: Entity<InputState>,
    highlighted: Option<usize>,
    /// The friend list, scrolled to the highlight by the arrow keys.
    list_scroll: ScrollHandle,
    /// The chips and search field, scrolled to the field as it is used.
    chips_scroll: ScrollHandle,
    _query: Subscription,
    _session: Subscription,
}

impl InviteDialog {
    fn new(
        session: Entity<Session>,
        target: InviteTarget,
        query: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe_in(&query, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.highlighted = None;
                this.chips_scroll.scroll_to_bottom();
                cx.notify();
            }
        });
        let watch = cx.observe(&session, |this, _, cx| {
            let dialog = cx.entity();
            let wanted = this.live_location(cx);
            // Joins and leaves arrive as new game log lines.
            let log_ms = this.session.read(cx).status.last_game_log_ms;
            if wanted != this.players_for || (!wanted.is_empty() && log_ms != this.players_log_ms) {
                Self::load_players(&dialog, cx);
            }
            cx.notify();
        });
        let world_name = normalize_id(&target.world_name);
        Self {
            session,
            target,
            selected: Vec::new(),
            sending: false,
            world_name,
            players: Vec::new(),
            players_for: String::new(),
            players_log_ms: 0.,
            players_request: 0,
            query,
            highlighted: None,
            list_scroll: ScrollHandle::new(),
            chips_scroll: ScrollHandle::new(),
            _query: sub,
            _session: watch,
        }
    }

    /// The game's location while it runs (`gameState.currentLocation`).
    fn live_location(&self, cx: &App) -> String {
        let s = self.session.read(cx);
        if s.game_running {
            s.current_location.clone()
        } else {
            String::new()
        }
    }

    /// The effect that names the world when the caller gave no name.
    fn load_world_name(this: &Entity<Self>, cx: &mut App) {
        let (session, wanted) = {
            let d = this.read(cx);
            if !d.world_name.is_empty() {
                return;
            }
            (d.session.clone(), d.target.location.clone())
        };
        let world_id = Place::parse(&wanted).world_id;
        if world_id.is_empty() {
            return;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        let this = this.clone();
        cx.spawn(async move |cx| {
            let name = backend
                .call_async(move |h| async move {
                    let response = h
                        .local_data()
                        .world_get(WorldGetInput {
                            world_id,
                            force: false,
                            full: false,
                        })
                        .await
                        .ok()?;
                    let json: Value = serde_json::from_str(&response.data).ok()?;
                    json.get("name").and_then(Value::as_str).map(normalize_id)
                })
                .await
                .flatten();
            if let Some(name) = name {
                cx.update(|cx| {
                    this.update(cx, |d, cx| {
                        d.world_name = name;
                        cx.notify();
                    })
                });
            }
        })
        .detach();
    }

    /// `currentLocationPlayerIds`: the players of the game's instance.
    fn load_players(this: &Entity<Self>, cx: &mut App) {
        let (session, location) = {
            let d = this.read(cx);
            (d.session.clone(), d.live_location(cx))
        };
        let log_ms = session.read(cx).status.last_game_log_ms;
        let request = this.update(cx, |d, _| {
            d.players_for = location.clone();
            d.players_log_ms = log_ms;
            d.players_request += 1;
            d.players_request
        });
        if location.is_empty() {
            this.update(cx, |d, cx| {
                d.players.clear();
                cx.notify();
            });
            return;
        }
        let Some(backend) = session.read(cx).backend.clone() else {
            return;
        };
        let this = this.clone();
        cx.spawn(async move |cx| {
            let asked = location.clone();
            let ids = backend
                .call(move |h| {
                    h.current_player_list_snapshot(&asked)
                        .players
                        .into_iter()
                        .map(|p| p.user_id)
                        .collect::<Vec<_>>()
                })
                .await;
            if let Some(ids) = ids {
                cx.update(|cx| {
                    this.update(cx, |d, cx| {
                        if d.players_for == location && d.players_request == request {
                            d.players = ids;
                            cx.notify();
                        }
                    })
                });
            }
        })
        .detach();
    }

    /// `addUserIds`.
    fn add(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let mut changed = false;
        for id in ids {
            let id = normalize_id(id);
            if !id.is_empty() && !self.selected.contains(&id) {
                self.selected.push(id);
                changed = true;
            }
        }
        if changed {
            self.chips_scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    /// A pick or a chip's remove button.
    fn toggle(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected.iter().position(|v| v == id) {
            Some(pos) => {
                self.selected.remove(pos);
            }
            None => {
                self.selected.push(id.to_string());
                self.chips_scroll.scroll_to_bottom();
            }
        }
        // Base UI clears the search after a pick.
        self.query.update(cx, |s, cx| s.set_value("", window, cx));
        self.highlighted = None;
        cx.notify();
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected.retain(|v| v != id);
        cx.notify();
    }

    /// `inviteOptions`: the current user, then the online and active
    /// friends.
    fn choices(&self, cx: &App) -> Vec<Choice> {
        let s = self.session.read(cx);
        // The target's endpoint, else the session's.
        let endpoint = if self.target.endpoint.is_empty() {
            s.endpoint.as_str()
        } else {
            self.target.endpoint.as_str()
        };
        let labels = favorite_group_labels_by_user_id(&s.favorite_group_items, &s.roster);
        selectable_user_ids(&s.user_id, &s.roster)
            .into_iter()
            .map(|id| {
                let label = display_name_for_user(&id, &s.roster, &s.current_user);
                let icon = match s.roster.friends.get(&id) {
                    Some(f) => f.icon_url.clone(),
                    None if id == s.user_id.as_ref() => person_icon(&s.current_user).to_string(),
                    None => String::new(),
                };
                Choice {
                    search: format!("{label} {id}"),
                    badge: group_badge(labels.get(&id)),
                    icon: image_url(&icon, 64, endpoint),
                    label,
                    value: id,
                }
            })
            .collect()
    }

    /// `sendInvites`: checks, the confirm, then the batch.
    fn send(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let (target, selected, session, sending) = {
            let d = this.read(cx);
            (
                d.target.clone(),
                d.selected.clone(),
                d.session.clone(),
                d.sending,
            )
        };
        if sending {
            return;
        }
        let place = Place::parse(&target.location);
        let ids: Vec<String> = selected
            .iter()
            .map(|id| normalize_id(id))
            .filter(|id| !id.is_empty())
            .collect();
        if place.world_id.is_empty() || place.instance_id.is_empty() {
            let text = t(
                "dialog.invite.error.cannot_invite_location_is_not_a_concrete_instance",
                cx,
            );
            return toast(ToastKind::Error, text, cx);
        }
        if ids.is_empty() {
            let text = t(
                "dialog.invite.action.select_at_least_one_user_to_invite",
                cx,
            );
            return toast(ToastKind::Error, text, cx);
        }
        let key = if ids.len() == 1 {
            "dialog.instance_invite.dynamic.send_invite_to_value_user"
        } else {
            "dialog.instance_invite.dynamic.send_invites_to_value_users"
        };
        let options = Confirm {
            details: String::new(),
            title: t("dialog.instance_invite.modal.send_invite", cx).to_string(),
            description: t_with(key, &[("value", ids.len().to_string())], cx).to_string(),
            confirm_text: t("dialog.instance_invite.modal.invite", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: false,
        };
        let this = this.clone();
        confirm(
            options,
            move |ok, window, cx| {
                if !ok {
                    return;
                }
                let world_name = {
                    let d = this.read(cx);
                    [
                        d.world_name.clone(),
                        normalize_id(&target.world_name),
                        place.world_id.clone(),
                    ]
                    .into_iter()
                    .find(|n| !n.is_empty())
                    .unwrap_or_default()
                };
                let input = InstanceInviteBatchInput {
                    receiver_user_ids: ids,
                    location: if place.tag.is_empty() {
                        target.location.clone()
                    } else {
                        place.tag.clone()
                    },
                    short_name: if target.launch_token.is_empty() {
                        place.short_name.clone()
                    } else {
                        target.launch_token.clone()
                    },
                    world_name,
                };
                let Some(backend) = session.read(cx).backend.clone() else {
                    return;
                };
                this.update(cx, |d, cx| {
                    d.sending = true;
                    cx.notify();
                });
                let handle = window.window_handle();
                let this = this.clone();
                cx.spawn(async move |cx| {
                    let result = backend
                        .call_async(move |h| async move {
                            h.send_instance_invites_batch(input)
                                .await
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|| Err(String::new()));
                    cx.update(|cx| {
                        let close = Self::finish(&this, result, cx);
                        if close {
                            let _ =
                                handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                        }
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }

    /// What follows the batch: the toasts, the failed users left selected,
    /// and whether the dialog closes (every invite went out).
    fn finish(
        this: &Entity<Self>,
        result: Result<InstanceInviteBatchResult, String>,
        cx: &mut App,
    ) -> bool {
        this.update(cx, |d, cx| {
            d.sending = false;
            cx.notify();
        });
        let batch = match result {
            Ok(batch) => batch,
            Err(message) => {
                let text = error_text(
                    &message,
                    "dialog.instance_invite.toast.failed_to_send_invite",
                    cx,
                );
                toast(ToastKind::Error, text, cx);
                return false;
            }
        };
        let failed: Vec<(&str, &str)> = batch
            .items
            .iter()
            .filter(|i| i.state == InstanceInviteItemState::Failed)
            .map(|i| (i.receiver_user_id.as_str(), i.message.as_str()))
            .collect();
        if batch.succeeded > 0 {
            let text = if batch.succeeded == 1 {
                t("message.invite.sent", cx)
            } else {
                t_with(
                    "dialog.instance_invite.toast.sent_value_invites",
                    &[("value", batch.succeeded.to_string())],
                    cx,
                )
            };
            toast(ToastKind::Success, text, cx);
        }
        if failed.is_empty() {
            return true;
        }
        let failed_ids: Vec<String> = failed.iter().map(|(id, _)| id.to_string()).collect();
        this.update(cx, |d, cx| {
            d.selected.retain(|id| failed_ids.contains(id));
            cx.notify();
        });
        let text = if failed.len() == 1 {
            failed[0].1.to_string()
        } else {
            t_with(
                "dialog.instance_invite.toast.failed_to_send_value_invites",
                &[("value", failed.len().to_string())],
                cx,
            )
            .to_string()
        };
        toast(ToastKind::Error, text, cx);
        false
    }
}

/// `DialogFooter`: Cancel and `Invite (n)`.
fn footer(dialog: &Entity<InviteDialog>, cx: &App) -> AnyElement {
    let (sending, count) = {
        let d = dialog.read(cx);
        (d.sending, d.selected.len())
    };
    let send = dialog.clone();
    let label = if count > 0 {
        format!("{} ({count})", t("dialog.invite.invite", cx))
    } else {
        t("dialog.invite.invite", cx).to_string()
    };
    band(cx)
        .flex_wrap()
        .justify_end()
        .child(
            Button::new("invite-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(sending)
                .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
        )
        .child(
            Button::new("invite-send", label)
                .size(ButtonSize::Sm)
                .loading(sending)
                .disabled(sending || count == 0)
                .on_click(move |_, window, cx| InviteDialog::send(&send, window, cx)),
        )
        .into_any_element()
}

impl InviteDialog {
    /// The chip of a chosen user (`ComboboxChip`).
    fn chip(&self, this: &Entity<Self>, choice: &Choice, index: usize, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = this.clone();
        let id = choice.value.clone();
        let remove_label = format!("{} {}", t("common.actions.remove", cx), choice.label);
        let avatar = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(14.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.get("muted"))
            .child(
                RemoteImage::new(SharedString::from(choice.icon.clone()))
                    .size_hint(14.)
                    .rounded(7.)
                    .fallback(icon("user", 10., p.get("muted-foreground"))),
            );
        div()
            .flex()
            .flex_none()
            .h(px(21.))
            .max_w(px(192.))
            .items_center()
            .gap(px(6.))
            .pl(px(4.))
            .rounded(radius_sm())
            .bg(p.get("muted"))
            .text_color(p.get("foreground"))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(avatar)
            .child(div().min_w_0().truncate().child(choice.label.clone()))
            .child(
                div()
                    .id(("invite-chip-remove", index))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(21.))
                    .rounded(radius_md())
                    .opacity(0.5)
                    .cursor_pointer()
                    .hover(|s| s.opacity(1.))
                    .tooltip(vrcx_0_native_kit::components::title_tip(remove_label))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| d.remove(&id, cx));
                    })
                    .child(icon("x", 12., p.get("foreground"))),
            )
            .into_any_element()
    }

    /// One row of the list (`ComboboxPrimitive.Item`).
    fn row(
        &self,
        this: &Entity<Self>,
        choice: &Choice,
        pos: usize,
        selected: bool,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = this.clone();
        let id = choice.value.clone();
        let highlighted = self.highlighted == Some(pos);
        let checkbox = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded(px(4.))
            .border_1()
            .border_color(if selected {
                p.get("primary")
            } else {
                p.get("input")
            })
            .when(selected, |el| {
                el.bg(p.get("primary"))
                    .child(icon("check", 14., p.get("primary-foreground")))
            });
        let user = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(6.))
            .child(UserStatusAvatar::new(
                SharedString::from(choice.icon.clone()),
                AvatarSize::Lg,
            ))
            .child(user_list_item_text(
                choice.label.clone(),
                None,
                None,
                None,
                None,
                cx,
            ));
        div()
            .id(("invite-option", pos))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(radius_md())
            .pl(px(8.))
            .cursor_pointer()
            .when(highlighted, |el| el.bg(p.get("muted")))
            .hover(|s| s.bg(p.get("muted")))
            .child(checkbox)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .child(user)
                    .when(!choice.badge.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .max_w(px(128.))
                                .mr(px(6.))
                                .truncate()
                                .child(
                                    Badge::new(choice.badge.clone()).variant(BadgeVariant::Outline),
                                ),
                        )
                    }),
            )
            .on_click(move |_, window, cx| {
                this.update(cx, |d, cx| d.toggle(&id, window, cx));
            })
            .into_any_element()
    }

    /// `FriendMultiSelectList`.
    fn picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let mut items = self.choices(cx);
        // A chosen id the options do not offer shows as its id.
        for id in &self.selected {
            if !items.iter().any(|c| &c.value == id) {
                items.push(Choice {
                    value: id.clone(),
                    label: id.clone(),
                    search: id.to_lowercase(),
                    icon: String::new(),
                    badge: String::new(),
                });
            }
        }
        let query = self.query.read(cx).value().to_string();
        let matched: Vec<usize> = (0..items.len())
            .filter(|&i| option_matches(&items[i].search, &query))
            .collect();
        let shown: Vec<usize> = matched.iter().copied().take(LIMIT).collect();
        let hidden = matched.len() - shown.len();
        let selected = self.selected.clone();

        let focused = self.query.read(cx).focus_handle(cx).is_focused(window);
        let chips: Vec<AnyElement> = selected
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                items
                    .iter()
                    .find(|c| &c.value == id)
                    .map(|c| self.chip(&this, c, i, cx))
            })
            .collect();
        let dark = theme(cx).is_dark();
        let field = div()
            .id("instance-invite-chips")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .w_full()
            .min_h(px(30.))
            .max_h(px(96.))
            .overflow_y_scroll()
            .track_scroll(&self.chips_scroll)
            .px(px(if selected.is_empty() { 9. } else { 3. }))
            .py(px(3.))
            .rounded(radius_lg())
            .border_1()
            .border_color(if focused {
                p.get("ring")
            } else {
                p.get("input")
            })
            .when(dark, |el| el.bg(p.alpha("input", 30.)))
            .when(self.sending, |el| el.opacity(0.5))
            .text_size(px(text::SM))
            .children(chips)
            .child(
                div()
                    .flex_grow_1()
                    .flex_basis(px(64.))
                    .min_w(px(64.))
                    .overflow_hidden()
                    .child(
                        Input::new(&self.query)
                            .appearance(false)
                            .with_size(gpui_component::Size::XSmall)
                            .disabled(self.sending)
                            .text_size(px(text::SM)),
                    ),
            );

        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(pos, &i)| {
                self.row(
                    &this,
                    &items[i],
                    pos,
                    selected.contains(&items[i].value),
                    cx,
                )
            })
            .collect();
        let mut items_shown: Vec<AnyElement> = if rows.is_empty() {
            vec![Empty::new(t("dialog.invite.empty.no_online_friends", cx))
                .description(t(
                    "dialog.invite.empty.no_selectable_online_friends_match_the_current_search",
                    cx,
                ))
                .min_h(px(128.))
                .into_any_element()]
        } else {
            rows
        };
        if hidden > 0 {
            items_shown.push(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t_count(
                        "common.picker.more_not_shown",
                        hidden as i64,
                        &[("count", hidden.to_string())],
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        let viewport = div()
            .id("invite-list")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .pr(px(8.));
        let list = tracked_list(viewport, &self.list_scroll, items_shown, window, cx)
            .h(px(256.))
            .rounded(radius_md())
            .border_1();

        let shown_ids: Vec<String> = shown.iter().map(|&i| items[i].value.clone()).collect();
        div()
            .id("invite-picker")
            .flex()
            .flex_col()
            .gap(px(8.))
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                let n = shown_ids.len();
                match ev.keystroke.key.as_str() {
                    "down" | "up" if n > 0 => {
                        let down = ev.keystroke.key == "down";
                        this.update(cx, |d, cx| {
                            let next = match (d.highlighted, down) {
                                (None, true) => 0,
                                (None, false) => n - 1,
                                (Some(i), true) => (i + 1) % n,
                                (Some(i), false) => (i + n - 1) % n,
                            };
                            d.highlighted = Some(next);
                            // The smooth-scroll canvas is child 0.
                            d.list_scroll.scroll_to_item(next + 1);
                            cx.notify();
                        });
                    }
                    "enter" => {
                        let pick = this
                            .read(cx)
                            .highlighted
                            .and_then(|h| shown_ids.get(h).cloned());
                        match pick {
                            Some(id) => this.update(cx, |d, cx| d.toggle(&id, window, cx)),
                            None => return,
                        }
                    }
                    "backspace" => {
                        let last = {
                            let d = this.read(cx);
                            d.query
                                .read(cx)
                                .value()
                                .is_empty()
                                .then(|| d.selected.last().cloned())
                                .flatten()
                        };
                        match last {
                            Some(id) => this.update(cx, |d, cx| d.remove(&id, cx)),
                            None => return,
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(field)
            .child(list)
            .into_any_element()
    }
}

impl Render for InviteDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let sending = self.sending;
        let (remote, local, friends_here, me) = {
            let s = self.session.read(cx);
            let (remote, local) = favorite_group_items(&s.favorite_group_items, &s.roster);
            (
                remote,
                local,
                friends_in_current_instance_ids(&self.players, &s.roster),
                s.user_id.to_string(),
            )
        };

        let add_self = {
            let (this, me) = (this.clone(), me);
            Button::new("invite-add-self", t("dialog.invite.add_self", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("user")
                .disabled(me.is_empty() || sending)
                .on_click(move |_, _, cx| {
                    if !me.is_empty() {
                        this.update(cx, |d, cx| d.add(std::slice::from_ref(&me), cx));
                    }
                })
        };
        let add_here = {
            let (this, ids) = (this.clone(), friends_here.clone());
            Button::new(
                "invite-add-instance",
                t("dialog.invite.add_friends_in_instance", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("users")
            .disabled(friends_here.is_empty() || sending)
            .on_click(move |_, _, cx| this.update(cx, |d, cx| d.add(&ids, cx)))
        };
        let group_item = |label: String, ids: Vec<String>| -> MenuEntry {
            let this = this.clone();
            MenuItem::new(label)
                .on_select(move |_, cx| this.update(cx, |d, cx| d.add(&ids, cx)))
                .into()
        };
        let mut entries: Vec<MenuEntry> = Vec::new();
        for g in &remote {
            entries.push(group_item(g.label.clone(), g.user_ids.clone()));
        }
        if !remote.is_empty() && !local.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        for g in &local {
            entries.push(group_item(g.label.clone(), g.user_ids.clone()));
        }
        let favorites = DropdownMenu::new(
            "invite-add-favorites",
            Button::new(
                "invite-add-favorites-trigger",
                t("dialog.invite.add_favorite_friends", cx),
            )
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("plus")
            .disabled(sending || (remote.is_empty() && local.is_empty())),
        )
        .entries(entries)
        .align(Align::Start)
        .width(224.);

        let location = Location::new(
            "invite-location",
            self.target.location.clone(),
            &self.session,
        )
        .link(false);
        let picker = self.picker(window, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("dialog.invite.invite", cx)),
                    )
                    .child(field_description(
                        t(
                            "dialog.invite.description.choose_online_friends_to_invite_to_this_instance",
                            cx,
                        ),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .p(px(12.))
                            .rounded(radius_md())
                            .border_1()
                            .border_color(p.get("border"))
                            .bg(p.alpha("muted", 30.))
                            .text_size(px(text::SM))
                            .child(location),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(add_self)
                            .child(add_here)
                            .child(favorites),
                    )
                    .child(picker),
            )
    }
}
