//! The `instance-history` page (`InstanceHistoryPage.tsx`): a user picker,
//! a Search / Day mode switch, the date controls, the visit list
//! (`InstanceHistoryList`), the visit's details (`PreviousInstanceDetailsPanel`,
//! the dialog's [`DetailsPanel`]) and, in Day mode, the day's activity chart.
//!
//! Data: `getPreviousInstancesByUserId` (`appInstanceHistoryQuery`),
//! `getAvailableDates` / `getInstanceActivityRows` / `getWorldSummariesByIds`
//! (`instanceActivityRepository`) and `deleteGameLogInstance`, all on the
//! local database.
//!
//! The web derives the rows and the day from hooks keyed on the scope; here
//! [`InstanceHistoryPage::sync`] does the same on each render and starts a
//! load whenever a key changed. Other screens reach the page through
//! [`InstanceHistoryPage::show`] (the web's `?id=`, `?q=`, `?day=&location=
//! &at=` search params).

mod chart;
mod data;
mod list;
mod toolbar;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, relative, AnyElement, App, Context, Entity, ListState, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::json;
use vrcx_0_contracts::social_aggregates::ResolvedUserRow;
use vrcx_0_contracts::{resolve_config_key, ConfigWriteEntry};
use vrcx_0_native_kit::calendar::{CalendarState, Selection};
use vrcx_0_native_kit::components::{spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{page_body, page_scaffold};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use self::data::{
    activity_for_row, activity_row_key, available_days, build_chart_rows, build_detail_groups,
    day_bounds, filter_and_sort, filter_groups, group_keys, iso_of, local_day_range,
    refresh_default, resolve_cleared, resolve_scoped, row_for_activity, row_for_visit,
    rows_for_day, select_default_day, ActivityRaw, ChartCache, ChartInputs, ChartRow, FilterKey,
    HistoryRow, Mode, Range, RangeState, SortKey, Source,
};
use self::list::{Listing, ListingKey};
use crate::dialogs::instance_history::details::DetailsPanel;
use crate::dialogs::instance_history::rows::{duration_text, InstanceRow, Memo, Tracked};
use crate::dialogs::instance_history::UserNames;
use crate::entity::actions::toast;
use crate::entity::modal::Confirm;
use crate::entity::text::date_prefs;
use crate::revisions::{self, Seen, Topic, Visit};
use crate::roster::Place;
use crate::session::{now_ms, Session};
use vrcx_0_native_kit::panels::ToastKind;

/// The page's route id.
const ROUTE: &str = "instance-history";
/// `VRCX_InstanceActivitySoloInstanceVisible`.
const SOLO_KEY: &str = "VRCX_InstanceActivitySoloInstanceVisible";
/// `VRCX_InstanceActivityNoFriendInstanceVisible`.
const NO_FRIEND_KEY: &str = "VRCX_InstanceActivityNoFriendInstanceVisible";
/// `VRCX_InstanceActivityChartCollapsed`.
const COLLAPSED_KEY: &str = "VRCX_InstanceActivityChartCollapsed";
/// `STORAGE_KEYS.instanceActivityBarWidth`.
const BAR_WIDTH_KEY: &str = "VRCX_0_InstanceActivityBarWidth";
/// `DEFAULT_BAR_WIDTH`.
const DEFAULT_BAR_WIDTH: f32 = 25.;
/// `CHART_LOADING_INDICATOR_DELAY_MS`.
const CHART_LOADING_DELAY: Duration = Duration::from_millis(150);
/// `SEEN_PLAYER_SEARCH_DELAY_MS`.
const SEEN_PLAYER_SEARCH_DELAY: Duration = Duration::from_millis(250);
/// `SEEN_PLAYER_SEARCH_LIMIT`.
const SEEN_PLAYER_SEARCH_LIMIT: i64 = 25;
/// How old the records may be when the page is opened again with no new
/// game log line: other programs can write the database too.
const MAX_AGE: Duration = Duration::from_secs(60);

/// Whether two load keys differ only in their last part, the reload token:
/// the same data again, so what is shown stays until the answer is there.
fn same_subject(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.rsplit_once('\0').map(|(s, _)| s) == b.rsplit_once('\0').map(|(s, _)| s)
}

/// Gives the rows of a reload the ids they had, so the open visit, the
/// hovered row and the scroll stay on them.
fn keep_uids(old: &[HistoryRow], new: &mut [HistoryRow]) {
    let ids: HashMap<(&str, String), u64> = old
        .iter()
        .map(|row| ((row.base.created_at.as_str(), row.base.location()), row.uid))
        .collect();
    for row in new {
        if let Some(uid) = ids.get(&(row.base.created_at.as_str(), row.location())) {
            row.uid = *uid;
        }
    }
}

/// `LoadStatus`.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    Idle,
    Running,
    Ready,
    Error(String),
}

/// What another screen asks the page to show (the web's search params).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Show {
    /// `id`: whose history; `None` keeps the current scope.
    pub user_id: Option<String>,
    /// `q`: a search text, for the Search mode.
    pub search: Option<String>,
    /// `day`: a `YYYY-MM-DD` day, opening Day mode.
    pub day: Option<String>,
    /// `location` and `at`: the visit to open in that day, by where it was
    /// and when you left (ms).
    pub visit: Option<(String, f64)>,
}

