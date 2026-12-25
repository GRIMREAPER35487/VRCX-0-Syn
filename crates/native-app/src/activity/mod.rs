//! The `activity` page (`ActivityPage.tsx`, `ActivityPageImpl.tsx`): the
//! toolbar (Overview / Journey, the range, paging and custom window,
//! density, refresh), then the Overview's exhibits or the Journey's
//! timeline.
//!
//! The data comes from the local database: `appActivityPageView` is
//! `local_data().activity_page_view`, the heatmap `activity_view` (as
//! `userActivityViewService.loadActivityView` with `isSelf`),
//! `appActivityJourneyDays` / `appActivityJourneyVisits` the journey's
//! two reads, `appAvatarUsageRanking` and `appWorldSummariesGet` the rest.

mod chart;
mod count_up;
mod data;
mod exhibits;
mod journey;
mod journey_model;
mod model;
mod style;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDateTime, TimeZone};
use gpui::{div, prelude::*, AnyElement, Context, Entity, FocusHandle, SharedString, Window};
use vrcx_0_contracts::activity_page::{ActivityCompanionOrder, ActivityPageView};
use vrcx_0_contracts::AvatarUsageRow;
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::date_time_range::{DateTimeRangePicker, DateTimeRangeValue, PickerLabels};
use vrcx_0_native_kit::dates::{format_date_time, DateOptions, DatePrefs, MonthStyle, Numeric};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_body, page_scaffold, page_toolbar, page_toolbar_row,
    toolbar_actions, toolbar_icon_button, toolbar_refresh_button, toolbar_segmented, toolbar_tabs,
    toolbar_views, SegmentOption,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use self::journey::JourneyState;
use self::journey_model::{Density, PageMode, DENSITIES};
use self::model::{
    can_page_back, custom_window, next_window, previous_window, utc_offset_minutes,
    window_date_range, window_ends_now, Range, WindowOverride, RANGE_OPTIONS,
};
use crate::entity::text::date_prefs;
use crate::revisions::{Seen, Topic, Visit};
use crate::session::Session;
pub(super) use vrcx_0_native_kit::dates::now_ms;

/// What the overview was loaded for (`useActivityPageResource`'s inputs).
pub(super) type OverviewKey = (String, i64, Option<i64>, ActivityCompanionOrder);

/// A mutual friend: id, name, icon.
pub(super) type Mutual = (String, String, String);

/// A world the exhibits draw: its local summary.
#[derive(Clone, Debug, Default)]
pub(super) struct WorldInfo {
    pub name: String,
    pub thumbnail: String,
    pub image: String,
}

pub struct ActivityPage {
    pub(super) session: Entity<Session>,
    pub(super) focus: FocusHandle,
    /// `mode`, `None` until the saved choices are read.
    pub(super) mode: Option<PageMode>,
    pub(super) range: Range,
    pub(super) window_override: Option<WindowOverride>,
    pub(super) order: ActivityCompanionOrder,
    pub(super) show_home: bool,
    pub(super) density: Density,
    pub(super) journey_range: DateTimeRangeValue,
    /// Whom the page shows (`ownerUserId`).
    pub(super) owner: String,
    pub(super) saved_started: bool,
    // The overview.
    pub(super) view: Option<ActivityPageView>,
    pub(super) loading: bool,
    pub(super) error: String,
    pub(super) overview_key: Option<OverviewKey>,
    pub(super) overview_request: u64,
    pub(super) heat_key: Option<(String, Range)>,
    pub(super) heat_raw: Vec<f64>,
    pub(super) heat_normalized: Vec<f64>,
    pub(super) heat_request: u64,
    pub(super) avatar_key: Option<String>,
    pub(super) avatars: Vec<AvatarUsageRow>,
    pub(super) avatar_request: u64,
    /// The next heatmap read adds everything up again.
    pub(super) heat_force: bool,
    // What makes the data old (`check_changes`).
    pub(super) log_seen: Seen,
    pub(super) friend_log_seen: Seen,
    pub(super) avatars_seen: Seen,
    pub(super) worlds_seen: Seen,
    pub(super) photos_seen: Seen,
    pub(super) visit: Visit,
    pub(super) drawn: bool,
    pub(super) loaded_at: Instant,
    pub(super) loaded_log_ms: f64,
    // Entities the exhibits show.
    pub(super) worlds: HashMap<String, WorldInfo>,
    pub(super) worlds_requested: HashSet<String>,
    pub(super) faces: HashMap<String, String>,
    pub(super) faces_requested: HashSet<String>,
    /// A stranger's mutual friends (id, name, icon), `None` when they
    /// could not be read.
    pub(super) mutuals: HashMap<String, Option<Vec<Mutual>>>,
    pub(super) mutuals_requested: HashSet<String>,
    /// The exhibits' open folds.
    pub(super) open: HashSet<&'static str>,
    pub(super) journey: JourneyState,
    /// `useCountUp` for the time exhibit's total.
    pub(super) count_up: count_up::CountUp,
    _subs: Vec<gpui::Subscription>,
}

