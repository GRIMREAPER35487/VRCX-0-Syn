//! `WebhookSection.tsx`: the recorder's webhook (its format and URL, a test
//! message and removing it).

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight};
use vrcx_0_native_kit::components::{icon, Button, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::model::Status;
use super::service::Action;
use super::{section_title, OfflineRecordDialog};
use crate::entity::actions::toast;
use vrcx_0_native_kit::extras::MONO;

/// `WebhookEventsInfo`'s events.
const WEBHOOK_EVENTS: [&str; 6] = [
    "offline_record.webhook_events.login_stopped",
    "offline_record.webhook_events.two_factor",
    "offline_record.webhook_events.storage_failed",
    "offline_record.webhook_events.recovered",
    "offline_record.webhook_events.records_dropped",
    "offline_record.webhook_events.update_available",
];

impl OfflineRecordDialog {
    /// `WebhookEventsInfo`.
    fn webhook_events_info(&self, cx: &Context<Self>) -> AnyElement {
        let muted = theme(cx).palette().get("muted-foreground");
        let mut label = format!("{}", t("offline_record.webhook_events.title", cx));
        for key in WEBHOOK_EVENTS {
            label.push_str("\n\u{2022} ");
            label.push_str(&t(key, cx));
        }
        hint_tooltip(
            "offline-record-webhook-events",
            div().child(icon("info", 14., muted)),
            label,
        )
        .into_any_element()
    }

    /// `WebhookSection`.
    pub(super) fn webhook_section(
        &self,
        status: &Status,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let busy = self.busy;
        let saved_text = status.webhook_format.as_deref() == Some("text");
        let text_format = self.webhook_text.unwrap_or(saved_text);
        let show_form = self.webhook_editing || !status.webhook_configured;
        let format_label = |text_format: bool, cx: &Context<Self>| {
            if text_format {
                t("offline_record.webhook_format_text", cx)
            } else {
                "Discord".into()
            }
        };
        let description = match (status.webhook_configured, status.last_webhook_at) {
            (true, Some(at)) => {
                let result = if status.last_webhook_ok == Some(false) {
                    "offline_record.webhook_result_failed"
                } else {
                    "offline_record.webhook_result_ok"
                };
                t_with(
                    "offline_record.webhook_last_sent",
                    &[
                        ("date", self.unix_time(Some(at), cx)),
                        ("result", t(result, cx).to_string()),
                    ],
                    cx,
                )
            }
            _ => t("offline_record.webhook_description", cx),
        };
        let controls = if show_form {
            let (pick, save, cancel) = (this.clone(), this.clone(), this.clone());
            let empty = self.webhook_url.read(cx).value().trim().is_empty();
            div()
                .flex()
                .gap(px(8.))
                .child(
                    Select::new(
                        "offline-record-webhook-format",
                        [format_label(false, cx), format_label(true, cx)],
                        usize::from(text_format),
                        128.,
                    )
                    .on_change(move |ix, _, cx| {
                        pick.update(cx, |d, cx| {
                            d.webhook_text = Some(ix == 1);
                            cx.notify();
                        })
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .child(TextInput::new(&self.webhook_url).disabled(busy)),
                )
                .child(
                    Button::new("offline-record-webhook-save", t("common.actions.save", cx))
                        .disabled(busy || empty)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |d, cx| {
                                let url = d.webhook_url.read(cx).value().trim().to_string();
                                let text = d.webhook_text.unwrap_or(saved_text);
                                d.save_webhook(Some(url), text, window, cx)
                            })
                        }),
                )
                .children(status.webhook_configured.then(|| {
                    Button::new(
                        "offline-record-webhook-cancel",
                        t("common.actions.cancel", cx),
                    )
                    .variant(ButtonVariant::Ghost)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        cancel.update(cx, |d, cx| {
                            d.webhook_url
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            d.webhook_editing = false;
                            cx.notify();
                        })
                    })
                }))
                .into_any_element()
        } else {
            let (change, test, remove) = (this.clone(), this.clone(), this.clone());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(32.))
                        .rounded(radius_lg())
                        .border_1()
                        .border_color(p.get("border"))
                        .bg(p.alpha("muted", 40.))
                        .px(px(10.))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(format_label(saved_text, cx)),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(MONO)
                                .text_size(px(text::XS))
                                .child(status.webhook_target.clone().unwrap_or_default()),
                        ),
                )
                .child(
                    Button::new(
                        "offline-record-webhook-change",
                        t("offline_record.webhook_change", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        change.update(cx, |d, cx| {
                            d.webhook_text = Some(saved_text);
                            d.webhook_editing = true;
                            cx.notify();
                        })
                    }),
                )
                .child(
                    Button::new(
                        "offline-record-webhook-test",
                        t("offline_record.webhook_test", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        test.update(cx, |d, cx| {
                            d.run(
                                Action::TestWebhook,
                                |_, _, cx| {
                                    let title = t("offline_record.webhook_test_sent", cx);
                                    toast(ToastKind::Success, title, cx);
                                },
                                window,
                                cx,
                            )
                        })
                    }),
                )
                .child(
                    Button::new(
                        "offline-record-webhook-remove",
                        t("offline_record.webhook_remove", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        remove.update(cx, |d, cx| {
                            let text = d.webhook_text.unwrap_or(saved_text);
                            d.save_webhook(None, text, window, cx)
                        })
                    }),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(section_title(t("offline_record.webhook", cx)))
                            .child(self.webhook_events_info(cx)),
                    )
                    .child(
                        field_description(description, cx)
                            .text_size(px(text::XS))
                            .line_height(px(text::XS * 1.625)),
                    ),
            )
            .child(controls)
            .into_any_element()
    }

    /// `save` of the webhook section: sets the URL (`None` removes it), then
    /// clears the field and leaves editing.
    fn save_webhook(
        &mut self,
        url: Option<String>,
        text: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.run(
            Action::SetWebhook { url, text },
            |d, window, cx| {
                d.webhook_url
                    .update(cx, |s, cx| s.set_value("", window, cx));
                d.webhook_editing = false;
            },
            window,
            cx,
        );
    }
}
