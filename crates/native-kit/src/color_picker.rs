//! `<Input type="color">` as the web app uses it (`AccentColorPicker`, the
//! trust colour rows, the profile background picker): a swatch box
//! (`h-8 w-11 p-1`) that opens a picker. The browser's picker is the
//! operating system's; this one is a saturation/value square, a hue strip
//! and a hex field, in the same popover look as the rest of the kit.
//!
//! ```ignore
//! ColorPicker::new("accent-color", "#2563eb")
//!     .on_change(|hex, window, cx| { /* hex is `#rrggbb`, lowercase */ })
//! ```
//!
//! The value is always `#rrggbb`. The caller owns it: pass the current value
//! on every render and store what `on_change` reports. `on_change` is called
//! on each change while dragging, and when a full six digit hex is typed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::scale::px;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, App, Bounds, ElementId,
    Entity, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba,
    Window,
};
use gpui_component::input::InputState;

use crate::components::Expandable;
use crate::input::{input_state, TextInput};
use crate::overlay::{Align, Popover};
use crate::theme::{radius_lg, radius_md, theme};

/// `normalizeCustomThemeColor`: `#rrggbb` or `rrggbb` or `#rgb`, lowercased
/// to `#rrggbb`; `None` for anything else.
pub fn normalize_hex_color(value: &str) -> Option<String> {
    let value = value.trim().to_lowercase();
    let digits = value.strip_prefix('#').unwrap_or(&value);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => Some(format!("#{digits}")),
        // The short form needs its `#`.
        3 if value.starts_with('#') => {
            let mut out = String::from("#");
            for c in digits.chars() {
                out.push(c);
                out.push(c);
            }
            Some(out)
        }
        _ => None,
    }
}

/// Whether `value` is a full six digit hex colour (with or without `#`).
fn is_full_hex(value: &str) -> bool {
    let digits = value.trim().trim_start_matches('#');
    digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// `#rrggbb` to its channels.
pub fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let hex = normalize_hex_color(hex)?;
    let n = u32::from_str_radix(&hex[1..], 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// Channels to `#rrggbb`.
pub fn rgb_to_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Hue in degrees (0 to 360), saturation and value (0 to 1).
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255., g as f32 / 255., b as f32 / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0. {
        0.
    } else if max == r {
        60. * (((g - b) / delta).rem_euclid(6.))
    } else if max == g {
        60. * ((b - r) / delta + 2.)
    } else {
        60. * ((r - g) / delta + 4.)
    };
    let saturation = if max == 0. { 0. } else { delta / max };
    (hue, saturation, max)
}

/// The inverse of [`rgb_to_hsv`].
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.);
    let (s, v) = (s.clamp(0., 1.), v.clamp(0., 1.));
    let c = v * s;
    let x = c * (1. - ((h / 60.).rem_euclid(2.) - 1.).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.) as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let to = |channel: f32| ((channel + m) * 255.).round().clamp(0., 255.) as u8;
    (to(r), to(g), to(b))
}

fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let (r, g, b) = hsv_to_rgb(h, s, v);
    rgb_to_hex(r, g, b)
}

fn color_of(hex: &str) -> Hsla {
    let (r, g, b) = hex_to_rgb(hex).unwrap_or((0, 0, 0));
    Hsla::from(Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    })
}

type ChangeFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    None,
    Square,
    Hue,
}

/// A picker's state across frames.
struct Inner {
    /// Hue, saturation, value: kept so a grey keeps its hue.
    hsv: Cell<(f32, f32, f32)>,
    drag: Cell<Drag>,
    square: Cell<Bounds<Pixels>>,
    strip: Cell<Bounds<Pixels>>,
    /// The field's text when last looked at.
    last_text: RefCell<String>,
    /// The value when last looked at.
    last_value: RefCell<String>,
    field: Entity<InputState>,
}

fn fraction(position: Pixels, origin: Pixels, size: Pixels) -> f32 {
    let size = f32::from(size);
    if size <= 0. {
        return 0.;
    }
    (f32::from(position - origin) / size).clamp(0., 1.)
}

