//! Page zoom (`zoomPreferenceService`): GPUI has no whole-window scale (the
//! platform sets the window's scale factor, `Window::set_rem_size` only moves
//! `rems`, and an element cannot be transformed), so the kit sizes with
//! [`px`] below instead of `gpui::px`. It is `gpui::px` times the page zoom,
//! so every length drawn through it grows and shrinks together, the way
//! Chrome's page zoom scales CSS pixels.
//!
//! Sizes stay in CSS pixels everywhere else (constants, stored widths,
//! config values). Convert only at the edge:
//! - drawing: `px(10.)` (this module's), never `gpui::px(10.)`;
//! - measuring (a `Pixels` read back from bounds, mouse positions, text
//!   shaped at `px(size)`): [`css`] / [`css_px`] turn it back into CSS pixels
//!   before mixing it with constants or storing it.
//!
//! Change the zoom with [`set_zoom_percent`]; at 100 every function here is
//! the identity.

use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{App, Pixels};

/// `DEFAULT_ZOOM_LEVEL`..`MAX_ZOOM_LEVEL` of `shared/constants/themes.ts`.
pub const MIN_ZOOM_PERCENT: i64 = 50;
pub const MAX_ZOOM_PERCENT: i64 = 200;
pub const DEFAULT_ZOOM_PERCENT: i64 = 100;

/// The zoom factor as `f32` bits (1.0 = 100%).
static ZOOM: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// The page zoom as a factor (1.0 at 100%).
pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(Ordering::Relaxed))
}

/// The page zoom in percent.
pub fn zoom_percent() -> i64 {
    (zoom() * 100.).round() as i64
}

/// `gpui::px` scaled by the page zoom. Use it for every length that should
/// follow the zoom (all of them, in practice).
#[inline]
pub fn px(value: f32) -> Pixels {
    gpui::px(value * zoom())
}

/// `px` for a value that is already a `Pixels` in CSS pixels.
#[inline]
pub fn scaled(value: Pixels) -> Pixels {
    gpui::px(f32::from(value) * zoom())
}

/// A measured length (bounds, a mouse delta) back in CSS pixels.
#[inline]
pub fn css(value: Pixels) -> f32 {
    f32::from(value) / zoom()
}

/// A measured length back in CSS pixels, as `Pixels` (for unscaled maths
/// that is then passed to [`px`]-free APIs).
#[inline]
pub fn css_px(value: Pixels) -> Pixels {
    gpui::px(css(value))
}

/// A measured size (the viewport, bounds) back in CSS pixels.
#[inline]
pub fn css_size(value: gpui::Size<Pixels>) -> gpui::Size<Pixels> {
    gpui::size(css_px(value.width), css_px(value.height))
}

/// A measured `f32` of device-independent pixels back in CSS pixels.
#[inline]
pub fn css_f32(value: f32) -> f32 {
    value / zoom()
}

/// Clamps a percent into the allowed range.
pub fn clamp_percent(percent: i64) -> i64 {
    percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT)
}

/// Sets the page zoom (percent, clamped to 50..=200) and repaints. Returns
/// whether it changed. Also re-applies the component theme (its base font
/// size is a pixel size) and asks every window to redraw.
pub fn set_zoom_percent(percent: i64, cx: &mut App) -> bool {
    let percent = clamp_percent(percent);
    let factor = percent as f32 / 100.;
    if ZOOM.swap(factor.to_bits(), Ordering::Relaxed) == factor.to_bits() {
        return false;
    }
    if cx.has_global::<crate::theme::KitTheme>() {
        crate::theme::apply_component_theme(None, cx);
    }
    cx.refresh_windows();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tests never touch the shared zoom (other tests draw with it in
    // parallel); the default is 100%, where every conversion is the identity.
    #[test]
    fn scaling_is_the_identity_at_100() {
        assert_eq!(zoom(), 1.);
        assert_eq!(zoom_percent(), 100);
        assert_eq!(f32::from(px(10.)), 10.);
        assert_eq!(css(px(10.)), 10.);
        assert_eq!(css_f32(7.), 7.);
        assert_eq!(f32::from(scaled(gpui::px(16.))), 16.);
    }

    #[test]
    fn percent_is_clamped() {
        assert_eq!(clamp_percent(10), 50);
        assert_eq!(clamp_percent(900), 200);
        assert_eq!(clamp_percent(120), 120);
    }
}
