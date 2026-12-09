//! `appIdleService`: the app is idle when nobody is using the window: no
//! input over it for [`AFTER_INPUT`], or no window focused for
//! [`AFTER_BLUR`]. This is the common case while playing in VR with the
//! window left open on the desktop.
//!
//! While idle, looping animations hold still ([`looping`]: the web's
//! `html.app-idle * { animation-play-state: paused }`), and whatever
//! [`observe`]s the state reacts (the app trims its working set, the
//! status-bar ticker stops). Data keeps flowing. Any input over the window,
//! or focusing it, wakes it at once.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    canvas, Animation, AnimationExt, AnyElement, App, DispatchPhase, ElementId, Global,
    IntoElement, KeyDownEvent, MouseDownEvent, MouseMoveEvent, ScrollEvent, Styled as _,
};

/// `APP_IDLE_AFTER_INPUT_MS`.
pub const AFTER_INPUT: Duration = Duration::from_secs(60);
/// `APP_IDLE_AFTER_BLUR_MS`.
pub const AFTER_BLUR: Duration = Duration::from_secs(15);
/// How often focus and the thresholds are looked at.
const CHECK_EVERY: Duration = Duration::from_secs(1);

static IDLE: AtomicBool = AtomicBool::new(false);
/// A window is on screen (not minimized, hidden or covered).
static VISIBLE: AtomicBool = AtomicBool::new(true);

type Listener = Rc<dyn Fn(bool, &mut App)>;

struct Tracker {
    last_activity: Instant,
    was_active: bool,
    listeners: Vec<Listener>,
}

impl Global for Tracker {}

/// Whether the app is idle now.
pub fn is_idle() -> bool {
    IDLE.load(Ordering::Relaxed)
}

/// Idle with a window still on screen: it shows its last frame and does
/// not redraw, so "not drawn lately" no longer means "not on screen".
/// Trims keyed on drawing wait while this holds.
pub fn holding_frame() -> bool {
    is_idle() && VISIBLE.load(Ordering::Relaxed)
}

/// Starts tracking. The root view also needs [`activity_listener`].
pub fn install(cx: &mut App) {
    cx.set_global(Tracker {
        last_activity: Instant::now(),
        was_active: true,
        listeners: Vec::new(),
    });
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(CHECK_EVERY).await;
        cx.update(check);
    })
    .detach();
}

/// Calls `f` with the new state on every change.
pub fn observe(cx: &mut App, f: impl Fn(bool, &mut App) + 'static) {
    if cx.has_global::<Tracker>() {
        cx.global_mut::<Tracker>().listeners.push(Rc::new(f));
    }
}

/// Input over the window: records it and wakes the app.
pub fn note_activity(cx: &mut App) {
    if !cx.has_global::<Tracker>() {
        return;
    }
    cx.global_mut::<Tracker>().last_activity = Instant::now();
    if is_idle() {
        set_idle(false, cx);
    }
}

/// `ACTIVITY_EVENTS`: an empty element that hears every pointer move, press,
/// wheel and key over the window (in the capture phase, so nothing below can
/// stop it). Put one in the root view.
pub fn activity_listener() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_activity(cx);
                }
            });
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_activity(cx);
                }
            });
            window.on_mouse_event(|_: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_activity(cx);
                }
            });
            window.on_key_event(|_: &KeyDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_activity(cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// A repeating animation that holds its first frame while the app is idle
/// (each frame of a loop redraws the whole window).
pub fn looping<E: IntoElement + 'static>(
    element: E,
    id: impl Into<ElementId>,
    animation: Animation,
    animator: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if is_idle() {
        element.into_any_element()
    } else {
        element
            .with_animation(id, animation, animator)
            .into_any_element()
    }
}

fn check(cx: &mut App) {
    let mut active = false;
    let mut visible = false;
    for handle in cx.windows() {
        let _ = handle.update(cx, |_, window, _| {
            active |= window.is_window_active();
            visible |= window.is_visible();
        });
    }
    VISIBLE.store(visible, Ordering::Relaxed);
    let now = Instant::now();
    let tracker = cx.global_mut::<Tracker>();
    // `onFocusChange`: focusing the window counts as using it.
    if active && !tracker.was_active {
        tracker.last_activity = now;
    }
    tracker.was_active = active;
    let threshold = if active { AFTER_INPUT } else { AFTER_BLUR };
    let idle = now.duration_since(tracker.last_activity) >= threshold;
    if idle != is_idle() {
        set_idle(idle, cx);
    }
}

fn set_idle(next: bool, cx: &mut App) {
    if IDLE.swap(next, Ordering::Relaxed) == next {
        return;
    }
    let listeners = cx.global::<Tracker>().listeners.clone();
    for listener in listeners {
        listener(next, cx);
    }
    // Loops swap between moving and still.
    cx.refresh_windows();
}
