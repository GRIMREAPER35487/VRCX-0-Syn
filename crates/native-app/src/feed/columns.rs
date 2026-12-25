//! The Feed page's Columns mode (`FeedColumnsMode`, `FeedColumnPane`,
//! `FeedColumnItem`, `useFeedColumnRows`, `feedColumnsState`,
//! `feedColumnScope`, `feedColumnsDensity`, `useFeedViewModeState`): the
//! saved columns side by side, each its own query (a friend scope, the
//! favourite groups left out, the feed types), a virtual list of compact
//! rows, the title dragging to reorder, and the toolbar's density and "Add / Remove
//! Columns" menu. The manager dialog is [`super::columns_manager`].
//!
//! The view mode (`feedViewMode`) and the columns (`feedColumnsConfig`, as
//! JSON) persist under the WebView's config keys; the density, which the
//! WebView keeps in localStorage, is stored in config as
//! `VRCX_0_FeedColumnsDensity`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use serde_json::{json, Value};
use vrcx_0_contracts::feed::{
    FeedCursorInput, FeedFilter, FeedLatestQueryInput, FeedQueryMode, FeedRowOutput,
    FeedRowsQueryInput,
};
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::data_table::LogFilterCommands;
use vrcx_0_native_kit::dates::{
    format_date_filter, format_relative_time, parse_date, DateFilter, MinUnit, RelativeStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant, ScrollArea};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tipped, Tooltip};
use vrcx_0_native_kit::page::{page_toolbar, page_toolbar_row, toolbar_actions, toolbar_views};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sortable::{
    array_move, Axis, DragHandle, SortableArea, SortableItem, SortableState, Strategy,
};
use vrcx_0_native_kit::theme::{radius_md, text, theme};
use vrcx_0_native_kit::virtual_list::{VirtualList, VirtualListState};

use super::cells::{detail_cell, user_id_of, user_link};
use super::{append_unique, cursor_of, filter_of, row_id, Load, PAGE_SIZE, TYPES};
use crate::entity::actions;
use crate::entity::json;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::text::date_prefs;
use crate::revisions::ConfigSeen;
use crate::roster::Roster;
use crate::session::Session;

// ---------------------------------------------------------------- Config

/// `MAX_FEED_COLUMNS`.
pub(super) const MAX_COLUMNS: usize = 8;
const MIN_WIDTH: i64 = 280;
const MAX_WIDTH: i64 = 420;
const DEFAULT_WIDTH: i64 = 320;
/// `NEW_ROW_FEEDBACK_MS` / `NEW_ROW_ANIMATION_LIMIT`.
const ARRIVAL_MS: u64 = 1600;
const ARRIVAL_LIMIT: usize = 6;
const VIEW_MODE_KEY: &str = "feedViewMode";
const COLUMNS_KEY: &str = "feedColumnsConfig";
const DENSITY_KEY: &str = "VRCX_0_FeedColumnsDensity";
/// `FAVORITE_EXCLUDED_PRESET_IDS`.
const FAVORITE_EXCLUDED_PRESETS: [&str; 3] = ["location", "profile", "presence"];

/// `FeedColumnFavoriteGroupSelection`: every group or the listed keys.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Groups {
    All,
    Keys(Vec<String>),
}

impl Groups {
    fn to_json(&self) -> Value {
        match self {
            Groups::All => json!("all"),
            Groups::Keys(keys) => json!(keys),
        }
    }
}

/// `FeedColumnFriendScope`: all friends (`favorites` is `None`) or the
/// members of some favourite groups, less the members of the `excluded`
/// groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Scope {
    pub favorites: Option<Groups>,
    pub excluded: Option<Groups>,
}

impl Scope {
    fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        match &self.favorites {
            Some(groups) => {
                out.insert("kind".into(), json!("favorites"));
                out.insert("groupKeys".into(), groups.to_json());
            }
            None => {
                out.insert("kind".into(), json!("all"));
            }
        }
        if let Some(excluded) = &self.excluded {
            out.insert("excludedFavoriteGroupKeys".into(), excluded.to_json());
        }
        Value::Object(out)
    }
}

/// `FeedColumnConfig`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Column {
    pub id: String,
    pub title: String,
    pub width: i64,
    pub scope: Scope,
    /// Feed filter names (`FeedFilterType`), in the saved order.
    pub types: Vec<String>,
}

impl Column {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "width": self.width,
            "friendScope": self.scope.to_json(),
            "feedTypes": self.types,
        })
    }
}

fn all_types() -> Vec<String> {
    TYPES.iter().map(|(n, _)| (*n).to_string()).collect()
}

/// `createColumnId`.
fn column_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "col_{nanos:x}_{:x}",
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// `createFeedColumnConfig`: a new column showing all friends and types.
pub(super) fn new_column(title: &str) -> Column {
    Column {
        id: column_id(),
        title: if title.is_empty() {
            "New Column".into()
        } else {
            title.into()
        },
        width: DEFAULT_WIDTH,
        scope: Scope::default(),
        types: all_types(),
    }
}

fn preset_column(id: &str, title: &str, scope: Scope, types: &[&str]) -> Column {
    Column {
        id: id.into(),
        title: title.into(),
        width: DEFAULT_WIDTH,
        scope,
        types: types.iter().map(|t| (*t).to_string()).collect(),
    }
}

/// `FEED_COLUMNS_DEFAULT_CONFIG` / `createFeedColumnsPresetConfig`.
pub(super) fn preset_columns() -> Vec<Column> {
    let all_friends_less_favorites = || Scope {
        favorites: None,
        excluded: Some(Groups::All),
    };
    vec![
        preset_column(
            "fav",
            "Favorites",
            Scope {
                favorites: Some(Groups::All),
                excluded: None,
            },
            &["GPS", "Online", "Offline", "Status", "Avatar", "Bio"],
        ),
        preset_column(
            "location",
            "Location",
            all_friends_less_favorites(),
            &["GPS"],
        ),
        preset_column(
            "profile",
            "Profile",
            all_friends_less_favorites(),
            &["Status", "Avatar", "Bio"],
        ),
        preset_column(
            "presence",
            "Presence",
            all_friends_less_favorites(),
            &["Online", "Offline"],
        ),
    ]
}

