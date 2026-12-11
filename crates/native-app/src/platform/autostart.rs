//! Start with the system and the window state a startup launch gets
//! (`src-tauri/src/bootstrap/autostart.rs`, `commands/host/window.rs`'s
//! `app__set_startup`).
//!
//! The entry is the one `tauri-plugin-autostart` writes: the `auto-launch`
//! crate's `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value named
//! `VRCX-0` (the Tauri `package_info().name`, the product name), the
//! executable and `--autostart`. It is therefore shared with the WebView
//! app: whichever one saved the setting last owns the entry.

use std::future::Future;

use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use vrcx_0_runtime_host_desktop::AutostartPlatform;

use super::launch::AUTOSTART_ARG;
use crate::backend::Backend;

/// The entry's name (`tauri.conf.json`'s `productName`).
pub const APP_NAME: &str = "VRCX-0";
/// `config:vrcx_startatwindowsstartup` as `db_config_bool` reads it.
const STARTUP_CONFIG_KEY: &str = "config:vrcx_startatwindowsstartup";

fn manager() -> Result<AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let exe = exe.to_str().ok_or("executable path is not UTF-8")?;
    let mut builder = AutoLaunchBuilder::new();
    builder
        .set_app_name(APP_NAME)
        .set_app_path(exe)
        .set_args(&[AUTOSTART_ARG]);
    builder.build().map_err(|error| error.to_string())
}

/// `TauriAutostartPlatform`.
pub struct NativeAutostart;

impl AutostartPlatform for NativeAutostart {
    fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let launch = manager()?;
        if enabled {
            launch
                .enable()
                .map_err(|error| format!("enable autostart: {error}"))
        } else {
            launch
                .disable()
                .map_err(|error| format!("disable autostart: {error}"))
        }
    }
}

/// `app__set_startup`: writes (or removes) the startup entry and stores
/// `StartAtWindowsStartup`, rolling the entry back if the store fails.
/// Resolves with the saved value. The settings toggle calls this
/// (`settings/system.rs`).
pub fn set_startup(backend: &Backend, enabled: bool) -> impl Future<Output = Result<bool, String>> {
    let task = backend.call(move |h| {
        h.set_autostart_preference(&NativeAutostart, enabled)
            .map_err(|error| error.to_string())
    });
    async move {
        task.await
            .unwrap_or_else(|| Err("runtime stopped".to_string()))
    }
}

/// `sync_autostart_from_db`: with the setting on, rewrites the startup entry
/// so it points at this executable. Never removes the entry.
pub fn sync_from_db(backend: &Backend) -> impl Future<Output = ()> {
    let task = backend.call(|h| {
        if h.try_config_bool(STARTUP_CONFIG_KEY, false) == Some(true) {
            if let Err(error) = NativeAutostart.set_enabled(true) {
                tracing::warn!(%error, "failed to synchronize autostart preference");
            }
        }
    });
    async move {
        let _ = task.await;
    }
}

/// What a startup launch does to the window (`AutostartWindowAction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupWindowAction {
    None,
    Minimize,
    HideToTray { start_background: bool },
}

/// `autostart_window_action`.
pub fn startup_window_action(
    launched_from_autostart: bool,
    start_minimized: bool,
    close_to_tray: bool,
    background_mode_enabled: bool,
    foreground_requested: bool,
) -> StartupWindowAction {
    if foreground_requested || !launched_from_autostart || !start_minimized {
        return StartupWindowAction::None;
    }
    if close_to_tray {
        return StartupWindowAction::HideToTray {
            start_background: background_mode_enabled,
        };
    }
    StartupWindowAction::Minimize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_minimized_to_tray_starts_background_when_enabled() {
        assert_eq!(
            startup_window_action(true, true, true, true, false),
            StartupWindowAction::HideToTray {
                start_background: true
            }
        );
    }

    #[test]
    fn autostart_minimized_to_tray_does_not_start_background_when_disabled() {
        assert_eq!(
            startup_window_action(true, true, true, false, false),
            StartupWindowAction::HideToTray {
                start_background: false
            }
        );
    }

    #[test]
    fn startup_foreground_request_overrides_the_window_action() {
        assert_eq!(
            startup_window_action(true, true, true, true, true),
            StartupWindowAction::None
        );
    }

    #[test]
    fn minimizes_without_close_to_tray() {
        assert_eq!(
            startup_window_action(true, true, false, true, false),
            StartupWindowAction::Minimize
        );
    }

    #[test]
    fn a_manual_launch_or_no_minimized_setting_shows_the_window() {
        assert_eq!(
            startup_window_action(false, true, true, true, false),
            StartupWindowAction::None
        );
        assert_eq!(
            startup_window_action(true, false, true, true, false),
            StartupWindowAction::None
        );
    }
}
