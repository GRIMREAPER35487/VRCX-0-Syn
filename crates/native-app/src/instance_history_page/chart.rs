//! `instanceActivityChart.ts` (`buildChartOption`) and
//! `useInstanceActivityChartLifecycle.ts`: the day's instances as a bar per
//! visit on a time axis. ECharts has no counterpart here, so the chart is
//! drawn as divs with the web's grid (`top 24, left 170, right 84, bottom
//! 24`), category labels, dashed-less split lines, the `Time` bars coloured
//! by data index and the tooltip.

use std::rc::Rc;

use gpui::{div, prelude::*, relative, AnyElement, App, Hsla, MouseButton, SharedString};
use vrcx_0_native_kit::dates::{format_clock, DatePrefs};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{tooltip_text, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::data::{day_bounds, ChartRow, DAY_MS, HOUR_MS, MINUTE_MS};
use crate::dialogs::instance_history::rows::duration_text;

const GRID_TOP: f32 = 24.;
const GRID_LEFT: f32 = 170.;
const GRID_RIGHT: f32 = 84.;
const GRID_BOTTOM: f32 = 24.;
const THREE_HOURS_MS: f64 = 3. * HOUR_MS;
const AXIS_PADDING_MS: f64 = 30. * MINUTE_MS;
/// The selected bar's border (`#facc15`).
const SELECTED_BORDER: u32 = 0xfacc15;

/// ECharts' default palette (`colorBy: 'data'`), light and dark themes.
const LIGHT_PALETTE: [u32; 9] = [
    0x5470c6, 0x91cc75, 0xfac858, 0xee6666, 0x73c0de, 0x3ba272, 0xfc8452, 0x9a60b4, 0xea7ccc,
];
const DARK_PALETTE: [u32; 9] = [
    0x4992ff, 0x7cffb2, 0xfddd60, 0xff6e76, 0x58d9f9, 0x05c091, 0xff8a45, 0x8d48e3, 0xdd79ff,
];

/// `pickAxisInterval`.
fn pick_axis_interval(span: f64) -> f64 {
    [
        30. * MINUTE_MS,
        HOUR_MS,
        2. * HOUR_MS,
        THREE_HOURS_MS,
        6. * HOUR_MS,
    ]
    .into_iter()
    .find(|candidate| span / candidate <= 8.)
    .unwrap_or(THREE_HOURS_MS)
}

/// `getActivityAxisWindow`: where the axis starts, how long it is and its
/// tick spacing.
struct Axis {
    origin: f64,
    span: f64,
    interval: f64,
}

fn axis_window(rows: &[ChartRow], day_start: f64) -> Axis {
    let full_day = Axis {
        origin: day_start,
        span: DAY_MS,
        interval: THREE_HOURS_MS,
    };
    if rows.is_empty() {
        return full_day;
    }
    let mut first = f64::INFINITY;
    let mut last = f64::NEG_INFINITY;
    for row in rows {
        first = first.min(row.visible_start_ms);
        last = last.max(row.visible_start_ms + row.visible_duration_ms);
    }
    if !first.is_finite() || !last.is_finite() || last <= first {
        return full_day;
    }
    let day_end = day_start + DAY_MS;
    let mut origin = ((first - AXIS_PADDING_MS) / HOUR_MS).floor() * HOUR_MS;
    let mut end = ((last + AXIS_PADDING_MS) / HOUR_MS).ceil() * HOUR_MS;
    origin = origin.max(day_start);
    end = end.min(day_end);
    if end - origin < HOUR_MS {
        end = (origin + HOUR_MS).min(day_end);
        origin = (end - HOUR_MS).max(day_start);
    }
    let span = end - origin;
    Axis {
        origin,
        span,
        interval: pick_axis_interval(span),
    }
}

/// `truncateLabel`.
fn truncate_label(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let head: String = value.chars().take(max.saturating_sub(1)).collect();
    format!("{head}\u{2026}")
}

/// `worldNameLabel`.
fn world_label(row: &ChartRow, cx: &App) -> String {
    if row.world_name.is_empty() {
        t("dashboard.widget.unknown_world", cx).to_string()
    } else {
        row.world_name.clone()
    }
}

/// The chart's height: `max(220, rows * (barWidth + 10) + 200)`.
pub fn chart_height(rows: usize, bar_width: f32) -> f32 {
    (rows as f32 * (bar_width + 10.) + 200.).max(220.)
}

/// Opens the visit a bar stands for.
pub type ActivateFn = Rc<dyn Fn(&ChartRow, &mut gpui::Window, &mut App)>;

/// What the chart needs to draw and to call back.
pub struct ChartSpec<'a> {
    pub rows: &'a [ChartRow],
    pub day: &'a str,
    pub bar_width: f32,
    pub selected_key: &'a str,
    pub prefs: &'a DatePrefs,
    pub dark: bool,
    pub on_activate: ActivateFn,
}

