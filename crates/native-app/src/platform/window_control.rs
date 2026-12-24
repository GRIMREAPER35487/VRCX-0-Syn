//! The main window as the tray and the second-instance wake see it: hide to
//! the tray on close (`VRCX_CloseToTray`), show and focus again, minimize.
//!
//! GPUI has no hide, so on Windows these go to the window's `HWND`
//! (`raw-window-handle`) like `window.hide()` / `window.show()` in
//! `bootstrap/window.rs`.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use gpui::{AnyWindowHandle, App, Window};

/// The main window's `HWND`, 0 until [`register`].
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
/// GPUI applies a window's saved bounds and shows it on the first
/// `activate_window` when it was created hidden: that first reveal must not
/// go through `ShowWindow` first.
static PLACED: AtomicBool = AtomicBool::new(false);
/// `storage_get("VRCX_CloseToTray") == "true"`, refreshed by the poll in
/// `platform::init` (or [`set_close_to_tray`]).
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(false);
/// The window is closing for good: the next close request goes through.
static QUITTING: AtomicBool = AtomicBool::new(false);
/// A tray icon exists (closing can hide to it), from the first [`register`].
static TRAY_AVAILABLE: AtomicBool = AtomicBool::new(false);

pub fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::Release);
}

pub fn close_to_tray() -> bool {
    CLOSE_TO_TRAY.load(Ordering::Acquire)
}

/// The app is exiting (the tray's Exit): close requests are not intercepted.
pub fn mark_quitting() {
    QUITTING.store(true, Ordering::Release);
}

/// What a close request does (the `CloseRequested` handler in `app.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Let the window close (the app quits when its last window closes).
    Close,
    /// Keep the window and hide it to the tray.
    HideToTray,
}

pub fn close_action(quitting: bool, close_to_tray: bool, tray_available: bool) -> CloseAction {
    if quitting || !close_to_tray || !tray_available {
        CloseAction::Close
    } else {
        CloseAction::HideToTray
    }
}

/// Registers the main window: remembers its handle and intercepts close
/// requests. Returns whether the window was found.
pub fn register(handle: AnyWindowHandle, tray_available: bool, cx: &mut App) -> bool {
    TRAY_AVAILABLE.store(tray_available, Ordering::Release);
    // A new window is created hidden: its first reveal lets GPUI show it.
    PLACED.store(false, Ordering::Release);
    handle
        .update(cx, |_, window, cx| {
            if let Some(hwnd) = hwnd_of(window) {
                MAIN_HWND.store(hwnd, Ordering::Release);
            }
            window.on_window_should_close(cx, move |window, cx| {
                match close_action(
                    QUITTING.load(Ordering::Acquire),
                    close_to_tray(),
                    tray_available,
                ) {
                    CloseAction::Close => {
                        QUITTING.store(true, Ordering::Release);
                        // GPUI removes it, as background mode does: letting
                        // Windows destroy it first leaves GPUI's teardown
                        // hiding, revoking and destroying a dead handle.
                        remove_after_hiding(window, cx);
                        false
                    }
                    CloseAction::HideToTray => {
                        hide();
                        super::post(super::PlatformEvent::HiddenToTray);
                        false
                    }
                }
            });
        })
        .is_ok()
}

/// [`register`] for a main window built again after background mode.
pub fn register_again(handle: AnyWindowHandle, cx: &mut App) {
    register(handle, TRAY_AVAILABLE.load(Ordering::Acquire), cx);
}

/// The main window was destroyed: nothing to show, hide or ask about.
pub fn forget() {
    MAIN_HWND.store(0, Ordering::Release);
}

#[cfg(windows)]
fn hwnd_of(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // `Window::window_handle` is GPUI's own (an `AnyWindowHandle`).
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
fn hwnd_of(_: &Window) -> Option<isize> {
    None
}

/// Hides `window`, then has GPUI remove it once Windows has reported it
/// inactive: removed while still shown, its deactivation arrives for a
/// window GPUI no longer knows.
pub fn remove_after_hiding(window: &mut Window, cx: &mut App) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd_of(window) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE};
        // Async: a synchronous hide would dispatch into GPUI mid-update.
        unsafe { ShowWindowAsync(hwnd as windows_sys::Win32::Foundation::HWND, SW_HIDE) };
    }
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(100))
            .await;
        let _ = handle.update(cx, |_, window, _| {
            // GPUI's teardown hides it again; hiding a hidden window returns
            // FALSE and GPUI logs whatever last error the thread holds.
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::Foundation::SetLastError(0)
            };
            window.remove_window()
        });
    })
    .detach();
}

