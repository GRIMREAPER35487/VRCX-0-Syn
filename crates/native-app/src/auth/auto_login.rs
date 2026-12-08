//! The startup auto-login of `useLoginAutoLogin` / `executeReactAutoLogin`
//! (`authAutoLoginService.ts`): the delay with its countdown toast, the
//! `app__vrchat_auth_auto_login_start` call and what each outcome shows.
//!
//! [`run`] is what the session's startup task calls once the database is
//! ready. The login page shares three things with it through globals: the
//! countdown can be cancelled by any interaction ([`cancel_pending`], the
//! TSX's `cancelPendingAutoLogin`), and what an outcome leaves for the page
//! (a refreshed account list, an expired account to sign in again by hand,
//! a two-factor challenge) is handed over through [`Handoff`].

use std::fmt::Display;
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp, BorrowAppContext, Entity, Global, SharedString, WeakEntity};
use vrcx_0_application::auth::{
    AutoLoginOutcome, AutoLoginStartInput, AutoLoginTerminalOutcome, LoginFailureKind,
    LoginSessionCancelInput, LoginSessionState, SavedAuthSnapshot,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, Toaster};

use super::{calls, Account};
use crate::backend::Backend;
use crate::entity::actions::{toast, EntityActions};
use crate::session::Session;

/// `MAX_AUTO_LOGIN_DELAY_SECONDS`.
const MAX_AUTO_LOGIN_DELAY_SECONDS: i64 = 10;

/// The delay toast's key: each second updates it in place.
const DELAY_TOAST_KEY: &str = "auth-auto-login-delay";

/// How often a pending countdown looks for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// `normalizeAutoLoginDelaySeconds`: whole seconds, 0 to 10.
pub(crate) fn normalize_delay_seconds(seconds: i64) -> u64 {
    seconds.clamp(0, MAX_AUTO_LOGIN_DELAY_SECONDS) as u64
}

/// `Math.ceil(remainingMs / 1000)`: the seconds the countdown shows.
fn remaining_seconds(remaining: Duration) -> u64 {
    remaining.as_millis().div_ceil(1000) as u64
}

// ------------------------------------------------------------ Cancelling

/// `autoLoginAbortRef`: whether the delay is running and was cancelled.
#[derive(Default)]
struct Control {
    delaying: bool,
    cancelled: bool,
}

impl Global for Control {}

/// `cancelPendingAutoLogin`: stops the delay before the auto-login starts
/// (the login page calls this from every interaction). Once the sign-in is
/// under way there is nothing left to cancel.
pub(crate) fn cancel_pending(cx: &mut App) {
    if cx.has_global::<Control>() {
        cx.update_global::<Control, _>(|control, _| {
            if control.delaying {
                control.cancelled = true;
            }
        });
    }
}

fn cancelled(cx: &App) -> bool {
    cx.try_global::<Control>().is_some_and(|c| c.cancelled)
}

// -------------------------------------------------------------- Handoff

/// A saved account to sign in again by hand (`PendingLoginAccount`).
pub(super) struct PendingAccount {
    pub account: Account,
    /// `reason === 'expired'`.
    pub expired: bool,
}

/// A two-factor challenge the auto-login ran into.
pub(super) struct ChallengeHandoff {
    pub attempt_id: String,
    pub mode: String,
    pub user_id: String,
}

/// What the auto-login leaves for the login page.
#[derive(Default)]
pub(super) struct Handoff {
    /// `applySavedAuthSnapshot`: the saved accounts as of its snapshot.
    pub accounts: Option<Vec<Account>>,
    /// `usePendingLoginAccountStore.request`.
    pub pending: Option<PendingAccount>,
    pub challenge: Option<ChallengeHandoff>,
}

impl Global for Handoff {}

fn hand_over(cx: &mut App, f: impl FnOnce(&mut Handoff)) {
    let mut handoff = std::mem::take(cx.default_global::<Handoff>());
    f(&mut handoff);
    // Setting it wakes the login page.
    cx.set_global(handoff);
}

/// Whether the page has anything to take.
pub(super) fn handoff_pending(cx: &App) -> bool {
    cx.try_global::<Handoff>()
        .is_some_and(|h| h.accounts.is_some() || h.pending.is_some() || h.challenge.is_some())
}

pub(super) fn take_handoff(cx: &mut App) -> Handoff {
    if cx.has_global::<Handoff>() {
        std::mem::take(cx.global_mut::<Handoff>())
    } else {
        Handoff::default()
    }
}

// ---------------------------------------------------------------- Toasts

fn toaster(cx: &App) -> Option<Entity<Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|a| a.toaster.clone())
}

fn show_toast(options: ToastOptions, cx: &mut App) -> Option<u64> {
    let toaster = toaster(cx)?;
    Some(toaster.update(cx, |toaster, cx| toaster.show(options, cx)))
}

/// `authFailureToastIds`.
#[derive(Default)]
struct FailureToasts(Vec<u64>);

impl Global for FailureToasts {}