/// Moves the thumb being dragged to `position` and reports the colour.
fn drag_to(
    inner: &Inner,
    position: Point<Pixels>,
    on_change: &Option<ChangeFn>,
    window: &mut Window,
    cx: &mut App,
) {
    let (mut h, mut s, mut v) = inner.hsv.get();
    match inner.drag.get() {
        Drag::None => return,
        Drag::Square => {
            let b = inner.square.get();
            s = fraction(position.x, b.origin.x, b.size.width);
            v = 1. - fraction(position.y, b.origin.y, b.size.height);
        }
        Drag::Hue => {
            let b = inner.strip.get();
            h = fraction(position.x, b.origin.x, b.size.width) * 360.;
        }
    }
    inner.hsv.set((h, s, v));
    let hex = hsv_to_hex(h, s, v);
    if *inner.last_value.borrow() != hex {
        *inner.last_value.borrow_mut() = hex.clone();
        if let Some(f) = on_change {
            f(hex, window, cx);
        }
    }
    window.refresh();
}

/// The swatch box: `h-8 w-11 rounded-lg border-input p-1` around the colour.
#[derive(IntoElement)]
struct Swatch {
    id: ElementId,
    color: Hsla,
    width: f32,
    height: f32,
    disabled: bool,
    expanded: bool,
}

impl Expandable for Swatch {
    fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

impl RenderOnce for Swatch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette();
        let dark = t.is_dark();
        div()
            .id(self.id)
            .flex_none()
            .w(px(self.width))
            .h(px(self.height))
            .p(px(4.))
            .rounded(radius_lg())
            .border_1()
            .border_color(if self.expanded {
                p.get("ring")
            } else {
                p.get("input")
            })
            .when(dark, |el| el.bg(p.get("input/30")))
            .when(self.disabled, |el| el.opacity(0.5))
            .when(!self.disabled, |el| el.cursor_pointer())
            .child(
                div()
                    .size_full()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(p.alpha("foreground", 10.))
                    .bg(self.color),
            )
    }
}

/// `<Input type="color">`.
#[derive(IntoElement)]
pub struct ColorPicker {
    id: ElementId,
    value: String,
    width: f32,
    height: f32,
    disabled: bool,
    on_change: Option<ChangeFn>,
}

impl ColorPicker {
    /// `value` is the colour as `#rrggbb` (anything else shows black).
    pub fn new(id: impl Into<ElementId>, value: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            width: 44.,
            height: 32.,
            disabled: false,
            on_change: None,
        }
    }
    /// The swatch's size (`h-8 w-11`; the accent picker uses `size-7`).
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the new `#rrggbb`.
    pub fn on_change(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

const SQUARE_W: f32 = 196.;
const SQUARE_H: f32 = 128.;
const STRIP_H: f32 = 12.;
const THUMB: f32 = 14.;

fn thumb(x: f32, y: f32, fill: Hsla) -> gpui::Div {
    div()
        .absolute()
        .left(px(x - THUMB / 2.))
        .top(px(y - THUMB / 2.))
        .size(px(THUMB))
        .rounded_full()
        .border_2()
        .border_color(gpui::white())
        .bg(fill)
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., 0.4),
            offset: point(px(0.), px(1.)),
            blur_radius: crate::theme::css_blur(3.),
            spread_radius: px(0.),
            inset: false,
        }])
}

