//! Shared dialog chrome: widths, header and footer bands used by many
//! dialogs.

use gpui::{div, prelude::*, AnyElement, App, FontWeight, Pixels, SharedString, Size};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

// ---------------------------------------------------------------- Widths

/// A dialog's width: `max` (its `sm:max-w-*`) inside the viewport's
/// `calc(100% - 2rem)`.
pub fn width(max: f32, viewport: Size<Pixels>) -> f32 {
    max.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-sm`.
pub fn width_sm(viewport: Size<Pixels>) -> f32 {
    width(384., viewport)
}

/// `sm:max-w-md`.
pub fn width_md(viewport: Size<Pixels>) -> f32 {
    width(448., viewport)
}

/// `sm:max-w-lg`.
pub fn width_lg(viewport: Size<Pixels>) -> f32 {
    width(512., viewport)
}

/// `sm:max-w-xl`.
pub fn width_xl(viewport: Size<Pixels>) -> f32 {
    width(576., viewport)
}

/// `sm:max-w-2xl`.
pub fn width_2xl(viewport: Size<Pixels>) -> f32 {
    width(672., viewport)
}

/// `sm:max-w-3xl`.
pub fn width_3xl(viewport: Size<Pixels>) -> f32 {
    width(768., viewport)
}

/// `sm:max-w-5xl`.
pub fn width_5xl(viewport: Size<Pixels>) -> f32 {
    width(1024., viewport)
}

// ---------------------------------------------------------------- Header

/// `DialogHeader`: title and description.
pub fn header(title: SharedString, description: SharedString, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(text::BASE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(field_description(description, cx))
        .into_any_element()
}

// ---------------------------------------------------------------- Footer

/// `DialogFooter`'s muted band on the dialog host: flex row, centred, 8px
/// gap, running to the dialog's edges. Callers add the justification, wrap
/// and children.
pub fn band(cx: &App) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
}

/// `DialogFooter`: the muted band under the body, buttons at the end.
pub fn footer(buttons: Vec<AnyElement>, cx: &App) -> AnyElement {
    band(cx)
        .flex_wrap()
        .justify_end()
        .children(buttons)
        .into_any_element()
}
