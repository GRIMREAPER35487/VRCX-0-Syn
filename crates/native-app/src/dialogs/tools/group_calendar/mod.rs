//! The group calendar (`GroupCalendarDialog.tsx`): a month calendar with
//! the selected day's events, a timeline of the day (`GroupCalendarTimeline`),
//! a list grouped by group, and the discover view
//! (`GroupCalendarDiscoverView`), over `appGroupCalendarSnapshotGet`,
//! `appVrchatToolsCalendarDiscoverGet` and `appVrchatToolsGroupEventFollow`.

mod discover;
mod event_row;
mod model;
mod timeline;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use gpui::{
    div, point, prelude::*, AnyElement, App, BoxShadow, Context, Entity, FontWeight, ScrollHandle,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::GroupCalendarInput;
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_native_kit::calendar::weekday_name;
use vrcx_0_native_kit::components::{
    icon, Button, ButtonSize, ButtonVariant, Switch, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::dates::{
    calendar_locale_for_language, format_date_time, CalendarLocale, DateOptions, MonthStyle,
    Numeric, TextStyle,
};
use vrcx_0_native_kit::i18n::{current_locale, t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::{input_state, text_input};
use vrcx_0_native_kit::layout::{user_facing_error, Empty, ScrollArea};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, theme, Palette};

use self::discover::Discover;
use self::event_row::{event_row, OnOpen, RowProps, Variant};
use self::model::{
    build_events_by_date, build_followed_count_by_date, date_key, date_key_to_local_date,
    event_group_id, event_id, events_by_group, format_calendar_request_date, local_midnight_ms,
    month_date_from_key, now_ms, s, today_key, update_set_value,
};
use crate::entity::actions::{self, toast};
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;
use crate::session::Session;

/// `sm:max-w-7xl`.
const DIALOG_WIDTH: f32 = 1280.;
/// The dialog's id on the dialog stack.
const DIALOG_ID: &str = "group-calendar-dialog";
/// `MAX_DAY_DOTS`.
const MAX_DAY_DOTS: usize = 3;
/// `groupCalendarShowFeaturedEvents`.
const FEATURED_KEY: &str = "groupCalendarShowFeaturedEvents";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Calendar,
    Timeline,
    List,
    Discover,
}

const VIEWS: [View; 4] = [View::Calendar, View::Timeline, View::List, View::Discover];

/// `GroupEventRow`'s own state (`selectedIndex`, `chipsExpanded`), by row
/// key.
#[derive(Default)]
pub(super) struct RowState {
    pub selected: HashMap<String, usize>,
    pub chips_expanded: HashSet<String>,
}

pub(super) struct GroupCalendarDialog {
    session: Entity<Session>,
    /// `calendarTimeZone`.
    zone: String,
    locale: CalendarLocale,
    /// `selectedDate`, a `yyyy-MM-dd` key.
    selected: String,
    visible_month: NaiveDate,
    show_featured: bool,
    view: View,
    search: Entity<InputState>,
    query: String,
    events: Vec<Value>,
    following: HashSet<String>,
    group_names: HashMap<String, String>,
    group_profiles: HashMap<String, Value>,
    collapsed: HashSet<String>,
    loading: bool,
    request: u64,
    rows: RowState,
    discover: Discover,
    timeline_scroll: ScrollHandle,
    timeline_centered: bool,
    /// The Gantt's zoom (`viewConfig.zoom`, 0.5 to 3).
    timeline_zoom: f32,
    /// A jump chip's scroll in flight: from, to (px) and when it began.
    timeline_glide: Option<(f32, f32, std::time::Instant)>,
    _subscriptions: Vec<Subscription>,
}

/// `unwrapVrchatResponse`'s failure: a non-2xx status or an `error` in the
/// body, as its message.
pub(super) fn response_error(status: i32, data: &str, fallback: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return None;
    }
    Some(
        api_error
            .and_then(|e| {
                e.as_str()
                    .map(str::to_string)
                    .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
            })
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| format!("{fallback} ({status})")),
    )
}

/// `normalizedRows`: the title and description with the bio symbols
/// replaced.
pub(super) fn normalize_event(event: &Value) -> Value {
    let mut event = event.clone();
    if let Value::Object(map) = &mut event {
        for key in ["title", "description"] {
            let text = replace_bio_symbols(map.get(key).and_then(Value::as_str).unwrap_or(""));
            map.insert(key.to_string(), Value::String(text));
        }
    }
    event
}

