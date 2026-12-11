//! The Windows taskbar button's notification dot (`appSetTaskbarOverlayNotification`,
//! `commands/host/window.rs` `app__set_taskbar_overlay_notification`).
//!
//! The overlay icon itself is the shared `host-desktop` one (the same red
//! dot the WebView build draws); this only finds the main window's `HWND`
//! and forwards the flag. It does nothing off Windows.

use std::sync::atomic::{AtomicIsize, Ordering};

use gpui::{AnyWindowHandle, App};

/// The main window's `HWND`, 0 until first looked up.
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
fn hwnd_of(handle: AnyWindowHandle, cx: &mut App) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    handle
        .update(cx, |_, window, _| {
            match HasWindowHandle::window_handle(&*window).ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                _ => None,
            }
        })
        .ok()
        .flatten()
}

#[cfg(not(windows))]
fn hwnd_of(_: AnyWindowHandle, _: &mut App) -> Option<isize> {
    None
}

/// The first window is the app's main window.
fn main_hwnd(cx: &mut App) -> Option<isize> {
    match MAIN_HWND.load(Ordering::Acquire) {
        0 => {
            let handle = cx.windows().into_iter().next()?;
            let hwnd = hwnd_of(handle, cx)?;
            MAIN_HWND.store(hwnd, Ordering::Release);
            Some(hwnd)
        }
        hwnd => Some(hwnd),
    }
}

/// `setTaskbarOverlayNotification(notify)`: shows or clears the dot on the
/// taskbar button.
pub fn set_notification(notify: bool, cx: &mut App) {
    if let Some(hwnd) = main_hwnd(cx) {
        vrcx_0_host_desktop::taskbar_overlay::set_taskbar_overlay_notification(hwnd, notify);
    }
}

/// `reapply_taskbar_overlay_notification`: draws the last dot again (the
/// window was shown again; the shell drops the overlay when it is hidden).
pub fn reapply(cx: &mut App) {
    if let Some(hwnd) = main_hwnd(cx) {
        vrcx_0_host_desktop::taskbar_overlay::reapply_taskbar_overlay_notification(hwnd);
    }
}
