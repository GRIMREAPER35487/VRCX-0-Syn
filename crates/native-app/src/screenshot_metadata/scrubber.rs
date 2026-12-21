//! `ScreenshotTimelineScrubber` (`tools/components/
//! ScreenshotTimelineScrubber.tsx`) with `screenshotTimeline.ts`'s
//! `buildScreenshotTimelineMarks` and `findTimelineMarkAt`: a vertical rail
//! beside the timeline grid with a dot per month, year labels, the scroll
//! position, and a month label while hovering. Press or drag on it to jump
//! through the grid.

use std::rc::Rc;

use chrono::TimeZone;
use gpui::{
    canvas, div, prelude::*, AnyElement, App, Bounds, CursorStyle, DispatchPhase, ElementId,
    Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Window,
};
use vrcx_0_native_kit::dates::{format_screenshot_month, parse_date, DatePrefs};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::values::{GridRow, GridRowKind};

/// `YEAR_LABEL_MIN_GAP`.
const YEAR_LABEL_MIN_GAP: f32 = 0.06;
/// `w-12`, the rail's width, and its `ml-1`.
pub const WIDTH: f32 = 48.;
pub const MARGIN_LEFT: f32 = 4.;

/// `ScreenshotTimelineMark`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub month_key: String,
    pub year: String,
    pub month_start_ms: i64,
    pub top: f32,
}

/// `buildScreenshotTimelineMarks`: the first section row of each month.
pub fn build_marks(rows: &[GridRow]) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    for row in rows {
        let GridRowKind::Header(section) = &row.kind else {
            continue;
        };
        let Some(month_key) = section.key.get(..7).filter(|k| !k.is_empty()) else {
            continue;
        };
        if marks.last().is_some_and(|m| m.month_key == month_key) {
            continue;
        }
        let Some((year, month)) = month_key.split_once('-') else {
            continue;
        };
        let (Ok(y), Ok(m)) = (year.parse::<i32>(), month.parse::<u32>()) else {
            continue;
        };
        marks.push(Mark {
            month_key: month_key.to_string(),
            year: y.to_string(),
            month_start_ms: month_start_ms(y, m),
            top: row.top,
        });
    }
    marks
}