/// `sanitizeFavoriteGroupSelection`.
fn sanitize_groups(value: Option<&Value>) -> Option<Groups> {
    match value? {
        Value::String(s) if s == "all" => Some(Groups::All),
        Value::Array(items) => {
            let keys = dedup_keys(items);
            (!keys.is_empty()).then_some(Groups::Keys(keys))
        }
        _ => None,
    }
}

fn dedup_keys(items: &[Value]) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect()
}

/// `sanitizeFriendScope`.
fn sanitize_scope(value: Option<&Value>) -> Scope {
    let Some(value) = value.filter(|v| v.is_object()) else {
        return Scope::default();
    };
    let excluded = sanitize_groups(value.get("excludedFavoriteGroupKeys"));
    if value.get("kind").and_then(Value::as_str) != Some("favorites") {
        return Scope {
            favorites: None,
            excluded,
        };
    }
    let favorites = match value.get("groupKeys") {
        Some(Value::Array(items)) => Groups::Keys(dedup_keys(items)),
        _ => Groups::All,
    };
    Scope {
        favorites: Some(favorites),
        excluded,
    }
}

/// `sanitizeWidth`: `parseInt`, clamped.
fn sanitize_width(value: Option<&Value>) -> i64 {
    let parsed = match value {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(|f| f.trunc() as i64),
        Some(Value::String(s)) => {
            let s = s.trim_start();
            let digits: String = s
                .chars()
                .enumerate()
                .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+')))
                .map(|(_, c)| c)
                .collect();
            digits.parse().ok()
        }
        _ => None,
    };
    parsed.map_or(DEFAULT_WIDTH, |w| w.clamp(MIN_WIDTH, MAX_WIDTH))
}

/// `sanitizeFeedColumnConfig` (with `applyPresetScopeDefaults`).
fn sanitize_column(value: &Value) -> Option<Column> {
    let object = value.as_object()?;
    let mut types: Vec<String> = Vec::new();
    for item in object.get("feedTypes")?.as_array()? {
        if let Some(name) = item.as_str().filter(|n| filter_of(n).is_some()) {
            if !types.iter().any(|t| t == name) {
                types.push(name.to_string());
            }
        }
    }
    if types.is_empty() {
        return None;
    }
    let text = |key: &str| json::s(Some(value), key).to_string();
    let id = Some(text("id"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(column_id);
    let title = text("title");
    if title.is_empty() {
        return None;
    }
    let mut column = Column {
        title: if id == "fav" && title == "Fav" {
            "Favorites".into()
        } else {
            title
        },
        width: sanitize_width(object.get("width")),
        scope: sanitize_scope(object.get("friendScope")),
        types,
        id,
    };
    if FAVORITE_EXCLUDED_PRESETS.contains(&column.id.as_str())
        && column.scope.favorites.is_none()
        && column.scope.excluded.is_none()
    {
        if let Some(preset) = preset_columns()
            .into_iter()
            .find(|c| c.id == column.id && c.types == column.types)
        {
            column.scope = preset.scope;
        }
    }
    Some(column)
}

/// `sanitizeFeedColumnsConfig`: at most eight, the preset when none are
/// usable.
pub(super) fn sanitize_columns(value: &Value) -> Vec<Column> {
    let columns: Vec<Column> = value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(sanitize_column)
                .take(MAX_COLUMNS)
                .collect()
        })
        .unwrap_or_default();
    if columns.is_empty() {
        preset_columns()
    } else {
        columns
    }
}

fn columns_json(columns: &[Column]) -> String {
    serde_json::to_string(&columns.iter().map(Column::to_json).collect::<Vec<_>>())
        .unwrap_or_else(|_| "[]".into())
}

/// `FeedColumnDensity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Density {
    Compact,
    Dense,
}

impl Density {
    fn parse(value: &str) -> Self {
        if value == "dense" {
            Self::Dense
        } else {
            Self::Compact
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Dense => "dense",
        }
    }
    /// `getFeedColumnDensityConfig().rowHeight`.
    fn row_height(self) -> f32 {
        match self {
            Self::Compact => 60.,
            Self::Dense => 48.,
        }
    }
    fn show_avatar(self) -> bool {
        self == Self::Compact
    }
}

// ---------------------------------------------------------------- Scope

/// `buildFeedFavoriteGroupOptions`: the favourite groups as (key, label),
/// by label. The labels come from the favourites baseline.
pub(super) fn group_options(session: &Session) -> Vec<(String, String)> {
    let snapshot = session
        .phase_snapshot
        .pointer("/favoritesBaseline/snapshot")
        .cloned()
        .unwrap_or(Value::Null);
    let trimmed = |v: &Value, k: &str| json::s(Some(v), k).to_string();
    let mut options: Vec<(String, String)> = Vec::new();

    let remote = snapshot
        .get("favoriteFriendGroups")
        .and_then(Value::as_array);
    for group in remote.into_iter().flatten() {
        let key = Some(trimmed(group, "key"))
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| trimmed(group, "name"));
        if key.is_empty() {
            continue;
        }
        let label = [trimmed(group, "displayName"), trimmed(group, "name")]
            .into_iter()
            .find(|l| !l.is_empty())
            .unwrap_or_else(|| key.clone());
        put(&mut options, key, label);
    }
    // Groups the baseline has no names for still get their key.
    for key in &session.roster.remote_group_keys {
        if !options.iter().any(|(k, _)| k == key) {
            put(&mut options, key.clone(), key.clone());
        }
    }
    let local = snapshot
        .get("localFriendFavoriteGroups")
        .and_then(Value::as_array);
    for group in local.into_iter().flatten() {
        let id = match group.get("id") {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        if id.is_empty() {
            continue;
        }
        let name = trimmed(group, "name");
        put(
            &mut options,
            format!("local:{id}"),
            if name.is_empty() { id } else { name },
        );
    }
    for id in &session.roster.local_group_ids {
        let key = format!("local:{id}");
        if !options.iter().any(|(k, _)| *k == key) {
            put(&mut options, key, id.clone());
        }
    }
    options.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.1.cmp(&b.1))
    });
    options
}

