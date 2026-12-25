//! `SessionSidebar.tsx`: the new chat button and the sessions by day, each
//! row with a hover menu (pin, rename, delete) and an inline title editor.

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::logic::{group_sessions, today_start_ms};
use super::store::SessionSummary;
use super::AssistantDialog;

/// The title field's `maxLength`.
const TITLE_LIMIT: usize = 80;

/// A row's title being edited.
pub(crate) struct Renaming {
    session_id: String,
    pub(super) input: gpui::Entity<InputState>,
    _subscription: Subscription,
}

impl AssistantDialog {
    /// `SessionTitleEditor` (`onDone`): a title that differs is saved.
    pub(super) fn finish_rename(
        &mut self,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        if save {
            let title = renaming.input.read(cx).value().to_string();
            let unchanged = self
                .store
                .sessions
                .iter()
                .find(|s| s.id == renaming.session_id)
                .is_none_or(|s| s.title == title.trim());
            if !unchanged {
                self.rename_session(renaming.session_id, title, window, cx);
            }
        }
        cx.notify();
    }

    fn start_rename(
        &mut self,
        session: &SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = input_state("", &session.title, window, cx);
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                // An Enter that ends an IME composition is not a commit.
                InputEvent::PressEnter { .. } if input.read(cx).is_composing() => {}
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.finish_rename(true, window, cx)
                }
                InputEvent::Change => {
                    let value = input.read(cx).value().to_string();
                    if value.chars().count() > TITLE_LIMIT {
                        let cut: String = value.chars().take(TITLE_LIMIT).collect();
                        input.update(cx, |i, cx| i.set_value(cut, window, cx));
                    }
                }
                _ => {}
            },
        );
        input.update(cx, |i, cx| i.focus(window, cx));
        self.renaming = Some(Renaming {
            session_id: session.id.clone(),
            input,
            _subscription: subscription,
        });
        self.row_menu = None;
        cx.notify();
    }

    pub(super) fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let groups = group_sessions(&self.store.sessions, today_start_ms());
        let mut body: Vec<AnyElement> = Vec::new();
        if self.store.sessions.is_empty() {
            body.push(
                div()
                    .px(px(8.))
                    .py(px(16.))
                    .text_center()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t("assistant.sessions_empty", cx))
                    .into_any_element(),
            );
        }
        let sessions: Vec<(String, Vec<SessionSummary>)> = groups
            .into_iter()
            .map(|(key, rows)| {
                (
                    key.label_key().to_string(),
                    rows.into_iter().cloned().collect(),
                )
            })
            .collect();
        for (label_key, rows) in sessions {
            let mut group = div().flex().flex_col().gap(px(2.)).child(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .text_size(px(text::XS))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.alpha("muted-foreground", 70.))
                    .child(t(&label_key, cx)),
            );
            for session in rows {
                group = group.child(self.session_row(&session, window, cx));
            }
            body.push(group.into_any_element());
        }
        let new_chat = Button::new("assistant-new-chat", t("assistant.new_chat", cx))
            .icon("plus")
            .variant(ButtonVariant::Ghost)
            .text_color(muted)
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |d, cx| d.start_new_session(window, cx));
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .p(px(8.))
                    .child(div().w_full().flex().justify_start().child(new_chat)),
            )
            .child(
                ScrollArea::new("assistant-sessions")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .p(px(8.))
                            .pt_0()
                            .children(body),
                    ),
            )
            .into_any_element()
    }

    fn session_row(
        &mut self,
        session: &SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.weak_entity();
        let active = self.store.active.as_deref() == Some(session.id.as_str());
        let editing = self
            .renaming
            .as_ref()
            .filter(|r| r.session_id == session.id)
            .map(|r| r.input.clone());
        let menu_open = self.row_menu.as_deref() == Some(session.id.as_str());
        let title: SharedString = if session.title.is_empty() {
            t("assistant.untitled", cx)
        } else {
            session.title.clone().into()
        };
        let group = SharedString::from(format!("session-row-{}", session.id));
        let selected = active || editing.is_some();
        let mut row = div()
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(radius_lg())
            .text_size(px(text::SM))
            .when(selected, |el| {
                el.bg(p.get("state-pressed-surface"))
                    .text_color(p.get("foreground"))
            })
            .when(!selected, |el| {
                el.text_color(p.get("muted-foreground")).hover(|s| {
                    s.bg(p.get("state-hover-surface"))
                        .text_color(p.get("foreground"))
                })
            });
        row = match editing {
            Some(input) => row.child(div().flex_1().min_w_0().px(px(4.)).py(px(2.)).child(
                vrcx_0_native_kit::input::text_input(&input, None, false, window, cx),
            )),
            None => {
                let id = session.id.clone();
                let rename_target = session.clone();
                let open = {
                    let this = this.clone();
                    move |ev: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
                        let id = id.clone();
                        let double = ev.click_count() >= 2;
                        let rename = rename_target.clone();
                        let _ = this.update(cx, |d, cx| {
                            // `onDoubleClick`: edit the title.
                            if double {
                                d.start_rename(&rename, window, cx);
                            } else {
                                d.open_session(id, window, cx);
                            }
                        });
                    }
                };
                row.child(
                    div()
                        .id(SharedString::from(format!("session-open-{}", session.id)))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(6.))
                        .cursor_pointer()
                        .on_click(open)
                        .when(session.busy, |el| {
                            el.child(spinner(format!("session-busy-{}", session.id), cx))
                        })
                        .child(div().flex_1().min_w_0().truncate().child(title)),
                )
                .child(
                    div()
                        .mr(px(6.))
                        .capture_any_mouse_down(cx.listener({
                            let id = session.id.clone();
                            move |d, _, _, _| {
                                // The open menu leaves closing to this click.
                                if d.row_menu.as_ref() == Some(&id) {
                                    d.row_trigger_pressed = true;
                                }
                            }
                        }))
                        .when(!menu_open, |el| {
                            el.invisible().group_hover(group.clone(), |s| s.visible())
                        })
                        .child(hint_tooltip(
                            SharedString::from(format!("session-more-tip-{}", session.id)),
                            Button::new(
                                SharedString::from(format!("session-more-{}", session.id)),
                                "",
                            )
                            .icon("ellipsis")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXs)
                            .on_click({
                                let this = this.clone();
                                let id = session.id.clone();
                                move |_, _, cx| {
                                    let id = id.clone();
                                    let _ = this.update(cx, |d, cx| {
                                        d.row_menu = if d.row_menu.as_ref() == Some(&id) {
                                            None
                                        } else {
                                            Some(id)
                                        };
                                        cx.notify();
                                    });
                                }
                            }),
                            t("assistant.session_menu.more", cx),
                        )),
                )
            }
        };
        let mut col = div().flex().flex_col().child(row);
        if menu_open {
            let item =
                |id: &'static str, glyph: &'static str, label: SharedString, destructive: bool| {
                    let color = p.get(if destructive {
                        "destructive"
                    } else {
                        "foreground"
                    });
                    div()
                        .id(SharedString::from(format!("{id}-{}", session.id)))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(radius_md())
                        .cursor_pointer()
                        .text_size(px(text::SM))
                        .text_color(color)
                        .hover(|s| s.bg(p.get("accent")))
                        .child(icon(glyph, 16., color))
                        .child(label)
                };
            let pin = {
                let this = this.clone();
                let (id, pinned) = (session.id.clone(), session.pinned);
                item(
                    "session-pin",
                    if pinned { "pin-off" } else { "pin" },
                    t(
                        if pinned {
                            "assistant.session_menu.unpin"
                        } else {
                            "assistant.session_menu.pin"
                        },
                        cx,
                    ),
                    false,
                )
                .on_click(move |_, window, cx| {
                    let id = id.clone();
                    let _ = this.update(cx, |d, cx| {
                        d.row_menu = None;
                        d.set_session_pinned(id, !pinned, window, cx);
                    });
                })
            };
            let rename = {
                let this = this.clone();
                let session = session.clone();
                item(
                    "session-rename",
                    "pencil",
                    t("assistant.session_menu.rename", cx),
                    false,
                )
                .on_click(move |_, window, cx| {
                    let session = session.clone();
                    let _ = this.update(cx, |d, cx| d.start_rename(&session, window, cx));
                })
            };
            let delete = {
                let this = this.clone();
                let id = session.id.clone();
                item(
                    "session-delete",
                    "trash-2",
                    t("common.actions.delete", cx),
                    true,
                )
                .on_click(move |_, window, cx| {
                    let id = id.clone();
                    let _ = this.update(cx, |d, cx| {
                        d.row_menu = None;
                        d.delete_session(id, window, cx);
                    });
                })
            };
            let close = this;
            col = col.child(
                div()
                    .self_end()
                    .mr(px(6.))
                    .mt(px(2.))
                    .w(px(160.))
                    .p(px(4.))
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("popover"))
                    .text_color(p.get("popover-foreground"))
                    .occlude()
                    .on_mouse_down_out(move |_, _, cx| {
                        let _ = close.update(cx, |d, cx| {
                            if !std::mem::take(&mut d.row_trigger_pressed) {
                                d.row_menu = None;
                                cx.notify();
                            }
                        });
                    })
                    .child(pin)
                    .child(rename)
                    .child(div().my(px(4.)).h(px(1.)).bg(p.get("border")))
                    .child(delete),
            );
        }
        col.into_any_element()
    }
}
