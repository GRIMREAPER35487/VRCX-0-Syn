//! `GroupCalendarTimeline`: the selected day as a Gantt (`reui/gantt`,
//! day scale): one row per group on a 24 hour axis, the day's events as
//! bars in the group's palette colour, a navigation bar of Today, previous
//! and next day, and the day's title. Read only: no dragging, resizing or
//! creating; no row checkboxes, summary or baseline bars, no dependency
//! lines, no off-day shading, horizontal row lines only.

use std::collections::HashMap;

use chrono::{Days, Local, NaiveDate, NaiveTime, TimeZone};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Context, ElementId, Entity, FontWeight, Hsla,
    SharedString, Window,
};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_pattern, parse_local_day_key};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, HoverCard, Side, Tooltip};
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

/// A local midnight, in ms.
fn day_start_ms(date: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or_default()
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
        let lane = match lane_ends.iter().position(|end| *end <= x) {
            Some(lane) => lane,
            None => {
                lane_ends.push(0.);
                lane_ends.len() - 1
            }
        };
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

/// The axis' x of an instant on the day.
fn axis_x(ms: i64, start: i64, end: i64) -> f32 {
    ((ms - start) as f32 / (end - start).max(1) as f32) * 24. * HOUR_W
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
    let width = 24. * HOUR_W;

    // `initialCenter`: now on today, else the day's first event.
    if !d.timeline_centered {
        d.timeline_centered = true;
        let target = if is_today {
            Some(axis_x(now, start, end))
        } else {
            day_events(&data.events, start, end)
                .iter()
                .map(|ix| data.events[*ix].start_ms)
                .min()
                .map(|first| axis_x(first, start, end))
        };
        let x = target.map_or(0., |x| (x - 150.).max(0.));
        handle.set_offset(point(px(-x), px(0.)));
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
                    d, e, bar, ix, now, &prefs, &endpoint, &following, window, cx,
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
            .left(px(LABEL_W + axis_x(now, start, end)))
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
                .w(px(HOUR_W))
                .flex_none()
                .h_full()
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
    let height = f32::from(window.viewport_size().height) * 0.55;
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
        .child(panel)
        .child(header)
        .children(loading)
        .child(scroll_bars);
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
    row: usize,
    now: i64,
    prefs: &vrcx_0_native_kit::dates::DatePrefs,
    endpoint: &str,
    following: &std::collections::HashSet<String>,
    _window: &Window,
    _cx: &mut App,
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
    let content = div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(4.))
        .px(px(4.))
        .rounded(px(4.))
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
        .flex()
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
        assert_eq!(axis_x(hour, 0, 24 * hour), HOUR_W);
        assert_eq!(axis_x(12 * hour, 0, 24 * hour), 12. * HOUR_W);
    }
}