/// `new Date(year, month - 1, 1).getTime()`.
fn month_start_ms(year: i32, month: u32) -> i64 {
    chrono::Local
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

/// `findTimelineMarkAt`: the last mark at or above `scroll_top`.
pub fn find_mark_at(marks: &[Mark], scroll_top: f32) -> Option<&Mark> {
    let mut current = marks.first();
    for mark in marks {
        if mark.top > scroll_top + 1. {
            break;
        }
        current = Some(mark);
    }
    current
}

/// `clampRatio`.
pub fn clamp_ratio(value: f32) -> f32 {
    value.clamp(0., 1.)
}

/// The year labels: each new year whose rail position is at least
/// [`YEAR_LABEL_MIN_GAP`] below the previous label.
pub fn year_labels(marks: &[Mark], max_scroll: f32) -> Vec<(String, f32)> {
    let mut labels: Vec<(String, f32)> = Vec::new();
    for mark in marks {
        let ratio = clamp_ratio(mark.top / max_scroll);
        let previous = labels.last();
        if previous.is_none_or(|(year, _)| year != &mark.year)
            && previous.is_none_or(|(_, at)| ratio - at >= YEAR_LABEL_MIN_GAP)
        {
            labels.push((mark.year.clone(), ratio));
        }
    }
    labels
}

/// The rail's own state: the hovered ratio, whether it is being dragged and
/// where it was last laid out.
#[derive(Default)]
struct RailState {
    hover: Option<f32>,
    scrubbing: bool,
    bounds: Option<Bounds<Pixels>>,
}

impl RailState {
    /// `ratioFromPointer`.
    fn ratio(&self, y: Pixels) -> f32 {
        match self.bounds {
            Some(b) if f32::from(b.size.height) > 0. => {
                clamp_ratio(f32::from(y - b.origin.y) / f32::from(b.size.height))
            }
            _ => 0.,
        }
    }
}

/// Called with the scrubbed position (0..1).
pub type ScrubHandler = Rc<dyn Fn(f32, &mut App)>;

/// What the rail draws and does.
pub struct Rail {
    pub marks: Rc<Vec<Mark>>,
    /// The grid's total height and its viewport's height.
    pub total_height: f32,
    pub viewport_height: f32,
    /// The grid's scroll top.
    pub scroll_top: f32,
    /// `onScrub(scrollTop)`.
    pub on_scrub: ScrubHandler,
    pub prefs: DatePrefs,
}

/// The rail, or nothing while everything fits (`totalHeight <=
/// viewportHeight`).
pub fn scrubber(
    id: &'static str,
    rail: Rail,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let state: Entity<RailState> =
        window.use_keyed_state((ElementId::from(id), "timeline-scrubber"), cx, |_, _| {
            RailState::default()
        });
    if rail.total_height <= rail.viewport_height {
        return None;
    }
    let p = theme(cx).palette().clone();
    let max_scroll = (rail.total_height - rail.viewport_height).max(1.);
    let labels = year_labels(&rail.marks, max_scroll);
    let scroll_ratio = clamp_ratio(rail.scroll_top / max_scroll);
    let (hover, scrubbing) = {
        let s = state.read(cx);
        (s.hover, s.scrubbing)
    };
    let active_ratio = hover.unwrap_or(scroll_ratio);
    let active = find_mark_at(&rail.marks, active_ratio * max_scroll).cloned();
    // `absolute inset-y-2 right-2 left-0`.
    let inner_h = (rail.viewport_height - 16.).max(0.);
    let inner_w = WIDTH - 8.;
    let at = |ratio: f32| ratio * inner_h;
    let muted = p.get("muted-foreground");

    let mut inner = div()
        .absolute()
        .top(px(8.))
        .bottom(px(8.))
        .left_0()
        .right(px(8.));
    for mark in rail.marks.iter() {
        inner = inner.child(
            div()
                .absolute()
                .left(px(inner_w - 4.))
                .top(px(at(clamp_ratio(mark.top / max_scroll)) - 2.))
                .size(px(4.))
                .rounded_full()
                .bg(p.alpha("muted-foreground", 40.)),
        );
    }
    for (year, ratio) in &labels {
        inner = inner.child(
            div()
                .absolute()
                .right(px(8.))
                .top(px(at(*ratio) - 7.))
                .h(px(14.))
                .flex()
                .items_center()
                .text_size(px(10.))
                .text_color(muted)
                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                .child(year.clone()),
        );
    }
    inner = inner.child(
        div()
            .absolute()
            .left(px(inner_w - 20.))
            .top(px(at(scroll_ratio) - 1.))
            .w(px(20.))
            .h(px(2.))
            .rounded_full()
            .bg(p.get("foreground")),
    );
    if let Some(mark) = &active {
        let label = parse_date(
            &chrono::DateTime::from_timestamp_millis(mark.month_start_ms)
                .unwrap_or_default()
                .to_rfc3339(),
        )
        .map(|ts| format_screenshot_month(ts, None, &rail.prefs))
        .unwrap_or_default();
        let shown = hover.is_some() || scrubbing;
        inner = inner.child(
            div()
                .absolute()
                .right(px(28.))
                .top(px(at(active_ratio) - 11.))
                .h(px(22.))
                .flex()
                .items_center()
                .px(px(8.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("popover"))
                .text_color(p.get("popover-foreground"))
                .text_size(px(text::XS))
                .whitespace_nowrap()
                .shadow_sm()
                .opacity(if shown { 1. } else { 0. })
                .child(label),
        );
    }

    let measure = {
        let state = state.clone();
        let on_scrub = rail.on_scrub.clone();
        canvas(
            {
                let state = state.clone();
                move |bounds, _, cx| {
                    state.update(cx, |s, _| s.bounds = Some(bounds));
                }
            },
            move |_, _, window, _| {
                // The drag follows the pointer past the rail, as pointer
                // capture does.
                let moving = state.clone();
                let on_move = on_scrub.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let (active, ratio) = {
                        let s = moving.read(cx);
                        (s.scrubbing, s.ratio(event.position.y))
                    };
                    if active {
                        moving.update(cx, |s, _| s.hover = Some(ratio));
                        on_move(ratio * max_scroll, cx);
                        cx.refresh_windows();
                    }
                });
                let releasing = state.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    if releasing.read(cx).scrubbing {
                        releasing.update(cx, |s, _| {
                            s.scrubbing = false;
                            // `on_hover` was ignored while dragging, so a
                            // release off the rail clears the label here.
                            if !s.bounds.is_some_and(|b| b.contains(&event.position)) {
                                s.hover = None;
                            }
                        });
                        cx.refresh_windows();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };

    let (down_state, move_state, leave_state) = (state.clone(), state.clone(), state);
    let on_down = rail.on_scrub.clone();
    Some(
        div()
            .id((ElementId::from(id), "timeline-scrubber-rail"))
            .relative()
            .flex_none()
            .ml(px(MARGIN_LEFT))
            .w(px(WIDTH))
            .h_full()
            .cursor(CursorStyle::ResizeUpDown)
            .child(measure)
            .child(inner)
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let ratio = down_state.read(cx).ratio(event.position.y);
                down_state.update(cx, |s, _| {
                    s.scrubbing = true;
                    s.hover = Some(ratio);
                });
                on_down(ratio * max_scroll, cx);
                cx.refresh_windows();
            })
            .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                let ratio = move_state.read(cx).ratio(event.position.y);
                move_state.update(cx, |s, _| s.hover = Some(ratio));
                cx.refresh_windows();
            })
            .on_hover(move |hovered, _, cx| {
                if !*hovered && !leave_state.read(cx).scrubbing {
                    leave_state.update(cx, |s, _| s.hover = None);
                    cx.refresh_windows();
                }
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenshot_metadata::values::GridSection;

    fn header(top: f32, key: &str) -> GridRow {
        GridRow {
            key: key.to_string(),
            top,
            height: 40.,
            kind: GridRowKind::Header(GridSection {
                key: key.to_string(),
                label: key.to_string(),
                count: 1,
            }),
        }
    }

    fn cards(top: f32) -> GridRow {
        GridRow {
            key: format!("cards-{top}"),
            top,
            height: 160.,
            kind: GridRowKind::Cards { start: 0, end: 1 },
        }
    }

    fn rows() -> Vec<GridRow> {
        vec![
            header(0., "2026-07-04"),
            cards(40.),
            header(200., "2026-07-01"),
            cards(240.),
            header(400., "2026-06-30"),
            cards(440.),
        ]
    }

    #[test]
    fn marks_the_first_day_of_each_month() {
        let marks = build_marks(&rows());
        let summary: Vec<(&str, f32)> = marks
            .iter()
            .map(|m| (m.month_key.as_str(), m.top))
            .collect();
        assert_eq!(summary, [("2026-07", 0.), ("2026-06", 400.)]);
        assert_eq!(marks[1].month_start_ms, month_start_ms(2026, 6));
        assert_eq!(marks[0].year, "2026");
        assert_eq!(
            find_mark_at(&marks, 300.).map(|m| m.month_key.as_str()),
            Some("2026-07")
        );
        assert_eq!(
            find_mark_at(&marks, 400.).map(|m| m.month_key.as_str()),
            Some("2026-06")
        );
        assert!(find_mark_at(&[], 0.).is_none());
    }

    #[test]
    fn year_labels_skip_repeats_and_crowded_years() {
        let mark = |year: &str, top: f32| Mark {
            month_key: format!("{year}-01"),
            year: year.to_string(),
            month_start_ms: 0,
            top,
        };
        let marks = vec![
            mark("2026", 0.),
            mark("2026", 100.),
            mark("2025", 120.),
            mark("2024", 600.),
        ];
        let labels = year_labels(&marks, 1000.);
        let years: Vec<&str> = labels.iter().map(|(y, _)| y.as_str()).collect();
        // 2025 sits 0.12 below 2026's label: kept; 2024 is far enough too.
        assert_eq!(years, ["2026", "2025", "2024"]);
        let crowded = vec![mark("2026", 0.), mark("2025", 10.)];
        assert_eq!(year_labels(&crowded, 1000.).len(), 1);
    }

    #[test]
    fn clamps_the_ratio() {
        assert_eq!(clamp_ratio(-1.), 0.);
        assert_eq!(clamp_ratio(2.), 1.);
        assert_eq!(clamp_ratio(0.25), 0.25);
    }
}
