//! `PreviousInstanceInfoChart`: the visit's timeline, one line per person
//! (you first) with their stays as bars over a clock axis, and above it
//! the avatars you wore (`AvatarWearLane`). The web draws it with ECharts;
//! here it is laid out with the same grid, bar width and palette.

use super::text_xs;
use gpui::{div, prelude::*, relative, rgb, AnyElement, App, Hsla, SharedString};
use vrcx_0_contracts::AvatarWearSegment;
use vrcx_0_native_kit::dates::{format_clock, DatePrefs};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::{tooltip_text, Tooltip};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::details::{open_wear_avatar, wear_avatar_image};
use super::rows::{
    avatar_lane, chart_height, chart_layout, duration_text, first_bar_top, segment_name,
    truncate_label, ChartRow, BAR_WIDTH, GRID_BOTTOM, GRID_LEFT, GRID_RIGHT, GRID_TOP,
};
use crate::entity::actions;
use crate::entity::text::date_prefs;
use crate::entity::AppSession;

/// `SECONDS_AXIS_MAX_SPAN_MS`.
const SECONDS_AXIS_MAX_SPAN_MS: f64 = 30. * 60. * 1000.;
/// `AVATAR_LANE_TOP_INSET` / `_HEIGHT` / `_GAP`.
const AVATAR_LANE_TOP_INSET: f32 = 14.;
const AVATAR_LANE_HEIGHT: f32 = 32.;
const AVATAR_LANE_GAP: f32 = 37.;
/// The value axis' split count.
const X_TICKS: usize = 5;

/// ECharts' default series palette (`colorBy: 'data'`), light and dark.
const PALETTE_LIGHT: [u32; 9] = [
    0x5470c6, 0x91cc75, 0xfac858, 0xee6666, 0x73c0de, 0x3ba272, 0xfc8452, 0x9a60b4, 0xea7ccc,
];
const PALETTE_DARK: [u32; 9] = [
    0x4992ff, 0x7cffb2, 0xfddd60, 0xff6e76, 0x58d9f9, 0x05c091, 0xff8a45, 0x8d48e3, 0xdd79ff,
];

/// `INFO_CHART_PALETTES`: axis label and split line colours.
fn axis_colors(dark: bool) -> (Hsla, Hsla) {
    if dark {
        (rgb(0xa1a1a1).into(), gpui::white().opacity(0.06))
    } else {
        (rgb(0x737373).into(), gpui::black().opacity(0.06))
    }
}

/// `markerForEntry`: a star for favorites, a heart for friends.
fn marker(entry: &ChartRow) -> Option<(&'static str, Hsla)> {
    if entry.is_favorite {
        Some(("\u{2606}", rgb(0xfbbf24).into()))
    } else if entry.is_friend {
        Some(("\u{2661}", rgb(0xfda4af).into()))
    } else {
        None
    }
}

