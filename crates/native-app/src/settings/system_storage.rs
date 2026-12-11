//! Window-storage preferences of the System tab. The TSX keeps these in the
//! backend's storage (`storageRepository`, not the config table):
//! `VRCX_StartAsMinimizedState`, `VRCX_CloseToTray`, `VRCX_SystemWindowFrame`,
//! `VRCX_ProxyEnabled` and `VRCX_ProxyServer`, as `"true"` / `"false"` text
//! (the proxy server as the trimmed text). The loaded snapshot keeps them as
//! `isStartAsMinimizedState`, `isCloseToTray`, `systemWindowFrame`,
//! `proxyEnabled` and `proxyServer`.

use gpui::{App, Entity, Task};
use serde_json::{json, Value};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use crate::session::Session;

/// A storage write: (snapshot key, storage key, value).
pub type StorageEntry = (&'static str, &'static str, Value);

pub const START_MINIMIZED: (&str, &str) = ("isStartAsMinimizedState", "VRCX_StartAsMinimizedState");
pub const CLOSE_TO_TRAY: (&str, &str) = ("isCloseToTray", "VRCX_CloseToTray");
pub const WINDOW_FRAME: (&str, &str) = ("systemWindowFrame", "VRCX_SystemWindowFrame");
pub const PROXY_ENABLED: (&str, &str) = ("proxyEnabled", "VRCX_ProxyEnabled");
pub const PROXY_SERVER: (&str, &str) = ("proxyServer", "VRCX_ProxyServer");

/// A bool flag entry for one of the constants above.
pub fn flag((snapshot, storage): (&'static str, &'static str), value: bool) -> StorageEntry {
    (snapshot, storage, json!(value))
}

/// `storageRepository.setString` + `patchPreferences`: patches the session's
/// snapshot at once and writes (and flushes) the storage in the background.
/// The task finishes when the write has, with whether it succeeded (a
/// failure has already toasted).
pub fn save(session: &Entity<Session>, entries: Vec<StorageEntry>, cx: &mut App) -> Task<bool> {
    save_or(
        session,
        entries,
        "view.settings.toast.failed_to_save_proxy_settings",
        cx,
    )
}

/// [`save`] with the title key a failed proxy write falls back to (the
/// login page's proxy dialog uses `view.auth.toast.failed_to_save_proxy_settings`).
pub fn save_or(
    session: &Entity<Session>,
    entries: Vec<StorageEntry>,
    proxy_failure_key: &'static str,
    cx: &mut App,
) -> Task<bool> {
    let backend = session.update(cx, |s, cx| {
        if !s.preferences.is_object() {
            s.preferences = json!({});
        }
        for (snapshot, _, value) in &entries {
            s.preferences[*snapshot] = value.clone();
        }
        cx.notify();
        s.backend.clone()
    });
    let writes: Vec<(&'static str, String)> = entries
        .iter()
        .map(|(_, key, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (*key, text)
        })
        .collect();
    let proxy = entries
        .iter()
        .any(|(_, key, _)| *key == PROXY_SERVER.1 || *key == PROXY_ENABLED.1);
    cx.spawn(async move |cx| {
        let Some(backend) = backend else {
            return false;
        };
        let failure = backend
            .call(move |h| {
                for (key, text) in writes {
                    h.storage_set(key.to_string(), text);
                }
                h.storage_flush().err().map(|e| e.to_string())
            })
            .await
            .flatten();
        let saved = failure.is_none();
        if let Some(message) = failure {
            tracing::warn!("storage flush failed: {message}");
            // `saveProxySettings` / `useSettingsCommit`: the error's own
            // message, else the setting's failure title.
            cx.update(|cx| {
                let title = if message.trim().is_empty() {
                    let key = if proxy {
                        proxy_failure_key
                    } else {
                        "view.settings.toast.failed_to_save_setting"
                    };
                    t(key, cx).to_string()
                } else {
                    message
                };
                crate::entity::actions::toast(ToastKind::Error, title, cx);
            });
        }
        saved
    })
}
