//! The QR (device) sign-in of the login page: `QrLoginCard`, the
//! `DeviceLoginQr` pieces it shows and `startQrLogin` / `cancelQrLogin` /
//! `closeQrLogin` of `useLoginPageState`.
//!
//! `start_login_session` with `mode: device` answers `deviceApproval` with
//! the verification URL; `respond_login_session` with an empty method and
//! code then waits for the approval (`completeDeviceApproval`) and answers
//! with the signed-in session, or why it ended.

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window};
use vrcx_0_application::auth::{
    LoginFailureKind, LoginSessionRespondInput, LoginSessionStartInput, TwoFactorMethod,
};
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::qr::{encode, qr_view, QrCode};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme, Palette};

use super::view::panel;
use super::{calls, Busy, LoginPage};

/// `QrLoginView`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum QrView {
    /// `{ status: 'closed' }`.
    Closed,
    /// `{ status: 'starting' }`.
    Starting,
    /// `{ status: 'expired' }`.
    Expired,
    /// `{ status: 'failed', reason }`.
    Failed(SharedString),
}

/// `PendingDeviceLogin`: the code being waited on.
pub(crate) struct DevicePending {
    pub attempt_id: String,
    /// Milliseconds since the epoch.
    pub expires_at: i64,
    /// The URL as a symbol (`DeviceLoginQrCode`).
    pub code: Option<QrCode>,
}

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

/// `Alert` with its icon: a `size-4` icon beside an optional title and the
/// description (`LoginPage`'s expired account, `DeviceLoginNotice`).
pub(super) fn icon_alert(
    icon_name: &str,
    title: Option<SharedString>,
    description: SharedString,
    p: &Palette,
) -> AnyElement {
    div()
        .flex()
        .w_full()
        .items_start()
        .gap(px(8.))
        .px(px(10.))
        .py(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_color(p.get("card-foreground"))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon(icon_name, 16., p.get("card-foreground"))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .children(title.map(|title| div().font_weight(FontWeight::MEDIUM).child(title)))
                .child(
                    div()
                        .text_color(p.get("muted-foreground"))
                        .child(description),
                ),
        )
        .into_any_element()
}

