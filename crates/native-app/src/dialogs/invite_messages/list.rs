//! `InviteMessageList`: the message templates of one type as rows to pick
//! or to edit in place (a textarea, the translator and Save).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{div, prelude::*, App, Context, Entity, Focusable as _, Subscription, Window};
use gpui_component::input::{InputEvent, TextareaState};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::TimeUnitLabels;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::text_area;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::messages::InviteMessages;
use super::model::{cooldown_label, js_length, InviteMessageRow, MESSAGE_MAX_LENGTH};
use super::translator::{Translator, TranslatorProps};
use crate::entity::actions::{error_text, toast};
use crate::entity::format::over_limit;
use crate::session::Session;

/// The time units in the app's language (`getTimeUnitLabels`).
fn unit_labels(cx: &App) -> TimeUnitLabels {
    let unit = |name: &str| t(&format!("common.time_units.{name}"), cx).to_string();
    TimeUnitLabels {
        y: unit("y"),
        d: unit("d"),
        h: unit("h"),
        m: unit("m"),
        s: unit("s"),
    }
}

type SelectFn = Rc<dyn Fn(&InviteMessageRow, &mut Window, &mut App)>;
type SavedFn = Rc<dyn Fn(&InviteMessageRow, &mut App)>;

/// `InviteMessageListProps`; the parts that change after the list exists
/// are cells the owner sets before it draws.
pub(crate) struct ListProps {
    /// `allowEdit`.
    pub allow_edit: bool,
    /// `compact`.
    pub compact: bool,
    /// `disabled`.
    pub disabled: Cell<bool>,
    /// `selectedSlot`.
    pub selected_slot: Cell<Option<i64>>,
    /// `onSelect`: rows pick instead of edit.
    pub on_select: Option<SelectFn>,
    /// `onSaved`.
    pub on_saved: Option<SavedFn>,
}

impl ListProps {
    pub fn new() -> Self {
        Self {
            allow_edit: false,
            compact: false,
            disabled: Cell::new(false),
            selected_slot: Cell::new(None),
            on_select: None,
            on_saved: None,
        }
    }
}

pub(crate) struct InviteList {
    messages: Entity<InviteMessages>,
    props: Rc<ListProps>,
    editing: Option<i64>,
    draft: Entity<TextareaState>,
    translator: Entity<Translator>,
    translator_props: Rc<TranslatorProps>,
    saving: bool,
    edit_error: String,
    _subscriptions: Vec<Subscription>,
}