/// The timeline in a `max-h-[52vh]` scroll area (`max` tall at most), or
/// its empty state.
pub fn timeline(
    rows: &[ChartRow],
    segments: &[AvatarWearSegment],
    max: f32,
    cx: &mut App,
) -> AnyElement {
    let layout = chart_layout(rows);
    let Some(layout) = layout.filter(|_| !rows.is_empty()) else {
        return div()
            .pt(px(8.))
            .child(
                Empty::new(t(
                    "dialog.previous_instances.empty.no_player_detail_rows",
                    cx,
                ))
                .description(t(
                    "dialog.previous_instances.empty.there_are_no_timeline_rows_for_this_instance",
                    cx,
                ))
                .bordered()
                .min_h(px(128.)),
            )
            .into_any_element();
    };
    let dark = theme(cx).is_dark();
    let (label_color, split_color) = axis_colors(dark);
    let palette = if dark { PALETTE_DARK } else { PALETTE_LIGHT };
    let prefs = cx
        .try_global::<AppSession>()
        .map(|s| date_prefs(s.0.read(cx)))
        .unwrap_or_default();
    let top_inset = if segments.is_empty() {
        0.
    } else {
        AVATAR_LANE_TOP_INSET
    };
    let lines = layout.lines.len();
    let height = chart_height(lines, top_inset);
    let grid_top = GRID_TOP + top_inset;
    let band = (height - grid_top - GRID_BOTTOM) / lines.max(1) as f32;
    let span = layout.end_ms - layout.start_ms;
    let seconds = span <= SECONDS_AXIS_MAX_SPAN_MS;
    let tnum = text_features(&["tnum"]);

    // The split lines and clock labels.
    let mut axis: Vec<AnyElement> = Vec::new();
    for i in 0..=X_TICKS {
        let share = i as f32 / X_TICKS as f32;
        let at = layout.start_ms + span * share as f64;
        axis.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(share))
                .w(px(1.))
                .bg(split_color)
                .into_any_element(),
        );
        axis.push(
            text_xs(div())
                .absolute()
                .bottom(px(-GRID_BOTTOM + 2.))
                .left(relative(share))
                .w(px(80.))
                .ml(px(-40.))
                .flex()
                .justify_center()
                .text_color(label_color)
                .font_features(tnum.clone())
                .child(format_clock(at, &prefs, seconds))
                .into_any_element(),
        );
    }

    let mut labels: Vec<AnyElement> = Vec::new();
    let mut bars: Vec<AnyElement> = Vec::new();
    for (index, (first, entries)) in layout.lines.iter().enumerate() {
        let center = band * index as f32 + band / 2.;
        let color: Hsla = rgb(palette[index % palette.len()]).into();
        let target = (first.user_id.clone(), first.display_name.clone());
        labels.push(
            text_xs(div())
                .id(SharedString::from(format!("ih-chart-label-{index}")))
                .absolute()
                .top(px(grid_top + center - text::XS_LINE / 2.))
                .left_0()
                .right_0()
                .flex()
                .justify_end()
                .items_center()
                .gap(px(2.))
                .text_color(label_color)
                .cursor_pointer()
                .on_click(move |_, window, cx| actions::open_user(target.clone(), window, cx))
                .child(
                    div()
                        .w(px(14.))
                        .flex()
                        .justify_center()
                        .children(marker(first).map(|(m, c)| div().text_color(c).child(m))),
                )
                .child(
                    div()
                        .whitespace_nowrap()
                        .child(truncate_label(&first.display_name)),
                )
                .into_any_element(),
        );
        for (n, bar) in entries.iter().enumerate() {
            let left = (bar.offset_ms / span) as f32;
            let width = (bar.entry.duration_ms / span) as f32;
            let entry = bar.entry.clone();
            let prefs = prefs.clone();
            let title = match marker(&entry) {
                Some((m, _)) => format!("{m} {}", entry.display_name),
                None => entry.display_name.clone(),
            };
            let tip = Tooltip::new(
                SharedString::from(format!("ih-chart-bar-{index}-{n}")),
                // The tooltip's wrapper has no height for `h_full` to resolve.
                div()
                    .w_full()
                    .h(px(BAR_WIDTH))
                    .rounded(px(3.))
                    .bg(color)
                    .hover(|s| s.opacity(0.85)),
                "",
            )
            .content(move |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(176.))
                    .child(
                        tooltip_text(title.clone())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .mb(px(4.)),
                    )
                    .child(tooltip_text(format!(
                        "{} - {}",
                        format_clock(entry.join_ms, &prefs, true),
                        format_clock(entry.leave_ms, &prefs, true)
                    )))
                    .child(tooltip_text(duration_text(entry.duration_ms, true)))
            });
            bars.push(
                div()
                    .absolute()
                    .top(px(center - BAR_WIDTH / 2.))
                    .left(relative(left))
                    .w(relative(width))
                    .min_w(px(BAR_WIDTH))
                    .h(px(BAR_WIDTH))
                    .child(tip)
                    .into_any_element(),
            );
        }
    }

    let lane = (!segments.is_empty()).then(|| {
        let top = (first_bar_top(lines, top_inset) - AVATAR_LANE_GAP - AVATAR_LANE_HEIGHT).max(0.);
        avatar_lane_row(
            segments,
            layout.start_ms,
            layout.end_ms,
            top,
            label_color,
            &prefs,
            cx,
        )
    });

    let chart = div()
        .relative()
        .w_full()
        .h(px(height))
        .child(
            div()
                .absolute()
                .top(px(grid_top))
                .bottom(px(GRID_BOTTOM))
                .left(px(GRID_LEFT))
                .right(px(GRID_RIGHT))
                .children(axis),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(px(GRID_LEFT - 8.))
                .children(labels),
        )
        .child(
            div()
                .absolute()
                .top(px(grid_top))
                .bottom(px(GRID_BOTTOM))
                .left(px(GRID_LEFT))
                .right(px(GRID_RIGHT))
                .children(bars),
        )
        .children(lane);
    div()
        .pt(px(8.))
        .child(
            ScrollArea::new("ih-chart")
                .h(px(height.min(max)))
                .child(chart),
        )
        .into_any_element()
}