#[cfg(windows)]
fn hwnd() -> Option<windows_sys::Win32::Foundation::HWND> {
    match MAIN_HWND.load(Ordering::Acquire) {
        0 => None,
        raw => Some(raw as windows_sys::Win32::Foundation::HWND),
    }
}

/// Flashes the main window's taskbar button until it is focused
/// (`request_user_attention(Informational)` in the Tauri app).
#[cfg(windows)]
pub fn flash_taskbar() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FlashWindowEx, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
    };
    let Some(hwnd) = hwnd() else {
        return;
    };
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: `info` is a valid FLASHWINFO for the call's duration.
    unsafe { FlashWindowEx(&info) };
}

/// The main window's raw `HWND`, once it is registered.
pub fn raw_handle() -> Option<isize> {
    match MAIN_HWND.load(Ordering::Acquire) {
        0 => None,
        raw => Some(raw),
    }
}

/// `window.hide()` + `set_skip_taskbar(true)`: a hidden window has no
/// taskbar button.
pub fn hide() {
    // `sidebar_auto_hide::park(app, true)`.
    super::sidebar_mode::park(true);
    #[cfg(windows)]
    if let Some(hwnd) = hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// `window.is_visible()` (a destroyed window is not).
pub fn is_visible() -> bool {
    !super::main_window::is_destroyed() && native_visible()
}

#[cfg(windows)]
fn native_visible() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    hwnd().is_none_or(|hwnd| unsafe { IsWindowVisible(hwnd) } != 0)
}

#[cfg(not(windows))]
fn native_visible() -> bool {
    true
}

/// `setWindowAlwaysOnTop` (`WebviewWindow.setAlwaysOnTop`) for the main
/// window. Returns whether the window accepted it (Windows only).
pub fn set_always_on_top(on: bool) -> bool {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        // SAFETY: a plain window call on the registered main window.
        return unsafe {
            SetWindowPos(
                hwnd,
                if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        } != 0;
    }
    let _ = on;
    false
}

/// `window.is_minimized()`.
pub fn is_minimized() -> bool {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
        return unsafe { IsIconic(hwnd) } != 0;
    }
    false
}

/// `window.is_focused()`: the main window is the foreground window.
pub fn is_focused() -> bool {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        return unsafe { GetForegroundWindow() } == hwnd;
    }
    false
}

/// `window.minimize()`.
pub fn minimize() {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE};
        unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
    }
}

/// `present_main_window`: show, restore if minimized, focus. The first
/// reveal of a window created hidden also lets GPUI place it. A window
/// destroyed for background mode is built again first (`ensure_main_window`).
pub fn reveal(cx: &mut App) {
    if super::main_window::current(cx).is_none() {
        // Built again after background mode: it shows once it has drawn,
        // as at startup. Showing it in the update that opened it sends
        // Windows messages while GPUI still holds the app.
        if super::main_window::ensure(cx).is_some() {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                cx.update(reveal);
            })
            .detach();
        }
        return;
    }
    let Some(handle) = super::main_window::ensure(cx) else {
        return;
    };
    // `sidebar_auto_hide::park(app, false)`.
    super::sidebar_mode::park(false);
    // `cancel_background_delay` in `present_main_window`.
    super::background_delay::cancel();
    let first = !PLACED.swap(true, Ordering::AcqRel);
    #[cfg(windows)]
    if !first {
        if let Some(hwnd) = hwnd() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                IsIconic, ShowWindow, SW_RESTORE, SW_SHOW,
            };
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
            }
        }
    }
    #[cfg(not(windows))]
    let _ = first;
    let _ = handle.update(cx, |_, window, _| window.activate_window());
    // The taskbar drops the overlay while the window is hidden.
    super::taskbar::reapply(cx);
    super::post(super::PlatformEvent::Revealed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_goes_to_the_tray_only_when_asked_and_possible() {
        assert_eq!(close_action(false, true, true), CloseAction::HideToTray);
        assert_eq!(close_action(false, false, true), CloseAction::Close);
        assert_eq!(close_action(false, true, false), CloseAction::Close);
        assert_eq!(close_action(true, true, true), CloseAction::Close);
    }
}
