//! The main window's lifetime in background mode, as Tauri:
//! `destroy_main_window_for_background_mode` drops the window (its swap
//! chain, atlases and every page view go with it) once background mode is
//! running with the window hidden, and `ensure_main_window` builds a new one
//! the next time it is shown, on the page it was left on
//! (`capture_background_resume_route`) and at the size and place it had.
//!
//! The session, the backend and every global outlive the window; only its
//! views are rebuilt.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{AnyWindowHandle, App, Global, SharedString, WindowBounds};

/// Builds a main window (hidden; the first reveal shows it), at `bounds`
/// when given.
pub type Builder = Rc<dyn Fn(Option<WindowBounds>, &mut App) -> Option<AnyWindowHandle>>;

/// The window was destroyed for background mode and not rebuilt yet.
static DESTROYED: AtomicBool = AtomicBool::new(false);

struct MainWindow {
    handle: Option<AnyWindowHandle>,
    build: Builder,
    bounds: Option<WindowBounds>,
    resume_route: Option<SharedString>,
}

impl Global for MainWindow {}

/// Reads the shell's current page.
pub type ReadRoute = Rc<dyn Fn(&App) -> Option<SharedString>>;

/// The shell's current page, read when the window is destroyed.
pub struct RouteReader(pub ReadRoute);

impl Global for RouteReader {}

/// Records the main window and how to build another.
pub fn install(handle: AnyWindowHandle, build: Builder, cx: &mut App) {
    cx.set_global(MainWindow {
        handle: Some(handle),
        build,
        bounds: None,
        resume_route: None,
    });
}

/// The main window, `None` while it is destroyed.
pub fn current(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<MainWindow>().and_then(|main| main.handle)
}

/// The window is destroyed for background mode (closing it must not quit).
pub fn is_destroyed() -> bool {
    DESTROYED.load(Ordering::Acquire)
}

/// The page to open a rebuilt window on, once.
pub fn take_resume_route(cx: &mut App) -> Option<SharedString> {
    if !cx.has_global::<MainWindow>() {
        return None;
    }
    cx.global_mut::<MainWindow>().resume_route.take()
}

/// `destroy_main_window_for_background_mode`.
pub fn destroy_for_background(cx: &mut App) {
    let Some(handle) = current(cx) else {
        tracing::info!("background mode: no main window to destroy");
        return;
    };
    tracing::info!("background mode: destroying the main window");
    // `capture_background_resume_route`.
    let route = cx
        .try_global::<RouteReader>()
        .map(|reader| reader.0.clone())
        .and_then(|read| read(cx));
    let bounds = handle
        .update(cx, |_, window, _| window.window_bounds())
        .ok();
    // `sidebar_auto_hide::park(app, true)`.
    super::sidebar_mode::park(true);
    DESTROYED.store(true, Ordering::Release);
    super::window_control::forget();
    {
        let main = cx.global_mut::<MainWindow>();
        main.handle = None;
        main.bounds = bounds;
        main.resume_route = route;
    }
    let removed = handle
        .update(cx, |_, window, cx| {
            super::window_control::remove_after_hiding(window, cx)
        })
        .is_ok();
    if !removed {
        // Already gone: build a new one next time all the same.
        tracing::warn!("main window was gone before background mode destroyed it");
    }
}

/// `ensure_main_window`: the main window, built again if it was destroyed.
pub fn ensure(cx: &mut App) -> Option<AnyWindowHandle> {
    if let Some(handle) = current(cx) {
        return Some(handle);
    }
    let (build, bounds) = {
        let main = cx.try_global::<MainWindow>()?;
        (main.build.clone(), main.bounds)
    };
    tracing::info!("main window: building it again");
    let handle = build(bounds, cx)?;
    cx.global_mut::<MainWindow>().handle = Some(handle);
    DESTROYED.store(false, Ordering::Release);
    super::window_control::register_again(handle, cx);
    super::sidebar_mode::set_window(handle, cx);
    // What was shown while there was no window went nowhere.
    super::app_update::show_toast_again(cx);
    crate::session::show_pending_debug_logging_alert(cx);
    Some(handle)
}
