//! `calendar.tsx` (react-day-picker 10 with shadcn's classes): one or more
//! months side by side, single or range selection, days after a limit
//! disabled, today marked. The date range filter and the date-time range
//! picker build on it. Gallery: `--page calendar|datetime`.

use std::collections::HashSet;
use std::rc::Rc;

use crate::scale::px;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use gpui::{
    div, prelude::*, App, Context, ElementId, Entity, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, SharedString, Window,
};

use crate::components::{corners, text_sm, Button, ButtonSize, ButtonVariant};
use crate::dates::{
    format_pattern, format_wall_time, CalendarLocale, DateOptions, MonthStyle, Numeric,
};
use crate::theme::{radius_md, text, theme};

/// `--cell-size` (`--spacing(7)`).
const CELL: f32 = 28.;

/// A chrono day as a jiff wall time (midnight).
fn wall(date: NaiveDate) -> jiff::civil::DateTime {
    jiff::civil::date(date.year() as i16, date.month() as i8, date.day() as i8).at(0, 0, 0, 0)
}

/// react-day-picker's `formatMonthYear`: `LLLL y`, or Intl's month and year
/// for the year-first locales (ja, zh).
pub fn month_caption(month: NaiveDate, locale: CalendarLocale) -> String {
    let intl = match locale {
        CalendarLocale::EnUs => None,
        CalendarLocale::Ja => Some("ja"),
        CalendarLocale::ZhCn => Some("zh-CN"),
    };
    let options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Long);
    intl.and_then(|code| format_wall_time(wall(month), &options, code))
        .unwrap_or_else(|| format_pattern(wall(month), "LLLL y", locale))
}

/// `formatWeekdayName`: date-fns `cccccc` (Su, Mo, … / 日, 月, …).
pub fn weekday_name(day: Weekday, locale: CalendarLocale) -> String {
    // 2001-01-07 was a Sunday.
    let date = NaiveDate::from_ymd_opt(2001, 1, 7).unwrap_or_default()
        + Days::new(day.num_days_from_sunday().into());
    format_pattern(wall(date), "cccccc", locale)
}

/// A range of days; `to` is unset while the second end is being picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateRange {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

/// react-day-picker's `addToRange` (no `min`, `max` or `required`): a click
/// starts, ends, moves an end of, or clears the range.
pub fn add_to_range(date: NaiveDate, range: Option<DateRange>) -> Option<DateRange> {
    let DateRange { from, to } = range.unwrap_or_default();
    let span = |from, to| {
        Some(DateRange {
            from: Some(from),
            to: Some(to),
        })
    };
    match (from, to) {
        (None, _) => span(date, date),
        (Some(from), None) if date < from => span(date, from),
        (Some(from), None) => span(from, date),
        (Some(from), Some(to)) if from == date && to == date => None,
        (Some(from), Some(to)) if from == date || to == date => span(date, date),
        (Some(from), Some(to)) if date < from => span(date, to),
        (Some(from), Some(_)) => span(from, date),
    }
}