/// `AvatarWearLane`: each worn avatar as a marker over a coloured stretch
/// of the axis.
fn avatar_lane_row(
    segments: &[AvatarWearSegment],
    start: f64,
    end: f64,
    top: f32,
    label_color: Hsla,
    prefs: &DatePrefs,
    cx: &App,
) -> AnyElement {
    let background = theme(cx).palette().get("background");
    let lane = avatar_lane(segments, start, end);
    let last = lane.len().saturating_sub(1);
    let items: Vec<AnyElement> = lane
        .into_iter()
        .enumerate()
        .map(|(i, (segment, from, to, color, left, width))| {
            let color: Hsla = rgb(color).into();
            let name = segment_name(&segment);
            let prefs = prefs.clone();
            let tip_segment = segment.clone();
            let marker = div()
                .absolute()
                .top_0()
                .left(px(-8.))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .rounded_full()
                        .p(px(2.))
                        .m(px(-2.))
                        .bg(background)
                        .child(wear_avatar_image(&segment, 16., cx)),
                )
                .child(div().mt(px(2.)).h(px(8.)).w(px(1.)).bg(color).opacity(0.6));
            let stretch = div()
                .absolute()
                .bottom_0()
                .left_0()
                .right(px(if i < last { 2. } else { 0. }))
                .h(px(6.))
                .rounded(px(3.))
                .bg(color);
            let open = segment;
            let body = div()
                .id(("ih-wear-lane-open", i))
                .relative()
                .w_full()
                // The tooltip's wrapper has no height for `h_full` to resolve.
                .h(px(AVATAR_LANE_HEIGHT))
                .cursor_pointer()
                .on_click(move |_, window, cx| open_wear_avatar(&open, window, cx))
                .child(stretch)
                .child(marker);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(left / 100.))
                .w(relative(width / 100.))
                .child(
                    Tooltip::new(
                        SharedString::from(format!("ih-wear-lane-{i}")),
                        body,
                        name.clone(),
                    )
                    .content(move |_, cx| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(wear_avatar_image(&tip_segment, 24., cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(
                                        tooltip_text(name.clone())
                                            .font_weight(gpui::FontWeight::MEDIUM),
                                    )
                                    .child(tooltip_text(format!(
                                        "{} \u{2013} {}",
                                        format_clock(from, &prefs, false),
                                        format_clock(to, &prefs, false)
                                    ))),
                            )
                    }),
                )
                .into_any_element()
        })
        .collect();
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(top))
        .h(px(AVATAR_LANE_HEIGHT))
        .child(
            text_xs(div())
                .absolute()
                .bottom(px(-6.))
                .left_0()
                .w(px(GRID_LEFT - 8.))
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .text_color(label_color)
                .child(t("table.previous_instances.avatars", cx)),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(GRID_LEFT))
                .right(px(GRID_RIGHT))
                .children(items),
        )
        .into_any_element()
}
