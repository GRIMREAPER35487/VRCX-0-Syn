//! The `friend-log` page (`FriendLogPage.tsx`): the type filter menu, the
//! user chip, the search with its date range, refresh and the column menu,
//! then either the live history (`FriendLogVirtualList`: newest first,
//! older rows loaded as the end nears, a "Latest" pill when newer rows wait)
//! or, while a search or date range is set, the paginated results
//! (`FriendLogPageTable`). Rows come from `friend_log_history_query`; names
//! the rows lack are resolved like `useFriendLogResolvedNames`; deleting a
//! row is `friend_log_history_delete`.

mod cells;
mod logic;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_application::social::FriendLogNameResolutionInput;
use vrcx_0_contracts::friend_log::{
    FriendLogHistoryCursor, FriendLogHistoryEntryInput, FriendLogHistoryQueryInput,
};
use vrcx_0_native_kit::components::{spinner, Button, ButtonVariant};
use vrcx_0_native_kit::data_table::{
    log_filter_entries, table_column_visibility_menu, Column, DataTable, DataTableState,
    LogFilterCommands, LogFilterTarget,
};
use vrcx_0_native_kit::date_range_filter::DateRangeFilter;
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{ContextMenu, MenuItem};
use vrcx_0_native_kit::page::{
    loading_state, on_search_commit, page_body, page_scaffold, page_toolbar, page_toolbar_row,
    toolbar_actions, toolbar_filter_menu, toolbar_refresh_button, toolbar_search_state,
    toolbar_status, toolbar_views, ToolbarFilterChips, ToolbarSearch,
};
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::virtual_list::{row_content, VirtualList, VirtualListState};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use self::cells::{delete_action, type_indicator, type_label, user_cell, Shared};
use self::logic::{
    append_older, compare_dates, excluded_types, iso_range, name_candidate, ordered_rows,
    parse_type_filters, resolve_page_size, sanitize_page_sizes, FriendLogRow, DEFAULT_PAGE_SIZES,
    FRIEND_LOG_TYPES, FRIEND_LOG_TYPE_GROUPS, HISTORY_PAGE_SIZE, UNKNOWN_NAME,
};
use crate::entity::modal::{confirm, Confirm};
use crate::entity::text::TimestampText;
use crate::session::Session;

/// The saved type filters (`friendLogTableFilters`).
const TYPE_FILTERS_KEY: &str = "VRCX_friendLogTableFilters";
/// The hidden columns. The WebView keeps them in localStorage; the native
/// app stores them in config under its own key.
const HIDDEN_COLUMNS_KEY: &str = "VRCX_nativeFriendLogHiddenColumns";
/// `COLUMN_IDS`.
const COLUMN_IDS: [&str; 6] = [
    "spacer",
    "created_at",
    "type",
    "displayName",
    "action",
    "trailing",
];
const COL_DATE: usize = 1;
const COL_TYPE: usize = 2;
const COL_NAME: usize = 3;
const COL_ACTION: usize = 4;
/// `LOOKUP_LIMIT`: names asked for at once.
const LOOKUP_LIMIT: usize = 100;
/// How long after a friend change the history is read again.
const LIVE_DELAY_MS: u64 = 600;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// A name lookup in flight: its request id and the ids it asked for.
struct NameRequest {
    id: String,
    key: String,
}

pub struct FriendLogPage {
    session: Entity<Session>,
    focus: FocusHandle,
    search: Entity<InputState>,
    table: Entity<DataTableState<FriendLogRow>>,
    list: VirtualListState,
    shared: Rc<Shared>,
    /// `useFriendLogFilters`: the saved types are read first.
    hydrated: bool,
    hydrating: bool,
    selected_types: Vec<String>,
    target: Option<(String, String)>,
    /// `searchQuery`, committed with Enter.
    query: String,
    date_from: String,
    date_to: String,
    /// `useFriendLogRows`.
    rows: Vec<FriendLogRow>,
    ordered: Rc<RefCell<Vec<FriendLogRow>>>,
    load: Load,
    detail: String,
    has_more: bool,
    loading_older: bool,
    load_older_failed: bool,
    has_unloaded_latest: bool,
    cursor: Option<FriendLogHistoryCursor>,
    /// `windowBeforeRef`: where the loaded window starts after trimming.
    window_before: Option<FriendLogHistoryCursor>,
    deleted: HashSet<i64>,
    request: u64,
    loaded_key: Option<String>,
    reset_key: u64,
    live_pending: bool,
    /// `useFriendLogResolvedNames`.
    names: HashMap<String, String>,
    attempted: HashSet<String>,
    name_scope: (String, String),
    name_request: Option<NameRequest>,
    name_counter: u64,
    /// The roster's revision and its names-and-trust signature, to notice
    /// friends added, removed or changed (`useFriendLogStore.revision`).
    roster_rev: u64,
    roster_sig: Option<u64>,
    /// The hidden columns as last saved; `None` until read.
    hidden_cols: Option<Vec<bool>>,
    /// The table's page size as last set here.
    page_size: usize,
    _subs: Vec<Subscription>,
}

