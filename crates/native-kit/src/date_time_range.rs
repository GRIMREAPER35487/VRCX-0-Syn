//! `DateTimeRangePicker` (`components/date-time-range-picker`): a popover
//! with a range calendar and start/end time selects, applied with Confirm
//! or cleared with Clear. Used by the game log, activity, browse history
//! and instance history toolbars.

use std::cell::Cell;
use std::rc::Rc;

use crate::scale::px;
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use gpui::{div, prelude::*, AnyElement, App, ElementId, Entity, SharedString, Window};

use crate::calendar::{Calendar, CalendarState, DateRange, Selection};
use crate::components::{Button, ButtonSize, ButtonVariant, Expandable};
use crate::forms::label;
use crate::overlay::{Align, Popover, Select};
use crate::theme::theme;

/// `DateTimeRangeValue`: local wall-clock times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTimeRangeValue {
    pub from: Option<NaiveDateTime>,
    pub to: Option<NaiveDateTime>,
}

fn normalize_minute_step(step: i64) -> u32 {
    if (1..=60).contains(&step) {
        step as u32
    } else {
        1
    }
}

/// `buildMinuteOptions`: `00`, then every `step` minutes below 60.
pub fn build_minute_options(step: i64) -> Vec<String> {
    let step = normalize_minute_step(step);
    (0..60)
        .step_by(step as usize)
        .map(|m| format!("{m:02}"))
        .collect()
}

fn split_time(time: &str) -> (String, u32) {
    let mut parts = time.split(':');
    let hours = parts
        .next()
        .filter(|h| !h.is_empty())
        .unwrap_or("00")
        .to_string();
    let minutes = parts
        .next()
        .and_then(|m| m.trim().parse().ok())
        .unwrap_or(0);
    (hours, minutes)
}

/// `snapMinuteDown`: the minutes rounded down to the step.
pub fn snap_minute_down(time: &str, step: i64) -> String {
    let step = normalize_minute_step(step);
    let (hours, minute) = split_time(time);
    format!("{hours}:{:02}", minute / step * step)
}

/// `slotEndTime`: the last minute of the step-long slot `time` starts.
pub fn slot_end_time(time: &str, step: i64) -> String {
    let step_n = normalize_minute_step(step);
    let (hours, minute) = split_time(&snap_minute_down(time, step));
    format!("{hours}:{:02}", (minute + step_n - 1).min(59))
}

/// `toTimeValue`: `HH:MM`, or `fallback` without a time.
pub fn to_time_value(date: Option<NaiveDateTime>, fallback: &str) -> String {
    match date {
        Some(d) => format!("{:02}:{:02}", d.hour(), d.minute()),
        None => fallback.to_string(),
    }
}

/// `combineDateTime`: `date` at `time`, at the minute's start or its last
/// millisecond.
pub fn combine_date_time(date: NaiveDate, time: &str, end_of_minute: bool) -> NaiveDateTime {
    let mut parts = time.split(':');
    let hours: u32 = parts
        .next()
        .and_then(|h| h.trim().parse().ok())
        .unwrap_or(0);
    let minutes: u32 = parts
        .next()
        .and_then(|m| m.trim().parse().ok())
        .unwrap_or(0);
    // `setHours` rolls over out-of-range values; do the same.
    let base = date.and_time(NaiveTime::MIN)
        + Duration::hours(i64::from(hours))
        + Duration::minutes(i64::from(minutes));
    if end_of_minute {
        base + Duration::milliseconds(59_999)
    } else {
        base
    }
}

/// `buildDateTimeRange`: the draft days at the chosen times; a range with
/// no end ends on its first day.
pub fn build_date_time_range(
    draft: Option<DateRange>,
    start_time: &str,
    end_time: &str,
) -> DateTimeRangeValue {
    let Some(DateRange {
        from: Some(from),
        to,
    }) = draft
    else {
        return DateTimeRangeValue::default();
    };
    DateTimeRangeValue {
        from: Some(combine_date_time(from, start_time, false)),
        to: Some(combine_date_time(to.unwrap_or(from), end_time, true)),
    }
}

