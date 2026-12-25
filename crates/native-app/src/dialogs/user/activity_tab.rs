//! The user dialog's Activity tab: `UserActivityPanel`
//! (`UserActivityPanelImpl`) with `useUserActivityPanelController`, the
//! heatmap (`HeatmapChart`, `UserActivityPanelParts`) and the overlap
//! section (`UserActivityOverlapSection`).
//!
//! The data is `userActivityViewService`: `appActivityView` and
//! `appActivityOverlapView` on the local database. The heatmap is drawn as
//! a grid of cells (ECharts has no counterpart here), with the web's
//! scales, empty colour, axis labels and tooltip.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Hsla, MouseButton, SharedString,
    Window,
};
use serde_json::{json, Value};
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_native_kit::components::{
    spinner_sized, Button, ButtonSize, ButtonVariant, Switch, SwitchSize,
};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, theme};

use super::UserDialog;
use crate::entity::actions::{error_text, toast, toast_at};
use crate::revisions::{Seen, Topic};
use crate::session::Session;
use vrcx_0_native_kit::dates::now_ms;

/// A right-click handler.
type ContextFn = Rc<dyn Fn(&mut App)>;

const PERIOD_KEY: &str = "activityFriendPeriodDays";
const EXCLUDE_ENABLED_KEY: &str = "overlapExcludeEnabled";
const EXCLUDE_START_KEY: &str = "overlapExcludeStart";
const EXCLUDE_END_KEY: &str = "overlapExcludeEnd";
const FAILED_TO_LOAD_KEY: &str = "dialog.user.activity.failed_to_load";
/// `OVERLAP_LOADING_DELAY_MS`.
const OVERLAP_LOADING_DELAY_MS: u64 = 120;
/// `ACTIVITY_PERIODS`, in the order the select lists them.
const PERIOD_ORDER: [&str; 6] = ["all", "365", "180", "90", "30", "7"];
/// `DEFAULT_HEIGHT`, `GRID_LEFT`, `GRID_RIGHT`, `GRID_TOP`, `GRID_BOTTOM`.
const CHART_HEIGHT: f32 = 240.;
const GRID_LEFT: f32 = 42.;
const GRID_RIGHT: f32 = 16.;
const GRID_TOP: f32 = 6.;
const GRID_BOTTOM: f32 = 32.;

/// The tab views the dialog keeps while it is open (the web keeps the tab
/// data at dialog level, so a tab does not reload, or forget its search and
/// sort, when it is shown again).
#[derive(Default)]
pub struct TabViews {
    pub(super) activity: Option<Entity<ActivityTab>>,
    pub(super) mutual: Option<Entity<super::mutual_tab::MutualTab>>,
    pub(super) worlds: Option<Entity<super::worlds_tab::WorldsTab>>,
    pub(super) favorite_worlds: Option<Entity<super::favorite_worlds_tab::FavoriteWorldsTab>>,
    pub(super) groups: Option<Entity<super::groups_tab::GroupsTab>>,
    pub(super) avatars: Option<Entity<super::avatars_tab::AvatarsTab>>,
}

/// The tab's panel (`EntityDialogTabContent`).
pub(super) fn activity_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let view = match d.tab_views.activity.clone() {
        Some(view) => view,
        None => {
            let (session, user_id) = (d.session.clone(), d.user_id.clone());
            let view = cx.new(|cx| ActivityTab::new(session, user_id, cx));
            d.tab_views.activity = Some(view.clone());
            view
        }
    };
    vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content("user-dialog-activity", window, cx)
        .child(view)
        .into_any_element()
}

/// `normalizeActivityPeriod`.
fn normalize_period(period: &str) -> String {
    if PERIOD_ORDER.contains(&period) {
        period.to_string()
    } else {
        "30".into()
    }
}

/// `getRangeDays`.
fn range_days(period: &str) -> i64 {
    if period == "all" {
        return 0;
    }
    period.trim().parse().unwrap_or(30)
}

/// `utcOffsetMinutes`.
fn utc_offset_minutes() -> i64 {
    use chrono::Offset;
    i64::from(chrono::Local::now().offset().fix().local_minus_utc()) / 60
}