impl FriendLogPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(
            Some(t("view.friend_log.search_placeholder", cx).as_ref()),
            window,
            cx,
        );
        let shared: Rc<Shared> = Rc::default();
        let columns = Self::columns(&session, &shared, cx);
        let table =
            cx.new(|_| DataTableState::new(columns, Vec::new()).page_size(DEFAULT_PAGE_SIZES[1]));
        let subs = vec![
            on_search_commit(&search, true, window, cx, |page, text, _, cx| {
                page.commit_search(text, cx)
            }),
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, _, cx| {
                page.save_hidden_columns(cx);
                cx.notify()
            }),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            search,
            table,
            list: VirtualListState::new(40.),
            shared,
            hydrated: false,
            hydrating: false,
            selected_types: Vec::new(),
            target: None,
            query: String::new(),
            date_from: String::new(),
            date_to: String::new(),
            rows: Vec::new(),
            ordered: Rc::default(),
            load: Load::Idle,
            detail: String::new(),
            has_more: false,
            loading_older: false,
            load_older_failed: false,
            has_unloaded_latest: false,
            cursor: None,
            window_before: None,
            deleted: HashSet::new(),
            request: 0,
            loaded_key: None,
            reset_key: 0,
            live_pending: false,
            names: HashMap::new(),
            attempted: HashSet::new(),
            name_scope: (String::new(), String::new()),
            name_request: None,
            name_counter: 0,
            roster_rev: 0,
            roster_sig: None,
            hidden_cols: None,
            page_size: DEFAULT_PAGE_SIZES[1],
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    /// `useFriendLogColumns`.
    fn columns(
        session: &Entity<Session>,
        shared: &Rc<Shared>,
        cx: &mut Context<Self>,
    ) -> Vec<Column<FriendLogRow>> {
        let page = cx.entity().downgrade();
        let (action_session, action_shared) = (session.clone(), shared.clone());
        vec![
            Column::new("spacer", "", 20., |_: &FriendLogRow| {
                SharedString::default()
            })
            .min(0.)
            .max(20.)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(|_, _, _, _| div().into_any_element()),
            // DELIBERATE: 140 (TSX 120): the short date runs a little wider
            // here and was clipped at 120.
            Column::new(
                "created_at",
                t("table.friendLog.date", cx),
                140.,
                |r: &FriendLogRow| SharedString::from(r.created_at.clone()),
            )
            .compare(compare_dates)
            .cell(|row, _, _, _| date_cell(row)),
            Column::new(
                "type",
                t("table.friendLog.type", cx),
                160.,
                |r: &FriendLogRow| SharedString::from(r.kind.clone()),
            )
            .cell(|row, _, _, cx| type_indicator(&row.kind, cx)),
            Column::new(
                "displayName",
                t("table.friendLog.user", cx),
                260.,
                |r: &FriendLogRow| SharedString::from(r.shown_name().to_string()),
            )
            .min(80.)
            .unsortable()
            .always_shown()
            .primary()
            .cell(|row, _, _, cx| user_cell(format!("fl-c-{}", row.key("")), row, cx)),
            Column::new(
                "action",
                t("table.friendLog.action", cx),
                80.,
                |_: &FriendLogRow| SharedString::default(),
            )
            .min(80.)
            .max(80.)
            .unsortable()
            .cell(move |row, _, window, cx| {
                delete_action(row, &action_shared, &action_session, &page, window, cx)
            }),
            Column::new("trailing", "", 5., |_: &FriendLogRow| {
                SharedString::default()
            })
            .min(5.)
            .max(5.)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(|_, _, _, _| div().into_any_element()),
        ]
    }

    // ------------------------------------------------------------ State

    /// `searchMode`: a committed search or a date range.
    fn search_mode(&self) -> bool {
        !self.query.trim().is_empty() || !self.date_from.is_empty() || !self.date_to.is_empty()
    }

    fn user_and_endpoint(&self, cx: &App) -> (String, String) {
        let s = self.session.read(cx);
        (s.user_id.trim().to_string(), s.endpoint.clone())
    }

    /// `queryKey`.
    fn query_key(&self, cx: &App) -> String {
        let (user, endpoint) = self.user_and_endpoint(cx);
        let hide = self.session.read(cx).pref_bool("hideUnfriends", false);
        json!([
            user,
            endpoint,
            self.selected_types,
            self.target
                .as_ref()
                .map(|(id, _)| id.as_str())
                .unwrap_or(""),
            hide,
            self.query.trim(),
            self.date_from,
            self.date_to
        ])
        .to_string()
    }

    /// Loads once signed in (after reading the saved filters) and again
    /// whenever the query changes: another user, filter, search or date
    /// range, or the hide-unfriends preference.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let ready = {
            let s = self.session.read(cx);
            s.ready() && !s.preferences.is_null()
        };
        if !ready {
            return;
        }
        if !self.hydrated {
            self.read_saved_state(cx);
            return;
        }
        let roster_changed = self.watch_roster(cx);
        if self.loaded_key.as_deref() != Some(self.query_key(cx).as_str()) {
            self.load(true, cx);
        } else if roster_changed {
            // The roster may have named users the rows lacked.
            self.rebuild(cx);
        }
        cx.notify();
    }

    /// `useFriendLogStore.revision`: the roster's friends, names or trust
    /// levels changed, so the history may have new rows.
    fn watch_roster(&mut self, cx: &mut Context<Self>) -> bool {
        let s = self.session.read(cx);
        if s.roster_revision == self.roster_rev {
            return false;
        }
        self.roster_rev = s.roster_revision;
        let mut sig: u64 = 0;
        for friend in s.roster.friends.values() {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (&friend.id, &friend.display_name, friend.trust.key()).hash(&mut hasher);
            sig = sig.wrapping_add(hasher.finish());
        }
        let previous = self.roster_sig.replace(sig);
        if previous.is_some_and(|p| p != sig) {
            self.schedule_live(cx);
        }
        true
    }

    /// The live refresh: while the newest rows are in view the history is
    /// read again, else the "Latest" pill appears (`viewingLatestRef`).
    fn schedule_live(&mut self, cx: &mut Context<Self>) {
        if self.live_pending {
            return;
        }
        self.live_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(LIVE_DELAY_MS))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.live_pending = false;
                if page.search_mode() || page.load == Load::Idle {
                    return;
                }
                if page.list.scroll_top() < 1. && !page.has_unloaded_latest {
                    page.load(false, cx);
                } else {
                    page.has_unloaded_latest = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The saved type filters and hidden columns, then the first load.
    fn read_saved_state(&mut self, cx: &mut Context<Self>) {
        if self.hydrating {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.hydrating = true;
        cx.spawn(async move |this, cx| {
            let values = backend
                .call(|h| h.local_data().config_list_values())
                .await
                .and_then(Result::ok)
                .unwrap_or_default();
            let get = |key: &str| {
                let key = vrcx_0_contracts::resolve_config_key(key);
                values
                    .iter()
                    .find(|e| e.key == key)
                    .map(|e| e.value.clone())
            };
            let types = parse_type_filters(&get(TYPE_FILTERS_KEY).unwrap_or_else(|| "[]".into()));
            let hidden: Vec<String> = get(HIDDEN_COLUMNS_KEY)
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                page.hydrated = true;
                page.selected_types = types;
                let (_, size) = page.page_sizes(cx);
                page.page_size = size;
                page.table.update(cx, |t, _| {
                    t.set_page_size(size);
                    for (c, id) in COLUMN_IDS.iter().enumerate() {
                        t.set_hidden(c, hidden.iter().any(|h| h == id));
                    }
                });
                page.hidden_cols = Some(page.hidden_now(cx));
                page.on_session(cx);
            });
        })
        .detach();
    }

    /// `tablePageSizes` and the starting size (`tablePageSize`, 20).
    fn page_sizes(&self, cx: &App) -> (Vec<usize>, usize) {
        let prefs = &self.session.read(cx).preferences;
        let configured: Vec<i64> = prefs
            .get("tablePageSizes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let sizes = sanitize_page_sizes(&configured);
        let size = prefs
            .get("tablePageSize")
            .and_then(Value::as_i64)
            .unwrap_or(20);
        (
            sizes.clone(),
            resolve_page_size(size, &sizes, DEFAULT_PAGE_SIZES[1]),
        )
    }

    fn hidden_now(&self, cx: &App) -> Vec<bool> {
        let t = self.table.read(cx);
        (0..COLUMN_IDS.len()).map(|c| t.is_hidden(c)).collect()
    }

    /// Stores the column menu's choices when they change (once read).
    fn save_hidden_columns(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = &self.hidden_cols else {
            return;
        };
        let now = self.hidden_now(cx);
        if *saved == now {
            return;
        }
        let ids: Vec<&str> = COLUMN_IDS
            .iter()
            .zip(&now)
            .filter(|(_, h)| **h)
            .map(|(id, _)| *id)
            .collect();
        let json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into());
        self.hidden_cols = Some(now);
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(HIDDEN_COLUMNS_KEY, json)], cx)
        });
    }

    fn save_types(&self, cx: &mut Context<Self>) {
        if !self.hydrated {
            return;
        }
        let json = serde_json::to_string(&self.selected_types).unwrap_or_else(|_| "[]".into());
        self.session
            .update(cx, |s, cx| s.set_config(vec![(TYPE_FILTERS_KEY, json)], cx));
    }

    // ---------------------------------------------------------- Filters

    /// The filters changed: read again when the query differs.
    fn filters_changed(&mut self, cx: &mut Context<Self>) {
        if self.hydrated && self.loaded_key.as_deref() != Some(self.query_key(cx).as_str()) {
            self.load(true, cx);
        }
        cx.notify();
    }

    /// `setSelectedTypes`.
    fn set_types(&mut self, types: Vec<String>, cx: &mut Context<Self>) {
        self.selected_types = types;
        self.save_types(cx);
        self.filters_changed(cx);
    }

    /// A checkbox of `FriendLogTypeFilterDropdown`.
    fn toggle_type(&mut self, kind: &str, cx: &mut Context<Self>) {
        let mut next = self.selected_types.clone();
        match next.iter().position(|t| t == kind) {
            Some(i) => {
                next.remove(i);
            }
            None => next.push(kind.to_string()),
        }
        self.set_types(next, cx);
    }

    fn set_target(&mut self, target: Option<(String, String)>, cx: &mut Context<Self>) {
        self.target = target;
        self.filters_changed(cx);
    }

    /// `commitSearch`.
    fn commit_search(&mut self, text: String, cx: &mut Context<Self>) {
        if self.query == text {
            return;
        }
        self.query = text;
        self.filters_changed(cx);
    }

    /// `clearSearch` (the field is already empty).
    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.query.clear();
        self.filters_changed(cx);
    }

    fn set_date_range(&mut self, from: String, to: String, cx: &mut Context<Self>) {
        self.date_from = from;
        self.date_to = to;
        self.filters_changed(cx);
    }

    /// The empty state's Clear: types, user, search and dates.
    fn clear_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_types.clear();
        self.save_types(cx);
        self.target = None;
        self.query.clear();
        self.date_from.clear();
        self.date_to.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.filters_changed(cx);
    }

    /// `rowFilterCommands`.
    fn commands(&self, cx: &mut Context<Self>) -> LogFilterCommands {
        let page = cx.entity().downgrade();
        let current: Vec<String> = if self.selected_types.is_empty() {
            FRIEND_LOG_TYPES.iter().map(|t| t.to_string()).collect()
        } else {
            self.selected_types.clone()
        };
        let pg = page.clone();
        let only_user = Rc::new(
            move |(id, name): (String, String), _: &mut Window, cx: &mut App| {
                let _ = pg.update(cx, |p, cx| p.set_target(Some((id, name)), cx));
            },
        );
        let pg = page.clone();
        let only_type = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            let _ = pg.update(cx, |p, cx| p.set_types(vec![kind], cx));
        });
        let cur = current.clone();
        let can_exclude = Rc::new(move |kind: &str| cur.iter().any(|t| t != kind));
        let pg = page;
        let exclude = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            let next: Vec<String> = current.iter().filter(|t| **t != kind).cloned().collect();
            let _ = pg.update(cx, |p, cx| p.set_types(next, cx));
        });
        LogFilterCommands {
            only_user: Some(only_user),
            can_filter_type: Some(Rc::new(|kind: &str| FRIEND_LOG_TYPES.contains(&kind))),
            only_type: Some(only_type),
            can_exclude_type: Some(can_exclude),
            exclude_type: Some(exclude),
            ..Default::default()
        }
    }

    // ---------------------------------------------------------- Loading

    /// `reloadLatest`: starts again from the newest rows.
    fn reload_latest(&mut self, cx: &mut Context<Self>) {
        self.window_before = None;
        self.has_unloaded_latest = false;
        self.load(true, cx);
        cx.notify();
    }

    /// `refreshFriendLog`: reads the loaded window again.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(false, cx);
        cx.notify();
    }

    fn max_rows(&self, cx: &App) -> usize {
        self.session
            .read(cx)
            .preferences
            .pointer("/tableLimits/maxTableSize")
            .and_then(Value::as_i64)
            .filter(|n| *n > 0)
            .map(|n| n as usize)
            .unwrap_or(HISTORY_PAGE_SIZE)
    }

    /// The query's options (`queryOptions`).
    fn query_input(&self, user: String, cx: &App) -> FriendLogHistoryQueryInput {
        let hide = self.session.read(cx).pref_bool("hideUnfriends", false);
        FriendLogHistoryQueryInput {
            user_id: user,
            target_user_id: self
                .target
                .as_ref()
                .map(|(id, _)| id.trim().to_string())
                .unwrap_or_default(),
            types: {
                let mut seen = HashSet::new();
                self.selected_types
                    .iter()
                    .filter(|t| seen.insert((*t).clone()))
                    .cloned()
                    .collect()
            },
            excluded_types: excluded_types(hide, &self.selected_types),
            date_from: iso_range(&self.date_from, false),
            date_to: iso_range(&self.date_to, true),
            cursor: None,
            limit: None,
        }
    }

    /// The load effect of `useFriendLogRows`. A changed query empties the
    /// rows and starts at the top; a refresh keeps them (and their window).
    fn load(&mut self, changed: bool, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        self.deleted.clear();
        if changed {
            self.rows.clear();
            self.window_before = None;
            self.has_unloaded_latest = false;
            self.reset_key += 1;
            self.table.update(cx, |t, _| t.first_page());
        }
        let (user, endpoint) = self.user_and_endpoint(cx);
        *self.shared.owner.borrow_mut() = user.clone();
        self.loaded_key = Some(self.query_key(cx));
        self.cursor = None;
        self.loading_older = false;
        self.load_older_failed = false;
        self.has_more = false;
        self.detail.clear();
        if self.name_scope != (user.clone(), endpoint.clone()) {
            self.name_scope = (user.clone(), endpoint);
            self.names.clear();
            self.attempted.clear();
        }
        let backend = self.session.read(cx).backend.clone();
        let (Some(backend), false) = (backend, user.is_empty()) else {
            self.load = Load::Idle;
            self.shared.running.set(false);
            self.rebuild(cx);
            return;
        };
        self.load = Load::Running;
        self.shared.running.set(true);
        let search_mode = self.search_mode();
        let limit = HISTORY_PAGE_SIZE.max(self.rows.len());
        let mut input = self.query_input(user, cx);
        if !search_mode {
            input.cursor = self.window_before.clone();
            input.limit = Some(limit as u32);
        }
        self.rebuild(cx);
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .friend_log_history_query(input)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.shared.running.set(false);
                match result {
                    Some(Ok(out)) => {
                        let fetched: Vec<FriendLogRow> = out
                            .into_iter()
                            .map(FriendLogRow::from_output)
                            .filter(|r| !r.user_id.trim().is_empty())
                            .collect();
                        page.cursor = fetched.last().map(cursor_of);
                        page.has_more = !search_mode && fetched.len() >= limit;
                        page.rows = fetched
                            .into_iter()
                            .filter(|r| !page.deleted.contains(&r.row_id))
                            .collect();
                        page.load = Load::Ready;
                    }
                    _ => page.load = Load::Error,
                }
                page.rebuild(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadOlder`: the next rows after the cursor, trimming the top once
    /// the window passes the table limit.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.search_mode() || self.loading_older || self.load != Load::Ready || !self.has_more {
            return;
        }
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let (user, _) = self.user_and_endpoint(cx);
        let Some(backend) = self
            .session
            .read(cx)
            .backend
            .clone()
            .filter(|_| !user.is_empty())
        else {
            return;
        };
        let mut input = self.query_input(user, cx);
        input.cursor = Some(cursor);
        input.limit = Some(HISTORY_PAGE_SIZE as u32);
        let request = self.request;
        let max_rows = self.max_rows(cx);
        self.loading_older = true;
        self.load_older_failed = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .friend_log_history_query(input)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loading_older = false;
                match result {
                    Some(Ok(out)) => {
                        let older: Vec<FriendLogRow> = out
                            .into_iter()
                            .map(FriendLogRow::from_output)
                            .filter(|r| !r.user_id.trim().is_empty())
                            .collect();
                        page.cursor = older.last().map(cursor_of);
                        page.has_more = older.len() >= HISTORY_PAGE_SIZE;
                        let (next, boundary) =
                            append_older(&page.rows, older, &page.deleted, max_rows);
                        if let Some(row) = boundary {
                            // The window now starts after the last row
                            // dropped; the newest rows wait unloaded.
                            page.window_before = Some(cursor_of(&row));
                            page.has_unloaded_latest = true;
                        }
                        page.rows = next;
                        page.rebuild(cx);
                    }
                    _ => page.load_older_failed = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Names

    /// `resolveSyncName`: the row's own name, the roster's, the signed-in
    /// user's.
    fn sync_name(&self, row: &FriendLogRow, cx: &App) -> String {
        let user_id = row.user_id.trim();
        let own = name_candidate(&row.display_name, user_id);
        if !own.is_empty() {
            return own;
        }
        let s = self.session.read(cx);
        if let Some(friend) = s.roster.friends.get(user_id) {
            let name = name_candidate(&friend.display_name, user_id);
            if !name.is_empty() {
                return name;
            }
        }
        if s.user_id.as_ref() == user_id {
            if let Some(name) = s.current_user.get("displayName").and_then(Value::as_str) {
                return name_candidate(name, user_id);
            }
        }
        String::new()
    }

    /// The `resolveDisplayName` callback.
    fn display_name(&self, row: &FriendLogRow, cx: &App) -> String {
        let sync = self.sync_name(row, cx);
        if !sync.is_empty() {
            return sync;
        }
        match self.names.get(row.user_id.trim()) {
            Some(name) if !name.is_empty() => name.clone(),
            _ => UNKNOWN_NAME.to_string(),
        }
    }

    /// Names the rows, filters and orders them (`orderedRows`) and hands
    /// them to the list and the table.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let names: Vec<String> = self.rows.iter().map(|r| self.display_name(r, cx)).collect();
        for (row, name) in self.rows.iter_mut().zip(names) {
            row.resolved = name;
        }
        let ordered = ordered_rows(&self.rows, &self.query, self.search_mode());
        let owner = self.shared.owner.borrow().clone();
        let keys: Vec<SharedString> = ordered.iter().map(|r| r.key(&owner).into()).collect();
        self.list
            .set_rows(keys, format!("friend-log-{}", self.reset_key));
        if self.search_mode() {
            let rows = ordered.clone();
            self.table.update(cx, |t, _| t.set_rows(rows));
        }
        *self.ordered.borrow_mut() = ordered;
        self.resolve_names(cx);
    }

    /// `useFriendLogResolvedNames`' lookup: the users whose rows carry no
    /// usable name and nothing else knows, up to 100 at a time, asked once
    /// each.
    fn resolve_names(&mut self, cx: &mut Context<Self>) {
        let (user, _) = self.user_and_endpoint(cx);
        // The users the rows need names for (`retainedUserIds`).
        let needed: HashSet<String> = self
            .rows
            .iter()
            .filter(|r| {
                let id = r.user_id.trim();
                !id.is_empty() && name_candidate(&r.display_name, id).is_empty()
            })
            .map(|r| r.user_id.trim().to_string())
            .collect();
        self.names.retain(|id, _| needed.contains(id));
        self.attempted.retain(|id| needed.contains(id));
        let mut missing: Vec<String> = Vec::new();
        if !user.is_empty() {
            let mut seen = HashSet::new();
            for row in &self.rows {
                let id = row.user_id.trim();
                if id.is_empty() || !seen.insert(id.to_string()) || self.attempted.contains(id) {
                    continue;
                }
                if !self.sync_name(row, cx).is_empty() || self.names.contains_key(id) {
                    continue;
                }
                missing.push(id.to_string());
                if missing.len() >= LOOKUP_LIMIT {
                    break;
                }
            }
        }
        let key = missing.join("\n");
        if self.name_request.as_ref().map(|r| r.key.as_str()) == Some(key.as_str()) {
            return;
        }
        let backend = self.session.read(cx).backend.clone();
        if let (Some(old), Some(backend)) = (self.name_request.take(), backend.clone()) {
            // The cleanup of the effect: an unsettled lookup is cancelled.
            drop(backend.call(move |h| h.cancel_friend_log_name_resolution(&old.id)));
        }
        let Some(backend) = backend.filter(|_| !missing.is_empty()) else {
            return;
        };
        self.name_counter += 1;
        let id = format!("native-friend-log-{}", self.name_counter);
        self.name_request = Some(NameRequest {
            id: id.clone(),
            key,
        });
        let asked = missing.clone();
        cx.spawn(async move |this, cx| {
            let request_id = id.clone();
            let result = backend
                .call_async(move |h| async move { lookup(&h, request_id, missing).await })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.name_request.as_ref().map(|r| r.id.as_str()) != Some(id.as_str()) {
                    return;
                }
                let Some(Ok(found)) = result else {
                    return;
                };
                page.name_request = None;
                page.attempted.extend(asked.iter().cloned());
                for (user_id, name) in found {
                    if asked.contains(&user_id) {
                        page.names.insert(user_id, name);
                    }
                }
                page.rebuild(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ----------------------------------------------------------- Delete

    /// `handleDeleteRow`: confirms (unless Shift was held), then deletes
    /// the row from the local history.
    fn delete_row(
        &mut self,
        row: FriendLogRow,
        skip_confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (owner, _) = self.user_and_endpoint(cx);
        if owner.is_empty() || *self.shared.owner.borrow() != owner || self.load == Load::Running {
            return;
        }
        let page = cx.entity().downgrade();
        let run = move |cx: &mut App| {
            let _ = page.update(cx, |p, cx| p.run_delete(row, owner, cx));
        };
        if skip_confirm {
            return run(cx);
        }
        let options = Confirm {
            title: t("common.actions.confirm", cx).to_string(),
            description: t("confirm.delete_log", cx).to_string(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    run(cx)
                }
            },
            window,
            cx,
        );
    }

    /// The body of `handleDeleteRow` after the confirmation: the signed-in
    /// user must still be the rows' owner.
    fn run_delete(&mut self, row: FriendLogRow, owner: String, cx: &mut Context<Self>) {
        if self.user_and_endpoint(cx).0 != owner || *self.shared.owner.borrow() != owner {
            self.detail =
                "Friend history owner changed before delete; refresh and try again.".to_string();
            cx.notify();
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let key = row.key(&owner);
        *self.shared.deleting.borrow_mut() = key.clone();
        cx.notify();
        let entry = FriendLogHistoryEntryInput {
            row_id: json!(row.row_id),
            created_at: row.created_at.clone(),
            r#type: row.kind.clone(),
            user_id: row.user_id.clone(),
            display_name: row.display_name.clone(),
            previous_display_name: row.previous_display_name.clone(),
            trust_level: row.trust_level.clone(),
            previous_trust_level: row.previous_trust_level.clone(),
            friend_number: json!(row.friend_number),
        };
        let user = owner.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .friend_log_history_delete(user, entry)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                {
                    let mut deleting = page.shared.deleting.borrow_mut();
                    if *deleting == key {
                        deleting.clear();
                    }
                }
                // Another user signed in meanwhile: leave their rows alone.
                if page.user_and_endpoint(cx).0 == owner && *page.shared.owner.borrow() == owner {
                    match result {
                        Some(Ok(affected)) if affected > 0 => {
                            page.deleted.insert(row.row_id);
                            page.rows.retain(|r| r.row_id != row.row_id);
                            page.detail = "Deleted one friend history row.".to_string();
                            page.rebuild(cx);
                        }
                        Some(Ok(_)) => {
                            page.detail =
                                "No matching friend history row was deleted; refresh and try again."
                                    .to_string();
                        }
                        Some(Err(message)) => page.detail = message,
                        None => {
                            page.detail = "Failed to delete the friend history row.".to_string()
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// `appFriendLogNamesResolve`: the names the backend knows or can fetch.
async fn lookup(
    h: &DesktopRuntimeHostState,
    request_id: String,
    user_ids: Vec<String>,
) -> Result<Vec<(String, String)>, String> {
    let found = h
        .resolve_friend_log_names(FriendLogNameResolutionInput {
            request_id,
            user_ids,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(found
        .into_iter()
        .map(|n| (n.user_id, n.display_name))
        .collect())
}

/// `cursorFor`.
fn cursor_of(row: &FriendLogRow) -> FriendLogHistoryCursor {
    FriendLogHistoryCursor {
        created_at: row.created_at.clone(),
        row_id: row.row_id,
    }
}

/// `FriendLogDateCell`.
fn date_cell(row: &FriendLogRow) -> AnyElement {
    TimestampText::new(format!("fl-t-{}", row.key("")), row.created_at.clone()).into_any_element()
}

/// `getLogFilterRowAttributes`: what a row is about, for the context menu.
fn filter_target(row: &FriendLogRow, cx: &App) -> LogFilterTarget {
    LogFilterTarget {
        user_id: row.user_id.clone(),
        user_name: if row.resolved.is_empty() {
            row.display_name.clone()
        } else {
            row.resolved.clone()
        },
        kind: row.kind.clone(),
        kind_label: type_label(&row.kind, cx),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- Drawing

impl FriendLogPage {
    /// `FriendLogPageToolbar`.
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();

        // `FriendLogTypeFilterDropdown`.
        let mut types = toolbar_filter_menu("fl-types", self.selected_types.len(), cx);
        {
            let pg = page.clone();
            types = types
                .entry(
                    MenuItem::new(t("view.friend_log.all_types", cx))
                        .checked(self.selected_types.is_empty())
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.set_types(Vec::new(), cx));
                        }),
                )
                .separator();
            for (label_key, group) in FRIEND_LOG_TYPE_GROUPS {
                types = types.label(t(label_key, cx));
                for kind in group {
                    let pg = page.clone();
                    types = types.entry(
                        MenuItem::new(type_label(kind, cx))
                            .checked(self.selected_types.iter().any(|t| t == kind))
                            .keep_open()
                            .on_select(move |_, cx| {
                                let _ = pg.update(cx, |p, cx| p.toggle_type(kind, cx));
                            }),
                    );
                }
            }
        }

        // The user chip (`ToolbarFilterChips` over `targetUser`).
        let chip = self.target.as_ref().map(|(_, name)| {
            let pg = page.clone();
            ToolbarFilterChips::new("fl-target", [name.clone()], [0usize]).on_change(
                move |picked, _, cx| {
                    if picked.is_empty() {
                        let _ = pg.update(cx, |p, cx| p.set_target(None, cx));
                    }
                },
            )
        });

        // The date range, inside the search field.
        let s = self.session.read(cx);
        let week_start = match s.preferences.get("weekStartsOn").and_then(Value::as_i64) {
            Some(0) => chrono::Weekday::Sun,
            Some(6) => chrono::Weekday::Sat,
            _ => chrono::Weekday::Mon,
        };
        let pg = page.clone();
        let dates = DateRangeFilter::new(
            "fl-dates",
            self.date_from.clone(),
            self.date_to.clone(),
            t("view.friend_log.date_range", cx),
            chrono::Local::now().date_naive(),
        )
        .week_start(week_start)
        .on_change(move |from, to, _, cx| {
            let _ = pg.update(cx, |p, cx| p.set_date_range(from, to, cx));
        });
        let pg = page.clone();
        let search = ToolbarSearch::new("fl-search", &self.search)
            .on_clear(move |_, cx| {
                let _ = pg.update(cx, |p, cx| p.clear_search(cx));
            })
            .trailing(dates);

        let pg = page.clone();
        let refresh = toolbar_refresh_button(
            "fl-refresh",
            self.load == Load::Running,
            self.user_and_endpoint(cx).0.is_empty(),
            move |_, cx| {
                let _ = pg.update(cx, |p, cx| p.refresh(cx));
            },
            cx,
        );
        let columns = table_column_visibility_menu("fl-columns", &self.table, cx);

        let detail = if !self.detail.is_empty() {
            self.detail.clone()
        } else if self.load == Load::Error {
            t("view.friend_log.error.friend_history_failed_to_load", cx).to_string()
        } else {
            String::new()
        };
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(toolbar_views().child(types).children(chip))
                    .child(search)
                    .child(toolbar_actions().child(refresh).children(columns)),
            )
            .when(!detail.is_empty(), |el| {
                el.child(toolbar_status(detail, cx))
            })
            .into_any_element()
    }

    /// The empty state: "no entries match" with Clear when filtered, else
    /// the page's own.
    fn empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_history = !self.rows.is_empty()
            || self.search_mode()
            || !self.selected_types.is_empty()
            || self.target.is_some();
        let page = cx.entity().downgrade();
        Empty::new(t(
            if has_history {
                "view.friend_log.empty.no_friend_history_rows_match_the_current_filters"
            } else {
                "empty_state.friend_history_title"
            },
            cx,
        ))
        .variant(EmptyVariant::Table)
        .icon(if has_history { "search-x" } else { "history" })
        .description(t(
            if has_history {
                "view.friend_log.label.broaden_the_type_filters_or_search_query_to_see_more_history"
            } else {
                "empty_state.friend_history_description"
            },
            cx,
        ))
        .children(has_history.then(|| {
            Button::new("fl-clear", t("common.actions.clear", cx))
                .variant(ButtonVariant::Link)
                .on_click(move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.clear_all(window, cx));
                })
        }))
        .into_any_element()
    }

    /// `FriendLogVirtualList`.
    fn live_list(&self, commands: LogFilterCommands, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let striped = s.pref_bool("dataTableStriped", false);
        let compact = s.pref_str("tableDensity") == "compact";
        let row_h = if compact { 32. } else { 40. };
        let header_h = if compact { 28. } else { 32. };
        self.table.update(cx, |t, _| t.set_compact(compact));
        let table = self.table.read(cx);
        let shown: [bool; 6] = std::array::from_fn(|c| !table.is_hidden(c));
        let widths: [f32; 6] = std::array::from_fn(|c| table.width(c));
        let min_width: f32 = (0..6).filter(|&c| shown[c]).map(|c| widths[c]).sum();

        let header_cell = |label: SharedString, w: Option<f32>| {
            div()
                .px(px(12.))
                .min_w(px(0.))
                .truncate()
                .map(|el| match w {
                    Some(w) => el.w(px(w)).flex_none(),
                    None => el.flex_1(),
                })
                .child(label)
        };
        let labels = [
            SharedString::default(),
            t("table.friendLog.date", cx),
            t("table.friendLog.type", cx),
            t("table.friendLog.user", cx),
            t("table.friendLog.action", cx),
            SharedString::default(),
        ];
        let header = div()
            .flex()
            .items_center()
            .w_full()
            .h(px(header_h))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("vrcx-0-table-header-foreground"))
            .children((0..6).filter(|&c| shown[c]).map(|c| {
                if c == 0 || c == 5 {
                    div().w(px(widths[c])).flex_none()
                } else {
                    header_cell(labels[c].clone(), (c != COL_NAME).then_some(widths[c]))
                }
            }));

        let page = cx.entity().downgrade();
        let (ordered, shared, session, commands) = (
            self.ordered.clone(),
            self.shared.clone(),
            self.session.clone(),
            Rc::new(commands),
        );
        let row_page = page.clone();
        let reload_page = page.clone();
        let older_page = page.clone();
        let list = VirtualList::new("fl-list", &self.list, move |ix, window, cx| {
            let Some(row) = ordered.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let p = theme(cx).palette().clone();
            let muted = p.get("muted-foreground");
            let owner = shared.owner.borrow().clone();
            let key = row.key(&owner);
            let cell = |w: Option<f32>| {
                div()
                    .px(px(12.))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .map(|el| match w {
                        Some(w) => el.w(px(w)).flex_none(),
                        None => el.flex_1(),
                    })
            };
            let mut line = row_content(row_h)
                .id(SharedString::from(format!("fl-line-{key}")))
                .border_b_1()
                .border_color(p.get("vrcx-0-table-divider"))
                .text_size(px(text::SM))
                .hover(|st| st.bg(p.get("vrcx-0-table-row-hover-surface")));
            if shown[0] {
                line = line.child(div().w(px(widths[0])).flex_none());
            }
            if shown[COL_DATE] {
                line = line.child(
                    cell(Some(widths[COL_DATE]))
                        .truncate()
                        .text_color(muted)
                        .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                        .child(date_cell(&row)),
                );
            }
            if shown[COL_TYPE] {
                line =
                    line.child(cell(Some(widths[COL_TYPE])).child(type_indicator(&row.kind, cx)));
            }
            if shown[COL_NAME] {
                line = line.child(cell(None).child(user_cell(format!("fl-c-{key}"), &row, cx)));
            }
            if shown[COL_ACTION] {
                line = line.child(cell(Some(widths[COL_ACTION])).child(delete_action(
                    &row, &shared, &session, &row_page, window, cx,
                )));
            }
            if shown[5] {
                line = line.child(div().w(px(widths[5])).flex_none());
            }
            // `LogFilterContextMenu` on the row.
            let target = filter_target(&row, cx);
            let cmds = commands.clone();
            ContextMenu::deferred(
                SharedString::from(format!("fl-menu-{key}")),
                line,
                move |_, cx| log_filter_entries(&target, &cmds, cx),
            )
            .width(224.)
            .into_any_element()
        })
        .header(header_h, header)
        .striped(striped)
        .min_width(min_width)
        .footer(self.list_footer(cx))
        .empty(self.list_footer(cx))
        .load_older(
            self.has_more && !self.load_older_failed,
            self.loading_older,
            move |_, cx| {
                let _ = older_page.update(cx, |p, cx| p.load_older(cx));
            },
        )
        .latest(t("view.friend_log.latest", cx), 0, self.has_unloaded_latest)
        .on_reload_latest(move |_, cx| {
            let _ = reload_page.update(cx, |p, cx| p.reload_latest(cx));
        });
        div()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(list)
            .into_any_element()
    }

    /// The list's footer: a retry, a spinner, "Load more" or the count.
    fn list_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        if self.load_older_failed {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(t("view.friend_log.load_older_failed", cx))
                .child(
                    Button::new("fl-retry", t("common.action.retry", cx))
                        .variant(ButtonVariant::Link)
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |p, cx| {
                                p.load_older_failed = false;
                                p.load_older(cx);
                            });
                        }),
                )
                .into_any_element()
        } else if self.loading_older {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("fl-older", cx))
                .child(format!("{}...", t("common.load_more", cx)))
                .into_any_element()
        } else if self.has_more {
            Button::new("fl-more", t("common.load_more", cx))
                .variant(ButtonVariant::Link)
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, |p, cx| p.load_older(cx));
                })
                .into_any_element()
        } else {
            div()
                .child(format!(
                    "{} {} · {}",
                    self.ordered.borrow().len(),
                    t("view.friend_log.rows", cx),
                    t("common.no_more", cx)
                ))
                .into_any_element()
        }
    }

    /// `FriendLogPageTable`: the search results, paginated.
    fn results(&self, commands: LogFilterCommands, cx: &mut Context<Self>) -> AnyElement {
        let s = self.session.read(cx);
        let striped = s.pref_bool("dataTableStriped", false);
        let compact = s.pref_str("tableDensity") == "compact";
        self.table.update(cx, |t, _| t.set_compact(compact));
        let (sizes, _) = self.page_sizes(cx);
        let total = self.ordered.borrow().len();
        let shown = {
            let t = self.table.read(cx);
            if t.page_count() <= 1 {
                total
            } else {
                total
                    .saturating_sub(t.page() * self.page_size)
                    .min(self.page_size)
            }
        };
        let p = theme(cx).palette().clone();
        let summary = t_count(
            "view.friend_log.label.showing_summary",
            total as i64,
            &[("shown", shown.to_string()), ("count", total.to_string())],
            cx,
        );
        DataTable::new("fl-table", &self.table)
            .page_sizes(sizes)
            .striped(striped)
            .row_menu(move |row, cx| log_filter_entries(&filter_target(row, cx), &commands, cx))
            .footer_start(
                div()
                    .flex()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .children(bold_runs(&summary, &p)),
            )
            .page_keys_scope(&self.focus)
            .size_full()
            .into_any_element()
    }
}

/// `<Trans>`'s `<b>` tags: the marked text in the foreground, medium.
fn bold_runs(text: &str, p: &vrcx_0_native_kit::theme::Palette) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<b>") {
        if start > 0 {
            out.push(div().child(rest[..start].to_string()).into_any_element());
        }
        let after = &rest[start + 3..];
        let Some(end) = after.find("</b>") else {
            rest = after;
            break;
        };
        out.push(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .child(after[..end].to_string())
                .into_any_element(),
        );
        rest = &after[end + 4..];
    }
    if !rest.is_empty() {
        out.push(div().child(rest.to_string()).into_any_element());
    }
    out
}

impl Render for FriendLogPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let commands = self.commands(cx);
        let toolbar = self.toolbar(cx);
        let has_rows = !self.ordered.borrow().is_empty();
        let is_loading = self.load == Load::Running && self.rows.is_empty();
        let is_error = self.load == Load::Error && self.rows.is_empty();
        let body = if is_loading {
            loading_state(
                "fl-loading",
                t(
                    "view.friend_log.loading.loading_the_friend_history_snapshot",
                    cx,
                ),
                EmptyVariant::Table,
                cx,
            )
            .into_any_element()
        } else if is_error {
            Empty::new(t("view.friend_log.error.friend_history_failed_to_load", cx))
                .variant(EmptyVariant::Table)
                .description(if self.detail.is_empty() {
                    t("common.error.failed_to_load_data", cx)
                } else {
                    self.detail.clone().into()
                })
                .into_any_element()
        } else if (has_rows || self.has_more) && !self.search_mode() {
            self.live_list(commands, cx)
        } else if has_rows {
            self.results(commands, cx)
        } else {
            self.empty_state(cx)
        };
        // `useShiftKeyHeld`: the delete buttons turn into "skip the
        // confirmation" crosses while Shift is down.
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                page_scaffold(false)
                    .child(toolbar)
                    .child(page_body().child(body)),
            )
    }
}
