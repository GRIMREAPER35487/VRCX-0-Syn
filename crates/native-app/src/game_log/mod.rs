//! The Game Log page (`GameLogPage` and `useGameLogPageController`): the
//! toolbar (view mode, type chips and menu, the search with its session
//! date range, refresh, expand / collapse all or the column menu), then
//! the Sessions view (`GameLogSessionsView`) or the paginated Table
//! (`GameLogTableShell`), with the load, error and empty states between.
//!
//! The rows come from the local game log (`gameLogRepository`):
//! `queryGameLog` is `GameLogQuery::{LookupRows, SearchRows,
//! RowsByLocation}`, `queryLatestSessions` is the sessions query.

pub(crate) mod rows;
mod sessions;
mod table;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EntityId, FocusHandle, Global, SharedString,
    Subscription, Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_contracts::game_log::GameLogEntryDeleteKind;
use vrcx_0_contracts::game_log_query::{
    GameLogQuery, GameLogQueryOutput, GameLogRowCursor, GameLogRowOutput, GameLogSearchPageOutput,
};
use vrcx_0_native_kit::components::{alert, AlertVariant, Button, ButtonVariant};
use vrcx_0_native_kit::data_table::{
    log_filter_entries, table_column_visibility_menu, DataTable, DataTableState, LogFilterCommands,
    Sort,
};
use vrcx_0_native_kit::date_time_range::{DateTimeRangePicker, DateTimeRangeValue, PickerLabels};
use vrcx_0_native_kit::dates::format_compact_date_time;
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::layout::{user_facing_error, Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::{
    loading_state, on_search_commit, page_body, page_scaffold, page_toolbar, page_toolbar_row,
    search_date_range_trigger, toolbar_actions, toolbar_icon_button, toolbar_refresh_button,
    toolbar_search_state, toolbar_segmented, toolbar_status, toolbar_views, LeadingChip,
    SegmentOption, ToolbarFilterChips, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use self::rows::{
    DEFAULT_PAGE_SIZES, FILTER_TYPES, SESSION_FILTER_TYPES, SESSION_LIMIT_MAX, SESSION_PAGE_SIZE,
};
use self::sessions::{
    build_entries, sessions_view, Ctx, Entry, OpenState, SessionList, SessionView, ViewArgs,
};
use crate::entity::actions;
use crate::entity::modal::{self, Confirm};
use crate::entity::table_prefs;
use crate::entity::text::date_prefs;
use crate::feed::table_store::TableStore;
use crate::revisions::{ConfigSeen, Seen, Topic};
use crate::session::Session;

/// The table's storage id (`getDataTableStorageKey('gameLog')`) and the
/// columns it sorts by (`DATE_AND_TYPE_SORT_COLUMN_IDS`).
const TABLE_ID: &str = "gameLog";
const SORT_IDS: [&str; 2] = ["created_at", "type"];
/// The shell route this page is shown on.
const ROUTE: &str = "game-log";
/// How often the page checks whether it was left.
const LEAVE_CHECK: Duration = Duration::from_secs(15);
/// A page not painted for this long is not on screen (two checks, each of
/// which makes a shown page paint).
const HIDDEN_AFTER: Duration = Duration::from_secs(30);

/// `GAME_LOG_SESSION_HEAD_QUERY_LIMIT`.
const HEAD_QUERY_LIMIT: usize = 3;
/// `GAME_LOG_SEARCH_PAGE_SIZE`.
const SEARCH_PAGE_SIZE: i64 = 100;

/// What a full load read.
enum Loaded {
    Sessions(Vec<rows::SessionDto>),
    Rows(Vec<GameLogRowOutput>),
    Page(GameLogSearchPageOutput),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// `GameLogViewMode`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Sessions,
    Table,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Sessions => "sessions",
            Mode::Table => "table",
        }
    }
}

/// The page's current row filters, set each render so table cells (built
/// by the kit with no page handle) can reach them.
struct GameLogCommands(EntityId, LogFilterCommands);
impl Global for GameLogCommands {}

/// The page's row filters for cells drawn elsewhere.
pub(super) fn table_commands(session: &Entity<Session>, cx: &App) -> LogFilterCommands {
    cx.try_global::<GameLogCommands>()
        .filter(|c| c.0 == session.entity_id())
        .map(|c| c.1.clone())
        .unwrap_or_default()
}

/// `openGameLogUser`: the user's dialog; a name with no id is looked up
/// among the current user, the friends and the game log's own records.
pub(super) fn open_game_log_user(
    user_id: &str,
    name: &str,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) {
    let (user_id, name) = (user_id.trim().to_string(), name.trim().to_string());
    if !user_id.is_empty() {
        actions::open_user((user_id, name), window, cx);
        return;
    }
    if name.is_empty() {
        return;
    }
    let s = session.read(cx);
    let lower = name.to_lowercase();
    let current = s
        .current_user
        .get("displayName")
        .and_then(Value::as_str)
        .filter(|n| n.to_lowercase() == lower)
        .and_then(|_| s.current_user.get("id").and_then(Value::as_str))
        .map(str::to_string);
    let friend = s
        .roster
        .friends
        .values()
        .find(|f| f.display_name.to_lowercase() == lower)
        .map(|f| f.id.clone());
    if let Some(id) = current.or(friend) {
        actions::open_user((id, name), window, cx);
        return;
    }
    let Some(backend) = s.backend.clone() else {
        return;
    };
    let lookup = name.clone();
    cx.spawn(async move |cx| {
        let found = backend
            .call(move |h| {
                h.local_data()
                    .game_log_query(GameLogQuery::UserIdFromDisplayName {
                        display_name: lookup,
                    })
                    .ok()
            })
            .await
            .flatten();
        let id = match found {
            Some(GameLogQueryOutput::UserIdFromDisplayName(id)) => id.trim().to_string(),
            _ => String::new(),
        };
        cx.update(|cx| {
            if id.is_empty() {
                let message = vrcx_0_native_kit::i18n::t_with(
                    "view.game_log.dynamic.no_user_id_was_found_for_value",
                    &[("value", name.clone())],
                    cx,
                );
                actions::toast(ToastKind::Info, message, cx);
            } else if let Some(window) = crate::platform::main_window::current(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    actions::open_user((id, name), window, cx)
                });
            }
        });
    })
    .detach();
}

/// The query the rows were loaded with, kept for live refreshes.
#[derive(Clone)]
struct Query {
    search: String,
    filters: Vec<String>,
    favorites: Vec<String>,
    date_from: String,
    date_to: String,
    user_id: String,
    max_table: i64,
    search_limit: i64,
}

/// What the session feeds into the query: the favourites (while
/// favourites-only) and `tableLimits`' `maxTableSize` and `searchLimit`.
#[derive(Clone, Default, PartialEq)]
struct SessionInputs {
    favorites: Vec<String>,
    max_table: i64,
    search_limit: i64,
}

