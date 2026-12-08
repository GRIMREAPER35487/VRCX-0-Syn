//! `<Input type="datetime-local">` / `type="date"` / `type="time"`: a text
//! field holding the browser's value format (`YYYY-MM-DDTHH:MM`,
//! `YYYY-MM-DD`, `HH:MM`) with the picker button the browser draws at its
//! end. The button opens a popover with a calendar (date kinds) and hour and
//! minute selects (time kinds); each pick writes the field at once, as the
//! browser's picker does.
//!
//! The field is the caller's `InputState`, so code that reads the value at
//! submit time keeps working, and typing edits it directly. A pick sets the
//! field's text, which emits no `InputEvent`; use [`DateTimeInput::on_change`]
//! to hear about picks (typing still emits `InputEvent::Change`).

use std::cell::Cell;
use std::rc::Rc;

use crate::scale::px;
use chrono::{Local, NaiveDate, Weekday};
use gpui::{div, prelude::*, App, ElementId, Entity, Window};
use gpui_component::input::InputState;

use crate::calendar::{Calendar, CalendarState, Selection};
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::date_time_range::{build_minute_options, Watch};
use crate::input::TextInput;
use crate::overlay::{Align, Popover, Select};
use crate::theme::theme;

/// Which `type` of input this stands in for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateTimeKind {
    /// `datetime-local`: `YYYY-MM-DDTHH:MM`.
    #[default]
    DateTime,
    /// `date`: `YYYY-MM-DD`.
    Date,
    /// `time`: `HH:MM`.
    Time,
}

impl DateTimeKind {
    fn has_date(self) -> bool {
        self != DateTimeKind::Time
    }
    fn has_time(self) -> bool {
        self != DateTimeKind::Date
    }
    fn icon(self) -> &'static str {
        match self {
            DateTimeKind::DateTime => "calendar-clock",
            DateTimeKind::Date => "calendar",
            DateTimeKind::Time => "clock",
        }
    }
}

/// What a field's text holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub date: Option<NaiveDate>,
    /// Hour and minute.
    pub time: Option<(u32, u32)>,
}

