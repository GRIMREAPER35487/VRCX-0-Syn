//! Sidebar window mode and sidebar auto-hide: `windowModeService.ts`
//! (enter / restore, the saved bounds, the width limits),
//! `sidebarAutoHideService.ts` + `useSidebarAutoHide.ts` (the context the
//! state machine needs) and `src-tauri`'s `bootstrap/sidebar_auto_hide.rs`
//! (the edge-docking loop over `vrcx_0_runtime_host_desktop::sidebar_auto_hide`).
//!
//! The mode itself is a flag the shell reads ([`sidebar_mode`]): the shell
//! shows only the friends side panel at full width, no nav and the narrow
//! status bar. The window's geometry is changed with Win32 calls (GPUI has no
//! move or size-limit API), always from an async task so no GPUI state is
//! borrowed while the window procedure runs.
//!
//! Persisted like the WebView's `localStorage` keys, in the backend storage:
//! `VRCX_0_WindowDisplayMode`, `VRCX_0_NormalWindowBounds`,
//! `VRCX_0_SidebarWindowWidth`, `VRCX_0_WindowAlwaysOnTop` and
//! `VRCX_SidebarAutoHide`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App, Entity, Global};
use vrcx_0_host_desktop::sidebar_window::{NotificationStateCache, Point, Rect, Screen};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_runtime_host_desktop::sidebar_auto_hide::{
    visible_position, Action, Sample, SidebarAutoHide,
};

use super::window_control;
use crate::backend::Backend;
use crate::session::Session;

/// `SIDEBAR_WINDOW_MIN_WIDTH` / `SIDEBAR_WINDOW_MAX_WIDTH` /
/// `DEFAULT_SIDEBAR_WINDOW_WIDTH` (logical pixels).
pub const MIN_WIDTH: f64 = 320.;
pub const MAX_WIDTH: f64 = 600.;
pub const DEFAULT_WIDTH: f64 = 360.;
/// `DEFAULT_NORMAL_WINDOW_WIDTH`.
const DEFAULT_NORMAL_WIDTH: f64 = 1024.;

const DISPLAY_MODE_KEY: &str = "VRCX_0_WindowDisplayMode";
const NORMAL_BOUNDS_KEY: &str = "VRCX_0_NormalWindowBounds";
const SIDEBAR_WIDTH_KEY: &str = "VRCX_0_SidebarWindowWidth";
const ALWAYS_ON_TOP_KEY: &str = "VRCX_0_WindowAlwaysOnTop";
const AUTO_HIDE_KEY: &str = "VRCX_SidebarAutoHide";

/// How often the loop looks again while auto-hide has nothing to do.
const IDLE: Duration = Duration::from_millis(200);
/// How long the monitors are reused (`refresh_geometry`).
const SCREENS_TTL: Duration = Duration::from_secs(1);

static SIDEBAR: AtomicBool = AtomicBool::new(false);
/// A mode transition is running (`queueWindowModeTransition`).
static TRANSITION: AtomicBool = AtomicBool::new(false);
static ALWAYS_ON_TOP: AtomicBool = AtomicBool::new(false);
/// `useSidebarAutoHideStore().hydrated`.
static HYDRATED: AtomicBool = AtomicBool::new(false);
/// Sidebar mode was left for the login page and comes back after it.
static SUSPENDED_FOR_LOGIN: AtomicBool = AtomicBool::new(false);

/// What the transitions need from the app.
#[derive(Clone)]
struct ModeCtx {
    session: Entity<Session>,
    backend: Backend,
    window: AnyWindowHandle,
}

impl Global for ModeCtx {}

// ---------------------------------------------------------------- Pure part

/// The window as the mode logic sees it (`WindowGeometry`), in physical
/// pixels except for the scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub outer: Rect,
    pub inner_width: f64,
    pub inner_height: f64,
    pub scale: f64,
    pub maximized: bool,
    pub screens: Vec<Screen>,
}

impl Geometry {
    /// `currentWorkArea`: the monitor with the largest overlap.
    pub fn current_screen(&self) -> Option<&Screen> {
        self.screens
            .iter()
            .filter(|screen| overlap(screen.work_area, self.outer) > 0.)
            .max_by(|a, b| {
                overlap(a.work_area, self.outer).total_cmp(&overlap(b.work_area, self.outer))
            })
            .or(self.screens.first())
    }

    fn frame_width(&self) -> f64 {
        self.outer.width - self.inner_width
    }

    fn frame_height(&self) -> f64 {
        self.outer.height - self.inner_height
    }

    fn logical_width(&self) -> f64 {
        self.inner_width / self.scale.max(0.01)
    }

    fn logical_height(&self) -> f64 {
        self.inner_height / self.scale.max(0.01)
    }

    /// The window's own position with the given logical width.
    fn bounds_with_width(&self, width: f64) -> Bounds {
        Bounds {
            width,
            height: self.logical_height(),
            x: self.outer.x,
            y: self.outer.y,
        }
    }
}

fn overlap(a: Rect, b: Rect) -> f64 {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    width.max(0.) * height.max(0.)
}

/// `WindowBounds`: the size in logical pixels, the position in physical.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
}

/// `SavedNormalWindowBounds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
}

pub fn clamp(value: f64, minimum: f64, maximum: f64) -> f64 {
    value.max(minimum).min(maximum)
}

/// `clampPositionToWorkArea`.
pub fn clamp_position_to_work_area(
    area: Rect,
    outer_width: f64,
    outer_height: f64,
    x: f64,
    y: f64,
) -> Point {
    Point {
        x: clamp(x, area.x, area.x.max(area.x + area.width - outer_width)),
        y: clamp(y, area.y, area.y.max(area.y + area.height - outer_height)),
    }
}

