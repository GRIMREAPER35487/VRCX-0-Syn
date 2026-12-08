//! `InviteMessagePicker`: a button that opens a popover to choose one of
//! the invite message templates by slot (or none), with a shortcut to the
//! dialog that edits them.
//!
//! Reusable: `pub(crate)` so the user dialog and the notifications can put
//! it in their forms. Create it with [`InviteMessagePicker::new`], draw the
//! entity as a child, and read the choice back through `on_change` (or
//! [`InviteMessagePicker::value`]).

use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Entity, Window};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::list::{InviteList, ListProps};
use super::messages::InviteMessages;
use super::templates;
use crate::session::Session;

type Changed = Rc<dyn Fn(Option<i64>, &mut Window, &mut App)>;

/// `w-80`.
const POPOVER_WIDTH: f32 = 320.;
/// `max-h-72`.
const LIST_MAX_HEIGHT: f32 = 288.;

pub(crate) struct InviteMessagePicker {
    session: Entity<Session>,
    messages: Entity<InviteMessages>,
    list: Entity<InviteList>,
    list_props: Rc<ListProps>,
    value: Option<i64>,
    disabled: bool,
    on_change: Changed,
}

impl InviteMessagePicker {
    /// `message_type` defaults to `Message` in the web; `value` is the
    /// chosen slot (`None` for no message).
    pub fn new(
        session: &Entity<Session>,
        message_type: InviteMessageType,
        value: Option<i64>,
        on_change: impl Fn(Option<i64>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let messages = {
            let session = session.clone();
            cx.new(|cx| InviteMessages::new(&session, message_type, cx))
        };
        let on_change: Changed = Rc::new(on_change);
        let this = cx.weak_entity();
        let mut props = ListProps::new();
        props.compact = true;
        props.on_select = Some(Rc::new(move |row, window, cx| {
            let slot = row.slot;
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.pick(Some(slot), window, cx));
            }
        }));
        let list_props = Rc::new(props);
        let list = {
            let (session, messages, props) =
                (session.clone(), messages.clone(), list_props.clone());
            cx.new(|cx| InviteList::new(&session, &messages, props, window, cx))
        };
        cx.observe(&messages, |_, _, cx| cx.notify()).detach();
        Self {
            session: session.clone(),
            messages,
            list,
            list_props,
            value,
            disabled: false,
            on_change,
        }
    }

    /// The chosen slot.
    #[allow(dead_code)]
    pub fn value(&self) -> Option<i64> {
        self.value
    }

    /// Sets the chosen slot from outside (a controlled `value`).
    #[allow(dead_code)]
    pub fn set_value(&mut self, value: Option<i64>, cx: &mut Context<Self>) {
        self.value = value;
        cx.notify();
    }

    /// `disabled`.
    #[allow(dead_code)]
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    /// Reloads the templates.
    #[allow(dead_code)]
    pub fn reload(&self, cx: &mut App) {
        self.messages.update(cx, |m, cx| m.reload(cx));
    }

    /// `pick`: sets the value and tells the owner.
    fn pick(&mut self, slot: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        self.value = slot;
        let on_change = self.on_change.clone();
        on_change(slot, window, cx);
        cx.notify();
    }
}

impl Render for InviteMessagePicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.value;
        self.list_props.selected_slot.set(value);
        let selected_message = value.and_then(|slot| {
            self.messages
                .read(cx)
                .rows
                .iter()
                .find(|r| r.slot == slot)
                .map(|r| r.message.clone())
        });
        let label = match (value, selected_message) {
            (None, _) => t("dialog.invite_message.no_message", cx).to_string(),
            (Some(_), Some(message)) if !message.is_empty() => message,
            (Some(slot), _) => t_with(
                "dialog.invite_message.slot_value",
                &[("value", slot.to_string())],
                cx,
            )
            .to_string(),
        };
        let trigger_label = match value {
            Some(slot) => format!("{label} #{slot}"),
            None => label,
        };
        let trigger = Button::new("invite-picker-trigger", trigger_label)
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon_end("chevron-down")
            .disabled(self.disabled);

        let this = cx.entity();
        let list = self.list.clone();
        let session = self.session.clone();
        let messages = self.messages.clone();
        let none_selected = value.is_none();
        let none_label = t("dialog.invite_message.no_message", cx);
        let manage_label = t("dialog.edit_invite_messages.header", cx);
        Popover::new("invite-picker", trigger)
            .width(POPOVER_WIDTH)
            .flush()
            .align(Align::End)
            .content(move |close, _, cx| {
                let p = theme(cx).palette().clone();
                let hover = p.alpha("accent", 50.);
                let none_row = {
                    let (this, close) = (this.clone(), close.clone());
                    div()
                        .id("invite-picker-none")
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(8.))
                        .py(px(8.))
                        .rounded(radius_md())
                        .text_size(px(text::SM))
                        .cursor_pointer()
                        .when(none_selected, |el| el.bg(p.get("accent")))
                        .when(!none_selected, |el| el.hover(move |s| s.bg(hover)))
                        .on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| this.pick(None, window, cx));
                            close(window, cx);
                        })
                        .child(div().w(px(20.)).flex_none())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(p.get("muted-foreground"))
                                .child(none_label),
                        )
                        .child(div().flex().items_center().flex_none().w(px(16.)).children(
                            none_selected.then(|| icon("check", 16., p.get("foreground"))),
                        ))
                };
                let manage = {
                    let (session, messages, close) =
                        (session.clone(), messages.clone(), close.clone());
                    Button::new("invite-picker-manage", manage_label)
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .icon("settings")
                        .text_color(p.get("muted-foreground"))
                        .on_click(move |_, window, cx| {
                            close(window, cx);
                            // Closing the editor reloads the templates.
                            let messages = messages.clone();
                            templates::open_with(
                                &session,
                                move |cx| messages.update(cx, |m, cx| m.reload(cx)),
                                window,
                                cx,
                            );
                        })
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(4.))
                    .child(none_row)
                    .child(
                        ScrollArea::new("invite-picker-list")
                            .max_h(px(LIST_MAX_HEIGHT))
                            .child(list.clone()),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .border_t_1()
                            .border_color(p.get("border"))
                            .child(div().flex().child(manage)),
                    )
            })
    }
}