fn parse_time(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split(':');
    let hour: u32 = parts.next()?.parse().ok()?;
    let minute: u32 = parts.next()?.parse().ok()?;
    // `HH:MM:SS` is a valid value too; the seconds are dropped.
    if let Some(seconds) = parts.next() {
        seconds
            .split('.')
            .next()?
            .parse::<u32>()
            .ok()
            .filter(|s| *s < 60)?;
    }
    (hour < 24 && minute < 60).then_some((hour, minute))
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

/// Reads `text` as a value of `kind`; whatever does not parse is `None`.
pub fn parse_value(kind: DateTimeKind, text: &str) -> Parts {
    match kind {
        DateTimeKind::Date => Parts {
            date: parse_date(text),
            time: None,
        },
        DateTimeKind::Time => Parts {
            date: None,
            time: parse_time(text),
        },
        DateTimeKind::DateTime => {
            let (date, time) = match text.trim().split_once(['T', ' ']) {
                Some((date, time)) => (date, Some(time)),
                None => (text, None),
            };
            Parts {
                date: parse_date(date),
                time: time.and_then(parse_time),
            }
        }
    }
}

/// The text for a value of `kind`; a missing part is left out of it.
pub fn format_value(kind: DateTimeKind, parts: Parts) -> String {
    let date = parts
        .date
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let time = parts
        .time
        .map(|(h, m)| format!("{h:02}:{m:02}"))
        .unwrap_or_default();
    match kind {
        DateTimeKind::Date => date,
        DateTimeKind::Time => time,
        DateTimeKind::DateTime if date.is_empty() && time.is_empty() => String::new(),
        DateTimeKind::DateTime => format!("{date}T{time}"),
    }
}

/// `current` with its day set to `date` (midnight when it had no time).
pub fn with_date(kind: DateTimeKind, current: &str, date: NaiveDate) -> String {
    let mut parts = parse_value(kind, current);
    parts.date = Some(date);
    if kind.has_time() {
        parts.time = Some(parts.time.unwrap_or((0, 0)));
    }
    format_value(kind, parts)
}

/// `current` with its time set (`today` when it had no day).
pub fn with_time(
    kind: DateTimeKind,
    current: &str,
    hour: u32,
    minute: u32,
    today: NaiveDate,
) -> String {
    let mut parts = parse_value(kind, current);
    if kind.has_date() {
        parts.date = Some(parts.date.unwrap_or(today));
    }
    parts.time = Some((hour.min(23), minute.min(59)));
    format_value(kind, parts)
}

type ChangeFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// What the popover remembers between frames: whether it was open when its
/// trigger was last drawn, and the day whose month it last showed (so a
/// month the user paged to is kept while open, and the value's month shown
/// again on the next opening).
#[derive(Default)]
struct Shown {
    open: Rc<Cell<bool>>,
    month_of: Cell<Option<NaiveDate>>,
}

/// A date and/or time field with a picker. `input.tsx` field with
/// `InputGroupButton` (`icon-xs`) at its end.
#[derive(IntoElement)]
pub struct DateTimeInput {
    id: ElementId,
    state: Entity<InputState>,
    kind: DateTimeKind,
    disabled: bool,
    invalid: bool,
    width: Option<f32>,
    minute_step: i64,
    week_start: Weekday,
    today: Option<NaiveDate>,
    on_change: Option<ChangeFn>,
}

impl DateTimeInput {
    /// `type="datetime-local"` on `state`'s text.
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            kind: DateTimeKind::DateTime,
            disabled: false,
            invalid: false,
            width: None,
            minute_step: 1,
            week_start: Weekday::Mon,
            today: None,
            on_change: None,
        }
    }
    /// `type="time"`.
    pub fn time(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self::new(id, state).kind(DateTimeKind::Time)
    }
    /// `type="date"`.
    pub fn date(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self::new(id, state).kind(DateTimeKind::Date)
    }
    pub fn kind(mut self, kind: DateTimeKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `aria-invalid`.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    /// Fixed width; full width by default.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// `step` on a time input, in minutes (1).
    pub fn minute_step(mut self, step: i64) -> Self {
        self.minute_step = step;
        self
    }
    /// `weekStartsOn` (Monday).
    pub fn week_start(mut self, day: Weekday) -> Self {
        self.week_start = day;
        self
    }
    /// The day the calendar marks as today (the system's current day).
    pub fn today(mut self, today: NaiveDate) -> Self {
        self.today = Some(today);
        self
    }
    /// Called with the new text after a pick in the popover.
    pub fn on_change(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// Sets the field's text and tells the caller.
fn write(
    state: &Entity<InputState>,
    on_change: &Option<ChangeFn>,
    value: String,
    window: &mut Window,
    cx: &mut App,
) {
    let text = value.clone();
    state.update(cx, |s, cx| s.set_value(text, window, cx));
    if let Some(f) = on_change {
        f(value, window, cx);
    }
}

impl RenderOnce for DateTimeInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kind = self.kind;
        let today = self.today.unwrap_or_else(|| Local::now().date_naive());
        let calendar = window
            .use_keyed_state((self.id.clone(), "calendar"), cx, move |_, cx| {
                cx.new(|cx| CalendarState::new(today, 1, today, Selection::Single(None), cx))
            })
            .read(cx)
            .clone();
        let shown = window
            .use_keyed_state((self.id.clone(), "shown"), cx, |_, _| {
                Rc::new(Shown::default())
            })
            .read(cx)
            .clone();
        // Closed since the last frame: show the value's month next time.
        if !shown.open.get() {
            shown.month_of.set(None);
        }
        let on_change = self.on_change.clone();
        let state = self.state.clone();
        calendar.update(cx, |c, _| {
            c.set_week_start(self.week_start);
            let (state, on_change) = (state.clone(), on_change.clone());
            c.on_select(move |selection, window, cx| {
                // Picking the chosen day again leaves it chosen: the field
                // shows it, and the next frame draws the calendar from it.
                if let Selection::Single(Some(date)) = selection {
                    let current = state.read(cx).value().to_string();
                    write(
                        &state,
                        &on_change,
                        with_date(kind, &current, date),
                        window,
                        cx,
                    );
                }
            });
        });

        let trigger = Watch {
            inner: Button::new((self.id.clone(), "picker"), "")
                .icon(kind.icon())
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXs)
                .disabled(self.disabled),
            open: shown.open.clone(),
        };
        let step = self.minute_step;
        let minute_options = build_minute_options(step);
        let picker_id = self.id.clone();
        let picker = Popover::new((self.id.clone(), "popover"), trigger)
            .fit()
            .flush()
            .align(Align::End)
            .content(move |_, _, cx| {
                let current = state.read(cx).value().to_string();
                let parts = parse_value(kind, &current);
                if kind.has_date() {
                    calendar.update(cx, |c, _| {
                        c.set_selection(Selection::Single(parts.date));
                        if shown.month_of.get() != parts.date {
                            shown.month_of.set(parts.date);
                            if let Some(date) = parts.date {
                                c.show_month(date);
                            }
                        }
                    });
                }
                let p = theme(cx).palette().clone();
                let (hour, minute) = parts.time.unwrap_or((0, 0));
                let hours: Vec<String> = (0..24).map(|h| format!("{h:02}")).collect();
                let step_n = if (1..=60).contains(&step) {
                    step as u32
                } else {
                    1
                };
                let minute_index = (minute / step_n) as usize;
                let (hour_state, minute_state) = (state.clone(), state.clone());
                let (hour_change, minute_change) = (on_change.clone(), on_change.clone());
                let minute_values: Vec<u32> = minute_options
                    .iter()
                    .filter_map(|m| m.parse().ok())
                    .collect();
                let time_row = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        Select::new((picker_id.clone(), "hour"), hours, hour as usize, 64.)
                            .small()
                            .on_change(move |i, window, cx| {
                                let current = hour_state.read(cx).value().to_string();
                                let (_, minute) =
                                    parse_value(kind, &current).time.unwrap_or((0, 0));
                                let value = with_time(kind, &current, i as u32, minute, today);
                                write(&hour_state, &hour_change, value, window, cx);
                            }),
                    )
                    .child(div().text_color(p.get("muted-foreground")).child(":"))
                    .child(
                        Select::new(
                            (picker_id.clone(), "minute"),
                            minute_options.clone(),
                            minute_index,
                            64.,
                        )
                        .small()
                        .on_change(move |i, window, cx| {
                            let current = minute_state.read(cx).value().to_string();
                            let (hour, _) = parse_value(kind, &current).time.unwrap_or((0, 0));
                            let minute = minute_values.get(i).copied().unwrap_or(0);
                            let value = with_time(kind, &current, hour, minute, today);
                            write(&minute_state, &minute_change, value, window, cx);
                        }),
                    );
                div()
                    .flex()
                    .flex_col()
                    .when(kind.has_date(), |el| {
                        el.child(Calendar::new((picker_id.clone(), "days"), &calendar))
                    })
                    .when(kind.has_time(), |el| {
                        el.child(
                            div()
                                .flex()
                                .px(px(12.))
                                .py(px(12.))
                                .when(kind.has_date(), |el| el.pt(px(2.)))
                                .child(time_row),
                        )
                    })
            });

        let mut input = TextInput::new(&self.state)
            .disabled(self.disabled)
            .invalid(self.invalid)
            .suffix(picker);
        if let Some(width) = self.width {
            input = input.width(width);
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn parses_each_kind() {
        let dt = parse_value(DateTimeKind::DateTime, "2026-12-08T09:05");
        assert_eq!(dt.date, Some(day(2026, 12, 8)));
        assert_eq!(dt.time, Some((9, 5)));
        // A space and seconds are accepted too.
        let dt = parse_value(DateTimeKind::DateTime, "2026-12-08 21:30:15");
        assert_eq!(dt.time, Some((21, 30)));
        assert_eq!(parse_value(DateTimeKind::Date, "2026-12-08").time, None);
        assert_eq!(
            parse_value(DateTimeKind::Time, "23:59").time,
            Some((23, 59))
        );
        assert_eq!(parse_value(DateTimeKind::Time, "24:00").time, None);
        assert_eq!(parse_value(DateTimeKind::Time, "9:61").time, None);
        assert_eq!(parse_value(DateTimeKind::DateTime, ""), Parts::default());
        assert_eq!(
            parse_value(DateTimeKind::DateTime, "2026-13-40T10:00").date,
            None
        );
    }

    #[test]
    fn formats_like_the_browser_value() {
        let parts = Parts {
            date: Some(day(2026, 1, 2)),
            time: Some((3, 4)),
        };
        assert_eq!(
            format_value(DateTimeKind::DateTime, parts),
            "2026-01-02T03:04"
        );
        assert_eq!(format_value(DateTimeKind::Date, parts), "2026-01-02");
        assert_eq!(format_value(DateTimeKind::Time, parts), "03:04");
        assert_eq!(format_value(DateTimeKind::DateTime, Parts::default()), "");
    }

    #[test]
    fn picks_keep_the_other_half() {
        let kind = DateTimeKind::DateTime;
        assert_eq!(
            with_date(kind, "2026-12-08T09:05", day(2026, 12, 20)),
            "2026-12-20T09:05"
        );
        // An empty field gets midnight with a picked day.
        assert_eq!(with_date(kind, "", day(2026, 12, 20)), "2026-12-20T00:00");
        // And today with a picked time.
        assert_eq!(
            with_time(kind, "", 14, 30, day(2026, 12, 8)),
            "2026-12-08T14:30"
        );
        assert_eq!(
            with_time(kind, "2026-12-01T01:00", 14, 30, day(2026, 12, 8)),
            "2026-12-01T14:30"
        );
        assert_eq!(
            with_time(DateTimeKind::Time, "", 7, 0, day(2026, 12, 8)),
            "07:00"
        );
        assert_eq!(
            with_date(DateTimeKind::Date, "", day(2026, 12, 20)),
            "2026-12-20"
        );
    }
}
