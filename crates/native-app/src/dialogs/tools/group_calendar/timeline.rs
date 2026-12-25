//! `GroupCalendarTimeline`: the selected day as a Gantt (`reui/gantt`,
//! day scale): one row per group on a 24 hour axis, the day's events as
//! bars in the group's palette colour, a navigation bar of Today, previous
//! and next day, and the day's title. Read only: no dragging, resizing or
//! creating; no row checkboxes, summary or baseline bars, no dependency
//! lines, no off-day shading, horizontal row lines only. Zoom (the corner
//! plus/minus control and Ctrl/Cmd + wheel, 0.5 to 3, anchored on the view
//! centre or the pointer) and the off-screen jump chips are ported from the
//! Gantt's view; bars that run past the day have square ends.

use std::collections::HashMap;

use chrono::{Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
use gpui::{
    canvas, div, point, prelude::*, AnyElement, Context, DispatchPhase, ElementId, Entity,
    FontWeight, Hsla, ScrollEvent, SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_pattern, parse_local_day_key};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, HoverCard, Side, Tooltip};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::{smooth_wheel, ScrollTarget};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::event_row::hover_card_content;
use super::model::{
    build_timeline_data, date_key, date_key_to_local_date, group_color, now_ms, s, TimelineEvent,
};
use super::GroupCalendarDialog;
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;

/// The tree panel (`TIMELINE_TREE_PANEL`).
const LABEL_W: f32 = 76.;
/// `unitWidths.day`: 2.5rem an hour.
const HOUR_W: f32 = 40.;
/// The day title row and the hour row (`h-8` each).
const HEADER_H: f32 = 64.;
/// `LANE_HEIGHT_REM`, `LANE_GAP_REM`, `ROW_PADDING_REM` and
/// `minRowHeight` (2.5rem), in px.
const LANE_H: f32 = 20.;
const LANE_GAP: f32 = 3.;
const ROW_PAD: f32 = 8.;
const MIN_ROW_H: f32 = 40.;
/// The narrowest a bar is drawn.
const MIN_BAR_W: f32 = 6.;
/// The nav bar: `px-3 py-2` around a `h-7` button.
const NAV_H: f32 = 45.;
/// `DEFAULT_ZOOM_RANGE` and the zoom buttons' step.
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 3.;
const ZOOM_STEP: f32 = 0.25;
/// The zoom control: two `size-5` buttons in a bordered box, `bottom-5`,
/// `end-3`; it glides 28px inward while an end chip is in its band.
const ZOOM_BTN: f32 = 20.;
const ZOOM_BOX_H: f32 = 2. * ZOOM_BTN + 3.;
const ZOOM_BOTTOM: f32 = 20.;
const ZOOM_END: f32 = 12.;
const ZOOM_SHIFT: f32 = 28.;
/// A jump chip: `size-5`, `0.5rem` from the start edge, `0.875rem` from the
/// end edge.
const CHIP: f32 = 20.;
const CHIP_START: f32 = 8.;
const CHIP_END: f32 = 14.;
/// A chip's scroll takes this long (`behavior: 'smooth'`).
const GLIDE_MS: f32 = 300.;

/// The day's first instant, in ms: local midnight, or where the clock jumps
/// to when a time change skips it.
fn day_start_ms(date: NaiveDate) -> i64 {
    first_instant(date, |time| {
        Local
            .from_local_datetime(&time)
            .earliest()
            .map(|d| d.timestamp_millis())
    })
}

/// The first quarter hour of `date` that `resolve` knows.
fn first_instant(date: NaiveDate, resolve: impl Fn(NaiveDateTime) -> Option<i64>) -> i64 {
    let midnight = date.and_time(NaiveTime::MIN);
    (0..96)
        .find_map(|quarter| resolve(midnight + TimeDelta::minutes(quarter * 15)))
        .unwrap_or_else(|| midnight.and_utc().timestamp_millis())
}

/// One placed bar.
#[derive(Clone, Debug, PartialEq)]
struct Bar {
    x: f32,
    w: f32,
    lane: usize,
    event: usize,
}