/// `hourLabel`.
fn hour_label(hour: i64) -> String {
    format!("{hour:02}:00")
}

/// `USER_ACTIVITY_HOUR_LABELS`.
fn hour_labels() -> Vec<String> {
    (0..24).map(hour_label).collect()
}

/// `normalizeNumberArray`.
fn numbers(value: Option<&Value>) -> Vec<f64> {
    value
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|v| v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.))
                .collect()
        })
        .unwrap_or_default()
}

fn int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// `ActivityHeatmapData`.
#[derive(Clone, Debug, Default)]
struct Heat {
    raw: Vec<f64>,
    normalized: Vec<f64>,
}

impl Heat {
    fn from(view: &Value) -> Self {
        Self {
            raw: numbers(view.get("rawBuckets")),
            normalized: numbers(view.get("normalizedBuckets")),
        }
    }
}

pub struct ActivityTab {
    session: Entity<Session>,
    user_id: String,
    /// `activityRequestIdRef`, `overlapRequestIdRef`.
    generation: u64,
    overlap_generation: u64,
    loading: bool,
    error: String,
    period: String,
    has_any_data: bool,
    filtered_event_count: i64,
    peak_day: String,
    peak_time: String,
    main: Heat,
    overlap_loading: bool,
    overlap_loading_visible: bool,
    has_overlap_data: bool,
    overlap_percent: i64,
    best_overlap_time: String,
    overlap: Heat,
    exclude_enabled: bool,
    exclude_start: String,
    exclude_end: String,
    /// `easterEggTimerRef`: the heatmap hint was shown less than 5s ago.
    egg_until: Option<Instant>,
    /// Game log records deleted or imported elsewhere.
    game_log_seen: Seen,
}

/// What an overlap request needs besides the user ids.
#[derive(Clone)]
struct OverlapQuery {
    range: i64,
    force: bool,
    exclude: bool,
    start: String,
    end: String,
}

impl ActivityTab {
    fn new(session: Entity<Session>, user_id: String, cx: &mut Context<Self>) -> Self {
        let mut tab = Self {
            session,
            user_id,
            generation: 0,
            overlap_generation: 0,
            loading: false,
            error: String::new(),
            period: "30".into(),
            has_any_data: false,
            filtered_event_count: 0,
            peak_day: String::new(),
            peak_time: String::new(),
            main: Heat::default(),
            overlap_loading: false,
            overlap_loading_visible: false,
            has_overlap_data: false,
            overlap_percent: 0,
            best_overlap_time: String::new(),
            overlap: Heat::default(),
            exclude_enabled: false,
            exclude_start: "1".into(),
            exclude_end: "6".into(),
            egg_until: None,
            game_log_seen: Seen::new(Topic::GameLog),
        };
        tab.initialize(cx);
        tab
    }

    fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    /// `initializeActivity`: the saved period and overlap exclusion, then
    /// the data.
    fn initialize(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.generation += 1;
        let base = self.generation;
        cx.spawn(async move |this, cx| {
            let settings = backend
                .call(|h| {
                    (
                        h.config_string(PERIOD_KEY, "30"),
                        h.config_bool(EXCLUDE_ENABLED_KEY, false),
                        h.config_string(EXCLUDE_START_KEY, "1"),
                        h.config_string(EXCLUDE_END_KEY, "6"),
                    )
                })
                .await;
            let Some((period, enabled, start, end)) = settings else {
                return;
            };
            let _ = this.update(cx, |t, cx| {
                if t.generation != base {
                    return;
                }
                t.period = normalize_period(&period);
                t.exclude_enabled = enabled;
                t.exclude_start = start;
                t.exclude_end = end;
                t.refresh_data(false, cx);
            });
        })
        .detach();
    }

    /// `finishOverlapLoading`.
    fn finish_overlap_loading(&mut self, request: u64) {
        if request != self.overlap_generation {
            return;
        }
        self.overlap_loading = false;
        self.overlap_loading_visible = false;
    }

