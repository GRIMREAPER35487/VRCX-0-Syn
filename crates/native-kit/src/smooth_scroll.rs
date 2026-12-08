//! Eased mouse-wheel scrolling (Chromium's smooth scrolling, which the
//! WebView gave every scroll container). A wheel notch moves a target and
//! the content glides to it over about 120ms; touchpads and other precise
//! input still scroll directly.
//!
//! [`smooth_wheel`] is an overlay laid over a scroll container, after it, so
//! its wheel listener runs before the container's own. When scrollers nest,
//! the smallest hovered one that can still move takes the notch (claimed in
//! the capture phase), so an inner list wins over the page around it.

use std::time::Instant;

use crate::scale::px;
use gpui::{
    canvas, div, point, prelude::*, App, DispatchPhase, ElementId, Global, HitboxBehavior,
    HitboxId, ListState, ScrollEvent, ScrollHandle, Window,
};

/// What a [`smooth_wheel`] overlay scrolls.
#[derive(Clone)]
pub enum ScrollTarget {
    List(ListState),
    Handle(ScrollHandle),
}

impl ScrollTarget {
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

/// An overlay (absolute, filling its parent) that eases wheel scrolling of
/// `target`. Put it in the scroll container's parent, after the container.
pub fn smooth_wheel(
    id: impl Into<ElementId>,
    target: ScrollTarget,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let glide = window.use_keyed_state(id.into(), cx, |_, _| Glide::default());
    let paint_target = target.clone();
    div().absolute().inset_0().child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                // Advance the glide one frame.
                let state = glide.read(cx);
                if let Some(goal) = state.target {
                    let now = Instant::now();
                    let dt = state
                        .last
                        .map(|t| now.duration_since(t).as_secs_f32() * 1000.)
                        .unwrap_or(16.);
                    let next = step(paint_target.top(), goal, dt);
                    glide.update(cx, |g, _| {
                        g.last = Some(now);
                        if next.is_none() {
                            g.target = None;
                        }
                    });
                    match next {
                        Some(top) => {
                            paint_target.set(top);
                            window.request_animation_frame();
                        }
                        None => paint_target.set(goal),
                    }
                }

                let area = f32::from(bounds.size.width) * f32::from(bounds.size.height);
                let id = hitbox.id;
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if ev.delta.precise() || ev.modifiers.shift || cx.reduce_motion() {
                        // Touchpads (and reduced motion) scroll directly; stop
                        // any glide so the two don't fight.
                        if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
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
                            glide.update(cx, |g, _| {
                                if g.target.is_none() {
                                    g.last = Some(Instant::now());
                                }
                                g.target = Some(goal);
                            });
                            cx.stop_propagation();
                            window.refresh();
                        }
                    }
                });
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
