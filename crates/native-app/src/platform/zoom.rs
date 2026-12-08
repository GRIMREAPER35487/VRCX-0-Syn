//! Page zoom (`normalizeZoomLevel`, `DEFAULT_ZOOM_LEVEL`..`ZOOM_STEP` in
//! `shared/constants/themes.ts`).
//!
//! GPUI has no page zoom: the only scale it offers is the window's rem size,
//! and the kit sizes everything in pixels, so [`apply`] changes nothing the
//! user can see until the kit's sizes move to `rems`. It is kept ready (and
//! not called by default) so that switch is one line in the shell.

use gpui::{px, Window};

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
    window.set_rem_size(px(rem_size_for(normalize_zoom_level(level))));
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
    fn rem_size_follows_the_level() {
        assert_eq!(rem_size_for(100), 16.);
        assert_eq!(rem_size_for(200), 32.);
        assert_eq!(rem_size_for(50), 8.);
        assert_eq!(rem_size_for(1000), 32.);
    }
}
