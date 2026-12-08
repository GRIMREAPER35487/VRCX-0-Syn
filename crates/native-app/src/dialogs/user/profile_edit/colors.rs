//! `<Input type="color">` of the media and background pickers
//! (`UserProfileMediaPicker`, `GradientColorField`): a captioned swatch
//! picker (the kit `ColorPicker`) and a hex field; either sets the colour.

use gpui::{div, prelude::*, App, Entity, FontWeight, SharedString};
use gpui_component::input::InputState;
use vrcx_0_native_kit::color_picker::ColorPicker;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::normalize_color;

/// The colour a hex field holds, `#rrggbb`, or none while it is not one.
pub(super) fn field_color(input: &Entity<InputState>, cx: &App) -> Option<String> {
    let color = normalize_color(input.read(cx).value().as_ref());
    (!color.is_empty()).then_some(color)
}

/// `flex shrink-0 items-center gap-1.5 text-xs font-medium`: the caption in
/// `text-muted-foreground`, the swatch and the hex field.
pub(super) fn color_field(
    caption: impl Into<SharedString>,
    input: &Entity<InputState>,
    disabled: bool,
    cx: &App,
) -> gpui::Div {
    let p = theme(cx).palette().clone();
    // The picker follows the hex field; a field that is not a colour shows
    // the default.
    let swatch = field_color(input, cx).unwrap_or_else(|| "#2cc968".to_string());
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .child(
            div()
                .text_color(p.get("muted-foreground"))
                .child(caption.into()),
        )
        .child(
            ColorPicker::new(
                ("profile-color-picker", input.entity_id().as_u64() as usize),
                swatch,
            )
            .size(44., 32.)
            .disabled(disabled)
            .on_change({
                let input = input.clone();
                move |hex, window, cx| input.update(cx, |s, cx| s.set_value(hex, window, cx))
            }),
        )
        .child(TextInput::new(input).width(96.).disabled(disabled))
}
