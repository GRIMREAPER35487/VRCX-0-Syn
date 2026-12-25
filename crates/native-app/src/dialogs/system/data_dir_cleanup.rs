//! `DataDirCleanupHost.tsx`: after the start, the result of a data folder
//! change the previous run made (a toast), and the offer to delete the old
//! folder's data (a toast with an action, shown again every three days
//! until dismissed). The delete itself waits for the confirm.

use gpui::{App, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};

use super::toaster;
use crate::dialogs::settings_data_dir_migration::format_bytes;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::session::Session;
use crate::settings::advanced_ops;

/// The cleanup offer's toast.
const CLEANUP_TOAST_ID: &str = "data-dir-cleanup";

/// `REPROMPT_INTERVAL_MS`.
const REPROMPT_INTERVAL_MS: i64 = 3 * 24 * 60 * 60 * 1000;

/// A `DataDirCleanupPending`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub old_dir: String,
    pub bytes: u64,
    pub last_prompted_at: Option<String>,
    pub dismissed: bool,
}

impl Pending {
    fn of(value: &Value) -> Option<Self> {
        let pending = value.get("cleanupPending").filter(|v| !v.is_null())?;
        Some(Self {
            old_dir: pending.get("oldDir")?.as_str()?.to_string(),
            bytes: pending.get("bytes").and_then(Value::as_u64).unwrap_or(0),
            last_prompted_at: pending
                .get("lastPromptedAt")
                .and_then(Value::as_str)
                .map(str::to_string),
            dismissed: pending
                .get("dismissed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// The offer is due: not dismissed, and not shown in the last three days.
pub fn cleanup_prompt_due(pending: &Pending, now_ms: i64) -> bool {
    if pending.dismissed {
        return false;
    }
    let last = pending
        .last_prompted_at
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.timestamp_millis());
    match last {
        Some(last) => now_ms - last >= REPROMPT_INTERVAL_MS,
        None => true,
    }
}

/// `data_dir_migration.warning.<warning>`.
fn warning_key(warning: &str) -> String {
    format!("data_dir_migration.warning.{warning}")
}

/// Shows `options` on the app's toaster, if there is one.
fn show_toast(options: ToastOptions, cx: &mut App) {
    if let Some(toaster) = toaster(cx) {
        toaster.update(cx, |toaster, cx| toaster.show(options, cx));
    }
}

/// The toast for the result of the last folder change, if any
/// (`takeDataDirMigrationResult`).
fn show_result(result: &Value, cx: &mut App) {
    let Some(status) = result.get("status").and_then(Value::as_str) else {
        return;
    };
    let options = match status {
        "databaseOpenFailed" => ToastOptions::new(
            ToastKind::Error,
            t("data_dir_migration.result.failed_title", cx),
        )
        .description(t("data_dir_migration.result.database_open_failed", cx)),
        "interrupted" => ToastOptions::new(
            ToastKind::Warning,
            t("data_dir_migration.result.interrupted_title", cx),
        )
        .description(t("data_dir_migration.result.interrupted", cx)),
        "succeeded" => {
            let warnings: Vec<String> = result
                .get("warnings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|w| t(&warning_key(w), cx).to_string())
                .collect();
            let options = ToastOptions::new(
                ToastKind::Success,
                t("data_dir_migration.result.succeeded", cx),
            );
            if warnings.is_empty() {
                options
            } else {
                options.description(warnings.join(" "))
            }
        }
        _ => return,
    };
    show_toast(options, cx);
}

/// `confirmAndCleanup`: the confirm, then the delete and its toast.
fn confirm_and_cleanup(
    session: &Entity<Session>,
    pending: &Pending,
    window: &mut Window,
    cx: &mut App,
) {
    let options = Confirm {
        details: String::new(),
        title: t("data_dir_migration.cleanup.confirm_title", cx).to_string(),
        description: t_with(
            "data_dir_migration.cleanup.confirm_description",
            &[
                ("path", pending.old_dir.clone()),
                ("size", format_bytes(pending.bytes)),
            ],
            cx,
        )
        .to_string(),
        confirm_text: t("data_dir_migration.cleanup.action", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let session = session.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let Some(backend) = session.read(cx).backend.clone() else {
                return;
            };
            cx.spawn(async move |cx| {
                let report = backend
                    .call(|h| {
                        h.data_dir()
                            .cleanup_migrated_data()
                            .map_err(|e| e.to_string())
                            .and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
                    })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into()));
                cx.update(|cx| {
                    // Settings > Advanced shows what is pending.
                    if report.is_ok() {
                        if let Some(toaster) = toaster(cx) {
                            toaster.update(cx, |toaster, cx| {
                                toaster.dismiss_key(CLEANUP_TOAST_ID, cx)
                            });
                        }
                        crate::revisions::bump(crate::revisions::Topic::ToolsStatus, cx);
                    }
                    match report {
                        // Nothing was pending any more.
                        Ok(Value::Null) => {}
                        Ok(report) => {
                            let freed = format_bytes(
                                report
                                    .get("freedBytes")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                            let skipped = report
                                .get("skipped")
                                .and_then(Value::as_array)
                                .map_or(0, Vec::len);
                            let description = if skipped > 0 {
                                t_with(
                                    "data_dir_migration.cleanup.completed_with_skipped",
                                    &[("size", freed), ("count", skipped.to_string())],
                                    cx,
                                )
                            } else {
                                t_with("data_dir_migration.cleanup.freed", &[("size", freed)], cx)
                            };
                            let options = ToastOptions::new(
                                ToastKind::Success,
                                t("data_dir_migration.cleanup.completed", cx),
                            )
                            .description(description);
                            show_toast(options, cx);
                        }
                        Err(message) => toast(ToastKind::Error, message, cx),
                    }
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// The ready toast: "Clean up old data (size)", until dismissed.
fn show_cleanup_offer(session: &Entity<Session>, pending: Pending, cx: &mut App) {
    let options = ToastOptions::new(
        ToastKind::Success,
        t("data_dir_migration.cleanup.ready_title", cx),
    )
    .description(t_with(
        "data_dir_migration.cleanup.ready_description",
        &[("path", pending.old_dir.clone())],
        cx,
    ))
    .timeout(None)
    // `position: 'bottom-right'`.
    .position(ToastPosition::BottomRight)
    .key(CLEANUP_TOAST_ID)
    // The action only asks first: cancelling keeps the offer.
    .keep_open_on_action()
    .action(
        t_with(
            "data_dir_migration.cleanup.action_with_size",
            &[("size", format_bytes(pending.bytes))],
            cx,
        ),
        {
            let session = session.clone();
            move |window, cx| confirm_and_cleanup(&session, &pending, window, cx)
        },
    )
    .close_button();
    show_toast(options, cx);
}

/// `DataDirCleanupHost`'s `checkStartupResult`, once after the runtime
/// snapshot is in: `getAppDataDirState`, `takeDataDirMigrationResult`, the
/// result toast, and the cleanup offer (then `markDataDirCleanupPrompted`).
pub fn on_startup(session: &Entity<Session>, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let session = session.clone();
    cx.spawn(async move |cx| {
        let loaded = backend
            .call(|h| {
                let state = advanced_ops::data_dir_state(h)?;
                let result = h
                    .data_dir()
                    .take_last_result()
                    .map_err(|e| {
                        tracing::warn!("Failed to read the data directory migration result: {e}");
                        e
                    })
                    .ok()
                    .flatten()
                    .and_then(|r| serde_json::to_value(r).ok());
                Ok::<_, String>((state, result))
            })
            .await;
        let Some(Ok((state, result))) = loaded else {
            tracing::warn!("Failed to inspect data directory migration startup state");
            return;
        };
        cx.update(|cx| {
            if let Some(result) = &result {
                show_result(result, cx);
            }
            let Some(pending) = Pending::of(&state) else {
                return;
            };
            if !cleanup_prompt_due(&pending, vrcx_0_native_kit::dates::now_ms()) {
                return;
            }
            show_cleanup_offer(&session, pending, cx);
            // `markDataDirCleanupPrompted(new Date().toISOString())`.
            let prompted_at =
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            if let Some(backend) = session.read(cx).backend.clone() {
                cx.background_executor()
                    .spawn(async move {
                        let marked = backend
                            .call(move |h| h.data_dir().mark_cleanup_prompted(prompted_at))
                            .await;
                        if let Some(Err(error)) = marked {
                            tracing::warn!(
                                "Failed to record the data directory cleanup prompt: {error}"
                            );
                        }
                    })
                    .detach();
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pending(last: Option<&str>, dismissed: bool) -> Pending {
        Pending {
            old_dir: "C:/old".into(),
            bytes: 1,
            last_prompted_at: last.map(str::to_string),
            dismissed,
        }
    }

    #[test]
    fn the_offer_comes_back_after_three_days_unless_dismissed() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00.000Z")
            .unwrap()
            .timestamp_millis();
        let day = 24 * 60 * 60 * 1000;
        assert!(cleanup_prompt_due(&pending(None, false), at));
        assert!(!cleanup_prompt_due(&pending(None, true), at));
        let last = Some("2026-12-01T00:00:00.000Z");
        assert!(!cleanup_prompt_due(&pending(last, false), at + 2 * day));
        assert!(cleanup_prompt_due(&pending(last, false), at + 3 * day));
        assert!(cleanup_prompt_due(&pending(Some("junk"), false), at));
        assert!(!cleanup_prompt_due(&pending(last, true), at + 9 * day));
    }

    #[test]
    fn the_pending_cleanup_reads_from_the_data_dir_state() {
        let state = json!({"cleanupPending": {"oldDir": "C:/old", "bytes": 5, "dismissed": false}});
        let pending = Pending::of(&state).unwrap();
        assert_eq!(pending.old_dir, "C:/old");
        assert_eq!(pending.bytes, 5);
        assert!(pending.last_prompted_at.is_none());
        assert!(Pending::of(&json!({})).is_none());
        assert!(Pending::of(&json!({"cleanupPending": null})).is_none());
    }
}
