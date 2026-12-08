//! `FriendsLocationsViewParts`: the instance section header, the
//! collapsible group header and the page's empty states.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, ElementId, Entity, FontWeight, SharedString,
    Window,
};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::empty_state;
use vrcx_0_native_kit::panels::count_badge;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::derive::{HeaderInfo, HEADER_HEIGHT};
use super::model::is_same_instance_location;
use crate::entity::location::Location;
use crate::session::Session;

/// A callback with no argument.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// `CurrentInstanceBadge`.
pub fn current_instance_badge(cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(16.))
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(p.alpha("border", 70.))
        .bg(p.alpha("muted", 70.))
        .text_color(p.get("muted-foreground"))
        .text_size(px(10.))
        .line_height(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(t("side_panel.you_are_here", cx))
}

/// `FriendsLocationsEmptyState`.
pub fn empty(title: String, description: String, cx: &App) -> AnyElement {
    empty_state(title, Some(&description), EmptyVariant::Page, cx).into_any_element()
}

/// `FriendsLocationsSectionHeader`: a layers icon, the instance (or the
/// title), a "you are here" badge and the count, and World and Group
/// buttons on the right.
#[allow(clippy::too_many_arguments)]
pub fn section_header(
    id: &str,
    info: &HeaderInfo,
    current_location: &str,
    top_gap: f32,
    session: &Entity<Session>,
    on_world: Callback,
    on_group: Callback,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let is_instance = !info.raw_location.is_empty() && !info.key.starts_with("instance:offline");
    let title: AnyElement = if is_instance {
        Location::new(
            SharedString::from(format!("{id}-location")),
            info.raw_location.clone(),
            session,
        )
        .hint(info.title.clone())
        .link(true)
        .disable_tooltip()
        .world_name_style(p.get("foreground"), FontWeight::SEMIBOLD)
        .into_any_element()
    } else {
        div().child(info.title.clone()).into_any_element()
    };
    let here = is_instance && is_same_instance_location(&info.raw_location, current_location);
    let show_world = !info.world_id.is_empty() && info.display_instance_info;
    let show_group = !info.group_id.is_empty();
    let buttons = (show_world || show_group).then(|| {
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(show_world.then(|| {
                Button::new(
                    SharedString::from(format!("{id}-world")),
                    t("view.friend_list.label.world", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Xs)
                .icon("globe")
                .on_click({
                    let f = on_world.clone();
                    move |_: &ClickEvent, window, cx| f(window, cx)
                })
            }))
            .children(show_group.then(|| {
                Button::new(
                    SharedString::from(format!("{id}-group")),
                    t("view.friend_list.label.group", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Xs)
                .icon("users")
                .on_click({
                    let f = on_group.clone();
                    move |_: &ClickEvent, window, cx| f(window, cx)
                })
            }))
    });
    div()
        .w_full()
        .h(px(HEADER_HEIGHT + top_gap))
        .pt(px(top_gap))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .size_full()
                .overflow_hidden()
                .px(px(8.))
                .py(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .gap(px(8.))
                        .overflow_hidden()
                        .children(
                            is_instance.then(|| icon("layers", 16., p.get("muted-foreground"))),
                        )
                        .child(
                            div()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(text::SM))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.get("foreground"))
                                .child(title),
                        )
                        .children(here.then(|| current_instance_badge(cx)))
                        .child(count_badge(info.count, &p)),
                )
                .children(buttons),
        )
        .into_any_element()
}

/// `FriendsLocationsCollapsibleGroupHeader`: a ghost row with the title,
/// the count and a chevron (turned while collapsed); clicking toggles.
pub fn group_header(
    id: impl Into<ElementId>,
    info: &HeaderInfo,
    top_gap: f32,
    on_toggle: Callback,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let hover = p.get("state-hover-surface");
    div()
        .w_full()
        .h(px(HEADER_HEIGHT + top_gap))
        .pt(px(top_gap))
        .child(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .size_full()
                .px(px(8.))
                .py(px(8.))
                .rounded(radius_md())
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_: &ClickEvent, window, cx| on_toggle(window, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(text::SM))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.get("foreground"))
                        .child(info.title.clone()),
                )
                .child(count_badge(info.count, &p))
                .child(icon(
                    if info.collapsed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    },
                    16.,
                    p.get("foreground"),
                )),
        )
        .into_any_element()
}