/// Places `events` (indices into the day's events) of one row on the axis
/// `width` px wide, between `start` and `end` ms, in the first lane free:
/// `(bars, lanes)`.
fn place_bars(
    events: &[(usize, &TimelineEvent)],
    start: i64,
    end: i64,
    width: f32,
) -> (Vec<Bar>, usize) {
    let span = (end - start).max(1) as f32;
    let at = |ms: i64| ((ms.clamp(start, end) - start) as f32 / span) * width;
    let mut order: Vec<&(usize, &TimelineEvent)> = events.iter().collect();
    order.sort_by_key(|(_, e)| (e.start_ms, e.end_ms));
    let mut lane_ends: Vec<f32> = Vec::new();
    let mut bars = Vec::new();
    for (ix, e) in order {
        let x = at(e.start_ms);
        let w = (at(e.end_ms) - x).max(MIN_BAR_W);
        let lane = lane_ends
            .iter()
            .position(|end| *end <= x)
            .unwrap_or_else(|| {
                lane_ends.push(0.);
                lane_ends.len() - 1
            });
        lane_ends[lane] = x + w;
        bars.push(Bar {
            x,
            w,
            lane,
            event: *ix,
        });
    }
    (bars, lane_ends.len().max(1))
}

/// A row's height for its lanes.
fn row_height(lanes: usize) -> f32 {
    (2. * ROW_PAD + lanes as f32 * LANE_H + (lanes.saturating_sub(1)) as f32 * LANE_GAP)
        .max(MIN_ROW_H)
}

/// The day's events with the group row each belongs to: the events that
/// overlap `[start, end)`.
fn day_events(events: &[TimelineEvent], start: i64, end: i64) -> Vec<usize> {
    events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.start_ms < end && e.end_ms.max(e.start_ms + 1) > start)
        .map(|(ix, _)| ix)
        .collect()
}

/// The axis' x of an instant on the day, on an axis `width` px wide.
fn axis_x(ms: i64, start: i64, end: i64, width: f32) -> f32 {
    ((ms - start) as f32 / (end - start).max(1) as f32) * width
}

/// The track's width: `unitWidths.day` (2.5rem an hour) times the zoom, but
/// never narrower than the pane (the flex track still fills it).
/// `viewport_w` is the scroll area's width including the tree panel.
fn track_width(zoom: f32, viewport_w: f32) -> f32 {
    (24. * HOUR_W * zoom).max(viewport_w - LABEL_W)
}

/// `clampZoom`.
fn clamp_zoom(zoom: f32) -> f32 {
    zoom.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// The zoom a Ctrl/Cmd + wheel notch leads to: continuous and exponential
/// (`zoom * exp(-deltaY * 0.002)`), `None` when already at a limit. `dy` is
/// the browser's `deltaY` (down is positive).
fn wheel_zoom(zoom: f32, dy: f32) -> Option<f32> {
    let next = clamp_zoom(zoom * (-dy * 0.002).exp());
    ((next - zoom).abs() >= 1e-4).then(|| (next * 1e4).round() / 1e4)
}

/// The scroll (px from the axis start) that keeps the instant under
/// `anchor` (px from the viewport's start) in place across a change of the
/// track from `old_track` to `new_track` px in a view `view_w` wide.
fn zoom_scroll(scroll: f32, anchor: f32, old_track: f32, new_track: f32, view_w: f32) -> f32 {
    let fraction = (scroll + anchor) / old_track.max(1.);
    (fraction * new_track - anchor).clamp(0., (new_track - view_w).max(0.))
}

/// A jump chip's side, when a row's bars `[from, to]` (px on the axis) lie
/// wholly outside the view `[view_start, view_start + view_w]`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ChipSide {
    Start,
    End,
}

fn chip_side(from: f32, to: f32, view_start: f32, view_w: f32) -> Option<ChipSide> {
    if to <= view_start + 2. {
        Some(ChipSide::Start)
    } else if from >= view_start + view_w - 2. {
        Some(ChipSide::End)
    } else {
        None
    }
}

/// The scroll a chip leads to: the bar 24px inside the view's edge.
fn chip_target(side: ChipSide, from: f32, to: f32, view_w: f32, max: f32) -> f32 {
    match side {
        ChipSide::Start => from - 24.,
        ChipSide::End => to - view_w + 24.,
    }
    .clamp(0., max.max(0.))
}

/// One off-screen chip.
struct Chip {
    side: ChipSide,
    /// Centre y in the body.
    top: f32,
    color: Hsla,
    label: SharedString,
    start_ms: i64,
    target: f32,
}

