//! `AssistantCharts.tsx`: the charts a tool result carries, as bar charts. The
//! WebView draws them with ECharts; here the bars, the dashed split lines
//! and the axis labels are drawn directly, a tooltip on each bar. Rankings
//! (best times, companions, worlds) run horizontally with the largest on top.

use gpui::{
    div, prelude::*, relative, AnyElement, App, Div, ElementId, FontWeight, Hsla, SharedString,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{calendar_locale_for_language, format_pattern, local, parse_date};
use vrcx_0_native_kit::i18n::{current_locale, t, t_with};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::store::{Chart, UiToolCall};

/// `VISIBLE_CHART_LIMIT`.
pub const VISIBLE_CHART_LIMIT: usize = 2;
const COLUMN_CHART_HEIGHT: f32 = 180.;
const RANKING_ROW_HEIGHT: f32 = 24.;
/// The value axis's label row and the category labels of a ranking.
const AXIS_LABEL_HEIGHT: f32 = 14.;
const RANKING_LABEL_WIDTH: f32 = 120.;
const COLUMN_LABEL_GUTTER: f32 = 34.;
const SPLIT_NUMBER: f32 = 3.;

fn is_minutes(kind: &str) -> bool {
    matches!(
        kind,
        "myPlaytime" | "topCompanions" | "topWorlds" | "sharedWorlds"
    )
}

fn is_ranking(kind: &str) -> bool {
    matches!(
        kind,
        "bestTimes" | "topCompanions" | "topWorlds" | "sharedWorlds"
    )
}

/// `TITLE_KEYS`.
fn title_key(kind: &str) -> &'static str {
    match kind {
        "myPlaytime" => "assistant.chart.my_playtime",
        "bestTimes" => "assistant.chart.best_times",
        "friendPattern" => "assistant.chart.friend_pattern",
        "topCompanions" => "assistant.chart.top_companions",
        "topWorlds" => "assistant.chart.top_worlds",
        _ => "assistant.chart.shared_worlds",
    }
}

/// `chartHeight`.
pub fn chart_height(chart: &Chart) -> f32 {
    if is_ranking(&chart.kind) {
        (chart.points.len() as f32 * RANKING_ROW_HEIGHT + 16.).max(96.)
    } else {
        COLUMN_CHART_HEIGHT
    }
}

/// `pointLabel`: the hour as `HH:00`, the weekday (`0` is Monday) in the
/// app's language, or the key itself.
fn point_label(chart: &Chart, key: &str, cx: &App) -> String {
    match chart.axis.as_str() {
        "hourOfDay" => format!("{key:0>2}:00"),
        "dayOfWeek" => {
            let day = 1 + key.parse::<u32>().unwrap_or(0);
            parse_date(&format!("2024-01-{day:02}T12:00:00"))
                .map(|ts| {
                    format_pattern(
                        local(ts),
                        "EEE",
                        calendar_locale_for_language(current_locale(cx)),
                    )
                })
                .unwrap_or_else(|| key.to_string())
        }
        _ => key.to_string(),
    }
}

/// The values the chart shows: minutes as hours with a decimal
/// (`Math.round(value / 6) / 10`), else as they are.
pub fn display_values(chart: &Chart) -> Vec<f64> {
    chart
        .points
        .iter()
        .map(|point| {
            if is_minutes(&chart.kind) {
                (point.value as f64 / 6.).round() / 10.
            } else {
                point.value as f64
            }
        })
        .collect()
}

/// `charts` of `AssistantCharts`: the charts of each tool's latest call that
/// had any, in the order those calls came.
pub fn collect_charts(tool_calls: &[UiToolCall]) -> Vec<&Chart> {
    let mut latest: Vec<(&str, &[Chart])> = Vec::new();
    for call in tool_calls {
        if !call.charts.is_empty() {
            latest.retain(|(name, _)| *name != call.name);
            latest.push((&call.name, &call.charts));
        }
    }
    latest.into_iter().flat_map(|(_, c)| c.iter()).collect()
}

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

/// The value axis: the interval and the top of it for `splitNumber: 3`.
pub fn value_axis(max: f64) -> (f64, f64) {
    let max = if max > 0. { max } else { 1. };
    let interval = nice(max / f64::from(SPLIT_NUMBER));
    let top = (max / interval).ceil() * interval;
    (interval, top)
}