    /// `beginOverlapLoading`: the spinner shows after a short delay.
    fn begin_overlap_loading(&mut self, request: u64, cx: &mut Context<Self>) {
        self.overlap_loading = true;
        self.overlap_loading_visible = false;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(OVERLAP_LOADING_DELAY_MS))
                .await;
            let _ = this.update(cx, |t, cx| {
                if t.overlap_generation == request && t.overlap_loading {
                    t.overlap_loading_visible = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn write_config(&self, entries: Vec<(&'static str, String)>, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let entries: Vec<ConfigWriteEntry> = entries
            .into_iter()
            .map(|(key, value)| ConfigWriteEntry {
                key: resolve_config_key(key),
                value,
            })
            .collect();
        cx.background_spawn(async move {
            if let Some(Err(error)) = backend.call(move |h| h.config_set_values(entries)).await {
                tracing::warn!("config write failed: {error}");
            }
        })
        .detach();
    }

    /// The overlap request's inputs from the tab's current settings.
    fn overlap_query(&self, force: bool) -> OverlapQuery {
        OverlapQuery {
            range: range_days(&self.period),
            force,
            exclude: self.exclude_enabled,
            start: self.exclude_start.clone(),
            end: self.exclude_end.clone(),
        }
    }

    /// `loadActivityView` through the local database.
    fn activity_request(
        &self,
        range: i64,
        force: bool,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Result<Value, String>>> {
        let backend = self.session.read(cx).backend.clone()?;
        let owner = self.current_user_id(cx);
        let input = json!({
            "ownerUserId": if owner.is_empty() { self.user_id.clone() } else { owner },
            "targetUserId": self.user_id,
            "isSelf": false,
            "rangeDays": range,
            "utcOffsetMinutes": utc_offset_minutes(),
            "nowMs": now_ms(),
            "forceRefresh": force,
        });
        Some(async move {
            backend
                .call(move |h| {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let out = h
                        .local_data()
                        .activity_view(input)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(out).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()))
        })
    }

    /// `loadOverlapView` through the local database.
    fn overlap_request(
        &self,
        query: &OverlapQuery,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Result<Value, String>>> {
        let backend = self.session.read(cx).backend.clone()?;
        let current = self.current_user_id(cx);
        let hour = |value: &str| value.trim().parse::<i32>().ok();
        let input = json!({
            "ownerUserId": current,
            "currentUserId": current,
            "targetUserId": self.user_id,
            "rangeDays": query.range,
            "utcOffsetMinutes": utc_offset_minutes(),
            "nowMs": now_ms(),
            "forceRefresh": query.force,
            "excludeStartHour": if query.exclude { hour(&query.start) } else { None },
            "excludeEndHour": if query.exclude { hour(&query.end) } else { None },
        });
        Some(async move {
            backend
                .call(move |h| {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let out = h
                        .local_data()
                        .activity_overlap_view(input)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(out).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()))
        })
    }

    /// `applyOverlapView`, with `formatBestOverlapTime`.
    fn apply_overlap_view(&mut self, view: &Value, cx: &App) {
        self.has_overlap_data = view
            .get("hasOverlapData")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.overlap_percent = int(view, "overlapPercent");
        let day = int(view, "bestDayIndex");
        let (start, end) = (int(view, "bestHourStart"), int(view, "bestHourEnd"));
        let label = day_label(day, cx);
        self.best_overlap_time = if label.is_empty() || start < 0 || end <= start {
            String::new()
        } else {
            format!("{label}, {}-{}", hour_label(start), hour_label(end))
        };
        self.overlap = Heat::from(view);
    }

    /// `refreshData`.
    fn refresh_data(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.user_id.is_empty() {
            return;
        }
        self.generation += 1;
        let request = self.generation;
        self.overlap_generation += 1;
        let overlap_request = self.overlap_generation;
        let range = range_days(&self.period);
        self.loading = true;
        self.error.clear();
        cx.notify();
        let query = self.overlap_query(force);
        let Some(activity) = self.activity_request(range, force, cx) else {
            self.end(request, overlap_request);
            return;
        };
        let overlap = self.overlap_request(&query, cx);
        cx.spawn(async move |this, cx| {
            let result = activity.await;
            let proceed = this
                .update(cx, |t, cx| {
                    t.apply_activity(request, overlap_request, result, cx)
                })
                .unwrap_or(false);
            if !proceed {
                return;
            }
            let Some(overlap) = overlap else {
                let _ = this.update(cx, |t, cx| {
                    t.end(request, overlap_request);
                    cx.notify();
                });
                return;
            };
            let result = overlap.await;
            let _ = this.update(cx, |t, cx| {
                if t.generation == request {
                    match result {
                        Ok(view) => t.apply_overlap_view(&view, cx),
                        Err(e) => {
                            let message = error_text(&e, FAILED_TO_LOAD_KEY, cx);
                            t.error = message.clone();
                            toast(ToastKind::Error, message, cx);
                        }
                    }
                }
                t.end(request, overlap_request);
                cx.notify();
            });
        })
        .detach();
    }

    /// The `finally` of `refreshData`.
    fn end(&mut self, request: u64, overlap_request: u64) {
        if request == self.generation {
            self.loading = false;
        }
        self.finish_overlap_loading(overlap_request);
    }

    /// The activity view's result; whether the overlap view follows.
    fn apply_activity(
        &mut self,
        request: u64,
        overlap_request: u64,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if request != self.generation {
            self.end(request, overlap_request);
            return false;
        }
        let proceed = match result {
            Ok(view) => {
                self.has_any_data = view
                    .get("hasAnyData")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.filtered_event_count = int(&view, "filteredEventCount");
                self.peak_day = day_label(int(&view, "peakDayIndex"), cx);
                let (start, end) = (int(&view, "peakHourStart"), int(&view, "peakHourEnd"));
                // `formatPeakTime`.
                self.peak_time = if start < 0 || end <= start {
                    String::new()
                } else if end - start == 1 {
                    hour_label(start)
                } else {
                    format!("{}-{}", hour_label(start), hour_label(end))
                };
                self.main = Heat::from(&view);
                if !self.has_any_data {
                    self.has_overlap_data = false;
                    self.overlap = Heat::default();
                    false
                } else if self.current_user_id(cx).is_empty() {
                    self.has_overlap_data = false;
                    false
                } else {
                    self.begin_overlap_loading(overlap_request, cx);
                    true
                }
            }
            Err(e) => {
                let message = error_text(&e, FAILED_TO_LOAD_KEY, cx);
                self.error = message.clone();
                toast(ToastKind::Error, message, cx);
                false
            }
        };
        if !proceed {
            self.end(request, overlap_request);
        }
        cx.notify();
        proceed
    }

    /// `refreshOverlapOnly`.
    fn refresh_overlap_only(&mut self, cx: &mut Context<Self>) {
        if !self.has_any_data || self.current_user_id(cx).is_empty() || self.user_id.is_empty() {
            return;
        }
        self.overlap_generation += 1;
        let request = self.overlap_generation;
        self.begin_overlap_loading(request, cx);
        cx.notify();
        let query = self.overlap_query(false);
        let Some(overlap) = self.overlap_request(&query, cx) else {
            self.finish_overlap_loading(request);
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = overlap.await;
            let _ = this.update(cx, |t, cx| {
                if t.overlap_generation == request {
                    match result {
                        Ok(view) => t.apply_overlap_view(&view, cx),
                        Err(e) => {
                            let message = error_text(&e, FAILED_TO_LOAD_KEY, cx);
                            toast(ToastKind::Error, message, cx);
                        }
                    }
                }
                t.finish_overlap_loading(request);
                cx.notify();
            });
        })
        .detach();
    }

    /// `changePeriod`.
    fn change_period(&mut self, value: &str, cx: &mut Context<Self>) {
        self.period = normalize_period(value);
        self.write_config(vec![(PERIOD_KEY, self.period.clone())], cx);
        self.refresh_data(false, cx);
    }

    /// `changeExcludeHours`.
    fn change_exclude_hours(&mut self, value: bool, cx: &mut Context<Self>) {
        self.exclude_enabled = value;
        self.write_config(
            vec![(
                EXCLUDE_ENABLED_KEY,
                if value { "true" } else { "false" }.into(),
            )],
            cx,
        );
        self.refresh_overlap_only(cx);
    }

    /// `changeExcludeRange`.
    fn change_exclude_range(&mut self, start: bool, value: String, cx: &mut Context<Self>) {
        if start {
            self.exclude_start = value;
        } else {
            self.exclude_end = value;
        }
        self.write_config(
            vec![
                (EXCLUDE_START_KEY, self.exclude_start.clone()),
                (EXCLUDE_END_KEY, self.exclude_end.clone()),
            ],
            cx,
        );
        self.refresh_overlap_only(cx);
    }
}

/// `dayLabel(dayLabels, index)`: `dialog.user.activity.days.*`, Sunday first.
fn day_label(index: i64, cx: &App) -> String {
    day_labels(cx)
        .get(usize::try_from(index).unwrap_or(usize::MAX))
        .cloned()
        .unwrap_or_default()
}

fn day_labels(cx: &App) -> Vec<String> {
    ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
        .iter()
        .map(|d| t(&format!("dialog.user.activity.days.{d}"), cx).to_string())
        .collect()
}

// ------------------------------------------------------------ Heatmap

/// `hsl(h, s%, l%)`.
fn hsl(h: f32, s: f32, l: f32) -> Hsla {
    gpui::hsla(h / 360., s / 100., l / 100., 1.)
}

/// `activityScaleColors`.
fn activity_scale(dark: bool) -> [Hsla; 5] {
    if dark {
        [
            hsl(160., 40., 24.),
            hsl(150., 48., 32.),
            hsl(142., 55., 38.),
            hsl(142., 65., 46.),
            hsl(142., 80., 55.),
        ]
    } else {
        [
            hsl(160., 40., 82.),
            hsl(155., 45., 68.),
            hsl(142., 55., 55.),
            hsl(142., 65., 40.),
            hsl(142., 76., 30.),
        ]
    }
}

/// `overlapScaleColors`.
fn overlap_scale(dark: bool) -> [Hsla; 5] {
    if dark {
        [
            hsl(260., 30., 26.),
            hsl(260., 42., 36.),
            hsl(260., 50., 45.),
            hsl(260., 60., 54.),
            hsl(260., 70., 62.),
        ]
    } else {
        [
            hsl(260., 35., 85.),
            hsl(260., 42., 70.),
            hsl(260., 48., 58.),
            hsl(260., 55., 48.),
            hsl(260., 60., 38.),
        ]
    }
}

/// `emptyColor`.
fn empty_color(dark: bool) -> Hsla {
    if dark {
        hsl(220., 15., 12.)
    } else {
        hsl(210., 30., 95.)
    }
}

/// `HeatmapChart`'s `visualMap` pieces.
fn piece_color(value: f64, empty: Hsla, scale: &[Hsla; 5]) -> Hsla {
    if value <= 0. {
        empty
    } else if value <= 0.2 {
        scale[0]
    } else if value <= 0.4 {
        scale[1]
    } else if value <= 0.6 {
        scale[2]
    } else if value <= 0.8 {
        scale[3]
    } else {
        scale[4]
    }
}

/// `HeatmapChart`: 24 hours by 7 days (the week starting on
/// `week_starts_on`), a tooltip per cell, the y axis' day names and an x
/// label every third hour. Right-clicking calls `on_context`.
#[allow(clippy::too_many_arguments)]
fn heatmap(
    id: &'static str,
    heat: &Heat,
    display_days: &[String],
    week_starts_on: usize,
    dark: bool,
    scale: [Hsla; 5],
    unit: &str,
    on_context: Option<ContextFn>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let empty = empty_color(dark);
    let hours = hour_labels();
    let mut chart = div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w_0()
        .w_full()
        .h(px(CHART_HEIGHT))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
            if let Some(f) = &on_context {
                f(cx);
            }
        });
    if heat.normalized.is_empty() {
        return chart.into_any_element();
    }
    let mut plot = div().flex().flex_col().flex_1().min_h_0();
    let rows = display_days.len().clamp(1, 7);
    let cell_height = (CHART_HEIGHT - GRID_TOP - GRID_BOTTOM) / rows as f32;
    for (display, day_name) in display_days.iter().enumerate().take(7) {
        let original = (display + week_starts_on) % 7;
        let mut row = div().flex().flex_1().min_h_0().items_center().child(
            div()
                .flex_none()
                .w(px(GRID_LEFT))
                .pr(px(8.))
                .flex()
                .justify_end()
                .text_size(px(11.))
                .text_color(muted)
                .child(day_name.clone()),
        );
        let mut cells = div().flex().flex_1().h_full().min_w_0().mr(px(GRID_RIGHT));
        for (hour, hour_name) in hours.iter().enumerate() {
            let slot = original * 24 + hour;
            let value = heat.normalized.get(slot).copied().unwrap_or(0.);
            let minutes = heat.raw.get(slot).copied().unwrap_or(0.).round() as i64;
            // The tooltip's wrapper has no height for `h_full` to resolve.
            let cell = div().w_full().h(px(cell_height)).p(px(0.75)).child(
                div()
                    .size_full()
                    .rounded(px(2.))
                    .bg(piece_color(value, empty, &scale))
                    .hover(|s| s.opacity(0.92)),
            );
            // The column is flexed here: the tooltip's wrapper takes no styles.
            cells = cells.child(div().flex_1().min_w_0().child(hint_tooltip(
                (id, display * 24 + hour),
                cell,
                format!("{day_name} {hour_name}\n{minutes} {unit}"),
            )));
        }
        row = row.child(cells);
        plot = plot.child(row);
    }
    let mut axis = div()
        .flex_none()
        .flex()
        .h(px(GRID_BOTTOM))
        .pt(px(8.))
        .ml(px(GRID_LEFT))
        .mr(px(GRID_RIGHT));
    for (hour, name) in hours.iter().enumerate() {
        axis = axis.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .text_size(px(10.))
                .text_color(muted)
                .when(hour % 3 == 0, |el| {
                    el.child(div().flex_none().whitespace_nowrap().child(name.clone()))
                }),
        );
    }
    chart = chart
        .child(div().flex_none().h(px(GRID_TOP)))
        .child(plot)
        .child(axis);
    chart.into_any_element()
}

// ------------------------------------------------------------ View

/// The period / hour select: [`Select`], disabled (`disabled:opacity-50`)
/// when `disabled`.
pub(super) fn select_control(
    id: &'static str,
    options: Vec<SharedString>,
    selected: usize,
    width: f32,
    small: bool,
    disabled: bool,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut select = Select::new(id, options, selected, width)
        .disabled(disabled)
        .on_change(on_change);
    if small {
        select = select.small();
    }
    select.into_any_element()
}

impl ActivityTab {
    /// `onActivityChartRightClick` / `onOverlapChartRightClick`.
    fn context_handlers(&self, cx: &mut Context<Self>) -> (ContextFn, ContextFn) {
        let this = cx.entity();
        let activity: ContextFn = {
            let this = this.clone();
            let hint = t("dialog.user.activity.chart_hint", cx);
            Rc::new(move |cx| {
                // `position: 'bottom-center'`.
                toast_at(
                    ToastKind::Plain,
                    hint.clone(),
                    vrcx_0_native_kit::panels::ToastPosition::BottomCenter,
                    cx,
                );
                this.update(cx, |t, _| {
                    t.egg_until = Some(Instant::now() + Duration::from_secs(5));
                });
            })
        };
        let overlap: ContextFn = {
            let reply = t("dialog.user.activity.chart_hint_reply", cx);
            Rc::new(move |cx| {
                let active = this
                    .read(cx)
                    .egg_until
                    .is_some_and(|until| Instant::now() < until);
                if active {
                    toast_at(
                        ToastKind::Plain,
                        reply.clone(),
                        vrcx_0_native_kit::panels::ToastPosition::BottomCenter,
                        cx,
                    );
                }
            })
        };
        (activity, overlap)
    }

    /// The refresh button, the event count and the period select.
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let refresh = {
            let this = this.clone();
            Button::new("user-activity-refresh", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("refresh-cw")
                .loading(self.loading)
                .disabled(self.loading)
                .on_click(move |_, _, cx| {
                    this.update(cx, |t, cx| t.refresh_data(true, cx));
                })
        };
        let refresh = hint_tooltip(
            "user-activity-refresh-tip",
            div().rounded_full().child(refresh),
            t("dialog.user.activity.refresh_hint", cx),
        );
        let options: Vec<SharedString> = PERIOD_ORDER
            .iter()
            .map(|period| t(&format!("dialog.user.activity.period_{period}"), cx))
            .collect();
        let selected = PERIOD_ORDER
            .iter()
            .position(|period| *period == self.period)
            .unwrap_or(4);
        let period = select_control(
            "user-activity-period",
            options,
            selected,
            160.,
            true,
            self.loading,
            move |index, _, cx| {
                let value = PERIOD_ORDER.get(index).copied().unwrap_or("30");
                this.update(cx, |t, cx| t.change_period(value, cx));
            },
        );
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(refresh)
                    .when(self.filtered_event_count > 0, |el| {
                        el.child(
                            div()
                                .ml(px(4.))
                                .text_size(px(14.))
                                .text_color(p.get("accent-foreground"))
                                .child(t_count(
                                    "dialog.user.activity.total_events",
                                    self.filtered_event_count,
                                    &[("count", self.filtered_event_count.to_string())],
                                    cx,
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(p.get("muted-foreground"))
                            .child(t("dialog.user.activity.period", cx)),
                    )
                    .child(period),
            )
            .into_any_element()
    }

    /// `UserActivityOverlapSection`.
    fn overlap_section(
        &self,
        display_days: &[String],
        week_starts_on: usize,
        dark: bool,
        on_context: ContextFn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let muted = p.get("muted-foreground");
        let hour_options: Vec<SharedString> = hour_labels().into_iter().map(Into::into).collect();
        let hour_index = |value: &str| value.trim().parse::<usize>().unwrap_or(0).min(23);

        let mut header_right = None;
        if self.has_overlap_data {
            let on_toggle = this.clone();
            let on_start = this.clone();
            let on_end = this;
            header_right = Some(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        Switch::new("user-activity-exclude", self.exclude_enabled)
                            .size(SwitchSize::Sm)
                            .on_change(move |value, _, cx| {
                                on_toggle.update(cx, |t, cx| t.change_exclude_hours(value, cx));
                            }),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(14.))
                            .text_color(muted)
                            .child(t("dialog.user.activity.overlap.exclude_hours", cx)),
                    )
                    .child(select_control(
                        "user-activity-exclude-start",
                        hour_options.clone(),
                        hour_index(&self.exclude_start),
                        78.,
                        true,
                        false,
                        move |index, _, cx| {
                            on_start.update(cx, |t, cx| {
                                t.change_exclude_range(true, index.to_string(), cx)
                            });
                        },
                    ))
                    .child(div().text_size(px(13.)).text_color(muted).child("-"))
                    .child(select_control(
                        "user-activity-exclude-end",
                        hour_options,
                        hour_index(&self.exclude_end),
                        78.,
                        true,
                        false,
                        move |index, _, cx| {
                            on_end.update(cx, |t, cx| {
                                t.change_exclude_range(false, index.to_string(), cx)
                            });
                        },
                    ))
                    .into_any_element(),
            );
        }

        let mut section = div()
            .flex()
            .flex_col()
            .mt(px(16.))
            .pt(px(12.))
            .border_t_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .mb(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t("dialog.user.activity.overlap.header", cx)),
                            )
                            .when(self.overlap_loading_visible, |el| {
                                el.child(spinner_sized("user-activity-overlap-spinner", 14., muted))
                            }),
                    )
                    .children(header_right),
            );

        if !self.overlap_loading_visible && self.has_overlap_data {
            let bar = if dark {
                hsl(260., 60., 55.)
            } else {
                hsl(260., 55., 50.)
            };
            let percent = self.overlap_percent;
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .mb(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if percent > 0 {
                                        p.get("accent-foreground")
                                    } else {
                                        muted
                                    })
                                    .child(format!("{percent}%")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(8.))
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(p.get("muted"))
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .w(gpui::relative(
                                                (percent as f32 / 100.).clamp(0., 1.),
                                            ))
                                            .bg(bar),
                                    ),
                            ),
                    )
                    .when(!self.best_overlap_time.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .text_size(px(14.))
                                .child(
                                    div()
                                        .text_color(muted)
                                        .child(t("dialog.user.activity.overlap.peak_overlap", cx)),
                                )
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(self.best_overlap_time.clone()),
                                ),
                        )
                    }),
            );
        }

        if self.has_overlap_data || self.overlap_loading_visible {
            section = section.child(heatmap(
                "user-activity-overlap-cell",
                &self.overlap,
                display_days,
                week_starts_on,
                dark,
                overlap_scale(dark),
                &t("dialog.user.activity.overlap.minutes_overlap", cx),
                Some(on_context),
                cx,
            ));
        } else if !self.overlap_loading && !self.has_overlap_data {
            section = section.child(
                div()
                    .py(px(8.))
                    .text_size(px(14.))
                    .text_color(muted)
                    .child(t("dialog.user.activity.overlap.no_data", cx)),
            );
        }
        section.into_any_element()
    }
}