impl GroupCalendarDialog {
    /// A zoom step or wheel notch: sets the zoom and keeps `anchor` (px from
    /// the viewport's start; the view's centre when `None`) in place.
    fn apply_zoom(&mut self, next: f32, anchor: Option<f32>, cx: &mut Context<Self>) {
        let next = clamp_zoom(next);
        if (next - self.timeline_zoom).abs() < 1e-6 {
            return;
        }
        let handle = self.timeline_scroll.clone();
        let viewport_w = css(handle.bounds().size.width);
        let view_w = (viewport_w - LABEL_W).max(0.);
        let offset = handle.offset();
        let old_track = track_width(self.timeline_zoom, viewport_w);
        let new_track = track_width(next, viewport_w);
        let scroll = zoom_scroll(
            -css(offset.x),
            anchor.unwrap_or(view_w / 2.),
            old_track,
            new_track,
            view_w,
        );
        self.timeline_zoom = next;
        self.timeline_glide = None;
        handle.set_offset(point(px(-scroll), offset.y));
        cx.notify();
    }
}

/// The overlay that takes Ctrl/Cmd + wheel (and trackpad pinch, which the
/// platform reports the same way) as a zoom, anchored on the pointer. After
/// the smooth-scroll overlay, so its bubble handler runs first.
fn wheel_zoom_overlay(this: Entity<GroupCalendarDialog>) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let this = this;
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || !(ev.modifiers.control || ev.modifiers.platform)
                        || !hitbox.should_handle_scroll(window)
                    {
                        return;
                    }
                    // The browser's `deltaY`: a notch down is +100.
                    let dy = -css(ev.delta.pixel_delta(px(100. / 3.)).y);
                    let pointer = css(ev.position.x - bounds.origin.x) - LABEL_W;
                    cx.stop_propagation();
                    this.update(cx, |d, cx| {
                        if let Some(next) = wheel_zoom(d.timeline_zoom, dy) {
                            d.apply_zoom(next, Some(pointer.max(0.)), cx);
                        }
                    });
                    window.refresh();
                });
            },
        )
        .size_full(),
    )
}