/// `resolveSidebarWindowTarget`: the narrow bounds that keep the window's
/// right edge in place, and that edge.
pub fn resolve_sidebar_target(geometry: &Geometry, width: f64) -> (Bounds, f64) {
    let right_edge = geometry.outer.x + geometry.outer.width;
    let target_outer_width = width * geometry.scale + geometry.frame_width();
    let position = match geometry.current_screen() {
        Some(screen) => clamp_position_to_work_area(
            screen.work_area,
            target_outer_width,
            geometry.outer.height,
            right_edge - target_outer_width,
            geometry.outer.y,
        ),
        None => Point {
            x: right_edge - target_outer_width,
            y: geometry.outer.y,
        },
    };
    (
        Bounds {
            width,
            height: geometry.logical_height(),
            x: position.x,
            y: position.y,
        },
        right_edge,
    )
}

/// `resolveRestoreWorkArea`: the monitor holding the point, else the
/// window's own.
pub fn resolve_restore_screen(geometry: &Geometry, x: f64, y: f64) -> Option<&Screen> {
    geometry
        .screens
        .iter()
        .find(|screen| screen.work_area.contains(Point { x, y }))
        .or_else(|| geometry.current_screen())
}

/// `resolveInitialRestorePosition`.
pub fn resolve_initial_restore_position(
    saved: Option<SavedBounds>,
    area: Option<&Screen>,
    target_width: f64,
    fallback: &Geometry,
) -> Point {
    if let (Some(saved), Some(area)) = (saved, area) {
        if area.work_area.contains(Point {
            x: saved.x,
            y: saved.y,
        }) {
            return Point {
                x: saved.x,
                y: fallback.outer.y,
            };
        }
    }
    let Some(area) = area else {
        return fallback.outer.position();
    };
    let target_outer_width = target_width * area.scale + fallback.frame_width();
    Point {
        x: area.work_area.x + ((area.work_area.width - target_outer_width) / 2.).round(),
        y: fallback.outer.y,
    }
}

/// `readSavedNormalWindowBounds`.
pub fn parse_saved_bounds(raw: &str) -> Option<SavedBounds> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    if value.get("version")?.as_i64()? != 1 {
        return None;
    }
    let number = |key: &str| value.get(key)?.as_f64().filter(|n| n.is_finite());
    let (x, y, width) = (number("x")?, number("y")?, number("width")?);
    (width >= MIN_WIDTH).then_some(SavedBounds { x, y, width })
}

/// `saveNormalWindowBounds`'s value.
pub fn encode_saved_bounds(geometry: &Geometry) -> String {
    serde_json::json!({
        "version": 1,
        "x": geometry.outer.x,
        "y": geometry.outer.y,
        "width": geometry.logical_width(),
    })
    .to_string()
}

/// `readSidebarWindowWidth`.
pub fn parse_sidebar_width(raw: &str) -> Option<f64> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| clamp(n, MIN_WIDTH, MAX_WIDTH))
}

// ------------------------------------------------------------------- Win32

