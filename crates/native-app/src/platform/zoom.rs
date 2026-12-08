//! Page zoom (`normalizeZoomLevel`, `DEFAULT_ZOOM_LEVEL`..`ZOOM_STEP` in
//! `shared/constants/themes.ts`, `zoomPreferenceService`).
//!
//! GPUI has no whole-window scale, so the zoom lives in the kit
//! (`vrcx_0_native_kit::scale`): its `px` is `gpui::px` times the zoom, and
//! everything drawn through it follows. [`apply_level`] sets that zoom from
//! the stored `VRCX_ZoomLevel`; [`sync_window`] keeps the window's rem size
//! (gpui-component's rem-sized widgets) in step. Both are cheap, so call
//! them whenever the level may have changed.

use gpui::{App, Window};

pub const DEFAULT_ZOOM_LEVEL: i64 = 100;
pub const MIN_ZOOM_LEVEL: i64 = 50;
pub const MAX_ZOOM_LEVEL: i64 = 200;
pub const ZOOM_STEP: i64 = 5;
/// GPUI's (and the browser's) default rem size in pixels.
const BASE_REM: f32 = 16.;

/// `normalizeZoomLevel`: whole percent in 50..=200; the default when empty
/// or not a number.
pub fn normalize_zoom_level(text: &str) -> i64 {
    if text.is_empty() {
        return DEFAULT_ZOOM_LEVEL;
    }
    let trimmed = text.trim();
    let value = if trimmed.is_empty() {
        0.
    } else {
        match trimmed.parse::<f64>() {
            Ok(value) if value.is_finite() => value,
            _ => return DEFAULT_ZOOM_LEVEL,
        }
    };
    (value.trunc() as i64).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL)
}

/// The rem size, in pixels, that shows `level` percent.
pub fn rem_size_for(level: i64) -> f32 {
    BASE_REM * level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL) as f32 / 100.
}

/// Sets the window's rem size for `level` (the stored `VRCX_ZoomLevel`).
pub fn apply(window: &mut Window, level: &str) {
    window.set_rem_size(gpui::px(rem_size_for(normalize_zoom_level(level))));
}

/// `level` moved by `delta` percent, clamped (`stepQueuedZoomLevelPreference`).
pub fn stepped(level: &str, delta: i64) -> i64 {
    (normalize_zoom_level(level) + delta).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL)
}

/// Sets the app-wide page zoom from the stored level text: the kit scales
/// every length by it and all windows redraw. Returns the level in effect.
pub fn apply_level(level: &str, cx: &mut App) -> i64 {
    let level = normalize_zoom_level(level);
    vrcx_0_native_kit::scale::set_zoom_percent(level, cx);
    level
}

/// Matches `window`'s rem size to the page zoom (call from the root view's
/// render: it is one store).
pub fn sync_window(window: &mut Window) {
    let level = vrcx_0_native_kit::scale::zoom_percent();
    window.set_rem_size(gpui::px(rem_size_for(level)));
}

/// `WHEEL_ZOOM_THRESHOLD`: wheel pixels that make one zoom step.
const WHEEL_ZOOM_THRESHOLD: f32 = 50.;
/// `WHEEL_GESTURE_IDLE_MS`: a pause that starts a new gesture.
const WHEEL_GESTURE_IDLE_MS: u64 = 200;

/// `useAppZoomShortcuts`' ctrl+wheel accumulator: wheel deltas add up until
/// they pass the threshold, then one step (+ for scrolling up). A pause or
/// a change of direction starts over.
#[derive(Default)]
pub struct WheelZoom {
    accumulated: f32,
    last_ms: u64,
}

impl WheelZoom {
    /// Feeds one wheel event (`delta_y` in pixels, positive scrolling down;
    /// `now_ms` any monotonic clock). Returns the zoom step in percent to
    /// apply (`ZOOM_STEP` or its negative), if the gesture reached one.
    pub fn feed(&mut self, delta_y: f32, now_ms: u64) -> Option<i64> {
        if delta_y == 0. {
            return None;
        }
        if now_ms.saturating_sub(self.last_ms) > WHEEL_GESTURE_IDLE_MS
            || delta_y.signum() != self.accumulated.signum()
        {
            self.accumulated = 0.;
        }
        self.last_ms = now_ms;
        self.accumulated += delta_y;
        if self.accumulated.abs() < WHEEL_ZOOM_THRESHOLD {
            return None;
        }
        self.accumulated = 0.;
        Some(if delta_y < 0. { ZOOM_STEP } else { -ZOOM_STEP })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_whole_and_clamped() {
        assert_eq!(normalize_zoom_level(""), 100);
        assert_eq!(normalize_zoom_level("abc"), 100);
        assert_eq!(normalize_zoom_level("NaN"), 100);
        assert_eq!(normalize_zoom_level("120"), 120);
        assert_eq!(normalize_zoom_level("120.9"), 120);
        assert_eq!(normalize_zoom_level("10"), 50);
        assert_eq!(normalize_zoom_level("900"), 200);
        assert_eq!(normalize_zoom_level(" 75 "), 75);
    }

    #[test]
    fn wheel_steps_after_the_threshold_and_resets() {
        let mut wheel = WheelZoom::default();
        assert_eq!(wheel.feed(-20., 1000), None);
        assert_eq!(wheel.feed(-20., 1050), None);
        assert_eq!(wheel.feed(-20., 1100), Some(ZOOM_STEP));
        // Down is zoom out; a pause or a flip starts over.
        assert_eq!(wheel.feed(30., 1150), None);
        assert_eq!(wheel.feed(30., 1200), Some(-ZOOM_STEP));
        assert_eq!(wheel.feed(-30., 1250), None);
        assert_eq!(wheel.feed(-30., 1700), None);
        assert_eq!(wheel.feed(0., 1710), None);
        assert_eq!(wheel.feed(-60., 1720), Some(ZOOM_STEP));
    }

    #[test]
    fn stepping_clamps() {
        assert_eq!(stepped("100", ZOOM_STEP), 105);
        assert_eq!(stepped("100", -ZOOM_STEP), 95);
        assert_eq!(stepped("200", ZOOM_STEP), 200);
        assert_eq!(stepped("50", -ZOOM_STEP), 50);
        assert_eq!(stepped("", ZOOM_STEP), 105);
    }

    #[test]
    fn rem_size_follows_the_level() {
        assert_eq!(rem_size_for(100), 16.);
        assert_eq!(rem_size_for(200), 32.);
        assert_eq!(rem_size_for(50), 8.);
        assert_eq!(rem_size_for(1000), 32.);
    }
}