/// `GroupCalendarTimeline`.
pub(super) fn timeline(
    d: &mut GroupCalendarDialog,
    this: &Entity<GroupCalendarDialog>,
    window: &mut Window,
    cx: &mut Context<GroupCalendarDialog>,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let prefs = date_prefs(d.session.read(cx));
    let hour12 = d.session.read(cx).pref_bool("dtHour12", false);
    let endpoint = d.session.read(cx).endpoint.clone();
    let following = d.following.clone();
    let data = build_timeline_data(&d.events, &d.group_names, &following);
    let date = date_key_to_local_date(&d.selected);
    let start = day_start_ms(date);
    let end = day_start_ms(date + Days::new(1));
    let now = now_ms();
    let is_today = (start..end).contains(&now);
    let handle = d.timeline_scroll.clone();
    let viewport_w = css(handle.bounds().size.width);
    let zoom = d.timeline_zoom;
    let width = track_width(zoom, viewport_w);
    let hour_w = width / 24.;

    // `initialCenter`: now on today, else the day's first event.
    // Not while the day's events are still being read.
    if !d.timeline_centered && !d.loading {
        d.timeline_centered = true;
        let target = if is_today {
            Some(axis_x(now, start, end, width))
        } else {
            day_events(&data.events, start, end)
                .iter()
                .map(|ix| data.events[*ix].start_ms)
                .min()
                .map(|first| axis_x(first, start, end, width))
        };
        let x = target.map_or(0., |x| (x - 150.).max(0.));
        handle.set_offset(point(px(-x), px(0.)));
    }
    // A jump chip's scroll in flight.
    if let Some((from, to, began)) = d.timeline_glide {
        let t = (began.elapsed().as_secs_f32() * 1000. / GLIDE_MS).min(1.);
        let eased = 1. - (1. - t).powi(3);
        handle.set_offset(point(px(-(from + (to - from) * eased)), handle.offset().y));
        if t >= 1. {
            d.timeline_glide = None;
        } else {
            window.request_animation_frame();
        }
    }
    let offset = handle.offset();

    // The title of the day, `PPPP`.
    let title_at = |key: &str| {
        let day = parse_local_day_key(key);
        format_pattern(day.at(0, 0, 0, 0), "PPPP", d.locale)
    };
    let title = title_at(&d.selected);
    let today_tip = title_at(&super::model::today_key());

    // The rows.
    let events_of_day = day_events(&data.events, start, end);
    struct Row {
        id: String,
        name: String,
        height: f32,
        bars: Vec<Bar>,
    }
    let mut rows: Vec<Row> = Vec::new();
    for (id, name) in &data.resources {
        let members: Vec<(usize, &TimelineEvent)> = events_of_day
            .iter()
            .map(|ix| (*ix, &data.events[*ix]))
            .filter(|(_, e)| &e.resource_id == id)
            .collect();
        let (bars, lanes) = place_bars(&members, start, end, width);
        rows.push(Row {
            id: id.clone(),
            name: name.clone(),
            height: row_height(lanes),
            bars,
        });
    }

    // The nav bar.
    let (today_this, prev_this, next_this) = (this.clone(), this.clone(), this.clone());
    let selected_date = date;
    let can_prev = selected_date > d.visible_month;
    let can_next = selected_date + Days::new(1) < d.visible_month + chrono::Months::new(1);
    let nav = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(p.get("border"))
        .child(hint_tooltip(
            "group-calendar-timeline-today-tip",
            Button::new(
                "group-calendar-timeline-today",
                t("dialog.group_calendar.today", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| {
                today_this.update(cx, |d, cx| {
                    d.select_date_key(&super::model::today_key(), cx)
                });
            }),
            today_tip,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .child(hint_tooltip(
                    "group-calendar-timeline-prev-tip",
                    Button::new("group-calendar-timeline-prev", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .icon("chevron-left")
                        .disabled(!can_prev)
                        .on_click(move |_, _, cx| {
                            prev_this.update(cx, |d, cx| {
                                let day = date_key_to_local_date(&d.selected) - Days::new(1);
                                d.select_date_key(&date_key(day), cx);
                            });
                        }),
                    t("dialog.group_calendar.timeline.previous_day", cx),
                ))
                .child(hint_tooltip(
                    "group-calendar-timeline-next-tip",
                    Button::new("group-calendar-timeline-next", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .icon("chevron-right")
                        .disabled(!can_next)
                        .on_click(move |_, _, cx| {
                            next_this.update(cx, |d, cx| {
                                let day = date_key_to_local_date(&d.selected) + Days::new(1);
                                d.select_date_key(&date_key(day), cx);
                            });
                        }),
                    t("dialog.group_calendar.timeline.next_day", cx),
                )),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone()),
        );

    // The scrolling body: the axis spacer and a row of bars per group.
    let total_h = HEADER_H + rows.iter().map(|r| r.height).sum::<f32>();
    let mut body_rows = Vec::new();
    for (ix, row) in rows.iter().enumerate() {
        let bars: Vec<AnyElement> = row
            .bars
            .iter()
            .map(|bar| {
                let e = &data.events[bar.event];
                bar_element(
                    d,
                    e,
                    bar,
                    (ix, start, end),
                    now,
                    &prefs,
                    &endpoint,
                    &following,
                )
            })
            .collect();
        body_rows.push(
            div()
                .flex()
                .h(px(row.height))
                .flex_none()
                .border_b_1()
                .border_color(p.get("border"))
                .child(div().w(px(LABEL_W)).flex_none())
                .child(
                    div()
                        .relative()
                        .w(px(width))
                        .h_full()
                        .flex_none()
                        .children(bars),
                )
                .into_any_element(),
        );
    }
    let now_line = is_today.then(|| {
        div()
            .absolute()
            .top(px(HEADER_H))
            .bottom_0()
            .left(px(LABEL_W + axis_x(now, start, end, width)))
            .w(px(1.))
            .bg(p.get("primary"))
    });
    let viewport = div()
        .id("group-calendar-timeline-viewport")
        .size_full()
        .overflow_scroll()
        .track_scroll(&handle)
        .child(
            div()
                .relative()
                .w(px(LABEL_W + width))
                .min_h_full()
                .h(px(total_h))
                .flex()
                .flex_col()
                .child(div().h(px(HEADER_H)).flex_none())
                .children(body_rows)
                .children(now_line),
        );

    // The sticky tree panel and header, offset by the scroll.
    let labels: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            let icon_url = image_url(s(d.group_profiles.get(&row.id), "iconUrl"), 64, &endpoint);
            let avatar = div()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded(radius_md())
                .bg(p.get("muted"))
                .child(
                    RemoteImage::new(icon_url)
                        .size_hint(24.)
                        .rounded(6.)
                        .fallback(icon("users-round", 14., p.get("muted-foreground"))),
                );
            div()
                .flex()
                .flex_none()
                .h(px(row.height))
                .w_full()
                .items_center()
                .justify_center()
                .border_b_1()
                .border_color(p.get("border"))
                .child(
                    Tooltip::new(
                        SharedString::from(format!("group-calendar-timeline-label-{ix}")),
                        avatar,
                        row.name.clone(),
                    )
                    .side(Side::Right),
                )
                .into_any_element()
        })
        .collect();
    let panel = div()
        // Bars scrolled under it take no hover or click; the wheel still scrolls.
        .block_mouse_except_scroll()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(LABEL_W))
        .overflow_hidden()
        .border_r_1()
        .border_color(p.get("border"))
        .bg(p.get("background"))
        .child(
            div()
                .relative()
                .top(offset.y)
                .w_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(HEADER_H))
                        .flex_none()
                        .border_b_1()
                        .border_color(p.get("border")),
                )
                .children(labels),
        );
    let hours: Vec<AnyElement> = (0..24)
        .map(|hour| {
            let dt = parse_local_day_key(&d.selected).at(hour, 0, 0, 0);
            let label = format_pattern(dt, if hour12 { "h a" } else { "HH:mm" }, d.locale);
            div()
                .w(px(hour_w))
                .flex_none()
                .h_full()
                .overflow_hidden()
                .border_l_1()
                .border_color(p.get("border"))
                .px(px(4.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .text_color(p.get("muted-foreground"))
                .child(label)
                .into_any_element()
        })
        .collect();
    let header = div()
        // Bars scrolled under it take no hover or click; the wheel still scrolls.
        .block_mouse_except_scroll()
        .absolute()
        .top_0()
        .left(px(LABEL_W))
        .right_0()
        .h(px(HEADER_H))
        .overflow_hidden()
        .border_b_1()
        .border_color(p.get("border"))
        .bg(p.get("background"))
        .child(
            div()
                .relative()
                .left(offset.x)
                .w(px(width))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .border_b_1()
                        .border_color(p.get("border"))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(div().flex().h(px(31.)).children(hours)),
        );
    let loading = (d.loading && d.events.is_empty()).then(|| {
        div()
            .absolute()
            .top(px(HEADER_H + 12.))
            .left(px(LABEL_W))
            .right_0()
            .flex()
            .justify_center()
            .text_size(px(text::SM))
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.group_calendar.loading_events", cx))
    });
    let bar_color = p.get("border");
    let scroll_bars = div().absolute().inset_0().child(
        Scrollbar::new(&handle)
            .axis(ScrollbarAxis::Both)
            .id(ElementId::Name("group-calendar-timeline-bar".into()))
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(move |s| {
                let thumb = move |t: gpui_component::scroll::ScrollbarThumbStyle| {
                    t.bg(bar_color).width(px(7.)).inset(px(1.)).radius(px(3.5))
                };
                s.track(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_hover(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .track_active(|t| t.bg(gpui::transparent_black()).width(px(10.)))
                    .thumb(thumb)
                    .thumb_hover(thumb)
                    .thumb_active(thumb)
            }),
    );
    let height = css(window.viewport_size().height) * 0.55;
    let body_h = height.max(NAV_H + HEADER_H) - NAV_H - 2.;

    // The off-screen chips (`GanttOffscreenChips`): a row whose bars all lie
    // outside the view gets a chip on that edge that scrolls them back.
    let view_w = (viewport_w - LABEL_W).max(0.);
    let view_start = -css(offset.x);
    let mut chips: Vec<Chip> = Vec::new();
    if viewport_w > 0. {
        let mut y = HEADER_H + css(offset.y);
        for row in &rows {
            let top = y + row.height / 2.;
            y += row.height;
            if row.bars.is_empty() || top < HEADER_H + 10. || top > body_h - 16. {
                continue;
            }
            let from = row.bars.iter().map(|b| b.x).fold(f32::MAX, f32::min);
            let to = row.bars.iter().map(|b| b.x + b.w).fold(0., f32::max);
            let Some(side) = chip_side(from, to, view_start, view_w) else {
                continue;
            };
            let label: SharedString = if row.bars.len() == 1 {
                data.events[row.bars[0].event].title.clone().into()
            } else {
                t_with(
                    "dialog.group_calendar.events_count_short",
                    &[("count", row.bars.len().to_string())],
                    cx,
                )
            };
            chips.push(Chip {
                side,
                top,
                color: group_color(&row.id),
                label,
                start_ms: row
                    .bars
                    .iter()
                    .map(|b| data.events[b.event].start_ms)
                    .min()
                    .unwrap_or_default(),
                target: chip_target(side, from, to, view_w, width - view_w),
            });
        }
    }
    // The zoom control glides inward while an end chip is in its band.
    let zoom_top = body_h - ZOOM_BOTTOM - ZOOM_BOX_H;
    let zoom_shifted = chips.iter().any(|c| {
        c.side == ChipSide::End && c.top >= zoom_top - 8. && c.top <= zoom_top + ZOOM_BOX_H + 8.
    });
    let chip_elements: Vec<AnyElement> = chips
        .into_iter()
        .enumerate()
        .map(|(ix, chip)| {
            let this = this.clone();
            let day = parse_local_day_key(&date_key(
                chrono::DateTime::from_timestamp_millis(chip.start_ms)
                    .map(|d| d.with_timezone(&Local).date_naive())
                    .unwrap_or(date),
            ));
            let tip = format!(
                "{}\n{}",
                chip.label,
                format_pattern(day.at(0, 0, 0, 0), "MMM d, yyyy", d.locale)
            );
            let (from, target) = (view_start, chip.target);
            let (muted, foreground, background, edge) = (
                p.get("muted-foreground"),
                p.get("foreground"),
                p.get("background"),
                p.get("border"),
            );
            let button = div()
                .id(SharedString::from(format!("group-calendar-chip-{ix}")))
                .size(px(CHIP))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(edge)
                .bg(background)
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.text_color(foreground))
                .on_click(move |_, _, cx| {
                    this.update(cx, |d, cx| {
                        d.timeline_glide = Some((from, target, std::time::Instant::now()));
                        cx.notify();
                    });
                })
                .child(icon(
                    if chip.side == ChipSide::Start {
                        "chevron-left"
                    } else {
                        "chevron-right"
                    },
                    12.,
                    muted,
                ))
                .child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .right(px(-2.))
                        .size(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(background)
                        .bg(chip.color),
                );
            let tooltip = Tooltip::new(
                SharedString::from(format!("group-calendar-chip-tip-{ix}")),
                button,
                tip,
            )
            .pre_line()
            .side(if chip.side == ChipSide::Start {
                Side::Right
            } else {
                Side::Left
            });
            let slot = div()
                .absolute()
                .top(px(chip.top - CHIP / 2.))
                .size(px(CHIP))
                .child(tooltip);
            if chip.side == ChipSide::Start {
                slot.left(px(LABEL_W + CHIP_START))
            } else {
                slot.right(px(CHIP_END))
            }
            .into_any_element()
        })
        .collect();

    // The zoom control (`data-slot=gantt-zoom`).
    let zoom_button = |id: &'static str,
                       name: &'static str,
                       label: SharedString,
                       enabled: bool,
                       step: f32,
                       top: bool| {
        let this = this.clone();
        let (fg, hover_bg, edge) = (p.get("muted-foreground"), p.get("muted"), p.get("border"));
        let button = div()
            .id(id)
            .size(px(ZOOM_BTN))
            .flex()
            .items_center()
            .justify_center()
            .when(!top, |el| el.border_t_1().border_color(edge))
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| {
                            let next = ((d.timeline_zoom + step) * 100.).round() / 100.;
                            d.apply_zoom(next, None, cx);
                        });
                    })
            })
            .when(!enabled, |el| el.opacity(0.5).cursor_not_allowed())
            .child(icon(name, 12., fg));
        Tooltip::new(SharedString::from(format!("{id}-tip")), button, label).side(Side::Left)
    };
    let zoom_control = div()
        .absolute()
        .bottom(px(ZOOM_BOTTOM))
        .right(px(ZOOM_END + if zoom_shifted { ZOOM_SHIFT } else { 0. }))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("background"))
        .shadow_sm()
        .child(zoom_button(
            "group-calendar-zoom-in",
            "plus",
            t("dialog.group_calendar.timeline.zoom_in", cx),
            zoom < ZOOM_MAX - 1e-3,
            ZOOM_STEP,
            true,
        ))
        .child(zoom_button(
            "group-calendar-zoom-out",
            "minus",
            t("dialog.group_calendar.timeline.zoom_out", cx),
            zoom > ZOOM_MIN + 1e-3,
            -ZOOM_STEP,
            false,
        ));
    let body = div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(viewport)
        .child(smooth_wheel(
            "group-calendar-timeline-smooth",
            ScrollTarget::Handle(handle),
            window,
            cx,
        ))
        .child(wheel_zoom_overlay(this.clone()))
        .child(panel)
        .child(header)
        .children(loading)
        .child(scroll_bars)
        .children(chip_elements)
        .child(zoom_control);
    div()
        .flex()
        .flex_col()
        .h(px(height.max(NAV_H + HEADER_H)))
        .min_w_0()
        .overflow_hidden()
        .rounded(radius_md())
        .border_1()
        .border_color(p.get("border"))
        .child(nav)
        .child(body)
        .into_any_element()
}

