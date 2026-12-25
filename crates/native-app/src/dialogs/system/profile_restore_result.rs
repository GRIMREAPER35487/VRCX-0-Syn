//! `ProfileRestoreResultHost.tsx`: after the start, the result of the
//! profile restore the previous run made. A success is a toast (with a
//! "Clear rollback" action while rollback data is retained); a failure is an
//! alert that says whether the data was rolled back or left unchanged and
//! why.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};

use super::toaster;
use crate::dialogs::tools::profile_backup::{
    confirm_and_clear_rollback, profile_restore_failure_key, PROFILE_RESTORE_ROLLBACK_TOAST_ID,
};
use crate::session::Session;

/// `startupRestoreResultChecked`.
static CHECKED: AtomicBool = AtomicBool::new(false);

/// A `ProfileRestoreResult` that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// `dataDisposition === 'rolledBack'`.
    pub rolled_back: bool,
    /// `failure.code`.
    pub code: Option<String>,
    pub source_file_name: String,
}

/// What the result asks the host to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Succeeded { source_file_name: String },
    Failed(Failure),
}

impl Outcome {
    /// Reads a `ProfileRestoreResult` (`status`, `dataDisposition`,
    /// `sourceFileName`, `failure.code`).
    pub fn parse(result: &Value) -> Option<Self> {
        let source_file_name = result
            .get("sourceFileName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        match result.get("status").and_then(Value::as_str)? {
            "succeeded" => Some(Outcome::Succeeded { source_file_name }),
            "failed" => Some(Outcome::Failed(Failure {
                rolled_back: result.get("dataDisposition").and_then(Value::as_str)
                    == Some("rolledBack"),
                code: result
                    .get("failure")
                    .and_then(|f| f.get("code"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                source_file_name,
            })),
            _ => None,
        }
    }
}

/// `restore_failed_rolled_back` / `restore_failed_unchanged`.
pub fn disposition_key(rolled_back: bool) -> &'static str {
    if rolled_back {
        "profile_backup.restore_failed_rolled_back"
    } else {
        "profile_backup.restore_failed_unchanged"
    }
}

/// `profileRestoreFailureKey(code)`, or the unknown reason without a failure.
pub fn failure_key(code: Option<&str>) -> &'static str {
    match code {
        Some(code) => profile_restore_failure_key(code),
        None => "profile_backup.restore_failure.unknown",
    }
}

/// Reads the last restore result once (`takeLastProfileRestoreResult`) and
/// shows it.
pub fn on_startup(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    if CHECKED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let session = session.clone();
    window
        .spawn(cx, async move |cx| {
            let taken = backend
                .call(|h| {
                    let runtime = h.profile_backup();
                    let result = runtime
                        .take_last_restore_result()
                        .ok()
                        .flatten()
                        .and_then(|r| serde_json::to_value(r).ok())?;
                    let rollback = runtime
                        .restore_rollback_state()
                        .ok()
                        .and_then(|s| serde_json::to_value(s).ok());
                    Some((result, rollback))
                })
                .await
                .flatten();
            let Some((result, rollback)) = taken else {
                return;
            };
            let Some(outcome) = Outcome::parse(&result) else {
                return;
            };
            let _ = cx.update(|window, cx| match outcome {
                Outcome::Succeeded { source_file_name } => {
                    let retained = rollback.as_ref().is_some_and(|state| {
                        state.get("count").and_then(Value::as_u64).unwrap_or(0) > 0
                            && state
                                .get("cleanupAllowed")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                    });
                    show_success(&session, retained, &source_file_name, cx);
                }
                Outcome::Failed(failure) => show_failure(&failure, window, cx),
            });
        })
        .detach();
}

/// The success toast: `restore_completed` with a persistent clear action
/// while rollback data is retained, otherwise `restore_succeeded`.
fn show_success(session: &Entity<Session>, retained: bool, source_file_name: &str, cx: &mut App) {
    let Some(toaster) = toaster(cx) else {
        return;
    };
    let options = if retained {
        let session = session.clone();
        ToastOptions::new(
            ToastKind::Success,
            t("profile_backup.restore_completed", cx),
        )
        .key(PROFILE_RESTORE_ROLLBACK_TOAST_ID)
        .description(t("profile_backup.rollback_retained_description", cx))
        .timeout(None)
        // `position: 'bottom-right'`.
        .position(ToastPosition::BottomRight)
        .close_button()
        // The action only asks first: cancelling keeps the offer.
        .keep_open_on_action()
        .action(t("profile_backup.clear_rollback", cx), move |window, cx| {
            confirm_and_clear_rollback(&session, window, cx)
        })
    } else {
        let options = ToastOptions::new(
            ToastKind::Success,
            t("profile_backup.restore_succeeded", cx),
        );
        if source_file_name.is_empty() {
            options
        } else {
            options.description(source_file_name.to_string())
        }
    };
    toaster.update(cx, |toaster, cx| toaster.show(options, cx));
}

/// The failure alert: the title, what happened to the data, and the reason
/// with the backup's file name.
fn show_failure(failure: &Failure, window: &mut Window, cx: &mut App) {
    let title = t("profile_backup.restore_failed_title", cx).to_string();
    let mut description = t(disposition_key(failure.rolled_back), cx).to_string();
    description.push_str("\n\n");
    description.push_str(&t(failure_key(failure.code.as_deref()), cx));
    if !failure.source_file_name.is_empty() {
        description.push('\n');
        description.push_str(&failure.source_file_name);
    }
    super::alert(title, description, |_, _| {}, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_success_carries_its_file_name() {
        let result = json!({"status": "succeeded", "dataDisposition": "replaced",
                            "sourceFileName": "a.vrcx0backup"});
        assert_eq!(
            Outcome::parse(&result),
            Some(Outcome::Succeeded {
                source_file_name: "a.vrcx0backup".into()
            })
        );
    }

    #[test]
    fn a_failure_reports_the_disposition_and_code() {
        let result = json!({"status": "failed", "dataDisposition": "rolledBack",
                            "sourceFileName": "b", "failure": {"code": "io"}});
        let Some(Outcome::Failed(failure)) = Outcome::parse(&result) else {
            panic!("not a failure");
        };
        assert!(failure.rolled_back);
        assert_eq!(failure.code.as_deref(), Some("io"));
        assert_eq!(
            disposition_key(true),
            "profile_backup.restore_failed_rolled_back"
        );
        assert_eq!(
            disposition_key(false),
            "profile_backup.restore_failed_unchanged"
        );
        assert_eq!(
            failure_key(failure.code.as_deref()),
            "profile_backup.error.io"
        );
    }

    #[test]
    fn a_failure_without_a_code_is_unknown() {
        let result = json!({"status": "failed", "dataDisposition": "unchanged",
                            "sourceFileName": ""});
        let Some(Outcome::Failed(failure)) = Outcome::parse(&result) else {
            panic!("not a failure");
        };
        assert!(!failure.rolled_back);
        assert_eq!(
            failure_key(failure.code.as_deref()),
            "profile_backup.restore_failure.unknown"
        );
        assert_eq!(Outcome::parse(&json!({"status": "other"})), None);
    }
}