/// `options.set(key, ...)`: a later label for a key replaces the earlier.
fn put(options: &mut Vec<(String, String)>, key: String, label: String) {
    if let Some(existing) = options.iter_mut().find(|(k, _)| *k == key) {
        existing.1 = label;
    } else {
        options.push((key, label));
    }
}

/// `buildFavoriteIdsForGroupSelection`: the members of the chosen groups,
/// each once, in order.
fn group_member_ids(roster: &Roster, groups: &Groups) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut take = |members: &Vec<String>| {
        for id in members {
            let id = id.trim();
            if !id.is_empty() && seen.insert(id.to_string()) {
                out.push(id.to_string());
            }
        }
    };
    match groups {
        Groups::All => {
            for key in &roster.remote_group_keys {
                if let Some(members) = roster.favorite_groups.get(key) {
                    take(members);
                }
            }
            for id in &roster.local_group_ids {
                if let Some(members) = roster.local_favorites.get(id) {
                    take(members);
                }
            }
        }
        Groups::Keys(keys) => {
            for key in keys {
                let members = match key.trim().strip_prefix("local:") {
                    Some(id) => roster.local_favorites.get(id),
                    None => roster.favorite_groups.get(key.trim()),
                };
                if let Some(members) = members {
                    take(members);
                }
            }
        }
    }
    out
}