/// [`add_to_range`] with react-day-picker's `max`: a range of more than
/// `max` days (counted between its ends) starts over at `date`.
pub fn add_to_range_max(
    date: NaiveDate,
    range: Option<DateRange>,
    max: Option<u32>,
) -> Option<DateRange> {
    let next = add_to_range(date, range);
    match (next, max.filter(|m| *m > 0)) {
        (
            Some(DateRange {
                from: Some(from),
                to: Some(to),
            }),
            Some(max),
        ) if (to - from).num_days() > i64::from(max) => Some(DateRange {
            from: Some(date),
            to: None,
        }),
        _ => next,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Single(Option<NaiveDate>),
    Range(Option<DateRange>),
}

type SelectFn = Rc<dyn Fn(Selection, &mut Window, &mut App)>;

/// What a [`Calendar`] shows and has selected.
pub struct CalendarState {
    /// The first day of the first month shown.
    month: NaiveDate,
    months: usize,
    week_start: Weekday,
    today: NaiveDate,
    locale: CalendarLocale,
    disabled_after: Option<NaiveDate>,
    /// Days with a dot under their number (`modifiers`).
    marked: Rc<HashSet<NaiveDate>>,
    max_days: Option<u32>,
    selection: Selection,
    /// The day keyboard focus is on (react-day-picker's roving focus).
    focused: Option<NaiveDate>,
    focus: FocusHandle,
    on_select: Option<SelectFn>,
}

fn first_of(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap_or(date)
}

impl CalendarState {
    /// Shows `months` months from `month`'s; weeks start on Monday.
    pub fn new(
        month: NaiveDate,
        months: usize,
        today: NaiveDate,
        selection: Selection,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            month: first_of(month),
            months: months.max(1),
            week_start: Weekday::Mon,
            today,
            locale: CalendarLocale::EnUs,
            disabled_after: None,
            marked: Rc::default(),
            max_days: None,
            selection,
            focused: None,
            focus: cx.focus_handle().tab_stop(true),
            on_select: None,
        }
    }
    /// `locale`: month captions and weekday names (en-US by default).
    pub fn locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }
    /// `weekStartsOn`.
    pub fn week_start(mut self, day: Weekday) -> Self {
        self.week_start = day;
        self
    }
    /// `disabled={{ after: date }}`.
    pub fn disabled_after(mut self, date: NaiveDate) -> Self {
        self.disabled_after = Some(date);
        self
    }
    /// `max` in range mode: the most days a range may span.
    pub fn max_days(mut self, days: u32) -> Self {
        self.max_days = Some(days);
        self
    }
    /// The day highlighted as today, for a calendar kept past midnight.
    pub fn set_today(&mut self, today: NaiveDate) {
        self.today = today;
    }
    pub fn set_disabled_after(&mut self, date: Option<NaiveDate>) {
        self.disabled_after = date;
    }
    /// The days that get a dot, e.g. those with records.
    pub fn set_marked(&mut self, days: Rc<HashSet<NaiveDate>>) {
        self.marked = days;
    }
    pub fn set_max_days(&mut self, days: Option<u32>) {
        self.max_days = days;
    }
    pub fn set_week_start(&mut self, day: Weekday) {
        self.week_start = day;
    }
    pub fn selection(&self) -> Selection {
        self.selection
    }
    pub fn set_selection(&mut self, selection: Selection) {
        self.selection = selection;
    }
    /// Shows `date`'s month first.
    pub fn show_month(&mut self, date: NaiveDate) {
        self.month = first_of(date);
    }
    pub fn on_select(&mut self, f: impl Fn(Selection, &mut Window, &mut App) + 'static) {
        self.on_select = Some(Rc::new(f));
    }

    fn disabled(&self, date: NaiveDate) -> bool {
        self.disabled_after.is_some_and(|after| date > after)
    }

    fn pick(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled(date) {
            return;
        }
        self.selection = match self.selection {
            Selection::Single(current) => {
                Selection::Single((current != Some(date)).then_some(date))
            }
            Selection::Range(range) => {
                Selection::Range(add_to_range_max(date, range, self.max_days))
            }
        };
        self.focused = Some(date);
        cx.notify();
        if let Some(f) = self.on_select.clone() {
            f(self.selection, window, cx);
        }
    }

    fn step_month(&mut self, delta: i32) {
        self.month = if delta < 0 {
            self.month - Months::new(delta.unsigned_abs())
        } else {
            self.month + Months::new(delta as u32)
        };
    }

    fn last_shown(&self) -> NaiveDate {
        self.month + Months::new(self.months as u32) - Days::new(1)
    }

    /// Where focus lands when the grid takes it: the selected day, else
    /// today, else the first day shown.
    fn focus_target(&self) -> NaiveDate {
        let selected = match self.selection {
            Selection::Single(d) => d,
            Selection::Range(r) => r.and_then(|r| r.from),
        };
        [selected, Some(self.today)]
            .into_iter()
            .flatten()
            .find(|d| *d >= self.month && *d <= self.last_shown())
            .unwrap_or(self.month)
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let current = self.focused.unwrap_or_else(|| self.focus_target());
        let k = &e.keystroke;
        let week_start = self.week_start;
        let row_start = || current - Days::new(current.weekday().days_since(week_start).into());
        let to = match k.key.as_str() {
            "left" => current - Days::new(1),
            "right" => current + Days::new(1),
            "up" => current - Days::new(7),
            "down" => current + Days::new(7),
            "pageup" if k.modifiers.shift => current - Months::new(12),
            "pagedown" if k.modifiers.shift => current + Months::new(12),
            "pageup" => current - Months::new(1),
            "pagedown" => current + Months::new(1),
            "home" => row_start(),
            "end" => row_start() + Days::new(6),
            "enter" | "space" => {
                self.pick(current, window, cx);
                return true;
            }
            _ => return false,
        };
        self.focused = Some(to);
        if to < self.month {
            self.month = first_of(to);
        } else if to > self.last_shown() {
            self.month = first_of(to) - Months::new(self.months as u32 - 1);
        }
        cx.notify();
        true
    }
}

