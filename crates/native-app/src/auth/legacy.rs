//! The login page's "Migrate VRCX Data" button: `migrateLegacyVrcxData` /
//! `promptLegacyVrcxForceMigration` (`legacyVrcxMigrationService.ts`). It
//! asks the runtime whether a VRCX database can be imported, confirms the
//! replacement, checks that the old VRCX is closed and then requests the
//! migration, which restarts the app.

use gpui::{AnyWindowHandle, App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;

use crate::entity::actions::toast;
use crate::entity::modal::{confirm, confirm_with_alternative, Confirm, ConfirmChoice};
use crate::session::Session;
use crate::settings::advanced_ops as ops;

/// `LEGACY_MIGRATION_I18N_PREFIX`.
const CLEANUP: &str = "view.settings.advanced.advanced.database_cleanup";
/// `LEGACY_PROCESS_I18N_PREFIX`.
const PROCESS: &str = "message.database";

/// `promptLegacyVrcxForceMigration`.
pub(super) fn prompt(session: Entity<Session>, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let next = session.clone();
    ops::call_async(
        &session,
        ops::legacy_force_status,
        move |result, cx| match result {
            Err(error) => failure(handle, error, cx),
            Ok(status) => {
                if status.get("available").and_then(Value::as_bool) != Some(true) {
                    let reason = status
                        .get("reason")
                        .and_then(Value::as_str)
                        .filter(|r| !r.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            t(&format!("{CLEANUP}.legacy_migration_not_available"), cx).to_string()
                        });
                    alert(handle, reason, cx);
                    return;
                }
                let db_path = status
                    .get("dbPath")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .unwrap_or("%APPDATA%\\VRCX")
                    .to_string();
                let _ = handle.update(cx, |_, window, cx| {
                    confirm(
                        Confirm {
                            details: String::new(),
                            title: t(&format!("{CLEANUP}.legacy_migration_confirm_title"), cx)
                                .to_string(),
                            description: t_with(
                                &format!("{CLEANUP}.legacy_migration_confirm_description"),
                                &[("path", db_path)],
                                cx,
                            )
                            .to_string(),
                            confirm_text: t(&format!("{CLEANUP}.legacy_migration_confirm"), cx)
                                .to_string(),
                            cancel_text: t("common.actions.cancel", cx).to_string(),
                            destructive: true,
                        },
                        move |ok, _, cx| {
                            if ok {
                                check_process(next, handle, cx);
                            }
                        },
                        window,
                        cx,
                    );
                });
            }
        },
        cx,
    );
}

/// `showLegacyMigrationFailure`: an alert with a close button.
fn alert(handle: AnyWindowHandle, description: String, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        let close = t("common.actions.close", cx).to_string();
        confirm(
            Confirm {
                details: String::new(),
                title: t(&format!("{CLEANUP}.legacy_migration"), cx).to_string(),
                description,
                confirm_text: close.clone(),
                cancel_text: close,
                destructive: false,
            },
            |_, _, _| {},
            window,
            cx,
        );
    });
}

/// `legacy_migration_failed` with the error.
fn failure(handle: AnyWindowHandle, error: String, cx: &mut App) {
    let description = t_with(
        &format!("{CLEANUP}.legacy_migration_failed"),
        &[("error", error)],
        cx,
    )
    .to_string();
    alert(handle, description, cx);
}

/// `confirmLegacyVrcxProcessState`: while the old VRCX runs, an alert whose
/// confirm forces the migration and whose alternative checks again.
fn check_process(session: Entity<Session>, handle: AnyWindowHandle, cx: &mut App) {
    let next = session.clone();
    ops::call(
        &session,
        ops::legacy_running,
        move |result, cx| match result {
            Err(error) => failure(handle, error, cx),
            Ok(false) => request(next, handle, false, cx),
            Ok(true) => {
                let _ = handle.update(cx, |_, window, cx| {
                    confirm_with_alternative(
                        Confirm {
                            details: String::new(),
                            title: t(&format!("{PROCESS}.legacy_vrcx_running_title"), cx)
                                .to_string(),
                            description: t(
                                &format!("{PROCESS}.legacy_vrcx_running_description"),
                                cx,
                            )
                            .to_string(),
                            confirm_text: t(&format!("{PROCESS}.legacy_vrcx_force_migration"), cx)
                                .to_string(),
                            cancel_text: t("common.actions.cancel", cx).to_string(),
                            destructive: true,
                        },
                        Some(t(&format!("{PROCESS}.legacy_vrcx_check_again"), cx).to_string()),
                        move |choice, _, cx| match choice {
                            ConfirmChoice::Ok => request(next, handle, true, cx),
                            ConfirmChoice::Alternative => check_process(next, handle, cx),
                            ConfirmChoice::Cancel => {}
                        },
                        window,
                        cx,
                    );
                });
            }
        },
        cx,
    );
}

/// `appRequestLegacyVrcxForceMigration`: restarts when the runtime says so.
fn request(session: Entity<Session>, handle: AnyWindowHandle, allow_running: bool, cx: &mut App) {
    ops::call_async(
        &session,
        move |host| ops::legacy_force_request(host, allow_running),
        move |result, cx| match result {
            Ok(true) => cx.restart(),
            Ok(false) => toast(
                ToastKind::Warning,
                t(&format!("{CLEANUP}.legacy_migration_restart_manually"), cx),
                cx,
            ),
            Err(error) => failure(handle, error, cx),
        },
        cx,
    );
}
