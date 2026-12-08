//! `PrivacyLockQrVerification` (and `DeviceLoginQrCode` /
//! `DeviceLoginWaitingStatus`): verify the account by scanning a QR code
//! with the VRChat app instead of typing a password.

use std::rc::Rc;
use std::time::Duration;

use gpui::{canvas, div, point, prelude::*, px, size, App, Bounds, Context, Entity, Window};
use vrcx_0_native_kit::components::{spinner, Button};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};
use vrcx_0_runtime_host_desktop::{PrivacyLockDeviceStart, PrivacyLockOutcome};

use super::actions::{self, device_start, device_wait, Outcome};
use super::model::{outcome_message, Message};
use super::qr::{encode, QrCode};
use super::PrivacyLockHost;
use crate::session::{now_ms, Session};

/// `size={164}`.
const QR_SIZE: f32 = 164.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Starting,
    Waiting,
    Expired,
    Failed,
}

type Verified = Rc<dyn Fn(&mut App)>;

pub(crate) struct QrVerify {
    session: Entity<Session>,
    host: gpui::WeakEntity<PrivacyLockHost>,
    /// `round`: a started attempt that no longer matches is ignored.
    round: u64,
    phase: Phase,
    code: Option<QrCode>,
    expires_at: f64,
    error: String,
    on_verified: Option<Verified>,
    stopped: bool,
}

impl QrVerify {
    pub fn new(
        session: &Entity<Session>,
        host: gpui::WeakEntity<PrivacyLockHost>,
        on_verified: Option<Verified>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            session: session.clone(),
            host,
            round: 0,
            phase: Phase::Starting,
            code: None,
            expires_at: 0.,
            error: String::new(),
            on_verified,
            stopped: false,
        };
        this.start(cx);
        // The countdown redraws every second.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        this
    }

    /// The effect's cleanup: later answers are ignored and the runtime is
    /// told to cancel (`appPrivacyLockDeviceVerifyCancel`).
    pub fn stop(&mut self, cx: &mut App) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.round += 1;
        let backend = self.session.read(cx).backend.clone();
        actions::device_cancel(backend, cx);
    }

    /// `verify`: start, then wait for the approval.
    fn start(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        let round = self.round;
        self.code = None;
        self.phase = Phase::Starting;
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let started = device_start(backend.clone()).await;
            let pending = match started {
                Ok(PrivacyLockDeviceStart::Pending {
                    attempt_id,
                    verification_url,
                    expires_at,
                }) => (attempt_id, verification_url, expires_at),
                other => {
                    let _ = this.update(cx, |this, cx| {
                        if this.round != round {
                            return;
                        }
                        this.error = match other {
                            Ok(PrivacyLockDeviceStart::Failed { reason }) => reason,
                            Ok(_) => t("privacy_lock.error.no_session", cx).to_string(),
                            Err(error) => actions::failed_text(&error, cx),
                        };
                        this.phase = Phase::Failed;
                        cx.notify();
                    });
                    return;
                }
            };
            let (attempt_id, url, expires_at) = pending;
            let live = this
                .update(cx, |this, cx| {
                    if this.round != round {
                        return false;
                    }
                    this.code = encode(&url);
                    this.expires_at = expires_at as f64;
                    this.phase = Phase::Waiting;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !live {
                return;
            }
            let outcome = device_wait(backend, attempt_id).await;
            let _ = this.update(cx, |this, cx| this.finish(round, outcome, cx));
        })
        .detach();
    }

    /// What the wait came to.
    fn finish(&mut self, round: u64, outcome: Outcome, cx: &mut Context<Self>) {
        if self.round != round {
            return;
        }
        match outcome {
            Outcome::Done(snapshot) => {
                if let Some(host) = self.host.upgrade() {
                    host.update(cx, |host, cx| host.apply(snapshot, cx));
                }
                if let Some(on_verified) = self.on_verified.clone() {
                    on_verified(cx);
                }
            }
            Outcome::Rejected(PrivacyLockOutcome::Cancelled) => {}
            Outcome::Rejected(PrivacyLockOutcome::DeviceCodeExpired) => {
                self.phase = Phase::Expired;
                cx.notify();
            }
            Outcome::Rejected(other) => {
                self.error = match outcome_message(&other) {
                    Some(Message::Key(key)) => t(key, cx).to_string(),
                    Some(Message::Text(text)) => text,
                    None => String::new(),
                };
                if other == PrivacyLockOutcome::AccountMismatch {
                    // A different account approved: a new code.
                    self.start(cx);
                    return;
                }
                self.phase = Phase::Failed;
                cx.notify();
            }
            Outcome::Failed(error) => {
                self.error = actions::failed_text(&error, cx);
                self.phase = Phase::Failed;
                cx.notify();
            }
        }
    }

    /// `retry`.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.error.clear();
        self.start(cx);
    }
}