/// `buildChartOption` as elements.
pub fn activity_chart(spec: ChartSpec, cx: &mut App) -> AnyElement {
    let rows = spec.rows;
    let p = theme(cx).palette().clone();
    let border = p.get("border");
    let muted = p.get("muted-foreground");
    let height = chart_height(rows.len(), spec.bar_width);
    let (day_start, _) = day_bounds(spec.day).unwrap_or((0., 0.));
    let axis = axis_window(rows, day_start);
    let plot_h = height - GRID_TOP - GRID_BOTTOM;
    let band = plot_h / rows.len().max(1) as f32;
    let palette = if spec.dark {
        &DARK_PALETTE
    } else {
        &LIGHT_PALETTE
    };

    // The value axis: split lines and clock labels every `interval`.
    let mut grid: Vec<AnyElement> = Vec::new();
    let mut tick = 0.;
    while tick <= axis.span + 0.5 {
        let fraction = (tick / axis.span) as f32;
        grid.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(fraction))
                .w(px(1.))
                .bg(p.get("border"))
                .opacity(0.6)
                .into_any_element(),
        );
        let label = format_clock(axis.origin + tick, spec.prefs, false);
        grid.push(
            div()
                .absolute()
                .top(px(plot_h + 6.))
                .left(relative(fraction))
                .w(px(0.))
                .flex()
                .justify_center()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(div().whitespace_nowrap().child(label))
                .into_any_element(),
        );
        tick += axis.interval;
    }

    let mut bars: Vec<AnyElement> = Vec::new();
    let mut labels: Vec<AnyElement> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let name = world_label(row, cx);
        let color: Hsla = gpui::rgb(palette[index % palette.len()]).into();
        let selected = !spec.selected_key.is_empty() && row.activity_key == spec.selected_key;
        let left = (((row.visible_start_ms - axis.origin).max(0.)) / axis.span) as f32;
        let width = (row.visible_duration_ms / axis.span) as f32;
        let top = band * index as f32 + (band - spec.bar_width) / 2.;

        let activate = spec.on_activate.clone();
        let target = row.clone();
        let bar = div()
            .id(SharedString::from(format!("ih-bar-{index}")))
            .size_full()
            .rounded(px(3.))
            .bg(color)
            .cursor_pointer()
            .when(selected, |el| {
                el.border_2().border_color(gpui::rgb(SELECTED_BORDER))
            })
            .on_click(move |_, window, cx| activate(&target, window, cx));
        let tip_row = row.clone();
        let tip_name = name.clone();
        let prefs = spec.prefs.clone();
        let tip = Tooltip::new(
            SharedString::from(format!("ih-bar-tip-{index}")),
            bar,
            name.clone(),
        )
        .content(move |_, cx| {
            let mut bits: Vec<String> = Vec::new();
            if !tip_row.instance_name.is_empty() {
                bits.push(format!("#{}", tip_row.instance_name));
            }
            if !tip_row.access_type_name.is_empty() {
                bits.push(tip_row.access_type_name.clone());
            }
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w(px(176.))
                .child(tooltip_text(tip_name.clone()).font_weight(gpui::FontWeight::SEMIBOLD))
                .when(!bits.is_empty(), |el| {
                    el.child(tooltip_text(bits.join(" ")))
                })
                .child(tooltip_text(format!(
                    "{} - {}",
                    format_clock(tip_row.join_ms, &prefs, true),
                    format_clock(tip_row.leave_ms, &prefs, true)
                )))
                .child(tooltip_text(format!(
                    "{}: {}",
                    t("view.charts.instance_activity.online_time", cx),
                    duration_text(tip_row.visible_duration_ms, true)
                )))
        });
        bars.push(
            div()
                .absolute()
                .left(relative(left))
                .w(relative(width))
                .min_w(px(1.))
                .top(px(top))
                .h(px(spec.bar_width))
                .child(tip)
                .into_any_element(),
        );

        // The category label; a click on it opens the row too (`yAxis`
        // `triggerEvent`).
        let activate = spec.on_activate.clone();
        let target = row.clone();
        labels.push(
            div()
                .id(SharedString::from(format!("ih-label-{index}")))
                .absolute()
                .left_0()
                .w(px(GRID_LEFT - 8.))
                .top(px(GRID_TOP + band * index as f32))
                .h(px(band))
                .flex()
                .items_center()
                .justify_end()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_size(px(text::XS))
                .text_color(muted)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| activate(&target, window, cx))
                .child(truncate_label(&name, 26))
                .into_any_element(),
        );
    }

    div()
        .relative()
        .w_full()
        .h(px(height))
        .children(labels)
        .child(
            div()
                .absolute()
                .left(px(GRID_LEFT))
                .right(px(GRID_RIGHT))
                .top(px(GRID_TOP))
                .bottom(px(GRID_BOTTOM))
                .border_l_1()
                .border_b_1()
                .border_color(border)
                .children(grid)
                .children(bars),
        )
        .into_any_element()
}