/// `describeFeedColumnScope`: "scope · exclusion · types".
pub(super) fn describe(column: &Column, cx: &App) -> String {
    let scope = scope_label(&column.scope, cx);
    let exclusion = exclusion_label(&column.scope, cx);
    [scope, exclusion, type_labels(column, cx).join(", ")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn type_labels(column: &Column, cx: &App) -> Vec<String> {
    column
        .types
        .iter()
        .map(|ty| t(&format!("view.feed.filters.{ty}"), cx).to_string())
        .collect()
}

fn scope_label(scope: &Scope, cx: &App) -> String {
    match &scope.favorites {
        Some(Groups::All) => t("view.feed.columns.all_favorites", cx).to_string(),
        Some(Groups::Keys(keys)) => t_with(
            "view.feed.columns.groups_count",
            &[("count", keys.len().to_string())],
            cx,
        )
        .to_string(),
        None => t("view.feed.columns.all_friends", cx).to_string(),
    }
}

fn exclusion_label(scope: &Scope, cx: &App) -> String {
    match &scope.excluded {
        Some(Groups::All) => t("view.feed.columns.except_all_favorites", cx).to_string(),
        Some(Groups::Keys(keys)) if !keys.is_empty() => t_with(
            "view.feed.columns.except_groups_count",
            &[("count", keys.len().to_string())],
            cx,
        )
        .to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------- State

/// What a column's query needs (`useFeedColumnRows`).
#[derive(Clone, Default)]
struct Lists {
    filters: Vec<FeedFilter>,
    favorites: Vec<String>,
    excluded: Vec<String>,
    location_hidden: Vec<String>,
    favorites_only: bool,
}

/// One column's rows and paging.
struct Pane {
    list: VirtualListState,
    rows: Rc<RefCell<Vec<FeedRowOutput>>>,
    load: Load,
    has_more: bool,
    loading_older: bool,
    load_older_failed: bool,
    cursor: Option<FeedCursorInput>,
    /// The query generation: bumped by every fresh load.
    request: u64,
    /// The live re-query generation, and whether one is in flight or owed
    /// (it must not replace the rows while an older page is loading).
    live_request: u64,
    live_in_flight: bool,
    live_stale: bool,
    /// What the rows were loaded for (`queryKey`).
    sig: Option<String>,
    lists: Lists,
    /// The feed revision the rows hold.
    loaded_rev: u64,
    reset_key: u64,
    new_count: usize,
    arrivals: Rc<RefCell<HashMap<String, Instant>>>,
}

impl Pane {
    fn new(density: Density) -> Self {
        Self {
            list: VirtualListState::new(density.row_height()),
            rows: Rc::default(),
            load: Load::Idle,
            has_more: false,
            loading_older: false,
            load_older_failed: false,
            cursor: None,
            request: 0,
            live_request: 0,
            live_in_flight: false,
            live_stale: false,
            sig: None,
            lists: Lists::default(),
            loaded_rev: 0,
            reset_key: 0,
            new_count: 0,
            arrivals: Rc::default(),
        }
    }

    fn set_rows(&mut self, id: &str, rows: Vec<FeedRowOutput>, reset: bool) {
        let keys: Vec<SharedString> = rows.iter().map(|r| row_id(r).into()).collect();
        *self.rows.borrow_mut() = rows;
        if reset {
            self.reset_key += 1;
        }
        self.list
            .set_rows(keys, format!("col-{id}-{}", self.reset_key));
    }
}

/// The feed page's Columns mode.
pub struct FeedColumns {
    session: Entity<Session>,
    active: bool,
    /// A route asked for the table: shown instead, the saved mode kept.
    table_for_visit: bool,
    /// The user changed the mode before the saved one was read.
    touched: bool,
    read_started: bool,
    ready: bool,
    columns: Vec<Column>,
    density: Density,
    selected: String,
    panes: HashMap<String, Pane>,
    sortable: Entity<SortableState>,
    /// What the panes' queries were last derived from.
    stamp: Option<(u64, SharedString, Vec<String>, bool, u64, bool)>,
    columns_rev: u64,
    requery_pending: bool,
    /// The saved mode, columns and density, which the other feed view
    /// writes too.
    saved_seen: ConfigSeen,
    _sub: Subscription,
}

impl FeedColumns {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let this = cx.entity().downgrade();
        let sortable = cx.new(|_| {
            SortableState::new(Strategy::HorizontalList)
                .axis(Axis::Horizontal)
                .distance(6.)
                .keyboard(false)
                .on_drag_end(move |end, _, cx| {
                    let _ = this.update(cx, |columns, cx| {
                        let ids: Vec<SharedString> = columns
                            .columns
                            .iter()
                            .map(|c| c.id.clone().into())
                            .collect();
                        if let Some((from, to)) = end.moved(&ids) {
                            array_move(&mut columns.columns, from, to);
                            columns.columns_rev += 1;
                            columns.save_columns(cx);
                            cx.notify();
                        }
                    });
                })
        });
        // `useMinuteNowMs`: relative times tick over once a minute.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(60))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        let sub = cx.observe(&session, |columns, _, cx| columns.on_session(cx));
        let mut columns = Self {
            session,
            active: false,
            table_for_visit: false,
            touched: false,
            read_started: false,
            ready: false,
            columns: preset_columns(),
            density: Density::Compact,
            selected: String::new(),
            panes: HashMap::new(),
            sortable,
            stamp: None,
            columns_rev: 0,
            requery_pending: false,
            saved_seen: ConfigSeen::new(&[VIEW_MODE_KEY, COLUMNS_KEY, DENSITY_KEY]),
            _sub: sub,
        };
        columns.selected = columns
            .columns
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        columns.on_session(cx);
        columns
    }

    /// Whether the columns are the view shown.
    pub fn active(&self) -> bool {
        self.active && !self.table_for_visit
    }

    /// Shows the table without saving `feedViewMode` (a route to a user's
    /// feed), or goes back to the saved view.
    pub(super) fn show_table_for_visit(&mut self, table: bool, cx: &mut Context<Self>) {
        if self.table_for_visit != table {
            self.table_for_visit = table;
            self.on_session(cx);
            cx.notify();
        }
    }

    pub(super) fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub(super) fn selected(&self) -> &str {
        &self.selected
    }

    pub(super) fn session(&self) -> &Entity<Session> {
        &self.session
    }

    /// `FeedViewModeToggle`'s `onValueChange`: stored as `feedViewMode`.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        // A choice in the toggle ends a route's table view.
        let was_forced = std::mem::take(&mut self.table_for_visit);
        if self.active == active {
            if was_forced {
                self.on_session(cx);
                cx.notify();
            }
            return;
        }
        self.active = active;
        self.touched = true;
        let mode = if active { "columns" } else { "table" };
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(VIEW_MODE_KEY, mode.to_string())], cx)
        });
        self.saved_seen.mark();
        if active {
            self.on_session(cx);
        }
        cx.notify();
    }

    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density == density {
            return;
        }
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(DENSITY_KEY, density.as_str().to_string())], cx)
        });
        self.saved_seen.mark();
        self.apply_density(density);
        cx.notify();
    }

    fn apply_density(&mut self, density: Density) {
        self.density = density;
        // The lists' row estimate follows the density.
        for (id, pane) in &mut self.panes {
            let rows = pane.rows.borrow().clone();
            pane.list = VirtualListState::new(density.row_height());
            pane.set_rows(id, rows, false);
        }
    }

    fn save_columns(&mut self, cx: &mut Context<Self>) {
        let json = columns_json(&self.columns);
        self.session
            .update(cx, |s, cx| s.set_config(vec![(COLUMNS_KEY, json)], cx));
        self.saved_seen.mark();
        self.sync(cx);
    }

    /// The manager's save (`onColumnsChange` and `onSelectedColumnIdChange`).
    pub(super) fn commit(
        &mut self,
        columns: Vec<Column>,
        selected: String,
        cx: &mut Context<Self>,
    ) {
        let changed = columns != self.columns;
        self.selected = selected;
        if changed {
            self.columns = columns;
            self.columns_rev += 1;
            self.save_columns(cx);
        }
        self.normalize_selected();
        cx.notify();
    }

    fn normalize_selected(&mut self) {
        if !self.columns.iter().any(|c| c.id == self.selected) {
            self.selected = self
                .columns
                .first()
                .map(|c| c.id.clone())
                .unwrap_or_default();
        }
    }

    /// `restorePresetColumns`.
    fn restore_preset(&mut self, cx: &mut Context<Self>) {
        self.columns = preset_columns();
        self.columns_rev += 1;
        self.selected = self.columns[0].id.clone();
        self.save_columns(cx);
        cx.notify();
    }

    /// `deleteColumn`: the last column asks to restore the preset.
    fn delete_column(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.columns.len() <= 1 {
            confirm_restore_preset(
                {
                    let this = cx.entity().downgrade();
                    move |window, cx| {
                        let _ = window;
                        let _ = this.update(cx, |c, cx| c.restore_preset(cx));
                    }
                },
                window,
                cx,
            );
            return;
        }
        self.columns.retain(|c| c.id != id);
        self.columns_rev += 1;
        self.normalize_selected();
        self.save_columns(cx);
        cx.notify();
    }

    fn open_manager(
        &mut self,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = selected {
            self.selected = id;
        }
        self.normalize_selected();
        // `open` reads these columns, which are in their own update here.
        let columns = cx.entity();
        window.defer(cx, move |window, cx| {
            super::columns_manager::open(columns, window, cx)
        });
    }

    // ------------------------------------------------------------ Loading

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        if !s.ready() || s.preferences.is_null() {
            return;
        }
        if !self.read_started {
            self.read_config(cx);
            return;
        }
        if self.ready && self.active {
            self.sync(cx);
        }
    }

    /// Reads the saved settings again when the other feed view wrote them.
    pub(super) fn check_saved(&mut self, cx: &mut Context<Self>) {
        if self.read_started && self.saved_seen.changed() {
            self.touched = false;
            self.read_config(cx);
        }
    }

    /// `useFeedViewModeState`'s first read: the mode, the columns and the
    /// density.
    fn read_config(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.read_started = true;
        cx.spawn(async move |this, cx| {
            let values = crate::entity::table_prefs::load_config(&backend).await;
            let get = |key: &str| crate::entity::table_prefs::config_value(&values, key);
            let mode = get(VIEW_MODE_KEY).unwrap_or_default();
            let columns = get(COLUMNS_KEY)
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .unwrap_or(Value::Null);
            let density = get(DENSITY_KEY).unwrap_or_default();
            let _ = this.update(cx, |page, cx| {
                if !page.touched {
                    page.active = mode == "columns";
                }
                page.columns = sanitize_columns(&columns);
                let density = Density::parse(&density);
                if density != page.density {
                    page.apply_density(density);
                }
                page.normalize_selected();
                page.ready = true;
                page.columns_rev += 1;
                if page.active {
                    page.sync(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The lists a column's query needs, from the roster and the hidden
    /// users (`useFeedColumnRows`, `useFeedHiddenUserFilters`).
    fn lists(column: &Column, s: &Session) -> (Lists, bool, bool) {
        let members = |groups: &Option<Groups>| {
            groups
                .as_ref()
                .map(|g| group_member_ids(&s.roster, g))
                .unwrap_or_default()
        };
        let favorites = members(&column.scope.favorites);
        let mut excluded = members(&column.scope.excluded);
        let hidden = crate::entity::friend_actions::feed_hidden_users(s);
        let location_hidden = if s.pref_bool("feedHiddenUsersHideAll", false) {
            for id in hidden {
                if !excluded.contains(&id) {
                    excluded.push(id);
                }
            }
            Vec::new()
        } else {
            hidden
        };
        let favorites_only = column.scope.favorites.is_some();
        // `favoritesReady`: favourites are needed to scope to or exclude them.
        let excludes = column.scope.excluded.is_some();
        let favorites_loaded = s.roster.loaded
            || !s.roster.favorites.is_empty()
            || s.phase_snapshot
                .pointer("/favoritesBaseline/snapshot")
                .is_some_and(Value::is_object);
        let ready = (!favorites_only && !excludes) || favorites_loaded;
        let scope_has_rows = !favorites_only || !favorites.is_empty();
        (
            Lists {
                filters: column.types.iter().filter_map(|n| filter_of(n)).collect(),
                favorites,
                excluded,
                location_hidden,
                favorites_only,
            },
            ready,
            scope_has_rows,
        )
    }

    /// Rebuilds the panes' queries when the scope inputs changed, and
    /// merges live entries into the others.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let hide_all = s.pref_bool("feedHiddenUsersHideAll", false);
        // Feed history turned off or on changes what the queries return.
        let persistence_off = s.pref_bool("feedPersistenceDisabled", false);
        let stamp = (
            s.roster_revision,
            s.user_id.clone(),
            crate::entity::friend_actions::feed_hidden_users(s),
            hide_all,
            self.columns_rev,
            persistence_off,
        );
        let feed_rev = s.feed_revision;
        let rebuild = self.stamp.as_ref() != Some(&stamp);
        let mut starts: Vec<(String, bool)> = Vec::new();
        let mut live: Vec<String> = Vec::new();
        if rebuild {
            let plans: Vec<(String, String, Lists, bool, bool)> = self
                .columns
                .iter()
                .map(|column| {
                    let (lists, ready, has_rows) = Self::lists(column, s);
                    let sig = serde_json::to_string(&json!([
                        s.user_id.as_str(),
                        column.id,
                        column.types,
                        column.scope.to_json(),
                        lists.favorites,
                        lists.excluded,
                        lists.location_hidden,
                        ready,
                        persistence_off,
                    ]))
                    .unwrap_or_default();
                    (column.id.clone(), sig, lists, ready, has_rows)
                })
                .collect();
            self.stamp = Some(stamp);
            let ids: HashSet<&String> = self.columns.iter().map(|c| &c.id).collect();
            self.panes.retain(|id, _| ids.contains(id));
            for (id, sig, lists, ready, has_rows) in plans {
                let density = self.density;
                let pane = self
                    .panes
                    .entry(id.clone())
                    .or_insert_with(|| Pane::new(density));
                if pane.sig.as_deref() == Some(sig.as_str()) {
                    live.push(id);
                    continue;
                }
                pane.sig = Some(sig);
                pane.lists = lists;
                pane.request += 1;
                pane.cursor = None;
                pane.has_more = false;
                pane.loading_older = false;
                pane.load_older_failed = false;
                pane.live_in_flight = false;
                pane.live_stale = false;
                pane.new_count = 0;
                pane.arrivals.borrow_mut().clear();
                pane.set_rows(&id, Vec::new(), true);
                if !ready {
                    pane.load = Load::Idle;
                } else if !has_rows {
                    pane.load = Load::Ready;
                } else {
                    pane.load = Load::Running;
                    starts.push((id, true));
                }
            }
        } else {
            live.extend(self.panes.keys().cloned());
        }
        for (id, reset) in starts {
            self.query_latest(&id, PAGE_SIZE, reset, cx);
        }
        let stale = live.iter().any(|id| {
            self.panes
                .get(id)
                .is_some_and(|p| p.load == Load::Ready && p.loaded_rev != feed_rev)
        });
        if stale {
            self.schedule_requery(cx);
        }
        cx.notify();
    }

    /// At most one live merge per 300ms (`subscribeFeedLiveMerge`).
    fn schedule_requery(&mut self, cx: &mut Context<Self>) {
        if self.requery_pending {
            return;
        }
        self.requery_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |columns, cx| {
                columns.requery_pending = false;
                let rev = columns.session.read(cx).feed_revision;
                for pane in columns.panes.values_mut() {
                    if pane.loading_older && pane.loaded_rev != rev {
                        pane.live_stale = true;
                    }
                }
                let due: Vec<(String, usize)> = columns
                    .panes
                    .iter()
                    .filter(|(_, p)| {
                        p.load == Load::Ready
                            && !p.loading_older
                            && (p.loaded_rev != rev || p.live_stale)
                    })
                    .map(|(id, p)| (id.clone(), p.rows.borrow().len().max(PAGE_SIZE)))
                    .collect();
                for (id, count) in due {
                    columns.query_latest(&id, count, false, cx);
                }
            });
        })
        .detach();
    }

    /// `queryFeedLatest` for one column.
    fn query_latest(&mut self, id: &str, max_rows: usize, reset: bool, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let (user, revision) = (s.user_id.clone(), s.feed_revision);
        let persistence_off = s.pref_bool("feedPersistenceDisabled", false);
        let Some(pane) = self.panes.get_mut(id) else {
            return;
        };
        let lists = pane.lists.clone();
        let input = FeedLatestQueryInput {
            user_id: user.to_string(),
            filters: lists.filters,
            favorite_user_ids: lists.favorites,
            scoped_user_ids: Vec::new(),
            excluded_user_ids: lists.excluded,
            location_hidden_user_ids: lists.location_hidden,
            favorites_only: lists.favorites_only,
            max_rows: max_rows as i64,
        };
        if reset {
            pane.request += 1;
            pane.live_in_flight = false;
        } else {
            pane.live_request += 1;
            pane.live_in_flight = true;
        }
        pane.live_stale = false;
        let (request, live) = (pane.request, pane.live_request);
        pane.loaded_rev = revision;
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().query_feed_latest(input))
                .await;
            let _ = this.update(cx, |columns, cx| {
                let Some(pane) = columns.panes.get_mut(&id) else {
                    return;
                };
                if pane.request != request || (!reset && pane.live_request != live) {
                    return;
                }
                if !reset {
                    pane.live_in_flight = false;
                }
                match result {
                    Some(Ok(out)) => {
                        pane.cursor = out.persisted_cursor;
                        pane.has_more =
                            !persistence_off && out.persisted_has_more && pane.cursor.is_some();
                        if !reset {
                            note_arrivals(pane, &out.rows, cx);
                        }
                        pane.set_rows(&id, out.rows, reset);
                        pane.load = Load::Ready;
                    }
                    // A failed live merge keeps the rows.
                    _ if !reset => {}
                    _ => {
                        pane.set_rows(&id, Vec::new(), reset);
                        pane.load = Load::Error;
                        pane.has_more = false;
                    }
                }
                // Entries that arrived while the fresh load ran.
                if reset && columns.session.read(cx).feed_revision != revision {
                    columns.schedule_requery(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `loadOlder`: the next page after the cursor.
    fn load_older(&mut self, id: &str, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some(backend) = s.backend.clone() else {
            return;
        };
        let user = s.user_id.to_string();
        let persistence_off = s.pref_bool("feedPersistenceDisabled", false);
        let Some(pane) = self.panes.get_mut(id) else {
            return;
        };
        if pane.loading_older || !pane.has_more || pane.load != Load::Ready || persistence_off {
            return;
        }
        let Some(cursor) = pane.cursor.clone() else {
            return;
        };
        let lists = pane.lists.clone();
        let input = FeedRowsQueryInput {
            user_id: user,
            mode: FeedQueryMode::Lookup,
            search: String::new(),
            filters: lists.filters,
            vip_list: lists.favorites,
            scoped_user_ids: Vec::new(),
            excluded_user_ids: lists.excluded,
            location_hidden_user_ids: lists.location_hidden,
            max_entries: PAGE_SIZE as i64,
            date_from: String::new(),
            date_to: String::new(),
            cursor: Some(cursor),
        };
        pane.loading_older = true;
        pane.load_older_failed = false;
        // A re-query in flight does not know about this page: run it after.
        if pane.live_in_flight {
            pane.live_request += 1;
            pane.live_in_flight = false;
            pane.live_stale = true;
        }
        let request = pane.request;
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| h.local_data().feed_rows_query(input))
                .await;
            let _ = this.update(cx, |columns, cx| {
                let Some(pane) = columns.panes.get_mut(&id) else {
                    return;
                };
                if pane.request != request {
                    return;
                }
                pane.loading_older = false;
                match result {
                    Some(Ok(rows)) => {
                        pane.cursor = rows.iter().rev().find_map(cursor_of);
                        pane.has_more = pane.cursor.is_some() && rows.len() >= PAGE_SIZE;
                        let mut all = pane.rows.borrow().clone();
                        append_unique(&mut all, rows);
                        pane.set_rows(&id, all, false);
                    }
                    _ => pane.load_older_failed = true,
                }
                if pane.live_stale {
                    columns.schedule_requery(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// `useFeedNewTopRowKeys` and the "N new" count: rows above the old first
/// one are flashed, and counted while scrolled away.
fn note_arrivals(pane: &mut Pane, next: &[FeedRowOutput], cx: &mut Context<FeedColumns>) {
    let old_keys: HashSet<String> = pane.rows.borrow().iter().map(row_id).collect();
    let Some(first) = pane.rows.borrow().first().map(row_id) else {
        return;
    };
    let added = next
        .iter()
        .filter(|r| !old_keys.contains(&row_id(r)))
        .count();
    if pane.list.scroll_top() >= 1. && added > 0 {
        pane.new_count += added;
    }
    let keys: Vec<String> = next.iter().map(row_id).collect();
    let Some(at) = keys.iter().position(|k| *k == first).filter(|&i| i > 0) else {
        return;
    };
    let now = Instant::now();
    {
        let mut arrivals = pane.arrivals.borrow_mut();
        for key in keys.into_iter().take(at.min(ARRIVAL_LIMIT)) {
            arrivals.insert(key, now);
        }
    }
    let arrivals = pane.arrivals.clone();
    cx.spawn(async move |this, cx| {
        for _ in 0..(ARRIVAL_MS / 50) {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
        arrivals
            .borrow_mut()
            .retain(|_, at| at.elapsed() < Duration::from_millis(ARRIVAL_MS));
        let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

/// The "restore the preset" confirm (`restore_preset_title`).
pub(super) fn confirm_restore_preset(
    done: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    confirm(
        Confirm {
            details: String::new(),
            title: t("view.feed.columns.restore_preset_title", cx).to_string(),
            description: t("view.feed.columns.restore_preset_description", cx).to_string(),
            confirm_text: t("view.feed.columns.restore_preset_confirm", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: false,
        },
        move |ok, window, cx| {
            if ok {
                done(window, cx);
            }
        },
        window,
        cx,
    );
}

// ---------------------------------------------------------------- Render

/// The view-mode toolbar for Columns mode: the toggle, the persistence
/// indicator and the view menu (density, "Add / Remove Columns").
pub(super) fn toolbar(columns: &Entity<FeedColumns>, view: AnyElement, cx: &mut App) -> AnyElement {
    let density = columns.read(cx).density;
    let muted = theme(cx).palette().get("muted-foreground");
    let off = columns
        .read(cx)
        .session
        .read(cx)
        .pref_bool("feedPersistenceDisabled", false);
    let off_label = t("view.feed.feed_persistence_disabled_tooltip", cx);

    let mut menu = vrcx_0_native_kit::page::toolbar_view_menu("feed-columns-view", cx)
        .label(t("view.feed.columns.density", cx));
    for (value, key) in [
        (
            Density::Compact,
            "view.feed.columns.density_options.compact",
        ),
        (Density::Dense, "view.feed.columns.density_options.dense"),
    ] {
        let this = columns.downgrade();
        menu = menu.entry(
            MenuItem::new(t(key, cx))
                .checked(density == value)
                .keep_open()
                .on_select(move |_, cx| {
                    let _ = this.update(cx, |c, cx| c.set_density(value, cx));
                }),
        );
    }
    let this = columns.downgrade();
    let menu: DropdownMenu = menu.separator().entry(
        MenuItem::new(t("view.feed.columns.manage_list", cx))
            .icon("list-plus")
            .on_select(move |window, cx| {
                let _ = this.update(cx, |c, cx| c.open_manager(None, window, cx));
            }),
    );

    page_toolbar()
        .child(
            page_toolbar_row().child(toolbar_views().child(view)).child(
                toolbar_actions()
                    .when(off, |el| {
                        el.child(Tooltip::new(
                            "feed-columns-persist-off",
                            div()
                                .flex()
                                .size(px(32.))
                                .items_center()
                                .justify_center()
                                .child(icon("save-off", 16., muted)),
                            off_label,
                        ))
                    })
                    .child(menu),
            ),
        )
        .into_any_element()
}

/// `FeedUserAvatarButton`: the friend's image (or the name's first letter)
/// opening the user dialog.
fn avatar_button(
    key: &str,
    row: &FeedRowOutput,
    session: &Entity<Session>,
    size: f32,
    cx: &App,
) -> AnyElement {
    let s = session.read(cx);
    let user_id = user_id_of(row);
    let name = super::cells::display_name(row, s);
    let url = s
        .roster
        .friends
        .get(&user_id)
        .map(|f| crate::entity::user::image_url(&f.icon_url, 64, &s.endpoint))
        .unwrap_or_default();
    let initial: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    let p = theme(cx).palette();
    let open_id = user_id.clone();
    div()
        .id(SharedString::from(format!("{key}-avatar")))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .overflow_hidden()
        .bg(p.get("muted"))
        .text_size(px(size * 0.4))
        .text_color(p.get("muted-foreground"))
        .when(!user_id.is_empty(), |el| {
            el.cursor_pointer().on_click(move |_, window, cx| {
                actions::open_user((open_id.clone(), name.clone()), window, cx)
            })
        })
        .when(user_id.is_empty(), |el| el.opacity(0.5))
        .map(|el| {
            if url.is_empty() {
                el.child(initial)
            } else {
                el.child(
                    RemoteImage::new(SharedString::from(url))
                        .size_hint(size)
                        .rounded(size / 2.),
                )
            }
        })
        .into_any_element()
}

/// `FeedColumnTime`: relative (with the full date on hover) or exact (with
/// the relative time on hover).
fn time_label(
    key: &str,
    value: &str,
    exact: bool,
    session: &Entity<Session>,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let base = div()
        .flex_none()
        .ml_auto()
        .text_size(px(11.))
        .text_color(muted)
        .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]));
    if value.is_empty() {
        return base.child("-").into_any_element();
    }
    let prefs = date_prefs(session.read(cx));
    let relative = parse_date(&chrono::Utc::now().to_rfc3339())
        .map(|now| {
            format_relative_time(
                value,
                now,
                &prefs.locale(),
                RelativeStyle::Short,
                MinUnit::Minute,
            )
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".into());
    let (shown, tip) = if exact {
        (
            format_date_filter(value, DateFilter::Short, &prefs),
            relative,
        )
    } else {
        (
            relative,
            format_date_filter(value, DateFilter::Long, &prefs),
        )
    };
    Tooltip::new(
        SharedString::from(format!("{key}-time")),
        base.child(shown),
        tip,
    )
    .intent()
    .into_any_element()
}

/// `FeedColumnItem`.
struct ItemStyle {
    density: Density,
    exact_time: bool,
    show_type: bool,
}

fn item(
    row: &FeedRowOutput,
    session: &Entity<Session>,
    style: &ItemStyle,
    arrival: Option<f32>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let key = row_id(row);
    let kind = row.r#type.clone().unwrap_or_default();
    let commands = LogFilterCommands::default();
    let created = row.created_at.clone().unwrap_or_default();
    let type_hint = (style.show_type && !kind.is_empty()).then(|| {
        let label = t(&format!("view.feed.filters.{kind}"), cx);
        div()
            .flex_none()
            .truncate()
            .max_w(px(96.))
            .rounded(px(4.))
            .bg(p.alpha("muted", 70.))
            .px(px(6.))
            .text_size(px(10.))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("muted-foreground"))
            .child(label)
    });
    let content = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .child(user_link(
                            format!("feed-col-u-{key}").into(),
                            row,
                            session,
                            &commands,
                            cx,
                        )),
                )
                .children(type_hint)
                .child(time_label(&key, &created, style.exact_time, session, cx)),
        )
        .child(
            div()
                .min_w(px(0.))
                .overflow_hidden()
                .truncate()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(p.get("muted-foreground"))
                .child(detail_cell(
                    format!("feed-col-d-{key}").into(),
                    row,
                    session,
                    Some(&commands),
                    cx,
                )),
        );
    let mut line = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .h(px(style.density.row_height() - 1.))
        .px(px(8.))
        .py(px(4.))
        .min_w(px(0.))
        .overflow_hidden();
    if style.density.show_avatar() {
        line = line.child(avatar_button(&key, row, session, 32., cx));
    }
    line = line.child(content);
    // `feed-column-row-new`: the arrival surface holds, then fades.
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
    line.into_any_element()
}

impl FeedColumns {
    /// `FeedColumnPane`.
    fn pane(&self, column: &Column, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity().downgrade();
        let id = column.id.clone();
        let Some(pane) = self.panes.get(&id) else {
            return div().into_any_element();
        };
        let multi = column.types.len() > 1;

        // Header: the title (the drag handle) and the menu.
        let covers_all = column.scope.favorites.is_none()
            && exclusion_label(&column.scope, cx).is_empty()
            && TYPES
                .iter()
                .all(|(n, _)| column.types.iter().any(|t| t == n));
        let drag_label = t_with(
            "nav_menu.custom_nav.dynamic.drag_value",
            &[("value", column.title.clone())],
            cx,
        );
        let title = DragHandle::new(
            &self.sortable,
            id.clone(),
            div()
                .w_full()
                .min_w(px(0.))
                .cursor_grab()
                .truncate()
                .text_size(px(text::SM))
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.get("foreground"))
                .child(column.title.clone()),
        )
        .label(drag_label);
        let (edit, delete) = (this.clone(), this.clone());
        let (edit_id, delete_id) = (id.clone(), id.clone());
        let more = DropdownMenu::new(
            SharedString::from(format!("feed-col-more-{id}")),
            Tipped::new(
                SharedString::from(format!("feed-col-more-tip-{id}")),
                Button::new(SharedString::from(format!("feed-col-more-btn-{id}")), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("more-horizontal")
                    .text_color(p.get("muted-foreground")),
                t("accessibility.more", cx),
            ),
        )
        .align(Align::End)
        .width(128.)
        .entry(
            MenuItem::new(t("common.actions.configure", cx))
                .icon("settings")
                .on_select(move |window, cx| {
                    let id = edit_id.clone();
                    let _ = edit.update(cx, |c, cx| c.open_manager(Some(id), window, cx));
                }),
        )
        .entry(
            MenuItem::new(t("common.actions.delete", cx))
                .icon("trash-2")
                .destructive()
                .on_select(move |window, cx| {
                    let id = delete_id.clone();
                    let _ = delete.update(cx, |c, cx| c.delete_column(&id, window, cx));
                }),
        );
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .pl(px(12.))
            .pr(px(4.))
            .py(px(4.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(div().flex_1().min_w(px(0.)).child(title))
            .child(more);

        // The rows.
        let session = self.session.clone();
        let rows = pane.rows.clone();
        let arrivals = pane.arrivals.clone();
        let style = ItemStyle {
            density: self.density,
            exact_time: session.read(cx).pref_str("feedTimeDisplayMode") == "exact",
            show_type: multi,
        };
        let row_session = session;
        let list_id = SharedString::from(format!("feed-col-list-{id}"));
        let older = this;
        let older_id = id.clone();
        let empty = self.pane_empty(pane, covers_all, column, cx);
        let list = VirtualList::new(list_id, &pane.list, move |ix, _, cx| {
            let Some(row) = rows.borrow().get(ix).cloned() else {
                return div().into_any_element();
            };
            let arrival = arrivals
                .borrow()
                .get(&row_id(&row))
                .map(|at| at.elapsed().as_millis() as f32 / ARRIVAL_MS as f32)
                .filter(|t| *t < 1.);
            item(&row, &row_session, &style, arrival, cx)
        })
        .footer(if pane.load_older_failed {
            let (columns, id) = (older.clone(), id.clone());
            super::load_older_retry(format!("feed-col-retry-{id}"), cx, move |cx| {
                let _ = columns.update(cx, |c, cx| c.load_older(&id, cx));
            })
        } else if pane.loading_older {
            div()
                .flex()
                .items_center()
                .child(spinner(
                    SharedString::from(format!("feed-col-older-{id}")),
                    cx,
                ))
                .into_any_element()
        } else {
            div().into_any_element()
        })
        .empty(empty)
        .load_older(
            pane.has_more && !pane.load_older_failed,
            pane.loading_older,
            move |_, cx| {
                let id = older_id.clone();
                let _ = older.update(cx, |c, cx| c.load_older(&id, cx));
            },
        )
        .latest(t("view.feed.columns.latest", cx), pane.new_count, false);

        div()
            .id(SharedString::from(format!("feed-col-{id}")))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(column.width as f32))
            .h_full()
            .min_h(px(0.))
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.alpha("border", 60.))
            .bg(p.alpha("background", 35.))
            .child(header)
            .child(div().relative().flex_1().min_h(px(0.)).child(list))
            .into_any_element()
    }

    /// The column's empty state: loading, failed, the feed's own, or "nothing
    /// in this column yet" with a Configure link.
    fn pane_empty(
        &self,
        pane: &Pane,
        covers_all: bool,
        column: &Column,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match pane.load {
            Load::Running | Load::Idle => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(spinner(
                    SharedString::from(format!("feed-col-loading-{}", column.id)),
                    cx,
                ))
                .child(t("view.feed.loading.loading_feed_rows", cx))
                .into_any_element(),
            Load::Error => div()
                .child(t("view.feed.error.feed_query_failed", cx))
                .into_any_element(),
            Load::Ready if covers_all => Empty::new(t("empty_state.feed_title", cx))
                .variant(EmptyVariant::Panel)
                .icon("rss")
                .description(t("empty_state.feed_description", cx))
                .into_any_element(),
            Load::Ready => {
                let this = cx.entity().downgrade();
                let id = column.id.clone();
                Empty::new(t("view.feed.columns.empty_title", cx))
                    .variant(EmptyVariant::Panel)
                    .description(t("view.feed.columns.empty_description", cx))
                    .child(
                        Button::new(
                            SharedString::from(format!("feed-col-configure-{id}")),
                            t("common.actions.configure", cx),
                        )
                        .variant(ButtonVariant::Link)
                        .on_click(move |_, window, cx| {
                            let id = id.clone();
                            let _ = this.update(cx, |c, cx| c.open_manager(Some(id), window, cx));
                        }),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for FeedColumns {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Back at the top: the arrivals have been seen.
        for pane in self.panes.values_mut() {
            if pane.list.scroll_top() < 1. && pane.new_count > 0 {
                pane.new_count = 0;
            }
        }
        let columns = self.columns.clone();
        let total: f32 = columns.iter().map(|c| c.width as f32).sum::<f32>()
            + 6. * columns.len().saturating_sub(1) as f32;
        let ids: Vec<SharedString> = columns.iter().map(|c| c.id.clone().into()).collect();
        let panes: Vec<AnyElement> = columns
            .iter()
            .map(|column| {
                let pane = self.pane(column, cx);
                SortableItem::new(&self.sortable, column.id.clone(), pane).into_any_element()
            })
            .collect();
        let area = SortableArea::new(&self.sortable, ids)
            .flex()
            .flex_row()
            .gap(px(6.))
            .h_full()
            .w(px(total))
            .pb(px(4.))
            .children(panes);
        div().flex_1().min_h(px(0.)).size_full().child(
            ScrollArea::new("feed-columns-scroll")
                .horizontal()
                .size_full()
                .child(area),
        )
    }
}
