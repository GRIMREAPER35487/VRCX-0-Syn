//! `PrivacyLockOverlay`'s `LockedPanel`: the lock code field, the recovery
//! forms (account password or QR) and the background mode / logout buttons.

use gpui::{
    div, point, prelude::*, AnyElement, App, BoxShadow, Context, Entity, FontWeight, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::extras::{focus_otp, InputOtp, OtpPattern, OtpState};
use vrcx_0_native_kit::forms::field_error;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{secret_input_state, TextInput};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::actions::{failed_text, failure_text, run, Call, Outcome};
use super::model::LOCK_CODE_LENGTH;
use super::qr_verify::QrVerify;
use super::PrivacyLockHost;
use crate::entity::actions::toast;
use crate::entity::user::image_url;
use crate::session::Session;

/// `max-w-xs`.
const PANEL_WIDTH: f32 = 320.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Background,
    Logout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Password,
    Qr,
}

/// `RecoverPanel`'s state.
struct Recover {
    method: Method,
    has_saved_password: bool,
    password: Entity<InputState>,
    qr: Option<Entity<QrVerify>>,
    error: String,
    submitting: bool,
}

pub(crate) struct LockScreen {
    session: Entity<Session>,
    host: gpui::WeakEntity<PrivacyLockHost>,
    code: Entity<OtpState>,
    error: String,
    submitting: bool,
    recover: Option<Recover>,
    pending: Option<Pending>,
    action_error: String,
    _subscriptions: Vec<gpui::Subscription>,
}