impl InviteList {
    pub fn new(
        session: &Entity<Session>,
        messages: &Entity<InviteMessages>,
        props: Rc<ListProps>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6));
        let translator_props = Rc::new(TranslatorProps::default());
        let translator = {
            let (session, draft, tprops) =
                (session.clone(), draft.clone(), translator_props.clone());
            cx.new(|cx| Translator::new(&session, &draft, MESSAGE_MAX_LENGTH, tprops, cx))
        };
        // `maxLength={64}`: the field refuses longer text.
        let limit = cx.subscribe_in(
            &draft,
            window,
            |_: &mut InviteList, draft, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = draft.read(cx).value().to_string();
                    if let Some(cut) = over_limit(&value, MESSAGE_MAX_LENGTH) {
                        draft.update(cx, |d, cx| d.set_value(cut, window, cx));
                    }
                    cx.notify();
                }
            },
        );
        let observe = cx.observe(messages, |_, _, cx| cx.notify());
        Self {
            messages: messages.clone(),
            props,
            editing: None,
            draft,
            translator,
            translator_props,
            saving: false,
            edit_error: String::new(),
            _subscriptions: vec![limit, observe],
        }
    }

    /// `beginEdit`.
    fn begin_edit(&mut self, row: &InviteMessageRow, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.messages.read(cx).now_ms;
        if !cooldown_label(row.updated_at.as_ref(), now, &unit_labels(cx)).is_empty() {
            toast(
                ToastKind::Warning,
                t(
                    "dialog.invite_message.error.this_message_template_is_on_cooldown_and_cannot_be_edited_yet",
                    cx,
                ),
                cx,
            );
            return;
        }
        self.editing = Some(row.slot);
        let message = row.message.clone();
        self.draft
            .update(cx, |d, cx| d.set_value(message, window, cx));
        self.edit_error.clear();
        let focus = self.draft.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// `saveEdit`.
    fn save_edit(&mut self, row: &InviteMessageRow, cx: &mut Context<Self>) {
        let draft = self.draft.read(cx).value().to_string();
        self.saving = true;
        self.edit_error.clear();
        cx.notify();
        let (list, row_for_done) = (cx.entity(), row.clone());
        let on_saved = self.props.on_saved.clone();
        self.messages.update(cx, |messages, cx| {
            let saved = draft.clone();
            messages.save(
                row,
                draft,
                move |result, cx| {
                    list.update(cx, |this, cx| {
                        this.saving = false;
                        match result {
                            Ok(()) => {
                                this.editing = None;
                                toast(
                                    ToastKind::Success,
                                    t("message.invite.message_updated", cx),
                                    cx,
                                );
                                if let Some(on_saved) = on_saved {
                                    let mut row = row_for_done;
                                    row.message = saved;
                                    on_saved(&row, cx);
                                }
                            }
                            Err(message) => {
                                this.edit_error = error_text(
                                    &message,
                                    "dialog.edit_invite_messages.error.failed_to_update_template",
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                },
                cx,
            );
        });
    }
}

/// `Alert variant="destructive"` with only an `AlertDescription`.
pub(crate) fn error_alert(message: impl Into<gpui::SharedString>, cx: &App) -> gpui::AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_size(px(text::SM))
        .text_color(p.get("destructive/90"))
        .child(message.into())
        .into_any_element()
}

fn centered(content: impl IntoElement, cx: &App) -> gpui::AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(96.))
        .text_size(px(text::SM))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(content)
        .into_any_element()
}

impl Render for InviteList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.translator_props.disabled.set(self.saving);
        self.messages.update(cx, |m, cx| m.follow(cx));
        let (rows, loading, error, now) = {
            let m = self.messages.read(cx);
            (m.rows.clone(), m.loading, m.error.clone(), m.now_ms)
        };
        if !error.is_empty() {
            return error_alert(error, cx);
        }
        if loading && rows.is_empty() {
            return centered(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("invite-list-loading", cx))
                    .child(t("common.loading", cx)),
                cx,
            );
        }
        if rows.is_empty() {
            return centered(t("common.no_data", cx), cx);
        }
        let p = theme(cx).palette().clone();
        let props = self.props.clone();
        let list = cx.entity();
        let mut container = div().flex().flex_col().w_full();
        if props.compact {
            container = container.gap(px(2.));
        } else {
            container = container
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"));
        }
        let count = rows.len();
        let mut children = Vec::with_capacity(count);
        for (index, row) in rows.iter().enumerate() {
            let separated = !props.compact && index > 0;
            let item = if self.editing == Some(row.slot) {
                self.edit_row(row, window, cx)
            } else {
                self.view_row(row, now, &list, window, cx)
            };
            children.push(
                div()
                    .when(separated, |el| {
                        el.border_t_1().border_color(p.get("border"))
                    })
                    .child(item),
            );
        }
        container.children(children).into_any_element()
    }
}

impl InviteList {
    fn slot_label(&self, slot: i64, cx: &App) -> gpui::Div {
        div()
            .w(px(20.))
            .flex_none()
            .text_right()
            .font_family(vrcx_0_native_kit::extras::MONO)
            .text_size(px(text::XS))
            .text_color(theme(cx).palette().get("muted-foreground"))
            .child(slot.to_string())
    }

