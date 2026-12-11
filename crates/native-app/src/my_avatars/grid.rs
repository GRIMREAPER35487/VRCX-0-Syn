//! The grid view: `MyAvatarsGridView.tsx` and `MyAvatarGridCard.tsx`.
//! The rows are virtual: only the visible ones are built.

use std::time::Duration;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, relative, AnyElement, App,
    Context, FontWeight, Window,
};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{Align, ContextMenu, DropdownMenu, HoverCard, Side};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::model::{grid_metrics, Action, Avatar, GridMetrics, GRID_CARD_PADDING};
use super::parts::{action_entries, disabled_for, platform_dots, tag_badge, Dispatch};
use super::{current_avatar_id, MyAvatarsPage};

/// The card's hover group.
const GROUP: &str = "my-avatar-card";

fn person(size: f32, cx: &App) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon("person-standing", size, muted))
        .into_any_element()
}

/// `MyAvatarGridCard`.
#[allow(clippy::too_many_arguments)]
fn card(
    avatar: &Avatar,
    metrics: &GridMetrics,
    width: f32,
    height: f32,
    active: bool,
    busy: bool,
    dispatch: &Dispatch,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let cfg = metrics.density;
    let disabled = disabled_for(avatar, busy);
    let can_wear = !disabled && !active;
    let id = avatar.id.clone();
    let name = if avatar.name.is_empty() {
        t("view.my_avatars.label.untitled_avatar", cx).to_string()
    } else {
        avatar.name.clone()
    };

    let picture: AnyElement = if avatar.thumbnail_url.is_empty() {
        person(24., cx)
    } else {
        RemoteImage::new(avatar.thumbnail_url.clone())
            .size_hint(width.max(height))
            .fallback(person(24., cx))
            .into_any_element()
    };

    // The top-left stack: the "current" check, the tags, the wear hint.
    let mut stack = div()
        .absolute()
        .top(px(4.))
        .left(px(4.))
        .max_w(px((width - 32.).max(0.)))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.));
    if active {
        stack = stack.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded_full()
                .bg(p.get("primary"))
                .child(icon("check", 12., p.get("primary-foreground"))),
        );
    }
    let tags = &avatar.tags;
    if !tags.is_empty() {
        let visible: Vec<_> = tags.iter().take(2).collect();
        let hidden = tags.len().saturating_sub(visible.len());
        let mut row = div()
            .flex()
            .flex_nowrap()
            .min_w_0()
            .max_w_full()
            .gap(px(4.))
            .overflow_hidden();
        for entry in visible {
            row = row.child(tag_badge(
                entry,
                Some(cfg.tag_font_size),
                true,
                Some(64.),
                cx,
            ));
        }
        if hidden > 0 {
            row = row.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px(px(4.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("background").opacity(0.8))
                    .text_color(p.get("foreground").opacity(0.9))
                    .text_size(px(cfg.tag_font_size))
                    .line_height(px((cfg.tag_font_size * 1.25).round()))
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("+{hidden}")),
            );
        }
        let all = tags.clone();
        stack = stack.child(
            HoverCard::new(format!("my-av-tags-hover-{id}"), row)
                .side(Side::Bottom)
                .align(Align::Start)
                .delays(Duration::from_millis(200), Duration::from_millis(100))
                .width(256.)
                .content(move |_, cx| {
                    div().flex().flex_wrap().gap(px(6.)).children(
                        all.iter()
                            .map(|entry| tag_badge(entry, None, true, Some(232.), cx)),
                    )
                }),
        );
    } else if can_wear {
        stack = stack.child(
            div()
                .max_w_full()
                .px(px(6.))
                .rounded(px(2.))
                .bg(p.get("background").opacity(0.85))
                .text_color(p.get("foreground"))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .opacity(0.)
                .group_hover(GROUP, |s| s.opacity(1.))
                .child(t("view.my_avatars.label.click_to_wear", cx)),
        );
    }

    let overlay = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .min_w_0()
        .pt(px(cfg.overlay_name_only_padding_top))
        .pb(px(cfg.overlay_padding_y))
        .px(px(cfg.overlay_padding_x))
        .bg(linear_gradient(
            0.,
            linear_color_stop(gpui::hsla(0., 0., 0., 0.85), 0.),
            linear_color_stop(gpui::hsla(0., 0., 0., 0.), 1.),
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gpui::white())
                .text_size(px(cfg.name_font_size))
                .line_height(relative(cfg.name_line_height))
                .child(name),
        );

    let dots = platform_dots(avatar, cx);
    let (tile_dispatch, tile_avatar) = (dispatch.clone(), avatar.clone());
    let tile = TileShell::new(format!("my-av-card-{id}"), active, cx)
        .size_full()
        .flex()
        .flex_col()
        .when(disabled, |t| t.opacity(0.6))
        .inert(!can_wear)
        .on_activate(move |window, cx| tile_dispatch(Action::Wear, tile_avatar.clone(), window, cx))
        .child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(p.get("muted"))
                .child(picture)
                .child(stack)
                .children(dots.map(|d| div().absolute().top(px(4.)).right(px(4.)).child(d)))
                .child(overlay),
        );

    let entries = action_entries(avatar, active, disabled, dispatch, cx);
    let more = DropdownMenu::new(
        format!("my-av-card-menu-{id}"),
        Button::new(format!("my-av-card-more-{id}"), "")
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconXs)
            .icon("ellipsis")
            .loading(busy)
            .disabled(busy),
    )
    .align(Align::End)
    // `w-max min-w-52`: as wide as the longest row, at least 208.
    .fit()
    .min_width(MENU_WIDTH)
    .entries(entries);

    let menu_avatar = avatar.clone();
    let menu_dispatch = dispatch.clone();
    ContextMenu::deferred(
        format!("my-av-card-ctx-{id}"),
        div()
            .relative()
            .size_full()
            .min_w_0()
            .group(GROUP)
            .child(tile)
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .opacity(0.)
                    .group_hover(GROUP, |s| s.opacity(1.))
                    .child(more),
            ),
        move |_, cx| action_entries(&menu_avatar, active, disabled, &menu_dispatch, cx),
    )
    .fill()
    .min_width(MENU_WIDTH)
    .into_any_element()
}