/// What the trigger shows (`renderTrigger`'s state).
#[derive(Clone, Debug)]
pub struct TriggerState {
    /// A range is set.
    pub active: bool,
    /// `from - to` (`...` without an end), or the placeholder.
    pub label: SharedString,
    /// The placeholder.
    pub range_label: SharedString,
}

/// The labels the picker shows.
#[derive(Clone, Debug)]
pub struct PickerLabels {
    pub placeholder: SharedString,
    pub start: SharedString,
    pub end: SharedString,
    pub clear: SharedString,
    pub confirm: SharedString,
}

type FormatFn = Rc<dyn Fn(NaiveDateTime) -> String>;
type ChangeFn = Rc<dyn Fn(DateTimeRangeValue, &mut Window, &mut App)>;
type OpenFn = Rc<dyn Fn(&mut PickerState, &mut App)>;

/// The picker's draft while open: the calendar (range mode) and the two
/// times, filled from the value each time it opens.
pub struct PickerState {
    calendar: Entity<CalendarState>,
    start: String,
    end: String,
    /// The draft was filled for this opening.
    filled: bool,
    /// Whether the popover was open when its trigger was last built.
    open: Rc<Cell<bool>>,
}

/// The caller's trigger, noting whether the popover is open, so the
/// picker can refill its draft each time it opens (`useEffect` on `open`).
pub(crate) struct Watch<T: Expandable> {
    pub(crate) inner: T,
    pub(crate) open: Rc<Cell<bool>>,
}

impl<T: Expandable> IntoElement for Watch<T> {
    type Element = AnyElement;
    fn into_element(self) -> AnyElement {
        self.inner.into_any_element()
    }
}

impl<T: Expandable> Expandable for Watch<T> {
    fn expanded(self, expanded: bool) -> Self {
        self.open.set(expanded);
        Watch {
            inner: self.inner.expanded(expanded),
            open: self.open,
        }
    }
}

/// `DateTimeRangePicker`.
#[derive(IntoElement)]
pub struct DateTimeRangePicker<T: Expandable> {
    id: ElementId,
    value: DateTimeRangeValue,
    labels: PickerLabels,
    render_trigger: Box<dyn FnOnce(&TriggerState) -> T>,
    format: Option<FormatFn>,
    months: usize,
    max_days: Option<u32>,
    minute_step: i64,
    disabled_after: Option<NaiveDate>,
    week_start: Weekday,
    today: NaiveDate,
    align: Align,
    default_open: bool,
    on_change: Option<ChangeFn>,
}