#[cfg(windows)]
mod win {
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible,
        IsZoomed, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_STYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE, SW_RESTORE,
        WS_MAXIMIZEBOX,
    };

    use super::{Bounds, Geometry, Point, Rect, Screen};

    fn hwnd(handle: isize) -> windows_sys::Win32::Foundation::HWND {
        handle as _
    }

    /// `GetDpiForMonitor` / `GetDpiForWindow` are looked up at run time (the
    /// crate's Win32 features do not include `HiDpi`).
    unsafe fn load_fn(library: &str, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
        let wide: Vec<u16> = library.encode_utf16().chain(Some(0)).collect();
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, name.as_ptr())
    }

    fn window_scale(handle: isize) -> f64 {
        type GetDpiForWindow =
            unsafe extern "system" fn(windows_sys::Win32::Foundation::HWND) -> u32;
        // SAFETY: `GetDpiForWindow` has this signature in user32.dll.
        unsafe {
            let Some(function) = load_fn("user32.dll", b"GetDpiForWindow\0") else {
                return 1.;
            };
            let function: GetDpiForWindow = std::mem::transmute(function);
            match function(hwnd(handle)) {
                0 => 1.,
                dpi => f64::from(dpi) / 96.,
            }
        }
    }

    fn monitor_scale(monitor: HMONITOR) -> f64 {
        type GetDpiForMonitor = unsafe extern "system" fn(HMONITOR, i32, *mut u32, *mut u32) -> i32;
        // SAFETY: `GetDpiForMonitor` has this signature in shcore.dll.
        unsafe {
            let Some(function) = load_fn("shcore.dll", b"GetDpiForMonitor\0") else {
                return 1.;
            };
            let function: GetDpiForMonitor = std::mem::transmute(function);
            let (mut x, mut y) = (0u32, 0u32);
            // MDT_EFFECTIVE_DPI.
            if function(monitor, 0, &mut x, &mut y) >= 0 && x > 0 {
                f64::from(x) / 96.
            } else {
                1.
            }
        }
    }

    fn rect(r: RECT) -> Rect {
        Rect {
            x: f64::from(r.left),
            y: f64::from(r.top),
            width: f64::from(r.right - r.left),
            height: f64::from(r.bottom - r.top),
        }
    }

    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        let screens = &mut *(data as *mut Vec<Screen>);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let bounds = rect(info.rcMonitor);
            screens.push(Screen {
                id: Arc::from(format!("position:{}:{}", bounds.x, bounds.y)),
                bounds,
                work_area: rect(info.rcWork),
                scale: monitor_scale(monitor),
            });
        }
        1
    }

    pub fn screens() -> Vec<Screen> {
        let mut screens: Vec<Screen> = Vec::new();
        // SAFETY: the callback only runs during this call and writes to
        // `screens`, which outlives it.
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(collect),
                &mut screens as *mut Vec<Screen> as LPARAM,
            );
        }
        screens
    }

    pub fn window_rect(handle: isize) -> Option<Rect> {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: `r` is a valid out parameter.
        (unsafe { GetWindowRect(hwnd(handle), &mut r) } != 0).then(|| rect(r))
    }

    pub fn geometry(handle: isize) -> Option<Geometry> {
        let outer = window_rect(handle)?;
        let mut client: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: `client` is a valid out parameter.
        if unsafe { GetClientRect(hwnd(handle), &mut client) } == 0 {
            return None;
        }
        Some(Geometry {
            outer,
            inner_width: f64::from(client.right - client.left),
            inner_height: f64::from(client.bottom - client.top),
            scale: window_scale(handle),
            maximized: unsafe { IsZoomed(hwnd(handle)) } != 0,
            screens: screens(),
        })
    }

    pub fn cursor() -> Option<Point> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: `point` is a valid out parameter.
        (unsafe { GetCursorPos(&mut point) } != 0).then(|| Point {
            x: f64::from(point.x),
            y: f64::from(point.y),
        })
    }

    pub fn is_visible(handle: isize) -> bool {
        unsafe { IsWindowVisible(hwnd(handle)) != 0 }
    }

    pub fn is_minimized(handle: isize) -> bool {
        unsafe { IsIconic(hwnd(handle)) != 0 }
    }

    pub fn is_maximized(handle: isize) -> bool {
        unsafe { IsZoomed(hwnd(handle)) != 0 }
    }

    /// The `SetWindowPos` result as `Result`.
    fn check(ok: i32) -> Result<(), String> {
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    /// `setWindowBounds`.
    pub fn apply_bounds(handle: isize, geometry: &Geometry, bounds: &Bounds) -> Result<(), String> {
        let width = bounds.width * geometry.scale + geometry.frame_width();
        let height = bounds.height * geometry.scale + geometry.frame_height();
        // SAFETY: plain window call on the main window.
        check(unsafe {
            SetWindowPos(
                hwnd(handle),
                std::ptr::null_mut(),
                bounds.x.round() as i32,
                bounds.y.round() as i32,
                width.round() as i32,
                height.round() as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        })
    }

    /// `setWindowPhysicalPosition`.
    pub fn set_position(handle: isize, x: f64, y: f64) -> Result<(), String> {
        // SAFETY: plain window call on the main window.
        check(unsafe {
            SetWindowPos(
                hwnd(handle),
                std::ptr::null_mut(),
                x.round() as i32,
                y.round() as i32,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        })
    }

    pub fn unmaximize(handle: isize) {
        unsafe { ShowWindow(hwnd(handle), SW_RESTORE) };
    }

    pub fn maximize(handle: isize) {
        unsafe { ShowWindow(hwnd(handle), SW_MAXIMIZE) };
    }

    /// `setWindowMaximizable`.
    pub fn set_maximizable(handle: isize, maximizable: bool) {
        // SAFETY: plain window calls on the main window.
        unsafe {
            let style = GetWindowLongPtrW(hwnd(handle), GWL_STYLE);
            let bit = WS_MAXIMIZEBOX as isize;
            let next = if maximizable {
                style | bit
            } else {
                style & !bit
            };
            if next != style {
                SetWindowLongPtrW(hwnd(handle), GWL_STYLE, next);
                SetWindowPos(
                    hwnd(handle),
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}

#[cfg(not(windows))]
mod win {
    use super::{Bounds, Geometry, Point, Rect, Screen};

    pub fn screens() -> Vec<Screen> {
        Vec::new()
    }
    pub fn window_rect(_: isize) -> Option<Rect> {
        None
    }
    pub fn geometry(_: isize) -> Option<Geometry> {
        None
    }
    pub fn cursor() -> Option<Point> {
        None
    }
    pub fn is_visible(_: isize) -> bool {
        true
    }
    pub fn is_minimized(_: isize) -> bool {
        false
    }
    pub fn is_maximized(_: isize) -> bool {
        false
    }
    pub fn apply_bounds(_: isize, _: &Geometry, _: &Bounds) -> Result<(), String> {
        Err("Window sizing is not supported on this platform.".into())
    }
    pub fn set_position(_: isize, _: f64, _: f64) -> Result<(), String> {
        Ok(())
    }
    pub fn unmaximize(_: isize) {}
    pub fn maximize(_: isize) {}
    pub fn set_maximizable(_: isize, _: bool) {}
}

// ------------------------------------------------------------- Auto-hide

/// `Control` of `bootstrap/sidebar_auto_hide.rs`.
struct Control {
    enabled: bool,
    failed: bool,
    suspended: bool,
    parked: bool,
    /// The window changed visibility: put it back at the next step.
    pending_recover: bool,
    /// A text field has focus (`isSidebarAutoHideInteractionBlocked`).
    blocked: bool,
    reduced_motion: bool,
    machine: SidebarAutoHide,
    screens: Vec<Screen>,
    screens_at: Option<Instant>,
    notification: NotificationStateCache,
}

impl Control {
    fn new() -> Self {
        Self {
            enabled: false,
            failed: false,
            suspended: false,
            parked: false,
            pending_recover: false,
            blocked: false,
            reduced_motion: false,
            machine: SidebarAutoHide::default(),
            screens: Vec::new(),
            screens_at: None,
            notification: NotificationStateCache::default(),
        }
    }

    fn poll_interval(&self) -> Option<Duration> {
        (self.enabled
            && SIDEBAR.load(Ordering::Acquire)
            && !self.suspended
            && !self.parked
            && !self.failed)
            .then(|| self.machine.interval())
    }

    /// `Control::recover`: the window back on a visible spot with its taskbar
    /// button.
    fn recover(&mut self, handle: isize) -> Result<(), String> {
        self.screens_at = None;
        self.notification = NotificationStateCache::default();
        set_taskbar_button(handle, true)?;
        let pending = self.machine.recovery_bounds();
        if pending.is_some() || self.failed {
            let outer = win::window_rect(handle).ok_or("The window is unavailable.")?;
            let screens = win::screens();
            let bounds = pending.unwrap_or(outer);
            let point = visible_position(
                Rect {
                    width: outer.width,
                    height: outer.height,
                    ..bounds
                },
                &screens,
            )
            .ok_or("No screen is available for window recovery.")?;
            place(handle, point, true)?;
        }
        self.machine.reset();
        Ok(())
    }
}

static CONTROL: LazyLock<Mutex<Control>> = LazyLock::new(|| Mutex::new(Control::new()));

fn control() -> MutexGuard<'static, Control> {
    CONTROL.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(windows)]
fn place(handle: isize, point: Point, raise: bool) -> Result<(), String> {
    vrcx_0_host_desktop::sidebar_window::place_window(handle, point, raise)
}

#[cfg(not(windows))]
fn place(_: isize, _: Point, _: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn set_taskbar_button(handle: isize, shown: bool) -> Result<(), String> {
    vrcx_0_host_desktop::sidebar_window::set_taskbar_button(handle, shown)
}

#[cfg(not(windows))]
fn set_taskbar_button(_: isize, _: bool) -> Result<(), String> {
    Ok(())
}

fn apply(handle: isize, action: Action) -> Result<(), String> {
    match action {
        Action::Move(point) => place(handle, point, false),
        Action::Hide(point) => {
            place(handle, point, false)?;
            set_taskbar_button(handle, false)
        }
        Action::Reveal(point) => {
            set_taskbar_button(handle, true)?;
            place(handle, point, true)
        }
    }
}

/// One step of `tick` in the bootstrap loop.
#[cfg(windows)]
fn tick(handle: isize, control: &mut Control) -> Result<Option<Duration>, String> {
    if control.poll_interval().is_none() {
        return Ok(None);
    }
    let now = Instant::now();
    if control
        .screens_at
        .is_none_or(|at| now.duration_since(at) >= SCREENS_TTL)
    {
        control.screens = win::screens();
        control.screens_at = Some(now);
    }
    let rect = win::window_rect(handle).ok_or("Window geometry is unavailable.")?;
    let pointer = win::cursor();
    let verify_reveal = control.machine.is_hidden_edge_hovered(pointer);
    let interaction = vrcx_0_host_desktop::sidebar_window::interaction(
        handle,
        &mut control.notification,
        verify_reveal,
        now,
    );
    let sample = Sample {
        rect,
        screens: control.screens.clone(),
        pointer,
        pointer_down: interaction.pointer_down,
        visible: win::is_visible(handle),
        minimized: win::is_minimized(handle),
        maximized: win::is_maximized(handle),
        blocked: control.blocked || interaction.blocked,
        reveal_allowed: interaction.reveal_allowed,
        reduced_motion: control.reduced_motion,
        // The native window has no invisible frame inset.
        frame_inset: 0.,
    };
    control
        .machine
        .tick(now, &sample, |action, _| apply(handle, action))?;
    Ok(control.poll_interval())
}

#[cfg(not(windows))]
fn tick(_: isize, _: &mut Control) -> Result<Option<Duration>, String> {
    Ok(None)
}

/// Keeps the sidebar window between [`MIN_WIDTH`] and [`MAX_WIDTH`]
/// (`applySidebarWindowSizeConstraints`; Win32 has no limit without
/// subclassing the window, so it is enforced after the fact).
fn enforce_width(handle: isize) {
    let Some(geometry) = win::geometry(handle) else {
        return;
    };
    if geometry.maximized || win::is_minimized(handle) {
        return;
    }
    let width = geometry.logical_width();
    let clamped = clamp(width, MIN_WIDTH, MAX_WIDTH);
    if (width - clamped).abs() < 1. {
        return;
    }
    let bounds = geometry.bounds_with_width(clamped);
    if let Err(error) = win::apply_bounds(handle, &geometry, &bounds) {
        tracing::warn!(%error, "failed to keep the sidebar window within its limits");
    }
}

/// What the UI thread samples for the loop.
#[derive(Default)]
struct UiSample {
    blocked: bool,
    reduced_motion: bool,
}

fn ui_sample(cx: &mut App) -> UiSample {
    let Some(ctx) = cx.try_global::<ModeCtx>().cloned() else {
        return UiSample::default();
    };
    let reduced_motion = ctx
        .session
        .read(cx)
        .pref_bool("reducedMotionAndBlur", false);
    let blocked = ctx
        .window
        .update(cx, |_, window, _| {
            window.is_window_active()
                && window
                    .context_stack()
                    .iter()
                    .any(|c| c.contains(vrcx_0_native_kit::input::TEXT_ENTRY_CONTEXT))
        })
        .unwrap_or(false);
    UiSample {
        blocked,
        reduced_motion,
    }
}

fn step(control: &mut Control) -> Duration {
    let Some(handle) = window_control::raw_handle() else {
        return IDLE;
    };
    if std::mem::take(&mut control.pending_recover) {
        if let Err(error) = control.recover(handle) {
            control.failed = true;
            tracing::warn!(%error, "failed to restore the edge-hidden window");
        }
    }
    if SIDEBAR.load(Ordering::Acquire) && !TRANSITION.load(Ordering::Acquire) {
        enforce_width(handle);
    }
    match tick(handle, control) {
        Ok(Some(interval)) => interval,
        Ok(None) => IDLE,
        Err(error) => {
            control.failed = true;
            let recovery = control.recover(handle);
            tracing::warn!(%error, ?recovery, "sidebar auto-hide suspended after a window error");
            IDLE
        }
    }
}

fn spawn_loop(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut was_failed = false;
        loop {
            let ui = cx.update(ui_sample);
            let (interval, failed) = {
                let mut control = control();
                control.blocked = ui.blocked;
                control.reduced_motion = ui.reduced_motion;
                let interval = step(&mut control);
                (interval, control.failed)
            };
            if failed != was_failed {
                was_failed = failed;
                cx.update(|cx| {
                    notify_session(cx);
                    if failed {
                        // `useSidebarAutoHide`'s `sidebar-auto-hide-paused` toast.
                        let title = t("side_panel.settings.auto_hide.paused", cx);
                        crate::entity::actions::toast(ToastKind::Error, title, cx);
                    }
                });
            }
            cx.background_executor().timer(interval).await;
        }
    })
    .detach();
}

/// `SidebarAutoHideSnapshot` plus whether the platform has the feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoHideState {
    pub supported: bool,
    pub enabled: bool,
    pub failed: bool,
    pub hydrated: bool,
}

/// `useSidebarAutoHideStore` (`SidebarAutoHideSetting` reads it).
pub fn auto_hide_state() -> AutoHideState {
    let control = control();
    AutoHideState {
        supported: cfg!(windows),
        enabled: control.enabled,
        failed: control.failed,
        hydrated: HYDRATED.load(Ordering::Acquire),
    }
}

/// `setSidebarAutoHideEnabled`: `done` gets the outcome (the TSX toasts
/// `side_panel.settings.auto_hide.save_failed` on an error).
pub fn set_auto_hide_enabled(
    enabled: bool,
    cx: &mut App,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    let Some(ctx) = cx.try_global::<ModeCtx>().cloned() else {
        done(Err("The window is unavailable.".into()), cx);
        return;
    };
    cx.spawn(async move |cx| {
        let result = {
            let mut control = control();
            let recovered = match window_control::raw_handle() {
                Some(handle) => control.recover(handle),
                None => Ok(()),
            };
            control.enabled = enabled;
            control.failed = false;
            recovered
        };
        if result.is_ok() {
            ctx.backend.fire(move |h| {
                h.storage_set(AUTO_HIDE_KEY.into(), enabled.to_string());
            });
        }
        cx.update(|cx| {
            notify_session(cx);
            done(result, cx);
        });
    })
    .detach();
}

/// `suspendSidebarAutoHide`.
fn suspend_auto_hide(suspended: bool) {
    let mut control = control();
    if suspended || control.failed {
        if let Some(handle) = window_control::raw_handle() {
            if let Err(error) = control.recover(handle) {
                tracing::warn!(%error, "failed to restore the edge-hidden window");
            }
        }
    }
    control.suspended = suspended;
    if !suspended {
        control.failed = false;
    }
}

/// `sidebar_auto_hide::park`: the window is hidden to the tray (parked) or
/// shown again.
pub fn park(parked: bool) {
    let mut control = control();
    control.parked = parked;
    control.pending_recover = true;
    if !parked {
        control.failed = false;
    }
}

/// `is_edge_hidden`: the window is slid off the screen edge.
pub fn is_edge_hidden() -> bool {
    let control = control();
    control.machine.is_hidden() || control.machine.is_animating()
}

// ----------------------------------------------------------------- State

/// `useShellStore().windowDisplayMode === 'sidebar'`. The shell shows only
/// the friends panel at full width (no nav, no routed page) and the narrow
/// status bar while this is true.
pub fn sidebar_mode(_cx: &App) -> bool {
    active()
}

/// [`sidebar_mode`] without a context (the tray reads it).
pub fn active() -> bool {
    SIDEBAR.load(Ordering::Acquire)
}

/// `windowAlwaysOnTop`.
pub fn always_on_top() -> bool {
    ALWAYS_ON_TOP.load(Ordering::Acquire)
}

/// `setWindowAlwaysOnTop`: applies it to the main window and stores it.
/// Returns whether the window accepted it.
pub fn set_always_on_top(on: bool, cx: &mut App) -> bool {
    if !window_control::set_always_on_top(on) {
        return false;
    }
    ALWAYS_ON_TOP.store(on, Ordering::Release);
    if let Some(ctx) = cx.try_global::<ModeCtx>() {
        ctx.backend.fire(move |h| {
            h.storage_set(ALWAYS_ON_TOP_KEY.into(), on.to_string());
        });
    }
    true
}

fn notify_session(cx: &mut App) {
    if let Some(ctx) = cx.try_global::<ModeCtx>().cloned() {
        ctx.session.update(cx, |_, cx| cx.notify());
    }
    super::request_tray_refresh();
}

/// `setWindowDisplayMode`.
fn set_mode(sidebar: bool, remember: bool, cx: &mut App) {
    SIDEBAR.store(sidebar, Ordering::Release);
    if remember {
        if let Some(ctx) = cx.try_global::<ModeCtx>() {
            let value = if sidebar { "sidebar" } else { "normal" };
            ctx.backend.fire(move |h| {
                h.storage_set(DISPLAY_MODE_KEY.into(), value.into());
            });
        }
    }
    control().pending_recover = true;
    notify_session(cx);
}

fn store(ctx: &ModeCtx, key: &'static str, value: String) {
    ctx.backend.fire(move |h| {
        h.storage_set(key.into(), value);
    });
}

async fn read_storage(ctx: &ModeCtx, key: &'static str) -> Option<String> {
    ctx.backend
        .call(move |h| h.storage_get(key))
        .await
        .flatten()
}

/// Whether a critical task (a data folder move) blocks the mode change
/// (`isCriticalTaskActive`).
fn critical_task_active() -> bool {
    super::background_tasks::critical_task_active()
}

// ------------------------------------------------------------ Transitions

/// `readRestoredGeometry`.
fn restored_geometry(handle: isize, geometry: Geometry) -> Result<Geometry, String> {
    if !geometry.maximized {
        return Ok(geometry);
    }
    win::unmaximize(handle);
    win::geometry(handle).ok_or_else(|| "Unable to read the restored main window geometry.".into())
}

/// The window work of `enterSidebarWindowMode`, after the mode flag is set.
/// Returns the geometry to put back and whether the window was maximized if
/// it fails halfway.
async fn enter_window(
    ctx: &ModeCtx,
    handle: isize,
    preferred: f64,
    captured: &mut Option<(Geometry, bool)>,
) -> Result<(), String> {
    suspend_auto_hide(true);
    let initial = win::geometry(handle).ok_or("Unable to read the main window geometry.")?;
    let was_maximized = initial.maximized;
    let normal = restored_geometry(handle, initial)?;
    *captured = Some((normal.clone(), was_maximized));
    store(ctx, NORMAL_BOUNDS_KEY, encode_saved_bounds(&normal));

    let width = read_storage(ctx, SIDEBAR_WIDTH_KEY)
        .await
        .and_then(|raw| parse_sidebar_width(&raw))
        .unwrap_or(preferred);
    let width = clamp(width, MIN_WIDTH, MAX_WIDTH);
    let (target, right_edge) = resolve_sidebar_target(&normal, width);

    win::set_maximizable(handle, false);
    win::apply_bounds(handle, &normal, &target)?;

    let Some(sidebar) = win::geometry(handle) else {
        return Ok(());
    };
    let position = match sidebar.current_screen() {
        Some(screen) => clamp_position_to_work_area(
            screen.work_area,
            sidebar.outer.width,
            sidebar.outer.height,
            right_edge - sidebar.outer.width,
            normal.outer.y,
        ),
        None => Point {
            x: right_edge - sidebar.outer.width,
            y: normal.outer.y,
        },
    };
    win::set_position(handle, position.x, position.y)
}

/// `restoreCapturedNormalWindow`.
fn restore_captured_normal(handle: isize, geometry: &Geometry, maximized: bool) {
    win::set_maximizable(handle, true);
    let bounds = geometry.bounds_with_width(geometry.logical_width());
    let _ = win::apply_bounds(handle, geometry, &bounds);
    if maximized {
        win::maximize(handle);
    }
}

/// `enterSidebarWindowMode`.
pub fn enter(cx: &mut App) {
    enter_with(DEFAULT_WIDTH, cx);
}

fn enter_with(preferred: f64, cx: &mut App) {
    if active() || critical_task_active() {
        return;
    }
    let Some(ctx) = cx.try_global::<ModeCtx>().cloned() else {
        return;
    };
    if TRANSITION.swap(true, Ordering::AcqRel) {
        return;
    }
    set_mode(true, true, cx);
    cx.spawn(async move |cx| {
        let mut captured = None;
        let result = match window_control::raw_handle() {
            Some(handle) => enter_window(&ctx, handle, preferred, &mut captured).await,
            None => Err("The main window is unavailable.".into()),
        };
        if let Err(error) = &result {
            tracing::warn!(%error, "failed to enter the sidebar window mode");
            if let Some(handle) = window_control::raw_handle() {
                match &captured {
                    Some((geometry, maximized)) => {
                        restore_captured_normal(handle, geometry, *maximized)
                    }
                    None => win::set_maximizable(handle, true),
                }
            }
            cx.update(|cx| set_mode(false, true, cx));
        }
        suspend_auto_hide(false);
        TRANSITION.store(false, Ordering::Release);
    })
    .detach();
}

/// The window work of `restoreNormalWindowMode`.
async fn restore_window(ctx: &ModeCtx, handle: isize) -> Result<Geometry, Geometry> {
    suspend_auto_hide(true);
    let Some(compact) = win::geometry(handle) else {
        return Err(Geometry {
            outer: Rect {
                x: 0.,
                y: 0.,
                width: 0.,
                height: 0.,
            },
            inner_width: 0.,
            inner_height: 0.,
            scale: 1.,
            maximized: false,
            screens: Vec::new(),
        });
    };
    let outcome = async {
        store(
            ctx,
            SIDEBAR_WIDTH_KEY,
            clamp(compact.logical_width(), MIN_WIDTH, MAX_WIDTH).to_string(),
        );
        win::set_maximizable(handle, true);

        let saved = read_storage(ctx, NORMAL_BOUNDS_KEY)
            .await
            .and_then(|raw| parse_saved_bounds(&raw));
        let area = resolve_restore_screen(
            &compact,
            saved.map_or(compact.outer.x, |s| s.x),
            saved.map_or(compact.outer.y, |s| s.y),
        )
        .cloned();
        let scale = area.as_ref().map_or(compact.scale, |a| a.scale);
        let target_width = saved.map_or(DEFAULT_NORMAL_WIDTH, |s| s.width).min(
            area.as_ref()
                .map_or(f64::INFINITY, |a| a.work_area.width / scale.max(0.01)),
        );
        let target_height = compact.logical_height();
        let initial =
            resolve_initial_restore_position(saved, area.as_ref(), target_width, &compact);

        win::apply_bounds(
            handle,
            &compact,
            &Bounds {
                width: target_width,
                height: target_height,
                x: initial.x,
                y: initial.y,
            },
        )?;
        if let (Some(restored), Some(area)) = (win::geometry(handle), area) {
            let target = clamp_position_to_work_area(
                area.work_area,
                restored.outer.width,
                restored.outer.height,
                initial.x,
                initial.y,
            );
            win::set_position(handle, target.x, target.y)?;
        }
        Ok::<(), String>(())
    }
    .await;
    match outcome {
        Ok(()) => Ok(compact),
        Err(error) => {
            tracing::warn!(%error, "failed to restore the full window");
            Err(compact)
        }
    }
}

/// `restoreNormalWindowMode`.
pub fn restore(remember: bool, cx: &mut App) {
    restore_then(remember, cx, |_| {});
}

fn restore_then(remember: bool, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    if !active() {
        // Deferred: the caller is often a click inside a window, and a
        // `then` that updates that window would find it busy and do nothing.
        cx.defer(then);
        return;
    }
    let Some(ctx) = cx.try_global::<ModeCtx>().cloned() else {
        return;
    };
    if TRANSITION.swap(true, Ordering::AcqRel) {
        return;
    }
    set_mode(false, remember, cx);
    cx.spawn(async move |cx| {
        let outcome = match window_control::raw_handle() {
            Some(handle) => Some((handle, restore_window(&ctx, handle).await)),
            None => None,
        };
        let failed = match outcome {
            Some((handle, Err(compact))) => {
                // `restoreCapturedSidebarWindow`.
                if compact.inner_width > 0. {
                    let bounds = compact.bounds_with_width(compact.logical_width());
                    let _ = win::apply_bounds(handle, &compact, &bounds);
                }
                win::set_maximizable(handle, false);
                true
            }
            Some((_, Ok(_))) => false,
            None => true,
        };
        suspend_auto_hide(false);
        TRANSITION.store(false, Ordering::Release);
        cx.update(|cx| {
            if failed {
                set_mode(true, remember, cx);
            } else {
                then(cx);
            }
        });
    })
    .detach();
}

/// `restoreNormalWindowModeForIntent`: the user navigated away from the
/// panel-only page.
pub fn restore_for_intent(cx: &mut App) {
    restore(true, cx);
}

/// `runAfterRestoringNormalWindow`.
pub fn run_after_restoring_normal(cx: &mut App, action: impl FnOnce(&mut App) + 'static) {
    restore_then(true, cx, action);
}

/// The title bar button and the tray's "Sidebar mode" item (the
/// `sidebarModeToggleRequested` event).
pub fn toggle(cx: &mut App) {
    if active() {
        restore(true, cx);
    } else {
        enter(cx);
    }
}

/// `leaveSidebarWindowModeForLogin`: call when the login page shows.
pub fn leave_for_login(cx: &mut App) {
    if !active() {
        return;
    }
    SUSPENDED_FOR_LOGIN.store(true, Ordering::Release);
    restore(false, cx);
}

/// `restoreSidebarWindowModeAfterLogin`: call when the login page is left.
pub fn restore_after_login(cx: &mut App) {
    if !SUSPENDED_FOR_LOGIN.load(Ordering::Acquire) || critical_task_active() {
        return;
    }
    SUSPENDED_FOR_LOGIN.store(false, Ordering::Release);
    enter(cx);
}

/// What the title bar's sidebar-mode button does when a critical task is
/// running (`sidebarWindowModeBlocked`).
pub fn blocked(cx: &App) -> bool {
    !sidebar_mode(cx) && critical_task_active()
}

/// `initializeWindowDisplayMode` + `initializeWindowAlwaysOnTop` and the
/// auto-hide hydration, once the main window is open.
/// The main window was built again (background mode destroyed the old one).
pub fn set_window(window: AnyWindowHandle, cx: &mut App) {
    if cx.has_global::<ModeCtx>() {
        cx.global_mut::<ModeCtx>().window = window;
    }
    // The new window starts neither topmost nor without its maximize box.
    if always_on_top() {
        window_control::set_always_on_top(true);
    }
    if SIDEBAR.load(Ordering::Acquire) {
        if let Some(handle) = window_control::raw_handle() {
            win::set_maximizable(handle, false);
        }
    }
}

pub fn init(session: &Entity<Session>, backend: &Backend, window: AnyWindowHandle, cx: &mut App) {
    let ctx = ModeCtx {
        session: session.clone(),
        backend: backend.clone(),
        window,
    };
    cx.set_global(ctx.clone());
    spawn_loop(cx);
    cx.spawn(async move |cx| {
        let mode = read_storage(&ctx, DISPLAY_MODE_KEY).await;
        let on_top = read_storage(&ctx, ALWAYS_ON_TOP_KEY).await;
        let auto_hide = read_storage(&ctx, AUTO_HIDE_KEY).await;
        {
            let mut control = control();
            // `appSidebarAutoHide`: on unless it was switched off.
            control.enabled = auto_hide.as_deref() != Some("false");
        }
        HYDRATED.store(true, Ordering::Release);
        if on_top.as_deref() == Some("true") && window_control::set_always_on_top(true) {
            ALWAYS_ON_TOP.store(true, Ordering::Release);
        }
        if mode.as_deref() == Some("sidebar") {
            SIDEBAR.store(true, Ordering::Release);
            TRANSITION.store(true, Ordering::Release);
            suspend_auto_hide(true);
            if let Some(handle) = window_control::raw_handle() {
                if win::is_maximized(handle) {
                    win::unmaximize(handle);
                }
                win::set_maximizable(handle, false);
                if let Some(geometry) = win::geometry(handle) {
                    let width = geometry.logical_width();
                    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
                        let target = read_storage(&ctx, SIDEBAR_WIDTH_KEY)
                            .await
                            .and_then(|raw| parse_sidebar_width(&raw))
                            .unwrap_or_else(|| clamp(width, MIN_WIDTH, MAX_WIDTH));
                        let (bounds, _) = resolve_sidebar_target(&geometry, target);
                        if let Err(error) = win::apply_bounds(handle, &geometry, &bounds) {
                            tracing::warn!(%error, "failed to size the sidebar window");
                        }
                    }
                }
            }
            suspend_auto_hide(false);
            TRANSITION.store(false, Ordering::Release);
        }
        cx.update(notify_session);
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn screen(x: f64, scale: f64) -> Screen {
        Screen {
            id: Arc::from(format!("s{x}")),
            bounds: rect(x, 0., 1920., 1080.),
            work_area: rect(x, 0., 1920., 1040.),
            scale,
        }
    }

    /// A 1000x700 (logical) window at (200, 100) with 8px side frames.
    fn geometry() -> Geometry {
        Geometry {
            outer: rect(200., 100., 1016., 739.),
            inner_width: 1000.,
            inner_height: 700.,
            scale: 1.,
            maximized: false,
            screens: vec![screen(0., 1.), screen(1920., 1.)],
        }
    }

    #[test]
    fn clamp_keeps_values_in_range() {
        assert_eq!(clamp(100., 320., 600.), 320.);
        assert_eq!(clamp(700., 320., 600.), 600.);
        assert_eq!(clamp(400., 320., 600.), 400.);
    }

    #[test]
    fn positions_are_clamped_into_the_work_area() {
        let area = rect(0., 0., 1920., 1040.);
        let p = clamp_position_to_work_area(area, 376., 739., 1900., 900.);
        assert_eq!((p.x, p.y), (1920. - 376., 1040. - 739.));
        let p = clamp_position_to_work_area(area, 376., 739., -50., -50.);
        assert_eq!((p.x, p.y), (0., 0.));
        // Larger than the area: pinned to its origin.
        let p = clamp_position_to_work_area(area, 3000., 2000., 500., 500.);
        assert_eq!((p.x, p.y), (0., 0.));
    }

    #[test]
    fn the_sidebar_keeps_the_right_edge() {
        let g = geometry();
        let (bounds, right_edge) = resolve_sidebar_target(&g, 360.);
        assert_eq!(right_edge, 1216.);
        // 360 inner + 16 of frame.
        assert_eq!(bounds.x, 1216. - 376.);
        assert_eq!(bounds.width, 360.);
        assert_eq!(bounds.height, 700.);
        assert_eq!(bounds.y, 100.);
    }

    #[test]
    fn the_sidebar_stays_on_its_screen() {
        let mut g = geometry();
        g.outer = rect(1800., 100., 1016., 739.);
        let (bounds, right_edge) = resolve_sidebar_target(&g, 600.);
        assert_eq!(right_edge, 2816.);
        // The window mostly overlaps the second screen: 1920..3840.
        assert!(bounds.x >= 1920.);
        assert!(bounds.x + 616. <= 3840.);
    }

    #[test]
    fn restore_prefers_the_saved_position_when_it_is_on_a_screen() {
        let g = geometry();
        let saved = SavedBounds {
            x: 300.,
            y: 40.,
            width: 1100.,
        };
        let area = screen(0., 1.);
        let p = resolve_initial_restore_position(Some(saved), Some(&area), 1100., &g);
        assert_eq!((p.x, p.y), (300., 100.));
    }

    #[test]
    fn restore_centres_the_window_without_a_usable_saved_position() {
        let g = geometry();
        let area = screen(0., 1.);
        let p = resolve_initial_restore_position(None, Some(&area), 1024., &g);
        // (1920 - (1024 + 16)) / 2.
        assert_eq!((p.x, p.y), (440., 100.));
        let p = resolve_initial_restore_position(None, None, 1024., &g);
        assert_eq!((p.x, p.y), (200., 100.));
        let off = SavedBounds {
            x: 5000.,
            y: 0.,
            width: 1024.,
        };
        let p = resolve_initial_restore_position(Some(off), Some(&area), 1024., &g);
        assert_eq!(p.x, 440.);
    }

    #[test]
    fn the_restore_screen_is_the_one_holding_the_point() {
        let g = geometry();
        let s = resolve_restore_screen(&g, 2500., 10.).unwrap();
        assert_eq!(s.work_area.x, 1920.);
        // Off every screen: the window's own.
        let s = resolve_restore_screen(&g, -5000., 10.).unwrap();
        assert_eq!(s.work_area.x, 0.);
    }

    #[test]
    fn saved_bounds_round_trip_and_reject_bad_values() {
        let g = geometry();
        let raw = encode_saved_bounds(&g);
        assert_eq!(
            parse_saved_bounds(&raw),
            Some(SavedBounds {
                x: 200.,
                y: 100.,
                width: 1000.
            })
        );
        assert_eq!(parse_saved_bounds("{}"), None);
        assert_eq!(parse_saved_bounds("nope"), None);
        assert_eq!(
            parse_saved_bounds(r#"{"version":2,"x":1,"y":1,"width":900}"#),
            None
        );
        assert_eq!(
            parse_saved_bounds(r#"{"version":1,"x":1,"y":1,"width":100}"#),
            None
        );
    }

    #[test]
    fn the_sidebar_width_is_clamped_when_read() {
        assert_eq!(parse_sidebar_width("450"), Some(450.));
        assert_eq!(parse_sidebar_width("100"), Some(320.));
        assert_eq!(parse_sidebar_width("9000"), Some(600.));
        assert_eq!(parse_sidebar_width("wide"), None);
    }
}
