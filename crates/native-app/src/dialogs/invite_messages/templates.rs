//! `InviteMessageTemplatesDialog`: edit the invite message templates, one
//! tab per message type (`edit-invite-messages` in the tools).

use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Entity, Window};
use vrcx_0_contracts::vrchat_requests::InviteMessageType;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::list::{InviteList, ListProps};
use super::messages::InviteMessages;
use super::model::INVITE_MESSAGE_TYPES;
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "invite-message-templates";

/// `sm:max-w-xl`.
fn width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    576f32.min(f32::from(viewport.width) - 32.)
}

/// The room the list gets in a `max-h-[85vh]` dialog: the viewport's 85%
/// less the header, tabs and padding.
pub(super) fn list_max_height(window: &Window, extra: f32) -> f32 {
    (css(window.viewport_size().height) * 0.85 - extra).max(120.)
}

/// `RefreshButton`: `absolute top-2 right-10`, beside the close button.
pub(super) fn refresh_button(messages: &Entity<InviteMessages>, cx: &App) -> impl IntoElement {
    let loading = messages.read(cx).loading;
    let messages = messages.clone();
    div()
        .absolute()
        .top(px(0.))
        .right(px(24.))
        .child(hint_tooltip(
            "invite-refresh-tip",
            Button::new("invite-refresh", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("refresh-ccw")
                .disabled(loading)
                .on_click(move |_, _, cx| messages.update(cx, |m, cx| m.reload(cx))),
            t("common.actions.refresh", cx),
        ))
}

struct TemplatesDialog {
    session: Entity<Session>,
    active: usize,
    messages: Entity<InviteMessages>,
    list: Entity<InviteList>,
}

impl TemplatesDialog {
    /// `InviteMessageTemplatesTab`, keyed by its type: a new type loads
    /// again.
    fn mount(
        session: &Entity<Session>,
        message_type: InviteMessageType,
        window: &mut Window,
        cx: &mut App,
    ) -> (Entity<InviteMessages>, Entity<InviteList>) {
        let messages = {
            let session = session.clone();
            cx.new(|cx| InviteMessages::new(&session, message_type, cx))
        };
        let mut props = ListProps::new();
        props.allow_edit = true;
        let props = Rc::new(props);
        let list = {
            let (session, messages) = (session.clone(), messages.clone());
            cx.new(|cx| InviteList::new(&session, &messages, props, window, cx))
        };
        (messages, list)
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active || index >= INVITE_MESSAGE_TYPES.len() {
            return;
        }
        self.active = index;
        let (messages, list) =
            Self::mount(&self.session, INVITE_MESSAGE_TYPES[index].0, window, cx);
        self.messages = messages;
        self.list = list;
        cx.notify();
    }
}

impl Render for TemplatesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let labels: Vec<_> = INVITE_MESSAGE_TYPES
            .iter()
            .map(|(_, key)| t(key, cx))
            .collect();
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pr(px(48.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.get("foreground"))
                            .child(t("dialog.edit_invite_messages.header", cx)),
                    )
                    .child(field_description(
                        t("dialog.edit_send_invite_message.description", cx),
                        cx,
                    )),
            )
            .child(refresh_button(&self.messages, cx))
            .child(
                div().flex().child(
                    Tabs::new("invite-templates-tabs", labels)
                        .selected(self.active)
                        .on_select(move |index, window, cx| {
                            this.update(cx, |this, cx| this.select(index, window, cx));
                        }),
                ),
            )
            .child(
                ScrollArea::new("invite-templates-list")
                    .max_h(px(list_max_height(window, 230.)))
                    .child(self.list.clone()),
            )
    }
}

/// Opens the dialog.
pub(super) fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    open_with(session, |_| {}, window, cx);
}

/// Opens the dialog; `on_close` runs when it closes (the picker reloads its
/// templates then).
pub(crate) fn open_with(
    session: &Entity<Session>,
    on_close: impl FnOnce(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (messages, list) = TemplatesDialog::mount(session, InviteMessageType::Message, window, cx);
    let dialog = cx.new(|_| TemplatesDialog {
        session: session.clone(),
        active: 0,
        messages,
        list,
    });
    let mut spec = host::DialogSpec::popover(width);
    spec.on_close = Some(Box::new(move |_, cx| on_close(cx)));
    host::open(DIALOG, dialog, spec, window, cx);
}
