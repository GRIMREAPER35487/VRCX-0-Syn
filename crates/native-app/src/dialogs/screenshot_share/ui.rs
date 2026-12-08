//! Pieces the share and print dialogs have in common: the dialog widths,
//! `DialogTitle`, `DialogFooter`, a checkbox with its label, a scroll area
//! that scrolls smoothly, and the dashed empty note.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ElementId, FontWeight, Pixels, ScrollHandle, SharedString,
    Size, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use vrcx_0_native_kit::components::Checkbox;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

/// `sm:max-w-lg`, less the viewport's 1rem margins.
pub fn width_lg(viewport: Size<Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-5xl`.
pub fn width_5xl(viewport: Size<Pixels>) -> f32 {
    1024f32.min(f32::from(viewport.width) - 32.)
}

/// A dialog's content width: its width less the 1rem padding each side.
pub fn content_width(window: &Window, max: f32) -> f32 {
    max.min(css(window.viewport_size().width) - 32.) - 32.
}

/// `DialogTitle`: `text-base leading-none font-medium`.
pub fn dialog_title(title: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(text::BASE))
        .line_height(px(text::BASE))
        .font_weight(FontWeight::MEDIUM)
        .child(title.into())
}

/// `DialogFooter`: the muted band under the body, buttons at the end.
pub fn footer_band(children: Vec<AnyElement>, cx: &App) -> AnyElement {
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
        .children(children)
        .into_any_element()
}

/// A footer that takes no room (a dialog whose footer is not showing).
pub fn no_footer() -> AnyElement {
    div().absolute().size_0().into_any_element()
}

/// `<label className="flex items-center gap-2 text-sm"><Checkbox/>text</label>`:
/// the text toggles the box too.
#[allow(clippy::type_complexity)]
pub fn check_row(
    id: impl Into<ElementId>,
    checked: bool,
    disabled: bool,
    label: impl Into<SharedString>,
    on_change: Rc<dyn Fn(bool, &mut Window, &mut App)>,
) -> AnyElement {
    let id: ElementId = id.into();
    let toggle = on_change.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .text_size(px(text::SM))
        .child(
            Checkbox::new(id.clone(), checked)
                .disabled(disabled)
                .on_change(move |value, window, cx| on_change(value, window, cx)),
        )
        .child(
            div()
                .id(ElementId::from((id, "label")))
                .min_w_0()
                .truncate()
                .when(!disabled, |el| el.cursor_pointer())
                .child(label.into())
                .on_click(move |_, window, cx| {
                    if !disabled {
                        toggle(!checked, window, cx);
                    }
                }),
        )
        .into_any_element()
}

/// A vertically scrolling area at most `max_height` tall that glides on
/// wheel input, with a thin scrollbar.
pub fn scroll_area(
    id: &'static str,
    handle: &ScrollHandle,
    max_height: f32,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let thumb = theme(cx).palette().get("border");
    div()
        .id(id)
        .relative()
        .w_full()
        .max_h(px(max_height))
        .flex()
        .flex_col()
        .child(
            div()
                .id(ElementId::from((ElementId::from(id), "viewport")))
                .w_full()
                .max_h(px(max_height))
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(content),
        )
        .child(smooth_wheel(
            ElementId::from((ElementId::from(id), "smooth")),
            ScrollTarget::Handle(handle.clone()),
            window,
            cx,
        ))
        .child(
            div().absolute().inset_0().child(
                Scrollbar::new(handle)
                    .axis(ScrollbarAxis::Vertical)
                    .id(ElementId::from((ElementId::from(id), "bar")))
                    .mode(ScrollbarMode::Always)
                    .viewport_from_layout()
                    .styles(move |s| {
                        let t = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                            t.bg(thumb).width(px(7.)).inset(px(1.)).radius(px(3.5))
                        };
                        s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                            .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                            .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                            .thumb(t)
                            .thumb_hover(t)
                            .thumb_active(t)
                    }),
            ),
        )
        .into_any_element()
}

/// The dashed note (`rounded-md border border-dashed px-3 py-8 text-center
/// text-sm text-muted-foreground`).
pub fn dashed_note(content: impl IntoElement, cx: &App) -> gpui::Div {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(32.))
        .rounded(radius_md())
        .border_1()
        .border_dashed()
        .border_color(p.get("border"))
        .text_size(px(text::SM))
        .text_color(p.get("muted-foreground"))
        .text_center()
        .child(content)
}