fn number_text(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format!("{}", value.round() as i64)
    } else {
        let text = format!("{value:.1}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// The palette of `.activity-skin` the charts use.
struct Skin {
    edge: Hsla,
    axis: Hsla,
    mark: Hsla,
    track: Hsla,
}

fn skin(cx: &App) -> Skin {
    let t = theme(cx);
    let p = t.palette();
    if t.is_dark() {
        Skin {
            edge: gpui::hsla(0., 0., 1., 0.09),
            axis: gpui::hsla(0., 0., 0.53, 1.),
            mark: p.alpha("primary", 86.),
            track: gpui::hsla(0., 0., 1., 0.07),
        }
    } else {
        Skin {
            edge: gpui::hsla(0., 0., 0.09, 0.1),
            axis: gpui::hsla(0., 0., 0.45, 1.),
            mark: p.alpha("primary", 86.),
            track: gpui::hsla(0., 0., 0.09, 0.06),
        }
    }
}

fn small_text(el: Div, color: Hsla) -> Div {
    el.text_size(px(10.))
        .line_height(px(AXIS_LABEL_HEIGHT))
        .text_color(color)
}

/// Vertical bars (`myPlaytime`, `friendPattern`).
fn column_chart(
    id: &str,
    labels: &[String],
    values: &[f64],
    unit: &str,
    skin: &Skin,
    height: f32,
) -> AnyElement {
    let max = values.iter().copied().fold(0., f64::max);
    let (interval, top) = value_axis(max);
    let ticks = (top / interval).round() as usize;
    let label_row = AXIS_LABEL_HEIGHT + 6.;
    let plot_top = 10.;
    let plot_height = height - plot_top - label_row - 4.;
    // `hideOverlap`: show every n-th label so they do not touch.
    let step = (labels.len() / 8).max(1);

    let mut grid = div().absolute().inset_0();
    for tick in 0..=ticks {
        let y = plot_top + plot_height * (1. - tick as f32 / ticks.max(1) as f32);
        let line = div()
            .absolute()
            .left(px(COLUMN_LABEL_GUTTER))
            .right(px(6.))
            .top(px(y))
            .h(px(0.))
            .border_t_1()
            .border_color(skin.edge);
        grid = grid
            .child(if tick == 0 {
                line
            } else {
                line.border_dashed()
            })
            .child(
                small_text(
                    div()
                        .absolute()
                        .left_0()
                        .w(px(COLUMN_LABEL_GUTTER - 6.))
                        .top(px(y - 7.))
                        .flex()
                        .justify_end(),
                    skin.axis,
                )
                .child(format!("{}{unit}", number_text(interval * tick as f64))),
            );
    }

    let mut slots = div()
        .absolute()
        .left(px(COLUMN_LABEL_GUTTER))
        .right(px(6.))
        .top(px(plot_top))
        .h(px(plot_height))
        .flex();
    let mut axis = div()
        .absolute()
        .left(px(COLUMN_LABEL_GUTTER))
        .right(px(6.))
        .top(px(plot_top + plot_height + 6.))
        .h(px(AXIS_LABEL_HEIGHT))
        .flex();
    for (index, (label, value)) in labels.iter().zip(values).enumerate() {
        let fraction = if top > 0. {
            (*value / top).clamp(0., 1.) as f32
        } else {
            0.
        };
        let track = skin.track;
        let mark = skin.mark;
        let slot = div()
            .id(ElementId::NamedInteger(
                SharedString::from(format!("{id}-bar")),
                index as u64,
            ))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_end()
            .justify_center()
            .hover(move |s| s.bg(track))
            .child(
                div()
                    .w(relative(0.8))
                    .max_w(px(18.))
                    .h(relative(fraction))
                    .rounded_tl(px(3.))
                    .rounded_tr(px(3.))
                    .bg(mark),
            );
        let tip = format!("{label}\n{}{unit}", number_text(*value));
        slots = slots.child(div().flex_1().min_w_0().h_full().child(hint_tooltip(
            ElementId::NamedInteger(SharedString::from(format!("{id}-tip")), index as u64),
            slot,
            tip,
        )));
        axis = axis.child(
            small_text(div().flex_1().min_w_0().flex().justify_center(), skin.axis).child(
                if index % step == 0 {
                    label.clone()
                } else {
                    String::new()
                },
            ),
        );
    }
    div()
        .relative()
        .size_full()
        .child(grid)
        .child(slots)
        .child(axis)
        .into_any_element()
}

/// Horizontal bars (rankings), the first point on top.
fn ranking_chart(
    id: &str,
    labels: &[String],
    values: &[f64],
    unit: &str,
    skin: &Skin,
    height: f32,
) -> AnyElement {
    let max = values.iter().copied().fold(0., f64::max);
    let (interval, top) = value_axis(max);
    let ticks = (top / interval).round() as usize;
    let plot_top = 4.;
    let plot_bottom = height - 4. - AXIS_LABEL_HEIGHT - 4.;
    let plot_height = plot_bottom - plot_top;
    let plot_left = RANKING_LABEL_WIDTH + 8.;
    let plot_right = 12.;

    let mut grid = div().absolute().inset_0();
    for tick in 0..=ticks {
        let fraction = tick as f32 / ticks.max(1) as f32;
        let line = div()
            .absolute()
            .top(px(plot_top))
            .h(px(plot_height))
            .border_l_1()
            .border_color(skin.edge);
        let line = if tick == 0 {
            line
        } else {
            line.border_dashed()
        };
        grid = grid
            .child(
                div()
                    .absolute()
                    .top(px(plot_top))
                    .h(px(plot_height))
                    .left(px(plot_left))
                    .right(px(plot_right))
                    .child(line.left(relative(fraction)).when(tick == ticks, |el| {
                        // The last split sits on the right edge.
                        el.ml(px(-1.))
                    })),
            )
            .child(
                small_text(
                    div()
                        .absolute()
                        .top(px(plot_bottom + 4.))
                        .left(px(plot_left))
                        .right(px(plot_right))
                        .h(px(AXIS_LABEL_HEIGHT)),
                    skin.axis,
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(fraction))
                        .ml(px(if tick == 0 { 0. } else { -10. }))
                        .child(format!("{}{unit}", number_text(interval * tick as f64))),
                ),
            );
    }

    let row = plot_height / labels.len().max(1) as f32;
    let mut rows = div()
        .absolute()
        .top(px(plot_top))
        .left(px(4.))
        .right(px(plot_right))
        .h(px(plot_height))
        .flex()
        .flex_col();
    for (index, (label, value)) in labels.iter().zip(values).enumerate() {
        let fraction = if top > 0. {
            (*value / top).clamp(0., 1.) as f32
        } else {
            0.
        };
        let track = skin.track;
        let mark = skin.mark;
        let line = div()
            .id(ElementId::NamedInteger(
                SharedString::from(format!("{id}-row")),
                index as u64,
            ))
            .flex()
            .items_center()
            .h(px(row))
            .hover(move |s| s.bg(track))
            .child(
                small_text(
                    div()
                        .flex_none()
                        .w(px(RANKING_LABEL_WIDTH))
                        .pr(px(8.))
                        .truncate()
                        .flex()
                        .justify_end(),
                    skin.axis,
                )
                .child(label.clone()),
            )
            .child(
                div().flex_1().min_w_0().h(px(14f32.min(row * 0.8))).child(
                    div()
                        .h_full()
                        .w(relative(fraction))
                        .rounded_tr(px(3.))
                        .rounded_br(px(3.))
                        .bg(mark),
                ),
            );
        let tip = format!("{label}\n{}{unit}", number_text(*value));
        rows = rows.child(hint_tooltip(
            ElementId::NamedInteger(SharedString::from(format!("{id}-tip")), index as u64),
            line,
            tip,
        ));
    }
    div()
        .relative()
        .size_full()
        .child(grid)
        .child(rows)
        .into_any_element()
}

/// `AssistantChartCard`.
pub fn chart_card(id: &str, chart: &Chart, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let skin = skin(cx);
    let height = chart_height(chart);
    let labels: Vec<String> = chart
        .points
        .iter()
        .map(|point| point_label(chart, &point.key, cx))
        .collect();
    let values = display_values(chart);
    let unit = if is_minutes(&chart.kind) {
        t("view.activity.unit.hours", cx).to_string()
    } else {
        String::new()
    };
    let title = t_with(
        title_key(&chart.kind),
        &[("name", chart.subject.clone().unwrap_or_default())],
        cx,
    );
    let body = if is_ranking(&chart.kind) {
        ranking_chart(id, &labels, &values, &unit, &skin, height)
    } else {
        column_chart(id, &labels, &values, &unit, &skin, height)
    };
    div()
        .min_w_0()
        .w_full()
        .rounded(radius_xl())
        .border_1()
        .border_color(p.alpha("border", 60.))
        .px(px(12.))
        .py(px(10.))
        .child(
            div()
                .mb(px(6.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(title),
        )
        .child(div().h(px(height)).child(body))
        .into_any_element()
}

/// `AssistantCharts`: at most two charts, then a button for the rest.
pub fn assistant_charts(
    message_id: &str,
    tool_calls: &[UiToolCall],
    expanded: bool,
    on_expand: impl Fn(&mut gpui::Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let charts = collect_charts(tool_calls);
    if charts.is_empty() {
        return None;
    }
    let hidden = charts.len().saturating_sub(VISIBLE_CHART_LIMIT);
    let shown = if expanded {
        charts.len()
    } else {
        VISIBLE_CHART_LIMIT.min(charts.len())
    };
    let muted = theme(cx).palette().get("muted-foreground");
    Some(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.))
            .children(charts.iter().take(shown).enumerate().map(|(index, chart)| {
                chart_card(&format!("{message_id}-chart-{index}"), chart, cx)
            }))
            .when(!expanded && hidden > 0, |el| {
                el.child(
                    div().flex().child(
                        Button::new(
                            SharedString::from(format!("{message_id}-chart-more")),
                            vrcx_0_native_kit::i18n::t_with(
                                "assistant.chart.show_more",
                                &[("count", hidden.to_string())],
                                cx,
                            ),
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .text_color(muted)
                        .on_click(move |_, window, cx| on_expand(window, cx)),
                    ),
                )
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::assistant::store::{ChartPoint, ToolStatus};

    fn chart(kind: &str, axis: &str, values: &[i64]) -> Chart {
        Chart {
            kind: kind.into(),
            axis: axis.into(),
            subject: None,
            points: values
                .iter()
                .enumerate()
                .map(|(i, v)| ChartPoint {
                    key: i.to_string(),
                    value: *v,
                })
                .collect(),
        }
    }

    fn call(name: &str, charts: Vec<Chart>) -> UiToolCall {
        UiToolCall {
            id: name.into(),
            name: name.into(),
            args: String::new(),
            status: ToolStatus::Done,
            summary: String::new(),
            entities: Vec::new(),
            charts,
            screenshots: None,
            approval: None,
        }
    }

    #[test]
    fn minutes_show_as_hours_with_one_decimal() {
        let c = chart("myPlaytime", "dayOfWeek", &[90, 0, 61]);
        assert_eq!(display_values(&c), vec![1.5, 0., 1.]);
        let c = chart("friendPattern", "hourOfDay", &[3, 5]);
        assert_eq!(display_values(&c), vec![3., 5.]);
    }

    #[test]
    fn rankings_are_as_tall_as_their_rows() {
        assert_eq!(chart_height(&chart("topWorlds", "label", &[1; 10])), 256.);
        assert_eq!(chart_height(&chart("topWorlds", "label", &[1])), 96.);
        assert_eq!(
            chart_height(&chart("myPlaytime", "dayOfWeek", &[1; 7])),
            180.
        );
    }

    #[test]
    fn a_tools_latest_charts_replace_its_earlier_ones() {
        let calls = [
            call("a", vec![chart("bestTimes", "hourOfDay", &[1])]),
            call("b", vec![chart("topWorlds", "label", &[2])]),
            call("none", vec![]),
            call("a", vec![chart("myPlaytime", "dayOfWeek", &[3])]),
        ];
        let kinds: Vec<&str> = collect_charts(&calls)
            .iter()
            .map(|c| c.kind.as_str())
            .collect();
        assert_eq!(kinds, vec!["topWorlds", "myPlaytime"]);
    }

    #[test]
    fn the_value_axis_uses_nice_intervals() {
        let (interval, top) = value_axis(0.);
        assert!(interval > 0. && top >= 1.);
        assert_eq!(value_axis(10.), (3., 12.));
        assert_eq!(value_axis(100.), (30., 120.));
    }
}
