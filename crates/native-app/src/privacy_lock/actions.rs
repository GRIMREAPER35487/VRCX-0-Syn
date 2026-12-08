//! `privacyLockService.ts`: the commands the lock screen and the password
//! dialog call, as the runtime's own methods.

use gpui::AppContext as _;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_runtime_host_desktop::{
    PrivacyLockDeviceStart, PrivacyLockOutcome, PrivacyLockSnapshot,
};

use super::model::{outcome_message, Message};
use crate::backend::Backend;

/// One privacy lock command (`appPrivacyLock*`).
pub(crate) enum Call {
    /// `engagePrivacyLock`.
    Engage,
    /// `unlockPrivacyLock`.
    Unlock(String),
    /// `setPrivacyLockPassword`.
    SetPassword(String),
    /// `changePrivacyLockPassword`: current, then new.
    ChangePassword(String, String),
    /// `clearPrivacyLockPassword`: the account password.
    ClearPassword(String),
}

/// What a command came to (`applyOutcome`'s `ok` against the rest).
pub(crate) enum Outcome {
    /// `ok`: the new state.
    Done(PrivacyLockSnapshot),
    /// A refusal the runtime named (`wrongPassword`, ...).
    Rejected(PrivacyLockOutcome),
    /// The call itself failed: the text, empty when there is none.
    Failed(String),
}

impl Outcome {
    fn of(result: Option<Result<PrivacyLockOutcome, String>>) -> Self {
        match result {
            Some(Ok(PrivacyLockOutcome::Ok { snapshot })) => Outcome::Done(snapshot),
            Some(Ok(other)) => Outcome::Rejected(other),
            Some(Err(error)) => Outcome::Failed(error),
            None => Outcome::Failed(String::new()),
        }
    }
}

/// Runs `call` on the runtime. Only the user's own submit reaches this.
pub(crate) async fn run(backend: Option<Backend>, call: Call) -> Outcome {
    let Some(backend) = backend else {
        return Outcome::Failed(String::new());
    };
    let result = backend
        .call(move |h| {
            let lock = h.privacy_lock();
            match call {
                Call::Engage => lock.engage(),
                Call::Unlock(password) => lock.unlock(&password),
                Call::SetPassword(password) => lock.set_password(&password),
                Call::ChangePassword(current, next) => lock.change_password(&current, &next),
                Call::ClearPassword(account) => lock.clear_with_account_password(&account),
            }
            .map_err(|e| e.to_string())
        })
        .await;
    Outcome::of(result)
}

/// `appPrivacyLockDeviceVerifyStart`.
pub(crate) async fn device_start(
    backend: Option<Backend>,
) -> Result<PrivacyLockDeviceStart, String> {
    let Some(backend) = backend else {
        return Err(String::new());
    };
    backend
        .call_async(|h| async move {
            h.privacy_lock()
                .start_device_verification(env!("CARGO_PKG_VERSION"))
                .await
        })
        .await
        .ok_or_else(String::new)
}

/// `waitPrivacyLockDeviceVerification`.
pub(crate) async fn device_wait(backend: Option<Backend>, attempt_id: String) -> Outcome {
    let Some(backend) = backend else {
        return Outcome::Failed(String::new());
    };
    let result = backend
        .call_async(move |h| async move {
            h.privacy_lock()
                .await_device_verification(&attempt_id)
                .await
                .map_err(|e| e.to_string())
        })
        .await;
    Outcome::of(result)
}

/// `appPrivacyLockDeviceVerifyCancel`.
pub(crate) fn device_cancel(backend: Option<Backend>, cx: &mut gpui::App) {
    let Some(backend) = backend else {
        return;
    };
    cx.background_spawn(async move {
        backend
            .call(|h| h.privacy_lock().cancel_device_verification())
            .await;
    })
    .detach();
}

/// A message for a refusal or failure: the outcome's, else the failure
/// text, else `privacy_lock.error.failed` (`userFacingErrorMessage`).
pub(crate) fn failure_text(outcome: &Outcome, cx: &gpui::App) -> String {
    match outcome {
        Outcome::Done(_) => String::new(),
        Outcome::Rejected(outcome) => message_text(outcome, cx),
        Outcome::Failed(error) => {
            vrcx_0_native_kit::layout::user_facing_error(error, &t("privacy_lock.error.failed", cx))
        }
    }
}

/// `privacyLockOutcomeMessage` as text.
pub(crate) fn message_text(outcome: &PrivacyLockOutcome, cx: &gpui::App) -> String {
    match outcome_message(outcome) {
        Some(Message::Key(key)) => t(key, cx).to_string(),
        Some(Message::Text(text)) => text,
        None => String::new(),
    }
}

/// `userFacingErrorMessage(error, t('privacy_lock.error.failed'))`.
pub(crate) fn failed_text(error: &str, cx: &gpui::App) -> String {
    vrcx_0_native_kit::layout::user_facing_error(error, &t("privacy_lock.error.failed", cx))
}