impl Show {
    /// The page's route params: `userId` (`?id=`), `search` (`?q=`), `date`
    /// (`?day=`, opening Day mode), `location` and `at` (`?location=`,
    /// `?at=`, the visit to open in that day).
    pub fn from_params(params: &HashMap<String, String>) -> Self {
        let get = |key: &str| {
            params
                .get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let at = get("at")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(0.);
        Self {
            user_id: get("userId"),
            search: get("search"),
            day: get("date"),
            visit: get("location").map(|location| (location, at)),
        }
    }
}

/// One `InstanceHistoryEntryOutput`, off the database thread.
struct Entry {
    created_at: String,
    location: String,
    time: i64,
    world_name: String,
    group_name: String,
    events: Vec<i64>,
    last_ts: i64,
}

/// Data derived from the loaded rows and activity, kept between draws.
#[derive(Default)]
struct Derived {
    /// The days the rows were left on, by rows revision.
    days: Memo<u64, Vec<String>>,
    /// Day mode's rows, by rows revision and day.
    day_rows: Memo<(u64, String), Vec<HistoryRow>>,
    /// Search mode's rows.
    filtered: Memo<FilterKey, Vec<HistoryRow>>,
    /// The list's entries.
    listing: Memo<ListingKey, Listing>,
    /// The activity's worlds the database has no name for, by activity
    /// revision.
    unnamed_worlds: Memo<u64, Vec<String>>,
    chart: Option<ChartCache>,
}

pub struct InstanceHistoryPage {
    session: Entity<Session>,
    mode: Mode,
    /// `paramUserId`: whose history, empty for you.
    target: String,
    search: Entity<InputState>,
    query: String,
    target_search: Entity<InputState>,
    target_query: String,
    /// `seenPlayerQuery`: the picker's text once typing pauses.
    seen_query: String,
    /// The players the game log last found (`seenPlayersQuery.data`) and the
    /// account they belong to.
    seen_players: (String, Rc<Vec<ResolvedUserRow>>),
    /// Bumped when `seen_players` is replaced.
    seen_revision: u64,
    seen_generation: u64,
    /// The user picker's options, kept between openings.
    target_options: toolbar::OptionsCache,
    /// `pickedSeenPlayer`: the id and name of the row last picked.
    picked_player: Option<(String, String)>,
    range: RangeState,
    sort_key: SortKey,
    sort_desc: bool,
    /// `reloadToken`.
    reload_token: u64,
    /// `selectedDay`.
    selected_day: String,
    /// `pendingVisit`.
    pending_visit: Option<(String, f64)>,

    /// The loaded visits and the query they answer.
    rows: Tracked<HistoryRow>,
    derived: Derived,
    rows_key: String,
    /// `rows_key` without what a reload moves: whose list it is.
    rows_subject: String,
    rows_status: Status,
    next_uid: u64,
    /// `detailRow` and its panel.
    detail: Option<(u64, Entity<DetailsPanel>)>,
    /// The panel with no visit open (`row={null}`).
    blank_panel: Option<Entity<DetailsPanel>>,
    /// The row whose action pill is showing.
    hovered: Option<u64>,

    /// `availableDates`.
    dates: Vec<String>,
    dates_key: String,
    dates_status: Status,
    dates_error: String,
    /// `rawRows` and the world names of the selected day.
    activity: Tracked<ActivityRaw>,
    worlds: HashMap<String, String>,
    activity_key: String,
    activity_status: Status,
    activity_error: String,
    /// `resolvedSelectedDay` and `availableDays`, as of the last sync.
    view_day: String,
    view_days: Vec<String>,

    /// `useInstanceActivitySettings`.
    bar_width: f32,
    solo_visible: bool,
    no_friend_visible: bool,
    chart_collapsed: bool,
    /// `displayedOnlineTime`.
    displayed_online: f64,
    /// `showChartLoadingIndicator`.
    show_chart_loading: bool,