/// How one day is drawn.
#[derive(Clone, Copy, Default)]
struct DayLook {
    outside: bool,
    disabled: bool,
    today: bool,
    single: bool,
    start: bool,
    end: bool,
    middle: bool,
    marked: bool,
}

impl DayLook {
    fn selected(&self) -> bool {
        self.single || self.start || self.end || self.middle
    }
}

/// `calendar.tsx`: `p-2`, months `gap-4` side by side, each a 28px caption
/// and a grid of 28px days (weekday row in `text-[0.8rem]`, weeks `mt-2`).
/// Prev/next buttons sit at the ends of the caption row. A range draws its
/// ends `bg-primary` on a `bg-muted` band. Keyboard: the grid is one Tab
/// stop; arrows, Home/End, PageUp/PageDown (Shift: a year) move between
/// days, Enter or Space picks.
#[derive(IntoElement)]
pub struct Calendar {
    id: ElementId,
    state: Entity<CalendarState>,
}

impl Calendar {
    pub fn new(id: impl Into<ElementId>, state: &Entity<CalendarState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
        }
    }
}

impl RenderOnce for Calendar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let p = t.palette().clone();
        let s = self.state.read(cx);
        let focus = s.focus.clone();
        let keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
        let focused_day = focus
            .is_focused(window)
            .then(|| s.focused.unwrap_or_else(|| s.focus_target()));
        let r = radius_md();
        let zero = px(0.);
        let muted_fg = p.get("muted-foreground");
        let mut months = div().flex().gap(px(16.));
        for m in 0..s.months {
            let first = s.month + Months::new(m as u32);
            let caption = div()
                .flex()
                .h(px(CELL))
                .w_full()
                .items_center()
                .justify_center()
                .px(px(CELL))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(month_caption(first, s.locale)));
            // `text-[0.8rem]` in a `text-sm` context: a 18.29px line. Chrome
            // rounds the half-pixel text offset down (GPUI up), so the text
            // gets a shorter line at the top (CJK fallback glyphs sit a
            // pixel higher still); ja's fallback font grows Chrome's line
            // box by a pixel.
            let line = 12.8 / 0.7;
            let extra = if s.locale == CalendarLocale::Ja {
                1.
            } else {
                0.
            };
            let raise = if s.locale == CalendarLocale::EnUs {
                1.
            } else {
                2.
            };
            let weekdays = div().flex().h(px(line + extra)).children((0..7).map(|i| {
                let day = (0..i).fold(s.week_start, |d, _| d.succ());
                let name = weekday_name(day, s.locale);
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .text_size(px(12.8))
                    .line_height(px(line - raise))
                    .text_color(muted_fg)
                    .child(name)
            }));
            let back = first.weekday().days_since(s.week_start) as u64;
            let start = first - Days::new(back);
            let next_month = first + Months::new(1);
            let mut grid = div().flex().flex_col().child(weekdays);
            let mut week_start = start;
            while week_start < next_month {
                let mut week = div().flex().w_full().mt(px(8.));
                for i in 0..7u64 {
                    let date = week_start + Days::new(i);
                    let look = day_look(s, date, first);
                    week = week.child(day_cell(
                        &self.state,
                        m,
                        date,
                        look,
                        i == 0,
                        i == 6,
                        // Outside days take no focus (react-day-picker).
                        keyboard && !look.outside && focused_day == Some(date),
                        &p,
                        r,
                        zero,
                    ));
                }
                grid = grid.child(week);
                week_start = week_start + Days::new(7);
            }
            months = months.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .w(px(CELL * 7.))
                    .child(caption)
                    .child(grid),
            );
        }
        let nav = |id: &'static str, name: &'static str, delta: i32| {
            let state = self.state.clone();
            Button::new(id, "")
                .icon(name)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.step_month(delta);
                        cx.notify();
                    })
                })
        };
        let nav_row = div()
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .right(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .size(px(CELL))
                    .flex()
                    .child(nav("calendar-prev", "chevron-left", -1)),
            )
            .child(
                div()
                    .size(px(CELL))
                    .flex()
                    .child(nav("calendar-next", "chevron-right", 1)),
            );
        let state = self.state.clone();
        let click_focus = focus.clone();
        // The nav comes first in Tab order, then the day grid, as in the
        // web's DOM.
        text_sm(div())
            .id(self.id)
            .relative()
            .p(px(8.))
            .child(nav_row)
            .child(
                months
                    .id("calendar-grid")
                    .track_focus(&focus)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        click_focus.focus(window, cx);
                    })
                    .on_key_down(move |e: &KeyDownEvent, window, cx| {
                        if state.update(cx, |s, cx| s.key(e, window, cx)) {
                            cx.stop_propagation();
                        }
                    }),
            )
    }
}