/// `formatRemaining`.
pub(crate) fn format_remaining(seconds: i64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `secondsUntil`.
pub(crate) fn seconds_until(expires_at: f64, now: f64) -> i64 {
    (((expires_at - now) / 1000.).ceil() as i64).max(0)
}

/// `DeviceLoginQrCode`: `rounded-lg bg-white p-2.5` around the code.
fn qr_code(code: &QrCode) -> impl IntoElement {
    let code = code.clone();
    div()
        .flex_none()
        .rounded(radius_lg())
        .bg(gpui::white())
        .p(px(10.))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<gpui::Pixels>, _, window, _| {
                    let cell = f32::from(bounds.size.width) / code.size as f32;
                    for y in 0..code.size {
                        let mut x = 0;
                        while x < code.size {
                            if !code.dark(x, y) {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            while x < code.size && code.dark(x, y) {
                                x += 1;
                            }
                            let origin = point(
                                bounds.origin.x + px(start as f32 * cell),
                                bounds.origin.y + px(y as f32 * cell),
                            );
                            // A hair over so neighbouring rows do not show seams.
                            let run = size(px((x - start) as f32 * cell), px(cell + 0.5));
                            window.paint_quad(gpui::fill(Bounds::new(origin, run), gpui::black()));
                        }
                    }
                },
            )
            .size(px(QR_SIZE)),
        )
}

impl Render for QrVerify {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let mut column = div().flex().flex_col().items_center().w_full().gap(px(12.));
        match self.phase {
            Phase::Waiting if self.code.is_some() => {
                let remaining = seconds_until(self.expires_at, now_ms());
                column = column
                    .children(self.code.as_ref().map(qr_code))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .text_center()
                            .child(t("privacy_lock.recover.qr_description", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .w_full()
                            .text_size(px(text::XS))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(spinner("qr-waiting", cx))
                                    .child(t("device_login.waiting", cx)),
                            )
                            .child(div().text_color(p.get("muted-foreground")).child(t_with(
                                "device_login.expires_in",
                                &[("time", format_remaining(remaining))],
                                cx,
                            ))),
                    );
            }
            Phase::Waiting | Phase::Starting => {
                column = column.child(div().my(px(32.)).child(spinner("qr-starting", cx)));
            }
            Phase::Expired => {
                column = column
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(t("device_login.expired_title", cx)),
                    )
                    .child(
                        Button::new("qr-refresh", t("device_login.refresh", cx))
                            .on_click(move |_, _, cx| this.update(cx, |t, cx| t.retry(cx))),
                    );
            }
            Phase::Failed => {
                column = column.child(
                    Button::new("qr-retry", t("device_login.retry", cx))
                        .on_click(move |_, _, cx| this.update(cx, |t, cx| t.retry(cx))),
                );
            }
        }
        column.children((!self.error.is_empty()).then(|| {
            div()
                .text_size(px(text::XS))
                .text_color(p.get("destructive"))
                .text_center()
                .child(self.error.clone())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_reads_minutes_and_seconds() {
        assert_eq!(format_remaining(0), "0:00");
        assert_eq!(format_remaining(65), "1:05");
        assert_eq!(format_remaining(600), "10:00");
    }

    #[test]
    fn the_seconds_left_round_up_and_stop_at_zero() {
        assert_eq!(seconds_until(10_500., 9_000.), 2);
        assert_eq!(seconds_until(10_000., 9_000.), 1);
        assert_eq!(seconds_until(5_000., 9_000.), 0);
    }
}