/// One event bar: `bg-(--gantt-event-color) text-white`, past events at
/// 45% opacity, the group's hover card on it.
#[allow(clippy::too_many_arguments)]
fn bar_element(
    d: &GroupCalendarDialog,
    event: &TimelineEvent,
    bar: &Bar,
    (row, day_start, day_end): (usize, i64, i64),
    now: i64,
    prefs: &vrcx_0_native_kit::dates::DatePrefs,
    endpoint: &str,
    following: &std::collections::HashSet<String>,
) -> AnyElement {
    let followed = following.contains(&event.id);
    let color: Hsla = group_color(&event.resource_id);
    let past = event.end_ms.max(event.start_ms) < now;
    let group_name = d
        .group_names
        .get(&event.resource_id)
        .filter(|n| !n.is_empty())
        .cloned()
        .unwrap_or_else(|| event.resource_id.clone());
    let profiles: &HashMap<String, Value> = &d.group_profiles;
    let profile = profiles.get(&event.resource_id).cloned();
    // An explicit height and no flexing of its own: the hover card's wrapper
    // takes no styles, so the bar's block slot below sizes it.
    let content = div()
        .flex()
        .h(px(LANE_H))
        .items_center()
        .gap(px(4.))
        .px(px(4.))
        // `rounded-s-none` / `rounded-e-none` where the event runs past the day.
        .rounded_tl(px(if event.start_ms < day_start { 0. } else { 4. }))
        .rounded_bl(px(if event.start_ms < day_start { 0. } else { 4. }))
        .rounded_tr(px(if event.end_ms > day_end { 0. } else { 4. }))
        .rounded_br(px(if event.end_ms > day_end { 0. } else { 4. }))
        .bg(color)
        .text_color(gpui::white())
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .when(past, |el| el.opacity(0.45))
        .when(followed, |el| el.child(icon("star", 12., gpui::white())))
        .child(div().min_w_0().truncate().child(event.title.clone()));
    let data = event.data.clone();
    let prefs = prefs.clone();
    let endpoint = endpoint.to_string();
    let card = HoverCard::new(
        SharedString::from(format!("group-calendar-timeline-bar-{row}-{}", event.id)),
        content,
    )
    .side(Side::Top)
    .align(Align::Start)
    .side_offset(8.)
    .delays(
        std::time::Duration::from_millis(300),
        std::time::Duration::from_millis(120),
    )
    .width(320.)
    .padding(0.)
    .content(move |_, cx| {
        hover_card_content(
            &data,
            profile.as_ref(),
            &group_name,
            followed,
            &prefs,
            &endpoint,
            cx,
        )
    });
    div()
        .absolute()
        .left(px(bar.x))
        .top(px(ROW_PAD + bar.lane as f32 * (LANE_H + LANE_GAP)))
        .w(px(bar.w))
        .h(px(LANE_H))
        .child(card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::tools::group_calendar::model::build_timeline_data;
    use serde_json::json;
    use std::collections::{HashMap, HashSet};

    fn events() -> Vec<TimelineEvent> {
        build_timeline_data(
            &[
                json!({"id": "a", "ownerId": "g", "startsAt": "2026-10-06T10:00:00Z", "endsAt": "2026-10-06T12:00:00Z"}),
                json!({"id": "b", "ownerId": "g", "startsAt": "2026-10-06T11:00:00Z", "endsAt": "2026-10-06T13:00:00Z"}),
                json!({"id": "c", "ownerId": "g", "startsAt": "2026-10-06T13:00:00Z", "endsAt": "2026-10-06T14:00:00Z"}),
            ],
            &HashMap::new(),
            &HashSet::new(),
        )
        .events
    }

    #[test]
    fn a_skipped_midnight_starts_the_day_an_hour_later() {
        let date = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap_or_default();
        let midnight = date.and_time(NaiveTime::MIN).and_utc().timestamp_millis();
        let utc = |time: NaiveDateTime| Some(time.and_utc().timestamp_millis());
        assert_eq!(first_instant(date, utc), midnight);
        let skipped = |time: NaiveDateTime| utc(time).filter(|ms| *ms >= midnight + 3_600_000);
        assert_eq!(first_instant(date, skipped), midnight + 3_600_000);
    }

    #[test]
    fn overlapping_events_take_separate_lanes() {
        let events = events();
        let members: Vec<(usize, &TimelineEvent)> = events.iter().enumerate().collect();
        let day = 24 * 3_600_000;
        let start = events[0].start_ms - events[0].start_ms.rem_euclid(day);
        let (bars, lanes) = place_bars(&members, start, start + day, 960.);
        assert_eq!(lanes, 2);
        let lane_of = |ix: usize| bars.iter().find(|b| b.event == ix).map(|b| b.lane);
        assert_eq!(lane_of(0), Some(0));
        assert_eq!(lane_of(1), Some(1));
        assert!(row_height(2) > row_height(1));
        assert_eq!(row_height(1), MIN_ROW_H);
    }

    #[test]
    fn a_bar_is_clamped_to_the_day() {
        let day = 24 * 3_600_000;
        let event = TimelineEvent {
            id: "x".into(),
            title: String::new(),
            start_ms: -day / 2,
            end_ms: day / 2,
            resource_id: "g".into(),
            color: 0,
            data: Value::Null,
        };
        let (bars, _) = place_bars(&[(0, &event)], 0, day, 960.);
        assert_eq!(bars[0].x, 0.);
        assert_eq!(bars[0].w, 480.);
        assert_eq!(day_events(&[event], 0, day), vec![0]);
    }

    #[test]
    fn the_axis_is_forty_pixels_an_hour() {
        let hour = 3_600_000;
        assert_eq!(axis_x(hour, 0, 24 * hour, 24. * HOUR_W), HOUR_W);
        assert_eq!(axis_x(12 * hour, 0, 24 * hour, 24. * HOUR_W), 12. * HOUR_W);
    }

    #[test]
    fn the_track_scales_with_zoom_and_fills_the_pane() {
        assert_eq!(track_width(1., 400.), 24. * HOUR_W);
        assert_eq!(track_width(2., 400.), 48. * HOUR_W);
        // Zoomed out narrower than the pane: the pane wins.
        assert_eq!(track_width(0.5, 1500.), 1500. - LABEL_W);
        assert_eq!(clamp_zoom(9.), ZOOM_MAX);
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
    }

    #[test]
    fn a_wheel_notch_zooms_exponentially_and_stops_at_the_limits() {
        // A notch down (browser deltaY +100) zooms out.
        let out = wheel_zoom(1., 100.).unwrap();
        assert!((out - (-0.2f32).exp()).abs() < 1e-3);
        let inn = wheel_zoom(1., -100.).unwrap();
        assert!(inn > 1.);
        assert_eq!(wheel_zoom(ZOOM_MAX, -100.), None);
        assert_eq!(wheel_zoom(ZOOM_MIN, 100.), None);
    }

    #[test]
    fn zooming_keeps_the_anchored_instant_in_place() {
        // The view centre (200 px in) of a 1000 px track scrolled 300 px:
        // instant at 500 px, 50% of the track.
        let scroll = zoom_scroll(300., 200., 1000., 2000., 600.);
        assert_eq!(scroll, 800.);
        // Clamped to the track.
        assert_eq!(zoom_scroll(0., 0., 1000., 500., 600.), 0.);
        assert_eq!(zoom_scroll(400., 600., 1000., 1000., 600.), 400.);
    }

    #[test]
    fn chips_show_for_rows_wholly_out_of_view() {
        assert_eq!(chip_side(0., 100., 300., 500.), Some(ChipSide::Start));
        assert_eq!(chip_side(900., 950., 300., 500.), Some(ChipSide::End));
        assert_eq!(chip_side(250., 400., 300., 500.), None);
        assert_eq!(chip_target(ChipSide::Start, 100., 150., 500., 900.), 76.);
        assert_eq!(chip_target(ChipSide::End, 900., 950., 500., 900.), 474.);
        assert_eq!(chip_target(ChipSide::Start, 10., 20., 500., 900.), 0.);
    }
}