    /// The row being edited (`bg-muted/40 px-3 py-2.5`).
    fn edit_row(
        &self,
        row: &InviteMessageRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = theme(cx).palette().clone();
        let saving = self.saving;
        let list = cx.entity();
        let (cancel, save) = (list.clone(), list);
        let save_row = row.clone();
        let length = js_length(&self.draft.read(cx).value());
        div()
            .flex()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .bg(p.alpha("muted", 40.))
            .child(self.slot_label(row.slot, cx).pt(px(8.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        div()
                            .opacity(if saving { 0.5 } else { 1. })
                            .child(text_area(&self.draft, window, cx)),
                    )
                    .children((!self.edit_error.is_empty()).then(|| {
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("destructive"))
                            .child(self.edit_error.clone())
                    }))
                    .child(self.translator.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(format!("{length}/{MESSAGE_MAX_LENGTH}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(
                                        Button::new(
                                            ("invite-edit-cancel", row.slot as usize),
                                            t("common.actions.cancel", cx),
                                        )
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .disabled(saving)
                                        .on_click(
                                            move |_, _, cx| {
                                                cancel.update(cx, |this, cx| {
                                                    this.editing = None;
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(
                                            ("invite-edit-save", row.slot as usize),
                                            t("dialog.edit_invite_message.save", cx),
                                        )
                                        .size(ButtonSize::Sm)
                                        .loading(saving)
                                        .disabled(saving)
                                        .on_click(
                                            move |_, _, cx| {
                                                let row = save_row.clone();
                                                save.update(cx, |this, cx| {
                                                    this.save_edit(&row, cx)
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// A row to pick or to open for editing.
    fn view_row(
        &self,
        row: &InviteMessageRow,
        now: f64,
        list: &Entity<InviteList>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = theme(cx).palette().clone();
        let props = &self.props;
        let slot = row.slot;
        let id = slot.max(0) as usize;
        let group = gpui::SharedString::from(format!("invite-row-{slot}"));
        let cooldown = cooldown_label(row.updated_at.as_ref(), now, &unit_labels(cx));
        let selected = props.selected_slot.get() == Some(slot);
        let disabled = props.disabled.get();
        let clickable = !disabled && (props.on_select.is_some() || props.allow_edit);
        let message = if row.message.is_empty() {
            "-".to_string()
        } else {
            row.message.clone()
        };
        let hover = p.alpha("accent", 50.);
        let click_row = row.clone();
        let click_list = list.clone();
        let on_select = props.on_select.clone();
        let body = div()
            .id(("invite-row-body", id))
            .flex()
            .flex_1()
            .min_w_0()
            .items_start()
            .gap(px(12.))
            .py(px(2.))
            .when(clickable, |el| {
                el.cursor_pointer()
                    .on_click(move |_, window, cx| match &on_select {
                        Some(on_select) => on_select(&click_row, window, cx),
                        None => {
                            let row = click_row.clone();
                            click_list.update(cx, |this, cx| this.begin_edit(&row, window, cx));
                        }
                    })
            })
            .child(self.slot_label(slot, cx).pt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(text::SM))
                    .child(message),
            );
        let trailing = if !cooldown.is_empty() {
            Some(
                hint_tooltip(
                    ("invite-row-cooldown", id),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(24.))
                        .flex_none()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(icon("clock", 14., p.get("muted-foreground")))
                        .child(cooldown),
                    t("table.profile.invite_messages.cool_down", cx),
                )
                .into_any_element(),
            )
        } else if props.allow_edit {
            let edit_row = row.clone();
            let edit_list = list.clone();
            let label = t_with(
                "dialog.invite_message.dynamic.edit_slot_value",
                &[("value", slot.to_string())],
                cx,
            );
            let button = Button::new(("invite-row-edit", id), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXsMd)
                .icon("pencil")
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    let row = edit_row.clone();
                    edit_list.update(cx, |this, cx| this.begin_edit(&row, window, cx));
                });
            Some(
                div()
                    .flex_none()
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .child(hint_tooltip(("invite-row-edit-tip", id), button, label))
                    .into_any_element(),
            )
        } else {
            None
        };
        div()
            .id(("invite-row", id))
            .group(group)
            .flex()
            .items_start()
            .gap(px(8.))
            .map(|el| {
                if props.compact {
                    el.rounded(radius_md()).px(px(8.)).py(px(6.))
                } else {
                    el.px(px(12.)).py(px(8.))
                }
            })
            .when(selected, |el| el.bg(p.get("accent")))
            .when(!selected, |el| el.hover(move |s| s.bg(hover)))
            .child(body)
            .children(trailing)
            .when(props.on_select.is_some(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .w(px(16.))
                        .h(px(24.))
                        .children(selected.then(|| icon("check", 16., p.get("foreground")))),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::format::over_limit;

    #[test]
    fn the_draft_is_cut_to_the_limit_in_utf16_units() {
        assert_eq!(over_limit("abcdef", 4).as_deref(), Some("abcd"));
        assert_eq!(over_limit("ab", 4), None);
        assert_eq!(over_limit("abcd", 4), None);
        // An astral character takes two units and is not split.
        assert_eq!(over_limit("ab😀c", 3).as_deref(), Some("ab"));
        assert_eq!(over_limit("ab😀c", 4).as_deref(), Some("ab😀"));
    }
}
