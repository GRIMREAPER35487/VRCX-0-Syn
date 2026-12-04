//! Windows-only opt-in to WebView2 software rendering (`--disable-gpu`).
//!
//! It frees the window's GPU memory (about 160 MB measured) for VR games, at a
//! small CPU cost while scrolling. WebView2 reads its arguments once, when the
//! first webview starts, so a change applies after a restart.

use crate::state::AppState;

const STORAGE_KEY: &str = "vrcx0.softwareRendering";
const MODE_ON: &str = "on";
#[cfg(target_os = "windows")]
const WEBVIEW2_ARGUMENTS_ENV: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
#[cfg(target_os = "windows")]
const DISABLE_GPU: &str = "--disable-gpu";

pub fn enabled(state: &AppState) -> bool {
    state.runtime_host().storage_get(STORAGE_KEY).as_deref() == Some(MODE_ON)
}

pub fn set(state: &AppState, enabled: bool) -> Result<(), String> {
    let host = state.runtime_host();
    if enabled {
        host.storage_set(STORAGE_KEY.to_string(), MODE_ON.to_string());
    } else {
        host.storage_remove(STORAGE_KEY);
    }
    host.storage_flush().map_err(|error| error.to_string())
}

/// Adds `--disable-gpu` to the WebView2 arguments when the setting is on.
/// Runs before every main window build; the environment is only touched once.
#[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
pub fn apply(state: &AppState) {
    #[cfg(target_os = "windows")]
    {
        static APPLIED: std::sync::Once = std::sync::Once::new();
        if !enabled(state) {
            return;
        }
        APPLIED.call_once(|| {
            let mut arguments = std::env::var_os(WEBVIEW2_ARGUMENTS_ENV).unwrap_or_default();
            if !arguments
                .to_string_lossy()
                .split_whitespace()
                .any(|arg| arg == DISABLE_GPU)
            {
                if !arguments.is_empty() {
                    arguments.push(" ");
                }
                arguments.push(DISABLE_GPU);
                std::env::set_var(WEBVIEW2_ARGUMENTS_ENV, arguments);
            }
            tracing::info!("WebView2 software rendering is on");
        });
    }
}
