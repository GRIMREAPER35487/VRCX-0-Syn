//! Form pieces: `label.tsx`, `field.tsx`, `number-field.tsx`, `slider.tsx`.
//! The input group is [`crate::input::TextInput`] with a prefix or suffix.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use crate::scale::px;
use gpui::{
    canvas, div, prelude::*, relative, App, Bounds, BoxShadow, CursorStyle, ElementId, Entity,
    Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, SharedString, TextAlign, Window,
};
use gpui_component::input::{IndentInline, Input, InputEvent, InputState, OutdentInline};

use crate::components::{corners, icon, tab_stop, Ring};
use crate::theme::{radius_lg, text, text_features, theme};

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
        blur_radius: crate::theme::css_blur(2.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The value, step and bounds of a number field.
#[derive(Clone, Copy)]
struct Bounds1 {
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
}

impl Bounds1 {
    fn clamp(&self, v: f64) -> f64 {
        let v = self.min.map_or(v, |m| v.max(m));
        self.max.map_or(v, |m| v.min(m))
    }
}

fn format_number(v: f64) -> String {
    if v.fract() == 0. {
        format!("{v:.0}")
    } else {
        // Trim float noise from steps like 0.1.
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok()
}

/// The value to step or scrub from: an empty field counts as 0.
fn read_number(state: &Entity<InputState>, cx: &App) -> f64 {
    parse_number(&state.read(cx).value()).unwrap_or(0.)
}

/// What a user may type: Base UI keeps everything else out of the field.
fn typed_number(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | '-' | '+'))
}

/// The value leaving the field puts back in range. An empty or unfinished
/// text is left as it is, as Base UI does on blur.
fn blur_value(text: &str, b: Bounds1) -> Option<f64> {
    parse_number(text).map(|v| b.clamp(v))
}

fn clamp_on_blur(state: &Entity<InputState>, b: Bounds1, window: &mut Window, cx: &mut App) {
    if let Some(v) = blur_value(&state.read(cx).value(), b) {
        set_number(state, v, window, cx);
    }
}

/// `onValueCommitted` for a value set without typing: the screens save on
/// `Blur` and Enter, and a stepper or a scrub does not focus the field.
fn commit(state: &Entity<InputState>, cx: &mut App) {
    state.update(cx, |_, cx| cx.emit(InputEvent::Blur));
}

fn set_number(state: &Entity<InputState>, v: f64, window: &mut Window, cx: &mut App) {
    let text = format_number(v);
    if state.read(cx).value().as_ref() != text {
        // `set_value` is silent; a stepped, scrubbed or clamped value is a
        // change like a typed one (`onValueChange`).
        state.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            cx.emit(InputEvent::Change);
        });
    }
}

fn step_value(
    state: &Entity<InputState>,
    steps: f64,
    b: Bounds1,
    window: &mut Window,
    cx: &mut App,
) {
    let next = b.clamp(read_number(state, cx) + steps * b.step);
    set_number(state, next, window, cx);
}

/// A click on a stepper: one step, committed if it changed the value.
fn click_step(
    state: &Entity<InputState>,
    steps: f64,
    b: Bounds1,
    window: &mut Window,
    cx: &mut App,
) {
    let before = state.read(cx).value();
    step_value(state, steps, b, window, cx);
    if state.read(cx).value() != before {
        commit(state, cx);
    }
}

/// `number-field.tsx`: `NumberFieldGroup` with decrement, input and
/// increment, digits in `tabular-nums`. Arrow Up / Down step the value.
/// With `scrub_label`, a `NumberFieldScrubArea` label above it changes the
/// value by one step per 2px dragged sideways. `state` holds the text, as
/// for a [`crate::input::TextInput`].
///
/// Every new value raises `InputEvent::Change`. A stepper click and the end
/// of a scrub also raise `InputEvent::Blur`, so a screen that saves on
/// `Blur` and Enter saves them too.
#[derive(IntoElement)]
pub struct NumberField {
    id: ElementId,
    state: Entity<InputState>,
    width: f32,
    bounds: Bounds1,
    label: Option<SharedString>,
    disabled: bool,
}

impl NumberField {
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            width: 128.,
            bounds: Bounds1 {
                min: None,
                max: None,
                step: 1.,
            },
            label: None,
            disabled: false,
        }
    }
    /// `disabled`: half opacity, no stepping, scrubbing or typing.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn min(mut self, min: f64) -> Self {
        self.bounds.min = Some(min);
        self
    }
    pub fn max(mut self, max: f64) -> Self {
        self.bounds.max = Some(max);
        self
    }
    pub fn step(mut self, step: f64) -> Self {
        self.bounds.step = step;
        self
    }
    pub fn scrub_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Pixels of sideways drag per step (`pixelSensitivity`).
