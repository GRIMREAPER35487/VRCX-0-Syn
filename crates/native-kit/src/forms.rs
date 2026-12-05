//! Form pieces: `label.tsx`, `field.tsx`, `number-field.tsx`, `slider.tsx`.
//! The input group is [`crate::input::TextInput`] with a prefix or suffix.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, prelude::*, px, relative, App, Bounds, BoxShadow, ElementId, Entity, Focusable,
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    SharedString, TextAlign, Window,
};
use gpui_component::input::{Input, InputState};

use crate::components::{corners, icon, tab_stop, Ring};
use crate::theme::{radius_lg, text, theme};

fn sm<E: Styled>(el: E) -> E {
    el.text_size(px(text::SM))
}

/// `label.tsx` / `FieldLabel`: `text-sm/4 font-medium text-foreground`.
pub fn label(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    sm(div())
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme(cx).palette().get("foreground"))
        .child(text.into())
}

/// `FieldDescription`: `text-sm leading-normal text-muted-foreground`.
pub fn field_description(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    sm(div())
        .line_height(px(21.))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(text.into())
}

/// `FieldError`: `text-sm text-destructive`.
pub fn field_error(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    sm(div())
        .line_height(px(text::SM_LINE))
        .text_color(theme(cx).palette().get("destructive"))
        .child(text.into())
}

/// `Field` (vertical): label, control, description or error, `gap-2`.
pub fn field() -> gpui::Div {
    div().flex().flex_col().w_full().gap(px(8.))
}

/// `Field orientation="horizontal"`: a switch or checkbox beside its label.
pub fn field_row() -> gpui::Div {
    div().flex().flex_row().items_center().w_full().gap(px(8.))
}

/// `FieldGroup`: fields `gap-5` apart.
pub fn field_group() -> gpui::Div {
    div().flex().flex_col().w_full().gap(px(20.))
}

// ------------------------------------------------------------ Number field

/// `shadow-xs/5`.
fn shadow_xs_5() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::hsla(0., 0., 0., 0.05),
        offset: gpui::point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    }]
}

fn step_value(state: &Entity<InputState>, by: f64, window: &mut Window, cx: &mut App) {
    let current = state.read(cx).value().trim().parse::<f64>().unwrap_or(0.);
    let next = current + by;
    let text = if next.fract() == 0. {
        format!("{next:.0}")
    } else {
        format!("{next}")
    };
    state.update(cx, |s, cx| s.set_value(text, window, cx));
}

/// `number-field.tsx`: `NumberFieldGroup` with decrement, input, increment.
/// Arrow Up / Down step the value too. `state` holds the text, as for a
/// [`crate::input::TextInput`].
pub fn number_field(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    width: f32,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let t = theme(cx);
    let p = t.palette();
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    // bg-background, dark:bg-input/32; focus-within: border-ring
    // ring-[3px] ring-ring/24.
    let bg = if t.is_dark() {
        p.alpha("input", 32.)
    } else {
        p.get("background")
    };
    let hover = p.get("accent");
    let fg = p.get("foreground");
    // rounded-s/e-[calc(var(--radius-lg)-1px)], px-[calc(--spacing(3)-1px)]
    let inner = radius_lg() - px(1.);
    let stepper = |id: &'static str, name: &'static str, by: f64, start: bool| {
        let state = state.clone();
        let el = div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h_full()
            .px(px(11.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon(name, 16., fg))
            .on_click(move |_, window, cx| step_value(&state, by, window, cx));
        if start {
            corners(el, inner, px(0.), px(0.), inner)
        } else {
            corners(el, px(0.), inner, inner, px(0.))
        }
    };
    let keys = state.clone();
    div()
        .id(id.into())
        .relative()
        .flex()
        .w(px(width))
        .h(px(32.))
        .rounded(radius_lg())
        .border_1()
        .border_color(if focused {
            p.get("ring")
        } else {
            p.get("input")
        })
        .bg(bg)
        .when(!focused, |el| el.shadow(shadow_xs_5()))
        .when(focused, |el| {
            el.child(
                Ring::Outer {
                    border: p.get("ring"),
                    ring: p.alpha("ring", 24.),
                }
                .outline(radius_lg()),
            )
        })
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let by = match event.keystroke.key.as_str() {
                "up" => 1.,
                "down" => -1.,
                _ => return,
            };
            step_value(&keys, by, window, cx);
            cx.stop_propagation();
        })
        .child(stepper("dec", "minus", -1., true))
        .child(
            Input::new(state)
                .appearance(false)
                .flex_1()
                .h(px(30.))
                .px(px(11.))
                .text_align(TextAlign::Center),
        )
        .child(stepper("inc", "plus", 1., false))
}

