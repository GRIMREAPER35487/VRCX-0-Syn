//! Text fields on gpui-component's editor (typing, selection, IME,
//! clipboard). Its medium size already matches `input.tsx` / `textarea.tsx`
//! (`h-8`, `px-2.5`, `py-2`, `text-sm`, `rounded-lg border-input`), so only
//! VRCX-0's backgrounds are set here. Create the state once per field and keep
//! it in the view.

use gpui::{div, prelude::*, px, App, Entity, FocusHandle, Focusable, Hsla, Window};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};

use crate::components::Ring;
use crate::theme::{radius_lg, theme};

/// State for a one-line field.
pub fn input_state(
    placeholder: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    let value = value.to_string();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

/// State for a multi-line field.
pub fn textarea_state(
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(placeholder)
            .auto_grow(2, 8)
    })
}

/// `bg-transparent`, dark `bg-input/30`; disabled `bg-input/50` (dark `/80`).
/// A disabled field is also `opacity-50` as a whole: the editor dims its
/// text, so the background and border are halved here.
fn field_bg(disabled: bool, cx: &App) -> Hsla {
    let t = theme(cx);
    let p = t.palette();
    let mut bg = match (disabled, t.is_dark()) {
        (true, true) => p.get("input/80"),
        (true, false) => p.get("input/50"),
        (false, true) => p.get("input/30"),
        (false, false) => gpui::transparent_black(),
    };
    if disabled {
        bg.a *= 0.5;
    }
    bg
}

fn field_border(disabled: bool, focused: bool, cx: &App) -> Hsla {
    let p = theme(cx).palette();
    if focused {
        p.get("ring")
    } else {
        p.alpha("input", if disabled { 50. } else { 100. })
    }
}

/// The ring a text field shows while it has focus. A text field matches
/// `:focus-visible` on any focus, mouse included, so this is not
/// keyboard-only like the buttons' ring.
fn ring_frame(
    focus: &FocusHandle,
    width: Option<f32>,
    window: &Window,
    cx: &App,
) -> (gpui::Div, bool) {
    let focused = focus.is_focused(window);
    let frame = div()
        .relative()
        .when(focused, |el| {
            el.child(Ring::standard(theme(cx).palette()).outline(radius_lg()))
        })
        .map(|el| match width {
            Some(w) => el.w(px(w)),
            None => el.w_full(),
        });
    (frame, focused)
}

/// `input.tsx`.
pub fn text_input(
    state: &Entity<InputState>,
    width: Option<f32>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    // A disabled field is out of the Tab order, as on the web.
    let focus = state.read(cx).focus_handle(cx).tab_stop(!disabled);
    let (frame, focused) = ring_frame(&focus, width, window, cx);
    frame.child(
        Input::new(state)
            .disabled(disabled)
            .focus_bordered(false)
            .w_full()
            .bg(field_bg(disabled, cx))
            .border_color(field_border(disabled, focused, cx)),
    )
}

/// `textarea.tsx`: `min-h-16`.
pub fn text_area(state: &Entity<TextareaState>, window: &Window, cx: &App) -> impl IntoElement {
    let (frame, focused) = ring_frame(&state.read(cx).focus_handle(cx), None, window, cx);
    frame.child(
        Textarea::new(state)
            .w_full()
            .min_h(px(64.))
            .bg(field_bg(false, cx))
            .border_color(field_border(false, focused, cx)),
    )
}