impl RenderOnce for ColorPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = normalize_hex_color(&self.value).unwrap_or_else(|| "#000000".into());
        let swatch = Swatch {
            id: (self.id.clone(), "swatch").into(),
            color: color_of(&value),
            width: self.width,
            height: self.height,
            disabled: self.disabled,
            expanded: false,
        };
        if self.disabled {
            return swatch.into_any_element();
        }

        let initial = value.clone();
        let inner = window
            .use_keyed_state(self.id.clone(), cx, move |window, cx| {
                let (r, g, b) = hex_to_rgb(&initial).unwrap_or((0, 0, 0));
                Rc::new(Inner {
                    hsv: Cell::new(rgb_to_hsv(r, g, b)),
                    drag: Cell::new(Drag::None),
                    square: Cell::new(Bounds::default()),
                    strip: Cell::new(Bounds::default()),
                    last_text: RefCell::new(initial.clone()),
                    last_value: RefCell::new(initial.clone()),
                    field: input_state("#rrggbb", &initial, window, cx),
                })
            })
            .read(cx)
            .clone();

        // The value changed outside the picker: follow it.
        if *inner.last_value.borrow() != value {
            *inner.last_value.borrow_mut() = value.clone();
            let (r, g, b) = hex_to_rgb(&value).unwrap_or((0, 0, 0));
            let (h, s, v) = rgb_to_hsv(r, g, b);
            let (old_h, _, _) = inner.hsv.get();
            // A grey or black has no hue of its own: keep the one shown.
            inner
                .hsv
                .set((if s == 0. || v == 0. { old_h } else { h }, s, v));
            let text = inner.field.read(cx).value().to_string();
            if normalize_hex_color(&text).as_deref() != Some(value.as_str()) {
                *inner.last_text.borrow_mut() = value.clone();
                let next = value.clone();
                inner
                    .field
                    .update(cx, |field, cx| field.set_value(next, window, cx));
            }
        }
        // A full hex was typed: report it. (The caller may be in the middle
        // of rendering, so it is told after this frame.)
        let text = inner.field.read(cx).value().to_string();
        if *inner.last_text.borrow() != text {
            *inner.last_text.borrow_mut() = text.clone();
            if is_full_hex(&text) {
                if let (Some(next), Some(f)) = (normalize_hex_color(&text), self.on_change.clone())
                {
                    if next != value {
                        window.defer(cx, move |window, cx| f(next, window, cx));
                    }
                }
            }
        }

        let (hue, saturation, brightness) = inner.hsv.get();
        let on_change = self.on_change.clone();
        Popover::new((self.id.clone(), "popover"), swatch)
            .width(SQUARE_W + 20.)
            .align(Align::Start)
            .content(move |_, _, cx| {
                let t = theme(cx);
                let p = t.palette().clone();
                let pure = color_of(&hsv_to_hex(hue, 1., 1.));
                let current = color_of(&hsv_to_hex(hue, saturation, brightness));

                // Saturation to the right, value upwards.
                let down = (inner.clone(), on_change.clone());
                let square = div()
                    .id("color-square")
                    .relative()
                    .w(px(SQUARE_W))
                    .h(px(SQUARE_H))
                    .rounded(radius_md())
                    .overflow_hidden()
                    .cursor_crosshair()
                    .bg(pure)
                    .child(div().absolute().size_full().bg(linear_gradient(
                        90.,
                        linear_color_stop(gpui::hsla(0., 0., 1., 1.), 0.),
                        linear_color_stop(gpui::hsla(0., 0., 1., 0.), 1.),
                    )))
                    .child(div().absolute().size_full().bg(linear_gradient(
                        180.,
                        linear_color_stop(gpui::hsla(0., 0., 0., 0.), 0.),
                        linear_color_stop(gpui::hsla(0., 0., 0., 1.), 1.),
                    )))
                    .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                        down.0.drag.set(Drag::Square);
                        drag_to(&down.0, e.position, &down.1, window, cx);
                    });
                let square_bounds = inner.clone();
                let square = div().relative().child(square).child(
                    canvas(move |b, _, _| square_bounds.square.set(b), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                );
                let square = square.child(thumb(
                    saturation * SQUARE_W,
                    (1. - brightness) * SQUARE_H,
                    current,
                ));

                // The hue strip: the six steps of the colour wheel.
                let stops = [0., 60., 120., 180., 240., 300., 360.];
                let mut strip = div()
                    .id("color-hue")
                    .flex()
                    .w(px(SQUARE_W))
                    .h(px(STRIP_H))
                    .rounded_full()
                    .overflow_hidden()
                    .cursor_pointer();
                for pair in stops.windows(2) {
                    strip = strip.child(div().h_full().flex_1().bg(linear_gradient(
                        90.,
                        linear_color_stop(color_of(&hsv_to_hex(pair[0], 1., 1.)), 0.),
                        linear_color_stop(color_of(&hsv_to_hex(pair[1], 1., 1.)), 1.),
                    )));
                }
                let down = (inner.clone(), on_change.clone());
                let strip = strip.on_mouse_down(
                    MouseButton::Left,
                    move |e: &MouseDownEvent, window, cx| {
                        down.0.drag.set(Drag::Hue);
                        drag_to(&down.0, e.position, &down.1, window, cx);
                    },
                );
                let strip_bounds = inner.clone();
                let strip = div()
                    .relative()
                    .child(strip)
                    .child(
                        canvas(move |b, _, _| strip_bounds.strip.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(thumb(
                        hue / 360. * SQUARE_W,
                        STRIP_H / 2.,
                        color_of(&hsv_to_hex(hue, 1., 1.)),
                    ));

                // Follows a drag past the edges and ends it.
                let (move_inner, move_change) = (inner.clone(), on_change.clone());
                let up_inner = inner.clone();
                let follow = canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let (inner, change) = (move_inner.clone(), move_change.clone());
                        window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                            if inner.drag.get() != Drag::None {
                                drag_to(&inner, e.position, &change, window, cx);
                            }
                        });
                        let up = up_inner.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| {
                            up.drag.set(Drag::None);
                        });
                    },
                )
                .absolute()
                .size_full();

                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(follow)
                    .child(square)
                    .child(strip)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(28.))
                                    .rounded(radius_md())
                                    .border_1()
                                    .border_color(p.alpha("foreground", 10.))
                                    .bg(current),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(TextInput::new(&inner.field).compact(28., 13., 18.)),
                            ),
                    )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_like_normalize_custom_theme_color() {
        assert_eq!(normalize_hex_color("#2563EB").as_deref(), Some("#2563eb"));
        assert_eq!(normalize_hex_color(" 2563eb ").as_deref(), Some("#2563eb"));
        assert_eq!(normalize_hex_color("#abc").as_deref(), Some("#aabbcc"));
        // The short form needs its `#`.
        assert_eq!(normalize_hex_color("abc"), None);
        assert_eq!(normalize_hex_color("#12345"), None);
        assert_eq!(normalize_hex_color("#gggggg"), None);
        assert_eq!(normalize_hex_color(""), None);
        assert!(is_full_hex("2563EB"));
        assert!(!is_full_hex("#abc"));
    }

    #[test]
    fn hsv_round_trips_through_hex() {
        for hex in [
            "#2563eb", "#ff0000", "#00ff00", "#0000ff", "#808080", "#ffffff", "#000000",
        ] {
            let (r, g, b) = hex_to_rgb(hex).unwrap();
            let (h, s, v) = rgb_to_hsv(r, g, b);
            assert_eq!(hsv_to_hex(h, s, v), hex, "{hex}");
        }
        assert_eq!(rgb_to_hsv(255, 0, 0).0, 0.);
        assert_eq!(rgb_to_hsv(0, 255, 0).0, 120.);
        assert_eq!(rgb_to_hsv(0, 0, 255).0, 240.);
        assert_eq!(hsv_to_hex(360., 1., 1.), "#ff0000");
    }

    #[test]
    fn drag_fractions_clamp_to_the_box() {
        assert_eq!(fraction(px(50.), px(0.), px(100.)), 0.5);
        assert_eq!(fraction(px(-5.), px(0.), px(100.)), 0.);
        assert_eq!(fraction(px(500.), px(0.), px(100.)), 1.);
        assert_eq!(fraction(px(5.), px(0.), px(0.)), 0.);
    }
}