impl<T: Expandable> DateTimeRangePicker<T> {
    pub fn new(
        id: impl Into<ElementId>,
        value: DateTimeRangeValue,
        labels: PickerLabels,
        today: NaiveDate,
        render_trigger: impl FnOnce(&TriggerState) -> T + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            value,
            labels,
            render_trigger: Box::new(render_trigger),
            format: None,
            months: 2,
            max_days: None,
            minute_step: 1,
            disabled_after: None,
            week_start: Weekday::Mon,
            today,
            align: Align::Start,
            default_open: false,
            on_change: None,
        }
    }
    /// `formatValue` (the app passes `formatCompactDateTime`); ISO-like
    /// `YYYY-MM-DD HH:MM` without one.
    pub fn format(mut self, f: impl Fn(NaiveDateTime) -> String + 'static) -> Self {
        self.format = Some(Rc::new(f));
        self
    }
    /// `numberOfMonths` (2).
    pub fn months(mut self, months: usize) -> Self {
        self.months = months;
        self
    }
    pub fn max_days(mut self, days: u32) -> Self {
        self.max_days = Some(days);
        self
    }
    pub fn minute_step(mut self, step: i64) -> Self {
        self.minute_step = step;
        self
    }
    /// `disabled={{ after: date }}`.
    pub fn disabled_after(mut self, date: NaiveDate) -> Self {
        self.disabled_after = Some(date);
        self
    }
    /// `weekStartsOn` (the `weekStartsOn` preference).
    pub fn week_start(mut self, day: Weekday) -> Self {
        self.week_start = day;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    pub fn on_change(
        mut self,
        f: impl Fn(DateTimeRangeValue, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl<T: Expandable> RenderOnce for DateTimeRangePicker<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let step = self.minute_step;
        let minute_options = build_minute_options(step);
        let default_end = format!(
            "23:{}",
            minute_options
                .last()
                .cloned()
                .unwrap_or_else(|| "59".into())
        );
        let (today, months) = (self.today, self.months);
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            let calendar =
                cx.new(|cx| CalendarState::new(today, months, today, Selection::Range(None), cx));
            PickerState {
                calendar,
                start: "00:00".into(),
                end: String::new(),
                filled: false,
                open: Rc::new(Cell::new(false)),
            }
        });
        // Closed since it was last filled: fill it again when it opens.
        state.update(cx, |s, _| {
            if !s.open.get() {
                s.filled = false;
            }
        });
        let calendar = state.read(cx).calendar.clone();
        calendar.update(cx, |c, _| {
            c.set_disabled_after(self.disabled_after);
            c.set_max_days(self.max_days);
            c.set_week_start(self.week_start);
        });

        let value = self.value;
        let format: FormatFn = self
            .format
            .clone()
            .unwrap_or_else(|| Rc::new(|d: NaiveDateTime| d.format("%Y-%m-%d %H:%M").to_string()));
        let trigger_label: SharedString = match value.from {
            None => self.labels.placeholder.clone(),
            Some(from) => format!(
                "{} - {}",
                format(from),
                value.to.map(|t| format(t)).unwrap_or_else(|| "...".into())
            )
            .into(),
        };
        let trigger_state = TriggerState {
            active: value.from.is_some() || value.to.is_some(),
            label: trigger_label,
            range_label: self.labels.placeholder.clone(),
        };
        let on_open: OpenFn = {
            let default_end = default_end.clone();
            Rc::new(move |s: &mut PickerState, cx: &mut App| {
                let draft = value.from.map(|from| DateRange {
                    from: Some(from.date()),
                    to: value.to.map(|t| t.date()),
                });
                s.calendar.update(cx, |c, cx| {
                    c.set_selection(Selection::Range(draft));
                    if let Some(from) = value.from {
                        c.show_month(from.date());
                    }
                    cx.notify();
                });
                s.start = snap_minute_down(&to_time_value(value.from, "00:00"), step);
                s.end = snap_minute_down(&to_time_value(value.to, &default_end), step);
            })
        };
        let trigger = Watch {
            inner: (self.render_trigger)(&trigger_state),
            open: state.read(cx).open.clone(),
        };

        let labels = self.labels.clone();
        let on_change = self.on_change.clone();
        Popover::new(self.id, trigger)
            .fit()
            .flush()
            .align(self.align)
            .default_open(self.default_open)
            .content(move |close, _, cx| {
                state.update(cx, |s, cx| {
                    if !s.filled {
                        s.filled = true;
                        on_open(s, cx);
                    }
                });
                let p = theme(cx).palette().clone();
                let (start, end) = {
                    let s = state.read(cx);
                    (s.start.clone(), s.end.clone())
                };
                let end = if end.is_empty() {
                    default_end.clone()
                } else {
                    end
                };
                let time = |key: &'static str, caption: SharedString, current: String, cx: &App| {
                    let (hour, minute) = split_time(&current);
                    let hours: Vec<String> = (0..24).map(|h| format!("{h:02}")).collect();
                    let hour_index = hours.iter().position(|h| *h == hour).unwrap_or(0);
                    let minute_text = format!("{minute:02}");
                    let minute_index = minute_options
                        .iter()
                        .position(|m| *m == minute_text)
                        .unwrap_or(0);
                    let is_start = key == "dt-start";
                    let set = move |state: Entity<PickerState>| {
                        move |value: String, cx: &mut App| {
                            state.update(cx, |s, cx| {
                                if is_start {
                                    s.start = value;
                                } else {
                                    s.end = value;
                                }
                                cx.notify();
                            })
                        }
                    };
                    let (h_cur, m_cur) = (current.clone(), current.clone());
                    let (hours_opts, minute_opts) = (hours.clone(), minute_options.clone());
                    let set_h = set(state.clone());
                    let set_m = set(state.clone());
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .flex_basis(px(0.))
                        .gap(px(6.))
                        // `Label className="text-xs"`: the label's own
                        // `text-sm/4` wins, so only the colour changes.
                        .child(label(caption, cx).text_color(p.get("muted-foreground")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    Select::new((key, 0usize), hours, hour_index, 64.)
                                        .small()
                                        .on_change(move |i, _, cx| {
                                            let (_, minute) = split_time(&h_cur);
                                            set_h(format!("{}:{minute:02}", hours_opts[i]), cx)
                                        }),
                                )
                                .child(div().text_color(p.get("muted-foreground")).child(":"))
                                .child(
                                    Select::new(
                                        (key, 1usize),
                                        minute_options.clone(),
                                        minute_index,
                                        64.,
                                    )
                                    .small()
                                    .on_change(
                                        move |i, _, cx| {
                                            let (hour, _) = split_time(&m_cur);
                                            set_m(format!("{hour}:{}", minute_opts[i]), cx)
                                        },
                                    ),
                                ),
                        )
                };
                let clear = {
                    let (state, close, on_change, default_end) = (
                        state.clone(),
                        close.clone(),
                        on_change.clone(),
                        default_end.clone(),
                    );
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        state.update(cx, |s, cx| {
                            s.calendar
                                .update(cx, |c, _| c.set_selection(Selection::Range(None)));
                            s.start = "00:00".into();
                            s.end = default_end.clone();
                        });
                        if let Some(f) = &on_change {
                            f(DateTimeRangeValue::default(), window, cx);
                        }
                        close(window, cx);
                    }
                };
                let apply = {
                    let (state, close, on_change, end) =
                        (state.clone(), close.clone(), on_change.clone(), end.clone());
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        let (draft, start) = {
                            let s = state.read(cx);
                            let draft = match s.calendar.read(cx).selection() {
                                Selection::Range(range) => range,
                                Selection::Single(day) => day.map(|d| DateRange {
                                    from: Some(d),
                                    to: Some(d),
                                }),
                            };
                            (draft, s.start.clone())
                        };
                        let next = build_date_time_range(draft, &start, &slot_end_time(&end, step));
                        if let Some(f) = &on_change {
                            f(next, window, cx);
                        }
                        close(window, cx);
                    }
                };
                // `PopoverContent` keeps its `gap-2.5` with `p-0`.
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(Calendar::new("dt-calendar", &calendar))
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .px(px(12.))
                            .pb(px(8.))
                            .child(time("dt-start", labels.start.clone(), start, cx))
                            .child(time("dt-end", labels.end.clone(), end, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .px(px(12.))
                            .pb(px(12.))
                            .child(
                                Button::new("dt-clear", labels.clear.clone())
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .on_click(clear),
                            )
                            .child(
                                Button::new("dt-confirm", labels.confirm.clone())
                                    .size(ButtonSize::Sm)
                                    .on_click(apply),
                            ),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn minute_options_and_snapping_follow_the_step() {
        assert_eq!(build_minute_options(15), ["00", "15", "30", "45"]);
        assert_eq!(build_minute_options(0).len(), 60);
        assert_eq!(snap_minute_down("10:44", 15), "10:30");
        assert_eq!(slot_end_time("23:45", 15), "23:59");
        assert_eq!(slot_end_time("10:31", 15), "10:44");
        assert_eq!(slot_end_time("10:31", 1), "10:31");
    }

    #[test]
    fn ranges_combine_days_and_times() {
        let range = build_date_time_range(
            Some(DateRange {
                from: Some(day(1)),
                to: None,
            }),
            "08:30",
            "17:44",
        );
        assert_eq!(range.from, Some(day(1).and_hms_opt(8, 30, 0).unwrap()));
        assert_eq!(
            range.to,
            Some(day(1).and_hms_milli_opt(17, 44, 59, 999).unwrap())
        );
        assert_eq!(
            build_date_time_range(None, "00:00", "23:59"),
            DateTimeRangeValue::default()
        );
        assert_eq!(to_time_value(range.from, "00:00"), "08:30");
        assert_eq!(to_time_value(None, "23:59"), "23:59");
    }
}