// ------------------------------------------------------------ Slider

type SliderChange = Rc<dyn Fn(&[f32], &mut Window, &mut App)>;

struct SliderState {
    values: Vec<f32>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: Option<usize>,
    hovered: Option<usize>,
}

/// `slider.tsx`: a `h-1` track, `bg-primary` range and `size-3` thumbs with
/// `thumbAlignment="edge"` (a thumb at 0 or 100 sits inside the track).
/// One value draws a range from the start; two draw the range between them.
/// Drag a thumb or click the track; Arrow keys, Home and End move a focused
/// thumb by 1.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    values: Vec<f32>,
    min: f32,
    max: f32,
    disabled: bool,
    on_change: Option<SliderChange>,
}

impl Slider {
    pub fn new(id: impl Into<ElementId>, values: impl Into<Vec<f32>>) -> Self {
        Self {
            id: id.into(),
            values: values.into(),
            min: 0.,
            max: 100.,
            disabled: false,
            on_change: None,
        }
    }
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_change(mut self, f: impl Fn(&[f32], &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

const THUMB: f32 = 12.;

fn set_value(
    state: &Entity<SliderState>,
    index: usize,
    value: f32,
    (min, max): (f32, f32),
    on_change: &Option<SliderChange>,
    window: &mut Window,
    cx: &mut App,
) {
    let value = value.round().clamp(min, max);
    let values = state.update(cx, |s, cx| {
        // Thumbs keep their order: one cannot pass the other.
        let lo = if index > 0 { s.values[index - 1] } else { min };
        let hi = s.values.get(index + 1).copied().unwrap_or(max);
        s.values[index] = value.clamp(lo, hi);
        cx.notify();
        s.values.clone()
    });
    window.refresh();
    if let Some(f) = on_change {
        f(&values, window, cx);
    }
}

/// The value under `x`, for a track whose thumbs travel `THUMB` less than
/// its width.
fn value_at(bounds: Bounds<Pixels>, x: Pixels, (min, max): (f32, f32)) -> f32 {
    let travel = (f32::from(bounds.size.width) - THUMB).max(1.);
    let t = ((f32::from(x - bounds.origin.x) - THUMB / 2.) / travel).clamp(0., 1.);
    min + t * (max - min)
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial = self.values.clone();
        let state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "slider".into()),
            cx,
            move |_, _| SliderState {
                values: initial,
                bounds: Rc::new(Cell::new(Bounds::default())),
                dragging: None,
                hovered: None,
            },
        );
        let p = theme(cx).palette().clone();
        let (min, max) = (self.min, self.max);
        let span = (max - min).max(f32::EPSILON);
        let s = state.read(cx);
        let values = s.values.clone();
        let (dragging, hovered) = (s.dragging, s.hovered);
        let bounds = s.bounds.clone();
        let frac = |v: f32| ((v - min) / span).clamp(0., 1.);

        // Range: from the start to the thumb's centre, or between centres.
        let (from, to): (Option<f32>, f32) = match values.as_slice() {
            [] => (None, 0.),
            [one] => (None, frac(*one)),
            [first, .., last] => (Some(frac(*first)), frac(*last)),
        };
        let range = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(from.unwrap_or(0.)))
            .ml(px(from.map_or(0., |f| THUMB / 2. - THUMB * f)))
            .right(relative(1. - to))
            .mr(px(THUMB * to - THUMB / 2.))
            .bg(p.get("primary"));

