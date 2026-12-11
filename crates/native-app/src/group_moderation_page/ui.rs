//! Small drawing helpers of the moderation page.

use gpui::{div, prelude::*, AnyElement, App, FontWeight, IntoElement, SharedString};
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_sm, text, theme};

use super::rows::Tone;

/// `disabled` on a kit control that has none: dimmed, and nothing under it
/// takes the pointer.
pub fn disabled_wrap(child: impl IntoElement, disabled: bool) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .when(disabled, |el| el.opacity(0.5))
        .child(child)
        .when(disabled, |el| {
            el.child(div().absolute().size_full().top_0().left_0().occlude())
        })
}

/// `ModerationStatusBadge`.
pub fn status_badge(status: &str, label: &str, tone: Tone) -> AnyElement {
    if status.is_empty() || status == "—" {
        return div().child("—").into_any_element();
    }
    let tinted = |color: gpui::Hsla| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(20.))
            .rounded_full()
            .px(px(8.))
            .bg(color.opacity(0.1))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .child(SharedString::from(label.to_string()))
            .into_any_element()
    };
    match tone {
        Tone::Danger => Badge::new(label.to_string())
            .variant(BadgeVariant::Destructive)
            .into_any_element(),
        Tone::Neutral => Badge::new(label.to_string())
            .variant(BadgeVariant::Outline)
            .into_any_element(),
        Tone::Active => tinted(gpui::hsla(0.41, 0.84, 0.36, 1.)),
        Tone::Pending => tinted(gpui::hsla(0.11, 0.92, 0.44, 1.)),
    }
}

/// A group's icon in a bordered square (`GroupModerationGroupIcon`, and the
/// shield of the page header): `fallback` names the icon shown without a
/// picture.
pub fn group_icon(url: &str, size: f32, fallback: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let fallback_name = fallback.to_string();
    let fallback = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(&fallback_name, 16., muted))
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded(radius_sm())
        .border_1()
        .border_color(p.get("border"))
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(if url.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(url.to_string())
                .size_hint(size)
                .rounded(6.)
                .fallback(fallback())
                .into_any_element()
        })
        .into_any_element()
}
