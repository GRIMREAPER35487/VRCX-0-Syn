//! The Windows taskbar button's notification dot (`appSetTaskbarOverlayNotification`,
//! `commands/host/window.rs` `app__set_taskbar_overlay_notification`).
//!
//! The overlay icon itself is the shared `host-desktop` one (the same red
//! dot the WebView build draws); this only finds the main window's `HWND`
//! and forwards the flag. It does nothing off Windows.

use super::window_control;

/// `setTaskbarOverlayNotification(notify)`: shows or clears the dot on the
/// taskbar button.
pub fn set_notification(notify: bool) {
    if let Some(hwnd) = window_control::raw_handle() {
        vrcx_0_host_desktop::taskbar_overlay::set_taskbar_overlay_notification(hwnd, notify);
    }
}

/// `reapply_taskbar_overlay_notification`: draws the last dot again (the
/// window was shown again; the shell drops the overlay when it is hidden).
pub fn reapply() {
    if let Some(hwnd) = window_control::raw_handle() {
        vrcx_0_host_desktop::taskbar_overlay::reapply_taskbar_overlay_notification(hwnd);
    }
}