pub struct GameLogPage {
    session: Entity<Session>,
    focus: FocusHandle,
    mode: Mode,
    /// The saved filters were read (`preferencesReady`).
    prefs_ready: bool,
    search: Entity<InputState>,
    /// `searchQuery`, committed with Enter.
    query: String,
    /// The type filters of each view and their favourites toggles.
    table_types: Vec<String>,
    session_types: Vec<String>,
    table_favorites: bool,
    session_favorites: bool,
    /// `sessionDateFrom` / `sessionDateTo`: UTC ISO times, or empty.
    date_from: String,
    date_to: String,
    load: Load,
    detail: String,
    rows: Vec<GameLogRowOutput>,
    sessions: Vec<Rc<rows::SessionDto>>,
    views: Rc<RefCell<Vec<SessionView>>>,
    entries: Rc<RefCell<Vec<Entry>>>,
    open: Rc<RefCell<OpenState>>,
    list: SessionList,
    /// `sessionLimit`.
    session_limit: usize,
    table: Entity<DataTableState<GameLogRowOutput>>,
    /// `deletingGameLogKey`.
    deleting: Rc<RefCell<String>>,
    request: u64,
    reset_key: u64,
    /// Whom the rows were loaded for.
    loaded_for: Option<SharedString>,
    /// The last account that was signed in.
    account: SharedString,
    /// Waiting for the favourites (`isFavoritesLoaded`).
    waiting_favorites: bool,
    /// The last query sessions were loaded with (`liveSessionQueryRef`).
    live_query: Option<Query>,
    live_pending: bool,
    /// A live event arrived during a full load (`liveReloadQueuedRef`).
    live_queued: bool,
    /// The session head re-read: owed, and in flight.
    head_queued: bool,
    head_running: bool,
    /// The table search paged with a keyset cursor (`searchPageQueryRef`,
    /// `searchCursorRef`).
    search_page: Option<Query>,
    search_cursor: Option<GameLogRowCursor>,
    has_more: bool,
    loading_older: bool,
    /// The table page the next search page failed to load on: not asked
    /// for again until the table leaves it.
    failed_page: Option<usize>,
    /// Deleted rows, so a head re-read does not bring them back
    /// (`removedRowKeysRef`).
    removed: HashSet<String>,
    /// `loadAllSearchResults` of the loaded search.
    load_all: bool,
    last_log_ms: f64,
    /// [`Session::game_log_rows`] as last seen.
    last_log_rows: u64,
    /// The saved column layout, sorting and page size.
    store: TableStore,
    /// The inputs the rows were loaded with.
    inputs_for: SessionInputs,
    /// The saved filters and layout, which the other game log view writes
    /// too.
    saved_seen: ConfigSeen,
    /// Records deleted or imported.
    log_seen: Seen,
    /// When the page was last drawn (on its route or in a dashboard).
    last_paint: Instant,
    _subs: Vec<Subscription>,
}

