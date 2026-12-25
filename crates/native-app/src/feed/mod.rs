//! The Feed page (`FeedPage` in table mode): the toolbar (view mode, the
//! active filter chips, the type menu, the friend-scope search with its
//! date range, the column menu), then either the live list
//! (`FeedVirtualListShell`: day headings, one row per friend event, an
//! expandable comparison, older rows loaded as the end nears) or, while a
//! search, scope or date range is set, the paginated results table
//! (`FeedTableShell`).

pub(crate) mod avatar_author;
pub(crate) mod cells;
mod columns;
mod columns_manager;
mod diff;
mod first_run_tip;
pub(crate) mod table_store;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, FontWeight, SharedString,
    Subscription, Window,
};
use serde_json::Value;
use vrcx_0_contracts::feed::{
    FeedCursorInput, FeedFilter, FeedLatestQueryInput, FeedQueryMode, FeedRowOutput,
    FeedRowsQueryInput, FeedSearchQueryInput,
};
use vrcx_0_native_kit::chips_combobox::{ChipItem, ChipsCombobox, ChipsComboboxState, QueryReason};
use vrcx_0_native_kit::components::{
    icon, kbd, spinner, spinner_sized, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::data_table::{
    log_filter_entries, table_column_visibility_menu, Column, ColumnLabel, DataTable,
    DataTableState, LogFilterCommands, Sort,
};
use vrcx_0_native_kit::date_range_filter::DateRangeFilter;
use vrcx_0_native_kit::dates::{day_key, format_date_filter, local_day_key, today, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{ContextMenu, DropdownMenu, MenuItem, Tooltip};
use vrcx_0_native_kit::page::{
    at_least, page_body, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_segmented, toolbar_views, LeadingChip, SegmentOption, ToolbarFilterChips, SM,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};
use vrcx_0_native_kit::virtual_list::{row_content, ColumnHeader, VirtualList, VirtualListState};

use self::cells::{detail_cell, expanded_cell, filter_target, time_cell, type_cell, user_link};
use crate::entity::actions::toast;
use crate::entity::table_prefs;
use crate::entity::text::date_prefs;
use crate::revisions::{ConfigSeen, Visit};
use crate::session::Session;

use self::table_store::TableStore;
use crate::friend_log::logic::iso_range;

/// A list's footer after older rows failed to load: the message and a retry.
fn load_older_retry(
    id: impl Into<gpui::ElementId>,
    cx: &App,
    retry: impl Fn(&mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(t("view.friend_log.load_older_failed", cx))
        .child(
            Button::new(id, t("common.action.retry", cx))
                .variant(ButtonVariant::Link)
                .on_click(move |_, _, cx| retry(cx)),
        )
        .into_any_element()
}

/// `FEED_PAGE_SIZE`.
const PAGE_SIZE: usize = 80;
/// `searchLimit`'s default.
const SEARCH_LIMIT: i64 = 50_000;
/// `MAX_FRIEND_CANDIDATES` in the search box.
const MAX_CANDIDATES: usize = 50;
/// `NEW_ROW_FEEDBACK_MS` / `NEW_ROW_ANIMATION_LIMIT`.
const ARRIVAL_MS: u64 = 1600;
const ARRIVAL_LIMIT: usize = 6;
/// `FEED_TABLE_DEFAULT_PAGE_SIZES`.
const PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// The type filters in menu order (`FEED_FILTER_TYPES`).
const TYPES: [(&str, FeedFilter); 6] = [
    ("GPS", FeedFilter::Gps),
    ("Online", FeedFilter::Online),
    ("Offline", FeedFilter::Offline),
    ("Status", FeedFilter::Status),
    ("Avatar", FeedFilter::Avatar),
    ("Bio", FeedFilter::Bio),
];

fn filter_name(filter: FeedFilter) -> &'static str {
    TYPES
        .iter()
        .find(|(_, f)| *f == filter)
        .map(|(n, _)| *n)
        .unwrap_or("")
}

fn filter_of(name: &str) -> Option<FeedFilter> {
    TYPES.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

/// The data columns (`useFeedColumns`) as table columns: date 96 (150
/// when searching), user 180, type 150 (TanStack's default), detail the
/// rest. The expander sits before them.
const EXPANDER: f32 = 40.;
/// `FeedColumns`' date width in the live list and in the search results.
const DATE_WIDTH: f32 = 96.;
const DATE_WIDTH_SEARCH: f32 = 150.;
/// The table's storage id (`getDataTableStorageKey('feed')`) and the
/// columns it sorts by (`FEED_TABLE_SORT_COLUMN_IDS`).
const TABLE_ID: &str = "feed";
const SORT_IDS: [&str; 3] = ["created_at", "type", "displayName"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Running,
    Ready,
    Error,
}

/// `FeedListEntry`.
#[derive(Clone)]
enum Entry {
    Day(String),
    Row(usize),
}

pub struct FeedPage {
    session: Entity<Session>,
    focus: FocusHandle,
    list: VirtualListState,
    rows: Rc<RefCell<Vec<FeedRowOutput>>>,
    entries: Rc<RefCell<Vec<Entry>>>,
    expanded: Rc<RefCell<HashSet<String>>>,
    /// The search field with the friend scope as chips.
    search: Entity<ChipsComboboxState>,
    /// `searchDraft`, `searchQuery` (committed with Enter), the scoped
    /// users and the date range.
    draft: String,
    query: String,
    scoped: Vec<String>,
    date_from: String,
    date_to: String,
    filters: Vec<FeedFilter>,
    favorites_only: bool,
    /// The saved filters were read (`preferencesReady`).
    prefs_ready: bool,
    /// The search results.
    table: Entity<DataTableState<FeedRowOutput>>,
    load: Load,
    has_more: bool,
    loading_older: bool,
    load_older_failed: bool,
    /// The search table page an older load failed on: `render` does not
    /// ask again until the table leaves it.
    older_failed_page: Option<usize>,
    cursor: Option<FeedCursorInput>,
    /// The query generation: bumped by every fresh load.
    request: u64,
    /// The live re-query generation, and whether one is in flight or owed
    /// (it must not replace the rows while an older page is loading).
    live_request: u64,
    live_in_flight: bool,
    live_stale: bool,
    /// `loadAllSearchResults` of the loaded search.
    load_all: bool,
    /// What the rows were loaded for: user, feed revision.
    loaded_for: Option<(SharedString, u64)>,
    requery_pending: bool,
    reset_key: u64,
    /// `newSinceLeftCount`: rows that arrived while scrolled away.
    new_count: usize,
    /// `useFeedNewTopRowKeys`: rows that just arrived at the top, with when.
    arrivals: Rc<RefCell<HashMap<String, Instant>>>,
    /// The [`Self::user_lists`] the rows were loaded with.
    lists_for: (Vec<String>, Vec<String>, Vec<String>),
    /// Whether feed history was off when they were loaded.
    persistence_off_for: bool,
    /// The saved filters and layout, which the other feed view writes too.
    saved_seen: ConfigSeen,
    /// The results table needs the new rows.
    table_dirty: bool,
    /// The saved column layout, sorting and page size.
    store: TableStore,
    /// `FeedFirstRunTip`: shown, dismissed, and the user it was checked for.
    tip: bool,
    tip_dismissed: bool,
    tip_checked_for: Option<SharedString>,
    /// Columns mode (`FeedColumnsMode`) and the saved view mode.
    columns: Entity<columns::FeedColumns>,
    /// Ends a route's table view once the page was left.
    visit: Visit,
    _subs: Vec<Subscription>,
}

impl FeedPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t("view.feed.search_placeholder", cx).to_string();
        let search = cx.new(|cx| {
            ChipsComboboxState::new(&placeholder, Vec::new(), Vec::new(), window, cx).no_filter()
        });
        // The saved language is applied after the page is built.
        vrcx_0_native_kit::i18n::on_locale_change(window, cx, |page: &mut Self, window, cx| {
            let text = t("view.feed.search_placeholder", cx);
            page.search
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
        });
        let page = cx.entity().downgrade();
        search.update(cx, |s, _| {
            let pg = page.clone();
            s.on_query(move |text, reason, _, cx| {
                let _ = pg.update(cx, |page, cx| match reason {
                    QueryReason::Typed => {
                        page.draft = text;
                        page.refresh_candidates(cx);
                        cx.notify();
                    }
                    // `input-clear` from a pick: `onClearSearch`.
                    QueryReason::Picked => page.clear_search(cx),
                });
            });
            let pg = page.clone();
            s.on_commit(move |_, cx| {
                let _ = pg.update(cx, |page, cx| {
                    page.query = page.draft.clone();
                    page.reload(cx);
                    cx.notify();
                });
            });
            let pg = page.clone();
            s.on_change(move |selected, _, cx| {
                let ids: Vec<String> = selected.iter().map(|v| v.to_string()).collect();
                let _ = pg.update(cx, |page, cx| page.set_scope(ids, cx));
            });
        });
        let columns = Self::columns(&session);
        let table = cx.new(|_| {
            DataTableState::new(columns, Vec::new())
                .page_size(20)
                .order_lock(false)
                .same_row(|a, b| {
                    a.row_id == b.row_id
                        && a.source_rank == b.source_rank
                        && a.r#type == b.r#type
                        && a.created_at == b.created_at
                        && a.user_id == b.user_id
                        && a.location == b.location
                })
        });
        let store = TableStore::new(TABLE_ID, &SORT_IDS, table.read(cx));
        let saved_seen = store.seen(&["VRCX_feedTableFilters", "VRCX_feedTableVIPFilter"]);
        let columns_view = cx.new(|cx| columns::FeedColumns::new(session.clone(), cx));
        let subs = vec![
            cx.observe(&columns_view, |_, _, cx| cx.notify()),
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.observe(&table, |page, table, cx| {
                page.store.changed(&table, &page.session, cx);
                page.saved_seen.mark();
                // `loadAllSearchResults` is a dependency of the search.
                if page.search_mode()
                    && page.loaded_for.is_some()
                    && loads_all(table.read(cx).sorting()) != page.load_all
                {
                    page.reload(cx);
                }
                cx.notify()
            }),
        ];
        let mut page = Self {
            session,
            focus: cx.focus_handle(),
            list: VirtualListState::new(40.),
            rows: Rc::default(),
            entries: Rc::default(),
            expanded: Rc::default(),
            search,
            draft: String::new(),
            query: String::new(),
            scoped: Vec::new(),
            date_from: String::new(),
            date_to: String::new(),
            filters: Vec::new(),
            favorites_only: false,
            prefs_ready: false,
            table,
            load: Load::Idle,
            has_more: false,
            loading_older: false,
            load_older_failed: false,
            older_failed_page: None,
            cursor: None,
            request: 0,
            live_request: 0,
            live_in_flight: false,
            live_stale: false,
            load_all: false,
            loaded_for: None,
            requery_pending: false,
            reset_key: 0,
            new_count: 0,
            arrivals: Rc::default(),
            lists_for: Default::default(),
            persistence_off_for: false,
            saved_seen,
            table_dirty: false,
            store,
            tip: false,
            tip_dismissed: false,
            tip_checked_for: None,
            columns: columns_view,
            visit: Visit::new(Duration::ZERO),
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    /// `useFeedColumns`: the expander, date, user, type and detail.
    fn columns(session: &Entity<Session>) -> Vec<Column<FeedRowOutput>> {
        let created =
            |r: &FeedRowOutput| SharedString::from(r.created_at.clone().unwrap_or_default());
        let name_session = session.clone();
        let detail_session = session.clone();
        vec![
            Column::new("expander", "", EXPANDER, |_: &FeedRowOutput| {
                SharedString::default()
            })
            .min(EXPANDER)
            .max(EXPANDER)
            .unsortable()
            .fixed()
            .always_shown()
            .cell(|row, open, _, cx| expander(row, open, cx)),
            Column::new(
                "created_at",
                ColumnLabel::Key("table.feed.date"),
                DATE_WIDTH,
                created,
            )
            .cell(|row, _, _, _| {
                let id = format!("feed-t-{}", row_id(row));
                time_cell(id.into(), row, DateFilter::Short)
            }),
            Column::new(
                "displayName",
                ColumnLabel::Key("table.feed.user"),
                180.,
                move |r: &FeedRowOutput| {
                    SharedString::from(r.display_name.clone().unwrap_or_default())
                },
            )
            .primary()
            .cell(move |row, _, _, cx| {
                let id = format!("feed-u-{}", row_id(row));
                let commands = table_commands(&name_session, cx);
                user_link(id.into(), row, &name_session, &commands, cx)
            }),
            Column::new(
                "type",
                ColumnLabel::Key("table.feed.type"),
                150.,
                |r: &FeedRowOutput| SharedString::from(r.r#type.clone().unwrap_or_default()),
            )
            .cell(|row, _, _, cx| type_cell(row.r#type.as_deref().unwrap_or(""), cx)),
            Column::new(
                "detail",
                ColumnLabel::Key("table.feed.detail"),
                300.,
                |r: &FeedRowOutput| {
                    let parts = [
                        &r.location,
                        &r.world_name,
                        &r.status_description,
                        &r.avatar_name,
                        &r.bio,
                    ];
                    SharedString::from(
                        parts
                            .iter()
                            .filter_map(|v| v.as_deref())
                            .filter(|v| !v.is_empty())
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                },
            )
            .min(100.)
            .unsortable()
            .cell(move |row, _, _, cx| {
                let id = format!("feed-d-{}", row_id(row));
                let commands = table_commands(&detail_session, cx);
                detail_cell(id.into(), row, &detail_session, Some(&commands), cx)
            }),
        ]
    }

    /// `searchMode`: a committed search, a user scope or a date range.
    fn search_mode(&self) -> bool {
        !self.query.trim().is_empty()
            || !self.scoped.is_empty()
            || !self.date_from.is_empty()
            || !self.date_to.is_empty()
    }

    fn has_active_filters(&self) -> bool {
        self.search_mode() || !self.filters.is_empty() || self.favorites_only
    }

    /// Loads once signed in (after reading the saved filters), again for
    /// a new user, new [`Self::user_lists`] or feed history turned off or
    /// on, and merges live entries as they
    /// arrive (`subscribeFeedLiveMerge`), counting the new ones while
    /// scrolled away.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() || s.preferences.is_null() {
            return;
        }
        if !self.prefs_ready {
            self.read_saved_filters(cx);
            return;
        }
        let key = (s.user_id.clone(), s.feed_revision);
        let persistence_off = s.pref_bool("feedPersistenceDisabled", false);
        let lists = self.user_lists(cx);
        match &self.loaded_for {
            None => self.reload(cx),
            Some((user, _)) if *user != key.0 => {
                self.clear_account_view(cx);
                self.reload(cx);
            }
            _ if lists != self.lists_for || persistence_off != self.persistence_off_for => {
                self.reload(cx)
            }
            Some((_, rev))
                if *rev != key.1 && !self.search_mode() && self.load != Load::Running =>
            {
                self.schedule_requery(cx)
            }
            _ => {}
        }
        self.refresh_candidates(cx);
        self.check_first_run_tip(cx);
        cx.notify();
    }

    /// Another account: its predecessor's search, scope, dates and tip are
    /// dropped. The saved filters stay.
    fn clear_account_view(&mut self, cx: &mut Context<Self>) {
        self.scoped.clear();
        self.draft.clear();
        self.query.clear();
        self.date_from.clear();
        self.date_to.clear();
        self.tip = false;
        let search = self.search.clone();
        cx.defer(move |cx| {
            if let Some(window) = crate::platform::main_window::current(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    search.update(cx, |s, cx| {
                        s.set_selected(Vec::new(), window, cx);
                        s.set_text("", window, cx);
                    })
                });
            }
        });
    }

    /// `feedTableFilters` and `VRCX_feedTableVIPFilter`, then the first
    /// load.
    fn read_saved_filters(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.prefs_ready = true;
        let saved_table = self.store.read(&self.session, cx);
        cx.spawn(async move |this, cx| {
            let values = table_prefs::load_config(&backend).await;
            let get = |key: &str| table_prefs::config_value(&values, key);
            let filters: Vec<FeedFilter> = get("feedTableFilters")
                .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
                .unwrap_or_default()
                .iter()
                .filter_map(|n| filter_of(n))
                .collect();
            let vip = get("VRCX_feedTableVIPFilter").is_some_and(|v| v == "true");
            let saved = match saved_table {
                Some(read) => read.await,
                None => Value::Null,
            };
            let _ = this.update(cx, |page, cx| {
                let filters = normalize_filters(filters);
                // A user scope keeps favourites-only off.
                let vip = vip && page.scoped.is_empty();
                let changed = filters != page.filters || vip != page.favorites_only;
                page.filters = filters;
                page.favorites_only = vip;
                let (sizes, size) = page.page_sizes(cx);
                page.table.update(cx, |t, _| {
                    page.store.apply(&saved, &sizes, size, t);
                });
                // Read again after the other view changed them.
                let resorted =
                    page.search_mode() && loads_all(page.table.read(cx).sorting()) != page.load_all;
                if page.loaded_for.is_some() && (changed || resorted) {
                    page.reload(cx);
                }
                page.on_session(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `sanitizeFeedPageSizes` of `tablePageSizes` and the starting size
    /// (`tablePageSize`, 20, resolved against them).
    fn page_sizes(&self, cx: &App) -> (Vec<usize>, usize) {
        table_prefs::page_sizes_and_size(&self.session.read(cx).preferences, |sizes| {
            sizes.get(1).copied().unwrap_or(PAGE_SIZES[1])
        })
    }

    /// `useFirstRunTipVisibility`: once per user, the tip shows when it was
    /// not dismissed before and the feed has no row.
    fn check_first_run_tip(&mut self, cx: &mut Context<Self>) {
        let user = self.session.read(cx).user_id.clone();
        if user.is_empty() || self.tip_dismissed || self.tip_checked_for.as_ref() == Some(&user) {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.tip_checked_for = Some(user.clone());
        cx.spawn(async move |this, cx| {
            let needed = first_run_tip::needs_tip(backend, user.to_string()).await;
            let _ = this.update(cx, |page, cx| {
                if needed && !page.tip_dismissed && page.tip_checked_for.as_ref() == Some(&user) {
                    page.tip = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The tip's dismiss button: hidden and remembered (`setBool`).
    fn dismiss_tip(&mut self, cx: &mut Context<Self>) {
        self.tip = false;
        self.tip_dismissed = true;
        self.session.update(cx, |s, cx| {
            s.set_config(
                vec![(first_run_tip::WELCOME_SEEN_KEY, "true".to_string())],
                cx,
            )
        });
        cx.notify();
    }

    /// Saves the type filters and the favourites toggle.
    fn save_filters(&mut self, cx: &mut Context<Self>) {
        let names: Vec<&str> = self.filters.iter().map(|f| filter_name(*f)).collect();
        let json = serde_json::to_string(&names).unwrap_or_else(|_| "[]".into());
        let vip = self.favorites_only.to_string();
        self.session.update(cx, |s, cx| {
            s.set_config(
                vec![
                    ("VRCX_feedTableFilters", json),
                    ("VRCX_feedTableVIPFilter", vip),
                ],
                cx,
            )
        });
        self.saved_seen.mark();
    }

    /// At most one live re-query per 300ms.
    fn schedule_requery(&mut self, cx: &mut Context<Self>) {
        if self.requery_pending {
            return;
        }
        self.requery_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |page, cx| {
                page.requery_pending = false;
                // A running load re-checks the revision when it lands.
                if page.search_mode() || page.load == Load::Running {
                    return;
                }
                if page.loading_older {
                    page.live_stale = true;
                    return;
                }
                let count = page.rows.borrow().len().max(PAGE_SIZE);
                page.query_latest(count, false, cx);
            });
        })
        .detach();
    }

    /// The query's user lists: the chosen favourite groups' members while
    /// favourites-only (`useFeedGroupedFriendIds`), and the hidden users
    /// (`useFeedHiddenUserFilters`: excluded outright with "hide all",
    /// else only their locations hidden).
    fn user_lists(&self, cx: &App) -> (Vec<String>, Vec<String>, Vec<String>) {
        let s = self.session.read(cx);
        let mut favorites = if self.favorites_only {
            let selected: Vec<String> = s
                .preferences
                .get("localFavoriteFriendsGroups")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            s.roster.grouped_favorite_ids(&selected)
        } else {
            Vec::new()
        };
        // Compared to tell when to load again: the order means nothing.
        favorites.sort_unstable();
        let hidden = crate::entity::friend_actions::feed_hidden_users(s);
        if s.pref_bool("feedHiddenUsersHideAll", false) {
            (favorites, hidden, Vec::new())
        } else {
            (favorites, Vec::new(), hidden)
        }
    }

    /// A fresh load: the latest rows, or the search results.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.expanded.borrow_mut().clear();
        self.cursor = None;
        self.has_more = false;
        self.loading_older = false;
        self.load_older_failed = false;
        self.older_failed_page = None;
        self.live_in_flight = false;
        self.live_stale = false;
        self.new_count = 0;
        self.arrivals.borrow_mut().clear();
        self.lists_for = self.user_lists(cx);
        self.persistence_off_for = self
            .session
            .read(cx)
            .pref_bool("feedPersistenceDisabled", false);
        // `setPagination({ pageIndex: 0 })` on any filter change.
        self.table.update(cx, |t, _| t.first_page());
        if self.search_mode() {
            self.query_search(cx);
        } else {
            self.query_latest(PAGE_SIZE, true, cx);
        }
    }

    fn query_latest(&mut self, max_rows: usize, reset: bool, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let user = s.user_id.clone();
        let revision = s.feed_revision;
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        let input = FeedLatestQueryInput {
            user_id: user.to_string(),
            filters: self.filters.clone(),
            favorite_user_ids: favorites,
            scoped_user_ids: self.scoped.clone(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            favorites_only: self.favorites_only,
            max_rows: max_rows as i64,
        };
        if reset {
            self.request += 1;
            self.load = Load::Running;
        } else {
            self.live_request += 1;
            self.live_in_flight = true;
            self.live_stale = false;
        }
        let (request, live) = (self.request, self.live_request);
        self.loaded_for = Some((user, revision));
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().query_feed_latest(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request || (!reset && page.live_request != live) {
                    return;
                }
                if !reset {
                    page.live_in_flight = false;
                }
                match result {
                    Some(Ok(out)) => {
                        page.cursor = out.persisted_cursor;
                        page.has_more = out.persisted_has_more && page.cursor.is_some();
                        if !reset {
                            page.note_arrivals(&out.rows, cx);
                        }
                        page.set_rows(out.rows, reset);
                        page.load = Load::Ready;
                    }
                    // A failed live merge keeps the rows.
                    _ if !reset => {}
                    _ => {
                        page.set_rows(Vec::new(), reset);
                        page.load = Load::Error;
                    }
                }
                // Entries that arrived while the fresh load ran.
                if reset && !page.search_mode() && page.session.read(cx).feed_revision != revision {
                    page.schedule_requery(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// New rows above the old first one: counted while scrolled away
    /// (`newSinceLeftCount`), flashed at the top (`useFeedNewTopRowKeys`).
    fn note_arrivals(&mut self, next: &[FeedRowOutput], cx: &mut Context<Self>) {
        let old_keys: HashSet<String> = self.rows.borrow().iter().map(row_id).collect();
        let Some(first) = self.rows.borrow().first().map(row_id) else {
            return;
        };
        let added = next
            .iter()
            .filter(|r| !old_keys.contains(&row_id(r)))
            .count();
        if self.list.scroll_top() >= 1. && added > 0 {
            self.new_count += added;
        }
        let keys: Vec<String> = next.iter().map(row_id).collect();
        let Some(at) = keys.iter().position(|k| *k == first).filter(|&i| i > 0) else {
            return;
        };
        let now = Instant::now();
        {
            let mut arrivals = self.arrivals.borrow_mut();
            for key in keys.into_iter().take(at.min(ARRIVAL_LIMIT)) {
                arrivals.insert(key, now);
            }
        }
        // Redraw while the flashes fade, then drop them.
        cx.spawn(async move |this, cx| {
            let frames = ARRIVAL_MS / 50;
            for _ in 0..frames {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |page, cx| {
                page.arrivals
                    .borrow_mut()
                    .retain(|_, at| at.elapsed() < Duration::from_millis(ARRIVAL_MS));
                cx.notify();
            });
        })
        .detach();
    }

    fn query_search(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let user = s.user_id.clone();
        let revision = s.feed_revision;
        let search_limit = s
            .preferences
            .pointer("/tableLimits/searchLimit")
            .and_then(Value::as_i64)
            .filter(|n| *n > 0)
            .unwrap_or(SEARCH_LIMIT);
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        // `queryFeedSearch`: a page at a time, unless the table is sorted
        // some other way than newest first.
        self.load_all = loads_all(self.table.read(cx).sorting());
        let search = self.query.trim().to_string();
        // A scope alone is `queryFeedLatest`.
        let latest = search.is_empty() && self.date_from.is_empty() && self.date_to.is_empty();
        let input = FeedSearchQueryInput {
            user_id: user.to_string(),
            search,
            filters: self.filters.clone(),
            favorite_user_ids: favorites,
            scoped_user_ids: self.scoped.clone(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            favorites_only: self.favorites_only,
            date_from: iso_range(&self.date_from, false),
            date_to: iso_range(&self.date_to, true),
            max_rows: if self.load_all {
                search_limit
            } else {
                PAGE_SIZE as i64
            },
        };
        self.request += 1;
        let request = self.request;
        self.load = Load::Running;
        self.loaded_for = Some((user, revision));
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    if latest {
                        h.local_data().query_feed_latest(FeedLatestQueryInput {
                            user_id: input.user_id,
                            filters: input.filters,
                            favorite_user_ids: input.favorite_user_ids,
                            scoped_user_ids: input.scoped_user_ids,
                            excluded_user_ids: input.excluded_user_ids,
                            location_hidden_user_ids: input.location_hidden_user_ids,
                            favorites_only: input.favorites_only,
                            max_rows: input.max_rows,
                        })
                    } else {
                        h.local_data().query_feed_search(input)
                    }
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                match result {
                    Some(Ok(out)) => {
                        page.cursor = out.persisted_cursor;
                        page.has_more =
                            !page.load_all && out.persisted_has_more && page.cursor.is_some();
                        page.set_rows(out.rows, true);
                        page.load = Load::Ready;
                    }
                    _ => {
                        page.set_rows(Vec::new(), true);
                        page.load = Load::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The search table is on its last loaded page: load the next one.
    fn load_next_search_page(&mut self, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let page = table.page();
        let shown = (page + 1) * table.rows_per_page();
        // Called from `render`: a failed load must not ask again by itself.
        if self.older_failed_page == Some(page) {
            return;
        }
        self.older_failed_page = None;
        if shown >= self.rows.borrow().len() {
            self.load_older(cx);
        }
    }

    /// `loadOlder`: the next page after the cursor (`queryFeedPage`), a
    /// search while there is search text or a date range.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.loading_older || !self.has_more || self.load != Load::Ready {
            return;
        }
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        if s.pref_bool("feedPersistenceDisabled", false) {
            return;
        }
        let (favorites, excluded, location_hidden) = self.user_lists(cx);
        let search = self.query.trim().to_string();
        let mode = if search.is_empty() && self.date_from.is_empty() && self.date_to.is_empty() {
            FeedQueryMode::Lookup
        } else {
            FeedQueryMode::Search
        };
        let input = FeedRowsQueryInput {
            user_id: s.user_id.to_string(),
            mode,
            search,
            filters: self.filters.clone(),
            vip_list: favorites,
            scoped_user_ids: self.scoped.clone(),
            excluded_user_ids: excluded,
            location_hidden_user_ids: location_hidden,
            max_entries: PAGE_SIZE as i64,
            date_from: iso_range(&self.date_from, false),
            date_to: iso_range(&self.date_to, true),
            cursor: Some(cursor),
        };
        let request = self.request;
        self.loading_older = true;
        self.load_older_failed = false;
        self.older_failed_page = None;
        // A re-query in flight does not know about this page: run it after.
        if self.live_in_flight {
            self.live_request += 1;
            self.live_in_flight = false;
            self.live_stale = true;
        }
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().feed_rows_query(input))
                .await;
            let _ = this.update(cx, |page, cx| {
                if page.request != request {
                    return;
                }
                page.loading_older = false;
                match result {
                    Some(Ok(rows)) => {
                        page.cursor = rows.iter().rev().find_map(cursor_of);
                        page.has_more = page.cursor.is_some() && rows.len() >= PAGE_SIZE;
                        let mut all = page.rows.borrow().clone();
                        append_unique(&mut all, rows);
                        page.set_rows(all, false);
                    }
                    _ => {
                        page.load_older_failed = true;
                        page.older_failed_page = Some(page.table.read(cx).page());
                        // The search table has no footer to say so.
                        if page.search_mode() && !page.columns.read(cx).active() {
                            let message = t("view.friend_log.load_older_failed", cx);
                            toast(ToastKind::Error, message, cx);
                        }
                    }
                }
                if std::mem::take(&mut page.live_stale) {
                    page.schedule_requery(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stores the rows and rebuilds the entries (`buildFeedListEntries`): a
    /// day heading before each day's first row, but not today's.
    fn set_rows(&mut self, rows: Vec<FeedRowOutput>, reset: bool) {
        let today = day_key(today());
        let mut seen: HashSet<String> = HashSet::from([today]);
        let mut entries = Vec::new();
        let mut keys = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let created = row.created_at.clone().unwrap_or_default();
            let day = local_day_key(created.as_str());
            if !day.is_empty() && seen.insert(day.clone()) {
                keys.push(SharedString::from(format!("day:{day}")));
                entries.push(Entry::Day(created));
            }
            keys.push(row_id(row).into());
            entries.push(Entry::Row(i));
        }
        let ids: HashSet<String> = rows.iter().map(row_id).collect();
        self.expanded.borrow_mut().retain(|k| ids.contains(k));
        *self.rows.borrow_mut() = rows;
        *self.entries.borrow_mut() = entries;
        self.table_dirty = true;
        if reset {
            self.reset_key += 1;
        }
        self.list.set_rows(keys, format!("feed-{}", self.reset_key));
    }

    /// Pushes the rows to the results table with the columns for the mode.
    fn sync_table(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.table_dirty) {
            return;
        }
        let rows = self.rows.borrow().clone();
        self.table.update(cx, |t, _| t.set_rows(rows));
    }

    /// `setFeedFilters`: deduplicated, all of them meaning none.
    fn set_filters(&mut self, filters: Vec<FeedFilter>, cx: &mut Context<Self>) {
        self.filters = normalize_filters(filters);
        self.save_filters(cx);
        self.reload(cx);
        cx.notify();
    }

    /// `toggleFeedFilter`, or every type for `None`.
    fn toggle_filter(&mut self, filter: Option<FeedFilter>, cx: &mut Context<Self>) {
        let mut next = self.filters.clone();
        match filter {
            None => next.clear(),
            Some(f) => {
                if let Some(i) = next.iter().position(|x| *x == f) {
                    next.remove(i);
                } else {
                    next.push(f);
                }
            }
        }
        self.set_filters(next, cx);
    }

    fn set_favorites_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.favorites_only = on;
        self.save_filters(cx);
        self.reload(cx);
        cx.notify();
    }

    /// `setUserScope`: a scope turns favourites-only off.
    fn set_scope(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let mut seen = HashSet::new();
        let ids: Vec<String> = ids
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && seen.insert(s.clone()))
            .collect();
        if ids == self.scoped {
            return;
        }
        self.scoped = ids.clone();
        if !ids.is_empty() && self.favorites_only {
            self.favorites_only = false;
            self.save_filters(cx);
        }
        let selected: Vec<SharedString> = ids.into_iter().map(Into::into).collect();
        let search = self.search.clone();
        cx.defer(move |cx| {
            if let Some(window) = crate::platform::main_window::current(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    search.update(cx, |s, cx| {
                        if s.selected() != selected.as_slice() {
                            s.set_selected(selected, window, cx)
                        }
                    })
                });
            }
        });
        self.refresh_candidates(cx);
        self.reload(cx);
        cx.notify();
    }

    /// `clearSearch`: the draft and the committed search.
    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.draft.clear();
        let had = !self.query.is_empty();
        self.query.clear();
        self.set_search_text(String::new(), cx);
        self.refresh_candidates(cx);
        if had {
            self.reload(cx);
        }
        cx.notify();
    }

    fn set_search_text(&self, text: String, cx: &mut Context<Self>) {
        let search = self.search.clone();
        cx.defer(move |cx| {
            if let Some(window) = crate::platform::main_window::current(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    search.update(cx, |s, cx| s.set_text(&text, window, cx))
                });
            }
        });
    }

    fn set_date_range(&mut self, from: String, to: String, cx: &mut Context<Self>) {
        self.date_from = from;
        self.date_to = to;
        self.reload(cx);
        cx.notify();
    }

    /// `onClearFilters`: types, search, dates, favourites and scope.
    fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.filters.clear();
        self.favorites_only = false;
        self.save_filters(cx);
        self.date_from.clear();
        self.date_to.clear();
        self.draft.clear();
        self.query.clear();
        self.set_search_text(String::new(), cx);
        self.set_scope(Vec::new(), cx);
        self.reload(cx);
        cx.notify();
    }

    /// `candidateIds`: the scoped users matching the draft, then up to 50
    /// more friends whose name contains it, in roster order.
    fn refresh_candidates(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let query = crate::confusables::to_search_key(self.draft.trim());
        let name_of = |id: &str| -> Option<String> {
            s.roster
                .friends
                .get(id)
                .map(|f| f.display_name.clone())
                .filter(|n| !n.is_empty())
        };
        let matches = |id: &str| {
            name_of(id).is_some_and(|n| {
                query.is_empty() || crate::confusables::to_search_key(&n).contains(&query)
            })
        };
        let items = candidate_items(&self.scoped, s.roster.order(), name_of, matches);
        self.search.update(cx, |st, cx| {
            st.set_items(items);
            cx.notify();
        });
    }

    /// The row filters (`rowFilterCommands`).
    fn commands(&self, cx: &mut Context<Self>) -> LogFilterCommands {
        let page = cx.entity().downgrade();
        let scoped = self.scoped.clone();
        let current: Vec<FeedFilter> = if self.filters.is_empty() {
            TYPES.iter().map(|(_, f)| *f).collect()
        } else {
            self.filters.clone()
        };
        let pg = page.clone();
        let only_user = Rc::new(
            move |(id, _): (String, String), _: &mut Window, cx: &mut App| {
                let _ = pg.update(cx, |p, cx| p.set_scope(vec![id], cx));
            },
        );
        let pg = page.clone();
        let add_user = (!scoped.is_empty()).then(|| {
            let scoped = scoped.clone();
            Rc::new(move |id: String, _: &mut Window, cx: &mut App| {
                let mut next = scoped.clone();
                if !next.contains(&id) {
                    next.push(id);
                }
                let _ = pg.update(cx, |p, cx| p.set_scope(next, cx));
            }) as Rc<dyn Fn(String, &mut Window, &mut App)>
        });
        let pg = page.clone();
        let only_type = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            if let Some(f) = filter_of(&kind) {
                let _ = pg.update(cx, |p, cx| p.set_filters(vec![f], cx));
            }
        });
        let cur = current.clone();
        let can_exclude = Rc::new(move |kind: &str| cur.iter().any(|f| filter_name(*f) != kind));
        let pg = page.clone();
        let exclude = Rc::new(move |kind: String, _: &mut Window, cx: &mut App| {
            let next: Vec<FeedFilter> = current
                .iter()
                .copied()
                .filter(|f| filter_name(*f) != kind)
                .collect();
            let _ = pg.update(cx, |p, cx| p.set_filters(next, cx));
        });
        let pg = page;
        let only_world = Rc::new(move |world: String, _: &mut Window, cx: &mut App| {
            let _ = pg.update(cx, |p, cx| {
                p.draft = world.clone();
                p.query = world.clone();
                p.set_search_text(world.clone(), cx);
                p.reload(cx);
                cx.notify();
            });
        });
        LogFilterCommands {
            only_user: Some(only_user),
            add_user_to_scope: add_user,
            can_filter_type: Some(Rc::new(|kind: &str| filter_of(kind).is_some())),
            only_type: Some(only_type),
            can_exclude_type: Some(can_exclude),
            exclude_type: Some(exclude),
            only_world: Some(only_world),
        }
    }
}

/// `normalizeFeedFilters` then "all of them is none".
fn normalize_filters(filters: Vec<FeedFilter>) -> Vec<FeedFilter> {
    let mut out: Vec<FeedFilter> = Vec::new();
    for f in filters {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    if out.len() == TYPES.len() {
        Vec::new()
    } else {
        out
    }
}

/// The page's row filters, for cells drawn by the results table.
fn table_commands(session: &Entity<Session>, cx: &App) -> LogFilterCommands {
    cx.try_global::<FeedCommands>()
        .filter(|c| c.0 == session.entity_id())
        .map(|c| c.1.clone())
        .unwrap_or_default()
}

/// The feed page's current row filters, set each render so table cells
/// (built by the kit with no page handle) can reach them.
struct FeedCommands(gpui::EntityId, LogFilterCommands);
impl gpui::Global for FeedCommands {}

/// `getFeedRowId`.
fn row_id(row: &FeedRowOutput) -> String {
    let kind = row.r#type.as_deref().unwrap_or("");
    match row.row_id {
        Some(id) => format!(
            "row:{kind}:{}:{id}",
            row.source_rank.map(|r| r.to_string()).unwrap_or_default()
        ),
        None => format!(
            "{kind}:{}:{}:{}",
            row.created_at.as_deref().unwrap_or(""),
            row.user_id.as_deref().unwrap_or(""),
            row.location.as_deref().unwrap_or("")
        ),
    }
}

/// The sorting needs every result (`loadAllSearchResults`): anything but
/// none or newest first.
fn loads_all(sorting: Option<(SharedString, Sort)>) -> bool {
    sorting.is_some_and(|(id, dir)| &*id != "created_at" || dir != Sort::Desc)
}

/// `appendUniqueFeedRows`.
fn append_unique(rows: &mut Vec<FeedRowOutput>, next: Vec<FeedRowOutput>) {
    let mut seen: HashSet<String> = rows.iter().map(row_id).collect();
    rows.extend(next.into_iter().filter(|r| seen.insert(row_id(r))));
}

/// `resolveFeedCursor`.
fn cursor_of(row: &FeedRowOutput) -> Option<FeedCursorInput> {
    Some(FeedCursorInput {
        created_at: row.created_at.clone()?,
        source_rank: row.source_rank?,
        row_id: row.row_id?,
    })
}

/// `canExpandFeedRow`.
fn can_expand(row: &FeedRowOutput) -> bool {
    fn s(v: &Option<String>) -> &str {
        v.as_deref().unwrap_or("")
    }
    match row.r#type.as_deref().unwrap_or("") {
        "GPS" => !s(&row.previous_location).is_empty(),
        "Status" => s(&row.status_description) != s(&row.previous_status_description),
        "Avatar" => [
            &row.previous_current_avatar_thumbnail_image_url,
            &row.previous_current_avatar_image_url,
            &row.current_avatar_thumbnail_image_url,
            &row.current_avatar_image_url,
        ]
        .iter()
        .any(|v| !s(v).is_empty()),
        "Bio" => !s(&row.bio).is_empty() || !s(&row.previous_bio).is_empty(),
        _ => false,
    }
}

/// The expander (`icon-sm` ghost chevron, turned down when open, hidden
/// until the row is hovered unless open).
fn expander(row: &FeedRowOutput, open: bool, cx: &App) -> AnyElement {
    if !can_expand(row) {
        return div().into_any_element();
    }
    let muted = theme(cx).palette().get("muted-foreground");
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .child(icon(chevron(open), 16., muted))
        .into_any_element()
}

fn chevron(open: bool) -> &'static str {
    if open {
        "chevron-down"
    } else {
        "chevron-right"
    }
}

// ---------------------------------------------------------------- Render

impl FeedPage {
    /// `isFavoritesLoaded`: the favourites snapshot has arrived.
    fn favorites_loaded(&self, cx: &App) -> bool {
        let s = self.session.read(cx);
        s.roster.loaded
            || !s.roster.favorites.is_empty()
            || s.phase_snapshot
                .pointer("/favoritesBaseline/snapshot")
                .is_some_and(serde_json::Value::is_object)
    }

    /// `FeedEmptyState`: "no rows match" with Clear when filtered, else the
    /// feed's own empty state; a spinner while loading.
    fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.load {
            Load::Running | Load::Idle => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("feed-loading", cx))
                .child(t("view.feed.loading.loading_feed_rows", cx))
                .into_any_element(),
            // `favoritesOnly && !isFavoritesLoaded`.
            Load::Error | Load::Ready if self.favorites_only && !self.favorites_loaded(cx) => div()
                .child(t("view.feed.label.favorites_are_still_hydrating", cx))
                .into_any_element(),
            Load::Error => div()
                .child(t("view.feed.error.feed_query_failed", cx))
                .into_any_element(),
            Load::Ready if self.has_active_filters() => {
                let page = cx.entity().downgrade();
                Empty::new(t(
                    "view.feed.empty.no_feed_rows_match_the_current_filters",
                    cx,
                ))
                .variant(EmptyVariant::Table)
                .icon("search-x")
                .child(
                    Button::new(
                        "feed-clear-filters",
                        t("empty_state.clear_search_and_filters", cx),
                    )
                    .variant(ButtonVariant::Link)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.clear_all(cx));
                    }),
                )
                .into_any_element()
            }
            Load::Ready => Empty::new(t("empty_state.feed_title", cx))
                .variant(EmptyVariant::Table)
                .icon("rss")
                .description(t("empty_state.feed_description", cx))
                .into_any_element(),
        }
    }

    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity().downgrade();

        // `FeedViewModeToggle`.
        let columns_mode = self.columns.read(cx).active();
        let columns_view = self.columns.clone();
        let view = toolbar_segmented(
            "feed-view",
            &[
                SegmentOption::new(t("view.feed.modes.table", cx)).icon("table"),
                SegmentOption::new(t("view.feed.modes.columns", cx)).icon("columns-3"),
            ],
            Some(usize::from(columns_mode)),
            true,
            move |i, _, cx| {
                columns_view.update(cx, |c, cx| c.set_active(i == 1, cx));
            },
        );
        if columns_mode {
            return columns::toolbar(&self.columns, view.into_any_element(), cx);
        }

        let scoped = !self.scoped.is_empty();
        let chips = {
            let pg = page.clone();
            let pg2 = page.clone();
            ToolbarFilterChips::new(
                "feed-chips",
                TYPES
                    .iter()
                    .map(|(n, _)| t(&format!("view.feed.filters.{n}"), cx)),
                self.filters
                    .iter()
                    .filter_map(|f| TYPES.iter().position(|(_, x)| x == f)),
            )
            .leading(LeadingChip {
                label: t("view.feed.toolbar.grouped_friends_only", cx),
                icon: "star-filled".into(),
                pressed: self.favorites_only,
                disabled: scoped,
                on_pressed_change: Rc::new(move |on, _, cx| {
                    let _ = pg.update(cx, |p, cx| p.set_favorites_only(on, cx));
                }),
            })
            .on_change(move |picked, _, cx| {
                let next: Vec<FeedFilter> = picked.into_iter().map(|i| TYPES[i].1).collect();
                let _ = pg2.update(cx, |p, cx| p.set_filters(next, cx));
            })
        };

        // `FeedTypeFilterMenu`.
        let active = !self.filters.is_empty() || self.favorites_only;
        let first = TYPES
            .iter()
            .find(|(_, f)| self.filters.contains(f))
            .map(|(n, _)| t(&format!("view.feed.filters.{n}"), cx))
            .unwrap_or_else(|| t("view.feed.toolbar.all_types", cx));
        let summary = if self.filters.len() > 1 {
            t_with(
                "view.feed.toolbar.more_types",
                &[
                    ("type", first.to_string()),
                    ("count", (self.filters.len() - 1).to_string()),
                ],
                cx,
            )
        } else {
            first
        };
        let mut types = DropdownMenu::new(
            "feed-types",
            Button::new("feed-types-button", t("view.feed.columns.types", cx))
                .variant(if active {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Outline
                })
                .icon_end("chevron-down")
                .title(t_with(
                    "view.feed.toolbar.type_summary",
                    &[("types", summary.to_string())],
                    cx,
                )),
        )
        .width(224.);
        {
            let pg = page.clone();
            let on = self.favorites_only;
            types = types
                .entry(
                    MenuItem::new(t("view.feed.toolbar.grouped_friends_only", cx))
                        .checked(on)
                        .disabled(scoped)
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.set_favorites_only(!on, cx));
                        }),
                )
                .separator()
                .label(t("view.feed.columns.types", cx));
            let pg = page.clone();
            types = types
                .entry(
                    MenuItem::new(t("view.feed.toolbar.all_types", cx))
                        .checked(self.filters.is_empty())
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.toggle_filter(None, cx));
                        }),
                )
                .separator();
            for (key, filter) in TYPES {
                let pg = page.clone();
                types = types.entry(
                    MenuItem::new(t(&format!("view.feed.filters.{key}"), cx))
                        .checked(self.filters.contains(&filter))
                        .keep_open()
                        .on_select(move |_, cx| {
                            let _ = pg.update(cx, |p, cx| p.toggle_filter(Some(filter), cx));
                        }),
                );
            }
        }

        // `FeedSearchBox`.
        let searching = self.load == Load::Running && (!self.query.trim().is_empty() || scoped);
        let muted = p.get("muted-foreground");
        let leading = if searching {
            spinner_sized("feed-search-spin", 16., muted).into_any_element()
        } else {
            icon("search", 16., muted).into_any_element()
        };
        let clear = (scoped || !self.draft.is_empty()).then(|| {
            let pg = page.clone();
            div().opacity(0.5).hover(|s| s.opacity(1.)).child(
                Button::new("feed-search-clear", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .icon("x")
                    .title(t("common.actions.clear", cx))
                    .on_click(move |_, _, cx| {
                        let _ = pg.update(cx, |p, cx| {
                            p.set_scope(Vec::new(), cx);
                            p.clear_search(cx);
                        });
                    }),
            )
        });
        let pg = page;
        let today_date = chrono::Local::now().date_naive();
        let week_start = self.session.read(cx).week_start();
        let dates = DateRangeFilter::new(
            "feed-dates",
            self.date_from.clone(),
            self.date_to.clone(),
            t("view.feed.date_range", cx),
            today_date,
        )
        .week_start(week_start)
        .on_change(move |from, to, _, cx| {
            let _ = pg.update(cx, |p, cx| p.set_date_range(from, to, cx));
        });
        let draft = self.draft.trim().to_string();
        let footer = (!draft.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .border_t_1()
                .border_color(p.get("border").opacity(0.6))
                .text_size(px(text::XS))
                .text_color(muted)
                .child(icon("search", 14., muted).flex_none())
                .child(div().flex_1().min_w(px(0.)).truncate().child(t_with(
                    "view.feed.search_scope.search_all",
                    &[("query", draft.clone())],
                    cx,
                )))
                .child(kbd("⏎", cx))
        });
        let session = self.session.clone();
        let mut search = ChipsCombobox::new("feed-search", &self.search)
            .width(if at_least(SM, window) { 256. } else { 160. })
            .chip_width(112.)
            .leading(leading)
            .addon(dates)
            .empty_text(t("view.feed.search_scope.no_friends", cx))
            .remove_label(t("common.actions.remove", cx))
            .item_prefix(move |item, cx| {
                friend_avatar(&session, item.value.as_ref(), item.label.as_ref(), cx)
            });
        if let Some(clear) = clear {
            search = search.trailing(clear);
        }
        if let Some(footer) = footer {
            search = search.footer(footer);
        }

        let persistence_off = self
            .session
            .read(cx)
            .pref_bool("feedPersistenceDisabled", false);
        let off_label = t("view.feed.feed_persistence_disabled_tooltip", cx);
        let columns = table_column_visibility_menu("feed-columns", &self.table, cx);

        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(
                        toolbar_views()
                            .flex_wrap()
                            .child(view)
                            .child(chips)
                            .child(types),
                    )
                    .child(div().flex_none().child(search))
                    .child(
                        toolbar_actions()
                            .when(persistence_off, |el| {
                                el.child(Tooltip::new(
                                    "feed-persist-off",
                                    div()
                                        .flex()
                                        .size(px(32.))
                                        .items_center()
                                        .justify_center()
                                        .child(icon("save-off", 16., muted)),
                                    off_label,
                                ))
                            })
                            .children(columns),
                    ),
            )
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>, commands: LogFilterCommands) -> AnyElement {
        let session = self.session.read(cx);
        let striped = session.pref_bool("dataTableStriped", false);
        let compact = session.pref_str("tableDensity") == "compact";
        let row_h = if compact { 32. } else { 40. };
        let header_h = if compact { 28. } else { 32. };
        let pad = if compact { 8. } else { 12. };
        // The table's visible columns, in its order, drive the list too
        // (`table.getVisibleLeafColumns()`).
        let table = self.table.read(cx);
        let stretch = table.stretch_column_id();
        let columns: Vec<(SharedString, f32, bool)> = table
            .visible_column_ids()
            .into_iter()
            .map(|id| {
                let width = table.width_of(&id).unwrap_or(0.);
                let stretches = stretch.as_ref() == Some(&id);
                (id, width, stretches)
            })
            .collect();
        let min_width: f32 = columns.iter().map(|c| c.1).sum();
        // The day headings start under the second column.
        let day_inset = columns.first().map_or(0., |c| c.1);
        let header = ColumnHeader::new("feed-header", &self.table);

        let (rows, entries, expanded, session, arrivals) = (
            self.rows.clone(),
            self.entries.clone(),
            self.expanded.clone(),
            self.session.clone(),
            self.arrivals.clone(),
        );
        let page = cx.entity().downgrade();
        let pg = page.clone();
        let commands = Rc::new(commands);
        let list = VirtualList::new("feed-list", &self.list, move |ix, _, cx| {
            let Some(entry) = entries.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let p = theme(cx).palette().clone();
            match entry {
                Entry::Day(created) => {
                    let prefs = date_prefs(session.read(cx));
                    let label =
                        format_date_filter(created.as_str(), DateFilter::WeekdayDate, &prefs);
                    div()
                        .flex()
                        .items_end()
                        .h(px(32.))
                        .pb(px(6.))
                        .pl(px(day_inset))
                        .border_b_1()
                        .border_color(p.get("vrcx-0-table-divider"))
                        .child(
                            div()
                                .px(px(12.))
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.get("muted-foreground"))
                                .child(label),
                        )
                        .into_any_element()
                }
                Entry::Row(i) => {
                    let Some(row) = rows.borrow().get(i).cloned().map(Rc::new) else {
                        return div().into_any_element();
                    };
                    let key = row_id(&row);
                    let open = expanded.borrow().contains(&key);
                    let expands = can_expand(&row);
                    let muted = p.get("muted-foreground");
                    let group = SharedString::from(format!("feed-row-{key}"));
                    let toggle = {
                        let (expanded, pg, key) = (expanded.clone(), pg.clone(), key.clone());
                        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                            {
                                let mut set = expanded.borrow_mut();
                                if !set.remove(&key) {
                                    set.insert(key.clone());
                                }
                            }
                            let _ = pg.update(cx, |_, cx| cx.notify());
                        }
                    };
                    let arrival = arrivals
                        .borrow()
                        .get(&key)
                        .map(|at| at.elapsed().as_millis() as f32 / ARRIVAL_MS as f32)
                        .filter(|t| *t < 1.);
                    let mut line = row_content(row_h)
                        .id(SharedString::from(format!("feed-line-{key}")))
                        .group(group.clone())
                        .relative()
                        .border_b_1()
                        .border_color(p.get("vrcx-0-table-divider"))
                        .text_size(px(text::SM))
                        .hover(|st| st.bg(p.get("vrcx-0-table-row-hover-surface")))
                        .when(expands, |el| el.cursor_pointer().on_click(toggle));
                    for (id, width, stretches) in columns.iter() {
                        let cell = || {
                            div().px(px(pad)).min_w(px(0.)).overflow_hidden().map(|el| {
                                if *stretches {
                                    el.flex_1().min_w(px(*width))
                                } else {
                                    el.w(px(*width)).flex_none()
                                }
                            })
                        };
                        line = line.child(match &**id {
                            "expander" => div()
                                .w(px(*width))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .when(expands, |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(28.))
                                            .rounded(px(6.))
                                            .when(!open, |el| {
                                                el.invisible()
                                                    .group_hover(group.clone(), |s| s.visible())
                                            })
                                            .child(icon(chevron(open), 16., muted)),
                                    )
                                })
                                .into_any_element(),
                            "created_at" => cell()
                                .truncate()
                                .text_color(muted)
                                .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                                .child(time_cell(
                                    format!("feed-t-{key}").into(),
                                    &row,
                                    DateFilter::Time,
                                ))
                                .into_any_element(),
                            "displayName" => cell()
                                .child(user_link(
                                    format!("feed-u-{key}").into(),
                                    &row,
                                    &session,
                                    &commands,
                                    cx,
                                ))
                                .into_any_element(),
                            "type" => cell()
                                .child(type_cell(row.r#type.as_deref().unwrap_or(""), cx))
                                .into_any_element(),
                            "detail" => cell()
                                .child(detail_cell(
                                    format!("feed-d-{key}").into(),
                                    &row,
                                    &session,
                                    Some(&commands),
                                    cx,
                                ))
                                .into_any_element(),
                            _ => div().w(px(*width)).flex_none().into_any_element(),
                        });
                    }
                    // `feed-column-row-new`: the arrival surface holds,
                    // then fades from 40% of 1.4s.
                    if let Some(t) = arrival {
                        let fade = if t < 0.4 { 1. } else { 1. - (t - 0.4) / 0.6 };
                        line = line.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(p.alpha("foreground", 10.))
                                .opacity(fade.clamp(0., 1.)),
                        );
                    }
                    // `LogFilterContextMenu` on the row.
                    let (cmds, sess, menu_row) = (commands.clone(), session.clone(), row.clone());
                    let line = ContextMenu::deferred(
                        SharedString::from(format!("feed-menu-{key}")),
                        line,
                        move |_, cx| {
                            let target = filter_target(&menu_row, sess.read(cx), cx);
                            log_filter_entries(&target, &cmds, cx)
                        },
                    )
                    .width(224.);
                    div()
                        .when(open, |el| el.bg(p.get("vrcx-0-table-row-expanded-surface")))
                        .child(line)
                        .when(open, |el| {
                            el.child(
                                div()
                                    .border_b_1()
                                    .border_color(p.get("vrcx-0-table-divider"))
                                    .px(px(12.))
                                    .min_w(px(min_width))
                                    .child(expanded_cell(
                                        format!("feed-x-{key}").into(),
                                        &row,
                                        &session,
                                        cx,
                                    )),
                            )
                        })
                        .into_any_element()
                }
            }
        })
        .header(header_h, header)
        .striped(striped)
        .min_width(min_width)
        .footer(if self.load_older_failed {
            let page = page.clone();
            load_older_retry("feed-older-retry", cx, move |cx| {
                let _ = page.update(cx, |page, cx| page.load_older(cx));
            })
        } else if self.loading_older {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner("feed-older", cx))
                .child(format!("{}...", t("common.load_more", cx)))
                .into_any_element()
        } else if self.has_more {
            div().child(t("common.load_more", cx)).into_any_element()
        } else {
            div()
                .child(format!(
                    "{} {} · {}",
                    self.rows.borrow().len(),
                    t("view.feed.label.rows", cx),
                    t("common.no_more", cx)
                ))
                .into_any_element()
        })
        .empty(self.empty(cx))
        .load_older(
            self.has_more && !self.load_older_failed,
            self.loading_older,
            move |_, cx| {
                let _ = page.update(cx, |page, cx| page.load_older(cx));
            },
        )
        .latest(t("view.feed.columns.latest", cx), self.new_count, false);
        div()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(list)
            .into_any_element()
    }

    fn results(&self, cx: &mut Context<Self>) -> AnyElement {
        let striped = self.session.read(cx).pref_bool("dataTableStriped", false);
        let session = self.session.clone();
        let session_menu = self.session.clone();
        let count = self.rows.borrow().len();
        // No row count while more pages may follow.
        let footer = [
            (!self.has_more).then(|| format!("{count} {}", t("view.feed.label.rows", cx))),
            self.favorites_only
                .then(|| t("view.feed.label.favorites_only", cx).to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let (sizes, _) = self.page_sizes(cx);
        let commands_holder = cx
            .try_global::<FeedCommands>()
            .map(|c| c.1.clone())
            .unwrap_or_default();
        DataTable::new("feed-results", &self.table)
            .page_sizes(sizes)
            .pages_unknown(self.has_more)
            .striped(striped)
            .expandable_if(can_expand)
            .expandable(move |row, _, cx| {
                expanded_cell(format!("feed-rx-{}", row_id(row)).into(), row, &session, cx)
            })
            .row_menu(move |row, cx| {
                let target = filter_target(row, session_menu.read(cx), cx);
                log_filter_entries(&target, &commands_holder, cx)
            })
            .empty(self.empty(cx))
            .footer_start(
                div()
                    .text_size(px(text::SM))
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .child(footer),
            )
            .page_keys_scope(&self.focus)
            .size_full()
            .into_any_element()
    }
}

/// The search list: the scoped users matching the draft, up to
/// [`MAX_CANDIDATES`] matching friends, then the other scoped users. Every
/// scoped user stays listed, as a chip takes its label from the list.
fn candidate_items(
    scoped: &[String],
    friends: &[String],
    name_of: impl Fn(&str) -> Option<String>,
    matches: impl Fn(&str) -> bool,
) -> Vec<ChipItem> {
    // A scoped user who is not a friend has only the id to show.
    let item = |id: &String| ChipItem::new(id.clone(), name_of(id).unwrap_or_else(|| id.clone()));
    let (first, last): (Vec<&String>, Vec<&String>) = scoped.iter().partition(|id| matches(id));
    let more = friends
        .iter()
        .filter(|id| !scoped.contains(id) && matches(id))
        .take(MAX_CANDIDATES);
    first
        .into_iter()
        .chain(more)
        .chain(last)
        .map(item)
        .collect()
}

/// `FriendAvatar` in the search list: the friend's image, or the name's
/// first letter.
fn friend_avatar(session: &Entity<Session>, id: &str, name: &str, cx: &mut App) -> AnyElement {
    let s = session.read(cx);
    let url = s
        .roster
        .friends
        .get(id)
        .map(|f| crate::entity::user::image_url(&f.icon_url, 64, &s.endpoint))
        .unwrap_or_default();
    let initial: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("muted"))
        .text_size(px(10.))
        .text_color(p.get("muted-foreground"))
        .map(|el| {
            if url.is_empty() {
                el.child(initial)
            } else {
                el.child(
                    RemoteImage::new(SharedString::from(url))
                        .size_hint(24.)
                        .rounded(12.),
                )
            }
        })
        .into_any_element()
}

