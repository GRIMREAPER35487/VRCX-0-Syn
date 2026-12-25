//! `registryBackupMaintenanceService.ts`: the VRChat registry backup
//! maintenance (`appRegistryBackupMaintenanceRun`) at startup and after an
//! update. When VRChat's registry settings are missing and a saved backup is
//! available the host asks for a restore: an alert, then the registry backup
//! tool, and the backup's date is acknowledged
//! (`appRegistryBackupRestorePromptAcknowledge`) so it is not asked again.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Entity};
use vrcx_0_application_game::RegistryBackupMaintenanceMode;
use vrcx_0_host_desktop::host_capabilities::{is_host_capability_available, HostCapability};
use vrcx_0_native_kit::i18n::t;

use crate::dialogs::tools::registry_backup;
use crate::session::Session;

/// `inFlightMaintenance`: one run at a time; a second caller joins it.
static IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// What `appRegistryBackupMaintenanceRun` returned that the prompt needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// `restorePromptBackupDate`.
    pub backup_date: Option<String>,
}

/// `performRegistryBackupMaintenance`: the prompt to show, if the run asks
/// for one (`restorePromptNeeded`).
pub fn prompt_of(needed: bool, backup_date: Option<String>) -> Option<Prompt> {
    needed.then_some(Prompt { backup_date })
}

/// `runStartupMaintenance` (reason `foreground-startup`).
pub fn on_startup(session: &Entity<Session>, cx: &mut App) {
    run(session, "foreground-startup", cx);
}

/// `runRegistryBackupMaintenance(reason)`: `foreground-startup` at the start,
/// `foreground-update` on an `appUpdateStatus` event. Skipped where the host
/// has no registry preferences.
pub fn run(session: &Entity<Session>, reason: &'static str, cx: &mut App) {
    if !is_host_capability_available(HostCapability::RegistryPrefs) {
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    if IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return;
    }
    let session = session.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(move |h| {
                h.registry_backup()
                    .maintenance_run(reason, RegistryBackupMaintenanceMode::Foreground)
                    .map(|r| (r.restore_prompt_needed, r.restore_prompt_backup_date))
                    .map_err(|e| e.to_string())
            })
            .await;
        IN_FLIGHT.store(false, Ordering::Release);
        let prompt = match result {
            Some(Ok((needed, date))) => {
                // It may have made a backup.
                cx.update(|cx| crate::revisions::bump(crate::revisions::Topic::ToolsStatus, cx));
                prompt_of(needed, date)
            }
            // `console.warn('Failed to run VRChat registry backup
            // maintenance')`, and the command's SQLite error dialog.
            Some(Err(error)) => {
                cx.update(|cx| super::report_sqlite_error(&error, cx));
                None
            }
            None => None,
        };
        let Some(prompt) = prompt else {
            return;
        };
        cx.update(|cx| ask_restore(&session, prompt, cx));
    })
    .detach();
}

/// The restore-needed alert, then the registry backup tool and the
/// acknowledgement of the backup's date.
fn ask_restore(session: &Entity<Session>, prompt: Prompt, cx: &mut App) {
    // `appEnsureMainWindow` / `focusWindow`.
    crate::platform::request_focus();
    let session = session.clone();
    super::with_window(cx, move |window, cx| {
        let title = t(
            "service.background_maintenance.label.vrchat_registry_backup",
            cx,
        )
        .to_string();
        let description = t(
            "service.background_maintenance.description.registry_backup_restore_description",
            cx,
        )
        .to_string();
        let backend = session.read(cx).backend.clone();
        let tool_session = session.clone();
        super::alert(
            title,
            description,
            move |window, cx| {
                // `setSystemHostOpen('registryBackupOpen', true)`.
                registry_backup::open(&tool_session, window, cx);
                crate::platform::request_focus();
                let (Some(backend), Some(date)) = (backend, prompt.backup_date) else {
                    return;
                };
                // The acknowledged date is the config value the next check
                // compares with (`VRChatRegistryLastRestoreCheck`).
                cx.spawn(async move |_| {
                    let _ = backend
                        .call(move |h| h.acknowledge_registry_backup_restore_prompt(&date))
                        .await;
                })
                .detach();
            },
            window,
            cx,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_needs_the_host_to_ask_for_it() {
        assert_eq!(prompt_of(false, Some("2026".into())), None);
        assert_eq!(
            prompt_of(true, Some("2026".into())),
            Some(Prompt {
                backup_date: Some("2026".into())
            })
        );
        assert_eq!(prompt_of(true, None), Some(Prompt { backup_date: None }));
    }
}