    list: ListState,
    list_keys: Rc<Vec<String>>,
    /// What the list's scroll position belongs to.
    list_context: String,
    /// A visit to bring into view once the list has it.
    scroll_to: Option<u64>,
    calendar: Entity<CalendarState>,
    users: UserNames,
    /// When the rows were last loaded, and the last game log time then.
    loaded_at: Instant,
    rows_log_ms: f64,
    visit: Visit,
    drawn: bool,
    /// Records deleted or imported.
    log_seen: Seen,
    /// Worlds renamed.
    worlds_seen: Seen,
    _subscriptions: Vec<Subscription>,
}

/// Who and where the page is looking.
struct Scope {
    current_user: String,
    endpoint: String,
    active_user: String,
    is_self: bool,
    is_day: bool,
}

impl InstanceHistoryPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "dialog.previous_instances.search_placeholder",
            window,
            cx,
        );
        let target_search = vrcx_0_native_kit::input::localized_input_state(
            "view.instance_history.placeholder.user",
            window,
            cx,
        );
        let today = chrono::Local::now().date_naive();
        let calendar =
            cx.new(|cx| CalendarState::new(today, 1, today, Selection::Single(None), cx));
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &target_search,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.target_query = input.read(cx).value().to_string();
                        this.search_seen_players(cx);
                        cx.notify();
                    }
                },
            ),
        ];
        let mut page = Self {
            session,
            mode: Mode::Search,
            target: String::new(),
            search,
            query: String::new(),
            target_search,
            target_query: String::new(),
            seen_query: String::new(),
            seen_players: (String::new(), Rc::default()),
            seen_revision: 0,
            seen_generation: 0,
            target_options: Default::default(),
            picked_player: None,
            range: RangeState::none(),
            sort_key: SortKey::Date,
            sort_desc: true,
            reload_token: 0,
            selected_day: String::new(),
            pending_visit: None,
            rows: Vec::new().into(),
            derived: Derived::default(),
            rows_key: String::new(),
            rows_subject: String::new(),
            rows_status: Status::Idle,
            next_uid: 1,
            detail: None,
            blank_panel: None,
            hovered: None,
            dates: Vec::new(),
            dates_key: String::new(),
            dates_status: Status::Idle,
            dates_error: String::new(),
            activity: Vec::new().into(),
            worlds: HashMap::new(),
            activity_key: String::new(),
            activity_status: Status::Idle,
            activity_error: String::new(),
            view_day: String::new(),
            view_days: Vec::new(),
            bar_width: DEFAULT_BAR_WIDTH,
            solo_visible: true,
            no_friend_visible: true,
            chart_collapsed: false,
            displayed_online: 0.,
            show_chart_loading: false,
            list: ListState::new(0, gpui::ListAlignment::Top, px(360.)),
            list_keys: Rc::default(),
            list_context: String::new(),
            scroll_to: None,
            calendar,
            users: UserNames::default(),
            loaded_at: Instant::now(),
            rows_log_ms: 0.,
            visit: Visit::new(Duration::ZERO),
            drawn: false,
            log_seen: Seen::new(Topic::GameLog),
            worlds_seen: Seen::new(Topic::Worlds),
            _subscriptions: subscriptions,
        };
        page.load_settings(cx);
        page
    }

    /// The `?id=`, `?q=` and `?day=` the other screens link with.
    pub fn show(&mut self, request: Show, window: &mut Window, cx: &mut Context<Self>) {
        let has_user = request.user_id.is_some();
        let has_search = request.search.as_ref().is_some_and(|s| !s.is_empty());
        if let Some(user_id) = request.user_id {
            let user_id = user_id.trim().to_string();
            let current = self.session.read(cx).user_id.to_string();
            self.target = if user_id == current {
                String::new()
            } else {
                user_id
            };
        }
        // A user or a search with no day is the web's Search mode with fresh
        // state: an earlier search or date range must not filter the list.
        let no_day = request.day.as_ref().is_none_or(|d| d.is_empty());
        if no_day && (has_user || has_search) {
            self.mode = Mode::Search;
            self.pending_visit = None;
            if has_user {
                self.range = RangeState::none();
            }
            self.clear_search(window, cx);
        }
        if let Some(search) = request.search.filter(|s| !s.is_empty()) {
            self.query = search.clone();
            self.search
                .update(cx, |input, cx| input.set_value(search, window, cx));
        }
        if let Some(day) = request.day.filter(|d| !d.is_empty()) {
            // A visit link names the whole view: what it leaves out is you
            // and no search, not what was looked at last.
            if !has_user {
                self.target.clear();
            }
            if !has_search {
                self.clear_search(window, cx);
            }
            // The day is not to be checked against lists read earlier.
            self.dates.clear();
            self.dates_key.clear();
            self.rows_key.clear();
            self.rows_subject.clear();
            self.rows.set(Vec::new());
            self.mode = Mode::Day;
            self.selected_day = day;
            self.pending_visit = request.visit.filter(|(location, _)| !location.is_empty());
        }
        cx.notify();
    }

    // ------------------------------------------------------------ Players

    /// `seenPlayersQuery` (`appSeenPlayersSearch`): players met in the game
    /// log, searched once the typing pauses. The previous results stay until
    /// the new ones arrive (`keepPreviousData`).
    fn search_seen_players(&mut self, cx: &mut Context<Self>) {
        self.seen_generation += 1;
        let generation = self.seen_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(SEEN_PLAYER_SEARCH_DELAY)
                .await;
            let Ok(Some((backend, owner, query))) = this.update(cx, |s, cx| {
                if s.seen_generation != generation {
                    return None;
                }
                s.seen_query = s.target_query.trim().to_string();
                cx.notify();
                if s.seen_query.is_empty() {
                    return None;
                }
                let session = s.session.read(cx);
                let owner = session.user_id.trim().to_string();
                Some((session.backend.clone()?, owner, s.seen_query.clone()))
            }) else {
                return;
            };
            let rows = backend
                .call(move |h| {
                    h.local_data()
                        .seen_players_search(query, SEEN_PLAYER_SEARCH_LIMIT)
                        .map_err(|error| tracing::warn!("seen players search failed: {error}"))
                        .unwrap_or_default()
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |s, cx| {
                if s.seen_generation == generation {
                    s.seen_players = (owner, Rc::new(rows));
                    s.seen_revision += 1;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Settings

    /// `useInstanceActivitySettings`: the saved bar width and switches.
    fn load_settings(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = backend
                .call(|h| {
                    (
                        h.config_bool(SOLO_KEY, true),
                        h.config_bool(NO_FRIEND_KEY, true),
                        h.config_bool(COLLAPSED_KEY, false),
                        h.storage_get(BAR_WIDTH_KEY),
                    )
                })
                .await;
            let Some((solo, no_friend, collapsed, width)) = saved else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                s.solo_visible = solo;
                s.no_friend_visible = no_friend;
                s.chart_collapsed = collapsed;
                if let Some(width) = width.and_then(|w| w.trim().parse::<i64>().ok()) {
                    s.bar_width = (width as f32).clamp(1., 50.);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `configRepository.setBool`.
    fn write_bool(&self, key: &'static str, value: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let entries = vec![ConfigWriteEntry {
            key: resolve_config_key(key),
            value: if value { "true" } else { "false" }.into(),
        }];
        cx.background_spawn(async move {
            if let Some(Err(error)) = backend.call(move |h| h.config_set_values(entries)).await {
                tracing::warn!("config write failed: {error}");
            }
        })
        .detach();
    }

    /// `handleBarWidthCommit`.
    fn set_bar_width(&mut self, value: f32, cx: &mut Context<Self>) {
        let width = if value.is_finite() && value >= 1. {
            value.round().clamp(1., 50.)
        } else {
            DEFAULT_BAR_WIDTH
        };
        self.bar_width = width;
        if let Some(backend) = self.session.read(cx).backend.clone() {
            let text = (width as i64).to_string();
            cx.background_spawn(async move {
                backend
                    .call(move |h| h.storage_set(BAR_WIDTH_KEY.to_string(), text))
                    .await;
            })
            .detach();
        }
        cx.notify();
    }

    fn set_solo_visible(&mut self, value: bool, cx: &mut Context<Self>) {
        self.solo_visible = value;
        self.write_bool(SOLO_KEY, value, cx);
        cx.notify();
    }

    fn set_no_friend_visible(&mut self, value: bool, cx: &mut Context<Self>) {
        self.no_friend_visible = value;
        self.write_bool(NO_FRIEND_KEY, value, cx);
        cx.notify();
    }

    fn set_chart_collapsed(&mut self, value: bool, cx: &mut Context<Self>) {
        self.chart_collapsed = value;
        self.write_bool(COLLAPSED_KEY, value, cx);
        cx.notify();
    }

    // ------------------------------------------------------------ Scope

    fn scope(&self, cx: &App) -> Scope {
        let session = self.session.read(cx);
        let current_user = session.user_id.trim().to_string();
        // Signed out: the local records belong to no one.
        let active_user = if self.target.is_empty() || current_user.is_empty() {
            current_user.clone()
        } else {
            self.target.clone()
        };
        Scope {
            is_self: active_user == current_user,
            is_day: self.mode == Mode::Day,
            endpoint: session.endpoint.trim().to_string(),
            current_user,
            active_user,
        }
    }

    /// `commitSearchParams` with a new mode.
    fn change_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            cx.notify();
        }
    }

    /// `applyTarget`.
    fn apply_target(&mut self, user_id: &str, cx: &mut Context<Self>) {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return;
        }
        let scope = self.scope(cx);
        let next_self = user_id == scope.current_user;
        self.range = resolve_scoped(scope.is_day, next_self, self.range, now_ms());
        self.target = if next_self {
            String::new()
        } else {
            user_id.to_string()
        };
        cx.notify();
    }

    /// `refresh`.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.scope(cx).active_user.is_empty() {
            return;
        }
        self.range = refresh_default(self.range, now_ms());
        self.reload_token += 1;
        cx.notify();
    }

    /// `clearDateRange`.
    fn clear_date_range(&mut self, cx: &mut Context<Self>) {
        let scope = self.scope(cx);
        self.range = resolve_cleared(scope.is_day, scope.is_self, now_ms());
        cx.notify();
    }

    /// `handleDateRangeChange`.
    fn change_date_range(&mut self, range: Range, cx: &mut Context<Self>) {
        if range.is_empty() {
            self.clear_date_range(cx);
            return;
        }
        self.range = RangeState {
            range,
            source: Source::User,
        };
        cx.notify();
    }

    /// The search field emptied (`onSearchChange('')`).
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Loads again what changed elsewhere, and what was recorded while the
    /// page was not open (the web page loads when it is mounted).
    fn check_changes(&mut self, cx: &mut Context<Self>) {
        // Each is asked, so that none reports the same change next frame.
        let changed = self.log_seen.changed() | self.worlds_seen.changed();
        let reopened = self.visit.reopened();
        let first = !std::mem::replace(&mut self.drawn, true);
        let missed = (first || reopened)
            && !self.rows_key.is_empty()
            && self.rows_status != Status::Running
            && (self.session.read(cx).status.last_game_log_ms != self.rows_log_ms
                || self.loaded_at.elapsed() >= MAX_AGE);
        if changed || missed {
            self.refresh(cx);
            if !self.seen_query.is_empty() {
                self.search_seen_players(cx);
            }
        }
    }

    // ------------------------------------------------------------ Sync

    /// Starts the loads whose keys changed (the web's effects).
    fn sync(&mut self, cx: &mut Context<Self>) {
        for _ in 0..3 {
            if !self.sync_pass(cx) {
                break;
            }
        }
    }

    fn sync_pass(&mut self, cx: &mut Context<Self>) -> bool {
        // Signed in as the player being looked at: that is you.
        if !self.target.is_empty() && self.target == self.scope(cx).current_user {
            self.target.clear();
        }
        let scope = self.scope(cx);
        let now = now_ms();
        let mut changed = false;

        // The range follows the scope.
        if !scope.active_user.is_empty() {
            let next = resolve_scoped(scope.is_day, scope.is_self, self.range, now);
            if next != self.range {
                self.range = next;
                changed = true;
            }
        }

        // `useInstanceActivityData`: the available days, then the day.
        let activity_user = if scope.is_day {
            scope.active_user.clone()
        } else {
            String::new()
        };
        let dates_key = if activity_user.is_empty() {
            String::new()
        } else {
            format!(
                "{}\0{}\0{}\0{}",
                scope.endpoint, scope.current_user, activity_user, self.reload_token
            )
        };
        if dates_key != self.dates_key {
            let quiet =
                self.dates_status == Status::Ready && same_subject(&self.dates_key, &dates_key);
            self.dates_key = dates_key.clone();
            if !quiet {
                self.dates.clear();
                self.dates_error.clear();
                self.dates_status = if dates_key.is_empty() {
                    Status::Idle
                } else {
                    Status::Running
                };
            }
            if !dates_key.is_empty() {
                self.load_dates(dates_key, activity_user.clone(), cx);
            }
        }
        let day_for_data = if scope.is_day {
            self.selected_day.clone()
        } else {
            String::new()
        };
        let activity_key = if !self.dates_key.is_empty() && !day_for_data.is_empty() {
            format!(
                "{}\0{}\0{}\0{}\0{}",
                scope.endpoint, scope.current_user, activity_user, day_for_data, self.reload_token
            )
        } else {
            String::new()
        };
        if activity_key != self.activity_key {
            let quiet = self.activity_status == Status::Ready
                && same_subject(&self.activity_key, &activity_key);
            self.activity_key = activity_key.clone();
            if !quiet {
                self.activity.set(Vec::new());
                self.worlds.clear();
                self.activity_error.clear();
                self.show_chart_loading = false;
                self.activity_status = if activity_key.is_empty() {
                    Status::Idle
                } else {
                    Status::Running
                };
            }
            if !activity_key.is_empty() {
                self.load_activity(activity_key, day_for_data, cx);
            }
        }

        // `useInstanceHistoryRowsController`.
        let scope_key = format!(
            "{}\0{}\0{}\0{:?}",
            scope.endpoint, scope.current_user, scope.active_user, self.mode
        );
        let days = if !self.dates.is_empty() {
            self.dates.clone()
        } else if self.rows_key.starts_with(&format!("{scope_key}\0")) {
            self.derived
                .days
                .get(self.rows.rev(), |_| available_days(&self.rows))
                .to_vec()
        } else {
            Vec::new()
        };
        let resolved = select_default_day(&self.selected_day, &days);
        self.view_days = days;
        self.view_day = resolved.clone();
        if scope.is_day && !resolved.is_empty() && resolved != self.selected_day {
            self.selected_day = resolved.clone();
            changed = true;
        }
        let query_range = if scope.is_day {
            local_day_range(&resolved)
        } else {
            self.range.range
        };
        let normalizing = !scope.is_day
            && ((self.range.source == Source::None && self.range.range.is_empty())
                || (scope.is_self && self.range.source == Source::Unbounded));
        let ready = !scope.active_user.is_empty()
            && !normalizing
            && !(scope.is_day && query_range.is_empty());
        let dates = format!(
            "{}\0{}",
            query_range.from.map(iso_of).unwrap_or_default(),
            query_range.to.map(iso_of).unwrap_or_default()
        );
        // Refreshing moves the default range to now; it is the same list.
        let shown_dates = if !scope.is_day && self.range.source == Source::Default {
            ""
        } else {
            dates.as_str()
        };
        let subject = format!("{scope_key}\0{:?}\0{shown_dates}", self.range.source);
        let query_key = format!("{subject}\0{dates}\0{}", self.reload_token);
        if !ready {
            if !self.rows_key.is_empty() || self.rows_status != Status::Idle {
                self.rows.set(Vec::new());
                self.rows_key.clear();
                self.rows_subject.clear();
                self.rows_status = Status::Idle;
                self.detail = None;
            }
        } else if query_key != self.rows_key {
            let quiet = self.rows_status == Status::Ready && subject == self.rows_subject;
            self.rows_key = query_key.clone();
            self.rows_subject = subject;
            if !quiet {
                self.rows.set(Vec::new());
                self.rows_status = Status::Running;
                self.detail = None;
            }
            self.load_rows(query_key, scope.active_user, query_range, cx);
        }
        changed
    }

    fn load_rows(&mut self, key: String, user: String, range: Range, cx: &mut Context<Self>) {
        self.rows_log_ms = self.session.read(cx).status.last_game_log_ms;
        self.loaded_at = Instant::now();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.rows_status = Status::Idle;
            return;
        };
        let input = json!({
            "userId": user,
            "dateFrom": range.from.map(iso_of).unwrap_or_default(),
            "dateTo": range.to.map(iso_of).unwrap_or_default(),
            "limit": 0,
        });
        cx.spawn(async move |this, cx| {
            // `getPreviousInstancesByUserId` -> `appInstanceHistoryQuery`.
            let result = backend
                .call(move |h| {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let rows = h
                        .local_data()
                        .instance_history_query(input)
                        .map_err(|e| e.to_string())?;
                    Ok::<Vec<Entry>, String>(
                        rows.into_iter()
                            .map(|r| Entry {
                                created_at: r.created_at,
                                location: r.location,
                                time: r.time,
                                world_name: r.world_name,
                                group_name: r.group_name,
                                events: r.events,
                                last_ts: r.last_ts,
                            })
                            .collect(),
                    )
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |s, cx| {
                if s.rows_key != key {
                    return;
                }
                match result {
                    Ok(entries) => {
                        let mut rows: Vec<HistoryRow> = entries
                            .into_iter()
                            .map(|e| {
                                let uid = s.next_uid;
                                s.next_uid += 1;
                                HistoryRow {
                                    uid,
                                    base: InstanceRow {
                                        id: 0,
                                        created_at: e.created_at,
                                        location: e.location,
                                        world_id: String::new(),
                                        world_name: e.world_name,
                                        group_name: e.group_name,
                                        time: e.time,
                                    },
                                    events: e.events,
                                    last_ts: e.last_ts,
                                }
                            })
                            .collect();
                        keep_uids(&s.rows, &mut rows);
                        s.rows.set(rows);
                        s.rows_status = Status::Ready;
                        s.follow_detail(cx);
                    }
                    // A quiet reload that failed leaves the list as it was.
                    Err(error) if s.rows_status == Status::Ready => {
                        tracing::warn!("instance history reload failed: {error}");
                    }
                    Err(error) => {
                        s.rows.set(Vec::new());
                        s.rows_status = Status::Error(if error.trim().is_empty() {
                            t(
                                "view.instance_history.toast.failed_to_load_instance_history",
                                cx,
                            )
                            .to_string()
                        } else {
                            error
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `instanceActivityRepository.getAvailableDates`.
    fn load_dates(&mut self, key: String, user: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.dates_status = Status::Idle;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .instance_activity_dates_get(user)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |s, cx| {
                if s.dates_key != key {
                    return;
                }
                match result {
                    Ok(values) => {
                        let mut days: Vec<String> = values
                            .iter()
                            .filter(|v| !v.is_empty())
                            .map(|v| vrcx_0_native_kit::dates::local_day_key(v.as_str()))
                            .filter(|d| !d.is_empty())
                            .collect::<HashSet<_>>()
                            .into_iter()
                            .collect();
                        days.sort_by(|a, b| b.cmp(a));
                        s.dates = days;
                        s.dates_status = Status::Ready;
                    }
                    Err(error) if s.dates_status == Status::Ready => {
                        tracing::warn!("instance history days reload failed: {error}");
                    }
                    Err(error) => {
                        s.dates.clear();
                        s.dates_status = Status::Error(error.clone());
                        s.dates_error = error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `getInstanceActivityRows`, then `getWorldSummariesByIds`.
    fn load_activity(&mut self, key: String, day: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.activity_status = Status::Idle;
            return;
        };
        let Some((start, end)) = day_bounds(&day) else {
            self.activity_status = Status::Idle;
            return;
        };
        // `showChartLoadingIndicator` after its delay.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHART_LOADING_DELAY).await;
            let _ = this.update(cx, |s, cx| {
                if s.activity_status == Status::Running {
                    s.show_chart_loading = true;
                    cx.notify();
                }
            });
        })
        .detach();
        let (start_iso, end_iso) = (iso_of(start), iso_of(end));
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let data = h.local_data();
                    let rows = data
                        .instance_activity_rows_get(start_iso, end_iso)
                        .map_err(|e| e.to_string())?;
                    let mut ids: Vec<String> = rows
                        .iter()
                        .map(|r| Place::parse(&r.location).world_id)
                        .filter(|id| !id.is_empty())
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect();
                    ids.sort();
                    let summaries = if ids.is_empty() {
                        HashMap::new()
                    } else {
                        data.world_summaries_get(ids).map_err(|e| e.to_string())?
                    };
                    let names: HashMap<String, String> = summaries
                        .into_iter()
                        .filter(|(_, w)| !w.name.trim().is_empty())
                        .map(|(id, w)| (id, w.name))
                        .collect();
                    let rows: Vec<ActivityRaw> = rows
                        .into_iter()
                        .map(|r| ActivityRaw {
                            created_at: r.created_at,
                            location: r.location,
                            user_id: r.user_id,
                            time: r.time,
                        })
                        .collect();
                    Ok::<_, String>((rows, names))
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |s, cx| {
                if s.activity_key != key {
                    return;
                }
                s.show_chart_loading = false;
                match result {
                    Ok((rows, names)) => {
                        s.activity.set(rows);
                        s.worlds = names;
                        s.activity_status = Status::Ready;
                    }
                    Err(error) if s.activity_status == Status::Ready => {
                        tracing::warn!("instance activity reload failed: {error}");
                    }
                    Err(error) => {
                        s.activity.set(Vec::new());
                        s.worlds.clear();
                        s.activity_error = error.clone();
                        s.activity_status = Status::Error(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Rows

    /// After a reload: the open visit closes if its records are gone, and is
    /// read again if they changed.
    fn follow_detail(&mut self, cx: &mut Context<Self>) {
        let Some((uid, panel)) = self.detail.clone() else {
            return;
        };
        let Some(row) = self.rows.iter().find(|r| r.uid == uid).cloned() else {
            self.detail = None;
            return;
        };
        if *panel.read(cx).row() != row.base {
            self.detail = None;
            self.set_detail(&row, false, cx);
        } else {
            // Players come and go without the visit's row changing.
            panel.update(cx, |panel, cx| panel.reload(cx));
        }
    }

    /// `setDetailRow`.
    fn set_detail(&mut self, row: &HistoryRow, scroll: bool, cx: &mut Context<Self>) {
        if self.detail.as_ref().is_some_and(|(uid, _)| *uid == row.uid) {
            return;
        }
        let (session, users, base) = (self.session.clone(), self.users.clone(), row.base.clone());
        let panel = cx.new(|cx| DetailsPanel::new(session, users, base, true, None, cx));
        self.detail = Some((row.uid, panel));
        if scroll {
            self.scroll_to = Some(row.uid);
        }
        cx.notify();
    }

    /// `handleActivityRowActivate`.
    fn activate_activity(&mut self, activity: &ChartRow, cx: &mut Context<Self>) {
        let day_rows = rows_for_day(&self.rows, &self.view_day);
        if let Some(row) = row_for_activity(activity, &day_rows) {
            self.set_detail(&row, true, cx);
        }
    }

    /// `deleteRow`: confirm, then `deleteGameLogInstance`.
    fn delete_row(this: &Entity<Self>, uid: u64, window: &mut Window, cx: &mut App) {
        let Some(row) = this.read(cx).rows.iter().find(|r| r.uid == uid).cloned() else {
            return;
        };
        let location = row.location();
        let active = this.read(cx).scope(cx).active_user;
        if location.is_empty() || active.is_empty() {
            return;
        }
        let options = Confirm {
            details: String::new(),
            title: t(
                "dialog.previous_instances_table.modal.delete_instance_record",
                cx,
            )
            .to_string(),
            description: location.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let this = this.clone();
        crate::entity::modal::confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                if row.events.is_empty() {
                    toast(
                        ToastKind::Error,
                        t(
                            "dialog.previous_instances.error.this_user_instance_row_cannot_be_deleted_without_event_ids",
                            cx,
                        ),
                        cx,
                    );
                    return;
                }
                let Some(backend) = this.read(cx).session.read(cx).backend.clone() else {
                    return;
                };
                let event_ids: Vec<i64> = row.events.iter().copied().filter(|e| *e > 0).collect();
                let (this, uid) = (this.clone(), row.uid);
                cx.spawn(async move |cx| {
                    let result = if event_ids.is_empty() {
                        Ok(0)
                    } else {
                        backend
                            .call(move |h| {
                                h.local_data()
                                    .game_log_instance_delete(location, event_ids)
                                    .map_err(|e| e.to_string())
                            })
                            .await
                            .unwrap_or_else(|| Err(String::new()))
                    };
                    cx.update(|cx| match result {
                        Ok(_) => {
                            this.update(cx, |s, cx| {
                                s.rows.retain(|r| r.uid != uid);
                                if s.detail.as_ref().is_some_and(|(d, _)| *d == uid) {
                                    s.detail = None;
                                }
                                // Also replaces a reload that started before
                                // the delete.
                                s.reload_token += 1;
                                revisions::bump(Topic::GameLog, cx);
                                s.log_seen.mark();
                                cx.notify();
                            });
                            toast(
                                ToastKind::Success,
                                t("dialog.previous_instances.success.instance_record_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            let title: SharedString = if error.trim().is_empty() {
                                t(
                                    "dialog.previous_instances_table.toast.failed_to_delete_instance_record",
                                    cx,
                                )
                            } else {
                                error.into()
                            };
                            toast(ToastKind::Error, title, cx);
                        }
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------ Day panel

    /// The Day mode's chart box: the online time, its settings and the
    /// collapse button, then the chart (`isDayMode ? <div ...>`).
    fn day_panel(
        &self,
        chart_rows: &[ChartRow],
        selected_key: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let running = self.activity_status == Status::Running;
        let prefs = date_prefs(self.session.read(cx));
        let collapse_label = t(
            if self.chart_collapsed {
                "view.instance_history.day.expand_chart"
            } else {
                "view.instance_history.day.collapse_chart"
            },
            cx,
        );
        let collapsed = self.chart_collapsed;
        let collapse_this = this.clone();
        let collapse = hint_tooltip(
            "ih-collapse-tip",
            Button::new("ih-collapse", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon(if collapsed {
                    "chevron-down"
                } else {
                    "chevron-up"
                })
                .on_click(move |_, _, cx| {
                    collapse_this.update(cx, |s, cx| s.set_chart_collapsed(!collapsed, cx))
                }),
            collapse_label,
        );
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .text_color(p.get("muted-foreground"))
                            .child(t("view.charts.instance_activity.online_time", cx)),
                    )
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(duration_text(self.displayed_online, true)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(self.settings_popover(cx))
                    .child(collapse),
            );

        let failed = t("view.charts.error.instance_activity_failed_to_load", cx);
        let destructive = p.get("destructive");
        let error_text = |error: &str| {
            if error.is_empty() {
                failed.clone()
            } else {
                SharedString::from(error.to_string())
            }
        };
        let dates_error = matches!(self.dates_status, Status::Error(_)).then(|| {
            div()
                .text_size(px(text::SM))
                .text_color(destructive)
                .child(error_text(&self.dates_error))
        });
        let body: Option<AnyElement> = if self.chart_collapsed {
            None
        } else if matches!(self.activity_status, Status::Error(_)) {
            Some(
                div()
                    .text_size(px(text::SM))
                    .text_color(destructive)
                    .child(error_text(&self.activity_error))
                    .into_any_element(),
            )
        } else {
            let on_activate_this = this;
            let chart = if chart_rows.is_empty() {
                div().min_h(px(96.)).w_full().into_any_element()
            } else {
                let on_activate: chart::ActivateFn = std::rc::Rc::new(move |row, _, cx| {
                    let row = row.clone();
                    on_activate_this.update(cx, |s, cx| s.activate_activity(&row, cx));
                });
                chart::activity_chart(
                    chart::ChartSpec {
                        rows: chart_rows,
                        day: &self.view_day,
                        bar_width: self.bar_width,
                        selected_key,
                        prefs: &prefs,
                        dark: theme(cx).is_dark(),
                        on_activate,
                    },
                    cx,
                )
            };
            let muted = p.get("muted-foreground");
            Some(
                div()
                    .relative()
                    .child(
                        div()
                            .w_full()
                            .when(running, |el| el.opacity(0.6))
                            .child(chart),
                    )
                    .when(running && self.show_chart_loading, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .text_size(px(text::SM))
                                .text_color(muted)
                                .child(spinner_sized("ih-chart-spinner", 16., muted))
                                .child(t("view.charts.loading.loading_instance_activity", cx)),
                        )
                    })
                    .when(!running && chart_rows.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(text::SM))
                                .text_color(muted)
                                .child(t("view.charts.empty.no_instance_activity_on_this_day", cx)),
                        )
                    })
                    .into_any_element(),
            )
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(12.))
            .p(px(12.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .child(header)
            .children(dates_error)
            .children(body)
            .into_any_element()
    }
}

impl Render for InstanceHistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Route params (`navigate_with("instance-history", ..)`), read once.
        if let Some(params) = crate::route_params::take(ROUTE, cx) {
            self.show(Show::from_params(&params), window, cx);
        }
        self.check_changes(cx);
        self.sync(cx);
        let scope = self.scope(cx);
        let is_day = scope.is_day;

        // The day's rows, chart and online time (Day mode).
        let day_rows = if is_day {
            let key = (self.rows.rev(), self.view_day.clone());
            self.derived
                .day_rows
                .get(key, |(_, day)| rows_for_day(&self.rows, day))
        } else {
            Rc::default()
        };
        if let Some((location, left_at)) = self.pending_visit.clone() {
            if !day_rows.is_empty() {
                self.pending_visit = None;
                if let Some(row) = row_for_visit(&day_rows, &location, left_at) {
                    self.set_detail(&row, true, cx);
                }
            }
        }
        let (chart_rows, total_online) = if is_day {
            self.chart_data(&scope, cx)
        } else {
            (Rc::default(), 0.)
        };
        if self.activity_status != Status::Running {
            self.displayed_online = total_online;
        }
        let detail_row = self
            .detail
            .as_ref()
            .and_then(|(uid, _)| self.rows.iter().find(|r| r.uid == *uid))
            .cloned();
        let selected_key = detail_row
            .as_ref()
            .and_then(|row| activity_for_row(row, &chart_rows))
            .map(|row| row.activity_key.clone())
            .unwrap_or_default();

        let filtered = if is_day {
            day_rows.clone()
        } else {
            let key = FilterKey {
                rows_rev: self.rows.rev(),
                query: self.query.trim().to_string(),
                range: self.range.range,
                sort_key: self.sort_key,
                desc: self.sort_desc,
            };
            self.derived.filtered.get(key, |key| {
                filter_and_sort(&self.rows, &key.query, key.range, key.sort_key, key.desc)
            })
        };
        let total = if is_day {
            day_rows.len()
        } else {
            self.rows.len()
        };

        let toolbar = self.toolbar(&scope, window, cx);
        let day_panel = is_day.then(|| self.day_panel(&chart_rows, &selected_key, cx));
        let list = self.history_list(filtered, total, detail_row.as_ref(), window, cx);

        let panel = match &self.detail {
            Some((_, panel)) => panel.clone(),
            None => {
                if self.blank_panel.is_none() {
                    let (session, users) = (self.session.clone(), self.users.clone());
                    self.blank_panel = Some(cx.new(|cx| {
                        DetailsPanel::new(session, users, InstanceRow::default(), true, None, cx)
                    }));
                }
                self.blank_panel.clone().expect("blank panel")
            }
        };
        let room = (css(window.viewport_size().height) - 160.).max(240.);
        panel.update(cx, |p, _| p.set_max_height(room));

        let border = theme(cx).palette().get("border");
        page_scaffold(false).child(toolbar).child(
            page_body().children(day_panel).child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(relative(0.34))
                            .flex_none()
                            .min_w_0()
                            .min_h_0()
                            .pr(px(8.))
                            .child(list),
                    )
                    .child(div().flex_none().w(px(1.)).h_full().bg(border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .pl(px(8.))
                            .child(ScrollArea::new("ih-details").size_full().child(panel)),
                    ),
            ),
        )
    }
}

impl InstanceHistoryPage {
    /// `rawChartRows`, `detailGroups`, `visibleDetailGroups`, `chartRows`
    /// and `totalOnlineTime`, built again only when an input changed.
    fn chart_data(&mut self, scope: &Scope, cx: &mut Context<Self>) -> (Rc<Vec<ChartRow>>, f64) {
        // `getWorldSummariesByIds`, then `loadMissingWorldProfiles`: the
        // names the database lacks come from the world lookups.
        let unnamed = self.derived.unnamed_worlds.get(self.activity.rev(), |_| {
            let mut seen: HashSet<String> = HashSet::new();
            self.activity
                .iter()
                .map(|row| Place::parse(&row.location).world_id)
                .filter(|id| {
                    !id.is_empty() && !self.worlds.contains_key(id) && seen.insert(id.clone())
                })
                .collect()
        });
        let names = self.session.read(cx).names.clone();
        let session = self.session.clone();
        let mut extra: Vec<(String, String)> = Vec::new();
        for world_id in unnamed.iter() {
            if let Some(name) = names.world(world_id, &session, cx) {
                if !name.trim().is_empty() {
                    extra.push((world_id.clone(), name));
                }
            }
        }
        let s = self.session.read(cx);
        let inputs = ChartInputs {
            activity_rev: self.activity.rev(),
            day: &self.view_day,
            user: &scope.active_user,
            extra_worlds: &extra,
            solo_visible: self.solo_visible,
            no_friend_visible: self.no_friend_visible,
            collapsed: self.chart_collapsed,
            friends: &s.roster.friends,
            favorites: &s.roster.favorites,
        };
        if let Some(cache) = self.derived.chart.as_ref().filter(|c| c.matches(&inputs)) {
            return (cache.rows.clone(), cache.total);
        }
        let mut worlds = self.worlds.clone();
        worlds.extend(extra.iter().cloned());
        let raw_chart =
            build_chart_rows(&self.activity, &self.view_day, &scope.active_user, &worlds);
        let friends: HashSet<String> = s.roster.friends.keys().cloned().collect();
        let groups = build_detail_groups(
            &self.activity,
            &raw_chart,
            &scope.active_user,
            &friends,
            &s.roster.favorites,
        );
        let visible = filter_groups(&groups, self.solo_visible, self.no_friend_visible);
        let visible_keys: HashSet<String> = visible
            .iter()
            .flat_map(|group| group_keys(group, &scope.active_user))
            .collect();
        let total: f64 = raw_chart.iter().map(|r| r.visible_duration_ms).sum();
        let chart_rows = if self.chart_collapsed || raw_chart.is_empty() {
            Vec::new()
        } else if groups.is_empty() {
            raw_chart
        } else {
            raw_chart
                .into_iter()
                .filter(|row| visible_keys.contains(&activity_row_key(row)))
                .collect()
        };
        let cache = ChartCache::new(&inputs, chart_rows, total);
        let out = (cache.rows.clone(), cache.total);
        self.derived.chart = Some(cache);
        out
    }
}

#[cfg(test)]
mod route_param_tests {
    use super::*;

    #[test]
    fn a_reload_keeps_the_subject() {
        assert!(same_subject("e\0me\0you\x000", "e\0me\0you\x001"));
        assert!(!same_subject("e\0me\0you\x000", "e\0other\0you\x000"));
        assert!(!same_subject("", ""));
    }

    #[test]
    fn reloaded_rows_keep_their_ids() {
        let row = |uid, created: &str, time| HistoryRow {
            uid,
            base: InstanceRow {
                id: 0,
                created_at: created.into(),
                location: "wrld_1:2".into(),
                world_id: String::new(),
                world_name: String::new(),
                group_name: String::new(),
                time,
            },
            events: Vec::new(),
            last_ts: 0,
        };
        let old = [row(1, "a", 5), row(2, "b", 5)];
        let mut new = vec![row(7, "c", 1), row(8, "b", 9)];
        keep_uids(&old, &mut new);
        assert_eq!(new.iter().map(|r| r.uid).collect::<Vec<_>>(), [7, 2]);
    }

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn user_and_search() {
        let show = Show::from_params(&params(&[("userId", " usr_1 "), ("search", "abc")]));
        assert_eq!(show.user_id.as_deref(), Some("usr_1"));
        assert_eq!(show.search.as_deref(), Some("abc"));
        assert!(show.day.is_none() && show.visit.is_none());
    }

    #[test]
    fn day_and_visit() {
        let show = Show::from_params(&params(&[
            ("date", "2026-01-02"),
            ("location", "wrld_1:2"),
            ("at", "1500"),
        ]));
        assert_eq!(show.day.as_deref(), Some("2026-01-02"));
        assert_eq!(show.visit, Some(("wrld_1:2".to_string(), 1500.)));
    }

    #[test]
    fn empty_values_are_ignored() {
        assert_eq!(
            Show::from_params(&params(&[("userId", ""), ("date", " ")])),
            Show::default()
        );
    }
}
