//! Eased mouse-wheel scrolling (Chromium's smooth scrolling, which the
//! WebView gave every scroll container). A wheel notch moves a target and
//! the content glides to it over about 120ms; touchpads and other precise
//! input still scroll directly.
//!
//! [`smooth_wheel`] is an overlay laid over a scroll container, after it, so
//! its wheel listener runs before the container's own. When scrollers nest,
//! the smallest hovered one that can still move takes the notch (claimed in
//! the capture phase), so an inner list wins over the page around it.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    canvas, div, point, prelude::*, App, DispatchPhase, Div, Element, ElementId, Global,
    HitboxBehavior, HitboxId, ListState, Pixels, Point, ScrollEvent, ScrollHandle, Stateful,
    Window,
};

/// What a [`smooth_wheel`] overlay scrolls.
#[derive(Clone)]
pub enum ScrollTarget {
    List(ListState),
    Handle(ScrollHandle),
}

impl ScrollTarget {
    /// A `uniform_list`'s scroll.
    pub fn uniform(handle: &gpui::UniformListScrollHandle) -> Self {
        Self::Handle(handle.0.borrow().base_handle.clone())
    }

    /// How far down the content is scrolled.
    fn top(&self) -> f32 {
        match self {
            Self::List(l) => -f32::from(l.scroll_px_offset_for_scrollbar().y),
            Self::Handle(h) => -f32::from(h.offset().y),
        }
    }
    fn max(&self) -> f32 {
        match self {
            Self::List(l) => f32::from(l.max_offset_for_scrollbar().y),
            Self::Handle(h) => f32::from(h.max_offset().y),
        }
        .max(0.)
    }
    /// `top` is in the same (zoom-scaled) pixels as `top()`/`max()`, so it
    /// goes in unscaled.
    fn set(&self, top: f32) {
        match self {
            Self::List(l) => l.set_offset_from_scrollbar(point(gpui::px(0.), gpui::px(-top))),
            Self::Handle(h) => {
                let x = h.offset().x;
                h.set_offset(point(x, gpui::px(-top)));
            }
        }
    }
}

/// Pixels per wheel line: Chromium on Windows moves 100px a notch (3 lines).
const LINE: f32 = 100. / 3.;
/// The glide's time constant: 63% of the way in 40ms, settled by ~150ms.
const TAU_MS: f32 = 40.;

#[derive(Default)]
struct Glide {
    /// Where the content is heading, while gliding.
    target: Option<f32>,
    /// Where the last step left the content.
    at: f32,
    /// When the last step ran.
    last: Option<Instant>,
}

/// The scroller that takes the current wheel notch: the smallest hovered
/// one that can move that way.
/// Claimed in an event's capture phase; a claim no bubble took is stale
/// after a moment.
#[derive(Default)]
struct WheelClaim(Option<(HitboxId, f32, Instant)>);
impl Global for WheelClaim {}

/// How long after a scroll step a frame still counts as scrolling.
const SCROLLING: Duration = Duration::from_millis(100);

thread_local! {
    /// The last scroll step, and where the pointer scrolled.
    static LAST_SCROLL: Cell<Option<(Instant, Point<Pixels>)>> = const { Cell::new(None) };
}

/// Something is scrolling, by wheel or touchpad.
pub fn scrolling() -> bool {
    LAST_SCROLL
        .get()
        .is_some_and(|(at, _)| at.elapsed() < SCROLLING)
}

/// Where the pointer was for the last scroll event.
pub fn scroll_position() -> Option<Point<Pixels>> {
    LAST_SCROLL.get().map(|(_, position)| position)
}

/// The next scroll position from `top` toward `target` after `dt_ms`;
/// `None` once there.
fn step(top: f32, target: f32, dt_ms: f32) -> Option<f32> {
    let gap = target - top;
    if gap.abs() < 0.5 {
        return None;
    }
    let k = 1. - (-dt_ms.max(1.) / TAU_MS).exp();
    Some(top + gap * k)
}

/// The goal after the content moved on its own from `at` to `top`: a list
/// measures rows above the view as it goes (all of them after a width
/// change), which shifts every offset below them. The glide keeps the
/// distance left, not the offset.
fn rebase(goal: f32, at: f32, top: f32) -> f32 {
    let moved = top - at;
    if moved.abs() > 1. {
        goal + moved
    } else {
        goal
    }
}

/// An overlay (absolute, filling its parent) that eases wheel scrolling of
/// `target`. Put it in the scroll container's parent, after the container.
pub fn smooth_wheel(
    id: impl Into<ElementId>,
    target: ScrollTarget,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let glide = window.use_keyed_state(id.into(), cx, |_, _| Glide::default());
    div().absolute().inset_0().child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, cx| listen(glide, target, hitbox, window, cx),
        )
        .size_full(),
    )
}