/// The avatar menus' `min-w-52` (they are `w-max`).
pub(super) const MENU_WIDTH: f32 = 208.;

impl MyAvatarsPage {
    /// `MyAvatarsGridView`.
    pub(super) fn grid_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.grid_width - width).abs() > 0.5 {
                        page.grid_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();

        // `pr-2`: the scrollbar's gutter.
        let available = (self.grid_width - 8.).max(0.);
        let metrics = grid_metrics(self.density, available);
        let columns = metrics.column_count;
        let padding = GRID_CARD_PADDING;
        let column_width = (available - metrics.grid_gap * (columns as f32 - 1.)) / columns as f32;
        let (card_w, card_h) = (
            (column_width - padding * 2.).max(0.),
            (metrics.cell_height - padding * 2.).max(0.),
        );
        let rows = self.grid_rows.len().div_ceil(columns);
        let list = gpui::uniform_list(
            "my-avatars-grid",
            if self.grid_width > 0. { rows } else { 0 },
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let current = current_avatar_id(&this.session, cx);
                range
                    .map(|row| {
                        let cells: Vec<AnyElement> = this
                            .grid_rows
                            .iter()
                            .skip(row * columns)
                            .take(columns)
                            .map(|avatar| {
                                let active = !avatar.id.is_empty() && avatar.id == current;
                                let busy = this.busy.borrow().is_busy(&avatar.id);
                                div()
                                    .flex_none()
                                    .w(px(column_width))
                                    .h(px(metrics.cell_height))
                                    .p(px(padding))
                                    .child(card(
                                        avatar,
                                        &metrics,
                                        card_w,
                                        card_h,
                                        active,
                                        busy,
                                        &this.dispatch,
                                        cx,
                                    ))
                                    .into_any_element()
                            })
                            .collect();
                        div()
                            .w_full()
                            .h(px(metrics.cell_height + metrics.grid_gap))
                            .pb(px(metrics.grid_gap))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(metrics.grid_gap))
                                    .size_full()
                                    .children(cells),
                            )
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.grid_scroll)
        .flex_1()
        .min_h_0();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .pr(px(8.))
            .child(measure)
            .child(list)
            .child(vrcx_0_native_kit::smooth_scroll::smooth_wheel(
                "my-avatars-grid-smooth",
                vrcx_0_native_kit::smooth_scroll::ScrollTarget::uniform(&self.grid_scroll),
                window,
                cx,
            ))
            .into_any_element()
    }
}