const SCRUB_PX: f32 = 2.;

/// A scrub in progress: where it started and the value then.
#[derive(Clone, Copy, Default)]
struct Scrub {
    from: Option<(Pixels, f64)>,
}

/// Ends a scrub, committing once if it moved the value.
fn end_scrub(scrub: &Entity<Scrub>, state: &Entity<InputState>, from: f64, cx: &mut App) {
    scrub.update(cx, |s, _| s.from = None);
    if read_number(state, cx) != from {
        commit(state, cx);
    }
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = &self.state;
        let b = self.bounds;
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        // Only while focused, so a value the screen sets is never refused.
        state.update(cx, |s, cx| {
            s.set_validator(move |text, _| !focused || typed_number(text), cx)
        });
        let t = theme(cx);
        let p = t.palette();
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
        let disabled = self.disabled;
        let stepper = |id: &'static str, name: &'static str, steps: f64, start: bool| {
            let state = state.clone();
            let el = div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h_full()
                .px(px(11.))
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, window, cx| click_step(&state, steps, b, window, cx))
                })
                .child(icon(name, 16., fg));
            if start {
                corners(el, inner, px(0.), px(0.), inner)
            } else {
                corners(el, px(0.), inner, inner, px(0.))
            }
        };
        let keys = state.clone();
        let (tab, back_tab) = (state.clone(), state.clone());
        // Leaving the field puts an out-of-range value back in range.
        let blur = state.clone();
        let tnum = text_features(&["tnum"]);
        let group = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .w(px(self.width))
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
            .when(disabled, |el| el.opacity(0.5))
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                let steps = match event.keystroke.key.as_str() {
                    "up" => 1.,
                    "down" => -1.,
                    _ => return,
                };
                step_value(&keys, steps, b, window, cx);
                cx.stop_propagation();
            })
            // Tabbing away is a blur too. Tab is a key binding, so the
            // listener above never hears it; the input's action does.
            .capture_action(move |_: &IndentInline, window, cx| {
                clamp_on_blur(&tab, b, window, cx);
            })
            .capture_action(move |_: &OutdentInline, window, cx| {
                clamp_on_blur(&back_tab, b, window, cx);
            })
            .on_mouse_down_out(move |_, window, cx| {
                // A press elsewhere is a blur only for the focused field.
                if blur.read(cx).focus_handle(cx).is_focused(window) {
                    clamp_on_blur(&blur, b, window, cx);
                }
            })
            .child(stepper("dec", "minus", -1., true))
            .child(
                Input::new(state)
                    .appearance(false)
                    .disabled(disabled)
                    .flex_1()
                    .h(px(30.))
                    .px(px(11.))
                    // Chrome sets the digits a pixel higher; the editor has
                    // no background, so moving it shows nowhere else.
                    .mt(px(-1.))
                    .text_align(TextAlign::Center)
                    .font_features(tnum),
            )
            .child(stepper("inc", "plus", 1., false));

        let Some(text) = self.label else {
            return div().child(group);
        };
        // NumberField root: `flex flex-col items-start gap-2`.
        let scrub = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "scrub".into()),
            cx,
            |_, _| Scrub::default(),
        );
        let down = (scrub.clone(), state.clone());
        let paint = (scrub, state.clone());
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.))
            .child(
                div()
                    .id(ElementId::NamedChild(Arc::new(self.id), "label".into()))
                    .relative()
                    .flex()
                    .when(!disabled, |el| el.cursor(CursorStyle::ResizeLeftRight))
                    .child(label(text, cx))
                    .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                        if disabled {
                            return;
                        }
                        let value = read_number(&down.1, cx);
                        down.0
                            .update(cx, |s, _| s.from = Some((e.position.x, value)));
                    })
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |_, _, window, _| {
                                let (scrub, state) = paint.clone();
                                window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                                    let Some((x0, v0)) = scrub.read(cx).from else {
                                        return;
                                    };
                                    // The release was outside the window.
                                    if e.pressed_button.is_none() {
                                        end_scrub(&scrub, &state, v0, cx);
                                        return;
                                    }
                                    let steps = (crate::scale::css(e.position.x - x0) / SCRUB_PX)
                                        .trunc()
                                        as f64;
                                    let v = b.clamp(v0 + steps * b.step);
                                    set_number(&state, v, window, cx);
                                });
                                let (up, up_state) = paint.clone();
                                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                                    let from = up.read(cx).from;
                                    if let Some((_, v0)) = from {
                                        end_scrub(&up, &up_state, v0, cx);
                                    }
                                });
                            },
                        )
                        .absolute()
                        .size_full(),
                    ),
            )
            .child(group)
    }
}