        let mut root = div()
            .id(self.id.clone())
            .relative()
            .w_full()
            .h(px(4.))
            .when(self.disabled, |el| el.opacity(0.5))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.get("muted"))
                    .child(range),
            );

        if !self.disabled {
            // A press anywhere on the control (the thumbs' `after:-inset-2` hit
            // area included) grabs the nearest thumb and moves it there.
            let down_state = state.clone();
            let on_change = self.on_change.clone();
            root = root.child(
                div()
                    .id("hit")
                    .absolute()
                    .top(px(-8.))
                    .bottom(px(-8.))
                    .left(px(-8.))
                    .right(px(-8.))
                    .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                        let bounds = down_state.read(cx).bounds.get();
                        let v = value_at(bounds, e.position.x, (min, max));
                        let values = down_state.read(cx).values.clone();
                        let Some(index) = values
                            .iter()
                            .enumerate()
                            .min_by(|a, b| (a.1 - v).abs().total_cmp(&(b.1 - v).abs()))
                            .map(|(i, _)| i)
                        else {
                            return;
                        };
                        down_state.update(cx, |s, _| s.dragging = Some(index));
                        set_value(&down_state, index, v, (min, max), &on_change, window, cx);
                    }),
            );
        }

        for (index, value) in values.iter().enumerate() {
            let f = frac(*value);
            let key =
                ElementId::NamedChild(Arc::new(self.id.clone()), format!("thumb-{index}").into());
            let active = dragging == Some(index) || hovered == Some(index);
            let mut thumb = div()
                .id(key.clone())
                .absolute()
                .top(px(-4.))
                .left(relative(f))
                .ml(px(-THUMB * f))
                .size(px(THUMB))
                .rounded_full()
                .border_1()
                .border_color(p.get("ring"))
                .bg(gpui::white())
                .when(active && !self.disabled, |el| {
                    el.child(Ring::standard(&p).outline(px(THUMB / 2.)))
                });
            if !self.disabled {
                let hover_state = state.clone();
                thumb = thumb.on_hover(move |over, window, cx| {
                    hover_state.update(cx, |s, _| {
                        if *over {
                            s.hovered = Some(index);
                        } else if s.hovered == Some(index) {
                            s.hovered = None;
                        }
                    });
                    window.refresh();
                });
                let key_state = state.clone();
                let on_change = self.on_change.clone();
                thumb = tab_stop(
                    thumb,
                    &key,
                    Ring::standard(&p),
                    px(THUMB / 2.),
                    None,
                    window,
                    cx,
                )
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let current = key_state.read(cx).values[index];
                    let next = match event.keystroke.key.as_str() {
                        "left" | "down" => current - 1.,
                        "right" | "up" => current + 1.,
                        "home" => min,
                        "end" => max,
                        _ => return,
                    };
                    set_value(&key_state, index, next, (min, max), &on_change, window, cx);
                    cx.stop_propagation();
                });
            }
            root = root.child(thumb);
        }

        if self.disabled {
            return root;
        }

        // Track the bounds for pointer maths, and follow a drag past the
        // element's edges.
        let paint_state = state.clone();
        let on_change = self.on_change.clone();
        let canvas_bounds = bounds.clone();
        root = root.child(
            canvas(
                move |b, _, _| canvas_bounds.set(b),
                move |_, _, window, _| {
                    let move_state = paint_state.clone();
                    let move_change = on_change.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                        let Some(index) = move_state.read(cx).dragging else {
                            return;
                        };
                        let bounds = move_state.read(cx).bounds.get();
                        let v = value_at(bounds, e.position.x, (min, max));
                        set_value(&move_state, index, v, (min, max), &move_change, window, cx);
                    });
                    let up_state = paint_state.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, window, cx| {
                        if up_state.read(cx).dragging.is_some() {
                            up_state.update(cx, |s, _| s.dragging = None);
                            window.refresh();
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        );

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn slider_thumbs_travel_inside_the_track() {
        // `thumbAlignment="edge"`: 0 and 100 put the thumb's centre 6px in.
        let b = Bounds::new(point(px(10.), px(0.)), size(px(320.), px(4.)));
        assert_eq!(value_at(b, px(16.), (0., 100.)), 0.);
        assert_eq!(value_at(b, px(0.), (0., 100.)), 0.);
        assert_eq!(value_at(b, px(324.), (0., 100.)), 100.);
        assert_eq!(value_at(b, px(170.), (0., 100.)), 50.);
        assert_eq!(value_at(b, px(170.), (20., 40.)), 30.);
    }
}
