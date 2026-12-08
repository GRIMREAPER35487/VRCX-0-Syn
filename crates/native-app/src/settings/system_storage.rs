//! Window-storage preferences of the System tab. The TSX keeps these in the
//! backend's storage (`storageRepository`, not the config table):
//! `VRCX_StartAsMinimizedState`, `VRCX_CloseToTray`, `VRCX_SystemWindowFrame`,
//! `VRCX_ProxyEnabled` and `VRCX_ProxyServer`, as `"true"` / `"false"` text
//! (the proxy server as the trimmed text). The loaded snapshot keeps them as
//! `isStartAsMinimizedState`, `isCloseToTray`, `systemWindowFrame`,
//! `proxyEnabled` and `proxyServer`.

use gpui::{App, AppContext as _, Entity, Task};
use serde_json::{json, Value};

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
/// The task finishes when the write has.
pub fn save(session: &Entity<Session>, entries: Vec<StorageEntry>, cx: &mut App) -> Task<()> {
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
    cx.background_spawn(async move {
        let Some(backend) = backend else {
            return;
        };
        backend
            .call(move |h| {
                for (key, text) in writes {
                    h.storage_set(key.to_string(), text);
                }
                if let Err(error) = h.storage_flush() {
                    tracing::warn!("storage flush failed: {error}");
                }
            })
            .await;
    })
}