/// Eased wheel scrolling from inside a vertical scroll container tracked by
/// `handle`: a zero-size child. A container paints its children after its
/// own scroll listener, so this one runs first and takes the notch; no
/// wrapper or sibling overlay is needed, and the container keeps its sizing.
pub fn smooth_child(
    id: impl Into<ElementId>,
    handle: ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let glide = window.use_keyed_state(id.into(), cx, |_, _| Glide::default());
    let target = ScrollTarget::Handle(handle.clone());
    canvas(
        // The container's viewport, set before its children prepaint.
        move |_, window, _| window.insert_hitbox(handle.bounds(), HitboxBehavior::Normal),
        move |_, hitbox, window, cx| listen(glide, target, hitbox, window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_0()
}

/// The scroll handle kept under `id`'s `smooth-handle` child.
fn keyed_scroll_handle(id: Arc<ElementId>, window: &mut Window, cx: &mut App) -> ScrollHandle {
    window
        .use_keyed_state(
            ElementId::NamedChild(id, "smooth-handle".into()),
            cx,
            |_, _| ScrollHandle::new(),
        )
        .read(cx)
        .clone()
}

/// A keyed scroll handle and its [`smooth_child`], for a container built
/// where `window` and `cx` can't be reached (a closure, a live borrow):
/// `.overflow_y_scroll().track_scroll(&handle).child(glide)`.
pub fn smooth_parts(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> (ScrollHandle, impl IntoElement) {
    let id = Arc::new(id.into());
    let handle = keyed_scroll_handle(id.clone(), window, cx);
    let glide = smooth_child(
        ElementId::NamedChild(id, "smooth-glide".into()),
        handle.clone(),
        window,
        cx,
    );
    (handle, glide)
}

/// A `uniform_list` scroll handle kept under `id`, for a list given a
/// [`smooth_wheel`] overlay ([`ScrollTarget::uniform`]).
pub fn uniform_handle(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::UniformListScrollHandle {
    window
        .use_keyed_state(id, cx, |_, _| gpui::UniformListScrollHandle::new())
        .read(cx)
        .clone()
}

/// `overflow_y_scroll` with eased wheel scrolling ([`smooth_child`]).
pub trait SmoothScroll: Sized {
    /// Scrolls vertically, tracked by a handle kept under the element's id.
    fn smooth_scroll_y(self, window: &mut Window, cx: &mut App) -> Self;
    /// Scrolls vertically, tracked by `handle`.
    fn smooth_scroll_y_with(self, handle: &ScrollHandle, window: &mut Window, cx: &mut App)
        -> Self;
}

impl SmoothScroll for Stateful<Div> {
    fn smooth_scroll_y(self, window: &mut Window, cx: &mut App) -> Self {
        let id = Element::id(&self).unwrap_or_else(|| "smooth-scroll".into());
        let handle = keyed_scroll_handle(Arc::new(id), window, cx);
        self.smooth_scroll_y_with(&handle, window, cx)
    }

    fn smooth_scroll_y_with(
        self,
        handle: &ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let id = Element::id(&self).unwrap_or_else(|| "smooth-scroll".into());
        let child = smooth_child(
            ElementId::NamedChild(Arc::new(id), "smooth-glide".into()),
            handle.clone(),
            window,
            cx,
        );
        self.overflow_y_scroll().track_scroll(handle).child(child)
    }
}

/// Advances `target`'s glide a frame and listens for wheel notches over
/// `hitbox`. Called while painting.
fn listen(
    glide: gpui::Entity<Glide>,
    target: ScrollTarget,
    hitbox: gpui::Hitbox,
    window: &mut Window,
    cx: &mut App,
) {
    // Advance the glide one frame.
    let state = glide.read(cx);
    if let Some(goal) = state.target {
        let now = Instant::now();
        let dt = state
            .last
            .map(|t| now.duration_since(t).as_secs_f32() * 1000.)
            .unwrap_or(16.);
        let top = target.top();
        let goal = match target {
            ScrollTarget::List(_) => rebase(goal, state.at, top),
            ScrollTarget::Handle(_) => goal,
        };
        let next = step(top, goal, dt);
        LAST_SCROLL.set(LAST_SCROLL.get().map(|(_, position)| (now, position)));
        match next {
            Some(top) => {
                target.set(top);
                window.request_animation_frame();
            }
            None => target.set(goal),
        }
        let at = target.top();
        glide.update(cx, |g, _| {
            g.last = Some(now);
            g.at = at;
            g.target = next.map(|_| goal);
        });
    }

    let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
    let area = f32::from(bounds.size.width) * f32::from(bounds.size.height);
    let id = hitbox.id;
    let view = window.current_view();
    window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
        if ev.delta.precise() || ev.modifiers.shift || cx.reduce_motion() {
            // Touchpads (and reduced motion) scroll directly; stop
            // any glide so the two don't fight.
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                LAST_SCROLL.set(Some((Instant::now(), ev.position)));
                glide.update(cx, |g, _| g.target = None);
            }
            return;
        }
        let dy = ev.delta.pixel_delta(px(LINE)).y;
        if f32::from(dy) == 0. || !hitbox.should_handle_scroll(window) {
            return;
        }
        let dy = -f32::from(dy);
        let from = glide.read(cx).target.unwrap_or_else(|| target.top());
        let max = target.max();
        let room = if dy > 0. {
            from < max - 0.5
        } else {
            from > 0.5
        };
        match phase {
            DispatchPhase::Capture => {
                if !room {
                    return;
                }
                let claim = cx.default_global::<WheelClaim>();
                let live = claim.0.filter(|(_, _, at)| at.elapsed().as_millis() < 50);
                if live.is_none_or(|(_, a, _)| area < a) {
                    claim.0 = Some((id, area, Instant::now()));
                }
            }
            DispatchPhase::Bubble => {
                let mine = cx
                    .try_global::<WheelClaim>()
                    .and_then(|c| c.0)
                    .is_some_and(|(owner, _, _)| owner == id);
                if !mine {
                    return;
                }
                cx.set_global(WheelClaim(None));
                let goal = (from + dy).clamp(0., max);
                let at = target.top();
                glide.update(cx, |g, _| {
                    if g.target.is_none() {
                        g.last = Some(Instant::now());
                        g.at = at;
                    }
                    g.target = Some(goal);
                });
                LAST_SCROLL.set(Some((Instant::now(), ev.position)));
                cx.stop_propagation();
                // Only the scrolled view: a refresh would redraw every other.
                cx.notify(view);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext};

    /// A 200px scroller over 2000px of content, optionally inside a 400px
    /// one that can also scroll.
    struct Probe {
        inner: ScrollHandle,
        outer: Option<ScrollHandle>,
    }

    impl Render for Probe {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let inner = div()
                .id("inner")
                .h(gpui::px(200.))
                .w(gpui::px(200.))
                .smooth_scroll_y_with(&self.inner, window, cx)
                .child(div().h(gpui::px(2000.)).w_full());
            match &self.outer {
                None => div().size_full().child(inner),
                Some(outer) => div().size_full().child(
                    div()
                        .id("outer")
                        .h(gpui::px(400.))
                        .w(gpui::px(400.))
                        .smooth_scroll_y_with(outer, window, cx)
                        .child(inner)
                        .child(div().h(gpui::px(2000.)).w_full()),
                ),
            }
        }
    }

    fn frame(cx: &mut VisualTestContext) {
        std::thread::sleep(std::time::Duration::from_millis(16));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    fn notch(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., -1.)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
    }

    fn top(h: &ScrollHandle) -> f32 {
        -f32::from(h.offset().y)
    }

    #[gpui::test]
    fn a_wheel_notch_glides_instead_of_jumping(cx: &mut TestAppContext) {
        let inner = ScrollHandle::new();
        let handle = inner.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Probe {
            inner: handle,
            outer: None,
        });
        frame(cx);
        notch(cx, point(gpui::px(50.), gpui::px(50.)));
        frame(cx);
        let first = top(&inner);
        assert!(
            first > 0. && first < LINE - 0.5,
            "first frame moved {first}"
        );
        for _ in 0..40 {
            frame(cx);
        }
        assert!(
            (top(&inner) - LINE).abs() < 0.01,
            "settled at {}",
            top(&inner)
        );
    }

    #[gpui::test]
    fn the_inner_scroller_takes_the_notch(cx: &mut TestAppContext) {
        let (inner, outer) = (ScrollHandle::new(), ScrollHandle::new());
        let (i, o) = (inner.clone(), outer.clone());
        let (_, cx) = cx.add_window_view(move |_, _| Probe {
            inner: i,
            outer: Some(o),
        });
        frame(cx);
        notch(cx, point(gpui::px(50.), gpui::px(50.)));
        for _ in 0..40 {
            frame(cx);
        }
        assert!(
            (top(&inner) - LINE).abs() < 0.01,
            "inner at {}",
            top(&inner)
        );
        assert_eq!(top(&outer), 0.);
    }

    #[test]
    fn the_goal_follows_content_that_shifts() {
        // Rows measured above pushed the view's offset down by 400.
        assert_eq!(rebase(220., 320., 720.), 620.);
        assert_eq!(rebase(220., 320., 320.), 220.);
    }

    #[test]
    fn glides_toward_the_target_and_stops() {
        let mut top = 0.;
        let mut frames = 0;
        while let Some(next) = step(top, 100., 16.) {
            assert!(next > top && next <= 100.);
            top = next;
            frames += 1;
        }
        // About 120-200ms at 60fps.
        assert!((7..=14).contains(&frames), "{frames}");
    }
}
