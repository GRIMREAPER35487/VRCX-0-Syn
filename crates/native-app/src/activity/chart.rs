//! `ActivitySeriesChart.tsx`: the time per day (or week) as bars. The
//! WebView draws it with ECharts; here the bars, the dashed split lines
//! and the axis labels are drawn directly, a tooltip on each bar and a
//! click that opens the Journey for that bucket.

use std::rc::Rc;

use gpui::{canvas, div, prelude::*, relative, AnyElement, App, Entity, SharedString, Window};
use vrcx_0_contracts::activity_page::{ActivityPageSeries, ActivitySeriesPoint};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::{css, px};

use super::style::Act;

/// `CHART_HEIGHT`.
pub(super) const CHART_HEIGHT: f32 = 210.;
const GRID_TOP: f32 = 10.;
const GRID_LEFT: f32 = 38.;
const GRID_RIGHT: f32 = 6.;
const GRID_BOTTOM: f32 = 24.;
const BAR_MAX_WIDTH: f32 = 18.;
const SPLIT_NUMBER: f32 = 3.;
/// The room one x label takes (`hideOverlap`).
const LABEL_WIDTH: f32 = 46.;

pub(super) type SelectPoint = Rc<dyn Fn(&ActivitySeriesPoint, &mut Window, &mut App)>;
pub(super) type FormatDate = Rc<dyn Fn(&str) -> String>;

/// ECharts' nice number (`nice(x, round)`).
fn nice(x: f64) -> f64 {
    let exponent = x.log10().floor();
    let fraction = x / 10f64.powf(exponent);
    let nice_fraction = if fraction < 1.5 {
        1.
    } else if fraction < 2.5 {
        2.
    } else if fraction < 4. {
        3.
    } else if fraction < 7. {
        5.
    } else {
        10.
    };
    nice_fraction * 10f64.powf(exponent)
}

/// The value axis: the interval and the top of it, in minutes, for
/// `split_number` intervals.
pub(super) fn value_axis(max_minutes: f64) -> (f64, f64) {
    let max = max_minutes.max(1.);
    let interval = nice(max / f64::from(SPLIT_NUMBER));
    let top = (max / interval).ceil() * interval;
    (interval, top)
}