impl ActivityPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe(&session, |page, _, cx| page.sync(cx))];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            mode: None,
            range: model::DEFAULT_RANGE,
            window_override: None,
            order: ActivityCompanionOrder::Minutes,
            show_home: false,
            density: Density::Standard,
            journey_range: DateTimeRangeValue::default(),
            owner: String::new(),
            saved_started: false,
            view: None,
            loading: false,
            error: String::new(),
            overview_key: None,
            overview_request: 0,
            heat_key: None,
            heat_raw: Vec::new(),
            heat_normalized: Vec::new(),
            heat_request: 0,
            avatar_key: None,
            avatars: Vec::new(),
            avatar_request: 0,
            heat_force: false,
            log_seen: Seen::new(Topic::GameLog),
            friend_log_seen: Seen::new(Topic::FriendLog),
            avatars_seen: Seen::new(Topic::Avatars),
            worlds_seen: Seen::new(Topic::Worlds),
            photos_seen: Seen::new(Topic::Screenshots),
            visit: Visit::new(Duration::ZERO),
            drawn: false,
            loaded_at: Instant::now(),
            loaded_log_ms: 0.,
            worlds: HashMap::new(),
            worlds_requested: HashSet::new(),
            faces: HashMap::new(),
            faces_requested: HashSet::new(),
            mutuals: HashMap::new(),
            mutuals_requested: HashSet::new(),
            open: HashSet::new(),
            journey: JourneyState::default(),
            count_up: count_up::CountUp::default(),
            _subs: subs,
        };
        page.sync(cx);
        page.watch_journey_scroll(cx);
        page
    }

    // -------------------------------------------------------- Changes

    pub(super) fn save(&self, key: &'static str, value: String, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.set_config(vec![(key, value)], cx));
    }

    /// `onModeChange`.
    pub(super) fn set_mode(&mut self, mode: PageMode, cx: &mut Context<Self>) {
        self.mode = Some(mode);
        self.save(journey_model::KEY_MODE, mode.name().to_string(), cx);
        self.sync(cx);
        cx.notify();
    }

    /// `onJourneyDensityChange`.
    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        self.density = density;
        self.save(journey_model::KEY_DENSITY, density.name().to_string(), cx);
        cx.notify();
    }

    /// `onRangeChange`.
    fn set_range(&mut self, range: Range, cx: &mut Context<Self>) {
        self.range = range;
        self.window_override = None;
        self.save(model::KEY_RANGE, range.name().to_string(), cx);
        self.sync(cx);
        cx.notify();
    }

    /// `onPreviousWindow`.
    fn previous_window(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.view {
            self.window_override = Some(previous_window(view, self.window_override));
            self.sync(cx);
            cx.notify();
        }
    }

    /// `onNextWindow`.
    fn next_window(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.view {
            self.window_override = next_window(view, self.window_override, now_ms());
            self.sync(cx);
            cx.notify();
        }
    }

    /// `onCustomWindowChange`.
    fn set_custom_window(&mut self, value: DateTimeRangeValue, cx: &mut Context<Self>) {
        self.window_override = value.from.map(|from| {
            custom_window(
                from.date(),
                value.to.unwrap_or(from).date(),
                utc_offset_minutes(),
            )
        });
        self.sync(cx);
        cx.notify();
    }

    /// `onSelectSeriesPoint`: the bucket's days in the Journey.
    pub(super) fn select_series_point(
        &mut self,
        start_date: &str,
        end_date: &str,
        cx: &mut Context<Self>,
    ) {
        let (from, to) = model::local_date_range(start_date, end_date);
        self.journey_range = DateTimeRangeValue {
            from: Some(from),
            to: Some(to),
        };
        self.set_mode(PageMode::Journey, cx);
    }

    /// `setJourneyRange`.
    fn set_journey_range(&mut self, value: DateTimeRangeValue, cx: &mut Context<Self>) {
        self.journey_range = value;
        self.sync(cx);
        cx.notify();
    }

    /// `onCompanionOrderChange`.
    pub(super) fn set_order(&mut self, order: ActivityCompanionOrder, cx: &mut Context<Self>) {
        self.order = order;
        self.save(
            model::KEY_COMPANION_ORDER,
            model::companion_order_name(order).to_string(),
            cx,
        );
        self.sync(cx);
        cx.notify();
    }

    /// `onShowHomeWorldChange`.
    pub(super) fn set_show_home(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_home = show;
        self.save(model::KEY_SHOW_HOME, show.to_string(), cx);
        cx.notify();
    }

    /// An exhibit's fold.
    pub(super) fn toggle_open(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if !self.open.remove(key) {
            self.open.insert(key);
        }
        cx.notify();
    }

    /// The refresh button: the current view's.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_all(cx);
        cx.notify();
    }

    /// The home world of the signed-in user (`homeWorldIdFrom`).
    pub(super) fn home_world_id(&self, cx: &gpui::App) -> String {
        model::home_world_id_from(
            self.session
                .read(cx)
                .current_user
                .get("homeLocation")
                .and_then(serde_json::Value::as_str),
        )
    }

    // -------------------------------------------------------- Toolbar

    fn picker(
        &self,
        id: &'static str,
        value: DateTimeRangeValue,
        on_change: impl Fn(&mut Self, DateTimeRangeValue, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let (prefs, week) = {
            let s = self.session.read(cx);
            (date_prefs(s), s.week_start())
        };
        let today = Local::now().date_naive();
        let placeholder_key = if id == "act-journey-range" {
            "view.activity.journey.all_dates"
        } else {
            "view.activity.range.custom"
        };
        let labels = PickerLabels {
            placeholder: t(placeholder_key, cx),
            start: t("view.game_log.label.start", cx),
            end: t("view.game_log.label.end", cx),
            clear: t("common.actions.clear", cx),
            confirm: t("common.actions.confirm", cx),
        };
        DateTimeRangePicker::new(id, value, labels, today, move |state| {
            Button::new(
                SharedString::from(format!("{id}-trigger")),
                state.label.clone(),
            )
            .variant(if state.active {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Outline
            })
            .icon("calendar-range")
        })
        .format(move |time| picker_date(time, &prefs))
        .disabled_after(today)
        .week_start(week)
        .on_change(move |value, _, cx| {
            this.update(cx, |page, cx| on_change(page, value, cx));
        })
        .into_any_element()
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let mode = self.mode;

        let tabs_this = this.clone();
        let tabs = toolbar_tabs(
            "act-mode",
            &[
                SegmentOption::new(t("view.activity.mode.overview", cx)),
                SegmentOption::new(t("view.activity.mode.journey", cx)),
            ],
            usize::from(mode == Some(PageMode::Journey)),
            move |index, _, cx| {
                let next = if index == 1 {
                    PageMode::Journey
                } else {
                    PageMode::Overview
                };
                tabs_this.update(cx, |page, cx| page.set_mode(next, cx));
            },
        );
        let mut views = toolbar_views().flex_wrap().child(tabs);
        if mode.is_some() {
            views = views.child(div().flex_none().w(px(1.)).h(px(20.)).bg(p.get("border")));
        }

        if mode == Some(PageMode::Overview) {
            let paging = self.window_override.is_some() || self.range != Range::All;
            let options: Vec<SegmentOption> = RANGE_OPTIONS
                .iter()
                .map(|r| {
                    SegmentOption::new(if *r == Range::All {
                        t("view.activity.range.all", cx)
                    } else {
                        vrcx_0_native_kit::i18n::t_with(
                            "view.activity.range.days",
                            &[("days", r.name().to_string())],
                            cx,
                        )
                    })
                })
                .collect();
            let selected = if self.window_override.is_some() {
                None
            } else {
                RANGE_OPTIONS.iter().position(|r| *r == self.range)
            };
            let range_this = this.clone();
            views = views.child(toolbar_segmented(
                "act-range",
                &options,
                selected,
                false,
                move |index, _, cx| {
                    if let Some(range) = RANGE_OPTIONS.get(index).copied() {
                        range_this.update(cx, |page, cx| page.set_range(range, cx));
                    }
                },
            ));
            let can_back = self.view.as_ref().is_some_and(can_page_back);
            if paging {
                let back_this = this.clone();
                views = views.child(toolbar_icon_button(
                    "act-prev",
                    "chevron-left",
                    t("view.activity.range.previous", cx),
                    false,
                    self.loading || !can_back,
                    false,
                    move |_, _, cx| back_this.update(cx, |page, cx| page.previous_window(cx)),
                ));
            }
            let value =
                self.window_override
                    .as_ref()
                    .map_or_else(DateTimeRangeValue::default, |w| {
                        let offset = self
                            .view
                            .as_ref()
                            .map_or_else(utc_offset_minutes, |v| v.utc_offset_minutes);
                        let (from, to) = window_date_range(w, offset);
                        DateTimeRangeValue {
                            from: Some(from),
                            to: Some(to),
                        }
                    });
            views = views.child(self.picker(
                "act-window-range",
                value,
                |page, value, cx| page.set_custom_window(value, cx),
                cx,
            ));
            if paging {
                let ends_now = self
                    .view
                    .as_ref()
                    .is_none_or(|v| window_ends_now(v, now_ms()));
                let next_this = this.clone();
                views = views.child(toolbar_icon_button(
                    "act-next",
                    "chevron-right",
                    t("view.activity.range.next", cx),
                    false,
                    self.loading
                        || self.view.is_none()
                        || self.window_override.is_none()
                        || ends_now,
                    false,
                    move |_, _, cx| next_this.update(cx, |page, cx| page.next_window(cx)),
                ));
            }
        } else if mode == Some(PageMode::Journey) {
            let value = self.journey_range;
            views = views.child(self.picker(
                "act-journey-range",
                value,
                |page, value, cx| page.set_journey_range(value, cx),
                cx,
            ));
        }

        let mut actions_row = toolbar_actions();
        if mode == Some(PageMode::Journey) {
            let options: Vec<SegmentOption> = DENSITIES
                .iter()
                .map(|d| {
                    SegmentOption::new(t(
                        &format!("view.friends_locations.density_options.{}", d.name()),
                        cx,
                    ))
                    .icon(match d {
                        Density::Standard => "rows-2",
                        Density::Compact => "rows-3",
                        Density::Dense => "rows-4",
                    })
                })
                .collect();
            let density_this = this.clone();
            actions_row = actions_row.child(toolbar_segmented(
                "act-density",
                &options,
                DENSITIES.iter().position(|d| *d == self.density),
                true,
                move |index, _, cx| {
                    if let Some(density) = DENSITIES.get(index).copied() {
                        density_this.update(cx, |page, cx| page.set_density(density, cx));
                    }
                },
            ));
        }
        let loading = if mode == Some(PageMode::Journey) {
            self.journey.is_loading(&self.owner)
        } else {
            self.loading
        };
        let refresh_this = this;
        actions_row = actions_row.child(toolbar_refresh_button(
            "act-refresh",
            loading,
            false,
            move |_, cx| refresh_this.update(cx, |page, cx| page.refresh(cx)),
            cx,
        ));

        page_toolbar()
            .child(page_toolbar_row().child(views).child(actions_row.ml_auto()))
            .into_any_element()
    }
}