fn day_look(s: &CalendarState, date: NaiveDate, month: NaiveDate) -> DayLook {
    let mut look = DayLook {
        outside: date.month() != month.month() || date.year() != month.year(),
        disabled: s.disabled(date),
        today: date == s.today,
        marked: s.marked.contains(&date),
        ..DayLook::default()
    };
    match s.selection {
        Selection::Single(d) => look.single = d == Some(date),
        Selection::Range(Some(DateRange { from, to })) => {
            look.start = from == Some(date);
            look.end = to == Some(date);
            if let (Some(from), Some(to)) = (from, to) {
                look.middle = date > from && date < to;
            }
        }
        Selection::Range(None) => {}
    }
    look
}

#[allow(clippy::too_many_arguments)]
fn day_cell(
    state: &Entity<CalendarState>,
    month: usize,
    date: NaiveDate,
    look: DayLook,
    row_first: bool,
    row_last: bool,
    focus_ring: bool,
    p: &crate::Palette,
    r: gpui::Pixels,
    zero: gpui::Pixels,
) -> impl IntoElement {
    let muted = p.get("muted");
    let ends = look.start || look.end;
    // The cell (`td`): range ends sit on a `bg-muted` band that runs on
    // toward the middle; today is a `bg-muted` square unless selected.
    let (cell_bg, cell_r) = if ends {
        let left = if look.start { r } else { zero };
        let right = if look.end { r } else { zero };
        (Some(muted), [left, right, right, left])
    } else if look.today && !look.selected() {
        (Some(muted), [r; 4])
    } else {
        (None, [zero; 4])
    };
    let mut fg = if look.outside || look.disabled {
        p.get("muted-foreground")
    } else {
        p.get("foreground")
    };
    let mut bg = None;
    let mut button_r = [r; 4];
    if look.single || ends {
        bg = Some(p.get("primary"));
        fg = p.get("primary-foreground");
    } else if look.middle {
        bg = Some(muted);
        fg = p.get("foreground");
        // Rounded at the ends of a week row.
        let left = if row_first { r } else { zero };
        let right = if row_last { r } else { zero };
        button_r = [left, right, right, left];
    }
    let hover = p.get("state-hover-surface");
    let disabled = look.disabled;
    let selected = look.selected();
    let state = state.clone();
    let button = corners(
        div()
            // The month too: two months both show the days around their edge.
            .id(SharedString::from(format!("{month}-{date}")))
            .size(px(CELL))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(text::SM))
            .line_height(px(text::SM))
            .text_color(fg)
            .when_some(bg, |el, bg| el.bg(bg))
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .when(!selected, |el| el.hover(move |s| s.bg(hover)))
                    .on_click(move |_, window, cx| {
                        state.update(cx, |s, cx| s.pick(date, window, cx));
                    })
            })
            .child(SharedString::from(date.day().to_string())),
        button_r[0],
        button_r[1],
        button_r[2],
        button_r[3],
    )
    .when(focus_ring, |el| {
        el.relative().border_1().border_color(p.get("ring")).child(
            div()
                .absolute()
                .top(px(-4.))
                .left(px(-4.))
                .right(px(-4.))
                .bottom(px(-4.))
                .rounded(r + px(3.))
                .border(px(3.))
                .border_color(p.get("ring/50")),
        )
    });
    let mut cell = corners(
        div()
            .flex_1()
            .relative()
            .when(disabled, |el| el.opacity(0.5)),
        cell_r[0],
        cell_r[1],
        cell_r[2],
        cell_r[3],
    );
    if let Some(bg) = cell_bg {
        cell = cell.bg(bg);
    }
    cell.child(button).when(look.marked, |el| {
        el.child(
            div()
                .absolute()
                .bottom(px(3.))
                .left(px(CELL / 2. - 2.))
                .size(px(4.))
                .rounded_full()
                .bg(fg),
        )
    })
}