/// `showAuthFailureToast`: an error toast that stays (`timeout: 0`) with a
/// close button.
pub(super) fn show_failure_toast(title: impl Into<SharedString>, cx: &mut App) {
    let options = ToastOptions::new(ToastKind::Error, title)
        .timeout(None)
        .close_button();
    if let Some(id) = show_toast(options, cx) {
        cx.default_global::<FailureToasts>().0.push(id);
    }
}

/// `closeAuthFailureToasts`: a successful sign-in clears them.
pub(super) fn close_failure_toasts(cx: &mut App) {
    if !cx.has_global::<FailureToasts>() {
        return;
    }
    let ids = std::mem::take(&mut cx.global_mut::<FailureToasts>().0);
    if ids.is_empty() {
        return;
    }
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| {
            for id in ids {
                toaster.dismiss(id, cx);
            }
        });
    }
}

/// The `applyAutoLoginDelay` toast: "Signing in automatically in {n}s".
fn show_delay_toast(seconds: u64, cx: &mut App) {
    let title = t_with(
        "message.auto_login_delay_countdown",
        &[("seconds", seconds.to_string())],
        cx,
    );
    let options = ToastOptions::new(ToastKind::Info, title)
        .key(DELAY_TOAST_KEY)
        .timeout(Some(Duration::from_secs(seconds)));
    show_toast(options, cx);
}

fn close_delay_toast(cx: &mut App) {
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| toaster.dismiss_key(DELAY_TOAST_KEY, cx));
    }
}

// ----------------------------------------------------------------- Delay