/// `formatDateTime(date, { year, month: 'short', day })`.
fn picker_date(time: NaiveDateTime, prefs: &DatePrefs) -> String {
    let options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Short)
        .day(Numeric::Numeric);
    format_date_time(naive_ms(time), &options, prefs, None, "")
}

/// A local wall time as ms since the epoch.
pub(super) fn naive_ms(time: NaiveDateTime) -> i64 {
    match Local.from_local_datetime(&time) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => {
            t.timestamp_millis()
        }
        chrono::LocalResult::None => time.and_utc().timestamp_millis(),
    }
}

impl Render for ActivityPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.check_changes(cx);
        let toolbar = self.toolbar(cx);
        let body: AnyElement = match self.mode {
            None => div().into_any_element(),
            Some(PageMode::Overview) => self.overview_body(window, cx),
            Some(PageMode::Journey) => self.journey_body(cx),
        };
        page_scaffold(false)
            .track_focus(&self.focus)
            .child(toolbar)
            .child(page_body().child(body))
    }
}

/// `EmptyState` with the activity icon.
pub(super) fn activity_empty(
    title: impl Into<SharedString>,
    description: Option<&str>,
    cx: &gpui::App,
) -> AnyElement {
    empty_state(title, description, EmptyVariant::Page, cx)
        .icon("activity")
        .into_any_element()
}

