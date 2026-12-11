//! The two-factor step of `completeTwoFactorChallenge`: the authenticator
//! code (`totp`), a recovery code (`otp`) or the code VRChat emailed
//! (`emailOtp`), asked with the kit's OTP input (`ModalHost`'s `otpDialog`).

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight, Window};
use vrcx_0_application::auth::{
    LoginSessionCancelInput, LoginSessionRespondInput, TwoFactorMethod,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::extras::{focus_otp, InputOtp, OtpPattern, OtpState};
use vrcx_0_native_kit::forms::field_error;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::{Busy, LoginPage};

/// `OTP_CODE_LENGTH` and `RECOVERY_CODE_LENGTH`.
const OTP_CODE_LENGTH: usize = 6;
const RECOVERY_CODE_LENGTH: usize = 8;

/// The pending challenge.
pub(crate) struct Challenge {
    pub attempt_id: String,
    /// `emailOtp`, `otp` (recovery code) or `totp`.
    pub mode: String,
    pub otp: Entity<OtpState>,
    /// The last code was refused (`input_error`).
    pub error: bool,
}

/// `normalizeTwoFactorMode`.
fn normalize_mode(mode: &str) -> String {
    match mode {
        "emailOtp" | "otp" => mode.to_string(),
        _ => "totp".to_string(),
    }
}

/// The translation key prefix of a mode (`getLocalizedAuthPrompt`).
fn prompt_key(mode: &str) -> &'static str {
    match mode {
        "emailOtp" => "prompt.email_otp",
        "otp" => "prompt.otp",
        _ => "prompt.totp",
    }
}

impl LoginPage {
    /// A fresh code field for `mode`; filling it checks the code
    /// (`onComplete`).
    fn new_otp(&self, mode: &str, cx: &mut Context<Self>) -> Entity<OtpState> {
        let (length, pattern) = if mode == "otp" {
            (RECOVERY_CODE_LENGTH, OtpPattern::DigitsAndChars)
        } else {
            (OTP_CODE_LENGTH, OtpPattern::Digits)
        };
        let otp = cx.new(|cx| OtpState::new(length, pattern, cx));
        let page = cx.entity().downgrade();
        otp.update(cx, |state, _| {
            state.on_complete(move |code, window, cx| {
                let code = code.to_string();
                let _ = page.update(cx, |page, cx| page.verify(code, window, cx));
            });
        });
        otp
    }

    /// A challenge came back. `refused` is a wrong code: the attempt and
    /// mode stay (`next.error` in the TSX) and the field is cleared.
    pub(super) fn show_challenge(
        &mut self,
        attempt_id: String,
        mode: String,
        refused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = Busy::Idle;
        let otp = match self.challenge.as_mut() {
            Some(challenge) if refused => {
                challenge.error = true;
                challenge.otp.update(cx, |state, _| state.set_value(""));
                challenge.otp.clone()
            }
            _ => {
                let mode = normalize_mode(&mode);
                let otp = self.new_otp(&mode, cx);
                self.challenge = Some(Challenge {
                    attempt_id,
                    mode,
                    otp: otp.clone(),
                    error: false,
                });
                otp
            }
        };
        focus_otp(&otp, window, cx);
        cx.notify();
    }