/// `applyAutoLoginDelay` + `waitForAutoLoginDelay`: counts `seconds` down
/// with the toast. False when the countdown was cancelled.
async fn countdown(seconds: u64, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| {
        cx.set_global(Control {
            delaying: true,
            cancelled: false,
        })
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut shown = None;
    let completed = loop {
        if cx.update(|cx| cancelled(cx)) {
            break false;
        }
        let now = Instant::now();
        if now >= deadline {
            break true;
        }
        let remaining = deadline - now;
        let left = remaining_seconds(remaining);
        if shown != Some(left) {
            shown = Some(left);
            cx.update(|cx| show_delay_toast(left, cx));
        }
        cx.background_executor()
            .timer(remaining.min(CANCEL_POLL))
            .await;
    };
    cx.update(|cx| {
        close_delay_toast(cx);
        cx.set_global(Control::default());
    });
    completed
}

// ------------------------------------------------------------------- Run

/// `setStartupTask('auth', ...)`: the session's text, and whether the
/// sign-in itself is running (the login screen then waits).
fn set_status(session: &WeakEntity<Session>, text: String, signing_in: bool, cx: &mut AsyncApp) {
    let _ = session.update(cx, |s, cx| {
        s.auth = text.into();
        s.auto_login = signing_in;
        cx.notify();
    });
}

/// The account's name in the startup text (`displayName`).
fn display_name(snapshot: &SavedAuthSnapshot, user_id: &str) -> String {
    let credential = snapshot
        .saved_credentials_list
        .iter()
        .find(|c| c.user.id == user_id);
    let pick = |value: Option<&String>| {
        value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    credential
        .and_then(|c| pick(c.user.display_name.as_ref()))
        .or_else(|| credential.and_then(|c| pick(c.user.username.as_ref())))
        .or_else(|| {
            credential
                .map(|c| c.user.id.clone())
                .filter(|v| !v.is_empty())
        })
        .or_else(|| Some(user_id.to_string()).filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "saved account".to_string())
}

/// `executeReactAutoLogin` for the last signed-in account of `snapshot`:
/// the optional delay, the start call and its outcome. Returns the startup
/// text for [`Session::auth`]. The session's `auto_login` flag is raised
/// once the delay is over (the countdown leaves the page usable, and any
/// interaction cancels it) and left up for the caller to lower.
pub async fn run(
    backend: &Backend,
    snapshot: SavedAuthSnapshot,
    session: &WeakEntity<Session>,
    cx: &mut AsyncApp,
) -> SharedString {
    let user_id = snapshot
        .last_user_logged_in
        .clone()
        .unwrap_or_default()
        .trim()
        .to_string();
    if user_id.is_empty() {
        return "No saved login.".into();
    }
    let name = display_name(&snapshot, &user_id);
    set_status(
        session,
        format!("Restoring an existing browser session for {name}."),
        false,
        cx,
    );
    let delay = if snapshot.auto_login_delay_enabled {
        normalize_delay_seconds(snapshot.auto_login_delay_seconds)
    } else {
        0
    };
    if delay > 0 && !countdown(delay, cx).await {
        return "Automatic login countdown was cancelled.".into();
    }
    set_status(session, format!("Logging in as {name}\u{2026}"), true, cx);
    let start_id = user_id.clone();
    let outcome = backend
        .call_async(move |h| async move {
            h.start_auto_login(AutoLoginStartInput { user_id: start_id })
                .await
        })
        .await;
    let backend = backend.clone();
    cx.update(|cx| finish(outcome, &user_id, &name, backend, cx))
}

/// What each outcome shows and leaves for the login page.
fn finish<E: Display>(
    outcome: Option<Result<AutoLoginOutcome, E>>,
    user_id: &str,
    name: &str,
    backend: Backend,
    cx: &mut App,
) -> SharedString {
    match outcome {
        None => "Login task stopped.".into(),
        Some(Err(error)) => {
            // `automatic_login_failed_unexpectedly`.
            let text = error.to_string();
            let message = if text.trim().is_empty() {
                t("view.auth.toast.automatic_login_failed_unexpectedly", cx)
            } else {
                text.clone().into()
            };
            show_failure_toast(message, cx);
            format!("Login failed: {text}").into()
        }
        Some(Ok(AutoLoginOutcome::Terminal(AutoLoginTerminalOutcome::Throttled { snapshot }))) => {
            let accounts = calls::accounts_of(&snapshot);
            hand_over(cx, |h| h.accounts = Some(accounts));
            // The window flash and the system notification of
            // `frontend-auto-login-throttled` have no native counterpart yet.
            let message = t("message.auth.auto_login_failed", cx);
            show_failure_toast(message, cx);
            format!("Automatic login paused for {name} after too many attempts in the last hour.")
                .into()
        }
        Some(Ok(AutoLoginOutcome::Terminal(AutoLoginTerminalOutcome::Expired { snapshot }))) => {
            let accounts = calls::accounts_of(&snapshot);
            // `credential.user.id === throttleKey && !hasLoginCredentials`.
            let expired = snapshot
                .saved_credentials_list
                .iter()
                .find(|c| c.user.id == user_id && !c.has_login_credentials)
                .map(calls::account_of);
            hand_over(cx, |h| {
                h.accounts = Some(accounts);
                h.pending = expired.map(|account| PendingAccount {
                    account,
                    expired: true,
                });
            });
            "The previous browser session expired and no saved credentials are available for fallback auto-login."
                .into()
        }
        Some(Ok(AutoLoginOutcome::Session(state))) => match state {
            LoginSessionState::Authenticated { snapshot, .. } => {
                if let Some(snapshot) = snapshot {
                    let accounts = calls::accounts_of(&snapshot);
                    hand_over(cx, |h| h.accounts = Some(accounts));
                }
                close_failure_toasts(cx);
                let message = t("message.auth.auto_login_success", cx);
                toast(ToastKind::Success, message, cx);
                "Authenticated automatically.".into()
            }
            LoginSessionState::Challenge {
                attempt_id, mode, ..
            } => {
                // `completeTwoFactorChallenge`: the page asks for the code.
                let challenge = ChallengeHandoff {
                    attempt_id,
                    mode: mode.as_str().to_string(),
                    user_id: user_id.to_string(),
                };
                hand_over(cx, |h| h.challenge = Some(challenge));
                "Waiting for two-factor verification.".into()
            }
            LoginSessionState::DeviceApproval { attempt_id, .. } => {
                // QR approval is the login page's own flow; end this one.
                cx.spawn(async move |_| {
                    let _ = backend
                        .call_async(move |h| async move {
                            h.cancel_login_session(LoginSessionCancelInput { attempt_id })
                                .await
                        })
                        .await;
                })
                .detach();
                "Automatic login was cancelled.".into()
            }
            LoginSessionState::Failed {
                reason,
                kind,
                snapshot,
            } => {
                if let Some(snapshot) = snapshot {
                    let accounts = calls::accounts_of(&snapshot);
                    hand_over(cx, |h| h.accounts = Some(accounts));
                }
                report_failure(&reason, kind, cx);
                reason.into()
            }
            LoginSessionState::Cancelled => "Automatic login was cancelled.".into(),
        },
    }
}

/// The failure toasts of the TSX's catch: the translated reason (or
/// `auto_login_failed`), and `offline` when the network is down. The
/// system notification for `invalidCredentials` / `twoFactorUnavailable`
/// has no native counterpart yet.
fn report_failure(reason: &str, kind: LoginFailureKind, cx: &mut App) {
    let message = if reason.trim().is_empty() {
        t("message.auth.auto_login_failed", cx)
    } else {
        calls::failure_message(reason, kind, false, cx)
    };
    show_failure_toast(message, cx);
    if kind == LoginFailureKind::Network {
        let offline = t("message.auth.offline", cx);
        show_failure_toast(offline, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_is_whole_seconds_between_zero_and_ten() {
        assert_eq!(normalize_delay_seconds(-3), 0);
        assert_eq!(normalize_delay_seconds(0), 0);
        assert_eq!(normalize_delay_seconds(4), 4);
        assert_eq!(normalize_delay_seconds(10), 10);
        assert_eq!(normalize_delay_seconds(99), 10);
    }

    #[test]
    fn the_countdown_rounds_the_remaining_time_up() {
        assert_eq!(remaining_seconds(Duration::from_millis(5000)), 5);
        assert_eq!(remaining_seconds(Duration::from_millis(4001)), 5);
        assert_eq!(remaining_seconds(Duration::from_millis(1)), 1);
        assert_eq!(remaining_seconds(Duration::ZERO), 0);
    }
}