/// `LoadingState`.
pub(super) fn loading(id: &'static str, cx: &gpui::App) -> AnyElement {
    loading_state(id, "", EmptyVariant::Page, cx).into_any_element()
}

/// `ActivityNoHistoryState`: the empty page with a way to import.
pub(super) fn no_history(
    icon_name: &'static str,
    title: SharedString,
    description: SharedString,
    session: &Entity<Session>,
    cx: &gpui::App,
) -> AnyElement {
    let available = !session.read(cx).pref_bool("gameLogDisabled", false);
    // `ingestSupported` is always true on the desktop; `ingestAvailable`
    // follows the game log being on.
    let description = if available {
        description
    } else {
        t("view.activity.empty.unavailable", cx)
    };
    Empty::new(title)
        .variant(EmptyVariant::Page)
        .icon(icon_name)
        .description(description)
        .child(
            Button::new(
                "act-import",
                t(
                    "view.settings.advanced.advanced_ui.import_recovery.game_log.label",
                    cx,
                ),
            )
            .icon("file-clock")
            .variant(if available {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Secondary
            })
            // `openImport`: `/settings?tab=advanced&setting=<import entry>`.
            .on_click(|_, window, cx| {
                crate::route_params::navigate_with(
                    "settings",
                    &[
                        ("tab", "advanced"),
                        ("setting", "advanced.import-recovery.gamelog-import"),
                    ],
                    window,
                    cx,
                )
            }),
        )
        .into_any_element()
}