impl LockScreen {
    pub fn new(
        session: &Entity<Session>,
        host: gpui::WeakEntity<PrivacyLockHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| OtpState::new(LOCK_CODE_LENGTH, OtpPattern::Digits, cx));
        let this = cx.weak_entity();
        code.update(cx, |otp, _| {
            let on_change = this.clone();
            otp.on_change(move |_, _, cx| {
                // `clearError` on every edit.
                let _ = on_change.update(cx, |this, cx| {
                    this.error.clear();
                    cx.notify();
                });
            });
            let on_complete = this.clone();
            otp.on_complete(move |value, _, cx| {
                let value = value.to_string();
                let _ = on_complete.update(cx, |this, cx| this.submit_unlock(value, cx));
            });
        });
        // `autoFocus`.
        let focus_code = code.clone();
        window.defer(cx, move |window, cx| focus_otp(&focus_code, window, cx));
        Self {
            session: session.clone(),
            host,
            code,
            error: String::new(),
            submitting: false,
            recover: None,
            pending: None,
            action_error: String::new(),
            _subscriptions: Vec::new(),
        }
    }

    /// The panel goes away: a QR verification in flight is cancelled.
    pub fn dispose(&mut self, cx: &mut App) {
        if let Some(qr) = self.recover.as_mut().and_then(|r| r.qr.take()) {
            qr.update(cx, |qr, cx| qr.stop(cx));
        }
    }

    fn apply(&self, snapshot: vrcx_0_runtime_host_desktop::PrivacyLockSnapshot, cx: &mut App) {
        if let Some(host) = self.host.upgrade() {
            host.update(cx, |host, cx| host.apply(snapshot, cx));
        }
    }

    /// `useLockSubmit` for the unlock code: a wrong code clears the field.
    fn submit_unlock(&mut self, value: String, cx: &mut Context<Self>) {
        if value.is_empty() || self.submitting {
            return;
        }
        self.submitting = true;
        self.error.clear();
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let outcome = run(backend, Call::Unlock(value)).await;
            let _ = this.update(cx, |this, cx| {
                this.submitting = false;
                match outcome {
                    Outcome::Done(snapshot) => this.apply(snapshot, cx),
                    other => {
                        this.error = failure_text(&other, cx);
                        this.code.update(cx, |otp, _| otp.set_value(""));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `RecoverForm`'s submit: clears the lock with the account password.
    fn submit_recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recover) = self.recover.as_mut() else {
            return;
        };
        let password = recover.password.read(cx).value().to_string();
        if password.is_empty() || recover.submitting {
            return;
        }
        recover.submitting = true;
        recover.error.clear();
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = run(backend, Call::ClearPassword(password)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let message = failure_text(&outcome, cx);
                let Some(recover) = this.recover.as_mut() else {
                    return;
                };
                recover.submitting = false;
                let input = recover.password.clone();
                match outcome {
                    Outcome::Done(snapshot) => this.apply(snapshot, cx),
                    _ => {
                        recover.error = message;
                        // `setPassword('')`.
                        input.update(cx, |i, cx| i.set_value("", window, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setRecovering(true)`: the method starts as the password when the
    /// account has one saved, else QR.
    fn open_recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self
            .host
            .upgrade()
            .is_some_and(|h| h.read(cx).has_saved_password());
        let placeholder = t("privacy_lock.field.account_password", cx);
        let password = secret_input_state(&placeholder, "", window, cx);
        let enter = cx.subscribe_in(
            &password,
            window,
            |this: &mut LockScreen, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_recover(window, cx),
                InputEvent::Change => {
                    if let Some(recover) = this.recover.as_mut() {
                        recover.error.clear();
                    }
                    cx.notify();
                }
                _ => {}
            },
        );
        self._subscriptions.push(enter);
        let method = if saved { Method::Password } else { Method::Qr };
        self.recover = Some(Recover {
            method,
            has_saved_password: saved,
            password,
            qr: None,
            error: String::new(),
            submitting: false,
        });
        self.ensure_qr(cx);
        cx.notify();
    }

    /// `{method === 'qr' ? <PrivacyLockQrVerification /> : null}`.
    fn ensure_qr(&mut self, cx: &mut Context<Self>) {
        let (session, host) = (self.session.clone(), self.host.clone());
        let Some(recover) = self.recover.as_mut() else {
            return;
        };
        match (recover.method, recover.qr.is_some()) {
            (Method::Qr, false) => {
                recover.qr = Some(cx.new(|cx| QrVerify::new(&session, host, None, cx)));
            }
            (Method::Password, true) => {
                if let Some(qr) = recover.qr.take() {
                    qr.update(cx, |qr, cx| qr.stop(cx));
                }
            }
            _ => {}
        }
    }

    fn close_recover(&mut self, cx: &mut Context<Self>) {
        self.dispose(cx);
        self.recover = None;
        cx.notify();
    }

    /// `runAction`: background mode or logout.
    fn run_action(&mut self, action: Pending, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.pending = Some(action);
        self.action_error.clear();
        cx.notify();
        match action {
            Pending::Background => self.start_background(cx),
            Pending::Logout => self.logout(cx),
        }
    }

    /// `startBackgroundModeForCurrentSession`.
    fn start_background(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.pending = None;
            return;
        };
        let ctx = crate::platform::Ctx { backend };
        let this = cx.weak_entity();
        crate::platform::tray::start_background_then(&ctx, cx, move |result, cx| {
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                if let Err(error) = result {
                    this.action_error = failed_text(&error, cx);
                }
                cx.notify();
            });
        });
    }

    /// `logoutWithoutConfirmation`: `appVrchatAuthSessionEnd` with
    /// `{ kind: 'logout' }`. Only the user's own click on Log out runs it.
    fn logout(&mut self, cx: &mut Context<Self>) {
        let (backend, name) = {
            let s = self.session.read(cx);
            (
                s.backend.clone(),
                s.current_user
                    .get("displayName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        };
        let Some(backend) = backend else {
            self.pending = None;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(json!({ "kind": "logout" }))
                        .map_err(|e| e.to_string())?;
                    h.end_login_session(input)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                match result {
                    Ok(()) if !name.is_empty() => {
                        let title = t_with("message.auth.logout_greeting", &[("name", name)], cx);
                        toast(ToastKind::Success, title, cx);
                    }
                    Ok(()) => {}
                    Err(error) => this.action_error = failed_text(&error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn status_dot(active: bool, cx: &App) -> gpui::Div {
        let p = theme(cx).palette();
        div().flex_none().size(px(8.)).rounded_full().bg(if active {
            p.get("status-online")
        } else {
            p.alpha("muted-foreground", 40.)
        })
    }

    fn link(id: &'static str, label_text: impl Into<gpui::SharedString>, cx: &App) -> Button {
        Button::new(id, label_text)
            .variant(ButtonVariant::Link)
            .size(ButtonSize::Xs)
            .text_color(theme(cx).palette().get("muted-foreground"))
    }

    fn unlock_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        InputOtp::new("privacy-lock-code", &self.code)
                            .masked()
                            .large(),
                    )
                    .children(
                        (!self.error.is_empty()).then(|| field_error(self.error.clone(), cx)),
                    ),
            )
            .child(
                Self::link(
                    "privacy-lock-forgot",
                    t("privacy_lock.action.forgot", cx),
                    cx,
                )
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.open_recover(window, cx));
                }),
            )
            .into_any_element()
    }

    fn recover_panel(&self, recover: &Recover, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let tabs = {
            let this = this.clone();
            Tabs::new(
                "privacy-lock-recover-method",
                [
                    t("privacy_lock.recover.method_password", cx),
                    t("privacy_lock.recover.method_qr", cx),
                ],
            )
            .selected(match recover.method {
                Method::Password => 0,
                Method::Qr => 1,
            })
            .on_select(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    if let Some(recover) = this.recover.as_mut() {
                        recover.method = if index == 1 {
                            Method::Qr
                        } else {
                            Method::Password
                        };
                    }
                    this.ensure_qr(cx);
                    cx.notify();
                });
            })
        };
        let body: AnyElement = match recover.method {
            Method::Password if recover.has_saved_password => {
                let submit = this.clone();
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .text_center()
                            .child(t("privacy_lock.recover.description", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                TextInput::new(&recover.password)
                                    .disabled(recover.submitting)
                                    .invalid(!recover.error.is_empty()),
                            )
                            .children(
                                (!recover.error.is_empty())
                                    .then(|| field_error(recover.error.clone(), cx)),
                            ),
                    )
                    .child(
                        Button::new(
                            "privacy-lock-clear-and-unlock",
                            t("privacy_lock.action.clear_and_unlock", cx),
                        )
                        .loading(recover.submitting)
                        .disabled(
                            recover.submitting || recover.password.read(cx).value().is_empty(),
                        )
                        .on_click(move |_, window, cx| {
                            submit.update(cx, |this, cx| this.submit_recover(window, cx));
                        }),
                    )
                    .into_any_element()
            }
            Method::Password => div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .text_center()
                .child(t("privacy_lock.recover.password_unavailable", cx))
                .into_any_element(),
            Method::Qr => div()
                .w_full()
                .children(recover.qr.clone())
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(12.))
            .child(div().flex().w_full().child(tabs))
            .child(div().w_full().pt(px(8.)).child(body))
            .child(
                Self::link("privacy-lock-back", t("privacy_lock.action.back", cx), cx).on_click(
                    move |_, _, cx| {
                        this.update(cx, |this, cx| this.close_recover(cx));
                    },
                ),
            )
            .into_any_element()
    }
}

impl Render for LockScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (indicator, ws_connected, endpoint, icon_url) = {
            let s = self.session.read(cx);
            (
                s.vrc_indicator.clone(),
                s.ws_connected,
                s.endpoint.clone(),
                s.current_user
                    .get("iconUrl")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        };
        // `!indicator || indicator === 'none'`.
        let servers_healthy = indicator.is_empty() || indicator == "none";
        let avatar_url = image_url(&icon_url, 128, &endpoint);
        let fallback = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon("lock", 24., p.get("muted-foreground")));
        let avatar = div()
            .flex_none()
            .size(px(64.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.get("muted"))
            .child(
                RemoteImage::new(avatar_url)
                    .size_hint(64.)
                    .rounded(32.)
                    .fallback(fallback),
            );
        let width = (css(window.viewport_size().width) - 48.).clamp(0., PANEL_WIDTH);
        let form = match &self.recover {
            Some(recover) => self.recover_panel(recover, cx),
            None => self.unlock_form(cx),
        };
        let busy = self.pending.is_some();
        let this = cx.entity();
        let action = |id: &'static str, key: &str, kind: Pending, this: Entity<LockScreen>| {
            Button::new(id, t(key, cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .loading(self.pending == Some(kind))
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.run_action(kind, cx));
                })
        };
        let background = action(
            "privacy-lock-background",
            "privacy_lock.action.background_mode",
            Pending::Background,
            this.clone(),
        );
        let logout = action(
            "privacy-lock-logout",
            "privacy_lock.action.logout",
            Pending::Logout,
            this,
        );
        div()
            .flex()
            .flex_col()
            .items_center()
            .w(px(width))
            .gap(px(20.))
            .p(px(24.))
            .rounded(px(16.))
            .bg(p.alpha("popover", 80.))
            .text_color(p.get("popover-foreground"))
            .shadow(vec![
                BoxShadow {
                    color: gpui::black().opacity(0.1),
                    offset: point(px(0.), px(10.)),
                    blur_radius: px(15.),
                    spread_radius: px(-3.),
                    inset: false,
                },
                BoxShadow {
                    color: p.alpha("foreground", 10.),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    inset: false,
                },
            ])
            .child(avatar)
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("privacy_lock.locked_title", cx)),
            )
            .child(form)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .w_full()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(Self::status_dot(servers_healthy, cx))
                            .child(t("status_bar.servers", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(Self::status_dot(ws_connected, cx))
                            .child(t("status_bar.realtime_connection", cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap(px(8.))
                    .child(background)
                    .child(logout),
            )
            .children((!self.action_error.is_empty()).then(|| {
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("destructive"))
                    .text_center()
                    .child(self.action_error.clone())
            }))
    }
}
