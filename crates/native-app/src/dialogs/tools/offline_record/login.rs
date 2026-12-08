//! `VrchatLoginForm.tsx`: the risk notice and the password, two-factor and
//! device login (QR) forms that sign the recorder in to VRChat.
//!
//! The device login renders its verification URL as a QR code
//! (`DeviceLoginQrCode`, 184px) with the URL kept as a clickable fallback.
//! The forms only send what the user types when they press their button.

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight, SharedString};
use vrcx_0_native_kit::components::{
    alert, icon, spinner_sized, AlertVariant, Button, ButtonVariant, Checkbox, Switch, Tabs,
};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{SecretInput, TextInput};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::qr::{encode, qr_view};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::model::{DeviceLogin, Session};
use super::service::Action;
use super::{acknowledge_risk, OfflineRecordDialog};

/// `DEVICE_LOGIN_PROTOCOL_VERSION`.
const DEVICE_LOGIN_PROTOCOL_VERSION: u32 = 2;

/// `formatRemaining`.
fn format_remaining(seconds: i64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `secondsUntil`: `expires_at` and `now_ms` are in milliseconds.
fn seconds_until(expires_at: i64, now_ms: i64) -> i64 {
    ((expires_at - now_ms) as f64 / 1000.).ceil().max(0.) as i64
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn small(text_value: impl Into<SharedString>, cx: &Context<OfflineRecordDialog>) -> gpui::Div {
    div()
        .text_size(px(text::XS))
        .line_height(px(text::XS * 1.625))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(text_value.into())
}

fn failure_line(reason: &str, cx: &Context<OfflineRecordDialog>) -> gpui::Div {
    div()
        .text_size(px(text::XS))
        .line_height(px(text::XS * 1.625))
        .text_color(theme(cx).palette().get("destructive"))
        .child(t_with(
            "offline_record.login_failed_reason",
            &[("reason", reason.to_string())],
            cx,
        ))
}

impl OfflineRecordDialog {
    /// `RiskNotice`.
    fn risk_notice(&self, cx: &Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let acknowledged = Self::risk_acknowledged();
        let this = cx.entity();
        div()
            .flex()
            .gap(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .px(px(10.))
            .py(px(8.))
            .child(icon("triangle-alert", 16., p.get("status-askme")))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("offline_record.risk_title", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(small(t("offline_record.risk_description", cx), cx))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(text::XS))
                                    .child(
                                        Checkbox::new("offline-record-risk", acknowledged)
                                            .on_change(move |checked, _, cx| {
                                                acknowledge_risk(checked);
                                                this.update(cx, |_, cx| cx.notify());
                                            }),
                                    )
                                    .child(t("offline_record.risk_ack", cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// `CredentialsForm`.
    fn credentials_form(&self, disabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let toggle = this.clone();
        let saved_available = self
            .settings
            .as_ref()
            .is_some_and(|s| s.saved_credentials_available);
        let save_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(label(t("offline_record.save_password", cx), cx))
                    .child(field_description(
                        t("offline_record.save_password_description", cx),
                        cx,
                    )),
            )
            .child(
                Switch::new("offline-record-save-password", self.save_password)
                    .disabled(disabled)
                    .on_change(move |checked, _, cx| {
                        toggle.update(cx, |d, cx| {
                            d.save_password = checked;
                            cx.notify();
                        })
                    }),
            );
        let rest = if saved_available {
            let push = this.clone();
            div()
                .flex()
                .justify_end()
                .child(
                    Button::new(
                        "offline-record-push-saved",
                        t("offline_record.push_saved_credentials", cx),
                    )
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        push.update(cx, |d, cx| {
                            let save = d.save_password;
                            d.run(
                                Action::PushSavedCredentials { save },
                                |_, _, _| {},
                                window,
                                cx,
                            )
                        })
                    }),
                )
                .into_any_element()
        } else {
            self.manual_credentials(disabled, &this, cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(save_row)
            .child(rest)
            .into_any_element()
    }

    /// `ManualCredentials`: the typed values are sent only by the button.
    fn manual_credentials(
        &self,
        disabled: bool,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let push = this.clone();
        let username_empty = self.username.read(cx).value().trim().is_empty();
        let empty = username_empty || self.vrchat_password.read(cx).value().is_empty();
        let field = |text_label: SharedString, input: AnyElement, cx: &Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label(text_label, cx))
                .child(input)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(field(
                        t("offline_record.vrchat_username", cx),
                        TextInput::new(&self.username)
                            .disabled(disabled)
                            .into_any_element(),
                        cx,
                    ))
                    .child(field(
                        t("offline_record.vrchat_password", cx),
                        SecretInput::new("offline-record-vrchat-password", &self.vrchat_password)
                            .disabled(disabled)
                            .into_any_element(),
                        cx,
                    )),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new(
                        "offline-record-push-credentials",
                        t("offline_record.push_credentials", cx),
                    )
                    .disabled(disabled || empty)
                    .on_click(move |_, window, cx| {
                        push.update(cx, |d, cx| {
                            let username = d.username.read(cx).value().trim().to_string();
                            let password = d.vrchat_password.read(cx).value().to_string();
                            let save = d.save_password;
                            d.run(
                                Action::PushCredentials {
                                    username,
                                    password,
                                    save,
                                },
                                |d, window, cx| {
                                    d.vrchat_password
                                        .update(cx, |s, cx| s.set_value("", window, cx))
                                },
                                window,
                                cx,
                            )
                        })
                    }),
                ),
            )
            .into_any_element()
    }

    /// `TwoFactorForm`.
    fn two_factor_form(
        &self,
        disabled: bool,
        methods: &[String],
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let method = self
            .two_factor_method
            .clone()
            .filter(|m| methods.contains(m))
            .or_else(|| methods.first().cloned())
            .unwrap_or_else(|| "totp".to_string());
        let labels: Vec<SharedString> = methods
            .iter()
            .map(|value| match value.as_str() {
                "totp" | "otp" | "emailOtp" => {
                    t(&format!("offline_record.two_factor_method.{value}"), cx)
                }
                _ => value.clone().into(),
            })
            .collect();
        let empty = self.code.read(cx).value().trim().is_empty();
        let (pick, verify) = (this.clone(), this.clone());
        let picked = method.clone();
        let choices = methods.to_vec();
        let select = (methods.len() > 1).then(|| {
            Select::new(
                "offline-record-two-factor-method",
                labels,
                methods.iter().position(|m| *m == method).unwrap_or(0),
                160.,
            )
            .on_change(move |ix, _, cx| {
                if let Some(value) = choices.get(ix) {
                    let value = value.clone();
                    pick.update(cx, |d, cx| {
                        d.two_factor_method = Some(value);
                        cx.notify();
                    });
                }
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(small(t("offline_record.two_factor_description", cx), cx))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .children(select)
                    .child(
                        div()
                            .flex_1()
                            .child(TextInput::new(&self.code).disabled(disabled)),
                    )
                    .child(
                        Button::new("offline-record-verify", t("offline_record.verify", cx))
                            .disabled(disabled || empty)
                            .on_click(move |_, window, cx| {
                                verify.update(cx, |d, cx| {
                                    let code = d.code.read(cx).value().trim().to_string();
                                    let method = picked.clone();
                                    d.run(
                                        Action::TwoFactor { method, code },
                                        |_, _, _| {},
                                        window,
                                        cx,
                                    )
                                })
                            }),
                    ),
            )
            .into_any_element()
    }

    /// `DeviceLoginForm`.
    fn device_login_form(
        &self,
        disabled: bool,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let device_login = self.status().and_then(|s| s.device_login.clone());
        let notice = alert(
            "",
            t("offline_record.qr_no_auto_relogin", cx),
            AlertVariant::Default,
            cx,
        );
        let action = this.clone();
        if let Some(DeviceLogin::Waiting {
            verification_url,
            expires_at,
        }) = device_login.clone()
        {
            let url = verification_url.clone();
            let qr = encode(&verification_url);
            let remaining = seconds_until(expires_at, now_ms());
            return div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(20.))
                        .children(qr.map(|code| qr_view(&code, 184.)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .text_size(px(text::SM))
                                        .child(format!("1. {}", t("device_login.steps.scan", cx)))
                                        .child(format!(
                                            "2. {}",
                                            t("device_login.steps.approve", cx)
                                        )),
                                )
                                .child(small(t("offline_record.qr_description", cx), cx))
                                .child(
                                    div()
                                        .id("offline-record-device-url")
                                        .cursor_pointer()
                                        .font_family(MONO)
                                        .text_size(px(text::XS))
                                        .text_color(p.get("muted-foreground"))
                                        .hover(|s| s.text_color(p.get("foreground")))
                                        .child(verification_url)
                                        .on_click(move |_, _, cx| cx.open_url(&url)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.))
                                        .text_size(px(text::SM))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(spinner_sized(
                                                    "offline-record-device-wait",
                                                    16.,
                                                    p.get("muted-foreground"),
                                                ))
                                                .child(t("device_login.waiting", cx)),
                                        )
                                        .child(div().text_color(p.get("muted-foreground")).child(
                                            t_with(
                                                "device_login.expires_in",
                                                &[("time", format_remaining(remaining))],
                                                cx,
                                            ),
                                        )),
                                ),
                        ),
                )
                .child(notice)
                .child(
                    div().flex().justify_end().child(
                        Button::new(
                            "offline-record-qr-cancel",
                            t("offline_record.qr_cancel", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            action.update(cx, |d, cx| {
                                d.run(Action::CancelDeviceLogin, |_, _, _| {}, window, cx)
                            })
                        }),
                    ),
                )
                .into_any_element();
        }
        let status_line = match &device_login {
            Some(DeviceLogin::Expired) => Some(small(t("device_login.expired_title", cx), cx)),
            Some(DeviceLogin::Failed { reason }) => Some(failure_line(reason, cx)),
            _ => None,
        };
        let start_label = if device_login.is_some() {
            t("device_login.refresh", cx)
        } else {
            t("offline_record.qr_start", cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(status_line)
            .child(notice)
            .child(
                div().flex().justify_end().child(
                    Button::new("offline-record-qr-start", start_label)
                        .icon("qr-code")
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            action.update(cx, |d, cx| {
                                d.run(Action::StartDeviceLogin, |_, _, _| {}, window, cx)
                            })
                        }),
                ),
            )
            .into_any_element()
    }

    /// `VrchatLoginForm`.
    pub(super) fn login_form(
        &self,
        session: &Session,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = self.busy || !Self::risk_acknowledged();
        let status = self.status();
        let device_supported =
            status.is_some_and(|s| s.protocol_version >= DEVICE_LOGIN_PROTOCOL_VERSION);
        let waiting =
            status.is_some_and(|s| matches!(s.device_login, Some(DeviceLogin::Waiting { .. })));
        let failure = match session {
            Session::LoginFailed { reason } => Some(failure_line(reason, cx)),
            _ => None,
        };
        let form = if let Session::AwaitingTwoFactor { methods } = session {
            self.two_factor_form(disabled, methods, this, cx)
        } else if device_supported {
            let qr = self.qr_method.unwrap_or(waiting);
            let select = this.clone();
            let tabs = Tabs::new(
                "offline-record-login-method",
                [
                    t("offline_record.login_method_password", cx),
                    t("offline_record.login_method_qr", cx),
                ],
            )
            .icons(["key-round", "qr-code"])
            .selected(usize::from(qr))
            .on_select(move |ix, _, cx| {
                select.update(cx, |d, cx| {
                    d.qr_method = Some(ix == 1);
                    cx.notify();
                })
            });
            let content = if qr {
                self.device_login_form(disabled, this, cx)
            } else {
                self.credentials_form(disabled, cx)
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(tabs)
                .child(content)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(self.credentials_form(disabled, cx))
                .child(small(t("offline_record.qr_requires_update", cx), cx))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.risk_notice(cx))
            .children(failure)
            .child(form)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_reads_minutes_and_padded_seconds() {
        assert_eq!(format_remaining(125), "2:05");
        assert_eq!(format_remaining(0), "0:00");
    }

    #[test]
    fn the_countdown_rounds_up_and_stops_at_zero() {
        assert_eq!(seconds_until(10_500, 10_000), 1);
        assert_eq!(seconds_until(9_000, 10_000), 0);
    }
}