impl LoginPage {
    /// `startQrLogin`.
    pub(super) fn start_qr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.database_pending(cx) {
            return;
        }
        if self.session.read(cx).backend.is_none() {
            return;
        }
        self.qr = QrView::Starting;
        self.device = None;
        // `begin` also does `cancelPendingAutoLogin`.
        self.begin(
            LoginSessionStartInput::Device,
            Busy::Device,
            None,
            window,
            cx,
        );
    }

    /// `cancelQrLogin`: closes the card, then ends the attempt.
    pub(super) fn cancel_qr(&mut self, cx: &mut Context<Self>) {
        let pending = self.device.take();
        self.qr = QrView::Closed;
        self.busy = Busy::Idle;
        self.last_input = None;
        // A late answer for the ended attempt is ignored.
        self.attempt += 1;
        if let Some(pending) = pending {
            self.cancel_attempt(pending.attempt_id, cx);
        }
        cx.notify();
    }

    /// `closeQrLogin` + `setManualLoginSelected(true)`.
    fn use_password(&mut self, cx: &mut Context<Self>) {
        self.qr = QrView::Closed;
        self.manual = true;
        cx.notify();
    }

    /// `completeDeviceApproval`: shows the code and waits for the approval.
    pub(super) fn show_device(
        &mut self,
        attempt_id: String,
        url: String,
        expires_at: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let code = encode(&url);
        self.device = Some(DevicePending {
            attempt_id: attempt_id.clone(),
            expires_at,
            code,
        });
        let attempt = self.attempt;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let input = LoginSessionRespondInput {
                attempt_id,
                method: TwoFactorMethod::from(""),
                code: String::new(),
            };
            let state = backend
                .call_async(move |h| async move { h.respond_login_session(input).await })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.attempt == attempt {
                    this.device = None;
                }
                this.apply(state, attempt, false, window, cx)
            });
        })
        .detach();
        // `DeviceLoginWaitingStatus`: the remaining time ticks every second.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let live = this.update(cx, |this, cx| {
                let live = this.attempt == attempt && this.device.is_some();
                if live {
                    cx.notify();
                }
                live
            });
            if !matches!(live, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// The failed QR sign-in: expired, or why it failed
    /// (`failure.kind === 'deviceCodeExpired'`).
    pub(super) fn fail_qr(&mut self, reason: &str, kind: LoginFailureKind, cx: &mut Context<Self>) {
        self.busy = Busy::Idle;
        self.challenge = None;
        self.last_input = None;
        self.device = None;
        self.qr = if kind == LoginFailureKind::DeviceCodeExpired {
            QrView::Expired
        } else if reason.trim().is_empty() {
            QrView::Failed(t("device_login.failed_title", cx))
        } else {
            QrView::Failed(calls::failure_message(reason, kind, false, cx))
        };
        cx.notify();
    }

    /// `showQrLogin`.
    pub(super) fn qr_shown(&self) -> bool {
        self.qr != QrView::Closed || self.device.is_some()
    }

    /// `QrLoginCard`.
    pub(super) fn qr_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let pending = self.device.is_some();
        let back_disabled = !pending && self.qr == QrView::Starting;
        let back = Button::new("login-qr-back", t("view.login.qr.use_password", cx))
            .variant(ButtonVariant::Link)
            .size(ButtonSize::Xs)
            .icon("arrow-left")
            .text_color(p.get("muted-foreground"))
            .disabled(back_disabled)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.device.is_some() {
                    this.cancel_qr(cx);
                } else {
                    this.use_password(cx);
                }
            }));
        let title = div()
            .text_size(px(text::BASE))
            .line_height(px(22.))
            .font_weight(FontWeight::MEDIUM)
            .text_center()
            .child(t("view.login.qr.title", cx));
        let content = if let Some(device) = &self.device {
            self.waiting_content(device, &p, cx)
        } else {
            match &self.qr {
                QrView::Expired => self.expired_content(&p, cx),
                QrView::Failed(reason) => self.failed_content(reason.clone(), &p, cx),
                _ => div()
                    .flex()
                    .justify_center()
                    .py(px(64.))
                    .child(spinner_sized(
                        "login-qr-starting",
                        20.,
                        p.get("muted-foreground"),
                    ))
                    .into_any_element(),
            }
        };
        panel(&p)
            .child(div().flex().child(back))
            .child(title)
            .child(div().flex().flex_col().gap(px(16.)).child(content))
            .into_any_element()
    }

    /// The pending code: the symbol, the steps, the countdown, the notice.
    fn waiting_content(
        &self,
        device: &DevicePending,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remaining = seconds_until(device.expires_at, now_ms());
        let steps = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pl(px(20.))
            .text_size(px(text::SM))
            .line_height(px(text::SM * 1.625))
            .text_color(p.alpha("foreground", 85.))
            .child(format!("1. {}", t("device_login.steps.scan", cx)))
            .child(format!("2. {}", t("device_login.steps.approve", cx)));
        let status = div()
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
                    .child(spinner_sized("login-qr-wait", 16., p.get("foreground")))
                    .child(t("device_login.waiting", cx)),
            )
            .child(div().text_color(p.get("muted-foreground")).child(t_with(
                "device_login.expires_in",
                &[("time", format_remaining(remaining))],
                cx,
            )));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(
                device
                    .code
                    .as_ref()
                    .map(|code| div().flex().justify_center().child(qr_view(code, 184.))),
            )
            .child(steps)
            .child(status)
            .child(icon_alert(
                "info",
                None,
                t("device_login.no_auto_relogin", cx),
                p,
            ))
            .child(
                div().flex().flex_col().child(
                    Button::new("login-qr-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_qr(cx))),
                ),
            )
            .into_any_element()
    }

    /// The `bg-muted/40` box of the expired and failed states.
    fn state_box(
        icon_name: &str,
        icon_color: gpui::Hsla,
        title: SharedString,
        detail: SharedString,
        p: &Palette,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .px(px(24.))
            .py(px(32.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 40.))
            .text_center()
            .child(icon(icon_name, 28., icon_color))
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(320.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(detail),
            )
    }

    fn expired_content(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().justify_center().child(Self::state_box(
                "clock-3",
                p.get("foreground"),
                t("device_login.expired_title", cx),
                t("device_login.expired_description", cx),
                p,
            )))
            .child(
                div().flex().flex_col().child(
                    Button::new("login-qr-refresh", t("device_login.refresh", cx))
                        .on_click(cx.listener(|this, _, window, cx| this.start_qr(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn failed_content(
        &self,
        reason: SharedString,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().justify_center().child(Self::state_box(
                "triangle-alert",
                p.get("destructive"),
                t("device_login.failed_title", cx),
                reason,
                p,
            )))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().flex_1().child(
                            Button::new("login-qr-password", t("view.login.qr.use_password", cx))
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| this.use_password(cx))),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Button::new("login-qr-retry", t("device_login.retry", cx)).on_click(
                                cx.listener(|this, _, window, cx| this.start_qr(window, cx)),
                            ),
                        ),
                    ),
            )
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
        assert_eq!(format_remaining(600), "10:00");
    }

    #[test]
    fn the_countdown_rounds_up_and_stops_at_zero() {
        assert_eq!(seconds_until(10_500, 10_000), 1);
        assert_eq!(seconds_until(9_000, 10_000), 0);
        assert_eq!(seconds_until(12_000, 10_000), 2);
    }
}