/// `formatSeriesPointRange`.
pub(super) fn point_range(point: &ActivitySeriesPoint, format: &dyn Fn(&str) -> String) -> String {
    let start = format(&point.start_date);
    if point.end_date == point.start_date {
        start
    } else {
        format!("{start}\u{2013}{}", format(&point.end_date))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn series_chart(
    id: &'static str,
    series: &ActivityPageSeries,
    hours_label: &str,
    format_date: FormatDate,
    on_select: SelectPoint,
    act: &Act,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if series.points.is_empty() {
        return div().into_any_element();
    }
    let width: Entity<f32> = window.use_keyed_state(id, cx, |_, _| 0f32);
    let measured = *width.read(cx);
    let plot_width = (measured - GRID_LEFT - GRID_RIGHT).max(0.);
    let plot_height = CHART_HEIGHT - GRID_TOP - GRID_BOTTOM;
    let count = series.points.len();
    let slot_width = if count > 0 {
        plot_width / count as f32
    } else {
        0.
    };
    let step = if slot_width > 0. {
        (LABEL_WIDTH / slot_width).ceil().max(1.) as usize
    } else {
        1
    };

    let max_minutes = series.points.iter().map(|p| p.minutes).max().unwrap_or(0) as f64;
    let (interval, top) = value_axis(max_minutes);
    let ticks = (top / interval).round() as usize;

    let measure = canvas(
        move |bounds, _, cx| {
            let w = css(bounds.size.width);
            if (w - *width.read(cx)).abs() > 0.5 {
                width.update(cx, |v, cx| {
                    *v = w;
                    cx.notify();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();

    // Split lines and their labels, from the top of the axis down.
    let mut grid: Vec<AnyElement> = Vec::new();
    for tick in 0..=ticks {
        let fraction = 1. - tick as f32 / ticks.max(1) as f32;
        let value = interval * tick as f64;
        let y = GRID_TOP + plot_height * fraction;
        let line = div()
            .absolute()
            .left(px(GRID_LEFT))
            .right(px(GRID_RIGHT))
            .top(px(y))
            .h(px(0.))
            .border_t_1()
            .border_color(act.edge);
        grid.push(if tick == 0 {
            line.into_any_element()
        } else {
            line.border_dashed().into_any_element()
        });
        grid.push(
            div()
                .absolute()
                .left_0()
                .w(px(GRID_LEFT - 8.))
                .top(px(y - 7.))
                .h(px(14.))
                .flex()
                .justify_end()
                .text_size(px(10.))
                .line_height(px(14.))
                .text_color(act.axis)
                .child(format!("{}{hours_label}", (value / 60.).round() as i64))
                .into_any_element(),
        );
    }

    let mut slots = div()
        .absolute()
        .left(px(GRID_LEFT))
        .right(px(GRID_RIGHT))
        .top(px(GRID_TOP))
        .h(px(plot_height))
        .flex();
    let mut labels = div()
        .absolute()
        .left(px(GRID_LEFT))
        .right(px(GRID_RIGHT))
        .top(px(CHART_HEIGHT - GRID_BOTTOM + 6.))
        .h(px(GRID_BOTTOM - 6.))
        .flex();
    for (index, point) in series.points.iter().enumerate() {
        let fraction = if top > 0. {
            (point.minutes as f64 / top).clamp(0., 1.) as f32
        } else {
            0.
        };
        let clickable = point.minutes > 0;
        let tip = format!(
            "{}\n{:.1}{hours_label}",
            point_range(point, format_date.as_ref()),
            point.minutes as f64 / 60.
        );
        let target = point.clone();
        let select = on_select.clone();
        let track = act.track;
        let mark = act.mark;
        let slot = div()
            .id(SharedString::from(format!("{id}-slot-{index}")))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_end()
            .justify_center()
            .hover(move |s| s.bg(track))
            .when(clickable, |el| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    select(&target, window, cx);
                })
            })
            .child(
                div()
                    .w(relative(0.8))
                    .max_w(px(BAR_MAX_WIDTH))
                    .h(relative(fraction))
                    .rounded_tl(px(3.))
                    .rounded_tr(px(3.))
                    .bg(mark),
            );
        slots = slots.child(hint_tooltip(
            SharedString::from(format!("{id}-tip-{index}")),
            slot,
            tip,
        ));
        labels = labels.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .text_size(px(10.))
                .line_height(px(14.))
                .text_color(act.axis)
                .when(index % step == 0, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(format_date(&point.start_date)),
                    )
                }),
        );
    }

    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex_none()
        .h(px(CHART_HEIGHT))
        .child(measure)
        .children(grid)
        .child(
            div()
                .absolute()
                .left(px(GRID_LEFT))
                .right(px(GRID_RIGHT))
                .top(px(CHART_HEIGHT - GRID_BOTTOM))
                .h(px(0.))
                .border_t_1()
                .border_color(act.edge),
        )
        .child(slots)
        .child(labels)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(start: &str, end: &str, minutes: i64) -> ActivitySeriesPoint {
        ActivitySeriesPoint {
            start_date: start.into(),
            end_date: end.into(),
            minutes,
        }
    }

    #[test]
    fn axis_intervals_are_nice() {
        assert_eq!(value_axis(90.), (30., 90.));
        assert_eq!(value_axis(100.), (30., 120.));
        assert_eq!(value_axis(600.), (200., 600.));
        let (interval, top) = value_axis(0.);
        assert!(interval > 0. && top >= 1.);
        let (interval, top) = value_axis(1234.);
        assert!(top >= 1234. && top - interval < 1234.);
    }

    #[test]
    fn a_point_reads_as_a_day_or_a_span() {
        let short = |d: &str| d[5..].to_string();
        assert_eq!(
            point_range(&point("2024-03-05", "2024-03-05", 1), &short),
            "03-05"
        );
        assert_eq!(
            point_range(&point("2024-03-05", "2024-03-11", 1), &short),
            "03-05\u{2013}03-11"
        );
    }
}
