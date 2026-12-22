//! The automatic backup switch of the Profile backup card
//! (`useToolStatusSummaries`' `setEnabled` with
//! `confirmDisablingBackupWithRecorder` and `syncThenRemoveRecorder` of
//! `offlineRecordService.ts`): switching it off asks first when a recorder
//! is set up, fills in from it, logs it out and forgets it.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, AppContext as _, AsyncApp, Entity, Window};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use crate::backend::Backend;
use crate::dialogs::tools::offline_record::toast_action_failed;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};
use crate::session::Session;

/// `disablingBackup`: a second switch-off while the first asks is ignored.
static DISABLING: AtomicBool = AtomicBool::new(false);

/// Switches the automatic profile backup `enabled`; `done` runs once it is
/// settled (changed, cancelled or failed), to refresh the cards.
pub fn set_auto_backup(
    session: &Entity<Session>,
    enabled: bool,
    recorder_caught_up: bool,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(&mut App) + 'static,
) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let proceed = enabled || confirm_disabling(&backend, recorder_caught_up, handle, cx).await;
        if proceed {
            let saved = backend
                .call(move |h| {
                    let runtime = h.profile_backup();
                    let mut settings = runtime.settings();
                    settings.auto_enabled = enabled;
                    runtime.set_settings(settings).map(drop)
                })
                .await;
            match saved {
                Some(Ok(())) => cx.update(|cx| revisions::bump(Topic::ToolsStatus, cx)),
                Some(Err(error)) => {
                    let message = error.to_string();
                    cx.update(|cx| toast(ToastKind::Error, message, cx));
                }
                None => {}
            }
        }
        cx.update(done);
    })
    .detach();
}

/// `confirmDisablingBackupWithRecorder`.
async fn confirm_disabling(
    backend: &Backend,
    caught_up: bool,
    handle: gpui::AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    if DISABLING.swap(true, Ordering::AcqRel) {
        return false;
    }
    let ok = disable_with_recorder(backend, caught_up, handle, cx).await;
    DISABLING.store(false, Ordering::Release);
    ok
}

async fn disable_with_recorder(
    backend: &Backend,
    caught_up: bool,
    handle: gpui::AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    let settings = backend
        .call(|h| h.feed_logger().settings_view().map(|view| view.address))
        .await;
    let address = match settings {
        Some(Ok(address)) => address,
        _ => {
            toast_action_failed(cx);
            return false;
        }
    };
    if address.is_none() {
        return true;
    }
    let (title, description, confirm_text, cancel_text) = cx.update(|cx| {
        (
            t("offline_record.backup_off_confirm_title", cx).to_string(),
            t("offline_record.backup_off_confirm_description", cx).to_string(),
            t("offline_record.backup_off_confirm", cx).to_string(),
            t("common.actions.cancel", cx).to_string(),
        )
    });
    let asked = ask(
        cx,
        handle,
        Confirm {
            details: String::new(),
            title,
            description,
            confirm_text,
            cancel_text,
            destructive: true,
        },
    )
    .await;
    asked && sync_then_remove(backend, caught_up, handle, cx).await
}

/// `syncThenRemoveRecorder`.
async fn sync_then_remove(
    backend: &Backend,
    caught_up: bool,
    handle: gpui::AnyWindowHandle,
    cx: &mut AsyncApp,
) -> bool {
    // `syncRecorderBeforeLeaving`.
    if !caught_up {
        let synced = backend
            .call_async(|h| async move { h.feed_logger().sync_now().await.is_ok() })
            .await
            .unwrap_or(false);
        if !synced && !continue_after("sync", handle, cx).await {
            return false;
        }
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
        toast_action_failed(cx);
        return false;
    }
    true
}

/// `continueAfter`.
async fn continue_after(failure: &str, handle: gpui::AnyWindowHandle, cx: &mut AsyncApp) -> bool {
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
            details: String::new(),
            title,
            description,
            confirm_text,
            cancel_text,
            destructive: true,
        },
    )
    .await
}

/// `useModalStore.confirm`, awaited.
async fn ask(cx: &mut AsyncApp, handle: gpui::AnyWindowHandle, options: Confirm) -> bool {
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
