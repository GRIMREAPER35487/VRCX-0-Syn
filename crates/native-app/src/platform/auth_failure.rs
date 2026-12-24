//! VRChat rejecting the session while the app runs (`src-tauri`'s
//! `bootstrap/notification.rs`): the window's session ends and the login
//! page shows (`end_expired_session`), background mode signs in again
//! (`recover_background_auth_after_failure`), and when that needs the user a
//! desktop notification says so.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vrcx_0_application_core::RuntimeVrchatAuthFailurePayload;
use vrcx_0_i18n::{text, ShellKey};
use vrcx_0_runtime_host_desktop::notification::DesktopNotifier as _;
use vrcx_0_runtime_host_desktop::{auth_failure, DesktopRuntimeHostState};

/// `AUTH_FAILURE_NOTIFICATION_COOLDOWN`.
const NOTIFICATION_COOLDOWN: Duration = Duration::from_secs(5);

/// The failure belongs to the session that is signed in now.
fn matches_scope(
    host: &DesktopRuntimeHostState,
    failure: &RuntimeVrchatAuthFailurePayload,
) -> bool {
    auth_failure::runtime_auth_failure_matches_scope(&host.auth_scope_snapshot(), failure)
}

/// `handle_runtime_auth_failure_recovery` and
/// `handle_runtime_auth_failure_notification`.
pub fn handle(
    host: &Arc<DesktopRuntimeHostState>,
    runtime: &tokio::runtime::Handle,
    failure: &RuntimeVrchatAuthFailurePayload,
) {
    let current = auth_failure::is_actionable_runtime_auth_failure(failure)
        && matches_scope(host, failure)
        && auth_failure::runtime_auth_failure_transport_matches(
            host.active_realtime_transport().as_ref(),
            failure.realtime_transport.as_ref(),
        );
    if !current {
        return;
    }
    let (task_host, task_failure) = (host.clone(), failure.clone());
    runtime.spawn(async move {
        if !matches_scope(&task_host, &task_failure) {
            return;
        }
        task_host.end_expired_session(&task_failure).await;
        task_host
            .recover_background_auth_after_failure(task_failure.reason)
            .await;
    });
    if auth_failure::should_show_runtime_auth_failure_notification(
        &host.backend_runtime_snapshot(),
        failure.status_code,
    ) {
        notify(host);
    }
}

/// `show_auth_failure_notification_once`: at most one per
/// [`NOTIFICATION_COOLDOWN`].
pub fn notify(host: &DesktopRuntimeHostState) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !claim_at(
        &mut LAST.lock().unwrap_or_else(|e| e.into_inner()),
        Instant::now(),
    ) {
        return;
    }
    let language = host.config_string("appLanguage", "en").to_ascii_lowercase();
    let shown = super::desktop_notifier::NativeDesktopNotifier.show(
        &text(&language, ShellKey::NativeShellNotificationAuthFailureTitle),
        Some(&text(
            &language,
            ShellKey::NativeShellNotificationAuthFailureBody,
        )),
        None,
        false,
        false,
        None,
    );
    if let Err(error) = shown {
        tracing::warn!(%error, "failed to show the auth failure notification");
    }
}

fn claim_at(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|at| now.duration_since(at) < NOTIFICATION_COOLDOWN) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_notification_per_cooldown() {
        let mut last = None;
        let start = Instant::now();
        assert!(claim_at(&mut last, start));
        assert!(!claim_at(&mut last, start + Duration::from_secs(4)));
        assert!(claim_at(&mut last, start + Duration::from_secs(5)));
    }
}
