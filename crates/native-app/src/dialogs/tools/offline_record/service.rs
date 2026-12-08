//! The backend side of the offline record dialog: the actions of
//! `offlineRecordModel.ts` / the dialog (`runThenRefreshStatus`), the error
//! text of `offlineRecordErrorMessage` and the recorder removal flow of
//! `offlineRecordService.ts` (`syncRecorderBeforeLeaving`,
//! `syncThenRemoveRecorder`).

use std::sync::Arc;

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{AnyWindowHandle, App, AppContext as _, AsyncApp};
use serde_json::{json, Value};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::feed_logger::{FeedLoggerError, SettingsCheck};

use super::model::{error_key, Probe};
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::settings::advanced_ops::Host;

/// A failed action: its message key (when the recorder gave a code) and
/// the error's own message.
pub(super) struct ActionError {
    key: Option<&'static str>,
    message: String,
}

impl ActionError {
    fn new(error: &FeedLoggerError) -> Self {
        let code = serde_json::to_value(error.code())
            .ok()
            .and_then(|value| value.as_str().map(str::to_string));
        Self {
            key: code.as_deref().and_then(error_key),
            message: error.to_string(),
        }
    }

    /// `offlineRecordErrorMessage`.
    pub(super) fn text(&self, cx: &App) -> String {
        match self.key {
            Some(key) => t_with(key, &[("message", self.message.clone())], cx).to_string(),
            None => t("offline_record.action_failed", cx).to_string(),
        }
    }
}

/// What the dialog asks the recorder to do.
pub(super) enum Action {
    /// `appFeedLoggerSettingsSave`.
    Connect {
        address: String,
        password: String,
    },
    PushSavedCredentials {
        save: bool,
    },
    PushCredentials {
        username: String,
        password: String,
        save: bool,
    },
    TwoFactor {
        method: String,
        code: String,
    },
    StartDeviceLogin,
    CancelDeviceLogin,
    SetWebhook {
        url: Option<String>,
        text: bool,
    },
    TestWebhook,
    /// `appFeedLoggerUnpair`.
    SignOut,
    SyncNow,
    /// `appFeedLoggerStatus`.
    #[allow(dead_code)]
    Status,
}

/// The probe after the action and, for a sync, its report (both as the
/// backend's JSON).
pub(super) struct Outcome {
    pub probe: Option<Value>,
    pub sync: Option<Value>,
}

fn err(error: FeedLoggerError) -> ActionError {
    ActionError::new(&error)
}

/// `runThenRefreshStatus`'s action and the status read after it.
pub(super) async fn perform(h: Arc<Host>, action: Action) -> Result<Outcome, ActionError> {
    let feed = h.feed_logger();
    let mut sync = None;
    match action {
        Action::Connect { address, password } => {
            let probe = match feed.verify_settings(address, password).await {
                SettingsCheck::Verified(verified) => feed.adopt_settings(verified).map_err(err)?,
                SettingsCheck::Unhealthy(probe) => probe,
                SettingsCheck::Invalid(error) => return Err(err(error)),
            };
            return Ok(Outcome {
                probe: serde_json::to_value(&probe).ok(),
                sync: None,
            });
        }
        Action::PushSavedCredentials { save } => {
            feed.push_saved_credentials(save).await.map_err(err)?;
        }
        Action::PushCredentials {
            username,
            password,
            save,
        } => {
            feed.push_credentials(username, password, save)
                .await
                .map_err(err)?;
        }
        Action::TwoFactor { method, code } => {
            feed.submit_two_factor(method, code).await.map_err(err)?;
        }
        Action::StartDeviceLogin => {
            feed.start_device_login().await.map_err(err)?;
        }
        Action::CancelDeviceLogin => feed.cancel_device_login().await.map_err(err)?,
        Action::SetWebhook { url, text } => {
            let format = serde_json::from_value(json!(if text { "text" } else { "discord" }))
                .map_err(|_| ActionError {
                    key: None,
                    message: String::new(),
                })?;
            feed.set_webhook(url, format).await.map_err(err)?;
        }
        Action::TestWebhook => feed.test_webhook().await.map_err(err)?,
        Action::SignOut => feed.unpair().await.map_err(err)?,
        Action::SyncNow => {
            let report = feed.sync_now().await.map_err(err)?;
            sync = serde_json::to_value(&report).ok();
        }
        Action::Status => {}
    }
    let probe = feed
        .probe()
        .await
        .ok()
        .and_then(|probe| serde_json::to_value(&probe).ok());
    Ok(Outcome { probe, sync })
}

/// `useBackfillHistory`: the backfill total and the recent runs
/// (`(at, inserted)`).
pub(super) fn backfill_history(h: &Host) -> Option<(u64, Vec<(i64, u32)>)> {
    let value = serde_json::to_value(h.feed_logger().backfill_history().ok()?).ok()?;
    let total = value.get("total")?.as_u64()?;
    let recent = value
        .get("recent")?
        .as_array()?
        .iter()
        .filter_map(|r| Some((r.get("at")?.as_i64()?, r.get("inserted")?.as_u64()? as u32)))
        .collect();
    Some((total, recent))
}