/// `ActivityEmptyState`: `mt-8 min-h-40 border`.
fn empty_state(title: SharedString) -> AnyElement {
    Empty::new(title)
        .bordered()
        .mt(px(32.))
        .min_h(px(160.))
        .into_any_element()
}

impl Render for ActivityTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.game_log_seen.changed() {
            self.refresh_data(true, cx);
        }
        let p = theme(cx).palette().clone();
        let dark = theme(cx).is_dark();
        let muted = p.get("muted-foreground");
        let week_starts_on = self.session.read(cx).week_start_index();
        let days = day_labels(cx);
        // `getDisplayDayLabels`.
        let display_days: Vec<String> = (0..7)
            .map(|i| days[(week_starts_on + i) % 7].clone())
            .collect();
        let (on_activity_context, on_overlap_context) = self.context_handlers(cx);

        let mut root = div()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h(px(200.))
            .child(self.header(cx));

        if !self.peak_day.is_empty() || !self.peak_time.is_empty() {
            let stat = |label: SharedString, value: String| {
                div()
                    .flex()
                    .gap(px(4.))
                    .child(div().text_color(muted).child(label))
                    .child(div().font_weight(FontWeight::MEDIUM).child(value))
            };
            root = root.child(
                div()
                    .flex()
                    .gap(px(16.))
                    .mt(px(8.))
                    .mb(px(4.))
                    .text_size(px(14.))
                    .when(!self.peak_day.is_empty(), |el| {
                        el.child(stat(
                            t("dialog.user.activity.most_active_day", cx),
                            self.peak_day.clone(),
                        ))
                    })
                    .when(!self.peak_time.is_empty(), |el| {
                        el.child(stat(
                            t("dialog.user.activity.most_active_time", cx),
                            self.peak_time.clone(),
                        ))
                    }),
            );
        }

        if self.loading && !self.has_any_data {
            root = root.child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .mt(px(32.))
                    .text_color(muted)
                    .child(spinner_sized("user-activity-loading", 20., muted))
                    .child(
                        div()
                            .text_size(px(14.))
                            .child(t("dialog.user.activity.preparing_data", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .child(t("dialog.user.activity.preparing_data_hint", cx)),
                    ),
            );
        }
        if !self.loading && !self.error.is_empty() {
            // `Alert variant="destructive"` with its description.
            root = root.child(
                div()
                    .mt(px(32.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("card"))
                    .text_size(px(14.))
                    .text_color(p.get("destructive/90"))
                    .child(self.error.clone()),
            );
        }
        if !self.loading && self.error.is_empty() && !self.has_any_data {
            root = root.child(empty_state(t("common.no_data", cx)));
        }
        if !self.loading && self.has_any_data && self.filtered_event_count == 0 {
            root = root.child(empty_state(t("dialog.user.activity.no_data_in_period", cx)));
        }
        if self.filtered_event_count > 0 {
            root = root.child(heatmap(
                "user-activity-cell",
                &self.main,
                &display_days,
                week_starts_on,
                dark,
                activity_scale(dark),
                &t("dialog.user.activity.minutes_online", cx),
                Some(on_activity_context),
                cx,
            ));
        }
        if self.has_any_data {
            root = root.child(self.overlap_section(
                &display_days,
                week_starts_on,
                dark,
                on_overlap_context,
                cx,
            ));
        }
        root
    }
}
