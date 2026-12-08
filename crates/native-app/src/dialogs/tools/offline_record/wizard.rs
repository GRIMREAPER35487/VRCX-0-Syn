//! `SetupWizard.tsx`: the four setup steps (backup, address, password and
//! the VRChat login).

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{SecretInput, TextInput};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::SETUP_STEPS;
use super::OfflineRecordDialog;

impl OfflineRecordDialog {
    /// `SetupProgress`.
    fn setup_progress(&self, step: u8, cx: &Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let label = t_with(
            "offline_record.setup.progress",
            &[
                ("current", step.to_string()),
                ("total", SETUP_STEPS.to_string()),
            ],
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .children((0..SETUP_STEPS).map(|index| {
                        div().flex_1().h(px(4.)).rounded_full().bg(if index < step {
                            p.get("primary")
                        } else {
                            p.get("muted")
                        })
                    })),
            )
            .into_any_element()
    }

    /// `SetupStepFrame`.
    fn step_frame(
        &self,
        title: &str,
        description: &str,
        children: Option<AnyElement>,
        actions: Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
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
                            .font_weight(FontWeight::MEDIUM)
                            .child(t(title, cx)),
                    )
                    .child(field_description(t(description, cx), cx)),
            )
            .children(children)
            .child(div().flex().justify_end().gap(px(8.)).children(actions))
            .into_any_element()
    }

    pub(super) fn wizard(
        &self,
        step: u8,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = if step == 2 && self.entering_password {
            3
        } else {
            step
        };
        let busy = self.busy;
        let body = match current {
            1 => {
                let open = this.clone();
                self.step_frame(
                    "offline_record.setup.backup_title",
                    "offline_record.setup.backup_description",
                    None,
                    vec![Button::new(
                        "offline-record-open-backup",
                        t("offline_record.open_backup", cx),
                    )
                    .on_click(move |_, window, cx| {
                        open.update(cx, |d, cx| d.open_backup(window, cx))
                    })
                    .into_any_element()],
                    cx,
                )
            }
            2 => {
                let next = this.clone();
                let empty = self.address.read(cx).value().trim().is_empty();
                self.step_frame(
                    "offline_record.setup.address_title",
                    "offline_record.setup.address_description",
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(t("offline_record.address", cx), cx))
                            .child(TextInput::new(&self.address))
                            .into_any_element(),
                    ),
                    vec![
                        Button::new("offline-record-next", t("offline_record.next", cx))
                            .disabled(empty)
                            .on_click(move |_, _, cx| {
                                next.update(cx, |d, cx| {
                                    d.entering_password = true;
                                    cx.notify();
                                })
                            })
                            .into_any_element(),
                    ],
                    cx,
                )
            }
            3 => {
                let (back, connect) = (this.clone(), this.clone());
                let empty = self.password.read(cx).value().is_empty();
                let error = (!self.connect_error.is_empty()).then(|| {
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS * 1.625))
                        .text_color(theme(cx).palette().get("destructive"))
                        .child(self.connect_error.clone())
                        .into_any_element()
                });
                self.step_frame(
                    "offline_record.setup.password_title",
                    "offline_record.setup.password_description",
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(label(t("offline_record.password", cx), cx))
                                    .child(
                                        SecretInput::new("offline-record-password", &self.password)
                                            .disabled(busy),
                                    ),
                            )
                            .children(error)
                            .into_any_element(),
                    ),
                    vec![
                        Button::new("offline-record-back", t("offline_record.back", cx))
                            .variant(ButtonVariant::Outline)
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                back.update(cx, |d, cx| {
                                    d.entering_password = false;
                                    cx.notify();
                                })
                            })
                            .into_any_element(),
                        Button::new("offline-record-connect", t("offline_record.connect", cx))
                            .disabled(busy || empty)
                            .on_click(move |_, window, cx| {
                                connect.update(cx, |d, cx| d.connect(window, cx))
                            })
                            .into_any_element(),
                    ],
                    cx,
                )
            }
            _ => {
                let cancel = this.clone();
                let session = self.status().map(|s| s.session.clone());
                let form = session.map(|session| self.login_form(&session, this, cx));
                self.step_frame(
                    "offline_record.setup.login_title",
                    "offline_record.setup.login_description",
                    form,
                    vec![Button::new(
                        "offline-record-cancel-setup",
                        t("offline_record.disconnect", cx),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        cancel.update(cx, |d, cx| d.disconnect(window, cx))
                    })
                    .into_any_element()],
                    cx,
                )
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(self.setup_progress(current, cx))
            .child(body)
            .into_any_element()
    }
}