    /// `appVrchatAuthSessionRespond` with the typed code.
    pub(crate) fn verify(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(challenge) = self.challenge.as_mut() else {
            return;
        };
        let code = code.trim().to_string();
        if self.busy == Busy::Verifying || code.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        challenge.error = false;
        let input = LoginSessionRespondInput {
            attempt_id: challenge.attempt_id.clone(),
            method: TwoFactorMethod::from(challenge.mode.as_str()),
            code,
        };
        self.busy = Busy::Verifying;
        self.attempt += 1;
        let attempt = self.attempt;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let state = backend
                .call_async(move |h| async move { h.respond_login_session(input).await })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.apply(state, attempt, true, window, cx)
            });
        })
        .detach();
    }

    /// The secondary button: the other code type, or a new email.
    fn secondary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(challenge) = self.challenge.as_ref() else {
            return;
        };
        if self.busy == Busy::Verifying {
            return;
        }
        match challenge.mode.as_str() {
            "emailOtp" => self.resend(window, cx),
            mode => {
                // `totp` <-> `otp`.
                let next = if mode == "totp" { "otp" } else { "totp" };
                let otp = self.new_otp(next, cx);
                if let Some(challenge) = self.challenge.as_mut() {
                    challenge.mode = next.to_string();
                    challenge.otp = otp.clone();
                    challenge.error = false;
                }
                focus_otp(&otp, window, cx);
                cx.notify();
            }
        }
    }

    /// "Resend Email": cancels the attempt and starts the same sign-in again.
    fn resend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(challenge), Some(input)) = (self.challenge.as_ref(), self.last_input.clone())
        else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let attempt_id = challenge.attempt_id.clone();
        self.busy = Busy::Verifying;
        self.attempt += 1;
        let attempt = self.attempt;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let state = backend
                .call_async(move |h| async move {
                    h.cancel_login_session(LoginSessionCancelInput { attempt_id })
                        .await;
                    h.start_login_session(input).await
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.apply(state, attempt, false, window, cx)
            });
        })
        .detach();
    }

    /// Cancel: ends the attempt and returns to the form
    /// (`AUTH_2FA_CANCELLED`).
    fn cancel_challenge(&mut self, cx: &mut Context<Self>) {
        if let Some(challenge) = self.challenge.take() {
            self.cancel_attempt(challenge.attempt_id, cx);
        }
        self.last_input = None;
        self.saved_name = None;
        self.busy = Busy::Idle;
        self.attempt += 1;
        cx.notify();
    }

    /// The two-factor card.
    pub(super) fn challenge_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let challenge = self.challenge.as_ref()?;
        let p = theme(cx).palette().clone();
        let prefix = prompt_key(&challenge.mode);
        let verifying = self.busy == Busy::Verifying;
        let code = challenge.otp.read(cx).value().to_string();
        let groups: Vec<usize> = if challenge.mode == "otp" {
            vec![4, 4]
        } else {
            vec![OTP_CODE_LENGTH]
        };
        let secondary_key = match challenge.mode.as_str() {
            "emailOtp" => "prompt.email_otp.resend",
            "otp" => "prompt.otp.use_totp",
            _ => "prompt.totp.use_otp",
        };
        let error = challenge
            .error
            .then(|| field_error(t(&format!("{prefix}.input_error"), cx), cx));
        let otp = InputOtp::new("login-otp", &challenge.otp).groups(groups);
        let card = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(16.))
            .p(px(16.))
            .rounded(radius_xl())
            .border_1()
            .border_color(p.get("foreground/10"))
            .bg(p.get("card"))
            .text_color(p.get("card-foreground"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(22.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t(&format!("{prefix}.header"), cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .text_color(p.get("muted-foreground"))
                            .child(t(&format!("{prefix}.description"), cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(otp)
                    .children(error),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("login-otp-secondary", t(secondary_key, cx))
                            .variant(ButtonVariant::Outline)
                            .disabled(verifying)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.secondary(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("login-otp-verify", t(&format!("{prefix}.verify"), cx))
                            .loading(verifying)
                            .disabled(verifying || code.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                let code = this
                                    .challenge
                                    .as_ref()
                                    .map(|c| c.otp.read(cx).value().to_string())
                                    .unwrap_or_default();
                                this.verify(code, window, cx);
                            })),
                    ),
            )
            .child(
                div().flex().justify_center().child(
                    Button::new("login-otp-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Link)
                        .size(ButtonSize::Sm)
                        .disabled(verifying)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_challenge(cx))),
                ),
            );
        Some(card.into_any_element())
    }
}