/// Focuses `state`'s day grid.
pub fn focus_calendar(state: &Entity<CalendarState>, window: &mut Window, cx: &mut App) {
    let focus = state.read(cx).focus.clone();
    focus.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, day).unwrap()
    }

    fn range(from: u32, to: Option<u32>) -> Option<DateRange> {
        Some(DateRange {
            from: Some(d(from)),
            to: to.map(d),
        })
    }

    #[test]
    fn ranges_grow_like_react_day_picker() {
        assert_eq!(add_to_range(d(5), None), range(5, Some(5)));
        assert_eq!(add_to_range(d(9), range(5, None)), range(5, Some(9)));
        assert_eq!(add_to_range(d(2), range(5, None)), range(2, Some(5)));
        assert_eq!(add_to_range(d(5), range(5, Some(5))), None);
        assert_eq!(add_to_range(d(5), range(5, Some(9))), range(5, Some(5)));
        assert_eq!(add_to_range(d(9), range(5, Some(9))), range(9, Some(9)));
        assert_eq!(add_to_range(d(2), range(5, Some(9))), range(2, Some(9)));
        assert_eq!(add_to_range(d(7), range(5, Some(9))), range(5, Some(7)));
        assert_eq!(add_to_range(d(12), range(5, Some(9))), range(5, Some(12)));
    }

    #[test]
    fn captions_and_weekdays_follow_the_locale() {
        let march = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        assert_eq!(month_caption(march, CalendarLocale::EnUs), "March 2024");
        assert_eq!(month_caption(march, CalendarLocale::Ja), "2024年3月");
        assert_eq!(month_caption(march, CalendarLocale::ZhCn), "2024年3月");
        assert_eq!(weekday_name(Weekday::Mon, CalendarLocale::EnUs), "Mo");
        assert_eq!(weekday_name(Weekday::Sun, CalendarLocale::Ja), "日");
        assert_eq!(weekday_name(Weekday::Wed, CalendarLocale::ZhCn), "三");
    }
}