/// `weekStartsOn` (0 Sunday to 6 Saturday, 1 by default).
fn week_start(session: &Session) -> Weekday {
    match session
        .preferences
        .get("weekStartsOn")
        .and_then(Value::as_i64)
        .filter(|d| (0..7).contains(d))
        .unwrap_or(1)
    {
        0 => Weekday::Sun,
        2 => Weekday::Tue,
        3 => Weekday::Wed,
        4 => Weekday::Thu,
        5 => Weekday::Fri,
        6 => Weekday::Sat,
        _ => Weekday::Mon,
    }
}

impl GroupCalendarDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let today = today_key();
        let placeholder = t("dialog.group_calendar.search_placeholder", cx).to_string();
        let search = input_state(&placeholder, "", window, cx);
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        let mut dialog = Self {
            session,
            zone: vrcx_0_native_kit::dates::system_time_zone(),
            locale: calendar_locale_for_language(current_locale(cx)),
            selected: today.clone(),
            visible_month: month_date_from_key(&today),
            show_featured: false,
            view: View::Calendar,
            search,
            query: String::new(),
            events: Vec::new(),
            following: HashSet::new(),
            group_names: HashMap::new(),
            group_profiles: HashMap::new(),
            collapsed: HashSet::new(),
            loading: false,
            request: 0,
            rows: RowState::default(),
            discover: Discover::default(),
            timeline_scroll: ScrollHandle::new(),
            timeline_centered: false,
            timeline_zoom: 1.,
            timeline_glide: None,
            _subscriptions: subscriptions,
        };
        dialog.load_featured_setting(cx);
        dialog.load_calendar(cx);
        dialog
    }

    /// `configRepository.getBool('groupCalendarShowFeaturedEvents')`.
    fn load_featured_setting(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let value = backend
                .call(|h| h.config_bool(&vrcx_0_contracts::resolve_config_key(FEATURED_KEY), false))
                .await;
            if let Some(value) = value {
                let _ = this.update(cx, |d, cx| {
                    if d.show_featured != value {
                        d.show_featured = value;
                        d.load_calendar(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// `loadCalendar`: the visible month's snapshot.
    fn load_calendar(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.request += 1;
        let request = self.request;
        self.loading = true;
        cx.notify();
        let input = GroupCalendarInput {
            date: format_calendar_request_date(self.visible_month),
            include_featured: self.show_featured,
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.groups().calendar(input).await.map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                match result {
                    Ok(snapshot) => {
                        d.events = snapshot
                            .events
                            .into_iter()
                            .map(|e| e.into_value())
                            .filter(Value::is_object)
                            .map(|e| normalize_event(&e))
                            .collect();
                        d.following = snapshot.following_event_ids.into_iter().collect();
                        d.group_names.extend(snapshot.group_names);
                        d.group_profiles.extend(
                            snapshot
                                .group_profiles
                                .into_iter()
                                .map(|(id, profile)| (id, profile.into_value()))
                                .filter(|(_, profile)| profile.is_object()),
                        );
                    }
                    Err(message) => {
                        let fallback =
                            t("host.tools_dialogs.toast.failed_to_load_group_events", cx);
                        toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `toggleFeatured`.
    fn toggle_featured(&mut self, next: bool, cx: &mut Context<Self>) {
        self.show_featured = next;
        let session = self.session.clone();
        session.update(cx, |s, cx| {
            s.set_config(
                vec![(
                    FEATURED_KEY,
                    if next { "true" } else { "false" }.to_string(),
                )],
                cx,
            )
        });
        self.load_calendar(cx);
        cx.notify();
    }

    /// `toggleFollow`: `followGroupEvent`, then the follow set takes it.
    pub(super) fn toggle_follow(&mut self, event: Value, cx: &mut Context<Self>) {
        let group_id = event_group_id(&event);
        let id = event_id(&event);
        if group_id.is_empty() || id.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let next = !self.following.contains(&id);
        let call_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .follow_group_event(group_id, call_id, next)
                        .await
                        .map_err(|e| e.to_string())?;
                    match response_error(
                        response.status,
                        &response.data,
                        "VRChat tool request failed",
                    ) {
                        Some(e) => Err(e),
                        None => Ok(()),
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                match result {
                    Ok(()) => update_set_value(&mut d.following, &id, next),
                    Err(message) => {
                        let fallback = t(
                            "host.tools_dialogs.toast.failed_to_update_group_event_follow_state",
                            cx,
                        );
                        toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `selectDateKey`: the day, and its month when it differs.
    fn select_date_key(&mut self, key: &str, cx: &mut Context<Self>) {
        self.selected = key.to_string();
        self.timeline_centered = false;
        let month = month_date_from_key(key);
        if month != self.visible_month {
            self.visible_month = month;
            self.load_calendar(cx);
        }
        cx.notify();
    }

    /// `handleCalendarMonthChange`: the month, and the day when it leaves
    /// that month.
    fn change_month(&mut self, month: NaiveDate, cx: &mut Context<Self>) {
        let month = month.with_day(1).unwrap_or(month);
        let key = date_key(month);
        self.visible_month = month_date_from_key(&key);
        if month_date_from_key(&self.selected) != self.visible_month {
            self.selected = key;
        }
        self.load_calendar(cx);
        cx.notify();
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        match view {
            View::Discover => {
                self.discover = Discover::default();
                self.load_discover(false, cx);
            }
            View::Timeline => self.timeline_centered = false,
            _ => {}
        }
        cx.notify();
    }

    fn group_name(&self, group_id: &str) -> String {
        self.group_names
            .get(group_id)
            .filter(|n| !n.is_empty())
            .cloned()
            .unwrap_or_else(|| group_id.to_string())
    }
}

/// `Empty className="h-40 border-0 p-4"` with a title.
fn empty_events(title: impl Into<SharedString>) -> AnyElement {
    Empty::new(title).h(px(160.)).p(px(16.)).into_any_element()
}

/// A `ScrollArea` of `fraction` of the viewport's height.
fn scroll_area(id: &'static str, fraction: f32, window: &Window) -> ScrollArea {
    ScrollArea::new(id).h(px(css(window.viewport_size().height) * fraction))
}

/// `Field orientation="horizontal"`: a switch and its label.
pub(super) fn switch_field(
    id: &'static str,
    checked: bool,
    label: SharedString,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_change = Rc::new(on_change);
    let click = on_change.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(Switch::new(id, checked).on_change(move |v, w, cx| on_change(v, w, cx)))
        .child(
            div()
                .id(SharedString::from(format!("{id}-label")))
                .cursor_pointer()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::MEDIUM)
                .child(label)
                .on_click(move |_, window, cx| click(!checked, window, cx)),
        )
        .into_any_element()
}

impl Render for GroupCalendarDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();

        // `DialogHeader`.
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.group_calendar.header", cx)),
            )
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(if self.loading {
                        t("dialog.group_calendar.loading_events", cx)
                    } else {
                        t("dialog.group_calendar.description", cx)
                    }),
            );

        // The toolbar.
        let mut toolbar = div().flex().flex_wrap().items_center().gap(px(12.));
        if !matches!(self.view, View::Timeline | View::Discover) {
            toolbar = toolbar.child(self.month_nav(&this, cx));
        }
        if self.view != View::Discover {
            let featured_this = this.clone();
            let refresh_this = this.clone();
            toolbar = toolbar
                .child(switch_field(
                    "group-calendar-featured-events",
                    self.show_featured,
                    t("dialog.group_calendar.featured_events", cx),
                    move |checked, _, cx| {
                        featured_this.update(cx, |d, cx| d.toggle_featured(checked, cx));
                    },
                ))
                .child(
                    Button::new("group-calendar-refresh", t("common.actions.refresh", cx))
                        .variant(ButtonVariant::Outline)
                        .icon("refresh-cw")
                        .disabled(self.loading)
                        .on_click(move |_, _, cx| {
                            refresh_this.update(cx, |d, cx| d.load_calendar(cx));
                        }),
                );
        }
        let view_this = this.clone();
        toolbar = toolbar.child(
            div().ml_auto().child(
                ToggleGroup::new(
                    "group-calendar-views",
                    [
                        t("dialog.group_calendar.calendar_view", cx),
                        t("dialog.group_calendar.timeline_view", cx),
                        t("dialog.group_calendar.list_view", cx),
                        t("dialog.group_calendar.discover_view", cx),
                    ],
                )
                .variant(ToggleGroupVariant::Outline)
                .separators()
                .selected(VIEWS.iter().position(|v| *v == self.view))
                .on_select(move |ix, _, cx| {
                    if let Some(view) = VIEWS.get(ix).copied() {
                        view_this.update(cx, |d, cx| d.set_view(view, cx));
                    }
                }),
            ),
        );

        let body = match self.view {
            View::Discover => discover::view(self, &this, window, cx),
            View::Timeline => timeline::timeline(self, &this, window, cx),
            View::Calendar => self.calendar_view(&this, window, cx),
            View::List => self.list_view(&this, window, cx),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .child(toolbar)
            .child(body)
    }
}

impl GroupCalendarDialog {
    /// The month navigation: previous, the month, next and Today.
    fn month_nav(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let prefs = date_prefs(self.session.read(cx));
        let month = self.visible_month;
        let (prev_this, next_this, today_this) = (this.clone(), this.clone(), this.clone());
        let label = format_date_time(
            local_midnight_ms(month),
            &DateOptions::new()
                .year(Numeric::Numeric)
                .month(MonthStyle::Long),
            &prefs,
            None,
            "",
        );
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                Button::new("group-calendar-prev-month", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("chevron-left")
                    .title(t("dialog.group_calendar.previous_month", cx))
                    .on_click(move |_, _, cx| {
                        prev_this.update(cx, |d, cx| {
                            let prev = d.visible_month - Months::new(1);
                            d.change_month(prev, cx);
                        });
                    }),
            )
            .child(
                div()
                    .min_w(px(96.))
                    .flex()
                    .justify_center()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(text_features(&["tnum"]))
                    .child(label),
            )
            .child(
                Button::new("group-calendar-next-month", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("chevron-right")
                    .title(t("dialog.group_calendar.next_month", cx))
                    .on_click(move |_, _, cx| {
                        next_this.update(cx, |d, cx| {
                            let next = d.visible_month + Months::new(1);
                            d.change_month(next, cx);
                        });
                    }),
            )
            .child(
                Button::new("group-calendar-today", t("dialog.group_calendar.today", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        today_this.update(cx, |d, cx| d.select_date_key(&today_key(), cx));
                    }),
            )
            .into_any_element()
    }

    /// The `calendar` view: the selected day's events and the month grid.
    fn calendar_view(
        &mut self,
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let prefs = date_prefs(self.session.read(cx));
        let events_by_date = build_events_by_date(&self.events, &self.zone);
        let day_events = events_by_date
            .get(&self.selected)
            .cloned()
            .unwrap_or_default();
        let now = now_ms();
        let heading = format_date_time(
            local_midnight_ms(date_key_to_local_date(&self.selected)),
            &DateOptions::new()
                .month(MonthStyle::Long)
                .day(Numeric::Numeric)
                .weekday(TextStyle::Long),
            &prefs,
            None,
            "",
        );
        let list: AnyElement = if day_events.is_empty() {
            empty_events(t("dialog.group_calendar.no_events", cx))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pr(px(12.))
                .children(day_events.iter().map(|event| {
                    let group_id = event_group_id(event);
                    let open: OnOpen = {
                        let (id, name) = (group_id.clone(), self.group_name(&group_id));
                        Rc::new(move |window, cx| {
                            actions::open_group((id.clone(), name.clone()), window, cx)
                        })
                    };
                    event_row(
                        self,
                        this,
                        RowProps {
                            key: format!("day:{}", event_id(event)),
                            events: std::slice::from_ref(event),
                            group_name: self.group_name(&group_id),
                            group_profile: self.group_profiles.get(&group_id).cloned(),
                            variant: Variant::Day,
                            on_open: Some(open),
                        },
                        now,
                        cx,
                    )
                }))
                .into_any_element()
        };
        let left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(4.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(p.get("muted-foreground"))
                            .font_features(text_features(&["tnum"]))
                            .child(t_with(
                                "dialog.group_calendar.events_count_short",
                                &[("count", day_events.len().to_string())],
                                cx,
                            )),
                    ),
            )
            .child(scroll_area("group-calendar-day", 0.48, window).child(list));
        let grid = self.month_grid(this, &events_by_date, window, cx);
        let wide = css(window.viewport_size().width) >= 1024.;
        div()
            .flex()
            .when(!wide, |el| el.flex_col())
            .gap(px(24.))
            .child(left)
            .child(div().flex_none().self_start().mx_auto().child(grid))
            .into_any_element()
    }

    /// `Calendar` with `GroupCalendarDayButton`: weekday names and a grid
    /// of days with an event count (dots, the followed ones in `askme`).
    fn month_grid(
        &self,
        this: &Entity<Self>,
        events_by_date: &HashMap<String, Vec<Value>>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let wide = css(window.viewport_size().width) >= 640.;
        let (cell, gap, pad, day_pad) = if wide {
            (48., 4., 12., 8.)
        } else {
            (40., 2., 8., 6.)
        };
        let start = week_start(self.session.read(cx));
        let followed = build_followed_count_by_date(&self.events, &self.following, &self.zone);
        let first = self.visible_month;
        let lead = u64::from(first.weekday().days_since(start));
        let grid_start = first - Days::new(lead);
        let days_in_month = u64::from((first + Months::new(1) - Days::new(1)).day());
        let weeks = (lead + days_in_month).div_ceil(7);
        let today = chrono::Local::now().date_naive();
        let selected = date_key_to_local_date(&self.selected);

        let mut weekday = start;
        let mut names = Vec::new();
        for _ in 0..7 {
            names.push(weekday_name(weekday, self.locale));
            weekday = weekday.succ();
        }
        let weekdays = div()
            .flex()
            .gap(px(gap))
            .children(names.into_iter().map(|name| {
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .rounded(radius_md())
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.alpha("muted-foreground", 70.))
                    .child(name)
            }));
        let mut rows = Vec::new();
        for week in 0..weeks {
            let mut days = Vec::new();
            for dow in 0..7 {
                let date = grid_start + Days::new(week * 7 + dow);
                let outside = date.month() != first.month() || date.year() != first.year();
                days.push(day_cell(
                    this,
                    date,
                    (outside, date == today, date == selected),
                    events_by_date,
                    &followed,
                    (cell, day_pad),
                    &p,
                ));
            }
            rows.push(
                div()
                    .flex()
                    .mt(px(4.))
                    .gap(px(gap))
                    .children(days)
                    .into_any_element(),
            );
        }
        div()
            .w(px(7. * cell + 6. * gap + 2. * pad))
            .p(px(pad))
            .rounded(radius_lg())
            .flex()
            .flex_col()
            .child(weekdays)
            .children(rows)
            .into_any_element()
    }

    /// The `list` view: a search and the month's events by group.
    fn list_view(
        &mut self,
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let endpoint = self.session.read(cx).endpoint.clone();
        let groups = events_by_group(&self.events, &self.group_names, &self.query);
        let now = now_ms();
        let columns = if css(window.viewport_size().width) >= 768. {
            2
        } else {
            1
        };
        let content: AnyElement = if groups.is_empty() {
            empty_events(if self.query.is_empty() {
                t("dialog.group_calendar.search_no_this_month", cx)
            } else {
                t("dialog.group_calendar.search_no_matching", cx)
            })
        } else {
            div()
                .flex()
                .flex_col()
                .children(groups.iter().map(|(group_id, name, series)| {
                    let collapsed = self.collapsed.contains(group_id);
                    let icon_url = image_url(
                        s(self.group_profiles.get(group_id), "iconUrl"),
                        64,
                        &endpoint,
                    );
                    let toggle_this = this.clone();
                    let toggle_id = group_id.clone();
                    let header = div()
                        .id(SharedString::from(format!(
                            "group-calendar-group-{group_id}"
                        )))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(32.))
                        .px(px(4.))
                        .rounded(radius_lg())
                        .cursor_pointer()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.bg(p.get("accent")))
                        .child(icon(
                            if collapsed {
                                "chevron-right"
                            } else {
                                "chevron-down"
                            },
                            16.,
                            p.get("foreground"),
                        ))
                        .when(!icon_url.is_empty(), |el| {
                            el.child(
                                div()
                                    .size(px(20.))
                                    .flex_none()
                                    .overflow_hidden()
                                    .rounded(px(4.))
                                    .child(
                                        RemoteImage::new(icon_url.clone())
                                            .size_hint(20.)
                                            .rounded(4.),
                                    ),
                            )
                        })
                        .child(div().min_w_0().truncate().child(name.clone()))
                        .on_click(move |_, _, cx| {
                            let id = toggle_id.clone();
                            toggle_this.update(cx, |d, cx| {
                                if !d.collapsed.remove(&id) {
                                    d.collapsed.insert(id);
                                }
                                cx.notify();
                            });
                        });
                    let cards: Vec<AnyElement> = if collapsed {
                        Vec::new()
                    } else {
                        series
                            .iter()
                            .map(|(series_key, events)| {
                                let open: OnOpen = {
                                    let (id, name) = (group_id.clone(), name.clone());
                                    Rc::new(move |window, cx| {
                                        actions::open_group((id.clone(), name.clone()), window, cx)
                                    })
                                };
                                div()
                                    .min_w_0()
                                    .child(event_row(
                                        self,
                                        this,
                                        RowProps {
                                            key: format!("list:{series_key}"),
                                            events,
                                            group_name: name.clone(),
                                            group_profile: self
                                                .group_profiles
                                                .get(group_id)
                                                .cloned(),
                                            variant: Variant::Series,
                                            on_open: Some(open),
                                        },
                                        now,
                                        cx,
                                    ))
                                    .into_any_element()
                            })
                            .collect()
                    };
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pr(px(12.))
                        .mb(px(24.))
                        .child(header)
                        .when(!collapsed, |el| {
                            el.child(div().grid().grid_cols(columns).gap(px(8.)).children(cards))
                        })
                }))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(text_input(&self.search, None, false, window, cx))
            .child(scroll_area("group-calendar-list", 0.55, window).child(content))
            .into_any_element()
    }
}

/// `GroupCalendarDayButton`.
fn day_cell(
    this: &Entity<GroupCalendarDialog>,
    date: NaiveDate,
    (outside, is_today, is_selected): (bool, bool, bool),
    events_by_date: &HashMap<String, Vec<Value>>,
    followed: &HashMap<String, usize>,
    (cell, pad): (f32, f32),
    p: &Palette,
) -> AnyElement {
    let key = date_key(date);
    let count = if outside {
        0
    } else {
        events_by_date.get(&key).map_or(0, Vec::len)
    };
    let followed_count = if outside {
        0
    } else {
        followed.get(&key).copied().unwrap_or(0)
    };
    let muted = p.get("muted-foreground");
    let askme = p.get("status-askme");
    let dots = (0..count.min(MAX_DAY_DOTS)).map(|i| {
        div()
            .size(px(4.))
            .rounded_full()
            .bg(if i < followed_count { askme } else { muted })
    });
    let extra = (count > MAX_DAY_DOTS).then(|| {
        div()
            .text_size(px(10.))
            .line_height(px(10.))
            .text_color(muted)
            .font_features(text_features(&["tnum"]))
            .child(format!("+{}", count - MAX_DAY_DOTS))
    });
    let number = div()
        .flex()
        .h(px(20.))
        .w_full()
        .items_center()
        .justify_center()
        .text_size(px(if cell > 40. { 15. } else { text::SM }))
        .line_height(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .font_features(text_features(&["tnum"]))
        .when(outside, |el| {
            el.text_color(p.alpha("muted-foreground", 50.))
        })
        .child(date.day().to_string());
    let this = this.clone();
    let click_key = key.clone();
    let hover = p.get("state-hover-surface");
    div()
        .id(SharedString::from(format!("group-calendar-day-{key}")))
        .flex()
        .flex_col()
        .flex_1()
        .h(px(cell))
        .min_h(px(cell))
        .items_center()
        .justify_between()
        .gap(px(2.))
        .p(px(pad))
        .rounded(radius_md())
        .cursor_pointer()
        .text_color(p.get("foreground"))
        .when(is_today || is_selected, |el| el.bg(p.alpha("accent", 30.)))
        .when(!(is_today || is_selected), |el| {
            el.hover(move |s| s.bg(hover))
        })
        .when(is_selected, |el| {
            el.shadow(vec![BoxShadow {
                color: p.alpha("muted-foreground", 60.),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
                inset: false,
            }])
        })
        .child(number)
        .child(
            div()
                .flex()
                .h(px(8.))
                .w_full()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .children(dots)
                .children(extra),
        )
        .on_click(move |_, _, cx| {
            this.update(cx, |d, cx| d.select_date_key(&click_key, cx));
        })
        .into_any_element()
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let session = session.clone();
    let state = cx.new(|cx| GroupCalendarDialog::new(session, window, cx));
    crate::dialogs::host::open(
        DIALOG_ID,
        state,
        crate::dialogs::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        }),
        window,
        cx,
    );
}