impl Render for FeedPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Left and opened again: the saved view mode shows.
        if self.visit.reopened() {
            self.columns
                .update(cx, |c, cx| c.show_table_for_visit(false, cx));
        }
        // `?user=` (`readFeedRouteUserIds`), read once.
        if let Some(params) = crate::route_params::take("feed", cx) {
            let ids = route_user_ids(&params);
            if !ids.is_empty() {
                // `feedView=table`: only the table follows the user scope.
                self.columns
                    .update(cx, |c, cx| c.show_table_for_visit(true, cx));
                self.set_scope(ids, cx);
            }
        }
        // The other feed view wrote the saved filters or layout.
        if self.prefs_ready && self.saved_seen.changed() {
            self.read_saved_filters(cx);
        }
        self.columns.update(cx, |c, cx| c.check_saved(cx));
        // Back at the top: the arrivals have been seen.
        if self.list.scroll_top() < 1. && self.new_count > 0 {
            self.new_count = 0;
        }
        let commands = self.commands(cx);
        let id = self.session.entity_id();
        cx.set_global(FeedCommands(id, commands.clone()));
        if self.search_mode() {
            self.sync_table(cx);
            if !self.columns.read(cx).active() {
                self.load_next_search_page(cx);
            }
        }
        // `size: searchMode ? 150 : 96`: the date column's width when it
        // has not been resized.
        let date_width = if self.search_mode() {
            DATE_WIDTH_SEARCH
        } else {
            DATE_WIDTH
        };
        if self.table.read(cx).default_width_of("created_at") != Some(date_width) {
            self.table
                .update(cx, |t, _| t.set_default_width_of("created_at", date_width));
        }
        let toolbar = self.toolbar(window, cx);
        let body = if self.columns.read(cx).active() {
            self.columns.clone().into_any_element()
        } else if self.search_mode() {
            self.results(cx)
        } else {
            self.list(cx, commands)
        };
        let tip = self
            .tip
            .then(|| first_run_tip::view(cx.entity().downgrade(), cx));
        page_scaffold(false)
            .track_focus(&self.focus)
            .children(tip)
            .child(toolbar)
            .child(page_body().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scoped_friend_keeps_its_name_while_another_is_typed() {
        let scoped = ["usr_a".to_string()];
        let friends = ["usr_a".to_string(), "usr_b".to_string()];
        let name_of = |id: &str| Some(if id == "usr_a" { "Alice" } else { "Bob" }.to_string());
        let items = candidate_items(&scoped, &friends, name_of, |id| id == "usr_b");
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_ref()).collect();
        assert_eq!(labels, ["Bob", "Alice"]);
    }

    #[test]
    fn all_types_is_no_filter() {
        let all: Vec<FeedFilter> = TYPES.iter().map(|(_, f)| *f).collect();
        assert!(normalize_filters(all).is_empty());
        assert_eq!(
            normalize_filters(vec![FeedFilter::Gps, FeedFilter::Gps]),
            vec![FeedFilter::Gps]
        );
    }

    #[test]
    fn only_newest_first_pages_a_search() {
        assert!(!loads_all(None));
        assert!(!loads_all(Some(("created_at".into(), Sort::Desc))));
        assert!(loads_all(Some(("created_at".into(), Sort::Asc))));
        assert!(loads_all(Some(("displayName".into(), Sort::Desc))));
    }

    #[test]
    fn older_pages_append_without_repeats() {
        let row = |id: i64| FeedRowOutput {
            row_id: Some(id),
            source_rank: Some(60),
            r#type: Some("GPS".into()),
            ..Default::default()
        };
        let mut rows = vec![row(3), row(2)];
        append_unique(&mut rows, vec![row(2), row(1), row(1)]);
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.row_id).collect();
        assert_eq!(ids, vec![3, 2, 1]);
    }

    #[test]
    fn date_ranges_cover_whole_local_days() {
        let start = iso_range("2026-12-01", false);
        let end = iso_range("2026-12-01", true);
        assert!(start.ends_with('Z') && end.ends_with(".999Z"));
        assert!(start < end);
        assert_eq!(iso_range("nope", false), "");
    }
}

/// The `userId` route param: the scoped users, comma separated
/// (`buildFeedRoute`'s repeated `user=`).
fn route_user_ids(params: &HashMap<String, String>) -> Vec<String> {
    params
        .get("userId")
        .map(|ids| {
            ids.split(',')
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod route_param_tests {
    use super::*;

    #[test]
    fn user_ids_param() {
        let mut params = HashMap::new();
        assert!(route_user_ids(&params).is_empty());
        params.insert("userId".to_string(), " usr_1, ,usr_2 ".to_string());
        assert_eq!(route_user_ids(&params), vec!["usr_1", "usr_2"]);
    }
}