impl GameLogPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(None, window, cx);
        // The web page's session list lives with the page: leaving it
        // starts the next visit at one page of sessions again.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LEAVE_CHECK).await;
            if this
                .update(cx, |page, cx| page.drop_sessions_when_left(cx))
                .is_err()
            {
                break;
            }
        })
        .detach();
        let page = cx.entity().downgrade();
        let deleting: Rc<RefCell<String>> = Rc::default();
        let columns = table::columns(&session, page, deleting.clone());
        let table = cx.new(|_| {
            DataTableState::new(columns, Vec::new())
                .page_size(DEFAULT_PAGE_SIZES[1])
                .sort_by("created_at", true)
                .same_row(|a, b| {
                    a.row_id == b.row_id
                        && a.r#type == b.r#type
                        && a.created_at == b.created_at
                        && a.location == b.location
                        && a.data == b.data
                        && a.message == b.message
                })
        });
        let store = TableStore::new(TABLE_ID, &SORT_IDS, table.read(cx));
        let saved_seen = store.seen(&[
            "gameLogTableFilters",
            "gameLogSessionsFilters",
            "VRCX_gameLogTableVIPFilter",
            "VRCX_gameLogSessionsVIPFilter",
            "gameLogSessionsDateFrom",
            "gameLogSessionsDateTo",
            "gameLogViewMode",
        ]);
        let subs = vec![
            on_search_commit(&search, true, window, cx, |page, text, _, cx| {
                page.commit_search(text, cx)
            }),
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, table, cx| {
                page.store.changed(&table, &page.session, cx);
                page.saved_seen.mark();
                // `loadAllSearchResults` is a dependency of the load.
                if page.loaded_for.is_some() && page.wants_all_results(cx) != page.load_all {
                    page.reload(true, cx);
                }
                cx.notify()
            }),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            mode: Mode::Sessions,
            prefs_ready: false,
            search,
            query: String::new(),
            table_types: Vec::new(),
            session_types: Vec::new(),
            table_favorites: false,
            session_favorites: false,
            date_from: String::new(),
            date_to: String::new(),
            load: Load::Idle,
            detail: String::new(),
            rows: Vec::new(),
            sessions: Vec::new(),
            views: Rc::default(),
            entries: Rc::default(),
            open: Rc::default(),
            list: SessionList::new(),
            session_limit: SESSION_PAGE_SIZE,
            table,
            deleting,
            request: 0,
            reset_key: 0,
            loaded_for: None,
            account: SharedString::default(),
            waiting_favorites: false,
            live_query: None,
            live_pending: false,
            live_queued: false,
            head_queued: false,
            head_running: false,
            search_page: None,
            search_cursor: None,
            has_more: false,
            loading_older: false,
            failed_page: None,
            removed: HashSet::new(),
            load_all: false,
            last_log_ms: 0.,
            last_log_rows: 0,
            store,
            inputs_for: SessionInputs::default(),
            saved_seen,
            log_seen: Seen::new(Topic::GameLog),
            last_paint: Instant::now(),
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    // -------------------------------------------------------- State

    /// The filters of the current view (`queryFilterTypes`).
    fn active_types(&self) -> &[String] {
        match self.mode {
            Mode::Sessions => &self.session_types,
            Mode::Table => &self.table_types,
        }
    }

    /// `availableFilterTypes`.
    fn available_types(&self) -> &'static [&'static str] {
        match self.mode {
            Mode::Sessions => &SESSION_FILTER_TYPES,
            Mode::Table => &FILTER_TYPES,
        }
    }

    fn favorites_only(&self) -> bool {
        match self.mode {
            Mode::Sessions => self.session_favorites,
            Mode::Table => self.table_favorites,
        }
    }

    fn has_active_filters(&self) -> bool {
        !self.query.trim().is_empty()
            || self.favorites_only()
            || !self.active_types().is_empty()
            || (self.mode == Mode::Sessions
                && (!self.date_from.is_empty() || !self.date_to.is_empty()))
    }

    /// `isGameRunning`-independent: data for the current view is shown.
    fn has_data(&self) -> bool {
        match self.mode {
            Mode::Sessions => !self.sessions.is_empty(),
            Mode::Table => !self.rows.is_empty(),
        }
    }

    fn is_loading(&self) -> bool {
        self.load == Load::Running && !self.has_data()
    }

    fn is_error(&self) -> bool {
        self.load == Load::Error && !self.has_data()
    }

    fn sessions_visible(&self) -> bool {
        self.mode == Mode::Sessions
            && !self.sessions.is_empty()
            && !self.is_loading()
            && !self.is_error()
    }

    fn has_more_sessions(&self) -> bool {
        self.mode == Mode::Sessions
            && self.sessions.len() >= self.session_limit
            && self.session_limit < SESSION_LIMIT_MAX
    }

    fn loading_more_sessions(&self) -> bool {
        self.load == Load::Running && self.mode == Mode::Sessions && !self.sessions.is_empty()
    }

    // -------------------------------------------------------- Session

    /// Loads once signed in (after reading the saved filters), again for
    /// another user or when the favourites arrive, and refreshes
    /// (throttled to one a second) as the game log grows.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let compact = s.pref_str("tableDensity") == "compact";
        let user = s.user_id.clone();
        let log_ms = s.status.last_game_log_ms;
        let log_rows = s.game_log_rows;
        let loaded = s.roster.loaded;
        let ready = s.ready() && !s.preferences.is_null();
        self.table.update(cx, |t, _| t.set_compact(compact));
        if !user.is_empty() && self.account != user {
            // The search was the previous account's.
            if !std::mem::replace(&mut self.account, user.clone()).is_empty() {
                self.query.clear();
                let input = self.search.clone();
                cx.defer(move |cx| {
                    if let Some(window) = crate::platform::main_window::current(cx) {
                        let _ = window.update(cx, |_, window, cx| {
                            input.update(cx, |s, cx| s.set_value("", window, cx))
                        });
                    }
                });
            }
        }
        if !ready {
            if user.is_empty() && self.loaded_for.is_some() {
                self.loaded_for = None;
                let detail = t(
                    "view.game_log.empty.no_authenticated_user_is_available_for_the_game_log_snapshot",
                    cx,
                )
                .to_string();
                self.show_empty(detail, cx);
            }
            cx.notify();
            return;
        }
        if !self.prefs_ready {
            self.prefs_ready = true;
            self.last_log_ms = log_ms;
            self.last_log_rows = log_rows;
            self.read_saved(cx);
            return;
        }
        if self.loaded_for.as_ref() != Some(&user) || (self.waiting_favorites && loaded) {
            self.reload(true, cx);
        } else if self.loaded_for.is_some() && self.session_inputs(cx) != self.inputs_for {
            self.reload(false, cx);
        } else if log_ms != self.last_log_ms || log_rows != self.last_log_rows {
            self.last_log_ms = log_ms;
            self.last_log_rows = log_rows;
            self.schedule_live(cx);
        }
        cx.notify();
    }

    /// `useGameLogFilters`' reads (`gameLogTableFilters`,
    /// `VRCX_gameLogTableVIPFilter`, `gameLogSessionsFilters`,
    /// `VRCX_gameLogSessionsVIPFilter`, `gameLogSessionsDateFrom/To`,
    /// `gameLogViewMode`), then the first load.
    fn read_saved(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.prefs_ready = false;
            return;
        };
        let saved_table = self.store.read(&self.session, cx);
        cx.spawn(async move |this, cx| {
            let values = table_prefs::load_config(&backend).await;
            let get = |key: &str| table_prefs::config_value(&values, key);
            let types = |key: &str, allowed: &[&str]| -> Vec<String> {
                get(key)
                    .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| allowed.contains(&t.as_str()))
                    .collect()
            };
            let table_types = types("gameLogTableFilters", &FILTER_TYPES);
            let session_types = types("gameLogSessionsFilters", &SESSION_FILTER_TYPES);
            let flag = |key: &str| get(key).is_some_and(|v| v == "true");
            let table_favorites = flag("VRCX_gameLogTableVIPFilter");
            let session_favorites = flag("VRCX_gameLogSessionsVIPFilter");
            let date_from = get("gameLogSessionsDateFrom").unwrap_or_default();
            let date_to = get("gameLogSessionsDateTo").unwrap_or_default();
            let mode = match get("gameLogViewMode").as_deref() {
                None | Some("sessions") => Mode::Sessions,
                Some(_) => Mode::Table,
            };
            let saved = match saved_table {
                Some(read) => read.await,
                None => Value::Null,
            };
            let _ = this.update(cx, |page, cx| {
                let changed = page.table_types != table_types
                    || page.session_types != session_types
                    || page.table_favorites != table_favorites
                    || page.session_favorites != session_favorites
                    || page.date_from != date_from
                    || page.date_to != date_to
                    || page.mode != mode;
                page.table_types = table_types;
                page.session_types = session_types;
                page.table_favorites = table_favorites;
                page.session_favorites = session_favorites;
                page.date_from = date_from;
                page.date_to = date_to;
                page.mode = mode;
                let (sizes, size) = page.page_sizes(cx);
                page.table.update(cx, |t, _| {
                    page.store.apply(&saved, &sizes, size, t);
                });
                // Read again after the other view changed them.
                if page.loaded_for.is_some()
                    && (changed || page.wants_all_results(cx) != page.load_all)
                {
                    page.reload(true, cx);
                }
                page.on_session(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `tablePageSizes` and the starting size (`tablePageSize`, 20).
    fn page_sizes(&self, cx: &App) -> (Vec<usize>, usize) {
        table_prefs::page_sizes_and_size(&self.session.read(cx).preferences, |_| {
            DEFAULT_PAGE_SIZES[1]
        })
    }

    fn save(&mut self, entries: Vec<(&'static str, String)>, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_config(entries, cx));
        self.saved_seen.mark();
    }

    fn save_types(&mut self, cx: &mut Context<Self>) {
        let table = serde_json::to_string(&self.table_types).unwrap_or_else(|_| "[]".into());
        let sessions = serde_json::to_string(&self.session_types).unwrap_or_else(|_| "[]".into());
        self.save(
            vec![
                ("VRCX_gameLogTableFilters", table),
                ("VRCX_gameLogSessionsFilters", sessions),
                (
                    "VRCX_gameLogTableVIPFilter",
                    self.table_favorites.to_string(),
                ),
                (
                    "VRCX_gameLogSessionsVIPFilter",
                    self.session_favorites.to_string(),
                ),
            ],
            cx,
        );
    }

    // -------------------------------------------------------- Filters

    /// `setActiveSelectedTypes`: all of them means none.
    fn set_types(&mut self, types: Vec<String>, cx: &mut Context<Self>) {
        let mut next: Vec<String> = Vec::new();
        for t in types {
            if !next.contains(&t) {
                next.push(t);
            }
        }
        if next.len() == self.available_types().len() {
            next.clear();
        }
        match self.mode {
            Mode::Sessions => self.session_types = next,
            Mode::Table => self.table_types = next,
        }
        self.save_types(cx);
        self.reload(true, cx);
        cx.notify();
    }

    /// `toggleFavoritesOnly`.
    fn toggle_favorites(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Sessions => self.session_favorites = !self.session_favorites,
            Mode::Table => self.table_favorites = !self.table_favorites,
        }
        self.save_types(cx);
        self.reload(true, cx);
        cx.notify();
    }

    /// `changeViewMode`.
    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.save(vec![("gameLogViewMode", mode.name().to_string())], cx);
        self.reload(true, cx);
        cx.notify();
    }

    /// `commitSearchDraft`.
    fn commit_search(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text;
        self.reload(true, cx);
        cx.notify();
    }

    /// `clearSearch`.
    fn clear_search(&mut self, cx: &mut Context<Self>) {
        if self.query.is_empty() {
            return;
        }
        self.query.clear();
        self.reload(true, cx);
        cx.notify();
    }

    /// `applySearch`: the search text becomes `value`.
    fn apply_search(&mut self, value: String, cx: &mut Context<Self>) {
        let input = self.search.clone();
        let text = value.clone();
        cx.defer(move |cx| {
            if let Some(window) = crate::platform::main_window::current(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    input.update(cx, |s, cx| s.set_value(text, window, cx))
                });
            }
        });
        self.commit_search(value, cx);
    }

    /// `setSessionDateTimeRange`.
    fn set_date_range(&mut self, value: DateTimeRangeValue, cx: &mut Context<Self>) {
        match value.from {
            None => {
                self.date_from.clear();
                self.date_to.clear();
            }
            Some(from) => {
                self.date_from = iso_of(from);
                self.date_to = iso_of(value.to.unwrap_or(from));
            }
        }
        self.save(
            vec![
                ("VRCX_gameLogSessionsDateFrom", self.date_from.clone()),
                ("VRCX_gameLogSessionsDateTo", self.date_to.clone()),
            ],
            cx,
        );
        self.reload(true, cx);
        cx.notify();
    }

    /// `refreshGameLog`.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(true, cx);
        cx.notify();
    }

    // -------------------------------------------------------- Loading

    fn session_inputs(&self, cx: &App) -> SessionInputs {
        let s = self.session.read(cx);
        let limit = |key: &str| {
            s.preferences
                .pointer(&format!("/tableLimits/{key}"))
                .and_then(Value::as_i64)
                .filter(|n| *n > 0)
        };
        let favorites = if self.favorites_only() {
            let mut ids: Vec<String> = s.roster.favorites.iter().cloned().collect();
            ids.sort();
            ids
        } else {
            Vec::new()
        };
        SessionInputs {
            favorites,
            max_table: limit("maxTableSize").unwrap_or(500),
            search_limit: limit("searchLimit").unwrap_or(50_000),
        }
    }

    fn build_query(&self, cx: &App) -> Option<Query> {
        let inputs = self.session_inputs(cx);
        let s = self.session.read(cx);
        let (date_from, date_to) = if self.mode == Mode::Sessions {
            (self.date_from.clone(), self.date_to.clone())
        } else {
            Default::default()
        };
        Some(Query {
            search: self.query.trim().to_string(),
            filters: self.active_types().to_vec(),
            favorites: inputs.favorites,
            date_from,
            date_to,
            user_id: s.user_id.to_string(),
            max_table: inputs.max_table,
            search_limit: inputs.search_limit,
        })
    }

    /// `loadAllSearchResults`: a table search sorted some other way than
    /// newest first needs every result.
    fn wants_all_results(&self, cx: &App) -> bool {
        self.mode == Mode::Table
            && can_page_search(self.query.trim())
            && self
                .table
                .read(cx)
                .sorting()
                .is_some_and(|(id, dir)| &*id != "created_at" || dir != Sort::Desc)
    }

    /// The load effect of `useGameLogRows`. `reset` starts at the top and
    /// the first page (a new query); live reloads keep both.
    fn reload(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        if reset {
            self.reset_key += 1;
            self.session_limit = SESSION_PAGE_SIZE;
            self.table.update(cx, |t, _| t.first_page());
        }
        let s = self.session.read(cx);
        let user = s.user_id.clone();
        let backend = s.backend.clone();
        let favorites_loaded = s.roster.loaded;
        self.waiting_favorites = false;
        self.live_query = None;
        self.live_queued = false;
        self.reset_search_page();
        self.load_all = self.wants_all_results(cx);
        if user.is_empty() {
            let detail = t(
                "view.game_log.empty.no_authenticated_user_is_available_for_the_game_log_snapshot",
                cx,
            )
            .to_string();
            self.show_empty(detail, cx);
            return;
        }
        self.loaded_for = Some(user);
        self.inputs_for = self.session_inputs(cx);
        if self.favorites_only() && !favorites_loaded {
            self.waiting_favorites = true;
            let detail = t(
                "view.game_log.description.favorites_are_still_hydrating",
                cx,
            )
            .to_string();
            self.show_empty(detail, cx);
            return;
        }
        let (Some(backend), Some(query)) = (backend, self.build_query(cx)) else {
            return;
        };
        self.load = Load::Running;
        self.detail.clear();
        let mode = self.mode;
        let limit = self.session_limit;
        let paged = mode == Mode::Table && !self.load_all && can_page_search(&query.search);
        cx.spawn(async move |this, cx| {
            let q = query.clone();
            let result: Result<Loaded, String> = backend
                .call(move |h| match mode {
                    Mode::Sessions => query_sessions(h, &q, limit, false).map(Loaded::Sessions),
                    Mode::Table if paged => query_search_page(h, &q, None).map(Loaded::Page),
                    Mode::Table => query_rows(h, &q).map(Loaded::Rows),
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                match result {
                    Ok(loaded) => {
                        page.rows.clear();
                        page.sessions.clear();
                        match loaded {
                            Loaded::Sessions(sessions) => {
                                page.sessions = sessions.into_iter().map(Rc::new).collect();
                                page.live_query = Some(query);
                            }
                            Loaded::Rows(rows) => page.rows = rows,
                            Loaded::Page(out) => {
                                page.rows = out.rows;
                                page.has_more = out.next_cursor.is_some();
                                page.search_cursor = out.next_cursor;
                                page.search_page = Some(query);
                            }
                        }
                        page.sync_views(cx);
                        page.load = Load::Ready;
                        page.detail.clear();
                    }
                    Err(error) => {
                        page.rows.clear();
                        page.sessions.clear();
                        page.sync_views(cx);
                        page.load = Load::Error;
                        let fallback = t("view.game_log.error.game_log_failed_to_load", cx);
                        page.detail = user_facing_error(&error, &fallback);
                    }
                }
                if std::mem::take(&mut page.live_queued) {
                    page.reload(false, cx);
                } else {
                    page.drain_session_head(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reset_search_page(&mut self) {
        self.search_page = None;
        self.search_cursor = None;
        self.has_more = false;
        self.loading_older = false;
        self.failed_page = None;
    }

    /// The table is on its last loaded page: the next search page.
    fn load_next_page(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Table {
            return;
        }
        let table = self.table.read(cx);
        let page = table.page();
        let shown = (page + 1) * table.rows_per_page();
        // Called from `render`: a failed load must not ask again by itself.
        if self.failed_page == Some(page) {
            return;
        }
        self.failed_page = None;
        if shown >= self.rows.len() {
            self.load_older(cx);
        }
    }

    /// `loadOlder`: the page after the cursor.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.loading_older || !self.has_more || self.load != Load::Ready {
            return;
        }
        let (Some(query), Some(cursor), Some(backend)) = (
            self.search_page.clone(),
            self.search_cursor.clone(),
            self.session.read(cx).backend.clone(),
        ) else {
            return;
        };
        self.loading_older = true;
        let request = self.request;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| query_search_page(h, &query, Some(cursor)))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loading_older = false;
                match result {
                    Some(Ok(out)) => {
                        page.has_more = out.next_cursor.is_some();
                        page.search_cursor = out.next_cursor;
                        append_unique_rows(&mut page.rows, out.rows);
                        let rows = page.rows.clone();
                        page.table.update(cx, |t, _| t.set_rows(rows));
                    }
                    // `has_more` stays: coming back to this page asks again.
                    failed => {
                        page.failed_page = Some(page.table.read(cx).page());
                        let error = failed.and_then(Result::err).unwrap_or_default();
                        let fallback = t("view.game_log.error.game_log_failed_to_load", cx);
                        let message = user_facing_error(&error, &fallback);
                        actions::toast(ToastKind::Error, message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A live event on a paged search: the first page again, its new rows
    /// put on top (`refreshSearchPageHead`, `mergeSearchPageHead`).
    fn refresh_search_head(&mut self, query: Query, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let request = self.request;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| query_search_page(h, &query, None))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                let head_has_more;
                let head = match result {
                    Some(Ok(out)) => {
                        head_has_more = out.next_cursor.is_some();
                        out.rows
                    }
                    _ => {
                        page.reload(false, cx);
                        return;
                    }
                };
                let count = page.rows.len();
                if !merge_search_head(&mut page.rows, head, head_has_more, &page.removed) {
                    page.reload(false, cx);
                } else if page.rows.len() != count {
                    let rows = page.rows.clone();
                    page.table.update(cx, |t, _| t.set_rows(rows));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Drops the loaded data and idles with `detail` as the empty text.
    fn show_empty(&mut self, detail: String, cx: &mut Context<Self>) {
        // Whatever is in flight is for the dropped data.
        self.request += 1;
        self.reset_search_page();
        self.rows.clear();
        self.sessions.clear();
        self.sync_views(cx);
        self.load = Load::Idle;
        self.detail = detail;
    }

    /// Pushes the loaded data to the table and the sessions list.
    fn sync_views(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows.clone();
        self.table.update(cx, |t, _| t.set_rows(rows));
        *self.views.borrow_mut() = self
            .sessions
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, dto)| SessionView::new(dto, i))
            .collect();
        self.rebuild_entries();
    }

    /// Rebuilds the sessions list's entries from the open states.
    fn rebuild_entries(&mut self) {
        let (entries, keys) = build_entries(&self.views.borrow(), &self.open.borrow());
        *self.entries.borrow_mut() = entries;
        self.list.set_rows(keys, format!("gl-{}", self.reset_key));
    }

    /// Off screen: keep only the first page of sessions (`sessionLimit`
    /// back to its default, as the web page's unmount).
    fn drop_sessions_when_left(&mut self, cx: &mut Context<Self>) {
        if self.session_limit <= SESSION_PAGE_SIZE && self.sessions.len() <= SESSION_PAGE_SIZE {
            return;
        }
        let route = cx
            .try_global::<crate::platform::main_window::RouteReader>()
            .map(|reader| reader.0.clone())
            .and_then(|read| read(cx));
        // A dashboard panel shows this page under another route.
        if route.as_deref() == Some(ROUTE)
            || self.load == Load::Running
            || self.last_paint.elapsed() <= HIDDEN_AFTER
        {
            // A page still on screen paints again before the next check.
            cx.notify();
            return;
        }
        self.session_limit = SESSION_PAGE_SIZE;
        self.sessions.truncate(SESSION_PAGE_SIZE);
        self.sync_views(cx);
    }

    /// `loadMoreSessions`: the limit grows by a page.
    pub(super) fn load_more_sessions(&mut self, cx: &mut Context<Self>) {
        if !self.has_more_sessions() || self.load == Load::Running {
            return;
        }
        self.session_limit = (self.session_limit + SESSION_PAGE_SIZE).min(SESSION_LIMIT_MAX);
        self.reload(false, cx);
    }

    /// The live refresh (`useThrottledValue` of the game log events):
    /// at most one a second.
    fn schedule_live(&mut self, cx: &mut Context<Self>) {
        if self.live_pending {
            return;
        }
        self.live_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(rows::LIVE_REFRESH_MS))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.live_pending = false;
                page.live_refresh(cx);
            });
        })
        .detach();
    }

    /// `handleLiveGameLogEvent`: the sessions' newest few are re-read and
    /// merged (`mergeGameLogSessionHead`); the table reloads.
    fn live_refresh(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Sessions && self.load != Load::Error {
            self.head_queued = true;
            self.drain_session_head(cx);
            return;
        }
        if let Some(query) = self.search_page.clone() {
            if self.load == Load::Ready {
                self.refresh_search_head(query, cx);
                return;
            }
        }
        if self.load == Load::Running {
            self.live_queued = true;
            return;
        }
        self.reload(false, cx);
    }

    /// `drainSessionHeadRefresh`: one head re-read at a time, after any
    /// full load.
    fn drain_session_head(&mut self, cx: &mut Context<Self>) {
        if !self.head_queued || self.head_running || self.load == Load::Running {
            return;
        }
        self.head_queued = false;
        let (Some(query), Some(backend)) = (
            self.live_query.clone(),
            self.session.read(cx).backend.clone(),
        ) else {
            return;
        };
        self.head_running = true;
        let request = self.request;
        let limit = self.session_limit;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| query_sessions(h, &query, HEAD_QUERY_LIMIT, true))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.head_running = false;
                if page.request == request {
                    match result {
                        Some(Ok(head)) => {
                            let merged = merge_session_head(&page.sessions, &head, limit);
                            if merged != page.sessions {
                                page.sessions = merged;
                                page.sync_views(cx);
                                cx.notify();
                            }
                        }
                        _ => page.reload(false, cx),
                    }
                }
                page.drain_session_head(cx);
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Sessions

    /// `onSessionOpenChange`.
    pub(super) fn set_session_open(&mut self, key: &str, open: bool, cx: &mut Context<Self>) {
        self.open
            .borrow_mut()
            .overrides
            .insert(key.to_string(), open);
        self.rebuild_entries();
        cx.notify();
    }

    fn all_sessions_open(&self) -> bool {
        let open = self.open.borrow();
        self.views.borrow().iter().all(|v| open.is_open(&v.key))
    }

    /// `toggleAll`.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        let all = self.all_sessions_open();
        {
            let mut open = self.open.borrow_mut();
            open.overrides.clear();
            open.collapsed_all = all;
        }
        self.rebuild_entries();
        cx.notify();
    }

    pub(super) fn toggle_group(&mut self, key: &str, cx: &mut Context<Self>) {
        toggle_key(&mut self.open.borrow_mut().groups, key);
        self.rebuild_entries();
        cx.notify();
    }

    pub(super) fn toggle_videos(&mut self, key: &str, cx: &mut Context<Self>) {
        toggle_key(&mut self.open.borrow_mut().videos_closed, key);
        self.rebuild_entries();
        cx.notify();
    }

    pub(super) fn toggle_videos_all(&mut self, key: &str, cx: &mut Context<Self>) {
        toggle_key(&mut self.open.borrow_mut().videos_all, key);
        self.rebuild_entries();
        cx.notify();
    }

    // -------------------------------------------------------- Row actions

    /// `deleteGameLogRow`: confirms (unless Shift skips it), removes the
    /// entry from the local game log and from the table.
    pub(super) fn delete_row(
        &mut self,
        row: GameLogRowOutput,
        skip_confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = rows::row_key(&row);
        if !rows::can_delete(&row) || key.is_empty() || !self.deleting.borrow().is_empty() {
            return;
        }
        if skip_confirm {
            self.start_delete(row, key, cx);
            return;
        }
        let detail = rows::describe_detail(&row);
        let description = [
            detail,
            rows::kind_of(&row),
            row.created_at.trim().to_string(),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_default();
        let page = cx.entity().downgrade();
        modal::confirm(
            Confirm {
                details: String::new(),
                title: t("view.game_log.modal.delete_game_log_row", cx).to_string(),
                description,
                confirm_text: t("common.actions.delete", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: true,
            },
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |p, cx| p.start_delete(row, key, cx));
                }
            },
            window,
            cx,
        );
    }

    fn start_delete(&mut self, row: GameLogRowOutput, key: String, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        *self.deleting.borrow_mut() = key.clone();
        cx.notify();
        let kind = match row.r#type.as_str() {
            "VideoPlay" => Some(GameLogEntryDeleteKind::VideoPlay),
            "Event" => Some(GameLogEntryDeleteKind::Event),
            "External" => Some(GameLogEntryDeleteKind::External),
            "StringLoad" => Some(GameLogEntryDeleteKind::StringLoad),
            "ImageLoad" => Some(GameLogEntryDeleteKind::ImageLoad),
            _ => None,
        };
        let entry = serde_json::to_value(&row).unwrap_or(Value::Null);
        cx.spawn(async move |this, cx| {
            let result: Result<(), String> = match kind {
                Some(kind) => backend
                    .call(move |h| {
                        h.local_data()
                            .game_log_entry_delete(kind, entry)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
                None => Ok(()),
            };
            let _ = this.update(cx, |page, cx| {
                page.deleting.borrow_mut().clear();
                match result {
                    Ok(()) => {
                        // `removeRowByKey`.
                        page.rows.retain(|r| rows::row_key(r) != key);
                        page.removed.insert(key);
                        let rows = page.rows.clone();
                        page.table.update(cx, |t, _| t.set_rows(rows));
                        crate::revisions::bump(Topic::GameLog, cx);
                        page.log_seen.mark();
                        let message = t("view.game_log.success.game_log_row_deleted", cx);
                        actions::toast(ToastKind::Success, message, cx);
                    }
                    Err(error) => {
                        let title = if error.trim().is_empty() {
                            t("view.game_log.toast.failed_to_delete_game_log_row", cx).to_string()
                        } else {
                            error
                        };
                        actions::toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------- Commands

    /// `rowFilterCommands`.
    fn commands(&self, cx: &mut Context<Self>) -> LogFilterCommands {
        let page = cx.entity().downgrade();
        let available: Vec<String> = self
            .available_types()
            .iter()
            .map(|t| t.to_string())
            .collect();
        let current: Vec<String> = if self.active_types().is_empty() {
            available.clone()
        } else {
            self.active_types().to_vec()
        };
        let pg = page.clone();
        let only_user = Rc::new(
            move |(id, _): (String, String), _: &mut Window, cx: &mut App| {
                let _ = pg.update(cx, |p, cx| p.apply_search(id, cx));
            },
        );
        let av = available.clone();
        let can_filter =
            Rc::new(move |kind: &str| av.contains(&rows::resolve_filter_type(kind).to_string()));
        let pg = page.clone();
        let av = available;
        let only_type = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            let kind = rows::resolve_filter_type(&kind).to_string();
            if av.contains(&kind) {
                let _ = pg.update(cx, |p, cx| p.set_types(vec![kind], cx));
            }
        });
        let cur = current.clone();
        let can_exclude =
            Rc::new(move |kind: &str| cur.iter().any(|f| *f != rows::resolve_filter_type(kind)));
        let pg = page.clone();
        let exclude = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            let kind = rows::resolve_filter_type(&kind).to_string();
            let next: Vec<String> = current.iter().filter(|f| **f != kind).cloned().collect();
            let _ = pg.update(cx, |p, cx| p.set_types(next, cx));
        });
        let pg = page;
        let only_world = Rc::new(move |world: String, _: &mut Window, cx: &mut App| {
            let _ = pg.update(cx, |p, cx| p.apply_search(world, cx));
        });
        LogFilterCommands {
            only_user: Some(only_user),
            add_user_to_scope: None,
            can_filter_type: Some(can_filter),
            only_type: Some(only_type),
            can_exclude_type: Some(can_exclude),
            exclude_type: Some(exclude),
            only_world: Some(only_world),
        }
    }
}

// ------------------------------------------------------------ Queries

/// The query's type filters without repeats, in order.
fn unique_filters(q: &Query) -> Vec<String> {
    let mut filters: Vec<String> = Vec::new();
    for f in &q.filters {
        if !filters.contains(f) {
            filters.push(f.clone());
        }
    }
    filters
}

/// The query's favourite user ids, trimmed, without blanks or repeats.
fn unique_favorites(q: &Query) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in q.favorites.iter().map(|v| v.trim().to_string()) {
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// `gameLogRepository.queryGameLog`.
fn query_rows(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    q: &Query,
) -> Result<Vec<GameLogRowOutput>, String> {
    let filters = unique_filters(q);
    let vip = unique_favorites(q);
    let query = if q.search.is_empty() {
        GameLogQuery::LookupRows {
            filters,
            vip_list: vip,
            max_entries: Some(q.max_table),
            max_rows: Some(q.max_table),
        }
    } else if q.search.starts_with("wrld_") || q.search.starts_with("grp_") {
        // `getGameLogByLocation`.
        GameLogQuery::RowsByLocation {
            instance_id: q.search.clone(),
            current_user_id: q.user_id.trim().to_string(),
            filters,
            vip_list: vip,
            max_entries: Some(q.search_limit),
            max_rows: Some(q.search_limit),
        }
    } else {
        GameLogQuery::SearchRows {
            search: q.search.clone(),
            current_user_id: q.user_id.trim().to_string(),
            filters,
            vip_list: vip,
            max_entries: Some(q.search_limit),
            max_rows: Some(q.search_limit),
        }
    };
    match h
        .local_data()
        .game_log_query(query)
        .map_err(|e| e.to_string())?
    {
        GameLogQueryOutput::LookupRows(r)
        | GameLogQueryOutput::SearchRows(r)
        | GameLogQueryOutput::RowsByLocation(r) => Ok(r),
        _ => Ok(Vec::new()),
    }
}

/// `canPageGameLogSearch`: a search that is not a world or group id.
fn can_page_search(search: &str) -> bool {
    !search.is_empty() && !search.starts_with("wrld_") && !search.starts_with("grp_")
}

/// `gameLogRepository.queryGameLogSearchPage`.
fn query_search_page(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    q: &Query,
    cursor: Option<GameLogRowCursor>,
) -> Result<GameLogSearchPageOutput, String> {
    let query = GameLogQuery::SearchPage {
        search: q.search.clone(),
        current_user_id: q.user_id.trim().to_string(),
        filters: unique_filters(q),
        vip_list: unique_favorites(q),
        limit: SEARCH_PAGE_SIZE,
        cursor,
    };
    match h
        .local_data()
        .game_log_query(query)
        .map_err(|e| e.to_string())?
    {
        GameLogQueryOutput::SearchPage(page) => Ok(page),
        _ => Err("unexpected game log query output".into()),
    }
}

/// `appendUniqueGameLogRows` at the end.
fn append_unique_rows(current: &mut Vec<GameLogRowOutput>, page: Vec<GameLogRowOutput>) {
    let seen: HashSet<String> = current.iter().map(rows::row_key).collect();
    current.extend(
        page.into_iter()
            .filter(|row| !seen.contains(&rows::row_key(row))),
    );
}

/// `mergeSearchPageHead`: the head's new rows go on top. `false` (reload)
/// when more rows follow the head and none of it reaches the loaded ones.
fn merge_search_head(
    current: &mut Vec<GameLogRowOutput>,
    head: Vec<GameLogRowOutput>,
    head_has_more: bool,
    removed: &HashSet<String>,
) -> bool {
    let loaded: HashSet<String> = current.iter().map(rows::row_key).collect();
    let reaches = head.iter().any(|row| {
        let key = rows::row_key(row);
        loaded.contains(&key) || removed.contains(&key)
    });
    if head_has_more && !current.is_empty() && !reaches {
        return false;
    }
    let mut next: Vec<GameLogRowOutput> = head
        .into_iter()
        .filter(|row| {
            let key = rows::row_key(row);
            !loaded.contains(&key) && !removed.contains(&key)
        })
        .collect();
    if !next.is_empty() {
        next.append(current);
        *current = next;
    }
    true
}

/// `gameLogRepository.queryLatestSessions` (`appGameLogSessionsQuery`).
fn query_sessions(
    h: &vrcx_0_runtime_host_desktop::DesktopRuntimeHostState,
    q: &Query,
    limit: usize,
    live_head: bool,
) -> Result<Vec<rows::SessionDto>, String> {
    let ids = unique_favorites(q);
    let filters = unique_filters(q);
    let input = json!({
        "search": q.search,
        "filters": filters,
        "favoriteUserIds": ids,
        "dateFrom": q.date_from,
        "dateTo": q.date_to,
        "limit": limit.clamp(1, 1000),
        "maxTableSize": q.max_table,
        "searchLimit": q.search_limit,
        "liveHead": live_head,
    });
    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
    let out = h
        .local_data()
        .game_log_sessions_query(input)
        .map_err(|e| e.to_string())?;
    // Through JSON text, not a `Value` tree: a thousand sessions' events as
    // `Value`s take several times the memory of the text.
    let bytes = serde_json::to_vec(&out).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// `mergeGameLogSessionHead`: the newest sessions, re-read, replace the
/// ones they overlap; the older ones stay.
fn merge_session_head(
    current: &[Rc<rows::SessionDto>],
    head: &[rows::SessionDto],
    limit: usize,
) -> Vec<Rc<rows::SessionDto>> {
    let trusted: &[rows::SessionDto] = if head.len() >= HEAD_QUERY_LIMIT {
        &head[..HEAD_QUERY_LIMIT - 1]
    } else {
        head
    };
    let Some(oldest) = trusted.last() else {
        return current.to_vec();
    };
    let stream = |s: &rows::SessionDto| {
        (
            vrcx_0_native_kit::dates::parse_date(&s.created_at)
                .map(|t| t.as_millisecond())
                .unwrap_or(0),
            s.id.unwrap_or(0),
        )
    };
    // An unchanged session keeps its copy (`replaceEqualDeep`).
    let mut next: Vec<Rc<rows::SessionDto>> = trusted
        .iter()
        .map(|session| {
            current
                .iter()
                .find(|c| c.as_ref() == session)
                .cloned()
                .unwrap_or_else(|| Rc::new(session.clone()))
        })
        .collect();
    next.extend(
        current
            .iter()
            .filter(|s| stream(s) < stream(oldest))
            .cloned(),
    );
    next.truncate(limit);
    next
}

/// Flips `key`'s membership in `set`.
fn toggle_key(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_string());
    }
}

/// `date.toISOString()` of a local wall time.
fn iso_of(local: NaiveDateTime) -> String {
    Local
        .from_local_datetime(&local)
        .earliest()
        .map(|t| {
            t.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Millis, true)
        })
        .unwrap_or_default()
}

/// `new Date(iso)` as a local wall time.
fn local_of(iso: &str) -> Option<NaiveDateTime> {
    chrono::DateTime::parse_from_rfc3339(iso.trim())
        .ok()
        .map(|t| t.with_timezone(&Local).naive_local())
}

// ------------------------------------------------------------ Rendering

impl GameLogPage {
    /// `GameLogTypeFilterMenu`.
    fn type_menu(&self, cx: &mut Context<Self>) -> DropdownMenu {
        let page = cx.entity().downgrade();
        let active = self.active_types().to_vec();
        let favorites = self.favorites_only();
        let available = self.available_types();
        let mut menu = DropdownMenu::new(
            "gl-types",
            Button::new("gl-types-button", t("table.gameLog.type", cx))
                .variant(if !active.is_empty() || favorites {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Outline
                })
                .icon_end("chevron-down"),
        )
        .width(224.);
        {
            let pg = page.clone();
            menu = menu
                .entry(
                    MenuItem::new(t("view.game_log.label.favorites_only", cx))
                        .checked(favorites)
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.toggle_favorites(cx));
                        }),
                )
                .separator()
                .label(t("table.gameLog.type", cx));
            let pg = page.clone();
            menu = menu
                .entry(
                    MenuItem::new(t("view.search.avatar.all", cx))
                        .checked(active.is_empty())
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.set_types(Vec::new(), cx));
                        }),
                )
                .separator();
        }
        for kind in available {
            let pg = page.clone();
            let checked = active.iter().any(|a| a == kind);
            let current = active.clone();
            let kind = kind.to_string();
            let all: Vec<String> = available.iter().map(|t| t.to_string()).collect();
            menu = menu.entry(
                MenuItem::new(t(&format!("view.game_log.filters.{kind}"), cx))
                    .checked(checked)
                    .keep_open()
                    .on_select(move |_, cx| {
                        // The picked types in menu order.
                        let picked: Vec<String> = all
                            .iter()
                            .filter(|a| {
                                if **a == kind {
                                    !checked
                                } else {
                                    current.contains(a)
                                }
                            })
                            .cloned()
                            .collect();
                        let _ = pg.update(cx, |p, cx| p.set_types(picked, cx));
                    }),
            );
        }
        menu
    }

    /// `GameLogToolbar`.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let table_mode = self.mode == Mode::Table;
        let available = self.available_types();
        let active = self.active_types().to_vec();

        let pg = page.clone();
        let view = toolbar_segmented(
            "gl-view",
            &[
                SegmentOption::new(t("view.game_log.label.sessions", cx)).icon("logs"),
                SegmentOption::new(t("view.game_log.label.table", cx)).icon("table-2"),
            ],
            Some(usize::from(table_mode)),
            true,
            move |i, _, cx| {
                let mode = if i == 1 { Mode::Table } else { Mode::Sessions };
                let _ = pg.update(cx, |p, cx| p.set_mode(mode, cx));
            },
        );
        let chips = {
            let (pg, pg2) = (page.clone(), page.clone());
            let labels: Vec<SharedString> = available
                .iter()
                .map(|k| t(&format!("view.game_log.filters.{k}"), cx))
                .collect();
            let selected: Vec<usize> = active
                .iter()
                .filter_map(|a| available.iter().position(|k| k == a))
                .collect();
            ToolbarFilterChips::new("gl-chips", labels, selected)
                .leading(LeadingChip {
                    label: t("view.game_log.label.favorites_only", cx),
                    icon: "star-filled".into(),
                    pressed: self.favorites_only(),
                    disabled: false,
                    on_pressed_change: Rc::new(move |_, _, cx| {
                        let _ = pg.update(cx, |p, cx| p.toggle_favorites(cx));
                    }),
                })
                .on_change(move |picked, _, cx| {
                    let types: Vec<String> = picked
                        .into_iter()
                        .filter_map(|i| {
                            let page_available =
                                pg2.read_with(cx, |p, _| p.available_types()).ok()?;
                            page_available.get(i).map(|k| k.to_string())
                        })
                        .collect();
                    let _ = pg2.update(cx, |p, cx| p.set_types(types, cx));
                })
        };

        // `GameLogDateRangeFilter`.
        let date_range = (!table_mode).then(|| {
            let s = self.session.read(cx);
            let prefs = date_prefs(s);
            let today = Local::now().date_naive();
            let week_start = s.week_start();
            let value = DateTimeRangeValue {
                from: local_of(&self.date_from),
                to: local_of(&self.date_to),
            };
            let labels = PickerLabels {
                placeholder: t("view.game_log.label.session_date_range", cx),
                start: t("view.game_log.label.start", cx),
                end: t("view.game_log.label.end", cx),
                clear: t("common.actions.clear", cx),
                confirm: t("common.actions.confirm", cx),
            };
            let tip = t("view.game_log.label.session_date_range", cx);
            let pg = page.clone();
            DateTimeRangePicker::new("gl-dates", value, labels, today, move |state| {
                search_date_range_trigger("gl-dates-trigger", tip, state.active)
            })
            .format(move |d| {
                let iso = iso_of(d);
                format_compact_date_time(iso.as_str(), &prefs)
            })
            .max_days(rows::DATE_RANGE_MAX_DAYS)
            .minute_step(15)
            .disabled_after(today)
            .week_start(week_start)
            .align(Align::End)
            .on_change(move |value, _, cx| {
                let _ = pg.update(cx, |p, cx| p.set_date_range(value, cx));
            })
        });
        let pg = page.clone();
        let mut search = ToolbarSearch::new("gl-search", &self.search).on_clear(move |_, cx| {
            let _ = pg.update(cx, |p, cx| p.clear_search(cx));
        });
        if let Some(dates) = date_range {
            search = search.trailing(dates);
        }

        // Refresh, expand / collapse all, the column menu.
        let pg = page.clone();
        let can_refresh = !self.session.read(cx).user_id.is_empty();
        let refresh = toolbar_refresh_button(
            "gl-refresh",
            self.load == Load::Running,
            !can_refresh,
            move |_, cx| {
                let _ = pg.update(cx, |p, cx| p.refresh(cx));
            },
            cx,
        );
        let all_open = self.all_sessions_open();
        let can_toggle = self.sessions_visible();
        let pg = page;
        let expand = (!table_mode).then(|| {
            toolbar_icon_button(
                "gl-expand",
                if all_open {
                    "chevrons-down-up"
                } else {
                    "chevrons-up-down"
                },
                t(
                    if all_open {
                        "view.game_log.sessions.collapse_all"
                    } else {
                        "view.game_log.sessions.expand_all"
                    },
                    cx,
                ),
                false,
                !can_toggle,
                false,
                move |_, _, cx| {
                    let _ = pg.update(cx, |p, cx| p.toggle_all(cx));
                },
            )
        });
        let columns = table_mode
            .then(|| table_column_visibility_menu("gl-columns", &self.table, cx))
            .flatten();

        let detail = (!self.detail.is_empty()).then(|| {
            let fallback = t("view.game_log.error.game_log_failed_to_load", cx);
            toolbar_status(user_facing_error(&self.detail, &fallback), cx)
        });
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(
                        toolbar_views()
                            .flex_wrap()
                            .child(view)
                            .child(chips)
                            .child(self.type_menu(cx)),
                    )
                    .child(search)
                    .child(
                        toolbar_actions()
                            .child(refresh)
                            .children(expand)
                            .children(columns),
                    ),
            )
            .children(detail)
            .into_any_element()
    }

    /// The empty state: no match for the filters, or no history yet.
    fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let sessions = self.mode == Mode::Sessions;
        if self.has_active_filters() {
            let description = if self.favorites_only() && !self.session.read(cx).roster.loaded {
                t(
                    "view.game_log.description.favorites_are_still_hydrating",
                    cx,
                )
            } else if sessions {
                t(
                    "view.game_log.description.broaden_the_filters_or_search_query_to_see_more_recent_sessions",
                    cx,
                )
            } else {
                t(
                    "view.game_log.description.broaden_the_filters_or_search_query_to_see_more_results",
                    cx,
                )
            };
            return Empty::new(t(
                if sessions {
                    "view.game_log.empty.no_game_log_sessions_match_the_current_filters"
                } else {
                    "view.game_log.empty.no_game_log_rows_match_the_current_filters"
                },
                cx,
            ))
            .variant(EmptyVariant::Page)
            .icon("search-x")
            .description(description)
            .into_any_element();
        }
        // `resolveNoHistoryCopy`: unsupported hosts have no ingest, a
        // disabled log asks to be enabled, and an unreadable log folder
        // points at the manual import.
        let disabled = self.session.read(cx).pref_bool("gameLogDisabled", false);
        let ingest = vrcx_0_host_desktop::host_capabilities::current_host_capabilities()
            .runtime_game_log_ingest;
        let import = (
            "view.settings.advanced.advanced_ui.import_recovery.game_log.label",
            "advanced.import-recovery.gamelog-import",
        );
        let (description, action) = if !ingest.supported {
            ("empty_state.game_log_unsupported_description", None)
        } else if disabled {
            (
                "empty_state.game_log_disabled_description",
                Some((
                    "empty_state.game_log_enable_action",
                    "advanced.storage.gamelog",
                )),
            )
        } else if !ingest.available {
            ("empty_state.game_log_unavailable_description", Some(import))
        } else {
            ("empty_state.game_log_description", Some(import))
        };
        let empty = Empty::new(t("empty_state.game_log_title", cx))
            .variant(EmptyVariant::Page)
            .icon("history")
            .description(t(description, cx));
        let empty = match action {
            Some((label, setting)) => empty.child(
                Button::new("gl-empty-action", t(label, cx))
                    .variant(ButtonVariant::Outline)
                    .size(vrcx_0_native_kit::components::ButtonSize::Sm)
                    .on_click(move |_, window, cx| {
                        // `navigate(getSettingDeepLinkPath(settingId))`.
                        crate::route_params::navigate_with(
                            "settings",
                            &[("tab", "advanced"), ("setting", setting)],
                            window,
                            cx,
                        )
                    }),
            ),
            None => empty,
        };
        empty.into_any_element()
    }

    /// `GameLogTableShell`: the table, its summary and pagination.
    fn table_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let striped = self.session.read(cx).pref_bool("dataTableStriped", false);
        let (sizes, _) = self.page_sizes(cx);
        let commands = cx
            .try_global::<GameLogCommands>()
            .map(|c| c.1.clone())
            .unwrap_or_default();
        let total = self.rows.len();
        let shown = {
            // A single page shows every row.
            let t = self.table.read(cx);
            let page_size = t.rows_per_page();
            if t.page_count() <= 1 {
                total
            } else {
                total.saturating_sub(t.page() * page_size).min(page_size)
            }
        };
        let p = theme(cx).palette().clone();
        let summary = t_count(
            "view.game_log.label.showing_summary",
            total as i64,
            &[("shown", shown.to_string()), ("count", total.to_string())],
            cx,
        );
        // No row count while more pages may follow.
        let summary = if self.has_more {
            Vec::new()
        } else {
            table_prefs::bold_runs(&summary, &p)
        };
        DataTable::new("gl-table", &self.table)
            .page_sizes(sizes)
            .pages_unknown(self.has_more)
            .striped(striped)
            .row_menu(move |row, cx| {
                let kind = rows::kind_of(row);
                let label = if kind.is_empty() {
                    String::new()
                } else {
                    t(
                        &format!("view.game_log.filters.{}", rows::resolve_filter_type(&kind)),
                        cx,
                    )
                    .to_string()
                };
                log_filter_entries(&rows::filter_target(row, label), &commands, cx)
            })
            .footer_start(
                div()
                    .flex()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .children(summary),
            )
            .page_keys_scope(&self.focus)
            .size_full()
            .into_any_element()
    }
}

