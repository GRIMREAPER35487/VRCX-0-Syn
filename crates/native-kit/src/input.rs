//! Text fields on gpui-component's editor (typing, selection, IME,
//! clipboard). Its medium size already matches `input.tsx` / `textarea.tsx`
//! (`h-8`, `px-2.5`, `py-2`, `text-sm`, `rounded-lg border-input`), so only
//! VRCX-0's backgrounds are set here. Create the state once per field and keep
//! it in the view.

use gpui::{prelude::*, px, App, Entity, Hsla, Window};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};

use crate::theme::theme;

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

fn field_border(disabled: bool, cx: &App) -> Hsla {
    theme(cx)
        .palette()
        .alpha("input", if disabled { 50. } else { 100. })
}

/// `input.tsx`.
pub fn text_input(
    state: &Entity<InputState>,
    width: Option<f32>,
    disabled: bool,
    cx: &App,
) -> impl IntoElement {
    let input = Input::new(state)
        .disabled(disabled)
        .bg(field_bg(disabled, cx))
        .border_color(field_border(disabled, cx));
    match width {
        Some(w) => input.w(px(w)),
        None => input.w_full(),
    }
}

/// `textarea.tsx`: `min-h-16`.
pub fn text_area(state: &Entity<TextareaState>, cx: &App) -> impl IntoElement {
    Textarea::new(state)
        .w_full()
        .min_h(px(64.))
        .bg(field_bg(false, cx))
}
