//! The pure side of the privacy lock: the phase the overlay follows
//! (`privacyLockPhase.ts`), outcome messages (`privacyLockOutcomeMessage.ts`)
//! and the password dialog's checks.

use vrcx_0_runtime_host_desktop::PrivacyLockOutcome;

/// `LOCK_CODE_LENGTH`.
pub(crate) const LOCK_CODE_LENGTH: usize = 4;

/// `PrivacyLockPhase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Inactive,
    Pending,
    Locked,
    Unlocked,
}

impl Phase {
    /// `covering`: the overlay is up.
    pub fn covering(self) -> bool {
        matches!(self, Phase::Pending | Phase::Locked)
    }
}

/// `resolvePrivacyLockPhase`: no signed-in user is inactive; a snapshot of
/// another user (the session has not caught up to this one) is pending; else the lock.
pub(crate) fn resolve_phase(current_user_id: &str, snapshot_user_id: &str, locked: bool) -> Phase {
    if current_user_id.is_empty() {
        Phase::Inactive
    } else if snapshot_user_id != current_user_id {
        Phase::Pending
    } else if locked {
        Phase::Locked
    } else {
        Phase::Unlocked
    }
}

/// A failure message: an i18n key, or the text the runtime gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    Key(&'static str),
    Text(String),
}

/// `privacyLockOutcomeMessage`; `None` for `ok`.
pub(crate) fn outcome_message(outcome: &PrivacyLockOutcome) -> Option<Message> {
    Some(match outcome {
        PrivacyLockOutcome::Ok { .. } => return None,
        PrivacyLockOutcome::WrongPassword => Message::Key("privacy_lock.error.wrong_password"),
        PrivacyLockOutcome::AccountPasswordUnavailable => {
            Message::Key("privacy_lock.error.account_password_unavailable")
        }
        PrivacyLockOutcome::PasswordNotSet => Message::Key("privacy_lock.error.password_not_set"),
        PrivacyLockOutcome::PasswordAlreadySet => {
            Message::Key("privacy_lock.error.password_already_set")
        }
        PrivacyLockOutcome::NoActiveSession => Message::Key("privacy_lock.error.no_session"),
        PrivacyLockOutcome::AccountMismatch => Message::Key("privacy_lock.error.account_mismatch"),
        PrivacyLockOutcome::DeviceCodeExpired => Message::Key("device_login.expired_title"),
        PrivacyLockOutcome::DeviceDenied => Message::Key("device_login.denied"),
        PrivacyLockOutcome::DeviceFailed { reason } if !reason.is_empty() => {
            Message::Text(reason.clone())
        }
        PrivacyLockOutcome::DeviceFailed { .. } => Message::Key("device_login.failed_title"),
        PrivacyLockOutcome::Cancelled => Message::Key("privacy_lock.error.verification_cancelled"),
    })
}

/// The password dialog's views (`DialogView`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogView {
    Create,
    Change,
    Clear,
}

impl DialogView {
    /// `VIEW_COPY`: title, description and submit label keys.
    pub fn copy(self) -> (&'static str, &'static str, &'static str) {
        match self {
            DialogView::Create => (
                "privacy_lock.setup.create_title",
                "privacy_lock.setup.create_description",
                "privacy_lock.action.set",
            ),
            DialogView::Change => (
                "privacy_lock.setup.change_title",
                "privacy_lock.setup.change_description",
                "privacy_lock.action.change",
            ),
            DialogView::Clear => (
                "privacy_lock.setup.clear_title",
                "privacy_lock.setup.clear_description",
                "privacy_lock.action.clear",
            ),
        }
    }
}

/// What `validateNewPassword` found wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CodeErrors {
    /// `privacy_lock.error.incomplete`.
    pub next: bool,
    /// `privacy_lock.error.mismatch`.
    pub confirm: bool,
    /// `privacy_lock.error.current_required`.
    pub current: bool,
}

impl CodeErrors {
    pub fn none(&self) -> bool {
        !(self.next || self.confirm || self.current)
    }
}

/// `validateNewPassword`: the new code is four digits, the confirmation
/// matches, and a change names the current code.
pub(crate) fn validate_new_password(
    view: DialogView,
    current: &str,
    new: &str,
    confirm: &str,
) -> CodeErrors {
    CodeErrors {
        next: new.chars().count() != LOCK_CODE_LENGTH,
        confirm: confirm != new,
        current: view == DialogView::Change && current.chars().count() != LOCK_CODE_LENGTH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_runtime_host_desktop::PrivacyLockSnapshot;

    fn ok() -> PrivacyLockOutcome {
        PrivacyLockOutcome::Ok {
            snapshot: PrivacyLockSnapshot {
                revision: 1,
                user_id: "usr_1".into(),
                locked: false,
                has_password: true,
            },
        }
    }

    #[test]
    fn the_overlay_follows_the_signed_in_users_lock() {
        assert_eq!(resolve_phase("", "usr_1", true), Phase::Inactive);
        // Unlocked: nothing covers the app.
        assert_eq!(resolve_phase("usr_1", "usr_1", false), Phase::Unlocked);
        assert!(!Phase::Unlocked.covering());
        // A snapshot of another user covers the app without a form.
        assert_eq!(resolve_phase("usr_1", "usr_other", false), Phase::Pending);
        assert!(Phase::Pending.covering());
        assert_eq!(resolve_phase("usr_1", "usr_1", true), Phase::Locked);
        assert!(Phase::Locked.covering());
        // Before any snapshot (empty user) a signed-in user is pending.
        assert_eq!(resolve_phase("usr_1", "", false), Phase::Pending);
    }

    #[test]
    fn outcomes_map_to_their_messages() {
        assert_eq!(outcome_message(&ok()), None);
        assert_eq!(
            outcome_message(&PrivacyLockOutcome::WrongPassword),
            Some(Message::Key("privacy_lock.error.wrong_password"))
        );
        assert_eq!(
            outcome_message(&PrivacyLockOutcome::DeviceCodeExpired),
            Some(Message::Key("device_login.expired_title"))
        );
        assert_eq!(
            outcome_message(&PrivacyLockOutcome::DeviceFailed {
                reason: "boom".into()
            }),
            Some(Message::Text("boom".into()))
        );
        assert_eq!(
            outcome_message(&PrivacyLockOutcome::DeviceFailed {
                reason: String::new()
            }),
            Some(Message::Key("device_login.failed_title"))
        );
        assert_eq!(
            outcome_message(&PrivacyLockOutcome::Cancelled),
            Some(Message::Key("privacy_lock.error.verification_cancelled"))
        );
    }

    #[test]
    fn a_new_code_needs_four_matching_digits() {
        let create = DialogView::Create;
        let short = validate_new_password(create, "", "123", "123");
        assert!(short.next && !short.confirm && !short.none());
        let apart = validate_new_password(create, "", "1234", "1235");
        assert!(!apart.next && apart.confirm);
        assert!(validate_new_password(create, "", "1234", "1234").none());
    }

    #[test]
    fn a_change_also_needs_the_current_code() {
        let errors = validate_new_password(DialogView::Change, "12", "1234", "1234");
        assert!(errors.current && !errors.next);
        assert!(validate_new_password(DialogView::Change, "4321", "1234", "1234").none());
    }

    #[test]
    fn each_view_has_its_own_copy() {
        assert_eq!(DialogView::Create.copy().2, "privacy_lock.action.set");
        assert_eq!(DialogView::Change.copy().2, "privacy_lock.action.change");
        assert_eq!(DialogView::Clear.copy().2, "privacy_lock.action.clear");
    }
}
