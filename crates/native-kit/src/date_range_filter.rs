//! `DateRangeFilter` (`components/date-range-filter`): an `icon-xs`
//! calendar-range button inside a search field (`secondary` while a range
//! is set, its tooltip the range) opening a two-month range calendar, with
//! the draft range under it and Clear / Confirm. Days are `YYYY-MM-DD`
//! strings, empty for none. Used by the feed, game log, friend log and
//! group moderation log toolbars.

use std::cell::Cell;
use std::rc::Rc;

use crate::scale::px;
use chrono::{NaiveDate, Weekday};
use gpui::{div, prelude::*, App, ElementId, Entity, SharedString, Window};

use crate::calendar::{Calendar, CalendarState, DateRange, Selection};
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::date_time_range::Watch;
use crate::i18n::t;
use crate::overlay::{Align, Popover};
use crate::page::search_date_range_trigger;
use crate::theme::{text, theme};

type ChangeFn = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

/// `parseDateInput`: a `YYYY-MM-DD` day, or none.
pub fn parse_day(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

/// `toDateInputValue`.
pub fn day_value(day: Option<NaiveDate>) -> String {
    day.map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// `[from || '...', to || '...'].join(' - ')`.
pub fn range_text(from: &str, to: &str) -> String {
    let side = |v: &str| {
        if v.is_empty() {
            "...".to_string()
        } else {
            v.to_string()
        }
    };
    format!("{} - {}", side(from), side(to))
}

/// `onApplyDateFilter`: a reversed range is swapped.
pub fn ordered(from: String, to: String) -> (String, String) {
    if !from.is_empty() && !to.is_empty() && from > to {
        (to, from)
    } else {
        (from, to)
    }
}

struct FilterState {
    calendar: Entity<CalendarState>,
    filled: bool,
    open: Rc<Cell<bool>>,
}

/// `DateRangeFilter`.
#[derive(IntoElement)]
pub struct DateRangeFilter {
    id: ElementId,
    from: String,
    to: String,
    label: SharedString,
    today: NaiveDate,
    week_start: Weekday,
    on_change: Option<ChangeFn>,
}

impl DateRangeFilter {
    /// `label` names the range (`view.feed.date_range`); `today` disables
    /// later days and opens the calendar when nothing is set.
    pub fn new(
        id: impl Into<ElementId>,
        from: impl Into<String>,
        to: impl Into<String>,
        label: impl Into<SharedString>,
        today: NaiveDate,
    ) -> Self {
        Self {
            id: id.into(),
            from: from.into(),
            to: to.into(),
            label: label.into(),
            today,
            week_start: Weekday::Mon,
            on_change: None,
        }
    }
    /// `weekStartsOn`.
    pub fn week_start(mut self, day: Weekday) -> Self {
        self.week_start = day;
        self
    }
    pub fn on_change(
        mut self,
        f: impl Fn(String, String, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for DateRangeFilter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let today = self.today;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| FilterState {
            calendar: cx.new(|cx| CalendarState::new(today, 2, today, Selection::Range(None), cx)),
            filled: false,
            open: Rc::new(Cell::new(false)),
        });
        state.update(cx, |s, _| {
            if !s.open.get() {
                s.filled = false;
            }
        });
        let calendar = state.read(cx).calendar.clone();
        calendar.update(cx, |c, _| {
            c.set_disabled_after(Some(today));
            c.set_week_start(self.week_start);
        });

        let has_range = !self.from.is_empty() || !self.to.is_empty();
        let shown: SharedString = if has_range {
            range_text(&self.from, &self.to).into()
        } else {
            self.label.clone()
        };
        let trigger = Watch {
            inner: search_date_range_trigger((self.id.clone(), "trigger"), shown, has_range),
            open: state.read(cx).open.clone(),
        };
        let (from, to) = (parse_day(&self.from), parse_day(&self.to));
        let on_change = self.on_change.clone();
        Popover::new(self.id, trigger)
            .fit()
            .flush()
            .align(Align::End)
            .content(move |close, _, cx| {
                state.update(cx, |s, cx| {
                    if !s.filled {
                        s.filled = true;
                        let draft =
                            (from.is_some() || to.is_some()).then_some(DateRange { from, to });
                        s.calendar.update(cx, |c, cx| {
                            c.set_selection(Selection::Range(draft));
                            c.show_month(from.unwrap_or(today));
                            cx.notify();
                        });
                    }
                });
                let p = theme(cx).palette().clone();
                let draft = match calendar.read(cx).selection() {
                    Selection::Range(range) => range,
                    Selection::Single(day) => day.map(|d| DateRange {
                        from: Some(d),
                        to: Some(d),
                    }),
                };
                let (draft_from, draft_to) = (
                    day_value(draft.and_then(|r| r.from)),
                    day_value(draft.and_then(|r| r.to)),
                );
                let clear = {
                    let (calendar, close, on_change) =
                        (calendar.clone(), close.clone(), on_change.clone());
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        calendar.update(cx, |c, _| c.set_selection(Selection::Range(None)));
                        if let Some(f) = &on_change {
                            f(String::new(), String::new(), window, cx);
                        }
                        close(window, cx);
                    }
                };
                let apply = {
                    let (close, on_change) = (close.clone(), on_change.clone());
                    let (f, t) = (draft_from.clone(), draft_to.clone());
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        let (f, t) = ordered(f.clone(), t.clone());
                        if let Some(cb) = &on_change {
                            cb(f, t, window, cx);
                        }
                        close(window, cx);
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(Calendar::new("drf-calendar", &calendar))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
                            .px(px(12.))
                            .pb(px(12.))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(range_text(&draft_from, &draft_to)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        Button::new("drf-clear", t("common.actions.clear", cx))
                                            .variant(ButtonVariant::Outline)
                                            .size(ButtonSize::Sm)
                                            .on_click(clear),
                                    )
                                    .child(
                                        Button::new("drf-confirm", t("common.actions.confirm", cx))
                                            .size(ButtonSize::Sm)
                                            .on_click(apply),
                                    ),
                            ),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_read_and_swap() {
        assert_eq!(range_text("", "2026-12-01"), "... - 2026-12-01");
        assert_eq!(range_text("", ""), "... - ...");
        assert_eq!(
            ordered("2026-12-05".into(), "2026-12-01".into()),
            ("2026-12-01".to_string(), "2026-12-05".to_string())
        );
        assert_eq!(
            ordered("2026-12-05".into(), String::new()),
            ("2026-12-05".to_string(), String::new())
        );
        assert_eq!(
            parse_day("2026-12-05"),
            NaiveDate::from_ymd_opt(2026, 12, 5)
        );
        assert_eq!(parse_day("nope"), None);
        assert_eq!(day_value(NaiveDate::from_ymd_opt(2026, 1, 2)), "2026-01-02");
    }
}
