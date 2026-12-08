//! Shared pieces of the Integrations tab's dialogs (`DialogHeader`,
//! `DialogFooter`, `FieldGroup` fields, config reads).

use gpui::{div, prelude::*, AnyElement, App, FontWeight, SharedString};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use crate::backend::Backend;

/// `sm:max-w-lg`.
pub fn width_lg(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-2xl`.
pub fn width_2xl(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    672f32.min(f32::from(viewport.width) - 32.)
}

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

/// `DialogFooter` on the dialog host's muted band.
pub fn footer(buttons: Vec<AnyElement>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .children(buttons)
        .into_any_element()
}

/// A dialog `Field`: a label, an optional description and the control
/// beneath.
pub fn field(
    label_text: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(label(label_text, cx))
        .children(description.map(|d| field_description(d, cx)))
        .child(control)
        .into_any_element()
}

/// The config value `key` (a `configRepository` key without `VRCX_`) as text.
pub async fn read_config(backend: &Backend, key: &'static str, fallback: &'static str) -> String {
    backend
        .call(move |h| h.config_string(key, fallback))
        .await
        .unwrap_or_else(|| fallback.to_string())
}
