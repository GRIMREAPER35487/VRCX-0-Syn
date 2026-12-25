//! The sign-in actions of `useLoginPageState` / `authExecutionService`:
//! validation, `start_login_session`, saved accounts and their removal.

use std::time::Duration;

use gpui::{App, Context, SharedString, Window};
use vrcx_0_application::auth::{
    LoginFailureKind, LoginSessionCancelInput, LoginSessionStartInput, LoginSessionState,
    SavedAuthSnapshot, SavedCredentialSnapshot,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use super::qr::QrView;
use super::{auto_login, Account, Busy, LoginPage};
use crate::entity::actions::{error_text, toast};
use crate::entity::modal::{confirm, Confirm};

/// How long the page waits for the runtime to start the session after the
/// sign-in succeeded before it gives the form back.
const FINISH_TIMEOUT: Duration = Duration::from_secs(45);

/// `SAVED_PASSWORD_TOAST_TIMEOUT_MS`.
const SAVED_PASSWORD_TOAST_TIMEOUT: Duration = Duration::from_secs(12);

/// Whether `snapshot` holds a saved password for `user_id`
/// (`offerToClearSavedPassword`'s `hasSavedPassword`).
pub(crate) fn has_saved_password(snapshot: &SavedAuthSnapshot, user_id: &str) -> bool {
    !user_id.is_empty()
        && snapshot
            .saved_credentials_list
            .iter()
            .any(|c| c.user.id == user_id && c.has_login_credentials)
}

/// `offerToClearSavedPassword`: after a QR (device) sign-in, an info toast
/// with a "Clear" action when the account still has a saved password
/// (`appVrchatAuthSavedPasswordClear`).
pub(crate) fn offer_to_clear_saved_password(
    backend: crate::backend::Backend,
    snapshot: &SavedAuthSnapshot,
    user_id: &str,
    cx: &mut App,
) {
    if !has_saved_password(snapshot, user_id) {
        return;
    }
    let Some(toaster) = cx
        .try_global::<crate::entity::actions::EntityActions>()
        .and_then(|a| a.toaster.clone())
    else {
        return;
    };
    let user_id = user_id.to_string();
    let options = vrcx_0_native_kit::panels::ToastOptions::new(
        ToastKind::Info,
        t("device_login.saved_password.title", cx),
    )
    .description(t("device_login.saved_password.description", cx))
    .timeout(Some(SAVED_PASSWORD_TOAST_TIMEOUT))
    .action(t("device_login.saved_password.clear", cx), move |_, cx| {
        let (backend, user_id) = (backend.clone(), user_id.clone());
        cx.spawn(async move |cx| {
            let result = backend
                .call(move |h| h.clear_saved_password(user_id).map_err(|e| e.to_string()))
                .await
                .unwrap_or_else(|| Err(String::new()));
            cx.update(|cx| match result {
                Ok(_) => toast(
                    ToastKind::Success,
                    t("device_login.saved_password.cleared", cx),
                    cx,
                ),
                Err(message) => {
                    let title = error_text(&message, "common.error.action_failed", cx);
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
    });
    toaster.update(cx, |toaster, cx| {
        toaster.show(options, cx);
    });
}

/// The saved accounts of a snapshot (`savedCredentialsList`), the ones with
/// a saved password first (`partitionSavedAccounts`).
pub(super) fn accounts_of(snapshot: &SavedAuthSnapshot) -> Vec<Account> {
    let mut accounts: Vec<Account> = snapshot
        .saved_credentials_list
        .iter()
        .map(account_of)
        .collect();
    accounts.sort_by_key(|a| !a.has_login_credentials);
    accounts
}

/// One `SavedCredentialRecord`.
pub(super) fn account_of(c: &SavedCredentialSnapshot) -> Account {
    Account {
        id: c.user.id.clone(),
        display_name: c.user.display_name.clone().unwrap_or_default(),
        username: c.user.username.clone().unwrap_or_default(),
        login_username: c.login_params.username.clone(),
        icon_url: c.user.icon_url.clone().unwrap_or_default(),
        has_login_credentials: c.has_login_credentials,
    }
}

/// `getLoginErrorMessage`: VRChat's known messages translated.
pub(super) fn failure_message(
    reason: &str,
    kind: LoginFailureKind,
    saved_login: bool,
    cx: &App,
) -> SharedString {
    if saved_login && kind == LoginFailureKind::InvalidCredentials {
        return t("view.auth.toast.saved_credentials_invalid", cx);
    }
    let message = reason.trim();
    let message = message
        .strip_prefix('"')
        .and_then(|m| m.strip_suffix('"'))
        .unwrap_or(message);
    let key = match message {
        "It looks like you're logging in from somewhere new! Check your email for a message from VRChat." => {
            Some("view.auth.toast.new_location_login")
        }
        "Invalid Username/Email or Password" => Some("view.auth.toast.invalid_credentials"),
        "Missing Credentials" => Some("view.auth.toast.missing_credentials"),
        "The stored browser session still requires interactive verification." => {
            Some("view.auth.toast.session_verification_required")
        }
        "2FA is required but no supported method was returned." => {
            Some("view.auth.toast.two_factor_unavailable")
        }
        _ => None,
    };
    match key {
        Some(key) => t(key, cx),
        None if reason.trim().is_empty() => t("view.auth.toast.failed_to_authenticate", cx),
        None => reason.to_string().into(),
    }
}

/// Whether the answer to `attempt` is still handled, and if so whether it is
/// a QR sign-in's. A success overtaken by the session getting its user
/// (`overtaken`) is still reported, once.
fn answer_for(
    attempt: u64,
    current: u64,
    busy: &Busy,
    overtaken: Option<&(u64, Busy)>,
    authenticated: bool,
) -> Option<bool> {
    if attempt == current {
        return Some(*busy == Busy::Device);
    }
    overtaken
        .filter(|(waiting, _)| authenticated && *waiting == attempt)
        .map(|(_, busy)| *busy == Busy::Device)
}

impl LoginPage {
    /// `validateLoginForm` then `executeManualLogin`.
    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.database_pending(cx) || self.auth_busy(cx) || self.challenge.is_some() {
            return;
        }
        let username = self.username.read(cx).value().trim().to_string();
        let password = self.password.read(cx).value().to_string();
        self.username_error = if username.is_empty() {
            t("view.login.validation.username_required", cx)
        } else {
            SharedString::default()
        };
        self.password_error = if password.is_empty() {
            t("view.login.validation.password_required", cx)
        } else {
            SharedString::default()
        };
        if !username.is_empty() && !password.is_empty() {
            let input = LoginSessionStartInput::Basic {
                username,
                password,
                save_credentials: self.save_credentials,
            };
            self.begin(input, Busy::Submitting, None, window, cx);
        }
        cx.notify();
    }

    /// `handleSavedCredentialLogin`: signs a saved account in; one without a
    /// password opens the form for it (`onUseOtherAccount(entry)`).
    pub(crate) fn login_saved(
        &mut self,
        account: &Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if account.id.is_empty() {
            return;
        }
        if !account.has_login_credentials {
            if !self.auth_busy(cx) {
                self.use_other_account(Some(account), window, cx);
            }
            return;
        }
        if self.database_pending(cx) || self.auth_busy(cx) {
            return;
        }
        let input = LoginSessionStartInput::SavedCredential {
            user_id: account.id.clone(),
        };
        self.begin(
            input,
            Busy::Saved(account.id.clone()),
            Some(account.name()),
            window,
            cx,
        );
    }

    /// `onUseOtherAccount`: the form, filled for `account` when given
    /// (`prepareSavedAccountLogin`).
    pub(crate) fn use_other_account(
        &mut self,
        account: Option<&Account>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `onCancelAutoLogin`: the form stops the countdown.
        auto_login::cancel_pending(cx);
        self.failure = None;
        self.manual = true;
        self.expired_account = false;
        self.prepared = account.filter(|a| !a.has_login_credentials).cloned();
        if let Some(account) = account {
            let name = if account.login_username.is_empty() {
                account.username.clone()
            } else {
                account.login_username.clone()
            };
            if !name.is_empty() {
                self.username
                    .update(cx, |i, cx| i.set_value(name, window, cx));
            }
            self.password
                .update(cx, |i, cx| i.set_value("", window, cx));
            self.username_error = SharedString::default();
            self.password_error = SharedString::default();
        }
        cx.notify();
    }

    /// `onBackToSavedAccounts`.
    pub(crate) fn back_to_saved(&mut self, cx: &mut Context<Self>) {
        self.prepared = None;
        self.manual = false;
        self.failure = None;
        cx.notify();
    }

    /// Starts a sign-in and handles its answer.
    pub(super) fn begin(
        &mut self,
        input: LoginSessionStartInput,
        busy: Busy,
        saved_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        // `cancelPendingAutoLogin`: a sign-in of the user's own wins.
        auto_login::cancel_pending(cx);
        self.busy = busy;
        self.failure = None;
        self.saved_name = saved_name;
        self.attempt += 1;
        self.last_input = Some(input.clone());
        let attempt = self.attempt;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let state = backend
                .call_async(move |h| async move { h.start_login_session(input).await })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.apply(state, attempt, false, window, cx)
            });
        })
        .detach();
    }

    /// What `start_login_session` / `respond_login_session` answered
    /// (`resolveLoginSessionState`). `responding` is a two-factor answer.
    pub(super) fn apply(
        &mut self,
        state: Option<LoginSessionState>,
        attempt: u64,
        responding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let authenticated = matches!(state, Some(LoginSessionState::Authenticated { .. }));
        // `executeDeviceLogin`: a QR sign-in's answer.
        let Some(device) = answer_for(
            attempt,
            self.attempt,
            &self.busy,
            self.overtaken.as_ref(),
            authenticated,
        ) else {
            return;
        };
        self.overtaken = None;
        let Some(state) = state else {
            let message = t("view.auth.toast.failed_to_authenticate", cx);
            return self.fail(message, cx);
        };
        match state {
            LoginSessionState::Authenticated { session, snapshot } => {
                if let Some(snapshot) = snapshot {
                    self.accounts = accounts_of(&snapshot);
                    self.accounts_loaded = true;
                    if device {
                        // `offerToClearSavedPassword`.
                        if let Some(backend) = self.session.read(cx).backend.clone() {
                            offer_to_clear_saved_password(backend, &snapshot, &session.user_id, cx);
                        }
                    }
                }
                self.challenge = None;
                self.last_input = None;
                self.device = None;
                self.qr = QrView::Closed;
                self.busy = Busy::Finishing;
                self.clear_form(window, cx);
                let message = match self.saved_name.take() {
                    Some(name) => t_with(
                        "view.auth.dynamic.authenticated_and_prepared_the_session_for_value",
                        &[("value", name)],
                        cx,
                    ),
                    None => t("common.label.authenticated_and_prepared_the_session", cx),
                };
                toast(ToastKind::Success, message, cx);
                if self.session.read(cx).ready() {
                    self.busy = Busy::Idle;
                } else {
                    // The runtime's phase event gives the session its user;
                    // if it never comes, give the form back.
                    let waiting = self.attempt;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(FINISH_TIMEOUT).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.attempt == waiting && this.busy == Busy::Finishing {
                                let message = t("view.auth.toast.failed_to_authenticate", cx);
                                this.fail(message, cx);
                            }
                        });
                    })
                    .detach();
                }
                cx.notify();
            }
            LoginSessionState::Challenge {
                attempt_id,
                mode,
                error,
                code_refused,
                ..
            } => match error {
                // 429 or 5xx: the code was not checked, so keep it and say why.
                Some(error) if responding && !code_refused => {
                    self.busy = Busy::Idle;
                    toast(ToastKind::Error, error, cx);
                    cx.notify();
                }
                error => self.show_challenge(
                    attempt_id,
                    mode.as_str().to_string(),
                    responding && error.is_some(),
                    window,
                    cx,
                ),
            },
            LoginSessionState::DeviceApproval {
                attempt_id,
                verification_url,
                expires_at,
            } => {
                if device {
                    self.show_device(attempt_id, verification_url, expires_at, window, cx);
                } else {
                    // Only the QR sign-in waits for an approval; end what
                    // the runtime began.
                    self.cancel_attempt(attempt_id, cx);
                    let message = t("device_login.failed_title", cx);
                    self.fail(message, cx);
                }
            }
            LoginSessionState::Failed {
                reason,
                kind,
                snapshot,
            } => {
                if let Some(snapshot) = snapshot {
                    self.accounts = accounts_of(&snapshot);
                    self.accounts_loaded = true;
                }
                if device {
                    self.fail_qr(&reason, kind, cx);
                } else {
                    let saved = self.saved_name.take().is_some();
                    let message = failure_message(&reason, kind, saved, cx);
                    self.fail(message, cx);
                }
            }
            LoginSessionState::Cancelled => {
                self.busy = Busy::Idle;
                self.challenge = None;
                self.last_input = None;
                self.device = None;
                self.qr = QrView::Closed;
                cx.notify();
            }
        }
    }

    /// Back to the form with the failure drawn above it
    /// (`showAuthFailureToast`).
    pub(super) fn fail(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.busy = Busy::Idle;
        self.challenge = None;
        self.last_input = None;
        self.device = None;
        self.qr = QrView::Closed;
        self.failure = Some(message);
        cx.notify();
    }

    /// `appVrchatAuthSessionCancel`.
    pub(super) fn cancel_attempt(&mut self, attempt_id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |_, _| {
            let _ = backend
                .call_async(move |h| async move {
                    h.cancel_login_session(LoginSessionCancelInput { attempt_id })
                        .await
                })
                .await;
        })
        .detach();
    }

    /// The trash button: confirms, then `delete_saved_credential`
    /// (`handleDeleteSavedAccount`).
    pub(crate) fn ask_remove(
        &mut self,
        account: &Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.auth_busy(cx) {
            return;
        }
        // `onCancelAutoLogin` before `onDeleteStart`.
        auto_login::cancel_pending(cx);
        let options = Confirm {
            details: String::new(),
            title: t("view.login.saved_account_remove.title", cx).to_string(),
            description: t_with(
                "view.login.saved_account_remove.description",
                &[("name", account.name())],
                cx,
            )
            .to_string(),
            confirm_text: t("view.login.saved_account_remove.confirm", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let page = cx.entity().downgrade();
        let id = account.id.clone();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |page, cx| page.remove(id, cx));
                }
            },
            window,
            cx,
        );
    }

    fn remove(&mut self, user_id: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.delete_saved_credential(user_id))
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Some(Ok(snapshot)) => {
                        this.accounts = accounts_of(&snapshot);
                        let message = t("message.auth.account_removed", cx);
                        toast(ToastKind::Success, message, cx);
                    }
                    Some(Err(error)) => {
                        let text = error.to_string();
                        let message = if text.is_empty() {
                            t("view.auth.toast.failed_to_remove_saved_account", cx)
                        } else {
                            text.into()
                        };
                        toast(ToastKind::Error, message, cx);
                    }
                    None => {
                        let message = t("view.auth.toast.failed_to_remove_saved_account", cx);
                        toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_success_the_session_overtook_is_still_answered() {
        let qr = Some((3, Busy::Device));
        assert_eq!(answer_for(3, 4, &Busy::Idle, qr.as_ref(), true), Some(true));
        let typed = Some((3, Busy::Submitting));
        assert_eq!(
            answer_for(3, 4, &Busy::Idle, typed.as_ref(), true),
            Some(false)
        );
    }

    #[test]
    fn other_late_answers_are_ignored() {
        let typed = Some((3, Busy::Submitting));
        assert_eq!(answer_for(3, 4, &Busy::Idle, typed.as_ref(), false), None);
        assert_eq!(answer_for(2, 4, &Busy::Idle, typed.as_ref(), true), None);
        assert_eq!(answer_for(3, 4, &Busy::Idle, None, true), None);
        assert_eq!(answer_for(4, 4, &Busy::Device, None, false), Some(true));
    }
}