// ------------------------------------------------------- Removal flow

/// `useModalStore.confirm`, awaited.
pub(super) async fn ask(cx: &mut AsyncApp, handle: AnyWindowHandle, options: Confirm) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let shown = cx.update_window(handle, move |_, window, cx| {
        confirm(
            options,
            move |ok, _, _| {
                let _ = tx.send(ok);
            },
            window,
            cx,
        );
    });
    if shown.is_err() {
        return false;
    }
    rx.await.unwrap_or(false)
}

/// `continueAfter`.
async fn continue_after(failure: &str, handle: AnyWindowHandle, cx: &mut AsyncApp) -> bool {
    let (title, description, confirm_text, cancel_text) = cx.update(|cx| {
        (
            t(&format!("offline_record.{failure}_failed_title"), cx).to_string(),
            t(&format!("offline_record.{failure}_failed_description"), cx).to_string(),
            t("offline_record.continue_anyway", cx).to_string(),
            t("common.actions.cancel", cx).to_string(),
        )
    });
    ask(
        cx,
        handle,
        Confirm {
            title,
            description,
            confirm_text,
            cancel_text,
            destructive: true,
        },
    )
    .await
}

/// `syncRecorderBeforeLeaving`: `caught_up` when the recorder reports no
/// unsynced frames.
pub(super) async fn sync_recorder_before_leaving(
    backend: &Backend,
    caught_up: bool,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    if caught_up {
        return true;
    }
    let synced = backend
        .call_async(|h| async move { h.feed_logger().sync_now().await.is_ok() })
        .await
        .unwrap_or(false);
    synced || continue_after("sync", handle, cx).await
}

/// `syncThenRemoveRecorder`.
pub(super) async fn sync_then_remove_recorder(
    backend: &Backend,
    caught_up: bool,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    if !sync_recorder_before_leaving(backend, caught_up, handle, cx).await {
        return false;
    }
    let signed_out = backend
        .call_async(|h| async move { h.feed_logger().unpair().await.is_ok() })
        .await
        .unwrap_or(false);
    if !signed_out && !continue_after("sign_out", handle, cx).await {
        return false;
    }
    let cleared = backend
        .call(|h| h.feed_logger().clear_settings().is_ok())
        .await
        .unwrap_or(false);
    if !cleared {
        let title = cx.update(|cx| t("offline_record.action_failed", cx).to_string());
        cx.update(|cx| toast(ToastKind::Error, title, cx));
        return false;
    }
    true
}

/// `disablingBackup`: a second switch-off while the first asks is ignored.
static DISABLING_BACKUP: AtomicBool = AtomicBool::new(false);

/// Whether the recorder reports nothing left to sync.
async fn recorder_caught_up(backend: &Backend) -> bool {
    let probe = backend
        .call_async(|h| async move {
            let probe = h.feed_logger().probe().await.ok()?;
            serde_json::to_value(&probe).ok()
        })
        .await
        .flatten();
    probe
        .as_ref()
        .and_then(Probe::parse)
        .and_then(|probe| probe.status().map(|s| s.unsynced_frames == 0))
        .unwrap_or(false)
}

/// `confirmDisablingBackupWithRecorder`: with a recorder set up, asks and
/// then syncs, signs it out and forgets it; `true` when the automatic
/// backup may be switched off.
pub(in crate::dialogs::tools) async fn confirm_disabling_backup_with_recorder(
    backend: &Backend,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    if DISABLING_BACKUP.swap(true, Ordering::AcqRel) {
        return false;
    }
    let ok = disable_with_recorder(backend, handle, cx).await;
    DISABLING_BACKUP.store(false, Ordering::Release);
    ok
}

async fn disable_with_recorder(
    backend: &Backend,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    let settings = backend
        .call(|h| h.feed_logger().settings_view().map(|view| view.address))
        .await;
    let address = match settings {
        Some(Ok(address)) => address,
        _ => {
            let title = cx.update(|cx| t("offline_record.action_failed", cx).to_string());
            cx.update(|cx| toast(ToastKind::Error, title, cx));
            return false;
        }
    };
    if address.is_none() {
        return true;
    }
    let options = cx.update(|cx| Confirm {
        title: t("offline_record.backup_off_confirm_title", cx).to_string(),
        description: t("offline_record.backup_off_confirm_description", cx).to_string(),
        confirm_text: t("offline_record.backup_off_confirm", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    });
    if !ask(cx, handle, options).await {
        return false;
    }
    let caught_up = recorder_caught_up(backend).await;
    sync_then_remove_recorder(backend, caught_up, handle, cx).await
}