impl Render for GameLogPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_paint = Instant::now();
        // The other game log view wrote the saved filters or layout.
        if self.prefs_ready && self.saved_seen.changed() {
            self.read_saved(cx);
        }
        // Records deleted or imported elsewhere: all of it again, not only
        // the live head.
        if self.log_seen.changed() && self.loaded_for.is_some() {
            self.reload(false, cx);
        }
        let commands = self.commands(cx);
        let id = self.session.entity_id();
        cx.set_global(GameLogCommands(id, commands));
        self.load_next_page(cx);
        let toolbar = self.toolbar(cx);

        let disabled = self.session.read(cx).pref_bool("gameLogDisabled", false);
        let shows_no_history = !self.has_active_filters() && !self.has_data();
        let banner = (disabled && !shows_no_history).then(|| {
            alert(
                t("view.game_log.label.game_log_is_disabled", cx),
                t(
                    "view.game_log.action.enable_game_log_ingestion_in_settings_before_this_page_can_load_local_vrchat_activity",
                    cx,
                ),
                AlertVariant::Default,
                cx,
            )
        });

        let body = if self.is_loading() {
            loading_state(
                "gl-loading",
                t("view.game_log.loading.loading_the_game_log_snapshot", cx),
                EmptyVariant::Page,
                cx,
            )
            .into_any_element()
        } else if self.is_error() {
            let fallback = t("common.error.failed_to_load_data", cx);
            Empty::new(t("view.game_log.error.game_log_failed_to_load", cx))
                .variant(EmptyVariant::Page)
                .description(if self.detail.is_empty() {
                    fallback.to_string()
                } else {
                    user_facing_error(&self.detail, &fallback)
                })
                .into_any_element()
        } else if self.mode == Mode::Sessions {
            if self.sessions.is_empty() {
                self.empty(cx)
            } else {
                let args = ViewArgs {
                    list: self.list.clone(),
                    ctx: Ctx {
                        session: self.session.clone(),
                        page: cx.entity().downgrade(),
                        views: self.views.clone(),
                        entries: self.entries.clone(),
                        open: self.open.clone(),
                    },
                    has_more: self.has_more_sessions(),
                    loading_more: self.loading_more_sessions(),
                };
                sessions_view(args, _window, cx)
            }
        } else if self.rows.is_empty() {
            self.empty(cx)
        } else {
            self.table_view(cx)
        };

        // `useGameLogSessionExpansion`: not showing sessions resets it.
        if !self.sessions_visible() {
            let mut open = self.open.borrow_mut();
            if open.collapsed_all || !open.overrides.is_empty() {
                open.collapsed_all = false;
                open.overrides.clear();
                drop(open);
                self.rebuild_entries();
            }
        }

        page_scaffold(false)
            .track_focus(&self.focus)
            .child(toolbar)
            .children(banner.map(|b| div().mb(px(12.)).child(b)))
            .child(page_body().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: i64, created: &str) -> rows::SessionDto {
        rows::SessionDto {
            id: Some(id),
            created_at: created.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_head_replaces_the_newest_sessions() {
        let current: Vec<Rc<rows::SessionDto>> = vec![
            session(3, "2026-12-03T00:00:00.000Z"),
            session(2, "2026-12-02T00:00:00.000Z"),
            session(1, "2026-12-01T00:00:00.000Z"),
        ]
        .into_iter()
        .map(Rc::new)
        .collect();
        // A new session and the former newest, in the head of three.
        let head = vec![
            session(4, "2026-12-04T00:00:00.000Z"),
            session(3, "2026-12-03T00:00:00.000Z"),
            session(2, "2026-12-02T00:00:00.000Z"),
        ];
        let merged = merge_session_head(&current, &head, 20);
        let ids: Vec<i64> = merged.iter().filter_map(|s| s.id).collect();
        assert_eq!(ids, vec![4, 3, 2, 1]);
        assert_eq!(merge_session_head(&current, &head, 2).len(), 2);
        assert_eq!(merge_session_head(&current, &[], 20), current);
    }

    fn row(id: i64) -> GameLogRowOutput {
        GameLogRowOutput {
            row_id: id,
            r#type: "Event".into(),
            created_at: format!("2026-12-01T00:00:{id:02}.000Z"),
            ..Default::default()
        }
    }

    fn row_ids(rows: &[GameLogRowOutput]) -> Vec<i64> {
        rows.iter().map(|r| r.row_id).collect()
    }

    #[test]
    fn only_text_searches_are_paged() {
        assert!(can_page_search("friend"));
        assert!(!can_page_search(""));
        assert!(!can_page_search("wrld_1:2"));
        assert!(!can_page_search("grp_1"));
    }

    #[test]
    fn older_search_pages_append_without_repeats() {
        let mut rows = vec![row(3), row(2)];
        append_unique_rows(&mut rows, vec![row(2), row(1)]);
        assert_eq!(row_ids(&rows), vec![3, 2, 1]);
    }

    #[test]
    fn a_search_head_prepends_or_asks_for_a_reload() {
        let mut rows = vec![row(3), row(2)];
        let removed = HashSet::from([rows::row_key(&row(4))]);
        assert!(merge_search_head(
            &mut rows,
            vec![row(5), row(4), row(3)],
            true,
            &removed
        ));
        assert_eq!(row_ids(&rows), vec![5, 3, 2]);
        assert!(!merge_search_head(&mut rows, vec![row(9)], true, &removed));
        assert!(merge_search_head(&mut rows, vec![row(9)], false, &removed));
        assert_eq!(row_ids(&rows), vec![9, 5, 3, 2]);
    }

    #[test]
    fn local_times_round_trip_through_iso() {
        let iso = "2026-12-01T10:15:00.000Z";
        let local = local_of(iso).unwrap();
        assert_eq!(iso_of(local), iso);
    }
}