// ------------------------------------------------------------ Slider

type SliderChange = Rc<dyn Fn(&[f32], &mut Window, &mut App)>;

struct SliderState {
    values: Vec<f32>,
    /// The values last passed in, to tell a new one from a stale one.
    seen: Vec<f32>,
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
    on_commit: Option<SliderChange>,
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
            on_commit: None,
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
    /// `onValueCommitted`: the pointer let go of a thumb (after a drag or a
    /// track click), or a key moved one.
    pub fn on_commit(mut self, f: impl Fn(&[f32], &mut Window, &mut App) + 'static) -> Self {
        self.on_commit = Some(Rc::new(f));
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

/// Takes values passed in since the last frame. Unchanged ones leave the
/// thumbs where the user put them (the app may not have stored those yet),
/// and nothing moves a thumb being dragged.
fn adopt(values: &mut Vec<f32>, seen: &mut Vec<f32>, passed: &[f32], dragging: bool) {
    if seen.as_slice() == passed {
        return;
    }
    *seen = passed.to_vec();
    if !dragging {
        *values = passed.to_vec();
    }
}

/// The value under `x`, for a track whose thumbs travel `THUMB` less than
/// its width.
fn value_at(bounds: Bounds<Pixels>, x: Pixels, (min, max): (f32, f32)) -> f32 {
    let travel = (crate::scale::css(bounds.size.width) - THUMB).max(1.);
    let t = ((crate::scale::css(x - bounds.origin.x) - THUMB / 2.) / travel).clamp(0., 1.);
    min + t * (max - min)
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial = self.values.clone();
        let state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "slider".into()),
            cx,
            move |_, _| SliderState {
                seen: initial.clone(),
                values: initial,
                bounds: Rc::new(Cell::new(Bounds::default())),
                dragging: None,
                hovered: None,
            },
        );
        let p = theme(cx).palette().clone();
        let (min, max) = (self.min, self.max);
        let span = (max - min).max(f32::EPSILON);
        state.update(cx, |s, _| {
            let dragging = s.dragging.is_some();
            adopt(&mut s.values, &mut s.seen, &self.values, dragging);
        });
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
                        let s = down_state.read(cx);
                        let v = value_at(s.bounds.get(), e.position.x, (min, max));
                        let values = s.values.clone();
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
                let on_commit = self.on_commit.clone();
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
                    if let Some(f) = &on_commit {
                        let values = key_state.read(cx).values.clone();
                        f(&values, window, cx);
                    }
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
        let on_commit = self.on_commit.clone();
        root = root.child(
            canvas(
                move |b, _, _| bounds.set(b),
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
                    let up_commit = on_commit.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, window, cx| {
                        if up_state.read(cx).dragging.is_some() {
                            let values = up_state.update(cx, |s, _| {
                                s.dragging = None;
                                s.values.clone()
                            });
                            window.refresh();
                            if let Some(f) = &up_commit {
                                f(&values, window, cx);
                            }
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

    #[test]
    fn slider_follows_new_values_but_not_stale_ones() {
        let (mut values, mut seen) = (vec![50.], vec![50.]);
        // Dragged to 70, not stored yet: stays.
        values[0] = 70.;
        adopt(&mut values, &mut seen, &[50.], false);
        assert_eq!(values, [70.]);
        // A reset from outside.
        adopt(&mut values, &mut seen, &[100.], false);
        assert_eq!(values, [100.]);
        // Nothing moves the thumb being dragged.
        adopt(&mut values, &mut seen, &[20.], true);
        assert_eq!(values, [100.]);
    }
}

#[cfg(test)]
mod number_tests {
    use super::*;

    #[test]
    fn number_field_clamps_and_formats() {
        let b = Bounds1 {
            min: Some(1.),
            max: Some(80.),
            step: 1.,
        };
        assert_eq!(b.clamp(0.), 1.);
        assert_eq!(b.clamp(99.), 80.);
        assert_eq!(format_number(16.), "16");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn leaving_a_number_field_clamps_only_numbers() {
        let b = Bounds1 {
            min: Some(30.),
            max: None,
            step: 1.,
        };
        assert_eq!(blur_value("", b), None);
        assert_eq!(blur_value("-", b), None);
        assert_eq!(blur_value(" 5 ", b), Some(30.));
        assert_eq!(blur_value("45", b), Some(45.));
        assert!(typed_number("") && typed_number("-1.5"));
        assert!(!typed_number("30GB"));
    }
}
